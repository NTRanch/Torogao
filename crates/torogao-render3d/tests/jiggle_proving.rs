//! Proving battery for the B1 jiggle dispatch: the
//! proven `torogao-jiggle/1` stage (crate::jiggle),
//! dispatched in the Vulkan backend's frame path.
//!
//! Pack-level gates run in the normal battery against
//! the committed scene3d fixture's staged character:
//! the packet carries one weight row per vertex, and
//! sets past the GPU application's region bound refuse
//! by name.
//!
//! The render gate is `#[ignore]`d like the other
//! proving tests (it needs a Vulkan adapter) and runs
//! with:
//!   cargo test -p torogao-render3d --test jiggle_proving -- --ignored
//! It renders the fixture scene three ways — no jiggle
//! data (the pre-stage path), jiggle data with a
//! simulated spring offset (the stage's own CPU
//! artefact of record, driven by a synthetic anchor
//! step), and jiggle data at zero offsets — and checks:
//! twin renders byte-identical in every configuration,
//! the spring offset changes the frame against both
//! controls, and offsets against a scene with no
//! jiggle data refuse by name instead of dropping
//! silently.

use std::path::PathBuf;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{RenderBackend, pack_jiggle};
use torogao_render3d::compare::sha256_hex;
use torogao_render3d::jiggle::{
    CLIP_FRAME_DT, JIGGLE_FORMAT, JiggleRegion, JiggleSet, SpringParams, simulate,
};
use torogao_render3d::math::V3;
use torogao_render3d::model::Model;
use torogao_render3d::scene3d::{Scene3d, load_scene3d};

fn fixture_scene() -> Scene3d {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("scene3d");
    let bytes = std::fs::read(dir.join("lounge.scene3d.json")).expect("fixture document reads");
    load_scene3d(&bytes, &dir).expect("fixture scene loads")
}

fn joint_bone_names(model: &Model) -> Vec<String> {
    model
        .skin
        .joints
        .iter()
        .map(|&node| model.nodes[node].name.clone())
        .collect()
}

/// One region over every skin bone: every skinned
/// vertex carries the region's full offset, so the
/// render gate's displacement cannot hide in a
/// low-weight corner.
fn one_region_set(model: &Model) -> JiggleSet {
    let names = joint_bone_names(model);
    JiggleSet {
        format: JIGGLE_FORMAT.to_string(),
        regions: vec![JiggleRegion {
            name: "all".to_string(),
            anchor_bone: names[0].clone(),
            bones: names,
            params: SpringParams {
                damping_ratio: 0.5,
                response_seconds: 0.3,
                mass_proxy: 1.0,
                amplitude_cap_m: 0.05,
            },
        }],
    }
}

#[test]
fn pack_carries_one_weight_row_per_vertex() {
    let scene = fixture_scene();
    let character = scene.character.as_ref().expect("a character is staged");
    let set = one_region_set(&character.model);
    let packed = pack_jiggle(&character.model, &set).expect("pack");
    assert_eq!(packed.region_count, 1);
    assert_eq!(packed.mesh_weights.len(), character.model.meshes.len());
    let mut max_weight = 0.0_f32;
    for (mesh, rows) in character
        .model
        .meshes
        .iter()
        .zip(packed.mesh_weights.iter())
    {
        assert_eq!(rows.len(), mesh.positions.len(), "one row per vertex");
        for row in rows {
            max_weight = max_weight.max(row[0]);
            assert_eq!(row[1..], [0.0, 0.0, 0.0], "unused slots stay zero");
        }
    }
    assert!(
        max_weight > 0.9,
        "some vertex is fully skinned to the region (max {max_weight})"
    );
}

#[test]
fn pack_refuses_past_the_gpu_region_bound() {
    let scene = fixture_scene();
    let character = scene.character.as_ref().expect("a character is staged");
    let names = joint_bone_names(&character.model);
    let mut set = one_region_set(&character.model);
    for i in 1..5 {
        let mut region = set.regions[0].clone();
        region.name = format!("extra{i}");
        region.anchor_bone = names[i % names.len()].clone();
        set.regions.push(region);
    }
    assert_eq!(set.regions.len(), 5);
    let err = pack_jiggle(&character.model, &set).expect_err("five regions must refuse");
    assert!(
        err.to_string().contains("bound of 4"),
        "refusal names the bound: {err}"
    );
}

#[test]
fn pack_refuses_a_bad_format_stamp() {
    let scene = fixture_scene();
    let character = scene.character.as_ref().expect("a character is staged");
    let mut set = one_region_set(&character.model);
    set.format = "bogus".to_string();
    assert!(pack_jiggle(&character.model, &set).is_err());
}

#[test]
#[ignore = "needs a Vulkan adapter; run explicitly like proving.rs"]
fn jiggle_dispatch_renders_twin_identical_and_moves_the_frame() {
    let scene = fixture_scene();
    let character = scene.character.as_ref().expect("a character is staged");
    let (width, height) = (scene.render_width, scene.render_height);

    // Control: no jiggle data — the pre-stage path.
    let plain = scene.pack();
    let draw = scene.draw_frame();
    let mut backend = VulkanBackend::new().expect("backend");
    backend.upload_scene(&plain, width, height).expect("upload");
    let a1 = backend.render_frame(&draw).expect("render plain");
    let a2 = backend.render_frame(&draw).expect("render plain twin");
    assert_eq!(sha256_hex(&a1.rgba), sha256_hex(&a2.rgba), "plain twin-run");
    assert!(
        a1.rgba.chunks_exact(4).any(|px| px != &a1.rgba[0..4]),
        "the plain frame is not blank"
    );
    // Offsets against a scene with no jiggle data
    // refuse by name; the stage is never dropped.
    let mut bad = draw.clone();
    bad.jiggle_offsets = Some(vec![[0.01, 0.0, 0.0, 0.0]]);
    let err = backend
        .render_frame(&bad)
        .expect_err("offsets without jiggle data must refuse");
    assert!(
        err.to_string().contains("no jiggle"),
        "refusal names the cause: {err}"
    );
    drop(backend);

    // The stage's own simulation over a synthetic
    // anchor step (the dispatch gate drives the stage
    // with its artefact of record; the spring math
    // itself is gated in crate::jiggle's tests).
    let set = one_region_set(&character.model);
    let frames = 60;
    let anchors = vec![
        (0..frames)
            .map(|f| {
                if f < 10 {
                    V3::new(0.0, 0.0, 0.0)
                } else {
                    V3::new(0.05, 0.0, 0.0)
                }
            })
            .collect::<Vec<_>>(),
    ];
    let run = simulate(&set, &anchors, CLIP_FRAME_DT).expect("simulate");
    assert!(
        run.max_raw_offset_m > 0.01,
        "the spring actually moves (max raw {})",
        run.max_raw_offset_m
    );
    let peak_frame = run
        .offsets
        .iter()
        .enumerate()
        .max_by(|a, b| a.1[0].length().partial_cmp(&b.1[0].length()).unwrap())
        .map(|(f, _)| f)
        .expect("a peak frame");
    let peak = run.offsets[peak_frame][0].to_f32();
    assert!(
        peak[0].abs() > 0.005,
        "peak offset is centimetre-scale: {peak:?}"
    );

    let mut packed = scene.pack();
    packed.jiggle = Some(pack_jiggle(&character.model, &set).expect("pack"));
    let mut backend = VulkanBackend::new().expect("backend");
    backend
        .upload_scene(&packed, width, height)
        .expect("upload jiggle");

    // Zero offsets: the dispatch runs at zero
    // displacement; twin-identical.
    let mut draw_zero = scene.draw_frame();
    draw_zero.jiggle_offsets = Some(vec![[0.0, 0.0, 0.0, 0.0]]);
    let z1 = backend.render_frame(&draw_zero).expect("render zero");
    let z2 = backend.render_frame(&draw_zero).expect("render zero twin");
    assert_eq!(sha256_hex(&z1.rgba), sha256_hex(&z2.rgba), "zero twin-run");

    // The peak spring offset moves the frame against
    // both controls, twin-identical.
    let mut draw_peak = scene.draw_frame();
    draw_peak.jiggle_offsets = Some(vec![[peak[0], peak[1], peak[2], 0.0]]);
    let b1 = backend.render_frame(&draw_peak).expect("render peak");
    let b2 = backend.render_frame(&draw_peak).expect("render peak twin");
    assert_eq!(sha256_hex(&b1.rgba), sha256_hex(&b2.rgba), "peak twin-run");
    assert_ne!(
        sha256_hex(&b1.rgba),
        sha256_hex(&z1.rgba),
        "the spring offset changes the frame vs zero offsets"
    );
    assert_ne!(
        sha256_hex(&b1.rgba),
        sha256_hex(&a1.rgba),
        "the spring offset changes the frame vs the pre-stage path"
    );
}
