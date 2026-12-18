//! The cut pipeline's battery: partition exactness, the
//! completion modes against hand-computed cases, retain,
//! the recomposition metrics against known values, planted
//! defects the gate must catch, twin-run determinism, and
//! the adversarial set (degenerate paths, self-intersecting
//! cuts, empty parts, malformed specs refused by name).
//!
//! Half validation, half adversarial — the standing split.

use serde_json::{Value, json};

use torogao_part_assembly::common::{canonical_json, self_hash};
use torogao_part_assembly::complete::{UnderMode, retain};
use torogao_part_assembly::cutpath::{parse_path, rasterize};
use torogao_part_assembly::cutspec::{CutOutcome, cut, parse_spec};
use torogao_part_assembly::raster::Raster;
use torogao_part_assembly::recompose::recompose_metrics;

/// A source whose every pixel is a distinct colour, so a
/// partition error anywhere is visible somewhere.
fn pattern_source(width: u32, height: u32) -> Raster {
    let mut source = Raster::new(width, height).expect("in bounds");
    for y in 0..height {
        for x in 0..width {
            source.set(
                x,
                y,
                [
                    ((x * 10) % 256) as u8,
                    ((y * 10) % 256) as u8,
                    (((x + y) * 5) % 256) as u8,
                    255,
                ],
            );
        }
    }
    source
}

fn solid_source(width: u32, height: u32, pixel: [u8; 4]) -> Raster {
    let mut source = Raster::new(width, height).expect("in bounds");
    for y in 0..height {
        for x in 0..width {
            source.set(x, y, pixel);
        }
    }
    source
}

fn spec(document: Value) -> torogao_part_assembly::cutspec::CutSpec {
    parse_spec(&document).expect("spec parses")
}

fn nested_spec() -> Value {
    json!({
        "format": "part-cut-spec/1",
        "spec_version": 1,
        "subject": "nested-fixture",
        "canvas": {"width": 24, "height": 24},
        "cuts": [
            {"name": "All", "path": "M0 0 L24 0 L24 24 L0 24 Z", "under": 0},
            {"name": "Left", "parent": "All", "path": "M0 0 L12 0 L12 24 L0 24 Z", "under": 2},
            {"name": "Right", "parent": "All", "path": "*"},
            {"name": "LeftTop", "parent": "Left", "path": "M0 0 L12 0 L12 12 L0 12 Z", "under": "x"},
            {"name": "LeftRest", "parent": "Left", "path": "*"}
        ]
    })
}

fn part<'a>(outcome: &'a CutOutcome, name: &str) -> &'a torogao_part_assembly::cutspec::CutPart {
    outcome
        .parts
        .iter()
        .find(|part| part.name == name)
        .expect("part exists")
}

#[test]
fn nested_partition_is_exact() {
    let source = pattern_source(24, 24);
    let document = nested_spec();
    let outcome = cut(&spec(document), &source).expect("cut runs");
    assert!(
        outcome.gates.passed(),
        "gates: {:?}",
        outcome.gates.failures()
    );
    for stage in &outcome.stages {
        assert_eq!(
            stage.partition.silhouette_iou, 1.0,
            "stage {:?}",
            stage.parent
        );
        assert_eq!(stage.partition.mean_premultiplied_error, 0.0);
        assert_eq!(stage.partition.high_error_pixels, 0);
        // The fixture source is opaque, so completion hides
        // fully under the children: also exact.
        assert_eq!(stage.completion.mean_premultiplied_error, 0.0);
    }
    assert_eq!(part(&outcome, "All").region_px, 576);
    assert_eq!(part(&outcome, "All").remainder_px, 0);
    assert_eq!(part(&outcome, "Left").region_px, 288);
    // The "*" child takes the rest as its own part, so the
    // parent's own remainder is empty by design.
    assert_eq!(part(&outcome, "Left").remainder_px, 0);
    assert_eq!(part(&outcome, "LeftRest").region_px, 144);
    assert_eq!(part(&outcome, "Right").region_px, 288);
    // A partition pixel is the source pixel, untouched.
    assert_eq!(
        part(&outcome, "LeftTop").partition.get(3, 3),
        source.get(3, 3)
    );
    assert_eq!(
        part(&outcome, "Right").partition.get(20, 20),
        source.get(20, 20)
    );
    // Left's delivered layer carries InterpX completion in
    // the LeftTop hole.
    assert!(part(&outcome, "Left").fill_px > 0);
}

#[test]
fn twin_run_is_deterministic() {
    let source = pattern_source(24, 24);
    let document = nested_spec();
    let parsed = spec(document.clone());
    let first = cut(&parsed, &source).expect("first cut");
    let second = cut(&parsed, &source).expect("second cut");
    assert_eq!(
        canonical_json(&first.to_document(&parsed, &document)),
        canonical_json(&second.to_document(&parsed, &document))
    );
    for (a, b) in first.parts.iter().zip(second.parts.iter()) {
        assert_eq!(a.delivered_sha256, b.delivered_sha256);
        assert_eq!(a.partition_sha256, b.partition_sha256);
    }
}

#[test]
fn sibling_claiming_is_front_to_back() {
    let source = pattern_source(8, 8);
    let document = json!({
        "format": "part-cut-spec/1",
        "spec_version": 1,
        "subject": "claim-fixture",
        "canvas": {"width": 8, "height": 8},
        "cuts": [
            {"name": "P", "path": "M0 0 L8 0 L8 8 L0 8 Z", "under": 0},
            {"name": "Front", "parent": "P", "path": "M0 0 L6 0 L6 8 L0 8 Z", "under": 0},
            {"name": "Back", "parent": "P", "path": "M4 0 L8 0 L8 8 L4 8 Z", "under": 0}
        ]
    });
    let outcome = cut(&spec(document), &source).expect("cut runs");
    assert_eq!(part(&outcome, "Front").region_px, 48);
    // Back's path covers 32 px; the 16 px overlap was
    // already claimed by Front.
    assert_eq!(part(&outcome, "Back").region_px, 16);
    assert!(outcome.gates.passed());
}

#[test]
fn under_extend_paints_a_band_only() {
    let skin = [200, 180, 160, 255];
    let source = solid_source(16, 16, skin);
    let document = json!({
        "format": "part-cut-spec/1",
        "spec_version": 1,
        "subject": "extend-fixture",
        "canvas": {"width": 16, "height": 16},
        "cuts": [
            {"name": "P", "path": "M0 0 L16 0 L16 16 L0 16 Z", "under": 0},
            {"name": "C", "parent": "P", "path": "M4 4 L12 4 L12 12 L4 12 Z", "under": 2}
        ]
    });
    let outcome = cut(&spec(document), &source).expect("cut runs");
    let parent = part(&outcome, "P");
    // Hole is 8x8 at (4,4)..(12,12). Depth-1 and depth-2
    // rings are painted; the inner 4x4 stays transparent.
    assert_eq!(parent.delivered.get(4, 4), skin);
    assert_eq!(parent.delivered.get(5, 5), skin);
    assert_eq!(parent.delivered.get(6, 6), [0, 0, 0, 0]);
    assert_eq!(parent.delivered.get(7, 7), [0, 0, 0, 0]);
    assert_eq!(parent.fill_px, 48);
    assert!(outcome.gates.passed());
}

#[test]
fn under_interp_x_matches_hand_computed_gradient() {
    let mut source = Raster::new(8, 1).expect("in bounds");
    for x in 0..8 {
        let value = (x * 30) as u8;
        source.set(x, 0, [value, value, value, 255]);
    }
    let document = json!({
        "format": "part-cut-spec/1",
        "spec_version": 1,
        "subject": "interp-fixture",
        "canvas": {"width": 8, "height": 1},
        "cuts": [
            {"name": "P", "path": "M0 0 L8 0 L8 1 L0 1 Z", "under": 0},
            {"name": "C", "parent": "P", "path": "M3 0 L5 0 L5 1 L3 1 Z", "under": "x"}
        ]
    });
    let outcome = cut(&spec(document), &source).expect("cut runs");
    let parent = part(&outcome, "P");
    // Endpoints: x=2 is 60, x=5 is 150. x=3 sits 1/3 of the
    // way (90), x=4 sits 2/3 (120).
    assert_eq!(parent.delivered.get(3, 0), [90, 90, 90, 255]);
    assert_eq!(parent.delivered.get(4, 0), [120, 120, 120, 255]);
    assert_eq!(parent.fill_px, 2);
}

#[test]
fn under_skin_suppresses_the_outlier() {
    let skin = [220, 190, 170, 255];
    let mut source = solid_source(9, 9, skin);
    source.set(4, 3, [30, 30, 90, 255]); // the blotch
    let document = json!({
        "format": "part-cut-spec/1",
        "spec_version": 1,
        "subject": "skin-fixture",
        "canvas": {"width": 9, "height": 9},
        "cuts": [
            {"name": "P", "path": "M0 0 L9 0 L9 9 L0 9 Z", "under": 0},
            {"name": "C", "parent": "P", "path": "M4 4 L5 4 L5 5 L4 5 Z", "under": "skin"}
        ]
    });
    let outcome = cut(&spec(document), &source).expect("cut runs");
    let parent = part(&outcome, "P");
    // Seven skin neighbours against one blotch: the median
    // is skin, exactly.
    assert_eq!(parent.delivered.get(4, 4), skin);
    assert_eq!(parent.fill_px, 1);
}

#[test]
fn inlay_paints_the_named_colour() {
    let source = pattern_source(8, 8);
    let document = json!({
        "format": "part-cut-spec/1",
        "spec_version": 1,
        "subject": "inlay-fixture",
        "canvas": {"width": 8, "height": 8},
        "cuts": [
            {"name": "P", "path": "M0 0 L8 0 L8 8 L0 8 Z", "under": 0},
            {"name": "C", "parent": "P", "path": "M2 2 L6 2 L6 6 L2 6 Z", "under": 0}
        ],
        "inlays": [
            {"part": "P", "path": "M3 3 L5 3 L5 5 L3 5 Z", "color": [10, 20, 30, 255]}
        ]
    });
    let outcome = cut(&spec(document), &source).expect("cut runs");
    let parent = part(&outcome, "P");
    assert_eq!(parent.delivered.get(3, 3), [10, 20, 30, 255]);
    assert_eq!(parent.delivered.get(4, 4), [10, 20, 30, 255]);
    assert_eq!(parent.inlay_px, 4);
    assert!(outcome.gates.passed());
}

#[test]
fn retain_corrects_the_majority_contributor_only() {
    let parent = solid_source(4, 1, [100, 150, 200, 255]);
    let mut back = solid_source(4, 1, [50, 60, 70, 255]);
    let mut front = Raster::new(4, 1).expect("in bounds");
    let corrected = {
        let mut layers: Vec<&mut Raster> = vec![&mut back, &mut front];
        retain(&parent, &mut layers, None).expect("retain runs")
    };
    assert_eq!(corrected, 4);
    assert_eq!(back.get(0, 0), [100, 150, 200, 255]);

    // Three faint layers: no one of them owns half a
    // pixel, so nothing is corrected.
    let mut layers: Vec<Raster> = (0..3)
        .map(|_| solid_source(4, 1, [50, 60, 70, 76]))
        .collect();
    let corrected = {
        let mut refs: Vec<&mut Raster> = layers.iter_mut().collect();
        retain(&parent, &mut refs, None).expect("retain runs")
    };
    assert_eq!(corrected, 0);
    assert_eq!(layers[2].get(0, 0), [50, 60, 70, 76]);

    // The inside bound: only the masked-in pixels move.
    let mut inside = Raster::new(4, 1).expect("in bounds");
    for x in 0..3 {
        inside.set(x, 0, [0, 0, 0, 255]);
    }
    let mut back2 = solid_source(4, 1, [50, 60, 70, 255]);
    let corrected = {
        let mut layers: Vec<&mut Raster> = vec![&mut back2];
        retain(&parent, &mut layers, Some(&inside)).expect("retain runs")
    };
    assert_eq!(corrected, 3);
    assert_eq!(back2.get(3, 0), [50, 60, 70, 255]);
}

#[test]
fn metrics_match_known_values() {
    let reference = solid_source(4, 4, [255, 0, 0, 255]);
    let mut layer = solid_source(4, 4, [255, 0, 0, 255]);
    layer.set(0, 0, [0, 0, 255, 255]);
    let metrics = recompose_metrics(&reference, &[&layer]).expect("metrics run");
    assert!((metrics.mean_premultiplied_error - 0.03125).abs() < 1e-9);
    assert_eq!(metrics.high_error_pixels, 1);
    assert_eq!(metrics.silhouette_iou, 1.0);

    let mut half = Raster::new(4, 4).expect("in bounds");
    for y in 0..4 {
        for x in 0..2 {
            half.set(x, y, [255, 0, 0, 255]);
        }
    }
    let metrics = recompose_metrics(&reference, &[&half]).expect("metrics run");
    assert_eq!(metrics.silhouette_iou, 0.5);
    assert_eq!(metrics.high_error_pixels, 8);
}

#[test]
fn planted_defects_trip_the_gate() {
    let source = pattern_source(24, 24);
    let document = nested_spec();
    let parsed = spec(document);
    let outcome = cut(&parsed, &source).expect("cut runs");
    // Paint order of the All subtree, back to front.
    let order = ["All", "Right", "Left", "LeftRest", "LeftTop"];
    let clean: Vec<&Raster> = order
        .iter()
        .map(|name| &part(&outcome, name).delivered)
        .collect();
    let clean_metrics = recompose_metrics(&source, &clean).expect("metrics run");
    assert_eq!(clean_metrics.high_error_pixels, 0);

    // Defect 1: a block erased from a leaf part (nothing
    // beneath it — the hole must show in every metric).
    let mut erased = part(&outcome, "Right").delivered.clone();
    for y in 0..4 {
        for x in 20..24 {
            erased.set(x, y, [0, 0, 0, 0]);
        }
    }
    let layers: Vec<&Raster> = order
        .iter()
        .map(|name| {
            if *name == "Right" {
                &erased
            } else {
                &part(&outcome, name).delivered
            }
        })
        .collect();
    let metrics = recompose_metrics(&source, &layers).expect("metrics run");
    assert!(metrics.high_error_pixels >= 16, "erased block: {metrics:?}");
    assert!(metrics.silhouette_iou < 1.0);

    // Defect 2: one pixel recoloured.
    let mut flipped = part(&outcome, "Right").delivered.clone();
    flipped.set(20, 20, [0, 0, 0, 255]);
    let layers: Vec<&Raster> = order
        .iter()
        .map(|name| {
            if *name == "Right" {
                &flipped
            } else {
                &part(&outcome, name).delivered
            }
        })
        .collect();
    let metrics = recompose_metrics(&source, &layers).expect("metrics run");
    assert!(metrics.high_error_pixels >= 1, "flipped pixel: {metrics:?}");
    assert!(metrics.mean_premultiplied_error > 0.0);
}

#[test]
fn curves_and_implicit_lines_rasterise() {
    // Implicit lineto pairs after M.
    let path = parse_path("M0 0 8 0 8 8 0 8 Z").expect("path parses");
    let mask = rasterize(&path, 8, 8);
    assert_eq!(mask.count(), 64);

    // A quadratic dome: filled under the curve.
    let path = parse_path("M0 8 Q4 0 8 8 Z").expect("path parses");
    let mask = rasterize(&path, 8, 8);
    assert!(mask.get(4, 5));
    assert!(!mask.get(4, 3));
    assert!(mask.count() > 16 && mask.count() < 64);

    // A cubic parses and fills something.
    let path = parse_path("M0 8 C2 0 6 0 8 8 Z").expect("path parses");
    let mask = rasterize(&path, 8, 8);
    assert!(mask.count() > 0);
}

#[test]
fn self_intersecting_path_has_defined_fill() {
    // A bowtie: under the nonzero rule both lobes fill,
    // the waist above and below the crossing does not.
    let path = parse_path("M0 0 L8 8 L8 0 L0 8 Z").expect("path parses");
    let mask = rasterize(&path, 8, 8);
    assert!(mask.get(1, 4), "left lobe");
    assert!(mask.get(6, 4), "right lobe");
    assert!(!mask.get(4, 1), "above the waist");
    assert!(!mask.get(4, 6), "below the waist");
}

#[test]
fn degenerate_and_empty_cuts_fail_gates_not_refusals() {
    let source = pattern_source(16, 16);
    // Zero-area path: parses, rasterises empty, gate fails.
    let document = json!({
        "format": "part-cut-spec/1",
        "spec_version": 1,
        "subject": "degenerate-fixture",
        "canvas": {"width": 16, "height": 16},
        "cuts": [
            {"name": "Sliver", "path": "M1 1 L6 1 L1 1 Z", "under": 0}
        ]
    });
    let outcome = cut(&spec(document), &source).expect("cut runs");
    assert!(!outcome.gates.passed());
    assert!(
        outcome
            .gates
            .failures()
            .iter()
            .any(|row| row.gate == "PART_NONEMPTY" && row.part.as_deref() == Some("Sliver"))
    );

    // Child entirely outside its parent: clipped to
    // nothing; both the clip gate and the nonempty gate
    // name it.
    let document = json!({
        "format": "part-cut-spec/1",
        "spec_version": 1,
        "subject": "outside-fixture",
        "canvas": {"width": 16, "height": 16},
        "cuts": [
            {"name": "P", "path": "M0 0 L8 0 L8 8 L0 8 Z", "under": 0},
            {"name": "Stray", "parent": "P", "path": "M10 10 L14 10 L14 14 L10 14 Z", "under": 0}
        ]
    });
    let outcome = cut(&spec(document), &source).expect("cut runs");
    let failures: Vec<&str> = outcome
        .gates
        .failures()
        .iter()
        .map(|row| row.gate)
        .collect();
    assert!(failures.contains(&"PART_NONEMPTY"), "{failures:?}");
    assert!(failures.contains(&"CHILD_CLIP"), "{failures:?}");
    assert_eq!(part(&outcome, "Stray").overflow_px, 16);
}

#[test]
fn malformed_specs_are_refused_by_name() {
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "A", "path": "M0 0 L8 0 L8 8 L0 8 Z"},
                            {"name": "A", "path": "M0 0 L8 0 L8 8 L0 8 Z"}]}),
            "DUPLICATE_NAME",
        ),
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "A", "parent": "Ghost", "path": "M0 0 L8 0 L8 8 L0 8 Z"}]}),
            "UNKNOWN_PARENT",
        ),
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "A", "parent": "B", "path": "M0 0 L8 0 L8 8 L0 8 Z"},
                            {"name": "B", "path": "M0 0 L8 0 L8 8 L0 8 Z"}]}),
            "PARENT_ORDER",
        ),
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "P", "path": "M0 0 L8 0 L8 8 L0 8 Z"},
                            {"name": "R", "parent": "P", "path": "*"},
                            {"name": "Late", "parent": "P", "path": "M0 0 L4 0 L4 4 L0 4 Z"}]}),
            "STAR_NOT_LAST",
        ),
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "A", "path": "M0 0 L8 0 L8 8 L0 8 Z", "under": 101}]}),
            "UNDER_MODE_INVALID",
        ),
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "A", "path": "M0 0 L8 0 L8 8 L0 8 Z", "under": "blur"}]}),
            "UNDER_MODE_INVALID",
        ),
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "A", "path": "m0 0 l8 0 l0 8 l-8 0 z"}]}),
            "PATH_UNSUPPORTED",
        ),
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "A", "path": "M0 0 L2000000 0 L0 8 Z"}]}),
            "PATH_COORD_RANGE",
        ),
        (
            json!({"format": "part-cut-spec/1", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8},
                   "cuts": [{"name": "A", "path": "M0 0 L8 0 L8 8 L0 8 Z"}],
                   "inlays": [{"part": "Ghost", "path": "M0 0 L1 0 L1 1 L0 1 Z",
                               "color": [1, 2, 3, 255]}]}),
            "INLAY_UNKNOWN_PART",
        ),
        (
            json!({"format": "other/9", "spec_version": 1, "subject": "x",
                   "canvas": {"width": 8, "height": 8}, "cuts": []}),
            "FORMAT_MISMATCH",
        ),
    ];
    for (document, expected) in cases {
        let error = parse_spec(&document).expect_err("spec must refuse");
        assert_eq!(error.name, expected, "document: {document}");
    }
    // Garbage path text.
    let error = parse_path("M0 0 L x y").expect_err("path must refuse");
    assert_eq!(error.name, "PATH_PARSE");
    let error = parse_path("").expect_err("path must refuse");
    assert_eq!(error.name, "PATH_EMPTY");
}

#[test]
fn canvas_mismatch_and_hash_binding_are_refused() {
    let document = nested_spec();
    let parsed = spec(document.clone());
    let small = pattern_source(8, 8);
    let error = cut(&parsed, &small).expect_err("cut must refuse");
    assert_eq!(error.name, "CANVAS_MISMATCH");

    // A carried hash binding that does not recompute.
    let mut bound = nested_spec();
    bound["hash_binding"] = json!({"spec_hash": "0".repeat(64)});
    let error = parse_spec(&bound).expect_err("spec must refuse");
    assert_eq!(error.name, "HASH_MISMATCH");

    // A correct binding verifies.
    let mut bound = nested_spec();
    let hash = self_hash(&bound);
    bound["hash_binding"] = json!({"spec_hash": hash});
    let parsed = parse_spec(&bound).expect("spec parses");
    assert!(parsed.spec_hash_verified);
}

#[test]
fn under_mode_names_round_trip() {
    assert_eq!(UnderMode::Extend(8).name(), "extend-8");
    assert_eq!(UnderMode::InterpX.name(), "x");
    assert_eq!(UnderMode::InterpY.name(), "y");
    assert_eq!(UnderMode::Skin.name(), "skin");
}
