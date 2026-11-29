//! The trial viewer binary: one surface, three entry modes.
//!
//! - Interactive (default): `trial-ui --model <path>
//!   [--clip <path>] [--face <path>] [--expect-rig <hash>]`
//!   opens the Slint surface. Mode is chosen by the model
//!   extension (`.inx` puppet, `.glb` rig) unless `--mode`
//!   says otherwise. Playback advances at the clip's own
//!   authored rate via a timer whose interval is
//!   `rate.den / rate.num` seconds — the viewer imposes no
//!   rate of its own.
//! - Headless shot: `--shot --mode <puppet|rig> --model
//!   <path> [--clip <path>] [--face <path>] [--frame N]
//!   [--set <slider>=<value>]... [--expect-rig <hash>]
//!   --out <dir>` renders twice and writes `shot.png` +
//!   `census.json` (the gate-evidence route).
//! - Surface shot: `--surface ... --out <dir>` renders the
//!   Slint surface itself through the testing backend
//!   (creator-ui precedent) and writes `surface.png` +
//!   `census.json`.
//!
//! Preview only: no mode writes anything but its own shot
//! outputs under the given out dir.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Image, ModelRc, SharedPixelBuffer, Timer, TimerMode, VecModel};
use torogao_trial_ui::shot::{ShotArgs, build_session, run_shot};
use torogao_trial_ui::{Session, SliderRow, TrialScreen};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn arg_values(args: &[String], name: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == name)
        .map(|w| w[1].clone())
        .collect()
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn mode_for(args: &[String], model: &std::path::Path) -> String {
    if let Some(mode) = arg_value(args, "--mode") {
        return mode;
    }
    match model.extension().and_then(|e| e.to_str()) {
        Some("glb") => "rig".to_string(),
        _ => "puppet".to_string(),
    }
}

fn shot_args(args: &[String]) -> Result<ShotArgs, String> {
    let model = PathBuf::from(arg_value(args, "--model").ok_or("--model <path> is required")?);
    let mode = mode_for(args, &model);
    let mut sets = Vec::new();
    for raw in arg_values(args, "--set") {
        let (id, value) = raw
            .split_once('=')
            .ok_or_else(|| format!("--set wants <slider>=<value>, got {raw:?}"))?;
        let value: f64 = value
            .parse()
            .map_err(|_| format!("--set value not a number in {raw:?}"))?;
        sets.push((id.to_string(), value));
    }
    let frame: i64 = match arg_value(args, "--frame") {
        Some(raw) => raw
            .parse()
            .map_err(|_| format!("--frame wants an integer, got {raw:?}"))?,
        None => 0,
    };
    Ok(ShotArgs {
        mode,
        model,
        clip: arg_value(args, "--clip").map(PathBuf::from),
        face: arg_value(args, "--face").map(PathBuf::from),
        expect_rig: arg_value(args, "--expect-rig"),
        frame,
        sets,
        out: PathBuf::from(arg_value(args, "--out").unwrap_or_else(|| "trial-scratch".to_string())),
    })
}

fn slider_rows(session: &Session) -> Vec<SliderRow> {
    session
        .sliders()
        .iter()
        .map(|s| SliderRow {
            id: s.id.clone().into(),
            label: s.label.clone().into(),
            group: s.group.clone().into(),
            value: s.value as f32,
            minimum: s.min as f32,
            maximum: s.max as f32,
            value_label: format!("{:.3}  [{} .. {}]", s.value, s.min, s.max).into(),
            overridden: s.overridden,
        })
        .collect()
}

fn refresh(ui: &TrialScreen, session: &mut Session, rows: bool) {
    if rows {
        ui.set_sliders(ModelRc::new(VecModel::from(slider_rows(session))));
    }
    ui.set_census_text(session.census_text().into());
    ui.set_transport_text(session.transport_text().into());
    match session.render() {
        Ok((rgba, w, h)) => {
            let buffer = SharedPixelBuffer::clone_from_slice(&rgba, w, h);
            ui.set_preview(Image::from_rgba8(buffer));
            ui.set_has_preview(true);
            ui.set_status_text("".into());
        }
        Err(e) => {
            ui.set_has_preview(false);
            ui.set_status_text(format!("render failed: {e}").into());
        }
    }
}

fn surface_shot(args: &[String]) -> Result<(), String> {
    let shot = shot_args(args).map_err(|e| e.to_string())?;
    let mut session = build_session(&shot).map_err(|e| e.to_string())?;
    for (id, value) in &shot.sets {
        session.set_slider(id, *value).map_err(|e| e.to_string())?;
    }
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        },
    )))
    .map_err(|e| format!("testing platform: {e:?}"))?;
    let ui = TrialScreen::new().map_err(|e| format!("screen: {e}"))?;
    ui.set_title_line("Torogao Trial — construction-class surface shot".into());
    ui.set_model_path(shot.model.display().to_string().into());
    if let Some(clip) = &shot.clip {
        ui.set_clip_path(clip.display().to_string().into());
    }
    refresh(&ui, &mut session, true);
    if let Session::Rig(s) = &session {
        ui.set_frame_maximum(s.clip().map_or(0, |c| c.range.end - c.range.start) as f32);
        ui.set_frame_value(s.frame as f32);
    }
    ui.show().map_err(|e| format!("show: {e}"))?;
    ui.window().set_size(slint::LogicalSize::new(1180.0, 760.0));
    let snap = ui
        .window()
        .take_snapshot()
        .map_err(|e| format!("snapshot: {e}"))?;
    std::fs::create_dir_all(&shot.out).map_err(|e| format!("create out: {e}"))?;
    image::save_buffer(
        shot.out.join("surface.png"),
        snap.as_bytes(),
        snap.width(),
        snap.height(),
        image::ColorType::Rgba8,
    )
    .map_err(|e| format!("write surface.png: {e}"))?;
    let census = session.census_json().map_err(|e| e.to_string())?;
    std::fs::write(
        shot.out.join("census.json"),
        serde_json::to_string_pretty(&census).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("write census: {e}"))?;
    println!(
        "SURFACE {} sliders={}",
        shot.out.display(),
        session.sliders().len()
    );
    Ok(())
}

fn interactive(args: &[String]) -> Result<(), String> {
    let shot = shot_args(args).map_err(|e| e.to_string())?;
    let session = Rc::new(RefCell::new(Some(
        build_session(&shot).map_err(|e| e.to_string())?,
    )));
    let ui = TrialScreen::new().map_err(|e| format!("screen: {e}"))?;
    ui.set_title_line("Torogao Trial".into());
    ui.set_model_path(shot.model.display().to_string().into());
    if let Some(clip) = &shot.clip {
        ui.set_clip_path(clip.display().to_string().into());
    }
    {
        let mut slot = session.borrow_mut();
        let s = slot.as_mut().expect("session present");
        for (id, value) in &shot.sets {
            s.set_slider(id, *value).map_err(|e| e.to_string())?;
        }
        if let Session::Rig(r) = &*s {
            ui.set_frame_maximum(r.clip().map_or(0, |c| c.range.end - c.range.start) as f32);
        }
        refresh(&ui, s, true);
    }

    // Slider move: apply the override and re-render. The row
    // model refreshes on release/reset/transport actions so
    // a drag is never fought by a rebuilt row.
    let slot = session.clone();
    let weak = ui.as_weak();
    ui.on_slider_changed(move |id, value| {
        let ui = weak.unwrap();
        let mut slot = slot.borrow_mut();
        let s = slot.as_mut().expect("session present");
        match s.set_slider(id.as_str(), f64::from(value)) {
            Ok(_) => refresh(&ui, s, false),
            Err(e) => ui.set_status_text(e.to_string().into()),
        }
    });
    let slot = session.clone();
    let weak = ui.as_weak();
    ui.on_slider_released(move |id| {
        let ui = weak.unwrap();
        let mut slot = slot.borrow_mut();
        let s = slot.as_mut().expect("session present");
        s.release(id.as_str());
        refresh(&ui, s, true);
    });
    let slot = session.clone();
    let weak = ui.as_weak();
    ui.on_reset_all(move || {
        let ui = weak.unwrap();
        let mut slot = slot.borrow_mut();
        let s = slot.as_mut().expect("session present");
        s.reset_all();
        refresh(&ui, s, true);
    });
    let slot = session.clone();
    let weak = ui.as_weak();
    ui.on_frame_scrubbed(move |value| {
        let ui = weak.unwrap();
        let mut slot = slot.borrow_mut();
        if let Some(Session::Rig(s)) = slot.as_mut() {
            let start = s.clip().map_or(0, |c| c.range.start);
            s.set_frame(start + value as i64);
        }
        let s = slot.as_mut().expect("session present");
        refresh(&ui, s, true);
    });

    // Load: rebuild the session from the path fields. The
    // mode follows the model extension, as at startup.
    let slot = session.clone();
    let weak = ui.as_weak();
    ui.on_load_requested(move || {
        let ui = weak.unwrap();
        let model = PathBuf::from(ui.get_model_path().to_string());
        let clip_text = ui.get_clip_path().to_string();
        let next = ShotArgs {
            mode: mode_for(&[], &model),
            model,
            clip: if clip_text.is_empty() {
                None
            } else {
                Some(PathBuf::from(clip_text))
            },
            face: None,
            expect_rig: None,
            frame: 0,
            sets: Vec::new(),
            out: PathBuf::new(),
        };
        match build_session(&next) {
            Ok(mut built) => {
                refresh(&ui, &mut built, true);
                *slot.borrow_mut() = Some(built);
            }
            Err(e) => ui.set_status_text(format!("load failed: {e}").into()),
        }
    });

    // Transport: a timer at the clip's authored rate.
    let timer = Rc::new(Timer::default());
    let slot = session.clone();
    let weak = ui.as_weak();
    let timer_cb = timer.clone();
    ui.on_play_pause(move || {
        let ui = weak.unwrap();
        let playing = !ui.get_playing();
        ui.set_playing(playing);
        if !playing {
            timer_cb.stop();
            return;
        }
        let interval = {
            let borrowed = slot.borrow();
            match borrowed.as_ref() {
                Some(Session::Rig(s)) => s
                    .clip()
                    .map(|c| Duration::from_secs_f64(f64::from(c.rate.den) / f64::from(c.rate.num)))
                    .unwrap_or(Duration::from_millis(33)),
                _ => Duration::from_millis(33),
            }
        };
        let slot = slot.clone();
        let weak = ui.as_weak();
        timer_cb.start(TimerMode::Repeated, interval, move || {
            let ui = weak.unwrap();
            let mut slot = slot.borrow_mut();
            let session = slot.as_mut().expect("session present");
            if let Session::Rig(s) = &mut *session {
                s.advance();
            }
            refresh(&ui, session, true);
            if let Session::Rig(s) = &*session {
                let start = s.clip().map_or(0, |c| c.range.start);
                ui.set_frame_value((s.frame - start) as f32);
            }
        });
    });

    ui.run().map_err(|e| format!("run: {e}"))?;
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if has_flag(&args, "--shot") {
        let shot = shot_args(&args)?;
        let report = run_shot(&shot).map_err(|e| e.to_string())?;
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
        if !report.deterministic {
            return Err("twin renders differ: determinism witness FAILED".into());
        }
        return Ok(());
    }
    if has_flag(&args, "--surface") {
        return surface_shot(&args);
    }
    interactive(&args)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("trial-ui: {detail}");
            ExitCode::FAILURE
        }
    }
}
