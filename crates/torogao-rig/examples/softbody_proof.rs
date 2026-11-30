//! Softbody proof driver: run the tranche-1 substrate against
//! a GLB carrier whose top-level `extensions` carry the
//! `ai.qompass.torogao.softbody` declaration (the GLB carrier
//! route of PLAN §3).
//!
//! Usage: softbody_proof --glb FILE
//!
//! Scenarios (all deterministic, fixed-step):
//! - A: a 20 mm root step along +X, held 6 s — per-region
//!   overshoot/settle measured with the crate's own step
//!   response instrument.
//! - B: the canonical spank impulse (2.5 m/s) on the buttock
//!   regions under each declared garment — peak tip
//!   displacement, settle tick, and dent weights.
//! - C: scenario B (default garment) run twice; the FNV-1a
//!   hash over every joint output must be identical.
//!
//! Prints one JSON object with all measurements.

use std::process::ExitCode;

use torogao_rig::math::{Mat4, Quat, Vec3};
use torogao_rig::softbody::{
    JointRest, NodeInfo, SoftbodySim, measure_step_response, parse_softbody_payload,
    resolve_softbody,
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut glb_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--glb" {
            i += 1;
            glb_path = args.get(i).cloned();
        }
        i += 1;
    }
    let Some(glb_path) = glb_path else {
        eprintln!("usage: softbody_proof --glb FILE");
        return ExitCode::FAILURE;
    };
    let bytes = match std::fs::read(&glb_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {glb_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        eprintln!("not a GLB file");
        return ExitCode::FAILURE;
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc: serde_json::Value = match serde_json::from_slice(&bytes[20..20 + json_len]) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("GLB JSON: {e}");
            return ExitCode::FAILURE;
        }
    };
    let nodes_json = doc["nodes"].as_array().expect("nodes array");
    let count = nodes_json.len();
    let mut parents: Vec<Option<usize>> = vec![None; count];
    for (idx, node) in nodes_json.iter().enumerate() {
        if let Some(children) = node.get("children").and_then(|c| c.as_array()) {
            for child in children {
                parents[child.as_u64().expect("child index") as usize] = Some(idx);
            }
        }
        if node.get("matrix").is_some() {
            eprintln!("node {idx} carries a matrix; the proof driver takes TRS nodes only");
            return ExitCode::FAILURE;
        }
        // Node scales in this rig family are float32 export
        // noise around 1.0 (max deviation ~3e-7); the driver
        // treats scale as unit within 1e-5 and refuses beyond.
        if let Some(scale) = node.get("scale").and_then(|s| s.as_array()) {
            let unit = scale
                .iter()
                .all(|v| (v.as_f64().unwrap_or(1.0) - 1.0).abs() < 1e-5);
            if !unit {
                eprintln!("node {idx} carries a non-unit scale; not supported by the proof driver");
                return ExitCode::FAILURE;
            }
        }
    }
    let infos: Vec<NodeInfo> = nodes_json
        .iter()
        .enumerate()
        .map(|(idx, node)| NodeInfo {
            name: node
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_owned(),
            parent: parents[idx],
            rest_translation: vec3_of(node.get("translation")),
        })
        .collect();
    // Rest world matrices, memoized over the parent chain.
    let mut world: Vec<Option<Mat4>> = vec![None; count];
    fn compute(
        idx: usize,
        nodes_json: &[serde_json::Value],
        parents: &[Option<usize>],
        world: &mut Vec<Option<Mat4>>,
    ) -> Mat4 {
        if let Some(m) = world[idx] {
            return m;
        }
        let node = &nodes_json[idx];
        let local = Mat4::from_translation(vec3_of(node.get("translation")))
            .mul_mat(quat_of(node.get("rotation")).to_mat4());
        let m = match parents[idx] {
            Some(parent) => {
                let pw = compute(parent, nodes_json, parents, world);
                pw.mul_mat(local)
            }
            None => local,
        };
        world[idx] = Some(m);
        m
    }
    let mut rest_world: Vec<Mat4> = Vec::with_capacity(count);
    for idx in 0..count {
        rest_world.push(compute(idx, nodes_json, &parents, &mut world));
    }
    let rests: Vec<JointRest> = (0..count)
        .map(|idx| JointRest {
            local_translation: infos[idx].rest_translation,
            local_rotation: quat_of(nodes_json[idx].get("rotation")),
            world_position: rest_world[idx].translation3(),
            world_rotation: Quat::from_mat4(rest_world[idx]),
        })
        .collect();

    let payload = &doc["extensions"]["ai.qompass.torogao.softbody"];
    if payload.is_null() {
        eprintln!("GLB carries no ai.qompass.torogao.softbody extension");
        return ExitCode::FAILURE;
    }
    let payload_bytes = serde_json::to_vec(payload).expect("re-serialize payload");
    let names = match parse_softbody_payload(&payload_bytes) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("parse: {e}");
            return ExitCode::FAILURE;
        }
    };
    let decl = match resolve_softbody(names, &infos, &[]) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("resolve: {e}");
            return ExitCode::FAILURE;
        }
    };
    let make_sim = |decl: &torogao_rig::model::SoftbodyDecl| {
        SoftbodySim::new(decl.clone(), &infos, &|node| rests[node])
    };

    // -- Scenario A: root step, per-region response -----------
    let step = 0.02f32;
    let shifted: Vec<Mat4> = rest_world
        .iter()
        .map(|m| Mat4::from_translation(Vec3::new(step, 0.0, 0.0)).mul_mat(*m))
        .collect();
    let mut region_reports = Vec::new();
    {
        let mut sim = make_sim(&decl);
        let mut traces: Vec<Vec<Vec3>> = vec![Vec::new(); decl.regions.len()];
        for _ in 0..360 {
            sim.step(&shifted);
            for (r, trace) in traces.iter_mut().enumerate() {
                trace.push(sim.region_tips(r)[0]);
            }
        }
        for (r, region) in decl.regions.iter().enumerate() {
            // A freshly built sim's outputs are the rest pose.
            // F3 instrument (2026-11-30): equilibrium-referenced;
            // no authored rest position is consulted.
            let resp = measure_step_response(&traces[r], Vec3::new(1.0, 0.0, 0.0), step);
            region_reports.push(serde_json::json!({
                "region": region.name,
                "kind": format!("{:?}", region.kind),
                "overshoot_pct": resp.overshoot_pct,
                "settle_steps": resp.settle_steps,
                "equilibrium": [resp.equilibrium.x, resp.equilibrium.y, resp.equilibrium.z],
                "tail_std_mm": resp.tail_std_mm,
                "equilibrium_stable": resp.equilibrium_stable,
            }));
        }
    }

    // -- Scenario B: spank under each garment ------------------
    let spank = decl.profile_index("spank").expect("spank profile declared");
    let run_spank = |garment: Option<usize>| -> (Vec<f32>, f32, f32, u64) {
        let mut sim = make_sim(&decl);
        if garment.is_some() {
            sim.set_garment(garment);
        }
        sim.queue_impulse(spank, Vec3::new(0.0, 0.35, 0.94), 2.5);
        let buttock_regions: Vec<usize> = decl
            .regions
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == torogao_rig::model::RegionKind::Buttock)
            .map(|(i, _)| i)
            .collect();
        let rest_tips: Vec<Vec3> = buttock_regions
            .iter()
            .map(|&r| sim.region_tips(r)[0])
            .collect();
        let mut peaks = vec![0.0f32; buttock_regions.len()];
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut dent_first = 0.0f32;
        for tick in 0..360 {
            sim.step(&rest_world);
            for (k, &r) in buttock_regions.iter().enumerate() {
                let tip = sim.region_tips(r)[0];
                peaks[k] = peaks[k].max((tip - rest_tips[k]).length());
            }
            if tick == 0 {
                dent_first = sim.region_state(buttock_regions[0]).dent_weight;
            }
            for out in sim.joint_outputs() {
                for v in [
                    out.tail_position.x,
                    out.tail_position.y,
                    out.tail_position.z,
                    out.world_rotation.x,
                    out.world_rotation.y,
                    out.world_rotation.z,
                    out.world_rotation.w,
                ] {
                    for byte in v.to_bits().to_le_bytes() {
                        hash ^= u64::from(byte);
                        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                    }
                }
            }
        }
        let dent_last = sim.region_state(buttock_regions[0]).dent_weight;
        (peaks, dent_first, dent_last, hash)
    };
    let mut garment_reports = Vec::new();
    let mut hashes = Vec::new();
    for (index, garment) in decl.garments.iter().enumerate() {
        let (peaks, dent_first, dent_last, hash) = run_spank(Some(index));
        hashes.push(hash);
        garment_reports.push(serde_json::json!({
            "garment": garment.name,
            "buttock_peak_tip_displacement_m": peaks,
            "dent_weight_first_step": dent_first,
            "dent_weight_after_6s": dent_last,
            "output_hash": format!("{hash:016x}"),
        }));
    }
    // Scenario C: twin-run of the default garment scenario.
    let default = decl.default_garment();
    let (_, _, _, hash_a) = run_spank(default);
    let (_, _, _, hash_b) = run_spank(default);
    let twin_identical = hash_a == hash_b;

    let report = serde_json::json!({
        "carrier": glb_path,
        "regions": region_reports,
        "garments": garment_reports,
        "twin_run_identical": twin_identical,
        "twin_run_hash": format!("{hash_a:016x}"),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("report json")
    );
    if twin_identical {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
