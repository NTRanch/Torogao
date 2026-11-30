//! T2-A carrier check: the GLB carrier path for PSD links.
//!
//! Loads a GLB, extracts the `ai.qompass.torogao.softbody`
//! declaration from `extensions`, parses it, resolves it
//! against the GLB skeleton, and validates every PSD morph
//! name against the body mesh's morph target names
//! (TRG-EXT-002 on an unresolvable name).
//!
//! Usage: psd_carrier_check --glb FILE [--bogus] [--rest-census]
//! `--bogus` renames the first declared press morph to a
//! nonexistent one before validation: the planted positive
//! control. It must refuse with TRG-EXT-002 (exit 2), proving
//! the carrier path can catch an unresolvable morph name.
//!
//! `--rest-census` (F1 gate, 2026-11-30) additionally steps the
//! carrier's sim at the rest pose for 240 ticks and reports,
//! per region, the settled-window (last 60 ticks) maxima of
//! contact factor, press/seat weight and envelope excess. The
//! census REFUSES (exit 3, regions named) any region with
//! rest envelope excess > 0.0 mm or rest press/seat weight
//! > 0.0: rest penetration is unshippable at authoring time,
//! not merely visible.

use std::process::ExitCode;

use torogao_rig::math::{Mat4, Quat, Vec3};
use torogao_rig::softbody::{
    JointRest, NodeInfo, SoftbodySim, parse_softbody_payload, resolve_softbody, validate_psd_morphs,
};

fn vec3_of(value: Option<&serde_json::Value>) -> Vec3 {
    match value.and_then(|v| v.as_array()) {
        Some(a) if a.len() == 3 => Vec3::new(
            a[0].as_f64().unwrap_or(0.0) as f32,
            a[1].as_f64().unwrap_or(0.0) as f32,
            a[2].as_f64().unwrap_or(0.0) as f32,
        ),
        _ => Vec3::ZERO,
    }
}

fn quat_of(value: Option<&serde_json::Value>) -> Quat {
    match value.and_then(|v| v.as_array()) {
        Some(a) if a.len() == 4 => Quat {
            x: a[0].as_f64().unwrap_or(0.0) as f32,
            y: a[1].as_f64().unwrap_or(0.0) as f32,
            z: a[2].as_f64().unwrap_or(0.0) as f32,
            w: a[3].as_f64().unwrap_or(1.0) as f32,
        },
        _ => Quat::IDENTITY,
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let bogus = args.iter().any(|a| a == "--bogus");
    let rest_census = args.iter().any(|a| a == "--rest-census");
    let Some(path) = args.windows(2).find(|w| w[0] == "--glb").map(|w| &w[1]) else {
        eprintln!("usage: psd_carrier_check --glb FILE [--bogus]");
        return ExitCode::FAILURE;
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        eprintln!("not a GLB");
        return ExitCode::FAILURE;
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap_or([0; 4])) as usize;
    let gltf: serde_json::Value = match serde_json::from_slice(&bytes[20..20 + json_len]) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("GLB JSON: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Morph target names of the body mesh (mesh 0).
    let target_names: Vec<&str> = gltf["meshes"][0]["extras"]["targetNames"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    // The declaration payload.
    let mut decl_text = gltf["extensions"]["ai.qompass.torogao.softbody"].to_string();
    if bogus {
        // Plant the control: point one PSD link at a morph the
        // carrier does not carry.
        decl_text = decl_text.replacen("SB_Breast_L_Press", "SB_NoSuchMorph", 1);
    }
    let names = match parse_softbody_payload(decl_text.as_bytes()) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("parse: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = validate_psd_morphs(&names, &target_names) {
        eprintln!("validate_psd_morphs: {e}");
        return ExitCode::from(2);
    }
    // Node table for resolution.
    let node_objs = gltf["nodes"].as_array().cloned().unwrap_or_default();
    let mut parents: Vec<Option<usize>> = vec![None; node_objs.len()];
    for (i, n) in node_objs.iter().enumerate() {
        if let Some(children) = n["children"].as_array() {
            for c in children {
                if let Some(ci) = c.as_u64() {
                    parents[ci as usize] = Some(i);
                }
            }
        }
    }
    let nodes: Vec<NodeInfo> = node_objs
        .iter()
        .enumerate()
        .map(|(i, n)| NodeInfo {
            name: n["name"].as_str().unwrap_or_default().to_owned(),
            parent: parents[i],
            rest_translation: match n["translation"].as_array() {
                Some(a) if a.len() == 3 => Vec3::new(
                    a[0].as_f64().unwrap_or(0.0) as f32,
                    a[1].as_f64().unwrap_or(0.0) as f32,
                    a[2].as_f64().unwrap_or(0.0) as f32,
                ),
                _ => Vec3::ZERO,
            },
        })
        .collect();
    let decl = match resolve_softbody(names, &nodes, &[]) {
        Ok(decl) => decl,
        Err(e) => {
            eprintln!("resolve: {e}");
            return ExitCode::FAILURE;
        }
    };
    let linked = decl.regions.iter().filter(|r| r.psd.is_some()).count();
    println!(
        "PSD_CARRIER_OK regions={} psd_linked={} morph_targets={}",
        decl.regions.len(),
        linked,
        target_names.len()
    );
    if !rest_census {
        return ExitCode::SUCCESS;
    }
    // -- Rest census (F1 gate) --------------------------------
    // Rest world matrices, memoized over the parent chain (the
    // softbody_proof pattern; TRS nodes, unit scale assumed as
    // in that driver).
    let count = node_objs.len();
    let mut world: Vec<Option<Mat4>> = vec![None; count];
    fn compute(
        idx: usize,
        node_objs: &[serde_json::Value],
        parents: &[Option<usize>],
        world: &mut Vec<Option<Mat4>>,
    ) -> Mat4 {
        if let Some(m) = world[idx] {
            return m;
        }
        let node = &node_objs[idx];
        let local = Mat4::from_translation(vec3_of(node.get("translation")))
            .mul_mat(quat_of(node.get("rotation")).to_mat4());
        let m = match parents[idx] {
            Some(parent) => {
                let pw = compute(parent, node_objs, parents, world);
                pw.mul_mat(local)
            }
            None => local,
        };
        world[idx] = Some(m);
        m
    }
    let mut rest_world: Vec<Mat4> = Vec::with_capacity(count);
    for idx in 0..count {
        rest_world.push(compute(idx, &node_objs, &parents, &mut world));
    }
    let rests: Vec<JointRest> = (0..count)
        .map(|idx| JointRest {
            local_translation: nodes[idx].rest_translation,
            local_rotation: quat_of(node_objs[idx].get("rotation")),
            world_position: rest_world[idx].translation3(),
            world_rotation: Quat::from_mat4(rest_world[idx]),
        })
        .collect();
    let mut sim = SoftbodySim::new(decl.clone(), &nodes, &|node| rests[node]);
    // Settle at rest (240 ticks, the calibration convention),
    // then take settled-window maxima over the last 60 ticks.
    let n_regions = decl.regions.len();
    let mut max_contact = vec![0.0f32; n_regions];
    let mut max_press = vec![0.0f32; n_regions];
    let mut max_seat = vec![0.0f32; n_regions];
    let mut max_excess = vec![0.0f32; n_regions];
    for tick in 0..240 {
        sim.step(&rest_world);
        if tick >= 180 {
            for (r, slot) in max_contact.iter_mut().enumerate() {
                let st = sim.region_state(r);
                *slot = slot.max(st.contact_factor);
                max_press[r] = max_press[r].max(st.press_weight);
                max_seat[r] = max_seat[r].max(st.seat_weight);
                max_excess[r] = max_excess[r].max(st.envelope_excess_mm);
            }
        }
    }
    let mut offenders: Vec<String> = Vec::new();
    for (r, region) in decl.regions.iter().enumerate() {
        println!(
            "REST_CENSUS region={} contact={:.3} press={:.3} seat={:.3} excess_mm={:.2}",
            region.name, max_contact[r], max_press[r], max_seat[r], max_excess[r]
        );
        if max_excess[r] > 0.0 || max_press[r] > 0.0 || max_seat[r] > 0.0 {
            offenders.push(region.name.clone());
        }
    }
    if offenders.is_empty() {
        println!("REST_CENSUS_OK regions={n_regions}");
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "REST_CENSUS_FAIL regions resting in penetration: {}",
            offenders.join(", ")
        );
        ExitCode::from(3)
    }
}
