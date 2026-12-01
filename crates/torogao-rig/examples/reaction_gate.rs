//! Softbody tranche-2 stage T2-C gate driver: the §9.3
//! hybrid reaction engine (library `torogao_rig::reaction`)
//! measured on the §9.3 trial's scenarios and carrier.
//!
//! Positive control FIRST (verifier clause): before the
//! hybrid is measured, this driver runs the library's
//! procedural engine and surface+spine composition as the
//! trial's arms B and C and compares every trajectory hash
//! against the record at the adopted profile (the
//! deadband + decay tau 1.4 s record, file
//! `metrics-tau14.json` in the trial's results directory).
//! Any mismatch aborts the gate with a failure exit — the
//! hybrid numbers are only meaningful on a library that
//! reproduces the record.
//!
//! Record history: the trial-era arm B hashes were
//! superseded 2026-11-30 by the Owner's firmness ruling
//! (the sim's derivation law changed under an unchanged
//! arm B; see EXPECTED_B), exactly as the trial's arm C
//! hashes were superseded at T2-C2. The gating control is
//! the post-firmness arm B set, the tau-corruption
//! sensitivity control, and the F4 extraction no-op gate
//! (compensated vs control extraction, identical hashes).
//!
//! A second control corrupts the profile tau to 2.8 s and
//! requires the scripted hash to CHANGE (hash sensitivity).
//!
//! Usage: reaction_gate --glb FILE --out FILE
//! (the trial carrier is the gate carrier of record: the
//! scenarios are the trial's, and the recorded hashes were
//! measured on it.)

use std::collections::BTreeMap;
use std::process::ExitCode;

use torogao_rig::math::{Mat4, Quat, Vec3};
use torogao_rig::model::ReactionProfile;
use torogao_rig::reaction::{
    CHANNEL_COUNT, CHANNEL_NAMES, INTENT_CHANNELS, ProceduralEngine, ReactionEngine,
    ReactionSignal, RestBaseline, SignalExtractor, SpineClip, SurfaceEngine, calibrate_rest,
    rest_max_abs_output, surface_rest_max_abs_output,
};
use torogao_rig::softbody::{
    JointRest, NodeInfo, SoftbodySim, parse_softbody_payload, resolve_softbody,
};

const VISIBLE_THRESHOLD: f64 = 0.02;
const RECOVERY_RMS: f64 = 0.02;
const RECOVERY_SUSTAIN_TICKS: usize = 30;

/// Arm B trajectory hashes per scenario, plus the probe —
/// the GATING positive control. The supersession chain
/// (both steps Owner-ruled 2026-11-30, attribution
/// measured at each step, per the arm-C precedent at
/// T2-C2):
///
/// 1. TRIAL_B (the trial record at tau 1.4) was superseded
///    by the firmness ruling: the widened stiffness factor
///    (0.5 + 1.0 * f) changed the SIM's derivation law, so
///    the substrate signals on this carrier (breast
///    firmness 0.55, belly 0.45) changed under an unchanged
///    arm B. Measured: the gate passes at the F2 commit
///    (3e19703, pre-firmness) against TRIAL_B.
/// 2. The post-firmness set at the historical 0.06 tip
///    full scale (recorded in the fix record, not gated)
///    was superseded by the F4 adoption ruling: the tip
///    full scale moved to TIP_FULL_SCALE_M (0.087), which
///    binds in these scenarios. The F4 signal change
///    itself is a proven no-op here (the
///    f4_extraction_noop gate below); only the scale
///    moved these hashes.
/// 3. The post-F4 set was superseded by the
///    single-channel cure (Owner ruling 2026-11-30;
///    the fix record's re-issue): the drag derivation
///    in `derive_region_params` lost its firmness term
///    (+ 0.05 * firmness), so firmness acts through
///    the stiffness channel alone and the substrate
///    signals changed under an unchanged arm B.
const EXPECTED_B: [(&str, &str); 4] = [
    ("scripted_spank", "eb8880782e50292c"),
    ("sustained", "03fe637fe32b9fb5"),
    ("unscripted", "df5793821189b3a9"),
    ("low_magnitude_probe", "f4f45a0807bd5461"),
];

/// The trial record at tau 1.4 (metrics-tau14.json),
/// superseded 2026-11-30 (see EXPECTED_B). Recorded, not
/// gated.
const TRIAL_B: [(&str, &str); 4] = [
    ("scripted_spank", "2c87cb819fefd912"),
    ("sustained", "abff6b1c47cde856"),
    ("unscripted", "7dbc0786af7c1b1b"),
    ("low_magnitude_probe", "75b100a8aae5af54"),
];
const EXPECTED_C: [(&str, &str); 3] = [
    ("scripted_spank", "76884e0745f026b6"),
    ("sustained", "5be69ee2e3d1bf8f"),
    ("unscripted", "92eff97e3a8473ca"),
];

/// The trial's alternate-girl profile (differentiation).
fn alt_profile() -> ReactionProfile {
    ReactionProfile {
        sensitivity: 0.62,
        event_gain: 0.38,
        decay_tau_s: 1.4,
        face_gain: 0.7,
        body_gain: 0.82,
        tremor_scale: 1.35,
        arch_gain: 0.8,
        recoil_gain: 0.9,
        material_gain: 0.55,
    }
}

struct Carrier {
    decl: torogao_rig::model::SoftbodyDecl,
    infos: Vec<NodeInfo>,
    rests: Vec<JointRest>,
    rest_world: Vec<Mat4>,
    tiers: Vec<f64>,
    recoil_gain: f64,
    profile: ReactionProfile,
}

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

fn load_carrier(bytes: &[u8]) -> Result<Carrier, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("not a GLB".to_owned());
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc: serde_json::Value =
        serde_json::from_slice(&bytes[20..20 + json_len]).map_err(|e| format!("GLB JSON: {e}"))?;
    let nodes_json = doc["nodes"].as_array().ok_or("nodes array")?;
    let count = nodes_json.len();
    let mut parents: Vec<Option<usize>> = vec![None; count];
    for (idx, node) in nodes_json.iter().enumerate() {
        if let Some(children) = node.get("children").and_then(|c| c.as_array()) {
            for child in children {
                parents[child.as_u64().ok_or("child index")? as usize] = Some(idx);
            }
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
    let mut world: Vec<Option<Mat4>> = vec![None; count];
    fn compute(
        idx: usize,
        nodes_json: &[serde_json::Value],
        parents: &[Option<usize>],
        world: &mut Vec<Option<Mat4>>,
    ) -> Mat4 {
        if let Some(m) = world[idx] {
            return m;
        }
        let node = &nodes_json[idx];
        let local = Mat4::from_translation(vec3_of(node.get("translation")))
            .mul_mat(quat_of(node.get("rotation")).to_mat4());
        let m = match parents[idx] {
            Some(parent) => compute(parent, nodes_json, parents, world).mul_mat(local),
            None => local,
        };
        world[idx] = Some(m);
        m
    }
    let mut rest_world: Vec<Mat4> = Vec::with_capacity(count);
    for idx in 0..count {
        rest_world.push(compute(idx, nodes_json, &parents, &mut world));
    }
    let rests: Vec<JointRest> = (0..count)
        .map(|idx| JointRest {
            local_translation: infos[idx].rest_translation,
            local_rotation: quat_of(nodes_json[idx].get("rotation")),
            world_position: rest_world[idx].translation3(),
            world_rotation: Quat::from_mat4(rest_world[idx]),
        })
        .collect();
    let payload = &doc["extensions"]["ai.qompass.torogao.softbody"];
    if payload.is_null() {
        return Err("GLB carries no softbody extension".to_owned());
    }
    let payload_bytes = serde_json::to_vec(payload).map_err(|e| format!("payload: {e}"))?;
    let names = parse_softbody_payload(&payload_bytes).map_err(|e| format!("parse: {e}"))?;
    let decl = resolve_softbody(names, &infos, &[]).map_err(|e| format!("resolve: {e}"))?;
    let reaction = decl.reaction.clone().ok_or("no reaction block")?;
    Ok(Carrier {
        decl,
        infos,
        rests,
        rest_world,
        tiers: reaction.tiers.iter().map(|&t| f64::from(t)).collect(),
        recoil_gain: f64::from(reaction.recoil_gain),
        profile: reaction.profile,
    })
}

struct Scenario {
    name: &'static str,
    ticks: usize,
    events: Vec<(usize, f64)>,
    signals: Vec<ReactionSignal>,
}

fn run_substrate(
    carrier: &Carrier,
    name: &'static str,
    ticks: usize,
    garment_at: &[(usize, &'static str)],
    events: &[(usize, f64)],
    contact_window: Option<(usize, usize)>,
    use_fk: bool,
) -> Scenario {
    let decl = &carrier.decl;
    let mut sim = SoftbodySim::new(decl.clone(), &carrier.infos, &|node| carrier.rests[node]);
    let mut extractor = SignalExtractor::new(&sim);
    // F4 production extraction (transport-compensated).
    // Every scenario here steps the sim at the rest world,
    // so the FK tips are the construction-time rest tips
    // exactly — the compensated and rest-relative signals
    // are bit-identical on this static carrier, which is
    // the F4 no-op property the T2-C2 control gates on.
    let rest_fk: Vec<Vec<torogao_rig::math::Vec3>> = (0..decl.regions.len())
        .map(|r| sim.region_tips(r))
        .collect();
    let spank = decl.profile_index("spank").expect("spank profile declared");
    let direction = Vec3::new(0.0, 0.35, 0.94);
    let mut signals = Vec::with_capacity(ticks);
    for tick in 0..ticks {
        for &(at, garment_name) in garment_at {
            if at == tick {
                let idx = decl
                    .garments
                    .iter()
                    .position(|g| g.name == garment_name)
                    .expect("garment declared");
                sim.set_garment(Some(idx));
                // The trial driver's garment amplitude table
                // (f64 literals: leather_pants 0.35, else 1.0).
                // The declaration carries the same value as
                // f32; widened, it differs by ~6e-9 — enough to
                // break byte-hash reproduction after hundreds
                // of ticks, which is why the gate uses the
                // trial's table. The library's declaration-
                // faithful reader is `garment_amplitude_of`.
                extractor.set_garment_amplitude(match garment_name {
                    "leather_pants" => 0.35,
                    _ => 1.0,
                });
            }
        }
        let mut event_magnitude = 0.0f64;
        for &(at, magnitude) in events {
            if at == tick {
                sim.queue_impulse(spank, direction, magnitude as f32);
                event_magnitude = magnitude;
            }
        }
        sim.step(&carrier.rest_world);
        let in_window = contact_window.is_some_and(|(a, b)| tick >= a && tick < b);
        signals.push(if use_fk {
            extractor.extract_with_fk_tips(&sim, event_magnitude, in_window, &rest_fk)
        } else {
            extractor.extract(&sim, event_magnitude, in_window)
        });
    }
    Scenario {
        name,
        ticks,
        events: events.to_vec(),
        signals,
    }
}

fn build_scenarios(carrier: &Carrier, use_fk: bool) -> Vec<Scenario> {
    vec![
        run_substrate(
            carrier,
            "scripted_spank",
            540,
            &[(0, "nude"), (180, "skirt_loose"), (360, "leather_pants")],
            &[(20, 2.5), (200, 2.5), (380, 2.5)],
            None,
            use_fk,
        ),
        run_substrate(
            carrier,
            "unscripted",
            360,
            &[(0, "skirt_loose")],
            &[(173, 3.7)],
            None,
            use_fk,
        ),
        run_substrate(
            carrier,
            "sustained",
            780,
            &[(0, "nude"), (260, "skirt_loose"), (520, "leather_pants")],
            &[
                (60, 0.8),
                (105, 1.2),
                (150, 1.6),
                (195, 2.0),
                (240, 2.4),
                (285, 2.8),
                (330, 3.2),
                (375, 2.8),
                (420, 2.4),
                (465, 2.0),
                (510, 1.6),
                (555, 1.2),
            ],
            Some((120, 600)),
            use_fk,
        ),
    ]
}

fn fnv_hash(trajectory: &[[f64; CHANNEL_COUNT]]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for frame in trajectory {
        for value in frame {
            for byte in value.to_bits().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    format!("{hash:016x}")
}

fn serialize(trajectory: &[[f64; CHANNEL_COUNT]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(trajectory.len() * CHANNEL_COUNT * 8);
    for frame in trajectory {
        for value in frame {
            bytes.extend_from_slice(&value.to_bits().to_le_bytes());
        }
    }
    bytes
}

fn latency(
    trajectory: &[[f64; CHANNEL_COUNT]],
    events: &[(usize, f64)],
    channels: &[usize],
) -> Vec<Option<usize>> {
    events
        .iter()
        .map(|&(event_tick, _)| {
            if event_tick == 0 || event_tick >= trajectory.len() {
                return None;
            }
            let baseline = trajectory[event_tick - 1];
            (event_tick..(event_tick + 180).min(trajectory.len())).find(|&tick| {
                channels
                    .iter()
                    .any(|&ch| (trajectory[tick][ch] - baseline[ch]).abs() > VISIBLE_THRESHOLD)
            })
        })
        .collect()
}

fn coverage(trajectory: &[[f64; CHANNEL_COUNT]], channels: &[usize]) -> usize {
    channels
        .iter()
        .filter(|&&ch| {
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for frame in trajectory {
                lo = lo.min(frame[ch]);
                hi = hi.max(frame[ch]);
            }
            hi - lo > 0.01
        })
        .count()
}

fn dark_channels(trajectory: &[[f64; CHANNEL_COUNT]]) -> Vec<&'static str> {
    (0..CHANNEL_COUNT)
        .filter(|&ch| {
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for frame in trajectory {
                lo = lo.min(frame[ch]);
                hi = hi.max(frame[ch]);
            }
            hi - lo <= 0.01
        })
        .map(|ch| CHANNEL_NAMES[ch])
        .collect()
}

fn recovery_ticks(trajectory: &[[f64; CHANNEL_COUNT]], last_event: usize) -> Option<usize> {
    let mut run = 0usize;
    for (offset, frame) in trajectory[last_event..].iter().enumerate() {
        let tick = last_event + offset;
        let rms = (frame.iter().map(|v| v * v).sum::<f64>() / CHANNEL_COUNT as f64).sqrt();
        if rms < RECOVERY_RMS {
            run += 1;
            if run >= RECOVERY_SUSTAIN_TICKS {
                return Some(tick + 1 - RECOVERY_SUSTAIN_TICKS - last_event);
            }
        } else {
            run = 0;
        }
    }
    None
}

/// The final below-band run in the tail: (start offset,
/// length). The Addendum-2 margin measure: a recovery needs
/// the run to start by `tail - 30`.
fn final_below_band_run(trajectory: &[[f64; CHANNEL_COUNT]], last_event: usize) -> (usize, usize) {
    let mut run_start = trajectory.len() - last_event;
    let mut run_len = 0usize;
    for (offset, frame) in trajectory[last_event..].iter().enumerate() {
        let rms = (frame.iter().map(|v| v * v).sum::<f64>() / CHANNEL_COUNT as f64).sqrt();
        if rms < RECOVERY_RMS {
            if run_len == 0 {
                run_start = offset;
            }
            run_len += 1;
        } else {
            run_len = 0;
            run_start = trajectory.len() - last_event;
        }
    }
    (run_start, run_len)
}

fn median(values: &[Option<usize>]) -> Option<f64> {
    let mut present: Vec<usize> = values.iter().filter_map(|v| *v).collect();
    if present.is_empty() {
        return None;
    }
    present.sort_unstable();
    let mid = present.len() / 2;
    if present.len() % 2 == 1 {
        Some(present[mid] as f64)
    } else {
        Some((present[mid - 1] + present[mid]) as f64 / 2.0)
    }
}

fn final_rms(trajectory: &[[f64; CHANNEL_COUNT]]) -> f64 {
    let frame = trajectory.last().copied().unwrap_or([0.0; CHANNEL_COUNT]);
    (frame.iter().map(|v| v * v).sum::<f64>() / CHANNEL_COUNT as f64).sqrt()
}

fn run_arm_b(
    scenario: &Scenario,
    tiers: &[f64],
    rest: RestBaseline,
    profile: &ReactionProfile,
) -> Vec<[f64; CHANNEL_COUNT]> {
    let mut engine = ProceduralEngine::new(tiers, rest);
    scenario
        .signals
        .iter()
        .enumerate()
        .map(|(tick, sig)| engine.step(tick, sig, profile))
        .collect()
}

fn schedule_arm_c_spine(engine_spine: &mut torogao_rig::reaction::Spine, scenario: &Scenario) {
    match scenario.name {
        "scripted_spank" => {
            for &(t, _) in &scenario.events {
                engine_spine.schedule(SpineClip::flinch(t + 2));
            }
        }
        "sustained" => {
            engine_spine.schedule(SpineClip::arc(90, 240, 0.7));
            engine_spine.schedule(SpineClip::arc(330, 180, 1.0));
            engine_spine.schedule(SpineClip::arc(540, 180, 0.35));
        }
        _ => {}
    }
}

fn run_arm_c(
    scenario: &Scenario,
    recoil_gain: f64,
    rest: RestBaseline,
    profile: &ReactionProfile,
) -> Vec<[f64; CHANNEL_COUNT]> {
    let mut surface = SurfaceEngine::new(recoil_gain, rest);
    let mut spine = torogao_rig::reaction::Spine::new();
    schedule_arm_c_spine(&mut spine, scenario);
    scenario
        .signals
        .iter()
        .enumerate()
        .map(|(tick, sig)| {
            let surf = surface.step(tick, sig, profile);
            let (spine_frame, _) = spine.sample(tick);
            let mut out = [0.0f64; CHANNEL_COUNT];
            for ch in 0..CHANNEL_COUNT {
                out[ch] = (surf[ch] + spine_frame[ch]).clamp(0.0, 1.0);
            }
            out
        })
        .collect()
}

fn run_hybrid(
    scenario: &Scenario,
    carrier: &Carrier,
    rest: RestBaseline,
    profile: &ReactionProfile,
) -> Vec<[f64; CHANNEL_COUNT]> {
    let mut engine =
        ReactionEngine::with_profile(&carrier.tiers, carrier.recoil_gain, rest, *profile);
    schedule_arm_c_spine(engine.spine_mut(), scenario);
    scenario
        .signals
        .iter()
        .enumerate()
        .map(|(tick, sig)| engine.step(tick, sig))
        .collect()
}

fn arm_metrics(
    scenario: &Scenario,
    trajectory: &[[f64; CHANNEL_COUNT]],
    twin_identical: bool,
) -> serde_json::Value {
    let all_channels: Vec<usize> = (0..CHANNEL_COUNT).collect();
    let lat = latency(trajectory, &scenario.events, &all_channels);
    let lat_rel: Vec<Option<usize>> = lat
        .iter()
        .zip(scenario.events.iter())
        .map(|(found, (event_tick, _))| found.map(|tick| tick - event_tick))
        .collect();
    let intent_lat = latency(trajectory, &scenario.events, &INTENT_CHANNELS);
    let intent_rel: Vec<Option<usize>> = intent_lat
        .iter()
        .zip(scenario.events.iter())
        .map(|(found, (event_tick, _))| found.map(|tick| tick - event_tick))
        .collect();
    let last_event = scenario.events.last().map(|e| e.0).unwrap_or(0);
    let (run_start, run_len) = final_below_band_run(trajectory, last_event);
    let tail = trajectory.len() - last_event;
    serde_json::json!({
        "twin_run_identical": twin_identical,
        "trajectory_hash": fnv_hash(trajectory),
        "latency_ticks_median": median(&lat_rel),
        "latency_ticks_per_event": lat_rel,
        "intent_latency_ticks_median": median(&intent_rel),
        "intent_latency_ticks_per_event": intent_rel,
        "coverage_channels": coverage(trajectory, &all_channels),
        "coverage_total": CHANNEL_COUNT,
        "intent_coverage_channels": coverage(trajectory, &INTENT_CHANNELS),
        "intent_coverage_total": INTENT_CHANNELS.len(),
        "dark_channels": dark_channels(trajectory),
        "recovery_ticks_after_last_event": recovery_ticks(trajectory, last_event),
        "tail_ticks_after_last_event": tail,
        "final_below_band_run_start_offset": run_start,
        "final_below_band_run_len": run_len,
        "recovery_margin_ticks": (tail as i64 - 30) - run_start as i64,
        "final_frame_rms": final_rms(trajectory),
    })
}

fn differentiation(
    base: &[[f64; CHANNEL_COUNT]],
    alt: &[[f64; CHANNEL_COUNT]],
) -> serde_json::Value {
    let mut changed = 0usize;
    let mut intent_sq = 0.0f64;
    let mut intent_n = 0usize;
    let mut per_channel = BTreeMap::new();
    for ch in 0..CHANNEL_COUNT {
        let mut sq = 0.0f64;
        for (a, b) in base.iter().zip(alt.iter()) {
            sq += (a[ch] - b[ch]) * (a[ch] - b[ch]);
        }
        let rms = (sq / base.len() as f64).sqrt();
        if rms > 0.001 {
            changed += 1;
        }
        if INTENT_CHANNELS.contains(&ch) {
            intent_sq += sq;
            intent_n += base.len();
        }
        per_channel.insert(CHANNEL_NAMES[ch].to_owned(), rms);
    }
    serde_json::json!({
        "channels_changed_rms_gt_0.001": changed,
        "intent_channel_rms_diff": (intent_sq / intent_n as f64).sqrt(),
        "per_channel_rms_diff": per_channel,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut glb_path: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--glb" => {
                i += 1;
                glb_path = args.get(i).cloned();
            }
            "--out" => {
                i += 1;
                out_path = args.get(i).cloned();
            }
            _ => {}
        }
        i += 1;
    }
    let (Some(glb_path), Some(out_path)) = (glb_path, out_path) else {
        eprintln!("usage: reaction_gate --glb FILE --out FILE");
        return ExitCode::FAILURE;
    };
    let bytes = match std::fs::read(&glb_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {glb_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let carrier = match load_carrier(&bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("carrier: {e}");
            return ExitCode::FAILURE;
        }
    };
    let primary = carrier.profile;
    let scenarios = build_scenarios(&carrier, true);
    // Rest calibration: 240 ticks, no events (the trial's).
    let rest_run = run_substrate(&carrier, "rest_calibration", 240, &[], &[], None, true);
    let calibration = calibrate_rest(&rest_run.signals);
    let baseline = calibration.baseline;
    let settled = &rest_run.signals[240 - 60..];
    let rest_max = rest_max_abs_output(baseline, settled, &carrier.tiers, &primary);
    let surface_rest_max =
        surface_rest_max_abs_output(baseline, settled, carrier.recoil_gain, &primary);
    // F2 extractor lifecycle on this carrier (2026-11-30):
    // a fresh sim + extractor run the observe/finish
    // lifecycle over the same 240-tick no-event rest run the
    // deadband calibration uses, then extraction over 60
    // further rest ticks must report no measured contact —
    // the calibrated contact test is silent at rest. (The
    // scenario substrates above keep their own extractors;
    // this block changes no gated signal.)
    let extractor_block = {
        let mut sim = SoftbodySim::new(carrier.decl.clone(), &carrier.infos, &|node| {
            carrier.rests[node]
        });
        let mut extractor = SignalExtractor::new(&sim);
        for _ in 0..240 {
            sim.step(&carrier.rest_world);
            extractor.observe(&sim);
        }
        extractor.finish_calibration();
        let frozen = extractor.calibration().expect("extractor calibrated");
        let mut rest_contact_seen = false;
        for _ in 0..60 {
            sim.step(&carrier.rest_world);
            rest_contact_seen |= extractor.extract(&sim, 0.0, false).contact_state;
        }
        serde_json::json!({
            "calibrated": !extractor.calibrating(),
            "regions": frozen.regions.iter().map(|b| serde_json::json!({
                "contact_factor": b.contact_factor,
                "press_depth_m": b.press_depth_m,
                "seat_depth_m": b.seat_depth_m,
            })).collect::<Vec<_>>(),
            "rest_contact_state_seen_after_calibration": rest_contact_seen,
        })
    };
    // Probe scenario (arm B + hybrid): 1.0 m/s at tick 60.
    let probe = run_substrate(
        &carrier,
        "low_magnitude_probe",
        240,
        &[(0, "skirt_loose")],
        &[(60, 1.0)],
        None,
        true,
    );

    // F4 no-op gate (2026-11-30): the same substrates built
    // with the rest-relative CONTROL extraction must produce
    // identical arm B hashes — on this static carrier the
    // compensated production extraction is a bit-exact
    // no-op, gated here so it can never silently stop
    // being one.
    let control_scenarios = build_scenarios(&carrier, false);
    let control_probe = run_substrate(
        &carrier,
        "low_magnitude_probe",
        240,
        &[(0, "skirt_loose")],
        &[(60, 1.0)],
        None,
        false,
    );
    let mut f4_noop: BTreeMap<&str, bool> = BTreeMap::new();
    let mut f4_noop_ok = true;
    for (compensated, control) in scenarios.iter().chain(std::iter::once(&probe)).zip(
        control_scenarios
            .iter()
            .chain(std::iter::once(&control_probe)),
    ) {
        let h_comp = fnv_hash(&run_arm_b(compensated, &carrier.tiers, baseline, &primary));
        let h_ctrl = fnv_hash(&run_arm_b(control, &carrier.tiers, baseline, &primary));
        let identical = h_comp == h_ctrl;
        f4_noop_ok &= identical;
        f4_noop.insert(compensated.name, identical);
    }

    // ---- Positive control: reproduce the record. ----
    let mut control_b: BTreeMap<&str, serde_json::Value> = BTreeMap::new();
    let mut control_ok = true;
    for scenario in scenarios.iter().chain(std::iter::once(&probe)) {
        let traj = run_arm_b(scenario, &carrier.tiers, baseline, &primary);
        let hash = fnv_hash(&traj);
        let expected = EXPECTED_B
            .iter()
            .find(|(n, _)| *n == scenario.name)
            .map(|(_, h)| *h)
            .unwrap_or("");
        let matched = hash == expected;
        control_ok &= matched;
        control_b.insert(
            scenario.name,
            serde_json::json!({"hash": hash, "expected": expected, "matched": matched}),
        );
    }
    // T2-C2: the trial's arm-C hashes are SUPERSEDED, not a
    // control — the cure deliberately changes the surface
    // layer's conditioning (shared deadband + profile tau),
    // so arm C composed from the cured surface cannot and
    // must not reproduce them. They are recorded beside the
    // new hashes for the record; the gating positive control
    // is arm B alone (its arithmetic is untouched).
    let mut control_c: BTreeMap<&str, serde_json::Value> = BTreeMap::new();
    for scenario in &scenarios {
        let traj = run_arm_c(scenario, carrier.recoil_gain, baseline, &primary);
        let hash = fnv_hash(&traj);
        let expected = EXPECTED_C
            .iter()
            .find(|(n, _)| *n == scenario.name)
            .map(|(_, h)| *h)
            .unwrap_or("");
        let matched = hash == expected;
        control_c.insert(
            scenario.name,
            serde_json::json!({"hash": hash, "trial_expected_superseded": expected, "matched_trial": matched}),
        );
    }
    // Sensitivity control: tau corrupted to 2.8 must change
    // the scripted arm-B hash (the hash is not vacuous).
    let mut corrupted = primary;
    corrupted.decay_tau_s = 2.8;
    let corrupted_hash = fnv_hash(&run_arm_b(
        &scenarios[0],
        &carrier.tiers,
        baseline,
        &corrupted,
    ));
    let sensitivity_tripped = corrupted_hash != EXPECTED_B[0].1;
    control_ok &= sensitivity_tripped;
    control_ok &= f4_noop_ok;

    let mut report = serde_json::json!({
        "carrier": glb_path,
        "stage": "F4 adoption + firmness supersession (2026-11-30): compensated production extraction, post-firmness arm B control",
        "f4_extraction_noop": {
            "arm_b_hash_identical_per_scenario": f4_noop,
            "all_identical": f4_noop_ok,
        },
        "trial_arm_b_superseded_by_firmness_ruling_20261130": TRIAL_B
            .iter()
            .map(|(n, h)| (n.to_string(), serde_json::json!(h)))
            .collect::<serde_json::Map<String, serde_json::Value>>(),
        "positive_control_trial_reproduction": {
            "arm_b": control_b,
            "arm_c": control_c,
            "tau_corruption_sensitivity_tripped": sensitivity_tripped,
            "all_matched": control_ok,
        },
        "extractor_calibration_f2": extractor_block,
        "rest_baseline": {
            "calibration_ticks": 240,
            "settled_window_ticks": 60,
            "tip_disp_m": {
                "settled_mean": calibration.tip_settled_mean_m,
                "settled_max_deadband": baseline.tip_disp_m,
            },
            "dent_weight": {
                "settled_mean": calibration.dent_settled_mean,
                "settled_max_deadband": baseline.dent_weight,
            },
            "contact_state_seen_in_settled_window": calibration.contact_seen_in_settled,
            "arm_b_max_abs_output_at_rest": rest_max,
            "surface_max_abs_output_at_rest": surface_rest_max,
        },
        "profile_primary": {
            "sensitivity": primary.sensitivity,
            "event_gain": primary.event_gain,
            "decay_tau_s": primary.decay_tau_s,
            "face_gain": primary.face_gain,
            "body_gain": primary.body_gain,
            "tremor_scale": primary.tremor_scale,
            "arch_gain": primary.arch_gain,
            "recoil_gain": primary.recoil_gain,
            "material_gain": primary.material_gain,
        },
        "scenarios": {},
    });

    for scenario in scenarios.iter().chain(std::iter::once(&probe)) {
        let traj_h = run_hybrid(scenario, &carrier, baseline, &primary);
        let traj_h_twin = run_hybrid(scenario, &carrier, baseline, &primary);
        let traj_b = run_arm_b(scenario, &carrier.tiers, baseline, &primary);
        let mut entry = serde_json::json!({
            "ticks": scenario.ticks,
            "events": scenario.events,
            "hybrid": arm_metrics(scenario, &traj_h, serialize(&traj_h) == serialize(&traj_h_twin)),
            "arm_b_control": arm_metrics(scenario, &traj_b, true),
        });
        if scenario.name == "scripted_spank" {
            let alt_h = run_hybrid(scenario, &carrier, baseline, &alt_profile());
            let alt_b = run_arm_b(scenario, &carrier.tiers, baseline, &alt_profile());
            entry["differentiation_alt_profile"] = serde_json::json!({
                "hybrid": differentiation(&traj_h, &alt_h),
                "arm_b_procedural_first": differentiation(&traj_b, &alt_b),
            });
        }
        report["scenarios"][scenario.name] = entry;
    }

    let text = serde_json::to_string_pretty(&report).expect("serialize report");
    if let Err(e) = std::fs::write(&out_path, text) {
        eprintln!("write {out_path}: {e}");
        return ExitCode::FAILURE;
    }
    println!("wrote {out_path}");
    if !control_ok {
        eprintln!("POSITIVE CONTROL FAILED: library does not reproduce the trial record");
        return ExitCode::FAILURE;
    }
    if rest_max != 0.0 {
        eprintln!("REST CERTIFICATION FAILED: max-abs output at rest = {rest_max}");
        return ExitCode::FAILURE;
    }
    if surface_rest_max != 0.0 {
        eprintln!(
            "SURFACE REST CERTIFICATION FAILED: surface max-abs at rest = {surface_rest_max}"
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
