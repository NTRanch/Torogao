//! torogao-vn-play: the headless player / proof harness.
//!
//! Drives a `torogao-vn/1` script through a
//! `torogao_runtime::Session` with a fixed scripted policy
//! (first available choice; inputs take their script
//! defaults) and verifies the G-T3 proof gates in one pass:
//!
//! - a full playthrough reaches the ending;
//! - a twin run reproduces the hash chain and transcript
//!   bit-for-bit, and `Session::replay` of the op log matches;
//! - with `--save-at <label>`: an envelope save at that
//!   checkpoint, restored into a fresh session, continues to
//!   the ending with a hash chain equal to the uninterrupted
//!   run's suffix;
//! - with `--rollback-at <label>`: advancing k interaction
//!   points and rolling back k restores the checkpoint's
//!   state hash exactly;
//! - with `--render-at <label>` (repeatable): the stage at
//!   that checkpoint renders non-blank and twin-identical.
//!
//! Writes `report.json` and `transcript.txt` into `--out`.

use std::collections::BTreeSet;
use std::process::ExitCode;
use torogao_runtime::{Command, GameCore, Hash, Session};
use torogao_vn::core::{Pending, VnCore};
use torogao_vn::format::Script;
use torogao_vn::render::render_frame;

struct Config {
    script: String,
    assets: String,
    out: String,
    save_at: Option<String>,
    rollback_at: Option<String>,
    rollback_k: i64,
    render_at: Vec<String>,
    max_steps: u64,
}

fn parse_args() -> Result<Config, String> {
    let args: Vec<String> = std::env::args().collect();
    let mut cfg = Config {
        script: String::new(),
        assets: String::new(),
        out: String::new(),
        save_at: None,
        rollback_at: None,
        rollback_k: 5,
        render_at: Vec::new(),
        max_steps: 5_000_000,
    };
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        let value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag {
            "--script" => cfg.script = value(&mut i)?,
            "--assets" => cfg.assets = value(&mut i)?,
            "--out" => cfg.out = value(&mut i)?,
            "--save-at" => cfg.save_at = Some(value(&mut i)?),
            "--rollback-at" => cfg.rollback_at = Some(value(&mut i)?),
            "--rollback-k" => {
                cfg.rollback_k = value(&mut i)?
                    .parse()
                    .map_err(|_| "--rollback-k must be an integer".to_string())?;
            }
            "--render-at" => cfg.render_at.push(value(&mut i)?),
            "--max-steps" => {
                cfg.max_steps = value(&mut i)?
                    .parse()
                    .map_err(|_| "--max-steps must be an integer".to_string())?;
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
        i += 1;
    }
    if cfg.script.is_empty() || cfg.assets.is_empty() || cfg.out.is_empty() {
        return Err(
            "usage: torogao-vn-play --script S --assets DIR --out DIR [--save-at L] [--rollback-at L] [--render-at L]…"
                .to_string(),
        );
    }
    Ok(cfg)
}

/// Consumes one pending interaction point under the fixed
/// policy. Returns false when nothing is pending.
fn consume(session: &mut Session<VnCore>) -> bool {
    match session.core().pending() {
        Pending::Say | Pending::Pause => {
            session.step(&[Command::Advance]);
            true
        }
        Pending::Menu { .. } => false, // drive() answers these via the policy
        Pending::Input { id, default, .. } => {
            session.step(&[Command::Choice {
                id,
                option: Some(default.display()),
            }]);
            true
        }
        Pending::Screen { .. } => false, // drive() answers these round-robin
        Pending::Ended | Pending::Fault(_) => false,
    }
}

/// The scripted player policy state: per choice point,
/// keyed by (label, statement index) — a label can hold
/// several distinct menus, and they must not share a
/// counter — how many times it has been answered. The n-th
/// answer to a point takes the n-th available choice (mod
/// the count): a first visit is the first choice, exactly
/// the linear-story policy, while a re-visited point (a
/// location picker, a hub) explores. Pure function of the
/// run, so twin runs reproduce it and the save/load run can
/// carry it across the restore.
#[derive(Clone, Default)]
struct Policy {
    visits: std::collections::HashMap<(String, usize), usize>,
}

impl Policy {
    fn pick(&mut self, id: &str, stmt: usize, count: usize) -> usize {
        let seen = self.visits.entry((id.to_string(), stmt)).or_insert(0);
        let ordinal = *seen % count;
        *seen += 1;
        ordinal
    }
}

struct Drive {
    policy_at_save: Option<Policy>,
    steps: u64,
    interactions: u64,
    ended: bool,
    fault: Option<String>,
    save_envelope: Option<String>,
    save_chain_len: usize,
    renders: Vec<serde_json::Value>,
    rollback: Option<serde_json::Value>,
}

fn drive(
    session: &mut Session<VnCore>,
    cfg: &Config,
    with_checkpoints: bool,
    probe_rollback: bool,
    policy: &mut Policy,
) -> Drive {
    let drive_start = std::time::Instant::now();
    let mut out = Drive {
        policy_at_save: None,
        steps: 0,
        interactions: 0,
        ended: false,
        fault: None,
        save_envelope: None,
        save_chain_len: 0,
        renders: Vec::new(),
        rollback: None,
    };
    let mut rendered: BTreeSet<String> = BTreeSet::new();
    loop {
        match session.core().pending() {
            Pending::Ended => {
                out.ended = true;
                return out;
            }
            Pending::Fault(msg) => {
                out.fault = Some(msg);
                return out;
            }
            _ => {}
        }
        if out.steps > cfg.max_steps {
            out.fault = Some(format!("step budget {} exceeded", cfg.max_steps));
            return out;
        }
        let label = session.core().current_label().to_string();
        if with_checkpoints {
            if cfg.save_at.as_deref() == Some(label.as_str()) && out.save_envelope.is_none() {
                match session.save() {
                    Ok(text) => {
                        out.save_envelope = Some(text);
                        out.save_chain_len = session.chain().len();
                        out.policy_at_save = Some(policy.clone());
                    }
                    Err(e) => {
                        out.fault = Some(format!("save refused: {e}"));
                        return out;
                    }
                }
            }
            if probe_rollback
                && cfg.rollback_at.as_deref() == Some(label.as_str())
                && out.rollback.is_none()
            {
                let before = session.core().state_hash();
                let mut advanced = 0i64;
                while advanced < cfg.rollback_k && consume(session) {
                    advanced += 1;
                    out.steps += 1;
                    out.interactions += 1;
                }
                session.step(&[Command::Invoke {
                    verb: "rollback".to_string(),
                    args: vec![advanced],
                }]);
                out.steps += 1;
                let after = session.core().state_hash();
                out.rollback = Some(serde_json::json!({
                    "label": label,
                    "advanced": advanced,
                    "hash_before": before.to_string(),
                    "hash_after": after.to_string(),
                    "match": before == after,
                }));
                // The probe lives on its own session: its
                // advance + rollback steps must not enter the
                // proof playthrough's hash chain.
                return out;
            }
            if cfg.render_at.contains(&label) && !rendered.contains(&label) {
                // Render at the first stop inside the label whose
                // frame actually draws something; a label entered
                // mid-scene-change may still show the previous
                // scene's (possibly absent) art, so a blank attempt
                // defers to the next stop in the same label.
                let stage = session.core().stage();
                let assets = std::path::Path::new(&cfg.assets);
                let (frame_a, report) = render_frame(session.core().script(), &stage, assets);
                let (frame_b, report_b) = render_frame(session.core().script(), &stage, assets);
                let entry = serde_json::json!({
                    "label": label,
                    "lit_pixels": report.lit_pixels,
                    "hash": report.hash,
                    "twin_match": frame_a == frame_b && report.hash == report_b.hash,
                    "layers": serde_json::to_value(&report.layers).unwrap_or(serde_json::Value::Null),
                });
                if report.lit_pixels > 0 {
                    rendered.insert(label.clone());
                }
                match out.renders.iter_mut().find(|r| r["label"] == label) {
                    Some(slot) => *slot = entry,
                    None => out.renders.push(entry),
                }
            }
        }
        let stepped = match session.core().pending() {
            Pending::Screen { id, stmt, options } => {
                let ordinal = policy.pick(&id, stmt, options.len());
                session.step(&[Command::Choice {
                    id,
                    option: Some(ordinal.to_string()),
                }]);
                true
            }
            Pending::Menu { id, stmt, captions } => {
                let ordinal = policy.pick(&id, stmt, captions.len());
                session.step(&[Command::Choice {
                    id,
                    option: Some(ordinal.to_string()),
                }]);
                true
            }
            _ => consume(session),
        };
        if stepped {
            out.steps += 1;
            out.interactions += 1;
            if out.steps % 5000 == 0 {
                eprintln!(
                    "[drive] steps={} label={} executed={} backlog={} elapsed={:.1}s",
                    out.steps,
                    session.core().current_label(),
                    session.core().executed(),
                    session.core().backlog().len(),
                    drive_start.elapsed().as_secs_f64(),
                );
            }
        } else {
            out.fault = Some("core stopped without ending or faulting".to_string());
            return out;
        }
    }
}

fn transcript(core: &VnCore) -> String {
    core.backlog()
        .iter()
        .map(|line| match &line.speaker {
            Some(s) => format!("{s}: {}", line.text),
            None => line.text.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn run() -> Result<i32, String> {
    let cfg = parse_args()?;
    let text = std::fs::read_to_string(&cfg.script)
        .map_err(|e| format!("cannot read {}: {e}", cfg.script))?;
    let script = Script::from_text(&text)?;
    let fresh = |script: &Script| -> Result<Session<VnCore>, String> {
        let core = VnCore::new(script.clone()).map_err(|f| f.0)?;
        Ok(Session::new(core))
    };

    // Run A1: the proof playthrough, with render checkpoints.
    eprintln!("[phase] A1");
    let mut a1 = fresh(&script)?;
    let d1 = drive(&mut a1, &cfg, true, false, &mut Policy::default());
    let chain_a1: Vec<String> = a1.chain().iter().map(|h| h.to_string()).collect();
    let transcript_a1 = transcript(a1.core());
    let final_hash_a1 = a1.core().state_hash();
    let ending_label = a1.core().current_label().to_string();

    // Run A2: the twin.
    eprintln!("[phase] A2");
    let mut a2 = fresh(&script)?;
    let d2 = drive(&mut a2, &cfg, false, false, &mut Policy::default());
    let chain_a2: Vec<String> = a2.chain().iter().map(|h| h.to_string()).collect();
    let twin_match = chain_a1 == chain_a2 && transcript_a1 == transcript(a2.core());
    let first_divergence = |a: &[String], b: &[String]| -> serde_json::Value {
        match a.iter().zip(b.iter()).position(|(x, y)| x != y) {
            Some(i) => serde_json::json!({"index": i, "a": a[i], "b": b[i]}),
            None if a.len() != b.len() => {
                serde_json::json!({"index": a.len().min(b.len()), "a_len": a.len(), "b_len": b.len()})
            }
            None => serde_json::Value::Null,
        }
    };
    let twin_divergence = first_divergence(&chain_a1, &chain_a2);

    // Rollback probe on its own session (phase C): drive to the
    // checkpoint, advance k interaction points, roll back k, and
    // compare state hashes — kept off A1 so the probe's steps
    // never enter the proof hash chain.
    let mut rollback_probe = serde_json::Value::Null;
    if cfg.rollback_at.is_some() {
        eprintln!("[phase] C rollback probe");
        let mut c = fresh(&script)?;
        let dc = drive(&mut c, &cfg, true, true, &mut Policy::default());
        rollback_probe = dc.rollback.unwrap_or(serde_json::Value::Null);
    }

    // Replay of A1's op log against a fresh core.
    eprintln!("[phase] replay");
    let replay_core = VnCore::new(script.clone()).map_err(|f| f.0)?;
    let replay = Session::replay(replay_core, a1.log());
    let replay_match = replay.matches;

    // Save/load: run B saves at the checkpoint; a fresh
    // session restores and continues; its chain must equal
    // A1's suffix from the checkpoint tip.
    let mut save_load = serde_json::json!({"requested": cfg.save_at.is_some(), "pass": null});
    if cfg.save_at.is_some() {
        eprintln!("[phase] B");
        let mut b = fresh(&script)?;
        let db = drive(&mut b, &cfg, true, false, &mut Policy::default());
        if let Some(envelope) = db.save_envelope {
            eprintln!("[phase] B2");
            let mut b2 = fresh(&script)?;
            b2.load(&envelope)
                .map_err(|e| format!("load refused: {e}"))?;
            // The restored run continues with the policy
            // state the saving run had at the checkpoint —
            // the same state A1 had there, since B reproduces
            // A1 up to the checkpoint.
            let mut policy_b2 = db.policy_at_save.clone().unwrap_or_default();
            let d_b2 = drive(&mut b2, &cfg, false, false, &mut policy_b2);
            let suffix: Vec<String> = chain_a1[db.save_chain_len - 1..].to_vec();
            let restored: Vec<String> = b2.chain().iter().map(|h| h.to_string()).collect();
            let suffix_divergence = first_divergence(&suffix, &restored);
            save_load = serde_json::json!({
                "requested": true,
                "checkpoint_label": cfg.save_at,
                "save_chain_len": db.save_chain_len,
                "b_ended": d_b2.ended,
                "b_fault": d_b2.fault,
                "suffix_match": restored == suffix,
                "suffix_first_divergence": suffix_divergence,
                "pass": d_b2.ended && d_b2.fault.is_none() && restored == suffix,
            });
        } else {
            save_load = serde_json::json!({
                "requested": true,
                "pass": false,
                "reason": format!("checkpoint label never reached (b ended={}, fault={:?})", db.ended, db.fault),
            });
        }
    }

    let renders_pass = d1.renders.iter().all(|r| {
        r["twin_match"].as_bool() == Some(true) && r["lit_pixels"].as_u64().unwrap_or(0) > 0
    });
    let rollback_pass = if cfg.rollback_at.is_some() {
        Some(rollback_probe["match"].as_bool() == Some(true))
    } else {
        None
    };
    let playthrough_pass = d1.ended && d1.fault.is_none() && d2.ended && d2.fault.is_none();
    let save_load_pass = save_load["pass"].as_bool().unwrap_or(cfg.save_at.is_none());
    let all_pass = playthrough_pass
        && twin_match
        && replay_match
        && save_load_pass
        && renders_pass
        && rollback_pass.unwrap_or(cfg.rollback_at.is_none());

    let report = serde_json::json!({
        "script": cfg.script,
        "script_hash": script.content_hash,
        "ending_label": ending_label,
        "ended": d1.ended,
        "fault": d1.fault,
        "interactions": d1.interactions,
        "steps": d1.steps,
        "say_lines": a1.core().backlog().len(),
        "executed": a1.core().executed(),
        "genesis_skips": a1.core().genesis_skips,
        "final_state_hash": final_hash_a1.to_string(),
        "chain_tip": chain_a1.last(),
        "chain_len": chain_a1.len(),
        "transcript_hash": Hash::sha256(transcript_a1.as_bytes()).to_string(),
        "twin_match": twin_match,
        "twin_first_divergence": twin_divergence,
        "replay_match": replay_match,
        "save_load": save_load,
        "rollback": rollback_probe,
        "renders": d1.renders,
        "pass": all_pass,
    });

    std::fs::create_dir_all(&cfg.out).map_err(|e| format!("cannot create {}: {e}", cfg.out))?;
    std::fs::write(
        format!("{}/report.json", cfg.out),
        serde_json::to_string_pretty(&report).unwrap_or_default(),
    )
    .map_err(|e| format!("cannot write report: {e}"))?;
    std::fs::write(format!("{}/transcript.txt", cfg.out), &transcript_a1)
        .map_err(|e| format!("cannot write transcript: {e}"))?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    Ok(if all_pass { 0 } else { 1 })
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code as u8),
        Err(msg) => {
            eprintln!("torogao-vn-play: {msg}");
            ExitCode::FAILURE
        }
    }
}
