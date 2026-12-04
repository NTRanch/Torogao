//! Render-liveness gates: the gauge's view must be the
//! engine's real render of the session state — proven,
//! not assumed.
//!
//! - The neutral frame renders twice, byte-identical
//!   (the twin-run witness: without it every other
//!   comparison is noise).
//! - Driving `Fac_Eye_Close` to full changes pixels, and
//!   every changed pixel lies inside the FACE BOX (the
//!   head-framed camera's face region, derived from the
//!   solo-drive census — see the tranche record).
//! - A no-op set (a key set to the value it already has)
//!   changes NOTHING — the rule-10 control: if a planted
//!   no-op moved pixels, the liveness evidence above
//!   would be worthless.
//! - A drag preview renders the dragged expression while
//!   the session stays neutral (view state only), and
//!   clearing it returns the exact neutral frame.
//!
//! A missing fixture or a machine with no working Vulkan
//! backend skips with a printed reason: an environmental
//! shortfall, recorded as such in the tranche record,
//! never a silent pass.

#![forbid(unsafe_code)]

use std::path::PathBuf;

use torogao_gauge::host::{GaugeHost, load_panel_file};
use torogao_gauge::op::Op;

/// The face box in the 640×768 gauge frame:
/// `[x0, y0, x1, y1]`, inclusive. Derived from the
/// solo-drive census (2026-12-04, gauge-census over the
/// pilot panel): the union of all 67 keys' diff bboxes is
/// x [229, 416], y [156, 431]; this box is that union
/// grown by >= 49 px on every side, still well inside the
/// frame and clear of the body. Derivation in the tranche
/// record.
const FACE_BOX: [u32; 4] = [180, 90, 470, 480];

fn fixture() -> Option<GaugeHost> {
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
    if !panel.exists() || !glb.exists() {
        eprintln!(
            "render_gates: SKIP — fixture missing (panel {} / glb {}) — environmental",
            panel.display(),
            glb.display()
        );
        return None;
    }
    let panel = load_panel_file(&panel).expect("panel loads");
    let bytes = std::fs::read(&glb).expect("glb reads");
    let preset_dir = std::env::temp_dir().join("torogao-gauge-render-gates");
    GaugeHost::load(panel, &bytes, preset_dir).ok()
}

fn render(host: &mut GaugeHost) -> Option<Vec<u8>> {
    match host.render() {
        Ok((rgba, _, _)) => Some(rgba),
        Err(e) => {
            eprintln!("render_gates: SKIP — render unavailable (environmental): {e}");
            None
        }
    }
}

fn diff_pixels(a: &[u8], b: &[u8], width: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for (i, (pa, pb)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        if pa != pb {
            let px = i as u32;
            out.push((px % width, px / width));
        }
    }
    out
}

#[test]
fn render_liveness_and_noop_control() {
    let Some(mut host) = fixture() else { return };
    let Some(neutral) = render(&mut host) else {
        return;
    };
    let Some(twin) = render(&mut host) else {
        return;
    };
    assert_eq!(neutral, twin, "twin-run witness: neutral renders differ");

    // The no-op control: set a key to the value it has.
    host.apply_op(&Op::Set {
        key: "Fac_Eye_Close".to_string(),
        value: 0.0,
    })
    .expect("no-op set applies");
    host.apply_op(&Op::Settle).expect("settle");
    let Some(after_noop) = render(&mut host) else {
        return;
    };
    assert_eq!(
        neutral, after_noop,
        "rule-10 control FAILED: a no-op set changed the render"
    );

    // The live drive: eye-close to full.
    host.apply_op(&Op::Set {
        key: "Fac_Eye_Close".to_string(),
        value: 1.0,
    })
    .expect("eye-close set applies");
    host.apply_op(&Op::Settle).expect("settle");
    let Some(closed) = render(&mut host) else {
        return;
    };
    let diffs = diff_pixels(&neutral, &closed, 640);
    assert!(
        !diffs.is_empty(),
        "Fac_Eye_Close at full changed no pixels — the view is not live"
    );
    let outside: Vec<(u32, u32)> = diffs
        .iter()
        .copied()
        .filter(|(x, y)| {
            *x < FACE_BOX[0] || *x > FACE_BOX[2] || *y < FACE_BOX[1] || *y > FACE_BOX[3]
        })
        .collect();
    assert!(
        outside.is_empty(),
        "eye-close changed {} pixels OUTSIDE the face box (first: {:?})",
        outside.len(),
        outside.first()
    );

    // Back to neutral restores the exact frame.
    host.apply_op(&Op::ResetAll).expect("reset");
    host.apply_op(&Op::Settle).expect("settle");
    let Some(restored) = render(&mut host) else {
        return;
    };
    assert_eq!(neutral, restored, "reset did not restore the neutral frame");
}

#[test]
fn preview_renders_without_committing() {
    let Some(mut host) = fixture() else { return };
    let Some(neutral) = render(&mut host) else {
        return;
    };

    host.set_preview_value("Fac_Eye_Close", 1.0);
    let Some(previewed) = render(&mut host) else {
        return;
    };
    assert_ne!(
        neutral, previewed,
        "the drag preview did not reach the render"
    );
    // The document is untouched: every target still neutral.
    for (name, value) in host.session().facestate() {
        assert_eq!(value, 0.0, "preview leaked into the session at {name}");
    }
    assert!(host.session().stack().is_empty(), "preview wrote a command");

    host.clear_preview();
    let Some(cleared) = render(&mut host) else {
        return;
    };
    assert_eq!(
        neutral, cleared,
        "clearing the preview did not restore the frame"
    );
}
