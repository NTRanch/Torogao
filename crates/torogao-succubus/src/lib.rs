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
//! R3 recovered 2026-12-21 — all 1,168 subsounds decoded by
//! fathom's native decode_fsb5; since the Act 1 re-point,
//! 2026-12-24, the voice pick is GUID-exact over the
//! strings-bank-resolved table, and only the nine
//! LINE_VOICE_UNSHIPPED events sound nothing, as the shipped
//! original itself cannot sound them); the stage renderer
//! presents the recovered Spine skeletons through the landed
//! compositor (parity cure C7, 2026-12-24 — the earlier
//! estate-pixel-art renderer is superseded); the world
//! population is the estate fallback in `world_data` until
//! the C3 tile extraction supersedes it (the original's
//! 13,879-tile Tilemap values were never extracted by the
//! earlier acts; the C3 census is the cure in flight);
//! the player sheet is recovered (C1 mining over the full
//! 17,433-payload FSM layer), and numbers the recovery did
//! not reach are `ESTATE_*` design values, named where used.

pub mod autoplay;
pub mod game;
pub mod spine_render;
pub mod spine_stage;
pub mod world_data;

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
