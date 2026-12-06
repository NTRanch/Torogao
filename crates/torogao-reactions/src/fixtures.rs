//! Fixtures built from the measured parameters in each game's
//! programme RECORD.md. Every fixture states its evidence grain:
//! values the record measures are reproduced exactly; structure the
//! record measures without values is reproduced as structure with
//! estate-authored placeholder content, labelled as such.

use crate::loyalty::{LoyaltyBand, LoyaltyMeter};
use crate::portrait::{ExpressionEntry, PortraitTable, TimedTrigger};
use crate::skit::{
    FrameRange, PRONOUNCE_EVENT, PoseData, PronounceEvent, Rate, SKIT_PRNG_ID, SKIT_TAKE_FORMAT,
    SkitParams, SkitTake, StochasticBlock,
};
use crate::voice_lottery::{FiveLevelScale, ScaleLevel, VoicePack};
use crate::voicebox::VoiceboxTable;
use std::collections::BTreeMap;

/// Game #16 — portrait expression table.
///
/// Measured exactly (RECORD.md §3): damage → hurt 0.5 s; dash →
/// excited 0.4 s; death → grim 999 s. The record names the indices
/// normal / excited / hurt / grim / surprised / scared ("7+") without
/// numeric assignments; the index numbers below are this fixture's
/// own assignment in the order the record names them, and the gate
/// asserts the measured (event, expression, duration) triples, not
/// the numbering.
pub fn annika_portrait_table() -> PortraitTable {
    let names = ["normal", "excited", "hurt", "grim", "surprised", "scared"];
    PortraitTable {
        expressions: names
            .iter()
            .enumerate()
            .map(|(i, n)| ExpressionEntry {
                index: i as u32,
                name: n.to_string(),
            })
            .collect(),
        triggers: vec![
            TimedTrigger {
                event: "damage".into(),
                expression: "hurt".into(),
                duration_s: 0.5,
            },
            TimedTrigger {
                event: "dash".into(),
                expression: "excited".into(),
                duration_s: 0.4,
            },
            TimedTrigger {
                event: "death".into(),
                expression: "grim".into(),
                duration_s: 999.0,
            },
        ],
        base: "normal".into(),
    }
}

/// Game #15 — a CV_Profile-style voice pack. Structure measured
/// (packs of clips drawn by lottery / stepped by sequence); clip ids
/// are estate placeholders, NOT source content.
pub fn blackshadow_voice_pack() -> VoicePack {
    VoicePack {
        profile: "estate-fixture-profile".into(),
        clips: (0..6).map(|i| format!("estate-clip-{i}")).collect(),
    }
}

/// Game #15 — the 5-level scale structure (favourability / nympho
/// shape). Level count and the per-level text + slider-colour pairing
/// are measured structure; the texts and colours are estate-authored
/// placeholders — the source values sit behind the IL2CPP gap
/// (standing commission ④) and are NOT claimed here.
pub fn blackshadow_five_level_scale(stat: &str) -> FiveLevelScale {
    let texts = ["level-0", "level-1", "level-2", "level-3", "level-4"];
    let colours = [
        [0.2, 0.2, 0.2],
        [0.2, 0.4, 0.8],
        [0.2, 0.7, 0.4],
        [0.9, 0.7, 0.2],
        [0.9, 0.3, 0.3],
    ];
    FiveLevelScale {
        stat: stat.into(),
        max: 100.0,
        levels: texts
            .iter()
            .zip(colours.iter())
            .map(|(t, c)| ScaleLevel {
                text: t.to_string(),
                slider_rgb: *c,
            })
            .collect(),
    }
}

/// Game #17 — the faithful skit take (Tier-1 document). The four
/// parameters are the measured plugin defaults (RECORD.md §12:
/// `blinkFrame` 4, `minFrame` 20, `maxFrame` 240,
/// `animationFrame` 9 — the title ships no per-title tuning). The
/// 19-pose table reproduces the censused pose-data shape exactly:
/// blinkKind 1 ×12 / −1 ×7 with `blinkIds` lengths {5 ×8, 3 ×3,
/// 7 ×1, null ×7}; lipSyncKind 2 ×11 / −1 ×8 with `lipSyncIds`
/// lengths {4 ×6, 3 ×3, 2 ×1, 1 ×1, null ×8}. The id values and
/// pose names are estate-authored placeholders in that shape —
/// the census measured lengths and kinds, not the title's ids.
/// The seed is the fixture's seed of record.
pub fn apocalypse_skit_take() -> SkitTake {
    // (blinkIds length, lipSyncIds length) per pose, in census
    // shape; None = the channel is disabled for that pose.
    let shapes: [(Option<usize>, Option<usize>); 19] = [
        (Some(5), Some(4)),
        (Some(5), Some(4)),
        (Some(5), Some(4)),
        (Some(5), Some(4)),
        (Some(5), Some(4)),
        (Some(5), Some(4)),
        (Some(5), Some(3)),
        (Some(5), Some(3)),
        (Some(3), Some(3)),
        (Some(3), Some(2)),
        (Some(3), Some(1)),
        (Some(7), None),
        (None, None),
        (None, None),
        (None, None),
        (None, None),
        (None, None),
        (None, None),
        (None, None),
    ];
    let mut poses = BTreeMap::new();
    for (i, (blink_len, lip_len)) in shapes.iter().enumerate() {
        let p = i as i64;
        poses.insert(
            format!("estate-pose-{i:02}"),
            PoseData {
                blink_kind: if blink_len.is_some() { 1 } else { -1 },
                lip_sync_kind: if lip_len.is_some() { 2 } else { -1 },
                blink_ids: blink_len.map(|n| (0..n as i64).map(|k| 100 + 10 * p + k).collect()),
                lip_sync_ids: lip_len.map(|n| (0..n as i64).map(|k| 500 + 10 * p + k).collect()),
                base_id: p,
            },
        );
    }
    let pose = "estate-pose-00".to_string();
    let events = [120u64, 150, 155, 400, 400, 2000]
        .iter()
        .map(|&frame| PronounceEvent {
            frame,
            kind: PRONOUNCE_EVENT.to_string(),
            pose: pose.clone(),
        })
        .collect();
    SkitTake {
        format: SKIT_TAKE_FORMAT.to_string(),
        name: "apocalypse-skit-take-17".to_string(),
        rate: Rate { num: 60, den: 1 },
        range: FrameRange {
            start: 0,
            end: 3599,
        },
        rig: "estate-fixture-rig-17".to_string(),
        pose,
        stochastic: StochasticBlock {
            prng: SKIT_PRNG_ID.to_string(),
            seed: 0x17_5EED,
            params: SkitParams::measured(),
        },
        poses,
        events,
    }
}

/// Game #5 — voicebox routing table. Measured exactly (RECORD.md
/// §§2–3): packs {GhostFemale, female01, female02, male01} ×
/// categories {damage, laugh, moan}. Slot ids are estate
/// placeholders in the measured pack/category shape.
pub fn deck_of_hex_voiceboxes() -> VoiceboxTable {
    let packs = ["GhostFemale", "female01", "female02", "male01"];
    let cats = ["damage", "laugh", "moan"];
    let mut map = BTreeMap::new();
    for p in packs {
        let mut cat_map = BTreeMap::new();
        for c in cats {
            cat_map.insert(c.to_string(), vec![format!("{p}/{c}/estate-clip-0")]);
        }
        map.insert(p.to_string(), cat_map);
    }
    VoiceboxTable { packs: map }
}

/// Game #7 — loyalty meter. Measured relation (RECORD.md §4):
/// loyalty read against `maxValueGold`, shopkeeper reaction driven
/// by the meter. Band thresholds are estate fixture data — the
/// record carries no source thresholds.
pub fn aura_loyalty_meter() -> LoyaltyMeter {
    LoyaltyMeter {
        loyalty: 0.0,
        max_value_gold: 1000.0,
        bands: vec![
            LoyaltyBand {
                min_fraction: 0.0,
                reaction: "neutral".into(),
            },
            LoyaltyBand {
                min_fraction: 0.5,
                reaction: "pleased".into(),
            },
            LoyaltyBand {
                min_fraction: 1.0,
                reaction: "devoted".into(),
            },
        ],
    }
}
