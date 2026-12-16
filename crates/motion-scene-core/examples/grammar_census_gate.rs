//! Corpus gate for AN2 (typed motion grammar + census).
//!
//! Runs the core's grammar census over the banked corpus
//! evidence slice and the spring-response comparison under
//! the reading of record (Owner ruling 2026-12-16, D3):
//!
//! - Census leg: the fluidity lane's extracted
//!   JinkakuHaisetsu clip slice (`clips.bin`, SMGATE01 —
//!   the 69 eligible clips of the 500-clip store: torso
//!   driver + at least one moving hair channel), every
//!   channel classified by `grammar::classify_channel`
//!   (driver channels region `torso`, hair channels region
//!   `hair`), plus the D7 MagicaCloth population converted
//!   through `secondary_convert` into a spring row, plus
//!   the WS3 banked spring row carried from the corpus-RE
//!   record's accounting (sealed `6fe7d4c1…`).
//! - Response leg: the R3 gate's construction exactly —
//!   the representative converted set (median-ω rule) on an
//!   8-node hang chain, driven by each clip's max-range
//!   driver channel — read through the core's canonical
//!   `grammar::measure_response` (absolute series, W1–W4).
//!
//! Assertions (stated before the run; the gate exits 1 on
//! any failure and prints a JSON summary either way):
//! - population: all 80 rows convert; the converted ω/ζ
//!   ranges sit inside the R2 record's ranges
//!   (ω ∈ [6.0949, 16.3088], ζ ∈ [0.3019, 1.0]) ± 0.01 —
//!   the conversion validity control;
//! - census: 69 clips examined; channel accounting
//!   reconciles; the census document round-trips;
//! - response: 69 clips measured; corpus median absolute
//!   corr within ±0.0005 of the lag-reading study's 0.9924
//!   and corpus median absolute lag within ±1 frame of
//!   0.0000 s — the harness-validity control (identical
//!   construction and inputs as the study's Part C, read
//!   through the core's canonical copy of the reading);
//! - determinism: the first clip's chain evaluation, run
//!   twice, is byte-identical.
//!
//! The WS4 held-fraction comparison is printed, not
//! asserted: WS4's hair 0.995 is over the title's full
//! 2,328-clip / 2,437,737-curve census, while this slice is
//! the 69 eligible clips whose eligibility required a
//! moving hair channel — different denominators, and the
//! eligibility rule explains the direction of the gap.
//!
//! Usage: grammar_census_gate <clips.bin> <population.json>
//! Exit code 0 iff every assertion holds.

use std::io::Read;

use motion_scene_core::grammar::{
    CensusBuilder, ChannelSeries, GrammarCensus, SpringSetRow, measure_response,
};
use motion_scene_core::secondary::{
    AuthoredBlock, Chain, ChainNode, InitialState, LoopMode, MagicaAuthored, SecondaryFragment,
    SolverProfileRef, WindAuthored,
};
use motion_scene_core::secondary_chain3d::evaluate_chain3d_chain;
use motion_scene_core::secondary_convert::convert_chain;
use serde_json::Value;
use sha2::{Digest, Sha256};

const NODES: usize = 8;

// ----------------------------------------------------------------
// Clip loading (SMGATE01; the R1/R3 gates' format).
// ----------------------------------------------------------------

struct Clip {
    name: String,
    fs: f64,
    driver: Vec<Vec<f64>>,
    hair: Vec<Vec<f64>>,
}

struct Reader {
    buf: Vec<u8>,
    pos: usize,
}

impl Reader {
    fn u32(&mut self) -> u32 {
        let b = &self.buf[self.pos..self.pos + 4];
        self.pos += 4;
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
    fn f64(&mut self) -> f64 {
        let b = &self.buf[self.pos..self.pos + 8];
        self.pos += 8;
        f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
    }
    fn series(&mut self) -> Vec<Vec<f64>> {
        let n = self.u32() as usize;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let len = self.u32() as usize;
            let mut s = Vec::with_capacity(len);
            for _ in 0..len {
                s.push(self.f64());
            }
            out.push(s);
        }
        out
    }
}

fn load(path: &str) -> Vec<Clip> {
    let mut raw = Vec::new();
    std::fs::File::open(path)
        .expect("gate input opens")
        .read_to_end(&mut raw)
        .expect("gate input reads");
    assert_eq!(&raw[..8], b"SMGATE01", "bad gate input magic");
    let mut r = Reader { buf: raw, pos: 8 };
    let n = r.u32() as usize;
    let mut clips = Vec::with_capacity(n);
    for _ in 0..n {
        let name_len = r.u32() as usize;
        let name = String::from_utf8(r.buf[r.pos..r.pos + name_len].to_vec()).expect("clip name");
        r.pos += name_len;
        let fs = r.f64();
        let driver = r.series();
        let hair = r.series();
        clips.push(Clip {
            name,
            fs,
            driver,
            hair,
        });
    }
    clips
}

fn ptp(x: &[f64]) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &v in x {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    hi - lo
}

fn percentile(vals: &[f64], p: f64) -> f64 {
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.len() == 1 {
        return v[0];
    }
    let rank = p / 100.0 * (v.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = (lo + 1).min(v.len() - 1);
    let frac = rank - lo as f64;
    v[lo] + (v[hi] - v[lo]) * frac
}

fn median(vals: &[f64]) -> f64 {
    percentile(vals, 50.0)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

// ----------------------------------------------------------------
// Population loading (ported from the R3 gate via the
// lag-reading study, verbatim in substance).
// ----------------------------------------------------------------

fn f64_at(v: &Value, path: &[&str]) -> Result<f64, String> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p).ok_or_else(|| format!("missing {path:?}"))?;
    }
    cur.as_f64()
        .ok_or_else(|| format!("{path:?} is not a number"))
}

fn curve_at(v: &Value, path: &[&str]) -> Vec<(f64, f64)> {
    let mut cur = v;
    for p in path {
        match cur.get(p) {
            Some(next) => cur = next,
            None => return Vec::new(),
        }
    }
    let mut keys: Vec<(f64, f64)> = Vec::new();
    if let Some(arr) = cur.as_array() {
        for pair in arr {
            if let (Some(t), Some(val)) = (
                pair.get(0).and_then(Value::as_f64),
                pair.get(1).and_then(Value::as_f64),
            ) {
                keys.push((t, val));
            }
        }
    }
    keys
}

fn param_curve(
    v: &Value,
    path: &[&str],
) -> Result<motion_scene_core::secondary::DepthCurve, String> {
    use motion_scene_core::secondary::DepthCurve;
    let value = f64_at(v, path)?;
    let mut base = v;
    for p in &path[..path.len() - 1] {
        base = base.get(p).ok_or_else(|| format!("missing {path:?}"))?;
    }
    let use_curve = base
        .get("use_curve")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if use_curve {
        let mut curve_path: Vec<&str> = path[..path.len() - 1].to_vec();
        curve_path.push("curve");
        let keys = curve_at(v, &curve_path);
        if keys.len() >= 2 {
            return Ok(DepthCurve::Keys(keys));
        }
    }
    Ok(DepthCurve::Constant(value))
}

fn magica_from_read(row: &Value) -> Result<MagicaAuthored, String> {
    use motion_scene_core::secondary::DepthCurve;
    let damping = param_curve(row, &["damping", "value"])?;
    let spring_power = DepthCurve::Constant(f64_at(row, &["spring", "power"])?);
    let gravity_scale = f64_at(row, &["gravity"])?;
    let gd = row
        .get("gravity_direction")
        .and_then(Value::as_array)
        .ok_or("gravity_direction missing")?;
    let gravity_direction = [
        gd.first().and_then(Value::as_f64).unwrap_or(0.0),
        gd.get(1).and_then(Value::as_f64).unwrap_or(0.0),
        gd.get(2).and_then(Value::as_f64).unwrap_or(0.0),
    ];
    let distance = Some((
        f64_at(row, &["tether_compression"])?,
        f64_at(row, &["distance_stiffness", "value"])?,
    ));
    let bending_stiffness = Some(DepthCurve::Constant(f64_at(row, &["triangle_bending"])?));
    let angle_restoration = if row
        .get("angle_restoration")
        .and_then(|a| a.get("use"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let keys = curve_at(row, &["angle_restoration", "stiffness", "curve"]);
        if keys.len() >= 2 {
            Some(DepthCurve::Keys(keys))
        } else {
            Some(DepthCurve::Constant(f64_at(
                row,
                &["angle_restoration", "stiffness", "value"],
            )?))
        }
    } else {
        None
    };
    let spring = if row
        .get("spring")
        .and_then(|s| s.get("use"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Some((
            f64_at(row, &["spring", "limit_distance"])?,
            f64_at(row, &["spring", "normal_limit_ratio"])?,
            f64_at(row, &["spring", "noise"])?,
        ))
    } else {
        None
    };
    let motion_max_distance = if row
        .get("motion")
        .and_then(|m| m.get("use_max_distance"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Some(f64_at(row, &["motion", "max_distance"])?)
    } else {
        None
    };
    let wind = Some(WindAuthored {
        influence: f64_at(row, &["wind", "influence"])?,
        frequency: f64_at(row, &["wind", "frequency"])?,
        turbulence: f64_at(row, &["wind", "turbulence"])?,
        direction: [1.0, 0.0, 0.0],
    });
    let update_mode = row.get("update_mode").and_then(Value::as_u64).unwrap_or(0) as u32;
    Ok(MagicaAuthored {
        damping,
        spring_power,
        radius: f64_at(row, &["radius", "value"])?,
        gravity_scale,
        gravity_direction,
        wind,
        distance,
        bending_stiffness,
        angle_restoration,
        angle_limit: None,
        spring,
        motion_max_distance,
        update_mode,
    })
}

fn gate_chain(authored: MagicaAuthored) -> Chain {
    let nodes: Vec<ChainNode> = (0..NODES)
        .map(|i| ChainNode {
            name: format!("n{i}"),
            depth: i as f64 / (NODES - 1) as f64,
            rest: [0.0, -(i as f64) / (NODES - 1) as f64, 0.0],
            radius: 0.02,
        })
        .collect();
    Chain {
        name: "gate-chain".into(),
        driver: "Driver".into(),
        blend_weight: 1.0,
        nodes,
        authored: Some(AuthoredBlock::Magica(authored)),
        solver: None,
        colliders: Vec::new(),
        surface_thickness: 0.005,
        overshoot: None,
        initial_state: InitialState::Rest,
        loop_mode: LoopMode::Reset,
    }
}

fn gate_fragment(chain: Chain, fs: f64) -> SecondaryFragment {
    SecondaryFragment {
        solver_profile: SolverProfileRef {
            id: "chain3d".into(),
            version: 1,
        },
        frame_rate_hz: fs,
        substeps: 4,
        constraint_iterations: 8,
        conversion: Some("magica-v1".into()),
        chains: vec![chain],
        anticipation: Vec::new(),
    }
}

/// Node angle about the root, from straight down — the
/// gate's own phi extraction.
fn node_angle(frame: &[[f64; 3]], i: usize) -> f64 {
    let p = frame[i];
    let root = frame[0];
    (p[0] - root[0]).atan2(-(p[1] - root[1]))
}

// ----------------------------------------------------------------
// The gate.
// ----------------------------------------------------------------

fn main() {
    let mut args = std::env::args().skip(1);
    let bin_path = args
        .next()
        .expect("usage: grammar_census_gate <clips.bin> <population.json>");
    let pop_path = args
        .next()
        .expect("usage: grammar_census_gate <clips.bin> <population.json>");
    let mut failures: Vec<String> = Vec::new();
    let mut check = |ok: bool, label: String| {
        if !ok {
            failures.push(label);
        }
    };

    // ---- Population leg: convert every row. ----
    let pop_raw = std::fs::read_to_string(&pop_path).expect("population reads");
    let pop: Value = serde_json::from_str(&pop_raw).expect("population parses");
    let rows = pop.as_array().expect("population is a list");
    let mut converted: Vec<(usize, f64, f64)> = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let authored = magica_from_read(row).expect("population row maps");
        let chain = gate_chain(authored);
        let frag = gate_fragment(chain.clone(), 60.0);
        let blk = convert_chain(&frag, &chain)
            .expect("population row converts")
            .expect("magica-v1 derives a block");
        converted.push((idx, blk.omega.sample(0.0), blk.zeta.sample(0.0)));
    }
    // Representative set by the gate's own rule: the row
    // whose converted omega is the population median.
    let omegas: Vec<f64> = converted.iter().map(|c| c.1).collect();
    let omega_median = median(&omegas);
    let rep = converted
        .iter()
        .min_by(|a, b| {
            (a.1 - omega_median)
                .abs()
                .partial_cmp(&(b.1 - omega_median).abs())
                .unwrap()
        })
        .unwrap();
    let rep_authored = magica_from_read(&rows[rep.0]).expect("representative row maps");
    let (rep_w, rep_z) = (rep.1, rep.2);
    let omega_min = omegas.iter().fold(f64::INFINITY, |a, &b| a.min(b));
    let omega_max = omegas.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
    let zetas: Vec<f64> = converted.iter().map(|c| c.2).collect();
    let zeta_min = zetas.iter().fold(f64::INFINITY, |a, &b| a.min(b));
    let zeta_max = zetas.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
    let mut groups: Vec<(u64, u64)> = converted
        .iter()
        .map(|c| (c.1.to_bits(), c.2.to_bits()))
        .collect();
    groups.sort_unstable();
    groups.dedup();
    check(
        converted.len() == 80,
        format!("population converted {} != 80", converted.len()),
    );
    check(
        omega_min >= 6.0949 - 0.01 && omega_max <= 16.3088 + 0.01,
        format!("omega range [{omega_min}, {omega_max}] outside the R2 record's range"),
    );
    check(
        zeta_min >= 0.3019 - 0.01 && zeta_max <= 1.0 + 0.01,
        format!("zeta range [{zeta_min}, {zeta_max}] outside the R2 record's range"),
    );

    // ---- Census leg. ----
    let clips = load(&bin_path);
    let mut builder = CensusBuilder::new();
    for clip in &clips {
        let mut channels: Vec<ChannelSeries> = Vec::new();
        for (i, s) in clip.driver.iter().enumerate() {
            channels.push(ChannelSeries {
                name: format!("driver_{i}"),
                region: Some("torso".into()),
                values: s.clone(),
            });
        }
        for (i, s) in clip.hair.iter().enumerate() {
            channels.push(ChannelSeries {
                name: format!("hair_{i}"),
                region: Some("hair".into()),
                values: s.clone(),
            });
        }
        builder.add_clip(&channels).expect("clip censuses");
    }
    builder
        .add_spring_row(SpringSetRow {
            source: "magica".into(),
            sets: converted.len() as u32,
            parameter_groups: groups.len() as u32,
            omega_min: Some(omega_min),
            omega_max: Some(omega_max),
            zeta_min: Some(zeta_min),
            zeta_max: Some(zeta_max),
            single_particle_evaluated: 0,
            single_particle_admitted: 0,
            chain_evaluated: 0,
            chain_admitted: 0,
            provenance: "D7 population converted by this gate (magica-v1)".into(),
        })
        .expect("magica row validates");
    builder
        .add_spring_row(SpringSetRow {
            source: "banked".into(),
            sets: 74,
            parameter_groups: 6,
            omega_min: None,
            omega_max: None,
            zeta_min: None,
            zeta_max: None,
            single_particle_evaluated: 6,
            single_particle_admitted: 6,
            chain_evaluated: 6,
            chain_admitted: 0,
            provenance:
                "WS3 corpus-RE record (sealed 6fe7d4c1): 74 DynamicBone configs, 6 parameter sets"
                    .into(),
        })
        .expect("banked row validates");
    let census = builder.finish();
    check(
        census.clips_examined == 69,
        format!("census clips {} != 69", census.clips_examined),
    );
    check(
        census.channels_examined
            == census.held + census.step + census.continuous + census.unclassified,
        "census channel accounting does not reconcile".into(),
    );
    let census_bytes = census.canonical_bytes();
    match GrammarCensus::from_bytes(&census_bytes) {
        Ok(back) => check(back == census, "census round trip mismatch".into()),
        Err(e) => check(false, format!("census round trip refused: {e}")),
    }
    let hair_row = census.regions.iter().find(|r| r.region == "hair");
    let hair_held_fraction = hair_row.map(|r| f64::from(r.held) / f64::from(r.examined));

    // ---- Response leg (the R3 construction, read through
    // the core's canonical measure_response). ----
    let rep_chain = gate_chain(rep_authored);
    let mut clip_corr: Vec<f64> = Vec::new();
    let mut clip_lag: Vec<f64> = Vec::new();
    let mut clip_act: Vec<f64> = Vec::new();
    let mut node_corr: Vec<Vec<f64>> = vec![Vec::new(); NODES - 1];
    let mut det_hash: Option<String> = None;
    let mut det_name: Option<String> = None;
    for clip in &clips {
        let fs = clip.fs;
        let mut d_idx = 0usize;
        let mut d_ptp = f64::NEG_INFINITY;
        for (i, s) in clip.driver.iter().enumerate() {
            let p = ptp(s);
            if p > d_ptp {
                d_ptp = p;
                d_idx = i;
            }
        }
        let d = &clip.driver[d_idx];
        let range = ptp(d);
        if range <= 0.0 {
            continue;
        }
        let theta: Vec<f64> = d.iter().map(|v| (v - d[0]) * (0.5 / range)).collect();
        let frag_c = gate_fragment(rep_chain.clone(), fs);
        let animated: Vec<Vec<[f64; 3]>> = theta
            .iter()
            .map(|t| {
                let (c, s) = (t.cos(), t.sin());
                rep_chain
                    .nodes
                    .iter()
                    .map(|n| {
                        [
                            n.rest[0] * c - n.rest[1] * s,
                            n.rest[0] * s + n.rest[1] * c,
                            n.rest[2],
                        ]
                    })
                    .collect()
            })
            .collect();
        let out = evaluate_chain3d_chain(&frag_c, &rep_chain, &animated).expect("chain evaluates");
        if det_hash.is_none() {
            let out2 =
                evaluate_chain3d_chain(&frag_c, &rep_chain, &animated).expect("twin evaluates");
            let bytes = |o: &Vec<Vec<[f64; 3]>>| {
                let mut v = Vec::new();
                for frame in o {
                    for p in frame {
                        for x in p {
                            v.extend_from_slice(&x.to_le_bytes());
                        }
                    }
                }
                v
            };
            let (ha, hb) = (sha256_hex(&bytes(&out)), sha256_hex(&bytes(&out2)));
            check(ha == hb, "determinism twin mismatch".into());
            det_hash = Some(ha);
            det_name = Some(clip.name.clone());
        }
        let mut thetas: Vec<Vec<f64>> = Vec::new();
        let mut phis: Vec<Vec<f64>> = Vec::new();
        for i in 1..NODES {
            thetas.push(theta.clone());
            phis.push(out.iter().map(|fr_| node_angle(fr_, i)).collect());
        }
        let report = measure_response(&thetas, &phis, fs, rep_w, 49.05, [0.0, 2.0])
            .expect("response measures");
        clip_corr.push(report.median_corr);
        clip_lag.push(report.median_lag_s);
        clip_act.push(report.median_activity);
        for (j, node) in report.nodes.iter().enumerate() {
            node_corr[j].push(node.corr);
        }
    }
    check(
        clip_corr.len() == 69,
        format!("response clips {} != 69", clip_corr.len()),
    );
    let corpus_corr = median(&clip_corr);
    let corpus_lag = median(&clip_lag);
    check(
        (corpus_corr - 0.9924).abs() <= 0.0005,
        format!("corpus absolute corr {corpus_corr:.4} vs the study's 0.9924 (validity control)"),
    );
    check(
        corpus_lag.abs() <= 1.0 / 60.0,
        format!("corpus absolute lag {corpus_lag:+.4} s beyond one frame of the study's +0.0000"),
    );

    let summary = serde_json::json!({
        "format": "grammar-census-gate/1",
        "population": {
            "rows": converted.len(),
            "omega_range": [omega_min, omega_max],
            "zeta_range": [zeta_min, zeta_max],
            "parameter_groups": groups.len(),
            "representative": { "row": rep.0, "omega": rep_w, "zeta": rep_z },
        },
        "census": {
            "clips_examined": census.clips_examined,
            "channels_examined": census.channels_examined,
            "held": census.held,
            "step": census.step,
            "continuous": census.continuous,
            "unclassified": census.unclassified,
            "ticks_total": census.ticks_total,
            "regions": census.regions.iter().map(|r| serde_json::json!({
                "region": r.region, "examined": r.examined, "held": r.held,
                "step": r.step, "continuous": r.continuous, "unclassified": r.unclassified,
            })).collect::<Vec<_>>(),
            "sha256": census.sha256_hex(),
        },
        "ws4_comparison": {
            "slice_hair_held_fraction": hair_held_fraction,
            "banked_ws4_hair_held_fraction": 0.995,
            "note": "different denominators: 69 eligible clips (eligibility required a moving hair channel) vs the full 2,328-clip census",
        },
        "response": {
            "clips": clip_corr.len(),
            "median_absolute_corr": corpus_corr,
            "median_absolute_lag_s": corpus_lag,
            "median_activity_delta_aggregation": median(&clip_act),
            "per_node_median_corr": node_corr.iter().map(|v| median(v)).collect::<Vec<_>>(),
            "determinism_first_clip_sha256": det_hash,
            "determinism_first_clip_name": det_name,
        },
        "failures": failures,
    });
    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
    if summary["failures"]
        .as_array()
        .map(|a| !a.is_empty())
        .unwrap_or(true)
    {
        std::process::exit(1);
    }
}
