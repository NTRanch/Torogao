//! The gate-5b step-response probe, in this runtime: a chain
//! is posed at a fixed angular displacement from rest, released
//! under a static anchor, and its tip-segment swing angle is
//! measured for [`PROBE_STEPS`] steps.
//!
//! - `overshoot_pct`: peak swing past equilibrium on the
//!   opposite side, as a percentage of the initial displacement.
//! - `settle_steps`: first step after which the swing stays
//!   within 2% of the initial displacement for good.
//! - `equilibrium_stable`: swing std-dev over the final 60
//!   steps under 0.5°.
//!
//! Band of record (gate 5b): overshoot in (0.5, 60)%,
//! settle < 720 steps, equilibrium stable. The probe is the
//! positive control's other half: the planted controls
//! (stiffness 150, unknown kind, drag-0) must fall OUT of the
//! band / be refused — the battery asserts both directions.

use std::collections::BTreeMap;

use crate::payload::{Chain, Payload, Region};
use crate::sim::ChainRest;
use crate::{SpringResult, SpringWorld};

/// Probe duration in steps (the band's settle ceiling).
pub const PROBE_STEPS: usize = 720;
/// Probe step rate (Hz).
pub const PROBE_RATE_HZ: u32 = 60;
/// Initial angular displacement of the probe pose, degrees.
pub const PROBE_DISPLACE_DEG: f64 = 25.0;

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeReport {
    pub region: String,
    pub kind: String,
    pub overshoot_pct: f64,
    pub settle_steps: usize,
    pub equilibrium_stable: bool,
    pub in_band: bool,
}

/// Measure one region's first chain. The probe chain geometry
/// is the payload's own chain shape (joint count, end offset)
/// hung from an anchor at the origin, segments along -Y with
/// the payload's end offset as the tip segment.
pub fn measure_step_response(payload: &Payload, region_name: &str) -> SpringResult<ProbeReport> {
    let region: &Region = payload
        .regions
        .iter()
        .find(|r| r.name == region_name)
        .ok_or_else(|| {
            crate::SpringError::new(crate::TG_SPR_MALFORMED, format!("no region `{region_name}`"))
        })?;
    let chain: &Chain = &region.chains[0];
    // Rest geometry: 0.04 m segments along -Y; tip from the
    // payload's own end_offset.
    let seg = 0.04;
    let mut rest: Vec<[f64; 3]> = Vec::new();
    for i in 0..chain.joints.len() {
        rest.push([0.0, -seg * (i as f64 + 1.0), 0.0]);
    }
    let last = *rest.last().unwrap();
    rest.push([
        last[0] + chain.end_offset[0],
        last[1] + chain.end_offset[1],
        last[2] + chain.end_offset[2],
    ]);
    // Pose: rotate the rest positions about the anchor (origin)
    // by +PROBE_DISPLACE_DEG around Z.
    let th = PROBE_DISPLACE_DEG.to_radians();
    let (s, c) = (th.sin(), th.cos());
    let posed: Vec<[f64; 3]> = rest
        .iter()
        .map(|p| [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]])
        .collect();
    let single = Payload {
        version: 1,
        regions: vec![Region {
            name: region.name.clone(),
            kind: region.kind,
            params: region.params,
            chains: vec![chain.clone()],
        }],
    };
    // Rest tip-segment direction, from the un-posed geometry:
    // the swing angle is measured against the chain's OWN rest
    // direction (a forward-pointing breast chain and a hanging
    // hair chain are both measured honestly this way).
    let rn = rest.len();
    let rest_tip_dir = [
        rest[rn - 1][0] - rest[rn - 2][0],
        rest[rn - 1][1] - rest[rn - 2][1],
        rest[rn - 1][2] - rest[rn - 2][2],
    ];
    let rests = vec![ChainRest {
        chain_name: chain.name.clone(),
        anchor_joint: "probe_anchor".to_string(),
        anchor_rest: [0.0, 0.0, 0.0],
        rest_positions: rest,
    }];
    let mut world = SpringWorld::new(single, &rests, PROBE_RATE_HZ)?;
    world.pose_chain(&chain.name, &posed)?;
    let mut anchors = BTreeMap::new();
    anchors.insert("probe_anchor".to_string(), [0.0, 0.0, 0.0]);
    let theta0 = swing_angle(&posed, rest_tip_dir);
    let mut thetas: Vec<f64> = Vec::with_capacity(PROBE_STEPS);
    for _ in 0..PROBE_STEPS {
        world.step(&anchors);
        let positions = world.chain_positions(&chain.name).expect("probe chain exists");
        thetas.push(swing_angle(&positions, rest_tip_dir));
    }
    // Overshoot: peak opposite-sign swing after the first
    // zero crossing.
    let mut overshoot = 0.0f64;
    let mut crossed = false;
    for t in &thetas {
        if theta0 != 0.0 && t.signum() != theta0.signum() && *t != 0.0 {
            crossed = true;
        }
        if crossed {
            overshoot = overshoot.max(t.abs());
        }
    }
    let overshoot_pct = if theta0 != 0.0 { overshoot / theta0.abs() * 100.0 } else { 0.0 };
    // Settle: last step outside the 2% band, + 1.
    let band = 0.02 * theta0.abs();
    let mut settle = 0usize;
    for (i, t) in thetas.iter().enumerate() {
        if t.abs() > band {
            settle = i + 1;
        }
    }
    // Equilibrium stability: std-dev over the final 60 steps.
    let tail = &thetas[PROBE_STEPS - 60..];
    let mean = tail.iter().sum::<f64>() / tail.len() as f64;
    let var = tail.iter().map(|t| (t - mean) * (t - mean)).sum::<f64>() / tail.len() as f64;
    let equilibrium_stable = var.sqrt() < 0.5f64.to_radians();
    let in_band = overshoot_pct > 0.5 && overshoot_pct < 60.0 && settle < PROBE_STEPS && equilibrium_stable;
    Ok(ProbeReport {
        region: region.name.clone(),
        kind: region.kind.name().to_string(),
        overshoot_pct,
        settle_steps: settle,
        equilibrium_stable,
        in_band,
    })
}

/// Signed swing angle of the tip segment against the chain's
/// own rest direction: atan2((rest × dir).z, dir · rest). The
/// probe displacement is a rotation about Z, so the Z
/// component of the cross product carries the sign.
fn swing_angle(positions: &[[f64; 3]], rest_dir: [f64; 3]) -> f64 {
    let n = positions.len();
    let tip = positions[n - 1];
    let prev = positions[n - 2];
    let d = [tip[0] - prev[0], tip[1] - prev[1], tip[2] - prev[2]];
    let dl = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let rl = (rest_dir[0] * rest_dir[0] + rest_dir[1] * rest_dir[1] + rest_dir[2] * rest_dir[2]).sqrt();
    if dl == 0.0 || rl == 0.0 {
        return 0.0;
    }
    let d = [d[0] / dl, d[1] / dl, d[2] / dl];
    let r = [rest_dir[0] / rl, rest_dir[1] / rl, rest_dir[2] / rl];
    let cross_z = r[0] * d[1] - r[1] * d[0];
    let dot = d[0] * r[0] + d[1] * r[1] + d[2] * r[2];
    cross_z.atan2(dot)
}
