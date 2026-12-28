//! OpenSeeFace protocol source: a 1,785-byte UDP frame
//! in, an `estate-faceparams/1` parameter frame out.
//!
//! This is a second tracker source beside the VMC/ARKit
//! leg in this crate, feeding the same estate face
//! parameter set (the sumus C4 set: `ParamAngleX/Y/Z`,
//! `ParamEyeLOpen/ROpen`, `ParamEyeBallX/Y`,
//! `ParamBrowLY/RY`, `ParamMouthOpenY`, `ParamMouthForm`).
//! The decoder is pure on bytes; [`recv_frame`] is the
//! one thin socket read. No smoothing lives here — a
//! stream that is smoothed twice is a stream that lies
//! (C4 doctrine); the sender already smooths its
//! features (see below).
//!
//! # Wire format (verified against the sender, not a capture)
//!
//! Little-endian, packed, no padding, exactly
//! [`FRAME_BYTES`] bytes. Layout: `f64` timestamp_s,
//! `i32` face_id, `f32` image_width, `f32` image_height,
//! `f32` eye_open_right, `f32` eye_open_left, `u8`
//! success (1 = 3D fit ok), `f32` pnp_error, `f32x4`
//! quaternion (x, y, z, w), `f32x3` euler_raw (OpenCV
//! RQDecomp3x3 degrees — carried raw, never derived
//! from: it wraps), `f32x3` translation, `f32x68`
//! landmark confidences, 68 2D points packed `(y, x)`
//! (row then column, image coordinates; points 66/67
//! are the pupils), 70 3D points packed `(x, -y, -z)`
//! (the sender negates y and z on the wire; the decoder
//! restores sender space `(x, y, z)`; points 66/67 are
//! pupil positions, 68/69 the eyeball centres), then
//! `f32x14` features in the order of [`Features`].
//!
//! Eye openness on the wire is openness, not blink
//! amount: the sender computes
//! `eye_blink[0] = 1 - clamp(-eye_r_feature, 0..1)` for
//! the RIGHT eye and likewise `[1]` for the left
//! (tracker.py), and names the packet fields after that
//! pair in (right, left) order.
//!
//! # The 14 features: raw measure + normalisation
//!
//! Every feature is computed by the sender's
//! `FeatureExtractor` (tracker.py) from the normalised
//! 3D-fit 2D points, then passed through its `Feature`
//! normaliser. Raw measures (`norm_distance_y` is the
//! mean nose-bridge segment length, `norm_distance_x`
//! the mean jaw width; brow/eye points are first rotated
//! into alignment by the eye-corner line):
//!
//! - `eye_l` / `eye_r`: vertical gap between the upper
//!   and lower lid point means of the aligned eye,
//!   divided by `norm_distance_y`.
//! - `eyebrow_steepness_l`: the negated aligned brow-line
//!   angle in degrees, minus the frame's mean alignment
//!   angle; `eyebrow_steepness_r`: the angle minus that
//!   mean (the sign split mirrors the brows).
//! - `eyebrow_updown_l/r`: (mean brow-endpoint row −
//!   nose-top row) / `norm_distance_y`.
//! - `eyebrow_quirk_l/r`: largest vertical deviation of
//!   the inner brow points from the outer brow endpoint,
//!   divided by `norm_distance_y`.
//! - `mouth_corner_updown_l`: (upper-mouth-line row −
//!   corner point 62 row) / `norm_distance_y`;
//!   `_r` uses corner point 58.
//! - `mouth_corner_inout_l/r`: |face centre column −
//!   corner column| / `norm_distance_x` (62 left, 58
//!   right).
//! - `mouth_open`: vertical gap between the inner-mouth
//!   upper and lower point means / `norm_distance_y`.
//! - `mouth_wide`: |corner 58 column − corner 62
//!   column| / `norm_distance_x`.
//!
//! Normalisation (tracker.py `Feature`, remedian.py):
//! each raw measure feeds a Remedian — a robust running
//! median built from medians of blocks of 64. The output
//! is median-relative: 0 at the running median, scaled
//! to −1 at the observed minimum below the median and
//! +1 at the observed maximum above it. A side's min/max
//! only registers once a value departs the median by a
//! relative threshold (0.15 by default; 0.05 for brow
//! steepness/quirk, 0.02 for mouth inout/wide), the
//! registered extremes are pulled 15% toward the median
//! (`hard_factor`) and decay slowly, and the result is
//! exponentially smoothed (`last*0.2 + new*0.8`). So a
//! feature reads ~0 on a neutral face by construction,
//! and its scale is the sitter's own observed range —
//! the gains below exist because that range is not the
//! parameter range.
//!
//! # Mapping conventions (calibrated on planted quaternions)
//!
//! Angles come from the quaternion alone (never
//! `euler_raw`), decomposed as YXZ Euler in sender
//! (OpenCV camera) space: a planted quaternion rotating
//! +20° about +Y yields `ParamAngleX = +20`, about +X
//! yields `ParamAngleY = +20`, about +Z yields
//! `ParamAngleZ = +20`, each then clamped to ±30.
//! Whether that sign matches a given rig's visual yaw
//! is the named sender/receiver-skew residual, not
//! something this module guesses at twice.
//!
//! Gaze: per eye, `d = pupil3D − centre3D` in restored
//! sender space (x right, y down, z into the scene);
//! the normalised direction components are averaged
//! over both eyes. `ParamEyeBallX = clamp(nx * GAZE_GAIN)`,
//! `ParamEyeBallY = clamp(-ny * GAZE_GAIN)` (the minus
//! turns camera-down into parameter-up).

use std::fmt;
use std::net::UdpSocket;

/// Exact OpenSeeFace frame size in bytes.
pub const FRAME_BYTES: usize = 1785;

/// Gaze direction gain (see module docs).
pub const GAZE_GAIN: f32 = 2.0;
/// Brow up/down feature gain.
pub const BROW_GAIN: f32 = 1.0;
/// Mouth-open feature gain.
pub const MOUTH_GAIN: f32 = 1.0;
/// Mouth-form (corner up/down) feature gain.
pub const FORM_GAIN: f32 = 1.0;

/// The 11 estate face parameters, in C4 spec order.
pub const PARAM_SPEC: [(&str, f32, f32, f32); 11] = [
    ("ParamAngleX", -30.0, 30.0, 0.0),
    ("ParamAngleY", -30.0, 30.0, 0.0),
    ("ParamAngleZ", -30.0, 30.0, 0.0),
    ("ParamEyeLOpen", 0.0, 1.0, 1.0),
    ("ParamEyeROpen", 0.0, 1.0, 1.0),
    ("ParamEyeBallX", -1.0, 1.0, 0.0),
    ("ParamEyeBallY", -1.0, 1.0, 0.0),
    ("ParamBrowLY", -1.0, 1.0, 0.0),
    ("ParamBrowRY", -1.0, 1.0, 0.0),
    ("ParamMouthOpenY", 0.0, 1.0, 0.0),
    ("ParamMouthForm", -1.0, 1.0, 0.0),
];

/// Why a byte slice refused OpenSeeFace decoding.
#[derive(Debug, Clone, PartialEq)]
pub enum OsfError {
    /// The datagram was not exactly [`FRAME_BYTES`] bytes.
    WrongLength { got: usize },
    /// A socket operation failed (receive path only).
    Io(String),
}

impl fmt::Display for OsfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OsfError::WrongLength { got } => {
                write!(
                    f,
                    "OpenSeeFace frame must be {FRAME_BYTES} bytes, got {got}"
                )
            }
            OsfError::Io(message) => write!(f, "OpenSeeFace UDP receive failed: {message}"),
        }
    }
}

impl std::error::Error for OsfError {}

/// The 14 sender features, in wire order. All are
/// median-relative (see module docs): ~0 at neutral.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Features {
    pub eye_l: f32,
    pub eye_r: f32,
    pub eyebrow_steepness_l: f32,
    pub eyebrow_updown_l: f32,
    pub eyebrow_quirk_l: f32,
    pub eyebrow_steepness_r: f32,
    pub eyebrow_updown_r: f32,
    pub eyebrow_quirk_r: f32,
    pub mouth_corner_updown_l: f32,
    pub mouth_corner_inout_l: f32,
    pub mouth_corner_updown_r: f32,
    pub mouth_corner_inout_r: f32,
    pub mouth_open: f32,
    pub mouth_wide: f32,
}

impl Features {
    /// The features in wire order, for the `aux` block.
    pub fn as_array(&self) -> [(&'static str, f32); 14] {
        [
            ("eye_l", self.eye_l),
            ("eye_r", self.eye_r),
            ("eyebrow_steepness_l", self.eyebrow_steepness_l),
            ("eyebrow_updown_l", self.eyebrow_updown_l),
            ("eyebrow_quirk_l", self.eyebrow_quirk_l),
            ("eyebrow_steepness_r", self.eyebrow_steepness_r),
            ("eyebrow_updown_r", self.eyebrow_updown_r),
            ("eyebrow_quirk_r", self.eyebrow_quirk_r),
            ("mouth_corner_updown_l", self.mouth_corner_updown_l),
            ("mouth_corner_inout_l", self.mouth_corner_inout_l),
            ("mouth_corner_updown_r", self.mouth_corner_updown_r),
            ("mouth_corner_inout_r", self.mouth_corner_inout_r),
            ("mouth_open", self.mouth_open),
            ("mouth_wide", self.mouth_wide),
        ]
    }
}

/// One decoded OpenSeeFace frame. `points2d` keeps the
/// wire's `(y, x)` order per point; `points3d` is
/// restored to sender space `(x, y, z)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub timestamp_s: f64,
    pub face_id: i32,
    pub image_width: f32,
    pub image_height: f32,
    /// 0..1 openness, 1 = open. Right eye.
    pub eye_open_right: f32,
    /// 0..1 openness, 1 = open. Left eye.
    pub eye_open_left: f32,
    /// True when the sender's 3D fit succeeded.
    pub success: bool,
    pub pnp_error: f32,
    /// Quaternion (x, y, z, w).
    pub quaternion: [f32; 4],
    /// OpenCV RQDecomp3x3 euler angles, degrees, raw.
    pub euler_raw: [f32; 3],
    pub translation: [f32; 3],
    pub confidences: [f32; 68],
    /// 68 points, each `(y, x)` in image coordinates.
    pub points2d: [[f32; 2]; 68],
    /// 70 points in restored sender space `(x, y, z)`.
    pub points3d: [[f32; 3]; 70],
    pub features: Features,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn f32(&mut self) -> f32 {
        let v = f32::from_le_bytes(self.bytes[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        v
    }
    fn f64(&mut self) -> f64 {
        let v = f64::from_le_bytes(self.bytes[self.at..self.at + 8].try_into().unwrap());
        self.at += 8;
        v
    }
    fn i32(&mut self) -> i32 {
        let v = i32::from_le_bytes(self.bytes[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        v
    }
    fn u8(&mut self) -> u8 {
        let v = self.bytes[self.at];
        self.at += 1;
        v
    }
}

/// Decodes one frame. Pure on bytes; any length other
/// than [`FRAME_BYTES`] is refused by name, never a panic.
pub fn decode(bytes: &[u8]) -> Result<Frame, OsfError> {
    if bytes.len() != FRAME_BYTES {
        return Err(OsfError::WrongLength { got: bytes.len() });
    }
    let mut r = Reader { bytes, at: 0 };
    let timestamp_s = r.f64();
    let face_id = r.i32();
    let image_width = r.f32();
    let image_height = r.f32();
    let eye_open_right = r.f32();
    let eye_open_left = r.f32();
    let success = r.u8() != 0;
    let pnp_error = r.f32();
    let quaternion = [r.f32(), r.f32(), r.f32(), r.f32()];
    let euler_raw = [r.f32(), r.f32(), r.f32()];
    let translation = [r.f32(), r.f32(), r.f32()];
    let mut confidences = [0.0_f32; 68];
    for c in &mut confidences {
        *c = r.f32();
    }
    let mut points2d = [[0.0_f32; 2]; 68];
    for p in &mut points2d {
        *p = [r.f32(), r.f32()]; // wire order: (y, x)
    }
    let mut points3d = [[0.0_f32; 3]; 70];
    for p in &mut points3d {
        let (x, neg_y, neg_z) = (r.f32(), r.f32(), r.f32());
        *p = [x, -neg_y, -neg_z]; // restore sender space
    }
    let f = &mut r;
    let features = Features {
        eye_l: f.f32(),
        eye_r: f.f32(),
        eyebrow_steepness_l: f.f32(),
        eyebrow_updown_l: f.f32(),
        eyebrow_quirk_l: f.f32(),
        eyebrow_steepness_r: f.f32(),
        eyebrow_updown_r: f.f32(),
        eyebrow_quirk_r: f.f32(),
        mouth_corner_updown_l: f.f32(),
        mouth_corner_inout_l: f.f32(),
        mouth_corner_updown_r: f.f32(),
        mouth_corner_inout_r: f.f32(),
        mouth_open: f.f32(),
        mouth_wide: f.f32(),
    };
    debug_assert_eq!(r.at, FRAME_BYTES);
    Ok(Frame {
        timestamp_s,
        face_id,
        image_width,
        image_height,
        eye_open_right,
        eye_open_left,
        success,
        pnp_error,
        quaternion,
        euler_raw,
        translation,
        confidences,
        points2d,
        points3d,
        features,
    })
}

/// The 11 estate face parameters solved from one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceParams {
    pub angle_x: f32,
    pub angle_y: f32,
    pub angle_z: f32,
    pub eye_l_open: f32,
    pub eye_r_open: f32,
    pub eyeball_x: f32,
    pub eyeball_y: f32,
    pub brow_l_y: f32,
    pub brow_r_y: f32,
    pub mouth_open_y: f32,
    pub mouth_form: f32,
}

impl Default for FaceParams {
    /// The C4 spec defaults (eyes open, everything else 0).
    fn default() -> Self {
        FaceParams {
            angle_x: 0.0,
            angle_y: 0.0,
            angle_z: 0.0,
            eye_l_open: 1.0,
            eye_r_open: 1.0,
            eyeball_x: 0.0,
            eyeball_y: 0.0,
            brow_l_y: 0.0,
            brow_r_y: 0.0,
            mouth_open_y: 0.0,
            mouth_form: 0.0,
        }
    }
}

impl FaceParams {
    /// The parameters in C4 spec order, by name.
    pub fn as_array(&self) -> [(&'static str, f32); 11] {
        [
            ("ParamAngleX", self.angle_x),
            ("ParamAngleY", self.angle_y),
            ("ParamAngleZ", self.angle_z),
            ("ParamEyeLOpen", self.eye_l_open),
            ("ParamEyeROpen", self.eye_r_open),
            ("ParamEyeBallX", self.eyeball_x),
            ("ParamEyeBallY", self.eyeball_y),
            ("ParamBrowLY", self.brow_l_y),
            ("ParamBrowRY", self.brow_r_y),
            ("ParamMouthOpenY", self.mouth_open_y),
            ("ParamMouthForm", self.mouth_form),
        ]
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    finite(v).clamp(lo, hi)
}

fn clamp01(v: f32) -> f32 {
    clamp(v, 0.0, 1.0)
}

/// YXZ Euler angles in degrees from a quaternion
/// (x, y, z, w); a non-finite or near-zero quaternion
/// is the identity. See the module docs for the
/// planted-quaternion sign convention.
fn yxz_degrees(q: [f32; 4]) -> (f32, f32, f32) {
    let [x, y, z, w] = q.map(finite);
    let norm = (x * x + y * y + z * z + w * w).sqrt();
    if norm < 1e-6 {
        return (0.0, 0.0, 0.0);
    }
    let (x, y, z, w) = (x / norm, y / norm, z / norm, w / norm);
    // Rotation matrix elements the YXZ extraction reads.
    let r02 = 2.0 * (x * z + w * y);
    let r12 = 2.0 * (y * z - w * x);
    let r22 = 1.0 - 2.0 * (x * x + y * y);
    let r10 = 2.0 * (x * y + w * z);
    let r11 = 1.0 - 2.0 * (x * x + z * z);
    let yaw = r02.atan2(r22);
    let pitch = (-r12).clamp(-1.0, 1.0).asin();
    let roll = r10.atan2(r11);
    (yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees())
}

fn gaze_axis(pupil: [f32; 3], centre: [f32; 3], axis: usize) -> f32 {
    let d = [
        finite(pupil[0]) - finite(centre[0]),
        finite(pupil[1]) - finite(centre[1]),
        finite(pupil[2]) - finite(centre[2]),
    ];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1e-6 { 0.0 } else { d[axis] / len }
}

/// Solves the estate parameters from one decoded frame.
/// Pure; the output is always finite (non-finite inputs
/// read as 0 on their own channel). The hold policy for
/// failed frames lives in [`Source`], not here.
pub fn map_frame(frame: &Frame) -> FaceParams {
    let (yaw, pitch, roll) = yxz_degrees(frame.quaternion);
    let nx = (gaze_axis(frame.points3d[66], frame.points3d[68], 0)
        + gaze_axis(frame.points3d[67], frame.points3d[69], 0))
        / 2.0;
    let ny = (gaze_axis(frame.points3d[66], frame.points3d[68], 1)
        + gaze_axis(frame.points3d[67], frame.points3d[69], 1))
        / 2.0;
    let feat = &frame.features;
    FaceParams {
        angle_x: clamp(yaw, -30.0, 30.0),
        angle_y: clamp(pitch, -30.0, 30.0),
        angle_z: clamp(roll, -30.0, 30.0),
        eye_l_open: clamp01(frame.eye_open_left),
        eye_r_open: clamp01(frame.eye_open_right),
        eyeball_x: clamp(nx * GAZE_GAIN, -1.0, 1.0),
        eyeball_y: clamp(-ny * GAZE_GAIN, -1.0, 1.0),
        brow_l_y: clamp(feat.eyebrow_updown_l * BROW_GAIN, -1.0, 1.0),
        brow_r_y: clamp(feat.eyebrow_updown_r * BROW_GAIN, -1.0, 1.0),
        mouth_open_y: clamp01(feat.mouth_open * MOUTH_GAIN),
        mouth_form: clamp(
            (finite(feat.mouth_corner_updown_l) + finite(feat.mouth_corner_updown_r)) / 2.0
                * FORM_GAIN,
            -1.0,
            1.0,
        ),
    }
}

fn num(v: f32) -> String {
    let v = finite(v);
    if v == 0.0 {
        "0".to_string() // also normalises -0
    } else {
        format!("{v}")
    }
}

fn params_json(p: &FaceParams) -> String {
    let parts: Vec<String> = p
        .as_array()
        .iter()
        .map(|(name, v)| format!("\"{name}\":{}", num(*v)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// The stateful source: frames in, `estate-faceparams/1`
/// JSONL out. On a `success = 0` frame it emits
/// `face:false` with the previous parameters held —
/// hold, never invent (C4 doctrine). Before any good
/// frame, the held value is the spec default.
#[derive(Debug, Default)]
pub struct Source {
    index: u64,
    held: Option<FaceParams>,
}

impl Source {
    pub fn new() -> Source {
        Source::default()
    }

    /// The stream header line: format id, the source
    /// block (protocol, frame size, gains), and the
    /// 11-parameter spec.
    pub fn header(&self) -> String {
        let spec: Vec<String> = PARAM_SPEC
            .iter()
            .map(|(id, min, max, default)| {
                format!(
                    "{{\"id\":\"{id}\",\"min\":{},\"max\":{},\"default\":{}}}",
                    num(*min),
                    num(*max),
                    num(*default)
                )
            })
            .collect();
        format!(
            "{{\"format\":\"estate-faceparams/1\",\"source\":{{\"kind\":\"openseeface\",\
             \"protocol\":\"OpenSeeFace\",\"frame_bytes\":{FRAME_BYTES},\
             \"gains\":{{\"gaze\":{},\"brow\":{},\"mouth\":{},\"form\":{}}}}},\
             \"params\":[{}]}}",
            num(GAZE_GAIN),
            num(BROW_GAIN),
            num(MOUTH_GAIN),
            num(FORM_GAIN),
            spec.join(",")
        )
    }

    /// The parameters currently held (spec defaults
    /// before the first good frame).
    pub fn held(&self) -> FaceParams {
        self.held.unwrap_or_default()
    }

    /// Emits one stream line for a decoded frame.
    pub fn push_frame(&mut self, frame: &Frame) -> String {
        let face = frame.success;
        let params = if face {
            let solved = map_frame(frame);
            self.held = Some(solved);
            solved
        } else {
            self.held()
        };
        let feat: Vec<String> = frame
            .features
            .as_array()
            .iter()
            .map(|(name, v)| format!("\"{name}\":{}", num(*v)))
            .collect();
        let line = format!(
            "{{\"i\":{},\"t\":{},\"face\":{face},\"p\":{},\"aux\":{{\"features\":{{{}}},\
             \"eye_open_right\":{},\"eye_open_left\":{},\"pnp_error\":{}}}}}",
            self.index,
            if frame.timestamp_s.is_finite() {
                format!("{}", frame.timestamp_s)
            } else {
                "0".to_string()
            },
            params_json(&params),
            feat.join(","),
            num(frame.eye_open_right),
            num(frame.eye_open_left),
            num(frame.pnp_error),
        );
        self.index += 1;
        line
    }

    /// Decodes and emits one stream line from raw bytes.
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Result<String, OsfError> {
        let frame = decode(bytes)?;
        Ok(self.push_frame(&frame))
    }
}

/// Receives one OpenSeeFace datagram from a bound
/// socket. A read timeout is `Ok(None)` — a quiet feed
/// is the normal tracking-loss case, and [`Source`]'s
/// hold policy owns what happens next.
pub fn recv_frame(socket: &UdpSocket) -> Result<Option<Frame>, OsfError> {
    let mut buffer = [0_u8; FRAME_BYTES];
    match socket.recv(&mut buffer) {
        Ok(len) => decode(&buffer[..len]).map(Some),
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            Ok(None)
        }
        Err(err) => Err(OsfError::Io(err.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic frame builder: every field planted.
    struct Plant {
        bytes: Vec<u8>,
    }

    impl Plant {
        fn new() -> Plant {
            let mut p = Plant {
                bytes: vec![0_u8; FRAME_BYTES],
            };
            p.f64_at(0, 1.25);
            p.i32_at(8, 3);
            p.f32_at(12, 640.0);
            p.f32_at(16, 480.0);
            p.f32_at(20, 1.0); // eye_open_right
            p.f32_at(24, 1.0); // eye_open_left
            p.bytes[28] = 1; // success
            p.f32_at(33, 0.0);
            p.f32_at(37, 0.0);
            p.f32_at(41, 0.0);
            p.f32_at(45, 1.0); // quaternion identity
            p
        }
        fn f32_at(&mut self, at: usize, v: f32) {
            self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        fn f64_at(&mut self, at: usize, v: f64) {
            self.bytes[at..at + 8].copy_from_slice(&v.to_le_bytes());
        }
        fn i32_at(&mut self, at: usize, v: i32) {
            self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        /// 3D point `n` in sender space; the builder
        /// applies the wire's y/z negation.
        fn point3d(&mut self, n: usize, x: f32, y: f32, z: f32) {
            let at = 889 + n * 12;
            self.f32_at(at, x);
            self.f32_at(at + 4, -y);
            self.f32_at(at + 8, -z);
        }
        /// Feature `n` in wire order.
        fn feature(&mut self, n: usize, v: f32) {
            self.f32_at(1729 + n * 4, v);
        }
        fn decode(&self) -> Frame {
            decode(&self.bytes).expect("planted frame decodes")
        }
    }

    #[test]
    fn round_trip_restores_wire_orders_and_negations() {
        let mut p = Plant::new();
        p.f32_at(29, 2.5); // pnp_error
        p.f32_at(49, 10.0);
        p.f32_at(53, 20.0);
        p.f32_at(57, 30.0); // euler_raw
        p.f32_at(61, 1.0);
        p.f32_at(65, 2.0);
        p.f32_at(69, 3.0); // translation
        p.f32_at(73, 0.11); // confidence 0
        p.f32_at(73 + 67 * 4, 0.99); // confidence 67
        // 2D point 5: wire (y=111, x=222).
        p.f32_at(345 + 5 * 8, 111.0);
        p.f32_at(345 + 5 * 8 + 4, 222.0);
        p.point3d(7, 1.0, 2.0, 3.0);
        p.point3d(66, 4.0, 5.0, 6.0);
        for n in 0..14 {
            p.feature(n, n as f32 / 10.0);
        }
        let f = p.decode();
        assert_eq!(f.timestamp_s, 1.25);
        assert_eq!(f.face_id, 3);
        assert_eq!(f.image_width, 640.0);
        assert_eq!(f.eye_open_right, 1.0);
        assert!(f.success);
        assert_eq!(f.pnp_error, 2.5);
        assert_eq!(f.quaternion, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(f.euler_raw, [10.0, 20.0, 30.0]);
        assert_eq!(f.translation, [1.0, 2.0, 3.0]);
        assert_eq!(f.confidences[0], 0.11);
        assert_eq!(f.confidences[67], 0.99);
        assert_eq!(f.points2d[5], [111.0, 222.0], "2D wire order is (y, x)");
        assert_eq!(f.points3d[7], [1.0, 2.0, 3.0], "3D y/z negation restored");
        assert_eq!(f.points3d[66], [4.0, 5.0, 6.0]);
        assert_eq!(f.features.eye_l, 0.0);
        assert_eq!(f.features.eye_r, 0.1);
        assert_eq!(f.features.mouth_open, 1.2);
        assert_eq!(f.features.mouth_wide, 1.3);
    }

    #[test]
    fn mapping_blink_gaze_brow_and_mouth() {
        let mut p = Plant::new();
        p.f32_at(20, 0.1); // right eye nearly closed
        p.f32_at(24, 0.9); // left eye open
        // Gaze: both pupils +x and +y (down) of centres,
        // direction (0.5, 0.5, sqrt(0.5)) per eye.
        let dz = 0.5_f32.sqrt();
        p.point3d(68, 0.0, 0.0, 0.0);
        p.point3d(66, 0.5, 0.5, dz);
        p.point3d(69, 10.0, 10.0, 10.0);
        p.point3d(67, 10.5, 10.5, 10.0 + dz);
        p.feature(3, 0.4); // eyebrow_updown_l
        p.feature(6, -0.2); // eyebrow_updown_r
        p.feature(8, 0.6); // mouth_corner_updown_l
        p.feature(10, 0.2); // mouth_corner_updown_r
        p.feature(12, 0.7); // mouth_open
        let params = map_frame(&p.decode());
        assert_eq!(params.eye_r_open, 0.1);
        assert_eq!(params.eye_l_open, 0.9);
        assert!(
            (params.eyeball_x - 1.0).abs() < 1e-6,
            "0.5 * GAZE_GAIN clamps to 1"
        );
        assert!(
            (params.eyeball_y + 1.0).abs() < 1e-6,
            "camera-down is parameter-down"
        );
        assert_eq!(params.brow_l_y, 0.4);
        assert_eq!(params.brow_r_y, -0.2);
        assert_eq!(params.mouth_open_y, 0.7);
        assert!((params.mouth_form - 0.4).abs() < 1e-6);
    }

    #[test]
    fn mapping_angles_from_planted_quaternions() {
        let half = (10.0_f32).to_radians();
        let (s, c) = (half.sin(), half.cos());
        let mut yaw = Plant::new();
        yaw.f32_at(33, 0.0);
        yaw.f32_at(37, s);
        yaw.f32_at(41, 0.0);
        yaw.f32_at(45, c); // +20 deg about +Y
        let params = map_frame(&yaw.decode());
        assert!(
            (params.angle_x - 20.0).abs() < 1e-3,
            "yaw: {}",
            params.angle_x
        );
        assert!(params.angle_y.abs() < 1e-3 && params.angle_z.abs() < 1e-3);

        let mut pitch = Plant::new();
        pitch.f32_at(33, s);
        pitch.f32_at(37, 0.0);
        pitch.f32_at(41, 0.0);
        pitch.f32_at(45, c); // +20 deg about +X
        assert!((map_frame(&pitch.decode()).angle_y - 20.0).abs() < 1e-3);

        let mut roll = Plant::new();
        roll.f32_at(33, 0.0);
        roll.f32_at(37, 0.0);
        roll.f32_at(41, s);
        roll.f32_at(45, c); // +20 deg about +Z
        assert!((map_frame(&roll.decode()).angle_z - 20.0).abs() < 1e-3);

        // A 90-degree yaw clamps to the Cubism range.
        let mut big = Plant::new();
        let h45 = (45.0_f32).to_radians();
        big.f32_at(37, h45.sin());
        big.f32_at(45, h45.cos());
        assert_eq!(map_frame(&big.decode()).angle_x, 30.0);
    }

    #[test]
    fn bad_lengths_refuse_by_name_never_panic() {
        for len in [0_usize, 1, 1784, 1786, 10000] {
            let bytes = vec![0_u8; len];
            assert_eq!(
                decode(&bytes),
                Err(OsfError::WrongLength { got: len }),
                "length {len}"
            );
        }
    }

    #[test]
    fn nan_frame_maps_finite_and_never_panics() {
        let mut p = Plant::new();
        for at in (33..49).step_by(4) {
            p.f32_at(at, f32::NAN); // quaternion
        }
        for n in 0..14 {
            p.feature(n, f32::NAN);
        }
        p.f32_at(20, f32::NAN);
        p.point3d(66, f32::NAN, f32::NAN, f32::NAN);
        let params = map_frame(&p.decode());
        for (_, v) in params.as_array() {
            assert!(v.is_finite());
        }
        let mut source = Source::new();
        let line = source.push_bytes(&p.bytes).expect("nan frame still emits");
        assert!(
            !line.contains("NaN"),
            "stream stays valid JSON numbers: {line}"
        );
    }

    #[test]
    fn failed_frame_holds_previous_parameters() {
        let mut source = Source::new();
        assert!(source.header().contains("estate-faceparams/1"));
        assert!(source.header().contains("OpenSeeFace"));
        let mut good = Plant::new();
        good.f32_at(24, 0.25);
        let first = source.push_bytes(&good.bytes).expect("good frame");
        assert!(first.contains("\"face\":true"), "{first}");
        assert!(first.contains("\"ParamEyeLOpen\":0.25"), "{first}");

        good.bytes[28] = 0; // success = 0
        good.f32_at(24, 0.99); // would-be new value, must not land
        let held = source.push_bytes(&good.bytes).expect("failed frame");
        assert!(held.contains("\"face\":false"), "{held}");
        assert!(
            held.contains("\"ParamEyeLOpen\":0.25"),
            "held, not invented: {held}"
        );
        assert!(held.contains("\"i\":1"), "{held}");
    }
}
