//! G-DET-1R differential gate for the native GN evaluation programme
//! (stages S1 + S2b): for each gate example, build the programme on the word
//! layer, evaluate it natively, feed the pre-export mesh through the
//! landed export stage, and compare against the E-22 bank of record
//! (primo `~/.local/share/preservation/p-gn-eval-gt-20261228/`).
//!
//! Per example the gate reports:
//!   * topology: EXACT (vertex/poly/loop counts and the full loop
//!     index arrays must be identical to the banked dump);
//!   * positions: max |component| error vs the banked dump, against
//!     max(1e-6 abs, 1e-5 x bounding-box diagonal);
//!   * corner normals: max |component| error vs the banked dump,
//!     against 5e-4 — reported as PASS or DEFERRED-S4 (the staging
//!     note in §4.5 of the programme account: a NORMAL-leg-only miss
//!     is recorded, never widened, and does not stop the stage);
//!   * the full GLB byte comparison vs the banked ground truth.
//!
//! Exit status is non-zero iff any example fails topology or
//! positions (a structural divergence stops that example and is
//! reported with numbers). Usage:
//!   gn_eval_gate <bank-dir> [example ...]

use std::process::ExitCode;

use torogao_geofunc::export::{export_glb, ExportMesh};
use torogao_geofunc::{examples, gnir, normals};

fn f32s(v: &serde_json::Value) -> Vec<[f32; 3]> {
    v.as_array()
        .expect("array")
        .iter()
        .map(|p| {
            let p = p.as_array().expect("point");
            [
                p[0].as_f64().expect("x") as f32,
                p[1].as_f64().expect("y") as f32,
                p[2].as_f64().expect("z") as f32,
            ]
        })
        .collect()
}

fn run(bank: &str, name: &str) -> bool {
    let (graph, root) = examples::programme(name).expect("S1 programme");
    let mesh = gnir::evaluate(&graph, root);
    let cn = normals::corner_normals(&mesh);
    let export_mesh = ExportMesh {
        verts: mesh.verts.clone(),
        polys: mesh.polys.iter().map(|p| (p.loop_start, p.loop_total)).collect(),
        loops: mesh.loops.clone(),
        corner_normals: cn.clone(),
        uvs: None,
    };
    let glb = export_glb(&export_mesh, examples::OBJECT_NAME, &examples::mesh_name(name))
        .expect("export");
    if let Ok(path) = std::env::var("GN_DUMP") {
        let polys: Vec<serde_json::Value> = mesh
            .polys
            .iter()
            .enumerate()
            .map(|(i, p)| {
                serde_json::json!({"verts": mesh.ring(i), "smooth": p.smooth,
                    "loop_start": p.loop_start, "loop_total": p.loop_total})
            })
            .collect();
        let doc = serde_json::json!({"objects": [{"name": "mesh_single_vertex",
            "verts": mesh.verts, "polys": polys, "loops": mesh.loops,
            "corner_normals": cn}]});
        std::fs::write(format!("{path}/{name}.mesh.json"), doc.to_string()).expect("dump write");
    }

    let dump_text = std::fs::read_to_string(format!("{bank}/dumps/{name}.mesh.json"))
        .expect("banked dump");
    let dump: serde_json::Value = serde_json::from_str(&dump_text).expect("dump json");
    let obj = &dump["objects"][0];
    let gt_verts = f32s(&obj["verts"]);
    let gt_cn = f32s(&obj["corner_normals"]);
    let gt_loops: Vec<u32> = obj["loops"]
        .as_array()
        .expect("loops")
        .iter()
        .map(|v| v.as_u64().expect("loop") as u32)
        .collect();
    let gt_polys: Vec<(u32, u32, Vec<u32>)> = obj["polys"]
        .as_array()
        .expect("polys")
        .iter()
        .map(|p| {
            (
                p["loop_start"].as_u64().expect("ls") as u32,
                p["loop_total"].as_u64().expect("lt") as u32,
                p["verts"]
                    .as_array()
                    .expect("verts")
                    .iter()
                    .map(|v| v.as_u64().expect("v") as u32)
                    .collect(),
            )
        })
        .collect();

    // --- topology (EXACT) ---
    let mut topo_ok = mesh.verts.len() == gt_verts.len()
        && mesh.loops.len() == gt_loops.len()
        && mesh.polys.len() == gt_polys.len()
        && mesh.loops == gt_loops;
    if topo_ok {
        for (i, (p, (ls, lt, ring))) in mesh.polys.iter().zip(gt_polys.iter()).enumerate() {
            if p.loop_start != *ls || p.loop_total != *lt || mesh.ring(i) != ring.as_slice() {
                topo_ok = false;
                break;
            }
        }
    }

    // --- positions ---
    let (mut mn, mut mx) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &gt_verts {
        for a in 0..3 {
            mn[a] = mn[a].min(v[a]);
            mx[a] = mx[a].max(v[a]);
        }
    }
    let diag = ((mx[0] - mn[0]).powi(2) + (mx[1] - mn[1]).powi(2) + (mx[2] - mn[2]).powi(2)).sqrt();
    let pos_tol = (1e-5f32 * diag).max(1e-6);
    let mut pos_max = 0.0f32;
    if mesh.verts.len() == gt_verts.len() {
        for (a, b) in mesh.verts.iter().zip(gt_verts.iter()) {
            for k in 0..3 {
                pos_max = pos_max.max((a[k] - b[k]).abs());
            }
        }
    } else {
        pos_max = f32::INFINITY;
    }
    let pos_ok = topo_ok && pos_max <= pos_tol;

    // --- corner normals ---
    let mut nrm_max = 0.0f32;
    if cn.len() == gt_cn.len() {
        for (a, b) in cn.iter().zip(gt_cn.iter()) {
            for k in 0..3 {
                nrm_max = nrm_max.max((a[k] - b[k]).abs());
            }
        }
    } else {
        nrm_max = f32::INFINITY;
    }
    let nrm_ok = nrm_max <= 5e-4;

    // --- GLB bytes ---
    let gt_glb = std::fs::read(format!("{bank}/gate-expected/{name}.glb")).expect("banked glb");
    let glb_ok = glb == gt_glb;
    let glb_first_diff = if glb_ok {
        String::new()
    } else if glb.len() != gt_glb.len() {
        format!(" (len {} vs {})", glb.len(), gt_glb.len())
    } else {
        let i = glb.iter().zip(gt_glb.iter()).position(|(a, b)| a != b).unwrap_or(0);
        format!(" (first diff at byte {i})")
    };

    println!(
        "{name}: topology={} verts={} polys={} loops={} | pos max={pos_max:.3e} tol={pos_tol:.3e} {} | normals max={nrm_max:.3e} {} | GLB {} {}",
        if topo_ok { "EXACT" } else { "DIVERGED" },
        mesh.verts.len(),
        mesh.polys.len(),
        mesh.loops.len(),
        if pos_ok { "PASS" } else { "STOP" },
        if nrm_ok { "PASS" } else { "DEFERRED-S4" },
        if glb_ok { "BYTE-EXACT" } else { "differs" },
        glb_first_diff,
    );
    topo_ok && pos_ok
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let bank = args.get(1).expect("usage: gn_eval_gate <bank-dir> [example ...]");
    let names: Vec<String> = if args.len() > 2 {
        args[2..].to_vec()
    } else {
        ["beehive", "bookcase", "truss-bridge", "drone", "candlestick"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    };
    let mut ok = true;
    for name in &names {
        ok &= run(bank, name);
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
