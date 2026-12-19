//! SX scenes and frozen scene specs (S4).
//!
//! Sexy state tables (per-controller state→frozen-clip, names from
//! the verified m_TOS census), the 17 frozen ConfTimeline scenes
//! (data files in `crates/torogao-hypnosis/data/scenes/`, in the
//! torogao-general `torogao-scene-spec/1` format), ConfFace face
//! states, ConfSxEventFace beat→face pairs, the ConfSxEvent loose-
//! Timeline references, and the G-S4-1 `FunJustPlaySXAni` call
//! sites. See `scenes_data.rs` for provenance of every table.

use torogao_scene_spec::{FrozenClip, SceneSpec, SexyStateTable};

/// All 17 SEX-named controllers' state tables (6 ConfNPC families
/// carry character bindings; the other 11 are censused identically
/// and carry no ConfNPC characters).
pub fn sexy_tables() -> &'static [SexyStateTable] {
    crate::scenes_data::SEXY_TABLES
}

/// The 314 distinct AnimationClip names as frozen clip specs.
pub fn all_clips() -> &'static [FrozenClip] {
    crate::scenes_data::ALL_CLIPS_314
}

/// The gate list of record: 168 combined state∪clip names over all
/// 17 SEX controllers (154 states + 142 clips).
pub fn gate_combined() -> &'static [&'static str] {
    crate::scenes_data::GATE_COMBINED_168
}

/// ConfFace's 26 named face states. Rule-10 note: these are data-
/// side named states; expression stills judgement is the Owner's
/// at review — this module claims presence + mapping completeness
/// only.
pub fn face_states() -> &'static [&'static str] {
    crate::scenes_data::CONF_FACES_26
}

/// ConfSxEventFace beat→face pairs: (beat_id, event_id, face_a, face_b).
pub fn sx_event_face_beats() -> &'static [(&'static str, &'static str, &'static str, &'static str)] {
    crate::scenes_data::SX_EVENT_FACE_BEATS
}

/// Face components referenced by the beat table that are not
/// ConfFace IDs (source carries them as face-component names).
pub fn beat_face_components() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (_, _, a, b) in sx_event_face_beats() {
        for f in [*a, *b] {
            if !out.contains(&f) {
                out.push(f);
            }
        }
    }
    out
}

/// G-S4-1 call sites: (CharID, Data) for every `FunJustPlaySXAni`
/// node. Resolution (decompiled source, g3/full/FunJustPlaySXAni.cs):
/// the Data value is looked up as a ConfTimeline ID; none of the
/// three values is one, so the source call is a silent no-op. The
/// build mirrors that: `resolve_just_play` returns `None` for them.
pub fn just_play_call_sites() -> &'static [(&'static str, &'static str)] {
    crate::scenes_data::JUST_PLAY_SX_ANI_CALL_SITES
}

/// Resolve a `FunJustPlaySXAni` Data value against the frozen
/// ConfTimeline scene IDs, exactly as the source does.
pub fn resolve_just_play(data_value: &str, scene_ids: &[&str]) -> Option<String> {
    if scene_ids.contains(&data_value) {
        Some(data_value.to_string())
    } else {
        None
    }
}

/// Parse + play a frozen scene file's text; twin-run identical.
pub fn play_scene_text(text: &str) -> Result<String, String> {
    Ok(SceneSpec::parse(text)?.play())
}
