//! Occlusion-evidence draw-order derivation and
//! adjustment-record validation for separable-part puppets.
//!
//! Clean-room estate implementation (2026-12-07), written from
//! the *mechanisms* described in the spine-animation-ai review
//! (see `~/workspace/spine-animation-ai-review-20261207/`):
//! pairwise occlusion evidence read off an assembled reference
//! image, and an original/delta/final adjustment record. No
//! upstream code, text, or assets are reproduced; the upstream
//! licence (PolyForm Noncommercial 1.0) bars code-level reuse
//! and none was taken. Two deliberate estate strengthenings over
//! the reviewed mechanism's published shape: the pairwise
//! evidence is resolved as a directed graph and topologically
//! sorted — a cycle is a named refusal, never a silently
//! mis-ordered list — and pairs whose evidence is indecisive
//! are reported as unresolved, never ordered by default.
//!
//! Determinism: identical inputs produce byte-identical
//! documents (sorted iteration everywhere; the twin-run test
//! below is the standing proof).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::common::{AssemblyError, Result};

/// Minimum usable overlap samples before a pair may be called.
const MIN_SAMPLES: u32 = 8;
/// A sampled pixel votes only when one part's colour is closer
/// to the reference by more than this RGB distance.
const VOTE_MARGIN: f64 = 5.0;
/// Sample budget per overlapping pair (the sampling stride is
/// derived from the overlap area against this bound).
const SAMPLE_BUDGET: u32 = 1024;
/// Tolerance for adjustment-record final == original + delta.
const FINAL_TOLERANCE: f64 = 1e-6;

/// One part placed on the reference canvas: RGBA8 pixels at
/// exactly `width` x `height` (the caller fits the source image
/// to the placed size).
#[derive(Debug, Clone)]
pub struct PartPlacement {
    /// Part name (the slot/part identity).
    pub name: String,
    /// Left edge on the reference canvas.
    pub x: i64,
    /// Top edge on the reference canvas.
    pub y: i64,
    /// Placed width in pixels.
    pub width: u32,
    /// Placed height in pixels.
    pub height: u32,
    /// RGBA8 pixels, row-major, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

fn rgba_at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [
        pixels[idx],
        pixels[idx + 1],
        pixels[idx + 2],
        pixels[idx + 3],
    ]
}

fn colour_distance(a: [u8; 4], b: [u8; 4]) -> f64 {
    let dr = a[0] as f64 - b[0] as f64;
    let dg = a[1] as f64 - b[1] as f64;
    let db = a[2] as f64 - b[2] as f64;
    (dr * dr + dg * dg + db * db).sqrt()
}

/// Pairwise occlusion evidence between two placed parts,
/// sampled over their overlap on the reference canvas.
struct PairEvidence {
    /// Usable samples (both parts and the reference opaque).
    samples: u32,
    /// Samples voting for the first part being on top.
    votes_first: u32,
    /// Samples voting for the second part being on top.
    votes_second: u32,
    /// Whether the placed rectangles overlap at all.
    overlaps: bool,
}

fn pair_evidence(
    reference: &[u8],
    ref_width: u32,
    ref_height: u32,
    a: &PartPlacement,
    b: &PartPlacement,
) -> PairEvidence {
    let ox1 = a.x.max(b.x);
    let oy1 = a.y.max(b.y);
    let ox2 = (a.x + a.width as i64).min(b.x + b.width as i64);
    let oy2 = (a.y + a.height as i64).min(b.y + b.height as i64);
    if ox1 >= ox2 || oy1 >= oy2 {
        return PairEvidence {
            samples: 0,
            votes_first: 0,
            votes_second: 0,
            overlaps: false,
        };
    }
    let area = ((ox2 - ox1) * (oy2 - oy1)) as u32;
    let stride = ((area as f64 / SAMPLE_BUDGET as f64).sqrt().ceil() as i64).max(1);
    let mut ev = PairEvidence {
        samples: 0,
        votes_first: 0,
        votes_second: 0,
        overlaps: true,
    };
    let mut sy = oy1;
    while sy < oy2 {
        let mut sx = ox1;
        while sx < ox2 {
            if sx >= 0 && sy >= 0 && (sx as u32) < ref_width && (sy as u32) < ref_height {
                let rp = rgba_at(reference, ref_width, sx as u32, sy as u32);
                if rp[3] >= 128 {
                    let ap = rgba_at(&a.rgba, a.width, (sx - a.x) as u32, (sy - a.y) as u32);
                    let bp = rgba_at(&b.rgba, b.width, (sx - b.x) as u32, (sy - b.y) as u32);
                    if ap[3] >= 128 && bp[3] >= 128 {
                        let da = colour_distance(rp, ap);
                        let db = colour_distance(rp, bp);
                        ev.samples += 1;
                        if da < db - VOTE_MARGIN {
                            ev.votes_first += 1;
                        } else if db < da - VOTE_MARGIN {
                            ev.votes_second += 1;
                        }
                    }
                }
            }
            sx += stride;
        }
        sy += stride;
    }
    ev
}

/// Derive a back-to-front draw order for placed parts from
/// occlusion evidence in the assembled reference image.
///
/// Returns a `draw-order-derivation/1` document: the order,
/// the decisive pairwise edges with their evidence counts,
/// and every overlapping pair the evidence could not decide
/// (`evidence_complete` is false when any exist). A cyclic
/// evidence graph is refused as `DRAW_ORDER_CYCLE`, naming
/// the parts on the cycle — the derivation never emits an
/// order its own evidence contradicts.
pub fn derive_draw_order(
    reference: &[u8],
    ref_width: u32,
    ref_height: u32,
    parts: &[PartPlacement],
) -> Result<Value> {
    if reference.len() != (ref_width * ref_height * 4) as usize {
        return Err(AssemblyError::new(
            "REFERENCE_SHAPE",
            "reference pixel buffer does not match its dimensions",
        ));
    }
    let mut names: Vec<String> = parts.iter().map(|p| p.name.clone()).collect();
    names.sort();
    if names.windows(2).any(|w| w[0] == w[1]) {
        return Err(AssemblyError::new(
            "DUPLICATE_PART",
            "two placed parts share a name",
        ));
    }
    for part in parts {
        if part.rgba.len() != (part.width * part.height * 4) as usize {
            return Err(AssemblyError::new(
                "PART_SHAPE",
                format!(
                    "part '{}' pixel buffer does not match its placed size",
                    part.name
                ),
            ));
        }
    }
    // Edges: (over, under, votes for over, votes for under) —
    // `over` draws later (more front).
    let mut edges: Vec<(String, String, u32, u32, u32)> = Vec::new();
    let mut unresolved: Vec<(String, String)> = Vec::new();
    for i in 0..parts.len() {
        for j in (i + 1)..parts.len() {
            let (a, b) = (&parts[i], &parts[j]);
            let ev = pair_evidence(reference, ref_width, ref_height, a, b);
            if !ev.overlaps {
                continue;
            }
            // Decisiveness is judged over *cast* votes: a
            // third part painting part of the overlap makes
            // those samples abstain (equal distance to both),
            // and an abstention is not evidence against.
            let cast = ev.votes_first + ev.votes_second;
            let decisive = ev.samples >= MIN_SAMPLES
                && cast > 0
                && ev.votes_first != ev.votes_second
                && (ev.votes_first.max(ev.votes_second) as u64) * 5 >= (cast as u64) * 3;
            if decisive {
                if ev.votes_first > ev.votes_second {
                    edges.push((
                        a.name.clone(),
                        b.name.clone(),
                        ev.votes_first,
                        ev.votes_second,
                        ev.samples,
                    ));
                } else {
                    edges.push((
                        b.name.clone(),
                        a.name.clone(),
                        ev.votes_second,
                        ev.votes_first,
                        ev.samples,
                    ));
                }
            } else {
                let (lo, hi) = if a.name <= b.name {
                    (a.name.clone(), b.name.clone())
                } else {
                    (b.name.clone(), a.name.clone())
                };
                unresolved.push((lo, hi));
            }
        }
    }
    // Topological sort (Kahn), lexicographic tie-break:
    // an `under` part is emitted before everything over it.
    let mut must_precede: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for name in &names {
        must_precede.insert(name.clone(), BTreeSet::new());
    }
    for (over, under, _, _, _) in &edges {
        must_precede
            .get_mut(over)
            .expect("edge names come from the part set")
            .insert(under.clone());
    }
    let mut order: Vec<String> = Vec::new();
    let mut placed: BTreeSet<String> = BTreeSet::new();
    loop {
        let next = names.iter().find(|name| {
            !placed.contains(*name) && must_precede[*name].iter().all(|pre| placed.contains(pre))
        });
        match next {
            Some(name) => {
                placed.insert(name.clone());
                order.push(name.clone());
            }
            None => break,
        }
    }
    if order.len() != names.len() {
        let stuck: Vec<&str> = names
            .iter()
            .filter(|n| !placed.contains(*n))
            .map(String::as_str)
            .collect();
        return Err(AssemblyError::new(
            "DRAW_ORDER_CYCLE",
            format!("occlusion evidence is cyclic among: {}", stuck.join(", ")),
        ));
    }
    let edge_docs: Vec<Value> = edges
        .iter()
        .map(|(over, under, votes_over, votes_under, samples)| {
            json!({
                "over": over,
                "samples": samples,
                "under": under,
                "votes_over": votes_over,
                "votes_under": votes_under,
            })
        })
        .collect();
    Ok(json!({
        "draw_order": order,
        "edges": edge_docs,
        "evidence_complete": unresolved.is_empty(),
        "format": "draw-order-derivation/1",
        "unresolved_pairs": unresolved
            .iter()
            .map(|(a, b)| json!([a, b]))
            .collect::<Vec<_>>(),
    }))
}

/// Load a PNG file as RGBA8 pixels: (width, height, bytes).
pub fn load_rgba_png(path: &str) -> Result<(u32, u32, Vec<u8>)> {
    let img = image::open(path)
        .map_err(|e| AssemblyError::new("IMAGE_LOAD", format!("cannot load '{path}': {e}")))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}

/// Fit RGBA8 pixels to a placed size (Lanczos3 resampling —
/// the placed size is the size the part occupies on the
/// assembled reference, so evidence sampling reads the same
/// pixels the reference shows).
pub fn fit_rgba(pixels: &[u8], width: u32, height: u32, target_w: u32, target_h: u32) -> Vec<u8> {
    if width == target_w && height == target_h {
        return pixels.to_vec();
    }
    let img = image::RgbaImage::from_raw(width, height, pixels.to_vec())
        .expect("caller guarantees buffer shape");
    image::imageops::resize(
        &img,
        target_w,
        target_h,
        image::imageops::FilterType::Lanczos3,
    )
    .into_raw()
}

/// Validate an adjustment record: per part, the original
/// offset, the applied delta, and the final offset, plus an
/// optional whole-puppet draw order. The estate record shape
/// (`adjustment-record/1`) extends the reviewed mechanism's
/// format in one named way: rotation is carried through to
/// the final offset (`original_offset.rot` /
/// `final_offset.rot`), so a rotation delta is verifiable
/// rather than recorded-and-dropped.
///
/// The verdict is data: `valid` plus every problem found,
/// each with a stable code. A part reviewed and left alone
/// (zero delta) is reported `reviewed_unchanged` — presence
/// in the record is the review evidence, per the mechanism.
pub fn validate_adjustment_record(record: &Value) -> Value {
    let mut problems: Vec<Value> = Vec::new();
    let mut problem = |code: &str, severity: &str, part: Option<&str>, detail: String| {
        problems.push(json!({
            "code": code,
            "detail": detail,
            "part": part,
            "severity": severity,
        }));
    };
    let Some(adjustments) = record.get("adjustments").and_then(Value::as_object) else {
        problem(
            "STRUCTURE",
            "error",
            None,
            "record carries no 'adjustments' object".to_string(),
        );
        return validation_doc(problems, Vec::new(), false, false);
    };
    let mut keys: Vec<&String> = adjustments.keys().collect();
    keys.sort();
    let mut part_rows: Vec<Value> = Vec::new();
    for name in &keys {
        let entry = &adjustments[*name];
        let field = |obj: Option<&Value>, key: &str| -> Option<f64> {
            obj.and_then(|o| o.get(key)).and_then(Value::as_f64)
        };
        let original = entry.get("original_offset");
        let delta = entry.get("user_offset");
        let final_ = entry.get("final_offset");
        let (ox, oy) = (field(original, "x"), field(original, "y"));
        let (dx, dy) = (field(delta, "dx"), field(delta, "dy"));
        let (fx, fy) = (field(final_, "x"), field(final_, "y"));
        if ox.is_none()
            || oy.is_none()
            || dx.is_none()
            || dy.is_none()
            || fx.is_none()
            || fy.is_none()
        {
            problem(
                "MISSING_FIELD",
                "error",
                Some(name),
                "original_offset{x,y}, user_offset{dx,dy} and final_offset{x,y} are all required"
                    .to_string(),
            );
            continue;
        }
        let (ox, oy, dx, dy, fx, fy) = (
            ox.unwrap(),
            oy.unwrap(),
            dx.unwrap(),
            dy.unwrap(),
            fx.unwrap(),
            fy.unwrap(),
        );
        let drot = field(delta, "drot").unwrap_or(0.0);
        if (fx - (ox + dx)).abs() > FINAL_TOLERANCE {
            problem(
                "FINAL_X_MISMATCH",
                "error",
                Some(name),
                format!("final x {fx} != original {ox} + delta {dx}"),
            );
        }
        if (fy - (oy + dy)).abs() > FINAL_TOLERANCE {
            problem(
                "FINAL_Y_MISMATCH",
                "error",
                Some(name),
                format!("final y {fy} != original {oy} + delta {dy}"),
            );
        }
        let orot = field(original, "rot");
        let frot = field(final_, "rot");
        if let (Some(orot), Some(frot)) = (orot, frot) {
            if (frot - (orot + drot)).abs() > FINAL_TOLERANCE {
                problem(
                    "FINAL_ROT_MISMATCH",
                    "error",
                    Some(name),
                    format!("final rot {frot} != original {orot} + delta {drot}"),
                );
            }
        } else if drot != 0.0 {
            problem(
                "ROT_UNVERIFIABLE",
                "error",
                Some(name),
                "a rotation delta is recorded but original/final rotation are not both carried"
                    .to_string(),
            );
        }
        part_rows.push(json!({
            "final": {"rot": frot, "x": fx, "y": fy},
            "name": name,
            "reviewed_unchanged": dx == 0.0 && dy == 0.0 && drot == 0.0,
        }));
    }
    let mut draw_order_present = false;
    let mut draw_order_ok = false;
    if let Some(given) = record.get("draw_order") {
        draw_order_present = true;
        match given.as_array() {
            Some(items) => {
                let mut seen: BTreeSet<String> = BTreeSet::new();
                let mut shape_ok = true;
                for item in items {
                    match item.as_str() {
                        Some(s) => {
                            if !seen.insert(s.to_string()) {
                                problem(
                                    "DRAW_ORDER_DUPLICATE",
                                    "error",
                                    None,
                                    format!("draw_order repeats '{s}'"),
                                );
                                shape_ok = false;
                            }
                        }
                        None => {
                            problem(
                                "DRAW_ORDER_SHAPE",
                                "error",
                                None,
                                "draw_order entries must be part names".to_string(),
                            );
                            shape_ok = false;
                        }
                    }
                }
                let wanted: BTreeSet<String> = keys.iter().map(|k| k.to_string()).collect();
                if shape_ok && seen != wanted {
                    let missing: Vec<&String> = wanted.difference(&seen).collect();
                    let extra: Vec<&String> = seen.difference(&wanted).collect();
                    problem(
                        "DRAW_ORDER_NOT_PERMUTATION",
                        "error",
                        None,
                        format!(
                            "draw_order is not a permutation of the adjusted parts (missing: {missing:?}, extra: {extra:?})"
                        ),
                    );
                } else if shape_ok {
                    draw_order_ok = true;
                }
            }
            None => problem(
                "DRAW_ORDER_SHAPE",
                "error",
                None,
                "draw_order must be an array of part names".to_string(),
            ),
        }
    }
    validation_doc(problems, part_rows, draw_order_present, draw_order_ok)
}

fn validation_doc(
    problems: Vec<Value>,
    part_rows: Vec<Value>,
    draw_order_present: bool,
    draw_order_ok: bool,
) -> Value {
    let valid = !problems
        .iter()
        .any(|p| p.get("severity").and_then(Value::as_str) == Some("error"));
    json!({
        "draw_order": {"ok": draw_order_ok, "present": draw_order_present},
        "format": "adjustment-record-validation/1",
        "parts": part_rows,
        "problems": problems,
        "valid": valid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut v = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..(width * height) {
            v.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        v
    }

    fn part(name: &str, x: i64, y: i64, w: u32, h: u32, rgb: [u8; 3]) -> PartPlacement {
        PartPlacement {
            name: name.to_string(),
            x,
            y,
            width: w,
            height: h,
            rgba: solid(w, h, rgb),
        }
    }

    /// Composite parts back-to-front onto a transparent canvas
    /// (the test's own painter — ground truth by construction).
    fn composite(width: u32, height: u32, back_to_front: &[&PartPlacement]) -> Vec<u8> {
        let mut canvas = vec![0u8; (width * height * 4) as usize];
        for p in back_to_front {
            for py in 0..p.height {
                for px in 0..p.width {
                    let cx = p.x + px as i64;
                    let cy = p.y + py as i64;
                    if cx < 0 || cy < 0 || cx as u32 >= width || cy as u32 >= height {
                        continue;
                    }
                    let src = rgba_at(&p.rgba, p.width, px, py);
                    if src[3] < 128 {
                        continue;
                    }
                    let idx = ((cy as u32 * width + cx as u32) * 4) as usize;
                    canvas[idx..idx + 4].copy_from_slice(&src);
                }
            }
        }
        canvas
    }

    #[test]
    fn planted_stack_derives_true_order() {
        // Ground truth by construction: blue back, green mid,
        // red front, all mutually overlapping.
        let blue = part("blue", 0, 0, 40, 40, [0, 0, 200]);
        let green = part("green", 10, 10, 40, 40, [0, 200, 0]);
        let red = part("red", 20, 20, 40, 40, [200, 0, 0]);
        let reference = composite(80, 80, &[&blue, &green, &red]);
        let doc = derive_draw_order(&reference, 80, 80, &[red, blue, green])
            .expect("derivation succeeds");
        assert_eq!(
            doc["draw_order"],
            json!(["blue", "green", "red"]),
            "derived order must equal the painted order: {doc}"
        );
        assert_eq!(doc["evidence_complete"], json!(true));
    }

    #[test]
    fn planted_cycle_is_refused_by_name() {
        // Three parts; each pair overlaps in a *distinct*
        // region whose reference colour crowns a different
        // winner, cyclically: a over b, b over c, c over a.
        let a = part("a", 0, 0, 30, 30, [200, 0, 0]);
        let b = part("b", 20, 0, 30, 25, [0, 200, 0]);
        let c = part("c", 10, 20, 30, 30, [0, 0, 200]);
        let mut reference = composite(60, 60, &[&a, &b, &c]);
        // a∩b only (x 20..30, y 0..20): paint a's colour.
        paint(&mut reference, 60, 20, 0, 10, 20, [200, 0, 0]);
        // b∩c band (x 20..40, y 20..25): paint b's colour.
        paint(&mut reference, 60, 20, 20, 20, 5, [0, 200, 0]);
        // c∩a only (x 10..20, y 20..30): paint c's colour.
        paint(&mut reference, 60, 10, 20, 10, 10, [0, 0, 200]);
        let err = derive_draw_order(&reference, 60, 60, &[a, b, c])
            .expect_err("cyclic evidence must refuse");
        assert_eq!(err.name, "DRAW_ORDER_CYCLE", "{err}");
    }

    fn paint(canvas: &mut [u8], width: u32, x: u32, y: u32, w: u32, h: u32, rgb: [u8; 3]) {
        for py in y..(y + h) {
            for px in x..(x + w) {
                let idx = ((py * width + px) * 4) as usize;
                canvas[idx..idx + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
    }

    #[test]
    fn non_overlapping_pair_is_unconstrained_not_unresolved() {
        let a = part("a", 0, 0, 10, 10, [200, 0, 0]);
        let b = part("b", 40, 40, 10, 10, [0, 200, 0]);
        let reference = composite(60, 60, &[&a, &b]);
        let doc = derive_draw_order(&reference, 60, 60, &[b, a]).expect("ok");
        assert_eq!(doc["evidence_complete"], json!(true));
        assert_eq!(doc["unresolved_pairs"], json!([]));
    }

    #[test]
    fn twin_run_is_byte_identical() {
        let blue = part("blue", 0, 0, 40, 40, [0, 0, 200]);
        let red = part("red", 20, 20, 40, 40, [200, 0, 0]);
        let reference = composite(80, 80, &[&blue, &red]);
        let one = derive_draw_order(&reference, 80, 80, &[red.clone(), blue.clone()]).expect("ok");
        let two = derive_draw_order(&reference, 80, 80, &[red, blue]).expect("ok");
        assert_eq!(one.to_string(), two.to_string());
    }

    #[test]
    fn adjustment_record_valid_and_tamper_trips() {
        let good = json!({
            "adjustments": {
                "head": {
                    "original_offset": {"x": 3.0, "y": 20.5, "rot": 0.0},
                    "user_offset": {"dx": -18.3, "dy": -2.0, "drot": 5.0},
                    "final_offset": {"x": -15.3, "y": 18.5, "rot": 5.0}
                },
                "torso": {
                    "original_offset": {"x": 25.5, "y": 105.0},
                    "user_offset": {"dx": 0.0, "dy": 0.0, "drot": 0.0},
                    "final_offset": {"x": 25.5, "y": 105.0}
                }
            },
            "draw_order": ["torso", "head"]
        });
        let doc = validate_adjustment_record(&good);
        assert_eq!(doc["valid"], json!(true), "{doc}");
        assert_eq!(doc["parts"][1]["reviewed_unchanged"], json!(true));

        let mut bad = good.clone();
        bad["adjustments"]["head"]["final_offset"]["x"] = json!(0.0);
        let doc = validate_adjustment_record(&bad);
        assert_eq!(doc["valid"], json!(false));
        assert!(
            doc["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["code"] == "FINAL_X_MISMATCH"),
            "{doc}"
        );

        let mut bad_order = good.clone();
        bad_order["draw_order"] = json!(["head"]);
        let doc = validate_adjustment_record(&bad_order);
        assert_eq!(doc["valid"], json!(false));
        assert!(
            doc["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["code"] == "DRAW_ORDER_NOT_PERMUTATION"),
            "{doc}"
        );

        let mut dropped_rot = good.clone();
        dropped_rot["adjustments"]["head"]["final_offset"]
            .as_object_mut()
            .unwrap()
            .remove("rot");
        let doc = validate_adjustment_record(&dropped_rot);
        assert_eq!(doc["valid"], json!(false));
        assert!(
            doc["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["code"] == "ROT_UNVERIFIABLE"),
            "{doc}"
        );
    }
}
