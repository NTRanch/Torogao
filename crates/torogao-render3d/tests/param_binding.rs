//! G-3 param-binding battery: the Solenne hand-off's 17
//! unbound clip parameters, bound and proven at the binding
//! layer (the rendered-scene proof lives in the lane record;
//! this battery proves the binding table and the evaluator's
//! determinism and refusals).

use std::collections::BTreeMap;

use torogao_render3d::param_binding::{
    evaluate, require_bound, BindingKind, FrameDrive, LEGACY_FAC_PARAMS, PARAM_BINDINGS,
};

/// The 17, named from the Solenne x Sable record's hand-off
/// (22-param MoonDeep grammar minus the 5 with a `Fac_` target).
const UNBOUND_17: [&str; 17] = [
    "pupil_dilate",
    "pupil_shape",
    "eye_gloss",
    "tear_sheen",
    "blush_intensity",
    "blush_spread",
    "skin_flush",
    "skin_sheen",
    "breath_rate",
    "breath_depth",
    "tremble_amp",
    "arch",
    "tense",
    "recoil",
    "settle",
    "breath_wave",
    "tremble_wave",
];

fn params(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[test]
fn all_22_params_are_bound_and_the_17_are_named() {
    assert_eq!(PARAM_BINDINGS.len(), 22, "the grammar carries 22 parameters");
    for legacy in LEGACY_FAC_PARAMS {
        assert!(
            PARAM_BINDINGS.iter().any(|b| b.param == legacy),
            "legacy param {legacy} missing from the table"
        );
    }
    for name in UNBOUND_17 {
        assert!(
            PARAM_BINDINGS.iter().any(|b| b.param == name),
            "hand-off param {name} is still unbound"
        );
    }
    // No duplicates, no empty targets.
    let mut seen = std::collections::BTreeSet::new();
    for b in PARAM_BINDINGS {
        assert!(seen.insert(b.param), "duplicate binding for {}", b.param);
        assert!(!b.target.is_empty(), "binding {} has no target", b.param);
    }
}

#[test]
fn every_binding_kind_is_exercised_by_the_table() {
    for kind in [
        BindingKind::Morph,
        BindingKind::MorphInverse,
        BindingKind::Material,
        BindingKind::BoneOffset,
        BindingKind::RootOffset,
        BindingKind::Derived,
        BindingKind::CanonHeld,
    ] {
        assert!(
            PARAM_BINDINGS.iter().any(|b| b.kind == kind),
            "no binding of kind {kind:?}"
        );
    }
}

#[test]
fn unbound_parameter_is_refused_by_name() {
    let p = params(&[("not_a_param", 1.0)]);
    let err = require_bound(&p).expect_err("unknown param must refuse");
    assert!(err.to_string().contains("not_a_param"), "refusal names it: {err}");
    assert!(evaluate(&p, 0, 24).is_err());
}

#[test]
fn pupil_dilate_drives_the_pupil_morph_negatively() {
    // Planted control: dilation is the pupil morph's inverse.
    let drive = evaluate(&params(&[("pupil_dilate", 650.0)]), 0, 24).unwrap();
    assert_eq!(drive.morphs["Fac_Pupil_Shrink"], -0.65);
    let shrunk = evaluate(&params(&[("pupil_dilate", -0.0)]), 0, 24).unwrap();
    assert_eq!(shrunk.morphs["Fac_Pupil_Shrink"], 0.0);
}

#[test]
fn pupil_shape_is_bound_but_canon_held_for_solenne() {
    let drive = evaluate(&params(&[("pupil_shape", 500.0)]), 0, 24).unwrap();
    assert_eq!(drive.held["pupil_shape"], 500.0, "held value is reported");
    assert!(
        !drive.morphs.contains_key("Fac_Pupil_Heart"),
        "a held parameter never reaches a morph"
    );
}

#[test]
fn material_family_lands_on_named_uniforms() {
    let drive = evaluate(
        &params(&[
            ("blush_intensity", 800.0),
            ("skin_flush", 300.0),
            ("eye_gloss", 1000.0),
            ("tear_sheen", 250.0),
            ("skin_sheen", 100.0),
            ("blush_spread", 400.0),
        ]),
        0,
        24,
    )
    .unwrap();
    assert_eq!(drive.material["blush"], 0.8);
    assert_eq!(drive.material["flush"], 0.3);
    assert_eq!(drive.material["eye_gloss"], 1.0);
    assert_eq!(drive.material["tear_sheen"], 0.25);
    assert_eq!(drive.material["skin_sheen"], 0.1);
    assert_eq!(drive.material["blush_spread"], 0.4);
}

#[test]
fn body_register_offsets_have_the_authored_signs() {
    // Planted controls: settle lowers the root, recoil moves
    // it back, arch extends the spine (negative X here),
    // tense raises both shoulders symmetrically.
    let drive = evaluate(
        &params(&[
            ("settle", 500.0),
            ("recoil", 400.0),
            ("arch", 420.0),
            ("tense", 380.0),
        ]),
        0,
        24,
    )
    .unwrap();
    assert!(drive.root_offset[1] < 0.0, "settle lowers: {:?}", drive.root_offset);
    assert!(drive.root_offset[2] < 0.0, "recoil moves back: {:?}", drive.root_offset);
    assert!(drive.bones["mixamorig:Spine"][0] < 0.0, "arch extends the spine");
    assert_eq!(
        drive.bones["mixamorig:LeftShoulder"], drive.bones["mixamorig:RightShoulder"],
        "tense is symmetric"
    );
    assert!(drive.bones["mixamorig:LeftShoulder"][0] > 0.0);
}

#[test]
fn breath_synthesis_is_periodic_and_depth_scaled() {
    // breath_rate 120 = 12 breaths/min = one cycle per 5 s =
    // 120 frames at 24 fps. The wave at frame 0 and frame 120
    // must agree; at the quarter cycle it must peak at depth.
    let p = params(&[("breath_rate", 120.0), ("breath_depth", 400.0)]);
    let w = |f: i64| evaluate(&p, f, 24).unwrap().bones["mixamorig:Spine2"][0];
    assert!((w(0) - w(120)).abs() < 1e-12, "period closes: {} vs {}", w(0), w(120));
    assert!((w(30) - 0.4 * 0.06).abs() < 1e-9, "quarter cycle peaks at depth: {}", w(30));
    // An authored breath_wave wins over the synthesis.
    let authored = params(&[("breath_wave", -500.0), ("breath_depth", 400.0)]);
    let drive = evaluate(&authored, 30, 24).unwrap();
    assert_eq!(drive.bones["mixamorig:Spine2"][0], -0.5 * 0.06);
}

#[test]
fn twin_run_is_byte_identical_over_a_full_timeline() {
    // D-1397 twin criterion at the evaluation layer: two
    // independent evaluations of 240 frames serialize to the
    // same bytes (and therefore the same SHA-256).
    let timeline = |frame: i64| -> FrameDrive {
        let ramp = (frame as f64 / 239.0).clamp(0.0, 1.0);
        evaluate(
            &params(&[
                ("blush_intensity", 800.0 * ramp),
                ("pupil_dilate", 650.0 * ramp),
                ("breath_rate", 120.0),
                ("breath_depth", 300.0 + 300.0 * ramp),
                ("tense", 380.0 * (1.0 - ramp)),
                ("settle", 500.0 * ramp),
                ("arch", 420.0 * ramp),
                ("tremble_amp", 200.0 * (1.0 - ramp)),
            ]),
            frame,
            24,
        )
        .unwrap()
    };
    let run = | | -> String {
        (0..240)
            .map(|f| format!("{:?}", timeline(f)))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(run(), run(), "twin runs must be byte-identical");
}
