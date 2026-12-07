//! IK-pose seam gate (GAP-09; puppet-production finding F5, built
//! on the F4 measurement method).
//!
//! The parameter extremes sweep covers rotation / scale /
//! translate channels; it never drives an IK target to its
//! extremes, so a seam that only opens when an IK chain is posed
//! hard had no mechanical gate behind it (the Pell raise-peak
//! seam was inspected by eye-of-lane only). This module is that
//! gate, generalised from the Pell finished harness's inline
//! version into the crate's proof/gate surface so any puppet
//! with a vec2 IK-target parameter can be gated the same way.
//!
//! Method (F4, as cured in the Pell production): a seam is a
//! named canvas-space window over the junction of two part
//! partners. Each window is measured in the seam's own moving
//! frame — the window is shifted by the mean displacement of
//! the two partners' world-vertex centroids between the bind
//! evaluation and the posed evaluation — because rigid carry of
//! both partners is not seam separation. The gate statistic is
//! the posed window's opaque-pixel count (alpha > 0) as a ratio
//! of the bind window's count.
//!
//! Tolerance: [`IK_SEAM_MIN_RATIO`] = 0.5 is the threshold of
//! record from the F4/F5 method — the extremes sweep and the
//! Pell IK gate both require every seam window to keep at least
//! 50% of its bind opaque count. It is a stated constant of the
//! method, not a per-call invention; callers may pass a stricter
//! threshold explicitly, and the report records the threshold
//! actually used. (Pell finished-class observed worst case:
//! 0.859 at the raise peak, against this 0.5 floor.)
//!
//! Refusals are typed (`TRG-SEAM-*`): an unknown target
//! parameter, a non-vec2 parameter, an unknown partner node, a
//! non-finite target, an empty pose/window list, a malformed
//! window, or a window with zero bind coverage (nothing to
//! measure — a gate that cannot fail is refused, not passed).

use crate::error::RigError;
use crate::eval::Evaluator;
use crate::math::Vec2;
use crate::model::Puppet;
use crate::render::{Canvas, render_frame};

/// The F4/F5 seam floor of record: every seam window, at every
/// IK-extreme pose, must keep at least this fraction of its bind
/// opaque-pixel count.
pub const IK_SEAM_MIN_RATIO: f32 = 0.5;

/// Hard bound on poses per gate run (bounded work).
pub const MAX_IK_SEAM_POSES: usize = 64;

/// Hard bound on seam windows per gate run (bounded work).
pub const MAX_IK_SEAM_WINDOWS: usize = 64;

/// Gate-run configuration: the render surface and the ratio
/// floor the cells are judged against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IkSeamGateConfig {
    /// Canvas width in pixels.
    pub width: usize,
    /// Canvas height in pixels.
    pub height: usize,
    /// Render scale (model units to pixels).
    pub scale: f32,
    /// Minimum opaque ratio of bind a cell must keep.
    pub min_ratio: f32,
}

impl IkSeamGateConfig {
    /// A config for the given render surface, judged at the
    /// F4/F5 floor of record ([`IK_SEAM_MIN_RATIO`]).
    pub fn new(width: usize, height: usize, scale: f32) -> IkSeamGateConfig {
        IkSeamGateConfig {
            width,
            height,
            scale,
            min_ratio: IK_SEAM_MIN_RATIO,
        }
    }
}

/// One IK-target pose: a name and the vec2 target value, in the
/// same model-space units the IK constraint consumes.
#[derive(Debug, Clone, PartialEq)]
pub struct IkTargetPose {
    /// Pose name, carried into every report row.
    pub name: String,
    /// The IK target value for this pose.
    pub target: Vec2,
}

/// One seam window: a canvas-space rectangle over the junction
/// of two partner parts, in bind-frame pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct IkSeamWindow {
    /// Window name (e.g. `elbow_L`), carried into report rows
    /// and failure names.
    pub name: String,
    /// First partner part's node name.
    pub partner_a: String,
    /// Second partner part's node name.
    pub partner_b: String,
    /// Canvas-space rectangle `[x0, y0, x1, y1)` at bind.
    pub rect: [i32; 4],
}

/// One measured (pose, window) cell of the gate.
#[derive(Debug, Clone, PartialEq)]
pub struct IkSeamRow {
    /// Pose name.
    pub pose: String,
    /// Window name.
    pub window: String,
    /// Opaque pixels in the window at bind.
    pub bind_opaque: usize,
    /// Opaque pixels in the shifted window at the pose.
    pub pose_opaque: usize,
    /// `pose_opaque / bind_opaque`.
    pub ratio_of_bind: f32,
    /// The moving-frame window shift applied, in pixels.
    pub window_shift: [i32; 2],
    /// Whether this cell met the threshold.
    pub pass: bool,
}

/// The gate's verdict over all (pose, window) cells.
#[derive(Debug, Clone, PartialEq)]
pub struct IkSeamReport {
    /// The IK target parameter the poses drove.
    pub param: String,
    /// The threshold the cells were judged against.
    pub min_ratio: f32,
    /// Every measured cell, in pose-then-window order.
    pub rows: Vec<IkSeamRow>,
    /// Named failures: one `"<window> @ <pose>: ratio <r> < <min>"`
    /// string per failing cell, so a failing seam is named, never
    /// just counted.
    pub failures: Vec<String>,
    /// True iff every cell passed.
    pub pass: bool,
}

/// Count opaque (alpha > 0) pixels of `canvas` inside the
/// canvas-space rectangle `[x0, y0, x1, y1)`, clipped to the
/// canvas. The F4 measurement primitive, shared with the gate.
pub fn window_opaque(canvas: &Canvas, rect: [i32; 4]) -> usize {
    let x0 = rect[0].max(0);
    let y0 = rect[1].max(0);
    let x1 = rect[2].min(canvas.width as i32);
    let y1 = rect[3].min(canvas.height as i32);
    let mut n = 0usize;
    if x1 <= x0 || y1 <= y0 {
        return 0;
    }
    for y in y0..y1 {
        for x in x0..x1 {
            if canvas.pixels[((y as usize * canvas.width + x as usize) * 4) + 3] > 0 {
                n += 1;
            }
        }
    }
    n
}

/// Mean world-vertex position of a node under `ev`, or a typed
/// refusal when the node has no vertices to average.
fn centroid(ev: &Evaluator, node: usize, name: &str) -> Result<Vec2, RigError> {
    let vs = ev.world_vertices(node);
    if vs.is_empty() {
        return Err(RigError::new(
            "TRG-SEAM-004",
            format!("seam partner '{name}' has no world vertices to centroid"),
        ));
    }
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    for v in &vs {
        sx += v.x;
        sy += v.y;
    }
    let n = vs.len() as f32;
    Ok(Vec2::new(sx / n, sy / n))
}

/// Evaluate one frame: every parameter at its default, except
/// `param_index` when a target is given; `dt = 0` (the Pell
/// harness's constant-pose evaluation — constraints are a pure
/// function of the frame's inputs, so one frame is the pose).
fn evaluate_pose(model: &Puppet, param_index: Option<usize>, target: Option<Vec2>) -> Evaluator {
    let mut ev = Evaluator::new(model.clone());
    ev.begin_frame();
    for (i, p) in model.params.iter().enumerate() {
        ev.set_param_index(i, p.defaults);
    }
    if let (Some(idx), Some(t)) = (param_index, target) {
        ev.set_param_index(idx, t);
    }
    ev.end_frame(0.0);
    ev
}

/// Run the IK-extremes seam gate over `model`.
///
/// For each pose in `poses`, a fresh evaluator drives the vec2
/// parameter `param` to the pose's target (all other parameters
/// at defaults), the frame is rendered at `width` x `height` /
/// `scale`, and every window in `windows` is measured in its
/// moving frame against the bind render (all parameters at
/// defaults). A cell passes iff its opaque ratio is at least
/// `min_ratio`; the report passes iff every cell passes.
pub fn ik_seam_gate(
    model: &Puppet,
    param: &str,
    poses: &[IkTargetPose],
    windows: &[IkSeamWindow],
    config: IkSeamGateConfig,
) -> Result<IkSeamReport, RigError> {
    let (width, height, scale, min_ratio) = (
        config.width,
        config.height,
        config.scale,
        config.min_ratio,
    );
    if poses.is_empty() || poses.len() > MAX_IK_SEAM_POSES {
        return Err(RigError::new(
            "TRG-SEAM-005",
            format!("pose count {} outside 1..={MAX_IK_SEAM_POSES}", poses.len()),
        ));
    }
    if windows.is_empty() || windows.len() > MAX_IK_SEAM_WINDOWS {
        return Err(RigError::new(
            "TRG-SEAM-005",
            format!(
                "window count {} outside 1..={MAX_IK_SEAM_WINDOWS}",
                windows.len()
            ),
        ));
    }
    if !(0.0..=1.0).contains(&min_ratio) || !min_ratio.is_finite() {
        return Err(RigError::new(
            "TRG-SEAM-005",
            format!("min_ratio {min_ratio} outside [0, 1]"),
        ));
    }
    let Some(param_index) = model.param_index(param) else {
        return Err(RigError::new(
            "TRG-SEAM-001",
            format!("IK seam gate: unknown target parameter '{param}'"),
        ));
    };
    if !model.params[param_index].is_vec2 {
        return Err(RigError::new(
            "TRG-SEAM-002",
            format!("IK seam gate: parameter '{param}' is not a vec2 IK target"),
        ));
    }
    for pose in poses {
        if !pose.target.x.is_finite() || !pose.target.y.is_finite() {
            return Err(RigError::new(
                "TRG-SEAM-003",
                format!(
                    "IK seam gate: pose '{}' has a non-finite target {:?}",
                    pose.name, pose.target
                ),
            ));
        }
    }
    // Resolve partners and validate windows before any render.
    let mut partner_idx: Vec<(usize, usize)> = Vec::with_capacity(windows.len());
    for w in windows {
        if w.rect[2] <= w.rect[0] || w.rect[3] <= w.rect[1] {
            return Err(RigError::new(
                "TRG-SEAM-005",
                format!(
                    "IK seam gate: window '{}' has a malformed rect {:?}",
                    w.name, w.rect
                ),
            ));
        }
        let a = model.node_index(&w.partner_a).ok_or_else(|| {
            RigError::new(
                "TRG-SEAM-004",
                format!(
                    "IK seam gate: window '{}' partner '{}' is not a node",
                    w.name, w.partner_a
                ),
            )
        })?;
        let b = model.node_index(&w.partner_b).ok_or_else(|| {
            RigError::new(
                "TRG-SEAM-004",
                format!(
                    "IK seam gate: window '{}' partner '{}' is not a node",
                    w.name, w.partner_b
                ),
            )
        })?;
        partner_idx.push((a, b));
    }

    let bind_ev = evaluate_pose(model, None, None);
    let bind_canvas = render_frame(&bind_ev, width, height, scale);
    let mut bind_counts: Vec<usize> = Vec::with_capacity(windows.len());
    let mut bind_centroids: Vec<(Vec2, Vec2)> = Vec::with_capacity(windows.len());
    for (w, &(a, b)) in windows.iter().zip(&partner_idx) {
        let n = window_opaque(&bind_canvas, w.rect);
        if n == 0 {
            return Err(RigError::new(
                "TRG-SEAM-006",
                format!(
                    "IK seam gate: window '{}' covers 0 opaque pixels at bind — nothing to measure",
                    w.name
                ),
            ));
        }
        bind_counts.push(n);
        bind_centroids.push((
            centroid(&bind_ev, a, &w.partner_a)?,
            centroid(&bind_ev, b, &w.partner_b)?,
        ));
    }

    let mut rows: Vec<IkSeamRow> = Vec::with_capacity(poses.len() * windows.len());
    let mut failures: Vec<String> = Vec::new();
    for pose in poses {
        let ev = evaluate_pose(model, Some(param_index), Some(pose.target));
        let canvas = render_frame(&ev, width, height, scale);
        for (wi, w) in windows.iter().enumerate() {
            let (a, b) = partner_idx[wi];
            let (bax, bay) = bind_centroids[wi];
            let ca = centroid(&ev, a, &w.partner_a)?;
            let cb = centroid(&ev, b, &w.partner_b)?;
            let dx = (((ca.x - bax.x) + (cb.x - bay.x)) / 2.0).round() as i32;
            let dy = (((ca.y - bax.y) + (cb.y - bay.y)) / 2.0).round() as i32;
            let shifted = [
                w.rect[0] + dx,
                w.rect[1] + dy,
                w.rect[2] + dx,
                w.rect[3] + dy,
            ];
            let n = window_opaque(&canvas, shifted);
            let ratio = n as f32 / bind_counts[wi] as f32;
            let pass = ratio >= min_ratio;
            if !pass {
                failures.push(format!(
                    "{} @ {}: ratio {:.3} < {:.3}",
                    w.name, pose.name, ratio, min_ratio
                ));
            }
            rows.push(IkSeamRow {
                pose: pose.name.clone(),
                window: w.name.clone(),
                bind_opaque: bind_counts[wi],
                pose_opaque: n,
                ratio_of_bind: ratio,
                window_shift: [dx, dy],
                pass,
            });
        }
    }
    Ok(IkSeamReport {
        param: param.to_owned(),
        min_ratio,
        pass: failures.is_empty(),
        rows,
        failures,
    })
}
