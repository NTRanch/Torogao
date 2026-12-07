//! The 3D leg: `extraction-to-build-spec/1`.
//!
//! Assembly = the part inventory bound onto the anchor
//! (skeleton) set: each part seats on its owning anchor, the
//! stack is ordered by the declared draw order, palette /
//! material anchors are bound by name, and the face panel is
//! carried whole. The spec carries names, counts and hashes
//! — never geometry — so the assembly document is the
//! structural assembly: skeleton tree + part bindings +
//! stations + panel, hash-bound, ready for the foundry-side
//! builder that owns geometry.
//!
//! Whole-assembly silhouette gate: every proportion station
//! in the spec was *measured from a named bone* — the station
//! source text carries the bone name and the value read. The
//! gate re-reads that value from the assembled anchor set
//! and recomputes the ratio against the spec's height: a
//! mis-bound anchor or a tampered station fails by name.
//! That is the silhouette check this spec shape supports,
//! and it is a real one — the stations are the figure's
//! proportion silhouette in ratio form.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::common::{Result, req, req_arr, req_i64, req_str};
use crate::gates::{GateReport, GateRow};

/// One parsed part row.
struct Part {
    part_id: String,
    kind: String,
    source_materials: Vec<String>,
    surface_index_count: Option<i64>,
    draw_order: i64,
    owning_anchor: String,
    separation: String,
}

/// One parsed anchor row.
struct AnchorRow {
    anchor_id: String,
    source_bone: String,
    position: [f64; 3],
    parent: Option<String>,
    kind: String,
}

/// Assemble a build-spec. Returns (assembly document minus
/// its hash block, gate report).
pub fn assemble(spec: &Value) -> Result<(Value, GateReport)> {
    let subject = req_str(spec, "name", "build-spec subject").or_else(|_| {
        spec.get("subject")
            .ok_or_else(|| {
                crate::common::AssemblyError::new("MISSING_FIELD", "build-spec carries no subject")
            })
            .and_then(|subject| req_str(subject, "name", "build-spec subject"))
    })?;
    let mut rows: Vec<GateRow> = Vec::new();

    // --- Anchors (the pivot set) ---
    let anchors_value = req_arr(spec, "anchors", "build-spec")?;
    let mut anchors: Vec<AnchorRow> = Vec::with_capacity(anchors_value.len());
    let mut anchor_ids: HashSet<String> = HashSet::new();
    for (i, anchor) in anchors_value.iter().enumerate() {
        let what = format!("anchors[{i}]");
        let position_value = req(anchor, "position_native", &what)?;
        let position_arr = position_value.as_array().ok_or_else(|| {
            crate::common::AssemblyError::new(
                "FIELD_TYPE",
                format!("{what}.position_native is not an array"),
            )
        })?;
        if position_arr.len() != 3 {
            return Err(crate::common::AssemblyError::new(
                "FIELD_TYPE",
                format!("{what}.position_native does not carry 3 components"),
            ));
        }
        let mut position = [0.0; 3];
        for (axis, component) in position.iter_mut().zip(position_arr.iter()) {
            *axis = component.as_f64().ok_or_else(|| {
                crate::common::AssemblyError::new(
                    "FIELD_TYPE",
                    format!("{what}.position_native component is not a number"),
                )
            })?;
        }
        let anchor_id = req_str(anchor, "anchor_id", &what)?;
        anchor_ids.insert(anchor_id.clone());
        anchors.push(AnchorRow {
            anchor_id,
            source_bone: req_str(anchor, "source_bone", &what)?,
            position,
            parent: anchor
                .get("parent_anchor")
                .and_then(Value::as_str)
                .map(str::to_string),
            kind: anchor
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("joint")
                .to_string(),
        });
    }
    let anchor_by_id: HashMap<&str, &AnchorRow> = anchors
        .iter()
        .map(|anchor| (anchor.anchor_id.as_str(), anchor))
        .collect();
    let anchor_by_bone: HashMap<&str, &AnchorRow> = anchors
        .iter()
        .map(|anchor| (anchor.source_bone.as_str(), anchor))
        .collect();

    // --- Parts ---
    let parts_value = req_arr(spec, "part_inventory", "build-spec")?;
    let mut parts: Vec<Part> = Vec::with_capacity(parts_value.len());
    for (i, part) in parts_value.iter().enumerate() {
        let what = format!("part_inventory[{i}]");
        let materials = req_arr(part, "source_materials", &what)?
            .iter()
            .map(|m| {
                m.as_str().map(str::to_string).ok_or_else(|| {
                    crate::common::AssemblyError::new(
                        "FIELD_TYPE",
                        format!("{what}.source_materials entry is not a string"),
                    )
                })
            })
            .collect::<Result<Vec<String>>>()?;
        parts.push(Part {
            part_id: req_str(part, "part_id", &what)?,
            kind: req_str(part, "kind", &what)?,
            source_materials: materials,
            surface_index_count: part.get("surface_index_count").and_then(Value::as_i64),
            draw_order: req_i64(part, "draw_order", &what)?,
            owning_anchor: req_str(part, "owning_anchor", &what)?,
            separation: req_str(part, "separation", &what)?,
        });
    }

    // --- Palette / materials ---
    let materials_value = req_arr(spec, "palette_materials", "build-spec")?;
    let material_names: HashSet<String> = materials_value
        .iter()
        .filter_map(|m| {
            m.get("source_name")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let palette_anchor_count = materials_value
        .iter()
        .filter(|m| m.get("palette_anchor").and_then(Value::as_bool) == Some(true))
        .count();

    // --- Per-part gates ---
    for part in &parts {
        rows.push(GateRow::part(
            "PIVOT_RESOLVES",
            &part.part_id,
            anchor_ids.contains(&part.owning_anchor),
            if anchor_ids.contains(&part.owning_anchor) {
                format!(
                    "owning anchor {} resolves in the anchor set",
                    part.owning_anchor
                )
            } else {
                format!(
                    "owning anchor {} is NOT in the anchor set",
                    part.owning_anchor
                )
            },
        ));
        let unresolved: Vec<&String> = part
            .source_materials
            .iter()
            .filter(|name| !material_names.contains(*name))
            .collect();
        rows.push(GateRow::part(
            "MATERIALS_RESOLVE",
            &part.part_id,
            unresolved.is_empty(),
            if unresolved.is_empty() {
                format!(
                    "{} source material(s) resolve into palette_materials",
                    part.source_materials.len()
                )
            } else {
                format!("unresolved source materials: {unresolved:?}")
            },
        ));
    }

    // Separation-plan agreement: every part appears in exactly
    // one plan list, every plan entry is a real part, and the
    // shell classes land in their own lists.
    let plan = spec.get("separation_plan");
    let plan_lists: [(&str, &str); 3] = [
        ("body", "body_parts"),
        ("garment_shell", "garment_parts"),
        ("hair_shell", "hair_parts"),
    ];
    let mut plan_membership: HashMap<String, String> = HashMap::new();
    let mut plan_orphans: Vec<String> = Vec::new();
    if let Some(plan) = plan {
        for (_, field) in &plan_lists {
            if let Some(entries) = plan.get(field).and_then(Value::as_array) {
                for entry in entries {
                    if let Some(id) = entry.as_str() {
                        if parts.iter().any(|part| part.part_id == id) {
                            plan_membership.insert(id.to_string(), (*field).to_string());
                        } else {
                            plan_orphans.push(id.to_string());
                        }
                    }
                }
            }
        }
    }
    for part in &parts {
        let member_of = plan_membership.get(&part.part_id);
        // The plan's schema carries exactly three lists (body /
        // garment / hair). The shelled classes must land in
        // their own list. `attached` parts (accessories) have
        // no list in this schema shape — the gate therefore
        // requires the opposite: an attached part claimed by a
        // shell list would contradict its declared class.
        let class_ok = match part.separation.as_str() {
            "body" => member_of.map(String::as_str) == Some("body_parts"),
            "garment_shell" => member_of.map(String::as_str) == Some("garment_parts"),
            "hair_shell" => member_of.map(String::as_str) == Some("hair_parts"),
            "attached" => member_of.is_none(),
            _ => false,
        };
        rows.push(GateRow::part(
            "SEPARATION_DECLARED",
            &part.part_id,
            class_ok && plan_orphans.is_empty(),
            match (part.separation.as_str(), member_of) {
                ("attached", None) => "separation attached declared; the plan schema carries \
                                       no accessory list, and no shell list claims the part"
                    .to_string(),
                (_, Some(list)) => format!(
                    "separation {} declared; plan membership: {list}",
                    part.separation
                ),
                (_, None) => format!(
                    "separation {} declared but the part appears in NO separation-plan list",
                    part.separation
                ),
            },
        ));
    }

    // --- Whole gates ---
    // Draw order: total (unique) and in agreement with the
    // inventory's own order (material order = render order in
    // the source census; the array is the independent evidence).
    let mut seen_orders: HashSet<i64> = HashSet::new();
    let mut duplicates: Vec<i64> = Vec::new();
    for part in &parts {
        if !seen_orders.insert(part.draw_order) {
            duplicates.push(part.draw_order);
        }
    }
    rows.push(GateRow::whole(
        "DRAW_ORDER_TOTAL",
        duplicates.is_empty(),
        if duplicates.is_empty() {
            format!("{} parts carry unique draw orders", parts.len())
        } else {
            format!("duplicate draw orders: {duplicates:?}")
        },
    ));
    let monotonic = parts
        .windows(2)
        .all(|pair| pair[0].draw_order < pair[1].draw_order);
    rows.push(GateRow::whole(
        "DRAW_ORDER_SOURCE_AGREEMENT",
        monotonic,
        if monotonic {
            "draw order strictly increases along the part inventory (the census material order)"
                .to_string()
        } else {
            "draw order does NOT increase along the part inventory — a part's declared order \
             disagrees with the source census order"
                .to_string()
        },
    ));

    // Anchor tree closes: every parent chain reaches a root.
    let mut tree_ok = true;
    let mut tree_detail = String::new();
    for anchor in &anchors {
        let mut current = anchor;
        let mut hops = 0usize;
        loop {
            hops += 1;
            if hops > anchors.len() + 1 {
                tree_ok = false;
                tree_detail = format!("anchor {} parent chain cycles", anchor.anchor_id);
                break;
            }
            match &current.parent {
                None => break,
                Some(parent_id) => match anchor_by_id.get(parent_id.as_str()) {
                    Some(parent) => current = parent,
                    None => {
                        tree_ok = false;
                        tree_detail = format!(
                            "anchor {} names missing parent {parent_id}",
                            anchor.anchor_id
                        );
                        break;
                    }
                },
            }
        }
        if !tree_ok {
            break;
        }
    }
    rows.push(GateRow::whole(
        "SEAM_CONTINUITY",
        tree_ok,
        if tree_ok {
            format!(
                "anchor tree closes: all {} anchors reach a root; every part seats on the one skeleton",
                anchors.len()
            )
        } else {
            tree_detail
        },
    ));

    // Silhouette / proportions: re-read every station from
    // the assembled anchor set.
    let proportions = req(spec, "proportions", "build-spec")?;
    let height_native = proportions
        .get("height_native")
        .and_then(Value::as_f64)
        .ok_or_else(|| {
            crate::common::AssemblyError::new(
                "MISSING_FIELD",
                "proportions carries no numeric height_native",
            )
        })?;
    let stations = req_arr(proportions, "stations", "proportions")?;
    let mut station_failures: Vec<String> = Vec::new();
    let mut station_checked = 0usize;
    for station in stations {
        let station_name = station
            .get("foundry_station")
            .and_then(Value::as_str)
            .unwrap_or("<unnamed>");
        let ratio = station
            .get("ratio_to_height")
            .and_then(Value::as_f64)
            .unwrap_or(f64::NAN);
        let source = station.get("source").and_then(Value::as_str).unwrap_or("");
        match parse_station_source(source) {
            Some((bone_names, read_value)) => {
                station_checked += 1;
                for bone in &bone_names {
                    match anchor_by_bone.get(bone.as_str()) {
                        Some(anchor) => {
                            if (anchor.position[1] - read_value).abs() > 1e-3 {
                                station_failures.push(format!(
                                    "{station_name}: anchor {bone} sits at y={} but the station source read {read_value}",
                                    anchor.position[1]
                                ));
                            }
                        }
                        None => station_failures.push(format!(
                            "{station_name}: station source names bone {bone}, absent from the anchor set"
                        )),
                    }
                }
                let recomputed = read_value / height_native;
                if (recomputed - ratio).abs() > 1e-4 {
                    station_failures.push(format!(
                        "{station_name}: ratio_to_height {ratio} does not recompute from the read value ({recomputed})"
                    ));
                }
            }
            None => station_failures.push(format!(
                "{station_name}: station source carries no mechanical bone read — unverifiable, failed closed"
            )),
        }
    }
    rows.push(GateRow::whole(
        "SILHOUETTE_PROPORTIONS",
        station_failures.is_empty(),
        if station_failures.is_empty() {
            format!(
                "{station_checked} proportion stations re-read from the assembled anchor set; \
                 every ratio recomputes against height_native {height_native}"
            )
        } else {
            station_failures.join("; ")
        },
    ));

    rows.push(GateRow::whole(
        "PALETTE_ANCHOR_PRESENT",
        palette_anchor_count >= 1,
        format!(
            "{palette_anchor_count} palette_material(s) carry palette_anchor=true (the governing colour source)"
        ),
    ));

    // Face panel consistency.
    let face_panel = spec.get("face_panel");
    let (morph_count, fac_names) = match face_panel {
        Some(panel) => (
            panel
                .get("morph_count")
                .and_then(Value::as_i64)
                .unwrap_or(0),
            panel
                .get("fac_names_carried")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        ),
        None => (0, Vec::new()),
    };
    // The panel's semantics, as censused: morph_count is the
    // whole morph census; fac_names_carried is the subset
    // carrying the Fac_ namespace. Consistency = every
    // carried name is Fac_-prefixed and the subset does not
    // exceed the census.
    let all_fac = fac_names.iter().all(|name| {
        name.as_str()
            .map(|n| n.starts_with("Fac_"))
            .unwrap_or(false)
    });
    rows.push(GateRow::whole(
        "FACE_PANEL_CONSISTENT",
        all_fac && (fac_names.len() as i64) <= morph_count,
        format!(
            "face panel: {morph_count} morphs censused, {} names carried, {}",
            fac_names.len(),
            if all_fac {
                "every carried name in the Fac_ namespace"
            } else {
                "a carried name sits OUTSIDE the Fac_ namespace"
            }
        ),
    ));

    // --- Assembly document ---
    let mut stack: Vec<&Part> = parts.iter().collect();
    stack.sort_by_key(|part| part.draw_order);
    let stack_json: Vec<Value> = stack
        .iter()
        .map(|part| {
            json!({
                "part_id": part.part_id,
                "kind": part.kind,
                "draw_order": part.draw_order,
                "owning_anchor": part.owning_anchor,
                "separation": part.separation,
                "surface_index_count": part.surface_index_count,
                "source_materials": part.source_materials,
            })
        })
        .collect();
    let skeleton_json: Vec<Value> = anchors
        .iter()
        .map(|anchor| {
            json!({
                "anchor_id": anchor.anchor_id,
                "source_bone": anchor.source_bone,
                "parent_anchor": anchor.parent,
                "position_native": anchor.position,
                "kind": anchor.kind,
            })
        })
        .collect();
    let document = json!({
        "format": "part-assembly/1",
        "spec_version": 1,
        "medium": "3d",
        "subject": subject,
        "source_format": "extraction-to-build-spec/1",
        "stack": stack_json,
        "skeleton": skeleton_json,
        "proportions": {
            "height_native": height_native,
            "stations": stations,
        },
        "face_panel": {
            "morph_count": morph_count,
            "fac_names_carried": fac_names,
        },
        "palette_materials": materials_value,
        "gaps": spec.get("gaps").cloned().unwrap_or_else(|| json!([])),
    });
    Ok((
        document,
        GateReport {
            medium: "3d".to_string(),
            subject,
            rows,
        },
    ))
}

/// Parse a station source of the shape
/// `bone <name>[,<name>…] pos.y=<value> / …` into the bone
/// names and the value read. Returns None when the source
/// carries no mechanical read.
fn parse_station_source(source: &str) -> Option<(Vec<String>, f64)> {
    let rest = source.strip_prefix("bone ")?;
    let (names_part, value_part) = rest.split_once(" pos.y=")?;
    let value_token: String = value_part
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let value: f64 = value_token.parse().ok()?;
    let names: Vec<String> = names_part
        .split([',', '，'])
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        None
    } else {
        Some((names, value))
    }
}
