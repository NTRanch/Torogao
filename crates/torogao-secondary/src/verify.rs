//! The mechanical gates over an (original, candidate) pair:
//! append-only proof, the weight rule checked vertex by vertex,
//! and the weight-leak census (a secondary joint influencing any
//! vertex outside its chain's region is a leak). All counts are
//! mechanical; the first violation refuses by name with its code.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::author::select_chain_verts;
use crate::error::{Result, SecondaryError};
use crate::glb::{self, GlbDocument};
use crate::plan::Plan;

fn refused(code: &'static str, detail: String) -> SecondaryError {
    SecondaryError::Refused { code, detail }
}

pub fn verify(orig_bytes: &[u8], cand_bytes: &[u8], plan: &Plan) -> Result<Value> {
    let orig = GlbDocument::parse(orig_bytes)?;
    let cand = GlbDocument::parse(cand_bytes)?;

    // (0) BIN prefix: the candidate's BIN begins with the
    // original's BIN bytes, byte for byte — every original
    // accessor's data is therefore unchanged at the byte level.
    if cand.bin.len() < orig.bin.len() || cand.bin[..orig.bin.len()] != orig.bin[..] {
        return Err(refused(
            "TG-SEC-VERIFY-BIN-PREFIX",
            "candidate BIN does not begin with the original BIN bytes".to_string(),
        ));
    }

    let orig_joints = orig.json["skins"][0]["joints"]
        .as_array()
        .expect("joints")
        .clone();
    let cand_joints = cand.json["skins"][0]["joints"]
        .as_array()
        .expect("joints")
        .clone();
    let orig_joint_count = orig_joints.len();
    if cand_joints.len() <= orig_joint_count {
        return Err(refused(
            "TG-SEC-VERIFY-NO-APPEND",
            "candidate carries no appended joints".to_string(),
        ));
    }
    // (1) Append-only: original joints identical in order (node
    // indices), hence in name and bind order.
    for (i, j) in orig_joints.iter().enumerate() {
        if cand_joints[i] != *j {
            return Err(refused(
                "TG-SEC-VERIFY-JOINT-ORDER",
                format!("joint {i} changed: {j} -> {}", cand_joints[i]),
            ));
        }
        let node = j.as_u64().expect("joint node") as usize;
        if orig.json["nodes"][node]["name"] != cand.json["nodes"][node]["name"] {
            return Err(refused(
                "TG-SEC-VERIFY-JOINT-NAME",
                format!("joint {i} name changed"),
            ));
        }
    }
    // Bind data: the first orig_joint_count inverse bind matrices
    // are bit-identical.
    {
        let o = glb::read_f32s(
            &orig,
            orig.json["skins"][0]["inverseBindMatrices"]
                .as_u64()
                .expect("ibm") as usize,
        )?;
        let c = glb::read_f32s(
            &cand,
            cand.json["skins"][0]["inverseBindMatrices"]
                .as_u64()
                .expect("ibm") as usize,
        )?;
        if c.len() < o.len() {
            return Err(refused(
                "TG-SEC-VERIFY-IBM",
                "candidate IBM accessor is shorter than the original's".to_string(),
            ));
        }
        for (i, (a, b)) in o.iter().zip(c.iter()).enumerate() {
            if a.to_bits() != b.to_bits() {
                return Err(refused(
                    "TG-SEC-VERIFY-IBM",
                    format!("inverse bind value {i} changed: {a} -> {b}"),
                ));
            }
        }
    }
    // Original nodes: TRS/name bit-identical as JSON values;
    // children may only gain appended secondary nodes at the end.
    let orig_nodes = orig.json["nodes"].as_array().expect("nodes");
    let cand_nodes = cand.json["nodes"].as_array().expect("nodes");
    for (i, node) in orig_nodes.iter().enumerate() {
        let cnode = &cand_nodes[i];
        for key in [
            "name",
            "translation",
            "rotation",
            "scale",
            "matrix",
            "mesh",
            "skin",
        ] {
            if node.get(key) != cnode.get(key) {
                return Err(refused(
                    "TG-SEC-VERIFY-NODE",
                    format!("node {i} field {key} changed"),
                ));
            }
        }
        let oc = node
            .get("children")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let cc = cnode
            .get("children")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if cc.len() < oc.len() || cc[..oc.len()] != oc[..] {
            return Err(refused(
                "TG-SEC-VERIFY-NODE-CHILDREN",
                format!("node {i} original children changed"),
            ));
        }
        for extra in &cc[oc.len()..] {
            let child = extra.as_u64().expect("child") as usize;
            if child < orig_nodes.len() {
                return Err(refused(
                    "TG-SEC-VERIFY-NODE-CHILDREN",
                    format!(
                        "node {i} gained original node {child} as a child; only appended nodes may be added"
                    ),
                ));
            }
        }
    }
    // Non-skinning attributes and indices keep their accessors.
    for (mi, mesh) in orig.json["meshes"]
        .as_array()
        .expect("meshes")
        .iter()
        .enumerate()
    {
        let op = &mesh["primitives"][0];
        let cp = &cand.json["meshes"][mi]["primitives"][0];
        if op.get("indices") != cp.get("indices") || op.get("targets") != cp.get("targets") {
            return Err(refused(
                "TG-SEC-VERIFY-MESH",
                format!("mesh {mi} indices/targets changed"),
            ));
        }
        let oa = op["attributes"].as_object().expect("attrs");
        let ca = cp["attributes"].as_object().expect("attrs");
        for (key, value) in oa {
            if key == "JOINTS_0" || key == "WEIGHTS_0" {
                continue;
            }
            if ca.get(key) != Some(value) {
                return Err(refused(
                    "TG-SEC-VERIFY-MESH",
                    format!("mesh {mi} attribute {key} accessor changed"),
                ));
            }
        }
    }

    // (2)+(leak) Weight rule, recomputed from the original + plan.
    // Expected edits: (mesh, vert) -> (new joint, w_new, dom_slot, dom_new)
    let mut expected: BTreeMap<(usize, usize), (u32, f32, usize, f32)> = BTreeMap::new();
    for (ci, chain) in plan.chains.iter().enumerate() {
        let base = orig_joint_count + plan.chains[..ci].iter().map(|c| c.segments).sum::<usize>();
        for sel in select_chain_verts(&orig, plan, ci)? {
            let alpha = plan.alpha_cap * (sel.segment + 1) as f64 / chain.segments as f64;
            let w_new = (alpha * sel.w_dom as f64) as f32;
            let dom_new = (sel.w_dom as f64 - alpha * sel.w_dom as f64) as f32;
            expected.insert(
                (sel.mesh, sel.vert),
                ((base + sel.segment) as u32, w_new, sel.dom_slot, dom_new),
            );
        }
    }
    let mut leak = 0usize;
    let mut reweighted = 0usize;
    let mut sum_violations = 0usize;
    let mut secondary_weight_total = 0.0f64;
    for (mi, mesh) in cand.json["meshes"]
        .as_array()
        .expect("meshes")
        .iter()
        .enumerate()
    {
        let cp = &mesh["primitives"][0];
        let cj = glb::read_ints(
            &cand,
            cp["attributes"]["JOINTS_0"].as_u64().expect("j") as usize,
        )?;
        let cw = glb::read_f32s(
            &cand,
            cp["attributes"]["WEIGHTS_0"].as_u64().expect("w") as usize,
        )?;
        let op = &orig.json["meshes"][mi]["primitives"][0];
        let oj = glb::read_ints(
            &orig,
            op["attributes"]["JOINTS_0"].as_u64().expect("j") as usize,
        )?;
        let ow = glb::read_f32s(
            &orig,
            op["attributes"]["WEIGHTS_0"].as_u64().expect("w") as usize,
        )?;
        let count = cw.len() / 4;
        for v in 0..count {
            let mut sum = 0.0f64;
            for s in 0..4 {
                let w = cw[v * 4 + s];
                if !(0.0..=1.0).contains(&w) || w.is_nan() {
                    return Err(refused(
                        "TG-SEC-VERIFY-WEIGHT-RANGE",
                        format!("mesh {mi} vertex {v} slot {s} weight {w} outside [0,1]"),
                    ));
                }
                sum += w as f64;
                if cj[v * 4 + s] as usize >= orig_joint_count {
                    secondary_weight_total += w as f64;
                }
            }
            if (sum - 1.0).abs() > 1e-5 {
                sum_violations += 1;
            }
            let has_secondary = (0..4).any(|s| cj[v * 4 + s] as usize >= orig_joint_count);
            match expected.get(&(mi, v)) {
                None => {
                    if has_secondary {
                        leak += 1;
                        return Err(refused(
                            "TG-SEC-VERIFY-LEAK",
                            format!(
                                "mesh {mi} vertex {v} lies outside every region but carries a secondary joint (leak census so far: {leak})"
                            ),
                        ));
                    }
                    // Bit-identical slots required outside regions.
                    for s in 0..4 {
                        if cj[v * 4 + s] != oj[v * 4 + s]
                            || cw[v * 4 + s].to_bits() != ow[v * 4 + s].to_bits()
                        {
                            return Err(refused(
                                "TG-SEC-VERIFY-UNTOUCHED",
                                format!(
                                    "mesh {mi} vertex {v} slot {s} changed outside every region"
                                ),
                            ));
                        }
                    }
                }
                Some(&(joint, w_new, dom_slot, dom_new)) => {
                    reweighted += 1;
                    let mut found = 0usize;
                    for s in 0..4 {
                        if cj[v * 4 + s] == joint {
                            found += 1;
                            if cw[v * 4 + s].to_bits() != w_new.to_bits() {
                                return Err(refused(
                                    "TG-SEC-VERIFY-RULE",
                                    format!(
                                        "mesh {mi} vertex {v}: secondary weight {} != rule value {w_new}",
                                        cw[v * 4 + s]
                                    ),
                                ));
                            }
                        } else if s == dom_slot {
                            if cw[v * 4 + s].to_bits() != dom_new.to_bits()
                                || cj[v * 4 + s] != oj[v * 4 + s]
                            {
                                return Err(refused(
                                    "TG-SEC-VERIFY-RULE",
                                    format!(
                                        "mesh {mi} vertex {v}: host slot does not carry the rule's reduced weight"
                                    ),
                                ));
                            }
                        } else if cj[v * 4 + s] != oj[v * 4 + s]
                            || cw[v * 4 + s].to_bits() != ow[v * 4 + s].to_bits()
                        {
                            return Err(refused(
                                "TG-SEC-VERIFY-RULE",
                                format!(
                                    "mesh {mi} vertex {v} slot {s} changed beyond the stated rule"
                                ),
                            ));
                        }
                    }
                    if found != 1 {
                        return Err(refused(
                            "TG-SEC-VERIFY-RULE",
                            format!(
                                "mesh {mi} vertex {v}: secondary joint appears {found} times, expected exactly 1"
                            ),
                        ));
                    }
                }
            }
        }
    }
    if leak > 0 {
        return Err(refused(
            "TG-SEC-VERIFY-LEAK",
            format!("{leak} vertices outside every region carry a secondary joint"),
        ));
    }
    if sum_violations > 0 {
        return Err(refused(
            "TG-SEC-VERIFY-WEIGHT-SUM",
            format!("{sum_violations} vertices have weight sums off 1.0 by more than 1e-5"),
        ));
    }
    if reweighted != expected.len() {
        return Err(refused(
            "TG-SEC-VERIFY-RULE",
            format!(
                "reweighted {reweighted} vertices, expected {}",
                expected.len()
            ),
        ));
    }
    Ok(json!({
        "format": "torogao-secondary-verify/1",
        "verdict": "PASS",
        "orig_joints": orig_joint_count,
        "candidate_joints": cand_joints.len(),
        "bin_prefix_bytes": orig.bin.len(),
        "reweighted_vertices": reweighted,
        "leak_vertices": leak,
        "weight_sum_violations": sum_violations,
        "secondary_weight_total": secondary_weight_total,
    }))
}
