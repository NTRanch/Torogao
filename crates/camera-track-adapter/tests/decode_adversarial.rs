//! Adversarial tests: every malformed or out-of-scope input is
//! refused loudly, with its named code. Nothing is guessed,
//! repaired, or silently dropped.

use camera_track_adapter::dialect::decode_auto;

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn refusal(name: &str) -> &'static str {
    match decode_auto(&fixture(name), name) {
        Ok(_) => panic!("{name} must refuse, but it decoded"),
        Err(e) => e.code,
    }
}

#[test]
fn truncated_matrix_refuses() {
    let code = refusal("adv_truncated.py");
    assert_eq!(code, "ADAPT-MATRIX-TRUNCATED");
}

#[test]
fn missing_interior_frame_refuses() {
    let code = refusal("adv_missing_frame.py");
    assert_eq!(code, "ADAPT-FRAME-MISSING");
}

#[test]
fn non_monotonic_frames_refuse() {
    let code = refusal("adv_nonmonotonic.py");
    assert_eq!(code, "ADAPT-FRAME-ORDER");
}

#[test]
fn duplicate_frame_refuses() {
    let code = refusal("adv_duplicate_frame.py");
    assert_eq!(code, "ADAPT-FRAME-DUPLICATE");
}

#[test]
fn angle_unit_variant_refuses() {
    let code = refusal("adv_angle.py");
    assert_eq!(code, "ADAPT-UNIT-ANGLE");
}

#[test]
fn nan_lens_refuses() {
    let code = refusal("adv_nan.py");
    assert_eq!(code, "ADAPT-NUMBER-NONFINITE");
}

#[test]
fn frame_without_matrix_refuses() {
    let code = refusal("adv_no_matrix.py");
    assert_eq!(code, "ADAPT-FRAME-INCOMPLETE");
}

#[test]
fn legacy_dialect_is_recognised_and_refused() {
    // The head of a genuine 2008 pre-2.5 export (cammotion.py).
    let code = refusal("legacy_head.py");
    assert_eq!(code, "ADAPT-DIALECT-LEGACY-VOODOO");
}

#[test]
fn unknown_text_refuses() {
    let err =
        decode_auto("definitely not a track export\n", "x").expect_err("unknown text must refuse");
    assert_eq!(err.code, "ADAPT-DIALECT-UNKNOWN");
    let err = decode_auto("", "x").expect_err("empty text must refuse");
    assert_eq!(err.code, "ADAPT-DIALECT-UNKNOWN");
}
