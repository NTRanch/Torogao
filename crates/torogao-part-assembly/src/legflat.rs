//! The flat 2D leg: `part-spec/1` in the C6 schema shape
//! (parts carry pivots, palette colour lists and proportion
//! strings; no pixel payloads — the pixel shape is
//! [`crate::legpixel`]).
//!
//! Assembly = the part stack in declared draw order, each
//! part's pivot placed on the declared canvas, its palette
//! colours resolved into the palette of record. The whole
//! gates are the draw-order pair (total + agreement with the
//! authored array order) — the spec is authored in stack
//! order, so a swapped draw order breaks the agreement and
//! fails by name.
//!
//! Draw order carries SLOT semantics (C7-DIFF finding F2):
//! co-members of one swap group are never co-visible, so
//! they share their group's slot — one draw order, held in
//! common. Uniqueness is therefore required across slots,
//! not across parts: an order may be shared only by parts
//! that are all co-members of the one swap group claiming
//! that slot, and along the authored array the order must
//! be non-decreasing with equality only inside one swap
//! group. A duplicate across groups, or against an
//! ungrouped part, still fails by name. A spec with no
//! swap groups is judged exactly as the strict reading
//! judged it — same rows, same detail strings.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::common::{Result, req, req_arr, req_i64, req_str};
use crate::gates::{GateReport, GateRow};

/// Assemble a flat part-spec.
pub fn assemble(spec: &Value) -> Result<(Value, GateReport)> {
    let subject = req(spec, "subject", "part-spec")?;
    let subject_name = req_str(subject, "name", "part-spec subject")?;
    let medium = subject
        .get("medium_class")
        .and_then(Value::as_str)
        .unwrap_or("2d-flat")
        .to_string();
    let mut rows: Vec<GateRow> = Vec::new();

    let grid = req(spec, "grid", "part-spec")?;
    let canvas = req_arr(grid, "canvas_px", "part-spec grid")?;
    let (canvas_w, canvas_h) = (
        canvas.first().and_then(Value::as_f64).unwrap_or(0.0),
        canvas.get(1).and_then(Value::as_f64).unwrap_or(0.0),
    );
    let palette_ref = req(spec, "palette_ref", "part-spec")?;
    let palette_colours: HashSet<String> = req_arr(palette_ref, "colours", "palette_ref")?
        .iter()
        .filter_map(|c| c.as_str().map(|s| s.to_lowercase()))
        .collect();

    let parts = req_arr(spec, "parts", "part-spec")?;
    struct FlatPart {
        part_id: String,
        pivot: (f64, f64),
        seam_margin_px: f64,
        draw_order: i64,
        palette_colours: Vec<String>,
        proportion: String,
        swap_group: Option<String>,
        source_locator: String,
    }
    let mut flat_parts: Vec<FlatPart> = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let what = format!("parts[{i}]");
        let pivot = req(part, "pivot", &what)?;
        flat_parts.push(FlatPart {
            part_id: req_str(part, "part_id", &what)?,
            pivot: (
                pivot.get("x").and_then(Value::as_f64).unwrap_or(f64::NAN),
                pivot.get("y").and_then(Value::as_f64).unwrap_or(f64::NAN),
            ),
            seam_margin_px: part
                .get("seam_margin_px")
                .and_then(Value::as_f64)
                .unwrap_or(-1.0),
            draw_order: req_i64(part, "draw_order", &what)?,
            palette_colours: req_arr(part, "palette_colours", &what)?
                .iter()
                .filter_map(|c| c.as_str().map(str::to_string))
                .collect(),
            proportion: part
                .get("proportion")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            swap_group: part
                .get("swap_group")
                .and_then(Value::as_str)
                .map(str::to_string),
            source_locator: part
                .get("source_locator")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        });
    }

    for part in &flat_parts {
        let (x, y) = part.pivot;
        rows.push(GateRow::part(
            "PIVOT_PLACEMENT",
            &part.part_id,
            x.is_finite()
                && y.is_finite()
                && x >= 0.0
                && x <= canvas_w
                && y >= 0.0
                && y <= canvas_h,
            format!("pivot ({x}, {y}) against canvas {canvas_w}x{canvas_h}"),
        ));
        let off_palette: Vec<&String> = part
            .palette_colours
            .iter()
            .filter(|colour| !palette_colours.contains(&colour.to_lowercase()))
            .collect();
        rows.push(GateRow::part(
            "PALETTE_EXACT",
            &part.part_id,
            off_palette.is_empty(),
            if off_palette.is_empty() {
                format!(
                    "{} colour(s) resolve into the palette of record",
                    part.palette_colours.len()
                )
            } else {
                format!("off-palette colours: {off_palette:?}")
            },
        ));
        rows.push(GateRow::part(
            "SEAM_MARGIN_DECLARED",
            &part.part_id,
            part.seam_margin_px >= 0.0,
            format!(
                "seam margin {} px declared (the under-overlap completion this part was drawn with)",
                part.seam_margin_px
            ),
        ));
        rows.push(GateRow::part(
            "PROPORTION_NAMED",
            &part.part_id,
            !part.proportion.is_empty(),
            if part.proportion.is_empty() {
                "no proportion reference — the part answers to nothing".to_string()
            } else {
                format!("proportion reference: {}", part.proportion)
            },
        ));
    }

    // Draw-order pair, slot semantics (see the module doc).
    // Slots are visited in first-authored order so every
    // detail string is deterministic.
    let any_groups = flat_parts.iter().any(|part| part.swap_group.is_some());
    let mut slot_orders: Vec<i64> = Vec::new();
    for part in &flat_parts {
        if !slot_orders.contains(&part.draw_order) {
            slot_orders.push(part.draw_order);
        }
    }
    let mut shared_slots = 0usize;
    let mut illegal_duplicates: Vec<i64> = Vec::new();
    for order in &slot_orders {
        let members: Vec<&FlatPart> = flat_parts
            .iter()
            .filter(|part| part.draw_order == *order)
            .collect();
        if members.len() > 1 {
            let group = members[0].swap_group.as_deref();
            let legal = group.is_some()
                && members
                    .iter()
                    .all(|member| member.swap_group.as_deref() == group);
            if legal {
                shared_slots += 1;
            } else {
                illegal_duplicates.push(*order);
            }
        }
    }
    rows.push(GateRow::whole(
        "DRAW_ORDER_TOTAL",
        illegal_duplicates.is_empty(),
        if illegal_duplicates.is_empty() {
            if any_groups && shared_slots > 0 {
                format!(
                    "{} parts in {} slots carry unique slot draw orders; {} slot(s) shared \
                     by co-members of one swap group",
                    flat_parts.len(),
                    slot_orders.len(),
                    shared_slots
                )
            } else {
                format!("{} parts carry unique draw orders", flat_parts.len())
            }
        } else if any_groups {
            format!(
                "duplicate draw orders across slots: {illegal_duplicates:?} — an order may \
                 be shared only by co-members of one swap group"
            )
        } else {
            format!("duplicate draw orders: {illegal_duplicates:?}")
        },
    ));
    let mut agreement = true;
    let mut slot_equality = false;
    for pair in flat_parts.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        if before.draw_order < after.draw_order {
            // Rising to the next slot: always in agreement.
        } else if before.draw_order == after.draw_order
            && before.swap_group.is_some()
            && before.swap_group == after.swap_group
        {
            // Equality inside one swap group: the shared slot.
            slot_equality = true;
        } else {
            agreement = false;
        }
    }
    rows.push(GateRow::whole(
        "DRAW_ORDER_SOURCE_AGREEMENT",
        agreement,
        if agreement {
            if any_groups && slot_equality {
                "draw order does not decrease along the authored parts array; equality \
                 occurs only inside a swap group (the shared slot)"
                    .to_string()
            } else {
                "draw order strictly increases along the authored parts array".to_string()
            }
        } else if any_groups {
            "draw order does NOT follow the authored parts array under slot semantics — \
             a decrease, or equality outside one swap group (a swapped order)"
                .to_string()
        } else {
            "draw order does NOT increase along the authored parts array — a swapped order"
                .to_string()
        },
    ));

    // The sort is stable, so co-members of a swap group
    // keep their authored order inside their shared slot.
    let mut stack: Vec<&FlatPart> = flat_parts.iter().collect();
    stack.sort_by_key(|part| part.draw_order);
    let stack_json: Vec<Value> = stack
        .iter()
        .map(|part| {
            json!({
                "part_id": part.part_id,
                "draw_order": part.draw_order,
                "pivot": {"x": part.pivot.0, "y": part.pivot.1},
                "seam_margin_px": part.seam_margin_px,
                "palette_colours": part.palette_colours,
                "proportion": part.proportion,
                "swap_group": part.swap_group,
                "source_locator": part.source_locator,
            })
        })
        .collect();
    let document = json!({
        "format": "part-assembly/1",
        "spec_version": 1,
        "medium": medium,
        "subject": subject_name,
        "source_format": "part-spec/1",
        "canvas_px": [canvas_w, canvas_h],
        "stack": stack_json,
    });
    Ok((
        document,
        GateReport {
            medium,
            subject: subject_name,
            rows,
        },
    ))
}
