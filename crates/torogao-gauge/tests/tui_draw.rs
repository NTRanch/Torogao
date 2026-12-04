//! The TUI draw smoke gate: the ratatui surface must
//! actually paint the panel — every channel name, the
//! selected key's detail, and the facestate readout —
//! into a real terminal buffer. Compile coverage of the
//! draw code is not run coverage; this is the run.
//!
//! Fixture handling matches the other host gates: a
//! missing panel/GLB skips with a printed reason
//! (environmental, recorded as such).

#![forbid(unsafe_code)]

use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use torogao_gauge::host::{GaugeHost, load_panel_file};
use torogao_gauge::tui::TuiApp;

#[test]
fn tui_draws_the_panel() {
    let panel_path = std::env::var("TOROGAO_GAUGE_PANEL")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("panels/wrenna.panel.json")
        });
    let glb_path = std::env::var("TOROGAO_GAUGE_GLB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(
                "/home/phaedrus/.local/share/pax/wrenna-dance-20261203/r6/work/wrenna_cured_r6.glb",
            )
        });
    if !panel_path.exists() || !glb_path.exists() {
        eprintln!("tui_draw: SKIP — fixture missing — environmental");
        return;
    }
    let panel = load_panel_file(&panel_path).expect("panel loads");
    let bytes = std::fs::read(&glb_path).expect("glb reads");
    let host = GaugeHost::load(
        panel,
        &bytes,
        std::env::temp_dir().join("torogao-gauge-tui-draw"),
    )
    .expect("host loads");
    let app = TuiApp::new(host, std::env::temp_dir().join("tui-draw-still.png"));
    let backend = TestBackend::new(160, 50);
    let mut terminal = Terminal::new(backend).expect("terminal builds");
    terminal
        .draw(|frame| app.draw(frame))
        .expect("the TUI draws");
    let buffer = terminal.backend().buffer().clone();
    let text: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
    for needle in [
        "Fac_Eye_Close",
        "Fac_Mth_Smile",
        "Fac_Ebr_Angry",
        "facestate (non-neutral targets)",
        "command stack",
        "IN",
        "OUT",
    ] {
        assert!(text.contains(needle), "TUI buffer is missing {needle:?}");
    }
}
