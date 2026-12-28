//! Verifier for extraction-to-build-spec/1 and part-spec/1 (C6;
//! T3/GAP-07), with planted-control selftests. Port of
//! tools/build-spec/src/verify.py — rejection codes and message
//! wording are the contract and are reproduced verbatim.

use crate::common::{dist3, is_corrective_bone, is_corrective_shape, pos3, variation_unit};
use crate::pyjson::*;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};

const TOL: f64 = 1e-3;
const HASH_METHOD: &str = "sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the instance minus hash_binding (W-5 style)";

fn check_hash(spec: &Value) -> bool {
    let mut body = spec.clone();
    if let Value::Object(m) = &mut body {
        m.shift_remove("hash_binding");
    }
    let want = get(spec, "hash_binding")
        .and_then(|hb| get(hb, "spec_hash"))
        .cloned()
        .unwrap_or(Value::Null);
    py_eq(&s(&sha256_hex(&canon(&body))), &want)
}

fn rehash(spec: &Value) -> Value {
    let mut c = spec.clone();
    if let Value::Object(m) = &mut c {
        m.shift_remove("hash_binding");
    }
    let hash = sha256_hex(&canon(&c));
    if let Value::Object(m) = &mut c {
        m.insert(
            "hash_binding".into(),
            obj(vec![
                ("hash_method", s(HASH_METHOD)),
                ("spec_hash", s(&hash)),
            ]),
        );
    }
    c
}

fn f_or0(v: Option<&Value>) -> f64 {
    if truthy(v) { as_f64(v.unwrap()) } else { 0.0 }
}

fn verify_bindpose_proportions(spec: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    let bp = get(spec, "bindpose_proportions");
    let derived_ok = bp
        .map(|b| get(b, "derived_from").and_then(|v| v.as_str()) == Some("bindpose-translations"))
        .unwrap_or(false);
    if !derived_ok {
        let got = bp
            .and_then(|b| get(b, "derived_from"))
            .cloned()
            .unwrap_or(Value::Null);
        return vec![format!(
            "PROPORTION_SOURCE_REFUSED: derived_from={} is not 'bindpose-translations' — avatar-fed proportions are refused",
            py_repr(&got)
        )];
    }
    let bp = bp.unwrap();
    let anchors_list = get(spec, "anchors")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut anchors: HashMap<String, &Value> = HashMap::new();
    for a in &anchors_list {
        if let Some(id) = get(a, "anchor_id").and_then(|v| v.as_str()) {
            anchors.insert(id.to_string(), a);
        }
    }
    // expected: source_bone -> (parent source_bone, distance)
    let mut expected: Vec<(String, (String, f64))> = Vec::new();
    let mut expected_map: HashMap<String, (String, f64)> = HashMap::new();
    for a in &anchors_list {
        let pa = get(a, "parent_anchor").map(py_str).unwrap_or_default();
        if let Some(parent) = anchors.get(&pa) {
            let d = dist3(
                &pos3(get(a, "position_native").unwrap_or(&Value::Null)),
                &pos3(get(parent, "position_native").unwrap_or(&Value::Null)),
            );
            let key = get(a, "source_bone").map(py_str).unwrap_or_default();
            let val = (
                get(parent, "source_bone").map(py_str).unwrap_or_default(),
                d,
            );
            if !expected_map.contains_key(&key) {
                expected.push((key.clone(), val.clone()));
            }
            expected_map.insert(key, val);
        }
    }
    let _ = &expected;
    let segments = get(bp, "segments")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if segments.len() != expected_map.len() {
        errs.push(format!(
            "PROPORTION_LENGTH_MISMATCH: {} segments carried, {} parented anchors re-derived",
            segments.len(),
            expected_map.len()
        ));
    }
    let height = f_or0(get(bp, "assembled_height_native"));
    for sg in &segments {
        let bone = get(sg, "bone").cloned().unwrap_or(Value::Null);
        let want = expected_map.get(&py_str(&bone));
        let parent_ok = want
            .map(|w| {
                get(sg, "parent").map(py_str).unwrap_or_default() == w.0
                    || py_eq(get(sg, "parent").unwrap_or(&Value::Null), &s(&w.0))
            })
            .unwrap_or(false);
        if want.is_none() || !parent_ok {
            errs.push(format!(
                "PROPORTION_LENGTH_MISMATCH: segment {} has no re-derived parented anchor",
                py_str(&bone)
            ));
            continue;
        }
        let want = want.unwrap();
        let len_v = f_or0(get(sg, "length_native"));
        if (len_v - want.1).abs() > TOL {
            errs.push(format!(
                "PROPORTION_LENGTH_MISMATCH: segment {} length {} != recompute {}",
                py_str(&bone),
                py_str(get(sg, "length_native").unwrap_or(&Value::Null)),
                py_fmt_f(want.1, 6)
            ));
        }
        if height != 0.0 && (f_or0(get(sg, "ratio_to_height")) - want.1 / height).abs() > TOL {
            errs.push(format!(
                "PROPORTION_LENGTH_MISMATCH: segment {} ratio_to_height does not recompute from its length",
                py_str(&bone)
            ));
        }
    }
    let head_bone = get(bp, "head_bone").cloned().unwrap_or(Value::Null);
    let head = anchors_list
        .iter()
        .find(|a| py_eq(get(a, "source_bone").unwrap_or(&Value::Null), &head_bone));
    match head {
        None => errs.push(format!(
            "PROPORTION_RATIO_MISMATCH: head_bone {} not among anchors[]",
            py_repr(&head_bone)
        )),
        Some(head) => {
            let head_pos = pos3(get(head, "position_native").unwrap_or(&Value::Null));
            let head_unit = height - (head_pos[1] - f_or0(get(bp, "ground_native_y")));
            if (f_or0(get(bp, "head_unit_native")) - head_unit).abs() > TOL {
                errs.push(format!(
                    "PROPORTION_RATIO_MISMATCH: head_unit_native {} != recompute {}",
                    py_str(get(bp, "head_unit_native").unwrap_or(&Value::Null)),
                    py_fmt_f(head_unit, 6)
                ));
            }
            if height != 0.0 && (f_or0(get(bp, "head_unit_ratio")) - head_unit / height).abs() > TOL
            {
                errs.push(format!(
                    "PROPORTION_RATIO_MISMATCH: head_unit_ratio {} != recompute {}",
                    py_str(get(bp, "head_unit_ratio").unwrap_or(&Value::Null)),
                    py_fmt_f(head_unit / height, 6)
                ));
            }
            if head_unit != 0.0
                && (f_or0(get(bp, "total_head_units")) - height / head_unit).abs() > TOL
            {
                errs.push(format!(
                    "PROPORTION_RATIO_MISMATCH: total_head_units {} != recompute {}",
                    py_str(get(bp, "total_head_units").unwrap_or(&Value::Null)),
                    py_fmt_f(height / head_unit, 6)
                ));
            }
        }
    }
    let height_native = get(spec, "proportions")
        .and_then(|p| get(p, "height_native"))
        .map(|v| if truthy(Some(v)) { as_f64(v) } else { 0.0 })
        .unwrap_or(0.0);
    if (height - height_native).abs() > TOL {
        errs.push(
            "PROPORTION_RATIO_MISMATCH: assembled_height_native != proportions.height_native"
                .into(),
        );
    }
    errs
}

fn verify_corrective_budget(spec: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    let cb = match get(spec, "corrective_budget") {
        Some(c) if c.is_object() => c,
        _ => return vec!["CORRECTIVE_COUNT_MISMATCH: corrective_budget section absent".into()],
    };
    let anchors_list = get(spec, "anchors")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let corr_bones: Vec<String> = anchors_list
        .iter()
        .map(|a| get(a, "source_bone").map(py_str).unwrap_or_default())
        .filter(|n| is_corrective_bone(n))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let panel_names = get(spec, "face_panel")
        .and_then(|f| get(f, "fac_names_carried"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let corr_shapes: Vec<String> = panel_names
        .iter()
        .map(py_str)
        .filter(|n| is_corrective_shape(n))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let total_bones = anchors_list.len() as i64;
    let total_shapes = get(spec, "face_panel")
        .and_then(|f| get(f, "morph_count"))
        .cloned()
        .unwrap_or(Value::Null);
    let corr_bones_v = arr(corr_bones.iter().map(|n| s(n)).collect());
    let corr_shapes_v = arr(corr_shapes.iter().map(|n| s(n)).collect());
    let mut checks: Vec<(&str, Value, Value)> = vec![
        (
            "corrective_bones",
            get(cb, "corrective_bones").cloned().unwrap_or(Value::Null),
            corr_bones_v,
        ),
        (
            "corrective_bone_count",
            get(cb, "corrective_bone_count")
                .cloned()
                .unwrap_or(Value::Null),
            inum(corr_bones.len() as i64),
        ),
        (
            "base_bone_count",
            get(cb, "base_bone_count").cloned().unwrap_or(Value::Null),
            inum(total_bones - corr_bones.len() as i64),
        ),
        (
            "total_bone_count",
            get(cb, "total_bone_count").cloned().unwrap_or(Value::Null),
            inum(total_bones),
        ),
        (
            "corrective_shapes",
            get(cb, "corrective_shapes").cloned().unwrap_or(Value::Null),
            corr_shapes_v,
        ),
        (
            "total_shape_count",
            get(cb, "total_shape_count").cloned().unwrap_or(Value::Null),
            total_shapes.clone(),
        ),
    ];
    if is_py_int(&total_shapes) {
        let cc = get(cb, "corrective_shape_count")
            .cloned()
            .unwrap_or(Value::Null);
        let bc = get(cb, "base_shape_count").cloned().unwrap_or(Value::Null);
        if !is_py_int(&cc)
            || (is_py_int(&cc) && py_int(&cc) < corr_shapes.len() as i64)
            || (corr_shapes.is_empty() && !py_eq(&cc, &inum(0)))
        {
            checks.push((
                "corrective_shape_count",
                cc.clone(),
                s(&format!(">={} named correctives", corr_shapes.len())),
            ));
        }
        if !is_py_int(&bc) || !is_py_int(&cc) || py_int(&bc) + py_int(&cc) != py_int(&total_shapes)
        {
            checks.push((
                "base_shape_count+corrective_shape_count",
                s(&format!("{}+{}", py_repr(&bc), py_repr(&cc))),
                total_shapes.clone(),
            ));
        }
    }
    for (field, got, want) in &checks {
        if !py_eq(got, want) {
            errs.push(format!(
                "CORRECTIVE_COUNT_MISMATCH: {}={} != re-derived {} (corrective bones re-derived from anchors[] {})",
                field,
                py_repr(got),
                py_repr(want),
                py_repr(&arr(corr_bones.iter().map(|n| s(n)).collect()))
            ));
        }
    }
    errs
}

fn verify_variation_carrier(spec: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    let vc = get(spec, "variation_carrier");
    let carrier = vc
        .and_then(|v| get(v, "carrier"))
        .cloned()
        .unwrap_or(Value::Null);
    if !vc.map(|v| v.is_object()).unwrap_or(false) || !truthy(Some(&carrier)) {
        return vec![
            "VARIATION_CARRIER_UNDECLARED: variation_carrier section absent or carrier undeclared"
                .into(),
        ];
    }
    let vc = vc.unwrap();
    let carrier_s = py_str(&carrier);
    if carrier_s == "slider" && carrier.is_string() {
        return vec![
            "VARIATION_CARRIER_REFUSED: carrier 'slider' — variation never ships as runtime sliders (S-A2)"
                .into(),
        ];
    }
    let unit = if carrier.is_string() {
        variation_unit(&carrier_s)
    } else {
        None
    };
    if unit.is_none() {
        let mut vocab: Vec<&str> = crate::common::VARIATION_UNITS
            .iter()
            .map(|(c, _)| *c)
            .collect();
        vocab.sort();
        let vocab_v = arr(vocab.iter().map(|c| s(c)).collect());
        return vec![format!(
            "VARIATION_CARRIER_REFUSED: carrier {} is not in the closed vocabulary {}",
            py_repr(&carrier),
            py_repr(&vocab_v)
        )];
    }
    let unit = unit.unwrap();
    let budget_unit = get(vc, "budget_unit").cloned().unwrap_or(Value::Null);
    if !py_eq(&budget_unit, &s(unit)) {
        errs.push(format!(
            "VARIATION_UNIT_MISMATCH: carrier {} budgets in {}, not {}",
            carrier_s,
            unit,
            py_repr(&budget_unit)
        ));
    }
    if carrier_s == "panel" {
        let morph = get(spec, "face_panel")
            .and_then(|f| get(f, "morph_count"))
            .cloned()
            .unwrap_or(Value::Null);
        let bc = get(vc, "budget_count").cloned().unwrap_or(Value::Null);
        if !py_eq(&bc, &morph) {
            errs.push(format!(
                "VARIATION_BUDGET_MISMATCH: panel budget_count {} != face-panel morph count {}",
                py_str(&bc),
                py_str(&morph)
            ));
        }
    }
    errs
}

fn verify_build_spec(spec: &Value, census_entry: Option<&Value>) -> Vec<String> {
    let mut errs = Vec::new();
    if get(spec, "format").and_then(|v| v.as_str()) != Some("extraction-to-build-spec/1")
        || !py_eq(get(spec, "spec_version").unwrap_or(&Value::Null), &inum(1))
    {
        return vec!["FORMAT_MISMATCH: format/spec_version".into()];
    }
    if !check_hash(spec) {
        errs.push("HASH_MISMATCH: spec_hash does not recompute (W-5 binding)".into());
    }
    if let Some(entry) = census_entry {
        let gh = get(spec, "provenance")
            .and_then(|p| get(p, "geometry_hash"))
            .cloned()
            .unwrap_or(Value::Null);
        if !py_eq(&s(&sha256_hex(&canon(entry))), &gh) {
            errs.push("HASH_MISMATCH: geometry_hash does not match the census entry (W-5)".into());
        }
    }
    let anchors_list = get(spec, "anchors")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let anchor_ids: HashSet<String> = anchors_list
        .iter()
        .filter_map(|a| {
            get(a, "anchor_id")
                .and_then(|v| v.as_str())
                .map(|x| x.to_string())
        })
        .collect();
    if anchor_ids.is_empty() {
        errs.push("MISSING_PIVOT: anchors[] is empty — no pivot set".into());
    }
    let parts = get(spec, "part_inventory")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for p in &parts {
        let oa = get(p, "owning_anchor").cloned().unwrap_or(Value::Null);
        if !truthy(Some(&oa)) || !anchor_ids.contains(&py_str(&oa)) {
            errs.push(format!(
                "MISSING_PIVOT: part {} has no resolvable owning anchor/pivot",
                py_str(get(p, "part_id").unwrap_or(&Value::Null))
            ));
        }
        if !get(p, "draw_order").map(is_py_int).unwrap_or(false) {
            errs.push(format!(
                "UNDECLARED_DRAW_ORDER: part {} carries no declared draw order",
                py_str(get(p, "part_id").unwrap_or(&Value::Null))
            ));
        }
    }
    let palette = get(spec, "palette_materials")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if !palette.iter().any(|m| truthy(get(m, "palette_anchor"))) {
        errs.push(
            "PALETTE_ANCHOR_ABSENT: no palette_materials entry carries palette_anchor=true".into(),
        );
    }
    errs.extend(verify_bindpose_proportions(spec));
    errs.extend(verify_corrective_budget(spec));
    errs.extend(verify_variation_carrier(spec));
    errs
}

const PART_SPEC_TOP: [&str; 11] = [
    "format",
    "spec_version",
    "subject",
    "provenance",
    "grid",
    "palette_ref",
    "proportion_ref",
    "parts",
    "hash_binding",
    "skinning",
    "_adapter",
];

fn rect_of(host_part: &Value) -> Option<[i64; 4]> {
    let prop = get(host_part, "proportion")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let re = regex::Regex::new(r"rect \((\d+), (\d+), (\d+), (\d+)\)").unwrap();
    re.captures(prop).map(|c| {
        [
            c[1].parse().unwrap(),
            c[2].parse().unwrap(),
            c[3].parse().unwrap(),
            c[4].parse().unwrap(),
        ]
    })
}

fn verify_skinning(spec: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    let sk = get(spec, "skinning").cloned().unwrap_or(Value::Null);
    if get(&sk, "extension").and_then(|v| v.as_str()) != Some("part-spec-skinning/1") {
        return vec!["SKINNING_FORMAT_MISMATCH: extension tag is not part-spec-skinning/1".into()];
    }
    let bones_list = get(&sk, "bones")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut bones: Vec<(Value, Value)> = Vec::new(); // (name, bone) insertion order
    for b in &bones_list {
        let name = get(b, "name").cloned().unwrap_or(Value::Null);
        if let Some(slot) = bones.iter_mut().find(|(n, _)| py_eq(n, &name)) {
            slot.1 = b.clone();
        } else {
            bones.push((name, b.clone()));
        }
    }
    let bone_names: Vec<Value> = bones.iter().map(|(n, _)| n.clone()).collect();
    let in_bones = |v: &Value| bone_names.iter().any(|n| py_eq(n, v));
    if bones.is_empty() || bones.len() != bones_list.len() {
        errs.push("SKINNING_UNRESOLVED_BONE: bones[] empty or names not unique".into());
    }
    let bone_by_name = |v: &Value| {
        bones
            .iter()
            .find(|(n, _)| py_eq(n, v))
            .map(|(_, b)| b.clone())
    };
    for b in &bones_list {
        let parent = get(b, "parent").cloned().unwrap_or(Value::Null);
        if parent != Value::Null && !in_bones(&parent) {
            errs.push(format!(
                "SKINNING_UNRESOLVED_BONE: bone {} parent {} not in bones[]",
                py_str(get(b, "name").unwrap_or(&Value::Null)),
                py_str(&parent)
            ));
        }
        let mut seen: Vec<Value> = Vec::new();
        let mut cur = get(b, "name").cloned().unwrap_or(Value::Null);
        while cur != Value::Null && in_bones(&cur) {
            if seen.iter().any(|x| py_eq(x, &cur)) {
                errs.push(format!(
                    "SKINNING_BONE_CYCLE: parent chain cycles at {}",
                    py_str(&cur)
                ));
                break;
            }
            seen.push(cur.clone());
            cur = bone_by_name(&cur)
                .and_then(|bb| get(&bb, "parent").cloned())
                .unwrap_or(Value::Null);
        }
    }
    let pages: Vec<Value> = get(&sk, "texture_pages")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|p| get(p, "index").cloned().unwrap_or(Value::Null))
                .collect()
        })
        .unwrap_or_default();
    let host_list = get(spec, "parts")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut host: Vec<(Value, Value)> = Vec::new();
    for p in &host_list {
        host.push((get(p, "part_id").cloned().unwrap_or(Value::Null), p.clone()));
    }
    let sk_parts_list = get(&sk, "parts")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut sk_parts: Vec<(Value, Value)> = Vec::new();
    for p in &sk_parts_list {
        let pid = get(p, "part_id").cloned().unwrap_or(Value::Null);
        if let Some(slot) = sk_parts.iter_mut().find(|(n, _)| py_eq(n, &pid)) {
            slot.1 = p.clone();
        } else {
            sk_parts.push((pid, p.clone()));
        }
    }
    let host_ids: Vec<Value> = host.iter().map(|(n, _)| n.clone()).collect();
    let sk_ids: Vec<Value> = sk_parts.iter().map(|(n, _)| n.clone()).collect();
    let only_sk: Vec<String> = sk_ids
        .iter()
        .filter(|id| !host_ids.iter().any(|h| py_eq(h, id)))
        .map(py_str)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let only_host: Vec<String> = host_ids
        .iter()
        .filter(|id| !sk_ids.iter().any(|h| py_eq(h, id)))
        .map(py_str)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if only_sk.len() + only_host.len() > 0 || sk_ids.len() != host_ids.len() {
        errs.push(format!(
            "SKINNING_PART_MISMATCH: skinning parts[] != host parts[] (only in skinning: {}; only in host: {})",
            py_repr(&arr(only_sk.iter().map(|x| s(x)).collect())),
            py_repr(&arr(only_host.iter().map(|x| s(x)).collect()))
        ));
    }
    let band = get(&sk, "weight_rule")
        .and_then(|w| get(w, "band_px"))
        .cloned()
        .unwrap_or_else(|| inum(36));
    let band_f = as_f64(&band);
    for (pid, sp) in &sk_parts {
        let host_part = match host.iter().find(|(n, _)| py_eq(n, pid)) {
            Some((_, h)) => h.clone(),
            None => continue,
        };
        let pid_s = py_str(pid);
        let pivot_bone = get(sp, "pivot_bone").cloned().unwrap_or(Value::Null);
        if !in_bones(&pivot_bone) {
            errs.push(format!(
                "SKINNING_UNRESOLVED_BONE: part {} pivot_bone {} not in bones[]",
                pid_s,
                py_str(&pivot_bone)
            ));
        }
        let chain = get(sp, "chain").cloned().unwrap_or(Value::Null);
        for role in ["top", "bottom"] {
            let v = get(&chain, role).cloned().unwrap_or(Value::Null);
            if !in_bones(&v) {
                errs.push(format!(
                    "SKINNING_UNRESOLVED_BONE: part {} chain {} {} not in bones[]",
                    pid_s,
                    role,
                    py_str(&v)
                ));
            }
        }
        let tp = get(sp, "texture_page").cloned().unwrap_or(Value::Null);
        if !pages.iter().any(|p| py_eq(p, &tp)) {
            errs.push(format!(
                "SKINNING_UNRESOLVED_TEXTURE: part {} texture_page {} not in texture_pages[]",
                pid_s,
                py_str(&tp)
            ));
        }
        let rect = get(sp, "rect_canvas")
            .and_then(|v| v.as_array())
            .map(|a| [py_int(&a[0]), py_int(&a[1]), py_int(&a[2]), py_int(&a[3])]);
        let host_rect = rect_of(&host_part);
        if let Some(hr) = host_rect {
            if rect != Some(hr) {
                errs.push(format!(
                    "SKINNING_RECT_MISMATCH: part {} rect_canvas {} != host proportion rect {}",
                    pid_s,
                    py_repr(
                        &rect
                            .map(|r| arr(r.iter().map(|x| inum(*x)).collect()))
                            .unwrap_or(Value::Null)
                    ),
                    py_repr(&arr(hr.iter().map(|x| inum(*x)).collect()))
                ));
                continue;
            }
        }
        let rect = rect.unwrap_or([0, 0, 0, 0]);
        let cols = py_round_int((rect[2] - rect[0]) as f64 / 22.0).clamp(2, 6);
        let rows = py_round_int((rect[3] - rect[1]) as f64 / 22.0).clamp(2, 8);
        let grid = get(sp, "grid").cloned().unwrap_or_else(|| obj(vec![]));
        if !py_eq(get(&grid, "cols").unwrap_or(&Value::Null), &inum(cols))
            || !py_eq(get(&grid, "rows").unwrap_or(&Value::Null), &inum(rows))
        {
            errs.push(format!(
                "SKINNING_RECT_MISMATCH: part {} grid {} != canvas-cells-22/1 recompute cols={} rows={}",
                pid_s,
                py_repr(&grid),
                cols,
                rows
            ));
            continue;
        }
        let weights = get(sp, "weights")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let want_len = ((cols + 1) * (rows + 1)) as usize;
        if weights.len() != want_len {
            errs.push(format!(
                "SKINNING_WEIGHT_SUM: part {} carries {} vertex weights, grid carries {}",
                pid_s,
                weights.len(),
                want_len
            ));
            continue;
        }
        let top = get(&chain, "top").cloned().unwrap_or(Value::Null);
        let bottom = get(&chain, "bottom").cloned().unwrap_or(Value::Null);
        let joint = get(&chain, "joint_y").cloned().unwrap_or_else(|| inum(0));
        let joint_f = as_f64(&joint);
        for (vi, vw) in weights.iter().enumerate() {
            let r = (vi as i64) / (cols + 1);
            let y = rect[1] as f64 + (rect[3] - rect[1]) as f64 * (r as f64 / rows as f64);
            // want: ordered (bone, weight) pairs, Python dict order
            let want: Vec<(Value, f64)> = if py_eq(&top, &bottom) {
                vec![(top.clone(), 1.0)]
            } else {
                let t = ((y - (joint_f - band_f / 2.0)) / band_f).clamp(0.0, 1.0);
                let mut w = vec![(top.clone(), 1.0 - t), (bottom.clone(), t)];
                w.retain(|(_, v)| *v > 0.0);
                w
            };
            let vw_arr = vw.as_array().cloned().unwrap_or_default();
            let mut got: Vec<(Value, f64)> = Vec::new();
            let mut shape_ok = (1..=2).contains(&vw_arr.len());
            let mut broke = false;
            for pair in &vw_arr {
                let pa = match pair.as_array() {
                    Some(pa) if pa.len() == 2 => pa,
                    _ => {
                        shape_ok = false;
                        broke = true;
                        break;
                    }
                };
                if !in_bones(&pa[0]) {
                    errs.push(format!(
                        "SKINNING_UNRESOLVED_BONE: part {} vertex {} influence {} not in bones[]",
                        pid_s,
                        vi,
                        py_str(&pa[0])
                    ));
                    shape_ok = false;
                    broke = true;
                    break;
                }
                if as_f64(&pa[1]).partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                    shape_ok = false;
                }
                // got[pair[0]] = pair[1] (dict assignment: last wins, first position)
                if let Some(slot) = got.iter_mut().find(|(k, _)| py_eq(k, &pa[0])) {
                    slot.1 = as_f64(&pa[1]);
                } else {
                    got.push((pa[0].clone(), as_f64(&pa[1])));
                }
            }
            let _ = broke;
            if !shape_ok {
                errs.push(format!(
                    "SKINNING_WEIGHT_SUM: part {} vertex {} influences are not 1..2 positive (bone, weight) pairs",
                    pid_s, vi
                ));
                continue;
            }
            let sum: f64 = got.iter().map(|(_, v)| *v).sum();
            if (sum - 1.0).abs() > 1e-6 {
                errs.push(format!(
                    "SKINNING_WEIGHT_SUM: part {} vertex {} weights sum to {}, not 1",
                    pid_s,
                    vi,
                    py_float(sum)
                ));
                continue;
            }
            let set_eq = got.len() == want.len()
                && got
                    .iter()
                    .all(|(k, _)| want.iter().any(|(wk, _)| py_eq(wk, k)));
            let vals_ok = want.iter().all(|(wk, wv)| {
                got.iter()
                    .find(|(k, _)| py_eq(k, wk))
                    .map(|(_, gv)| (gv - wv).abs() <= 1e-6)
                    .unwrap_or(false)
            });
            if !set_eq || !vals_ok {
                let got_obj = {
                    let mut m = serde_json::Map::new();
                    for (k, v) in &got {
                        m.insert(py_str(k), fnum(*v));
                    }
                    Value::Object(m)
                };
                let want_obj = {
                    let mut m = serde_json::Map::new();
                    for (k, v) in &want {
                        m.insert(py_str(k), fnum(*v));
                    }
                    Value::Object(m)
                };
                errs.push(format!(
                    "SKINNING_RULE_MISMATCH: part {} vertex {} carried {} != vertical-chain-band/1 derived {}",
                    pid_s,
                    vi,
                    py_repr(&got_obj),
                    py_repr(&want_obj)
                ));
            }
        }
    }
    errs
}

fn verify_part_spec(spec: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    if get(spec, "format").and_then(|v| v.as_str()) != Some("part-spec/1")
        || !py_eq(get(spec, "spec_version").unwrap_or(&Value::Null), &inum(1))
    {
        return vec!["FORMAT_MISMATCH: format/spec_version".into()];
    }
    if !check_hash(spec) {
        errs.push("HASH_MISMATCH: spec_hash does not recompute (W-5 binding)".into());
    }
    let palette: Vec<Value> = get(spec, "palette_ref")
        .and_then(|p| get(p, "colours"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let parts = get(spec, "parts")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for p in &parts {
        let piv = get(p, "pivot").cloned().unwrap_or(Value::Null);
        let piv_ok =
            truthy(Some(&piv)) && ["x", "y", "space"].iter().all(|k| get(&piv, k).is_some());
        if !piv_ok {
            errs.push(format!(
                "MISSING_PIVOT: part {} has no recorded pivot",
                py_str(get(p, "part_id").unwrap_or(&Value::Null))
            ));
        }
        if !get(p, "draw_order").map(is_py_int).unwrap_or(false) {
            errs.push(format!(
                "UNDECLARED_DRAW_ORDER: part {} carries no declared draw order",
                py_str(get(p, "part_id").unwrap_or(&Value::Null))
            ));
        }
        if let Some(colours) = get(p, "palette_colours").and_then(|v| v.as_array()) {
            for c in colours {
                if !palette.iter().any(|x| py_eq(x, c)) {
                    errs.push(format!(
                        "UNRESOLVED_PALETTE_COLOUR: part {} colour {} not in palette_ref",
                        py_str(get(p, "part_id").unwrap_or(&Value::Null)),
                        py_str(c)
                    ));
                }
            }
        }
    }
    // total order over slots, in first-occurrence order
    let mut by_order: Vec<(i64, Vec<Value>)> = Vec::new();
    for p in &parts {
        if let Some(d) = get(p, "draw_order").filter(|v| is_py_int(v)) {
            let key = py_int(d);
            let sg = get(p, "swap_group").cloned().unwrap_or(Value::Null);
            match by_order.iter_mut().find(|(k, _)| *k == key) {
                Some((_, groups)) => {
                    if !groups.iter().any(|g| py_eq(g, &sg)) {
                        groups.push(sg);
                    }
                }
                None => by_order.push((key, vec![sg])),
            }
        }
    }
    for (order, groups) in &by_order {
        let count = parts
            .iter()
            .filter(|p| {
                get(p, "draw_order")
                    .map(|d| is_py_int(d) && py_int(d) == *order)
                    .unwrap_or(false)
            })
            .count();
        if groups.len() > 1 || (groups.len() == 1 && groups.contains(&Value::Null) && count > 1) {
            let named: Vec<String> = groups
                .iter()
                .filter(|g| truthy(Some(g)))
                .map(py_str)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let groups_s = if named.is_empty() {
                "ungrouped parts".to_string()
            } else {
                py_repr(&arr(named.iter().map(|x| s(x)).collect()))
            };
            errs.push(format!(
                "UNDECLARED_DRAW_ORDER: draw orders do not form a declared total order (order {} shared across swap groups {})",
                order, groups_s
            ));
        }
    }
    if palette.is_empty() {
        errs.push(
            "PALETTE_ANCHOR_ABSENT: palette_ref carries no colours (no palette anchor)".into(),
        );
    }
    if let Value::Object(m) = spec {
        for k in m.keys() {
            if !PART_SPEC_TOP.contains(&k.as_str()) {
                errs.push(format!(
                    "UNKNOWN_FIELD: top-level key {} is not part of part-spec/1 and is not a declared extension",
                    k
                ));
            }
        }
    }
    if get(spec, "skinning").is_some() {
        errs.extend(verify_skinning(spec));
    }
    errs
}

pub fn verify_any(spec: &Value, census_entry: Option<&Value>) -> Vec<String> {
    match get(spec, "format").and_then(|v| v.as_str()) {
        Some("extraction-to-build-spec/1") => verify_build_spec(spec, census_entry),
        Some("part-spec/1") => verify_part_spec(spec),
        _ => vec!["FORMAT_MISMATCH: unknown format".into()],
    }
}

fn load_json(path: &str) -> Result<Value, String> {
    let text = std::fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&text).map_err(|e| e.to_string())
}

fn census_entry(census_path: &str, model_en: &str) -> Option<Value> {
    let census = load_json(census_path).ok()?;
    let hits: Vec<Value> = census
        .as_array()?
        .iter()
        .filter(|e| {
            get(e, "model_name_en").and_then(|v| v.as_str()) == Some(model_en)
                && (if truthy(get(e, "bone_count")) {
                    as_f64(get(e, "bone_count").unwrap())
                } else {
                    0.0
                } > 100.0)
        })
        .cloned()
        .collect();
    if hits.len() == 1 {
        Some(hits.into_iter().next().unwrap())
    } else {
        None
    }
}

fn add_float(v: &mut Value, delta: f64) {
    *v = fnum(as_f64(v) + delta);
}

fn selftest(path: &str, census_path: Option<&str>, model_en: Option<&str>) -> i32 {
    let spec = match load_json(path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let entry = match (census_path, model_en) {
        (Some(cp), Some(me)) => census_entry(cp, me),
        _ => None,
    };
    let entry_ref = entry.as_ref();
    let mut lines: Vec<String> = Vec::new();
    let mut ok = true;
    let errs = verify_any(&spec, entry_ref);
    let clean = errs.is_empty();
    lines.push(format!(
        "CLEAN INSTANCE: {}",
        if clean {
            "ACCEPT".to_string()
        } else {
            format!("REJECT {}", errs.join("; "))
        }
    ));
    ok &= clean;

    // control 1: missing pivot
    let mut c = spec.clone();
    let victim = py_str(get(&c["part_inventory"][0], "part_id").unwrap_or(&Value::Null));
    c["part_inventory"][0]["owning_anchor"] = Value::Null;
    let c = rehash(&c);
    let errs = verify_any(&c, entry_ref);
    let trip = errs.iter().any(|e| e.starts_with("MISSING_PIVOT"));
    lines.push(format!(
        "CONTROL missing-pivot (part {}): {} — {}",
        victim,
        if trip { "TRIPPED" } else { "NOT TRIPPED" },
        errs.join("; ")
    ));
    ok &= trip;

    // control 2: undeclared draw order
    let mut c = spec.clone();
    let victim = py_str(get(&c["part_inventory"][1], "part_id").unwrap_or(&Value::Null));
    if let Value::Object(m) = &mut c["part_inventory"][1] {
        m.shift_remove("draw_order");
    }
    let c = rehash(&c);
    let errs = verify_any(&c, entry_ref);
    let trip = errs.iter().any(|e| e.starts_with("UNDECLARED_DRAW_ORDER"));
    lines.push(format!(
        "CONTROL undeclared-draw-order (part {}): {} — {}",
        victim,
        if trip { "TRIPPED" } else { "NOT TRIPPED" },
        errs.join("; ")
    ));
    ok &= trip;

    // control 3: palette anchor absent
    let mut c = spec.clone();
    if let Some(mats) = c["palette_materials"].as_array_mut() {
        for m in mats.iter_mut() {
            m["palette_anchor"] = Value::Bool(false);
            m["texture_locator"] = Value::Null;
        }
    }
    let c = rehash(&c);
    let errs = verify_any(&c, entry_ref);
    let trip = errs.iter().any(|e| e.starts_with("PALETTE_ANCHOR_ABSENT"));
    lines.push(format!(
        "CONTROL palette-anchor-absent: {} — {}",
        if trip { "TRIPPED" } else { "NOT TRIPPED" },
        errs.join("; ")
    ));
    ok &= trip;

    // control 4: hash tamper
    let mut c = spec.clone();
    add_float(&mut c["proportions"]["height_native"], 1.0);
    let errs = verify_any(&c, entry_ref);
    let trip = errs.iter().any(|e| e.starts_with("HASH_MISMATCH"));
    lines.push(format!(
        "CONTROL hash-tamper (height_native +1.0, stale spec_hash): {} — {}",
        if trip { "TRIPPED" } else { "NOT TRIPPED" },
        errs.join("; ")
    ));
    ok &= trip;

    // T3 controls
    let t3 = |label: &str,
              mutate: &dyn Fn(&mut Value),
              code: &str,
              lines: &mut Vec<String>,
              ok: &mut bool| {
        let mut c = spec.clone();
        mutate(&mut c);
        let c = rehash(&c);
        let errs = verify_any(&c, entry_ref);
        let trip = errs.iter().any(|e| e.starts_with(code));
        lines.push(format!(
            "CONTROL {}: {} — {}",
            label,
            if trip { "TRIPPED" } else { "NOT TRIPPED" },
            errs.join("; ")
        ));
        *ok &= trip;
    };
    t3(
        "folded-correctives (base=total, corrective=0)",
        &|c: &mut Value| {
            let total = get(&c["corrective_budget"], "total_bone_count")
                .cloned()
                .unwrap_or(Value::Null);
            c["corrective_budget"]["base_bone_count"] = total;
            c["corrective_budget"]["corrective_bone_count"] = inum(0);
            c["corrective_budget"]["corrective_bones"] = arr(vec![]);
        },
        "CORRECTIVE_COUNT_MISMATCH",
        &mut lines,
        &mut ok,
    );
    t3(
        "variation-carrier-slider",
        &|c: &mut Value| {
            c["variation_carrier"]["carrier"] = s("slider");
        },
        "VARIATION_CARRIER_REFUSED",
        &mut lines,
        &mut ok,
    );
    t3(
        "head-unit-ratio-tamper (0.2)",
        &|c: &mut Value| {
            c["bindpose_proportions"]["head_unit_ratio"] = fnum(0.2);
        },
        "PROPORTION_RATIO_MISMATCH",
        &mut lines,
        &mut ok,
    );
    t3(
        "proportion-source-avatar-metadata",
        &|c: &mut Value| {
            c["bindpose_proportions"]["derived_from"] = s("avatar-metadata");
        },
        "PROPORTION_SOURCE_REFUSED",
        &mut lines,
        &mut ok,
    );

    lines.push(format!(
        "VERDICT: {}",
        if ok {
            "PASS — clean accept with all controls TRIPPED in the same run"
        } else {
            "FAIL/UNVERIFIED — see lines above"
        }
    ));
    println!("{}", lines.join("\n"));
    if ok { 0 } else { 1 }
}

fn selftest_part(path: &str) -> i32 {
    let spec = match load_json(path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut lines: Vec<String> = Vec::new();
    let mut ok = true;
    let errs = verify_any(&spec, None);
    let clean = errs.is_empty();
    lines.push(format!(
        "CLEAN INSTANCE: {}",
        if clean {
            "ACCEPT".to_string()
        } else {
            format!("REJECT {}", errs.join("; "))
        }
    ));
    ok &= clean;

    let control = |label: String,
                   mutate: &dyn Fn(&mut Value),
                   code: &str,
                   lines: &mut Vec<String>,
                   ok: &mut bool| {
        let mut c = spec.clone();
        mutate(&mut c);
        let c = rehash(&c);
        let errs = verify_any(&c, None);
        let trip = errs.iter().any(|e| e.starts_with(code));
        lines.push(format!(
            "CONTROL {}: {} — {}",
            label,
            if trip { "TRIPPED" } else { "NOT TRIPPED" },
            if errs.is_empty() {
                "accepted".to_string()
            } else {
                errs.join("; ")
            }
        ));
        *ok &= trip;
    };
    let first_pid = py_str(get(&spec["parts"][0], "part_id").unwrap_or(&Value::Null));
    control(
        format!("missing-pivot (part {})", first_pid),
        &|c: &mut Value| {
            c["parts"][0]["pivot"] = Value::Null;
        },
        "MISSING_PIVOT",
        &mut lines,
        &mut ok,
    );
    control(
        "unknown-top-level-key (skinningg)".into(),
        &|c: &mut Value| {
            if let Value::Object(m) = c {
                m.insert("skinningg".into(), obj(vec![]));
            }
        },
        "UNKNOWN_FIELD",
        &mut lines,
        &mut ok,
    );
    control(
        "draw-order duplicated across swap groups".into(),
        &|c: &mut Value| {
            let a_order = get(&c["parts"][0], "draw_order")
                .cloned()
                .unwrap_or(Value::Null);
            let a_group = get(&c["parts"][0], "swap_group")
                .cloned()
                .unwrap_or(Value::Null);
            c["parts"][1]["draw_order"] = a_order;
            let b_group = get(&c["parts"][1], "swap_group")
                .cloned()
                .unwrap_or(Value::Null);
            if py_eq(&b_group, &a_group) {
                c["parts"][1]["swap_group"] = s("__control_other__");
            }
        },
        "UNDECLARED_DRAW_ORDER",
        &mut lines,
        &mut ok,
    );
    if get(&spec, "skinning").is_some() {
        control(
            "skinning-unresolved-bone".into(),
            &|c: &mut Value| {
                c["skinning"]["parts"][0]["chain"]["top"] = s("no_such_bone");
            },
            "SKINNING_UNRESOLVED_BONE",
            &mut lines,
            &mut ok,
        );
        control(
            "skinning-weight-sum (+0.05)".into(),
            &|c: &mut Value| {
                add_float(&mut c["skinning"]["parts"][0]["weights"][0][0][1], 0.05);
            },
            "SKINNING_WEIGHT_SUM",
            &mut lines,
            &mut ok,
        );
        control(
            "skinning-rule-mismatch (swapped influences)".into(),
            &|c: &mut Value| {
                if let Some(parts) = c["skinning"]["parts"].as_array_mut() {
                    'outer: for sp in parts.iter_mut() {
                        if let Some(weights) = sp["weights"].as_array_mut() {
                            for vw in weights.iter_mut() {
                                if let Some(pair) = vw.as_array_mut() {
                                    if pair.len() == 2 {
                                        let a = pair[0][1].clone();
                                        let b = pair[1][1].clone();
                                        pair[0][1] = b;
                                        pair[1][1] = a;
                                        break 'outer;
                                    }
                                }
                            }
                        }
                    }
                }
            },
            "SKINNING_RULE_MISMATCH",
            &mut lines,
            &mut ok,
        );
        control(
            "skinning-unresolved-texture".into(),
            &|c: &mut Value| {
                c["skinning"]["parts"][0]["texture_page"] = inum(999);
            },
            "SKINNING_UNRESOLVED_TEXTURE",
            &mut lines,
            &mut ok,
        );
        // hash tamper (rehash would heal it, so it runs un-rehashed)
        let mut c = spec.clone();
        let cur = get(&c["skinning"]["bones"][0], "abs_canvas")
            .and_then(|v| v.as_array())
            .map(|a| a[0].clone())
            .unwrap_or(Value::Null);
        c["skinning"]["bones"][0]["abs_canvas"][0] = if cur.is_i64() || cur.is_u64() {
            inum(py_int(&cur) + 1)
        } else {
            fnum(as_f64(&cur) + 1.0)
        };
        let errs = verify_any(&c, None);
        let trip = errs.iter().any(|e| e.starts_with("HASH_MISMATCH"));
        lines.push(format!(
            "CONTROL skinning-hash-tamper (bone x +1, stale hash): {} — {}",
            if trip { "TRIPPED" } else { "NOT TRIPPED" },
            errs.join("; ")
        ));
        ok &= trip;
    }
    lines.push(format!(
        "VERDICT: {}",
        if ok {
            "PASS — clean accept with all controls TRIPPED in the same run"
        } else {
            "FAIL/UNVERIFIED — see lines above"
        }
    ));
    println!("{}", lines.join("\n"));
    if ok { 0 } else { 1 }
}

pub fn run(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!(
            "usage: build-spec-verify <spec.json> | --selftest <spec.json> [--census <census.json> <model>] | --selftest-part <spec.json>"
        );
        return 2;
    }
    if args[0] == "--selftest-part" {
        if args.len() < 2 {
            eprintln!("usage: build-spec-verify --selftest-part <spec.json>");
            return 2;
        }
        return selftest_part(&args[1]);
    }
    if args[0] == "--selftest" {
        let rest = &args[1..];
        if rest.is_empty() {
            eprintln!("usage: build-spec-verify --selftest <spec.json>");
            return 2;
        }
        let (mut census, mut model) = (None, None);
        if let Some(i) = rest.iter().position(|a| a == "--census") {
            census = rest.get(i + 1).map(|x| x.as_str());
            model = rest.get(i + 2).map(|x| x.as_str());
        }
        return selftest(&rest[0], census, model);
    }
    let spec = match load_json(&args[0]) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let errs = verify_any(&spec, None);
    if errs.is_empty() {
        println!("ACCEPT {}", args[0]);
        0
    } else {
        println!("REJECT {} — {}", args[0], errs.join("; "));
        1
    }
}
