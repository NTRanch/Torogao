//! envpkg proving (reconciliation, 2026-12-10): the
//! package route end to end on committed fixtures — a
//! hand-written legacy (`env-set/1`) blosm-shape package
//! and its `env-set/2` twin. The Fold 9 special gate (b)
//! shape in miniature: verify, survey, convert, and load
//! the converted document through `load_env_scene`.

use std::path::PathBuf;

use torogao_render3d::envpkg::{load_env_package, survey_document, survey_scene};
use torogao_render3d::envset::load_env_scene;

fn fixture(kind: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/envpkg")
        .join(kind)
}

/// The legacy fixture's pieces.json SHA-256, pinned —
/// the manifest cites it and the loader must agree.
const LEGACY_PIECES_SHA256: &str =
    "a20e8f9831d08d274363655a196a37dc0c689ec8a281bb911b5445760e8f88e2";

#[test]
fn legacy_package_loads_and_verifies() {
    let pkg = load_env_package(&fixture("legacy")).expect("legacy package verifies");
    assert_eq!(pkg.env_id, "fixture.tiny-block");
    assert_eq!(pkg.pieces.len(), 2);
    assert_eq!(pkg.pieces_sha256, LEGACY_PIECES_SHA256);
    assert_eq!(pkg.manifest_sha256.len(), 64);
    assert_eq!(pkg.pieces[0].name, "building/1");
    assert_eq!(pkg.pieces[0].anchors.len(), 2);
    assert_eq!(pkg.pieces[1].layer, "terrain");
    assert_eq!(pkg.pieces[1].height_offset, 2.5);
}

#[test]
fn v2_package_loads_and_verifies() {
    let pkg = load_env_package(&fixture("v2")).expect("v2 package verifies");
    assert_eq!(pkg.env_id, "fixture.tiny-block");
    assert_eq!(pkg.pieces.len(), 2);
}

#[test]
fn tampered_package_refuses_by_name() {
    let src = fixture("legacy");
    let dir = std::env::temp_dir().join(format!("envpkg-tamper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    for name in ["manifest.json", "pieces.json"] {
        std::fs::copy(src.join(name), dir.join(name)).expect("copy fixture");
    }
    // Flip the terrain height after hashing: the bytes no
    // longer match the manifest's citation.
    let pieces_path = dir.join("pieces.json");
    let text = std::fs::read_to_string(&pieces_path).expect("read copy");
    std::fs::write(&pieces_path, text.replace("2.5", "9.5")).expect("tamper");
    let err = load_env_package(&dir).expect_err("tampered package refuses");
    assert!(
        err.to_string()
            .contains("does not match the manifest's cited"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn survey_scene_covers_the_geometry() {
    let pkg = load_env_package(&fixture("legacy")).expect("verifies");
    let scene = survey_scene(&pkg).expect("survey builds");
    assert_eq!(scene.scene.pieces.len(), 2);
    // Building: 6 quad faces -> 12 triangles -> 36 corners.
    assert_eq!(scene.scene.pieces[0].positions.len(), 36);
    // Terrain: 2 triangles -> 6 corners.
    assert_eq!(scene.scene.pieces[1].positions.len(), 6);
    // Bounds centre TM (5, 4, 3) -> glTF (5, 3, -4): in
    // camera space it must sit in front, inside the
    // frustum tangents.
    let cam = scene
        .scene
        .view
        .transform_point(torogao_render3d::math::V3::new(5.0, 3.0, -4.0));
    assert!(cam.z < 0.0, "centre in front: {cam:?}");
    assert!(cam.x.abs() <= -cam.z * scene.scene.tan_half_x + 1e-9);
    assert!(cam.y.abs() <= -cam.z * scene.scene.tan_half_y + 1e-9);
    // The authored data rides the scene.
    assert_eq!(scene.geometry_pieces.len(), 2);
}

#[test]
fn converted_document_round_trips_through_the_scene_loader() {
    let pkg = load_env_package(&fixture("legacy")).expect("verifies");
    let a = survey_document(&pkg).expect("bakes");
    let b = survey_document(&pkg).expect("bakes again");
    assert_eq!(a, b, "twin conversion must be byte-identical");
    let env = load_env_scene(a.as_bytes()).expect("converted document loads");
    assert_eq!(env.env_id, "fixture.tiny-block");
    assert_eq!(env.scene.pieces.len(), 2);
    assert_eq!(env.geometry_pieces.len(), 2);
}

#[test]
fn fixture_pieces_fed_to_the_scene_loader_get_the_typed_error() {
    // The Fold 9 gate's exact move, on the fixture: the
    // refusal must name the package profile and the
    // remedy, never the bare unknown-field error.
    let bytes = std::fs::read(fixture("legacy").join("pieces.json")).expect("read fixture");
    let err = load_env_scene(&bytes).expect_err("package as document refuses");
    let msg = err.to_string();
    assert!(msg.contains("geometry package"), "{msg}");
    assert!(!msg.contains("unknown field"), "{msg}");
}
