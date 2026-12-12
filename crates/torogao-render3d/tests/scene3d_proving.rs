//! Proving tests for scene-3d/1 (Phase 1): the committed
//! fixture scene — an interior room, one staged cast
//! character, a practical rig (point + spot + the
//! directional pair), named cameras — exercised at load
//! level in the normal battery, and at render level in
//! the ignored twin-run gate (the proving.rs idiom: GPU
//! tests are `#[ignore]`d and run explicitly).
//!
//! Run the render gate with:
//!   cargo test -p torogao-render3d --test scene3d_proving -- --ignored

use std::path::PathBuf;

use torogao_render3d::backend::RenderBackend;
use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::compare::sha256_hex;
use torogao_render3d::scene3d::load_scene3d;
use torogao_render3d::setscene::LocalLightKind;

fn fixture() -> (Vec<u8>, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("scene3d");
    let bytes = std::fs::read(dir.join("lounge.scene3d.json")).expect("fixture document reads");
    (bytes, dir)
}

#[test]
fn fixture_scene_loads_and_stages() {
    let (bytes, dir) = fixture();
    let scene = load_scene3d(&bytes, &dir).expect("fixture scene loads");
    assert_eq!(scene.scene_id, "fixture.lounge");
    assert_eq!(scene.active_camera, "main");
    assert_eq!(scene.cameras.len(), 2, "two named cameras");
    // The room: floor, ceiling, three walls, couch x2,
    // table x2, lamp stand + shade, screen.
    assert_eq!(scene.scene.pieces.len(), 12, "fixture piece count");
    // The practical rig: one point + one spot beside the
    // directional pair.
    assert_eq!(scene.scene.local_lights.len(), 2);
    assert_eq!(scene.scene.local_lights[0].kind, LocalLightKind::Point);
    assert_eq!(scene.scene.local_lights[1].kind, LocalLightKind::Spot);
    assert!(scene.scene.sun.energy > 0.0);
    // The staged character: present, skinned, posed.
    let character = scene.character.as_ref().expect("a character is staged");
    assert_eq!(character.node_id, "prima");
    assert!(!character.model.meshes.is_empty());
    assert_eq!(
        character.joint_matrices.len(),
        character.model.skin.joints.len(),
        "one joint matrix per skin joint"
    );
    // Her placement is the stage_mark anchor's world
    // transform: translation (0.35, 0, -0.55).
    let t = character.world.translation();
    assert!(
        (t.x - 0.35).abs() < 1e-9 && (t.z + 0.55).abs() < 1e-9,
        "got {t:?}"
    );
    // The pack carries the locals through the boundary.
    let packed = scene.pack();
    assert_eq!(packed.local_lights.len(), 2);
    assert_eq!(packed.set_pieces.len(), 12);
}

/// The proof-frame gate: render the fixture scene twice
/// through the Vulkan backend in this process and assert
/// byte-identical readbacks (the D-1397 twin-run
/// witness), plus a non-blank frame (the staged frame
/// must contain more than the clear colour).
#[test]
#[ignore = "needs a Vulkan adapter; run explicitly like proving.rs"]
fn fixture_renders_twin_identical() {
    let (bytes, dir) = fixture();
    let scene = load_scene3d(&bytes, &dir).expect("fixture scene loads");
    let packed = scene.pack();
    let draw = scene.draw_frame();
    let mut backend = VulkanBackend::new().expect("backend");
    backend
        .upload_scene(&packed, scene.render_width, scene.render_height)
        .expect("upload");
    let first = backend.render_frame(&draw).expect("first render");
    let second = backend.render_frame(&draw).expect("second render");
    assert_eq!(
        sha256_hex(&first.rgba),
        sha256_hex(&second.rgba),
        "twin-run hashes must be identical"
    );
    let distinct: std::collections::BTreeSet<&[u8]> = first.rgba.chunks_exact(4).collect();
    assert!(
        distinct.len() > 100,
        "the staged frame is not a flat clear: {} distinct pixels",
        distinct.len()
    );
}
