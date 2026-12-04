//! The dual-usability parity gate: one op script, three
//! faces — the code surface (host ops), the GUI's own
//! callbacks, and the TUI's own key grammar — must land
//! on byte-identical facestate. A surface only an agent
//! can drive, or only a human, fails here by
//! construction.
//!
//! Stack granularity is a per-surface property, asserted
//! as such: the code surface and the GUI are both
//! value-addressed (one op = one command — a GUI drag
//! commits once, on release), so their stacks must be
//! byte-identical. The TUI is press-addressed (one
//! keypress = one command, so undo steps one press) —
//! its stack is longer by construction, and what parity
//! requires of it is fidelity: replaying its stack from
//! bytes must rebuild the identical session.
//!
//! The script's values sit on every face's grid: key
//! values are range/100 steps (the TUI's step), smoothing
//! values are 0.05 steps (the TUI's smoothing step), and
//! the GUI receives the same values through its slider
//! callbacks (drag preview → release commit, the real GUI
//! path). Tick is time, not an edit: the GUI face ticks
//! through the same `host.tick` call its timer makes.
//!
//! Fixtures: the pilot panel + GLB (paths overridable by
//! env). A missing fixture skips with a printed reason —
//! an environmental shortfall, recorded as such, never a
//! silent pass.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use torogao_gauge::GaugeWindow;
use torogao_gauge::gui;
use torogao_gauge::host::{GaugeHost, load_panel_file};
use torogao_gauge::op::Op;
use torogao_gauge::tui::TuiApp;

fn fixture_paths() -> Option<(PathBuf, PathBuf)> {
    let panel = std::env::var("TOROGAO_GAUGE_PANEL")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("panels/wrenna.panel.json")
        });
    let glb = std::env::var("TOROGAO_GAUGE_GLB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(
                "/home/phaedrus/.local/share/pax/wrenna-dance-20261203/r6/work/wrenna_cured_r6.glb",
            )
        });
    if panel.exists() && glb.exists() {
        Some((panel, glb))
    } else {
        eprintln!(
            "parity: SKIP — fixture missing (panel {} / glb {}) — environmental",
            panel.display(),
            glb.display()
        );
        None
    }
}

fn fresh_host(panel: &std::path::Path, glb: &std::path::Path, face: &str) -> GaugeHost {
    let preset_dir = std::env::temp_dir().join(format!("torogao-gauge-parity-{face}"));
    let _ = std::fs::remove_dir_all(&preset_dir);
    let panel = load_panel_file(panel).expect("panel loads");
    let bytes = std::fs::read(glb).expect("glb reads");
    GaugeHost::load(panel, &bytes, preset_dir).expect("host loads")
}

fn script() -> Vec<Op> {
    vec![
        Op::Set {
            key: "Fac_Eye_Close".to_string(),
            value: 0.60,
        },
        Op::SetSmoothing {
            key: "Fac_Eye_Close".to_string(),
            value: 0.25,
        },
        Op::Set {
            key: "Fac_Mth_Smile".to_string(),
            value: 0.40,
        },
        Op::Tick { n: 3 },
        Op::SavePreset {
            name: "parity".to_string(),
        },
        Op::ResetAll,
        Op::ApplyPreset {
            name: "parity".to_string(),
        },
        Op::Undo,
        Op::Redo,
        Op::Settle,
    ]
}

/// Face A: the code surface — host ops directly.
fn face_code(host: &mut GaugeHost, ops: &[Op]) {
    host.run_script(ops).expect("code face runs the script");
}

/// Face B: the GUI — its own generated callbacks, the
/// drag-preview → release-commit path for edits.
fn face_gui(host: Rc<RefCell<GaugeHost>>, ops: &[Op]) {
    i_slint_backend_testing::init_no_event_loop();
    let window = GaugeWindow::new().expect("window builds");
    gui::wire(&window, host.clone());
    for op in ops {
        match op {
            Op::Set { key, value } => {
                window.invoke_slider_changed(key.clone().into(), *value);
                window.invoke_slider_released(key.clone().into(), *value);
            }
            Op::SetSmoothing { key, value } => {
                window.invoke_smoothing_changed(key.clone().into(), *value);
                window.invoke_smoothing_released(key.clone().into(), *value);
            }
            Op::Tick { n } => {
                // Time, not an edit: the GUI's timer makes
                // exactly this call.
                host.borrow_mut().tick(*n);
            }
            Op::Settle => window.invoke_settle_clicked(),
            Op::SavePreset { name } => {
                window.invoke_preset_save(name.clone().into());
            }
            Op::ApplyPreset { name } => {
                window.invoke_preset_apply(name.clone().into());
            }
            Op::Undo => window.invoke_undo_clicked(),
            Op::Redo => window.invoke_redo_clicked(),
            Op::ResetAll => window.invoke_reset_all_clicked(),
        }
    }
}

/// Face C: the TUI — ops translated to its key grammar
/// and fed through `on_key`, the human path.
fn face_tui(host: GaugeHost, ops: &[Op]) -> TuiApp {
    let mut app = TuiApp::new(host, std::env::temp_dir().join("parity-still.png"));
    for op in ops {
        let keys = app
            .keys_for_op(op)
            .unwrap_or_else(|e| panic!("op {op:?} not expressible in the TUI grammar: {e}"));
        for key in keys {
            app.on_key(key);
        }
    }
    app
}

#[test]
fn three_faces_one_script_byte_identical() {
    let Some((panel, glb)) = fixture_paths() else {
        return;
    };
    let ops = script();

    // Face A.
    let mut host_a = fresh_host(&panel, &glb, "code");
    face_code(&mut host_a, &ops);
    let state_a = host_a.session().facestate_bytes().expect("state A");
    let stack_a = host_a.session().stack_bytes().expect("stack A");
    let preset_a = std::fs::read(
        std::env::temp_dir()
            .join("torogao-gauge-parity-code")
            .join("parity.preset.json"),
    )
    .expect("preset A written");

    // Face B.
    let host_b = Rc::new(RefCell::new(fresh_host(&panel, &glb, "gui")));
    face_gui(host_b.clone(), &ops);
    let (state_b, stack_b) = {
        let host = host_b.borrow();
        (
            host.session().facestate_bytes().expect("state B"),
            host.session().stack_bytes().expect("stack B"),
        )
    };
    let preset_b = std::fs::read(
        std::env::temp_dir()
            .join("torogao-gauge-parity-gui")
            .join("parity.preset.json"),
    )
    .expect("preset B written");

    // Face C.
    let app_c = face_tui(fresh_host(&panel, &glb, "tui"), &ops);
    let state_c = app_c.host().session().facestate_bytes().expect("state C");
    let stack_c = app_c.host().session().stack_bytes().expect("stack C");
    let preset_c = std::fs::read(
        std::env::temp_dir()
            .join("torogao-gauge-parity-tui")
            .join("parity.preset.json"),
    )
    .expect("preset C written");

    assert_eq!(state_a, state_b, "code vs GUI facestate diverged");
    assert_eq!(state_a, state_c, "code vs TUI facestate diverged");
    assert_eq!(stack_a, stack_b, "code vs GUI stacks diverged");
    // The TUI stack is press-granular (see the module
    // docs): parity for it is replay fidelity.
    let replayed = expression_gauge_core::GaugeSession::from_stack_bytes(
        app_c.host().session().panel().clone(),
        &stack_c,
    )
    .expect("TUI stack replays");
    assert_eq!(
        replayed.facestate_bytes().expect("replayed state"),
        state_a,
        "TUI stack replay diverged from the code face's facestate"
    );
    assert!(
        stack_c.len() > stack_a.len(),
        "expected the press-granular TUI stack to be the longer history"
    );
    assert_eq!(preset_a, preset_b, "code vs GUI preset files diverged");
    assert_eq!(preset_a, preset_c, "code vs TUI preset files diverged");
}
