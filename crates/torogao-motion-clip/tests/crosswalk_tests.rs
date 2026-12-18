//! Crosswalk conformance census tests (corpus-adaptation
//! plan item 4). The fixture below is a miniature of the
//! real crosswalk's section 2 table shape — same columns,
//! same reference grammar — so the counts asserted here are
//! mechanical consequences of the fixture, counted by hand
//! once and then held by the test.
//!
//! Gate shape (the plan's): the landed face-compiler
//! surface's material channels land through the Stage 5
//! receivers; a planted beat naming a nonexistent channel
//! is still caught and named; the section 5 sub-receiver
//! gaps remain named drops (TG-SCENE landed 2026-12-16 —
//! the estate-scene-spec receiver in torogao-engine — and
//! is no longer among them); a clean census reports zero
//! unnamed drops.

use torogao_motion_clip::crosswalk::{
    Beat, DropReason, RefKind, census_beats, census_crosswalk, current_registry, parse_crosswalk,
    render_report,
};

const FIXTURE: &str = "\
| Catalogue ID | Torogao category | Kind | Justification |
|---|---|---|---|
| mech-induction-session | TG-HYPNO | direct | The depicted-session form is the session format's first typed block. |
| mech-hypno-eye-state | TG-CLIPFACE | direct | A dedicated reserved channel, **`mat.iris_pattern_spiral`**, beside `mat.iris_pattern_heart` for the heart-eye display. |
| mech-parasite-host | TG-CLIPFACE | partial | Hosts' eyes turn red — the face contract has the receiver: `mat.iris_emissive_hue` + `mat.iris_emissive_intensity`. |
| mech-magical-mind-control | TG-CLIPBODY | partial | Motion-clip/2's **shader modules** are the named presentation-only carrier. The control itself is narrative. |
| mech-app-mediated-induction | TG-HYPNO + TG-SCENE | partial | The diegetic phone-app UI itself has no Torogao consumer — no app-device system exists in the format register. |
| mech-memory-alteration | TG-NARR | narrative-only | No Torogao format models a character's memory state. |
| mech-none-social-premise | — | none | The null class: there is no mechanism, so there is nothing to map. |
| mech-wakener-system | TG-HYPNO | direct | The emergence block is the wakener as a typed block, present by construction. |
| mech-demonic-curse-seal | TG-CLIPFACE | partial | The body-seal receiver itself is not in the verified clip formats; its face-side instance rides `mat.flush`. |
";

#[test]
fn fixture_parses_all_rows() {
    let rows = parse_crosswalk(FIXTURE).expect("fixture parses");
    assert_eq!(rows.len(), 9);
    assert_eq!(rows[0].mechanism, "mech-induction-session");
    assert_eq!(rows[0].mapping_kind, "direct");
    let hypno_eye = &rows[1];
    let ids: Vec<&str> = hypno_eye
        .references
        .iter()
        .map(|reference| reference.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "TG-CLIPFACE",
            "mat.iris_pattern_heart",
            "mat.iris_pattern_spiral"
        ]
    );
}

#[test]
fn crosswalk_census_counts_and_named_drops() {
    let rows = parse_crosswalk(FIXTURE).expect("fixture parses");
    let report = census_crosswalk(&rows, &current_registry());
    // Mechanical consequences of the fixture: 16 references,
    // 13 landed (8 category references — TG-HYPNO /
    // TG-CLIPFACE / TG-CLIPBODY / TG-SCENE — plus the 5
    // material references, landed through the Stage 5
    // receivers), 3 named drops, 0 unnamed.
    assert_eq!(report.units, 9);
    assert_eq!(report.references, 16);
    assert_eq!(report.landed, 13);
    assert_eq!(report.by_design, 0);
    assert_eq!(report.named_drops(), 3);
    assert_eq!(report.unnamed_drops(), 0);

    // The landed face-compiler surface's material channels
    // land through the Stage 5 receivers: no material
    // reference in the fixture drops any more.
    assert!(
        report
            .drops
            .iter()
            .all(|drop| drop.kind != RefKind::MaterialChannel),
        "no material-channel drop remains: {:?}",
        report.drops
    );

    // The section 5 sub-receiver gaps are named too.
    // (mech-app-mediated-induction's TG-SCENE reference is
    // not here: TG-SCENE landed, so it lands; the same
    // mechanism's scene.diegetic-device sub-receiver has
    // not, so it still drops by name.)
    for (mechanism, reference) in [
        ("mech-magical-mind-control", "clip2.shader-module"),
        ("mech-app-mediated-induction", "scene.diegetic-device"),
        ("mech-demonic-curse-seal", "body.material-channel"),
    ] {
        assert!(
            report.drops.iter().any(|drop| {
                drop.mechanism.as_deref() == Some(mechanism) && drop.reference == reference
            }),
            "missing named drop {mechanism} / {reference}"
        );
    }

    let rendered = render_report(&report);
    assert!(rendered.contains("unnamed_drops 0\n"));
    assert!(rendered.contains(
        "DROP mechanism=mech-magical-mind-control reference=clip2.shader-module kind=sub-receiver reason=no-landed-receiver source=crosswalk\n"
    ));
    assert!(!rendered.contains("mat.iris_pattern_spiral kind=material-channel"));
    // Twin run is byte-identical (D-1397).
    let again = census_crosswalk(&rows, &current_registry());
    assert_eq!(render_report(&again), rendered);
}

#[test]
fn planted_beat_naming_nonexistent_channel_is_caught_and_named() {
    // Positive control: a beat naming a channel that does
    // not exist in the contract at all must be caught, by
    // name, under its mechanism ID.
    let beats = [Beat {
        source: "planted-beat".to_string(),
        mechanism: Some("mech-hypno-eye-state".to_string()),
        channels: vec!["mat.iris_pattern_hexagram".to_string()],
        categories: vec![],
    }];
    let report = census_beats(&beats, &current_registry());
    assert_eq!(report.drops.len(), 1);
    let drop = &report.drops[0];
    assert_eq!(drop.mechanism.as_deref(), Some("mech-hypno-eye-state"));
    assert_eq!(drop.reference, "mat.iris_pattern_hexagram");
    assert_eq!(drop.reason, DropReason::UnknownMaterialChannel);
    assert_eq!(report.unnamed_drops(), 0);
}

#[test]
fn known_material_channel_lands_through_the_stage5_receivers() {
    let beats = [Beat {
        source: "authored-beat".to_string(),
        mechanism: Some("mech-aphrodisiac-agent".to_string()),
        channels: vec!["mat.flush".to_string()],
        categories: vec![],
    }];
    let report = census_beats(&beats, &current_registry());
    assert_eq!(report.landed, 1);
    assert_eq!(report.named_drops(), 0);
    assert!(report.drops.is_empty());
}

#[test]
fn unnamed_beat_drop_is_counted_not_hidden() {
    // Adversarial control: a beat with no mechanism ID that
    // names a bad channel is an *unnamed* drop — the census
    // must count it, so "zero unnamed drops" is a real gate
    // and not a tautology.
    let beats = [Beat {
        source: "orphan-beat".to_string(),
        mechanism: None,
        channels: vec!["mat.bogus".to_string()],
        categories: vec!["TG-NOSUCH".to_string()],
    }];
    let report = census_beats(&beats, &current_registry());
    assert_eq!(report.unnamed_drops(), 2);
    assert_eq!(report.named_drops(), 0);
    let rendered = render_report(&report);
    assert!(rendered.contains("mechanism=UNNAMED"));
}

#[test]
fn clean_beat_reports_zero_drops() {
    let beats = [Beat {
        source: "clean-beat".to_string(),
        mechanism: Some("mech-replay-block".to_string()),
        channels: vec!["Fac_Tng_Out".to_string()],
        categories: vec!["TG-CLIPBODY".to_string(), "TG-NARR".to_string()],
    }];
    let report = census_beats(&beats, &current_registry());
    assert_eq!(report.references, 3);
    assert_eq!(report.landed, 2);
    assert_eq!(report.by_design, 1);
    assert!(report.drops.is_empty());
    assert_eq!(report.unnamed_drops(), 0);
}

#[test]
fn empty_document_is_refused() {
    assert!(parse_crosswalk("# no table here\n").is_err());
}
