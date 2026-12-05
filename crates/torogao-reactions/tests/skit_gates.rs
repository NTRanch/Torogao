//! The faithful-adaptation gate battery for game #17's skit
//! blink / lip-sync mechanism (DESIGN.md §6, as corrected by the
//! implementation lane's source readings — see `skit.rs` module
//! docs for the settled O1/O2 answers and the corrected lip-draw
//! and step-timing rules).
//!
//! Verifier discipline: every gate ships its positive control (a
//! planted mutant the same assertions must catch) in the same
//! session. A gate whose control did not trip is UNVERIFIED, not
//! PASS. Gate status of record is kept in game #17's RECORD.md
//! §13 addendum.

use sha2::{Digest, Sha256};
use torogao_reactions::SeededRng;
use torogao_reactions::fixtures;
use torogao_reactions::skit::{
    PoseData, SKIT_PRNG_ID, SkitParams, SkitSequence, bake, draw_wait, generate, generate_with_rng,
};

fn fixture_seed() -> u64 {
    fixtures::apocalypse_skit_take().stochastic.seed
}

fn rle(seq: &[i64]) -> Vec<(i64, u64)> {
    let mut out: Vec<(i64, u64)> = Vec::new();
    for &v in seq {
        match out.last_mut() {
            Some((last, n)) if *last == v => *n += 1,
            _ => out.push((v, 1)),
        }
    }
    out
}

/// The G2 pattern check, written against an explicit expected
/// step length so the mutant control can generate with one
/// `blink_frame` and be judged against the faithful 4.
fn check_blink_pattern(
    gen_params: &SkitParams,
    expected_blink_frame: u64,
    pose: &PoseData,
    seed: u64,
    frames: u64,
) -> Result<(usize, usize), String> {
    let seq = generate(gen_params, pose, seed, frames, &[]);
    let ids = pose.blink_ids.as_ref().expect("blink pose");
    let runs = rle(&seq.eye);
    let base = pose.base_id;
    let bf = expected_blink_frame;
    let mut idx = 0usize;
    let mut sequences = 0usize;
    let mut gaps = 0usize;
    while idx < runs.len() {
        let (value, len) = runs[idx];
        if value == base {
            // A base run followed by a blink run is complete:
            // its length is one drawn wait.
            if idx + 1 < runs.len() {
                if !(u64::from(gen_params.min_frame) <= len
                    && len < u64::from(gen_params.max_frame))
                {
                    return Err(format!("base gap of {len} frames is not a drawn wait"));
                }
                gaps += 1;
            }
            idx += 1;
        } else {
            // One blink sequence: ids in list order, first id held
            // 2*bf, later ids bf each, total span bf*len + bf.
            let start = idx;
            let mut j = 0usize;
            while idx < runs.len() && runs[idx].0 != base {
                if j >= ids.len() || runs[idx].0 != ids[j] {
                    return Err(format!("blink id out of order at step {j}"));
                }
                j += 1;
                idx += 1;
            }
            if idx < runs.len() {
                // Complete sequence (a base run follows).
                if j != ids.len() {
                    return Err(format!("sequence showed {j} of {} ids", ids.len()));
                }
                let mut span = 0u64;
                for (k, run) in runs[start..idx].iter().enumerate() {
                    let want = if k == 0 { 2 * bf } else { bf };
                    if run.1 != want {
                        return Err(format!("step {k} held {} frames, expected {want}", run.1));
                    }
                    span += run.1;
                }
                if span != bf * ids.len() as u64 + bf {
                    return Err(format!(
                        "sequence span {span} != {}",
                        bf * ids.len() as u64 + bf
                    ));
                }
                sequences += 1;
            }
        }
    }
    Ok((sequences, gaps))
}

/// G1 — distribution envelope: 100,000 wait draws with the
/// fixture seed stay inside [20, 240), attain both ends of the
/// attainable range, and are statistically uniform (mean within
/// 3σ of 129.5; chi-square over 22 ten-frame bins below the 0.1%
/// critical value 46.80 at df 21).
/// Controls: a `max_frame` 241 mutant must produce a draw of 240
/// (the faithful range assertion trips on it); a triangular-draw
/// mutant must blow the chi-square bound.
#[test]
fn g1_wait_distribution_envelope() {
    let params = SkitParams::measured();
    let seed = fixture_seed();
    let n = 100_000u64;
    let mut rng = SeededRng::new(seed);
    let mut bins = [0u64; 22];
    let (mut min, mut max, mut sum) = (u32::MAX, 0u32, 0u64);
    for _ in 0..n {
        let w = draw_wait(&mut rng, &params);
        assert!(
            (params.min_frame..params.max_frame).contains(&w),
            "draw {w} outside [{}, {})",
            params.min_frame,
            params.max_frame
        );
        min = min.min(w);
        max = max.max(w);
        sum += u64::from(w);
        bins[((w - params.min_frame) / 10) as usize] += 1;
    }
    assert_eq!(min, 20, "the minimum wait is attainable");
    assert_eq!(max, 239, "the maximum wait is max_frame - 1");
    let mean = sum as f64 / n as f64;
    assert!(
        (mean - 129.5).abs() <= 0.61,
        "mean {mean} outside 129.5 ± 3σ (σ_mean ≈ 0.20)"
    );
    let expected = n as f64 / 22.0;
    let chi2: f64 = bins
        .iter()
        .map(|&o| (o as f64 - expected).powi(2) / expected)
        .sum();
    assert!(chi2 < 46.80, "chi-square {chi2} >= 46.80 (df 21, 0.1%)");

    // Control 1: max_frame = 241 must yield a 240 draw.
    let mut mutant = params;
    mutant.max_frame = 241;
    let mut rng = SeededRng::new(seed);
    let mut saw_240 = false;
    for _ in 0..200_000 {
        if draw_wait(&mut rng, &mutant) == 240 {
            saw_240 = true;
            break;
        }
    }
    assert!(saw_240, "control failed: max_frame mutant produced no 240");

    // Control 2: a triangular draw must fail the uniformity bound.
    let mut rng = SeededRng::new(seed);
    let mut bins = [0u64; 22];
    for _ in 0..n {
        let w = 20 + ((rng.next_below(220) + rng.next_below(220)) / 2) as u32;
        bins[((w - 20) / 10) as usize] += 1;
    }
    let chi2_mutant: f64 = bins
        .iter()
        .map(|&o| (o as f64 - expected).powi(2) / expected)
        .sum();
    assert!(
        chi2_mutant > 46.80,
        "control failed: triangular mutant chi-square {chi2_mutant} stayed under the bound"
    );
}

/// G2 — step timing (the settled O1 rule): for blink lists of
/// length 3, 5, 7 the applied eye sequence is, per blink,
/// `blinkIds[0]` for 8 frames then each later id for exactly 4,
/// ids in list order, span 4·len + 4, and every inter-blink base
/// gap is one drawn wait in [20, 240).
/// Control: the same checker must reject a `blink_frame` 3
/// generation (first step held 6, span 3·len + 3).
#[test]
fn g2_blink_step_timing() {
    let params = SkitParams::measured();
    let take = fixtures::apocalypse_skit_take();
    let seed = take.stochastic.seed;
    for name in ["estate-pose-08", "estate-pose-00", "estate-pose-11"] {
        let pose = &take.poses[name];
        let (sequences, gaps) = check_blink_pattern(&params, 4, pose, seed, 20_000)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            sequences >= 20 && gaps >= 20,
            "{name}: only {sequences} complete sequences / {gaps} gaps checked"
        );
    }
    // Control: blink_frame = 3 generation fails the faithful check.
    let mut mutant = params;
    mutant.blink_frame = 3;
    let pose = &take.poses["estate-pose-00"];
    let verdict = check_blink_pattern(&mutant, 4, pose, seed, 20_000);
    assert!(
        verdict.is_err(),
        "control failed: blink_frame=3 mutant passed the faithful pattern check"
    );
}

/// G3 — event discipline: with no pronounce events the mouth
/// never leaves base over >100,000 frames (lip-sync is not a
/// timer); an event's id is held exactly `animation_frame` frames;
/// an event during a hold changes nothing at all — the full
/// sequence, draws included, is identical to the run without it;
/// an event on the exact expiry frame draws fresh; consecutive
/// shown ids always differ.
/// Control: a periodic-timer mouth (the old parametric shape)
/// must fail the silence assertion.
#[test]
fn g3_lip_event_discipline() {
    let params = SkitParams::measured();
    let seed = fixture_seed();
    let pose = PoseData {
        blink_kind: -1,
        lip_sync_kind: 2,
        blink_ids: None,
        lip_sync_ids: Some(vec![20, 21, 22, 23]),
        base_id: 0,
    };
    let frames = 100_029u64;
    let with_mid_hold = generate(&params, &pose, seed, frames, &[10, 14, 19]);
    let without_mid_hold = generate(&params, &pose, seed, frames, &[10, 19]);
    assert_eq!(
        with_mid_hold, without_mid_hold,
        "an event during a hold must be a true no-op (sequence and draws)"
    );
    let s = &without_mid_hold;
    assert!(
        s.mouth[..10].iter().all(|&m| m == 0),
        "silent before the event"
    );
    let first = s.mouth[10];
    assert!(
        first != 0 && s.mouth[10..19].iter().all(|&m| m == first),
        "first id held exactly 9 frames (10..=18)"
    );
    let second = s.mouth[19];
    assert!(
        second != 0 && second != first && s.mouth[19..28].iter().all(|&m| m == second),
        "expiry-frame event draws a fresh, different id, held 9 frames"
    );
    assert!(
        s.mouth[28..].iter().all(|&m| m == 0),
        "no event, no motion: base for the remaining {} frames",
        frames - 28
    );
    assert!(
        s.eye.iter().all(|&e| e == 0),
        "blink disabled: eye never moves"
    );
    assert_eq!(s.draws, 2, "exactly the two effective events drew");

    // Branch probe (not a shipped parameter combination):
    // animation_frame = 0 — the source never expires a zero wait,
    // so each event replaces the shown id immediately and the
    // last id persists. This is the only regime where the
    // exclusion draw runs with an id already shown.
    let mut zero = params;
    zero.animation_frame = 0;
    let z = generate(&zero, &pose, seed, 40, &[5, 6, 7, 8, 20]);
    let shown: Vec<i64> = (5..=8).map(|f| z.mouth[f as usize]).collect();
    assert!(shown.iter().all(|&m| m != 0), "every event shows an id");
    for pair in shown.windows(2) {
        assert_ne!(
            pair[0], pair[1],
            "a drawn id never equals the id it replaces"
        );
    }
    assert!(
        z.mouth[9..20].iter().all(|&m| m == shown[3]),
        "zero-wait hold never expires on its own"
    );
    assert!(z.mouth[20] != 0 && z.mouth[20] != shown[3]);
    assert_eq!(z.draws, 5);

    // Control: a timer-driven mouth fails the silence assertion.
    let mutant: Vec<i64> = (0..frames)
        .map(|f| {
            if f % 30 < 9 {
                [20, 21, 22, 23][((f / 30) % 4) as usize]
            } else {
                0
            }
        })
        .collect();
    assert!(
        !mutant[28..].iter().all(|&m| m == 0),
        "control failed: the periodic mutant stayed silent after frame 28"
    );
    assert_ne!(mutant, s.mouth);
}

/// The shared apply point, mechanically: a pronounce landing
/// mid-blink re-captures the eye channel too (`applyOverlay`
/// recomputes the whole overlay), snapping the eye to the current
/// count's index early. The blink span is unchanged; the step
/// boundary moves.
#[test]
fn skit_cross_capture_at_lip_apply() {
    let take = fixtures::apocalypse_skit_take();
    let params = take.stochastic.params;
    let pose = &take.poses["estate-pose-00"];
    let ids = pose.blink_ids.as_ref().expect("blink pose");
    let plain = generate(&params, pose, take.stochastic.seed, 2_000, &[]);
    let start = plain
        .eye
        .iter()
        .position(|&e| e != pose.base_id)
        .expect("a blink starts within 2000 frames") as u64;
    let with_event = generate(&params, pose, take.stochastic.seed, 2_000, &[start + 6]);
    assert_eq!(
        plain.eye[(start + 6) as usize],
        ids[0],
        "without the event, frame start+6 still shows the first blink id"
    );
    assert_eq!(
        with_event.eye[(start + 6) as usize],
        ids[1],
        "the pronounce's apply snaps the eye to the current count's index"
    );
    assert_ne!(
        with_event.mouth[(start + 6) as usize],
        pose.base_id,
        "the pronounce also draws its lip id on that frame"
    );
    let first_base_after = |seq: &SkitSequence| {
        (start as usize + 1..seq.eye.len())
            .find(|&f| seq.eye[f] == pose.base_id)
            .expect("the sequence returns to base")
    };
    assert_eq!(
        first_base_after(&plain),
        first_base_after(&with_event),
        "cross-capture moves step boundaries, never the span"
    );
}

fn channel_keys(doc: &serde_json::Value, channel: usize) -> Vec<(i64, i64)> {
    doc["channels"][channel]["keys"]
        .as_array()
        .expect("keys array")
        .iter()
        .map(|k| {
            (
                k["frame"].as_i64().expect("key frame"),
                k["value"].as_i64().expect("key value"),
            )
        })
        .collect()
}

/// An independent step evaluator over the frozen document (the
/// host's semantics, re-implemented here from the /2 dialect).
fn eval_step(keys: &[(i64, i64)], frame: i64) -> i64 {
    let mut value = keys[0].1;
    for &(f, v) in keys {
        if f > frame {
            break;
        }
        value = v;
    }
    value
}

/// G4 — freeze determinism: baking the fixture take twice yields
/// bit-identical frozen bytes and equal freeze-hashes; an
/// independent step evaluator over the frozen document agrees
/// with the live generator on every frame; provenance carries
/// the seed, PRNG id, parameter set, draw count, and Tier-1
/// source hash — and the frozen document carries no stochastic
/// block.
/// Controls: seed+1 bakes to a different freeze-hash; a
/// generation whose RNG was advanced by one draw (a draw consumed
/// for a disabled pose) differs from the take's sequence.
#[test]
fn g4_freeze_determinism() {
    let take = fixtures::apocalypse_skit_take();
    let a = bake(&take).expect("fixture take bakes");
    let b = bake(&take).expect("fixture take bakes twice");
    assert_eq!(a.bytes, b.bytes, "re-bake must be bit-identical");
    assert_eq!(a.freeze_hash, b.freeze_hash);

    let mut top: Vec<&str> = a
        .document
        .as_object()
        .expect("document object")
        .keys()
        .map(String::as_str)
        .collect();
    top.sort_unstable();
    assert_eq!(
        top,
        [
            "channels",
            "format",
            "loop",
            "name",
            "provenance",
            "range",
            "rate",
            "rig"
        ],
        "the frozen document carries no stochastic block"
    );
    assert_eq!(a.document["format"].as_str(), Some("torogao-motion-clip/2"));

    let eye_keys = channel_keys(&a.document, 0);
    let mouth_keys = channel_keys(&a.document, 1);
    let mut diffs = 0usize;
    for frame in take.range.start..=take.range.end {
        let i = (frame - take.range.start) as usize;
        if eval_step(&eye_keys, frame) != a.sequence.eye[i]
            || eval_step(&mouth_keys, frame) != a.sequence.mouth[i]
        {
            diffs += 1;
        }
    }
    assert_eq!(diffs, 0, "frozen evaluation must equal the live generator");

    let prov = &a.document["provenance"];
    assert_eq!(prov["seed"].as_u64(), Some(take.stochastic.seed));
    assert_eq!(prov["prng"].as_str(), Some(SKIT_PRNG_ID));
    assert_eq!(prov["draws"].as_u64(), Some(a.draws));
    assert_eq!(prov["source_hash"].as_str(), Some(a.source_hash.as_str()));
    assert_eq!(
        prov["params"]["min_frame"].as_u64(),
        Some(u64::from(take.stochastic.params.min_frame))
    );

    // Control 1: seed + 1 changes the freeze.
    let mut other = take.clone();
    other.stochastic.seed += 1;
    let c = bake(&other).expect("seed+1 take bakes");
    assert_ne!(c.freeze_hash, a.freeze_hash);

    // Control 2: one extra draw consumed up front (the
    // draw-for-a-disabled-pose defect) desynchronises the take.
    let pose = &take.poses[&take.pose];
    let event_frames: Vec<u64> = take.events.iter().map(|e| e.frame).collect();
    let mut rng = SeededRng::new(take.stochastic.seed);
    let _ = rng.next_u64();
    let shifted = generate_with_rng(
        &take.stochastic.params,
        pose,
        &mut rng,
        (take.range.end - take.range.start + 1) as u64,
        &event_frames,
    );
    let diffs = shifted
        .eye
        .iter()
        .zip(a.sequence.eye.iter())
        .chain(shifted.mouth.iter().zip(a.sequence.mouth.iter()))
        .filter(|(x, y)| x != y)
        .count();
    assert!(diffs > 0, "control failed: a skipped draw changed nothing");

    // Draw accounting: a fully disabled pose consumes no draws and
    // never moves; a lip-only pose's draws are exactly its
    // effective events (the fixture's track: 120, 150, 400, 2000 —
    // 155 lands mid-hold, the second 400 is the same frame's
    // duplicate and is ignored once the first has drawn).
    let params = take.stochastic.params;
    let disabled = &take.poses["estate-pose-12"];
    let still = generate(
        &params,
        disabled,
        take.stochastic.seed,
        3_600,
        &event_frames,
    );
    assert_eq!(still.draws, 0);
    assert!(still.eye.iter().all(|&e| e == disabled.base_id));
    assert!(still.mouth.iter().all(|&m| m == disabled.base_id));
    let lip_only = PoseData {
        blink_kind: -1,
        lip_sync_kind: 2,
        blink_ids: None,
        lip_sync_ids: Some(vec![20, 21, 22, 23]),
        base_id: 0,
    };
    let lip_run = generate(
        &params,
        &lip_only,
        take.stochastic.seed,
        3_600,
        &event_frames,
    );
    assert_eq!(lip_run.draws, 4, "only the four effective events draw");
}

fn g5_hash(seed: u64) -> String {
    let take = fixtures::apocalypse_skit_take();
    let pose = &take.poses[&take.pose];
    let seq = generate(
        &take.stochastic.params,
        pose,
        seed,
        100_000,
        &[1000, 5000, 5005],
    );
    let mut hasher = Sha256::new();
    for v in seq.eye.iter().chain(seq.mouth.iter()) {
        hasher.update(v.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// G5 — cross-process seed reproducibility: a fixed
/// (seed, pose, event track) take generated in two fresh child
/// processes produces the identical sequence hash as in-process.
/// Control: seed+1 hashes differently.
#[test]
fn g5_cross_process_seed_reproducibility() {
    let seed = fixture_seed();
    if std::env::var_os("TOROGAO_SKIT_G5_CHILD").is_some() {
        println!("G5_HASH={}", g5_hash(seed));
        return;
    }
    let expected = g5_hash(seed);
    let exe = std::env::current_exe().expect("test binary path");
    for _ in 0..2 {
        let out = std::process::Command::new(&exe)
            .args([
                "g5_cross_process_seed_reproducibility",
                "--exact",
                "--nocapture",
            ])
            .env("TOROGAO_SKIT_G5_CHILD", "1")
            .output()
            .expect("child test process runs");
        assert!(out.status.success(), "child process failed");
        let text = String::from_utf8(out.stdout).expect("child stdout is utf-8");
        let hash = text
            .lines()
            .find_map(|line| line.strip_prefix("G5_HASH="))
            .expect("child printed its sequence hash");
        assert_eq!(hash, expected, "child process sequence hash diverged");
    }
    assert_ne!(g5_hash(seed + 1), expected, "control: seed+1 must differ");
}
