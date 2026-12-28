//! mm_cli.py — build/drive/census driver.
//! Usage: mm-cli [--root DIR] fkcheck | drive [shuffle] [query] |
//! census CLIP.json
use torogao_motion_matching::drive::{self, Lane};
use torogao_motion_matching::mm::{Clip, kinematic_census, sha256_file};
use torogao_motion_matching::pyjson::{JVal, dump_compact, dump_indent1};
use torogao_motion_matching::{MmError, Result, lane_root};

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, rest) = lane_root(&args);
    let lane = Lane { root };
    let cmd = rest.first().map(|s| s.as_str()).unwrap_or("");
    match cmd {
        "fkcheck" => {
            let rig = lane.load_rig()?;
            let clips = lane.load_clips(&lane.default_corpus())?;
            println!("{}", dump_indent1(&drive::fkcheck(&rig, &clips)));
        }
        "drive" => {
            let control = if rest.get(1).map(|s| s.as_str()) == Some("shuffle") {
                Some("shuffle")
            } else {
                None
            };
            let qname = rest.get(2).map(|s| s.as_str()).unwrap_or("ayaka3s");
            let rig = lane.load_rig()?;
            let clips = lane.load_clips(&lane.default_corpus())?;
            let out = drive::drive(&rig, &clips, qname, None, control)?;
            let tag = format!(
                "{}{}",
                control.map(|c| format!("-{c}")).unwrap_or_default(),
                if qname == "ayaka3s" {
                    String::new()
                } else {
                    format!("-q-{qname}")
                }
            );
            let eval_dir = lane.root.join("eval");
            std::fs::create_dir_all(&eval_dir).map_err(|e| MmError::Io {
                path: eval_dir.display().to_string(),
                message: e.to_string(),
            })?;
            let cp = eval_dir.join(format!("wrenna-mm-drive-001{tag}.clip.json"));
            drive::write_doc(&out.doc, &cp)?;
            let oc = out.doc_clip();
            let census = kinematic_census(&oc, &rig, drive::FK_MODE);
            let sha = sha256_file(&cp)?;
            let mut rep = out.report;
            if let JVal::Obj(entries) = &mut rep {
                entries.push(("output_census".to_string(), census));
                entries.push(("output_sha256".to_string(), JVal::Str(sha)));
            }
            let rp = eval_dir.join(format!("drive-report{tag}.json"));
            std::fs::write(&rp, dump_indent1(&rep)).map_err(|e| MmError::Io {
                path: rp.display().to_string(),
                message: e.to_string(),
            })?;
            println!("{}", dump_indent1(&rep));
        }
        "census" => {
            let rig = lane.load_rig()?;
            let clips = lane.load_clips(&lane.default_corpus())?;
            for c in &clips {
                println!(
                    "{} {}",
                    c.name,
                    dump_compact(&kinematic_census(c, &rig, drive::FK_MODE), false)
                );
            }
            let extra_path = rest.get(1).cloned().unwrap_or_default();
            let extra = Clip::from_path(std::path::Path::new(&extra_path))?;
            println!(
                "{} {}",
                extra.name,
                dump_compact(&kinematic_census(&extra, &rig, drive::FK_MODE), false)
            );
        }
        _ => {
            eprintln!("usage: mm-cli [--root DIR] fkcheck|drive [shuffle] [query]|census CLIP");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
