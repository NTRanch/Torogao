//! Core solver: five modal coordinates integrated under
//! fictitious forces, read out to 19 surface points through the
//! base, history, and (400 mL / bra) memory layers.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::SwayError;
use crate::coeffs::{DynamicsCoeffs, ModelCoefficients, Readout400Coeffs, load_coefficients};

/// Standard gravitational acceleration in `m/s^2`.
pub const GRAVITY: f64 = 9.80665;
/// Supported single-breast volumes in millilitres (`mL`).
pub const VOLUMES_ML: [f64; 9] = [
    100.0, 200.0, 300.0, 400.0, 534.21, 635.07, 743.54, 859.93, 984.55,
];
/// Largest supported single-breast volume in millilitres (`mL`).
pub const MAX_VOLUME_ML: f64 = 984.55;
/// Supported garment condition names.
pub const CONDITIONS: [&str; 4] = ["none", "bra", "sports", "bikini"];
/// Canonical 19 breast surface point names.
pub const POINTS: [&str; 19] = [
    "T1", "T2", "U1", "U2", "U3", "U4", "U5", "M1", "M2", "M3", "M4", "M5", "N1", "N2", "N3", "N4",
    "N5", "B2", "B3",
];
/// Standing-still thorax drive vector `[0, -GRAVITY, 0, 0, 0, 0, 0, 0, 0]`.
pub const AT_REST: [f64; 9] = [0.0, -GRAVITY, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
/// Allowed range for the `softness` tuning multiplier.
pub const SOFTNESS_RANGE: (f64, f64) = (1.0, 2.0);
/// Allowed range for the `damping` tuning multiplier.
pub const DAMPING_RANGE: (f64, f64) = (0.25, 1.0);

const DOF: usize = 5;
const MAX_STEP_SEC: f64 = 0.002;
/// Maximum allowed single-call time step (`dt`) in seconds to prevent unbounded substep stalls.
pub const MAX_CALL_DT_SEC: f64 = 10.0;
const REFERENCE_ML: f64 = 743.54;
const HISTORY_LAGS: [f64; 3] = [0.018, 0.075, 0.24];
const HISTORY_CASCADE: f64 = 0.030;
const READOUT400_ENERGY_LAG: f64 = 0.13;

/// Supported garment / support condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Condition {
    /// Unsupported (`"none"`).
    None,
    /// Everyday bra (`"bra"`).
    Bra,
    /// Sports bra (`"sports"`).
    Sports,
    /// Bikini top (`"bikini"`).
    Bikini,
}

impl Condition {
    /// Parses a condition string (canonical ASCII name).
    pub fn parse(value: &str) -> Result<Self, SwayError> {
        match value.trim() {
            "none" => Ok(Self::None),
            "bra" => Ok(Self::Bra),
            "sports" => Ok(Self::Sports),
            "bikini" => Ok(Self::Bikini),
            other => Err(SwayError::InvalidArgument(format!(
                "condition must be one of {CONDITIONS:?}: {other:?}"
            ))),
        }
    }

    /// Returns the index into [`CONDITIONS`].
    pub const fn index(self) -> usize {
        match self {
            Self::None => 0,
            Self::Bra => 1,
            Self::Sports => 2,
            Self::Bikini => 3,
        }
    }

    /// Returns the canonical ASCII name.
    pub const fn as_str(self) -> &'static str {
        CONDITIONS[self.index()]
    }
}

/// Anatomical side selector (`"L"` or `"R"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BreastSide {
    /// Left side (`"L"`).
    L,
    /// Right side (`"R"`), exact mirror image of left.
    R,
}

impl BreastSide {
    /// Parses `"L"` or `"R"`.
    pub fn parse(value: &str) -> Result<Self, SwayError> {
        match value.trim() {
            "L" | "l" => Ok(Self::L),
            "R" | "r" => Ok(Self::R),
            other => Err(SwayError::InvalidArgument(format!(
                "side must be 'L' or 'R': {other:?}"
            ))),
        }
    }

    /// Returns `1.0` for left and `-1.0` for right.
    pub const fn sign(self) -> f64 {
        match self {
            Self::L => 1.0,
            Self::R => -1.0,
        }
    }

    /// Returns `"L"` or `"R"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::L => "L",
            Self::R => "R",
        }
    }
}

/// Displacements or positions of all 19 surface points.
pub type Coords19 = [[f64; 3]; 19];

/// One named 3D breast surface point in thorax coordinates (`m`: `x = left`, `y = up`, `z = forward`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfacePoint {
    /// Point identifier (one of [`POINTS`], e.g. `"N3"` for the tip).
    pub name: String,
    /// Left axis coordinate (`m`).
    pub x: f64,
    /// Up axis coordinate (`m`).
    pub y: f64,
    /// Forward axis coordinate (`m`).
    pub z: f64,
}

#[inline]
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

#[inline]
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Soft saturation `x / sqrt(1 + x^2)`: bounded, smooth, exact at 0.
#[inline]
fn saturate(x: f64) -> f64 {
    x / (1.0 + x * x).sqrt()
}

/// Smooth hinge `0.5 * (x + sqrt(x^2 + w^2))` with corner softness `w`.
#[inline]
fn hinge(x: f64, w: f64) -> f64 {
    0.5 * (x + (x * x + w * w).sqrt())
}

#[inline]
fn hinge_slope(x: f64, w: f64) -> f64 {
    0.5 * (1.0 + x / (x * x + w * w).sqrt())
}

/// Exact exponential lag filter step for a linear ramp input
/// (`u0` at the step start, `u1` at the end).
#[inline]
fn lag_scalar(y: f64, u0: f64, u1: f64, dt: f64, tau: f64) -> f64 {
    let q = dt / tau;
    let e = (-q).exp();
    let m = -(-q).exp_m1() / q;
    e * y + (m - e) * u0 + (1.0 - m) * u1
}

fn lag_array<const N: usize>(
    y: &[f64; N],
    u0: &[f64; N],
    u1: &[f64; N],
    dt: f64,
    tau: f64,
) -> [f64; N] {
    let q = dt / tau;
    let e = (-q).exp();
    let m = -(-q).exp_m1() / q;
    let mut out = [0.0; N];
    for i in 0..N {
        out[i] = e * y[i] + (m - e) * u0[i] + (1.0 - m) * u1[i];
    }
    out
}

/// Gaussian elimination without pivoting (the system is
/// identity-plus-damping by construction, diagonally dominant).
fn solve_5x5(mut m: [[f64; DOF]; DOF], mut y: [f64; DOF]) -> [f64; DOF] {
    for k in 0..DOF {
        let pivot_row = m[k];
        let pivot = pivot_row[k];
        for j in (k + 1)..DOF {
            let q = m[j][k] / pivot;
            for (cell, &p) in m[j][k..].iter_mut().zip(&pivot_row[k..]) {
                *cell -= q * p;
            }
            y[j] -= q * y[k];
        }
    }
    let mut x = [0.0; DOF];
    for k in (0..DOF).rev() {
        let mut sum = 0.0;
        for j in (k + 1)..DOF {
            sum += m[k][j] * x[j];
        }
        x[k] = (y[k] - sum) / m[k][k];
    }
    x
}

#[derive(Clone, Debug)]
struct TunedStrap {
    direction: [f64; DOF],
    slack: f64,
    damping: f64,
    preload: f64,
}

#[derive(Clone, Debug)]
struct DynamicsState {
    coeffs: Arc<ModelCoefficients>,
    stiffness: [[f64; DOF]; DOF],
    damping: [[f64; DOF]; DOF],
    straps: Vec<TunedStrap>,
    z: [f64; DOF],
    v: [f64; DOF],
}

impl DynamicsState {
    fn new(coeffs: Arc<ModelCoefficients>, softness: f64, damping: f64) -> Self {
        let mut state = Self {
            coeffs,
            stiffness: [[0.0; DOF]; DOF],
            damping: [[0.0; DOF]; DOF],
            straps: Vec::with_capacity(12),
            z: [0.0; DOF],
            v: [0.0; DOF],
        };
        state.tune(softness, damping);
        state
    }

    fn dyn_coeffs(&self) -> &DynamicsCoeffs {
        &self.coeffs.dynamics
    }

    /// Applies the tuning multipliers: stiffness scales by
    /// `1/softness`, strap directions by `1/sqrt(softness)`,
    /// damping matrices and strap damping by `damping`.
    fn tune(&mut self, softness: f64, damping: f64) {
        let c = &self.coeffs.dynamics;
        let k = 1.0 / softness.sqrt();
        for i in 0..DOF {
            for j in 0..DOF {
                self.stiffness[i][j] = c.stiffness[i][j] / softness;
                self.damping[i][j] = c.damping[i][j] * damping;
            }
        }
        self.straps.clear();
        for s in &c.straps {
            let dir = std::array::from_fn(|i| s.direction[i] * k);
            self.straps.push(TunedStrap {
                direction: dir,
                slack: s.slack,
                damping: s.damping * damping,
                preload: hinge(-s.slack, c.corner),
            });
        }
    }

    /// Advances the modal state by `dt`, substepping at ≤ 2 ms
    /// with the drive midpoint-interpolated between the previous
    /// and current inputs.
    fn step(&mut self, dt: f64, drive0: &[f64; 9], drive1: &[f64; 9], arm0: f64, arm1: f64) {
        let n = ((dt / MAX_STEP_SEC - 1e-9).ceil() as usize).max(1);
        let h = dt / (n as f64);
        for i in 0..n {
            let q = ((i as f64) + 0.5) / (n as f64);
            let mut d = [0.0; 9];
            for j in 0..9 {
                d[j] = drive0[j] + (drive1[j] - drive0[j]) * q;
            }
            let arm = arm0 + (arm1 - arm0) * q;
            self.substep(h, &d, arm);
        }
    }

    fn substep(&mut self, h: f64, drive: &[f64; 9], arm: f64) {
        let c = &self.coeffs.dynamics;
        let z = self.z;
        let v = self.v;
        let f = [drive[0], drive[1], drive[2]];
        let w = [drive[3], drive[4], drive[5]];
        let a = [drive[6], drive[7], drive[8]];

        // Modal centre and its velocity, then the fictitious
        // forces at that centre: Euler, centrifugal, Coriolis.
        let mut r = c.center;
        let mut rv = [0.0; 3];
        for i in 0..3 {
            for k in 0..DOF {
                r[i] += c.force[k][i] * z[k];
                rv[i] += c.force[k][i] * v[k];
            }
        }
        let euler = cross(a, r);
        let centrifugal = cross(w, cross(w, r));
        let coriolis = cross(w, rv);
        let mut u = [
            f[0] - euler[0] - centrifugal[0] - 2.0 * coriolis[0],
            f[1] - euler[1] - centrifugal[1] - 2.0 * coriolis[1],
            f[2] - euler[2] - centrifugal[2] - 2.0 * coriolis[2],
        ];
        u[1] += GRAVITY;

        let ww = [
            w[0] * w[0],
            w[1] * w[1],
            w[2] * w[2],
            w[0] * w[1],
            w[1] * w[2],
            w[0] * w[2],
        ];
        let mut g = [0.0; DOF];
        for (k, gk) in g.iter_mut().enumerate() {
            let mut linear_force = 0.0;
            for i in 0..3 {
                linear_force += c.force[k][i] * u[i] + c.spin[k][i] * a[i];
            }
            *gk = c.arm[k] * arm + dot(&c.spin_squared[k], &ww) + linear_force
                - dot(&self.stiffness[k], &z);
        }

        let mut m = [[0.0; DOF]; DOF];
        for (k, row) in m.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = (if k == j { 1.0 } else { 0.0 }) + h * self.damping[k][j];
            }
        }

        // Unilateral strap springs: tension only past slack,
        // with a rank-1 damping update to the system matrix.
        for strap in &self.straps {
            let stretch = dot(&strap.direction, &z) - strap.slack;
            let tension = hinge(stretch, c.corner) - strap.preload;
            let hd = h * strap.damping * hinge_slope(stretch, c.corner);
            for (k, (gk, row)) in g.iter_mut().zip(m.iter_mut()).enumerate() {
                *gk -= strap.direction[k] * tension;
                for (cell, &dir_j) in row.iter_mut().zip(strap.direction.iter()) {
                    *cell += hd * strap.direction[k] * dir_j;
                }
            }
        }

        // Radial soft stop beyond the fitted modal radius.
        let size = dot(&z, &z).sqrt();
        if size > c.stop_radius {
            let factor = c.stop_stiffness * (size - c.stop_radius) / size;
            for (gk, &zk) in g.iter_mut().zip(z.iter()) {
                *gk -= factor * zk;
            }
        }

        let rhs = std::array::from_fn(|k| v[k] + h * g[k]);
        self.v = solve_5x5(m, rhs);
        for (zi, (&z0, &vi)) in self.z.iter_mut().zip(z.iter().zip(self.v.iter())) {
            *zi = z0 + h * vi;
        }
    }
}

#[derive(Clone, Debug)]
struct HistoryState {
    last: Option<[f64; 49]>,
    single: [[f64; 49]; 3],
    triple: [[f64; 49]; 3],
}

impl HistoryState {
    fn new() -> Self {
        Self {
            last: None,
            single: [[0.0; 49]; 3],
            triple: [[0.0; 49]; 3],
        }
    }

    /// The 49-dim saturating nonlinear feature vector of one
    /// drive sample (order is part of the fitted data layout).
    fn features(d: &[f64; 9], p: f64) -> [f64; 49] {
        let a = saturate(d[0] / 5.0);
        let b = saturate((d[1] + GRAVITY) / 5.0);
        let c = saturate(d[2] / 5.0);
        let u = saturate(d[3] / 2.5);
        let v = saturate(d[4] / 2.5);
        let w = saturate(d[5] / 2.5);
        let x = saturate(d[6] / 25.0);
        let y = saturate(d[7] / 25.0);
        let z = saturate(d[8] / 25.0);
        [
            a,
            b,
            c,
            p,
            p * p.abs(),
            p * p,
            b * b.abs(),
            a * a,
            c * c,
            b * p,
            u,
            v,
            w,
            x,
            y,
            z,
            v * v,
            v * w,
            u * v,
            u * u,
            w * w,
            y * y,
            y * v,
            v * p,
            y * p,
            u * p,
            w * p,
            v * a,
            v * b,
            v * c,
            y * a,
            y * b,
            y * c,
            v.abs() * v,
            y.abs() * y,
            y * z,
            v * z,
            y * w,
            x * v,
            v * v * v,
            v * v * y,
            y * y * v,
            b * b,
            b * c,
            a * c,
            a * b,
            p * a,
            p * c,
            p * y * y,
        ]
    }

    /// Feeds one drive sample and returns the 196-dim lagged
    /// feature vector: three single lag filters (τ = 18/75/240
    /// ms) plus the third stage of a 3-stage 30 ms cascade.
    fn step(&mut self, dt: f64, d: &[f64; 9], p: f64) -> [f64; 196] {
        let f = Self::features(d, p);
        if let Some(last) = self.last {
            for (s, tau) in self.single.iter_mut().zip(HISTORY_LAGS) {
                *s = lag_array(s, &last, &f, dt, tau);
            }
            let mut before = last;
            let mut now = f;
            let mut next_triple = [[0.0; 49]; 3];
            for (slot, stage) in next_triple.iter_mut().zip(self.triple.iter()) {
                let updated = lag_array(stage, &before, &now, dt, HISTORY_CASCADE);
                before = *stage;
                now = updated;
                *slot = updated;
            }
            self.triple = next_triple;
        } else {
            self.single = [f; 3];
            self.triple = [f; 3];
        }
        self.last = Some(f);

        let mut out = [0.0; 196];
        out[0..49].copy_from_slice(&self.single[0]);
        out[49..98].copy_from_slice(&self.single[1]);
        out[98..147].copy_from_slice(&self.single[2]);
        out[147..196].copy_from_slice(&self.triple[2]);
        out
    }
}

#[derive(Clone, Debug)]
struct Readout400State {
    last: Option<([f64; 7], f64)>,
    energy: f64,
    lags: [[f64; 7]; 3],
}

impl Readout400State {
    fn new() -> Self {
        Self {
            last: None,
            energy: 0.0,
            lags: [[0.0; 7]; 3],
        }
    }

    /// The 400 mL / bra memory layer: energy-gated memory terms
    /// over lagged drive features, a low-energy vertical blend
    /// toward a scaled copy of the base output, state-dependent
    /// terms, and energy-dependent vertical softening.
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        c: &Readout400Coeffs,
        dt: f64,
        d: &[f64; 9],
        p: f64,
        z: &[f64; DOF],
        v: &[f64; DOF],
        xyz: &[f64; 57],
    ) -> [f64; 57] {
        let x = [
            p,
            d[0],
            d[1] + GRAVITY,
            d[2],
            d[6] * 0.1,
            d[7] * 0.1,
            d[8] * 0.1,
        ];
        let energy = dot(&x[1..], &x[1..]) + c.arm_weight * p * p;
        if let Some((last_x, last_energy)) = self.last {
            self.energy = lag_scalar(self.energy, last_energy, energy, dt, READOUT400_ENERGY_LAG);
            for (lag, tau) in self.lags.iter_mut().zip(c.tau) {
                *lag = lag_array(lag, &last_x, &x, dt, tau);
            }
        } else {
            self.energy = energy;
            self.lags = [x; 3];
        }
        self.last = Some((x, energy));

        let q = self.energy;
        let [a, b, c_lag] = self.lags;

        // 1. Arm swing and slow inputs, faded out for vigorous motion.
        let gate = 1.0 / (1.0 + q.max(0.0) / (c.level * c.level));
        let arm = [a[0], b[0], c_lag[0], p - a[0]];
        let mut f1 = [0.0; 26];
        f1[0..4].copy_from_slice(&arm);
        for (i, s) in self.lags.iter().enumerate() {
            f1[4 + i] = s[0] * s[0].abs();
            f1[7 + i] = s[0] * s[0];
        }
        for i in 0..4 {
            f1[10 + i] = gate * arm[i];
        }
        for i in 0..6 {
            f1[14 + i] = gate * a[1 + i] * 0.1;
            f1[20 + i] = gate * b[1 + i] * 0.1;
        }
        let mut out = [0.0; 57];
        for i in 0..57 {
            out[i] = xyz[i] + 0.001 * dot(&f1, &c.memory_weights[i]);
        }

        // 2. For gentle motion the vertical response becomes a scaled copy of the base model.
        let ratio_v = q.max(0.0) / (c.vertical_level * c.vertical_level);
        let weight = 1.0 / (1.0 + ratio_v * ratio_v);
        for (i, &slope) in c.vertical.iter().enumerate() {
            let k = 3 * i + 1;
            out[k] += weight * ((1.0 + slope) * xyz[k] - out[k]);
        }

        // 3. State-dependent terms.
        let mut f2 = [0.0; 28];
        for i in 0..DOF {
            f2[i] = saturate(z[i] / 0.009);
            f2[DOF + i] = saturate(v[i] / 0.28);
        }
        f2[10] = p;
        f2[11] = a[0];
        f2[12] = b[0];
        f2[13] = c_lag[0];
        f2[14] = p.abs() * p;
        f2[15] = p * p;
        for i in 0..6 {
            f2[16 + i] = 0.1 * a[1 + i];
            f2[22 + i] = 0.1 * b[1 + i];
        }
        for (val, weights) in out.iter_mut().zip(c.state_weights.iter()) {
            *val += 0.001 * dot(weights, &f2);
        }

        let soften_ratio = 1.0 - c.vertical_soften / (1.0 + (q / 16.0).powi(2));
        for (i, val) in out.iter_mut().enumerate() {
            if i % 3 == 1 {
                *val *= soften_ratio;
            }
        }
        out
    }
}

/// Reduced-order FEM model computing 3D displacement of 19 breast surface points on an adult body.
#[derive(Clone, Debug)]
pub struct SwayModel {
    volume_ml: f64,
    condition: Condition,
    side: BreastSide,
    softness: f64,
    damping: f64,
    coeffs: Arc<ModelCoefficients>,
    dynamics: DynamicsState,
    history: HistoryState,
    extra: Option<Readout400State>,
    force: [f64; 3],
    last_input: Option<([f64; 9], f64)>,
}

impl SwayModel {
    /// Creates a new [`SwayModel`].
    ///
    /// `adult` must be `true`; `volume_ml` must match one of [`VOLUMES_ML`].
    pub fn new(
        volume_ml: f64,
        condition: Condition,
        adult: bool,
        side: BreastSide,
        softness: f64,
        damping: f64,
    ) -> Result<Self, SwayError> {
        if !adult {
            return Err(SwayError::NotAdult(
                "This model is for adult bodies only. Pass adult=true to confirm.".to_owned(),
            ));
        }
        let Some(volume_idx) = VOLUMES_ML.iter().position(|&v| v == volume_ml) else {
            return Err(SwayError::InvalidArgument(format!(
                "volume_ml must be one of {VOLUMES_ML:?} (one breast, largest {MAX_VOLUME_ML} mL): {volume_ml}"
            )));
        };
        validate_tuning(softness, damping)?;
        let coeffs = load_coefficients(volume_idx, condition.index())?;
        let dynamics = DynamicsState::new(Arc::clone(&coeffs), softness, damping);
        let extra = coeffs.readout400.as_ref().map(|_| Readout400State::new());
        Ok(Self {
            volume_ml,
            condition,
            side,
            softness,
            damping,
            coeffs,
            dynamics,
            history: HistoryState::new(),
            extra,
            force: [0.0; 3],
            last_input: None,
        })
    }

    /// Returns the configured volume in `mL`.
    pub const fn volume_ml(&self) -> f64 {
        self.volume_ml
    }

    /// Returns the configured garment condition.
    pub const fn condition(&self) -> Condition {
        self.condition
    }

    /// Returns the configured side (`L` or `R`).
    pub const fn side(&self) -> BreastSide {
        self.side
    }

    /// Returns the current softness multiplier (`1.0..=2.0`).
    pub const fn softness(&self) -> f64 {
        self.softness
    }

    /// Returns the current damping multiplier (`0.25..=1.0`).
    pub const fn damping(&self) -> f64 {
        self.damping
    }

    /// The model's effective scalar spring in the estate
    /// ζ/response parameterisation (the torogao jiggle
    /// contract; see `crate::compat`): the mean-diagonal
    /// reduction of the tuned modal stiffness/damping
    /// matrices — ω = sqrt(k̄), ζ = c̄ / (2 sqrt(k̄)),
    /// response = 2π/ω — with unit mass proxy and the model's
    /// per-point displacement bound as the amplitude cap.
    ///
    /// Measured boundary (programme record, Phase 6): ζ
    /// lands inside the jiggle contract's (0, 2] for all 36
    /// coefficient sets; the response of the seven stiffest
    /// sets (100 mL none/bra/bikini, 200 mL bra/bikini,
    /// 300 mL bra/bikini, 0.024–0.047 s) falls below the
    /// jiggle stage's 0.05 s representability floor, and
    /// `JiggleSet::validate` refuses those regions by name.
    /// Expressing them as jiggle regions needs the jiggle
    /// stage's substep rate raised — a torogao-render3d
    /// change, named as a residual in the programme record.
    pub fn spring_params(&self) -> crate::compat::SpringParams {
        let mut k_sum = 0.0;
        let mut c_sum = 0.0;
        for i in 0..DOF {
            k_sum += self.dynamics.stiffness[i][i];
            c_sum += self.dynamics.damping[i][i];
        }
        let k = k_sum / DOF as f64;
        let c = c_sum / DOF as f64;
        let omega = k.sqrt();
        crate::compat::SpringParams {
            damping_ratio: c / (2.0 * omega),
            response_seconds: 2.0 * std::f64::consts::PI / omega,
            mass_proxy: 1.0,
            amplitude_cap_m: crate::compat::SWAY_AMPLITUDE_CAP_M,
        }
    }

    /// Returns the standing rest coordinates of all 19 surface points as raw `[x, y, z]` metres.
    pub fn rest_coords(&self) -> [[f64; 3]; 19] {
        let sign = self.side.sign();
        std::array::from_fn(|i| {
            let r = self.coeffs.readout.points[i].rest;
            [sign * r[0], r[1], r[2]]
        })
    }

    /// Returns the standing rest coordinates of all 19 surface points in metres.
    pub fn rest(&self) -> [SurfacePoint; 19] {
        let coords = self.rest_coords();
        std::array::from_fn(|i| SurfacePoint {
            name: POINTS[i].to_owned(),
            x: coords[i][0],
            y: coords[i][1],
            z: coords[i][2],
        })
    }

    /// Updates `softness` and/or `damping` mid-motion.
    pub fn tune(&mut self, softness: Option<f64>, damping: Option<f64>) -> Result<(), SwayError> {
        let s = softness.unwrap_or(self.softness);
        let d = damping.unwrap_or(self.damping);
        validate_tuning(s, d)?;
        self.softness = s;
        self.damping = d;
        self.dynamics.tune(s, d);
        Ok(())
    }

    /// Resets dynamic state back to standing still.
    pub fn reset(&mut self) {
        self.dynamics.z = [0.0; DOF];
        self.dynamics.v = [0.0; DOF];
        self.history = HistoryState::new();
        self.extra = self
            .coeffs
            .readout400
            .as_ref()
            .map(|_| Readout400State::new());
        self.force = [0.0; 3];
        self.last_input = None;
    }

    /// Allocation-free step returning `(displacements, world_positions)` in metres.
    pub fn step_coords(
        &mut self,
        dt: f64,
        drive: [f64; 9],
        arm: f64,
    ) -> Result<(Coords19, Coords19), SwayError> {
        if !dt.is_finite()
            || dt <= 0.0
            || dt > MAX_CALL_DT_SEC
            || !arm.is_finite()
            || !drive.iter().all(|v| v.is_finite())
        {
            return Err(SwayError::InvalidArgument(format!(
                "step() needs finite 0 < dt <= {MAX_CALL_DT_SEC}, finite arm, and nine finite drive values"
            )));
        }
        if arm.abs() > 1.00001 {
            return Err(SwayError::InvalidArgument(format!(
                "arm must be within -1 to 1: {arm}"
            )));
        }

        // Right side is the exact mirror: negate the lateral
        // drive components and the arm signal on input, and the
        // lateral displacement on output.
        let (d, p) = match self.side {
            BreastSide::L => (drive, arm),
            BreastSide::R => (
                [
                    -drive[0], drive[1], drive[2], drive[3], -drive[4], -drive[5], drive[6],
                    -drive[7], -drive[8],
                ],
                -arm,
            ),
        };

        if let Some((d0, p0)) = self.last_input {
            self.dynamics.step(dt, &d0, &d, p0, p);
            if self.volume_ml != REFERENCE_ML {
                let f0 = self.force_at_rest(&d0);
                let f1 = self.force_at_rest(&d);
                self.force = lag_array(&self.force, &f0, &f1, dt, 0.015);
            }
        }
        self.last_input = Some((d, p));

        let mut out = self.read_base(p);
        if let (Some(extra_state), Some(extra_coeffs)) = (&mut self.extra, &self.coeffs.readout400)
        {
            out = extra_state.step(
                extra_coeffs,
                dt,
                &d,
                p,
                &self.dynamics.z,
                &self.dynamics.v,
                &out,
            );
        }

        let history = self.history.step(dt, &d, p);
        let cap = self.coeffs.history.cap_mm;
        for (i, val) in out.iter_mut().enumerate() {
            let delta = dot(&self.coeffs.history.weights[i], &history).clamp(-cap, cap);
            *val += 0.001 * delta;
        }

        let sign = self.side.sign();
        let disp: [[f64; 3]; 19] =
            std::array::from_fn(|i| [sign * out[3 * i], out[3 * i + 1], out[3 * i + 2]]);
        let pos: [[f64; 3]; 19] = std::array::from_fn(|i| {
            let r = self.coeffs.readout.points[i].rest;
            [
                sign * r[0] + disp[i][0],
                r[1] + disp[i][1],
                r[2] + disp[i][2],
            ]
        });
        Ok((disp, pos))
    }

    /// Advances the simulation by `dt` seconds and returns 19 surface point displacements in metres.
    pub fn step(
        &mut self,
        dt: f64,
        drive: [f64; 9],
        arm: f64,
    ) -> Result<[SurfacePoint; 19], SwayError> {
        let (disp, _) = self.step_coords(dt, drive, arm)?;
        Ok(std::array::from_fn(|i| SurfacePoint {
            name: POINTS[i].to_owned(),
            x: disp[i][0],
            y: disp[i][1],
            z: disp[i][2],
        }))
    }

    /// Adds a displacement array returned by [`Self::step`] onto [`Self::rest`].
    pub fn positions(&self, displacement: &[SurfacePoint; 19]) -> [SurfacePoint; 19] {
        let sign = self.side.sign();
        std::array::from_fn(|i| {
            let r = self.coeffs.readout.points[i].rest;
            SurfacePoint {
                name: POINTS[i].to_owned(),
                x: sign * r[0] + displacement[i].x,
                y: r[1] + displacement[i].y,
                z: r[2] + displacement[i].z,
            }
        })
    }

    fn force_at_rest(&self, d: &[f64; 9]) -> [f64; 3] {
        let r = self.dynamics.dyn_coeffs().center;
        let w = [d[3], d[4], d[5]];
        let a = [d[6], d[7], d[8]];
        let euler = cross(a, r);
        let centrifugal = cross(w, cross(w, r));
        [
            d[0] - euler[0] - centrifugal[0],
            d[1] - euler[1] - centrifugal[1] + GRAVITY,
            d[2] - euler[2] - centrifugal[2],
        ]
    }

    /// The base readout: per-point linear map over the modal
    /// feature vector (z, arm, bend-limited z quadratics — 21
    /// features at the reference volume; other volumes add
    /// arm quadratics, saturated modal velocities, and saturated
    /// rest-force terms for 31), then an asymptotic per-point
    /// magnitude cap (asymptote 1.5 × limit).
    fn read_base(&self, p: f64) -> [f64; 57] {
        let z = self.dynamics.z;
        let limit = self.coeffs.readout.bend_limit;
        let mut bent = [0.0; DOF];
        for i in 0..DOF {
            let ratio = z[i] / limit;
            bent[i] = z[i] / (1.0 + ratio * ratio).sqrt();
        }

        let mut features_buf = [0.0; 31];
        features_buf[..DOF].copy_from_slice(&z);
        features_buf[DOF] = p;
        let mut len = DOF + 1;
        for i in 0..DOF {
            for j in i..DOF {
                features_buf[len] = bent[i] * bent[j];
                len += 1;
            }
        }
        if self.volume_ml != REFERENCE_ML {
            features_buf[len] = p * p.abs();
            features_buf[len + 1] = p * p;
            len += 2;
            for &vi in &self.dynamics.v {
                let ratio = vi / 0.9;
                features_buf[len] = vi / (1.0 + ratio * ratio).sqrt();
                len += 1;
            }
            for &fi in &self.force {
                let ratio = fi / 23.0;
                features_buf[len] = fi / (1.0 + ratio * ratio).sqrt();
                len += 1;
            }
        }
        let features = &features_buf[..len];

        let mut out = [0.0; 57];
        for (idx, pt) in self.coeffs.readout.points.iter().enumerate() {
            let mut d = [
                dot(features, &pt.weights[0]),
                dot(features, &pt.weights[1]),
                dot(features, &pt.weights[2]),
            ];
            let size = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let cap = pt.limit;
            if size > cap {
                let scale = (cap + 0.5 * cap * (1.0 - (-(size - cap) / (0.5 * cap)).exp())) / size;
                for coord in &mut d {
                    *coord *= scale;
                }
            }
            out[3 * idx] = d[0];
            out[3 * idx + 1] = d[1];
            out[3 * idx + 2] = d[2];
        }
        out
    }
}

fn validate_tuning(softness: f64, damping: f64) -> Result<(), SwayError> {
    if !softness.is_finite() || !(SOFTNESS_RANGE.0..=SOFTNESS_RANGE.1).contains(&softness) {
        return Err(SwayError::InvalidArgument(format!(
            "softness must be within {} to {}: {softness}",
            SOFTNESS_RANGE.0, SOFTNESS_RANGE.1
        )));
    }
    if !damping.is_finite() || !(DAMPING_RANGE.0..=DAMPING_RANGE.1).contains(&damping) {
        return Err(SwayError::InvalidArgument(format!(
            "damping must be within {} to {}: {damping}",
            DAMPING_RANGE.0, DAMPING_RANGE.1
        )));
    }
    Ok(())
}
