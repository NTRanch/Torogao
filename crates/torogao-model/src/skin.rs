//! Skin and animation data: the document-level tables a
//! [`crate::document::Document`] carries beside its parts.
//!
//! A [`Skeleton`] is a named joint hierarchy in *bind pose*:
//! each [`Joint`] carries a local TRS (translation, xyzw
//! rotation quaternion, scale), an optional parent index into
//! the same skeleton, and an optional inverse bind matrix.
//! A mesh binds to a skeleton by table index (`Mesh::skin`)
//! and carries per-vertex joint indices and weights parallel
//! to its verts (`Mesh::joints` / `Mesh::skin_weights`, the
//! glTF JOINTS_0 / WEIGHTS_0 pair).
//!
//! An [`Animation`] is a named set of [`Channel`]s. A channel
//! samples one property (translation / rotation / scale of a
//! part or a joint, or a part's morph weights) over time.
//!
//! All values here live in the crate's own space: Z-up scene
//! units, the same space part geometry lives in. The GLB
//! importer converts glTF (Y-up) joint data into this space
//! and the exporter converts back, so a skeleton means the
//! same thing however it was authored. Inverse bind matrices
//! are stored column-major (the glTF accessor layout) in
//! crate space.
//!
//! Data behaviour (declared, and implemented in `ops`/`dsl`):
//! transforms of a mesh never touch its skin data — weights
//! are bind-space independent, and joint indices name skeleton
//! joints, not positions. Topology operations clear the skin
//! binding and the per-vertex arrays (provenance is lost),
//! reported by a `skin-cleared:` observation line, the same
//! discipline as morph targets. Weld keeps the first
//! occurrence's skin row, like its morph deltas.

use crate::document::OpError;
use crate::mesh::Mesh;

fn refused(msg: impl Into<String>) -> OpError {
    OpError::Refused(msg.into())
}

/// One joint of a skeleton, in bind pose.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub name: String,
    /// Index of the parent joint in the same skeleton, or
    /// `None` for a root joint.
    pub parent: Option<u32>,
    pub translation: [f64; 3],
    /// xyzw quaternion.
    pub rotation: [f64; 4],
    pub scale: [f64; 3],
    /// Inverse bind matrix, column-major, in crate space.
    /// `None` means "not carried": at GLB export it is
    /// computed from the bind-pose world TRS (see
    /// [`compute_inverse_bind`]).
    pub inverse_bind: Option<[f64; 16]>,
}

impl Joint {
    /// A joint with identity rotation, unit scale and no
    /// carried inverse bind matrix.
    pub fn new(name: &str, parent: Option<u32>, translation: [f64; 3]) -> Joint {
        Joint {
            name: name.to_string(),
            parent,
            translation,
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
            inverse_bind: None,
        }
    }
}

/// A named joint hierarchy (one glTF `skin`).
#[derive(Clone, Debug, PartialEq)]
pub struct Skeleton {
    pub name: String,
    pub joints: Vec<Joint>,
}

impl Skeleton {
    /// The index of the joint named `name`, if any.
    pub fn joint_index(&self, name: &str) -> Option<u32> {
        self.joints
            .iter()
            .position(|j| j.name == name)
            .map(|i| i as u32)
    }
}

/// What an animation channel animates.
#[derive(Clone, Debug, PartialEq)]
pub enum AnimTarget {
    /// A part's node TRS (the part name).
    Part(String),
    /// A joint's TRS: (skeleton name, joint name).
    Joint(String, String),
    /// A part's morph weights (the part name).
    MorphWeights(String),
}

/// Which property a channel samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimPath {
    Translation,
    Rotation,
    Scale,
    Weights,
}

impl AnimPath {
    /// The glTF channel path string.
    pub fn as_str(&self) -> &'static str {
        match self {
            AnimPath::Translation => "translation",
            AnimPath::Rotation => "rotation",
            AnimPath::Scale => "scale",
            AnimPath::Weights => "weights",
        }
    }

    pub fn parse(s: &str) -> Option<AnimPath> {
        match s {
            "translation" => Some(AnimPath::Translation),
            "rotation" => Some(AnimPath::Rotation),
            "scale" => Some(AnimPath::Scale),
            "weights" => Some(AnimPath::Weights),
            _ => None,
        }
    }
}

/// Sampled values of one channel, one entry per key (times
/// three entries per key for cubic-spline interpolation:
/// in-tangent, value, out-tangent — the tangent data is
/// carried opaquely).
#[derive(Clone, Debug, PartialEq)]
pub enum AnimValues {
    Vec3s(Vec<[f32; 3]>),
    Quats(Vec<[f32; 4]>),
    /// Flattened per-key weight vectors: key `k`'s weights
    /// are `v[k * weight_count .. (k + 1) * weight_count]`
    /// (times three for cubic-spline).
    Scalars(Vec<f32>),
}

impl AnimValues {
    /// Number of stored entries (keys × 3 for cubic data is
    /// the caller's concern; this is the raw vector length).
    pub fn len(&self) -> usize {
        match self {
            AnimValues::Vec3s(v) => v.len(),
            AnimValues::Quats(v) => v.len(),
            AnimValues::Scalars(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Sampler interpolation (glTF `interpolation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Step,
    Linear,
    CubicSpline,
}

impl Interpolation {
    pub fn as_str(&self) -> &'static str {
        match self {
            Interpolation::Step => "STEP",
            Interpolation::Linear => "LINEAR",
            Interpolation::CubicSpline => "CUBICSPLINE",
        }
    }

    pub fn parse(s: &str) -> Option<Interpolation> {
        match s {
            "STEP" => Some(Interpolation::Step),
            "LINEAR" => Some(Interpolation::Linear),
            "CUBICSPLINE" => Some(Interpolation::CubicSpline),
            _ => None,
        }
    }

    /// Stored values per key: cubic-spline carries an
    /// in-tangent, the value and an out-tangent.
    pub fn factor(&self) -> usize {
        match self {
            Interpolation::CubicSpline => 3,
            _ => 1,
        }
    }
}

/// One animation channel: a sampler plus its target.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub target: AnimTarget,
    pub path: AnimPath,
    /// Key times in seconds, strictly increasing, non-empty.
    pub times: Vec<f32>,
    pub values: AnimValues,
    /// Weights per key; only meaningful when `values` is
    /// `Scalars` (a weights channel), where it must be >= 1.
    pub weight_count: usize,
    pub interpolation: Interpolation,
}

/// A named animation (one glTF `animations` entry).
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub channels: Vec<Channel>,
}

impl Animation {
    /// The animation's duration: the largest last-key time
    /// over its channels (0 for no channels).
    pub fn duration(&self) -> f32 {
        self.channels
            .iter()
            .filter_map(|c| c.times.last().copied())
            .fold(0.0f32, f32::max)
    }
}

// ----------------------------------------------------------------
// Validation (the checks that need more than one mesh in view)
// ----------------------------------------------------------------

/// The shape invariants of one channel, decidable from the
/// channel alone: times non-empty, finite and strictly
/// increasing; the values kind matches the path; the value
/// count matches the key count (× 3 for cubic-spline).
pub fn check_channel_shape(channel: &Channel) -> Result<(), OpError> {
    let label = match &channel.target {
        AnimTarget::Part(n) => format!("part '{n}'"),
        AnimTarget::Joint(s, j) => format!("joint '{s}/{j}'"),
        AnimTarget::MorphWeights(n) => format!("morph weights of part '{n}'"),
    };
    if channel.times.is_empty() {
        return Err(refused(format!(
            "animation channel on {label} refused: no key times"
        )));
    }
    for (i, t) in channel.times.iter().enumerate() {
        if !t.is_finite() {
            return Err(refused(format!(
                "animation channel on {label} refused: key time {i} is not finite"
            )));
        }
        if i > 0 && t <= &channel.times[i - 1] {
            return Err(refused(format!(
                "animation channel on {label} refused: key times are not strictly increasing (time {i} is {t} after {})",
                channel.times[i - 1]
            )));
        }
    }
    let keys = channel.times.len() * channel.interpolation.factor();
    match channel.path {
        AnimPath::Translation | AnimPath::Scale => match &channel.values {
            AnimValues::Vec3s(v) if v.len() == keys => {}
            AnimValues::Vec3s(v) => {
                return Err(refused(format!(
                    "animation channel on {label} refused: {} vec3 values for {} keys (path {})",
                    v.len(),
                    keys,
                    channel.path.as_str()
                )));
            }
            _ => {
                return Err(refused(format!(
                    "animation channel on {label} refused: path {} needs vec3 values",
                    channel.path.as_str()
                )));
            }
        },
        AnimPath::Rotation => match &channel.values {
            AnimValues::Quats(v) if v.len() == keys => {}
            AnimValues::Quats(v) => {
                return Err(refused(format!(
                    "animation channel on {label} refused: {} quaternion values for {} keys (path rotation)",
                    v.len(),
                    keys
                )));
            }
            _ => {
                return Err(refused(format!(
                    "animation channel on {label} refused: path rotation needs quaternion values"
                )));
            }
        },
        AnimPath::Weights => match &channel.values {
            AnimValues::Scalars(v) => {
                if channel.weight_count == 0 {
                    return Err(refused(format!(
                        "animation channel on {label} refused: weights channel has weight_count 0"
                    )));
                }
                if v.len() != keys * channel.weight_count {
                    return Err(refused(format!(
                        "animation channel on {label} refused: {} scalar values for {} keys x {} weights",
                        v.len(),
                        keys,
                        channel.weight_count
                    )));
                }
            }
            _ => {
                return Err(refused(format!(
                    "animation channel on {label} refused: path weights needs scalar values"
                )));
            }
        },
    }
    // Finite values, whatever the kind.
    let finite = match &channel.values {
        AnimValues::Vec3s(v) => v.iter().all(|x| x.iter().all(|c| c.is_finite())),
        AnimValues::Quats(v) => v.iter().all(|x| x.iter().all(|c| c.is_finite())),
        AnimValues::Scalars(v) => v.iter().all(|c| c.is_finite()),
    };
    if !finite {
        return Err(refused(format!(
            "animation channel on {label} refused: a sampled value is not finite"
        )));
    }
    // Path/target coherence: weights paths belong on morph
    // targets; TRS paths belong on parts and joints.
    match (&channel.target, channel.path) {
        (AnimTarget::MorphWeights(_), AnimPath::Weights) => {}
        (AnimTarget::MorphWeights(_), p) => {
            return Err(refused(format!(
                "animation channel on {label} refused: path {} cannot target morph weights (only the weights path can)",
                p.as_str()
            )));
        }
        (_, AnimPath::Weights) => {
            return Err(refused(format!(
                "animation channel on {label} refused: the weights path needs a morph-weights target"
            )));
        }
        _ => {}
    }
    Ok(())
}

/// The mesh-local skin data discipline, as failure lines
/// (empty when the data is lawful): the joint and weight
/// arrays are present together or not at all, parallel to
/// verts; every weight is finite and non-negative; each
/// row sums to 1 (within 1e-3) or is all zero (an unbound
/// vertex). Shared by the invariant gate
/// ([`crate::mesh::check_invariants`]) and GLB export
/// validation — export checks the skin data only, never
/// the authored-mesh geometric gate (imported game meshes
/// lawfully carry degenerate faces and open edges).
pub fn skin_row_failures(mesh: &Mesh) -> Vec<String> {
    let mut failures = Vec::new();
    match (&mesh.joints, &mesh.skin_weights) {
        (Some(_), None) => failures.push(
            "skin joints are present without skin weights (the two arrays are carried together)"
                .to_string(),
        ),
        (None, Some(_)) => failures.push(
            "skin weights are present without skin joints (the two arrays are carried together)"
                .to_string(),
        ),
        (Some(joints), Some(skin_weights)) => {
            if joints.len() != mesh.verts.len() {
                failures.push(format!(
                    "skin joints has {} entries for {} vertices (joints must parallel verts)",
                    joints.len(),
                    mesh.verts.len()
                ));
            }
            if skin_weights.len() != mesh.verts.len() {
                failures.push(format!(
                    "skin weights has {} entries for {} vertices (weights must parallel verts)",
                    skin_weights.len(),
                    mesh.verts.len()
                ));
            }
            for (i, row) in skin_weights.iter().enumerate() {
                if !row.iter().all(|c| c.is_finite()) {
                    failures.push(format!("skin weight row {i} has a non-finite weight"));
                    continue;
                }
                if row.iter().any(|c| *c < 0.0) {
                    failures.push(format!(
                        "skin weight row {i} has a negative weight (skin weights are never negative)"
                    ));
                    continue;
                }
                let sum: f32 = row.iter().sum();
                if sum != 0.0 && (sum - 1.0).abs() > 1e-3 {
                    failures.push(format!(
                        "skin weight row {i} sums to {sum}, not 1 (rows must be normalised, or all zero for an unbound vertex)"
                    ));
                }
            }
        }
        (None, None) => {}
    }
    failures
}

/// The document-visible skin checks for one part: its skin
/// index names a skeleton in the table, and every per-vertex
/// joint index names a joint of that skeleton. (The
/// mesh-local checks — lengths, weight rows — live in
/// [`skin_row_failures`].)
pub fn check_skin_binding(
    part_name: &str,
    mesh: &Mesh,
    skeletons: &[Skeleton],
) -> Result<(), OpError> {
    let Some(skin_idx) = mesh.skin else {
        return Ok(());
    };
    let Some(skeleton) = skeletons.get(skin_idx as usize) else {
        return Err(refused(format!(
            "part '{part_name}' skin validation refused: skin index {skin_idx} has no skeleton (the document carries {} skeleton(s))",
            skeletons.len()
        )));
    };
    if let Some(joints) = &mesh.joints {
        for (vi, row) in joints.iter().enumerate() {
            for &j in row {
                if (j as usize) >= skeleton.joints.len() {
                    return Err(refused(format!(
                        "part '{part_name}' skin validation refused: vertex {vi} references joint index {j}, but skeleton '{}' has {} joint(s)",
                        skeleton.name,
                        skeleton.joints.len()
                    )));
                }
            }
        }
    }
    Ok(())
}

/// The document-visible animation checks: every channel is
/// shape-valid and its target exists — a part target names a
/// part of the document, a joint target names a skeleton and
/// a joint in it, a morph-weights target names a part whose
/// morph target count equals the channel's weight count.
pub fn check_animation(
    anim: &Animation,
    parts: &dyn Fn(&str) -> Option<std::sync::Arc<Mesh>>,
    skeletons: &[Skeleton],
) -> Result<(), OpError> {
    for channel in &anim.channels {
        check_channel_shape(channel)?;
        match &channel.target {
            AnimTarget::Part(name) => {
                if parts(name).is_none() {
                    return Err(refused(format!(
                        "animation '{}' refused: channel targets unknown part '{name}'",
                        anim.name
                    )));
                }
            }
            AnimTarget::Joint(skel_name, joint_name) => {
                let Some(skel) = skeletons.iter().find(|s| &s.name == skel_name) else {
                    return Err(refused(format!(
                        "animation '{}' refused: channel targets unknown skeleton '{skel_name}'",
                        anim.name
                    )));
                };
                if skel.joint_index(joint_name).is_none() {
                    return Err(refused(format!(
                        "animation '{}' refused: skeleton '{skel_name}' has no joint '{joint_name}'",
                        anim.name
                    )));
                }
            }
            AnimTarget::MorphWeights(name) => {
                let Some(mesh) = parts(name) else {
                    return Err(refused(format!(
                        "animation '{}' refused: weights channel targets unknown part '{name}'",
                        anim.name
                    )));
                };
                if mesh.targets.len() != channel.weight_count {
                    return Err(refused(format!(
                        "animation '{}' refused: weights channel for part '{name}' carries {} weights per key, but the part has {} morph target(s)",
                        anim.name,
                        channel.weight_count,
                        mesh.targets.len()
                    )));
                }
            }
        }
    }
    Ok(())
}

// ----------------------------------------------------------------
// Matrix and quaternion helpers (row-major 4x4, column vectors)
// ----------------------------------------------------------------

/// Row-major 4x4 matrix, applied to column vectors — the same
/// convention as the GLB importer's walk matrices.
pub type Mat4 = [[f64; 4]; 4];

pub const MAT_IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] =
                a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + a[i][3] * b[3][j];
        }
    }
    out
}

/// Compose `T * R * S` from a joint's local TRS (crate space).
pub fn mat_from_trs(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> Mat4 {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r: Mat4 = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
            0.0,
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
            0.0,
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
        ],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut scale_m = MAT_IDENTITY;
    scale_m[0][0] = s[0];
    scale_m[1][1] = s[1];
    scale_m[2][2] = s[2];
    let mut m = mat_mul(&r, &scale_m);
    m[0][3] = t[0];
    m[1][3] = t[1];
    m[2][3] = t[2];
    m
}

/// General 4x4 inverse (Gauss-Jordan with partial pivoting);
/// `None` when the matrix is singular.
pub fn mat_inverse(m: &Mat4) -> Option<Mat4> {
    let mut a = *m;
    let mut inv = MAT_IDENTITY;
    for col in 0..4 {
        // Pivot: the largest-magnitude entry in this column
        // at or below the diagonal.
        let mut pivot = col;
        for row in (col + 1)..4 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() < 1e-300 {
            return None;
        }
        if pivot != col {
            a.swap(pivot, col);
            inv.swap(pivot, col);
        }
        let d = a[col][col];
        for j in 0..4 {
            a[col][j] /= d;
            inv[col][j] /= d;
        }
        for row in 0..4 {
            if row == col {
                continue;
            }
            let f = a[row][col];
            if f == 0.0 {
                continue;
            }
            for j in 0..4 {
                a[row][j] -= f * a[col][j];
                inv[row][j] -= f * inv[col][j];
            }
        }
    }
    Some(inv)
}

/// Pack a row-major matrix into glTF's column-major layout.
pub fn mat_to_col_major(m: &Mat4) -> [f64; 16] {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = m[row][col];
        }
    }
    out
}

/// Unpack glTF's column-major layout into a row-major matrix.
pub fn mat_from_col_major(v: &[f64; 16]) -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for col in 0..4 {
        for row in 0..4 {
            m[row][col] = v[col * 4 + row];
        }
    }
    m
}

/// The axis conversion between glTF space and crate space,
/// as a rotation: crate `(x, y, z)` is glTF `(x, -z, y)`.
/// As a matrix on column vectors this is a +90-degree
/// rotation about X.
const AXIS_P: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, -1.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

const AXIS_P_INV: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Conjugate a glTF-space matrix into crate space:
/// `P * M * P^-1`.
pub fn mat_gltf_to_crate(m: &Mat4) -> Mat4 {
    mat_mul(&mat_mul(&AXIS_P, m), &AXIS_P_INV)
}

/// Conjugate a crate-space matrix back into glTF space:
/// `P^-1 * M * P`.
pub fn mat_crate_to_gltf(m: &Mat4) -> Mat4 {
    mat_mul(&mat_mul(&AXIS_P_INV, m), &AXIS_P)
}

/// Hamilton product of two xyzw quaternions.
pub fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Convert a glTF-space TRS into crate space: the point map
/// `(x, -z, y)` for the translation, the y/z axis swap for
/// the scale, and for the rotation the closed form of
/// conjugation by the +90-degree X rotation,
/// `(x, y, z, w) -> (x, -z, y, w)`. The closed form is a
/// signed permutation of the components — bit-exact, so a
/// TRS round-trips exactly (a quaternion product through
/// FRAC_1_SQRT_2 would drift by an ulp and break export
/// byte-stability).
pub fn trs_gltf_to_crate(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> ([f64; 3], [f64; 4], [f64; 3]) {
    (
        [t[0], -t[2], t[1]],
        [q[0], -q[2], q[1], q[3]],
        [s[0], s[2], s[1]],
    )
}

/// Convert a crate-space TRS back into glTF space (the exact
/// inverse of [`trs_gltf_to_crate`]): rotation conjugation
/// closed form `(x, y, z, w) -> (x, z, -y, w)`.
pub fn trs_crate_to_gltf(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> ([f64; 3], [f64; 4], [f64; 3]) {
    (
        [t[0], t[2], -t[1]],
        [q[0], q[2], -q[1], q[3]],
        [s[0], s[2], s[1]],
    )
}

/// A joint's bind-pose world matrix (crate space): its local
/// TRS composed up the parent chain to the skeleton root.
/// A parent cycle or out-of-range parent (both refused
/// elsewhere) stops the climb at the identity.
pub fn joint_world(skeleton: &Skeleton, joint: usize) -> Mat4 {
    let mut chain: Vec<usize> = Vec::new();
    let mut cur = Some(joint);
    while let Some(i) = cur {
        if chain.contains(&i) || i >= skeleton.joints.len() {
            break;
        }
        chain.push(i);
        cur = skeleton.joints[i].parent.map(|p| p as usize);
    }
    let mut world = MAT_IDENTITY;
    for &i in chain.iter().rev() {
        let j = &skeleton.joints[i];
        world = mat_mul(&world, &mat_from_trs(j.translation, j.rotation, j.scale));
    }
    world
}

/// The inverse bind matrix computed from bind-pose world TRS
/// (the export fallback for a joint that carries none):
/// column-major, crate space. A singular bind pose yields
/// the identity (a degenerate skeleton the invariant gate
/// refuses elsewhere; export never panics on it).
pub fn compute_inverse_bind(skeleton: &Skeleton, joint: usize) -> [f64; 16] {
    match mat_inverse(&joint_world(skeleton, joint)) {
        Some(inv) => mat_to_col_major(&inv),
        None => mat_to_col_major(&MAT_IDENTITY),
    }
}
