//! The scene-spec face-track contract (face-animation
//! programme, Stage 1, 2026-11-25; CONTRACT.md in the
//! face-animation plan directory is the prose of record).
//!
//! A scene spec states targets, physiology, and state for an
//! actor's face — never raw bone angles, never raw curves.
//! These types are that spec surface ([`GazeBlock`],
//! [`BlinkBlock`], [`DialogueLine`]), field-strict on parse,
//! plus the validation a compiler runs before it solves
//! anything ([`validate_face_blocks`]) and the material
//! channel table the emitted clip's `mat.` tracks bind
//! against ([`MATERIAL_CHANNELS`], [`classify_face_channel`]).
//!
//! The solvers themselves (gaze, blink generation, the
//! couplings of CONTRACT.md section 5) are later stages;
//! this module fixes the data and its bounds only.

use serde::{Deserialize, Serialize};

/// Maximum acting overrides in one blink block.
pub const OVERRIDES_MAX: usize = 64;
/// Maximum dialogue lines per actor in one scene.
pub const DIALOGUE_LINES_MAX: usize = 256;
/// Largest gaze lead the spec may ask for, in seconds.
pub const LEAD_S_MAX: f32 = 5.0;
/// Largest lid lag behind a gaze shift, in milliseconds.
pub const LID_LAG_MS_MAX: u32 = 500;
/// Largest scene-level bridge-lag override, in seconds.
pub const BRIDGE_LAG_OVERRIDE_S_MAX: f32 = 1.0;

/// The compiler's bridge lag: face transitions trail body
/// settles by this many seconds (CONTRACT.md section 5).
pub const BRIDGE_LAG_S: f32 = 0.1;
/// The systems integration step, in seconds (dt = 1/240).
pub const SYSTEMS_DT_S: f32 = 1.0 / 240.0;
/// Tremor coupling default amplitude, in degrees.
pub const TREMOR_AMPLITUDE_DEG: f32 = 0.8;
/// Tremor coupling default frequency, in hertz.
pub const TREMOR_FREQUENCY_HZ: f32 = 6.0;
/// Tolerance on the iris pattern weights summing to <= 1.
pub const PATTERN_SUM_TOLERANCE: f32 = 1e-6;

/// One validation failure of a face-track spec block.
/// Expected failures (bad authoring input) return this;
/// nothing here panics on external data.
#[derive(Debug, Clone, PartialEq)]
pub enum FaceContractError {
    /// The scene's frame count is zero.
    InvalidFrames,
    /// An id or channel that must be non-empty is empty.
    EmptyId {
        /// The field that was empty.
        field: &'static str,
    },
    /// A float field is NaN or infinite.
    NonFinite {
        /// The field carrying the non-finite value.
        field: &'static str,
    },
    /// A float field is outside its contract range.
    OutOfRange {
        /// The field out of range.
        field: &'static str,
        /// The offending value.
        value: f32,
        /// Inclusive lower bound.
        min: f32,
        /// Inclusive upper bound.
        max: f32,
    },
    /// `lid_lag_ms` exceeds [`LID_LAG_MS_MAX`].
    LidLagTooLarge {
        /// The offending value, in milliseconds.
        value_ms: u32,
    },
    /// A bounded list carries more entries than its cap.
    TooMany {
        /// The list field.
        field: &'static str,
        /// The entry count found.
        count: usize,
        /// The cap.
        max: usize,
    },
    /// A frame range starts at or after its end.
    RangeInverted {
        /// The list field the range belongs to.
        field: &'static str,
        /// Range start frame.
        start: u32,
        /// Range end frame.
        end: u32,
    },
    /// A frame range ends past the scene's frame count.
    RangeOutOfScene {
        /// The list field the range belongs to.
        field: &'static str,
        /// Range end frame.
        end: u32,
        /// The scene's frame count.
        frames: u32,
    },
    /// Two ranges in one list overlap or are out of order.
    RangesOverlap {
        /// The list field the ranges belong to.
        field: &'static str,
        /// The earlier range's end frame.
        first_end: u32,
        /// The later range's start frame.
        second_start: u32,
    },
    /// A dialogue line's cue hash is not 64 lowercase hex.
    BadCueHash,
    /// A `mat.` channel id is not in [`MATERIAL_CHANNELS`].
    UnknownMaterialChannel {
        /// The offending channel id.
        channel: String,
    },
    /// The iris pattern weights sum past 1 + tolerance.
    PatternSumExceeded {
        /// The offending sum.
        sum: f32,
    },
}

impl std::fmt::Display for FaceContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FaceContractError::InvalidFrames => {
                write!(f, "scene frame count is zero")
            }
            FaceContractError::EmptyId { field } => {
                write!(f, "{field} must not be empty")
            }
            FaceContractError::NonFinite { field } => {
                write!(f, "{field} must be finite")
            }
            FaceContractError::OutOfRange {
                field,
                value,
                min,
                max,
            } => write!(f, "{field} = {value} is outside {min}..={max}"),
            FaceContractError::LidLagTooLarge { value_ms } => {
                write!(f, "lid_lag_ms = {value_ms} exceeds {LID_LAG_MS_MAX}")
            }
            FaceContractError::TooMany { field, count, max } => {
                write!(f, "{field} carries {count} entries, cap is {max}")
            }
            FaceContractError::RangeInverted { field, start, end } => {
                write!(f, "{field} range {start}..{end} is inverted")
            }
            FaceContractError::RangeOutOfScene { field, end, frames } => {
                write!(f, "{field} range ends at {end}, scene has {frames} frames")
            }
            FaceContractError::RangesOverlap {
                field,
                first_end,
                second_start,
            } => write!(
                f,
                "{field} ranges overlap or are unsorted: end {first_end} then start {second_start}"
            ),
            FaceContractError::BadCueHash => {
                write!(f, "cue_sha256 is not 64 lowercase hex characters")
            }
            FaceContractError::UnknownMaterialChannel { channel } => {
                write!(f, "unknown material channel {channel}")
            }
            FaceContractError::PatternSumExceeded { sum } => {
                write!(f, "iris pattern weights sum to {sum}, past 1")
            }
        }
    }
}

impl std::error::Error for FaceContractError {}

/// What the gaze is pointed at. Targets and ids only — the
/// compiler resolves these to world positions per frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GazeTarget {
    /// Another actor in the scene, by spec id.
    Actor {
        /// The target actor's spec id.
        id: String,
    },
    /// A staged prop, by spec id.
    Prop {
        /// The target prop's spec id.
        id: String,
    },
    /// The active camera.
    Camera,
    /// A fixed point in stage space, metres `[x, y, z]`.
    Point {
        /// The point, in metres.
        at: [f32; 3],
    },
}

/// Hold the gaze locked at a phase of the actor's cycle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhaseLock {
    /// Cycle phase to lock at, `0.0..=1.0`.
    pub at_phase: f32,
}

/// Saccade amplitude class (compiler owns the class table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaccadeAmplitudeClass {
    /// Micro-saccades only.
    Micro,
    /// Ordinary gaze shifts.
    #[default]
    Standard,
    /// Large, deliberate shifts.
    Wide,
}

/// Saccade rate class (compiler owns the class table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaccadeRateClass {
    /// Sparse, settled gaze.
    #[default]
    Calm,
    /// Frequent shifts.
    Alert,
    /// No voluntary saccades.
    Locked,
}

/// The saccade profile of a gaze block.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaccadeProfile {
    /// Amplitude class.
    #[serde(default)]
    pub amplitude_class: SaccadeAmplitudeClass,
    /// Rate class.
    #[serde(default)]
    pub rate_class: SaccadeRateClass,
}

/// The spec's gaze block (CONTRACT.md section 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GazeBlock {
    /// What the gaze is pointed at.
    pub target: GazeTarget,
    /// Optional cycle phase lock.
    #[serde(default)]
    pub phase_lock: Option<PhaseLock>,
    /// Saccade profile.
    #[serde(default)]
    pub saccade: SaccadeProfile,
    /// Symmetric convergence amount, `0.0..=1.0`; the
    /// systems roll coupling adds on top of this floor.
    #[serde(default)]
    pub convergence: f32,
    /// Gaze lead over the face state it precedes, seconds,
    /// `0.0..=LEAD_S_MAX`; compiler default when absent.
    #[serde(default)]
    pub lead_s: Option<f32>,
}

/// Blink rate class (physiology; compiler owns the table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlinkRateClass {
    /// Ordinary resting rate.
    #[default]
    Calm,
    /// Heightened rate.
    Alert,
    /// Slow, heavy rate.
    Drowsy,
    /// Blinking suppressed (a held stare is an override;
    /// this class is the physiology default).
    LockedOpen,
}

/// Double-blink probability class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoubleBlinkClass {
    /// Never double.
    Never,
    /// Sometimes.
    #[default]
    Occasional,
    /// Often.
    Frequent,
}

/// The kind of an acting override in a blink block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlinkOverrideKind {
    /// Lids pinned open for the range.
    HeldOpen,
    /// Lids pinned closed-soft for the range.
    HeldClosed,
    /// Rapid partial blinks for the range.
    Flutter,
    /// One deliberate full blink at the range's head.
    DeliberateBlink,
}

/// One acting override: performance the author pins, over
/// the generated physiology (D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlinkOverride {
    /// Frame range `[start, end)` the override covers.
    pub frames: [u32; 2],
    /// What the lids do there.
    pub kind: BlinkOverrideKind,
}

/// The spec's blink block (CONTRACT.md section 3).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlinkBlock {
    /// Physiology rate class.
    #[serde(default)]
    pub rate_class: BlinkRateClass,
    /// Double-blink probability class.
    #[serde(default)]
    pub double_blink: DoubleBlinkClass,
    /// Lid lag behind gaze shifts, milliseconds,
    /// `0..=LID_LAG_MS_MAX`; compiler default when absent.
    #[serde(default)]
    pub lid_lag_ms: Option<u32>,
    /// Acting overrides, sorted and non-overlapping.
    #[serde(default)]
    pub overrides: Vec<BlinkOverride>,
}

/// One dialogue line (CONTRACT.md section 6, D7). The
/// compiler records `voice_asset` in provenance and never
/// judges it; voice admission is the Owner's ear-gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueLine {
    /// Frame range `[start, end)` the line spans.
    pub frames: [u32; 2],
    /// The torori voice asset id for the line.
    pub voice_asset: String,
    /// SHA-256 (64 lowercase hex) of the Rhubarb cue file
    /// the viseme bake consumed.
    pub cue_sha256: String,
}

/// Scene-level overrides of compiler coupling constants.
/// Per-beat overrides are not permitted (CONTRACT.md §5).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CouplingsOverride {
    /// Bridge lag override, seconds,
    /// `0.0..=BRIDGE_LAG_OVERRIDE_S_MAX`.
    #[serde(default)]
    pub bridge_lag_s: Option<f32>,
}

/// One actor's whole face surface in a scene spec.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceBlocks {
    /// The gaze block, if the scene directs gaze.
    #[serde(default)]
    pub gaze: Option<GazeBlock>,
    /// The blink block, if the scene directs lids.
    #[serde(default)]
    pub blink: Option<BlinkBlock>,
    /// Dialogue lines (viseme track), if any.
    #[serde(default)]
    pub dialogue: Vec<DialogueLine>,
    /// Scene-level coupling overrides.
    #[serde(default)]
    pub couplings: Option<CouplingsOverride>,
}

/// One material channel of CONTRACT.md section 4: a scalar
/// track in the clip's face group under the `mat.` prefix,
/// bound by name to a material property on the base and in
/// the engine alike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialChannel {
    /// The reserved channel id.
    pub id: &'static str,
    /// Inclusive lower bound of the channel's value.
    pub min: f32,
    /// Inclusive upper bound of the channel's value.
    pub max: f32,
}

/// The material channels of record. The three pattern
/// weights must additionally sum to <= 1 + tolerance at
/// every frame ([`validate_pattern_sum`]).
pub const MATERIAL_CHANNELS: &[MaterialChannel] = &[
    MaterialChannel {
        id: "mat.iris_emissive_hue",
        min: 0.0,
        max: 360.0,
    },
    MaterialChannel {
        id: "mat.iris_emissive_intensity",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_natural",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_heart",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_spiral",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.flush",
        min: 0.0,
        max: 1.0,
    },
];

/// What a face-group channel id is, under the contract.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FaceChannelClass {
    /// A morph-weight track; the id is a panel key name.
    Morph,
    /// A material-parameter track from [`MATERIAL_CHANNELS`].
    Material(&'static MaterialChannel),
}

/// Classify a face-group channel id. A `mat.` id not in
/// the table is rejected, so a compiler can never emit a
/// material track nothing can bind to.
pub fn classify_face_channel(channel: &str) -> Result<FaceChannelClass, FaceContractError> {
    if channel.is_empty() {
        return Err(FaceContractError::EmptyId { field: "channel" });
    }
    if channel.starts_with("mat.") {
        return MATERIAL_CHANNELS
            .iter()
            .find(|entry| entry.id == channel)
            .map(FaceChannelClass::Material)
            .ok_or_else(|| FaceContractError::UnknownMaterialChannel {
                channel: channel.to_string(),
            });
    }
    Ok(FaceChannelClass::Morph)
}

/// Validate one material channel value against its range.
pub fn validate_material_value(
    channel: &str,
    value: f32,
) -> Result<&'static MaterialChannel, FaceContractError> {
    let entry = match classify_face_channel(channel)? {
        FaceChannelClass::Material(entry) => entry,
        FaceChannelClass::Morph => {
            return Err(FaceContractError::UnknownMaterialChannel {
                channel: channel.to_string(),
            });
        }
    };
    check_range("material value", value, entry.min, entry.max)?;
    Ok(entry)
}

/// Validate the three iris pattern weights at one frame:
/// each in `0.0..=1.0`, sum <= 1 + [`PATTERN_SUM_TOLERANCE`].
pub fn validate_pattern_sum(
    natural: f32,
    heart: f32,
    spiral: f32,
) -> Result<(), FaceContractError> {
    check_range("iris pattern weight", natural, 0.0, 1.0)?;
    check_range("iris pattern weight", heart, 0.0, 1.0)?;
    check_range("iris pattern weight", spiral, 0.0, 1.0)?;
    let sum = natural + heart + spiral;
    if sum > 1.0 + PATTERN_SUM_TOLERANCE {
        return Err(FaceContractError::PatternSumExceeded { sum });
    }
    Ok(())
}

fn check_range(
    field: &'static str,
    value: f32,
    min: f32,
    max: f32,
) -> Result<(), FaceContractError> {
    if !value.is_finite() {
        return Err(FaceContractError::NonFinite { field });
    }
    if value < min || value > max {
        return Err(FaceContractError::OutOfRange {
            field,
            value,
            min,
            max,
        });
    }
    Ok(())
}

fn check_frame_ranges(
    field: &'static str,
    ranges: &[[u32; 2]],
    frames: u32,
) -> Result<(), FaceContractError> {
    let mut previous_end: Option<u32> = None;
    for range in ranges {
        let (start, end) = (range[0], range[1]);
        if start >= end {
            return Err(FaceContractError::RangeInverted { field, start, end });
        }
        if end > frames {
            return Err(FaceContractError::RangeOutOfScene { field, end, frames });
        }
        if let Some(first_end) = previous_end {
            if start < first_end {
                return Err(FaceContractError::RangesOverlap {
                    field,
                    first_end,
                    second_start: start,
                });
            }
        }
        previous_end = Some(end);
    }
    Ok(())
}

fn check_cue_hash(cue_sha256: &str) -> Result<(), FaceContractError> {
    let valid = cue_sha256.len() == 64
        && cue_sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if valid {
        Ok(())
    } else {
        Err(FaceContractError::BadCueHash)
    }
}

/// Validate one actor's face blocks against the scene's
/// frame count. Pure and total: every authoring defect the
/// contract names returns a typed [`FaceContractError`],
/// first failure wins, and no state is mutated.
pub fn validate_face_blocks(blocks: &FaceBlocks, frames: u32) -> Result<(), FaceContractError> {
    if frames == 0 {
        return Err(FaceContractError::InvalidFrames);
    }
    if let Some(gaze) = &blocks.gaze {
        match &gaze.target {
            GazeTarget::Actor { id } | GazeTarget::Prop { id } => {
                if id.is_empty() {
                    return Err(FaceContractError::EmptyId {
                        field: "gaze target id",
                    });
                }
            }
            GazeTarget::Camera => {}
            GazeTarget::Point { at } => {
                for component in at {
                    if !component.is_finite() {
                        return Err(FaceContractError::NonFinite {
                            field: "gaze target point",
                        });
                    }
                }
            }
        }
        if let Some(lock) = &gaze.phase_lock {
            check_range("phase_lock.at_phase", lock.at_phase, 0.0, 1.0)?;
        }
        check_range("gaze.convergence", gaze.convergence, 0.0, 1.0)?;
        if let Some(lead_s) = gaze.lead_s {
            check_range("gaze.lead_s", lead_s, 0.0, LEAD_S_MAX)?;
        }
    }
    if let Some(blink) = &blocks.blink {
        if let Some(lid_lag_ms) = blink.lid_lag_ms {
            if lid_lag_ms > LID_LAG_MS_MAX {
                return Err(FaceContractError::LidLagTooLarge {
                    value_ms: lid_lag_ms,
                });
            }
        }
        if blink.overrides.len() > OVERRIDES_MAX {
            return Err(FaceContractError::TooMany {
                field: "blink.overrides",
                count: blink.overrides.len(),
                max: OVERRIDES_MAX,
            });
        }
        let ranges: Vec<[u32; 2]> = blink.overrides.iter().map(|item| item.frames).collect();
        check_frame_ranges("blink.overrides", &ranges, frames)?;
    }
    if blocks.dialogue.len() > DIALOGUE_LINES_MAX {
        return Err(FaceContractError::TooMany {
            field: "dialogue",
            count: blocks.dialogue.len(),
            max: DIALOGUE_LINES_MAX,
        });
    }
    for line in &blocks.dialogue {
        if line.voice_asset.is_empty() {
            return Err(FaceContractError::EmptyId {
                field: "dialogue.voice_asset",
            });
        }
        check_cue_hash(&line.cue_sha256)?;
    }
    let line_ranges: Vec<[u32; 2]> = blocks.dialogue.iter().map(|line| line.frames).collect();
    check_frame_ranges("dialogue", &line_ranges, frames)?;
    if let Some(couplings) = &blocks.couplings {
        if let Some(bridge_lag_s) = couplings.bridge_lag_s {
            check_range(
                "couplings.bridge_lag_s",
                bridge_lag_s,
                0.0,
                BRIDGE_LAG_OVERRIDE_S_MAX,
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAMES: u32 = 336;
    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn valid_blocks() -> FaceBlocks {
        FaceBlocks {
            gaze: Some(GazeBlock {
                target: GazeTarget::Prop {
                    id: "her-monitor".to_string(),
                },
                phase_lock: Some(PhaseLock { at_phase: 0.0 }),
                saccade: SaccadeProfile::default(),
                convergence: 0.25,
                lead_s: Some(2.5),
            }),
            blink: Some(BlinkBlock {
                rate_class: BlinkRateClass::Calm,
                double_blink: DoubleBlinkClass::Occasional,
                lid_lag_ms: Some(90),
                overrides: vec![
                    BlinkOverride {
                        frames: [180, 227],
                        kind: BlinkOverrideKind::HeldClosed,
                    },
                    BlinkOverride {
                        frames: [228, 240],
                        kind: BlinkOverrideKind::DeliberateBlink,
                    },
                ],
            }),
            dialogue: vec![DialogueLine {
                frames: [48, 120],
                voice_asset: "torori/prima/line-001".to_string(),
                cue_sha256: HASH.to_string(),
            }],
            couplings: Some(CouplingsOverride {
                bridge_lag_s: Some(0.1),
            }),
        }
    }

    #[test]
    fn valid_blocks_pass() {
        assert_eq!(validate_face_blocks(&valid_blocks(), FRAMES), Ok(()));
        assert_eq!(validate_face_blocks(&FaceBlocks::default(), FRAMES), Ok(()));
    }

    #[test]
    fn json_round_trip_matches_schema_shape() {
        let text = r#"{
            "gaze": {"target": {"kind": "prop", "id": "her-monitor"},
                     "phase_lock": {"at_phase": 0.0},
                     "convergence": 0.25, "lead_s": 2.5},
            "blink": {"rate_class": "calm",
                      "overrides": [{"frames": [180, 227], "kind": "held_closed"}]},
            "dialogue": [{"frames": [48, 120],
                          "voice_asset": "torori/prima/line-001",
                          "cue_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}]
        }"#;
        let parsed: FaceBlocks = serde_json::from_str(text).expect("contract example parses");
        assert_eq!(validate_face_blocks(&parsed, FRAMES), Ok(()));
        let emitted = serde_json::to_string(&parsed).expect("serializes");
        let reparsed: FaceBlocks = serde_json::from_str(&emitted).expect("reparses");
        assert_eq!(parsed, reparsed);
    }

    #[test]
    fn raw_angles_are_rejected_at_parse() {
        // The contract's core law: mechanisms are compiler
        // output, never spec input.
        let text = r#"{"gaze": {"target": {"kind": "camera"}, "angle_deg": 12.0}}"#;
        assert!(serde_json::from_str::<FaceBlocks>(text).is_err());
        let text = r#"{"blink": {"bone_rotation": [0.0, 0.0, 0.0, 1.0]}}"#;
        assert!(serde_json::from_str::<FaceBlocks>(text).is_err());
    }

    #[test]
    fn gaze_ranges_are_checked() {
        let mut blocks = valid_blocks();
        blocks.gaze.as_mut().expect("gaze").convergence = 1.5;
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::OutOfRange {
                field: "gaze.convergence",
                ..
            })
        ));
        let mut blocks = valid_blocks();
        blocks.gaze.as_mut().expect("gaze").lead_s = Some(f32::NAN);
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::NonFinite {
                field: "gaze.lead_s"
            })
        ));
        let mut blocks = valid_blocks();
        blocks.gaze = Some(GazeBlock {
            target: GazeTarget::Actor { id: String::new() },
            phase_lock: None,
            saccade: SaccadeProfile::default(),
            convergence: 0.0,
            lead_s: None,
        });
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::EmptyId { .. })
        ));
        let mut blocks = valid_blocks();
        blocks.gaze = Some(GazeBlock {
            target: GazeTarget::Point {
                at: [0.0, f32::INFINITY, 1.4],
            },
            phase_lock: None,
            saccade: SaccadeProfile::default(),
            convergence: 0.0,
            lead_s: None,
        });
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::NonFinite { .. })
        ));
    }

    #[test]
    fn blink_overrides_must_be_sorted_disjoint_and_in_scene() {
        let mut blocks = valid_blocks();
        blocks.blink.as_mut().expect("blink").overrides[1].frames = [200, 210];
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::RangesOverlap { .. })
        ));
        let mut blocks = valid_blocks();
        blocks.blink.as_mut().expect("blink").overrides[0].frames = [227, 180];
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::RangeInverted { .. })
        ));
        let mut blocks = valid_blocks();
        blocks.blink.as_mut().expect("blink").overrides[1].frames = [300, 400];
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::RangeOutOfScene { .. })
        ));
        let mut blocks = valid_blocks();
        blocks.blink.as_mut().expect("blink").lid_lag_ms = Some(900);
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::LidLagTooLarge { value_ms: 900 })
        ));
        let mut blocks = valid_blocks();
        blocks.blink.as_mut().expect("blink").overrides = (0..=OVERRIDES_MAX)
            .map(|index| BlinkOverride {
                frames: [index as u32 * 2, index as u32 * 2 + 1],
                kind: BlinkOverrideKind::Flutter,
            })
            .collect();
        assert!(matches!(
            validate_face_blocks(&blocks, 10_000),
            Err(FaceContractError::TooMany { .. })
        ));
    }

    #[test]
    fn dialogue_lines_are_checked() {
        let mut blocks = valid_blocks();
        blocks.dialogue[0].cue_sha256 = "ABCDEF".to_string();
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::BadCueHash)
        ));
        let mut blocks = valid_blocks();
        blocks.dialogue[0].cue_sha256 = HASH.to_uppercase();
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::BadCueHash)
        ));
        let mut blocks = valid_blocks();
        blocks.dialogue.push(DialogueLine {
            frames: [100, 130],
            voice_asset: "torori/prima/line-002".to_string(),
            cue_sha256: HASH.to_string(),
        });
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::RangesOverlap {
                field: "dialogue",
                ..
            })
        ));
        let mut blocks = valid_blocks();
        blocks.dialogue[0].voice_asset = String::new();
        assert!(matches!(
            validate_face_blocks(&blocks, FRAMES),
            Err(FaceContractError::EmptyId { .. })
        ));
    }

    #[test]
    fn material_channels_classify_and_bound() {
        assert_eq!(
            classify_face_channel("Fac_Mth_Aa"),
            Ok(FaceChannelClass::Morph)
        );
        assert!(matches!(
            classify_face_channel("mat.iris_emissive_hue"),
            Ok(FaceChannelClass::Material(_))
        ));
        assert!(matches!(
            classify_face_channel("mat.bogus"),
            Err(FaceContractError::UnknownMaterialChannel { .. })
        ));
        assert!(matches!(
            classify_face_channel(""),
            Err(FaceContractError::EmptyId { .. })
        ));
        assert!(validate_material_value("mat.iris_emissive_hue", 320.0).is_ok());
        assert!(matches!(
            validate_material_value("mat.iris_emissive_hue", 400.0),
            Err(FaceContractError::OutOfRange { .. })
        ));
        assert!(matches!(
            validate_material_value("Fac_Mth_Aa", 0.5),
            Err(FaceContractError::UnknownMaterialChannel { .. })
        ));
    }

    #[test]
    fn pattern_sums_are_bounded() {
        assert_eq!(validate_pattern_sum(0.0, 1.0, 0.0), Ok(()));
        assert_eq!(validate_pattern_sum(0.2, 0.3, 0.5), Ok(()));
        assert!(matches!(
            validate_pattern_sum(0.6, 0.6, 0.0),
            Err(FaceContractError::PatternSumExceeded { .. })
        ));
        assert!(matches!(
            validate_pattern_sum(-0.1, 0.0, 0.0),
            Err(FaceContractError::OutOfRange { .. })
        ));
        assert!(matches!(
            validate_pattern_sum(f32::NAN, 0.0, 0.0),
            Err(FaceContractError::NonFinite { .. })
        ));
    }

    #[test]
    fn zero_frame_scene_is_rejected() {
        assert!(matches!(
            validate_face_blocks(&FaceBlocks::default(), 0),
            Err(FaceContractError::InvalidFrames)
        ));
    }
}
