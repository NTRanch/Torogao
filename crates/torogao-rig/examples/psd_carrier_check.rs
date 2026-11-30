//! T2-A carrier check: the GLB carrier path for PSD links.
//!
//! Loads a GLB, extracts the `ai.qompass.torogao.softbody`
//! declaration from `extensions`, parses it, resolves it
//! against the GLB skeleton, and validates every PSD morph
//! name against the body mesh's morph target names
//! (TRG-EXT-002 on an unresolvable name).
//!
//! Usage: psd_carrier_check --glb FILE [--bogus]
//! `--bogus` renames the first declared press morph to a
//! nonexistent one before validation: the planted positive
//! control. It must refuse with TRG-EXT-002 (exit 2), proving
//! the carrier path can catch an unresolvable morph name.

use std::process::ExitCode;

use torogao_rig::math::Vec3;
use torogao_rig::softbody::{
    NodeInfo, parse_softbody_payload, resolve_softbody, validate_psd_morphs,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let bogus = args.iter().any(|a| a == "--bogus");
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
    match resolve_softbody(names, &nodes, &[]) {
        Ok(decl) => {
            let linked = decl.regions.iter().filter(|r| r.psd.is_some()).count();
            println!(
                "PSD_CARRIER_OK regions={} psd_linked={} morph_targets={}",
                decl.regions.len(),
                linked,
                target_names.len()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("resolve: {e}");
            ExitCode::FAILURE
        }
    }
}
