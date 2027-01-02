//! Tier R simulation: fixed-step, f64, fixed iteration order, no
//! atomics, no wall clock. Deterministic by construction — twin runs of
//! the same spec produce byte-identical run records (gate P1). This is
//! the deliberate divergence from the source's GPU-atomic solver,
//! recorded in DESIGN.md.

use crate::drive;
use crate::features::{Coupling, FeatureSim, SimEvent};
use crate::lattice::{Law, build_breast, build_garment};
use crate::materials;
use crate::spec::{Channel, Drive, Error, Spec, Zone};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone)]
struct Node {
    pos: [f64; 3],
    vel: [f64; 3],
    force: [f64; 3],
    mass: f64,
    u_path: f64,
    on_wall: bool,
    /// Fixed nodes never integrate (the surround's outer ring).
    fixed: bool,
    /// Drop-test lift scale (1.0 = full rigid lift).
    lift_scale: f64,
    tremor_dir: [f64; 3],
}

#[derive(Clone)]
struct Spring {
    a: usize,
    b: usize,
    anchor: Option<[f64; 3]>,
    rest: f64,
    area: f64,
    damp: f64,
    law: Law,
    tip: bool,
}

struct BreastSim {
    nodes: Vec<Node>,
    springs: Vec<Spring>,
    tip: usize,
    surface: Vec<usize>,
    tets: Vec<[usize; 4]>,
    tet_volume0: Vec<f64>,
    tet_inv_ref: Vec<[f64; 9]>,
    tet_gland: Vec<bool>,
    tet_surround: Vec<bool>,
    centre: [f64; 3],
    surf_area_per_node: f64,
    tip_min: [f64; 3],
    tip_max: [f64; 3],
    load_sum: f64,
    load_count: u64,
}

struct GarmentSim {
    pos: Vec<[f64; 3]>,
    vel: Vec<[f64; 3]>,
    force: Vec<[f64; 3]>,
    mass: f64,
    /// (a, b, rest, cross-section area)
    springs: Vec<(usize, usize, f64, f64)>,
    /// (node, anchor, rest, stiffness, damping)
    supports: Vec<(usize, [f64; 3], f64, f64, f64)>,
    pair_surface: Vec<usize>,
    pair_normal: Vec<[f64; 3]>,
    pressure_sumsq: f64,
    pressure_count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BreastSummary {
    pub side: String,
    pub tip_pp_mm: [f64; 3],
    pub base_load_n: f64,
    pub pressure_rms_pa: Option<f64>,
    pub extracted_ml: f64,
    pub final_arousal: f64,
    pub final_supply_ml: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DropSummary {
    pub breast: usize,
    pub zeta: Option<f64>,
    pub freq_hz: Option<f64>,
    /// [time_s, amplitude_m] successive tip peaks after release.
    pub peaks: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunRecord {
    pub format: String,
    pub spec_hash: String,
    pub spec_format: String,
    pub duration_s: f64,
    pub steps: u64,
    pub breasts: Vec<BreastSummary>,
    pub drop: Option<DropSummary>,
    pub events: Vec<SimEvent>,
    /// Rows: [t, arousal breast 0, arousal breast 1 or 0, supply 0, supply 1 or 0].
    pub arousal_trace: Vec<[f64; 5]>,
    pub finite: bool,
}

/// Point-in-time public state (runtime API + gates).
#[derive(Debug, Clone)]
pub struct SimState {
    pub time_s: f64,
    pub tick: u64,
    pub arousal: Vec<f64>,
    pub erection: Vec<f64>,
    pub supply_ml: Vec<f64>,
    pub extracted_ml: Vec<f64>,
    pub firing: Vec<bool>,
    pub contraction: Vec<f64>,
    pub tremor: Vec<f64>,
    pub events_total: usize,
    pub finite: bool,
    pub max_abs_pos: f64,
}

/// Physics substeps per spec tick: the stiffest reduced springs
/// (ligament / skin stage 2 on short axis edges, under a strain-
/// stiffening law) need h <= ~0.2 ms for explicit-integration
/// stability — the same reason the source FEM steps at 40 us. A
/// stiffness multiplier raises every modal frequency by its square
/// root (the orgasm firm spike reaches 1.9x), so the step shrinks
/// by the same factor: on the pad geometry the spike at the base
/// step blew the settle-free run up in ~130 ticks (single-cause
/// bisect, f3bisect, 2026-12-29). The count is a pure function of
/// the spec'd dt and the tick's coupling, so determinism is
/// unaffected.
fn substeps(dt: f64, firm: f64) -> u64 {
    let h_max = 0.0002 / firm.max(1.0).sqrt();
    ((dt / h_max).ceil() as u64).clamp(1, 64)
}

/// Per-spring axial force cap, N: a numerical safety valve against
/// the strain-stiffening law's steep growth at extreme stretch during
/// transients. Far above any force the gates exercise (~10 N).
const AXIAL_FORCE_CAP: f64 = 250.0;

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Signed volume of one tet at arbitrary node positions — the
/// build-time formula from lattice.rs, used to re-derive tet
/// reference volumes after the zero-g reference shift.
fn tet_volume(pos: &[[f64; 3]], t: &[usize; 4]) -> f64 {
    let (a, b, c, d) = (pos[t[0]], pos[t[1]], pos[t[2]], pos[t[3]]);
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
    let cr = cross(v, w);
    (u[0] * cr[0] + u[1] * cr[1] + u[2] * cr[2]) / 6.0
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub struct Sim {
    spec: Spec,
    hash: String,
    breasts: Vec<BreastSim>,
    garments: Vec<Option<GarmentSim>>,
    features: Option<FeatureSim>,
    live: BTreeMap<(usize, Zone, Channel), f64>,
    events: Vec<SimEvent>,
    trace: Vec<[f64; 5]>,
    drop_trace: Vec<[f64; 2]>,
    drop_eq_y: f64,
    tick: u64,
    finite: bool,
}

impl Sim {
    /// Parse, validate, build, and gravity-settle a simulation.
    pub fn new(spec_text: &str) -> Result<Sim, Error> {
        let hash = crate::spec::freeze_hash(spec_text)?;
        let spec = crate::spec::parse_spec(spec_text)?;
        let seed = spec.run.seed;
        let areola_frac = spec
            .features
            .as_ref()
            .map(|f| f.areola_radius_frac.v())
            .unwrap_or(0.35);

        let mut breasts = Vec::new();
        let mut garments = Vec::new();
        let mut geoms = Vec::new();
        for (bi, bspec) in spec.body.breasts.iter().enumerate() {
            let geom = build_breast(bspec, &spec.body.chest, areola_frac);
            let mut rng = seed ^ (0xB057_u64.wrapping_mul(bi as u64 + 1));
            let nodes: Vec<Node> = geom
                .nodes
                .iter()
                .map(|n| {
                    let mut dir = [0.0; 3];
                    if n.surface {
                        let mut v = [0.0; 3];
                        for c in v.iter_mut() {
                            *c = (splitmix(&mut rng) as f64 / u64::MAX as f64) * 2.0 - 1.0;
                        }
                        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
                        dir = [v[0] / len, v[1] / len, v[2] / len];
                    }
                    Node {
                        pos: n.pos,
                        vel: [0.0; 3],
                        force: [0.0; 3],
                        mass: n.mass,
                        u_path: n.u_path,
                        on_wall: n.on_wall,
                        fixed: n.fixed,
                        lift_scale: n.lift_scale,
                        tremor_dir: dir,
                    }
                })
                .collect();
            // Anchor springs carry their anchor point on b == usize::MAX.
            let anchor_pts: BTreeMap<usize, [f64; 3]> = geom
                .nodes
                .iter()
                .enumerate()
                .filter_map(|(i, n)| n.anchor.map(|a| (i, a)))
                .collect();
            let springs: Vec<Spring> = geom
                .springs
                .iter()
                .map(|s| Spring {
                    a: s.a,
                    b: s.b,
                    anchor: if s.b == usize::MAX {
                        anchor_pts.get(&s.a).copied()
                    } else {
                        None
                    },
                    rest: s.rest,
                    area: s.area,
                    damp: s.damp,
                    law: s.law,
                    tip: s.tip,
                })
                .collect();
            let surf_area =
                std::f64::consts::PI * geom.radius * geom.radius / geom.surface.len() as f64;
            breasts.push(BreastSim {
                nodes,
                springs,
                tip: geom.tip,
                surface: geom.surface.clone(),
                tets: geom.tets.clone(),
                tet_volume0: geom.tet_volume0.clone(),
                tet_inv_ref: geom.tet_inv_ref.clone(),
                tet_gland: geom.tet_gland.clone(),
                tet_surround: geom.tet_surround.clone(),
                centre: geom.centre,
                surf_area_per_node: surf_area,
                tip_min: [f64::INFINITY; 3],
                tip_max: [f64::NEG_INFINITY; 3],
                load_sum: 0.0,
                load_count: 0,
            });
            garments.push(None);
            geoms.push(geom);
        }

        let features = spec.features.as_ref().map(|f| {
            let sides: Vec<crate::spec::Side> = spec.body.breasts.iter().map(|b| b.side).collect();
            FeatureSim::new(f, &sides)
        });

        let mut sim = Sim {
            spec,
            hash,
            breasts,
            garments,
            features,
            live: BTreeMap::new(),
            events: Vec::new(),
            trace: Vec::new(),
            drop_trace: Vec::new(),
            drop_eq_y: 0.0,
            tick: 0,
            finite: true,
        };
        let design: Vec<Vec<[f64; 3]>> = sim
            .breasts
            .iter()
            .map(|b| b.nodes.iter().map(|n| n.pos).collect())
            .collect();
        sim.zero_g_reference(&design);
        // Gravity-settle the body alone, then dress the garment on
        // the SETTLED body and settle jointly. The old order built
        // the garment on the design body and carried it through the
        // settle by the reference shift; measured on the garment
        // fixture (2026-12-29, Leg 2 diagnosis), body and shell
        // settled ~36 mm apart in paired-node distance — the shell
        // kept the design pose on its torso anchors while the body
        // took its gravity pose, the paired contact never engaged,
        // and the shell could not act (P4 ratio 0.99). The source
        // FEM fits its shell to the loaded body the same way: the
        // scan pose is the gravity pose. Dressing on the settled
        // body supersedes the refit-by-shift cure of 2026-12-29
        // morning (which fixed the zero-g half of the same defect).
        sim.settle();
        if sim.spec.garment.is_some() {
            for bi in 0..geoms.len() {
                let settled: Vec<[f64; 3]> = sim.breasts[bi].nodes.iter().map(|n| n.pos).collect();
                let gsim = {
                    let gspec = sim.spec.garment.as_ref().unwrap();
                    let bspec = &sim.spec.body.breasts[bi];
                    let gg = build_garment(
                        &geoms[bi],
                        bspec,
                        &sim.spec.body.chest,
                        gspec,
                        Some(&settled),
                    );
                    let n_g = gg.pos.len();
                    GarmentSim {
                        springs: gg
                            .springs
                            .iter()
                            .map(|&(a, b, rest)| (a, b, rest, gspec.fabric_thickness_m.v() * rest))
                            .collect(),
                        supports: gg.supports.clone(),
                        pair_surface: geoms[bi].surface.clone(),
                        pair_normal: geoms[bi]
                            .surface
                            .iter()
                            .map(|&si| {
                                let p = settled[si];
                                let mut n = [
                                    p[0] - geoms[bi].centre[0],
                                    p[1] - geoms[bi].centre[1],
                                    p[2] - geoms[bi].centre[2],
                                ];
                                let len =
                                    (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
                                n = [n[0] / len, n[1] / len, n[2] / len];
                                n
                            })
                            .collect(),
                        mass: gspec.mass_kg.v() / n_g as f64,
                        pos: gg.pos,
                        vel: vec![[0.0; 3]; n_g],
                        force: vec![[0.0; 3]; n_g],
                        pressure_sumsq: 0.0,
                        pressure_count: 0,
                    }
                };
                sim.garments[bi] = Some(gsim);
            }
            // No joint settle: the run starts from the dressed
            // state. A free settle after dressing was measured to
            // drag the shell ~55 mm off the body (Leg 2 diagnosis):
            // through the settle transient the shell cannot track
            // the body on 2 mm nodal contact, and its own stays
            // then pull it through the nodal surface. The source
            // FEM likewise starts its run from the fitted state —
            // body loaded, shell on, no free transient in between.
        }
        Ok(sim)
    }

    /// Damped settle for `steps` spec ticks. Initialization, not
    /// measurement: velocities are damped hard (tau = 50 ms) so the
    /// lattice reaches its true static equilibrium instead of
    /// creeping toward it through the viscous laws. Velocity damping
    /// does not move the fixed point; it only reaches it inside the
    /// settle window.
    fn damped_settle(&mut self, steps: u64) {
        let still = drive::TorsoKin::still();
        let dt = self.spec.run.dt_s;
        let n_sub = substeps(dt, 1.0);
        let h = dt / n_sub as f64;
        let damp_factor = (-h / 0.05).exp();
        for i in 0..steps {
            for _ in 0..n_sub {
                self.physics_step(
                    &still,
                    &[Coupling::identity(), Coupling::identity()],
                    i as f64 * dt,
                    h,
                    false,
                );
                for b in &mut self.breasts {
                    for n in &mut b.nodes {
                        n.vel = [
                            n.vel[0] * damp_factor,
                            n.vel[1] * damp_factor,
                            n.vel[2] * damp_factor,
                        ];
                    }
                }
                for g in &mut self.garments {
                    if let Some(g) = g {
                        for v in &mut g.vel {
                            *v = [v[0] * damp_factor, v[1] * damp_factor, v[2] * damp_factor];
                        }
                    }
                }
            }
            if std::env::var("BUSTPHYS_DEBUG_NAN").is_ok() {
                let mut bad: Option<(usize, usize)> = None;
                let mut maxvel = 0.0f64;
                for (bi, b) in self.breasts.iter().enumerate() {
                    for (ni, n) in b.nodes.iter().enumerate() {
                        for a in 0..3 {
                            if !n.pos[a].is_finite() && bad.is_none() {
                                bad = Some((bi, ni));
                            }
                            maxvel = maxvel.max(n.vel[a].abs());
                        }
                    }
                }
                if let Some((bi, ni)) = bad {
                    let n = &self.breasts[bi].nodes[ni];
                    eprintln!(
                        "NaN in damped_settle tick {i}: breast {bi} node {ni} pos={:?} vel={:?} force={:?} maxvel={maxvel:.3}",
                        n.pos, n.vel, n.force
                    );
                    return;
                }
            }
        }
    }

    /// Zero-gravity reference solve, the source FEM's own method
    /// (run.py `zero_g`, 5 iterations): without it the lattice starts
    /// from the design shape and sags far past it under gravity (the
    /// reference fixture's tip settled 97 mm below its design height
    /// on the springs-only draft), so every dynamic number is
    /// measured around the wrong geometry. Iterate damped settles;
    /// after each, shift every free node's reference position by
    /// h x (design - settled) with the correction smoothed over the
    /// spring graph (the source smooths its displacement field the
    /// same way), and re-derive spring rest lengths and tet
    /// reference volumes from the shifted reference. Two safeguards
    /// are the source's own: the step h (0.8, x0.6 retries) is cut
    /// until no tet's reference volume falls below 0.2x its design
    /// volume, and the returned reference is the iterate with the
    /// smallest surface-node error, not the last one — the iteration
    /// is not a contraction on a coarse lattice (measured: the raw
    /// iteration distorted the reference until tets inverted and the
    /// settle went NaN, 2026-12-29). Garments are excluded (the
    /// source's zero_g is a bare-body solve) and restored afterwards.
    fn zero_g_reference(&mut self, design: &[Vec<[f64; 3]>]) {
        let dt = self.spec.run.dt_s;
        let iter_steps = ((0.5 / dt).round() as u64).max(1);
        let garments = std::mem::take(&mut self.garments);
        self.garments = (0..garments.len()).map(|_| None).collect();
        let design_tets: Vec<Vec<f64>> =
            self.breasts.iter().map(|b| b.tet_volume0.clone()).collect();
        let mut best: Option<(f64, Vec<Vec<[f64; 3]>>)> = None;
        let mut p0: Vec<Vec<[f64; 3]>> = design.to_vec();
        for _ in 0..5 {
            for (bi, b) in self.breasts.iter_mut().enumerate() {
                for (ni, n) in b.nodes.iter_mut().enumerate() {
                    n.pos = p0[bi][ni];
                    n.vel = [0.0; 3];
                }
            }
            self.damped_settle(iter_steps);
            // Surface-node error of this iterate (the source scores
            // skin nodes only). A non-finite settle scores +inf: it
            // must never win best-iterate tracking.
            let mut err_max = 0.0f64;
            let mut err_free = 0.0f64;
            for (bi, b) in self.breasts.iter().enumerate() {
                for &ni in b.surface.iter() {
                    let e = dist3(b.nodes[ni].pos, design[bi][ni]);
                    if !e.is_finite() {
                        err_max = f64::INFINITY;
                    } else {
                        err_max = err_max.max(e);
                        if !b.nodes[ni].on_wall {
                            err_free = err_free.max(e);
                        }
                    }
                }
            }
            if std::env::var("BUSTPHYS_DEBUG_ZEROG").is_ok() {
                eprintln!("zero_g settle: surface err_max={err_max:.4} free={err_free:.4}");
            }
            if !err_max.is_finite() {
                break;
            }
            if best.as_ref().is_none_or(|(e, _)| err_max < *e) {
                best = Some((err_max, p0.clone()));
            }
            // Smoothed correction field per breast.
            let mut fields: Vec<Vec<[f64; 3]>> = Vec::with_capacity(self.breasts.len());
            for (bi, b) in self.breasts.iter().enumerate() {
                // Wall-plane nodes keep the design reference: their
                // anchor tethers are zero-rest point springs whose
                // rest is recomputed from the reference, so shifting
                // their reference cannot pre-strain them — it only
                // corrupts the neighbouring tets (measured: the
                // iteration diverged and a settle went NaN when they
                // were corrected, 2026-12-29). Their settled offset
                // (the ~10 mm slide on the 370 Pa layer) is carried
                // as a known static residual of the reduced model.
                let mut err: Vec<[f64; 3]> = b
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(ni, n)| {
                        if n.on_wall || n.fixed {
                            [0.0; 3]
                        } else {
                            [
                                design[bi][ni][0] - n.pos[0],
                                design[bi][ni][1] - n.pos[1],
                                design[bi][ni][2] - n.pos[2],
                            ]
                        }
                    })
                    .collect();
                // Adjacency from the volume elements (nodes sharing
                // a tet): the spring graph lost its tissue edges
                // when the tissue response moved into the tets, and
                // with it the smoothing — interior corrections were
                // applied raw and the step guard throttled every
                // iteration (measured, 2026-12-29).
                let mut adj: Vec<Vec<usize>> = vec![Vec::new(); b.nodes.len()];
                for t in b.tets.iter() {
                    for i in 0..4 {
                        for j in 0..4 {
                            if i != j {
                                adj[t[i]].push(t[j]);
                            }
                        }
                    }
                }
                for a in adj.iter_mut() {
                    a.sort_unstable();
                    a.dedup();
                }
                for _ in 0..5 {
                    let prev = err.clone();
                    for (ni, e) in err.iter_mut().enumerate() {
                        if b.nodes[ni].on_wall || b.nodes[ni].fixed || adj[ni].is_empty() {
                            continue;
                        }
                        let mut mean = [0.0; 3];
                        for &nj in adj[ni].iter() {
                            for a in 0..3 {
                                mean[a] += prev[nj][a];
                            }
                        }
                        let inv = 1.0 / adj[ni].len() as f64;
                        for a in 0..3 {
                            e[a] = 0.5 * prev[ni][a] + 0.5 * mean[a] * inv;
                        }
                    }
                }
                fields.push(err);
            }
            // Step-size guard: no tet below 0.2x its design volume.
            let mut h = 0.8f64;
            let candidate = loop {
                let cand: Vec<Vec<[f64; 3]>> = (0..p0.len())
                    .map(|bi| {
                        p0[bi]
                            .iter()
                            .enumerate()
                            .map(|(ni, p)| {
                                if self.breasts[bi].nodes[ni].on_wall
                                    || self.breasts[bi].nodes[ni].fixed
                                {
                                    *p
                                } else {
                                    [
                                        p[0] + h * fields[bi][ni][0],
                                        p[1] + h * fields[bi][ni][1],
                                        p[2] + h * fields[bi][ni][2],
                                    ]
                                }
                            })
                            .collect()
                    })
                    .collect();
                let ok = self.breasts.iter().enumerate().all(|(bi, b)| {
                    b.tets
                        .iter()
                        .enumerate()
                        .all(|(ti, t)| tet_volume(&cand[bi], t) >= 0.2 * design_tets[bi][ti])
                });
                if !ok && std::env::var("BUSTPHYS_DEBUG_ZEROG").is_ok() {
                    let mut worst = (f64::INFINITY, 0usize, 0.0f64);
                    for (bi, b) in self.breasts.iter().enumerate() {
                        for (ti, t) in b.tets.iter().enumerate() {
                            let r = tet_volume(&cand[bi], t) / design_tets[bi][ti];
                            if r < worst.0 {
                                worst = (r, ti, design_tets[bi][ti]);
                            }
                        }
                    }
                    eprintln!(
                        "zero_g guard: h={h:.3} min ratio={:.3} tet={} design_vol={:.3e}",
                        worst.0, worst.1, worst.2
                    );
                }
                if ok || h < 0.02 {
                    break cand;
                }
                h *= 0.6;
            };
            if std::env::var("BUSTPHYS_DEBUG_ZEROG").is_ok() {
                eprintln!("zero_g step: h={h:.3}");
            }
            // The source applies the step at whatever h the guard
            // reaches (floor 0.02) and lets best-iterate tracking
            // judge it; breaking instead stalled this solve at the
            // guard (h cut 0.8 -> 0.022 by thin axis tets while the
            // free-surface error was still falling, 2026-12-29). A
            // bad step costs one settle: the next iterate scores it,
            // and a non-finite settle ends the loop with the best
            // finite reference installed.
            p0 = candidate;
            self.install_reference(&p0);
        }
        let (_, best_p0) = best.expect("at least one zero_g iterate");
        self.install_reference(&best_p0);
        for (bi, b) in self.breasts.iter_mut().enumerate() {
            for (ni, n) in b.nodes.iter_mut().enumerate() {
                n.pos = best_p0[bi][ni];
                n.vel = [0.0; 3];
            }
        }
        self.garments = garments;
    }

    /// Re-derive spring rest lengths and tet reference volumes from
    /// a reference position field.
    fn install_reference(&mut self, p0: &[Vec<[f64; 3]>]) {
        for (bi, b) in self.breasts.iter_mut().enumerate() {
            for s in b.springs.iter_mut() {
                s.rest = match s.anchor {
                    Some(ap) => dist3(p0[bi][s.a], ap),
                    None => dist3(p0[bi][s.a], p0[bi][s.b]),
                };
            }
            for (ti, t) in b.tets.iter().enumerate() {
                b.tet_volume0[ti] = tet_volume(&p0[bi], t);
                b.tet_inv_ref[ti] = crate::lattice::inv_ref_of(t, &p0[bi]);
            }
        }
    }

    fn settle(&mut self) {
        let steps = (self.spec.run.settle_s / self.spec.run.dt_s).round() as u64;
        self.damped_settle(steps);
        // Reset accumulators and clocks: the run starts from the
        // settled state at t = 0.
        for b in &mut self.breasts {
            b.tip_min = [f64::INFINITY; 3];
            b.tip_max = [f64::NEG_INFINITY; 3];
            b.load_sum = 0.0;
            b.load_count = 0;
        }
        for g in &mut self.garments {
            if let Some(g) = g {
                g.pressure_sumsq = 0.0;
                g.pressure_count = 0;
            }
        }
        self.drop_eq_y = self.breasts[0].nodes[self.breasts[0].tip].pos[1];
        if let Drive::DropTest { lift_mm } = &self.spec.drive {
            // Lift-and-release is a rigid translation: the whole
            // breast is lifted off its anchors, internal springs start
            // unstretched (a graded profile would pre-strain the skin
            // law and swamp the release dynamics). The surround's
            // nodes lift on a graded scale (1 at the rim, 0 at the
            // fixed outer ring): the source starts its drop from a
            // reduced-gravity settle, whose static displacement
            // field is full at the dome and decays to zero at the
            // clamped slab edge — the graded lift is that field's
            // reduced form. Fixed nodes do not lift.
            let lift = lift_mm.v() / 1000.0;
            for b in &mut self.breasts {
                for n in &mut b.nodes {
                    n.pos[1] += lift * n.lift_scale;
                    n.vel = [0.0; 3];
                }
            }
        }
        self.tick = 0;
    }

    pub fn spec_hash(&self) -> &str {
        &self.hash
    }

    /// Events emitted so far, in firing order.
    pub fn events(&self) -> &[SimEvent] {
        &self.events
    }

    pub fn spec(&self) -> &Spec {
        &self.spec
    }

    pub fn set_live_input(&mut self, breast: usize, zone: Zone, channel: Channel, value: f64) {
        self.live.insert((breast, zone, channel), value);
    }

    pub fn clear_live_inputs(&mut self) {
        self.live.clear();
    }

    /// Current coupling for a breast (identity without features).
    pub fn coupling(&self, breast: usize) -> Coupling {
        match (&self.spec.features, &self.features) {
            (Some(fspec), Some(fsim)) => fsim.coupling(fspec, breast),
            _ => Coupling::identity(),
        }
    }

    /// Mean surface height above the chest wall (dome proxy), m.
    pub fn surface_mean_height(&self, breast: usize) -> f64 {
        let b = &self.breasts[breast];
        let sum: f64 = b
            .surface
            .iter()
            .map(|&i| b.nodes[i].pos[2] - b.centre[2])
            .sum();
        sum / b.surface.len() as f64
    }

    /// Debug/diagnostic access to settled node positions.
    #[doc(hidden)]
    pub fn debug_node_positions(&self, breast: usize) -> Vec<[f64; 3]> {
        self.breasts[breast].nodes.iter().map(|n| n.pos).collect()
    }

    pub fn tip_position(&self, breast: usize) -> [f64; 3] {
        self.breasts[breast].nodes[self.breasts[breast].tip].pos
    }

    pub fn state(&self) -> SimState {
        let mut finite = self.finite;
        let mut max_abs = 0.0_f64;
        for b in &self.breasts {
            for n in &b.nodes {
                for c in n.pos.iter().chain(n.vel.iter()) {
                    if !c.is_finite() {
                        finite = false;
                    }
                    max_abs = max_abs.max(c.abs());
                }
            }
        }
        let (mut arousal, mut erection, mut supply, mut extracted, mut firing) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut contraction, mut tremor) = (Vec::new(), Vec::new());
        for (i, _) in self.breasts.iter().enumerate() {
            let cpl = self.coupling(i);
            contraction.push(cpl.contraction);
            tremor.push(cpl.tremor);
            match &self.features {
                Some(f) => {
                    let bf = &f.breasts[i];
                    arousal.push(bf.arousal);
                    erection.push(bf.erection);
                    supply.push(bf.supply_ml);
                    extracted.push(bf.extracted_ml);
                    firing.push(bf.firing());
                }
                None => {
                    arousal.push(0.0);
                    erection.push(0.0);
                    supply.push(0.0);
                    extracted.push(0.0);
                    firing.push(false);
                }
            }
        }
        SimState {
            time_s: self.tick as f64 * self.spec.run.dt_s,
            tick: self.tick,
            arousal,
            erection,
            supply_ml: supply,
            extracted_ml: extracted,
            firing,
            contraction,
            tremor,
            events_total: self.events.len(),
            finite,
            max_abs_pos: max_abs,
        }
    }

    /// Advance one fixed step.
    pub fn step(&mut self) {
        let dt = self.spec.run.dt_s;
        let t = self.tick as f64 * dt;
        // Feature layer first: its coupling applies to this tick.
        if let (Some(fspec), Some(fsim)) = (&self.spec.features, &mut self.features) {
            let timeline = &self.spec.timeline;
            let live = &self.live;
            let mut events = std::mem::take(&mut self.events);
            fsim.step(fspec, timeline, live, t, dt, self.tick, &mut events);
            self.events = events;
        }
        let couplings: Vec<Coupling> = (0..self.breasts.len()).map(|i| self.coupling(i)).collect();
        let max_firm = couplings.iter().map(|c| c.firm_mult).fold(1.0, f64::max);
        let n_sub = substeps(dt, max_firm);
        let h = dt / n_sub as f64;
        for sub in 0..n_sub {
            let t_sub = t + sub as f64 * h;
            let kin = drive::kinematics(&self.spec.drive, t_sub);
            self.physics_step(&kin, &couplings, t_sub, h, true);
        }
        self.tick += 1;

        // Measurements.
        let warmup = (1.0_f64).min(0.2 * self.spec.run.duration_s);
        let t_now = self.tick as f64 * dt;
        if t_now >= warmup {
            for b in &mut self.breasts {
                let tip = b.nodes[b.tip].pos;
                for a in 0..3 {
                    b.tip_min[a] = b.tip_min[a].min(tip[a]);
                    b.tip_max[a] = b.tip_max[a].max(tip[a]);
                }
            }
        }
        if matches!(self.spec.drive, Drive::DropTest { .. }) {
            let y = self.breasts[0].nodes[self.breasts[0].tip].pos[1];
            self.drop_trace.push([t_now, y - self.drop_eq_y]);
        }
        if self.tick % self.spec.run.trace_stride as u64 == 0 {
            let st = self.state();
            let get = |v: &Vec<f64>, i: usize| if v.len() > i { v[i] } else { 0.0 };
            self.trace.push([
                t_now,
                get(&st.arousal, 0),
                get(&st.arousal, 1),
                get(&st.supply_ml, 0),
                get(&st.supply_ml, 1),
            ]);
        }
    }

    fn physics_step(
        &mut self,
        kin: &drive::TorsoKin,
        couplings: &[Coupling],
        t: f64,
        dt: f64,
        feature_forces: bool,
    ) {
        let fspec = self.spec.features.as_ref();
        for (bi, b) in self.breasts.iter_mut().enumerate() {
            let cpl = couplings[bi];
            let bspec = &self.spec.body.breasts[bi];
            // Frame forces: gravity + non-inertial terms.
            for n in &mut b.nodes {
                let m = n.mass;
                let mut f = [
                    m * (kin.gravity[0] - kin.origin_accel[0]),
                    m * (kin.gravity[1] - kin.origin_accel[1]),
                    m * (kin.gravity[2] - kin.origin_accel[2]),
                ];
                let cor = cross(kin.alpha, n.pos);
                let cen = cross(kin.omega, cross(kin.omega, n.pos));
                let cori = cross(kin.omega, n.vel);
                for a in 0..3 {
                    f[a] -= m * (cor[a] + cen[a] + 2.0 * cori[a]);
                }
                n.force = f;
            }
            // Springs.
            let mut load_here = 0.0;
            for s in &b.springs {
                let (pb, vb) = match s.anchor {
                    Some(ap) => (ap, [0.0; 3]),
                    None => (b.nodes[s.b].pos, b.nodes[s.b].vel),
                };
                let pa = b.nodes[s.a].pos;
                let va = b.nodes[s.a].vel;
                let d = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-12);
                let axis = [d[0] / len, d[1] / len, d[2] / len];
                let tissue_law = matches!(
                    s.law,
                    Law::Fat | Law::Gland | Law::Skin | Law::Ligament { .. }
                );
                let mut rest_eff = s.rest;
                if tissue_law {
                    rest_eff *= cpl.rest_scale;
                }
                if s.tip && tissue_law {
                    if let Some(f) = fspec {
                        rest_eff *= 1.0 + f.erection.max_protrusion.v() * cpl.erection;
                    }
                }
                let lambda = len / rest_eff;
                let mut axial = match s.law {
                    Law::Fat => {
                        materials::mooney_rivlin_stress(
                            lambda,
                            false,
                            bspec.tissue.fat_scale.v(),
                            bspec.tissue.gland_ratio.v(),
                        ) * s.area
                            * cpl.firm_mult
                    }
                    Law::Gland => {
                        materials::mooney_rivlin_stress(
                            lambda,
                            true,
                            bspec.tissue.fat_scale.v(),
                            bspec.tissue.gland_ratio.v(),
                        ) * s.area
                            * cpl.firm_mult
                    }
                    Law::Skin => {
                        materials::skin_stress(
                            lambda,
                            bspec.skin.k1_pa.v(),
                            bspec.skin.k2_pa.v(),
                            bspec.skin.crossover_lambda.v(),
                        ) * s.area
                            * cpl.firm_mult
                    }
                    Law::Ligament { septum } => {
                        materials::ligament_stress(
                            lambda,
                            bspec.ligament.slack_lambda.v(),
                            bspec.ligament.stiffness_pa.v(),
                            septum,
                            bspec.ligament.septum_multiplier.v(),
                        ) * s.area
                            * cpl.firm_mult
                    }
                    Law::Linear { k } => k * (len - s.rest),
                    Law::Fabric => 0.0, // fabric lives on garment nodes, not here
                };
                if s.tip && tissue_law {
                    if let Some(f) = fspec {
                        axial *= 1.0 + f.erection.stiffness_gain.v() * cpl.erection;
                    }
                }
                let damp_c = if tissue_law {
                    s.damp * cpl.damp_mult
                } else {
                    s.damp
                };
                let rel_vel = (vb[0] - va[0]) * axis[0]
                    + (vb[1] - va[1]) * axis[1]
                    + (vb[2] - va[2]) * axis[2];
                axial = (axial + damp_c * rel_vel).clamp(-AXIAL_FORCE_CAP, AXIAL_FORCE_CAP);
                // Borrow-safe force application.
                let fa = [
                    b.nodes[s.a].force[0] + axis[0] * axial,
                    b.nodes[s.a].force[1] + axis[1] * axial,
                    b.nodes[s.a].force[2] + axis[2] * axial,
                ];
                b.nodes[s.a].force = fa;
                if s.anchor.is_none() {
                    let fb = [
                        b.nodes[s.b].force[0] - axis[0] * axial,
                        b.nodes[s.b].force[1] - axis[1] * axial,
                        b.nodes[s.b].force[2] - axis[2] * axial,
                    ];
                    b.nodes[s.b].force = fb;
                } else {
                    load_here += axial.abs();
                }
            }
            b.load_sum += load_here;
            b.load_count += 1;

            // Volume preservation: the source FEM carries a 50 kPa
            // bulk response per element (near-incompressible); a
            // springs-only lattice has no resistance to
            // volume-changing modes and the dome inverts under drive.
            // Reduced form: every lattice cell is decomposed into
            // tets at build and each tet carries its own
            // Kelvin-Voigt pressure (elastic + rate term from the
            // tissue viscosity), applied through the tet's exact
            // volume gradient — one gradient for value, rate and
            // force, so the elastic part is the exact gradient of
            // the bulk energy and the rate part is -c (G.v) G,
            // symmetric positive-semidefinite. (An earlier draft
            // constrained only surface sector wedges; the interior
            // shells were free to collapse, the dome sagged ~97 mm
            // at the tip and swung at several times the FEM's sway.
            // Oracle comparison, 2026-12-29.)
            {
                let bulk = bspec.tissue.bulk_pa.v();
                // Volumetric rate coefficient: the census tissue
                // viscosity itself (the source FEM's strain-rate
                // stress is eta * strain-rate, per element).
                let bulk_rate = bspec.tissue.viscosity_pa_s.v() * bspec.tissue.viscosity_scale.v();
                for (ti, tet) in b.tets.iter().enumerate() {
                    let v0 = b.tet_volume0[ti];
                    if v0 <= 0.0 {
                        continue;
                    }
                    // The feature coupling is the breast's own
                    // physiology; the surround's chest tissue is
                    // passive and takes the identity coupling.
                    let (rs, firm, damp) = if b.tet_surround[ti] {
                        (1.0, 1.0, 1.0)
                    } else {
                        (cpl.rest_scale, cpl.firm_mult, cpl.damp_mult)
                    };
                    let (q0, q1, q2, q3) = (
                        b.nodes[tet[0]].pos,
                        b.nodes[tet[1]].pos,
                        b.nodes[tet[2]].pos,
                        b.nodes[tet[3]].pos,
                    );
                    let u = [q1[0] - q0[0], q1[1] - q0[1], q1[2] - q0[2]];
                    let v = [q2[0] - q0[0], q2[1] - q0[1], q2[2] - q0[2]];
                    let w = [q3[0] - q0[0], q3[1] - q0[1], q3[2] - q0[2]];
                    let cr_vw = cross(v, w);
                    let vol = (u[0] * cr_vw[0] + u[1] * cr_vw[1] + u[2] * cr_vw[2]) / 6.0;
                    let g1 = [cr_vw[0] / 6.0, cr_vw[1] / 6.0, cr_vw[2] / 6.0];
                    let cr_wu = cross(w, u);
                    let g2 = [cr_wu[0] / 6.0, cr_wu[1] / 6.0, cr_wu[2] / 6.0];
                    let cr_uv = cross(u, v);
                    let g3 = [cr_uv[0] / 6.0, cr_uv[1] / 6.0, cr_uv[2] / 6.0];
                    let g0 = [
                        -(g1[0] + g2[0] + g3[0]),
                        -(g1[1] + g2[1] + g3[1]),
                        -(g1[2] + g2[2] + g3[2]),
                    ];
                    let grads = [g0, g1, g2, g3];
                    let mut dvdt = 0.0;
                    for (vi, g) in grads.iter().enumerate() {
                        let vel = b.nodes[tet[vi]].vel;
                        dvdt += g[0] * vel[0] + g[1] * vel[1] + g[2] * vel[2];
                    }
                    // The bulk term measures volume against the
                    // coupled reference v0 * rs^3 — the same
                    // reference the deviatoric term below already
                    // uses (jj = vol / (v0 rs^3)). It previously
                    // used the uncoupled v0, so a rest_scale change
                    // could only reshape the dome at constant
                    // volume: on supply depletion the in-plane
                    // shrink extruded the dome upward instead of
                    // shrinking it (+5.0 of the measured +6.6%
                    // height rise; single-cause decomposition,
                    // f3split, 2026-12-29). One reference volume
                    // for the whole element law.
                    let v0c = v0 * rs * rs * rs;
                    let pressure = (bulk * (v0c - vol) / v0c - bulk_rate * dvdt / v0c) * firm;
                    // Deviatoric response: the full Mooney-Rivlin
                    // law per element, as in the source FEM. With
                    // B = F F^T, isochoric invariants I1bar, I2bar
                    // and (W1, W2) from materials, the deviatoric
                    // Cauchy stress is
                    //   (2/J) [ W1 Bbar + W2 (I1bar Bbar - Bbar^2)
                    //           - (1/3)(W1 I1bar + 2 W2 I2bar) I ],
                    // and the viscous part is eta * dev(sym(grad v))
                    // (the source's strain-rate stress). Nodal force
                    // is -sigma . grad_i(V): the same volume
                    // gradients as the bulk term. The swell coupling
                    // (rest_scale) measures F against the swelled
                    // reference, D0 * rest_scale.
                    let iref = b.tet_inv_ref[ti];
                    // F = D * inv_ref / rest_scale, D columns u,v,w.
                    let f = [
                        [
                            (u[0] * iref[0] + v[0] * iref[1] + w[0] * iref[2]) / rs,
                            (u[0] * iref[3] + v[0] * iref[4] + w[0] * iref[5]) / rs,
                            (u[0] * iref[6] + v[0] * iref[7] + w[0] * iref[8]) / rs,
                        ],
                        [
                            (u[1] * iref[0] + v[1] * iref[1] + w[1] * iref[2]) / rs,
                            (u[1] * iref[3] + v[1] * iref[4] + w[1] * iref[5]) / rs,
                            (u[1] * iref[6] + v[1] * iref[7] + w[1] * iref[8]) / rs,
                        ],
                        [
                            (u[2] * iref[0] + v[2] * iref[1] + w[2] * iref[2]) / rs,
                            (u[2] * iref[3] + v[2] * iref[4] + w[2] * iref[5]) / rs,
                            (u[2] * iref[6] + v[2] * iref[7] + w[2] * iref[8]) / rs,
                        ],
                    ];
                    // B = F * F^T (symmetric).
                    let bb = [
                        [
                            f[0][0] * f[0][0] + f[0][1] * f[0][1] + f[0][2] * f[0][2],
                            f[0][0] * f[1][0] + f[0][1] * f[1][1] + f[0][2] * f[1][2],
                            f[0][0] * f[2][0] + f[0][1] * f[2][1] + f[0][2] * f[2][2],
                        ],
                        [
                            f[0][0] * f[1][0] + f[0][1] * f[1][1] + f[0][2] * f[1][2],
                            f[1][0] * f[1][0] + f[1][1] * f[1][1] + f[1][2] * f[1][2],
                            f[1][0] * f[2][0] + f[1][1] * f[2][1] + f[1][2] * f[2][2],
                        ],
                        [
                            f[0][0] * f[2][0] + f[0][1] * f[2][1] + f[0][2] * f[2][2],
                            f[1][0] * f[2][0] + f[1][1] * f[2][1] + f[1][2] * f[2][2],
                            f[2][0] * f[2][0] + f[2][1] * f[2][1] + f[2][2] * f[2][2],
                        ],
                    ];
                    let tr_b = bb[0][0] + bb[1][1] + bb[2][2];
                    let tr_b2 = bb.iter().flatten().map(|x| x * x).sum::<f64>();
                    let i1 = tr_b;
                    let i2 = 0.5 * (tr_b * tr_b - tr_b2);
                    let jj = vol / (v0 * rs * rs * rs);
                    let jc = if jj.abs() < 1e-9 {
                        1e-9f64.copysign(jj)
                    } else {
                        jj
                    };
                    let s_iso = jc.abs().powf(-2.0 / 3.0);
                    let i1bar = s_iso * i1;
                    let i2bar = s_iso * s_iso * i2;
                    let (w1, w2) = crate::materials::mooney_rivlin_derivs(
                        i1bar,
                        i2bar,
                        b.tet_gland[ti],
                        bspec.tissue.fat_scale.v(),
                        bspec.tissue.gland_ratio.v(),
                    );
                    let w1 = w1 * firm;
                    let w2 = w2 * firm;
                    // Bbar and Bbar^2.
                    let bbar = [
                        [bb[0][0] * s_iso, bb[0][1] * s_iso, bb[0][2] * s_iso],
                        [bb[1][0] * s_iso, bb[1][1] * s_iso, bb[1][2] * s_iso],
                        [bb[2][0] * s_iso, bb[2][1] * s_iso, bb[2][2] * s_iso],
                    ];
                    let mut bbar2 = [[0.0; 3]; 3];
                    for r in 0..3 {
                        for c in 0..3 {
                            bbar2[r][c] = bbar[r][0] * bbar[0][c]
                                + bbar[r][1] * bbar[1][c]
                                + bbar[r][2] * bbar[2][c];
                        }
                    }
                    let hydro = (w1 * i1bar + 2.0 * w2 * i2bar) / 3.0;
                    let two_j = 2.0 / jc;
                    let mut sigma = [[0.0; 3]; 3];
                    for r in 0..3 {
                        for c in 0..3 {
                            sigma[r][c] =
                                two_j * (w1 * bbar[r][c] + w2 * (i1bar * bbar[r][c] - bbar2[r][c]));
                            if r == c {
                                sigma[r][c] -= two_j * hydro;
                            }
                        }
                    }
                    // Viscous deviatoric stress: eta * dev(sym(L)),
                    // L = Dv * D^-1 with D the current edge matrix.
                    let det_d = 6.0 * vol;
                    if det_d.abs() > 1e-18 {
                        let inv_det = 1.0 / det_d;
                        // inv(D) rows via the adjugate of columns u,v,w.
                        let id = [
                            [
                                (v[1] * w[2] - v[2] * w[1]) * inv_det,
                                (u[2] * w[1] - u[1] * w[2]) * inv_det,
                                (u[1] * v[2] - u[2] * v[1]) * inv_det,
                            ],
                            [
                                (v[2] * w[0] - v[0] * w[2]) * inv_det,
                                (u[0] * w[2] - u[2] * w[0]) * inv_det,
                                (u[2] * v[0] - u[0] * v[2]) * inv_det,
                            ],
                            [
                                (v[0] * w[1] - v[1] * w[0]) * inv_det,
                                (u[1] * w[0] - u[0] * w[1]) * inv_det,
                                (u[0] * v[1] - u[1] * v[0]) * inv_det,
                            ],
                        ];
                        let (vv0, vv1, vv2, vv3) = (
                            b.nodes[tet[0]].vel,
                            b.nodes[tet[1]].vel,
                            b.nodes[tet[2]].vel,
                            b.nodes[tet[3]].vel,
                        );
                        let du = [vv1[0] - vv0[0], vv1[1] - vv0[1], vv1[2] - vv0[2]];
                        let dv = [vv2[0] - vv0[0], vv2[1] - vv0[1], vv2[2] - vv0[2]];
                        let dw = [vv3[0] - vv0[0], vv3[1] - vv0[1], vv3[2] - vv0[2]];
                        let mut sym = [[0.0; 3]; 3];
                        for r in 0..3 {
                            for c in 0..3 {
                                let l_rc = du[r] * id[0][c] + dv[r] * id[1][c] + dw[r] * id[2][c];
                                let l_cr = du[c] * id[0][r] + dv[c] * id[1][r] + dw[c] * id[2][r];
                                sym[r][c] = 0.5 * (l_rc + l_cr);
                            }
                        }
                        let tr_l = sym[0][0] + sym[1][1] + sym[2][2];
                        // The deviatoric rate term carries its own
                        // scale (see Tissue::deviatoric_rate_scale);
                        // the bulk rate term above keeps the full
                        // coefficient.
                        let eta_dev = bulk_rate * damp * bspec.tissue.deviatoric_rate_scale.v();
                        for r in 0..3 {
                            for c in 0..3 {
                                sigma[r][c] +=
                                    eta_dev * (sym[r][c] - if r == c { tr_l / 3.0 } else { 0.0 });
                            }
                        }
                    }
                    if pressure != 0.0 {
                        for (vi, g) in grads.iter().enumerate() {
                            let n = &mut b.nodes[tet[vi]];
                            n.force[0] += pressure * g[0];
                            n.force[1] += pressure * g[1];
                            n.force[2] += pressure * g[2];
                        }
                    }
                    for (vi, g) in grads.iter().enumerate() {
                        let sg = [
                            sigma[0][0] * g[0] + sigma[0][1] * g[1] + sigma[0][2] * g[2],
                            sigma[1][0] * g[0] + sigma[1][1] * g[1] + sigma[1][2] * g[2],
                            sigma[2][0] * g[0] + sigma[2][1] * g[1] + sigma[2][2] * g[2],
                        ];
                        let n = &mut b.nodes[tet[vi]];
                        n.force[0] -= sg[0];
                        n.force[1] -= sg[1];
                        n.force[2] -= sg[2];
                    }
                }
            }

            // Chest-wall contact: free nodes may not pass through the
            // wall plane (the breast rests ON the chest). Nodes built
            // on the wall (disc + rim) are exempt — they live there.
            for n in &mut b.nodes {
                if n.on_wall {
                    continue;
                }
                let zl = n.pos[2] - b.centre[2];
                if zl < 0.001 {
                    n.force[2] += 4000.0 * (0.001 - zl);
                    if n.vel[2] < 0.0 {
                        n.force[2] += -20.0 * n.vel[2];
                    }
                }
            }

            // Feature-layer forces: milking wave, contraction, tremor.
            // (Skipped during settle, which runs physics-only.)
            if let Some(f) = fspec {
                if feature_forces && f.milking.enabled {
                    let amp = f.milking.wave_amplitude_n.v();
                    for ni in b.surface.clone() {
                        let n = &mut b.nodes[ni];
                        let sq = crate::features::wave_squeeze(f, t, n.u_path);
                        if sq > 0.0 {
                            let mut inward = [b.centre[0] - n.pos[0], b.centre[1] - n.pos[1], 0.0];
                            let l = (inward[0] * inward[0] + inward[1] * inward[1]).sqrt();
                            if l > 1e-9 {
                                inward = [inward[0] / l, inward[1] / l, 0.0];
                                let nforce = &mut n.force;
                                nforce[0] += inward[0] * amp * sq;
                                nforce[1] += inward[1] * amp * sq;
                            }
                        }
                    }
                }
                if cpl.contraction > 0.0 {
                    let amp = f.orgasm.contraction_n.v() * cpl.contraction;
                    for ni in b.surface.clone() {
                        let n = &mut b.nodes[ni];
                        let mut inward = [b.centre[0] - n.pos[0], b.centre[1] - n.pos[1], 0.0];
                        let l = (inward[0] * inward[0] + inward[1] * inward[1]).sqrt();
                        if l > 1e-9 {
                            inward = [inward[0] / l, inward[1] / l, 0.0];
                            n.force[0] += inward[0] * amp;
                            n.force[1] += inward[1] * amp;
                        }
                    }
                }
                if cpl.tremor != 0.0 {
                    let amp = f.orgasm.tremor_n.v() * cpl.tremor;
                    for ni in b.surface.clone() {
                        let n = &mut b.nodes[ni];
                        let d = n.tremor_dir;
                        n.force[0] += d[0] * amp;
                        n.force[1] += d[1] * amp;
                        n.force[2] += d[2] * amp;
                    }
                }
            }
        }

        // Garment: fabric springs, supports, contact; then integrate all.
        if let Some(gspec) = &self.spec.garment {
            let gap = gspec.fit_gap_m.v();
            let kc = gspec.contact_stiffness_n_m.v();
            let cc = gspec.contact_damping.v();
            let mu = gspec.friction_mu.v();
            let fabric_e = gspec.fabric_stiffness_pa.v();
            for (bi, garment) in self.garments.iter_mut().enumerate() {
                let Some(g) = garment else { continue };
                let b = &mut self.breasts[bi];
                for gf in g.force.iter_mut() {
                    *gf = [0.0; 3];
                }
                // Frame forces on garment nodes.
                for i in 0..g.pos.len() {
                    let m = g.mass;
                    let mut f = [
                        m * (kin.gravity[0] - kin.origin_accel[0]),
                        m * (kin.gravity[1] - kin.origin_accel[1]),
                        m * (kin.gravity[2] - kin.origin_accel[2]),
                    ];
                    let cor = cross(kin.alpha, g.pos[i]);
                    let cen = cross(kin.omega, cross(kin.omega, g.pos[i]));
                    let cori = cross(kin.omega, g.vel[i]);
                    for a in 0..3 {
                        f[a] -= m * (cor[a] + cen[a] + 2.0 * cori[a]);
                    }
                    g.force[i] = f;
                }
                // Fabric springs (tension-only membrane).
                for &(ia, ib, rest, area) in &g.springs.clone() {
                    let d = [
                        g.pos[ib][0] - g.pos[ia][0],
                        g.pos[ib][1] - g.pos[ia][1],
                        g.pos[ib][2] - g.pos[ia][2],
                    ];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-12);
                    let axis = [d[0] / len, d[1] / len, d[2] / len];
                    let axial = materials::fabric_stress(len / rest, fabric_e) * area;
                    for a in 0..3 {
                        g.force[ia][a] += axis[a] * axial;
                        g.force[ib][a] -= axis[a] * axial;
                    }
                }
                // Supports (band / straps): linear springs to fixed
                // torso-frame anchors, rest = build distance.
                for &(ni, anchor, rest, k, damp) in &g.supports.clone() {
                    let d = [
                        anchor[0] - g.pos[ni][0],
                        anchor[1] - g.pos[ni][1],
                        anchor[2] - g.pos[ni][2],
                    ];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-12);
                    let axis = [d[0] / len, d[1] / len, d[2] / len];
                    let rel_vel =
                        -(g.vel[ni][0] * axis[0] + g.vel[ni][1] * axis[1] + g.vel[ni][2] * axis[2]);
                    let axial = k * (len - rest) + damp * rel_vel;
                    for a in 0..3 {
                        g.force[ni][a] += axis[a] * axial;
                    }
                }
                // Contact with the body surface. The pairing is
                // REGISTERED (material): garment node gi acts on its
                // build partner pair_surface[gi] along the build
                // normal pair_normal[gi], and penetration is the
                // signed offset along that normal. The earlier form
                // searched for the nearest surface node per substep;
                // measured 2027-01-02 (residuals lane), that pairing
                // loses the apex pair within 2 ms of the run start —
                // the pre-tensioned web pulls the 1.6 g apex node
                // against a contact whose peak resistance is
                // kc * gap = 8 N, the node passes through the nodal
                // surface and ends inside the torso, and no pair at
                // the pole ever re-engages — and it loses pairs
                // wholesale under load, so the restraint path
                // body -> contact -> web -> supports stands open
                // (P4 ratio 0.97 against the source's computed 0.58).
                // The 2026-12-29 objection to a fixed pairing (the
                // shell sliding in the settle) is answered by the
                // current construction order: the garment is dressed
                // on the settled body and there is no joint settle,
                // so the build pairing starts registered. The
                // source's contact is surface-to-surface — its
                // pairing is the surface itself and cannot be lost;
                // the registered form is the reduced model's
                // equivalent. Damping acts on the approach rate
                // (-vn), the chest-wall penalty's convention; the
                // old form's damping term carried the opposite sign.
                let mut psq = 0.0;
                let mut pcnt = 0_u64;
                for gi in 0..g.pos.len() {
                    let si = g.pair_surface[gi];
                    let sp = b.nodes[si].pos;
                    let sv = b.nodes[si].vel;
                    let d = [
                        g.pos[gi][0] - sp[0],
                        g.pos[gi][1] - sp[1],
                        g.pos[gi][2] - sp[2],
                    ];
                    let n = g.pair_normal[gi];
                    let pen = gap - (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]);
                    if pen > 0.0 {
                        let rel = [
                            g.vel[gi][0] - sv[0],
                            g.vel[gi][1] - sv[1],
                            g.vel[gi][2] - sv[2],
                        ];
                        let vn = rel[0] * n[0] + rel[1] * n[1] + rel[2] * n[2];
                        let fn_ = (kc * pen - cc * vn).max(0.0);
                        // Friction: tangential, viscous-regularised.
                        let vt = [rel[0] - vn * n[0], rel[1] - vn * n[1], rel[2] - vn * n[2]];
                        let vtl = (vt[0] * vt[0] + vt[1] * vt[1] + vt[2] * vt[2]).sqrt();
                        let fmag = mu * fn_ * vtl / (vtl + 0.01);
                        for a in 0..3 {
                            let ff = if vtl > 1e-12 {
                                -fmag * vt[a] / vtl
                            } else {
                                0.0
                            };
                            g.force[gi][a] += n[a] * fn_ + ff;
                            b.nodes[si].force[a] -= n[a] * fn_ + ff;
                        }
                        let pressure = fn_ / b.surf_area_per_node;
                        psq += pressure * pressure;
                        pcnt += 1;
                    }
                }
                g.pressure_sumsq += psq;
                g.pressure_count += pcnt;
                // Integrate garment nodes.
                for i in 0..g.pos.len() {
                    for a in 0..3 {
                        g.vel[i][a] += g.force[i][a] / g.mass * dt;
                        g.pos[i][a] += g.vel[i][a] * dt;
                    }
                }
            }
        }

        // Integrate breast nodes. Fixed nodes (the surround's outer
        // ring, clamped as in the source) hold their position.
        for b in &mut self.breasts {
            for n in &mut b.nodes {
                if n.fixed {
                    n.vel = [0.0; 3];
                    continue;
                }
                for a in 0..3 {
                    n.vel[a] += n.force[a] / n.mass * dt;
                    n.pos[a] += n.vel[a] * dt;
                }
            }
        }
    }

    /// Run the spec'd duration and produce the run record.
    pub fn run(&mut self) -> RunRecord {
        let steps = (self.spec.run.duration_s / self.spec.run.dt_s).round() as u64;
        for _ in 0..steps {
            self.step();
            if !self.breasts[0].nodes[self.breasts[0].tip]
                .pos
                .iter()
                .all(|x| x.is_finite())
            {
                self.finite = false;
                break;
            }
        }
        let st = self.state();
        let breasts: Vec<BreastSummary> = self
            .breasts
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let pp = [
                    (b.tip_max[0] - b.tip_min[0]) * 1000.0,
                    (b.tip_max[1] - b.tip_min[1]) * 1000.0,
                    (b.tip_max[2] - b.tip_min[2]) * 1000.0,
                ];
                let pressure = self.garments[i].as_ref().and_then(|g| {
                    if g.pressure_count > 0 {
                        Some((g.pressure_sumsq / g.pressure_count as f64).sqrt())
                    } else {
                        None
                    }
                });
                BreastSummary {
                    side: format!("{:?}", self.spec.body.breasts[i].side).to_lowercase(),
                    tip_pp_mm: if pp.iter().all(|x| x.is_finite()) {
                        pp
                    } else {
                        [0.0; 3]
                    },
                    base_load_n: if b.load_count > 0 {
                        b.load_sum / b.load_count as f64
                    } else {
                        0.0
                    },
                    pressure_rms_pa: pressure,
                    extracted_ml: st.extracted_ml.get(i).copied().unwrap_or(0.0),
                    final_arousal: st.arousal.get(i).copied().unwrap_or(0.0),
                    final_supply_ml: if self.features.is_some() {
                        st.supply_ml.get(i).copied()
                    } else {
                        None
                    },
                }
            })
            .collect();
        let drop = if matches!(self.spec.drive, Drive::DropTest { .. }) {
            Some(analyze_drop(&self.drop_trace))
        } else {
            None
        };
        RunRecord {
            format: "bustphys-run/1".to_string(),
            spec_hash: self.hash.clone(),
            spec_format: self.spec.format.clone(),
            duration_s: self.spec.run.duration_s,
            steps: self.tick,
            breasts,
            drop,
            events: self.events.clone(),
            arousal_trace: self.trace.clone(),
            finite: st.finite,
        }
    }
}

/// Free-drop analysis: successive peaks of the tip trace give the
/// damping ratio by log decrement and the frequency from peak spacing.
/// The trace is smoothed with a 15 ms moving average first — the raw
/// tip signal carries high-frequency local-mode ripple that otherwise
/// fools a naive peak picker; the fundamental sway mode is the
/// calibration anchor, as in the source's lift-and-release test.
pub fn analyze_drop(trace: &[[f64; 2]]) -> DropSummary {
    let mut peaks: Vec<[f64; 2]> = Vec::new();
    if trace.len() > 32 {
        let dt = trace[1][0] - trace[0][0];
        let win = ((0.015 / dt).round() as usize).max(1);
        let sm: Vec<[f64; 2]> = trace
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let lo = i.saturating_sub(win);
                let hi = (i + win).min(trace.len() - 1);
                let avg = trace[lo..=hi].iter().map(|q| q[1]).sum::<f64>() / (hi - lo + 1) as f64;
                [p[0], avg]
            })
            .collect();
        let amp0 = sm.iter().map(|p| p[1]).fold(0.0_f64, f64::max);
        for i in 1..sm.len().saturating_sub(1) {
            let (t, y) = (sm[i][0], sm[i][1]);
            if y > sm[i - 1][1] && y >= sm[i + 1][1] && y > 0.02 * amp0 {
                if peaks
                    .last()
                    .map(|p: &[f64; 2]| t - p[0] > 0.15)
                    .unwrap_or(true)
                {
                    peaks.push([t, y]);
                }
            }
        }
        // The release point itself is the first maximum.
        if trace[0][1] > 0.0 && peaks.first().map(|p| p[0] > 0.05).unwrap_or(true) {
            peaks.insert(0, [trace[0][0], trace[0][1]]);
        }
    }
    let (mut zeta, mut freq) = (None, None);
    if peaks.len() >= 2 {
        // Log decrement over as many of the first cycles as are clean:
        // two cycles when a third peak exists, else one.
        let (a1, a2, cycles) = if peaks.len() >= 3 && peaks[2][1] > 0.0 && peaks[2][1] < peaks[0][1]
        {
            (peaks[0][1], peaks[2][1], 2.0)
        } else {
            (peaks[0][1], peaks[1][1], 1.0)
        };
        if a1 > 0.0 && a2 > 0.0 && a2 < a1 {
            let delta = (a1 / a2).ln() / cycles;
            zeta = Some(delta / (4.0 * std::f64::consts::PI.powi(2) + delta * delta).sqrt());
        }
        let (span, n) = if peaks.len() >= 3 {
            (peaks[2][0] - peaks[0][0], 2.0)
        } else {
            (peaks[1][0] - peaks[0][0], 1.0)
        };
        if span > 0.0 {
            freq = Some(n / span);
        }
    }
    DropSummary {
        breast: 0,
        zeta,
        freq_hz: freq,
        peaks,
    }
}
