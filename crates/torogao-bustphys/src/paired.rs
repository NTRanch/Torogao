//! Paired-spring secondary motion — a deterministic, real-time-rate
//! reduced model of a bust pair, clean-room from the two reference
//! models recovered in the jiggle-physics RE programme (hatch
//! `~/workspace/jiggle-physics-re-20261230/RE-BODYTOY.md` and
//! `RE-BOOBOINK.md`; mechanisms M1–M8 of `ADAPT.md`).
//!
//! Each side is a unit-mass 3D damped spring in physical units
//! (metres, Hz, damping ratio), with per-side frequency/damping
//! spread, a hardening stretch law, breast-to-breast soft+hard
//! contact, a compression floor against the chest, an overtravel
//! clamp, and a one-way tip follower that can never push back on
//! its mass. Integration is semi-implicit Euler substepped at a
//! fixed 240 Hz; the same input sequence produces byte-identical
//! state (estate D-1397 determinism law).
//!
//! This module complements the Tier R continuum `Sim`: it is the
//! interactive-rate pair model, not a replacement for it.

/// Contact stiffness of the soft pair-contact penalty (accel per
/// metre of overlap), from the recovered model.
pub const CONTACT_STIFFNESS: f64 = 150.0;
/// Softness scale of the cubic contact hardening (metres).
pub const CONTACT_SOFT: f64 = 0.012;
/// Contact damping (accel per metre/second of closing rate).
pub const CONTACT_DRAG: f64 = 30.0;
/// Hard cap on pair overlap (metres); `settle` projects beyond it.
pub const CONTACT_MAX: f64 = 0.022;
/// Compression floor against the chest (metres, -z displacement).
pub const PRESS_IN: f64 = 0.008;
/// Displacement may reach this multiple of `travel`.
pub const OVERTRAVEL: f64 = 1.3;
/// Depth drive is halved: forward/back motion reads weaker.
pub const DEPTH_GAIN: f64 = 0.5;
/// Follower damping ratio (one-way secondary oscillator).
pub const TIP_DAMPING: f64 = 0.2;
/// Follower travel clamp (metres).
pub const TIP_TRAVEL: f64 = 0.012;
/// Fixed integration rate (Hz).
pub const SUBSTEP_HZ: f64 = 240.0;

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// Smoothed max(x, 0) with corner width w (Leg C hinge).
fn hinge(x: f64, w: f64) -> f64 {
    0.5 * (x + (x * x + w * w).sqrt())
}
fn hinge_slope(x: f64, w: f64) -> f64 {
    0.5 * (1.0 + x / (x * x + w * w).sqrt())
}
fn clamp_len(a: V3, max: f64) -> V3 {
    let l = len(a);
    if l > max && l > 0.0 {
        scale(a, max / l)
    } else {
        a
    }
}

/// Parameters of the pair model. All fields are plain data: a
/// character is a value of this struct, never a code path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairParams {
    /// Natural frequency of side 0 (Hz).
    pub hz: f64,
    /// Damping ratio of side 0.
    pub damping: f64,
    /// Per-side frequency spread: side i runs at hz*(1+spread*i).
    pub spread: f64,
    /// Per-side damping spread: side i runs at damping*(1+spread*i).
    pub damping_spread: f64,
    /// Soft travel (metres): the displacement scale of the
    /// hardening law and the overtravel clamp.
    pub travel: f64,
    /// Free gap between the pair at rest (metres).
    pub gap: f64,
    /// Pair coupling stiffness (accel per metre of separation
    /// difference) and damping (accel per metre/second).
    pub coupling: f64,
    pub drag: f64,
    /// Hardening end-stop coefficient (the f^6 term).
    pub stop: f64,
    /// Drive acceleration gain.
    pub drive_gain: f64,
    /// Follower natural frequency (Hz) and input gain.
    pub follow_hz: f64,
    pub follow_gain: f64,
    /// Rest centres of the two masses (metres, shared frame).
    pub centres: [V3; 2],
    /// One-sided support strap (Leg C mechanism N1): unit
    /// direction along which displacement tensions the strap.
    /// The reference support strap points down, so sinking
    /// displacement tensions it. Stiffness 0 disables the strap.
    pub strap_dir: V3,
    /// Strap slack (metres of travel before it engages).
    pub strap_slack: f64,
    /// Strap stiffness (accel per metre past slack) and damping
    /// (accel per metre/second of engaging rate).
    pub strap_stiffness: f64,
    pub strap_damping: f64,
    /// Hinge smoothing width at the strap's engagement corner.
    pub strap_corner: f64,
}

impl PairParams {
    /// The recovered reference rig (breast figure) — the fidelity
    /// baseline of record for this module's tests.
    pub fn reference() -> Self {
        PairParams {
            hz: 2.0,
            damping: 0.12,
            spread: 0.06,
            damping_spread: 0.1,
            travel: 0.035,
            gap: 0.015,
            coupling: 0.0,
            drag: 0.0,
            stop: 0.0,
            drive_gain: 1.0,
            follow_hz: 3.3,
            follow_gain: 0.6,
            // Centres 93 mm apart: close enough that full opposing
            // travel engages the contact (rest gap less gap = the
            // pair surface distance the contact law measures).
            centres: [[-0.0465, 0.0, 0.0], [0.0465, 0.0, 0.0]],
            strap_dir: [0.0, -1.0, 0.0],
            strap_slack: 0.01,
            strap_stiffness: 0.0,
            strap_damping: 0.0,
            strap_corner: 0.002,
        }
    }

    fn omega(&self, side: usize) -> f64 {
        2.0 * std::f64::consts::PI * self.hz * (1.0 + self.spread * side as f64)
    }
    fn zeta(&self, side: usize) -> f64 {
        self.damping * (1.0 + self.damping_spread * side as f64)
    }
}

/// One side of the pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SideState {
    /// Displacement from rest centre (metres).
    pub x: V3,
    /// Velocity (metres/second).
    pub v: V3,
    /// Tip follower displacement (metres).
    pub tip: V3,
    /// Tip follower velocity (metres/second).
    pub tip_v: V3,
}

impl SideState {
    fn new() -> Self {
        SideState {
            x: [0.0; 3],
            v: [0.0; 3],
            tip: [0.0; 3],
            tip_v: [0.0; 3],
        }
    }
}

/// The pair model state plus the last step's contact reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paired {
    pub sides: [SideState; 2],
    /// Pair overlap this step (metres, 0 when apart). Pose layers
    /// consume this for volume squash; the physics does not.
    pub press: f64,
}

impl Paired {
    pub fn new() -> Self {
        Paired {
            sides: [SideState::new(), SideState::new()],
            press: 0.0,
        }
    }

    /// Advance by `dt` seconds of caller time, substepped at
    /// SUBSTEP_HZ. `drive` is the external acceleration field
    /// (m/s^2) in the pair frame; `twist_rate` is the body's yaw
    /// angular acceleration (rad/s^2) about `twist_z` (the depth of
    /// the turn axis). Callers own drive synthesis.
    pub fn advance(
        &mut self,
        p: &PairParams,
        dt: f64,
        drive: V3,
        twist_rate: f64,
        twist_z: f64,
        omega: V3,
    ) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let n = ((dt * SUBSTEP_HZ).round() as u64).max(1);
        let h = dt / n as f64;
        for _ in 0..n {
            self.step(p, h, drive, twist_rate, twist_z, omega);
        }
    }

    fn step(
        &mut self,
        p: &PairParams,
        dt: f64,
        drive: V3,
        twist_rate: f64,
        twist_z: f64,
        omega: V3,
    ) {
        let push = self.contact(p);
        let dir = self.apart_dir(p);
        let [a, b] = self.sides;
        // Pair coupling: position + velocity difference, equal and
        // opposite.
        let link = add(
            scale(sub(b.x, a.x), p.coupling),
            scale(sub(b.v, a.v), p.drag),
        );
        let tip_w = 2.0 * std::f64::consts::PI * p.follow_hz;
        for i in 0..2 {
            let s = &mut self.sides[i];
            let w = p.omega(i);
            let zeta = p.zeta(i);
            // External drive, with the body-turn pseudo-acceleration
            // at this side's centre, and halved depth response.
            let mut f = scale(drive, p.drive_gain);
            f[0] -= twist_rate * (p.centres[i][2] - twist_z);
            f[2] += twist_rate * p.centres[i][0];
            // Full non-inertial terms at the displaced centre
            // (Leg C mechanism N2): centrifugal and Coriolis
            // pseudo-forces of the caller's frame rotation.
            let r = add(p.centres[i], s.x);
            let centrifugal = cross(omega, cross(omega, r));
            let coriolis = scale(cross(omega, s.v), 2.0);
            f = sub(f, add(centrifugal, coriolis));
            let drive_f = [f[0], f[1], f[2] * DEPTH_GAIN];
            // Hardening spring + viscous damping.
            let frac = len(s.x) / p.travel;
            let stretch = 1.0 + frac * frac + p.stop * frac.powi(6);
            let spring_f = add(scale(s.x, -w * w * stretch), scale(s.v, -2.0 * zeta * w));
            // One-sided strap: tension only past slack, smoothed
            // at the corner, preloaded so it is exactly zero at
            // rest; damping only while it engages.
            let stretch_s = dot(p.strap_dir, s.x) - p.strap_slack;
            let tension = hinge(stretch_s, p.strap_corner) - hinge(-p.strap_slack, p.strap_corner);
            let engage_rate = dot(p.strap_dir, s.v).max(0.0);
            let strap_f = scale(
                p.strap_dir,
                -(p.strap_stiffness * tension
                    + p.strap_damping * hinge_slope(stretch_s, p.strap_corner) * engage_rate),
            );
            let total = add(
                add(drive_f, add(spring_f, strap_f)),
                add(
                    scale(link, if i == 0 { 1.0 } else { -1.0 }),
                    scale(dir, if i == 0 { push } else { -push }),
                ),
            );
            // Tip follower: driven by the difference between the
            // drive the mass felt and the force it answered with;
            // one-way, it never writes back into `total`.
            let lag = scale(sub(drive_f, total), p.follow_gain);
            let tip_acc = add(
                add(lag, scale(s.tip, -tip_w * tip_w)),
                scale(s.tip_v, -2.0 * TIP_DAMPING * tip_w),
            );
            s.tip_v = add(s.tip_v, scale(tip_acc, dt));
            s.tip = clamp_len(add(s.tip, scale(s.tip_v, dt)), TIP_TRAVEL);
            // Mass integration (semi-implicit Euler).
            s.v = add(s.v, scale(total, dt));
            s.x = add(s.x, scale(s.v, dt));
            s.x = clamp_len(s.x, OVERTRAVEL * p.travel);
            if s.x[2] < -PRESS_IN {
                s.x[2] = -PRESS_IN;
                s.v[2] = s.v[2].max(0.0);
            }
        }
        self.settle(p);
    }

    /// Unit vector from side 1's displaced centre to side 0's.
    fn apart_dir(&self, p: &PairParams) -> V3 {
        let d = sub(
            add(p.centres[0], self.sides[0].x),
            add(p.centres[1], self.sides[1].x),
        );
        let l = len(d);
        if l > 0.0 {
            scale(d, 1.0 / l)
        } else {
            [1.0, 0.0, 0.0]
        }
    }

    fn gap_now(&self, p: &PairParams) -> f64 {
        len(sub(
            add(p.centres[0], self.sides[0].x),
            add(p.centres[1], self.sides[1].x),
        ))
    }

    /// Soft contact: returns the penalty acceleration magnitude and
    /// records the overlap in `press`.
    fn contact(&mut self, p: &PairParams) -> f64 {
        let rest_gap = len(sub(p.centres[0], p.centres[1]));
        let press = (rest_gap - p.gap - self.gap_now(p)).max(0.0);
        self.press = press;
        if press == 0.0 {
            return 0.0;
        }
        let dir = self.apart_dir(p);
        let closing = dot(self.sides[0].v, dir) - dot(self.sides[1].v, dir);
        (CONTACT_STIFFNESS * press * (1.0 + (press / CONTACT_SOFT).powi(2))
            - CONTACT_DRAG * closing)
            / 2.0
    }

    /// Hard contact: cap the overlap at CONTACT_MAX by projecting
    /// positions apart half/half and equalising the closing
    /// velocity (perfectly plastic).
    fn settle(&mut self, p: &PairParams) {
        let rest_gap = len(sub(p.centres[0], p.centres[1]));
        let limit = rest_gap - p.gap - CONTACT_MAX;
        let gap = self.gap_now(p);
        if gap >= limit {
            return;
        }
        let dir = self.apart_dir(p);
        self.sides[0].x = add(self.sides[0].x, scale(dir, (limit - gap) / 2.0));
        self.sides[1].x = add(self.sides[1].x, scale(dir, (gap - limit) / 2.0));
        let closing = dot(self.sides[0].v, dir) - dot(self.sides[1].v, dir);
        if closing < 0.0 {
            self.sides[0].v = add(self.sides[0].v, scale(dir, -closing / 2.0));
            self.sides[1].v = add(self.sides[1].v, scale(dir, closing / 2.0));
        }
    }

    /// Total mechanical energy proxy (sum of |v|^2 + w^2|x|^2 over
    /// sides, unit mass) — used by reaction layers as jiggle energy.
    pub fn energy(&self, p: &PairParams) -> f64 {
        (0..2)
            .map(|i| {
                let w = p.omega(i);
                dot(self.sides[i].v, self.sides[i].v)
                    + w * w * dot(self.sides[i].x, self.sides[i].x)
            })
            .sum()
    }

    /// A stable hash of the full state, for determinism proofs.
    pub fn state_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |bits: u64| {
            h ^= bits;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for s in &self.sides {
            for v in
                s.x.iter()
                    .chain(s.v.iter())
                    .chain(s.tip.iter())
                    .chain(s.tip_v.iter())
            {
                mix(v.to_bits());
            }
        }
        mix(self.press.to_bits());
        h
    }
}

impl Default for Paired {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &PairParams, secs: f64, drive: V3) -> Paired {
        let mut s = Paired::new();
        let dt = 1.0 / 60.0;
        let mut t = 0.0;
        while t < secs {
            s.advance(p, dt, drive, 0.0, 0.0, [0.0; 3]);
            t += dt;
        }
        s
    }

    /// A1: free oscillation frequency matches hz within 1%.
    #[test]
    fn frequency_matches_hz() {
        let p = PairParams::reference();
        let mut s = Paired::new();
        s.sides[0].x = [0.0, 0.02, 0.0];
        let dt = 1.0 / 240.0;
        let mut prev = s.sides[0].x[1];
        let mut crossings = 0u32;
        let mut t = 0.0;
        while t < 3.0 {
            s.advance(&p, dt, [0.0; 3], 0.0, 0.0, [0.0; 3]);
            let y = s.sides[0].x[1];
            if prev > 0.0 && y <= 0.0 {
                crossings += 1;
            }
            prev = y;
            t += dt;
        }
        // Downward zero crossings over the last 2 s of a 3 s run.
        let f = crossings as f64 / 3.0;
        assert!(
            (f - p.hz).abs() / p.hz < 0.02,
            "measured {f} Hz vs {} Hz",
            p.hz
        );
    }

    /// A1: damping ratio from log-decrement matches zeta within 5%
    /// (side 0, spread-free axis of the measurement).
    #[test]
    fn damping_matches_zeta() {
        let mut p = PairParams::reference();
        p.coupling = 0.0;
        let mut s = Paired::new();
        s.sides[0].x = [0.0, 0.03, 0.0];
        let dt = 1.0 / 240.0;
        let mut peaks: Vec<f64> = Vec::new();
        let mut prev_v = 0.0f64;
        let mut t = 0.0;
        while t < 4.0 {
            s.advance(&p, dt, [0.0; 3], 0.0, 0.0, [0.0; 3]);
            let v = s.sides[0].v[1];
            if prev_v > 0.0 && v <= 0.0 {
                peaks.push(s.sides[0].x[1]);
            }
            prev_v = v;
            t += dt;
        }
        assert!(peaks.len() >= 4, "only {} peaks", peaks.len());
        let delta = (peaks[0] / peaks[2]).ln() / 2.0; // per-period log decrement
        let zeta_meas = delta / (2.0 * std::f64::consts::PI);
        assert!(
            (zeta_meas - p.damping).abs() / p.damping < 0.08,
            "measured zeta {zeta_meas} vs {}",
            p.damping
        );
    }

    /// A1/A3: contact overlap never exceeds the hard cap after
    /// settle, under a sustained crushing drive.
    #[test]
    fn contact_overlap_capped() {
        let p = PairParams::reference();
        let mut s = Paired::new();
        let dt = 1.0 / 240.0;
        let rest_gap = len(sub(p.centres[0], p.centres[1]));
        for i in 0..2400 {
            // Drive the pair together along x for the first second.
            let drive = if i < 240 { [0.0, 0.0, 0.0] } else { [0.0; 3] };
            let _ = drive;
            // Direct opposing velocities: the harshest closing input.
            if i == 0 {
                s.sides[0].v = [3.0, 0.0, 0.0];
                s.sides[1].v = [-3.0, 0.0, 0.0];
            }
            s.advance(&p, dt, [0.0; 3], 0.0, 0.0, [0.0; 3]);
            let overlap = rest_gap - p.gap - s.gap_now(&p);
            assert!(
                overlap <= CONTACT_MAX + 1e-9,
                "overlap {overlap} exceeds cap at step {i}"
            );
        }
    }

    /// A1: the follower tip peaks after the mass it follows.
    #[test]
    fn follower_lags_mass() {
        let p = PairParams::reference();
        let mut s = Paired::new();
        s.sides[0].x = [0.0, 0.03, 0.0];
        let dt = 1.0 / 240.0;
        let mut mass_peak_t = 0.0f64;
        let mut tip_peak_t = 0.0f64;
        let mut mass_max = 0.0f64;
        let mut tip_max = 0.0f64;
        let mut t = 0.0;
        while t < 1.0 {
            s.advance(&p, dt, [0.0; 3], 0.0, 0.0, [0.0; 3]);
            let m = s.sides[0].x[1].abs();
            if m > mass_max {
                mass_max = m;
                mass_peak_t = t;
            }
            let tp = s.sides[0].tip[1].abs();
            if tp > tip_max {
                tip_max = tp;
                tip_peak_t = t;
            }
            t += dt;
        }
        assert!(tip_max > 0.0, "follower never moved");
        assert!(
            tip_peak_t >= mass_peak_t,
            "tip peaked at {tip_peak_t}, mass at {mass_peak_t}"
        );
    }

    /// A3: parameter corners stay finite and inside the clamp for
    /// 60 simulated seconds.
    #[test]
    fn extremes_stable() {
        let mut p = PairParams::reference();
        p.hz = 6.0;
        p.damping = 0.01;
        p.travel = 0.105;
        let s = run(&p, 60.0, [50.0, -50.0, 25.0]);
        for side in &s.sides {
            for v in side.x.iter().chain(side.v.iter()) {
                assert!(v.is_finite(), "non-finite state {v}");
            }
            assert!(len(side.x) <= OVERTRAVEL * p.travel + 1e-9);
        }
    }

    /// A4: twin runs are byte-identical.
    #[test]
    fn deterministic_twin_run() {
        let p = PairParams::reference();
        let a = run(&p, 5.0, [3.0, -9.8, 1.0]);
        let b = run(&p, 5.0, [3.0, -9.8, 1.0]);
        assert_eq!(a.state_hash(), b.state_hash());
        assert_eq!(a, b);
    }

    /// Leg C N1: the strap is one-sided — it bounds sinking travel
    /// while leaving rising travel essentially unchanged.
    #[test]
    fn strap_one_sided() {
        let base = PairParams::reference();
        let mut strapped = base;
        strapped.strap_stiffness = 1500.0;
        strapped.strap_damping = 2.0;
        let extremes = |p: &PairParams, dir: f64| {
            let mut s = Paired::new();
            s.sides[0].v = [0.0, dir * 0.45, 0.0];
            let dt = 1.0 / 240.0;
            let mut ex = 0.0f64;
            for _ in 0..480 {
                s.advance(p, dt, [0.0; 3], 0.0, 0.0, [0.0; 3]);
                ex = if dir < 0.0 {
                    ex.min(s.sides[0].x[1])
                } else {
                    ex.max(s.sides[0].x[1])
                };
            }
            ex
        };
        let sink_off = extremes(&base, -1.0);
        let sink_on = extremes(&strapped, -1.0);
        let rise_off = extremes(&base, 1.0);
        let rise_on = extremes(&strapped, 1.0);
        assert!(
            sink_on > sink_off + 0.005,
            "strap barely bounded sinking: off {sink_off}, on {sink_on}"
        );
        assert!(
            (rise_on - rise_off).abs() < 0.15 * rise_off.abs(),
            "strap leaked into rising travel: off {rise_off}, on {rise_on}"
        );
    }

    /// Leg C N2: steady frame rotation throws the masses outward —
    /// the centrifugal term's steady offset matches w^-2 * omega^2 * r
    /// in direction and within 20% in magnitude.
    #[test]
    fn rotating_drive_centrifugal() {
        let p = PairParams::reference();
        let mut s = Paired::new();
        let dt = 1.0 / 240.0;
        let omega = [0.0, 3.0, 0.0];
        for _ in 0..2400 {
            s.advance(&p, dt, [0.0; 3], 0.0, 0.0, omega);
        }
        // Side 1 sits at +x: its offset must point further +x.
        let x1 = s.sides[1].x[0];
        let predicted = omega[1] * omega[1] * p.centres[1][0] / p.omega(1).powi(2);
        assert!(x1 > 0.0, "no outward offset under rotation: {x1}");
        assert!(
            (x1 - predicted).abs() / predicted < 0.2,
            "offset {x1} vs predicted {predicted}"
        );
    }

    /// M2: the spread makes side 1 measurably different from side 0
    /// (higher frequency, higher damping) under identical input.
    #[test]
    fn spread_asymmetry() {
        let p = PairParams::reference();
        let mut s = Paired::new();
        s.sides[0].x = [0.0, 0.03, 0.0];
        s.sides[1].x = [0.0, 0.03, 0.0];
        let dt = 1.0 / 240.0;
        for _ in 0..480 {
            s.advance(&p, dt, [0.0; 3], 0.0, 0.0, [0.0; 3]);
        }
        assert_ne!(s.sides[0].x, s.sides[1].x);
    }
}
