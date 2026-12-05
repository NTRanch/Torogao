//! Fixtures built from the measured parameters in each game's
//! programme RECORD.md. Every fixture states its evidence grain:
//! values the record measures are reproduced exactly; structure the
//! record measures without values is reproduced as structure with
//! estate-authored placeholder content, labelled as such.

use crate::loyalty::{LoyaltyBand, LoyaltyMeter};
use crate::portrait::{ExpressionEntry, PortraitTable, TimedTrigger};
use crate::skit::{BlinkParams, LipSyncParams, SkitFaceParams};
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

/// Game #17 — skit face parameters. MECHANISM fixture only: the
/// values are estate defaults; the measured source values live in
/// the primo seat's `dataEx/TRPSkitData.json`, unreachable from this
/// lane, and are not claimed here.
pub fn apocalypse_skit_params() -> SkitFaceParams {
    SkitFaceParams {
        blink: BlinkParams {
            interval_s: 3.0,
            closed_s: 0.12,
        },
        lip_sync: LipSyncParams {
            open_amplitude: 0.8,
            rate_hz: 6.0,
        },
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
