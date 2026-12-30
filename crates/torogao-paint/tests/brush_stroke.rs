//! Grill Build 5 gates for the natural-media stroke op:
//! half validation, half adversarial (estate test split).
//!
//! Density tolerance, stated BEFORE measurement (gate 3
//! of the p5.brush grill): the mean ink of one stroke
//! rendered at pixel densities 1, 2 and 3 must agree
//! within 5% relative deviation. The measured numbers
//! are printed by `density_invariance_within_stated_tolerance`.

use torogao_paint::brush::{
    BrushParams, BrushType, PathPiece, PressureModel, StrokeSpec, render_stroke, standard_brush,
    validate_spec, walk_steps,
};
use torogao_paint::hatch::{HatchFillRule, HatchParams, hatch_pieces};
use torogao_paint::layer::{Layer, LayerId};
use torogao_paint::ops::Op;
use torogao_paint::{Document, load_document, save_document};

fn pen_line() -> StrokeSpec {
    StrokeSpec {
        pieces: vec![PathPiece::Line {
            from: [20.0, 60.0],
            to: [180.0, 60.0],
            pressure_start: 1.0,
            pressure_end: 1.0,
        }],
        brush: standard_brush("2B").expect("2B"),
        seed: 1234,
        color: [30, 30, 30, 255],
        transform: None,
    }
}

fn doc_with_stroke(spec: StrokeSpec) -> Document {
    let mut doc = Document::new_empty(256, 128).expect("doc");
    let layer = doc.add_layer("ink".to_string()).expect("layer");
    doc.apply_op(Op::BrushStroke {
        layer,
        spec: Box::new(spec),
    })
    .expect("apply");
    doc
}

// ---------- validation ----------

#[test]
fn stroke_op_renders_and_hashes() {
    let doc = doc_with_stroke(pen_line());
    let empty = Document::new_empty(256, 128).expect("doc");
    assert_ne!(doc.composite_hash(), empty.composite_hash());
}

#[test]
fn determinism_same_spec_two_documents_identical_hash() {
    let a = doc_with_stroke(pen_line());
    let b = doc_with_stroke(pen_line());
    assert_eq!(a.composite_hash(), b.composite_hash());
}

#[test]
fn replay_through_save_load_reproduces_the_hash() {
    let mut doc = doc_with_stroke(pen_line());
    let before = doc.composite_hash();
    let dir = std::env::temp_dir().join(format!("brush-replay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    save_document(&mut doc, &dir).expect("save");
    let loaded = load_document(&dir).expect("load");
    assert_eq!(loaded.composite_hash(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn density_invariance_within_stated_tolerance() {
    // Stated tolerance: 5% relative deviation of total
    // ink between densities.
    const TOLERANCE: f64 = 0.05;
    let spec = pen_line();
    let mut inks = Vec::new();
    for density in [1u32, 2, 3] {
        let mut layer = Layer::new(LayerId(1), "ink".to_string());
        let ink = render_stroke(&mut layer, &spec, 256, 128, density).expect("render");
        assert!(ink > 0.0);
        inks.push(ink);
    }
    let base = inks[0];
    for (density, ink) in inks.iter().enumerate() {
        let deviation = (ink - base).abs() / base;
        println!(
            "density {}: ink {:.2}, deviation {:.4}",
            density + 1,
            ink,
            deviation
        );
        assert!(
            deviation <= TOLERANCE,
            "density {} deviates {deviation:.4} > {TOLERANCE}",
            density + 1
        );
    }
}

#[test]
fn arc_piece_walks_the_circle() {
    let spec = StrokeSpec {
        pieces: vec![PathPiece::Arc {
            center: [100.0, 100.0],
            radius: 40.0,
            start_angle: 0.0,
            turn_rate: 1.0 / 40.0,
            length: 40.0 * std::f64::consts::FRAC_PI_2,
            pressure_start: 1.0,
            pressure_end: 1.0,
        }],
        brush: standard_brush("pen").expect("pen"),
        seed: 3,
        color: [0, 0, 0, 255],
        transform: None,
    };
    let steps = walk_steps(&spec).expect("walk");
    assert!(steps.len() > 20);
    for step in &steps {
        let dist = ((step.x - 100.0).powi(2) + (step.y - 100.0).powi(2)).sqrt();
        assert!((dist - 40.0).abs() < 1.0, "step off the circle: {dist}");
    }
}

#[test]
fn marker_end_cap_piece_emits_nine_cap_steps() {
    let spec = StrokeSpec {
        pieces: vec![PathPiece::Line {
            from: [50.0, 50.0],
            to: [50.0, 50.0],
            pressure_start: 1.0,
            pressure_end: 1.0,
        }],
        brush: standard_brush("marker").expect("marker"),
        seed: 5,
        color: [10, 10, 200, 255],
        transform: None,
    };
    let steps = walk_steps(&spec).expect("walk");
    assert_eq!(steps.len(), 9);
    assert!(steps.iter().all(|s| s.cap));
    // The cap ramps pressure linearly.
    assert_eq!(steps[0].cap_t, 0.0);
    assert_eq!(steps[8].cap_t, 1.0);
}

#[test]
fn stamps_path_renders_from_a_tip_texture() {
    let mut brush: BrushParams = standard_brush("pen").expect("pen");
    brush.brush_type = BrushType::Custom;
    brush.tip = Some(torogao_paint::brush::TipTexture {
        width: 8,
        height: 8,
        alpha: vec![255; 64],
    });
    let spec = StrokeSpec {
        brush,
        ..pen_line()
    };
    let mut layer = Layer::new(LayerId(1), "ink".to_string());
    let ink = render_stroke(&mut layer, &spec, 256, 128, 1).expect("render");
    assert!(ink > 0.0);
    assert_ne!(layer.pixel(100, 60), [0, 0, 0, 0]);
}

#[test]
fn hatch_segments_become_one_stroke_op() {
    let contours = vec![vec![[30.0, 30.0], [90.0, 30.0], [90.0, 90.0], [30.0, 90.0]]];
    let pieces = hatch_pieces(
        &contours,
        &HatchParams {
            angle_rad: 0.5,
            spacing: 6.0,
            gradient: 0.0,
            rule: HatchFillRule::EvenOdd,
            offset_seed: 0,
            pressure_start: 1.0,
            pressure_end: 1.0,
        },
    )
    .expect("hatch");
    assert!(pieces.len() > 5);
    let spec = StrokeSpec {
        pieces,
        brush: standard_brush("HB").expect("HB"),
        seed: 77,
        color: [0, 0, 0, 255],
        transform: None,
    };
    let doc = doc_with_stroke(spec);
    let empty = Document::new_empty(256, 128).expect("doc");
    assert_ne!(doc.composite_hash(), empty.composite_hash());
}

// ---------- adversarial ----------

#[test]
fn adversarial_zero_length_stroke_is_a_dot_not_a_noop() {
    let spec = StrokeSpec {
        pieces: vec![PathPiece::Line {
            from: [64.0, 64.0],
            to: [64.0, 64.0],
            pressure_start: 1.0,
            pressure_end: 1.0,
        }],
        brush: standard_brush("pen").expect("pen"),
        seed: 1,
        color: [0, 0, 0, 255],
        transform: None,
    };
    let steps = walk_steps(&spec).expect("walk");
    assert_eq!(steps.len(), 1);
    let doc = doc_with_stroke(spec);
    let layer = &doc.layers()[0];
    assert_ne!(layer.pixel(64, 64), [0, 0, 0, 0]);
}

#[test]
fn adversarial_spacing_driving_steps_to_the_cap_is_refused() {
    let mut spec = pen_line();
    spec.brush.spacing = 0.0001; // pitch 0.004 px over long lines
    spec.pieces = vec![PathPiece::Line {
        from: [0.0, 0.0],
        to: [5000.0, 0.0],
        pressure_start: 1.0,
        pressure_end: 1.0,
    }];
    let err = validate_spec(&spec).expect_err("refused");
    assert!(err.to_string().contains("brush stroke steps"), "{err}");
    // And the document refuses the op, unchanged.
    let mut doc = Document::new_empty(256, 128).expect("doc");
    let layer = doc.add_layer("ink".to_string()).expect("layer");
    let before = doc.composite_hash();
    assert!(
        doc.apply_op(Op::BrushStroke {
            layer,
            spec: Box::new(spec),
        })
        .is_err()
    );
    assert_eq!(doc.composite_hash(), before);
}

#[test]
fn adversarial_singular_transform_is_refused_by_name() {
    let mut spec = pen_line();
    spec.transform = Some([1.0, 2.0, 2.0, 4.0, 0.0, 0.0]); // det = 0
    let err = validate_spec(&spec).expect_err("refused");
    assert!(
        err.to_string().contains("singular stroke transform"),
        "{err}"
    );
}

#[test]
fn adversarial_pressure_curve_out_of_range_is_refused_by_name() {
    let mut spec = pen_line();
    spec.brush.pressure = PressureModel::Custom {
        points: vec![[0.0, 0.0], [1.0, 1.5]],
        variation: 0.0,
    };
    let err = validate_spec(&spec).expect_err("refused");
    assert!(err.to_string().contains("out of range"), "{err}");
    // Non-ascending t is refused too.
    spec.brush.pressure = PressureModel::Custom {
        points: vec![[0.5, 0.0], [0.25, 1.0]],
        variation: 0.0,
    };
    assert!(validate_spec(&spec).is_err());
}

#[test]
fn adversarial_hatch_spacing_too_small_is_refused_by_name() {
    let contours = vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]];
    let err = hatch_pieces(
        &contours,
        &HatchParams {
            angle_rad: 0.0,
            spacing: 0.0,
            gradient: 0.0,
            rule: HatchFillRule::EvenOdd,
            offset_seed: 0,
            pressure_start: 1.0,
            pressure_end: 1.0,
        },
    )
    .expect_err("refused");
    assert!(err.to_string().contains("too small to advance"), "{err}");
}

#[test]
fn adversarial_nonfinite_and_out_of_domain_values_are_refused() {
    let mut spec = pen_line();
    spec.pieces = vec![PathPiece::Line {
        from: [f64::NAN, 0.0],
        to: [10.0, 10.0],
        pressure_start: 1.0,
        pressure_end: 1.0,
    }];
    assert!(validate_spec(&spec).is_err());
    let mut spec = pen_line();
    spec.brush.weight = 0.0;
    assert!(validate_spec(&spec).is_err());
    let mut spec = pen_line();
    spec.brush.spacing = 0.0;
    assert!(validate_spec(&spec).is_err());
    let mut spec = pen_line();
    spec.brush.opacity = 1.5;
    assert!(validate_spec(&spec).is_err());
    let mut spec = pen_line();
    spec.pieces = vec![PathPiece::Arc {
        center: [0.0, 0.0],
        radius: 0.0,
        start_angle: 0.0,
        turn_rate: 0.1,
        length: 10.0,
        pressure_start: 1.0,
        pressure_end: 1.0,
    }];
    assert!(validate_spec(&spec).is_err());
}

#[test]
fn adversarial_custom_brush_without_tip_is_refused() {
    let mut spec = pen_line();
    spec.brush.brush_type = BrushType::Image;
    spec.brush.tip = None;
    let err = validate_spec(&spec).expect_err("refused");
    assert!(err.to_string().contains("no tip texture"), "{err}");
    // A tip whose alpha length disagrees is refused too.
    spec.brush.tip = Some(torogao_paint::brush::TipTexture {
        width: 4,
        height: 4,
        alpha: vec![0; 3],
    });
    assert!(validate_spec(&spec).is_err());
}

#[test]
fn adversarial_unknown_fields_in_a_spec_are_refused() {
    let spec = pen_line();
    let mut value = serde_json::to_value(&spec).expect("value");
    value
        .as_object_mut()
        .expect("object")
        .insert("surprise".to_string(), serde_json::json!(1));
    assert!(serde_json::from_value::<StrokeSpec>(value).is_err());
    // An empty piece list is refused, never a silent no-op.
    let mut spec = pen_line();
    spec.pieces = Vec::new();
    assert!(validate_spec(&spec).is_err());
}
