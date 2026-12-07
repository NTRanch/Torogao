//! F4 hookup gate (torogao side): Wrenna's baked fixture
//! line plays through the render crate's facestate drive,
//! and the driven panel values match the format-side dumb
//! player's output frame-for-frame — the player is the
//! oracle; any divergence is an adapter defect. Blink
//! suppression and the surface's refusals (protocol order,
//! tampered line) behave identically through the drive.
//!
//! The fixture is the format crate's golden fixture, read
//! from its home in torogao-format's test tree — the same
//! bytes the format-side golden suite gates on.

use std::collections::BTreeMap;

use torogao_format::facestate::{
    BakedLine, PanelCensus, RecipeTable, apply_recipe, parse_baked_line, parse_panel_census,
    parse_recipe_table, player_load, player_sample,
};
use torogao_render3d::error::RenderError;
use torogao_render3d::facestate::FacestateDrive;
use torogao_render3d::pose::mesh_weights;

fn golden_dir() -> String {
    format!(
        "{}/../torogao-format/tests/golden/facestate-1",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn read_text(name: &str) -> String {
    std::fs::read_to_string(format!("{}/{name}", golden_dir()))
        .unwrap_or_else(|_| panic!("golden fixture {name} readable"))
}

fn panel() -> PanelCensus {
    parse_panel_census(&read_text("panel-census.json")).expect("fixture census parses")
}

fn table() -> RecipeTable {
    parse_recipe_table(&read_text("recipes-wrenna.json")).expect("fixture table parses")
}

fn baked() -> BakedLine {
    parse_baked_line(&read_text("lipsync-wrenna-line-001.json")).expect("fixture line parses")
}

fn zero_state(panel: &PanelCensus) -> BTreeMap<String, f64> {
    panel
        .channels
        .iter()
        .map(|channel| (channel.name.clone(), 0.0))
        .collect()
}

/// Extracts the facestate error a drive call refused with.
fn refused_with(result: Result<(), RenderError>) -> torogao_format::TorogaoError {
    match result {
        Err(RenderError::Facestate(error)) => error,
        other => panic!("expected a facestate refusal, got {other:?}"),
    }
}

#[test]
fn baked_line_plays_frame_for_frame_against_the_player() {
    let line = baked();
    let mut drive = FacestateDrive::new(panel(), table()).expect("drive binds");
    drive.load_line(baked()).expect("line loads");

    let keys = line.asset.keys.len();
    assert_eq!(keys, 49);
    let mut checked = 0usize;
    let mut mismatches = 0usize;
    // Every keyframe, plus the midpoint between consecutive
    // keyframes (the player's interpolation path).
    let mut times: Vec<f64> = (0..keys).map(|k| k as f64 / 30.0).collect();
    times.extend((0..keys - 1).map(|k| (k as f64 + 0.5) / 30.0));
    for t in times {
        let oracle = player_sample(&line, t).expect("player samples");
        let driven = drive.channels_at(t).expect("drive samples");
        assert_eq!(driven.len(), 36, "the drive speaks for the whole panel");
        for (name, value) in &driven {
            let expected = oracle.get(name).copied().unwrap_or(0.0);
            checked += 1;
            if *value != expected {
                mismatches += 1;
            }
        }
    }
    assert_eq!(checked, 97 * 36);
    assert_eq!(mismatches, 0);
}

#[test]
fn driven_channels_feed_mesh_weights_unchanged() {
    let line = baked();
    let census = panel();
    let mut drive = FacestateDrive::new(census.clone(), table()).expect("drive binds");
    drive.load_line(baked()).expect("line loads");

    let target_names: Vec<String> = census
        .channels
        .iter()
        .map(|channel| channel.name.clone())
        .collect();
    let defaults = vec![0.0f32; target_names.len()];
    for t in [0.0f64, 0.5, 1.0, 1.6] {
        let oracle = player_sample(&line, t).expect("player samples");
        let channels = drive.channels_at(t).expect("drive samples");
        let weights = mesh_weights(&target_names, &defaults, &channels, None);
        for (index, name) in target_names.iter().enumerate() {
            let expected = oracle.get(name).copied().unwrap_or(0.0) as f32;
            assert_eq!(weights[index], expected, "channel {name} at t={t}");
        }
    }
}

#[test]
fn blink_suppression_matches_the_surface() {
    let census = panel();
    let recipes = table();

    let mut drive = FacestateDrive::new(census.clone(), recipes.clone()).expect("drive binds");
    assert!(!drive.blink_suppressed());
    drive.apply_recipe("Sad").expect("Sad applies");
    assert!(drive.blink_suppressed());
    let surface_state = apply_recipe(&zero_state(&census), &census, &recipes, "Sad", true)
        .expect("surface applies Sad");
    assert_eq!(drive.state(), &surface_state);

    let mut drive = FacestateDrive::new(census.clone(), recipes.clone()).expect("drive binds");
    drive.apply_recipe("Smile").expect("Smile applies");
    assert!(!drive.blink_suppressed());
    let surface_state = apply_recipe(&zero_state(&census), &census, &recipes, "Smile", true)
        .expect("surface applies Smile");
    assert_eq!(drive.state(), &surface_state);
}

#[test]
fn composition_line_owns_its_channels_recipe_owns_the_rest() {
    let census = panel();
    let recipes = table();
    let line = baked();
    let mut drive = FacestateDrive::new(census.clone(), recipes.clone()).expect("drive binds");
    drive.apply_recipe("Smile").expect("Smile applies");
    drive.load_line(baked()).expect("line loads");

    let recipe_state = apply_recipe(&zero_state(&census), &census, &recipes, "Smile", true)
        .expect("surface applies Smile");
    for t in [0.0f64, 0.25, 0.5, 1.0] {
        let sample = player_sample(&line, t).expect("player samples");
        let driven = drive.channels_at(t).expect("drive samples");
        for (name, value) in &driven {
            let expected = sample
                .get(name)
                .copied()
                .unwrap_or_else(|| recipe_state[name]);
            assert_eq!(*value, expected, "channel {name} at t={t}");
        }
    }
}

#[test]
fn protocol_refusal_is_the_surfaces_refusal() {
    let census = panel();
    let mut corrupted = table();
    corrupted.protocol.order = vec![
        "apply".to_string(),
        "reset".to_string(),
        "pause".to_string(),
    ];
    // Binding succeeds: the protocol order is the apply
    // path's check, not the binder's.
    let mut drive = FacestateDrive::new(census.clone(), corrupted.clone()).expect("drive binds");
    let driven_error = refused_with(drive.apply_recipe("Sad"));
    let surface_error = apply_recipe(&zero_state(&census), &census, &corrupted, "Sad", true)
        .expect_err("surface refuses the order");
    assert_eq!(driven_error.code(), surface_error.code());
    assert_eq!(driven_error.message(), surface_error.message());
    assert_eq!(
        driven_error.message(),
        "protocol order must be [reset, pause, apply], got [\"apply\", \"reset\", \"pause\"]"
    );
    // A refused application leaves the state untouched.
    assert!(drive.state().values().all(|value| *value == 0.0));
}

#[test]
fn unknown_recipe_refusal_is_the_surfaces_refusal() {
    let census = panel();
    let recipes = table();
    let mut drive = FacestateDrive::new(census.clone(), recipes.clone()).expect("drive binds");
    let driven_error = refused_with(drive.apply_recipe("NoSuchRecipe"));
    let surface_error = apply_recipe(
        &zero_state(&census),
        &census,
        &recipes,
        "NoSuchRecipe",
        true,
    )
    .expect_err("surface refuses the name");
    assert_eq!(driven_error.code(), surface_error.code());
    assert_eq!(driven_error.message(), surface_error.message());
}

#[test]
fn tampered_line_is_refused_with_the_surfaces_refusal() {
    let mut tampered = baked();
    tampered
        .asset
        .keys
        .get_mut(5)
        .expect("fixture has key 5")
        .weights
        .insert("Fac_Mth_Aa".to_string(), 0.999);

    let surface_error = player_load(&tampered).expect_err("player refuses the tamper");
    let mut drive = FacestateDrive::new(panel(), table()).expect("drive binds");
    let driven_error = refused_with(drive.load_line(tampered));
    assert_eq!(driven_error.code(), "TG-FACESTATE-REFUSED");
    assert_eq!(driven_error.code(), surface_error.code());
    assert_eq!(driven_error.message(), surface_error.message());
    assert_eq!(
        driven_error.message(),
        "asset hash mismatch: refused (manifest asset_sha256)"
    );
    // The refused load installed nothing: with no line, the
    // drive reports the recipe state (all zeros) at any time.
    let driven = drive.channels_at(0.5).expect("drive samples");
    assert!(driven.iter().all(|(_, value)| *value == 0.0));
}

#[test]
fn line_channel_off_panel_is_refused_by_name() {
    let mut foreign = baked();
    foreign.asset.channels[0] = "Fac_Mth_Nope".to_string();
    let mut drive = FacestateDrive::new(panel(), table()).expect("drive binds");
    let error = refused_with(drive.load_line(foreign));
    assert_eq!(error.code(), "TG-FACESTATE-REFUSED");
    assert!(
        error.message().contains("Fac_Mth_Nope"),
        "refusal names the channel: {}",
        error.message()
    );
}

#[test]
fn negative_sample_time_is_the_surfaces_refusal() {
    let mut drive = FacestateDrive::new(panel(), table()).expect("drive binds");
    drive.load_line(baked()).expect("line loads");
    let error = match drive.channels_at(-0.5) {
        Err(RenderError::Facestate(error)) => error,
        other => panic!("expected a facestate refusal, got {other:?}"),
    };
    let surface_error = player_sample(&baked(), -0.5).expect_err("player refuses negative time");
    assert_eq!(error.code(), surface_error.code());
    assert_eq!(error.message(), surface_error.message());
}
