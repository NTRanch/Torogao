//! The gauge host: one core session, one character, one
//! renderer — shared by the GUI, the TUI, and every
//! script, so the three faces cannot drift.
//!
//! Rendering is torogao-render3d's own path, the one the
//! trial viewer proves: the model packs once through
//! `pack_scene`, and each frame is a `DrawFrame` whose
//! per-mesh morph weights are the session's *current*
//! values mapped by target name (a name the model does not
//! carry keeps the mesh's default weight — the census that
//! builds a panel only ever names carried targets, so for
//! a panel of record every weight is a session value).
//! The pose is the rest pose; the camera frames the head
//! node, whose rest world position the loader measures
//! from the model itself. Frame number is always 0: a
//! gauge still has no timeline, and a fixed frame keeps
//! identical states byte-identical (the D-1397 witness
//! shape the render bins use).
//!
//! The one piece of state the host adds is the *preview*:
//! during a GUI slider drag the view shows the dragged
//! value before the edit exists. The preview is view
//! state only — it never enters the session; on release
//! the host executes the `set-key` command with the
//! previewed value and clears it. The document changes
//! only through commands, including mid-drag.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use expression_gauge_core::{GaugeError, GaugeResult, GaugeSession, Panel, Preset};
use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, PackedScene, RenderBackend, pack_scene};
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::math::Mat4;
use torogao_render3d::model::{Model, default_visible_meshes, load_model};
use torogao_render3d::setscene::plate_rig_scene;

use crate::GaugeHostError;
use crate::op::Op;

/// Gauge render width in pixels (the trial viewer's rig
/// frame).
pub const GAUGE_WIDTH: u32 = 640;
/// Gauge render height in pixels.
pub const GAUGE_HEIGHT: u32 = 768;

/// Camera distance from the head, in metres: close enough
/// that the face fills the frame, far enough that the
/// hair silhouette stays in frame at rest. Checked against
/// the pilot's first renders (see the tranche record).
pub const HEAD_CAMERA_DISTANCE: f64 = 0.85;

/// A drag preview: the value and/or smoothing one key is
/// being dragged toward. View state only — it renders,
/// but the session (the document) changes only when the
/// preview commits as commands on release.
#[derive(Debug, Clone, PartialEq)]
struct Preview {
    key: String,
    value: Option<f32>,
    smoothing: Option<f32>,
}

/// One card's data, as the surfaces present it: the
/// channel's range, its IN (target) and OUT (current)
/// values, and its smoothing. Built from the session on
/// every refresh — the surfaces hold no copy.
#[derive(Debug, Clone, PartialEq)]
pub struct CardData {
    /// Channel name.
    pub name: String,
    /// Range minimum.
    pub min: f32,
    /// Range maximum.
    pub max: f32,
    /// IN: the target value (the preview value while this
    /// key is being dragged in the GUI).
    pub target: f32,
    /// OUT: the current (applied) value.
    pub current: f32,
    /// Per-tick smoothing in `[0, 1)`.
    pub smoothing: f32,
    /// The key's neutral (reset) value.
    pub neutral: f32,
}

/// World → camera view matrix for an eye/target/up camera
/// (glTF space, camera looks along its -Z). The render
/// bins' own construction, kept identical.
fn view_matrix(eye: [f64; 3], target: [f64; 3], up: [f64; 3]) -> Mat4 {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let normalized = |a: [f64; 3]| {
        let len = dot(a, a).sqrt();
        [a[0] / len, a[1] / len, a[2] / len]
    };
    let forward = normalized(sub(target, eye));
    let right = normalized(cross(forward, up));
    let true_up = cross(right, forward);
    Mat4::from_rows([
        [right[0], right[1], right[2], -dot(right, eye)],
        [true_up[0], true_up[1], true_up[2], -dot(true_up, eye)],
        [-forward[0], -forward[1], -forward[2], dot(forward, eye)],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// Rest-pose joint matrices and node world matrices for a
/// model (parents-first composition of the nodes' rest
/// locals — the trial viewer's construction).
fn rest_pose(model: &Model) -> (Vec<[f32; 16]>, Vec<Mat4>) {
    let mut order: Vec<usize> = Vec::with_capacity(model.nodes.len());
    let mut state = vec![0_u8; model.nodes.len()];
    fn visit(node: usize, model: &Model, state: &mut [u8], out: &mut Vec<usize>) {
        if state[node] != 0 {
            return;
        }
        state[node] = 1;
        if let Some(parent) = model.nodes[node].parent {
            visit(parent, model, state, out);
        }
        out.push(node);
    }
    for node in 0..model.nodes.len() {
        visit(node, model, &mut state, &mut order);
    }
    let mut worlds = vec![Mat4::IDENTITY; model.nodes.len()];
    for &node in &order {
        worlds[node] = match model.nodes[node].parent {
            Some(parent) => worlds[parent].multiply(model.nodes[node].local),
            None => model.nodes[node].local,
        };
    }
    let joints = model
        .skin
        .joints
        .iter()
        .enumerate()
        .map(|(joint, &node)| {
            worlds[node]
                .multiply(model.skin.inverse_bind[joint])
                .to_f32_cols()
        })
        .collect();
    (joints, worlds)
}

/// A loaded gauge: session + character + renderer.
pub struct GaugeHost {
    session: GaugeSession,
    model: Model,
    joint_matrices: Vec<[f32; 16]>,
    visible: Vec<bool>,
    head_world: [f64; 3],
    preset_dir: PathBuf,
    preview: Option<Preview>,
    backend: Option<VulkanBackend>,
    packed: Option<PackedScene>,
    backend_note: String,
}

impl GaugeHost {
    /// Load a panel and a character GLB. The renderer
    /// initializes lazily on the first render, so a host
    /// can be built (and its session driven) on a machine
    /// with no GPU — only rendering needs one.
    ///
    /// # Errors
    /// [`GaugeHostError`] on a model the loader refuses,
    /// or when the model carries no head node to frame.
    pub fn load(
        panel: Panel,
        glb_bytes: &[u8],
        preset_dir: PathBuf,
    ) -> Result<GaugeHost, GaugeHostError> {
        let model = load_model(glb_bytes).map_err(|e| GaugeHostError::Render(e.to_string()))?;
        let (joint_matrices, worlds) = rest_pose(&model);
        let head_node = model
            .nodes
            .iter()
            .position(|n| {
                n.name == "Head" || n.name.ends_with(":Head") || n.name.ends_with("_Head")
            })
            .ok_or_else(|| {
                GaugeHostError::Render(
                    "model carries no head node (name Head, *:Head, or *_Head) to frame"
                        .to_string(),
                )
            })?;
        let t = worlds[head_node].translation();
        let head_world = [t.x, t.y, t.z];
        let visible = default_visible_meshes(&model);
        Ok(GaugeHost {
            session: GaugeSession::new(panel),
            model,
            joint_matrices,
            visible,
            head_world,
            preset_dir,
            preview: None,
            backend: None,
            packed: None,
            backend_note: String::new(),
        })
    }

    /// The session (read access for surfaces and gates).
    #[must_use]
    pub fn session(&self) -> &GaugeSession {
        &self.session
    }

    /// The loaded model (census access for gates).
    #[must_use]
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// The head's rest world position the camera frames.
    #[must_use]
    pub fn head_world(&self) -> [f64; 3] {
        self.head_world
    }

    /// The backend identification line, once a render ran.
    #[must_use]
    pub fn backend_note(&self) -> &str {
        &self.backend_note
    }

    // -- the one mutation entry -----------------------------------

    /// Apply one surface operation. Edit ops execute
    /// exactly one core command; time ops tick; preset ops
    /// go through the preset directory. Returns a short
    /// human result line for the surfaces' status readouts.
    ///
    /// # Errors
    /// The core's [`GaugeError`] for edit failures;
    /// [`GaugeHostError`] for preset-directory I/O.
    pub fn apply_op(&mut self, op: &Op) -> Result<String, GaugeHostError> {
        match op {
            Op::Set { key, value } => {
                let cmd = self.session.set_key(key, *value)?;
                Ok(format!(
                    "{} {key} -> {:.3}",
                    cmd.name(),
                    self.session.target(key)?
                ))
            }
            Op::SetSmoothing { key, value } => {
                let cmd = self.session.set_smoothing(key, *value)?;
                Ok(format!("{} {key} -> {:.2}", cmd.name(), value))
            }
            Op::Tick { n } => {
                self.tick(*n);
                Ok(format!("tick x{n}"))
            }
            Op::Settle => {
                let ticks = self.session.settle()?;
                Ok(format!("settled in {ticks} ticks"))
            }
            Op::ApplyPreset { name } => {
                let preset = self.load_preset(name)?;
                let cmd = self.session.apply_preset(&preset)?;
                Ok(format!("{} {}", cmd.name(), preset.name))
            }
            Op::SavePreset { name } => {
                let preset = self.session.capture_preset(name);
                self.save_preset(&preset)?;
                Ok(format!("preset saved: {name}"))
            }
            Op::Undo => match self.session.undo() {
                Some(cmd) => Ok(format!("undo {}", cmd.name())),
                None => Ok("nothing to undo".to_string()),
            },
            Op::Redo => match self.session.redo() {
                Some(cmd) => Ok(format!("redo {}", cmd.name())),
                None => Ok("nothing to redo".to_string()),
            },
            Op::ResetAll => {
                let cmd = self.session.reset_all()?;
                Ok(cmd.name().to_string())
            }
        }
    }

    /// Run a whole op script in order, returning the
    /// per-op result lines.
    ///
    /// # Errors
    /// The first failing op's error; ops before it stay
    /// applied (a script is a session, not a transaction).
    pub fn run_script(&mut self, ops: &[Op]) -> Result<Vec<String>, GaugeHostError> {
        let mut lines = Vec::with_capacity(ops.len());
        for op in ops {
            lines.push(self.apply_op(op)?);
        }
        Ok(lines)
    }

    // -- preview (view state only) ---------------------------------

    /// Preview one key's value (GUI value-slider drags).
    /// View state: the session is untouched until commit.
    pub fn set_preview_value(&mut self, key: &str, value: f32) {
        match &mut self.preview {
            Some(p) if p.key == key => p.value = Some(value),
            _ => {
                self.preview = Some(Preview {
                    key: key.to_string(),
                    value: Some(value),
                    smoothing: None,
                });
            }
        }
    }

    /// Preview one key's smoothing (GUI smoothing-slider
    /// drags). View state, like the value preview.
    pub fn set_preview_smoothing(&mut self, key: &str, value: f32) {
        match &mut self.preview {
            Some(p) if p.key == key => p.smoothing = Some(value),
            _ => {
                self.preview = Some(Preview {
                    key: key.to_string(),
                    value: None,
                    smoothing: Some(value),
                });
            }
        }
    }

    /// The key currently previewed, if any.
    #[must_use]
    pub fn preview_key(&self) -> Option<&str> {
        self.preview.as_ref().map(|p| p.key.as_str())
    }

    /// Commit the preview as commands (one per previewed
    /// aspect) and clear it — the GUI's slider release. A
    /// release with no preview is a no-op.
    ///
    /// # Errors
    /// The core's error if a commit's set refuses.
    pub fn commit_preview(&mut self) -> Result<Vec<String>, GaugeHostError> {
        let Some(preview) = self.preview.take() else {
            return Ok(Vec::new());
        };
        let mut lines = Vec::new();
        if let Some(value) = preview.value {
            lines.push(self.apply_op(&Op::Set {
                key: preview.key.clone(),
                value,
            })?);
        }
        if let Some(value) = preview.smoothing {
            lines.push(self.apply_op(&Op::SetSmoothing {
                key: preview.key.clone(),
                value,
            })?);
        }
        Ok(lines)
    }

    /// Drop the preview without committing.
    pub fn clear_preview(&mut self) {
        self.preview = None;
    }

    /// Advance time (the surfaces' tick; not an edit).
    pub fn tick(&mut self, n: u32) {
        for _ in 0..n {
            self.session.tick();
        }
    }

    // -- cards ------------------------------------------------------

    /// Card data for every panel channel, in panel order,
    /// with the preview folded into its key's IN value.
    #[must_use]
    pub fn cards(&self) -> Vec<CardData> {
        self.session
            .panel()
            .channels
            .iter()
            .map(|ch| {
                let mut target = self.session.target(&ch.name).unwrap_or(ch.neutral);
                let mut smoothing = self.session.smoothing_of(&ch.name).unwrap_or(0.0);
                if let Some(preview) = &self.preview {
                    if preview.key == ch.name {
                        if let Some(value) = preview.value {
                            target = value;
                        }
                        if let Some(value) = preview.smoothing {
                            smoothing = value;
                        }
                    }
                }
                CardData {
                    name: ch.name.clone(),
                    min: ch.min,
                    max: ch.max,
                    target,
                    current: self.session.current(&ch.name).unwrap_or(ch.neutral),
                    smoothing,
                    neutral: ch.neutral,
                }
            })
            .collect()
    }

    /// The stack as display lines, cursor marked: the
    /// stack viewer's text (the standard's inspectable
    /// artefact, rendered plainly).
    #[must_use]
    pub fn stack_text(&self) -> String {
        let cursor = self.session.cursor();
        let mut out = String::new();
        for (i, cmd) in self.session.stack().iter().enumerate() {
            let mark = if i < cursor { ">" } else { " " };
            out.push_str(&format!("{mark} #{i} {}\n", describe_command(cmd)));
        }
        if self.session.stack().is_empty() {
            out.push_str("(no edits yet)\n");
        }
        out
    }

    // -- presets on disk ---------------------------------------------

    fn preset_path(&self, name: &str) -> PathBuf {
        self.preset_dir.join(format!("{name}.preset.json"))
    }

    /// Names of the presets in the preset directory, in
    /// sorted order.
    ///
    /// # Errors
    /// [`GaugeHostError`] on a directory read failure
    /// (a missing directory reads as empty).
    pub fn preset_names(&self) -> Result<Vec<String>, GaugeHostError> {
        let mut names = Vec::new();
        match std::fs::read_dir(&self.preset_dir) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry.map_err(|e| GaugeHostError::Io(e.to_string()))?;
                    let file_name = entry.file_name().to_string_lossy().into_owned();
                    if let Some(name) = file_name.strip_suffix(".preset.json") {
                        names.push(name.to_string());
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(GaugeHostError::Io(e.to_string())),
        }
        names.sort();
        Ok(names)
    }

    /// Load and validate one preset from the directory.
    ///
    /// # Errors
    /// [`GaugeHostError`] when the file is missing or
    /// unreadable; the core's [`GaugeError`] when the
    /// document refuses validation.
    pub fn load_preset(&self, name: &str) -> Result<Preset, GaugeHostError> {
        let path = self.preset_path(name);
        let bytes = std::fs::read(&path)
            .map_err(|e| GaugeHostError::Io(format!("preset {}: {e}", path.display())))?;
        Ok(Preset::from_json(&bytes, self.session.panel())?)
    }

    /// Write one preset into the directory (creating it).
    ///
    /// # Errors
    /// [`GaugeHostError`] on a write failure.
    pub fn save_preset(&self, preset: &Preset) -> Result<(), GaugeHostError> {
        std::fs::create_dir_all(&self.preset_dir).map_err(|e| GaugeHostError::Io(e.to_string()))?;
        let bytes = preset.to_json()?;
        std::fs::write(self.preset_path(&preset.name), bytes)
            .map_err(|e| GaugeHostError::Io(e.to_string()))?;
        Ok(())
    }

    // -- rendering ----------------------------------------------------

    /// Morph weights by channel name: the session's
    /// current values, with the preview folded in.
    fn weights_by_name(&self) -> BTreeMap<String, f32> {
        let mut map: BTreeMap<String, f32> = self.session.facestate().into_iter().collect();
        if let Some(preview) = &self.preview {
            if let Some(value) = preview.value {
                map.insert(preview.key.clone(), value);
            }
        }
        map
    }

    fn draw_frame(&self) -> DrawFrame {
        let by_name = self.weights_by_name();
        let mesh_weights =
            self.model
                .meshes
                .iter()
                .map(|mesh| {
                    mesh.target_names
                        .iter()
                        .enumerate()
                        .map(|(i, name)| {
                            by_name.get(name).copied().unwrap_or_else(|| {
                                mesh.default_weights.get(i).copied().unwrap_or(0.0)
                            })
                        })
                        .collect::<Vec<f32>>()
                })
                .collect();
        DrawFrame {
            frame: 0,
            joint_matrices: self.joint_matrices.clone(),
            mesh_weights,
            visible_meshes: self.visible.clone(),
            include_set: false,
            toy_model: Mat4::IDENTITY,
        }
    }

    /// Render the current state through the Vulkan
    /// backend: `(rgba, width, height)`. The backend and
    /// packed scene are created once and reused.
    ///
    /// # Errors
    /// [`GaugeHostError`] on backend creation, upload, or
    /// render failure — an environmental shortfall is
    /// reported as such, never waived.
    pub fn render(&mut self) -> Result<(Vec<u8>, u32, u32), GaugeHostError> {
        if self.backend.is_none() {
            let mut backend =
                VulkanBackend::new().map_err(|e| GaugeHostError::Render(e.to_string()))?;
            self.backend_note = backend.describe();
            let eye = [
                self.head_world[0],
                self.head_world[1] + 0.02,
                self.head_world[2] + HEAD_CAMERA_DISTANCE,
            ];
            let view = view_matrix(eye, self.head_world, [0.0, 1.0, 0.0]);
            let scene = plate_rig_scene(view.inverse());
            let packed = pack_scene(&self.model, &scene);
            backend
                .upload_scene(&packed, GAUGE_WIDTH, GAUGE_HEIGHT)
                .map_err(|e| GaugeHostError::Render(e.to_string()))?;
            self.packed = Some(packed);
            self.backend = Some(backend);
        }
        let draw = self.draw_frame();
        let backend = self.backend.as_mut().expect("backend just created");
        let frame = backend
            .render_frame(&draw)
            .map_err(|e| GaugeHostError::Render(e.to_string()))?;
        Ok((frame.rgba, frame.width, frame.height))
    }

    /// Render a still to a PNG file; returns the file's
    /// SHA-256 and byte size. The TUI's render face and
    /// the gates' evidence both go through here.
    ///
    /// # Errors
    /// [`GaugeHostError`] on render or write failure.
    pub fn render_still(&mut self, path: &Path) -> Result<(String, usize), GaugeHostError> {
        let (rgba, width, height) = self.render()?;
        let image = Image {
            width,
            height,
            rgba,
        };
        write_png(path, &image).map_err(|e| GaugeHostError::Render(e.to_string()))?;
        let bytes = std::fs::read(path).map_err(|e| GaugeHostError::Io(e.to_string()))?;
        Ok((sha256_hex(&bytes), bytes.len()))
    }
}

/// One command as a stack-viewer line.
fn describe_command(cmd: &expression_gauge_core::Command) -> String {
    use expression_gauge_core::Command;
    match cmd {
        Command::SetKey { key, after, .. } => format!("set-key {key} -> {after:.3}"),
        Command::SetSmoothing { key, after, .. } => {
            format!("set-smoothing {key} -> {after:.2}")
        }
        Command::ApplyPreset { preset, after, .. } => {
            format!("apply-preset {preset} ({} keys)", after.len())
        }
        Command::ResetAll { before } => {
            format!("reset-all ({} keys were off neutral)", before.len())
        }
    }
}

/// Load a panel document from disk.
///
/// # Errors
/// [`GaugeError`] on a read failure (as `GAUGE-PANEL-FORMAT`)
/// or the core's validation failures.
pub fn load_panel_file(path: &Path) -> GaugeResult<Panel> {
    let bytes = std::fs::read(path).map_err(|e| {
        GaugeError::new(
            "GAUGE-PANEL-FORMAT",
            format!("panel {}: {e}", path.display()),
        )
    })?;
    Panel::from_json(&bytes)
}
