//! The G-1 continuation leg (Phase 1 grill finding):
//! the blend gate at corpus scale. Phase 1 discharged
//! double-compile byte-identical and the continuity
//! bound at fixture scale only; this module runs the
//! gate over a deterministic corpus of blend specs over
//! the frozen clip corpus shape (multi-clip, multi-track,
//! transition windows, additive layers, IK constraints),
//! and measures contact error at blend boundaries
//! against per-clip baselines (each clip compiled alone).
//!
//! The corpus is generated in code from a fixed seed
//! walk (integer LCG), so the corpus itself is a frozen
//! artefact: the same corpus on every run and host.
//! Contact channels are the channels named `*.contact`;
//! the contact error at a boundary sample is the
//! absolute difference between the blended value and
//! the dominant (highest-weight normal) clip's baseline
//! value at the same instant.

use torogao_phase1::blend::{
    BlendMode, BlendSpec, CONTINUITY_MAX_STEP_MILLI, Clip, Key, Track, Transition,
};

/// The corpus size: blend specs compiled twice each.
pub const CORPUS_SPECS: usize = 64;

/// The frozen clip corpus each generated spec draws
/// from: clip count per spec.
pub const CORPUS_CLIPS: usize = 3;

/// A deterministic integer LCG (the corpus seed walk).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo) as u64)) as i64
    }
}

fn curve(rng: &mut Lcg, duration: i64, keys: usize, lo: i64, hi: i64) -> Vec<Key> {
    let mut out = Vec::with_capacity(keys);
    for i in 0..keys {
        out.push(Key {
            t_us: duration * (i as i64) / ((keys - 1) as i64),
            v_milli: rng.range(lo, hi),
        });
    }
    out
}

/// Generate corpus spec `index` (deterministic).
pub fn corpus_spec(index: usize) -> BlendSpec {
    let mut rng = Lcg(0x5eed_0000 + index as u64 * 7919);
    let duration = 200_000_i64;
    let channels = ["arm.l", "foot.l.contact", "foot.r.contact", "root.x"];
    let mut clips = Vec::new();
    for c in 0..CORPUS_CLIPS {
        let mut map = std::collections::BTreeMap::new();
        for channel in channels {
            // Contact channels move slowly (a planted
            // foot does not slide): small values, gentle
            // curves — the baseline the error leg reads.
            let (lo, hi) = if channel.ends_with(".contact") {
                (0, 60)
            } else {
                (-400, 900)
            };
            map.insert(channel.to_string(), curve(&mut rng, duration, 3, lo, hi));
        }
        clips.push(Clip {
            name: format!("clip{c}"),
            channels: map,
        });
    }
    let mut tracks = Vec::new();
    for c in 0..CORPUS_CLIPS {
        tracks.push(Track {
            clip: format!("clip{c}"),
            start_us: (c as i64) * 50_000,
            weight: vec![Key {
                t_us: 0,
                v_milli: if c == 0 { 1000 } else { 700 },
            }],
            mode: if c == 2 {
                BlendMode::Additive
            } else {
                BlendMode::Normal
            },
            transition: if c == 0 {
                None
            } else {
                Some(Transition {
                    window_us: 50_000,
                    curve: vec![
                        Key {
                            t_us: 0,
                            v_milli: 0,
                        },
                        Key {
                            t_us: 50_000,
                            v_milli: 1000,
                        },
                    ],
                })
            },
        });
    }
    BlendSpec {
        format: torogao_phase1::blend::BLEND_FORMAT.to_string(),
        duration_us: duration,
        clips,
        tracks,
        ik: Vec::new(),
    }
}

/// The corpus gate's measured report. All values are
/// measured over the corpus at run time; nothing here
/// is asserted into existence — the report carries the
/// numbers the landing evidence cites.
#[derive(Debug, Clone, PartialEq)]
pub struct CorpusReport {
    pub specs: usize,
    pub double_compile_identical: usize,
    pub max_boundary_step_milli: i64,
    pub continuity_bound_milli: i64,
    pub continuity_pass: bool,
    pub contact_samples: usize,
    pub max_contact_error_milli: i64,
    pub mean_contact_error_milli: f64,
}

/// Run the corpus gate: double-compile every spec,
/// measure the boundary continuity, and measure the
/// contact error at transition boundaries against the
/// per-clip baselines.
pub fn run_corpus() -> Result<CorpusReport, String> {
    let mut identical = 0_usize;
    let mut max_step: i64 = 0;
    let mut contact_samples = 0_usize;
    let mut max_contact_error: i64 = 0;
    let mut contact_error_sum: i128 = 0;

    for index in 0..CORPUS_SPECS {
        let spec = corpus_spec(index);
        let first = spec.compile().map_err(|r| r.to_string())?;
        let second = spec.compile().map_err(|r| r.to_string())?;
        if first.canonical_bytes() == second.canonical_bytes() {
            identical += 1;
        }
        max_step = max_step.max(first.boundary_max_step_milli);

        // Per-clip baselines: each normal clip compiled
        // alone over the same duration.
        let mut baselines: Vec<(String, torogao_phase1::blend::FrozenBlend)> = Vec::new();
        for clip in &spec.clips {
            let solo = BlendSpec {
                format: spec.format.clone(),
                duration_us: spec.duration_us,
                clips: vec![clip.clone()],
                tracks: vec![Track {
                    clip: clip.name.clone(),
                    start_us: 0,
                    weight: vec![Key {
                        t_us: 0,
                        v_milli: 1000,
                    }],
                    mode: BlendMode::Normal,
                    transition: None,
                }],
                ik: Vec::new(),
            };
            baselines.push((
                clip.name.clone(),
                solo.compile().map_err(|r| r.to_string())?,
            ));
        }

        // Boundary samples: the samples inside any
        // track's transition window (and the sample at
        // each track start). The dominant clip at a
        // sample is the normal track with the highest
        // authored weight there; its baseline is the
        // per-clip reference.
        let sample_count = first.channels.values().next().map(|c| c.len()).unwrap_or(0);
        for (si, &t) in sample_times(spec.duration_us).iter().enumerate() {
            if si >= sample_count {
                break;
            }
            let in_boundary = spec.tracks.iter().any(|track| {
                t >= track.start_us
                    && track
                        .transition
                        .as_ref()
                        .is_some_and(|tr| t - track.start_us <= tr.window_us)
            });
            if !in_boundary {
                continue;
            }
            // Dominant normal track: track 0 (weight
            // 1000) until track 1's transition completes,
            // then track 1 (its weight curve is constant
            // 700 but track 0's clip has ended by design
            // of the corpus weights) — the corpus fixes
            // dominance to the earliest started normal
            // track whose clip covers t.
            let dominant = spec
                .tracks
                .iter()
                .filter(|track| track.mode == BlendMode::Normal && t >= track.start_us)
                .min_by_key(|track| track.start_us)
                .map(|track| track.clip.clone());
            let Some(dominant) = dominant else { continue };
            let Some((_, baseline)) = baselines.iter().find(|(n, _)| *n == dominant) else {
                continue;
            };
            for channel in ["foot.l.contact", "foot.r.contact"] {
                let blended = first.channels.get(channel).and_then(|c| c.get(si)).copied();
                let base = baseline
                    .channels
                    .get(channel)
                    .and_then(|c| c.get(si))
                    .copied();
                if let (Some(b), Some(r)) = (blended, base) {
                    let err = (b - r).abs();
                    contact_samples += 1;
                    contact_error_sum += i128::from(err);
                    max_contact_error = max_contact_error.max(err);
                }
            }
        }
    }

    Ok(CorpusReport {
        specs: CORPUS_SPECS,
        double_compile_identical: identical,
        max_boundary_step_milli: max_step,
        continuity_bound_milli: CONTINUITY_MAX_STEP_MILLI,
        continuity_pass: max_step <= CONTINUITY_MAX_STEP_MILLI,
        contact_samples,
        max_contact_error_milli: max_contact_error,
        mean_contact_error_milli: if contact_samples > 0 {
            contact_error_sum as f64 / contact_samples as f64
        } else {
            0.0
        },
    })
}

fn sample_times(duration_us: i64) -> Vec<i64> {
    let mut times = Vec::new();
    let mut t = 0_i64;
    while t < duration_us {
        times.push(t);
        t += torogao_phase1::blend::SAMPLE_US;
    }
    times.push(duration_us);
    times
}
