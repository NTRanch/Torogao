//! The headless evidence mode (`--shot`): load, apply,
//! render, and write the PNG + census JSON into a caller-
//! supplied out directory. This module (and the binary's
//! surface snapshot) holds the crate's ONLY file writes, and
//! every one of them lands under that out directory — the
//! preview-only invariant the tests assert.
//!
//! Every shot renders TWICE and compares SHA-256 of the
//! pixels (the toon_still determinism-witness habit): the
//! report carries both hashes and whether they matched.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::clip2::parse_clip2;
use crate::face::parse_facecurves;
use crate::puppet::PuppetSession;
use crate::rig::RigSession;
use crate::{Session, TrialError};

/// Arguments for one headless shot.
#[derive(Debug, Clone)]
pub struct ShotArgs {
    /// `puppet` or `rig`.
    pub mode: String,
    /// Model path (.inx or .glb).
    pub model: PathBuf,
    /// Clip path (rig mode).
    pub clip: Option<PathBuf>,
    /// Facecurves path (rig mode, optional).
    pub face: Option<PathBuf>,
    /// Expected rig pin to check the clip against.
    pub expect_rig: Option<String>,
    /// Frame to render at (rig mode).
    pub frame: i64,
    /// Slider applications, `(slider id, value)`, in order.
    pub sets: Vec<(String, f64)>,
    /// Out directory: the PNG and census JSON land here.
    pub out: PathBuf,
}

/// What a shot produced (also printed by the binary).
#[derive(Debug, Clone, Serialize)]
pub struct ShotReport {
    /// `puppet` or `rig`.
    pub mode: String,
    /// The PNG written, relative to the out dir.
    pub png: String,
    /// SHA-256 of the first render's pixels.
    pub sha256_first: String,
    /// SHA-256 of the second render's pixels.
    pub sha256_second: String,
    /// True when the twin renders are bit-identical.
    pub deterministic: bool,
    /// Render width.
    pub width: u32,
    /// Render height.
    pub height: u32,
    /// Slider applications as clamped, `(id, applied value)`.
    pub applied: Vec<(String, f64)>,
    /// Render backend note (rig mode; empty for puppet).
    pub backend: String,
}

fn read_file(path: &Path) -> Result<Vec<u8>, TrialError> {
    std::fs::read(path).map_err(|e| TrialError::Io(format!("read {}: {e}", path.display())))
}

/// Build the session a shot (or the surface) works over.
///
/// # Errors
/// On unreadable files or refused documents.
pub fn build_session(args: &ShotArgs) -> Result<Session, TrialError> {
    let bytes = read_file(&args.model)?;
    let label = args.model.display().to_string();
    match args.mode.as_str() {
        "puppet" => Ok(Session::Puppet(Box::new(PuppetSession::load(
            &label, &bytes,
        )?))),
        "rig" => {
            let mut session = RigSession::load(&label, &bytes)?;
            if let Some(clip_path) = &args.clip {
                let clip_bytes = read_file(clip_path)?;
                let clip = parse_clip2(&clip_bytes)?;
                session.set_clip(
                    &clip_path.display().to_string(),
                    clip,
                    args.expect_rig.as_deref(),
                );
            }
            if let Some(face_path) = &args.face {
                let face_bytes = read_file(face_path)?;
                let face = parse_facecurves(&face_bytes)?;
                session.set_face(&face_path.display().to_string(), face);
            }
            session.set_frame(args.frame);
            Ok(Session::Rig(Box::new(session)))
        }
        other => Err(TrialError::Document(format!(
            "unknown mode {other:?} (want puppet|rig)"
        ))),
    }
}

/// Run one headless shot: build, apply, render twice, write
/// `shot.png` + `census.json` under `args.out`.
///
/// # Errors
/// On any load/render/write failure. A rig shot whose census
/// refuses playback still renders the rest pose and says so
/// in the census — the refusal is the evidence, not an error.
pub fn run_shot(args: &ShotArgs) -> Result<ShotReport, TrialError> {
    let mut session = build_session(args)?;
    let mut applied = Vec::with_capacity(args.sets.len());
    for (id, value) in &args.sets {
        let clamped = session.set_slider(id, *value)?;
        applied.push((id.clone(), clamped));
    }
    let (first, width, height) = session.render()?;
    let (second, _, _) = session.render()?;
    let sha_first = torogao_render3d::compare::sha256_hex(&first);
    let sha_second = torogao_render3d::compare::sha256_hex(&second);
    let backend = match &session {
        Session::Rig(s) => s.backend_note().to_string(),
        Session::Puppet(_) => "cpu rasterizer (torogao-rig)".to_string(),
    };
    std::fs::create_dir_all(&args.out)
        .map_err(|e| TrialError::Io(format!("create {}: {e}", args.out.display())))?;
    let image = torogao_render3d::compare::Image::new(width, height, first)
        .map_err(|e| TrialError::Render(e.to_string()))?;
    torogao_render3d::compare::write_png(&args.out.join("shot.png"), &image)
        .map_err(|e| TrialError::Render(e.to_string()))?;
    let census = session.census_json()?;
    let census_text = serde_json::to_string_pretty(&census)
        .map_err(|e| TrialError::Document(format!("census serialize: {e}")))?;
    std::fs::write(args.out.join("census.json"), census_text)
        .map_err(|e| TrialError::Io(format!("write census: {e}")))?;
    Ok(ShotReport {
        mode: args.mode.clone(),
        png: "shot.png".to_string(),
        sha256_first: sha_first.clone(),
        sha256_second: sha_second.clone(),
        deterministic: sha_first == sha_second,
        width,
        height,
        applied,
        backend,
    })
}
