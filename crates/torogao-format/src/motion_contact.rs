//! Two-body contact: declared relations between named anchors
//! on two rigs, solved by a bounded corrector (G-9).
//!
//! Contact in this estate is not emergent collision physics.
//! A contact set (`torogao-motion-contact/0`) declares
//! relations — hold, press, approach, clear — between named
//! anchors (`torogao-motion-contact-anchors/0`) on two frozen
//! clips' rigs, with spans and bands, exactly as a clip
//! declares motion. The corrector solves toward the declared
//! relations in a fixed hierarchy — root offsets, then limb
//! correction through the G-4 two-bone solver, then head/neck
//! through the G-4 look-at solver — and emits two new
//! artefacts: an offset document
//! (`torogao-motion-contact-offsets/0`) and a contact-event
//! trace (`torogao-motion-contact-trace/0`) whose events and
//! pressure proxy feed frame-indexed G-2 parameters. The
//! frozen input clips are never mutated; a solved staging is
//! a new artefact (motion-clip/2 law).
//!
//! The measurement instrument is the prep lane's validated
//! instrument, re-expressed without re-litigation (prep
//! record `animation-gap-g9-20261211`, sealed; instrument
//! source `tools/g9_contact.py`):
//!
//! - FK convention (b): clip joint rotations are pose-bone
//!   local quaternions in the bone's rest-oriented local
//!   frame — local = T_rest × R_rest × R_key. The
//!   replace-rotation convention inverts the arms and is
//!   refused by the record's validation numbers.
//! - Staging: the clip Hips translation binds as a root
//!   offset delta (x, y − 0.98, 0) in glTF axes, added to the
//!   role's base offset.
//! - Governing geometry: true LBS-skinned BODY shells (mesh
//!   0 of each GLB). Surface gap = minimum cross-body
//!   vertex–vertex distance (an upper bound, biased by up to
//!   one vertex spacing, ~10–20 mm on these meshes).
//!   Insideness: for each body vertex, the nearest body
//!   vertex of the other body within the 30 mm probe band;
//!   the sign is (p − q) · radial_outward(q), where
//!   radial_outward(q) is the direction from q's dominant
//!   joint position to q — winding-independent, because
//!   these GLBs carry a split-orientation lineage that
//!   inverts stored/winding normals on the torso. Depth is
//!   the nearest-vertex distance: a lower bound, trusted
//!   only within the probe band. Hair/garment shells are
//!   counted per frame as evidence, never classified.
//! - Authored zone (the completed rule, Spine1 included):
//!   the behind role's arm chain (Arm, ForeArm, Hand, all
//!   finger joints) against the front role's torso joints
//!   {Hips, Spine, Spine1, Spine2, LeftUpLeg, RightUpLeg},
//!   and symmetrically. Head×head is not an authored zone.
//! - Classification per frame: an unexplained inside vertex
//!   deeper than 5 mm makes the frame interpenetrating; else
//!   authored insideness present, or gap ≤ 20 mm, makes it
//!   contact-plausible; else clear.
//!
//! Determinism: integer frames everywhere, fixed iteration
//! orders and caps, no wall-clock or hash-order dependence;
//! twin runs of the corrector are byte-identical.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ik::{solve_look_at, solve_two_bone};
use crate::jsonfmt::to_d_json;

// ---------------------------------------------------------------------
// Formats and constants (the instrument's numbers, of record).
// ---------------------------------------------------------------------

/// The contact-set document format this module reads.
pub const CONTACT_FORMAT: &str = "torogao-motion-contact/0";
/// The anchor-set document format this module reads.
pub const ANCHORS_FORMAT: &str = "torogao-motion-contact-anchors/0";
/// The offset document format the corrector emits.
pub const OFFSETS_FORMAT: &str = "torogao-motion-contact-offsets/0";
/// The contact-event trace format the corrector emits.
pub const TRACE_FORMAT: &str = "torogao-motion-contact-trace/0";
/// The check-report format.
pub const CHECK_FORMAT: &str = "torogao-motion-contact-check/0";

/// Insideness probe band (metres). Depths saturate here.
pub const INSIDE_PROBE_M: f64 = 0.030;
/// An unexplained inside vertex deeper than this (metres)
/// classifies its frame interpenetrating.
pub const PEN_TOL_M: f64 = 0.005;
/// Surface gap at or below this (metres) is contact.
pub const CONTACT_GAP_M: f64 = 0.020;
/// Authored insideness may not exceed this (metres).
pub const AUTHORED_DEPTH_OK_M: f64 = 0.030;
/// Per-frame root-offset magnitude cap (metres).
pub const SOLVE_CAP_M: f64 = 0.20;
/// Corrector rounds cap (root → IK → look-at per round).
pub const CORRECTOR_ROUNDS_MAX: usize = 4;
/// Palm-target inner iterations per hold pair per round.
pub const PALM_INNER_MAX: usize = 3;
/// Neck-swing bisection iterations (fixed, deterministic).
pub const SWING_BISECT_STEPS: usize = 48;
/// Neck-swing angle cap (radians).
pub const SWING_CAP_RAD: f64 = 0.70;
/// Declared-beat band (metres): the B1 gate's tolerance on
/// an approach pair's beat distance (VERDICT-PACK-SPEC).
/// The corrector's charter (G-9 charter spike, 2026-12-12)
/// binds postsolve to this band at beat frames.
pub const BEAT_BAND_M: f64 = 0.010;
/// Root-step beat-projection bisection iterations (fixed,
/// deterministic; mirrors the neck-swing discipline).
pub const BEAT_PROJECT_BISECT_STEPS: usize = 48;
/// Beat-settle servo bound (metres): the largest root-axis
/// adjustment the settle step may apply at a beat frame.
pub const BEAT_SERVO_MAX_M: f64 = 0.05;
/// Beat-settle aim margin (metres): the settle step aims
/// this far inside the violated band edge, so the offsets
/// read-back lands inside the band, not on its boundary.
pub const BEAT_SETTLE_MARGIN_M: f64 = 0.00025;
/// Largest input document accepted (bytes).
pub const INPUT_BYTES_MAX: usize = 64 * 1024 * 1024;

// ---------------------------------------------------------------------
// Errors.
// ---------------------------------------------------------------------

/// A motion-contact refusal: a stable machine-readable code
/// plus a human-readable explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactError {
    code: String,
    message: String,
}

impl ContactError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> ContactError {
        ContactError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-CONTACT-UNKNOWN-ANCHOR`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ContactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ContactError {}

/// The result type every motion-contact operation returns.
pub type ContactResult<T> = Result<T, ContactError>;

fn refuse<T>(code: &str, message: impl Into<String>) -> ContactResult<T> {
    Err(ContactError::new(code, message.into()))
}

// ---------------------------------------------------------------------
// Small vector / quaternion / matrix algebra (f64, row-major).
// ---------------------------------------------------------------------

/// A 3-vector in metres.
pub type V3 = [f64; 3];
/// A quaternion, (x, y, z, w).
pub type Quat = [f64; 4];

fn v_add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn v_sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn v_scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn v_dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn v_cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn v_len(a: V3) -> f64 {
    v_dot(a, a).sqrt()
}
fn v_norm(a: V3) -> V3 {
    let l = v_len(a);
    if l == 0.0 {
        a
    } else {
        v_scale(a, 1.0 / l)
    }
}
fn v_dist(a: V3, b: V3) -> f64 {
    v_len(v_sub(a, b))
}

/// Quaternion product a × b (the instrument's `_qmul`).
fn q_mul(a: Quat, b: Quat) -> Quat {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        ax * bw + aw * bx + ay * bz - az * by,
        ay * bw + aw * by + az * bx - ax * bz,
        az * bw + aw * bz + ax * by - ay * bx,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn q_conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

fn q_norm(q: Quat) -> Quat {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l == 0.0 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        [q[0] / l, q[1] / l, q[2] / l, q[3] / l]
    }
}

/// Rotates a vector by a unit quaternion.
fn q_rotate(q: Quat, v: V3) -> V3 {
    let r = q_mul(q_mul(q, [v[0], v[1], v[2], 0.0]), q_conj(q));
    [r[0], r[1], r[2]]
}

/// The rotation matrix of a quaternion (the instrument's
/// `quat_mat`).
fn quat_mat3(q: Quat) -> [[f64; 3]; 3] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

/// A 4×4 matrix, row-major: p' = M · p.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    /// Rows.
    pub m: [[f64; 4]; 4],
}

impl Mat4 {
    /// The identity matrix.
    pub fn identity() -> Mat4 {
        let mut m = [[0.0; 4]; 4];
        for (i, row) in m.iter_mut().enumerate() {
            row[i] = 1.0;
        }
        Mat4 { m }
    }

    /// Compose T × R × S (the instrument's `trs`).
    pub fn trs(t: V3, q: Quat, s: V3) -> Mat4 {
        let r = quat_mat3(q);
        let mut m = [[0.0; 4]; 4];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] = r[i][j] * s[j];
            }
            m[i][3] = t[i];
        }
        m[3][3] = 1.0;
        Mat4 { m }
    }

    /// A pure translation matrix.
    pub fn translation(t: V3) -> Mat4 {
        let mut m = Mat4::identity();
        m.m[0][3] = t[0];
        m.m[1][3] = t[1];
        m.m[2][3] = t[2];
        m
    }

    /// Matrix product self · other.
    pub fn mul(&self, other: &Mat4) -> Mat4 {
        let mut out = [[0.0; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                let mut acc = 0.0;
                for k in 0..4 {
                    acc += self.m[i][k] * other.m[k][j];
                }
                out[i][j] = acc;
            }
        }
        Mat4 { m: out }
    }

    /// Apply to a point (w = 1).
    pub fn apply_point(&self, p: V3) -> V3 {
        let m = &self.m;
        [
            m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
            m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
            m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
        ]
    }

    /// The translation column.
    pub fn translation_of(&self) -> V3 {
        [self.m[0][3], self.m[1][3], self.m[2][3]]
    }
}

/// The swing rotation taking unit direction `from` to unit
/// direction `to` (shortest arc; a deterministic perpendicular
/// axis when the directions are antiparallel).
fn swing_quat(from: V3, to: V3) -> Quat {
    let f = v_norm(from);
    let t = v_norm(to);
    let d = v_dot(f, t).clamp(-1.0, 1.0);
    if d > 1.0 - 1e-12 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    if d < -1.0 + 1e-12 {
        // Antiparallel: rotate π about the canonical axis
        // least aligned with `from` (deterministic).
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut best = axes[0];
        let mut best_dot = f64::INFINITY;
        for a in axes {
            let ad = v_dot(f, a).abs();
            if ad < best_dot {
                best_dot = ad;
                best = a;
            }
        }
        let axis = v_norm(v_cross(f, best));
        return [axis[0], axis[1], axis[2], 0.0];
    }
    let axis = v_cross(f, t);
    let s = ((1.0 + d) * 2.0).sqrt();
    let inv = 1.0 / s;
    q_norm([
        axis[0] * inv,
        axis[1] * inv,
        axis[2] * inv,
        0.5 * s,
    ])
}

/// Quaternion from a pure rotation matrix (trace method with
/// deterministic branch order).
fn quat_from_mat3(r: [[f64; 3]; 3]) -> Quat {
    let trace = r[0][0] + r[1][1] + r[2][2];
    let q = if trace > 0.0 {
        let s = ((trace + 1.0) * 2.0).sqrt();
        let inv = 1.0 / s;
        [
            (r[2][1] - r[1][2]) * inv,
            (r[0][2] - r[2][0]) * inv,
            (r[1][0] - r[0][1]) * inv,
            0.25 * s,
        ]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = ((1.0 + r[0][0] - r[1][1] - r[2][2]) * 2.0).sqrt();
        let inv = 1.0 / s;
        [
            0.25 * s,
            (r[0][1] + r[1][0]) * inv,
            (r[0][2] + r[2][0]) * inv,
            (r[2][1] - r[1][2]) * inv,
        ]
    } else if r[1][1] > r[2][2] {
        let s = ((1.0 + r[1][1] - r[0][0] - r[2][2]) * 2.0).sqrt();
        let inv = 1.0 / s;
        [
            (r[0][1] + r[1][0]) * inv,
            0.25 * s,
            (r[1][2] + r[2][1]) * inv,
            (r[0][2] - r[2][0]) * inv,
        ]
    } else {
        let s = ((1.0 + r[2][2] - r[0][0] - r[1][1]) * 2.0).sqrt();
        let inv = 1.0 / s;
        [
            (r[0][2] + r[2][0]) * inv,
            (r[1][2] + r[2][1]) * inv,
            0.25 * s,
            (r[1][0] - r[0][1]) * inv,
        ]
    };
    q_norm(q)
}

/// Spherical interpolation, the instrument's `_slerp`
/// (short arc, normalised-lerp above cos θ > 0.9995).
fn slerp(a: Quat, b: Quat, t: f64) -> Quat {
    let mut b = b;
    let mut d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if d < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
        d = -d;
    }
    if d > 0.9995 {
        return q_norm([
            a[0] + t * (b[0] - a[0]),
            a[1] + t * (b[1] - a[1]),
            a[2] + t * (b[2] - a[2]),
            a[3] + t * (b[3] - a[3]),
        ]);
    }
    let th = d.min(1.0).acos();
    let s = th.sin();
    let wa = ((1.0 - t) * th).sin() / s;
    let wb = (t * th).sin() / s;
    [
        wa * a[0] + wb * b[0],
        wa * a[1] + wb * b[1],
        wa * a[2] + wb * b[2],
        wa * a[3] + wb * b[3],
    ]
}

// ---------------------------------------------------------------------
// GLB loading.
// ---------------------------------------------------------------------

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

struct GlbParts {
    json: Value,
    bin: Vec<u8>,
}

fn parse_glb(bytes: &[u8]) -> ContactResult<GlbParts> {
    if bytes.len() > INPUT_BYTES_MAX {
        return refuse(
            "TG-CONTACT-TOO-LARGE",
            format!("GLB is {} bytes, over the limit", bytes.len()),
        );
    }
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return refuse("TG-CONTACT-BAD-GLB", "not a GLB (bad magic)");
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return refuse(
            "TG-CONTACT-BAD-GLB",
            format!("GLB version {version}, expected 2"),
        );
    }
    let json_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let json_end = 20usize
        .checked_add(json_len)
        .filter(|e| *e <= bytes.len())
        .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "JSON chunk overruns file"))?;
    let json: Value = serde_json::from_slice(&bytes[20..json_end]).map_err(|e| {
        ContactError::new("TG-CONTACT-BAD-GLB", format!("GLB JSON unparseable: {e}"))
    })?;
    let mut bin = Vec::new();
    if json_end + 8 <= bytes.len() {
        let bin_len =
            u32::from_le_bytes([bytes[json_end], bytes[json_end + 1], bytes[json_end + 2], bytes[json_end + 3]])
                as usize;
        let bin_start = json_end + 8;
        let bin_end = bin_start
            .checked_add(bin_len)
            .filter(|e| *e <= bytes.len())
            .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "BIN chunk overruns file"))?;
        bin = bytes[bin_start..bin_end].to_vec();
    }
    Ok(GlbParts { json, bin })
}

/// Reads one accessor as f64 rows (or integer rows widened to
/// f64), honouring byteStride — the instrument's `accessor`.
fn read_accessor(g: &Value, bin: &[u8], idx: usize) -> ContactResult<Vec<Vec<f64>>> {
    let accessors = g
        .get("accessors")
        .and_then(Value::as_array)
        .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "GLB has no accessors"))?;
    let a = accessors.get(idx).ok_or_else(|| {
        ContactError::new("TG-CONTACT-BAD-GLB", format!("accessor {idx} missing"))
    })?;
    let views = g
        .get("bufferViews")
        .and_then(Value::as_array)
        .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "GLB has no bufferViews"))?;
    let bv_index = a
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "accessor has no bufferView"))?
        as usize;
    let bv = views.get(bv_index).ok_or_else(|| {
        ContactError::new("TG-CONTACT-BAD-GLB", format!("bufferView {bv_index} missing"))
    })?;
    let comp = a
        .get("componentType")
        .and_then(Value::as_u64)
        .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "accessor has no componentType"))?;
    let ncomp = match a.get("type").and_then(Value::as_str) {
        Some("SCALAR") => 1,
        Some("VEC2") => 2,
        Some("VEC3") => 3,
        Some("VEC4") => 4,
        Some("MAT4") => 16,
        other => {
            return refuse(
                "TG-CONTACT-BAD-GLB",
                format!("accessor type {other:?} unsupported"),
            )
        }
    };
    let count = a
        .get("count")
        .and_then(Value::as_u64)
        .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "accessor has no count"))?
        as usize;
    let comp_size = match comp {
        5120 | 5121 => 1usize,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => {
            return refuse(
                "TG-CONTACT-BAD-GLB",
                format!("componentType {comp} unsupported"),
            )
        }
    };
    let start = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize
        + a.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let stride = bv
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize)
        .filter(|s| *s != comp_size * ncomp)
        .unwrap_or(comp_size * ncomp);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = start + i * stride;
        let mut row = Vec::with_capacity(ncomp);
        for c in 0..ncomp {
            let o = base + c * comp_size;
            let v = match comp {
                5126 => {
                    let b = bin.get(o..o + 4).ok_or_else(|| {
                        ContactError::new("TG-CONTACT-BAD-GLB", "accessor overruns BIN")
                    })?;
                    f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64
                }
                5125 => {
                    let b = bin.get(o..o + 4).ok_or_else(|| {
                        ContactError::new("TG-CONTACT-BAD-GLB", "accessor overruns BIN")
                    })?;
                    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64
                }
                5123 => {
                    let b = bin.get(o..o + 2).ok_or_else(|| {
                        ContactError::new("TG-CONTACT-BAD-GLB", "accessor overruns BIN")
                    })?;
                    u16::from_le_bytes([b[0], b[1]]) as f64
                }
                5121 => *bin.get(o).ok_or_else(|| {
                    ContactError::new("TG-CONTACT-BAD-GLB", "accessor overruns BIN")
                })? as f64,
                5122 => {
                    let b = bin.get(o..o + 2).ok_or_else(|| {
                        ContactError::new("TG-CONTACT-BAD-GLB", "accessor overruns BIN")
                    })?;
                    i16::from_le_bytes([b[0], b[1]]) as f64
                }
                5120 => *bin.get(o).ok_or_else(|| {
                    ContactError::new("TG-CONTACT-BAD-GLB", "accessor overruns BIN")
                })? as i8 as f64,
                _ => unreachable!(),
            };
            row.push(v);
        }
        out.push(row);
    }
    Ok(out)
}

fn json_v3(v: Option<&Value>, default: V3) -> V3 {
    match v.and_then(Value::as_array) {
        Some(a) if a.len() == 3 => [
            a[0].as_f64().unwrap_or(default[0]),
            a[1].as_f64().unwrap_or(default[1]),
            a[2].as_f64().unwrap_or(default[2]),
        ],
        _ => default,
    }
}

fn json_quat(v: Option<&Value>) -> Quat {
    match v.and_then(Value::as_array) {
        Some(a) if a.len() == 4 => [
            a[0].as_f64().unwrap_or(0.0),
            a[1].as_f64().unwrap_or(0.0),
            a[2].as_f64().unwrap_or(0.0),
            a[3].as_f64().unwrap_or(1.0),
        ],
        _ => [0.0, 0.0, 0.0, 1.0],
    }
}

/// One node's rest data.
#[derive(Debug, Clone)]
struct NodeRest {
    name: Option<String>,
    translation: V3,
    rotation: Quat,
    scale: V3,
    matrix: Option<Mat4>,
    parent: Option<usize>,
}

/// A skinned rig loaded from a GLB: rest pose, skin, and the
/// body-shell vertex census the instrument governs.
#[derive(Debug, Clone)]
pub struct Rig {
    /// SHA-256 of the GLB file bytes.
    pub file_sha256: String,
    nodes: Vec<NodeRest>,
    /// Node indices in a parents-first traversal order.
    topo: Vec<usize>,
    /// Skin joint node indices, in skin order.
    pub joints: Vec<usize>,
    /// Joint names, in skin order.
    pub joint_names: Vec<String>,
    ibm: Vec<Mat4>,
    pos: Vec<V3>,
    joi: Vec<[usize; 4]>,
    wei: Vec<[f64; 4]>,
    /// Mesh index per vertex.
    pub vert_mesh: Vec<usize>,
    /// Dominant skin-joint index (into `joints`) per vertex.
    pub dom_joint: Vec<usize>,
    /// Dominant joint name per vertex.
    pub dom_name: Vec<String>,
    /// True for mesh-0 (BODY shell) vertices.
    pub body_vert: Vec<bool>,
}

impl Rig {
    /// Loads a rig from GLB bytes.
    pub fn load_glb(bytes: &[u8]) -> ContactResult<Rig> {
        let file_sha256 = sha256_hex(bytes);
        let GlbParts { json: g, bin } = parse_glb(bytes)?;
        let nodes_json = g
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "GLB has no nodes"))?;
        let mut nodes: Vec<NodeRest> = Vec::with_capacity(nodes_json.len());
        for n in nodes_json {
            let matrix = n.get("matrix").and_then(Value::as_array).map(|a| {
                // glTF stores column-major; the instrument
                // reshapes and transposes to row-major.
                let mut m = [[0.0; 4]; 4];
                for col in 0..4 {
                    for row in 0..4 {
                        m[row][col] = a[col * 4 + row].as_f64().unwrap_or(0.0);
                    }
                }
                Mat4 { m }
            });
            nodes.push(NodeRest {
                name: n.get("name").and_then(Value::as_str).map(str::to_string),
                translation: json_v3(n.get("translation"), [0.0, 0.0, 0.0]),
                rotation: json_quat(n.get("rotation")),
                scale: json_v3(n.get("scale"), [1.0, 1.0, 1.0]),
                matrix,
                parent: None,
            });
        }
        for (i, n) in nodes_json.iter().enumerate() {
            if let Some(children) = n.get("children").and_then(Value::as_array) {
                for c in children {
                    if let Some(ci) = c.as_u64() {
                        if let Some(child) = nodes.get_mut(ci as usize) {
                            child.parent = Some(i);
                        }
                    }
                }
            }
        }
        // Parents-first order: the instrument's stack DFS from
        // the scene roots (order among siblings is immaterial
        // to FK; parent-before-child is the invariant).
        let mut topo: Vec<usize> = Vec::with_capacity(nodes.len());
        let mut seen = vec![false; nodes.len()];
        let roots: Vec<usize> = g
            .get("scenes")
            .and_then(Value::as_array)
            .and_then(|s| s.first())
            .and_then(|s| s.get("nodes"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).map(|v| v as usize).collect())
            .unwrap_or_default();
        let mut stack: Vec<usize> = roots;
        while let Some(i) = stack.pop() {
            if i >= nodes.len() || seen[i] {
                continue;
            }
            seen[i] = true;
            topo.push(i);
            if let Some(children) = nodes_json[i].get("children").and_then(Value::as_array) {
                for c in children {
                    if let Some(ci) = c.as_u64() {
                        stack.push(ci as usize);
                    }
                }
            }
        }
        for (i, &was_seen) in seen.iter().enumerate() {
            if !was_seen {
                topo.push(i);
            }
        }
        let skins = g
            .get("skins")
            .and_then(Value::as_array)
            .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "GLB has no skins"))?;
        let skin = skins
            .first()
            .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "GLB skins empty"))?;
        let joints: Vec<usize> = skin
            .get("joints")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).map(|v| v as usize).collect())
            .unwrap_or_default();
        if joints.is_empty() {
            return refuse("TG-CONTACT-BAD-GLB", "skin has no joints");
        }
        let joint_names: Vec<String> = joints
            .iter()
            .map(|&j| {
                nodes
                    .get(j)
                    .and_then(|n| n.name.clone())
                    .unwrap_or_default()
            })
            .collect();
        let ibm_acc = skin
            .get("inverseBindMatrices")
            .and_then(Value::as_u64)
            .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-GLB", "skin has no IBMs"))?
            as usize;
        let ibm_rows = read_accessor(&g, &bin, ibm_acc)?;
        let mut ibm = Vec::with_capacity(joints.len());
        for row in ibm_rows.iter().take(joints.len()) {
            let mut m = [[0.0; 4]; 4];
            for col in 0..4 {
                for r in 0..4 {
                    m[r][col] = row[col * 4 + r];
                }
            }
            ibm.push(Mat4 { m });
        }
        // Vertices, in mesh order then primitive order (the
        // instrument's concatenation).
        let mut pos: Vec<V3> = Vec::new();
        let mut joi: Vec<[usize; 4]> = Vec::new();
        let mut wei: Vec<[f64; 4]> = Vec::new();
        let mut vert_mesh: Vec<usize> = Vec::new();
        let meshes = g
            .get("meshes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for (mi, mesh) in meshes.iter().enumerate() {
            let prims = mesh
                .get("primitives")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for pr in &prims {
                let attrs = pr.get("attributes");
                let (Some(p_idx), Some(j_idx), Some(w_idx)) = (
                    attrs.and_then(|a| a.get("POSITION")).and_then(Value::as_u64),
                    attrs.and_then(|a| a.get("JOINTS_0")).and_then(Value::as_u64),
                    attrs.and_then(|a| a.get("WEIGHTS_0")).and_then(Value::as_u64),
                ) else {
                    continue;
                };
                let p = read_accessor(&g, &bin, p_idx as usize)?;
                let j = read_accessor(&g, &bin, j_idx as usize)?;
                let w = read_accessor(&g, &bin, w_idx as usize)?;
                for i in 0..p.len() {
                    pos.push([p[i][0], p[i][1], p[i][2]]);
                    joi.push([
                        j[i][0] as usize,
                        j[i][1] as usize,
                        j[i][2] as usize,
                        j[i][3] as usize,
                    ]);
                    let mut wrow = [w[i][0], w[i][1], w[i][2], w[i][3]];
                    let sum: f64 = wrow.iter().sum();
                    if sum != 0.0 {
                        for x in wrow.iter_mut() {
                            *x /= sum;
                        }
                    }
                    wei.push(wrow);
                    vert_mesh.push(mi);
                }
            }
        }
        if pos.is_empty() {
            return refuse("TG-CONTACT-BAD-GLB", "no skinned vertices");
        }
        let mut dom_joint = Vec::with_capacity(pos.len());
        let mut dom_name = Vec::with_capacity(pos.len());
        for i in 0..pos.len() {
            let mut best = 0usize;
            for k in 1..4 {
                if wei[i][k] > wei[i][best] {
                    best = k;
                }
            }
            let dj = joi[i][best];
            dom_joint.push(dj);
            dom_name.push(joint_names.get(dj).cloned().unwrap_or_default());
        }
        let body_vert: Vec<bool> = vert_mesh.iter().map(|&m| m == 0).collect();
        Ok(Rig {
            file_sha256,
            nodes,
            topo,
            joints,
            joint_names,
            ibm,
            pos,
            joi,
            wei,
            vert_mesh,
            dom_joint,
            dom_name,
            body_vert,
        })
    }

    /// Node index by name.
    pub fn node_index(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name.as_deref() == Some(name))
    }

    /// Vertex count.
    pub fn vertex_count(&self) -> usize {
        self.pos.len()
    }

    /// Body-shell (mesh 0) vertex count.
    pub fn body_vertex_count(&self) -> usize {
        self.body_vert.iter().filter(|b| **b).count()
    }

    /// The rest local matrix of a node.
    fn local_rest(&self, i: usize) -> Mat4 {
        let n = &self.nodes[i];
        match n.matrix {
            Some(m) => m,
            None => Mat4::trs(n.translation, n.rotation, n.scale),
        }
    }

    /// Global matrices under a key-rotation override map
    /// (node index → key quaternion), FK convention (b):
    /// local = T × (R_rest × R_key) × S for overridden nodes.
    /// The result is indexed by node.
    pub fn globals_at(&self, rot_override: &BTreeMap<usize, Quat>) -> Vec<Mat4> {
        let mut glob: Vec<Mat4> = vec![Mat4::identity(); self.nodes.len()];
        for &i in &self.topo {
            let n = &self.nodes[i];
            let loc = match rot_override.get(&i) {
                Some(key) => Mat4::trs(
                    n.translation,
                    q_norm(q_mul(n.rotation, *key)),
                    n.scale,
                ),
                None => self.local_rest(i),
            };
            glob[i] = match n.parent {
                Some(p) => glob[p].mul(&loc),
                None => loc,
            };
        }
        glob
    }

    /// Global rotation quaternions under the same override
    /// map (pure rotation composition, for anchor frames and
    /// corrector algebra): Rg(j) = Rg(parent) × R_rest × R_key.
    pub fn global_quats_at(&self, rot_override: &BTreeMap<usize, Quat>) -> Vec<Quat> {
        let mut out: Vec<Quat> = vec![[0.0, 0.0, 0.0, 1.0]; self.nodes.len()];
        for &i in &self.topo {
            let n = &self.nodes[i];
            let local = match rot_override.get(&i) {
                Some(key) => q_norm(q_mul(n.rotation, *key)),
                None => n.rotation,
            };
            out[i] = match n.parent {
                Some(p) => q_norm(q_mul(out[p], local)),
                None => local,
            };
        }
        out
    }

    /// LBS-skinned vertex positions under global matrices:
    /// out[v] = Σ_k w_k · (G[joint_k] · IBM[joint_k]) · pos[v].
    pub fn skin(&self, glob: &[Mat4]) -> Vec<V3> {
        let mut joint_m: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for (j, &node) in self.joints.iter().enumerate() {
            joint_m.push(glob[node].mul(&self.ibm[j]));
        }
        let mut out = Vec::with_capacity(self.pos.len());
        for v in 0..self.pos.len() {
            let mut acc = [0.0; 3];
            for k in 0..4 {
                let w = self.wei[v][k];
                if w == 0.0 {
                    continue;
                }
                let p = joint_m[self.joi[v][k]].apply_point(self.pos[v]);
                acc[0] += w * p[0];
                acc[1] += w * p[1];
                acc[2] += w * p[2];
            }
            out.push(acc);
        }
        out
    }

    /// Joint positions (skin order) under global matrices.
    pub fn joint_positions(&self, glob: &[Mat4]) -> Vec<V3> {
        self.joints.iter().map(|&n| glob[n].translation_of()).collect()
    }
}

// ---------------------------------------------------------------------
// Clip sampling (the instrument's `eval_channel`, exactly).
// ---------------------------------------------------------------------

/// One sampled channel value.
#[derive(Debug, Clone, PartialEq)]
enum ChanValue {
    /// A vector value (3 = translation, 4 = quaternion).
    Vec(Vec<f64>),
    /// A scalar (parameter) value.
    Scalar(f64),
}

#[derive(Debug, Clone)]
struct ChanKey {
    frame: i64,
    step: bool,
    value: ChanValue,
}

#[derive(Debug, Clone)]
struct Channel {
    keys: Vec<ChanKey>,
}

/// Evaluates a channel at an integer frame: clamp outside
/// the key range; `step` holds the segment's first value;
/// 4-vectors slerp; other vectors and scalars lerp.
fn eval_channel(ch: &Channel, frame: i64) -> ChanValue {
    let ks = &ch.keys;
    if frame <= ks[0].frame {
        return ks[0].value.clone();
    }
    for i in 0..ks.len() - 1 {
        let (a, b) = (&ks[i], &ks[i + 1]);
        if a.frame <= frame && frame <= b.frame {
            if b.frame == a.frame || a.step {
                return a.value.clone();
            }
            let t = (frame - a.frame) as f64 / (b.frame - a.frame) as f64;
            return match (&a.value, &b.value) {
                (ChanValue::Vec(va), ChanValue::Vec(vb)) if va.len() == 4 && vb.len() == 4 => {
                    let qa = [va[0], va[1], va[2], va[3]];
                    let qb = [vb[0], vb[1], vb[2], vb[3]];
                    ChanValue::Vec(slerp(qa, qb, t).to_vec())
                }
                (ChanValue::Vec(va), ChanValue::Vec(vb)) => ChanValue::Vec(
                    va.iter().zip(vb.iter()).map(|(x, y)| x + (y - x) * t).collect(),
                ),
                (ChanValue::Scalar(x), ChanValue::Scalar(y)) => ChanValue::Scalar(x + (y - x) * t),
                _ => a.value.clone(),
            };
        }
    }
    ks[ks.len() - 1].value.clone()
}

/// A parsed motion-clip/2 document, reduced to the channels
/// the contact layer consumes (joint rotations, the Hips
/// translation, parameters).
#[derive(Debug, Clone)]
pub struct ClipSampler {
    /// The clip's declared rig pin (`sha256:…`).
    pub rig_pin: String,
    /// Clip range start frame.
    pub range_start: i64,
    /// Clip range end frame (frames run start..end, the
    /// instrument's convention).
    pub range_end: i64,
    rot: BTreeMap<usize, Channel>,
    hips: Option<Channel>,
    params: BTreeMap<String, Channel>,
}

impl ClipSampler {
    /// Parses a clip document against a rig (channel targets
    /// resolve to the rig's node indices).
    pub fn parse(doc: &Value, rig: &Rig) -> ContactResult<ClipSampler> {
        let rig_pin = doc
            .get("rig")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let range = doc.get("range");
        let range_start = range
            .and_then(|r| r.get("start"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let range_end = range
            .and_then(|r| r.get("end"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let channels = doc
            .get("channels")
            .and_then(Value::as_array)
            .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-CLIP", "clip has no channels"))?;
        let mut rot: BTreeMap<usize, Channel> = BTreeMap::new();
        let mut hips: Option<Channel> = None;
        let mut params: BTreeMap<String, Channel> = BTreeMap::new();
        for c in channels {
            let target = c.get("target");
            let kind = target.and_then(|t| t.get("kind")).and_then(Value::as_str);
            let name = target
                .and_then(|t| t.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let property = target
                .and_then(|t| t.get("property"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let keys_json = c.get("keys").and_then(Value::as_array);
            let Some(keys_json) = keys_json else { continue };
            if keys_json.is_empty() {
                continue;
            }
            let mut keys = Vec::with_capacity(keys_json.len());
            for k in keys_json {
                let frame = k.get("frame").and_then(Value::as_i64).ok_or_else(|| {
                    ContactError::new("TG-CONTACT-BAD-CLIP", "clip key frame is not an integer")
                })?;
                let step = k.get("interp").and_then(Value::as_str) == Some("step");
                let value = match k.get("value") {
                    Some(Value::Array(a)) => {
                        ChanValue::Vec(a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
                    }
                    Some(Value::Number(n)) => {
                        ChanValue::Scalar(n.as_f64().unwrap_or(0.0))
                    }
                    _ => {
                        return refuse("TG-CONTACT-BAD-CLIP", "clip key value has no value");
                    }
                };
                keys.push(ChanKey { frame, step, value });
            }
            let channel = Channel { keys };
            match kind {
                Some("joint") if property == "rotation" => {
                    if let Some(node) = rig.node_index(name) {
                        rot.insert(node, channel);
                    }
                }
                Some("joint") if property == "translation" => {
                    hips = Some(channel);
                }
                Some("parameter") => {
                    params.insert(name.to_string(), channel);
                }
                _ => {}
            }
        }
        Ok(ClipSampler {
            rig_pin,
            range_start,
            range_end,
            rot,
            hips,
            params,
        })
    }

    /// The clip's key-rotation override map at a frame (node
    /// index → key quaternion), before any corrector edits.
    pub fn base_overrides(&self, frame: i64) -> BTreeMap<usize, Quat> {
        let mut out = BTreeMap::new();
        for (node, ch) in &self.rot {
            if let ChanValue::Vec(v) = eval_channel(ch, frame) {
                if v.len() == 4 {
                    out.insert(*node, [v[0], v[1], v[2], v[3]]);
                }
            }
        }
        out
    }

    /// The Hips translation at a frame.
    pub fn hips_translation(&self, frame: i64) -> V3 {
        match &self.hips {
            Some(ch) => match eval_channel(ch, frame) {
                ChanValue::Vec(v) if v.len() == 3 => [v[0], v[1], v[2]],
                _ => [0.0, 0.0, 0.0],
            },
            None => [0.0, 0.0, 0.0],
        }
    }

    /// A parameter channel's value at a frame, when present.
    pub fn parameter(&self, name: &str, frame: i64) -> Option<f64> {
        self.params.get(name).and_then(|ch| match eval_channel(ch, frame) {
            ChanValue::Scalar(s) => Some(s),
            _ => None,
        })
    }

    /// The full staged globals for a role at a frame: clip
    /// pose under caller-supplied final key overrides (the
    /// clip's own, or the corrector's edited map), with the
    /// staging law applied — root offset = base + (hips.x,
    /// hips.y − 0.98, 0), premultiplied over all globals.
    pub fn staged_globals(
        &self,
        rig: &Rig,
        frame: i64,
        base_offset: V3,
        key_overrides: &BTreeMap<usize, Quat>,
    ) -> Vec<Mat4> {
        let glob = rig.globals_at(key_overrides);
        let hv = self.hips_translation(frame);
        let off = [
            base_offset[0] + hv[0],
            base_offset[1] + hv[1] - 0.98,
            base_offset[2],
        ];
        let m = Mat4::translation(off);
        glob.iter().map(|g| m.mul(g)).collect()
    }

    /// The staging root offset at a frame (base + hips delta).
    pub fn root_offset_at(&self, frame: i64, base_offset: V3) -> V3 {
        let hv = self.hips_translation(frame);
        [
            base_offset[0] + hv[0],
            base_offset[1] + hv[1] - 0.98,
            base_offset[2],
        ]
    }
}

// ---------------------------------------------------------------------
// KD-tree (deterministic nearest neighbour).
// ---------------------------------------------------------------------

struct KdTree {
    pts: Vec<V3>,
    /// Original indices of `pts`, in input order.
    orig: Vec<usize>,
    nodes: Vec<KdNode>,
    root: Option<usize>,
}

#[derive(Clone, Copy)]
struct KdNode {
    point: usize, // index into pts
    axis: usize,
    left: Option<usize>,
    right: Option<usize>,
    // Subtree bounding box (the far-query prune: whole
    // limbs are rejected at the top of the tree).
    min: V3,
    max: V3,
}

impl KdTree {
    fn build(pts: Vec<V3>, orig: Vec<usize>) -> KdTree {
        let mut idx: Vec<usize> = (0..pts.len()).collect();
        let mut nodes: Vec<KdNode> = Vec::new();
        let root = if idx.is_empty() {
            None
        } else {
            Some(Self::build_rec(&pts, &mut idx, 0, &mut nodes))
        };
        KdTree {
            pts,
            orig,
            nodes,
            root,
        }
    }

    fn build_rec(
        pts: &[V3],
        idx: &mut [usize],
        depth: usize,
        nodes: &mut Vec<KdNode>,
    ) -> usize {
        let axis = depth % 3;
        // Median partition (linear-time selection): the
        // split value is the median by (axis value, index),
        // so the tree is balanced and deterministic.
        let mid = idx.len() / 2;
        idx.select_nth_unstable_by(mid, |&a, &b| {
            pts[a][axis]
                .partial_cmp(&pts[b][axis])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
        let point = idx[mid];
        let node_id = nodes.len();
        nodes.push(KdNode {
            point,
            axis,
            left: None,
            right: None,
            min: pts[point],
            max: pts[point],
        });
        let (lo, hi) = idx.split_at_mut(mid);
        let hi = &mut hi[1..];
        let left = if lo.is_empty() {
            None
        } else {
            Some(Self::build_rec(pts, lo, depth + 1, nodes))
        };
        let right = if hi.is_empty() {
            None
        } else {
            Some(Self::build_rec(pts, hi, depth + 1, nodes))
        };
        let mut min = pts[point];
        let mut max = pts[point];
        for child in [left, right].into_iter().flatten() {
            let c = nodes[child];
            for a in 0..3 {
                if c.min[a] < min[a] {
                    min[a] = c.min[a];
                }
                if c.max[a] > max[a] {
                    max[a] = c.max[a];
                }
            }
        }
        nodes[node_id].left = left;
        nodes[node_id].right = right;
        nodes[node_id].min = min;
        nodes[node_id].max = max;
        node_id
    }

    /// Nearest neighbour: (distance, original index). Ties
    /// break to the smaller original index. Squared
    /// distances are compared internally; the root is taken
    /// once, at the end.
    fn nearest(&self, q: V3) -> Option<(f64, usize)> {
        self.nearest_capped(q, f64::INFINITY)
    }

    /// Nearest neighbour within a cap: `None` when no point
    /// lies within `cap` of the query. The insideness probe
    /// only trusts the 30 mm band, so its searches are
    /// capped there — the far side of the tree is never
    /// explored for a point that cannot be a candidate.
    fn nearest_within(&self, q: V3, cap: f64) -> Option<(f64, usize)> {
        self.nearest_capped(q, cap)
    }

    fn nearest_capped(&self, q: V3, cap: f64) -> Option<(f64, usize)> {
        let root = self.root?;
        let cap2 = cap * cap;
        let mut best: Option<(f64, usize)> = None;
        self.nearest_rec(root, q, cap2, &mut best);
        best.map(|(d2, i)| (d2.sqrt(), self.orig[i]))
    }

    /// Squared distance from a point to a subtree's
    /// bounding box (0 when inside).
    fn box_dist2(node: &KdNode, q: V3) -> f64 {
        let mut acc = 0.0;
        for a in 0..3 {
            if q[a] < node.min[a] {
                let d = node.min[a] - q[a];
                acc += d * d;
            } else if q[a] > node.max[a] {
                let d = q[a] - node.max[a];
                acc += d * d;
            }
        }
        acc
    }

    fn nearest_rec(
        &self,
        node_id: usize,
        q: V3,
        cap2: f64,
        best: &mut Option<(f64, usize)>,
    ) {
        let node = self.nodes[node_id];
        // Prune: the whole subtree is farther than the
        // current bound (best-so-far or the cap, whichever
        // is tighter). Equality keeps the branch: a tie
        // must reach the point test for the index
        // tie-break.
        let bound = match best {
            Some((bd, _)) => (*bd).min(cap2),
            None => cap2,
        };
        if Self::box_dist2(&node, q) > bound {
            return;
        }
        let p = self.pts[node.point];
        let dx = q[0] - p[0];
        let dy = q[1] - p[1];
        let dz = q[2] - p[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 <= cap2 {
            match best {
                None => *best = Some((d2, node.point)),
                Some((bd, bi)) => {
                    if d2 < *bd || (d2 == *bd && node.point < *bi) {
                        *best = Some((d2, node.point));
                    }
                }
            }
        }
        let axis = node.axis;
        let diff = q[axis] - p[axis];
        let (first, second) = if diff <= 0.0 {
            (node.left, node.right)
        } else {
            (node.right, node.left)
        };
        if let Some(f) = first {
            self.nearest_rec(f, q, cap2, best);
        }
        if let Some(s) = second {
            let bound = match best {
                Some((bd, _)) => (*bd).min(cap2),
                None => cap2,
            };
            if diff * diff <= bound {
                self.nearest_rec(s, q, cap2, best);
            }
        }
    }
}

// ---------------------------------------------------------------------
// The instrument: measure + classify.
// ---------------------------------------------------------------------

/// The front role's torso zone (authored-contact side).
pub const TORSO_JOINTS: [&str; 6] = [
    "mixamorig:Hips",
    "mixamorig:Spine",
    "mixamorig:Spine1",
    "mixamorig:Spine2",
    "mixamorig:LeftUpLeg",
    "mixamorig:RightUpLeg",
];

fn is_hand_joint(name: &str) -> bool {
    // Hand, ForeArm handled by the caller set; here: the Hand
    // joint and every finger joint (LeftHand*, RightHand*).
    let base = name.strip_prefix("mixamorig:").unwrap_or(name);
    base.starts_with("LeftHand") || base.starts_with("RightHand")
}

fn is_arm_chain(name: &str) -> bool {
    matches!(name, "mixamorig:LeftArm" | "mixamorig:RightArm" | "mixamorig:LeftForeArm" | "mixamorig:RightForeArm")
        || is_hand_joint(name)
}

fn is_torso(name: &str) -> bool {
    TORSO_JOINTS.contains(&name)
}

/// One inside vertex: a body-shell vertex of one role whose
/// nearest other-body vertex lies behind that vertex's
/// radial-outward direction.
#[derive(Debug, Clone, PartialEq)]
pub struct InsideVert {
    /// Which role owns the vertex: "front" or "behind".
    pub side: String,
    /// The vertex's own dominant joint name.
    pub own_dom: String,
    /// The nearest other vertex's dominant joint name.
    pub other_dom: String,
    /// Nearest-vertex distance (metres): the depth lower
    /// bound.
    pub depth: f64,
    /// The vertex position.
    pub pos: V3,
    /// The nearest other vertex position.
    pub near: V3,
}

/// Authored-zone test (the completed rule): behind arm chain
/// × front torso, and symmetrically front torso verts whose
/// nearest behind vert is arm-chain dominated.
pub fn is_authored(ins: &InsideVert) -> bool {
    if ins.side == "behind" && is_arm_chain(&ins.own_dom) && is_torso(&ins.other_dom) {
        return true;
    }
    if ins.side == "front" && is_torso(&ins.own_dom) && is_arm_chain(&ins.other_dom) {
        return true;
    }
    false
}

/// One frame's measurement.
#[derive(Debug, Clone)]
pub struct FrameMeasure {
    /// Minimum cross-body vertex distance over ALL shells
    /// (metres, upper bound).
    pub gap: f64,
    /// Body-inside vertices (both directions).
    pub inside: Vec<InsideVert>,
    /// Hair/garment-shell vertices signed-inside the other
    /// BODY shell (evidence only, never classified).
    pub shell_inside_count: usize,
}

impl FrameMeasure {
    /// Inside vertices outside the authored zone.
    pub fn unexplained(&self) -> impl Iterator<Item = &InsideVert> {
        self.inside.iter().filter(|i| !is_authored(i))
    }

    /// Inside vertices inside the authored zone.
    pub fn authored(&self) -> impl Iterator<Item = &InsideVert> {
        self.inside.iter().filter(|i| is_authored(i))
    }

    /// Worst (deepest) unexplained depth, when any.
    pub fn worst_unexplained(&self) -> Option<&InsideVert> {
        self.unexplained()
            .max_by(|a, b| a.depth.partial_cmp(&b.depth).unwrap_or(std::cmp::Ordering::Equal))
    }

    /// Worst authored depth, when any.
    pub fn worst_authored(&self) -> Option<&InsideVert> {
        self.authored()
            .max_by(|a, b| a.depth.partial_cmp(&b.depth).unwrap_or(std::cmp::Ordering::Equal))
    }

    /// The frame classification, the instrument's law.
    pub fn class(&self) -> &'static str {
        if let Some(w) = self.worst_unexplained() {
            if w.depth > PEN_TOL_M {
                return "interpenetrating";
            }
        }
        if self.worst_authored().is_some_and(|w| w.depth > 0.0) || self.gap <= CONTACT_GAP_M {
            return "contact-plausible";
        }
        "clear"
    }
}

/// Radial outward directions: per vertex, the normalised
/// direction from its dominant joint's position to the
/// vertex. Zero for non-body vertices (the instrument's
/// masking).
fn radial_outward(verts: &[V3], rig: &Rig, glob: &[Mat4]) -> Vec<V3> {
    let jp = rig.joint_positions(glob);
    let mut out = Vec::with_capacity(verts.len());
    for (v, &p) in verts.iter().enumerate() {
        if !rig.body_vert[v] {
            out.push([0.0, 0.0, 0.0]);
            continue;
        }
        let center = jp[rig.dom_joint[v]];
        out.push(v_norm(v_sub(p, center)));
    }
    out
}

/// Signed-inside test for a set of query points against one
/// body's BODY shell (the instrument's `_signed_inside`).
fn signed_inside(
    pts: &[V3],
    own_dom: &[String],
    side: &str,
    other_body: &[V3],
    other_dom: &[String],
    other_outward: &[V3],
    other_tree: &KdTree,
) -> Vec<InsideVert> {
    let mut out = Vec::new();
    for (i, &p) in pts.iter().enumerate() {
        let Some((d, oi)) = other_tree.nearest_within(p, INSIDE_PROBE_M) else {
            continue;
        };
        if d >= INSIDE_PROBE_M {
            continue;
        }
        let rel = v_sub(p, other_body[oi]);
        if v_dot(rel, other_outward[oi]) < 0.0 {
            out.push(InsideVert {
                side: side.to_string(),
                own_dom: own_dom[i].clone(),
                other_dom: other_dom[oi].clone(),
                depth: d,
                pos: p,
                near: other_body[oi],
            });
        }
    }
    out
}

/// Measures one staged frame of the two bodies (the
/// instrument's `frame_measure`): skins both rigs, computes
/// the cross gap over all shells, and the signed body-inside
/// sets with the radial sign.
pub fn frame_measure(
    front: &Rig,
    behind: &Rig,
    front_glob: &[Mat4],
    behind_glob: &[Mat4],
) -> FrameMeasure {
    let vs = front.skin(front_glob);
    let vb = behind.skin(behind_glob);
    let all_a = KdTree::build(vs.clone(), (0..vs.len()).collect());
    let all_b = KdTree::build(vb.clone(), (0..vb.len()).collect());
    // The gap: a probe-capped pass first — when any pair
    // lies within the band, its distance IS the global
    // minimum (the minimising pair is within the band of
    // itself). The exact far pass runs only for separated
    // bodies (the planted controls), where it is rare.
    let mut gap = f64::INFINITY;
    for &p in &vs {
        if let Some((d, _)) = all_b.nearest_within(p, INSIDE_PROBE_M) {
            if d < gap {
                gap = d;
            }
        }
    }
    for &p in &vb {
        if let Some((d, _)) = all_a.nearest_within(p, INSIDE_PROBE_M) {
            if d < gap {
                gap = d;
            }
        }
    }
    if gap == f64::INFINITY {
        for &p in &vs {
            if let Some((d, _)) = all_b.nearest(p) {
                if d < gap {
                    gap = d;
                }
            }
        }
        for &p in &vb {
            if let Some((d, _)) = all_a.nearest(p) {
                if d < gap {
                    gap = d;
                }
            }
        }
    }
    if gap > INSIDE_PROBE_M {
        return FrameMeasure {
            gap,
            inside: Vec::new(),
            shell_inside_count: 0,
        };
    }
    let na = radial_outward(&vs, front, front_glob);
    let nb = radial_outward(&vb, behind, behind_glob);
    let body_idx_a: Vec<usize> = (0..vs.len()).filter(|&i| front.body_vert[i]).collect();
    let body_idx_b: Vec<usize> = (0..vb.len()).filter(|&i| behind.body_vert[i]).collect();
    let vsb: Vec<V3> = body_idx_a.iter().map(|&i| vs[i]).collect();
    let vbb: Vec<V3> = body_idx_b.iter().map(|&i| vb[i]).collect();
    let na_b: Vec<V3> = body_idx_a.iter().map(|&i| na[i]).collect();
    let nb_b: Vec<V3> = body_idx_b.iter().map(|&i| nb[i]).collect();
    let dom_a: Vec<String> = body_idx_a.iter().map(|&i| front.dom_name[i].clone()).collect();
    let dom_b: Vec<String> = body_idx_b.iter().map(|&i| behind.dom_name[i].clone()).collect();
    let tree_a = KdTree::build(vsb.clone(), (0..vsb.len()).collect());
    let tree_b = KdTree::build(vbb.clone(), (0..vbb.len()).collect());
    let mut inside = signed_inside(&vsb, &dom_a, "front", &vbb, &dom_b, &nb_b, &tree_b);
    inside.extend(signed_inside(&vbb, &dom_b, "behind", &vsb, &dom_a, &na_b, &tree_a));
    // Shell involvement: non-body verts against the other
    // BODY shell, counted only.
    let shell_a: Vec<V3> = (0..vs.len())
        .filter(|&i| !front.body_vert[i])
        .map(|i| vs[i])
        .collect();
    let shell_a_dom: Vec<String> = (0..vs.len())
        .filter(|&i| !front.body_vert[i])
        .map(|i| front.dom_name[i].clone())
        .collect();
    let shell_b: Vec<V3> = (0..vb.len())
        .filter(|&i| !behind.body_vert[i])
        .map(|i| vb[i])
        .collect();
    let shell_b_dom: Vec<String> = (0..vb.len())
        .filter(|&i| !behind.body_vert[i])
        .map(|i| behind.dom_name[i].clone())
        .collect();
    let shell_count = signed_inside(&shell_a, &shell_a_dom, "front", &vbb, &dom_b, &nb_b, &tree_b).len()
        + signed_inside(&shell_b, &shell_b_dom, "behind", &vsb, &dom_a, &na_b, &tree_a).len();
    FrameMeasure {
        gap,
        inside,
        shell_inside_count: shell_count,
    }
}

// ---------------------------------------------------------------------
// Anchor sets.
// ---------------------------------------------------------------------

/// One named anchor on a rig.
#[derive(Debug, Clone, PartialEq)]
pub enum AnchorKind {
    /// The joint's origin.
    Joint,
    /// The centroid of the listed joints' origins.
    Centroid,
    /// The joint's origin plus an offset in the joint's
    /// local (global-rotation) frame.
    Offset(V3),
}

/// One named anchor.
#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    /// Anchor kind.
    pub kind: AnchorKind,
    /// Joint names the anchor binds (one for joint/offset,
    /// several for centroid).
    pub joints: Vec<String>,
    /// The fixture marks this anchor's value provisional.
    pub provisional: bool,
}

/// A parsed anchor-set document, validated against its rig.
#[derive(Debug, Clone)]
pub struct AnchorSet {
    /// The rig's name (`solenne`, `sable`, …).
    pub rig_name: String,
    /// The rig document pin (bare hex).
    pub rig_doc_pin: String,
    /// The rig GLB file SHA-256 (bare hex).
    pub rig_glb_sha256: String,
    /// Anchors by name.
    pub anchors: BTreeMap<String, Anchor>,
}

fn format_token_ok(value: &str, token: &str) -> bool {
    value == token
        || value
            .strip_prefix(token)
            .is_some_and(|rest| rest.starts_with(' ') || rest.starts_with('('))
}

fn req_i64(v: &Value, what: &str) -> ContactResult<i64> {
    // An integer frame must be a JSON integer; a float with a
    // fractional part (or any float at all in a frame slot)
    // is the named float-frame refusal.
    if let Some(i) = v.as_i64() {
        return Ok(i);
    }
    if let Some(u) = v.as_u64() {
        if u <= i64::MAX as u64 {
            return Ok(u as i64);
        }
    }
    refuse(
        "TG-CONTACT-FLOAT-FRAME",
        format!("{what} is not an integer frame: {v}"),
    )
}

impl AnchorSet {
    /// Parses and validates an anchor-set document against
    /// the rig it names: the GLB hash pin must match the
    /// loaded rig's bytes, and every anchor joint must exist.
    pub fn parse(doc: &Value, rig: &Rig) -> ContactResult<AnchorSet> {
        let format = doc.get("format").and_then(Value::as_str).unwrap_or("");
        if !format_token_ok(format, ANCHORS_FORMAT) {
            return refuse(
                "TG-CONTACT-BAD-FORMAT",
                format!("anchor set format {format:?}, expected {ANCHORS_FORMAT}"),
            );
        }
        let rig_glb_sha256 = doc
            .get("rig_glb_sha256")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !rig_glb_sha256.is_empty() && rig_glb_sha256 != rig.file_sha256 {
            return refuse(
                "TG-CONTACT-RIG-PIN",
                format!(
                    "anchor set pins GLB {rig_glb_sha256}, loaded rig is {}",
                    rig.file_sha256
                ),
            );
        }
        let rig_doc_pin = doc
            .get("rig_doc_pin")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let list = doc
            .get("anchors")
            .and_then(Value::as_array)
            .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-ANCHOR", "anchor set has no anchors"))?;
        let mut anchors: BTreeMap<String, Anchor> = BTreeMap::new();
        for a in list {
            let name = a
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-ANCHOR", "anchor has no name"))?
                .to_string();
            if anchors.contains_key(&name) {
                return refuse(
                    "TG-CONTACT-DUP-ANCHOR",
                    format!("anchor {name} declared twice"),
                );
            }
            let joints: Vec<String> = a
                .get("joints")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|j| j.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if joints.is_empty() {
                return refuse(
                    "TG-CONTACT-BAD-ANCHOR",
                    format!("anchor {name} names no joints"),
                );
            }
            for j in &joints {
                if rig.node_index(j).is_none() {
                    return refuse(
                        "TG-CONTACT-UNKNOWN-JOINT",
                        format!("anchor {name} names joint {j}, absent from the rig"),
                    );
                }
            }
            let kind = match a.get("kind").and_then(Value::as_str) {
                Some("joint") => AnchorKind::Joint,
                Some("centroid") => AnchorKind::Centroid,
                Some("offset") => {
                    let off = a.get("offset_local_m").and_then(Value::as_array);
                    let off = match off {
                        Some(o) if o.len() == 3 => [
                            o[0].as_f64().unwrap_or(f64::NAN),
                            o[1].as_f64().unwrap_or(f64::NAN),
                            o[2].as_f64().unwrap_or(f64::NAN),
                        ],
                        _ => {
                            return refuse(
                                "TG-CONTACT-BAD-ANCHOR",
                                format!("offset anchor {name} has no offset_local_m"),
                            )
                        }
                    };
                    if off.iter().any(|x| !x.is_finite()) {
                        return refuse(
                            "TG-CONTACT-BAD-ANCHOR",
                            format!("offset anchor {name} has a non-finite offset"),
                        );
                    }
                    if joints.len() != 1 {
                        return refuse(
                            "TG-CONTACT-BAD-ANCHOR",
                            format!("offset anchor {name} must bind exactly one joint"),
                        );
                    }
                    AnchorKind::Offset(off)
                }
                other => {
                    return refuse(
                        "TG-CONTACT-BAD-ANCHOR",
                        format!("anchor {name} kind {other:?} unknown"),
                    )
                }
            };
            anchors.insert(
                name,
                Anchor {
                    kind,
                    joints,
                    provisional: a
                        .get("provisional")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                },
            );
        }
        Ok(AnchorSet {
            rig_name: doc
                .get("rig_name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            rig_doc_pin,
            rig_glb_sha256,
            anchors,
        })
    }

    /// Evaluates an anchor under staged globals (matrices for
    /// positions, global quaternions for offset frames).
    pub fn eval(&self, rig: &Rig, glob: &[Mat4], gq: &[Quat], name: &str) -> ContactResult<V3> {
        let anchor = self.anchors.get(name).ok_or_else(|| {
            ContactError::new(
                "TG-CONTACT-UNKNOWN-ANCHOR",
                format!("anchor {name} not in the set for {}", self.rig_name),
            )
        })?;
        let joint_pos = |j: &str| -> ContactResult<V3> {
            let node = rig.node_index(j).ok_or_else(|| {
                ContactError::new("TG-CONTACT-UNKNOWN-JOINT", format!("joint {j} absent"))
            })?;
            Ok(glob[node].translation_of())
        };
        match &anchor.kind {
            AnchorKind::Joint => joint_pos(&anchor.joints[0]),
            AnchorKind::Centroid => {
                let mut acc = [0.0; 3];
                for j in &anchor.joints {
                    let p = joint_pos(j)?;
                    acc = v_add(acc, p);
                }
                Ok(v_scale(acc, 1.0 / anchor.joints.len() as f64))
            }
            AnchorKind::Offset(off) => {
                let node = rig.node_index(&anchor.joints[0]).ok_or_else(|| {
                    ContactError::new(
                        "TG-CONTACT-UNKNOWN-JOINT",
                        format!("joint {} absent", anchor.joints[0]),
                    )
                })?;
                let base = glob[node].translation_of();
                Ok(v_add(base, q_rotate(gq[node], *off)))
            }
        }
    }
}

// ---------------------------------------------------------------------
// Contact sets.
// ---------------------------------------------------------------------

/// A pair's band (metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairBand {
    /// Maximum anchor-to-surface gap for contact (hold).
    pub touch_max_gap_m: Option<f64>,
    /// Maximum authored insideness depth.
    pub authored_depth_max_m: Option<f64>,
}

/// One declared relation between two anchors.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactPair {
    /// Pair id (`grip.L`, `earlean`, …).
    pub id: String,
    /// Mode: hold, press, approach, or clear.
    pub mode: String,
    /// The `a` endpoint: (role, anchor name).
    pub a: (String, String),
    /// The `b` endpoint: (role, anchor name).
    pub b: (String, String),
    /// Active span, integer frames (start, end).
    pub span: (i64, i64),
    /// The pair's band.
    pub band: PairBand,
    /// Approach beats: (frame, target distance in metres).
    pub beats: Vec<(i64, f64)>,
    /// Declared priority, when present.
    pub priority: Option<i64>,
}

/// One reaction coupling declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct Coupling {
    /// Source description (of record, free text).
    pub source: String,
    /// The role whose parameters are driven.
    pub target_role: String,
    /// Parameter names driven.
    pub parameters: Vec<String>,
    /// The coupling law (of record, free text).
    pub law: String,
}

/// A parsed contact-set document.
#[derive(Debug, Clone)]
pub struct ContactSet {
    /// Set name.
    pub name: String,
    /// Set span (start, end), integer frames.
    pub span: (i64, i64),
    /// Role rig names by role.
    pub role_rigs: BTreeMap<String, String>,
    /// Role clip sha-256 prefixes by role.
    pub role_clip_pins: BTreeMap<String, String>,
    /// Pairs in document order (the corrector's order).
    pub pairs: Vec<ContactPair>,
    /// Reaction couplings in document order.
    pub couplings: Vec<Coupling>,
}

fn parse_anchor_ref(v: &Value, what: &str) -> ContactResult<(String, String)> {
    let s = v.as_str().ok_or_else(|| {
        ContactError::new("TG-CONTACT-BAD-PAIR", format!("{what} is not a string"))
    })?;
    let (role, anchor) = s.split_once(':').ok_or_else(|| {
        ContactError::new(
            "TG-CONTACT-BAD-PAIR",
            format!("{what} {s:?} is not role:anchor"),
        )
    })?;
    Ok((role.to_string(), anchor.to_string()))
}

impl ContactSet {
    /// Parses a contact-set document (structural law only;
    /// cross-document validation is `validate_against`).
    pub fn parse(doc: &Value) -> ContactResult<ContactSet> {
        let format = doc.get("format").and_then(Value::as_str).unwrap_or("");
        if !format_token_ok(format, CONTACT_FORMAT) {
            return refuse(
                "TG-CONTACT-BAD-FORMAT",
                format!("contact set format {format:?}, expected {CONTACT_FORMAT}"),
            );
        }
        let span_obj = doc.get("span");
        let span = (
            req_i64(
                span_obj.and_then(|s| s.get("start")).unwrap_or(&Value::Null),
                "set span start",
            )?,
            req_i64(
                span_obj.and_then(|s| s.get("end")).unwrap_or(&Value::Null),
                "set span end",
            )?,
        );
        if span.1 <= span.0 {
            return refuse("TG-CONTACT-BAD-PAIR", "set span is empty");
        }
        let mut role_rigs = BTreeMap::new();
        let mut role_clip_pins = BTreeMap::new();
        if let Some(roles) = doc.get("roles").and_then(Value::as_object) {
            for (role, spec) in roles {
                role_rigs.insert(
                    role.clone(),
                    spec.get("rig")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                );
                role_clip_pins.insert(
                    role.clone(),
                    spec.get("clip_src_sha256")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
        let pair_list = doc
            .get("pairs")
            .and_then(Value::as_array)
            .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-PAIR", "contact set has no pairs"))?;
        let mut pairs = Vec::with_capacity(pair_list.len());
        for p in pair_list {
            let id = p
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-PAIR", "pair has no id"))?
                .to_string();
            let mode = p
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if !matches!(mode.as_str(), "hold" | "press" | "approach" | "clear") {
                return refuse(
                    "TG-CONTACT-BAD-PAIR",
                    format!("pair {id} mode {mode:?} unknown"),
                );
            }
            let a = parse_anchor_ref(p.get("a").unwrap_or(&Value::Null), "pair a")?;
            let b = parse_anchor_ref(p.get("b").unwrap_or(&Value::Null), "pair b")?;
            let pspan = (
                req_i64(
                    p.get("span").and_then(|s| s.get("start")).unwrap_or(&Value::Null),
                    "pair span start",
                )?,
                req_i64(
                    p.get("span").and_then(|s| s.get("end")).unwrap_or(&Value::Null),
                    "pair span end",
                )?,
            );
            if pspan.0 < span.0 || pspan.1 > span.1 {
                return refuse(
                    "TG-CONTACT-SPAN-OUTSIDE",
                    format!(
                        "pair {id} span {}..{} exceeds the set span {}..{}",
                        pspan.0, pspan.1, span.0, span.1
                    ),
                );
            }
            let band_mm = p.get("band_mm");
            let band_val = |key: &str| -> ContactResult<Option<f64>> {
                match band_mm.and_then(|b| b.get(key)) {
                    None => Ok(None),
                    Some(v) => {
                        let mm = v.as_f64().ok_or_else(|| {
                            ContactError::new(
                                "TG-CONTACT-BAD-PAIR",
                                format!("pair {id} band {key} is not a number"),
                            )
                        })?;
                        if !mm.is_finite() || mm < 0.0 {
                            return refuse(
                                "TG-CONTACT-BAD-PAIR",
                                format!("pair {id} band {key} is negative or non-finite"),
                            );
                        }
                        Ok(Some(mm / 1000.0))
                    }
                }
            };
            let band = PairBand {
                touch_max_gap_m: band_val("touch_max_gap")?,
                authored_depth_max_m: band_val("authored_depth_max")?,
            };
            if let Some(d) = band.authored_depth_max_m {
                if d > INSIDE_PROBE_M + 1e-12 {
                    return refuse(
                        "TG-CONTACT-BAND-TOO-WIDE",
                        format!(
                            "pair {id} authored_depth_max {d} m exceeds the {} m probe band; depths beyond the band are not measurable",
                            INSIDE_PROBE_M
                        ),
                    );
                }
            }
            let mut beats = Vec::new();
            if let Some(bl) = p.get("beats").and_then(Value::as_array) {
                for beat in bl {
                    let frame = req_i64(
                        beat.get("frame").unwrap_or(&Value::Null),
                        "beat frame",
                    )?;
                    let target = beat
                        .get("target_distance_m")
                        .and_then(Value::as_f64)
                        .ok_or_else(|| {
                            ContactError::new(
                                "TG-CONTACT-BAD-PAIR",
                                format!("pair {id} beat has no target_distance_m"),
                            )
                        })?;
                    if !target.is_finite() || target < 0.0 {
                        return refuse(
                            "TG-CONTACT-BAD-PAIR",
                            format!("pair {id} beat target is negative or non-finite"),
                        );
                    }
                    beats.push((frame, target));
                }
            }
            pairs.push(ContactPair {
                id,
                mode,
                a,
                b,
                span: pspan,
                band,
                beats,
                priority: p.get("priority").and_then(Value::as_i64),
            });
        }
        // Two hold pairs claiming the same anchor in
        // overlapping spans need a declared priority.
        for i in 0..pairs.len() {
            for j in (i + 1)..pairs.len() {
                let (x, y) = (&pairs[i], &pairs[j]);
                if x.mode != "hold" || y.mode != "hold" {
                    continue;
                }
                let overlap = x.span.0 < y.span.1 && y.span.0 < x.span.1;
                if !overlap {
                    continue;
                }
                let shared = [x.a.clone(), x.b.clone()]
                    .iter()
                    .any(|e| e == &y.a || e == &y.b);
                if shared && x.priority.is_none() && y.priority.is_none() {
                    return refuse(
                        "TG-CONTACT-ANCHOR-CONFLICT",
                        format!(
                            "hold pairs {} and {} claim the same anchor in overlapping spans without declared priority",
                            x.id, y.id
                        ),
                    );
                }
            }
        }
        let mut couplings = Vec::new();
        if let Some(list) = doc.get("reaction_couplings").and_then(Value::as_array) {
            for c in list {
                couplings.push(Coupling {
                    source: c
                        .get("source")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    target_role: c
                        .get("target_role")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    parameters: c
                        .get("parameters")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                    law: c
                        .get("law")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                });
            }
        }
        Ok(ContactSet {
            name: doc
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            span,
            role_rigs,
            role_clip_pins,
            pairs,
            couplings,
        })
    }

    /// Cross-document validation: role rig names match the
    /// anchor sets, pair anchors resolve, pair spans fit the
    /// clip spans.
    pub fn validate_against(
        &self,
        anchor_sets: &BTreeMap<String, AnchorSet>,
        clip_spans: &BTreeMap<String, (i64, i64)>,
    ) -> ContactResult<()> {
        for (role, rig_name) in &self.role_rigs {
            let set = anchor_sets.get(role).ok_or_else(|| {
                ContactError::new(
                    "TG-CONTACT-RIG-PIN",
                    format!("no anchor set supplied for role {role}"),
                )
            })?;
            if set.rig_name != *rig_name {
                return refuse(
                    "TG-CONTACT-RIG-PIN",
                    format!(
                        "role {role} names rig {rig_name}, anchor set is for {}",
                        set.rig_name
                    ),
                );
            }
        }
        for pair in &self.pairs {
            for (role, anchor) in [&pair.a, &pair.b] {
                let set = anchor_sets.get(role).ok_or_else(|| {
                    ContactError::new(
                        "TG-CONTACT-UNKNOWN-ANCHOR",
                        format!("pair {} references role {role} with no anchor set", pair.id),
                    )
                })?;
                if !set.anchors.contains_key(anchor) {
                    return refuse(
                        "TG-CONTACT-UNKNOWN-ANCHOR",
                        format!(
                            "pair {} references anchor {role}:{anchor}, absent from the {} anchor set",
                            pair.id, set.rig_name
                        ),
                    );
                }
            }
            for role in [&pair.a.0, &pair.b.0] {
                if let Some(&(cs, ce)) = clip_spans.get(role) {
                    if pair.span.0 < cs || pair.span.1 > ce {
                        return refuse(
                            "TG-CONTACT-SPAN-OUTSIDE",
                            format!(
                                "pair {} span {}..{} exceeds role {role} clip span {cs}..{ce}",
                                pair.id, pair.span.0, pair.span.1
                            ),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// The declared target distance of an approach pair at a
    /// frame: piecewise-linear over the beat table, clamped
    /// outside it. None when the pair declares no beats.
    pub fn beat_target(&self, pair: &ContactPair, frame: i64) -> Option<f64> {
        if pair.beats.is_empty() {
            return None;
        }
        let beats = &pair.beats;
        if frame <= beats[0].0 {
            return Some(beats[0].1);
        }
        for w in beats.windows(2) {
            let (f0, d0) = w[0];
            let (f1, d1) = w[1];
            if f0 <= frame && frame <= f1 {
                if f1 == f0 {
                    return Some(d1);
                }
                let t = (frame - f0) as f64 / (f1 - f0) as f64;
                return Some(d0 + (d1 - d0) * t);
            }
        }
        Some(beats[beats.len() - 1].1)
    }
}

// ---------------------------------------------------------------------
// Scene evaluation.
// ---------------------------------------------------------------------

/// One role of a two-body scene: rig, clip, staging base
/// offset, anchors.
#[derive(Clone, Copy)]
pub struct Role<'a> {
    /// The role's rig.
    pub rig: &'a Rig,
    /// The role's clip sampler.
    pub clip: &'a ClipSampler,
    /// Staging base offset (glTF axes, metres).
    pub base_offset: V3,
    /// The role's anchor set.
    pub anchors: &'a AnchorSet,
}

/// A two-body scene: two roles plus the contact set that
/// relates them.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    /// The front role.
    pub front: Role<'a>,
    /// The behind role (the one the corrector moves).
    pub behind: Role<'a>,
    /// The contact set.
    pub set: &'a ContactSet,
}

/// The behind role's pose state at one frame: the clip's key
/// map as edited by the corrector, plus the corrector's
/// extra root offset (added to the staging base).
#[derive(Debug, Clone, PartialEq)]
pub struct PoseState {
    /// Extra root offset (metres), corrector-owned.
    pub extra_offset: V3,
    /// Final key quaternions by node index.
    pub keys: BTreeMap<usize, Quat>,
}

impl<'a> Scene<'a> {
    /// The front role's staged globals at a frame (never
    /// corrected).
    pub fn front_globals(&self, frame: i64) -> Vec<Mat4> {
        let keys = self.front.clip.base_overrides(frame);
        self.front
            .clip
            .staged_globals(self.front.rig, frame, self.front.base_offset, &keys)
    }

    /// The behind role's staged globals at a frame under a
    /// pose state.
    pub fn behind_globals(&self, frame: i64, pose: &PoseState) -> Vec<Mat4> {
        let base = v_add(self.behind.base_offset, pose.extra_offset);
        self.behind
            .clip
            .staged_globals(self.behind.rig, frame, base, &pose.keys)
    }

    /// The behind role's global quaternions under a pose
    /// state (root translation does not affect rotation).
    pub fn behind_global_quats(&self, pose: &PoseState) -> Vec<Quat> {
        self.behind.rig.global_quats_at(&pose.keys)
    }

    /// The front role's global quaternions at a frame.
    pub fn front_global_quats(&self, frame: i64) -> Vec<Quat> {
        let keys = self.front.clip.base_overrides(frame);
        self.front.rig.global_quats_at(&keys)
    }

    /// Measures one frame under a behind pose state.
    pub fn measure(&self, frame: i64, pose: &PoseState) -> FrameMeasure {
        let fg = self.front_globals(frame);
        let bg = self.behind_globals(frame, pose);
        frame_measure(self.front.rig, self.behind.rig, &fg, &bg)
    }

    /// Anchor evaluation for a role at a frame.
    pub fn anchor(
        &self,
        role: &str,
        name: &str,
        frame: i64,
        pose: &PoseState,
    ) -> ContactResult<V3> {
        match role {
            "front" => {
                let glob = self.front_globals(frame);
                let gq = self.front_global_quats(frame);
                self.front.anchors.eval(self.front.rig, &glob, &gq, name)
            }
            "behind" => {
                let glob = self.behind_globals(frame, pose);
                let gq = self.behind_global_quats(pose);
                self.behind.anchors.eval(self.behind.rig, &glob, &gq, name)
            }
            other => refuse(
                "TG-CONTACT-BAD-PAIR",
                format!("role {other} is not front/behind"),
            ),
        }
    }
}

/// A body's BODY shell prepared for surface-gap queries:
/// body vertices, their radial-outward directions (indexed
/// by body-list position), and the search tree.
struct SurfaceParts {
    body: Vec<V3>,
    outward: Vec<V3>,
    tree: KdTree,
}

fn surface_parts(rig: &Rig, glob: &[Mat4], skinned: &[V3]) -> Option<SurfaceParts> {
    let outward_all = radial_outward(skinned, rig, glob);
    let mut body = Vec::new();
    let mut outward = Vec::new();
    for i in 0..skinned.len() {
        if rig.body_vert[i] {
            body.push(skinned[i]);
            outward.push(outward_all[i]);
        }
    }
    if body.is_empty() {
        return None;
    }
    let tree = KdTree::build(body.clone(), (0..body.len()).collect());
    Some(SurfaceParts {
        body,
        outward,
        tree,
    })
}

/// Signed gap from prepared parts: (signed distance,
/// nearest body vertex). Negative distance = the point lies
/// behind the nearest vertex's radial-outward direction.
fn gap_from_parts(parts: &SurfaceParts, point: V3) -> Option<(f64, V3)> {
    let (d, oi) = parts.tree.nearest(point)?;
    let rel = v_sub(point, parts.body[oi]);
    let sign = if v_dot(rel, parts.outward[oi]) < 0.0 {
        -1.0
    } else {
        1.0
    };
    Some((sign * d, parts.body[oi]))
}

/// Signed distance from a point to a body's BODY shell:
/// nearest body-vertex distance, negative when the point
/// lies behind that vertex's radial-outward direction.
pub fn signed_surface_gap(
    rig: &Rig,
    glob: &[Mat4],
    skinned: &[V3],
    point: V3,
) -> Option<f64> {
    let parts = surface_parts(rig, glob, skinned)?;
    gap_from_parts(&parts, point).map(|(g, _)| g)
}

/// Which side (L/R) a joint name belongs to.
fn joint_side(name: &str) -> Option<char> {
    if name.contains("Left") {
        Some('L')
    } else if name.contains("Right") {
        Some('R')
    } else {
        None
    }
}

/// One pair's state at one frame.
#[derive(Debug, Clone)]
pub struct PairState {
    /// Pair id.
    pub id: String,
    /// The frame is inside the pair's span.
    pub active: bool,
    /// Anchor-to-anchor distance (a to b), metres.
    pub anchor_distance: f64,
    /// For hold pairs: the a-anchor's signed gap to the other
    /// role's BODY shell (metres; negative = inside).
    pub a_surface_gap: Option<f64>,
    /// For hold pairs: the nearest other-body vertex to the
    /// a-anchor (the conformance-shift target reference).
    pub a_nearest: Option<V3>,
    /// Authored inside vertices in this pair's zone.
    pub zone_authored_count: usize,
    /// Mean authored depth in the zone (metres).
    pub zone_authored_mean_depth: f64,
    /// Worst authored depth in the zone (metres).
    pub zone_authored_worst_depth: f64,
    /// The pressure proxy: mean zone depth normalised by the
    /// pair's authored_depth_max, clamped to [0, 1].
    pub pressure: f64,
    /// The pair's relation holds at this frame.
    pub in_relation: bool,
}

impl<'a> Scene<'a> {
    /// Computes every pair's state at a frame, given the
    /// frame's measure (zone statistics come from it).
    pub fn pair_states(
        &self,
        frame: i64,
        pose: &PoseState,
        measure: &FrameMeasure,
    ) -> ContactResult<Vec<PairState>> {
        let fg = self.front_globals(frame);
        let front_skin = self.front.rig.skin(&fg);
        let front_parts = surface_parts(self.front.rig, &fg, &front_skin);
        let mut behind_parts: Option<Option<SurfaceParts>> = None;
        let mut out = Vec::with_capacity(self.set.pairs.len());
        for pair in &self.set.pairs {
            let active = pair.span.0 <= frame && frame < pair.span.1;
            let pa = self.anchor(&pair.a.0, &pair.a.1, frame, pose)?;
            let pb = self.anchor(&pair.b.0, &pair.b.1, frame, pose)?;
            let anchor_distance = v_dist(pa, pb);
            // Zone: the side is read from the pair's `a`
            // anchor suffix (.L / .R); zone-less pairs (the
            // ear-lean) take no zone statistics.
            let side = pair.a.1.chars().last();
            let mut zone: Vec<&InsideVert> = Vec::new();
            if pair.mode == "hold" {
                for ins in measure.authored() {
                    let own_side = if ins.side == "behind" {
                        joint_side(&ins.own_dom)
                    } else {
                        joint_side(&ins.other_dom)
                    };
                    if own_side == side {
                        zone.push(ins);
                    }
                }
            }
            let zone_count = zone.len();
            let (mean_d, worst_d) = if zone_count == 0 {
                (0.0, 0.0)
            } else {
                let sum: f64 = zone.iter().map(|i| i.depth).sum();
                let worst = zone
                    .iter()
                    .map(|i| i.depth)
                    .fold(0.0f64, f64::max);
                (sum / zone_count as f64, worst)
            };
            let pressure = match pair.band.authored_depth_max_m {
                Some(max) if max > 0.0 => (mean_d / max).clamp(0.0, 1.0),
                _ => 0.0,
            };
            // The a-anchor's surface gap is measured against
            // the OTHER role's body shell (parts built once
            // per role per call).
            let (a_surface_gap, a_nearest) = if pair.mode == "hold" {
                let parts = if pair.a.0 == "behind" {
                    front_parts.as_ref()
                } else {
                    if behind_parts.is_none() {
                        let bg = self.behind_globals(frame, pose);
                        let bskin = self.behind.rig.skin(&bg);
                        behind_parts = Some(surface_parts(self.behind.rig, &bg, &bskin));
                    }
                    behind_parts.as_ref().unwrap().as_ref()
                };
                match parts.and_then(|p| gap_from_parts(p, pa)) {
                    Some((g, near)) => (Some(g), Some(near)),
                    None => (None, None),
                }
            } else {
                (None, None)
            };
            let in_relation = if !active {
                false
            } else {
                match pair.mode.as_str() {
                    "hold" => {
                        let touch = pair.band.touch_max_gap_m.unwrap_or(CONTACT_GAP_M);
                        (a_surface_gap.is_some_and(|g| g <= touch)) || zone_count > 0
                    }
                    "approach" => {
                        let target = self.set.beat_target(pair, frame);
                        let touch = pair.band.touch_max_gap_m.unwrap_or(CONTACT_GAP_M);
                        match target {
                            Some(t) => anchor_distance <= t + touch,
                            None => false,
                        }
                    }
                    _ => false,
                }
            };
            out.push(PairState {
                id: pair.id.clone(),
                active,
                anchor_distance,
                a_surface_gap,
                a_nearest,
                zone_authored_count: zone_count,
                zone_authored_mean_depth: mean_d,
                zone_authored_worst_depth: worst_d,
                pressure,
                in_relation,
            });
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------
// Check runs and reports.
// ---------------------------------------------------------------------

/// One frame's row in a check report.
#[derive(Debug, Clone)]
pub struct FrameRow {
    /// Frame index.
    pub frame: i64,
    /// Classification.
    pub class: String,
    /// Surface gap (metres).
    pub gap: f64,
    /// Body-inside vertex count.
    pub inside_count: usize,
    /// Unexplained inside vertices deeper than the
    /// penetration tolerance (the A1 count).
    pub unexplained_count: usize,
    /// Unexplained inside vertices at or under the
    /// tolerance (instrument-noise band, reported for
    /// honesty; they do not classify a frame).
    pub unexplained_shallow_count: usize,
    /// Authored inside vertex count.
    pub authored_count: usize,
    /// Shell-inside vertex count (evidence only).
    pub shell_count: usize,
    /// Worst unexplained vertex (depth, side, own, other).
    pub worst_unexplained: Option<(f64, String, String, String)>,
    /// Worst authored vertex (depth, side, own, other).
    pub worst_authored: Option<(f64, String, String, String)>,
}

/// A full-span check run.
#[derive(Debug, Clone)]
pub struct CheckRun {
    /// Per-frame rows, in frame order.
    pub frames: Vec<FrameRow>,
}

impl CheckRun {
    /// Class counts.
    pub fn counts(&self) -> BTreeMap<String, usize> {
        let mut out: BTreeMap<String, usize> = BTreeMap::new();
        for f in &self.frames {
            *out.entry(f.class.clone()).or_insert(0) += 1;
        }
        out
    }

    /// Total body-inside vertices across the span.
    pub fn inside_total(&self) -> usize {
        self.frames.iter().map(|f| f.inside_count).sum()
    }

    /// Maximum body-inside vertices in one frame.
    pub fn inside_max(&self) -> usize {
        self.frames.iter().map(|f| f.inside_count).max().unwrap_or(0)
    }

    /// Maximum shell-inside vertices in one frame.
    pub fn shell_max(&self) -> usize {
        self.frames.iter().map(|f| f.shell_count).max().unwrap_or(0)
    }

    /// Frames carrying any unexplained vertex deeper than
    /// the penetration tolerance — the A1 failure set.
    pub fn frames_over_tolerance(&self) -> usize {
        self.frames
            .iter()
            .filter(|f| f.worst_unexplained.as_ref().is_some_and(|(d, ..)| *d > PEN_TOL_M))
            .count()
    }

    /// Total unexplained vertices deeper than tolerance.
    pub fn unexplained_over_tolerance(&self) -> usize {
        self.frames.iter().map(|f| f.unexplained_count).sum()
    }

    /// The check report as a JSON document (the Python
    /// instrument's report shape, extended with the split
    /// counts the verdict criteria read).
    pub fn to_json(&self, tag: &str) -> Value {
        let counts = self.counts();
        let frames: Vec<Value> = self
            .frames
            .iter()
            .map(|f| {
                serde_json::json!({
                    "frame": f.frame,
                    "class": f.class,
                    "surface_gap_m": r4(f.gap),
                    "inside_vertices": f.inside_count,
                    "unexplained_vertices": f.unexplained_count,
                    "unexplained_shallow_vertices": f.unexplained_shallow_count,
                    "authored_vertices": f.authored_count,
                    "shell_inside_vertices": f.shell_count,
                    "worst_unexplained_depth_m": f.worst_unexplained.as_ref().map(|w| r4(w.0)),
                    "worst_unexplained_zone": f.worst_unexplained.as_ref().map(|w| {
                        serde_json::json!([w.1, w.2, w.3])
                    }),
                    "worst_authored_depth_m": f.worst_authored.as_ref().map(|w| r4(w.0)),
                    "worst_authored_zone": f.worst_authored.as_ref().map(|w| {
                        serde_json::json!([w.1, w.2, w.3])
                    }),
                })
            })
            .collect();
        serde_json::json!({
            "format": CHECK_FORMAT,
            "tag": tag,
            "span_frames": self.frames.len(),
            "counts": counts,
            "inside_total": self.inside_total(),
            "inside_max": self.inside_max(),
            "shell_inside_max": self.shell_max(),
            "frames_over_tolerance": self.frames_over_tolerance(),
            "frames": frames,
            "instrument": "LBS-skinned BODY shells; gap = min cross vertex distance (upper bound); insideness = radial-sign test within the 30 mm probe band, depth = nearest-vertex distance (lower bound)",
            "thresholds": {
                "pen_tol_m": PEN_TOL_M,
                "contact_gap_m": CONTACT_GAP_M,
                "authored_depth_ok_m": AUTHORED_DEPTH_OK_M,
                "inside_probe_m": INSIDE_PROBE_M,
            },
        })
    }
}

/// Rounds to 4 decimals (the instrument's report style).
pub fn r4(x: f64) -> f64 {
    (x * 10000.0).round() / 10000.0
}

/// Rounds to 3 decimals.
pub fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// Runs a check over frames under per-frame pose states.
pub fn run_check(
    scene: &Scene,
    frames: &[i64],
    eval_frame: &dyn Fn(i64) -> i64,
    poses: &[PoseState],
) -> ContactResult<CheckRun> {
    let mut rows = Vec::with_capacity(frames.len());
    for (i, &f) in frames.iter().enumerate() {
        let ef = eval_frame(f);
        let m = scene.measure(ef, &poses[i]);
        rows.push(frame_row(f, &m));
    }
    Ok(CheckRun { frames: rows })
}

/// The initial (uncorrected) pose states for a frame list:
/// each frame's clip base overrides, zero extra offset.
pub fn base_poses(scene: &Scene, eval_frames: &[i64]) -> Vec<PoseState> {
    eval_frames
        .iter()
        .map(|&f| PoseState {
            extra_offset: [0.0, 0.0, 0.0],
            keys: scene.behind.clip.base_overrides(f),
        })
        .collect()
}

// ---------------------------------------------------------------------
// The corrector.
// ---------------------------------------------------------------------

/// The behind head's local frame convention, determined from
/// the authored scene (which local axis faces the approach
/// target at the deepest beat).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadFrame {
    /// Local axis that is the head's facing direction.
    pub forward_local: V3,
    /// Local axis that is the head's up direction.
    pub up_local: V3,
}

const AXES6: [V3; 6] = [
    [1.0, 0.0, 0.0],
    [-1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 0.0, -1.0],
];

/// Determines the head frame from the authored pose at a
/// frame: the local axis whose world direction best matches
/// the direction from the head anchor to the approach
/// target, and the perpendicular axis best matching world up.
pub fn determine_head_frame(
    scene: &Scene,
    pair: &ContactPair,
    frame: i64,
) -> ContactResult<HeadFrame> {
    let pose = PoseState {
        extra_offset: [0.0, 0.0, 0.0],
        keys: scene.behind.clip.base_overrides(frame),
    };
    let head = scene.anchor(&pair.a.0, &pair.a.1, frame, &pose)?;
    let target = scene.anchor(&pair.b.0, &pair.b.1, frame, &pose)?;
    let gq = scene.behind_global_quats(&pose);
    let head_node = scene
        .behind
        .rig
        .node_index("mixamorig:Head")
        .ok_or_else(|| ContactError::new("TG-CONTACT-UNKNOWN-JOINT", "no Head joint"))?;
    let hq = gq[head_node];
    let want = v_norm(v_sub(target, head));
    let mut forward = AXES6[4];
    let mut best = f64::NEG_INFINITY;
    for axis in AXES6 {
        let score = v_dot(q_rotate(hq, axis), want);
        if score > best {
            best = score;
            forward = axis;
        }
    }
    let mut up = AXES6[2];
    let mut best_up = f64::NEG_INFINITY;
    for axis in AXES6 {
        if v_dot(axis, forward).abs() > 0.5 {
            continue;
        }
        let score = v_dot(q_rotate(hq, axis), [0.0, 1.0, 0.0]);
        if score > best_up {
            best_up = score;
            up = axis;
        }
    }
    Ok(HeadFrame {
        forward_local: forward,
        up_local: up,
    })
}

/// Derives the key quaternion for a node from a desired
/// global rotation: R_key = R_rest⁻¹ × R_parent⁻¹ × R_global.
fn derive_key(rig: &Rig, gq: &[Quat], node: usize, desired_global: Quat) -> Quat {
    let n = &rig.nodes[node];
    let parent_gq = n.parent.map(|p| gq[p]).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    q_norm(q_mul(
        q_conj(n.rotation),
        q_mul(q_conj(parent_gq), desired_global),
    ))
}

/// Solves one arm chain (Arm → ForeArm → Hand) toward a palm
/// target with the G-4 two-bone solver, converting solved
/// positions back to key overrides by swing rotations.
#[allow(clippy::too_many_arguments)]
fn solve_arm_chain(
    scene: &Scene,
    frame: i64,
    pose: &mut PoseState,
    side: char,
    palm_anchor: &str,
    palm_target: V3,
    status_counts: &mut BTreeMap<String, usize>,
) -> ContactResult<()> {
    let rig = scene.behind.rig;
    let prefix = if side == 'L' { "Left" } else { "Right" };
    let arm_name = format!("mixamorig:{prefix}Arm");
    let fore_name = format!("mixamorig:{prefix}ForeArm");
    let hand_name = format!("mixamorig:{prefix}Hand");
    let (arm, fore, hand) = (
        rig.node_index(&arm_name),
        rig.node_index(&fore_name),
        rig.node_index(&hand_name),
    );
    let (Some(arm), Some(fore), Some(hand)) = (arm, fore, hand) else {
        return refuse(
            "TG-CONTACT-UNKNOWN-JOINT",
            format!("arm chain {prefix} incomplete in the behind rig"),
        );
    };
    for _ in 0..PALM_INNER_MAX {
        let glob = scene.behind_globals(frame, pose);
        let gq = scene.behind_global_quats(pose);
        let root = glob[arm].translation_of();
        let mid = glob[fore].translation_of();
        let end = glob[hand].translation_of();
        let palm = scene.behind.anchors.eval(rig, &glob, &gq, palm_anchor)?;
        let hand_target = v_add(end, v_sub(palm_target, palm));
        if v_dist(hand_target, end) < 1e-9 {
            break;
        }
        // Bend hint: the FK mid's perpendicular offset from
        // the root→target line (the current bend plane).
        let line = v_sub(hand_target, root);
        let line_len = v_len(line);
        let bend_hint = if line_len > 1e-12 {
            let along = v_scale(line, v_dot(v_sub(mid, root), line) / (line_len * line_len));
            v_sub(v_sub(mid, root), along)
        } else {
            [0.0; 3]
        };
        let sol = solve_two_bone(root, mid, end, mid, bend_hint, hand_target)
            .map_err(|e| ContactError::new(e.code(), e.message()))?;
        for s in &sol.statuses {
            *status_counts.entry(format!("{s:?}")).or_insert(0) += 1;
        }
        // Arm swing: rotate the chain root's global rotation
        // by the swing taking (mid − root) to (sol.mid − root).
        let q1 = swing_quat(v_sub(mid, root), v_sub(sol.mid, root));
        let new_arm_gq = q_norm(q_mul(q1, gq[arm]));
        pose.keys.insert(arm, derive_key(rig, &gq, arm, new_arm_gq));
        // ForeArm swing under the arm's new global frame.
        let glob2 = scene.behind_globals(frame, pose);
        let gq2 = scene.behind_global_quats(pose);
        let mid2 = glob2[fore].translation_of();
        let end2 = glob2[hand].translation_of();
        let q2 = swing_quat(v_sub(end2, mid2), v_sub(sol.end, sol.mid));
        let new_fore_gq = q_norm(q_mul(q2, gq2[fore]));
        pose.keys.insert(fore, derive_key(rig, &gq2, fore, new_fore_gq));
    }
    Ok(())
}

/// Rotates a point about an axis through a centre.
fn rotate_about(p: V3, centre: V3, axis: V3, angle: f64) -> V3 {
    let q = [
        axis[0] * (angle / 2.0).sin(),
        axis[1] * (angle / 2.0).sin(),
        axis[2] * (angle / 2.0).sin(),
        (angle / 2.0).cos(),
    ];
    v_add(centre, q_rotate(q, v_sub(p, centre)))
}

/// Solves the head/neck for one approach pair at one frame:
/// a neck swing restoring the pair's target anchor distance
/// (the presolve distance, or — under the G-9 charter at a
/// declared beat frame — the beat target), then a G-4
/// look-at aiming the head at the approach target.
fn solve_lean(
    scene: &Scene,
    frame: i64,
    pose: &mut PoseState,
    pair: &ContactPair,
    target_dist: f64,
    head_frame: &HeadFrame,
    status_counts: &mut BTreeMap<String, usize>,
) -> ContactResult<()> {
    let rig = scene.behind.rig;
    let (Some(neck), Some(head)) = (
        rig.node_index("mixamorig:Neck"),
        rig.node_index("mixamorig:Head"),
    ) else {
        return refuse("TG-CONTACT-UNKNOWN-JOINT", "behind rig lacks Neck/Head");
    };
    let target = scene.anchor(&pair.b.0, &pair.b.1, frame, pose)?;
    // Neck swing (position), only when the current distance
    // overshoots the authored distance.
    {
        let glob = scene.behind_globals(frame, pose);
        let gq = scene.behind_global_quats(pose);
        let neck_pos = glob[neck].translation_of();
        let head_pos = glob[head].translation_of();
        let d = v_dist(head_pos, target);
        if d > target_dist + 0.0005 {
            let axis = v_cross(v_sub(head_pos, neck_pos), v_sub(target, neck_pos));
            let axis_len = v_len(axis);
            if axis_len > 1e-9 {
                let axis = v_scale(axis, 1.0 / axis_len);
                let dist_at = |theta: f64| {
                    v_dist(rotate_about(head_pos, neck_pos, axis, theta), target)
                };
                let theta = if dist_at(SWING_CAP_RAD) > target_dist {
                    SWING_CAP_RAD
                } else {
                    let (mut lo, mut hi) = (0.0f64, SWING_CAP_RAD);
                    for _ in 0..SWING_BISECT_STEPS {
                        let mid = 0.5 * (lo + hi);
                        if dist_at(mid) > target_dist {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    0.5 * (lo + hi)
                };
                if theta > 0.0 {
                    let q = [
                        axis[0] * (theta / 2.0).sin(),
                        axis[1] * (theta / 2.0).sin(),
                        axis[2] * (theta / 2.0).sin(),
                        (theta / 2.0).cos(),
                    ];
                    let new_neck_gq = q_norm(q_mul(q, gq[neck]));
                    pose.keys.insert(neck, derive_key(rig, &gq, neck, new_neck_gq));
                }
            }
        }
    }
    // Head look-at (orientation) toward the approach target.
    {
        let glob = scene.behind_globals(frame, pose);
        let gq = scene.behind_global_quats(pose);
        let head_pos = glob[head].translation_of();
        let hq = gq[head];
        let fwd = q_rotate(hq, head_frame.forward_local);
        let up = q_rotate(hq, head_frame.up_local);
        let sol = solve_look_at(head_pos, fwd, up, target, None)
            .map_err(|e| ContactError::new(e.code(), e.message()))?;
        for s in &sol.statuses {
            *status_counts.entry(format!("{s:?}")).or_insert(0) += 1;
        }
        let basis = sol.basis;
        let r_local = v_cross(head_frame.up_local, head_frame.forward_local);
        let locals = [r_local, head_frame.up_local, head_frame.forward_local];
        let worlds = [basis.right, basis.up, basis.forward];
        let mut m = [[0.0; 3]; 3];
        for (a, w) in locals.iter().zip(worlds.iter()) {
            for j in 0..3 {
                if a[j] != 0.0 {
                    let s = a[j].signum();
                    m[0][j] = s * w[0];
                    m[1][j] = s * w[1];
                    m[2][j] = s * w[2];
                }
            }
        }
        let new_head_gq = quat_from_mat3(m);
        pose.keys.insert(head, derive_key(rig, &gq, head, new_head_gq));
    }
    Ok(())
}

/// One corrector round's account.
#[derive(Debug, Clone)]
pub struct RoundInfo {
    /// Round number (1-based).
    pub round: usize,
    /// Frames whose root offset changed this round.
    pub root_frames_adjusted: usize,
    /// Largest root-offset magnitude after the round.
    pub max_offset_m: f64,
    /// Frames still over tolerance after the round.
    pub frames_over_tolerance_after: usize,
}

/// The corrector's full output.
#[derive(Debug)]
pub struct SolveOutput {
    /// The offset document (JSON value).
    pub offsets_doc: Value,
    /// The contact-event trace document (JSON value).
    pub trace_doc: Value,
    /// Presolve check run.
    pub presolve: CheckRun,
    /// Postsolve check run.
    pub postsolve: CheckRun,
    /// Presolve pair states, per frame index.
    pub presolve_pairs: Vec<Vec<PairState>>,
    /// Postsolve pair states, per frame index.
    pub postsolve_pairs: Vec<Vec<PairState>>,
    /// Rounds executed.
    pub rounds: Vec<RoundInfo>,
    /// The corrector's final pose states (the read-back
    /// reference for the offset document).
    pub final_poses: Vec<PoseState>,
    /// The head frame used.
    pub head_frame: HeadFrame,
    /// G-4 solver status counts across the run.
    pub ik_status_counts: BTreeMap<String, usize>,
}

/// Input identities carried into the emitted documents.
#[derive(Debug, Clone)]
pub struct InputIds {
    /// SHA-256 of the front clip document bytes.
    pub front_clip_sha256: String,
    /// SHA-256 of the behind clip document bytes.
    pub behind_clip_sha256: String,
    /// SHA-256 of the contact-set document bytes.
    pub contact_set_sha256: String,
}

/// The declared-beat distance of one approach pair at one
/// frame under a pose state (the instrument's own anchor
/// evaluation — the B1 measure).
fn beat_distance(
    scene: &Scene,
    frame: i64,
    pose: &PoseState,
    pair: &ContactPair,
) -> ContactResult<f64> {
    let pa = scene.anchor(&pair.a.0, &pair.a.1, frame, pose)?;
    let pb = scene.anchor(&pair.b.0, &pair.b.1, frame, pose)?;
    Ok(v_dist(pa, pb))
}

/// Charter (G-9 charter spike, 2026-12-12): projects one
/// frame's root offset so the Form-2 root step cannot push
/// a declared beat out of its band, nor worsen a presolve
/// deviation already outside it. The envelope is
/// [min(tau - BEAT_BAND_M, d0), max(tau + BEAT_BAND_M, d0)]
/// with tau the beat target and d0 the presolve distance.
/// The offset is only ever scaled down (s in [0, 1]); at
/// s = 0 the pose is the presolve pose, whose distance is
/// d0 — inside the envelope by construction, so the
/// bisection always has a feasible endpoint. Distance as
/// a function of s is the norm of an affine function (the
/// root offset is a pure translation of the behind role),
/// hence convex: the feasible set is one interval
/// containing 0, and bisection for its largest point is
/// exact.
fn project_root_offset_for_beat(
    scene: &Scene,
    frame: i64,
    pose: &mut PoseState,
    pair: &ContactPair,
    target_m: f64,
    presolve_m: f64,
) -> ContactResult<()> {
    let full = pose.extra_offset;
    let d_full = beat_distance(scene, frame, pose, pair)?;
    let lo = (target_m - BEAT_BAND_M).min(presolve_m);
    let hi = (target_m + BEAT_BAND_M).max(presolve_m);
    if d_full <= hi && d_full >= lo {
        return Ok(());
    }
    let (mut s_lo, mut s_hi) = (0.0f64, 1.0f64);
    for _ in 0..BEAT_PROJECT_BISECT_STEPS {
        let mid = 0.5 * (s_lo + s_hi);
        pose.extra_offset = v_scale(full, mid);
        let d = beat_distance(scene, frame, pose, pair)?;
        let feasible = if d_full > hi { d <= hi } else { d >= lo };
        if feasible {
            s_lo = mid;
        } else {
            s_hi = mid;
        }
    }
    pose.extra_offset = v_scale(full, s_lo);
    Ok(())
}

/// Charter (G-9 charter spike, 2026-12-12): settles one
/// beat frame after the correction rounds. The charter's
/// bound at a beat is the tighter of the declared band
/// and the presolve deviation: postsolve may not be worse
/// than presolve at a beat, and may not be out of band.
/// If the frame's final beat distance violates that
/// bound, a bounded root-axis adjustment (the Form-2
/// axis, either sign) takes up the lean's geometric
/// shortfall: the distance is bisected to the violated
/// bound edge, stepped inward by BEAT_SETTLE_MARGIN_M.
/// Distance as a function of the adjustment is the norm
/// of an affine function (pure root translation), hence
/// convex; the bisection keeps the satisfying endpoint.
/// When even BEAT_SERVO_MAX_M cannot reach the edge, the
/// bound is applied only if it strictly reduces the
/// deviation, else the pose is left untouched. Returns
/// true when the offset changed.
fn settle_beat_frame(
    scene: &Scene,
    frame: i64,
    pose: &mut PoseState,
    pair: &ContactPair,
    target_m: f64,
    presolve_m: f64,
) -> ContactResult<bool> {
    let d_now = beat_distance(scene, frame, pose, pair)?;
    let bound_m = (presolve_m - target_m).abs().min(BEAT_BAND_M);
    let hi = target_m + bound_m;
    let lo = target_m - bound_m;
    if d_now <= hi && d_now >= lo {
        return Ok(false);
    }
    let fg = scene.front_globals(frame);
    let bg = scene.behind_globals(frame, pose);
    let hips_f = scene.front.rig.node_index("mixamorig:Hips").unwrap_or(0);
    let hips_b = scene.behind.rig.node_index("mixamorig:Hips").unwrap_or(0);
    let mut axis = v_sub(bg[hips_b].translation_of(), fg[hips_f].translation_of());
    axis[1] = 0.0;
    let axis_len = v_len(axis);
    if axis_len <= 1e-9 {
        return Ok(false);
    }
    let axis = v_scale(axis, 1.0 / axis_len);
    // Aim inside the violated edge by the settle margin
    // (no margin when the bound itself is tighter than
    // the margin: aim at the target exactly).
    let inward = if bound_m > BEAT_SETTLE_MARGIN_M {
        BEAT_SETTLE_MARGIN_M
    } else {
        0.0
    };
    let aim = if d_now > hi { hi - inward } else { lo + inward };
    // Moving along -axis (toward the front role) reduces
    // the distance; +axis increases it.
    let dir = if d_now > hi { -1.0 } else { 1.0 };
    let base = pose.extra_offset;
    let mut a = 0.0f64;
    let mut b = dir * BEAT_SERVO_MAX_M;
    pose.extra_offset = v_add(base, v_scale(axis, b));
    let d_b = beat_distance(scene, frame, pose, pair)?;
    let b_satisfies = if d_now > hi { d_b <= aim } else { d_b >= aim };
    if !b_satisfies {
        // The bound cannot reach the aim: keep it only on
        // a strict improvement of the deviation.
        pose.extra_offset = if (d_b - target_m).abs() < (d_now - target_m).abs() {
            v_add(base, v_scale(axis, b))
        } else {
            base
        };
        return Ok(pose.extra_offset != base);
    }
    for _ in 0..BEAT_PROJECT_BISECT_STEPS {
        let mid = 0.5 * (a + b);
        pose.extra_offset = v_add(base, v_scale(axis, mid));
        let d = beat_distance(scene, frame, pose, pair)?;
        let satisfies = if d_now > hi { d <= aim } else { d >= aim };
        if satisfies {
            b = mid;
        } else {
            a = mid;
        }
    }
    pose.extra_offset = v_add(base, v_scale(axis, b));
    Ok(true)
}

/// Runs the bounded corrector over a frame list.
///
/// `frames` are the report frames; `eval_frames` are the
/// clip frames they evaluate at (identical except for looped
/// runs, where display frames wrap). The corrector never
/// mutates the clips: all edits live in the returned offset
/// document.
#[allow(clippy::too_many_arguments)]
pub fn solve(
    scene: &Scene,
    frames: &[i64],
    eval_frames: &[i64],
    ids: &InputIds,
    head_frame: HeadFrame,
) -> ContactResult<SolveOutput> {
    let n = frames.len();
    let mut poses = base_poses(scene, eval_frames);
    let mut status_counts: BTreeMap<String, usize> = BTreeMap::new();

    // ---- Presolve: check + pair states + authored targets.
    let presolve = {
        let mut rows = Vec::with_capacity(n);
        for i in 0..n {
            let m = scene.measure(eval_frames[i], &poses[i]);
            rows.push(frame_row(frames[i], &m));
        }
        CheckRun { frames: rows }
    };
    let mut presolve_pairs: Vec<Vec<PairState>> = Vec::with_capacity(n);
    let mut palm_targets: Vec<BTreeMap<String, V3>> = Vec::with_capacity(n);
    let mut approach_targets: Vec<BTreeMap<String, f64>> = Vec::with_capacity(n);
    for i in 0..n {
        let ef = eval_frames[i];
        let m = scene.measure(ef, &poses[i]);
        let states = scene.pair_states(ef, &poses[i], &m)?;
        let mut palms = BTreeMap::new();
        let mut approaches = BTreeMap::new();
        for pair in &scene.set.pairs {
            match pair.mode.as_str() {
                "hold" => {
                    let st = states.iter().find(|s| s.id == pair.id);
                    let palm = scene.anchor(&pair.a.0, &pair.a.1, ef, &poses[i])?;
                    // Band-conformance shift: a palm floating
                    // beyond half the touch band is pulled
                    // toward the surface, capped by the
                    // authored-depth headroom in its zone.
                    let mut target = palm;
                    if let (Some(gap), Some(st)) = (st.and_then(|s| s.a_surface_gap), st) {
                        let touch = pair.band.touch_max_gap_m.unwrap_or(CONTACT_GAP_M);
                        let depth_max = pair
                            .band
                            .authored_depth_max_m
                            .unwrap_or(AUTHORED_DEPTH_OK_M);
                        let headroom = (depth_max - st.zone_authored_worst_depth - 0.001).max(0.0);
                        let want = (gap - touch / 2.0).max(0.0);
                        let shift = want.min(headroom);
                        if shift > 0.0 {
                            // Direction: from the palm toward
                            // its nearest front body vertex
                            // (measured in the pair state).
                            if let Some(near) = st.a_nearest {
                                let dir = v_norm(v_sub(near, palm));
                                target = v_add(palm, v_scale(dir, shift));
                            }
                        }
                    }
                    palms.insert(pair.id.clone(), target);
                }
                "approach" => {
                    let pa = scene.anchor(&pair.a.0, &pair.a.1, ef, &poses[i])?;
                    let pb = scene.anchor(&pair.b.0, &pair.b.1, ef, &poses[i])?;
                    approaches.insert(pair.id.clone(), v_dist(pa, pb));
                }
                _ => {}
            }
        }
        presolve_pairs.push(states);
        palm_targets.push(palms);
        approach_targets.push(approaches);
    }

    // ---- Correction.
    // (a) Root offsets, Form 2 law of record: a SINGLE pass
    // from the presolve measure — horizontal root-to-root
    // axis, presolve worst unexplained depth + 4 mm,
    // centred 5-frame smoothing, magnitude cap. (An
    // iterated root step was measured worse in this lane's
    // first run: re-measured depths saturate at the probe
    // band, so each further root pass added another
    // band-width of separation — 0.034 m growing to
    // 0.135 m over four rounds — and destroyed the lean
    // geometry the later steps exist to restore. The root
    // law of record is single-pass; iteration belongs to
    // steps (b)/(c).)
    let mut rounds: Vec<RoundInfo> = Vec::new();
    {
        let mut adjusted = 0usize;
        for i in 0..n {
            let row = &presolve.frames[i];
            let Some((depth, ..)) = row.worst_unexplained else {
                continue;
            };
            if depth <= PEN_TOL_M {
                continue;
            }
            let ef = eval_frames[i];
            let fg = scene.front_globals(ef);
            let bg = scene.behind_globals(ef, &poses[i]);
            let hips_f = scene
                .front
                .rig
                .node_index("mixamorig:Hips")
                .unwrap_or(0);
            let hips_b = scene
                .behind
                .rig
                .node_index("mixamorig:Hips")
                .unwrap_or(0);
            let mut axis = v_sub(
                bg[hips_b].translation_of(),
                fg[hips_f].translation_of(),
            );
            axis[1] = 0.0;
            let l = v_len(axis);
            let axis = if l > 1e-9 {
                v_scale(axis, 1.0 / l)
            } else {
                [0.0, 0.0, -1.0]
            };
            let new = v_scale(axis, depth + 0.004);
            if v_len(new) > 1e-9 {
                adjusted += 1;
            }
            poses[i].extra_offset = new;
        }
        // Centred 5-frame smoothing over the whole table,
        // then the magnitude cap.
        let table: Vec<V3> = poses.iter().map(|p| p.extra_offset).collect();
        for (i, pose) in poses.iter_mut().enumerate() {
            let lo = i.saturating_sub(2);
            let hi = (i + 3).min(n);
            let mut acc = [0.0; 3];
            for t in table.iter().take(hi).skip(lo) {
                acc = v_add(acc, *t);
            }
            let mut sm = v_scale(acc, 1.0 / (hi - lo) as f64);
            let mag = v_len(sm);
            if mag > SOLVE_CAP_M {
                sm = v_scale(sm, SOLVE_CAP_M / mag);
            }
            pose.extra_offset = sm;
        }
        // Charter (G-9 charter spike, 2026-12-12): project
        // the root offsets at declared-beat frames so the
        // root step cannot push a beat out of its band
        // (see project_root_offset_for_beat).
        for i in 0..n {
            let ef = eval_frames[i];
            for pair in &scene.set.pairs {
                if pair.mode != "approach" {
                    continue;
                }
                let Some(&(_, target_m)) = pair.beats.iter().find(|(f, _)| *f == ef) else {
                    continue;
                };
                let Some(state) = presolve_pairs[i].iter().find(|s| s.id == pair.id) else {
                    continue;
                };
                project_root_offset_for_beat(
                    scene,
                    ef,
                    &mut poses[i],
                    pair,
                    target_m,
                    state.anchor_distance,
                )?;
            }
        }
        let mut rows = Vec::with_capacity(n);
        for i in 0..n {
            let m = scene.measure(eval_frames[i], &poses[i]);
            rows.push(frame_row(frames[i], &m));
        }
        let after = CheckRun { frames: rows };
        rounds.push(RoundInfo {
            round: 0,
            root_frames_adjusted: adjusted,
            max_offset_m: poses
                .iter()
                .map(|p| v_len(p.extra_offset))
                .fold(0.0f64, f64::max),
            frames_over_tolerance_after: after.frames_over_tolerance(),
        });
    }
    // (b)/(c) rounds: IK limbs toward the hold pairs'
    // authored palm targets and head/neck via the lean
    // step, document order, re-measuring after each round;
    // the root offsets are NOT revisited (Form 2 is
    // single-pass). Residue after the cap is reported.
    let mut current = {
        let mut rows = Vec::with_capacity(n);
        for i in 0..n {
            let m = scene.measure(eval_frames[i], &poses[i]);
            rows.push(frame_row(frames[i], &m));
        }
        CheckRun { frames: rows }
    };
    for round in 1..=CORRECTOR_ROUNDS_MAX {
        if current.frames_over_tolerance() == 0 {
            break;
        }
        for i in 0..n {
            let ef = eval_frames[i];
            for pair in &scene.set.pairs {
                if pair.mode != "hold" || !(pair.span.0 <= ef && ef < pair.span.1) {
                    continue;
                }
                let side = pair.a.1.chars().last().unwrap_or('L');
                let target = palm_targets[i][&pair.id];
                solve_arm_chain(
                    scene,
                    ef,
                    &mut poses[i],
                    side,
                    &pair.a.1,
                    target,
                    &mut status_counts,
                )?;
            }
            for pair in &scene.set.pairs {
                if pair.mode != "approach" || !(pair.span.0 <= ef && ef < pair.span.1) {
                    continue;
                }
                // Charter (G-9 charter spike, 2026-12-12):
                // at a declared beat frame the lean restores
                // toward the beat target, not the presolve
                // distance — the beat is the contract.
                let target = match pair.beats.iter().find(|(f, _)| *f == ef) {
                    Some((_, beat_m)) => *beat_m,
                    None => approach_targets[i][&pair.id],
                };
                solve_lean(
                    scene,
                    ef,
                    &mut poses[i],
                    pair,
                    target,
                    &head_frame,
                    &mut status_counts,
                )?;
            }
        }
        // Re-measure.
        let mut rows = Vec::with_capacity(n);
        for i in 0..n {
            let m = scene.measure(eval_frames[i], &poses[i]);
            rows.push(frame_row(frames[i], &m));
        }
        current = CheckRun { frames: rows };
        let max_offset = poses
            .iter()
            .map(|p| v_len(p.extra_offset))
            .fold(0.0f64, f64::max);
        rounds.push(RoundInfo {
            round,
            root_frames_adjusted: 0,
            max_offset_m: max_offset,
            frames_over_tolerance_after: current.frames_over_tolerance(),
        });
        if current.frames_over_tolerance() == 0 {
            break;
        }
    }
    // Charter (G-9 charter spike, 2026-12-12): settle the
    // declared beat frames (see settle_beat_frame). The
    // rounds restore relations; the settle step is the
    // charter's guarantee that a declared beat is not left
    // out of band by the corrector's own geometry limits.
    let mut settled_any = false;
    for i in 0..n {
        let ef = eval_frames[i];
        for pair in &scene.set.pairs {
            if pair.mode != "approach" {
                continue;
            }
            let Some((_, beat_m)) = pair.beats.iter().find(|(f, _)| *f == ef) else {
                continue;
            };
            let d0 = presolve_pairs[i]
                .iter()
                .find(|s| s.id == pair.id)
                .map(|s| s.anchor_distance)
                .unwrap_or(f64::NAN);
            if !d0.is_finite() {
                continue;
            }
            if settle_beat_frame(scene, ef, &mut poses[i], pair, *beat_m, d0)? {
                settled_any = true;
            }
        }
    }
    if settled_any {
        // Re-measure so the postsolve run of record is the
        // settled poses'.
        let mut rows = Vec::with_capacity(n);
        for i in 0..n {
            let m = scene.measure(eval_frames[i], &poses[i]);
            rows.push(frame_row(frames[i], &m));
        }
        current = CheckRun { frames: rows };
    }
    let postsolve = current;

    // ---- Postsolve pair states.
    let mut postsolve_pairs: Vec<Vec<PairState>> = Vec::with_capacity(n);
    for i in 0..n {
        let ef = eval_frames[i];
        let m = scene.measure(ef, &poses[i]);
        postsolve_pairs.push(scene.pair_states(ef, &poses[i], &m)?);
    }

    // ---- Events + couplings (the trace document).
    let trace_doc = build_trace(
        scene,
        frames,
        eval_frames,
        &postsolve_pairs,
        &presolve_pairs,
        ids,
    );

    // ---- The offset document.
    let offsets_doc = build_offsets(scene, frames, eval_frames, &poses, ids, &rounds, head_frame);

    Ok(SolveOutput {
        offsets_doc,
        trace_doc,
        presolve,
        postsolve,
        presolve_pairs,
        postsolve_pairs,
        rounds,
        final_poses: poses,
        head_frame,
        ik_status_counts: status_counts,
    })
}

fn frame_row(frame: i64, m: &FrameMeasure) -> FrameRow {
    let wu = m
        .worst_unexplained()
        .map(|w| (w.depth, w.side.clone(), w.own_dom.clone(), w.other_dom.clone()));
    let wa = m
        .worst_authored()
        .map(|w| (w.depth, w.side.clone(), w.own_dom.clone(), w.other_dom.clone()));
    FrameRow {
        frame,
        class: m.class().to_string(),
        gap: m.gap,
        inside_count: m.inside.len(),
        unexplained_count: m.unexplained().filter(|i| i.depth > PEN_TOL_M).count(),
        unexplained_shallow_count: m
            .unexplained()
            .filter(|i| i.depth <= PEN_TOL_M)
            .count(),
        authored_count: m.authored().count(),
        shell_count: m.shell_inside_count,
        worst_unexplained: wu,
        worst_authored: wa,
    }
}

/// One pair's event/hold table: events are (frame, kind)
/// pairs; holds are (start frame, end frame) pairs.
type PairEvents = (Vec<(i64, &'static str)>, Vec<(i64, i64)>);

/// Events and hold intervals for one pair from its per-frame
/// relation states: (events, holds).
fn pair_events(frames: &[i64], states: &[Vec<PairState>], pair_id: &str) -> PairEvents {
    let mut events = Vec::new();
    let mut holds = Vec::new();
    let mut in_rel = false;
    let mut hold_start = 0i64;
    for (i, &f) in frames.iter().enumerate() {
        let now = states[i]
            .iter()
            .find(|s| s.id == pair_id)
            .is_some_and(|s| s.in_relation);
        if now && !in_rel {
            events.push((f, "enter"));
            hold_start = f;
        }
        if !now && in_rel {
            events.push((f, "release"));
            holds.push((hold_start, frames[i - 1]));
        }
        in_rel = now;
    }
    if in_rel {
        holds.push((hold_start, frames[frames.len() - 1]));
    }
    (events, holds)
}

/// Arc endpoints of record (DESIGN §6 / the coupling laws)
/// for a driven parameter, with provenance. Falls back to
/// the target role clip's own channel endpoints.
fn arc_for(
    scene: &Scene,
    role: &str,
    param: &str,
    span: (i64, i64),
) -> (f64, f64, &'static str) {
    let design: Option<(f64, f64)> = match (role, param) {
        ("front", "tense") => Some((380.0, 60.0)),
        ("front", "settle") => Some((0.0, 500.0)),
        ("front", "eyelid_aperture") => Some((960.0, 520.0)),
        ("front", "pupil_dilate") => Some((0.0, 650.0)),
        _ => None,
    };
    if let Some((a, b)) = design {
        return (a, b, "design-of-record");
    }
    let clip = if role == "front" {
        scene.front.clip
    } else {
        scene.behind.clip
    };
    let a = clip.parameter(param, span.0).unwrap_or(0.0);
    let b = clip.parameter(param, span.1 - 1).unwrap_or(a);
    (a, b, "clip-channel-endpoints")
}

/// Builds the contact-event trace document: per-pair events
/// and holds, pressure series, and the G-2 parameter feed
/// driven by the reaction couplings.
fn build_trace(
    scene: &Scene,
    frames: &[i64],
    eval_frames: &[i64],
    postsolve_pairs: &[Vec<PairState>],
    _presolve_pairs: &[Vec<PairState>],
    ids: &InputIds,
) -> Value {
    let set = scene.set;
    let span = set.span;
    let mut events_json = serde_json::Map::new();
    let mut holds_json = serde_json::Map::new();
    let mut pressure_json = serde_json::Map::new();
    let mut distances_json = serde_json::Map::new();
    for pair in &set.pairs {
        distances_json.insert(
            pair.id.clone(),
            serde_json::json!({
                "anchor_distance_m": frames
                    .iter()
                    .enumerate()
                    .map(|(i, &f)| {
                        let d = postsolve_pairs[i]
                            .iter()
                            .find(|s| s.id == pair.id)
                            .map(|s| s.anchor_distance)
                            .unwrap_or(0.0);
                        serde_json::json!([f, r4(d)])
                    })
                    .collect::<Vec<_>>(),
                "a_surface_gap_m": frames
                    .iter()
                    .enumerate()
                    .map(|(i, &f)| {
                        let g = postsolve_pairs[i]
                            .iter()
                            .find(|s| s.id == pair.id)
                            .and_then(|s| s.a_surface_gap);
                        serde_json::json!([f, g.map(r4)])
                    })
                    .collect::<Vec<_>>(),
            }),
        );
    }
    for pair in &set.pairs {
        let (events, holds) = pair_events(frames, postsolve_pairs, &pair.id);
        events_json.insert(
            pair.id.clone(),
            serde_json::json!(events
                .iter()
                .map(|(f, e)| serde_json::json!({"frame": f, "event": e}))
                .collect::<Vec<_>>()),
        );
        holds_json.insert(
            pair.id.clone(),
            serde_json::json!(holds
                .iter()
                .map(|(s, e)| serde_json::json!([s, e]))
                .collect::<Vec<_>>()),
        );
        if pair.mode == "hold" {
            pressure_json.insert(
                pair.id.clone(),
                serde_json::json!(frames
                    .iter()
                    .enumerate()
                    .map(|(i, &f)| {
                        let p = postsolve_pairs[i]
                            .iter()
                            .find(|s| s.id == pair.id)
                            .map(|s| s.pressure)
                            .unwrap_or(0.0);
                        serde_json::json!([f, r3(p)])
                    })
                    .collect::<Vec<_>>()),
            );
        }
    }
    // Driver signals.
    let grip_ids: Vec<&str> = set
        .pairs
        .iter()
        .filter(|p| p.mode == "hold")
        .map(|p| p.id.as_str())
        .collect();
    let grip_pressure: Vec<f64> = (0..frames.len())
        .map(|i| {
            if grip_ids.is_empty() {
                0.0
            } else {
                grip_ids
                    .iter()
                    .map(|id| {
                        postsolve_pairs[i]
                            .iter()
                            .find(|s| &s.id == id)
                            .map(|s| s.pressure)
                            .unwrap_or(0.0)
                    })
                    .sum::<f64>()
                    / grip_ids.len() as f64
            }
        })
        .collect();
    let (pmin, pmax) = grip_pressure
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &p| {
            (lo.min(p), hi.max(p))
        });
    let s_grip: Vec<f64> = grip_pressure
        .iter()
        .map(|&p| {
            if pmax > pmin {
                ((p - pmin) / (pmax - pmin)).clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect();
    let approach = set.pairs.iter().find(|p| p.mode == "approach");
    let s_lean: Vec<f64> = match approach {
        Some(pair) if pair.beats.len() >= 2 => {
            let d_first = pair.beats.first().map(|b| b.1).unwrap_or(0.0);
            let d_last = pair.beats.last().map(|b| b.1).unwrap_or(0.0);
            (0..frames.len())
                .map(|i| {
                    let d = postsolve_pairs[i]
                        .iter()
                        .find(|s| s.id == pair.id)
                        .map(|s| s.anchor_distance)
                        .unwrap_or(d_first);
                    if d_first > d_last {
                        ((d_first - d) / (d_first - d_last)).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                })
                .collect()
        }
        _ => vec![0.0; frames.len()],
    };
    // Couplings → parameter series.
    let mut params_json = serde_json::Map::new();
    for coupling in &set.couplings {
        let role = coupling.target_role.as_str();
        let driver: &str = if coupling.source.contains("grip") {
            "grip-pressure"
        } else if coupling.source.contains("earlean") && coupling.parameters == ["mouth_shape"] {
            "earlean-hold-gate"
        } else if coupling.source.contains("earlean") {
            "lean-progress"
        } else {
            "none"
        };
        for param in &coupling.parameters {
            let (a, b, arc_source) = arc_for(scene, role, param, span);
            let values: Vec<Value> = frames
                .iter()
                .enumerate()
                .map(|(i, &f)| {
                    let v = match driver {
                        "grip-pressure" => a + (b - a) * s_grip[i],
                        "lean-progress" => a + (b - a) * s_lean[i],
                        "earlean-hold-gate" => {
                            let held = approach.is_some_and(|pair| {
                                postsolve_pairs[i]
                                    .iter()
                                    .find(|s| s.id == pair.id)
                                    .is_some_and(|s| s.in_relation)
                            });
                            if held {
                                a.max(b)
                            } else {
                                let clip = if role == "front" {
                                    scene.front.clip
                                } else {
                                    scene.behind.clip
                                };
                                clip.parameter(param, eval_frames[i]).unwrap_or(a)
                            }
                        }
                        _ => a,
                    };
                    serde_json::json!([f, r3(v)])
                })
                .collect();
            params_json.insert(
                format!("{role}:{param}"),
                serde_json::json!({
                    "target_role": role,
                    "parameter": param,
                    "driver": driver,
                    "provenance": coupling.source,
                    "arc": [a, b],
                    "arc_source": arc_source,
                    "values": values,
                }),
            );
        }
    }
    serde_json::json!({
        "format": TRACE_FORMAT,
        "contact_set": set.name,
        "span": {"start": span.0, "end": span.1},
        "inputs": {
            "front_clip_sha256": ids.front_clip_sha256,
            "behind_clip_sha256": ids.behind_clip_sha256,
            "contact_set_sha256": ids.contact_set_sha256,
            "front_glb_sha256": scene.front.rig.file_sha256,
            "behind_glb_sha256": scene.behind.rig.file_sha256,
        },
        "events": events_json,
        "holds": holds_json,
        "pair_distances": distances_json,
        "pressure_proxy": pressure_json,
        "parameters": params_json,
        "consumption": "frame-indexed G-2 parameter feed: a consumer steps the trace per frame and applies each parameter through the state layer's typed setters (float parameters carry milliunit-scale values, as authored); the contact layer never writes morphs",
    })
}

/// Builds the offset document: per-frame root offsets plus
/// the joint key overrides that differ from the clip's own
/// keys, with input identities and the corrector's account.
fn build_offsets(
    scene: &Scene,
    frames: &[i64],
    eval_frames: &[i64],
    poses: &[PoseState],
    ids: &InputIds,
    rounds: &[RoundInfo],
    head_frame: HeadFrame,
) -> Value {
    let rig = scene.behind.rig;
    let mut frame_rows = Vec::with_capacity(frames.len());
    for (i, &f) in frames.iter().enumerate() {
        let base = scene.behind.clip.base_overrides(eval_frames[i]);
        let mut overrides = serde_json::Map::new();
        for (node, key) in &poses[i].keys {
            if base.get(node) != Some(key) {
                if let Some(name) = rig.nodes[*node].name.clone() {
                    overrides.insert(name, serde_json::json!([key[0], key[1], key[2], key[3]]));
                }
            }
        }
        frame_rows.push(serde_json::json!({
            "frame": f,
            "eval_frame": eval_frames[i],
            "root_offset_xyz_m": [poses[i].extra_offset[0], poses[i].extra_offset[1], poses[i].extra_offset[2]],
            "joint_key_overrides": overrides,
        }));
    }
    let mut doc = serde_json::json!({
        "format": OFFSETS_FORMAT,
        "contact_set": scene.set.name,
        "role_moved": "behind",
        "inputs": {
            "front_clip_sha256": ids.front_clip_sha256,
            "behind_clip_sha256": ids.behind_clip_sha256,
            "contact_set_sha256": ids.contact_set_sha256,
            "front_glb_sha256": scene.front.rig.file_sha256,
            "behind_glb_sha256": scene.behind.rig.file_sha256,
        },
        "corrector": {
            "order": ["root-offsets", "ik-limbs", "look-at-head-neck"],
            "rounds": rounds.iter().map(|r| serde_json::json!({
                "round": r.round,
                "root_frames_adjusted": r.root_frames_adjusted,
                "max_offset_m": r4(r.max_offset_m),
                "frames_over_tolerance_after": r.frames_over_tolerance_after,
            })).collect::<Vec<_>>(),
            "caps": {
                "rounds_max": CORRECTOR_ROUNDS_MAX,
                "root_offset_cap_m": SOLVE_CAP_M,
                "palm_inner_max": PALM_INNER_MAX,
                "swing_cap_rad": SWING_CAP_RAD,
            },
            "head_frame": {
                "forward_local": head_frame.forward_local,
                "up_local": head_frame.up_local,
            },
        },
        "frames": frame_rows,
    });
    let hash = crate::motion_clip::freeze_hash(&doc);
    doc["freeze"] = serde_json::json!({"sha256": hash});
    doc
}

/// Reconstructs a pose state from an offset document (the
/// read-back path): the clip's base keys with the document's
/// overrides and root offset applied.
pub fn pose_from_offsets(
    doc: &Value,
    rig: &Rig,
    clip: &ClipSampler,
    display_frame: i64,
    eval_frame: i64,
) -> ContactResult<PoseState> {
    let frames = doc
        .get("frames")
        .and_then(Value::as_array)
        .ok_or_else(|| ContactError::new("TG-CONTACT-BAD-OFFSETS", "offsets doc has no frames"))?;
    let row = frames
        .iter()
        .find(|r| r.get("frame").and_then(Value::as_i64) == Some(display_frame))
        .ok_or_else(|| {
            ContactError::new(
                "TG-CONTACT-BAD-OFFSETS",
                format!("offsets doc has no frame {display_frame}"),
            )
        })?;
    let off = row
        .get("root_offset_xyz_m")
        .and_then(Value::as_array)
        .map(|a| {
            [
                a[0].as_f64().unwrap_or(0.0),
                a[1].as_f64().unwrap_or(0.0),
                a[2].as_f64().unwrap_or(0.0),
            ]
        })
        .unwrap_or([0.0, 0.0, 0.0]);
    let mut keys = clip.base_overrides(eval_frame);
    if let Some(overrides) = row.get("joint_key_overrides").and_then(Value::as_object) {
        for (name, q) in overrides {
            let node = rig.node_index(name).ok_or_else(|| {
                ContactError::new(
                    "TG-CONTACT-BAD-OFFSETS",
                    format!("offsets doc names joint {name}, absent from the rig"),
                )
            })?;
            let arr = q.as_array().ok_or_else(|| {
                ContactError::new("TG-CONTACT-BAD-OFFSETS", "override is not a quaternion")
            })?;
            keys.insert(
                node,
                [
                    arr[0].as_f64().unwrap_or(0.0),
                    arr[1].as_f64().unwrap_or(0.0),
                    arr[2].as_f64().unwrap_or(0.0),
                    arr[3].as_f64().unwrap_or(1.0),
                ],
            );
        }
    }
    Ok(PoseState {
        extra_offset: off,
        keys,
    })
}

/// The canonical byte form of a document (for freeze
/// hashing and twin-run comparison).
pub fn canonical_json(doc: &Value) -> String {
    to_d_json(doc)
}

/// SHA-256 of a document's canonical bytes.
pub fn document_sha256(doc: &Value) -> String {
    sha256_hex(to_d_json(doc).as_bytes())
}

/// SHA-256 of raw bytes (input identity).
pub fn sha256_of(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}
