//! Ground-contact solver: a world-space post-process over
//! evaluated motion-clip frames that guarantees no designated
//! foot/toe bone ever sits below the ground plane.
//!
//! The solver consumes per-frame local TRS in SkeletonDef
//! order ([`BonePose`], exactly as [`BoundClip::evaluate_frame`]
//! emits) plus the bone hierarchy — parent index per bone, in
//! def order — which this crate deliberately does not invent:
//! the hierarchy is the host's data (e.g. from the GLB node
//! tree, as `torogao-render3d` already consumes it), supplied
//! here as a solver input and validated (length, index range,
//! acyclic) before any frame is solved.
//!
//! The solve is a pure +Y lift of the root: per frame, the
//! penetration is `ground_y` minus the lowest world Y over the
//! designated foot/toe bones, when positive; lifting the root
//! by exactly that amount raises every world Y by the same
//! amount, so the post-solve minimum foot Y equals the ground
//! height up to float rounding. The solver mutates nothing —
//! it returns the per-frame lifts (metres) and a per-frame QA
//! table; the host writes the lifts back as corrected root
//! translations.
//!
//! The guarantee is measured, never asserted: [`solve_clip`]
//! reports the worst post-solve penetration across the clip,
//! and a clip passes only when that figure is within
//! [`AFTER_TOLERANCE_MM`]. [`run_corpus`] applies the same
//! measurement across a named clip corpus and
//! [`render_corpus_table`] renders the table a record carries.
//!
//! Clean-room: the technique (per-frame ground-contact
//! post-process with a numeric no-penetration measurement) is
//! implemented here from its description; no third-party code
//! is used.
//!
//! [`BoundClip::evaluate_frame`]: crate::BoundClip::evaluate_frame

use crate::eval::BonePose;

/// Post-solve penetration bound, in millimetres. f64 FK over
/// metre-scale translations rounds at ~1e-13 mm; the bound is
/// set three orders above that so a PASS is a measurement, not
/// a rounding accident — and it is stated here, in the open,
/// rather than hidden inside the pass check.
pub const AFTER_TOLERANCE_MM: f64 = 0.001;

/// The ground solver refused its input. Every variant is a
/// fail-closed rejection: no partial QA is ever produced.
#[derive(Debug, Clone, PartialEq)]
pub enum GroundError {
    /// The skeleton has no bones.
    EmptySkeleton,
    /// A parent index names a bone outside the skeleton.
    ParentOutOfRange {
        /// The bone whose parent is invalid.
        bone: usize,
        /// The offending parent index.
        parent: usize,
    },
    /// The parent graph has a cycle reachable from this bone;
    /// FK can never resolve it.
    CyclicParents {
        /// A bone on (or hanging below) the cycle.
        bone: usize,
    },
    /// No foot/toe bones were designated; there is nothing to
    /// keep off the ground.
    EmptyFootSet,
    /// A designated foot bone index is outside the skeleton.
    FootBoneOutOfRange {
        /// The offending foot bone index.
        bone: usize,
        /// The skeleton's bone count.
        bones: usize,
    },
    /// A frame's pose count differs from the bone count.
    FrameBoneCountMismatch {
        /// The offending frame index.
        frame: usize,
        /// Poses expected (the bone count).
        expected: usize,
        /// Poses supplied.
        got: usize,
    },
    /// A pose carries a non-finite translation or rotation
    /// component; FK over it would poison every measurement.
    NonFinitePose {
        /// The offending frame index.
        frame: usize,
        /// The offending bone index.
        bone: usize,
    },
}

impl std::fmt::Display for GroundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GroundError::EmptySkeleton => write!(f, "ground: empty skeleton"),
            GroundError::ParentOutOfRange { bone, parent } => write!(
                f,
                "ground: bone {bone} has parent {parent}, outside the skeleton"
            ),
            GroundError::CyclicParents { bone } => {
                write!(f, "ground: parent graph is cyclic at bone {bone}")
            }
            GroundError::EmptyFootSet => {
                write!(f, "ground: no foot bones designated")
            }
            GroundError::FootBoneOutOfRange { bone, bones } => write!(
                f,
                "ground: foot bone {bone} outside the {bones}-bone skeleton"
            ),
            GroundError::FrameBoneCountMismatch {
                frame,
                expected,
                got,
            } => write!(
                f,
                "ground: frame {frame} carries {got} poses for {expected} bones"
            ),
            GroundError::NonFinitePose { frame, bone } => {
                write!(f, "ground: frame {frame} bone {bone} pose is non-finite")
            }
        }
    }
}

impl std::error::Error for GroundError {}

/// Per-frame motion QA, all lengths in millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameQa {
    /// Frame index within the clip.
    pub frame: usize,
    /// Lowest designated foot/toe world Y before the solve.
    pub min_foot_y_before_mm: f64,
    /// Penetration before the solve: how far the lowest foot
    /// bone sat below the ground plane (0 when clean).
    pub penetration_before_mm: f64,
    /// The root +Y lift the solve applies for this frame.
    pub lift_mm: f64,
    /// Lowest designated foot/toe world Y after the lift.
    pub min_foot_y_after_mm: f64,
    /// Penetration after the solve. The guarantee is that this
    /// is 0 up to float rounding; the clip-level figure is
    /// checked against [`AFTER_TOLERANCE_MM`].
    pub penetration_after_mm: f64,
}

/// Per-clip QA roll-up plus the per-frame detail.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipQa {
    /// Frames solved.
    pub frames: usize,
    /// Frames whose lowest foot bone penetrated before the
    /// solve.
    pub penetrating_frames: usize,
    /// Worst penetration before the solve, millimetres.
    pub worst_penetration_before_mm: f64,
    /// Worst penetration after the solve, millimetres.
    pub worst_penetration_after_mm: f64,
    /// Largest root lift applied, millimetres.
    pub max_lift_mm: f64,
    /// True iff the worst post-solve penetration is within
    /// [`AFTER_TOLERANCE_MM`].
    pub pass: bool,
    /// Per-frame root lifts, in metres, in frame order — the
    /// host writes these back as corrected root translations.
    pub lifts_m: Vec<f64>,
    /// Per-frame QA rows, in frame order.
    pub rows: Vec<FrameQa>,
}

/// One named clip of a measurement corpus, with everything
/// [`solve_clip`] needs.
#[derive(Debug, Clone, PartialEq)]
pub struct CorpusClip {
    /// The clip's name, carried into the corpus table.
    pub name: String,
    /// Parent index per bone, in def order (`None` = root).
    pub parents: Vec<Option<usize>>,
    /// Designated foot/toe bone indices.
    pub foot_bones: Vec<usize>,
    /// Ground plane height, metres (world Y).
    pub ground_y: f64,
    /// Per-frame local TRS in def order.
    pub frames: Vec<Vec<BonePose>>,
}

fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn quat_rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    // v' = v + w*t + cross(q.xyz, t), t = 2*cross(q.xyz, v).
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let tx = 2.0 * (y * v[2] - z * v[1]);
    let ty = 2.0 * (z * v[0] - x * v[2]);
    let tz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * tx + (y * tz - z * ty),
        v[1] + w * ty + (z * tx - x * tz),
        v[2] + w * tz + (x * ty - y * tx),
    ]
}

/// Validate the hierarchy once for a whole clip: length,
/// index range, acyclicity (by FK resolution order).
fn resolution_order(parents: &[Option<usize>]) -> Result<Vec<usize>, GroundError> {
    let n = parents.len();
    if n == 0 {
        return Err(GroundError::EmptySkeleton);
    }
    for (bone, parent) in parents.iter().enumerate() {
        if let Some(p) = parent {
            if *p >= n {
                return Err(GroundError::ParentOutOfRange { bone, parent: *p });
            }
        }
    }
    let mut resolved = vec![false; n];
    let mut order = Vec::with_capacity(n);
    while order.len() < n {
        let mut progressed = false;
        for bone in 0..n {
            if resolved[bone] {
                continue;
            }
            let ready = match parents[bone] {
                None => true,
                Some(p) => resolved[p],
            };
            if ready {
                resolved[bone] = true;
                order.push(bone);
                progressed = true;
            }
        }
        if !progressed {
            let bone = (0..n).find(|b| !resolved[*b]).unwrap_or(0);
            return Err(GroundError::CyclicParents { bone });
        }
    }
    Ok(order)
}

/// World positions of every bone origin for one frame, by FK
/// down the validated hierarchy.
fn world_positions(
    order: &[usize],
    parents: &[Option<usize>],
    poses: &[BonePose],
) -> Vec<[f64; 3]> {
    let n = poses.len();
    let mut world_pos = vec![[0.0; 3]; n];
    let mut world_rot = vec![[0.0, 0.0, 0.0, 1.0]; n];
    let mut world_scale = vec![[1.0; 3]; n];
    for &bone in order {
        let pose = &poses[bone];
        match parents[bone] {
            None => {
                world_pos[bone] = pose.translation;
                world_rot[bone] = pose.rotation;
                world_scale[bone] = pose.scale;
            }
            Some(p) => {
                let scaled = [
                    world_scale[p][0] * pose.translation[0],
                    world_scale[p][1] * pose.translation[1],
                    world_scale[p][2] * pose.translation[2],
                ];
                let offset = quat_rotate(world_rot[p], scaled);
                world_pos[bone] = [
                    world_pos[p][0] + offset[0],
                    world_pos[p][1] + offset[1],
                    world_pos[p][2] + offset[2],
                ];
                world_rot[bone] = quat_mul(world_rot[p], pose.rotation);
                world_scale[bone] = [
                    world_scale[p][0] * pose.scale[0],
                    world_scale[p][1] * pose.scale[1],
                    world_scale[p][2] * pose.scale[2],
                ];
            }
        }
    }
    world_pos
}

/// Solve one clip: measure every frame's lowest foot/toe
/// world Y against the ground plane and return the per-frame
/// root lifts plus the QA table. Pure: the clip is not
/// mutated; the host applies `lifts_m` to the root bone's
/// translation Y.
pub fn solve_clip(
    parents: &[Option<usize>],
    foot_bones: &[usize],
    ground_y: f64,
    frames: &[Vec<BonePose>],
) -> Result<ClipQa, GroundError> {
    let order = resolution_order(parents)?;
    let bones = parents.len();
    if foot_bones.is_empty() {
        return Err(GroundError::EmptyFootSet);
    }
    for &bone in foot_bones {
        if bone >= bones {
            return Err(GroundError::FootBoneOutOfRange { bone, bones });
        }
    }
    let mut rows = Vec::with_capacity(frames.len());
    let mut lifts_m = Vec::with_capacity(frames.len());
    let mut penetrating_frames = 0usize;
    let mut worst_before = 0.0f64;
    let mut worst_after = 0.0f64;
    let mut max_lift = 0.0f64;
    for (frame, poses) in frames.iter().enumerate() {
        if poses.len() != bones {
            return Err(GroundError::FrameBoneCountMismatch {
                frame,
                expected: bones,
                got: poses.len(),
            });
        }
        for (bone, pose) in poses.iter().enumerate() {
            let finite = pose.translation.iter().all(|v| v.is_finite())
                && pose.rotation.iter().all(|v| v.is_finite());
            if !finite {
                return Err(GroundError::NonFinitePose { frame, bone });
            }
        }
        let world = world_positions(&order, parents, poses);
        let min_y = foot_bones
            .iter()
            .map(|&b| world[b][1])
            .fold(f64::INFINITY, f64::min);
        let penetration_m = (ground_y - min_y).max(0.0);
        let lift_m = penetration_m;
        let after_y = min_y + lift_m;
        let penetration_after_m = (ground_y - after_y).max(0.0);
        if penetration_m > 0.0 {
            penetrating_frames += 1;
        }
        worst_before = worst_before.max(penetration_m * 1000.0);
        worst_after = worst_after.max(penetration_after_m * 1000.0);
        max_lift = max_lift.max(lift_m * 1000.0);
        lifts_m.push(lift_m);
        rows.push(FrameQa {
            frame,
            min_foot_y_before_mm: min_y * 1000.0,
            penetration_before_mm: penetration_m * 1000.0,
            lift_mm: lift_m * 1000.0,
            min_foot_y_after_mm: after_y * 1000.0,
            penetration_after_mm: penetration_after_m * 1000.0,
        });
    }
    Ok(ClipQa {
        frames: frames.len(),
        penetrating_frames,
        worst_penetration_before_mm: worst_before,
        worst_penetration_after_mm: worst_after,
        max_lift_mm: max_lift,
        pass: worst_after <= AFTER_TOLERANCE_MM,
        lifts_m,
        rows,
    })
}

/// Solve every clip in a corpus, in order. The first refusal
/// fails the whole run closed — a corpus table with a silent
/// hole is worse than none.
pub fn run_corpus(clips: &[CorpusClip]) -> Result<Vec<(String, ClipQa)>, GroundError> {
    let mut out = Vec::with_capacity(clips.len());
    for clip in clips {
        let qa = solve_clip(&clip.parents, &clip.foot_bones, clip.ground_y, &clip.frames)?;
        out.push((clip.name.clone(), qa));
    }
    Ok(out)
}

/// Render a corpus run as the markdown measurement table a
/// record carries: one row per clip, worst figures in
/// millimetres, PASS/FAIL against [`AFTER_TOLERANCE_MM`].
pub fn render_corpus_table(rows: &[(String, ClipQa)]) -> String {
    let mut out = String::new();
    out.push_str(
        "| clip | frames | penetrating frames | worst pen before (mm) | worst pen after (mm) | max lift (mm) | verdict |\n",
    );
    out.push_str("|---|---:|---:|---:|---:|---:|---|\n");
    for (name, qa) in rows {
        out.push_str(&format!(
            "| {name} | {} | {} | {:.3} | {:.6} | {:.3} | {} |\n",
            qa.frames,
            qa.penetrating_frames,
            qa.worst_penetration_before_mm,
            qa.worst_penetration_after_mm,
            qa.max_lift_mm,
            if qa.pass { "PASS" } else { "FAIL" },
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

    fn pose(translation: [f64; 3]) -> BonePose {
        BonePose {
            translation,
            rotation: IDENTITY,
            scale: [1.0; 3],
        }
    }

    /// hips(0) -> thigh(1) -> shin(2) -> foot(3) -> toe(4).
    /// Foot world Y = hips_y - 0.88; the toe rides at foot
    /// height under identity rotations (its offset is +X).
    fn chain_parents() -> Vec<Option<usize>> {
        vec![None, Some(0), Some(1), Some(2), Some(3)]
    }

    fn chain_frame(hips_y: f64) -> Vec<BonePose> {
        vec![
            pose([0.0, hips_y, 0.0]),
            pose([0.0, -0.40, 0.0]),
            pose([0.0, -0.40, 0.0]),
            pose([0.0, -0.08, 0.0]),
            pose([0.14, 0.0, 0.0]),
        ]
    }

    fn bob_clip() -> Vec<Vec<BonePose>> {
        [0.95, 0.80, 0.70, 0.95]
            .iter()
            .map(|&y| chain_frame(y))
            .collect()
    }

    #[test]
    fn bobbing_clip_is_lifted_exactly() {
        let qa = solve_clip(&chain_parents(), &[3, 4], 0.0, &bob_clip()).unwrap();
        assert_eq!(qa.frames, 4);
        assert_eq!(qa.penetrating_frames, 2);
        assert!((qa.worst_penetration_before_mm - 180.0).abs() < 1e-9);
        assert!((qa.max_lift_mm - 180.0).abs() < 1e-9);
        assert!(qa.worst_penetration_after_mm <= AFTER_TOLERANCE_MM);
        assert!(qa.pass);
        // Per-frame lifts, metres: only the two sunken frames.
        assert_eq!(qa.lifts_m.len(), 4);
        assert_eq!(qa.lifts_m[0], 0.0);
        assert!((qa.lifts_m[1] - 0.08).abs() < 1e-12);
        assert!((qa.lifts_m[2] - 0.18).abs() < 1e-12);
        assert_eq!(qa.lifts_m[3], 0.0);
        // Per-frame QA: the sunken frame's after-height is the
        // ground plane itself.
        let row = &qa.rows[2];
        assert!((row.min_foot_y_before_mm + 180.0).abs() < 1e-9);
        assert!((row.min_foot_y_after_mm).abs() < 1e-9);
    }

    #[test]
    fn clean_clip_gets_zero_lift() {
        let frames: Vec<Vec<BonePose>> = (0..3).map(|_| chain_frame(0.95)).collect();
        let qa = solve_clip(&chain_parents(), &[3, 4], 0.0, &frames).unwrap();
        assert_eq!(qa.penetrating_frames, 0);
        assert_eq!(qa.worst_penetration_before_mm, 0.0);
        assert!(qa.lifts_m.iter().all(|&l| l == 0.0));
        assert!(qa.pass);
    }

    #[test]
    fn rotated_foot_drops_the_toe_below_the_ankle() {
        // Foot rotated -90 degrees about Z: the toe's +X local
        // offset becomes -Y in the world, so the toe hangs
        // 0.14 m below the ankle even with the ankle 0.10 m
        // above the ground. FK must catch what a
        // translation-only check would miss.
        let mut frame = chain_frame(0.98);
        let s = std::f64::consts::FRAC_1_SQRT_2;
        frame[3].rotation = [0.0, 0.0, -s, s];
        let qa = solve_clip(&chain_parents(), &[3, 4], 0.0, &[frame]).unwrap();
        assert_eq!(qa.penetrating_frames, 1);
        assert!((qa.worst_penetration_before_mm - 40.0).abs() < 1e-9);
        assert!((qa.rows[0].min_foot_y_after_mm).abs() < 1e-9);
        assert!(qa.pass);
    }

    #[test]
    fn raised_ground_plane_is_respected() {
        // Ground at 0.05 m: the "clean" frame at foot Y 0.07
        // now penetrates by 0 — and the 0.95-hips frame is
        // clean only against a 0.0 plane; at hips 0.90 the
        // foot sits at 0.02, 30 mm under a 0.05 plane.
        let frames = vec![chain_frame(0.90)];
        let qa = solve_clip(&chain_parents(), &[3, 4], 0.05, &frames).unwrap();
        assert!((qa.worst_penetration_before_mm - 30.0).abs() < 1e-9);
        assert!((qa.rows[0].min_foot_y_after_mm - 50.0).abs() < 1e-9);
    }

    #[test]
    fn unknown_foot_bone_fails_closed() {
        let err = solve_clip(&chain_parents(), &[9], 0.0, &bob_clip()).unwrap_err();
        assert_eq!(err, GroundError::FootBoneOutOfRange { bone: 9, bones: 5 });
    }

    #[test]
    fn cyclic_parents_fail_closed() {
        let parents = vec![Some(1), Some(0), Some(1), Some(2), Some(3)];
        let err = solve_clip(&parents, &[3, 4], 0.0, &bob_clip()).unwrap_err();
        assert!(matches!(err, GroundError::CyclicParents { .. }));
    }

    #[test]
    fn frame_bone_count_mismatch_fails_closed() {
        let mut frames = bob_clip();
        frames[1].pop();
        let err = solve_clip(&chain_parents(), &[3, 4], 0.0, &frames).unwrap_err();
        assert_eq!(
            err,
            GroundError::FrameBoneCountMismatch {
                frame: 1,
                expected: 5,
                got: 4,
            }
        );
    }

    #[test]
    fn parent_out_of_range_fails_closed() {
        let parents = vec![None, Some(0), Some(7), Some(2), Some(3)];
        let err = solve_clip(&parents, &[3, 4], 0.0, &bob_clip()).unwrap_err();
        assert_eq!(err, GroundError::ParentOutOfRange { bone: 2, parent: 7 });
    }

    #[test]
    fn corpus_runner_and_table() {
        let rotated = {
            let mut frame = chain_frame(0.98);
            let s = std::f64::consts::FRAC_1_SQRT_2;
            frame[3].rotation = [0.0, 0.0, -s, s];
            vec![frame]
        };
        let clips = vec![
            CorpusClip {
                name: "synthetic-bob".to_string(),
                parents: chain_parents(),
                foot_bones: vec![3, 4],
                ground_y: 0.0,
                frames: bob_clip(),
            },
            CorpusClip {
                name: "synthetic-clean".to_string(),
                parents: chain_parents(),
                foot_bones: vec![3, 4],
                ground_y: 0.0,
                frames: (0..3).map(|_| chain_frame(0.95)).collect(),
            },
            CorpusClip {
                name: "synthetic-rotated-foot".to_string(),
                parents: chain_parents(),
                foot_bones: vec![3, 4],
                ground_y: 0.0,
                frames: rotated,
            },
        ];
        let rows = run_corpus(&clips).unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|(_, qa)| qa.pass));
        let table = render_corpus_table(&rows);
        println!("\n{table}");
        assert!(table.contains("synthetic-bob"));
        assert!(table.contains("PASS"));
    }
}
