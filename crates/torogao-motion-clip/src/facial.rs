//! Facial drivers (B6, 2026-12-27): the amplitude→viseme
//! driver and the spec-driven blink phase machine.
//!
//! Corpus evidence (hatch
//! `~/workspace/animation-parity-programme-20261213/MINING.md`
//! G-3): Papakatsu lip-sync is amplitude-only — voice
//! amplitude → envelope → `v_aa`, with Perlin-noise shares
//! into `v_ih` / `v_ou`; only 3 of the 15 shipped visemes
//! are ever driven there, while Hypno Worker drives all 15
//! `vrc.v_*` morphs. Papakatsu blink is a procedural phase
//! machine (2–5 s interval, 15% double-blink); Mia Milk
//! Ranch blink is Random(2,6) s with a 0.16 s pulse.
//!
//! Both drivers here are pure functions of frozen data:
//! the same envelope / spec produces the same channel keys
//! on any machine (integer-seeded SplitMix64 and integer
//! lattice noise only — no transcendentals on unseeded
//! state, no wall clock). Output is ordinary
//! [`ChannelTrack`] data, so a clip carrying it is covered
//! by `BoundClip::replay_hash` like any authored track.

use crate::facesolve::{FRAMES_MAX_SOLVE, SplitMix64};
use crate::model::{ChannelTrack, Interpolation, ScalarKey};

/// The 15-viseme set (the Oculus LipSync vocabulary the
/// estate's `contracts/visemes.json` carries, and the
/// `vrc.v_*` morph names of the corpus titles), in the
/// contract's published order.
pub const VISEMES: [&str; 15] = [
    "sil", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "ih", "oh", "ou",
];

/// The face channel a viseme drives: the corpus morph
/// name `vrc.v_<viseme>`, transliterated into the clip
/// format's id charset (SPEC.md section 1.3 admits no
/// `.`): `vrc_v_<viseme>`. The mapping is mechanical and
/// reversible — replace the first `_` after `vrc` with
/// `.` — the same name-space bridging facesolve documents
/// for eye bones.
pub fn viseme_channel(viseme: &str) -> String {
    format!("vrc_v_{viseme}")
}

/// The blink channel the phase machine emits by default:
/// the corpus's `vrc.blink` morph name under the same
/// transliteration as [`viseme_channel`].
pub const BLINK_MACHINE_CHANNEL: &str = "vrc_blink";

/// One facial-driver failure. Expected failures (bad
/// frozen input) return this; nothing here panics on
/// external data.
#[derive(Debug, Clone, PartialEq)]
pub enum FacialError {
    /// A rule names a viseme outside the 15-viseme set.
    UnknownViseme {
        /// The offending name.
        viseme: String,
    },
    /// The same viseme is ruled twice in one driver.
    DuplicateViseme {
        /// The repeated name.
        viseme: String,
    },
    /// The amplitude envelope is empty.
    EmptyEnvelope,
    /// A value is NaN, infinite, or outside its range.
    BadValue {
        /// The field carrying the bad value.
        field: &'static str,
        /// The offending value.
        value: f64,
    },
    /// The frame count is zero or past the solve bound.
    InvalidFrames {
        /// The offending frame count.
        frames: u32,
    },
}

impl std::fmt::Display for FacialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FacialError::UnknownViseme { viseme } => {
                write!(f, "viseme `{viseme}` is not in the 15-viseme set")
            }
            FacialError::DuplicateViseme { viseme } => {
                write!(f, "viseme `{viseme}` is ruled twice in one driver")
            }
            FacialError::EmptyEnvelope => write!(f, "amplitude envelope is empty"),
            FacialError::BadValue { field, value } => {
                write!(f, "{field} = {value} is non-finite or out of range")
            }
            FacialError::InvalidFrames { frames } => {
                write!(f, "frame count {frames} is outside 1..={FRAMES_MAX_SOLVE}")
            }
        }
    }
}

impl std::error::Error for FacialError {}

fn check_frames(frames: u32) -> Result<(), FacialError> {
    if frames == 0 || frames > FRAMES_MAX_SOLVE {
        return Err(FacialError::InvalidFrames { frames });
    }
    Ok(())
}

fn check_unit(field: &'static str, value: f64) -> Result<(), FacialError> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(FacialError::BadValue { field, value });
    }
    Ok(())
}

// ------------------------------------------------------------------ viseme

/// One viseme's drive rule: the channel weight is
/// `gain × envelope`, optionally modulated by a seeded
/// deterministic noise share in `[0, 1)` (the Papakatsu
/// Perlin-share mechanism, as a frozen seeded value-noise:
/// same seed and frame, same share, on any machine).
#[derive(Debug, Clone, PartialEq)]
pub struct VisemeRule {
    /// Viseme name; must be in [`VISEMES`].
    pub viseme: String,
    /// Weight gain in `[0, 1]`.
    pub gain: f64,
    /// Noise-share seed; `None` drives the viseme from the
    /// envelope directly.
    pub noise_seed: Option<u64>,
}

/// The viseme driver: an ordered rule set over the
/// 15-viseme set. Rules may cover any subset — the full 15
/// (the Hypno Worker shape) or a subset (Papakatsu's 3).
#[derive(Debug, Clone, PartialEq)]
pub struct VisemeDriver {
    /// Drive rules, at most one per viseme.
    pub rules: Vec<VisemeRule>,
}

impl VisemeDriver {
    /// The Papakatsu specimen configuration (MINING G-3):
    /// `aa` from the envelope directly; `ih` and `ou` as
    /// noise shares of it. The mining record measures the
    /// mechanism, not the share values; the seeds and gains
    /// here are the estate's frozen specimen parameters.
    pub fn papakatsu() -> VisemeDriver {
        VisemeDriver {
            rules: vec![
                VisemeRule {
                    viseme: "aa".to_string(),
                    gain: 1.0,
                    noise_seed: None,
                },
                VisemeRule {
                    viseme: "ih".to_string(),
                    gain: 0.6,
                    noise_seed: Some(0xB6_11),
                },
                VisemeRule {
                    viseme: "ou".to_string(),
                    gain: 0.6,
                    noise_seed: Some(0xB6_02),
                },
            ],
        }
    }
}

/// Deterministic value noise in `[0, 1)`: an integer
/// lattice hashed with SplitMix64, smoothstep-interpolated
/// over 8-frame cells. Pure integer + f64 arithmetic.
fn noise_share(seed: u64, frame: u32) -> f64 {
    fn lattice(seed: u64, index: u64) -> f64 {
        let mut rng = SplitMix64::new(seed ^ index.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        rng.next_f64()
    }
    let cell = (frame / 8) as u64;
    let frac = (frame % 8) as f64 / 8.0;
    let smooth = frac * frac * (3.0 - 2.0 * frac);
    let a = lattice(seed, cell);
    let b = lattice(seed, cell + 1);
    a + (b - a) * smooth
}

/// Drive viseme channel tracks from a frozen amplitude
/// envelope (one amplitude per clip frame, each in
/// `[0, 1]`). Emits one dense linear [`ChannelTrack`] per
/// rule, in rule order, keyed at every frame — ordinary
/// channel keys, so replay-hash covers them.
pub fn drive_visemes(
    driver: &VisemeDriver,
    envelope: &[f64],
) -> Result<Vec<ChannelTrack>, FacialError> {
    if envelope.is_empty() {
        return Err(FacialError::EmptyEnvelope);
    }
    check_frames(envelope.len() as u32)?;
    for amplitude in envelope {
        if !amplitude.is_finite() || !(0.0..=1.0).contains(amplitude) {
            return Err(FacialError::BadValue {
                field: "envelope amplitude",
                value: *amplitude,
            });
        }
    }
    let mut seen: Vec<&str> = Vec::new();
    for rule in &driver.rules {
        if !VISEMES.contains(&rule.viseme.as_str()) {
            return Err(FacialError::UnknownViseme {
                viseme: rule.viseme.clone(),
            });
        }
        if seen.contains(&rule.viseme.as_str()) {
            return Err(FacialError::DuplicateViseme {
                viseme: rule.viseme.clone(),
            });
        }
        seen.push(rule.viseme.as_str());
        check_unit("viseme gain", rule.gain)?;
    }
    let mut tracks = Vec::with_capacity(driver.rules.len());
    for rule in &driver.rules {
        let keys = envelope
            .iter()
            .enumerate()
            .map(|(frame, amplitude)| {
                let share = match rule.noise_seed {
                    Some(seed) => noise_share(seed, frame as u32),
                    None => 1.0,
                };
                ScalarKey {
                    frame: frame as u32,
                    value: (rule.gain * amplitude * share).clamp(0.0, 1.0),
                    interpolation: Interpolation::Linear,
                }
            })
            .collect();
        tracks.push(ChannelTrack {
            channel: viseme_channel(&rule.viseme),
            keys,
        });
    }
    Ok(tracks)
}

// ------------------------------------------------------------------ blink machine

/// The blink phase-machine spec: everything is frozen
/// data, and the seed is the only randomness — a seeded
/// SplitMix64, so the same spec emits the same keys on
/// any machine.
#[derive(Debug, Clone, PartialEq)]
pub struct BlinkMachineSpec {
    /// Shortest interval between blinks, seconds (> 0).
    pub interval_min_s: f64,
    /// Longest interval between blinks, seconds
    /// (>= `interval_min_s`).
    pub interval_max_s: f64,
    /// One blink pulse's total duration, seconds (> 0).
    pub duration_s: f64,
    /// Probability in `[0, 1]` that a blink is followed by
    /// a second, shorter-gap blink.
    pub double_blink_probability: f64,
    /// PRNG seed.
    pub seed: u64,
    /// Scene frame count (60 Hz grid).
    pub frames: u32,
    /// Channel the keys are emitted on.
    pub channel: String,
}

impl BlinkMachineSpec {
    /// The Papakatsu specimen (MINING G-3): interval
    /// 2–5 s, 15% double-blink. The record does not
    /// measure Papakatsu's pulse duration; the duration
    /// here is Mia Milk Ranch's measured 0.16 s, named as
    /// such — it is a parameter, not a Papakatsu claim.
    pub fn papakatsu(seed: u64, frames: u32) -> BlinkMachineSpec {
        BlinkMachineSpec {
            interval_min_s: 2.0,
            interval_max_s: 5.0,
            duration_s: 0.16,
            double_blink_probability: 0.15,
            seed,
            frames,
            channel: BLINK_MACHINE_CHANNEL.to_string(),
        }
    }

    /// The Mia Milk Ranch specimen (FUEL-REPORT §2.2 /
    /// MINING G-3): interval Random(2,6) s, duration
    /// 0.16 s. The record names no double-blink rate for
    /// Mia; the probability is the caller's parameter,
    /// carried here at 0.
    pub fn mia(seed: u64, frames: u32) -> BlinkMachineSpec {
        BlinkMachineSpec {
            interval_min_s: 2.0,
            interval_max_s: 6.0,
            duration_s: 0.16,
            double_blink_probability: 0.0,
            seed,
            frames,
            channel: BLINK_MACHINE_CHANNEL.to_string(),
        }
    }
}

/// Gap between a blink and its double, seconds — the
/// estate facesolve generator's measured-shape constant
/// (pulse length + 0.30 s from pulse start; here the gap
/// is measured from the first pulse's end).
pub const DOUBLE_BLINK_GAP_S: f64 = 0.30;

/// One blink pulse's closure at phase `p` in `[0, 1]`:
/// smootherstep down over the first 40%, hold to 60%,
/// smootherstep back up. 0 at both ends, 1 at the hold.
fn blink_pulse(phase: f64) -> f64 {
    fn smootherstep(p: f64) -> f64 {
        let p = p.clamp(0.0, 1.0);
        p * p * p * (p * (p * 6.0 - 15.0) + 10.0)
    }
    if phase < 0.4 {
        smootherstep(phase / 0.4)
    } else if phase < 0.6 {
        1.0
    } else {
        1.0 - smootherstep((phase - 0.6) / 0.4)
    }
}

/// Generate blink channel keys from a [`BlinkMachineSpec`]:
/// dense 60 Hz keys on the spec's channel. Intervals are
/// drawn uniformly from the spec's range; each blink's
/// double is decided by one seeded draw against the
/// spec's probability. Same spec → same keys, bit for
/// bit, on any machine.
pub fn generate_blink_machine(spec: &BlinkMachineSpec) -> Result<ChannelTrack, FacialError> {
    check_frames(spec.frames)?;
    if !spec.interval_min_s.is_finite() || spec.interval_min_s <= 0.0 {
        return Err(FacialError::BadValue {
            field: "blink interval_min_s",
            value: spec.interval_min_s,
        });
    }
    if !spec.interval_max_s.is_finite() || spec.interval_max_s < spec.interval_min_s {
        return Err(FacialError::BadValue {
            field: "blink interval_max_s",
            value: spec.interval_max_s,
        });
    }
    if !spec.duration_s.is_finite() || spec.duration_s <= 0.0 {
        return Err(FacialError::BadValue {
            field: "blink duration_s",
            value: spec.duration_s,
        });
    }
    check_unit("double_blink_probability", spec.double_blink_probability)?;
    if spec.channel.is_empty() {
        return Err(FacialError::BadValue {
            field: "blink channel",
            value: 0.0,
        });
    }
    let frames = spec.frames as usize;
    let mut closure = vec![0.0f64; frames];
    let pulse_frames = ((spec.duration_s * 60.0).round() as usize).max(1);
    let stamp = |closure: &mut Vec<f64>, start: usize| {
        for i in 0..pulse_frames {
            let index = start + i;
            if index >= frames {
                break;
            }
            let phase = if pulse_frames == 1 {
                1.0
            } else {
                i as f64 / (pulse_frames - 1) as f64
            };
            let value = blink_pulse(phase);
            if value > closure[index] {
                closure[index] = value;
            }
        }
    };
    let mut rng = SplitMix64::new(spec.seed);
    let draw_interval = |rng: &mut SplitMix64| {
        spec.interval_min_s + (spec.interval_max_s - spec.interval_min_s) * rng.next_f64()
    };
    let mut t = draw_interval(&mut rng);
    loop {
        let start = (t * 60.0).round() as usize;
        if start >= frames {
            break;
        }
        stamp(&mut closure, start);
        let mut advance = draw_interval(&mut rng);
        if rng.next_f64() < spec.double_blink_probability {
            let double_start = ((t + spec.duration_s + DOUBLE_BLINK_GAP_S) * 60.0).round() as usize;
            if double_start < frames {
                stamp(&mut closure, double_start);
            }
            advance = advance.max(spec.duration_s + DOUBLE_BLINK_GAP_S + spec.duration_s);
        }
        t += advance;
    }
    Ok(ChannelTrack {
        channel: spec.channel.clone(),
        keys: closure
            .into_iter()
            .enumerate()
            .map(|(frame, value)| ScalarKey {
                frame: frame as u32,
                value,
                interpolation: Interpolation::Linear,
            })
            .collect(),
    })
}
