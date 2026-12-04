//! The Slint GUI surface: window wiring over the shared
//! host. Every callback routes to the host (and through
//! it, to the core's command stack); the window itself
//! holds no write path. Slider drags preview as view
//! state and commit as one command on release — the
//! command-stack standard's composite rule.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::host::{CardData, GaugeHost};
use crate::op::Op;
use crate::{CardRow, GaugeWindow};

fn frac(value: f32, min: f32, max: f32) -> f32 {
    if max <= min {
        return 0.0;
    }
    ((value - min) / (max - min)).clamp(0.0, 1.0)
}

/// One session card as a window row.
fn card_row(card: &CardData) -> CardRow {
    CardRow {
        name: card.name.clone().into(),
        minimum: card.min,
        maximum: card.max,
        target: card.target,
        current: card.current,
        target_label: format!("{:.3}", card.target).into(),
        current_label: format!("{:.3}", card.current).into(),
        target_frac: frac(card.target, card.min, card.max),
        current_frac: frac(card.current, card.min, card.max),
        smoothing: card.smoothing,
        smoothing_label: format!("{:.2}", card.smoothing).into(),
    }
}

/// Repaint the window from the host: cards, stack, status,
/// and (when `render`) a fresh frame. A render failure is
/// reported in the status line, never silently dropped.
pub fn refresh(window: &GaugeWindow, host: &mut GaugeHost, render: bool, status: &str) {
    let rows: Vec<CardRow> = host.cards().iter().map(card_row).collect();
    window.set_cards(ModelRc::new(VecModel::from(rows)));
    window.set_stack_text(host.stack_text().into());
    window.set_title_line(
        format!(
            "{} — {} channels",
            host.session().panel().character,
            host.session().panel().channels.len()
        )
        .into(),
    );
    let mut status = status.to_string();
    if render {
        match host.render() {
            Ok((rgba, width, height)) => {
                let buffer =
                    SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, width, height);
                window.set_preview(Image::from_rgba8(buffer));
                window.set_has_preview(true);
                if !host.backend_note().is_empty() {
                    status = format!("{status} · {}", host.backend_note());
                }
            }
            Err(e) => {
                status = format!("render unavailable (environmental): {e}");
            }
        }
    }
    window.set_status_text(status.into());
}

/// Register every window callback against the host.
pub fn wire(window: &GaugeWindow, host: Rc<RefCell<GaugeHost>>) {
    {
        let host = host.clone();
        let weak = window.as_weak();
        window.on_slider_changed(move |key, value| {
            let mut host = host.borrow_mut();
            host.set_preview_value(key.as_str(), value);
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, true, "preview (uncommitted)");
            }
        });
    }
    {
        let host = host.clone();
        let weak = window.as_weak();
        window.on_slider_released(move |key, value| {
            let mut host = host.borrow_mut();
            host.set_preview_value(key.as_str(), value);
            let status = match host.commit_preview() {
                Ok(lines) => lines.join("; "),
                Err(e) => format!("refused: {e}"),
            };
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, true, &status);
            }
        });
    }
    {
        let host = host.clone();
        let weak = window.as_weak();
        window.on_smoothing_changed(move |key, value| {
            let mut host = host.borrow_mut();
            host.set_preview_smoothing(key.as_str(), value);
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, false, "smoothing preview (uncommitted)");
            }
        });
    }
    {
        let host = host.clone();
        let weak = window.as_weak();
        window.on_smoothing_released(move |key, value| {
            let mut host = host.borrow_mut();
            host.set_preview_smoothing(key.as_str(), value);
            let status = match host.commit_preview() {
                Ok(lines) => lines.join("; "),
                Err(e) => format!("refused: {e}"),
            };
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, false, &status);
            }
        });
    }
    {
        let host = host.clone();
        let weak = window.as_weak();
        window.on_key_reset(move |key| {
            let mut host = host.borrow_mut();
            let panel = host.session().panel().clone();
            let neutral = panel
                .channels
                .iter()
                .find(|c| c.name == key.as_str())
                .map(|c| c.neutral)
                .unwrap_or(0.0);
            let status = match host.apply_op(&Op::Set {
                key: key.to_string(),
                value: neutral,
            }) {
                Ok(line) => line,
                Err(e) => format!("refused: {e}"),
            };
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, true, &status);
            }
        });
    }
    {
        let host = host.clone();
        let weak = window.as_weak();
        window.on_preset_save(move |name| {
            let mut host = host.borrow_mut();
            let status = match host.apply_op(&Op::SavePreset {
                name: name.to_string(),
            }) {
                Ok(line) => line,
                Err(e) => format!("refused: {e}"),
            };
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, false, &status);
            }
        });
    }
    {
        let host = host.clone();
        let weak = window.as_weak();
        window.on_preset_apply(move |name| {
            let mut host = host.borrow_mut();
            let status = match host.apply_op(&Op::ApplyPreset {
                name: name.to_string(),
            }) {
                Ok(line) => line,
                Err(e) => format!("refused: {e}"),
            };
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, true, &status);
            }
        });
    }
    for simple in ["undo", "redo", "settle", "reset-all"] {
        let host = host.clone();
        let weak = window.as_weak();
        let handler = move |host: Rc<RefCell<GaugeHost>>, weak: slint::Weak<GaugeWindow>| {
            let mut host = host.borrow_mut();
            let op = match simple {
                "undo" => Op::Undo,
                "redo" => Op::Redo,
                "reset-all" => Op::ResetAll,
                _ => Op::Settle,
            };
            let status = match host.apply_op(&op) {
                Ok(line) => line,
                Err(e) => format!("refused: {e}"),
            };
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, true, &status);
            }
        };
        match simple {
            "undo" => window.on_undo_clicked(move || handler(host.clone(), weak.clone())),
            "redo" => window.on_redo_clicked(move || handler(host.clone(), weak.clone())),
            "reset-all" => window.on_reset_all_clicked(move || handler(host.clone(), weak.clone())),
            _ => window.on_settle_clicked(move || handler(host.clone(), weak.clone())),
        }
    }
    {
        let host = host.clone();
        let weak = window.as_weak();
        window.on_still_clicked(move || {
            let mut host = host.borrow_mut();
            let path = std::env::temp_dir().join("torogao-gauge-still.png");
            let status = match host.render_still(&path) {
                Ok((sha, bytes)) => {
                    format!("still {} ({} bytes) sha256 {}", path.display(), bytes, sha)
                }
                Err(e) => format!("still failed: {e}"),
            };
            if let Some(window) = weak.upgrade() {
                refresh(&window, &mut host, false, &status);
            }
        });
    }
}

/// The smoothing clock: while the session is unsettled,
/// tick and repaint at ~30 Hz. The returned timer must be
/// kept alive for as long as the window runs.
#[must_use]
pub fn start_tick_timer(window: &GaugeWindow, host: Rc<RefCell<GaugeHost>>) -> slint::Timer {
    let timer = slint::Timer::default();
    let weak = window.as_weak();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(33),
        move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let mut host = host.borrow_mut();
            if !host.session().settled() {
                host.tick(1);
                refresh(&window, &mut host, true, "ticking…");
            }
        },
    );
    timer
}
