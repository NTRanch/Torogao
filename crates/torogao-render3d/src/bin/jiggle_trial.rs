//! Trial driver for the V3 soft-tissue jiggle stage
//! (lane V3): runs the stage over Prima's frozen arc clip
//! through the sanctioned motion-clip evaluator and reports
//! the mechanical evidence — per-frame displacement census,
//! clamp events, and the displaced-stream hash. No eye
//! verdict lives here; quality is the Owner's gate.
//!
//! Positions are linear-blend skinning over the GLB's rest
//! positions (no morph deltas): the jiggle displacement is
//! additive over any base, so the census is invariant to
//! that choice. Anchor trajectories are the anchor bones'
//! world translations, recovered from the evaluated joint
//! matrices (world = jointMatrix * inverseBind^-1).
//!
//! Usage:
//!   render3d-jiggle-trial --dir <arc inputs dir>
//!       --glb <prima.glb> --jiggle <jiggle-set.json>
//! The arc inputs dir holds `prima.clip.json`,
//! `prima-skeleton.json`, `prima-channels.json`.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_motion_clip::BoundClip;
use torogao_render3d::error::read_file;
use torogao_render3d::jiggle::{
    CLIP_FRAME_DT, JiggleSet, apply_offsets, displaced_hash, displacement_census, region_weights,
    simulate,
};
use torogao_render3d::math::{Mat4, V3};
use torogao_render3d::model::load_model;
use torogao_render3d::pose::{ArcPose, PrimaChannels, PrimaSkeleton, parse_clip};

fn arg_value(args: &[String], name: &str) -> Result<String, String> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].clone())
        .ok_or_else(|| format!("missing {name}"))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(arg_value(&args, "--dir")?);
    let glb_path = PathBuf::from(arg_value(&args, "--glb")?);
    let jiggle_path = PathBuf::from(arg_value(&args, "--jiggle")?);

    let model =
        load_model(&read_file(&glb_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let skeleton = PrimaSkeleton::from_bytes(
        read_file(&dir.join("prima-skeleton.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let channels = PrimaChannels::from_bytes(
        &read_file(&dir.join("prima-channels.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let clip = parse_clip(&read_file(&dir.join("prima.clip.json")).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let set = JiggleSet::parse_document(&read_file(&jiggle_path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    let bound = BoundClip::bind(&clip, &skeleton, &channels).map_err(|e| format!("bind: {e}"))?;
    let pose =
        ArcPose::prepare(&skeleton, &model, &clip, clip.frames).map_err(|e| e.to_string())?;

    // Def bone names in def order + the def->GLB name map,
    // read from the skeleton document directly (PrimaSkeleton
    // keeps its tables private; the document is the data).
    let skel_doc: serde_json::Value = serde_json::from_slice(
        &read_file(&dir.join("prima-skeleton.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("skeleton json: {e}"))?;
    let def_bones: Vec<String> = skel_doc["bones"]
        .as_array()
        .ok_or("skeleton: no bones array")?
        .iter()
        .map(|b| b.as_str().unwrap_or_default().to_string())
        .collect();
    let glb_of_def = |def: &str| -> String {
        skel_doc["glb_bone_names"][def]
            .as_str()
            .unwrap_or(def)
            .to_string()
    };
    // Skin-joint index per anchor bone name, and per-joint
    // def bone names for region weights.
    let joint_bone_names: Vec<String> = model
        .skin
        .joints
        .iter()
        .map(|&node| {
            let glb_name = &model.nodes[node].name;
            def_bones
                .iter()
                .find(|b| glb_of_def(b) == *glb_name)
                .cloned()
                .unwrap_or_else(|| glb_name.clone())
        })
        .collect();
    let anchor_joint: Vec<usize> = set
        .regions
        .iter()
        .map(|region| {
            let glb_name = glb_of_def(&region.anchor_bone);
            let node = model
                .node_named(&glb_name)
                .ok_or_else(|| format!("GLB has no node {glb_name}"))?;
            model
                .skin
                .joints
                .iter()
                .position(|&j| j == node)
                .ok_or_else(|| format!("node {glb_name} is not a skin joint"))
        })
        .collect::<Result<_, String>>()?;

    let frames = clip.frames as usize;
    let mut anchors: Vec<Vec<V3>> = vec![Vec::with_capacity(frames); set.regions.len()];
    // Skinned positions per frame, all meshes concatenated.
    let mut skinned_stream: Vec<Vec<V3>> = Vec::with_capacity(frames);
    // Region weights per mesh, computed once.
    let mesh_weights: Vec<Vec<Vec<f32>>> = model
        .meshes
        .iter()
        .map(|mesh| region_weights(&set, &joint_bone_names, &mesh.joints, &mesh.weights))
        .collect();

    for f in 0..frames {
        let frame = bound
            .evaluate_frame(f as u32)
            .map_err(|e| format!("evaluate {f}: {e:?}"))?;
        let jms = pose.joint_matrices(&model, &frame);
        for (r, &joint) in anchor_joint.iter().enumerate() {
            let world = jms[joint].multiply(model.skin.inverse_bind[joint].inverse());
            anchors[r].push(world.translation());
        }
        let mut skinned: Vec<V3> = Vec::new();
        for mesh in &model.meshes {
            for (v, pos) in mesh.positions.iter().enumerate() {
                let base = V3::from_f32(*pos);
                let mut out = V3::ZERO;
                let mut total = 0.0_f64;
                for slot in 0..4 {
                    let j = mesh.joints[v][slot] as usize;
                    let w = f64::from(mesh.weights[v][slot]);
                    if w != 0.0 {
                        out = out.plus(jms[j].transform_point(base).scale(w));
                        total += w;
                    }
                }
                if total == 0.0 {
                    out = base;
                }
                skinned.push(out);
            }
        }
        skinned_stream.push(skinned);
    }

    let run = simulate(&set, &anchors, CLIP_FRAME_DT).map_err(|e| e.to_string())?;

    // Apply per mesh (weights are per mesh), census over the
    // concatenated stream.
    let mut displaced_stream: Vec<Vec<V3>> = Vec::with_capacity(frames);
    let mut mesh_offsets: Vec<usize> = Vec::new();
    {
        let mut acc = 0_usize;
        for mesh in &model.meshes {
            mesh_offsets.push(acc);
            acc += mesh.positions.len();
        }
    }
    for f in 0..frames {
        let mut frame_out: Vec<V3> = Vec::with_capacity(skinned_stream[f].len());
        for (m, mesh) in model.meshes.iter().enumerate() {
            let start = mesh_offsets[m];
            let seg = &skinned_stream[f][start..start + mesh.positions.len()];
            let w64: Vec<Vec<f64>> = mesh_weights[m]
                .iter()
                .map(|ws| ws.iter().map(|w| f64::from(*w)).collect())
                .collect();
            let single = torogao_render3d::jiggle::JiggleRun {
                offsets: vec![run.offsets[f].clone()],
                clamp_events: 0,
                max_raw_offset_m: 0.0,
            };
            let displaced = apply_offsets(seg, &w64, &single);
            frame_out.extend(displaced.into_iter().next().expect("one frame"));
        }
        displaced_stream.push(frame_out);
    }

    let census = displacement_census(&skinned_stream[0], &displaced_stream);
    // Census displacement is per-frame against that frame's
    // own skinned positions; recompute properly:
    let mut global_max = 0.0_f64;
    let mut sum_max = 0.0_f64;
    for f in 0..frames {
        let c = displacement_census(&skinned_stream[f], &displaced_stream[f..f + 1]);
        global_max = global_max.max(c.global_max_m);
        sum_max += c.per_frame[0].0;
    }
    let _ = census;
    println!("frames: {frames}");
    println!("regions: {}", set.regions.len());
    println!("clamp_events: {}", run.clamp_events);
    println!("max_raw_offset_m: {:.6}", run.max_raw_offset_m);
    println!("displacement_global_max_m: {global_max:.6}");
    println!(
        "displacement_mean_of_frame_max_m: {:.6}",
        sum_max / frames as f64
    );
    println!("displaced_sha256: {}", displaced_hash(&displaced_stream));
    println!("skinned_sha256: {}", displaced_hash(&skinned_stream));
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("jiggle-trial: {e}");
            ExitCode::FAILURE
        }
    }
}

// Keep Mat4 referenced for the world-matrix composition
// signature used above.
#[allow(dead_code)]
fn _t(_: Mat4) {}
