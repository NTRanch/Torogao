//! The stroke data model (SPEC §3.1): a stroke is an
//! immutable data record and a sculpt command is
//! exactly one stroke. The recorded samples are the
//! command; replay never re-reads a pointer (Step 4's
//! pointer path produces these records, it is not one).
//!
//! Bounds (SPEC §2.2.4): a stroke carries at most
//! [`MAX_SAMPLES`] samples and refuses by name past it.

use crate::doc::MeshRefusal;

/// The stroke sample bound (SPEC §2.2.4).
pub const MAX_SAMPLES: usize = 4096;

/// The touched-set bound (SPEC §2.2.4).
pub const MAX_TOUCHED: usize = 1_000_000;

/// The seven brushes of SPEC §3.4–§3.10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Draw,
    Smooth,
    Grab,
    Pinch,
    Inflate,
    Scrape,
    Mask,
}

impl Tool {
    /// The command name carrying this tool.
    pub fn command_name(&self) -> &'static str {
        match self {
            Tool::Draw => "mesh.draw",
            Tool::Smooth => "mesh.smooth",
            Tool::Grab => "mesh.grab",
            Tool::Pinch => "mesh.pinch",
            Tool::Inflate => "mesh.inflate",
            Tool::Scrape => "mesh.scrape",
            Tool::Mask => "mesh.mask",
        }
    }

    pub fn from_command_name(name: &str) -> Option<Tool> {
        match name {
            "mesh.draw" => Some(Tool::Draw),
            "mesh.smooth" => Some(Tool::Smooth),
            "mesh.grab" => Some(Tool::Grab),
            "mesh.pinch" => Some(Tool::Pinch),
            "mesh.inflate" => Some(Tool::Inflate),
            "mesh.scrape" => Some(Tool::Scrape),
            "mesh.mask" => Some(Tool::Mask),
            _ => None,
        }
    }
}

/// The falloff laws of SPEC §3.2 (exact formulas in
/// [`falloff`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Falloff {
    Smooth,
    Linear,
    Constant,
    Sphere,
}

/// SPEC §3.2, exact: for a vertex at distance `d` from
/// a sample of radius `r` — Smooth: `t=1-d/r;
/// w=t²(3-2t)`; Linear: `w=1-d/r`; Constant: `w=1`;
/// Sphere: `w=sqrt(max(0,1-(d/r)²))`. All zero for
/// `d >= r`.
pub fn falloff(kind: Falloff, d: f32, r: f32) -> f32 {
    if d >= r {
        return 0.0;
    }
    match kind {
        Falloff::Smooth => {
            let t = 1.0 - d / r;
            t * t * (3.0 - 2.0 * t)
        }
        Falloff::Linear => 1.0 - d / r,
        Falloff::Constant => 1.0,
        Falloff::Sphere => {
            let q = d / r;
            (1.0 - q * q).max(0.0).sqrt()
        }
    }
}

/// Symmetry application (SPEC §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symmetry {
    None,
    MirrorX,
}

/// One recorded stroke sample.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Sample {
    pub pos: [f32; 3],
    pub radius: f32,
    pub strength: f32,
}

/// A stroke (SPEC §3.1, extended per SPIKE §4.1 with
/// the sign Draw/Inflate record and the target Mask
/// records — a path alone cannot reproduce a stroke).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Stroke {
    pub tool: Tool,
    pub samples: Vec<Sample>,
    /// Piecewise-linear control points `[t, value]`
    /// over the stroke parameter; empty means the
    /// constant 1.
    pub radius_curve: Vec<[f32; 2]>,
    pub strength_curve: Vec<[f32; 2]>,
    pub falloff: Falloff,
    /// Feeds the stroke's deterministic RNG (xorshift,
    /// seeded per stroke, consumed in index order —
    /// SPEC §3.3). The seven brushes' semantics consume
    /// no randomness; the seed is carried so a stroke
    /// record is complete and any future consumer is
    /// reproducible by construction.
    pub seed: u64,
    pub symmetry: Symmetry,
    /// The multiresolution level the stroke applies at
    /// (SPEC §4). Step 2: the stroke's level must be a
    /// built level and must equal the stack's active
    /// level (see `validate`).
    pub level: u8,
    /// Draw/Inflate sign: +1 add, -1 subtract.
    pub direction: i32,
    /// Mask's recorded target: 1.0 paint, 0.0 erase.
    pub mask_target: f32,
}

/// Piecewise-linear curve evaluation: control points
/// are used in recorded order (validation requires
/// non-decreasing `t`); outside the recorded range the
/// end values hold; an empty curve is the constant 1.
pub fn eval_curve(curve: &[[f32; 2]], t: f32) -> f32 {
    if curve.is_empty() {
        return 1.0;
    }
    if t <= curve[0][0] {
        return curve[0][1];
    }
    for pair in curve.windows(2) {
        let (t0, v0) = (pair[0][0], pair[0][1]);
        let (t1, v1) = (pair[1][0], pair[1][1]);
        if t <= t1 {
            if t1 <= t0 {
                return v1;
            }
            let a = (t - t0) / (t1 - t0);
            return v0 + (v1 - v0) * a;
        }
    }
    curve[curve.len() - 1][1]
}

/// The stroke's deterministic RNG: xorshift64*, seeded
/// per stroke (SPEC §3.1/§3.3).
pub struct XorShift(pub u64);

impl XorShift {
    pub fn new(seed: u64) -> Self {
        // A zero seed is a fixed point of xorshift;
        // remap it to the golden-ratio constant.
        XorShift(if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

impl Stroke {
    /// Effective radius/strength of sample `i`: its
    /// recorded value × the curves at `t = i/(n-1)`
    /// (SPEC §3.1; a single sample sits at t = 0).
    pub fn effective(&self, i: usize) -> (f32, f32) {
        let n = self.samples.len();
        let t = if n > 1 {
            i as f32 / (n - 1) as f32
        } else {
            0.0
        };
        let s = &self.samples[i];
        (
            s.radius * eval_curve(&self.radius_curve, t),
            s.strength * eval_curve(&self.strength_curve, t),
        )
    }

    /// Validate the stroke record against the stack's
    /// levels, naming every refusal (SPEC §2.2.4). A
    /// stroke at a level the stack has not built is
    /// refused `LevelNotBuilt`; a stroke at a built
    /// level other than the active one is refused
    /// `LevelMismatch` (Step 2: strokes apply at the
    /// active level, §4).
    pub fn validate(&self, doc_level: u8, max_built_level: u8) -> Result<(), MeshRefusal> {
        if self.samples.is_empty() {
            return Err(MeshRefusal::new(
                "EmptyStroke",
                "a stroke carries at least one sample".to_string(),
            ));
        }
        if self.samples.len() > MAX_SAMPLES {
            return Err(MeshRefusal::new(
                "StrokeTooManySamples",
                format!(
                    "stroke carries {} samples; the bound is {MAX_SAMPLES}",
                    self.samples.len()
                ),
            ));
        }
        if self.level > max_built_level {
            return Err(MeshRefusal::new(
                "LevelNotBuilt",
                format!(
                    "stroke applies at level {} but the stack has built only up to level {max_built_level}; mesh.sculpt.set_level builds levels in order",
                    self.level
                ),
            ));
        }
        if self.level != doc_level {
            return Err(MeshRefusal::new(
                "LevelMismatch",
                format!(
                    "stroke applies at level {} but the active level is {doc_level}",
                    self.level
                ),
            ));
        }
        if self.direction != 1 && self.direction != -1 {
            return Err(MeshRefusal::new(
                "InvalidDirection",
                format!("direction {} is neither +1 nor -1", self.direction),
            ));
        }
        if !self.mask_target.is_finite() || !(0.0..=1.0).contains(&self.mask_target) {
            return Err(MeshRefusal::new(
                "InvalidMaskTarget",
                format!("mask target {} is outside [0, 1]", self.mask_target),
            ));
        }
        for (name, curve) in [
            ("radius_curve", &self.radius_curve),
            ("strength_curve", &self.strength_curve),
        ] {
            let mut prev_t = f32::NEG_INFINITY;
            for (i, point) in curve.iter().enumerate() {
                if !point[0].is_finite() || !point[1].is_finite() || point[1] < 0.0 {
                    return Err(MeshRefusal::new(
                        "InvalidCurve",
                        format!("{name} point {i} is non-finite or negative"),
                    ));
                }
                if !(0.0..=1.0).contains(&point[0]) || point[0] < prev_t {
                    return Err(MeshRefusal::new(
                        "InvalidCurve",
                        format!("{name} point {i} has t outside [0, 1] or out of order"),
                    ));
                }
                prev_t = point[0];
            }
        }
        for (i, s) in self.samples.iter().enumerate() {
            if !s.pos.iter().all(|c| c.is_finite()) {
                return Err(MeshRefusal::new(
                    "NonFiniteSample",
                    format!("sample {i} has a non-finite position"),
                ));
            }
            if !s.radius.is_finite() || s.radius <= 0.0 {
                return Err(MeshRefusal::new(
                    "InvalidRadius",
                    format!("sample {i} radius {} must be positive and finite", s.radius),
                ));
            }
            if !s.strength.is_finite() || s.strength < 0.0 {
                return Err(MeshRefusal::new(
                    "InvalidStrength",
                    format!(
                        "sample {i} strength {} must be non-negative and finite",
                        s.strength
                    ),
                ));
            }
        }
        Ok(())
    }
}
