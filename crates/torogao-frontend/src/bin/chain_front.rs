//! chain-front: the headless front-end driver — the G-T11 /
//! G-T12 proof instrument. Loads a converted torogao project,
//! builds the reusable front-end over it, and applies a JSON
//! script of runtime commands (the runtime's own serde form),
//! printing the front-end view after every step plus the
//! session's tick and hash-chain tip. The final line carries
//! the whole hash chain for the proof record.
//!
//! Usage: chain-front <project-dir> <front-home> <script.json> [seed]

use std::process::ExitCode;

use torogao_frontend::FrontEnd;
use torogao_runtime::command::Command;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 || args.len() > 5 {
        eprintln!("usage: chain-front <project-dir> <front-home> <script.json> [seed]");
        return ExitCode::from(2);
    }
    let project_dir = std::path::Path::new(&args[1]);
    let home = std::path::Path::new(&args[2]);
    let seed: i64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(7);

    let script_text = match std::fs::read_to_string(&args[3]) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("chain-front: cannot read script: {e}");
            return ExitCode::FAILURE;
        }
    };
    let commands: Vec<Command> = match serde_json::from_str(&script_text) {
        Ok(commands) => commands,
        Err(e) => {
            eprintln!("chain-front: script does not parse: {e}");
            return ExitCode::FAILURE;
        }
    };
    let loaded = match torogao_author::store::load(project_dir) {
        Ok(Some(loaded)) => loaded,
        Ok(None) => {
            eprintln!("chain-front: no project in {}", project_dir.display());
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("chain-front: project does not load: {e:?}");
            return ExitCode::FAILURE;
        }
    };
    let mut front = match FrontEnd::new(loaded.project, loaded.sha256, home, seed) {
        Ok(front) => front,
        Err(e) => {
            eprintln!("chain-front: front-end refuses the project: {e}");
            return ExitCode::FAILURE;
        }
    };

    let report = |step: usize, front: &FrontEnd| {
        let (tick, chain_tip) = match front.session() {
            Some(session) => (
                serde_json::json!(session.tick()),
                serde_json::json!(
                    session
                        .chain()
                        .last()
                        .map(|h| h.to_string())
                        .unwrap_or_else(|| session.genesis_hash().to_string())
                ),
            ),
            None => (serde_json::Value::Null, serde_json::Value::Null),
        };
        println!(
            "{}",
            serde_json::json!({
                "step": step,
                "view": front.view(),
                "tick": tick,
                "chain_tip": chain_tip,
            })
        );
    };

    report(0, &front);
    for (i, command) in commands.iter().enumerate() {
        let _ = front.handle(command);
        report(i + 1, &front);
    }
    if let Some(session) = front.session() {
        println!(
            "{}",
            serde_json::json!({
                "final": {
                    "genesis": session.genesis_hash().to_string(),
                    "chain": session.chain().iter().map(|h| h.to_string()).collect::<Vec<_>>(),
                    "log_len": session.log().len(),
                }
            })
        );
    }
    ExitCode::SUCCESS
}
