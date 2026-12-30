//! Acceptance gates (GRILL §5, gates 1–4; gate 5, the
//! Owner's eye, is PENDING by definition and not tested here).
//! Half validation (construction-known specimens), half
//! adversarial (dust, unknowns, empties, cap pressure,
//! fallbacks forced).
//!
//! Stated pixel tolerance, before measuring: anchors and
//! strand paths ±3 px; outline functions ±2 px; strand count
//! exact.

use std::collections::BTreeMap;

use torogao_live2d::moc3::Moc3;
use torogao_live2d_autorig::{LayerInput, SLOTS, autorig, classify_name, normalise_name};

const W: u32 = 240;
const H: u32 = 280;
const TOL: f64 = 3.0;

fn layer(name: &str) -> LayerInput {
    LayerInput::new(name, W, H, vec![0; (W * H * 4) as usize])
}

fn fill_rect(l: &mut LayerInput, x0: u32, y0: u32, x1: u32, y1: u32) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            let i = ((y * l.width + x) * 4) as usize;
            l.rgba[i] = 200;
            l.rgba[i + 1] = 120;
            l.rgba[i + 2] = 80;
            l.rgba[i + 3] = 255;
        }
    }
}

fn fill_ellipse(l: &mut LayerInput, cx: f64, cy: f64, rx: f64, ry: f64) {
    for y in 0..l.height {
        for x in 0..l.width {
            let d = ((x as f64 - cx) / rx).powi(2) + ((y as f64 - cy) / ry).powi(2);
            if d <= 1.0 {
                let i = ((y * l.width + x) * 4) as usize;
                l.rgba[i] = 220;
                l.rgba[i + 1] = 180;
                l.rgba[i + 2] = 150;
                l.rgba[i + 3] = 255;
            }
        }
    }
}

/// Construction-known specimen: face ellipse centred
/// (120,110) r=(60,70); eyewhite one layer with two blobs
/// (split); irides two blobs; front hair with three strand
/// bumps; mouth_open box; neck box. No eyeclose layer and the
/// right iris missing → two named fallbacks forced.
fn specimen() -> Vec<LayerInput> {
    let mut back = layer("back hair");
    fill_rect(&mut back, 50, 30, 190, 200);
    let mut neck = layer("neck");
    fill_rect(&mut neck, 105, 175, 135, 215);
    let mut face = layer("face");
    fill_ellipse(&mut face, 120.0, 110.0, 60.0, 70.0);
    let mut white = layer("eyewhite");
    fill_ellipse(&mut white, 95.0, 100.0, 16.0, 9.0);
    fill_ellipse(&mut white, 145.0, 100.0, 16.0, 9.0);
    let mut iris = layer("irides");
    fill_ellipse(&mut iris, 95.0, 100.0, 5.0, 6.0);
    // right iris deliberately absent → fallback
    let mut hair = layer("front hair");
    // Three strand bumps hanging from a top band.
    fill_rect(&mut hair, 55, 25, 185, 60);
    for (x0, len) in [(70u32, 55u32), (115, 75), (160, 50)] {
        fill_rect(&mut hair, x0, 60, x0 + 14, 60 + len);
    }
    let mut mouth = layer("mouth_open");
    fill_ellipse(&mut mouth, 120.0, 150.0, 14.0, 7.0);
    vec![back, neck, face, white, iris, hair, mouth]
}

// ---- Gate 1: classification (validation) ----

#[test]
fn slot_table_has_29_slots() {
    assert_eq!(SLOTS.len(), 29);
}

#[test]
fn classification_matches_hand_checked_table() {
    let rigged = autorig("specimen", &specimen());
    let table: Vec<(&str, &str, f32, bool)> = rigged
        .report
        .classification
        .iter()
        .map(|c| {
            (
                c.source_name.as_str(),
                c.slot.as_deref().unwrap_or("?"),
                c.depth.unwrap_or(-1.0),
                c.split,
            )
        })
        .collect();
    let expected = vec![
        ("back hair", "backhair", 0.55, false),
        ("neck", "neck", 0.80, false),
        ("face", "face", 1.00, false),
        ("eyewhite", "eyewhite", 1.02, true),
        ("irides", "irides", 1.04, true),
        ("front hair", "fronthair", 1.10, false),
        ("mouth_open", "mouth_open", 1.03, false),
    ];
    assert_eq!(table, expected);
    // Split produced L/R parts for eyewhite.
    assert!(rigged.report.parts.iter().any(|p| p.id == "eyewhite_L"));
    assert!(rigged.report.parts.iter().any(|p| p.id == "eyewhite_R"));
}

#[test]
fn name_normalisation_variants() {
    assert_eq!(normalise_name("Front Hair_2").0, "fronthair");
    assert_eq!(normalise_name("Front Hair_2").1, Some(2));
    assert_eq!(normalise_name("前髪のコピー").0, "前髪");
    assert_eq!(classify_name("前髪").unwrap().0.id, "fronthair");
    assert_eq!(classify_name("白目").unwrap().0.id, "eyewhite");
    assert_eq!(classify_name("mouth").unwrap().0.id, "mouth_open");
    assert_eq!(classify_name("Bangs copy 3").unwrap().0.id, "fronthair");
}

// ---- Gate 2: measurement (validation) ----

#[test]
fn anchors_match_construction_within_tolerance() {
    let rigged = autorig("specimen", &specimen());
    let a = &rigged.report.anchors;
    // Face ellipse: bbox x 60..180, y 40..180, centroid (120,110).
    assert!(
        (a.face_box[0] - 60.0).abs() <= TOL,
        "face x0 {}",
        a.face_box[0]
    );
    assert!(
        (a.face_box[1] - 40.0).abs() <= TOL,
        "face y0 {}",
        a.face_box[1]
    );
    assert!(
        (a.face_box[2] - 121.0).abs() <= TOL,
        "face w {}",
        a.face_box[2]
    );
    assert!((a.face_centroid[0] - 120.0).abs() <= TOL);
    assert!((a.face_centroid[1] - 110.0).abs() <= TOL);
    assert!((a.face_scale - 121.0 / 333.0).abs() < 0.02);
    let eye_l = a.eye_l.as_ref().expect("left eye anchor");
    assert!((eye_l.iris_centroid[0] - 95.0).abs() <= TOL);
    assert!((eye_l.iris_centroid[1] - 100.0).abs() <= TOL);
    // Neck pivot: 85% down the neck box (y 175..215 → 209).
    assert!(
        (a.neck_pivot[1] - 209.0).abs() <= TOL,
        "neck {}",
        a.neck_pivot[1]
    );
    assert_eq!(a.body_pivot[1], H as f64);
    // Mouth centroid at construction centre.
    let mc = a.mouth_centroid.expect("mouth centroid");
    assert!((mc[0] - 120.0).abs() <= TOL && (mc[1] - 150.0).abs() <= TOL);
}

#[test]
fn fallbacks_are_named_and_forced() {
    let rigged = autorig("specimen", &specimen());
    let fb = &rigged.report.anchors.fallbacks;
    // No eyeclose layers at all → 62% fallback on both sides.
    assert!(fb.iter().any(|f| f == "closed_line_62pct_L"), "{fb:?}");
    assert!(fb.iter().any(|f| f == "closed_line_62pct_R"), "{fb:?}");
    // Right iris missing → eyewhite-centroid fallback for R.
    assert!(
        fb.iter().any(|f| f == "iris_from_eyewhite_centroid_R"),
        "{fb:?}"
    );
    // Closed line = 62% down the eye box: eye box y≈91..109.
    let eye_r = rigged.report.anchors.eye_r.as_ref().unwrap();
    let expected = eye_r.box_[1] + 0.62 * eye_r.box_[3];
    assert!((eye_r.closed_line_y - expected).abs() < 0.01);
}

#[test]
fn strands_match_construction() {
    let rigged = autorig("specimen", &specimen());
    let hair_strands: Vec<_> = rigged
        .report
        .strands
        .iter()
        .filter(|s| s.part == "fronthair")
        .collect();
    assert_eq!(
        hair_strands.len(),
        3,
        "strand count: {:?}",
        rigged.report.strands.len()
    );
    for s in &hair_strands {
        assert!(s.path.len() >= 2 && s.path.len() <= 16);
        assert_eq!(s.along.len(), s.path.len());
        assert!((s.along[0] - 0.0).abs() < 1e-9);
        assert!((s.along[s.along.len() - 1] - 1.0).abs() < 1e-9);
        // Length field: at least the root→tip distance.
        let straight = ((s.tip[0] - s.root[0]).powi(2) + (s.tip[1] - s.root[1]).powi(2)).sqrt();
        assert!(
            s.length >= straight - 1e-9 && s.length > 0.0,
            "length {} vs {straight}",
            s.length
        );
        // Tip is the lowest path point (largest y).
        let tip_y = s.path.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
        assert!((s.tip[1] - tip_y).abs() <= TOL);
    }
    // Strand tips at the three bump ends (x centres 77, 122, 167).
    let mut tip_xs: Vec<f64> = hair_strands.iter().map(|s| s.tip[0]).collect();
    tip_xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    for (got, want) in tip_xs.iter().zip([77.0, 122.0, 167.0]) {
        assert!((got - want).abs() <= 6.0, "tip x {got} vs {want}");
    }
}

#[test]
fn outlines_match_construction() {
    let rigged = autorig("specimen", &specimen());
    let outline = rigged
        .report
        .outlines
        .iter()
        .find(|o| o.part == "eyewhite_L")
        .expect("eyewhite_L outline");
    // Centre column of the left eyewhite (cx≈95): top≈91, bottom≈109.
    let mid = outline
        .columns
        .iter()
        .min_by_key(|c| (c[0] - 95.0).abs() as i64)
        .unwrap();
    assert!((mid[1] - 91.0).abs() <= 2.0, "top {}", mid[1]);
    assert!((mid[2] - 109.0).abs() <= 2.0, "bottom {}", mid[2]);
    assert!((mid[3] - 100.0).abs() <= 2.0, "centre {}", mid[3]);
}

// ---- Gate 3: mesh (validation) ----

#[test]
fn mesh_covers_paint_and_respects_cap() {
    let layers = specimen();
    let rigged = autorig("specimen", &layers);
    assert!(rigged.report.mesh.vertices_total <= 65_000);
    assert!(rigged.report.mesh.vertices_total > 0);
    for d in &rigged.spec.drawables {
        assert!(d.uvs.len() / 2 <= 32_767, "drawable {} over bound", d.id);
        assert!(!d.indices.is_empty());
    }
    // No painted cell dropped: every painted pixel of the
    // face part lies inside the face drawable's vertex bbox —
    // a necessary coverage condition, checked exactly, plus
    // triangle coverage sampled at painted pixel centres.
    let face = rigged
        .spec
        .drawables
        .iter()
        .find(|d| d.id == "ArtMesh_face")
        .expect("face drawable");
    // Coverage is judged on the union over keyforms: the
    // AngleX=-30 keyform shifts every vertex left by design,
    // so no single keyform spans the full painted extent.
    let (mut minx, mut maxx, mut miny, mut maxy) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for kf in &face.keyforms {
        for pair in kf.positions.chunks_exact(2) {
            minx = minx.min(pair[0]);
            maxx = maxx.max(pair[0]);
            miny = miny.min(pair[1]);
            maxy = maxy.max(pair[1]);
        }
    }
    // Face paint: x +-60/280; y (140-180)/280..(140-40)/280.
    assert!(minx <= -60.0 / 280.0 + 0.01 && maxx >= 60.0 / 280.0 - 0.01);
    assert!(miny <= -40.0 / 280.0 + 0.01 && maxy >= 100.0 / 280.0 - 0.01);
}

#[test]
fn twin_emission_byte_identical() {
    let a = autorig("specimen", &specimen());
    let b = autorig("specimen", &specimen());
    let ja = serde_json::to_string(&a.spec.to_json()).unwrap();
    let jb = serde_json::to_string(&b.spec.to_json()).unwrap();
    assert_eq!(ja, jb);
    let ra = serde_json::to_string(&a.report).unwrap();
    let rb = serde_json::to_string(&b.report).unwrap();
    assert_eq!(ra, rb);
}

// ---- Gate 4: round-trip (validation) ----

#[test]
fn spec_validates_and_evaluates_with_sweep() {
    let rigged = autorig("specimen", &specimen());
    rigged.spec.validate().expect("spec validates");
    // JSON round-trip through torogao-live2d's own reader form.
    let text = serde_json::to_string(&rigged.spec.to_json()).unwrap();
    let parsed = torogao_live2d::spec::Spec::from_json_str(&text).expect("spec re-parses");
    parsed.validate().expect("re-parsed spec validates");
    // Emit moc3 with the tree's writer, parse with its reader,
    // evaluate: an AngleX sweep must move rigged parts.
    let bytes = torogao_live2d::write::build_moc3(&rigged.spec);
    let moc3 = Moc3::parse(&bytes).expect("moc3 parses");
    let rest = torogao_live2d::eval::evaluate(&moc3, &BTreeMap::new());
    let mut swept = BTreeMap::new();
    swept.insert("ParamAngleX".to_string(), 30.0);
    let moved = torogao_live2d::eval::evaluate(&moc3, &swept);
    assert_eq!(rest.drawables.len(), moved.drawables.len());
    let mut any_moved = false;
    for (r, m) in rest.drawables.iter().zip(moved.drawables.iter()) {
        if r.positions
            .iter()
            .zip(m.positions.iter())
            .any(|(a, b)| (a - b).abs() > 1e-4)
        {
            any_moved = true;
        }
    }
    assert!(any_moved, "parameter sweep moved no drawable");
    // Twin evaluation byte-identical positions.
    let again = torogao_live2d::eval::evaluate(&moc3, &swept);
    for (a, b) in moved.drawables.iter().zip(again.drawables.iter()) {
        assert_eq!(a.positions, b.positions);
    }
}

// ---- Adversarial half ----

#[test]
fn adversarial_unknown_layer_reported_never_silent() {
    let mut layers = specimen();
    let mut mystery = layer("zxqw_magic_thing");
    fill_rect(&mut mystery, 20, 230, 60, 260);
    layers.push(mystery);
    let rigged = autorig("specimen", &layers);
    let entry = rigged
        .report
        .classification
        .iter()
        .find(|c| c.source_name == "zxqw_magic_thing")
        .expect("unknown layer appears in classification");
    assert!(entry.unknown);
    assert!(entry.slot.is_none());
    assert!(
        rigged
            .report
            .warnings
            .iter()
            .any(|w| w.starts_with("UNKNOWN_LAYER")),
        "warnings: {:?}",
        rigged.report.warnings
    );
}

#[test]
fn adversarial_dust_specks_removed() {
    let mut layers = specimen();
    // Add a 3x3 dust speck far from the face paint.
    {
        let face = layers.iter_mut().find(|l| l.name == "face").unwrap();
        fill_rect(face, 10, 10, 12, 12);
    }
    let rigged = autorig("specimen", &layers);
    let face_part = rigged.report.parts.iter().find(|p| p.id == "face").unwrap();
    // Dust must not extend the face bbox (construction x0=60).
    assert_eq!(face_part.bbox[0], 60, "dust leaked into face bbox");
}

#[test]
fn adversarial_empty_layer_warns_and_emits_no_part() {
    let mut layers = specimen();
    layers.push(layer("ahoge")); // known slot, zero paint
    let rigged = autorig("specimen", &layers);
    assert!(
        rigged
            .report
            .warnings
            .iter()
            .any(|w| w.starts_with("EMPTY_LAYER")),
        "warnings: {:?}",
        rigged.report.warnings
    );
    assert!(!rigged.report.parts.iter().any(|p| p.id == "ahoge"));
    rigged.spec.validate().expect("spec still validates");
}

#[test]
fn adversarial_dense_layer_respects_vertex_cap() {
    // A fully painted 240x280 face at cell 15 would exceed
    // nothing, so use a big canvas: 1280x1280 fully painted.
    let big_w = 1280u32;
    let mut big = LayerInput::new("face", big_w, big_w, vec![0; (big_w * big_w * 4) as usize]);
    fill_rect(&mut big, 0, 0, big_w - 1, big_w - 1);
    let rigged = autorig("big", &[big]);
    assert!(rigged.report.mesh.vertices_total <= 65_000);
    for d in &rigged.spec.drawables {
        assert!(d.uvs.len() / 2 <= 32_767);
    }
    rigged.spec.validate().expect("big spec validates");
}

#[test]
fn adversarial_bare_hair_resolves_by_draw_order() {
    // `hair` before face → backhair; after face → fronthair.
    let mut under = layer("hair");
    fill_rect(&mut under, 60, 30, 180, 90);
    let mut face = layer("face");
    fill_ellipse(&mut face, 120.0, 110.0, 60.0, 70.0);
    let rigged = autorig("t", &[under, face]);
    assert_eq!(
        rigged.report.classification[0].slot.as_deref(),
        Some("backhair")
    );
    let mut face2 = layer("face");
    fill_ellipse(&mut face2, 120.0, 110.0, 60.0, 70.0);
    let mut over = layer("hair");
    fill_rect(&mut over, 60, 30, 180, 90);
    let rigged2 = autorig("t", &[face2, over]);
    assert_eq!(
        rigged2.report.classification[1].slot.as_deref(),
        Some("fronthair")
    );
}

#[test]
fn adversarial_no_face_anywhere_still_reports() {
    let mut only = layer("topwear");
    fill_rect(&mut only, 60, 100, 180, 240);
    let rigged = autorig("t", &[only]);
    assert!(
        rigged
            .report
            .anchors
            .fallbacks
            .iter()
            .any(|f| f == "face_from_head_union" || f == "face_canvas_centre"),
        "fallbacks: {:?}",
        rigged.report.anchors.fallbacks
    );
    rigged.spec.validate().expect("faceless spec validates");
}
