//! gauge-tui: the expression gauge's ratatui surface.
//!
//! Interactive: `gauge-tui --panel <panel.json> --glb
//! <character.glb> [--presets <dir>] [--still <path>]`.
//!
//! Scripted: `--script <ops.json>` translates every op
//! into this surface's own key grammar (the translation
//! of record, `TuiApp::keys_for_op`) and feeds the keys
//! through the same `on_key` path a human's keystrokes
//! take, then prints the final facestate JSON. If the TUI
//! cannot express an op, the translation refuses by name
//! — the parity gate runs on exactly this path.

#![forbid(unsafe_code)]

use std::io::Stdout;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use crossterm::event::{self, Event};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use torogao_gauge::host::{GaugeHost, load_panel_file};
use torogao_gauge::op::Op;
use torogao_gauge::tui::TuiApp;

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

fn still_path(args: &[String]) -> PathBuf {
    arg(args, "--still")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("torogao-gauge-still.png"))
}

fn run_interactive(mut app: TuiApp) -> Result<(), String> {
    enable_raw_mode().map_err(|e| format!("raw mode: {e}"))?;
    let mut stdout = std::io::stdout();
    crossterm::execute!(stdout, EnterAlternateScreen)
        .map_err(|e| format!("alternate screen: {e}"))?;
    let mut terminal: Terminal<CrosstermBackend<Stdout>> =
        Terminal::new(CrosstermBackend::new(stdout)).map_err(|e| format!("terminal: {e}"))?;
    let result = loop {
        if let Err(e) = terminal.draw(|frame| app.draw(frame)) {
            break Err(format!("draw: {e}"));
        }
        match event::poll(Duration::from_millis(33)) {
            Ok(true) => match event::read() {
                Ok(Event::Key(key)) => {
                    app.on_key(key);
                    if app.quit() {
                        break Ok(());
                    }
                }
                Ok(_) => {}
                Err(e) => break Err(format!("read: {e}")),
            },
            Ok(false) => {
                if !app.host().session().settled() {
                    app.host_mut().tick(1);
                }
            }
            Err(e) => break Err(format!("poll: {e}")),
        }
    };
    let _ = disable_raw_mode();
    let _ = crossterm::execute!(std::io::stdout(), LeaveAlternateScreen);
    result
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let host = match build_host(&args) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("gauge-tui: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut app = TuiApp::new(host, still_path(&args));
    if let Some(script) = arg(&args, "--script") {
        let bytes = match std::fs::read(&script) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("gauge-tui: read {script}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let ops = match Op::script_from_json(&bytes) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("gauge-tui: {e}");
                return ExitCode::FAILURE;
            }
        };
        for op in &ops {
            match app.keys_for_op(op) {
                Ok(keys) => {
                    for key in keys {
                        app.on_key(key);
                    }
                }
                Err(e) => {
                    eprintln!("gauge-tui: op not expressible in the key grammar: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        match app.host().session().facestate_bytes() {
            Ok(bytes) => {
                println!("{}", String::from_utf8_lossy(&bytes));
                println!("status: {}", app.status());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("gauge-tui: {e}");
                ExitCode::FAILURE
            }
        }
    } else {
        match run_interactive(app) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("gauge-tui: {e}");
                ExitCode::FAILURE
            }
        }
    }
}
