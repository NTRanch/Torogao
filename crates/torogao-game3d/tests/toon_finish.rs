//! E4 gate (host side): the game3d material `toon` binding —
//! parse, registry validation, fail-closed refusals, and the
//! legacy default. The rendered-sequence gate lives in the
//! slice bin (`game3d-slice --render-toon`, Vulkan); this
//! file covers the data contract that feeds it.

use serde_json::json;
use torogao_game3d::spec::Material;

fn mat(v: serde_json::Value) -> Result<Material, torogao_game3d::Game3dError> {
    Material::parse(&v, "test-scene")
}

#[test]
fn toon_binding_parses_in_the_envset_shape() {
    let m = mat(json!({
        "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
        "toon": {"material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0}
    }))
    .expect("bound material parses");
    let t = m.toon.expect("binding present");
    assert_eq!(t.material_id, 3);
    assert_eq!(t.ao, 0.92);
    assert_eq!(t.spec, 0.0);
    assert_eq!(t.metal, 0.0);
}

#[test]
fn absent_toon_is_the_legacy_default() {
    let m =
        mat(json!({"albedo": [0.5, 0.3, 0.25], "roughness": 0.9})).expect("plain material parses");
    assert_eq!(m.toon, None);
    let m = mat(json!({"albedo": [0.5, 0.3, 0.25], "roughness": 0.9, "toon": null}))
        .expect("null toon parses as absent");
    assert_eq!(m.toon, None);
}

#[test]
fn outline_fields_parse_and_default_to_no_outline() {
    // P4: a binding authored before the outline fields
    // existed means no outline (width 0, black ink).
    let m = mat(json!({
        "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
        "toon": {"material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0}
    }))
    .expect("pre-P4 binding parses");
    let t = m.toon.expect("binding present");
    assert_eq!(t.outline_width, 0.0);
    assert_eq!(t.outline_color, [0.0; 3]);
    // And the authored form round-trips.
    let m = mat(json!({
        "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
        "toon": {"material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0,
                 "outline_width": 0.02, "outline_color": [0.02, 0.02, 0.03]}
    }))
    .expect("outline binding parses");
    let t = m.toon.expect("binding present");
    assert_eq!(t.outline_width, 0.02);
    assert_eq!(t.outline_color, [0.02, 0.02, 0.03]);
}

#[test]
fn outline_fields_fail_closed() {
    // Width outside the character contract's 0..=0.05 m.
    for w in [-0.001, 0.051, 0.5] {
        let r = mat(json!({
            "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
            "toon": {"material_id": 3, "ao": 0.9, "spec": 0.0, "metal": 0.0,
                     "outline_width": w}
        }));
        assert!(r.is_err(), "outline_width {w} must refuse");
    }
    // Ink channels outside [0, 1].
    for c in [[1.5, 0.0, 0.0], [0.0, -0.1, 0.0], [0.0, 0.0, 2.0]] {
        let r = mat(json!({
            "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
            "toon": {"material_id": 3, "ao": 0.9, "spec": 0.0, "metal": 0.0,
                     "outline_width": 0.02, "outline_color": c}
        }));
        assert!(r.is_err(), "outline_color {c:?} must refuse");
    }
    // The boundary values themselves are legal.
    let m = mat(json!({
        "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
        "toon": {"material_id": 3, "ao": 0.9, "spec": 0.0, "metal": 0.0,
                 "outline_width": 0.05, "outline_color": [1.0, 1.0, 1.0]}
    }));
    assert!(m.is_ok(), "boundary outline values must parse");
}

#[test]
fn toon_binding_fails_closed() {
    // Character-only ramp rows (face 1, hair 2) refuse for set pieces.
    for id in [1u64, 2, 16, 300] {
        let r = mat(json!({
            "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
            "toon": {"material_id": id, "ao": 0.9, "spec": 0.0, "metal": 0.0}
        }));
        assert!(r.is_err(), "material_id {id} must refuse");
    }
    // Constants outside [0, 1] refuse.
    for (field, value) in [("ao", 1.5), ("spec", -0.1), ("metal", 2.0)] {
        let mut toon = json!({"material_id": 3, "ao": 0.9, "spec": 0.0, "metal": 0.0});
        toon[field] = json!(value);
        let r = mat(json!({
            "albedo": [0.5, 0.3, 0.25], "roughness": 0.9, "toon": toon
        }));
        assert!(r.is_err(), "{field}={value} must refuse");
    }
    // Unknown keys inside the binding refuse (closed field set).
    let r = mat(json!({
        "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
        "toon": {"material_id": 3, "ao": 0.9, "spec": 0.0, "metal": 0.0, "extra": 1}
    }));
    assert!(r.is_err(), "unknown toon key must refuse");
    // A missing constant refuses.
    let r = mat(json!({
        "albedo": [0.5, 0.3, 0.25], "roughness": 0.9,
        "toon": {"material_id": 3, "ao": 0.9, "spec": 0.0}
    }));
    assert!(r.is_err(), "missing metal must refuse");
}
