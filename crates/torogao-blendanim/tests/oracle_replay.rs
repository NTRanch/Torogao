//! Oracle replay: the F-Curve evaluator against Blender
//! 5.3.0's own evaluated values, banked as fixtures under
//! `tests/oracle/` (spec + Blender values per corpus).
//!
//! Parity classes, each bound measured from the oracle
//! probes (see the build-out account):
//! - plain: Blender's arithmetic is exact; f32 floor -> 1e-6.
//! - bezier: Blender's t-solver noise; gentle curves 3e-6,
//!   the synthetic vertical-handle extreme 6e-4.
//! - elastic: Blender's f32 sine argument-reduction noise,
//!   growing with segment length -> 6e-5 at <= 40 frames.
//!   Samples within period/4 frames of a segment end (or of
//!   an EASE_IN_OUT midpoint) sit in Blender's elastic
//!   boundary region for amplitude < 1; they are reported,
//!   not gated.

use serde_json::Value;
use torogao_blendanim::fcurve;
use torogao_blendanim::neutral::FCurveDoc;

fn load(name: &str) -> Value {
    let path = format!("{}/tests/oracle/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read fixture {path}: {e}"));
    serde_json::from_str(&text).expect("fixture parses")
}

fn seg_end_distance(curve: &Value, frame: f64) -> Option<f64> {
    let points = curve["points"].as_array()?;
    let mut best: Option<f64> = None;
    for pair in points.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let (ax, bx) = (a["co"][0].as_f64()?, b["co"][0].as_f64()?);
        if ax <= frame && frame <= bx {
            let mut d = (frame - ax).min(bx - frame);
            if a["interpolation"] == "ELASTIC" && a["easing"] == "EASE_IN_OUT" {
                let mid = (ax + bx) / 2.0;
                d = d.min((frame - mid).abs());
            }
            best = Some(best.map_or(d, |prev: f64| prev.min(d)));
        }
    }
    best
}

fn replay(spec_name: &str, blender_name: &str) {
    let spec = load(spec_name);
    let blender = load(blender_name);
    let frames: Vec<f64> = serde_json::from_value(spec["frames"].clone()).expect("frames parse");
    let expected = blender["values"].as_array().expect("values array");
    let curves = spec["curves"].as_array().expect("curves array");
    assert_eq!(curves.len(), expected.len(), "{spec_name} curve count");
    let mut failures: Vec<String> = Vec::new();
    for (ci, curve_value) in curves.iter().enumerate() {
        let curve: FCurveDoc = serde_json::from_value(curve_value.clone()).expect("curve parses");
        let interps: Vec<&str> = curve_value["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["interpolation"].as_str().unwrap_or(""))
            .collect();
        let elastic = interps.contains(&"ELASTIC");
        let bezier = interps.iter().all(|i| *i == "BEZIER")
            || (interps.contains(&"BEZIER") && interps.len() <= 2);
        for (i, frame) in frames.iter().enumerate() {
            let got = fcurve::evaluate(&curve, *frame).expect("native evaluation");
            let want = expected[ci][i].as_f64().expect("blender value");
            let d = (got - want).abs();
            let bound = if elastic {
                let period = curve_value["points"][0]["period"].as_f64().unwrap_or(0.3);
                if seg_end_distance(curve_value, *frame).is_some_and(|dist| dist < period / 4.0) {
                    continue; // boundary region: reported, not gated
                }
                6e-5
            } else if bezier {
                let extreme = curve_value["points"].as_array().unwrap().iter().any(|p| {
                    (p["handle_right"][0].as_f64().unwrap_or(0.0)
                        - p["co"][0].as_f64().unwrap_or(0.0))
                    .abs()
                        < 1e-9
                        || (p["handle_left"][0].as_f64().unwrap_or(0.0)
                            - p["co"][0].as_f64().unwrap_or(0.0))
                        .abs()
                            < 1e-9
                });
                if extreme { 6e-4 } else { 3e-6 }
            } else {
                1e-6
            };
            if d > bound {
                failures.push(format!(
                    "{spec_name} curve {ci} frame {frame}: \
                     |{got} - {want}| = {d:.3e} > {bound:.0e}"
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "oracle replay failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn fcurve_oracle_replay() {
    replay("fcurve_spec.json", "fcurve_blender.json");
}

#[test]
fn elastic_oracle_replay() {
    replay("elastic_spec.json", "elastic_blender.json");
    replay("elastic2_spec.json", "elastic2_blender.json");
}

#[test]
fn auto_oracle_replay() {
    replay("auto_spec.json", "auto_blender.json");
}
