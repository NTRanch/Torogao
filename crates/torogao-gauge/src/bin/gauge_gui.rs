//! gauge-gui: the expression gauge's Slint surface.
//!
//! Interactive: `gauge-gui --panel <panel.json> --glb
//! <character.glb> [--presets <dir>]`.
//!
//! Headless (the code surface at the binary face, the
//! toolbench precedent): `--script <ops.json>` runs an op
//! script against a host with no window and prints the
//! final facestate JSON; `--dump` prints the card table
//! as JSON. Both exit without opening a window.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

use slint::ComponentHandle;
use torogao_gauge::GaugeWindow;
use torogao_gauge::gui;
use torogao_gauge::host::{GaugeHost, load_panel_file};
use torogao_gauge::op::Op;

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn build_host(args: &[String]) -> Result<GaugeHost, String> {
    let panel_path = arg(args, "--panel").ok_or("missing --panel <panel.json>")?;
    let glb_path = arg(args, "--glb").ok_or("missing --glb <character.glb>")?;
    let preset_dir = arg(args, "--presets")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("presets"));
    let panel = load_panel_file(std::path::Path::new(&panel_path)).map_err(|e| e.to_string())?;
    let glb = std::fs::read(&glb_path).map_err(|e| format!("read {glb_path}: {e}"))?;
    GaugeHost::load(panel, &glb, preset_dir).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(script) = arg(&args, "--script") {
        let mut host = match build_host(&args) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("gauge-gui: {e}");
                return ExitCode::FAILURE;
            }
        };
        let bytes = match std::fs::read(&script) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("gauge-gui: read {script}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let ops = match Op::script_from_json(&bytes) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("gauge-gui: {e}");
                return ExitCode::FAILURE;
            }
        };
        if let Err(e) = host.run_script(&ops) {
            eprintln!("gauge-gui: script: {e}");
            return ExitCode::FAILURE;
        }
        if let Some(still) = arg(&args, "--still") {
            match host.render_still(std::path::Path::new(&still)) {
                Ok((sha, bytes)) => println!("still {still} ({bytes} bytes) sha256 {sha}"),
                Err(e) => {
                    eprintln!("gauge-gui: still: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        match host.session().facestate_bytes() {
            Ok(bytes) => {
                println!("{}", String::from_utf8_lossy(&bytes));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("gauge-gui: {e}");
                ExitCode::FAILURE
            }
        }
    } else if args.iter().any(|a| a == "--dump") {
        let host = match build_host(&args) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("gauge-gui: {e}");
                return ExitCode::FAILURE;
            }
        };
        let cards: Vec<serde_json::Value> = host
            .cards()
            .iter()
            .map(|c| {
                serde_json::json!({
                    "name": c.name, "min": c.min, "max": c.max,
                    "target": c.target, "current": c.current,
                    "smoothing": c.smoothing, "neutral": c.neutral,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({ "cards": cards }))
                .unwrap_or_default()
        );
        ExitCode::SUCCESS
    } else {
        let host = match build_host(&args) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("gauge-gui: {e}");
                return ExitCode::FAILURE;
            }
        };
        let host = Rc::new(RefCell::new(host));
        let window = match GaugeWindow::new() {
            Ok(w) => w,
            Err(e) => {
                eprintln!("gauge-gui: window: {e}");
                return ExitCode::FAILURE;
            }
        };
        gui::wire(&window, host.clone());
        {
            let mut host = host.borrow_mut();
            gui::refresh(&window, &mut host, true, "ready");
        }
        let _timer = gui::start_tick_timer(&window, host.clone());
        match window.run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("gauge-gui: run: {e}");
                ExitCode::FAILURE
            }
        }
    }
}
