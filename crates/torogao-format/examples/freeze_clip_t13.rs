//! T13 freeze/validate tool: validates motion-clip/2 source documents and
//! segment manifests against torogao-format on landed main, freezes clips
//! (canonical bytes + freeze hash) for the twin-freeze determinism gate.
//! Usage: freeze_clip_t13 <clip.json> <frozen_out.json>
//!        freeze_clip_t13 --manifest <manifest.json> <clip.json>
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 4 && args[1] == "--manifest" {
        let mdoc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&args[2]).unwrap()).unwrap();
        let cdoc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&args[3]).unwrap()).unwrap();
        match torogao_format::clip_companions::validate_segment_manifest_document(&mdoc) {
            Ok(rep) => println!(
                "MANIFEST-OK segments={:?} jumps={} state_carriers={}",
                rep.segments, rep.jumps, rep.state_carriers
            ),
            Err(e) => {
                println!("MANIFEST-REFUSED {:?}", e);
                return ExitCode::FAILURE;
            }
        }
        match torogao_format::clip_companions::check_manifest_against_clip(&mdoc, &cdoc) {
            Ok(_) => println!("MANIFEST-CLIP-CHECK-OK"),
            Err(e) => {
                println!("MANIFEST-CLIP-REFUSED {:?}", e);
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    if args.len() != 3 {
        eprintln!("usage: freeze_clip_t13 <clip.json> <frozen_out.json>");
        return ExitCode::FAILURE;
    }
    let doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&args[1]).unwrap()).unwrap();
    match torogao_format::motion_clip::validate_document(&doc) {
        Ok(rep) => println!(
            "VALIDATE-OK channels={} keys={} events={} loop={:?}",
            rep.channels, rep.keys, rep.events, rep.loop_range
        ),
        Err(e) => {
            println!("VALIDATE-REFUSED {:?}", e);
            return ExitCode::FAILURE;
        }
    }
    let frozen = match torogao_format::motion_clip::freeze_document(
        &doc,
        "t13-cliplib freeze (2026-12-07)",
        "tier2-1e-6",
    ) {
        Ok(f) => f,
        Err(e) => {
            println!("FREEZE-REFUSED {:?}", e);
            return ExitCode::FAILURE;
        }
    };
    let bytes = torogao_format::motion_clip::canonical_bytes(&frozen);
    std::fs::write(&args[2], bytes.as_bytes()).unwrap();
    println!(
        "FREEZE-OK hash={} bytes={}",
        torogao_format::motion_clip::freeze_hash(&frozen),
        bytes.len()
    );
    ExitCode::SUCCESS
}
