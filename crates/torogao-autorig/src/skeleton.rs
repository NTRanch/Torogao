//! Skeleton placement from the target mesh's own geometry.
//!
//! The skeleton is the estate `torogao-humanoid/1` vocabulary
//! (torogao-vrm `bones.rs`): a `Root` motion node plus 21 deform
//! bones — Hips, Spine, Chest, Neck, Head; per side Left/Right
//! Shoulder (clavicle), UpperArm, LowerArm, Hand; per side
//! UpperLeg, LowerLeg, Foot, Toes.
//!
//! Placement is height-band cross-section analysis of the mesh
//! itself. No source body, template mesh, or surface correspondence
//! is consulted at any point — this is the structural answer to
//! rig-lessons L-157 failure mode (2): there is nothing foreign to
//! correspond *to*, so foreign weights cannot be assigned.
//!
//! Segmentation is fail-closed: when a required structure (two
//! legs, two arms, a neck constriction) cannot be identified with
//! the stated confidence, placement returns
//! [`AutoRigError::Unsegmentable`] with a named reason. It never
//! guesses silently.

use crate::AutoRigError;
use crate::math::V3;
use crate::mesh::Mesh;

/// Canonical target height in metres (estate convention, L-159:
/// `z_scale = height / 1.68`; the rig normalizes every input to
/// exactly this height).
pub const TARGET_HEIGHT: f32 = 1.68;

pub const BONE_NAMES: [&str; 22] = [
    "Root",
    "Hips",
    "Spine",
    "Chest",
    "Neck",
    "Head",
    "LeftShoulder",
    "LeftUpperArm",
    "LeftLowerArm",
    "LeftHand",
    "RightShoulder",
    "RightUpperArm",
    "RightLowerArm",
    "RightHand",
    "LeftUpperLeg",
    "LeftLowerLeg",
    "LeftFoot",
    "LeftToes",
    "RightUpperLeg",
    "RightLowerLeg",
    "RightFoot",
    "RightToes",
];

/// Parent index per bone (Root's parent is itself sentinel `None`).
pub const BONE_PARENTS: [Option<usize>; 22] = [
    None,    // Root
    Some(0), // Hips
    Some(1), // Spine
    Some(2), // Chest
    Some(3), // Neck
    Some(4), // Head
    Some(3), // LeftShoulder (clavicle, off Chest via index below)
    Some(6),
    Some(7),
    Some(8),
    Some(3),
    Some(10),
    Some(11),
    Some(12),
    Some(1),
    Some(14),
    Some(15),
    Some(16),
    Some(1),
    Some(18),
    Some(19),
    Some(20),
];

// Index map: 0 Root, 1 Hips, 2 Spine, 3 Chest, 4 Neck, 5 Head,
// 6..9 left arm chain, 10..13 right arm chain, 14..17 left leg
// chain, 18..21 right leg chain. Clavicles and Neck hang off
// Chest; legs hang off Hips.
pub fn parents() -> [Option<usize>; 22] {
    BONE_PARENTS
}

pub const ROOT: usize = 0;
pub const HIPS: usize = 1;
pub const SPINE: usize = 2;
pub const CHEST: usize = 3;
pub const NECK: usize = 4;
pub const HEAD: usize = 5;
pub const L_SHOULDER: usize = 6;
pub const L_UPPER_ARM: usize = 7;
pub const L_LOWER_ARM: usize = 8;
pub const L_HAND: usize = 9;
pub const R_SHOULDER: usize = 10;
pub const R_UPPER_ARM: usize = 11;
pub const R_LOWER_ARM: usize = 12;
pub const R_HAND: usize = 13;
pub const L_UPPER_LEG: usize = 14;
pub const L_LOWER_LEG: usize = 15;
pub const L_FOOT: usize = 16;
pub const L_TOES: usize = 17;
pub const R_UPPER_LEG: usize = 18;
pub const R_LOWER_LEG: usize = 19;
pub const R_FOOT: usize = 20;
pub const R_TOES: usize = 21;

/// Per-vertex body region, assigned during segmentation. Region
/// membership scopes which bones may weight a vertex (see
/// `weights.rs`) — the region-scoped half of the L-157 cure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Torso,
    Head,
    ArmL,
    ArmR,
    LegL,
    LegR,
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    /// Joint world positions in the normalized frame (22 entries).
    pub joints: Vec<V3>,
    /// Bone segment end for terminal bones (Head, Hand, Toes) and
    /// segment direction helpers: `segment_end[b]` is the distal
    /// point of bone b's capsule. For non-terminal bones it equals
    /// the child's joint position.
    pub segment_end: Vec<V3>,
    pub regions: Vec<Region>,
    /// Diagnostics from segmentation (named, inspectable).
    pub hip_y: f32,
    pub neck_y: f32,
    pub ankle_y: f32,
}

struct Band {
    y_mid: f32,
    count: usize,
    mean: V3,
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
    /// X-clusters (sorted runs with gaps >= GAP), as (min, max, mean, count).
    clusters: Vec<(f32, f32, f32, usize)>,
}

const BANDS: usize = 96;
/// X-clustering gap for band cross-sections. Must exceed the
/// largest x-gap inside one limb cross-section (a 12-gon ring of
/// radius 0.068 m has x-gaps up to 0.034 m near its sides) and stay
/// below the smallest plausible inter-leg gap (~0.06 m).
const GAP: f32 = 0.045;

fn analyze_bands(mesh: &Mesh, height: f32) -> Vec<Band> {
    let mut bands: Vec<Band> = (0..BANDS)
        .map(|i| Band {
            y_mid: (i as f32 + 0.5) * height / BANDS as f32,
            count: 0,
            mean: [0.0; 3],
            min_x: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            min_z: f32::INFINITY,
            max_z: f32::NEG_INFINITY,
            clusters: Vec::new(),
        })
        .collect();
    let mut xs: Vec<Vec<f32>> = vec![Vec::new(); BANDS];
    for p in &mesh.positions {
        let b = ((p[1] / height) * BANDS as f32).floor() as i32;
        let b = b.clamp(0, BANDS as i32 - 1) as usize;
        let band = &mut bands[b];
        band.count += 1;
        band.mean[0] += p[0];
        band.mean[1] += p[1];
        band.mean[2] += p[2];
        band.min_x = band.min_x.min(p[0]);
        band.max_x = band.max_x.max(p[0]);
        band.min_z = band.min_z.min(p[2]);
        band.max_z = band.max_z.max(p[2]);
        xs[b].push(p[0]);
    }
    for (i, band) in bands.iter_mut().enumerate() {
        if band.count > 0 {
            let c = band.count as f32;
            band.mean = [band.mean[0] / c, band.mean[1] / c, band.mean[2] / c];
        }
        let mut v = std::mem::take(&mut xs[i]);
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut cur: Vec<f32> = Vec::new();
        for x in v {
            if let Some(&last) = cur.last() {
                if x - last >= GAP {
                    band.clusters.push(cluster_stats(&cur));
                    cur = Vec::new();
                }
            }
            cur.push(x);
        }
        if !cur.is_empty() {
            band.clusters.push(cluster_stats(&cur));
        }
    }
    bands
}

fn cluster_stats(xs: &[f32]) -> (f32, f32, f32, usize) {
    let sum: f32 = xs.iter().sum();
    (
        *xs.first().unwrap(),
        *xs.last().unwrap(),
        sum / xs.len() as f32,
        xs.len(),
    )
}

/// Normalize scale (height -> 1.68 m) and ground (min y -> 0),
/// centering x/z on the whole-mesh centroid. Returns the
/// normalized mesh. Deterministic: a single pass in index order.
pub fn normalize_mesh(mesh: &Mesh) -> Result<Mesh, AutoRigError> {
    if mesh.positions.len() < 100 {
        return Err(AutoRigError::Unsegmentable(format!(
            "vertex count {} below minimum 100",
            mesh.positions.len()
        )));
    }
    let (lo, hi) = mesh.bounds();
    let height = hi[1] - lo[1];
    if height <= 1e-6 || !height.is_finite() {
        return Err(AutoRigError::Unsegmentable("degenerate height".into()));
    }
    let s = TARGET_HEIGHT / height;
    let mut centroid = [0.0f32; 3];
    for p in &mesh.positions {
        centroid[0] += p[0];
        centroid[2] += p[2];
    }
    let n = mesh.positions.len() as f32;
    centroid[0] /= n;
    centroid[2] /= n;
    let positions = mesh
        .positions
        .iter()
        .map(|p| {
            [
                (p[0] - centroid[0]) * s,
                (p[1] - lo[1]) * s,
                (p[2] - centroid[2]) * s,
            ]
        })
        .collect();
    Ok(Mesh {
        positions,
        indices: mesh.indices.clone(),
    })
}

/// Place the skeleton on a normalized mesh (see [`normalize_mesh`]).
pub fn place_skeleton(mesh: &Mesh) -> Result<Skeleton, AutoRigError> {
    let height = TARGET_HEIGHT;
    let bands = analyze_bands(mesh, height);
    let band_at = |y: f32| -> &Band {
        // Sparse ring geometry leaves individual bands empty; an
        // empty band has infinite extents and poisons any width
        // read. Search outward for the nearest populated band.
        let b = ((y / height) * BANDS as f32).floor() as i32;
        let b = b.clamp(0, BANDS as i32 - 1);
        for d in 0..BANDS as i32 {
            for cand in [b - d, b + d] {
                if cand >= 0 && (cand as usize) < BANDS && bands[cand as usize].count > 0 {
                    return &bands[cand as usize];
                }
            }
        }
        &bands[b as usize]
    };

    // --- Legs: bands below 0.62 H carrying exactly two x-clusters.
    let mut leg_top: Option<f32> = None;
    for band in bands.iter() {
        if band.y_mid > 0.58 * height {
            break;
        }
        if band.y_mid < 0.10 * height {
            continue;
        }
        // A leg band is two clusters whose centres are close
        // together (legs stand under the pelvis, ~0.1-0.25 m apart
        // at this scale). Two *arm* cross-sections higher up also
        // read as two clusters, but at 0.5 m+ separation - the
        // separation test is what keeps the hip line off the arms
        // (first synthetic gate run: hip_y read 1.041 from an
        // arms-only band at 0.62 H).
        let two_leg_clusters = band.clusters.len() == 2
            && (band.clusters[1].2 - band.clusters[0].2) < 0.30
            && (band.clusters[0].1 - band.clusters[0].0) < 0.20
            && (band.clusters[1].1 - band.clusters[1].0) < 0.20;
        if two_leg_clusters {
            leg_top = Some(band.y_mid);
        } else if band.count > 0 && leg_top.is_some() {
            // A populated non-leg band does NOT end the scan:
            // sparse ring geometry has empty bands, and the hands
            // (A-pose, ~0.45 H) form populated non-leg bands
            // between the mid-leg rings and the pelvis. The
            // separation/width tests on `two_leg_clusters` are the
            // discriminator; the scan simply takes the highest
            // qualifying band below 0.58 H. (Two earlier versions
            // failed both ways: counting only 1-cluster bands let
            // an arms-only band at 0.62 H set the hip line; counting
            // every populated band broke the scan at the hands.)
        }
    }
    let hip_y = leg_top.ok_or_else(|| {
        AutoRigError::Unsegmentable("no two-cluster leg region found below 0.58 H".into())
    })?;
    if hip_y < 0.30 * height {
        return Err(AutoRigError::Unsegmentable(format!(
            "leg region tops out at {hip_y:.3} m (< 0.30 H); not a standing humanoid"
        )));
    }
    // Leg x-centres from the lower half of the leg region.
    let (mut lx, mut rx, mut cnt) = (0.0f32, 0.0f32, 0usize);
    for band in bands.iter() {
        if band.y_mid > hip_y * 0.75 || band.y_mid < 0.05 * height {
            continue;
        }
        if band.clusters.len() == 2 && (band.clusters[1].2 - band.clusters[0].2) < 0.30 {
            let (a, b) = (band.clusters[0], band.clusters[1]);
            lx += a.2;
            rx += b.2;
            cnt += 1;
        }
    }
    if cnt == 0 {
        return Err(AutoRigError::Unsegmentable(
            "leg clusters vanish in lower leg region".into(),
        ));
    }
    lx /= cnt as f32;
    rx /= cnt as f32;
    if (rx - lx).abs() < 0.04 {
        return Err(AutoRigError::Unsegmentable(format!(
            "leg centres only {:.3} m apart",
            rx - lx
        )));
    }
    // Mean z of each leg in the same span (band mean z is whole-band;
    // legs are roughly symmetric in z, so use it for both, refined
    // per-vertex below for feet).
    let mut zsum = 0.0f32;
    let mut zcnt = 0usize;
    for p in &mesh.positions {
        if p[1] < hip_y * 0.75 && p[1] > 0.05 * height {
            zsum += p[2];
            zcnt += 1;
        }
    }
    let leg_z = if zcnt > 0 { zsum / zcnt as f32 } else { 0.0 };
    let (lz, rz) = (leg_z, leg_z);

    // --- Ankles/feet: foot bands are wider in z than in x.
    let mut ankle_y = 0.055 * height;
    for band in bands.iter() {
        if band.y_mid > 0.16 * height {
            break;
        }
        if band.clusters.len() == 2 {
            let zw = band.max_z - band.min_z;
            let xw = band.max_x - band.min_x;
            if zw > 0.5 * xw && band.y_mid > ankle_y {
                ankle_y = band.y_mid;
            }
        }
    }
    let knee_y = ankle_y + (hip_y - ankle_y) * 0.52;

    // --- Neck: narrowest band in [0.76 H, 0.93 H].
    let mut neck_y = f32::NAN;
    let mut neck_w = f32::INFINITY;
    for band in bands.iter() {
        if band.y_mid < 0.76 * height || band.y_mid > 0.93 * height || band.count == 0 {
            continue;
        }
        let w = band.max_x - band.min_x;
        if w < neck_w {
            neck_w = w;
            neck_y = band.y_mid;
        }
    }
    if !neck_y.is_finite() {
        return Err(AutoRigError::Unsegmentable(
            "no populated band in the neck search range".into(),
        ));
    }
    let chest_band = band_at(hip_y + (neck_y - hip_y) * 0.72);
    let chest_w = chest_band.max_x - chest_band.min_x;
    if neck_w > 0.8 * chest_w {
        return Err(AutoRigError::Unsegmentable(format!(
            "neck constriction too weak (neck {neck_w:.3} m vs chest {chest_w:.3} m)"
        )));
    }
    let spine_y = hip_y + (neck_y - hip_y) * 0.32;
    let chest_y = hip_y + (neck_y - hip_y) * 0.66;
    // Head joint: centroid of the region above the neck, pulled
    // 40% from neck toward the crown.
    let (mut hx, mut hz, mut hn) = (0.0f32, 0.0f32, 0usize);
    for p in &mesh.positions {
        if p[1] > neck_y {
            hx += p[0];
            hz += p[2];
            hn += 1;
        }
    }
    if hn == 0 {
        return Err(AutoRigError::Unsegmentable(
            "no head region above neck".into(),
        ));
    }
    let head_y = neck_y + (height - neck_y) * 0.38;
    let head_x = hx / hn as f32;
    let head_z = hz / hn as f32;

    let cx = (lx + rx) * 0.5;
    let pelvis = [cx, hip_y, leg_z];
    let shoulder_y = neck_y - 0.035 * height;
    let shoulder_band = band_at(shoulder_y);
    let half_torso = ((shoulder_band.max_x - shoulder_band.min_x) * 0.5).max(0.05);

    // --- Arms: vertices outside the torso column between hip and
    // shoulder, per side. Torso half-width per band from the
    // central cluster (the cluster containing cx).
    let torso_half = |band: &Band| -> f32 {
        for c in &band.clusters {
            if cx >= c.0 - GAP && cx <= c.1 + GAP {
                return ((c.1 - c.0) * 0.5).max(0.03);
            }
        }
        half_torso
    };
    let mut regions = vec![Region::Torso; mesh.positions.len()];
    let mut arm_pts: [Vec<V3>; 2] = [Vec::new(), Vec::new()];
    for (i, p) in mesh.positions.iter().enumerate() {
        if p[1] > neck_y {
            regions[i] = Region::Head;
            continue;
        }
        // Arm test BEFORE the leg split: hands hang below the hip
        // line beside the thighs, and a hip-first split sends the
        // whole hand/forearm-end into the leg region (the wrist
        // joint then lands mid-forearm). An arm vertex is lateral
        // to the torso AND clear of the nearer leg axis.
        let band = band_at(p[1]);
        let side = if p[0] < cx { 0 } else { 1 };
        let leg_cx_near = if side == 0 { lx } else { rx };
        if p[1] > 0.35 * height
            && p[1] < shoulder_y + 0.03 * height
            && (p[0] - cx).abs() > torso_half(band) + 0.015
            && (p[0] - leg_cx_near).abs() > 0.12
        {
            regions[i] = if side == 0 {
                Region::ArmL
            } else {
                Region::ArmR
            };
            arm_pts[side].push(*p);
            continue;
        }
        if p[1] < hip_y {
            // Leg by nearest leg centre in x.
            regions[i] = if (p[0] - lx).abs() <= (p[0] - rx).abs() {
                Region::LegL
            } else {
                Region::LegR
            };
            continue;
        }
    }
    // Arm chain per side from the arm point cloud's principal axis.
    let mut arm_joints: [[V3; 4]; 2] = [[[0.0; 3]; 4]; 2]; // clav, upper, lower(elbow->lower joint is elbow), hand
    for side in 0..2 {
        let pts = &arm_pts[side];
        if pts.len() < 20 {
            return Err(AutoRigError::Unsegmentable(format!(
                "{} arm region has only {} vertices (< 20)",
                if side == 0 { "left" } else { "right" },
                pts.len()
            )));
        }
        // Principal axis via covariance eigenvector (power iteration,
        // fixed 64 steps, deterministic seed = axis toward the side).
        let mut cen = [0.0f32; 3];
        for p in pts {
            cen[0] += p[0];
            cen[1] += p[1];
            cen[2] += p[2];
        }
        let n = pts.len() as f32;
        cen = [cen[0] / n, cen[1] / n, cen[2] / n];
        let mut cov = [[0.0f32; 3]; 3];
        for p in pts {
            let d = crate::math::sub(*p, cen);
            for a in 0..3 {
                for b in 0..3 {
                    cov[a][b] += d[a] * d[b];
                }
            }
        }
        let mut axis: V3 = if side == 0 {
            [-1.0, -0.4, 0.0]
        } else {
            [1.0, -0.4, 0.0]
        };
        for _ in 0..64 {
            let mut v = [0.0f32; 3];
            for a in 0..3 {
                v[a] = cov[a][0] * axis[0] + cov[a][1] * axis[1] + cov[a][2] * axis[2];
            }
            axis = crate::math::norm(v);
        }
        // Orient the axis from shoulder (near torso, high) to wrist.
        if axis[1] > 0.0 {
            axis = crate::math::scale(axis, -1.0);
        }
        let mut proj: Vec<(f32, V3)> = pts
            .iter()
            .map(|p| (crate::math::dot(crate::math::sub(*p, cen), axis), *p))
            .collect();
        proj.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let tmin = proj.first().unwrap().0;
        let tmax = proj.last().unwrap().0;
        let span = tmax - tmin;
        if !(0.20 * height..=0.55 * height).contains(&span) {
            return Err(AutoRigError::Unsegmentable(format!(
                "{} arm span {span:.3} m outside [0.20 H, 0.55 H]",
                if side == 0 { "left" } else { "right" }
            )));
        }
        let centroid_of = |lo: f32, hi: f32| -> V3 {
            let (mut s, mut c) = ([0.0f32; 3], 0usize);
            for (t, p) in &proj {
                let u = (t - tmin) / span;
                if u >= lo && u <= hi {
                    s[0] += p[0];
                    s[1] += p[1];
                    s[2] += p[2];
                    c += 1;
                }
            }
            let c = c.max(1) as f32;
            [s[0] / c, s[1] / c, s[2] / c]
        };
        let shoulder_ball = centroid_of(0.0, 0.15);
        let elbow = centroid_of(0.40, 0.62);
        // The Hand joint sits at the wrist (glTF convention: the
        // hand bone starts at the wrist); the hand's capsule end is
        // synthesized in the segment-end pass below.
        let wrist = centroid_of(0.88, 1.0);
        let clav = [
            cx + if side == 0 { -1.0 } else { 1.0 } * half_torso * 0.45,
            shoulder_y,
            pelvis[2],
        ];
        arm_joints[side] = [clav, shoulder_ball, elbow, wrist];
    }

    // Feet: toe = max z among foot verts of the leg; foot joint at
    // ankle height with z = centroid z of the ankle band cluster.
    let mut foot_joint = [[0.0f32; 3]; 2];
    let mut toe_joint = [[0.0f32; 3]; 2];
    for side in 0..2 {
        let leg_cx = if side == 0 { lx } else { rx };
        let (mut fz, mut fcnt, mut toe_z) = (0.0f32, 0usize, f32::NEG_INFINITY);
        for p in &mesh.positions {
            if p[1] < ankle_y + 0.03 && (p[0] - leg_cx).abs() < 0.09 {
                toe_z = toe_z.max(p[2]);
                if p[1] > ankle_y - 0.04 {
                    fz += p[2];
                    fcnt += 1;
                }
            }
        }
        let foot_z = if fcnt > 0 { fz / fcnt as f32 } else { leg_z };
        foot_joint[side] = [leg_cx, ankle_y, foot_z];
        toe_joint[side] = [leg_cx, ankle_y * 0.45, toe_z.max(foot_z + 0.03)];
    }

    let mut joints = vec![[0.0f32; 3]; 22];
    joints[ROOT] = [pelvis[0], 0.0, pelvis[2]];
    joints[HIPS] = pelvis;
    joints[SPINE] = [pelvis[0], spine_y, pelvis[2]];
    joints[CHEST] = [pelvis[0], chest_y, pelvis[2]];
    joints[NECK] = [pelvis[0], neck_y, pelvis[2]];
    joints[HEAD] = [head_x, head_y, head_z];
    joints[L_SHOULDER] = arm_joints[0][0];
    joints[L_UPPER_ARM] = arm_joints[0][1];
    joints[L_LOWER_ARM] = arm_joints[0][2];
    joints[L_HAND] = arm_joints[0][3];
    joints[R_SHOULDER] = arm_joints[1][0];
    joints[R_UPPER_ARM] = arm_joints[1][1];
    joints[R_LOWER_ARM] = arm_joints[1][2];
    joints[R_HAND] = arm_joints[1][3];
    joints[L_UPPER_LEG] = [lx, hip_y - 0.02, lz];
    joints[L_LOWER_LEG] = [lx, knee_y, lz];
    joints[L_FOOT] = foot_joint[0];
    joints[L_TOES] = toe_joint[0];
    joints[R_UPPER_LEG] = [rx, hip_y - 0.02, rz];
    joints[R_LOWER_LEG] = [rx, knee_y, rz];
    joints[R_FOOT] = foot_joint[1];
    joints[R_TOES] = toe_joint[1];

    // Segment ends: child joint for chains; synthesized distal
    // points for terminal bones.
    let par = parents();
    let mut segment_end = joints.clone();
    for (b, end) in segment_end.iter_mut().enumerate().skip(1) {
        // Find first child in fixed order.
        if let Some(c) = (1..22).find(|&c| par[c] == Some(b)) {
            *end = joints[c];
        }
    }
    segment_end[HEAD] = [head_x, height - 0.01, head_z];
    for (hand, lower) in [(L_HAND, L_LOWER_ARM), (R_HAND, R_LOWER_ARM)] {
        let dir = crate::math::norm(crate::math::sub(joints[hand], joints[lower]));
        segment_end[hand] = crate::math::add(joints[hand], crate::math::scale(dir, 0.085));
    }
    for (toes, foot) in [(L_TOES, L_FOOT), (R_TOES, R_FOOT)] {
        let dir = crate::math::norm(crate::math::sub(joints[toes], joints[foot]));
        segment_end[toes] = crate::math::add(joints[toes], crate::math::scale(dir, 0.05));
    }
    segment_end[ROOT] = joints[HIPS];

    Ok(Skeleton {
        joints,
        segment_end,
        regions,
        hip_y,
        neck_y,
        ankle_y,
    })
}
