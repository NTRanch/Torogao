//! Gates for the estate-rig/1 fold-in (SPEC §6): a
//! PLANTED synthetic layer set with known geometry ->
//! exact measurement assertions; layers -> rig -> own
//! validator -> driven renders at rest + planted poses
//! that differ where they must; double-run determinism;
//! round-trip byte-identity; planted bad rigs and
//! adversarial inputs refused by name, never a panic.

use crate::estate::{EstateModel, param};
use crate::estate_render::render_pose_png;
use crate::estate_rigger::{LayerImage, auto_rig, decode_layer, measure_layers, rect_layer};
use image::{Rgba, RgbaImage};
use std::collections::BTreeMap;

const W: u32 = 96;
const H: u32 = 96;

/// The planted layer set, 96x96. Known geometry:
/// - hair_back: rect (14,6) 68x50, dark brown
/// - body: rect (28,72) 40x20, blue
/// - face: rect (20,14) 56x68, skin — head span at the
///   eye row is x 20..76, half-width 28.5
/// - nose: rect (45,44) 6x10
/// - mouth: rect (38,62) 20x8, with a dark interior
///   rect (42,64) 12x4 near-black
/// - eye_R (character right, screen left): (28,34) 12x8
/// - eye_L (character left, screen right): (56,34) 12x8
/// - iris_R: (31,36) 6x5 inside eye_R; iris_L: (59,36)
/// - brow_R: (28,28) 12x3; brow_L: (56,28) 12x3
/// - hair_front: rect (16,4) 64x16, brown
fn planted_layers() -> Vec<LayerImage> {
    let skin = Rgba([240, 200, 170, 255]);
    let white = Rgba([250, 250, 250, 255]);
    let dark = Rgba([30, 20, 20, 255]);
    let mut mouth = rect_layer("mouth", W, H, (38, 62, 20, 8), Rgba([180, 80, 80, 255]));
    for y in 64..68 {
        for x in 42..54 {
            mouth.image.put_pixel(x, y, Rgba([10, 5, 5, 255]));
        }
    }
    vec![
        rect_layer("hair_back", W, H, (14, 6, 68, 50), Rgba([90, 60, 40, 255])),
        rect_layer("body", W, H, (28, 72, 40, 20), Rgba([60, 80, 160, 255])),
        rect_layer("face", W, H, (20, 14, 56, 68), skin),
        rect_layer("nose", W, H, (45, 44, 6, 10), Rgba([220, 170, 140, 255])),
        mouth,
        rect_layer("eye_R", W, H, (28, 34, 12, 8), white),
        rect_layer("eye_L", W, H, (56, 34, 12, 8), white),
        rect_layer("iris_R", W, H, (31, 36, 6, 5), dark),
        rect_layer("iris_L", W, H, (59, 36, 6, 5), dark),
        rect_layer("brow_R", W, H, (28, 28, 12, 3), dark),
        rect_layer("brow_L", W, H, (56, 28, 12, 3), dark),
        rect_layer(
            "hair_front",
            W,
            H,
            (16, 4, 64, 16),
            Rgba([110, 75, 45, 255]),
        ),
    ]
}

fn png_bytes(img: &RgbaImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[test]
fn measurements_are_exact_on_planted_geometry() {
    let layers = planted_layers();
    let report = measure_layers(&layers).expect("planted set measures");
    let face = report.get("face").unwrap();
    // Tight box (20,14,56,68); grown box 1px per side.
    assert_eq!(
        (face.tight.x, face.tight.y, face.tight.w, face.tight.h),
        (20, 14, 56, 68)
    );
    assert_eq!(
        (face.bbox.x, face.bbox.y, face.bbox.w, face.bbox.h),
        (19, 13, 58, 70)
    );
    assert_eq!(face.coverage, 56 * 68);
    assert_eq!(face.centroid, (47.5, 47.5));
    // Head half-width at the eye row: face spans
    // 20..=75, 56 px, half 28.
    assert_eq!(report.head_half_width, 28.0);
    let eye_l = report.get("eye_L").unwrap();
    assert_eq!(
        (eye_l.tight.x, eye_l.tight.y, eye_l.tight.w, eye_l.tight.h),
        (56, 34, 12, 8)
    );
    // Mouth dark interior: 12x4 inside a 20x8 (+growth)
    // box -> open fraction from the tight dark box over
    // the grown mouth box height (10).
    let mouth = report.mouth.as_ref().unwrap();
    let dark = mouth.dark_box.unwrap();
    assert_eq!((dark.x, dark.y, dark.w, dark.h), (42, 64, 12, 4));
    assert!(
        report.flags.is_empty(),
        "no flags on clean planted art: {:?}",
        report.flags
    );
    assert!(report.turn_shift_px > 0.0);
}

#[test]
fn layers_to_rig_to_render_end_to_end() {
    let layers = planted_layers();
    let model = auto_rig(&layers, "planted").expect("rig builds");
    crate::estate::validate(&model).expect("own validator passes");
    let rest = render_pose_png(&model, &BTreeMap::new()).expect("rest renders");
    let rest2 = render_pose_png(&model, &BTreeMap::new()).expect("rest re-renders");
    assert_eq!(rest, rest2, "re-render is byte-identical");
    let mouth_open: BTreeMap<String, f64> = [(param::MOUTH_OPEN_Y.to_string(), 1.0)]
        .into_iter()
        .collect();
    let open = render_pose_png(&model, &mouth_open).expect("mouth-open renders");
    assert_ne!(rest, open, "mouth-open pose must differ from rest");
    let blink: BTreeMap<String, f64> = [
        (param::EYE_L_OPEN.to_string(), 0.0),
        (param::EYE_R_OPEN.to_string(), 0.0),
    ]
    .into_iter()
    .collect();
    let blinked = render_pose_png(&model, &blink).expect("blink renders");
    assert_ne!(rest, blinked, "blink pose must differ from rest");
    let turn: BTreeMap<String, f64> = [(param::ANGLE_X.to_string(), 30.0)].into_iter().collect();
    let turned = render_pose_png(&model, &turn).expect("turn renders");
    assert_ne!(rest, turned, "turn pose must differ from rest");
    // Expression poses resolve and render.
    let smile = crate::estate::expression_pose(&model, "smile").expect("smile pose");
    assert!(render_pose_png(&model, &smile).is_ok());
    // Probe gate at rest: no degenerate triangles in the
    // posed geometry (the fold check the MCP probe runs).
    let values = crate::estate::pose_values(&model, &std::collections::BTreeMap::new()).unwrap();
    for part in crate::estate_render::pose_geometry(&model, &values).unwrap() {
        for tri in part.indices.chunks_exact(3) {
            let p: Vec<(f64, f64)> = tri
                .iter()
                .map(|&i| {
                    (
                        part.vertices[2 * i as usize],
                        part.vertices[2 * i as usize + 1],
                    )
                })
                .collect();
            let area = ((p[1].0 - p[0].0) * (p[2].1 - p[0].1)
                - (p[2].0 - p[0].0) * (p[1].1 - p[0].1))
                .abs()
                / 2.0;
            assert!(area > 1e-9, "degenerate triangle in {} at rest", part.id);
        }
    }
}

#[test]
fn double_run_determinism_and_round_trip() {
    let layers = planted_layers();
    let a = auto_rig(&layers, "planted")
        .expect("rig a")
        .write()
        .expect("write a");
    let b = auto_rig(&layers, "planted")
        .expect("rig b")
        .write()
        .expect("write b");
    assert_eq!(a, b, "same layer set -> byte-identical model JSON");
    let back = EstateModel::parse(&a).expect("read back");
    let again = back.write().expect("write again");
    assert_eq!(
        a, again,
        "author -> write -> read -> write is byte-identical"
    );
}

#[test]
fn planted_bad_rigs_are_refused_by_name() {
    let layers = planted_layers();
    let good = auto_rig(&layers, "planted").expect("rig builds");
    let text = good.write().unwrap();
    let mutate = |f: &dyn Fn(&mut serde_json::Value)| -> String {
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        f(&mut v);
        EstateModel::parse(&v.to_string()).expect_err("must refuse")
    };
    // Undeclared parameter in a binding.
    let e = mutate(&|v| {
        v["parts"][0]["bindings"] = serde_json::json!([
            {"parameter": "ParamNope", "channel": "rotate", "from": 0, "to": 1}
        ]);
    });
    assert!(e.contains("undeclared parameter 'ParamNope'"), "{e}");
    // Keyform value out of the parameter's range.
    let e = mutate(&|v| {
        // Find the eye part's blink warp and push its
        // keyform value past ParamEyeLOpen's max (1).
        for part in v["parts"].as_array_mut().unwrap() {
            if part["id"] == "eye_L" {
                part["warps"][0]["keyforms"][1]["value"] = serde_json::json!(2.0);
            }
        }
    });
    assert!(e.contains("out of range"), "{e}");
    // Warp grid written bottom-row-first.
    let e = mutate(&|v| {
        for d in v["deformers"].as_array_mut().unwrap() {
            if d["id"] == "headWarp" {
                let pts = d["grid"]["points"].as_array().unwrap().clone();
                let stride = 6; // (cols+1)*2 numbers per row
                let mut flipped = Vec::new();
                for r in (0..3).rev() {
                    flipped.extend_from_slice(&pts[r * stride..(r + 1) * stride]);
                }
                d["grid"]["points"] = serde_json::Value::Array(flipped);
            }
        }
    });
    assert!(
        e.contains("bottom-row-first") || e.contains("strictly decrease"),
        "{e}"
    );
    // Warp under warp.
    let e = mutate(&|v| {
        v["deformers"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "kind": "warp", "id": "warp2", "parent": "headWarp",
                "grid": {"cols": 1, "rows": 1, "points": [0, 10, 10, 10, 0, 0, 10, 0]}
            }));
    });
    assert!(
        e.contains("warp-under-warp") || e.contains("never another warp"),
        "{e}"
    );
    // Clip mask without a mesh.
    let e = mutate(&|v| {
        for part in v["parts"].as_array_mut().unwrap() {
            if part["id"] == "eye_L" {
                part.as_object_mut().unwrap().remove("mesh");
            }
        }
    });
    assert!(
        e.contains("carries no mesh") || e.contains("must carry a mesh"),
        "{e}"
    );
    // Physics input == output.
    let e = mutate(&|v| {
        v["physics"][0]["input"]["parameter"] = serde_json::json!(param::HAIR_SWAY_X);
    });
    assert!(e.contains("must not equal its output"), "{e}");
}

#[test]
fn adversarial_inputs_are_refused_by_name() {
    // Corrupt PNG bytes.
    let e = decode_layer("face", b"this is not a png").expect_err("must refuse");
    assert!(e.contains("corrupt"), "{e}");
    // Empty layer set.
    let e = measure_layers(&[]).expect_err("must refuse");
    assert!(e.contains("empty layer set"), "{e}");
    // Zero-alpha layer (the nose, emptied).
    let layers: Vec<LayerImage> = planted_layers()
        .into_iter()
        .map(|l| {
            if l.role == "nose" {
                LayerImage {
                    role: "nose".into(),
                    image: RgbaImage::new(W, H),
                }
            } else {
                l
            }
        })
        .collect();
    let e = measure_layers(&layers).expect_err("must refuse");
    assert!(e.contains("empty layer"), "{e}");
    // Missing required role.
    let layers: Vec<LayerImage> = planted_layers()
        .into_iter()
        .filter(|l| l.role != "face")
        .collect();
    let e = measure_layers(&layers).expect_err("must refuse");
    assert!(e.contains("missing required role 'face'"), "{e}");
    // Mixed lip set.
    let mut layers = planted_layers();
    layers.push(rect_layer(
        "mouth_inner",
        W,
        H,
        (40, 63, 16, 6),
        Rgba([120, 40, 40, 255]),
    ));
    let e = measure_layers(&layers).expect_err("must refuse");
    assert!(e.contains("lip set"), "{e}");
    // Malformed JSON.
    let e = EstateModel::parse("{not json").expect_err("must refuse");
    assert!(e.contains("malformed JSON"), "{e}");
    // Wrong format marker.
    let good = auto_rig(&planted_layers(), "planted")
        .unwrap()
        .write()
        .unwrap();
    let wrong = good.replace("estate-rig/1", "iki/1");
    let e = EstateModel::parse(&wrong).expect_err("must refuse");
    assert!(e.contains("format"), "{e}");
    // Decoded-layer round trip through PNG bytes works.
    let face = planted_layers()
        .into_iter()
        .find(|l| l.role == "face")
        .unwrap();
    let back = decode_layer("face", &png_bytes(&face.image)).expect("png round trip");
    assert_eq!(back.image.dimensions(), (W, H));
}
