//! Gate tests for the TRS cache-texture playback leg
//! (Lane F5): the viewer samples the trial fixture's bake
//! end to end, FK reconstruction against the clip's own
//! evaluation stays inside the 1 mm playback tolerance, and
//! the planted controls trip — an altered clip is refused
//! by name, a tampered texel blows the FK gate, and a wrong
//! manifest/texture pairing is refused at load.
//!
//! Fixtures resolve from the VAT trial seat on primo; a
//! missing fixture skips its test with a printed reason
//! (the same pattern as `gates.rs`).

use std::path::PathBuf;

use torogao_trial_ui::vat::{VatSession, verify_fk};

fn fixture_dir() -> PathBuf {
    std::env::var("VAT_FIXTURE_DIR").map_or_else(
        |_| PathBuf::from("/home/phaedrus/.local/share/pax/trial-vat-20261206"),
        PathBuf::from,
    )
}

struct Fixture {
    manifest: Vec<u8>,
    texture: Vec<u8>,
    rig: Vec<u8>,
    clip: Vec<u8>,
}

fn load_fixture() -> Option<Fixture> {
    let dir = fixture_dir();
    let manifest = std::fs::read(dir.join("out/bake1.manifest.json")).ok()?;
    let texture = std::fs::read(dir.join("out/bake1.vat.bin")).ok()?;
    let rig = std::fs::read(dir.join("fixture/rig_extended.json")).ok()?;
    let clip = std::fs::read(dir.join("fixture/clip.json")).ok()?;
    Some(Fixture {
        manifest,
        texture,
        rig,
        clip,
    })
}

#[test]
fn vat_playback_sweeps_all_frames() {
    let Some(fx) = load_fixture() else {
        eprintln!("SKIP vat playback: trial fixture not present");
        return;
    };
    let session = VatSession::load(&fx.manifest, &fx.texture).expect("bake loads");
    assert_eq!(session.frames(), 648);
    assert_eq!(session.rotation_joints().len(), 158);
    assert_eq!(session.parameters().len(), 15);
    // Playback: every frame sampled, every pose complete.
    for frame in 0..session.frames() {
        let pose = session.sample(frame as i64);
        assert_eq!(pose.rotations.len(), 158, "frame {frame} rotations");
        assert_eq!(pose.parameters.len(), 15, "frame {frame} parameters");
        for q in &pose.rotations {
            let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
            assert!((norm - 1.0).abs() < 1e-9, "frame {frame} quat is unit");
        }
    }
}

#[test]
fn vat_fk_reconstruction_within_tolerance() {
    let Some(fx) = load_fixture() else {
        eprintln!("SKIP vat FK: trial fixture not present");
        return;
    };
    let session = VatSession::load(&fx.manifest, &fx.texture).expect("bake loads");
    let report = verify_fk(&session, &fx.rig, &fx.clip).expect("verify runs");
    assert_eq!(report.frames, 648);
    assert_eq!(report.joints_compared, 158);
    assert_eq!(report.samples, 158 * 648);
    assert!(
        report.max_err_m <= 0.001,
        "FK reconstruction max {} m exceeds the 1 mm tolerance",
        report.max_err_m
    );
}

#[test]
fn vat_planted_clip_refused_by_name() {
    let Some(fx) = load_fixture() else {
        eprintln!("SKIP vat planted clip: trial fixture not present");
        return;
    };
    let session = VatSession::load(&fx.manifest, &fx.texture).expect("bake loads");
    // Plant: change one key value in the clip document. The
    // manifest hash check must refuse the altered clip by
    // name before any sampling happens.
    let mut doc: serde_json::Value = serde_json::from_slice(&fx.clip).expect("clip parses");
    doc["channels"][0]["keys"][0]["value"][0] = serde_json::json!(0.5);
    let altered = serde_json::to_vec(&doc).expect("serialize altered clip");
    let err = verify_fk(&session, &fx.rig, &altered).expect_err("altered clip must refuse");
    assert!(
        err.to_string()
            .contains("MANIFEST_CLIP_HASH: REFUSE clip sha256"),
        "refusal is the trial shape, by name: {err}"
    );
}

#[test]
fn vat_tampered_texel_blows_the_fk_gate() {
    let Some(fx) = load_fixture() else {
        eprintln!("SKIP vat texel tamper: trial fixture not present");
        return;
    };
    // Tamper one rotation texel (a body joint, mid-clip):
    // zeroing its channels decodes to a quaternion ~90+
    // degrees off, which FK must amplify past tolerance.
    let joints: Vec<String> = {
        let session = VatSession::load(&fx.manifest, &fx.texture).expect("bake loads");
        session.rotation_joints().to_vec()
    };
    let row = joints
        .iter()
        .position(|n| n == "mixamorig:LeftArm")
        .expect("LeftArm row exists");
    let frame = 100_usize;
    let offset = (row * 648 + frame) * 8;
    let mut texture = fx.texture.clone();
    for byte in &mut texture[offset..offset + 8] {
        *byte = 0;
    }
    // Arm 1: the tamper against the original manifest is a
    // pairing refusal at load (hash mismatch).
    let err = VatSession::load(&fx.manifest, &texture).expect_err("tamper must refuse pairing");
    assert!(
        err.to_string().contains("MANIFEST_TEXTURE_HASH: REFUSE"),
        "pairing refusal names the check: {err}"
    );
    // Arm 2: a self-consistent manifest for the tampered
    // texture (a corrupt bake that passes pairing) must be
    // caught by the FK gate itself.
    let mut manifest_doc: serde_json::Value =
        serde_json::from_slice(&fx.manifest).expect("manifest parses");
    manifest_doc["texture"]["bin_sha256"] =
        serde_json::json!(torogao_render3d::compare::sha256_hex(&texture));
    let manifest = serde_json::to_vec(&manifest_doc).expect("serialize manifest");
    let session = VatSession::load(&manifest, &texture).expect("self-consistent bake loads");
    let report = verify_fk(&session, &fx.rig, &fx.clip).expect("verify runs");
    assert!(
        report.max_err_m > 0.001,
        "tampered texel must blow the FK gate, max was {} m",
        report.max_err_m
    );
}

#[test]
fn vat_wrong_pairing_refused() {
    let Some(fx) = load_fixture() else {
        eprintln!("SKIP vat wrong pairing: trial fixture not present");
        return;
    };
    // The manifest paired with bytes that are not its
    // texture (here: the manifest's own bytes) refuses.
    let err = VatSession::load(&fx.manifest, &fx.manifest).expect_err("wrong pairing refuses");
    assert!(
        err.to_string().contains("MANIFEST_TEXTURE_HASH: REFUSE"),
        "refusal names the pairing check: {err}"
    );
}
