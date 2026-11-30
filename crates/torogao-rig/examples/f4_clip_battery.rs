//! F4 evidence battery (2026-11-30, measurement only): the
//! transport-compensated `tip_disp` variant
//! (`SignalExtractor::extract_with_fk_tips`) measured against
//! the production rest-relative extraction over the frozen
//! tranche-1 clip set on Lana's admitted-rig carrier, plus
//! the static-carrier regression that proves the variant is
//! a bit-for-bit no-op wherever FK tips equal rest tips.
//!
//! Nothing in this driver changes production behaviour: it
//! consumes the library's two extractions side by side and
//! reports. The verdict it feeds — whether arm B should
//! fire on animation-driven tissue lag, and at what full
//! scale — is Matt's.
//!
//! Carrier loading, clip parsing and the run protocol mirror
//! the admitted-rig test harness of record
//! (`softbody_clip_test.rs`, Decision 29): clip2 sampling
//! semantics of record, each 30 fps frame held for two 1/60
//! sim ticks, a 600-tick hold at the final pose, and the
//! canonical spank impulse (2.5 m/s, tick 200) where a run
//! calls for it.
//!
//! Usage: f4_clip_battery --carrier FILE --trial-carrier FILE
//!        --idle FILE --reach FILE --weightshift FILE
//!        --out FILE

use std::collections::HashMap;
use std::process::ExitCode;

use torogao_rig::math::{Mat4, Quat, Vec3};
use torogao_rig::reaction::{
    INTENT_CHANNELS, ReactionEngine, ReactionSignal, SignalExtractor, calibrate_rest, fk_tips_of,
};
use torogao_rig::softbody::{
    JointRest, NodeInfo, SoftbodySim, parse_softbody_payload, resolve_softbody,
};

// ----------------------------------------------------------------
// GLB loading (the softbody_proof pattern, via the admitted
// harness of record)

fn vec3_of(value: Option<&serde_json::Value>) -> Vec3 {
    match value.and_then(|v| v.as_array()) {
        Some(a) if a.len() == 3 => Vec3::new(
            a[0].as_f64().unwrap_or(0.0) as f32,
            a[1].as_f64().unwrap_or(0.0) as f32,
            a[2].as_f64().unwrap_or(0.0) as f32,
        ),
        _ => Vec3::ZERO,
    }
}

fn quat_of(value: Option<&serde_json::Value>) -> Quat {
    match value.and_then(|v| v.as_array()) {
        Some(a) if a.len() == 4 => Quat {
            x: a[0].as_f64().unwrap_or(0.0) as f32,
            y: a[1].as_f64().unwrap_or(0.0) as f32,
            z: a[2].as_f64().unwrap_or(0.0) as f32,
            w: a[3].as_f64().unwrap_or(1.0) as f32,
        },
        _ => Quat::IDENTITY,
    }
}

struct Carrier {
    doc: serde_json::Value,
    parents: Vec<Option<usize>>,
    infos: Vec<NodeInfo>,
    rests: Vec<JointRest>,
    rest_world: Vec<Mat4>,
    name_to_node: HashMap<String, usize>,
}

fn load_carrier(bytes: &[u8]) -> Result<Carrier, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("not a GLB file".into());
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc: serde_json::Value =
        serde_json::from_slice(&bytes[20..20 + json_len]).map_err(|e| e.to_string())?;
    let nodes_json = doc["nodes"].as_array().ok_or("nodes array")?;
    let count = nodes_json.len();
    let mut parents: Vec<Option<usize>> = vec![None; count];
    let mut name_to_node = HashMap::new();
    for (idx, node) in nodes_json.iter().enumerate() {
        if let Some(children) = node.get("children").and_then(|c| c.as_array()) {
            for child in children {
                parents[child.as_u64().expect("child index") as usize] = Some(idx);
            }
        }
        if node.get("matrix").is_some() {
            return Err(format!("node {idx} carries a matrix; TRS nodes only"));
        }
        if let Some(name) = node.get("name").and_then(|n| n.as_str()) {
            name_to_node.insert(name.to_owned(), idx);
        }
    }
    let infos: Vec<NodeInfo> = nodes_json
        .iter()
        .enumerate()
        .map(|(idx, node)| NodeInfo {
            name: node
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_owned(),
            parent: parents[idx],
            rest_translation: vec3_of(node.get("translation")),
        })
        .collect();
    fn compute(
        idx: usize,
        parents: &[Option<usize>],
        world: &mut Vec<Option<Mat4>>,
        locals: &[(Vec3, Quat)],
    ) -> Mat4 {
        if let Some(m) = world[idx] {
            return m;
        }
        let (t, q) = locals[idx];
        let local = Mat4::from_translation(t).mul_mat(q.to_mat4());
        let m = match parents[idx] {
            Some(parent) => {
                let pw = compute(parent, parents, world, locals);
                pw.mul_mat(local)
            }
            None => local,
        };
        world[idx] = Some(m);
        m
    }
    let rest_locals: Vec<(Vec3, Quat)> = nodes_json
        .iter()
        .map(|n| (vec3_of(n.get("translation")), quat_of(n.get("rotation"))))
        .collect();
    let mut world: Vec<Option<Mat4>> = vec![None; count];
    let mut rest_world = Vec::with_capacity(count);
    for idx in 0..count {
        rest_world.push(compute(idx, &parents, &mut world, &rest_locals));
    }
    let rests: Vec<JointRest> = (0..count)
        .map(|idx| JointRest {
            local_translation: infos[idx].rest_translation,
            local_rotation: quat_of(nodes_json[idx].get("rotation")),
            world_position: rest_world[idx].translation3(),
            world_rotation: Quat::from_mat4(rest_world[idx]),
        })
        .collect();
    Ok(Carrier {
        doc,
        parents,
        infos,
        rests,
        rest_world,
        name_to_node,
    })
}

impl Carrier {
    /// Posed world matrices with per-node local overrides
    /// (translation and/or rotation) applied over rest.
    fn posed_world(&self, overrides: &HashMap<usize, (Option<Vec3>, Option<Quat>)>) -> Vec<Mat4> {
        let nodes_json = self.doc["nodes"].as_array().expect("nodes");
        let locals: Vec<(Vec3, Quat)> = nodes_json
            .iter()
            .enumerate()
            .map(|(idx, n)| {
                let mut t = vec3_of(n.get("translation"));
                let mut q = quat_of(n.get("rotation"));
                if let Some((ot, oq)) = overrides.get(&idx) {
                    if let Some(v) = ot {
                        t = *v;
                    }
                    if let Some(v) = oq {
                        q = *v;
                    }
                }
                (t, q)
            })
            .collect();
        fn compute(
            idx: usize,
            parents: &[Option<usize>],
            world: &mut Vec<Option<Mat4>>,
            locals: &[(Vec3, Quat)],
        ) -> Mat4 {
            if let Some(m) = world[idx] {
                return m;
            }
            let (t, q) = locals[idx];
            let local = Mat4::from_translation(t).mul_mat(q.to_mat4());
            let m = match parents[idx] {
                Some(parent) => {
                    let pw = compute(parent, parents, world, locals);
                    pw.mul_mat(local)
                }
                None => local,
            };
            world[idx] = Some(m);
            m
        }
        let mut world: Vec<Option<Mat4>> = vec![None; locals.len()];
        (0..locals.len())
            .map(|idx| compute(idx, &self.parents, &mut world, &locals))
            .collect()
    }
}

// ----------------------------------------------------------------
// Clip sampling (clip2 semantics of record, mirrored from the
// admitted harness)

#[derive(Clone)]
struct Key {
    frame: i64,
    interp: String,
    value: Vec<f64>,
    in_tangent: Option<Vec<f64>>,
    out_tangent: Option<Vec<f64>>,
}

struct Channel {
    name: String,
    property: String,
    keys: Vec<Key>,
}

fn slerp(a: [f64; 4], b: [f64; 4], u: f64) -> [f64; 4] {
    let mut dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let mut bb = b;
    if dot < 0.0 {
        dot = -dot;
        for v in bb.iter_mut() {
            *v = -*v;
        }
    }
    let dot = dot.clamp(-1.0, 1.0);
    if dot > 0.9995 {
        let mut out = [0.0; 4];
        for i in 0..4 {
            out[i] = a[i] + (bb[i] - a[i]) * u;
        }
        let n = out.iter().map(|v| v * v).sum::<f64>().sqrt();
        for v in out.iter_mut() {
            *v /= n;
        }
        return out;
    }
    let theta = dot.acos();
    let sin_theta = theta.sin();
    let wa = ((1.0 - u) * theta).sin() / sin_theta;
    let wb = (u * theta).sin() / sin_theta;
    let mut out = [0.0; 4];
    for i in 0..4 {
        out[i] = wa * a[i] + wb * bb[i];
    }
    out
}

fn hermite(p0: f64, m0: f64, p1: f64, m1: f64, delta: f64, u: f64) -> f64 {
    let u2 = u * u;
    let u3 = u2 * u;
    (2.0 * u3 - 3.0 * u2 + 1.0) * p0
        + (u3 - 2.0 * u2 + u) * delta * m0
        + (-2.0 * u3 + 3.0 * u2) * p1
        + (u3 - u2) * delta * m1
}

impl Channel {
    fn sample(&self, t: f64) -> Vec<f64> {
        let keys = &self.keys;
        if t <= keys[0].frame as f64 {
            return keys[0].value.clone();
        }
        let last = &keys[keys.len() - 1];
        if t >= last.frame as f64 {
            return last.value.clone();
        }
        let mut i = 0;
        while i + 1 < keys.len() && (keys[i + 1].frame as f64) <= t {
            i += 1;
        }
        let a = &keys[i];
        let b = &keys[i + 1];
        if (t - a.frame as f64).abs() < f64::EPSILON {
            return a.value.clone();
        }
        let delta = (b.frame - a.frame) as f64;
        let u = (t - a.frame as f64) / delta;
        match a.interp.as_str() {
            "step" => a.value.clone(),
            "cubic" => {
                let n = a.value.len();
                let tang = |k: &Key, out: bool| -> Vec<f64> {
                    let raw = if out { &k.out_tangent } else { &k.in_tangent };
                    match raw {
                        Some(v) if v.len() == n => v.clone(),
                        _ => vec![0.0; n],
                    }
                };
                let m0 = tang(a, true);
                let m1 = tang(b, false);
                let mut out: Vec<f64> = (0..n)
                    .map(|c| hermite(a.value[c], m0[c], b.value[c], m1[c], delta, u))
                    .collect();
                if n == 4 {
                    let norm = out.iter().map(|v| v * v).sum::<f64>().sqrt();
                    if norm > 0.0 {
                        for v in out.iter_mut() {
                            *v /= norm;
                        }
                    }
                }
                out
            }
            _ => {
                if a.value.len() == 4 {
                    let qa: [f64; 4] = a.value.clone().try_into().unwrap();
                    let qb: [f64; 4] = b.value.clone().try_into().unwrap();
                    slerp(qa, qb, u).to_vec()
                } else {
                    a.value
                        .iter()
                        .zip(b.value.iter())
                        .map(|(x, y)| x + (y - x) * u)
                        .collect()
                }
            }
        }
    }
}

fn parse_clip(bytes: &[u8]) -> Result<(Vec<Channel>, i64, i64), String> {
    let doc: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if doc["format"].as_str() != Some("torogao-motion-clip/2") {
        return Err("not a torogao-motion-clip/2 document".into());
    }
    let start = doc["range"]["start"].as_i64().ok_or("range.start")?;
    let end = doc["range"]["end"].as_i64().ok_or("range.end")?;
    let mut channels = Vec::new();
    for c in doc["channels"].as_array().ok_or("channels")? {
        let target = &c["target"];
        if target["kind"].as_str() != Some("joint") {
            continue;
        }
        let mut keys = Vec::new();
        for k in c["keys"].as_array().ok_or("keys")? {
            let tan = |side: &str| -> Option<Vec<f64>> {
                k.get(side)
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
            };
            keys.push(Key {
                frame: k["frame"].as_i64().ok_or("key frame")?,
                interp: k["interp"].as_str().unwrap_or("linear").to_owned(),
                value: k["value"]
                    .as_array()
                    .ok_or("key value")?
                    .iter()
                    .map(|v| v.as_f64().unwrap_or(0.0))
                    .collect(),
                in_tangent: tan("in_tangent"),
                out_tangent: tan("out_tangent"),
            });
        }
        channels.push(Channel {
            name: target["name"].as_str().ok_or("target name")?.to_owned(),
            property: target["property"].as_str().ok_or("property")?.to_owned(),
            keys,
        });
    }
    Ok((channels, start, end))
}

// ----------------------------------------------------------------
// Statistics helpers

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

fn dist_stats(values: &[f64]) -> (f64, f64, f64) {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (
        percentile(&sorted, 50.0),
        percentile(&sorted, 95.0),
        *sorted.last().unwrap_or(&0.0),
    )
}

fn intent_of(out: &[f64; torogao_rig::reaction::CHANNEL_COUNT]) -> f64 {
    let mut intent = 0.0f64;
    for &ci in INTENT_CHANNELS.iter() {
        intent = intent.max(out[ci].abs());
    }
    intent
}

fn fnv(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

// ----------------------------------------------------------------
// One battery run: a clip through the sim, both extractions,
// four engines (full-signal and event-zeroed per variant).

struct RunSeries {
    tip_u_mm: Vec<f64>,
    tip_c_mm: Vec<f64>,
    intent_u: Vec<f64>,
    intent_c: Vec<f64>,
    intent_u_tiponly: Vec<f64>,
    intent_c_tiponly: Vec<f64>,
    region_lag_mm: Vec<Vec<f64>>,
    clip_ticks: usize,
}

fn run_clip(
    carrier: &Carrier,
    decl: &torogao_rig::model::SoftbodyDecl,
    frames: &[Vec<Mat4>],
    fk_frames: &[Vec<Vec<Vec3>>],
    impulse_tick: Option<usize>,
) -> (RunSeries, f64, f64, Vec<f64>) {
    let n_regions = decl.regions.len();
    let rest_fk = fk_tips_of(decl, &carrier.rest_world);
    let mut sim = SoftbodySim::new(decl.clone(), &carrier.infos, &|node| carrier.rests[node]);
    let mut extractor = SignalExtractor::new(&sim);

    // Calibration (post-F2 production shape, the evaluator's
    // own): 240 rest ticks on the run's own sim — the
    // extractor observes every tick and freezes its
    // per-region baselines at the end of the run; each
    // variant's deadband baseline comes from calibrate_rest
    // over its own signals from the same run. (The evidence
    // battery of 2026-11-30 calibrated on a separate sim
    // under pre-F2 extractor semantics; the protocol delta
    // is recorded in FIX-IMPLEMENTATION-RECORD.md.)
    let (baseline_u, baseline_c, region_rest_offset_mm) = {
        let mut sig_u = Vec::new();
        let mut sig_c = Vec::new();
        let mut lag_window: Vec<Vec<f64>> = vec![Vec::new(); n_regions];
        for tick in 0..240 {
            sim.step(&carrier.rest_world);
            extractor.observe(&sim);
            sig_u.push(extractor.extract(&sim, 0.0, false));
            sig_c.push(extractor.extract_with_fk_tips(&sim, 0.0, false, &rest_fk));
            if tick >= 240 - 60 {
                for r in 0..n_regions {
                    let mut lag = 0.0f64;
                    for (sim_tip, fk_tip) in sim.region_tips(r).iter().zip(rest_fk[r].iter()) {
                        lag = lag.max(f64::from((*sim_tip - *fk_tip).length()) * 1000.0);
                    }
                    lag_window[r].push(lag);
                }
            }
        }
        extractor.finish_calibration();
        let offsets = lag_window
            .iter()
            .map(|w| w.iter().copied().fold(0.0f64, f64::max))
            .collect::<Vec<f64>>();
        (
            calibrate_rest(&sig_u).baseline,
            calibrate_rest(&sig_c).baseline,
            offsets,
        )
    };

    let reaction_decl = decl.reaction.as_ref().expect("reaction declared");
    let mut engine_u = ReactionEngine::from_decl(reaction_decl, baseline_u);
    let mut engine_c = ReactionEngine::from_decl(reaction_decl, baseline_c);
    let mut engine_u_t = ReactionEngine::from_decl(reaction_decl, baseline_u);
    let mut engine_c_t = ReactionEngine::from_decl(reaction_decl, baseline_c);

    let spank = decl.profile_index("spank").expect("spank profile declared");
    let clip_ticks = frames.len() * 2;
    let total_ticks = clip_ticks + 600;
    let mut series = RunSeries {
        tip_u_mm: Vec::with_capacity(total_ticks),
        tip_c_mm: Vec::with_capacity(total_ticks),
        intent_u: Vec::with_capacity(total_ticks),
        intent_c: Vec::with_capacity(total_ticks),
        intent_u_tiponly: Vec::with_capacity(total_ticks),
        intent_c_tiponly: Vec::with_capacity(total_ticks),
        region_lag_mm: vec![Vec::with_capacity(total_ticks); n_regions],
        clip_ticks,
    };
    let mut tick = 0usize;
    let mut step = |sim: &mut SoftbodySim, world: &[Mat4], fk: &[Vec<Vec3>], tick: usize| {
        let event = match impulse_tick {
            Some(t) if t == tick => {
                sim.queue_impulse(spank, Vec3::new(0.0, 0.35, 0.94), 2.5);
                2.5
            }
            _ => 0.0,
        };
        sim.step(world);
        let sig_u = extractor.extract(sim, event, false);
        let sig_c = extractor.extract_with_fk_tips(sim, event, false, fk);
        series.tip_u_mm.push(sig_u.tip_disp_m * 1000.0);
        series.tip_c_mm.push(sig_c.tip_disp_m * 1000.0);
        for r in 0..n_regions {
            let mut lag = 0.0f64;
            for (sim_tip, fk_tip) in sim.region_tips(r).iter().zip(fk[r].iter()) {
                lag = lag.max(f64::from((*sim_tip - *fk_tip).length()) * 1000.0);
            }
            series.region_lag_mm[r].push(lag);
        }
        let out_u = engine_u.step(tick, &sig_u);
        let out_c = engine_c.step(tick, &sig_c);
        series.intent_u.push(intent_of(&out_u));
        series.intent_c.push(intent_of(&out_c));
        let mut sig_u_t = sig_u;
        sig_u_t.event_magnitude = 0.0;
        let mut sig_c_t = sig_c;
        sig_c_t.event_magnitude = 0.0;
        let out_u_t = engine_u_t.step(tick, &sig_u_t);
        let out_c_t = engine_c_t.step(tick, &sig_c_t);
        series.intent_u_tiponly.push(intent_of(&out_u_t));
        series.intent_c_tiponly.push(intent_of(&out_c_t));
    };
    for (f, world) in frames.iter().enumerate() {
        for _ in 0..2 {
            step(&mut sim, world, &fk_frames[f], tick);
            tick += 1;
        }
    }
    let last_world = &frames[frames.len() - 1];
    let last_fk = &fk_frames[fk_frames.len() - 1];
    for _ in 0..600 {
        step(&mut sim, last_world, last_fk, tick);
        tick += 1;
    }
    (
        series,
        baseline_u.tip_disp_m,
        baseline_c.tip_disp_m,
        region_rest_offset_mm,
    )
}

fn saturation(series: &[f64], clip_ticks: usize) -> f64 {
    let n = series[..clip_ticks].iter().filter(|&&v| v >= 0.9).count();
    n as f64 / clip_ticks as f64
}

fn run_report(
    name: &str,
    series: &RunSeries,
    baseline_u_m: f64,
    baseline_c_m: f64,
    region_names: &[&str],
    region_rest_offset_mm: &[f64],
) -> serde_json::Value {
    let ct = series.clip_ticks;
    let (lag_p50, lag_p95, lag_max) = dist_stats(&series.tip_c_mm[..ct]);
    let (tipu_p50, tipu_p95, tipu_max) = dist_stats(&series.tip_u_mm[..ct]);
    let mut max_div = 0.0f64;
    let mut max_div_tick = 0usize;
    let mut sum_div = 0.0f64;
    for t in 0..ct {
        let d = (series.intent_u[t] - series.intent_c[t]).abs();
        if d > max_div {
            max_div = d;
            max_div_tick = t;
        }
        sum_div += d;
    }
    let per_region: serde_json::Map<String, serde_json::Value> = region_names
        .iter()
        .enumerate()
        .map(|(r, n)| {
            let (p50, p95, max) = dist_stats(&series.region_lag_mm[r][..ct]);
            (
                n.to_string(),
                serde_json::json!({"lag_p50_mm": p50, "lag_p95_mm": p95, "lag_max_mm": max}),
            )
        })
        .collect();
    serde_json::json!({
        "run": name,
        "clip_ticks": ct,
        "baseline_tip_disp_m": {"uncompensated": baseline_u_m, "compensated": baseline_c_m},
        "region_rest_offset_mm": region_names
            .iter()
            .enumerate()
            .map(|(r, n)| (n.to_string(), serde_json::json!(region_rest_offset_mm[r])))
            .collect::<serde_json::Map<String, serde_json::Value>>(),
        "tip_signal_mm": {
            "uncompensated": {"p50": tipu_p50, "p95": tipu_p95, "max": tipu_max},
            "compensated_lag": {"p50": lag_p50, "p95": lag_p95, "max": lag_max},
        },
        "per_region_lag": per_region,
        "intent_saturation_frac_ge_0.9_clip": {
            "uncompensated": saturation(&series.intent_u, ct),
            "compensated": saturation(&series.intent_c, ct),
            "uncompensated_tiponly": saturation(&series.intent_u_tiponly, ct),
            "compensated_tiponly": saturation(&series.intent_c_tiponly, ct),
        },
        "intent_mean_clip": {
            "uncompensated": series.intent_u[..ct].iter().sum::<f64>() / ct as f64,
            "compensated": series.intent_c[..ct].iter().sum::<f64>() / ct as f64,
        },
        "intent_peak_clip": {
            "uncompensated": series.intent_u[..ct].iter().copied().fold(0.0f64, f64::max),
            "compensated": series.intent_c[..ct].iter().copied().fold(0.0f64, f64::max),
        },
        "divergence": {
            "max_abs_intent_diff": max_div,
            "max_abs_intent_diff_tick": max_div_tick,
            "mean_abs_intent_diff": sum_div / ct as f64,
        },
        "series_clip": {
            "intent_uncompensated": series.intent_u[..ct].to_vec(),
            "intent_compensated": series.intent_c[..ct].to_vec(),
            "intent_uncompensated_tiponly": series.intent_u_tiponly[..ct].to_vec(),
            "intent_compensated_tiponly": series.intent_c_tiponly[..ct].to_vec(),
            "tip_uncompensated_mm": series.tip_u_mm[..ct].to_vec(),
            "tip_compensated_mm": series.tip_c_mm[..ct].to_vec(),
        },
    })
}

/// The spank-visibility control on the REACH+spank run:
/// thresholds stated in the F4 fix design's evidence item 2,
/// made numeric here BEFORE the run is reported: intent
/// margin >= 0.10 over the preceding 60-tick p95; tip-channel
/// margin >= 10 mm over the preceding 60-tick p95.
fn spank_control(series: &RunSeries, impulse_tick: usize) -> serde_json::Value {
    let pre = |v: &[f64]| -> f64 {
        let mut w = v[impulse_tick - 60..impulse_tick].to_vec();
        w.sort_by(|a, b| a.partial_cmp(b).unwrap());
        percentile(&w, 95.0)
    };
    let post = |v: &[f64]| -> f64 {
        v[impulse_tick..impulse_tick + 30]
            .iter()
            .copied()
            .fold(0.0f64, f64::max)
    };
    let eval = |v: &[f64], threshold: f64| -> serde_json::Value {
        let p = pre(v);
        let q = post(v);
        serde_json::json!({
            "pre60_p95": p,
            "post30_peak": q,
            "margin": q - p,
            "threshold": threshold,
            "trips": (q - p) >= threshold,
        })
    };
    serde_json::json!({
        "impulse_tick": impulse_tick,
        "intent_compensated": eval(&series.intent_c, 0.10),
        "intent_uncompensated": eval(&series.intent_u, 0.10),
        "intent_compensated_tiponly": eval(&series.intent_c_tiponly, 0.10),
        "tip_channel_compensated_mm": eval(&series.tip_c_mm, 10.0),
        "tip_channel_uncompensated_mm": eval(&series.tip_u_mm, 10.0),
    })
}

// ----------------------------------------------------------------
// Static-carrier regression: FK tips equal the rest tips, so
// the compensated extraction must reproduce the production
// extraction bit-for-bit, and two engines fed the two streams
// must produce identical outputs (identical FNV hash).

fn static_regression(
    label: &str,
    carrier: &Carrier,
    decl: &torogao_rig::model::SoftbodyDecl,
) -> Result<serde_json::Value, String> {
    let n_regions = decl.regions.len();
    let make_sim = || SoftbodySim::new(decl.clone(), &carrier.infos, &|node| carrier.rests[node]);
    // Production calibration (uncompensated signals), shared
    // by both engines: the comparison is about the signal
    // stream, and the engine is a pure function of it.
    let baseline = {
        let mut sim = make_sim();
        let extractor = SignalExtractor::new(&sim);
        let mut sigs = Vec::new();
        for _ in 0..240 {
            sim.step(&carrier.rest_world);
            sigs.push(extractor.extract(&sim, 0.0, false));
        }
        calibrate_rest(&sigs).baseline
    };
    let reaction_decl = decl
        .reaction
        .as_ref()
        .ok_or("carrier carries no reaction declaration")?;
    let mut engine_u = ReactionEngine::from_decl(reaction_decl, baseline);
    let mut engine_c = ReactionEngine::from_decl(reaction_decl, baseline);
    let spank = decl.profile_index("spank").expect("spank profile declared");

    let mut sim = make_sim();
    let extractor = SignalExtractor::new(&sim);
    // The extractor's rest tips, read from the same unstepped
    // sim the extractor was built on: on a static carrier the
    // posed (FK) tip IS the rest tip, by definition.
    let fk_static: Vec<Vec<Vec3>> = (0..n_regions).map(|r| sim.region_tips(r)).collect();
    // The harness-style FK (posed rest world x end offset),
    // reported as the definitional cross-check.
    let fk_harness = fk_tips_of(decl, &carrier.rest_world);
    let mut fk_max_dev_mm = 0.0f64;
    for r in 0..n_regions {
        for (a, b) in fk_static[r].iter().zip(fk_harness[r].iter()) {
            fk_max_dev_mm = fk_max_dev_mm.max(f64::from((*a - *b).length()) * 1000.0);
        }
    }
    let mut hash_u: u64 = 0xcbf2_9ce4_8422_2325;
    let mut hash_c: u64 = 0xcbf2_9ce4_8422_2325;
    let mut sig_diff_ticks = 0usize;
    let mut first_diff: Option<usize> = None;
    for tick in 0..600usize {
        let event = if tick == 200 {
            sim.queue_impulse(spank, Vec3::new(0.0, 0.35, 0.94), 2.5);
            2.5
        } else {
            0.0
        };
        sim.step(&carrier.rest_world);
        let sig_u: ReactionSignal = extractor.extract(&sim, event, false);
        let sig_c: ReactionSignal = extractor.extract_with_fk_tips(&sim, event, false, &fk_static);
        if sig_u != sig_c {
            sig_diff_ticks += 1;
            if first_diff.is_none() {
                first_diff = Some(tick);
            }
        }
        let out_u = engine_u.step(tick, &sig_u);
        let out_c = engine_c.step(tick, &sig_c);
        for v in out_u.iter() {
            fnv(&mut hash_u, &v.to_bits().to_le_bytes());
        }
        for v in out_c.iter() {
            fnv(&mut hash_c, &v.to_bits().to_le_bytes());
        }
    }
    Ok(serde_json::json!({
        "carrier": label,
        "ticks": 600,
        "impulse_tick": 200,
        "signal_diff_ticks": sig_diff_ticks,
        "first_signal_diff_tick": first_diff,
        "engine_hash_uncompensated": format!("{:016x}", hash_u),
        "engine_hash_compensated": format!("{:016x}", hash_c),
        "engine_hashes_identical": hash_u == hash_c,
        "fk_harness_vs_rest_max_dev_mm": fk_max_dev_mm,
        "pass": sig_diff_ticks == 0 && hash_u == hash_c,
    }))
}

// ----------------------------------------------------------------

fn load_decl(carrier: &Carrier) -> torogao_rig::model::SoftbodyDecl {
    let payload = &carrier.doc["extensions"]["ai.qompass.torogao.softbody"];
    assert!(!payload.is_null(), "GLB carries no softbody declaration");
    let payload_bytes = serde_json::to_vec(payload).expect("re-serialize payload");
    let names = parse_softbody_payload(&payload_bytes).expect("parse declaration");
    resolve_softbody(names, &carrier.infos, &[]).expect("resolve declaration")
}

fn clip_frames(
    carrier: &Carrier,
    decl: &torogao_rig::model::SoftbodyDecl,
    clip_path: &str,
) -> (Vec<Vec<Mat4>>, Vec<Vec<Vec<Vec3>>>) {
    let clip_bytes = std::fs::read(clip_path).expect("read clip");
    let (channels, start, end) = parse_clip(&clip_bytes).expect("parse clip");
    let mut frames = Vec::new();
    let mut fk_frames = Vec::new();
    for f in start..=end {
        let mut overrides: HashMap<usize, (Option<Vec3>, Option<Quat>)> = HashMap::new();
        for ch in &channels {
            let Some(&node) = carrier.name_to_node.get(&ch.name) else {
                panic!("clip joint {} not a carrier node", ch.name);
            };
            let v = ch.sample(f as f64);
            let entry = overrides.entry(node).or_insert((None, None));
            match ch.property.as_str() {
                "translation" => {
                    entry.0 = Some(Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32));
                }
                "rotation" => {
                    entry.1 = Some(Quat {
                        x: v[0] as f32,
                        y: v[1] as f32,
                        z: v[2] as f32,
                        w: v[3] as f32,
                    });
                }
                other => panic!("unexpected joint property {other}"),
            }
        }
        let world = carrier.posed_world(&overrides);
        fk_frames.push(fk_tips_of(decl, &world));
        frames.push(world);
    }
    (frames, fk_frames)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |flag: &str| -> Option<String> {
        args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
    };
    let (
        Some(carrier_path),
        Some(trial_path),
        Some(idle_path),
        Some(reach_path),
        Some(ws_path),
        Some(out_path),
    ) = (
        get("--carrier"),
        get("--trial-carrier"),
        get("--idle"),
        get("--reach"),
        get("--weightshift"),
        get("--out"),
    )
    else {
        eprintln!(
            "usage: f4_clip_battery --carrier FILE --trial-carrier FILE --idle FILE --reach FILE --weightshift FILE --out FILE"
        );
        return ExitCode::FAILURE;
    };

    let carrier =
        load_carrier(&std::fs::read(&carrier_path).expect("read carrier")).expect("load carrier");
    let decl = load_decl(&carrier);
    let region_names: Vec<&str> = decl.regions.iter().map(|r| r.name.as_str()).collect();

    let mut runs = Vec::new();
    let mut spank = None;
    for (name, path, impulse) in [
        ("idle", idle_path.as_str(), None),
        ("reach", reach_path.as_str(), None),
        ("weightshift", ws_path.as_str(), None),
        ("reach_spank", reach_path.as_str(), Some(200usize)),
    ] {
        let (frames, fk_frames) = clip_frames(&carrier, &decl, path);
        let (series, bu, bc, offsets) = run_clip(&carrier, &decl, &frames, &fk_frames, impulse);
        if let Some(t) = impulse {
            spank = Some(spank_control(&series, t));
        }
        runs.push(run_report(name, &series, bu, bc, &region_names, &offsets));
    }

    let trial_carrier = load_carrier(&std::fs::read(&trial_path).expect("read trial carrier"))
        .expect("load trial carrier");
    let trial_decl = load_decl(&trial_carrier);
    let reg_admitted = static_regression("admitted", &carrier, &decl).expect("regression admitted");
    let reg_trial =
        static_regression("trial", &trial_carrier, &trial_decl).expect("regression trial");
    let regression_pass = reg_admitted["pass"].as_bool().unwrap_or(false)
        && reg_trial["pass"].as_bool().unwrap_or(false);

    let doc = serde_json::json!({
        "battery": "f4-transport-compensated-tip-disp",
        "carrier": carrier_path,
        "trial_carrier": trial_path,
        "runs": runs,
        "spank_control": spank,
        "static_regression": [reg_admitted, reg_trial],
        "static_regression_pass": regression_pass,
    });
    std::fs::write(&out_path, serde_json::to_string_pretty(&doc).unwrap()).expect("write out");
    println!(
        "static_regression_pass={} spank={}",
        regression_pass,
        serde_json::to_string(&spank).unwrap()
    );
    if regression_pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
