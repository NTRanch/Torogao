//! extraction-to-build-spec/1 converter (C6; T3/GAP-07 sections).
//! Port of tools/build-spec/src/convert.py — see that file's docstring
//! (carried in tools/build-spec/README.md) for the contract.

use crate::common::{dist3, is_corrective_bone, is_corrective_shape, pos3};
use crate::pyjson::*;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

const FORMAT: &str = "extraction-to-build-spec/1";

fn kind_of(name: &str) -> &'static str {
    match name {
        "颜" | "颜2" | "口线" | "白目" | "二重" | "目光" | "目" | "眉睫" | "口舌" | "齿"
        | "目影" => "face",
        "体" | "首" | "肌" | "肌2" => "body",
        "裙" => "garment",
        "髮" | "髮+" => "hair",
        "饰" | "头饰" | "镜片" => "accessory",
        _ => "body",
    }
}

fn separation(kind: &str) -> &'static str {
    match kind {
        "body" | "face" => "body",
        "garment" => "garment_shell",
        "hair" => "hair_shell",
        _ => "attached",
    }
}

fn anchor_by_kind(kind: &str) -> &'static str {
    match kind {
        "face" | "hair" | "accessory" => "頭",
        _ => "腰",
    }
}

const STATIONS: [(&[&str], &str, &str); 11] = [
    (&["センター"], "root.centre_z", "centre/root bone"),
    (
        &["腰"],
        "pelvis_cap_z",
        "waist bone — pelvis/torso section boundary",
    ),
    (&["首"], "neck_z", "neck bone — torso_sections top"),
    (
        &["頭"],
        "head_z",
        "head bone — face.* reference frame origin",
    ),
    (&["左目", "右目"], "face.eye_z", "eye bones, mean of L/R"),
    (&["左肩"], "arm.shoulder", "shoulder bone (character-left)"),
    (&["左ひじ"], "arm.elbow", "elbow bone (character-left)"),
    (&["左手首"], "arm.wrist", "wrist bone (character-left)"),
    (&["左足"], "leg.hip", "hip/leg bone (character-left)"),
    (&["左ひざ"], "leg.knee", "knee bone (character-left)"),
    (&["左足首"], "leg.ankle", "ankle bone (character-left)"),
];

pub fn run(args: &[String]) -> i32 {
    if args.len() < 3 {
        eprintln!("usage: build-spec-convert <census.json> <model_name_en> <out.json>");
        return 2;
    }
    let (census_path, model_en, out_path) = (&args[0], &args[1], &args[2]);
    let raw = match std::fs::read(census_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let census_sha = sha256_hex(&raw);
    let census: Value = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let empty = Vec::new();
    let entries_in = census.as_array().unwrap_or(&empty);
    let entries: Vec<&Value> = entries_in
        .iter()
        .filter(|e| {
            get(e, "model_name_en")
                .map(|v| v.as_str() == Some(model_en.as_str()))
                .unwrap_or(false)
                && (if truthy(get(e, "bone_count")) {
                    as_f64(get(e, "bone_count").unwrap())
                } else {
                    0.0
                } > 100.0)
        })
        .collect();
    if entries.len() != 1 {
        eprintln!(
            "REFUSED: expected exactly 1 full character entry for {model_en}, found {}",
            entries.len()
        );
        return 1;
    }
    let e = entries[0];
    let height = as_f64(get(e, "height_units").unwrap_or(&Value::Null));
    let bones_list = get(e, "bones")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut bones: HashMap<String, &Value> = HashMap::new();
    for b in &bones_list {
        if let Some(n) = get(b, "name").and_then(|v| v.as_str()) {
            bones.insert(n.to_string(), b);
        }
    }
    let bone_name = |idx: i64| -> String {
        bones_list
            .get(idx as usize)
            .and_then(|b| get(b, "name"))
            .map(py_str)
            .unwrap_or_default()
    };
    let parent_of = |b: &Value| -> i64 { get(b, "parent").map(py_int).unwrap_or(-1) };

    // anchors
    let mut anchors: Vec<Value> = Vec::new();
    let mut anchor_id: HashMap<String, String> = HashMap::new();
    for (i, b) in bones_list.iter().enumerate() {
        let name = get(b, "name").map(py_str).unwrap_or_default();
        let aid = format!("bone:{i}:{name}");
        anchor_id.insert(name.clone(), aid.clone());
        let parent_idx = parent_of(b);
        let parent_name = if parent_idx >= 0 {
            Some(bone_name(parent_idx))
        } else {
            None
        };
        let parent_anchor = match &parent_name {
            Some(p) if !p.is_empty() => anchor_id.get(p).cloned(),
            _ => None,
        };
        let pos = pos3(get(b, "pos").unwrap_or(&Value::Null));
        anchors.push(obj(vec![
            ("anchor_id", s(&aid)),
            ("source_bone", s(&name)),
            (
                "position_native",
                arr(pos.iter().map(|x| fnum(*x)).collect()),
            ),
            (
                "parent_anchor",
                parent_anchor.map(|p| s(&p)).unwrap_or(Value::Null),
            ),
            ("kind", s(if parent_idx < 0 { "root" } else { "joint" })),
        ]));
    }

    // texture roles: (key, roles) in the Python dict's insertion order
    let texture_role: [(&str, &[&str]); 5] = [
        ("skin", &["body"]),
        ("hair", &["hair"]),
        ("颜", &["face"]),
        ("体", &["body"]),
        ("髮", &["hair"]),
    ];
    let mut tex_by_role: HashMap<String, String> = HashMap::new();
    if let Some(textures) = get(e, "textures").and_then(|v| v.as_array()) {
        for t in textures {
            let t = py_str(t);
            let base = t.replace('\\', "/");
            let file = base.rsplit('/').next().unwrap_or("");
            let stem = match file.rfind('.') {
                Some(i) => &file[..i],
                None => file,
            }
            .to_lowercase();
            for (key, roles) in &texture_role {
                if stem.contains(key) {
                    for r in *roles {
                        tex_by_role
                            .entry(r.to_string())
                            .or_insert_with(|| t.clone());
                    }
                }
            }
        }
    }

    let materials = get(e, "materials")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut palette: Vec<Value> = Vec::new();
    let mut parts: Vec<Value> = Vec::new();
    let mut anchored_roles: BTreeSet<String> = BTreeSet::new();
    for (i, m) in materials.iter().enumerate() {
        let name = get(m, "name").map(py_str).unwrap_or_default();
        let kind = kind_of(&name);
        let role = match kind {
            "face" => "face",
            "body" => "skin/body",
            "garment" => "garment",
            "hair" => "hair",
            _ => "accessory",
        };
        let tex = tex_by_role.get(kind);
        let is_anchor =
            tex.map(|t| !t.is_empty()).unwrap_or(false) && !anchored_roles.contains(kind);
        if is_anchor {
            anchored_roles.insert(kind.to_string());
        }
        let diffuse = get(m, "diffuse")
            .and_then(|v| v.as_array())
            .map(|a| arr(a.iter().map(|x| fnum(as_f64(x))).collect()))
            .unwrap_or_else(|| arr(vec![]));
        palette.push(obj(vec![
            ("material_id", s(&format!("mat:{i}:{name}"))),
            ("source_name", s(&name)),
            ("role", s(role)),
            ("diffuse_rgba", diffuse),
            (
                "texture_locator",
                if is_anchor {
                    s(tex.unwrap())
                } else {
                    Value::Null
                },
            ),
            ("palette_anchor", Value::Bool(is_anchor)),
        ]));
        let anchor_bone = match name.as_str() {
            "首" => "首",
            "饰" => "腰",
            _ => anchor_by_kind(kind),
        };
        parts.push(obj(vec![
            ("part_id", s(&format!("part:{i}:{name}"))),
            ("kind", s(kind)),
            ("source_materials", arr(vec![s(&name)])),
            (
                "surface_index_count",
                inum(py_int(get(m, "surface_count").unwrap_or(&Value::Null))),
            ),
            ("draw_order", inum(i as i64)),
            ("draw_order_evidence", s("derived")),
            (
                "owning_anchor",
                s(anchor_id
                    .get(anchor_bone)
                    .cloned()
                    .unwrap_or_default()
                    .as_str()),
            ),
            ("separation", s(separation(kind))),
        ]));
    }

    // stations
    let mut stations: Vec<Value> = Vec::new();
    for (names, station, note) in STATIONS {
        let got: Vec<&Value> = names
            .iter()
            .filter_map(|n| bones.get(*n).copied())
            .collect();
        if got.is_empty() {
            stations.push(obj(vec![
                ("foundry_station", s(station)),
                ("evidence", s("not_extracted")),
                (
                    "source",
                    s(&format!(
                        "bone(s) {} absent from census",
                        py_tuple_repr(names)
                    )),
                ),
            ]));
            continue;
        }
        let y: f64 = got
            .iter()
            .map(|b| pos3(get(b, "pos").unwrap_or(&Value::Null))[1])
            .sum::<f64>()
            / got.len() as f64;
        stations.push(obj(vec![
            ("foundry_station", s(station)),
            ("ratio_to_height", fnum(py_round(y / height, 6))),
            ("evidence", s("measured")),
            (
                "source",
                s(&format!(
                    "bone {} pos.y={} / height_units={} ({note})",
                    names.join(","),
                    py_float(y),
                    py_float(height)
                )),
            ),
        ]));
    }

    // bindpose proportions
    let mut segments: Vec<Value> = Vec::new();
    for b in &bones_list {
        let parent_idx = parent_of(b);
        if parent_idx < 0 {
            continue;
        }
        let parent = &bones_list[parent_idx as usize];
        let length = dist3(
            &pos3(get(b, "pos").unwrap_or(&Value::Null)),
            &pos3(get(parent, "pos").unwrap_or(&Value::Null)),
        );
        segments.push(obj(vec![
            ("bone", get(b, "name").cloned().unwrap_or(Value::Null)),
            (
                "parent",
                get(parent, "name").cloned().unwrap_or(Value::Null),
            ),
            ("length_native", fnum(py_round(length, 6))),
            ("ratio_to_height", fnum(py_round(length / height, 6))),
        ]));
    }
    let ground_y = pos3(get(e, "bbox_min").unwrap_or(&Value::Null))[1];
    let head_y = pos3(get(bones["頭"], "pos").unwrap_or(&Value::Null))[1];
    let head_unit = height - (head_y - ground_y);
    let bindpose_proportions = obj(vec![
        ("derived_from", s("bindpose-translations")),
        ("evidence", s("derived")),
        (
            "method",
            s(
                "segment length = euclidean distance between a bone's and its parent's bindpose translations in the census; head unit = assembled height minus the head bone's height above ground (bbox_min.y)",
            ),
        ),
        ("assembled_height_native", fnum(height)),
        ("ground_native_y", fnum(ground_y)),
        ("head_bone", s("頭")),
        ("head_unit_native", fnum(py_round(head_unit, 6))),
        ("head_unit_ratio", fnum(py_round(head_unit / height, 6))),
        ("total_head_units", fnum(py_round(height / head_unit, 6))),
        ("segments", arr(segments.clone())),
    ]);

    // corrective budget
    let corr_bones: Vec<String> = bones_list
        .iter()
        .map(|b| get(b, "name").map(py_str).unwrap_or_default())
        .filter(|n| is_corrective_bone(n))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let morphs = get(e, "morphs")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let morph_names: Vec<String> = morphs
        .iter()
        .map(|m| {
            let a = get(m, "name_en");
            if truthy(a) {
                py_str(a.unwrap())
            } else {
                let b = get(m, "name");
                if truthy(b) {
                    py_str(b.unwrap())
                } else {
                    String::new()
                }
            }
        })
        .collect();
    let corr_shapes: Vec<String> = morph_names
        .iter()
        .filter(|n| is_corrective_shape(n))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let corr_shape_count = morph_names
        .iter()
        .filter(|n| is_corrective_shape(n))
        .count() as i64;
    let total_shapes = if truthy(get(e, "morph_count")) {
        py_int(get(e, "morph_count").unwrap())
    } else {
        morph_names.len() as i64
    };
    let corrective_budget = obj(vec![
        ("method", s("layer-name-census/1")),
        ("evidence", s("derived")),
        (
            "base_bone_count",
            inum(bones_list.len() as i64 - corr_bones.len() as i64),
        ),
        ("corrective_bone_count", inum(corr_bones.len() as i64)),
        (
            "corrective_bones",
            arr(corr_bones.iter().map(|n| s(n)).collect()),
        ),
        ("base_shape_count", inum(total_shapes - corr_shape_count)),
        ("corrective_shape_count", inum(corr_shape_count)),
        (
            "corrective_shapes",
            arr(corr_shapes.iter().map(|n| s(n)).collect()),
        ),
        ("total_bone_count", inum(bones_list.len() as i64)),
        ("total_shape_count", inum(total_shapes)),
    ]);

    let variation_carrier = obj(vec![
        ("carrier", s("panel")),
        ("budget_unit", s("channels")),
        ("budget_count", inum(total_shapes)),
        ("evidence", s("derived")),
        (
            "method",
            s(
                "the census's morph inventory is the Fac_ face panel; variation is carried as panel channels, not runtime sliders",
            ),
        ),
    ]);

    let by_sep = |sep: &str| -> Value {
        arr(parts
            .iter()
            .filter(|p| get(p, "separation").and_then(|v| v.as_str()) == Some(sep))
            .map(|p| get(p, "part_id").cloned().unwrap_or(Value::Null))
            .collect())
    };
    let morph_count_v = if truthy(get(e, "morph_count")) {
        py_int(get(e, "morph_count").unwrap())
    } else {
        morphs.len() as i64
    };
    let fac_names: Vec<String> = morphs
        .iter()
        .filter(|m| {
            get(m, "name_en")
                .and_then(|v| v.as_str())
                .map(|n| n.starts_with("Fac_"))
                .unwrap_or(false)
        })
        .map(|m| py_str(get(m, "name_en").unwrap()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let subject_name = if truthy(get(e, "model_name")) {
        py_str(get(e, "model_name").unwrap())
    } else {
        model_en.clone()
    };
    let geometry_hash = sha256_hex(&canon(e));
    let mut spec = obj(vec![
        ("format", s(FORMAT)),
        ("spec_version", inum(1)),
        (
            "subject",
            obj(vec![
                ("name", s(&subject_name)),
                (
                    "source_title",
                    s("Zenless Zone Zero (official MMD model distribution, HoYoverse)"),
                ),
                ("medium_class", s("3d-mesh")),
                ("origin_lane", s("ntranch-re")),
                (
                    "content_label",
                    s(
                        "sfw-study (source terms: no redistribution, no commercial/adult use — spec carries names, counts and hashes only, no geometry or pixels)",
                    ),
                ),
            ]),
        ),
        (
            "provenance",
            obj(vec![
                ("census_locator", s(census_path)),
                ("census_sha256", s(&census_sha)),
                (
                    "census_tool",
                    s(
                        "zenless-models-20261102 pmx census probe (census.json; cross-check set for the D-618 pmx-census prototype, ZENLESS-REPORT.md §3)",
                    ),
                ),
                (
                    "entry_locator",
                    s(&format!(
                        "census.json entry model_name_en={}, file={}",
                        py_str_repr(model_en),
                        py_str_repr(&get(e, "file").map(py_str).unwrap_or_default())
                    )),
                ),
                ("geometry_hash", s(&geometry_hash)),
            ]),
        ),
        (
            "units",
            obj(vec![
                (
                    "native",
                    s(
                        "PMX native units, Y-up (height_units as censused); ratios in proportions are unit-free",
                    ),
                ),
                ("evidence", s("measured")),
            ]),
        ),
        (
            "proportions",
            obj(vec![
                ("height_native", fnum(height)),
                ("height_evidence", s("measured")),
                ("stations", arr(stations.clone())),
            ]),
        ),
        ("part_inventory", arr(parts.clone())),
        ("anchors", arr(anchors)),
        ("palette_materials", arr(palette)),
        (
            "face_panel",
            obj(vec![
                ("morph_count", inum(morph_count_v)),
                ("evidence", s("measured")),
                (
                    "fac_names_carried",
                    arr(fac_names.iter().map(|n| s(n)).collect()),
                ),
            ]),
        ),
        (
            "separation_plan",
            obj(vec![
                ("body_parts", by_sep("body")),
                ("garment_parts", by_sep("garment_shell")),
                ("hair_parts", by_sep("hair_shell")),
                (
                    "method",
                    s(
                        "PMX material split is the separation the census carries: body / garment / hair are distinct materials with distinct surface sets, so the donor is already part-separated at material granularity (body-composition/1 donor precondition).",
                    ),
                ),
                ("evidence", s("derived")),
            ]),
        ),
        (
            "physics_summary",
            obj(vec![
                (
                    "rigid_body_count",
                    inum(if truthy(get(e, "rigid_body_count")) {
                        py_int(get(e, "rigid_body_count").unwrap())
                    } else {
                        0
                    }),
                ),
                ("evidence", s("measured")),
            ]),
        ),
        ("bindpose_proportions", bindpose_proportions),
        ("corrective_budget", corrective_budget),
        ("variation_carrier", variation_carrier),
        (
            "gaps",
            arr(vec![
                obj(vec![
                    ("field", s("palette pixel colours")),
                    (
                        "gap",
                        s(
                            "colour lives entirely in the source textures (all censused diffuses are white); the census carries texture locators, not pixels — palette colours are not_extracted, anchors bind material->texture instead",
                        ),
                    ),
                ]),
                obj(vec![
                    ("field", s("per-part vertex counts")),
                    (
                        "gap",
                        s(
                            "census carries per-material surface index counts, not per-material vertex counts",
                        ),
                    ),
                ]),
                obj(vec![
                    ("field", s("hidden-surface completion under garments")),
                    (
                        "gap",
                        s(
                            "not observable from a census; a creation lane must verify body completeness under garment shells on the artefact itself",
                        ),
                    ),
                ]),
                obj(vec![
                    ("field", s("absolute scale in metres")),
                    (
                        "gap",
                        s(
                            "PMX native units carry no governed metre conversion in the census; proportions ship as ratios to height and the consumer applies the target character's governed height",
                        ),
                    ),
                ]),
            ]),
        ),
    ]);
    let spec_hash = sha256_hex(&canon(&spec));
    if let Value::Object(m) = &mut spec {
        m.insert(
            "hash_binding".to_string(),
            obj(vec![
                ("hash_method", s("sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the instance minus hash_binding (W-5 style)")),
                ("spec_hash", s(&spec_hash)),
            ]),
        );
    }
    let text = format!("{}\n", pretty(&spec));
    if let Err(e) = std::fs::write(out_path, text) {
        eprintln!("{e}");
        return 1;
    }
    println!(
        "WROTE {out_path}: parts={} anchors={} stations={} segments={} corrective_bones={} corrective_shapes={} geometry_hash={}… spec_hash={}…",
        parts.len(),
        bones_list.len(),
        stations.len(),
        segments.len(),
        corr_bones.len(),
        corr_shape_count,
        &geometry_hash[..16],
        &spec_hash[..16]
    );
    0
}
