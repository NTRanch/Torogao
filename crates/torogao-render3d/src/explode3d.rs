//! exploded-view/1: staged exploded-view choreography
//! for scene-3d/1 assemblies — the clean-room estate
//! form of the exploded-view method (part separation
//! along authored axes as a presentation primitive;
//! study of record: `motion-links-eval-20261215`,
//! open-3d-skills section, disposition ADAPT).
//!
//! One JSON document names, per scene piece, the
//! offset that piece travels to at full explosion,
//! the stage it moves in, an optional per-part
//! stagger, and the easing that shapes its motion.
//! The document is data end to end: it is the
//! by-hand authoring surface (write the JSON, like
//! scene-3d/1) and the code surface computes exactly
//! what the data says — no hidden state, no clock,
//! no randomness. Evaluation is a pure function of
//! the document, the scene's part table (piece id +
//! home position), and the global parameter `t`
//! (0 = assembled, 1 = fully exploded), so a sampled
//! timeline is a frozen spec in the D-1397 sense:
//! the same inputs produce byte-identical frames on
//! every run.
//!
//! Stage windows: the distinct stage values, ranked
//! ascending, partition `t`. With `n` stages and
//! overlap `o` (document field `stage_overlap`,
//! default 0.5), the window width is
//! `w = 1 / ((n - 1) * (1 - o) + 1)` and stage `i`
//! starts at `i * w * (1 - o)` — at the default
//! overlap each stage starts when the previous one
//! is half done, so outer parts lead and inner parts
//! follow, the way a teardown proceeds. A part's
//! local progress is `(t - start - stagger) / w`
//! clamped to `[0, 1]`, shaped by its easing; its
//! position is `home + offset * k`. Endpoints are
//! exact by construction: at `t = 0` every part sits
//! at its home position bit-for-bit, and at `t = 1`
//! at `home + offset` bit-for-bit.
//!
//! The loader validates fail-closed (the scene-3d/1
//! idiom: `deny_unknown_fields`, every violation a
//! typed error naming the part or field, never a
//! default and never a panic). Evaluation refuses
//! both directions of coverage mismatch: a
//! choreography entry naming a node that is not a
//! scene piece, and a scene piece with no
//! choreography entry — an unlisted part is
//! reported by name, never silently left assembled
//! or exploded.
//!
//! Scope, stated plainly: this module is the
//! choreography (offsets, sequencing, easing). The
//! study source's material tricks (x-ray shells,
//! section cuts) and its screen-space labels are
//! presentation state, not choreography, and are
//! not carried here.
//!
//! Worked example (the shape of the data):
//!
//! ```json
//! {
//!   "format": "exploded-view/1",
//!   "choreography_id": "motor-teardown",
//!   "duration_s": 4.0,
//!   "parts": [
//!     {"node": "housing", "offset": [0.0, 0.32, 0.0], "stage": 0},
//!     {"node": "rotor", "offset": [0.42, 0.0, 0.0], "stage": 2}
//!   ]
//! }
//! ```

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::error::RenderError;

/// The document format this loader accepts.
pub const EXPLODED_VIEW_FORMAT: &str = "exploded-view/1";

/// Longest timeline a document may declare, seconds.
const DURATION_S_MAX: f64 = 3_600.0;
/// Most parts one choreography may name.
const PARTS_MAX: usize = 4_096;
/// Highest frame rate [`ExplodeChoreography::sample`]
/// accepts.
const FPS_MAX: u32 = 960;
/// Most frames one sampled timeline may hold.
const FRAMES_MAX: u64 = 100_001;
/// Rounding slack on the stagger-window check (the
/// endpoints themselves are exact by construction;
/// this only keeps f64 noise in authored sums from
/// refusing a document whose windows end at 1).
const WINDOW_EPS: f64 = 1e-9;

fn doc_err(detail: impl std::fmt::Display) -> RenderError {
    RenderError::Document(format!("exploded-view: {detail}"))
}

fn finite3(v: [f64; 3]) -> bool {
    v.iter().all(|c| c.is_finite())
}

// ----------------------------------------------------------------
// Easing references.

/// A named easing: the shape of one part's motion
/// across its stage window. Documents refer to
/// easings by these names; an unknown name is a
/// typed refusal at load, never a silent fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Easing {
    /// `k = u`.
    Linear,
    /// `k = u^2 * (3 - 2u)` — the default.
    Smoothstep,
    /// Cubic ease-in-out: slow at both ends.
    EaseInOut,
    /// Cubic ease-out: fast start, settling end.
    EaseOut,
}

impl Easing {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "linear" => Some(Self::Linear),
            "smoothstep" => Some(Self::Smoothstep),
            "ease_in_out" => Some(Self::EaseInOut),
            "ease_out" => Some(Self::EaseOut),
            _ => None,
        }
    }

    /// Shape a clamped local progress `u` in
    /// `[0, 1]`. Every easing maps 0 to exactly 0
    /// and 1 to exactly 1.
    pub fn apply(self, u: f64) -> f64 {
        debug_assert!((0.0..=1.0).contains(&u));
        match self {
            Self::Linear => u,
            Self::Smoothstep => u * u * (3.0 - 2.0 * u),
            Self::EaseInOut => {
                if u < 0.5 {
                    4.0 * u * u * u
                } else {
                    let v = -2.0 * u + 2.0;
                    1.0 - v * v * v / 2.0
                }
            }
            Self::EaseOut => {
                let v = 1.0 - u;
                1.0 - v * v * v
            }
        }
    }
}

// ----------------------------------------------------------------
// Document schema (all structs deny unknown fields).

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChoreographyDoc {
    format: String,
    choreography_id: String,
    duration_s: f64,
    stage_overlap: Option<f64>,
    parts: Vec<PartSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartSpec {
    node: String,
    offset: [f64; 3],
    stage: Option<u32>,
    easing: Option<String>,
    stagger: Option<f64>,
}

// ----------------------------------------------------------------
// Loaded forms.

/// One part's choreography, in document order.
#[derive(Debug, Clone, PartialEq)]
pub struct ExplodePart {
    /// The scene-3d/1 node id this entry moves.
    pub node: String,
    /// The offset at full explosion, in the node's
    /// parent space (metres, glTF space as
    /// scene-3d/1).
    pub offset: [f64; 3],
    /// The stage this part moves in; lower stages
    /// move first.
    pub stage: u32,
    /// The easing shaping this part's motion.
    pub easing: Easing,
    /// Extra delay, in global-`t` units, added to
    /// this part's stage-window start.
    pub stagger: f64,
}

/// One part's evaluated placement at one instant.
#[derive(Debug, Clone, PartialEq)]
pub struct PartPose {
    /// The scene-3d/1 node id.
    pub node: String,
    /// The node's local position at this instant:
    /// home plus the shaped fraction of its offset.
    pub position: [f64; 3],
}

/// One frame of a sampled timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ExplodeFrame {
    /// Frame index, from 0.
    pub frame: u32,
    /// The global parameter at this frame, in
    /// `[0, 1]`; frame 0 is exactly 0 and the last
    /// frame exactly 1.
    pub t: f64,
    /// Every part's placement, in document order.
    pub poses: Vec<PartPose>,
}

/// A loaded exploded-view/1 choreography: the
/// document's parts plus the stage-window geometry
/// derived from them at load.
#[derive(Debug, Clone, PartialEq)]
pub struct ExplodeChoreography {
    choreography_id: String,
    duration_s: f64,
    stage_overlap: f64,
    parts: Vec<ExplodePart>,
    /// Distinct stage values, ascending.
    stages: Vec<u32>,
    /// The stage-window width in `t` units.
    window: f64,
}

impl ExplodeChoreography {
    /// Load and validate a choreography document.
    pub fn from_json(bytes: &[u8]) -> Result<Self, RenderError> {
        let doc: ChoreographyDoc = serde_json::from_slice(bytes)
            .map_err(|e| doc_err(format!("document does not parse: {e}")))?;
        if doc.format != EXPLODED_VIEW_FORMAT {
            return Err(doc_err(format!(
                "format is {:?}, expected {EXPLODED_VIEW_FORMAT:?}",
                doc.format
            )));
        }
        if doc.choreography_id.is_empty() {
            return Err(doc_err("choreography_id is empty"));
        }
        if !doc.duration_s.is_finite() || doc.duration_s <= 0.0 || doc.duration_s > DURATION_S_MAX {
            return Err(doc_err(format!(
                "duration_s {} is outside (0, {DURATION_S_MAX}]",
                doc.duration_s
            )));
        }
        let stage_overlap = doc.stage_overlap.unwrap_or(0.5);
        if !stage_overlap.is_finite() || !(0.0..1.0).contains(&stage_overlap) {
            return Err(doc_err(format!(
                "stage_overlap {stage_overlap} is outside [0, 1)"
            )));
        }
        if doc.parts.is_empty() {
            return Err(doc_err(
                "parts is empty: a choreography names at least one part",
            ));
        }
        if doc.parts.len() > PARTS_MAX {
            return Err(doc_err(format!(
                "parts names {} entries, over the {PARTS_MAX} bound",
                doc.parts.len()
            )));
        }
        let mut parts: Vec<ExplodePart> = Vec::with_capacity(doc.parts.len());
        let mut seen: BTreeMap<&str, ()> = BTreeMap::new();
        for spec in &doc.parts {
            if spec.node.is_empty() {
                return Err(doc_err("a part's node id is empty"));
            }
            if seen.insert(spec.node.as_str(), ()).is_some() {
                return Err(doc_err(format!(
                    "node {:?} is named by two choreography entries",
                    spec.node
                )));
            }
            if !finite3(spec.offset) {
                return Err(doc_err(format!(
                    "part {:?}: offset is not finite",
                    spec.node
                )));
            }
            let easing = match &spec.easing {
                None => Easing::Smoothstep,
                Some(name) => Easing::from_name(name).ok_or_else(|| {
                    doc_err(format!(
                        "part {:?}: unknown easing {name:?} (linear, smoothstep, \
                         ease_in_out, ease_out)",
                        spec.node
                    ))
                })?,
            };
            let stagger = spec.stagger.unwrap_or(0.0);
            if !stagger.is_finite() || stagger < 0.0 {
                return Err(doc_err(format!(
                    "part {:?}: stagger {stagger} is not a finite non-negative delay",
                    spec.node
                )));
            }
            parts.push(ExplodePart {
                node: spec.node.clone(),
                offset: spec.offset,
                stage: spec.stage.unwrap_or(0),
                easing,
                stagger,
            });
        }
        let mut stages: Vec<u32> = parts.iter().map(|p| p.stage).collect();
        stages.sort_unstable();
        stages.dedup();
        let window = stage_window(stages.len(), stage_overlap);
        // A part whose window ends past t = 1 could
        // never reach its declared offset: refuse at
        // load, naming the part.
        for part in &parts {
            let (start, _) = stage_span(&stages, window, stage_overlap, part.stage);
            if start + part.stagger + window > 1.0 + WINDOW_EPS {
                return Err(doc_err(format!(
                    "part {:?}: stage window start {start} + stagger {} + window {window} \
                     runs past t = 1; the part could never reach its offset",
                    part.node, part.stagger
                )));
            }
        }
        Ok(Self {
            choreography_id: doc.choreography_id,
            duration_s: doc.duration_s,
            stage_overlap,
            parts,
            stages,
            window,
        })
    }

    /// The document's id.
    pub fn choreography_id(&self) -> &str {
        &self.choreography_id
    }

    /// The declared timeline length, seconds.
    pub fn duration_s(&self) -> f64 {
        self.duration_s
    }

    /// The parts, in document order.
    pub fn parts(&self) -> &[ExplodePart] {
        &self.parts
    }

    /// Each stage's window: `(stage, start, width)`
    /// in ascending stage order — the authoring
    /// surface's view of the sequencing.
    pub fn stage_windows(&self) -> Vec<(u32, f64, f64)> {
        self.stages
            .iter()
            .map(|&stage| {
                let (start, width) =
                    stage_span(&self.stages, self.window, self.stage_overlap, stage);
                (stage, start, width)
            })
            .collect()
    }

    /// Evaluate every part's placement at global
    /// parameter `t` (clamped to `[0, 1]`).
    ///
    /// `parts` is the scene's part table — piece id
    /// and home (local) position, as
    /// [`parts_from_scene3d_json`] extracts from a
    /// scene-3d/1 document. Coverage is exact in
    /// both directions: a choreography entry naming
    /// no scene piece, or a scene piece with no
    /// choreography entry, is a typed refusal
    /// naming it.
    pub fn evaluate(
        &self,
        parts: &[(String, [f64; 3])],
        t: f64,
    ) -> Result<Vec<PartPose>, RenderError> {
        if !t.is_finite() {
            return Err(doc_err(format!("t {t} is not finite")));
        }
        let homes = part_table(parts)?;
        for part in &self.parts {
            if !homes.contains_key(part.node.as_str()) {
                return Err(doc_err(format!(
                    "choreography names node {:?}, which is not a piece of the scene",
                    part.node
                )));
            }
        }
        for id in homes.keys() {
            if !self.parts.iter().any(|p| p.node == *id) {
                return Err(doc_err(format!(
                    "scene piece {id:?} has no choreography entry: refusing to guess \
                     whether it stays assembled or explodes"
                )));
            }
        }
        let t = t.clamp(0.0, 1.0);
        let mut poses = Vec::with_capacity(self.parts.len());
        for part in &self.parts {
            let home = homes[part.node.as_str()];
            // Endpoints exact by construction: every
            // window has completed by t = 1 (checked
            // at load), so the shaped fraction is 0
            // at t = 0 and 1 at t = 1 regardless of
            // f64 noise in the window sums.
            let k = if t <= 0.0 {
                0.0
            } else if t >= 1.0 {
                1.0
            } else {
                let (start, width) =
                    stage_span(&self.stages, self.window, self.stage_overlap, part.stage);
                let u = ((t - start - part.stagger) / width).clamp(0.0, 1.0);
                part.easing.apply(u)
            };
            poses.push(PartPose {
                node: part.node.clone(),
                position: [
                    home[0] + part.offset[0] * k,
                    home[1] + part.offset[1] * k,
                    home[2] + part.offset[2] * k,
                ],
            });
        }
        Ok(poses)
    }

    /// Sample the timeline at `fps` frames per
    /// second over the declared duration: frame 0
    /// at `t = 0`, the last frame at `t = 1`, the
    /// frozen-spec form of the choreography.
    pub fn sample(
        &self,
        parts: &[(String, [f64; 3])],
        fps: u32,
    ) -> Result<Vec<ExplodeFrame>, RenderError> {
        if fps == 0 || fps > FPS_MAX {
            return Err(doc_err(format!("fps {fps} is outside 1..={FPS_MAX}")));
        }
        let spans = self.duration_s * f64::from(fps);
        let frame_count = (spans.floor() as u64)
            .checked_add(1)
            .ok_or_else(|| doc_err("duration_s * fps overflows the frame count"))?;
        if frame_count < 2 {
            return Err(doc_err(format!(
                "duration_s {} at {fps} fps spans {spans} frames: a timeline needs \
                 at least one full frame step",
                self.duration_s
            )));
        }
        if frame_count > FRAMES_MAX {
            return Err(doc_err(format!(
                "duration_s {} at {fps} fps yields {frame_count} frames, over the \
                 {FRAMES_MAX} bound",
                self.duration_s
            )));
        }
        let last = (frame_count - 1) as f64;
        let mut frames = Vec::with_capacity(frame_count as usize);
        for i in 0..frame_count {
            let t = i as f64 / last;
            frames.push(ExplodeFrame {
                frame: u32::try_from(i).map_err(|_| doc_err("frame index overflows u32"))?,
                t,
                poses: self.evaluate(parts, t)?,
            });
        }
        Ok(frames)
    }
}

/// The stage-window width for `n` stages at the
/// given overlap: the last stage ends exactly at
/// `t = 1`.
fn stage_window(n: usize, overlap: f64) -> f64 {
    if n <= 1 {
        1.0
    } else {
        1.0 / ((n as f64 - 1.0) * (1.0 - overlap) + 1.0)
    }
}

/// One stage's `(start, width)`: stage at rank `i`
/// starts at `i * width * (1 - overlap)`.
fn stage_span(stages: &[u32], window: f64, overlap: f64, stage: u32) -> (f64, f64) {
    let rank = stages.iter().position(|&s| s == stage).unwrap_or(0);
    if stages.len() <= 1 {
        (0.0, window)
    } else {
        (rank as f64 * window * (1.0 - overlap), window)
    }
}

/// Validate a scene part table: unique ids, finite
/// homes. Returns the id -> home map.
fn part_table(parts: &[(String, [f64; 3])]) -> Result<BTreeMap<&str, [f64; 3]>, RenderError> {
    let mut homes: BTreeMap<&str, [f64; 3]> = BTreeMap::new();
    for (id, home) in parts {
        if !finite3(*home) {
            return Err(doc_err(format!(
                "scene piece {id:?}: home position is not finite"
            )));
        }
        if homes.insert(id.as_str(), *home).is_some() {
            return Err(doc_err(format!(
                "scene piece {id:?} appears twice in the part table"
            )));
        }
    }
    Ok(homes)
}

// ----------------------------------------------------------------
// The scene bridge: extract the part table from a
// scene-3d/1 document. This reads only id / kind /
// position; the scene3d loader remains the contract
// for the document as a whole.

#[derive(Deserialize)]
struct SceneExtractDoc {
    format: String,
    nodes: Vec<SceneNodeExtract>,
}

#[derive(Deserialize)]
struct SceneNodeExtract {
    id: String,
    kind: String,
    position: Option<[f64; 3]>,
}

/// Extract the explodable part table — every
/// `piece` node's id and home (local) position, in
/// document order — from a scene-3d/1 document.
pub fn parts_from_scene3d_json(bytes: &[u8]) -> Result<Vec<(String, [f64; 3])>, RenderError> {
    let doc: SceneExtractDoc = serde_json::from_slice(bytes)
        .map_err(|e| doc_err(format!("scene document does not parse: {e}")))?;
    if doc.format != crate::scene3d::SCENE3D_FORMAT {
        return Err(doc_err(format!(
            "scene format is {:?}, expected {:?}",
            doc.format,
            crate::scene3d::SCENE3D_FORMAT
        )));
    }
    let mut seen: BTreeMap<&str, ()> = BTreeMap::new();
    let mut parts = Vec::new();
    for node in &doc.nodes {
        if seen.insert(node.id.as_str(), ()).is_some() {
            return Err(doc_err(format!("scene node {:?} appears twice", node.id)));
        }
        if node.kind != "piece" {
            continue;
        }
        let home = node.position.unwrap_or([0.0; 3]);
        if !finite3(home) {
            return Err(doc_err(format!(
                "scene piece {:?}: position is not finite",
                node.id
            )));
        }
        parts.push((node.id.clone(), home));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"{
        "format": "exploded-view/1",
        "choreography_id": "motor-teardown",
        "duration_s": 4.0,
        "parts": [
            {"node": "housing", "offset": [0.0, 0.32, 0.0], "stage": 0},
            {"node": "end_cap", "offset": [0.55, 0.0, 0.0], "stage": 1, "easing": "linear"},
            {"node": "stator", "offset": [-0.42, 0.0, 0.0], "stage": 1,
             "stagger": 0.1, "easing": "ease_out"},
            {"node": "rotor", "offset": [0.42, 0.0, 0.0], "stage": 2}
        ]
    }"#;

    fn homes() -> Vec<(String, [f64; 3])> {
        vec![
            ("housing".to_string(), [0.0, 0.5, 0.0]),
            ("end_cap".to_string(), [0.3, 0.5, 0.0]),
            ("stator".to_string(), [0.0, 0.5, 0.0]),
            ("rotor".to_string(), [0.0, 0.5, 0.0]),
        ]
    }

    fn load() -> ExplodeChoreography {
        ExplodeChoreography::from_json(DOC.as_bytes()).expect("fixture document loads")
    }

    fn pose(poses: &[PartPose], node: &str) -> [f64; 3] {
        poses
            .iter()
            .find(|p| p.node == node)
            .expect("part is posed")
            .position
    }

    // ------------------------------------------------
    // Validation half.

    #[test]
    fn endpoints_are_bit_exact() {
        let choreo = load();
        let parts = homes();
        let assembled = choreo.evaluate(&parts, 0.0).expect("t=0 evaluates");
        for (id, home) in &parts {
            assert_eq!(pose(&assembled, id), *home, "t=0 leaves {id} at home");
        }
        let exploded = choreo.evaluate(&parts, 1.0).expect("t=1 evaluates");
        for part in choreo.parts() {
            let home = parts
                .iter()
                .find(|(id, _)| *id == part.node)
                .expect("home exists")
                .1;
            let want = [
                home[0] + part.offset[0],
                home[1] + part.offset[1],
                home[2] + part.offset[2],
            ];
            assert_eq!(
                pose(&exploded, &part.node),
                want,
                "t=1 puts {} at home + offset",
                part.node
            );
        }
    }

    #[test]
    fn twin_evaluation_is_byte_identical() {
        let choreo = load();
        let parts = homes();
        let a = choreo.sample(&parts, 30).expect("samples");
        let b = choreo.sample(&parts, 30).expect("samples again");
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        let ja = serde_json::to_string(
            &a.iter()
                .map(|f| format!("{:?}", f.poses))
                .collect::<Vec<_>>(),
        )
        .expect("serializes");
        let jb = serde_json::to_string(
            &b.iter()
                .map(|f| format!("{:?}", f.poses))
                .collect::<Vec<_>>(),
        )
        .expect("serializes");
        assert_eq!(ja, jb);
    }

    #[test]
    fn stage_windows_match_the_overlap_math() {
        let choreo = load();
        // 3 stages, overlap 0.5: w = 1 / (2 * 0.5 + 1)
        // = 0.5; starts at 0, 0.25, 0.5.
        assert_eq!(
            choreo.stage_windows(),
            vec![(0, 0.0, 0.5), (1, 0.25, 0.5), (2, 0.5, 0.5)]
        );
    }

    #[test]
    fn mid_motion_follows_stage_order() {
        let choreo = load();
        let parts = homes();
        let poses = choreo.evaluate(&parts, 0.5).expect("t=0.5 evaluates");
        // Stage 0 has completed its window (u = 1).
        assert_eq!(pose(&poses, "housing"), [0.0, 0.5 + 0.32, 0.0]);
        // Stage 1, linear, u = (0.5 - 0.25) / 0.5 = 0.5.
        assert_eq!(pose(&poses, "end_cap"), [0.3 + 0.55 * 0.5, 0.5, 0.0]);
        // Stage 2 has not started (u = 0).
        assert_eq!(pose(&poses, "rotor"), [0.0, 0.5, 0.0]);
    }

    #[test]
    fn stagger_delays_within_the_window() {
        let choreo = load();
        let parts = homes();
        // Stator: stage 1 start 0.25 + stagger 0.1 =
        // 0.35; at t = 0.35 it has not moved.
        let poses = choreo.evaluate(&parts, 0.35).expect("t=0.35 evaluates");
        assert_eq!(pose(&poses, "stator"), [0.0, 0.5, 0.0]);
        // At t = 0.6: u = (0.6 - 0.35) / 0.5 = 0.5,
        // ease_out(0.5) = 0.875.
        let poses = choreo.evaluate(&parts, 0.6).expect("t=0.6 evaluates");
        assert_eq!(pose(&poses, "stator"), [-0.42 * 0.875, 0.5, 0.0]);
    }

    #[test]
    fn easing_endpoints_and_midpoints() {
        for easing in [
            Easing::Linear,
            Easing::Smoothstep,
            Easing::EaseInOut,
            Easing::EaseOut,
        ] {
            assert_eq!(easing.apply(0.0), 0.0);
            assert_eq!(easing.apply(1.0), 1.0);
        }
        assert_eq!(Easing::Linear.apply(0.3), 0.3);
        assert_eq!(Easing::Smoothstep.apply(0.5), 0.5);
        assert_eq!(Easing::EaseInOut.apply(0.25), 0.0625);
        assert_eq!(Easing::EaseInOut.apply(0.5), 0.5);
        assert_eq!(Easing::EaseOut.apply(0.5), 0.875);
    }

    #[test]
    fn sample_spans_the_whole_timeline() {
        let choreo = load();
        let parts = homes();
        let frames = choreo.sample(&parts, 30).expect("samples");
        assert_eq!(frames.len(), 121);
        assert_eq!(frames[0].t, 0.0);
        assert_eq!(frames[120].t, 1.0);
        assert_eq!(frames[60].t, 0.5);
        assert_eq!(frames[0].poses, choreo.evaluate(&parts, 0.0).expect("t=0"));
        assert_eq!(
            frames[120].poses,
            choreo.evaluate(&parts, 1.0).expect("t=1")
        );
    }

    #[test]
    fn scene_bridge_extracts_pieces_only() {
        let scene = r#"{
            "format": "scene-3d/1",
            "scene_id": "bench",
            "active_camera": "main",
            "nodes": [
                {"id": "floor", "kind": "piece", "position": [0.0, -0.05, 0.0]},
                {"id": "lamp", "kind": "light", "position": [1.0, 2.0, 0.0]},
                {"id": "main", "kind": "camera"},
                {"id": "cap", "kind": "piece"}
            ]
        }"#;
        let parts = parts_from_scene3d_json(scene.as_bytes()).expect("extracts");
        assert_eq!(
            parts,
            vec![
                ("floor".to_string(), [0.0, -0.05, 0.0]),
                ("cap".to_string(), [0.0, 0.0, 0.0]),
            ]
        );
    }

    // ------------------------------------------------
    // Adversarial half.

    #[test]
    fn missing_part_is_reported_by_name() {
        // The planted control: a scene piece with no
        // choreography entry must be reported, never
        // silently left assembled or exploded.
        let choreo = load();
        let mut parts = homes();
        parts.push(("fan".to_string(), [0.1, 0.5, 0.0]));
        let err = choreo
            .evaluate(&parts, 0.5)
            .expect_err("an unlisted piece refuses");
        assert!(
            err.to_string().contains("fan"),
            "error names the part: {err}"
        );
    }

    #[test]
    fn unknown_part_is_refused_by_name() {
        let choreo = load();
        let parts: Vec<(String, [f64; 3])> = homes()
            .into_iter()
            .filter(|(id, _)| id != "rotor")
            .collect();
        let err = choreo
            .evaluate(&parts, 0.5)
            .expect_err("a choreography entry with no scene piece refuses");
        assert!(
            err.to_string().contains("rotor"),
            "error names the part: {err}"
        );
    }

    #[test]
    fn malformed_documents_are_refused() {
        let cases: Vec<(&str, String)> = vec![
            ("wrong format", DOC.replace("exploded-view/1", "exploded-view/2")),
            (
                "unknown top-level field",
                DOC.replace("\"duration_s\": 4.0", "\"duration_s\": 4.0, \"bogus\": 1"),
            ),
            (
                "unknown part field",
                DOC.replace("\"stage\": 0}", "\"stage\": 0, \"bogus\": 1}"),
            ),
            (
                "unknown easing",
                DOC.replace("\"easing\": \"linear\"", "\"easing\": \"bounce\""),
            ),
            (
                "duplicate node",
                DOC.replace(
                    "{\"node\": \"rotor\"",
                    "{\"node\": \"housing\", \"offset\": [0.0, 0.0, 0.0], \"stage\": 0}, {\"node\": \"rotor\"",
                ),
            ),
            ("zero duration", DOC.replace("\"duration_s\": 4.0", "\"duration_s\": 0.0")),
            (
                "infinite duration",
                DOC.replace("\"duration_s\": 4.0", "\"duration_s\": 1e999"),
            ),
            (
                "infinite offset",
                DOC.replace("[0.42, 0.0, 0.0], \"stage\": 2", "[1e999, 0.0, 0.0], \"stage\": 2"),
            ),
            (
                "overlap of one",
                DOC.replace("\"duration_s\": 4.0", "\"duration_s\": 4.0, \"stage_overlap\": 1.0"),
            ),
            (
                "negative stagger",
                DOC.replace("\"stagger\": 0.1", "\"stagger\": -0.1"),
            ),
            (
                "stagger runs past the end",
                DOC.replace("\"stagger\": 0.1", "\"stagger\": 0.9"),
            ),
            (
                "empty id",
                DOC.replace("\"choreography_id\": \"motor-teardown\"", "\"choreography_id\": \"\""),
            ),
        ];
        for (name, doc) in cases {
            assert!(
                ExplodeChoreography::from_json(doc.as_bytes()).is_err(),
                "case {name} refuses"
            );
        }
        let empty = r#"{"format": "exploded-view/1", "choreography_id": "x",
                        "duration_s": 1.0, "parts": []}"#;
        assert!(ExplodeChoreography::from_json(empty.as_bytes()).is_err());
    }

    #[test]
    fn bad_evaluation_inputs_are_refused() {
        let choreo = load();
        let parts = homes();
        assert!(choreo.evaluate(&parts, f64::NAN).is_err());
        assert!(choreo.evaluate(&parts, f64::INFINITY).is_err());
        assert!(choreo.sample(&parts, 0).is_err());
        assert!(choreo.sample(&parts, FPS_MAX + 1).is_err());
        let mut dup = homes();
        dup.push(("rotor".to_string(), [0.0, 0.0, 0.0]));
        assert!(choreo.evaluate(&dup, 0.5).is_err());
        let mut nan_home = homes();
        nan_home[0].1 = [f64::NAN, 0.0, 0.0];
        assert!(choreo.evaluate(&nan_home, 0.5).is_err());
    }
}
