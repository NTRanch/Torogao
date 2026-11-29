//! The creator screen harness: builds the screen over a
//! profile, wires its callbacks to the creator state,
//! and renders construction-class stills of both layouts
//! (the T2 evidence route — the testing backend's
//! software renderer, CPU only).
//!
//! Usage: `creator-ui <profile.json> <out-dir>`
//!
//! Writes `creator-desktop.png` (desktop layout, sprite
//! preview) and `creator-phone.png` (phone layout,
//! Live2D preview — the medium swap exercised through
//! the screen's own callback). The interactive shell
//! integration is merge-time work, mirroring the Rig
//! screen's landing.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use slint::{ComponentHandle, Image, ModelRc, SharedPixelBuffer, VecModel};
use torogao_creator_ui::{CreatorScreen, CreatorUiState};

fn set_preview(ui: &CreatorScreen, state: &CreatorUiState, medium: &str) {
    match state.preview_rgba(medium) {
        Some((pixels, w, h)) => {
            let buffer = SharedPixelBuffer::clone_from_slice(&pixels, w, h);
            ui.set_preview(Image::from_rgba8(buffer));
            ui.set_has_preview(true);
        }
        None => ui.set_has_preview(false),
    }
    ui.set_class_caption(state.class_caption(medium).into());
}

fn refresh(ui: &CreatorScreen, state: &CreatorUiState) {
    ui.set_parts(ModelRc::new(VecModel::from(state.part_rows())));
    ui.set_params(ModelRc::new(VecModel::from(state.param_rows())));
    ui.set_mediums(ModelRc::new(VecModel::from(state.medium_rows())));
    ui.set_record_title(state.title().into());
    ui.set_record_hash(state.record_hash_short().into());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: creator-ui <profile.json> <out-dir>");
        std::process::exit(2);
    }
    // The testing backend with its real software
    // rasterizer (the mock renderer cannot snapshot).
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        },
    )))
    .expect("testing platform installs");

    let text = std::fs::read_to_string(&args[1]).expect("read profile");
    let raw: serde_json::Value = serde_json::from_str(&text).expect("parse profile");
    let state = Rc::new(RefCell::new(match CreatorUiState::new(&raw) {
        Ok(state) => state,
        Err(problems) => {
            for p in &problems {
                eprintln!("REFUSED: {p}");
            }
            std::process::exit(1);
        }
    }));

    let ui = CreatorScreen::new().expect("screen creates");
    refresh(&ui, &state.borrow());
    set_preview(&ui, &state.borrow(), "sprite");
    ui.set_medium("sprite".into());

    // Wire the screen's callbacks to the state.
    let state_cb = state.clone();
    let ui_weak = ui.as_weak();
    ui.on_medium_selected(move |medium| {
        let ui = ui_weak.unwrap();
        set_preview(&ui, &state_cb.borrow(), medium.as_str());
    });
    let state_cb = state.clone();
    let ui_weak = ui.as_weak();
    ui.on_param_changed(move |id, value| {
        let ui = ui_weak.unwrap();
        let mut state = state_cb.borrow_mut();
        match state.set_param(id.as_str(), value as f64) {
            Ok(()) => {
                ui.set_status_text("".into());
                drop(state);
                refresh(&ui, &state_cb.borrow());
                let medium = ui.get_medium();
                set_preview(&ui, &state_cb.borrow(), medium.as_str());
            }
            Err(problems) => {
                ui.set_status_text(problems.join("; ").into());
            }
        }
    });
    let state_cb = state.clone();
    let ui_weak = ui.as_weak();
    ui.on_emit_requested(move |medium| {
        let ui = ui_weak.unwrap();
        match state_cb.borrow().emit(medium.as_str()) {
            Ok(line) => ui.set_status_text(line.into()),
            Err(problems) => ui.set_status_text(problems.join("; ").into()),
        }
    });

    let out = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).expect("create out dir");
    ui.show().expect("show");

    // Desktop layout still (sprite preview).
    ui.set_desktop(true);
    ui.window().set_size(slint::LogicalSize::new(1180.0, 760.0));
    let shot = ui.window().take_snapshot().expect("desktop snapshot");
    image::save_buffer(
        out.join("creator-desktop.png"),
        shot.as_bytes(),
        shot.width(),
        shot.height(),
        image::ColorType::Rgba8,
    )
    .expect("write desktop still");

    // Phone layout still, medium swapped through the
    // screen's own callback path (Live2D preview).
    ui.set_desktop(false);
    ui.window().set_size(slint::LogicalSize::new(420.0, 780.0));
    ui.invoke_medium_selected("live2d".into());
    ui.set_medium("live2d".into());
    let shot = ui.window().take_snapshot().expect("phone snapshot");
    image::save_buffer(
        out.join("creator-phone.png"),
        shot.as_bytes(),
        shot.width(),
        shot.height(),
        image::ColorType::Rgba8,
    )
    .expect("write phone still");

    println!(
        "CREATOR-UI {} record={} parts={} params={}",
        state.borrow().record().id,
        state.borrow().record_hash_short(),
        state.borrow().part_rows().len(),
        state.borrow().param_rows().len()
    );
}
