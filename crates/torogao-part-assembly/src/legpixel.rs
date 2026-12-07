//! The pixel leg: `part-spec/1` in the C9 manifest shape
//! (`ase-part-manifest@1` — parts carry bounds and pixel
//! payloads on a declared grid under a palette of record).
//!
//! Assembly = the painter's stack made literal: slot-owning
//! parts are composited onto the canvas in ascending draw
//! order (a part's non-transparent cells overpaint what is
//! below; swap-group variants are alternates for their base's
//! slot and are recorded, not painted). The composite is
//! part of the assembly document, hashed.
//!
//! The seam gate is the doctrine's under-overlap rule made
//! mechanical: where two parts abut, every column of the
//! shared edge must carry a pixel on at least one side — a
//! part drawn short of its seam opens a gap at assembly, and
//! the gate names the seam.
//!
//! Round-trip: the assembly document carries each part's
//! full gated field set; [`reconstruct`] rebuilds the
//! manifest projection from the assembly document alone, and
//! the ROUNDTRIP_FIELDS gate compares it field-for-field
//! with the input projection. The C9 converter's own
//! manifest → file → readback round-trip is the sibling
//! proof; this is the builder's.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::common::{Result, canonical_json, req, req_arr, req_i64, req_str, sha256_hex};
use crate::gates::{GateReport, GateRow};

/// One parsed pixel part.
struct PixelPart {
    id: String,
    bounds: (i64, i64, i64, i64),
    pivot: (i64, i64),
    seam_margin_px: i64,
    draw_order: i64,
    palette_ref: String,
    proportion_ref: String,
    swap_group: Option<String>,
    variant_of: Option<String>,
    pixels: Vec<Vec<i64>>,
}

impl PixelPart {
    /// The part's gated-field projection, in manifest shape.
    fn projection(&self) -> Value {
        json!({
            "id": self.id,
            "bounds": {"x": self.bounds.0, "y": self.bounds.1, "w": self.bounds.2, "h": self.bounds.3},
            "pivot": {"x": self.pivot.0, "y": self.pivot.1},
            "seam_margin_px": self.seam_margin_px,
            "draw_order": self.draw_order,
            "palette_ref": self.palette_ref,
            "proportion_ref": self.proportion_ref,
            "swap_group": self.swap_group,
            "variant_of": self.variant_of,
            "pixels": self.pixels,
        })
    }
}

/// Assemble a pixel manifest. Returns (assembly document
/// minus its hash block, gate report).
pub fn assemble(manifest: &Value) -> Result<(Value, GateReport)> {
    let subject = req_str(manifest, "id", "pixel manifest")?;
    let canvas = req(manifest, "canvas", "pixel manifest")?;
    let canvas_w = req_i64(canvas, "width", "canvas")?;
    let canvas_h = req_i64(canvas, "height", "canvas")?;
    let grid = req(manifest, "grid", "pixel manifest")?;
    let cell_px = req_i64(grid, "cell_px", "grid")?;
    let palette = req(manifest, "palette_of_record", "pixel manifest")?;
    let palette_id = req_str(palette, "id", "palette_of_record")?;
    let colours = req_arr(palette, "colors", "palette_of_record")?;
    let palette_len = colours.len() as i64;

    let parts_value = req_arr(manifest, "parts", "pixel manifest")?;
    let mut parts: Vec<PixelPart> = Vec::with_capacity(parts_value.len());
    for (i, part) in parts_value.iter().enumerate() {
        let what = format!("parts[{i}]");
        let bounds = req(part, "bounds", &what)?;
        let pivot = req(part, "pivot", &what)?;
        let pixel_rows = req_arr(part, "pixels", &what)?;
        let mut pixels: Vec<Vec<i64>> = Vec::with_capacity(pixel_rows.len());
        for row in pixel_rows {
            let row_values = row.as_array().ok_or_else(|| {
                crate::common::AssemblyError::new(
                    "FIELD_TYPE",
                    format!("{what}.pixels row is not an array"),
                )
            })?;
            let mut parsed_row = Vec::with_capacity(row_values.len());
            for cell in row_values {
                parsed_row.push(cell.as_i64().ok_or_else(|| {
                    crate::common::AssemblyError::new(
                        "FIELD_TYPE",
                        format!("{what}.pixels cell is not an integer"),
                    )
                })?);
            }
            pixels.push(parsed_row);
        }
        parts.push(PixelPart {
            id: req_str(part, "id", &what)?,
            bounds: (
                req_i64(bounds, "x", "bounds")?,
                req_i64(bounds, "y", "bounds")?,
                req_i64(bounds, "w", "bounds")?,
                req_i64(bounds, "h", "bounds")?,
            ),
            pivot: (req_i64(pivot, "x", "pivot")?, req_i64(pivot, "y", "pivot")?),
            seam_margin_px: req_i64(part, "seam_margin_px", &what)?,
            draw_order: req_i64(part, "draw_order", &what)?,
            palette_ref: req_str(part, "palette_ref", &what)?,
            proportion_ref: part
                .get("proportion_ref")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            swap_group: part
                .get("swap_group")
                .and_then(Value::as_str)
                .map(str::to_string),
            variant_of: part
                .get("variant_of")
                .and_then(Value::as_str)
                .map(str::to_string),
            pixels,
        });
    }

    let mut rows: Vec<GateRow> = Vec::new();
    let by_id: HashMap<&str, &PixelPart> = parts.iter().map(|p| (p.id.as_str(), p)).collect();

    // --- Per-part gates ---
    for part in &parts {
        let (bx, by, bw, bh) = part.bounds;
        rows.push(GateRow::part(
            "PIXELS_SHAPE",
            &part.id,
            part.pixels.len() as i64 == bh && part.pixels.iter().all(|row| row.len() as i64 == bw),
            format!(
                "pixel payload is {} rows x {} cols against bounds {}x{} — \
                 a part stored short of its bounds is not drawn complete",
                part.pixels.len(),
                part.pixels.first().map(|row| row.len()).unwrap_or(0),
                bw,
                bh,
            ),
        ));
        let drawn = part
            .pixels
            .iter()
            .flatten()
            .filter(|cell| **cell != 0)
            .count();
        rows.push(GateRow::part(
            "PART_DRAWN",
            &part.id,
            drawn > 0,
            format!("{drawn} non-transparent cells"),
        ));
        let off_palette = part
            .pixels
            .iter()
            .flatten()
            .filter(|cell| **cell < 0 || **cell >= palette_len)
            .count();
        rows.push(GateRow::part(
            "PALETTE_EXACT",
            &part.id,
            off_palette == 0 && part.palette_ref == palette_id,
            if off_palette == 0 && part.palette_ref == palette_id {
                format!("all cells index the palette of record {palette_id} ({palette_len} colours)")
            } else {
                format!(
                    "{off_palette} off-palette cells; palette_ref {} vs palette of record {palette_id}",
                    part.palette_ref
                )
            },
        ));
        let (px, py) = part.pivot;
        let on_grid = cell_px > 0 && px % cell_px == 0 && py % cell_px == 0;
        let in_bounds = px >= bx && px <= bx + bw && py >= by && py <= by + bh;
        let (ex, ey) = (bx + bw, by + bh);
        rows.push(GateRow::part(
            "PIVOT_PLACEMENT",
            &part.id,
            on_grid && in_bounds,
            format!(
                "pivot ({px}, {py}): {} the {cell_px}px grid, {} the part bounds \
                 ({bx}, {by})..({ex}, {ey})",
                if on_grid { "on" } else { "OFF" },
                if in_bounds { "inside" } else { "OUTSIDE" },
            ),
        ));
        rows.push(GateRow::part(
            "PROPORTION_NAMED",
            &part.id,
            !part.proportion_ref.is_empty(),
            if part.proportion_ref.is_empty() {
                "no proportion reference".to_string()
            } else {
                format!("proportion reference: {}", part.proportion_ref)
            },
        ));
    }

    // --- Whole gates ---
    let slot_owners: Vec<&PixelPart> = parts.iter().filter(|p| p.variant_of.is_none()).collect();
    let mut seen: HashSet<i64> = HashSet::new();
    let mut duplicates = Vec::new();
    for part in &slot_owners {
        if !seen.insert(part.draw_order) {
            duplicates.push(part.draw_order);
        }
    }
    let mut variant_errors: Vec<String> = Vec::new();
    for part in parts.iter().filter(|p| p.variant_of.is_some()) {
        match by_id.get(part.variant_of.as_deref().unwrap_or("")) {
            Some(base) if base.draw_order == part.draw_order => {}
            Some(base) => variant_errors.push(format!(
                "variant {} carries draw order {} but its base {} carries {}",
                part.id, part.draw_order, base.id, base.draw_order
            )),
            None => variant_errors.push(format!(
                "variant {} names missing base {:?}",
                part.id, part.variant_of
            )),
        }
    }
    rows.push(GateRow::whole(
        "DRAW_ORDER_TOTAL",
        duplicates.is_empty() && variant_errors.is_empty(),
        if duplicates.is_empty() && variant_errors.is_empty() {
            format!(
                "{} slot owners carry unique draw orders; {} variant(s) share their base's slot",
                slot_owners.len(),
                parts.len() - slot_owners.len()
            )
        } else {
            let mut detail = String::new();
            if !duplicates.is_empty() {
                detail.push_str(&format!("duplicate slot draw orders: {duplicates:?}. "));
            }
            detail.push_str(&variant_errors.join("; "));
            detail
        },
    ));
    let monotonic = slot_owners
        .windows(2)
        .all(|pair| pair[0].draw_order < pair[1].draw_order);
    rows.push(GateRow::whole(
        "DRAW_ORDER_SOURCE_AGREEMENT",
        monotonic,
        if monotonic {
            "slot draw order strictly increases along the authored parts array".to_string()
        } else {
            "slot draw order does NOT increase along the authored parts array — a swapped order"
                .to_string()
        },
    ));
    let containment_failures: Vec<String> = parts
        .iter()
        .filter(|part| {
            let (bx, by, bw, bh) = part.bounds;
            bx < 0 || by < 0 || bx + bw > canvas_w || by + bh > canvas_h
        })
        .map(|part| part.id.clone())
        .collect();
    rows.push(GateRow::whole(
        "CANVAS_CONTAINMENT",
        containment_failures.is_empty(),
        if containment_failures.is_empty() {
            format!("every part's bounds lie inside the {canvas_w}x{canvas_h} canvas")
        } else {
            format!("parts outside the canvas: {containment_failures:?}")
        },
    ));

    // Seam continuity over abutting slot-owner pairs.
    let mut seam_failures: Vec<String> = Vec::new();
    for (i, a) in slot_owners.iter().enumerate() {
        for b in slot_owners.iter().skip(i + 1) {
            check_seam(a, b, &mut seam_failures);
            check_seam(b, a, &mut seam_failures);
        }
    }
    rows.push(GateRow::whole(
        "SEAM_CONTINUITY",
        seam_failures.is_empty(),
        if seam_failures.is_empty() {
            "every abutting seam carries a pixel on at least one side at every shared column/row"
                .to_string()
        } else {
            seam_failures.join("; ")
        },
    ));

    // --- Composite ---
    let mut canvas: Vec<Vec<i64>> = vec![vec![0; canvas_w as usize]; canvas_h as usize];
    let mut ordered: Vec<&PixelPart> = slot_owners.clone();
    ordered.sort_by_key(|part| part.draw_order);
    for part in &ordered {
        let (bx, by, _, _) = part.bounds;
        for (ly, row) in part.pixels.iter().enumerate() {
            for (lx, cell) in row.iter().enumerate() {
                if *cell != 0 {
                    let (cx, cy) = (bx as usize + lx, by as usize + ly);
                    if cy < canvas.len() && cx < canvas[cy].len() {
                        canvas[cy][cx] = *cell;
                    }
                }
            }
        }
    }
    let composite_hash = sha256_hex(canonical_json(&json!(canvas)).as_bytes());

    // The assembly stack stores each part in assembly shape
    // (part_id, array-form bounds/pivot) — deliberately NOT
    // the manifest projection, so the round-trip below is a
    // real conversion, not a copy.
    let stack_json: Vec<Value> = parts
        .iter()
        .map(|part| {
            json!({
                "part_id": part.id,
                "draw_order": part.draw_order,
                "bounds": [part.bounds.0, part.bounds.1, part.bounds.2, part.bounds.3],
                "pivot": [part.pivot.0, part.pivot.1],
                "seam_margin_px": part.seam_margin_px,
                "palette_ref": part.palette_ref,
                "proportion_ref": part.proportion_ref,
                "swap_group": part.swap_group,
                "variant_of": part.variant_of,
                "pixels": part.pixels,
            })
        })
        .collect();
    let document = json!({
        "format": "part-assembly/1",
        "spec_version": 1,
        "medium": "pixel",
        "subject": subject,
        "source_format": "part-spec/1 (C9 pixel manifest shape)",
        "canvas": {"width": canvas_w, "height": canvas_h},
        "grid": {"cell_px": cell_px},
        "palette": {"id": palette_id, "colors": colours},
        "stack": stack_json,
        "composite": {
            "rows": canvas,
            "sha256": composite_hash,
        },
    });

    // Round-trip gate: rebuild the manifest projection from
    // the assembly document alone, compare field-for-field,
    // and re-composite the reconstructed parts — the
    // re-composite must hash to the assembly's composite.
    let reconstructed = reconstruct(&document);
    let input_projection: Vec<Value> = parts.iter().map(|part| part.projection()).collect();
    let recomposite_hash = recomposite(&reconstructed, canvas_w, canvas_h);
    let roundtrip_ok = reconstructed == input_projection && recomposite_hash == composite_hash;
    rows.push(GateRow::whole(
        "ROUNDTRIP_FIELDS",
        roundtrip_ok,
        if roundtrip_ok {
            format!(
                "{} parts reconstructed from the assembly document match the input manifest \
                 field-for-field, and their re-composite hashes to the assembly composite",
                parts.len()
            )
        } else {
            "the assembly document does not reconstruct the input manifest's gated fields \
             (or the re-composite diverges)"
                .to_string()
        },
    ));

    Ok((
        document,
        GateReport {
            medium: "pixel".to_string(),
            subject,
            rows,
        },
    ))
}

/// Rebuild the per-part gated-field projections (manifest
/// shape) from an assembly document (pixel medium). This is
/// the disassembly half of the round-trip: it reads only the
/// assembly document, never the source manifest, and converts
/// the assembly's array-form bounds/pivots back to the
/// manifest's object form.
pub fn reconstruct(document: &Value) -> Vec<Value> {
    let Some(stack) = document.get("stack").and_then(Value::as_array) else {
        return Vec::new();
    };
    stack
        .iter()
        .map(|row| {
            let bounds = row.get("bounds").and_then(Value::as_array);
            let pivot = row.get("pivot").and_then(Value::as_array);
            let at = |arr: Option<&Vec<Value>>, index: usize| {
                arr.and_then(|a| a.get(index))
                    .cloned()
                    .unwrap_or(Value::Null)
            };
            json!({
                "id": row.get("part_id").cloned().unwrap_or(Value::Null),
                "bounds": {
                    "x": at(bounds, 0), "y": at(bounds, 1),
                    "w": at(bounds, 2), "h": at(bounds, 3),
                },
                "pivot": {"x": at(pivot, 0), "y": at(pivot, 1)},
                "seam_margin_px": row.get("seam_margin_px").cloned().unwrap_or(Value::Null),
                "draw_order": row.get("draw_order").cloned().unwrap_or(Value::Null),
                "palette_ref": row.get("palette_ref").cloned().unwrap_or(Value::Null),
                "proportion_ref": row.get("proportion_ref").cloned().unwrap_or(Value::Null),
                "swap_group": row.get("swap_group").cloned().unwrap_or(Value::Null),
                "variant_of": row.get("variant_of").cloned().unwrap_or(Value::Null),
                "pixels": row.get("pixels").cloned().unwrap_or(Value::Null),
            })
        })
        .collect()
}

/// Re-composite manifest projections (the painter's stack
/// over slot owners in ascending draw order) and hash the
/// result — the round-trip's independent evidence.
fn recomposite(projections: &[Value], canvas_w: i64, canvas_h: i64) -> String {
    let mut owners: Vec<&Value> = projections
        .iter()
        .filter(|p| p.get("variant_of").map(Value::is_null).unwrap_or(true))
        .collect();
    owners.sort_by_key(|p| p.get("draw_order").and_then(Value::as_i64).unwrap_or(0));
    let mut canvas: Vec<Vec<i64>> = vec![vec![0; canvas_w as usize]; canvas_h as usize];
    for part in owners {
        let (bx, by) = (
            part.get("bounds")
                .and_then(|b| b.get("x"))
                .and_then(Value::as_i64)
                .unwrap_or(0),
            part.get("bounds")
                .and_then(|b| b.get("y"))
                .and_then(Value::as_i64)
                .unwrap_or(0),
        );
        if let Some(rows) = part.get("pixels").and_then(Value::as_array) {
            for (ly, row) in rows.iter().enumerate() {
                if let Some(cells) = row.as_array() {
                    for (lx, cell) in cells.iter().enumerate() {
                        let value = cell.as_i64().unwrap_or(0);
                        if value != 0 {
                            let (cx, cy) = (bx as usize + lx, by as usize + ly);
                            if cy < canvas.len() && cx < canvas[cy].len() {
                                canvas[cy][cx] = value;
                            }
                        }
                    }
                }
            }
        }
    }
    sha256_hex(canonical_json(&json!(canvas)).as_bytes())
}

/// Check one directed abutment: `upper`'s bottom edge against
/// `lower`'s top edge (and the horizontal analogue is the
/// same call with the pair's roles read on the other axis —
/// handled by the second loop below via transposed reads).
fn check_seam(a: &PixelPart, b: &PixelPart, failures: &mut Vec<String>) {
    let (ax, ay, aw, ah) = a.bounds;
    let (bx, by, bw, bh) = b.bounds;
    // Vertical abutment: a directly above b.
    if ay + ah == by {
        let lo = ax.max(bx);
        let hi = (ax + aw).min(bx + bw);
        for column in lo..hi {
            let a_cell = a
                .pixels
                .get((ah - 1) as usize)
                .and_then(|row| row.get((column - ax) as usize))
                .copied()
                .unwrap_or(0);
            let b_cell = b
                .pixels
                .first()
                .and_then(|row| row.get((column - bx) as usize))
                .copied()
                .unwrap_or(0);
            if a_cell == 0 && b_cell == 0 {
                failures.push(format!(
                    "seam {}|{} opens at column {column}: both sides transparent",
                    a.id, b.id
                ));
                return;
            }
        }
    }
    // Horizontal abutment: a directly left of b.
    if ax + aw == bx {
        let lo = ay.max(by);
        let hi = (ay + ah).min(by + bh);
        for row in lo..hi {
            let a_cell = a
                .pixels
                .get((row - ay) as usize)
                .and_then(|r| r.get((aw - 1) as usize))
                .copied()
                .unwrap_or(0);
            let b_cell = b
                .pixels
                .get((row - by) as usize)
                .and_then(|r| r.first())
                .copied()
                .unwrap_or(0);
            if a_cell == 0 && b_cell == 0 {
                failures.push(format!(
                    "seam {}|{} opens at row {row}: both sides transparent",
                    a.id, b.id
                ));
                return;
            }
        }
    }
}
