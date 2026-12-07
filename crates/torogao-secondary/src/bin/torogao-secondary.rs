//! CLI: census | author | probe | verify.
//! Exit codes: 0 ok, 2 refused (typed code on stderr), 1 usage/io.

use std::process::ExitCode;

use torogao_secondary::author::{self, select_chain_verts, sha256_hex};
use torogao_secondary::error::io_err;
use torogao_secondary::glb::GlbDocument;
use torogao_secondary::plan::parse_plan;
use torogao_secondary::probe::probe_candidate;
use torogao_secondary::verify::verify;

fn read(path: &str) -> Result<Vec<u8>, torogao_secondary::error::SecondaryError> {
    std::fs::read(path).map_err(io_err)
}

fn write(path: &str, bytes: &[u8]) -> Result<(), torogao_secondary::error::SecondaryError> {
    std::fs::write(path, bytes).map_err(io_err)
}

fn run() -> Result<(), torogao_secondary::error::SecondaryError> {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("");
    match cmd {
        "census" => {
            // census <source.glb> <plan.json>
            let source = read(&args[2])?;
            let plan = parse_plan(&read(&args[3])?)?;
            let doc = GlbDocument::parse(&source)?;
            let mut out = serde_json::json!({"source_sha256": sha256_hex(&source), "chains": []});
            for (ci, chain) in plan.chains.iter().enumerate() {
                let sels = select_chain_verts(&doc, &plan, ci)?;
                let mut per_segment = vec![0usize; chain.segments];
                for s in &sels {
                    per_segment[s.segment] += 1;
                }
                out["chains"]
                    .as_array_mut()
                    .unwrap()
                    .push(serde_json::json!({
                        "name": chain.name, "region": chain.region, "parent": chain.parent,
                        "vertices": sels.len(), "per_segment": per_segment,
                    }));
            }
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
        }
        "author" => {
            // author <source.glb> <plan.json> <candidate.glb> <sidecar.json> <record.json>
            let source = read(&args[2])?;
            let plan = parse_plan(&read(&args[3])?)?;
            let authored = author::author(&source, &plan)?;
            write(&args[4], &authored.candidate.to_bytes())?;
            write(&args[5], authored.sidecar_bytes.as_bytes())?;
            let mut record = authored.record.clone();
            record["candidate_sha256"] =
                serde_json::json!(sha256_hex(&authored.candidate.to_bytes()));
            record["sidecar_sha256"] =
                serde_json::json!(sha256_hex(authored.sidecar_bytes.as_bytes()));
            write(
                &args[6],
                serde_json::to_string_pretty(&record).unwrap().as_bytes(),
            )?;
            println!(
                "authored: {} chains, {} new joints, {} reweighted vertices",
                record["chains"].as_array().unwrap().len(),
                record["new_joint_count"],
                record["reweighted_vertices"]
            );
        }
        "probe" => {
            // probe <candidate.glb> <record.json>
            let cand = GlbDocument::parse(&read(&args[2])?)?;
            let record: serde_json::Value =
                serde_json::from_slice(&read(&args[3])?).map_err(|e| {
                    torogao_secondary::error::SecondaryError::Io {
                        detail: e.to_string(),
                    }
                })?;
            let out = probe_candidate(&cand, &record)?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
        }
        "verify" => {
            // verify <source.glb> <candidate.glb> <plan.json>
            let source = read(&args[2])?;
            let cand = read(&args[3])?;
            let plan = parse_plan(&read(&args[4])?)?;
            let report = verify(&source, &cand, &plan)?;
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        other => {
            eprintln!("usage: torogao-secondary census|author|probe|verify ... (got {other:?})");
            return Err(torogao_secondary::error::SecondaryError::Io {
                detail: "usage".to_string(),
            });
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::from(0),
        Err(e) => {
            eprintln!("REFUSED {e}");
            ExitCode::from(2)
        }
    }
}
