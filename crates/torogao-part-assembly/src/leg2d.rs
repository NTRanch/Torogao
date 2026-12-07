//! The Live2D-class leg: `cubism-creation-handoff/1` (the F3
//! packet shape — the Live2D instance of the C6 hand-off
//! contract).
//!
//! Assembly = the drawable stack in render order, every
//! drawable bound to its part and its deformer, every
//! deformer chain closing on a root. moc3 geometry is not in
//! the packet (G3), so the whole-assembly silhouette gate is
//! the count reconciliation against the census of record the
//! packet itself carries (`counts_verified`): the assembled
//! stack must account for every part, drawable, deformer and
//! parameter the census measured — an assembly that drops a
//! drawable fails by count, by name.
//!
//! Draw order has two independent witnesses in the packet:
//! each drawable's `render_order_position`, and the moc3
//! draw-order group table's `objects_in_render_order`. The
//! gate cross-checks them — sorted-by-position must equal
//! the table's sequence exactly.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::common::{Result, req_arr, req_str};
use crate::gates::{GateReport, GateRow};

/// Assemble a Cubism hand-off packet.
pub fn assemble(packet: &Value) -> Result<(Value, GateReport)> {
    let subject = packet
        .get("subject")
        .ok_or_else(|| {
            crate::common::AssemblyError::new("MISSING_FIELD", "packet carries no subject")
        })
        .and_then(|subject| req_str(subject, "name", "packet subject"))?;
    let mut rows: Vec<GateRow> = Vec::new();

    let parts = req_arr(packet, "parts", "packet")?;
    let drawables = req_arr(packet, "drawables", "packet")?;
    let deformers = req_arr(packet, "deformers", "packet")?;
    let parameters = req_arr(packet, "parameters", "packet")?;

    let part_ids: HashSet<String> = parts
        .iter()
        .filter_map(|part| {
            part.get("part_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let deformer_ids: HashSet<String> = deformers
        .iter()
        .filter_map(|d| {
            d.get("deformer_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let part_parent: HashMap<String, Option<String>> = parts
        .iter()
        .filter_map(|part| {
            let id = part.get("part_id").and_then(Value::as_str)?;
            let parent = part
                .get("parent_part_id")
                .and_then(Value::as_str)
                .map(str::to_string);
            Some((id.to_string(), parent))
        })
        .collect();
    let deformer_parent: HashMap<String, Option<String>> = deformers
        .iter()
        .filter_map(|d| {
            let id = d.get("deformer_id").and_then(Value::as_str)?;
            let parent = d
                .get("parent_deformer_id")
                .and_then(Value::as_str)
                .map(str::to_string);
            Some((id.to_string(), parent))
        })
        .collect();

    // Per-part gates: the part tree closes.
    for part in parts {
        let part_id = part
            .get("part_id")
            .and_then(Value::as_str)
            .unwrap_or("<unnamed>");
        let (closes, detail) = chain_closes(&part_parent, part_id);
        rows.push(GateRow::part("PART_TREE_CLOSES", part_id, closes, detail));
    }
    // Per-deformer gates: every deformer chain closes.
    for deformer in deformers {
        let deformer_id = deformer
            .get("deformer_id")
            .and_then(Value::as_str)
            .unwrap_or("<unnamed>");
        let (closes, detail) = chain_closes(&deformer_parent, deformer_id);
        rows.push(GateRow::part(
            "DEFORMER_CHAIN_CLOSES",
            deformer_id,
            closes,
            detail,
        ));
    }
    // Per-drawable gates: parents resolve.
    for drawable in drawables {
        let drawable_id = drawable
            .get("drawable_id")
            .and_then(Value::as_str)
            .unwrap_or("<unnamed>");
        let part_ok = drawable
            .get("parent_part_id")
            .and_then(Value::as_str)
            .map(|id| part_ids.contains(id))
            .unwrap_or(false);
        let deformer_ok = match drawable.get("parent_deformer_id").and_then(Value::as_str) {
            Some(id) => deformer_ids.contains(id),
            None => false,
        };
        rows.push(GateRow::part(
            "DRAWABLE_PARENT_RESOLVES",
            drawable_id,
            part_ok && deformer_ok,
            format!(
                "parent part {} / parent deformer {}",
                if part_ok { "resolves" } else { "MISSING" },
                if deformer_ok { "resolves" } else { "MISSING" },
            ),
        ));
    }

    // Whole: draw-order cross-check between the two witnesses.
    let table_order: Vec<String> = packet
        .get("draw_order")
        .and_then(|d| d.get("objects_in_render_order"))
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|e| {
                    e.get("drawable_id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    let mut by_position: Vec<&Value> = drawables.iter().collect();
    by_position.sort_by_key(|d| {
        d.get("render_order_position")
            .and_then(Value::as_i64)
            .unwrap_or(i64::MAX)
    });
    let position_order: Vec<String> = by_position
        .iter()
        .filter_map(|d| {
            d.get("drawable_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    rows.push(GateRow::whole(
        "DRAW_ORDER_SOURCE_AGREEMENT",
        !table_order.is_empty() && table_order == position_order,
        if table_order == position_order {
            format!(
                "{} drawables: the moc3 draw-order table and the render-order positions agree exactly",
                table_order.len()
            )
        } else {
            "the moc3 draw-order table disagrees with the drawables' render-order positions"
                .to_string()
        },
    ));

    // Whole: counts reconcile with the census of record.
    let counts = packet.get("counts_verified");
    let count_of = |field: &str| counts.and_then(|c| c.get(field)).and_then(Value::as_i64);
    let reconciles = count_of("parts") == Some(parts.len() as i64)
        && count_of("drawables") == Some(drawables.len() as i64)
        && count_of("deformers") == Some(deformers.len() as i64)
        && count_of("parameters") == Some(parameters.len() as i64);
    rows.push(GateRow::whole(
        "ASSEMBLY_COUNTS_RECONCILE",
        reconciles,
        format!(
            "assembled {} parts / {} drawables / {} deformers / {} parameters against \
             counts_verified ({} / {} / {} / {}) — G3: moc3 geometry is not in the packet, \
             so counts are the silhouette evidence this shape carries",
            parts.len(),
            drawables.len(),
            deformers.len(),
            parameters.len(),
            count_of("parts")
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".into()),
            count_of("drawables")
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".into()),
            count_of("deformers")
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".into()),
            count_of("parameters")
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".into()),
        ),
    ));

    // Assembly document: the stack in render order.
    let stack_json: Vec<Value> = by_position
        .iter()
        .map(|drawable| {
            json!({
                "drawable_id": drawable.get("drawable_id"),
                "render_order_position": drawable.get("render_order_position"),
                "parent_part_id": drawable.get("parent_part_id"),
                "parent_deformer_id": drawable.get("parent_deformer_id"),
                "vertex_count": drawable.get("vertex_count"),
                "texture_number": drawable.get("texture_number"),
                "draw_order_group": drawable
                    .get("keyform_draw_orders")
                    .and_then(Value::as_array)
                    .and_then(|orders| orders.first())
                    .cloned()
                    .unwrap_or(Value::Null),
            })
        })
        .collect();
    let document = json!({
        "format": "part-assembly/1",
        "spec_version": 1,
        "medium": "live2d",
        "subject": subject,
        "source_format": "cubism-creation-handoff/1",
        "stack": stack_json,
        "parts": parts,
        "deformers": deformers,
        "parameter_count": parameters.len(),
        "canvas": packet.get("canvas").cloned().unwrap_or(Value::Null),
        "gaps": packet.get("gaps").cloned().unwrap_or_else(|| json!([])),
    });
    Ok((
        document,
        GateReport {
            medium: "live2d".to_string(),
            subject,
            rows,
        },
    ))
}

/// Follow a parent chain to its root. Returns (closes,
/// evidence): closes is false on a cycle or a missing parent.
fn chain_closes(parents: &HashMap<String, Option<String>>, start: &str) -> (bool, String) {
    let mut current = start.to_string();
    let mut hops = 0usize;
    loop {
        hops += 1;
        if hops > parents.len() + 1 {
            return (false, format!("parent chain from {start} cycles"));
        }
        match parents.get(&current) {
            Some(Some(parent)) => {
                if !parents.contains_key(parent) {
                    return (false, format!("{current} names missing parent {parent}"));
                }
                current = parent.clone();
            }
            Some(None) => {
                return (true, format!("chain closes on a root in {hops} hop(s)"));
            }
            None => {
                return (false, format!("{current} is absent from the parent table"));
            }
        }
    }
}
