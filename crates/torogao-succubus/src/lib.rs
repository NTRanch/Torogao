//! torogao-succubus — the playable clean-room build of
//! "Succubus Successor: Delilah's Juicy Journey" (Leg C of the
//! pixel-art full-RE programme).
//!
//! A native 2D side-scrolling action build over
//! `torogao-succubus-core`: title → stage play (walk / jump /
//! dash) across the seven named areas, combat through the
//! Shot / Sword / Fan attack-pod families and the 9 recovered
//! weapon skins, the charm + sex-extract loop against the 6
//! enemy classes at the measured thresholds, the 34-achievement
//! set, dialogue playback over the recovered 60-group /
//! 575-line wiring with the 13 expression states and the
//! exclusive-voice-channel model, guarded save slots, and the
//! R18 filter applying the recovered per-locale buckets at
//! display time.
//!
//! Named reductions (never silent): audio is sounded from
//! the decoded banks when the front-end is given
//! SUCCUBUS_AUDIO_DIR, and modelled-only otherwise (residual
//! R3 recovered 2026-12-21 - all 1,168 subsounds decoded by
//! fathom's native decode_fsb5; the FMOD event-GUID-exact
//! voice pick remains unrecovered, so voice cues are estate
//! picks inside the speaker's recovered CV family); the
//! recovered Spine skeletons are parsed into playable
//! animation data (`spine_stage`, residual R2 discharged
//! 2026-12-21) and proven by the `spine-proof` capture,
//! while the stage renderer still draws estate pixel art
//! by choice; the stage
//! layout is an estate layout spanning the named areas, built
//! over the Tilemap census, not a tile-for-tile copy (the tile
//! payload values are in the R1 tail); enemy tuning for the
//! covered classes is the recovered STATS layer, and numbers
//! the recovery did not reach are `ESTATE_*` design values.

pub mod autoplay;
pub mod game;
pub mod spine_stage;

use torogao_succubus_core::CHARACTER_ACTIONS;
use torogao_succubus_core::values::DIALOG_WIRING;

/// Estate fallback dialogue text for a recovered group, used
/// when the seat's recovered text has not been loaded by the
/// front-end: one estate line per wired line, naming the
/// wiring (speaker slot + expression state) instead of
/// inventing script. The recovered verbatim text stays in the
/// seat per the record fence; the player loads it at runtime
/// from `SUCCUBUS_SETTINGS_JSON` when that env is set.
pub fn fallback_texts(group_index: usize) -> Vec<String> {
    let group = &DIALOG_WIRING[group_index];
    group
        .lines
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let emote = CHARACTER_ACTIONS
                .get(w.emote0 as usize)
                .copied()
                .unwrap_or("Null");
            format!(
                "[recovered line {}/{} · speaker slot {} · expression {}]",
                i + 1,
                group.lines.len(),
                w.speakers[0],
                emote
            )
        })
        .collect()
}
