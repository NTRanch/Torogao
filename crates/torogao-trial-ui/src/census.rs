//! The channel census: the binding check between a clip, a
//! GLB, and (optionally) a facecurves document, made VISIBLE.
//! Nothing here is silent — a wrong format, a rig mismatch,
//! and every unresolved target are census facts, listed by
//! name, and unresolved channels are excluded from playback.
//!
//! Parameter routing has three tiers, all reported per
//! channel:
//! - `direct`: the parameter name IS a GLB morph-target name.
//! - `grammar-carrier`: the parameter binds onto morph
//!   carriers through the Lana grammar binding of record
//!   (the rung-2 binder `bind_idle.py`: per-mille states,
//!   delta-from-frame-0 face params, absolute carriers).
//!   The mapping table below is that binder's `apply_frame`,
//!   transcribed — it is data about the test subject's
//!   grammar, not a hardcoded channel list: the census and
//!   the sliders are still generated from the clip's own
//!   channels, and a parameter with no carrier falls through
//!   to the next tier.
//! - `state-only`: a grammar state with no morph carrier in
//!   the binder (it drives other channels at authoring time).
//!   Its slider still exists; moving it changes no pixels,
//!   and the census says so.
//!
//! Two further parameters, `skin_flush` and `skin_sheen`,
//! are `material-carrier`: the binder drives the Skin
//! material with them. The render3d still backend has no
//! per-frame material uniform for that, so the viewer lists
//! them as routed-but-not-applied rather than pretending
//! they render.

#![forbid(unsafe_code)]

use serde::Serialize;

use crate::clip2::{Clip2, TargetKind};
use crate::face::FaceCurves;

/// Rig-pin check outcome for a clip against a GLB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RigCheck {
    /// `clip.rig` equals the expected pin.
    Match,
    /// `clip.rig` differs from the expected pin: playback refused.
    Mismatch,
    /// No expected pin was supplied: the hash is reported,
    /// unverified. Playback is allowed but flagged.
    NoPinSupplied,
}

/// How one parameter channel reaches pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamRoute {
    /// Name is a morph-target name.
    Direct,
    /// Binds through the grammar carrier table.
    GrammarCarrier,
    /// Binds to a material, not a morph (not applied by the
    /// still backend; listed, never hidden).
    MaterialCarrier,
    /// No carrier: an authoring-time grammar state.
    StateOnly,
}

/// Census record for one clip channel.
#[derive(Debug, Clone, Serialize)]
pub struct ChannelCensus {
    /// Channel index in file order.
    pub index: usize,
    /// `joint` or `parameter`.
    pub kind: String,
    /// Target name.
    pub name: String,
    /// Target property.
    pub property: String,
    /// Value components per key.
    pub components: usize,
    /// Key count.
    pub keys: usize,
    /// Per-component minimum over keys.
    pub key_min: Vec<f64>,
    /// Per-component maximum over keys.
    pub key_max: Vec<f64>,
    /// True when the target resolves (joint node exists, or
    /// the parameter routes somewhere visible).
    pub resolved: bool,
    /// Parameter routing tier (parameters only).
    pub route: Option<ParamRoute>,
    /// Morph carriers the channel drives, by name.
    pub carriers: Vec<String>,
}

/// One GLB morph target not covered by any parameter channel:
/// it gets its own `[0, 1]` slider at its GLB default weight.
#[derive(Debug, Clone, Serialize)]
pub struct MorphCensus {
    /// Mesh index in the GLB.
    pub mesh: usize,
    /// Mesh name.
    pub mesh_name: String,
    /// Morph target name.
    pub name: String,
    /// GLB default weight.
    pub default_weight: f32,
}

/// The full census for a rig-mode load.
#[derive(Debug, Clone, Serialize)]
pub struct RigCensus {
    /// Always `rig`.
    pub kind: String,
    /// GLB path or label.
    pub model: String,
    /// GLB node names count.
    pub glb_nodes: usize,
    /// GLB skin joint count.
    pub glb_joints: usize,
    /// Clip path or label.
    pub clip: Option<String>,
    /// Clip `format`, verbatim.
    pub clip_format: Option<String>,
    /// True when the format is exactly `torogao-motion-clip/2`.
    pub format_ok: bool,
    /// Clip name.
    pub clip_name: Option<String>,
    /// Authored rate numerator.
    pub rate_num: Option<u32>,
    /// Authored rate denominator.
    pub rate_den: Option<u32>,
    /// Clip range start.
    pub range_start: Option<i64>,
    /// Clip range end.
    pub range_end: Option<i64>,
    /// Clip loop start.
    pub loop_start: Option<i64>,
    /// Clip loop end.
    pub loop_end: Option<i64>,
    /// The clip's rig hash, verbatim.
    pub clip_rig: Option<String>,
    /// The expected pin the hash was checked against.
    pub expected_rig_pin: Option<String>,
    /// The rig check outcome.
    pub rig_check: RigCheck,
    /// True when playback may proceed (format ok, no mismatch).
    pub playback_allowed: bool,
    /// Total channels.
    pub channels_total: usize,
    /// Joint channel count.
    pub joint_channels: usize,
    /// Parameter channel count.
    pub parameter_channels: usize,
    /// Per-channel census, file order.
    pub channels: Vec<ChannelCensus>,
    /// Unresolved target names, listed — never dropped silently.
    pub unresolved_targets: Vec<String>,
    /// Morph targets with their own sliders.
    pub morph_sliders: Vec<MorphCensus>,
    /// Facecurves path or label, when loaded.
    pub facecurves: Option<String>,
    /// Facecurves channels routed onto a morph or parameter.
    pub facecurves_routed: Vec<String>,
    /// Facecurves channels with no route, listed by name.
    pub facecurves_unrouted: Vec<String>,
}

/// The grammar carrier table: parameter name ->
/// (route, carriers). Transcribed from the binder of record
/// (`bind_idle.py`, `apply_frame`); see the module docs.
#[must_use]
pub fn grammar_route(param: &str) -> Option<(ParamRoute, Vec<String>)> {
    let carriers: &[&str] = match param {
        "eyelid_aperture" => &["Fac_Eye_Close", "Fac_Eye_L_Open", "Fac_Eye_R_Open"],
        "brow_raise" => &["Fac_Ebr_Up", "Fac_Ebr_Relax"],
        "brow_angle" => &["Fac_Ebr_Sad"],
        "mouth_open" => &["Fac_Mth_Open"],
        "mouth_shape" => &["Fac_Mth_Smile"],
        "pupil_dilate" => &["Fac_Pupil_Dilate"],
        "eye_gloss" => &["Fac_Eye_Gloss"],
        "tear_sheen" => &["Fac_Tear_Sheen"],
        "blush_intensity" => &["Fac_Blush"],
        "blush_spread" => &["Fac_Blush_Spread"],
        "hair_swing_l" => &["Hair_Swing_L"],
        "hair_swing_r" => &["Hair_Swing_R"],
        "hair_swing_b" => &["Hair_Swing_B"],
        "hair_part" => &["Hair_Part"],
        "hair_wave" => &["Hair_Wave"],
        "bust_settle" => &["Bust_Settle"],
        "bust_lift" => &["Bust_Lift"],
        "bust_press" => &["Bust_Press"],
        "skin_flush" | "skin_sheen" => {
            return Some((ParamRoute::MaterialCarrier, Vec::new()));
        }
        _ => return None,
    };
    Some((
        ParamRoute::GrammarCarrier,
        carriers.iter().map(|s| (*s).to_string()).collect(),
    ))
}

/// Inputs for [`build_rig_census`], bundled so the builder
/// stays a single contract (Tiger Style: options structs
/// over long positional lists).
pub struct RigCensusInputs<'a> {
    /// GLB path or label.
    pub model_label: &'a str,
    /// GLB node count.
    pub glb_nodes: usize,
    /// GLB skin joint count.
    pub glb_joints: usize,
    /// Every GLB node name.
    pub node_names: &'a [String],
    /// Every morph target in the GLB, with defaults.
    pub morphs: &'a [MorphCensus],
    /// Clip path or label, when a clip is loaded.
    pub clip_label: Option<&'a str>,
    /// The loaded clip, when any.
    pub clip: Option<&'a Clip2>,
    /// The rig hash the caller pins against (the canon pin
    /// for the test subject), when supplied.
    pub expected_pin: Option<&'a str>,
    /// Facecurves path or label, when loaded.
    pub face_label: Option<&'a str>,
    /// The loaded facecurves document, when any.
    pub face: Option<&'a FaceCurves>,
}

/// Build the census for a loaded GLB + clip (+ facecurves).
#[must_use]
pub fn build_rig_census(inputs: RigCensusInputs<'_>) -> RigCensus {
    let model_label = inputs.model_label;
    let glb_nodes = inputs.glb_nodes;
    let glb_joints = inputs.glb_joints;
    let node_names = inputs.node_names;
    let morphs = inputs.morphs;
    let clip_label = inputs.clip_label;
    let clip = inputs.clip;
    let expected_pin = inputs.expected_pin;
    let face_label = inputs.face_label;
    let face = inputs.face;
    let morph_name_set: Vec<&str> = morphs.iter().map(|m| m.name.as_str()).collect();
    let mut census = RigCensus {
        kind: "rig".to_string(),
        model: model_label.to_string(),
        glb_nodes,
        glb_joints,
        clip: clip_label.map(str::to_string),
        clip_format: None,
        format_ok: false,
        clip_name: None,
        rate_num: None,
        rate_den: None,
        range_start: None,
        range_end: None,
        loop_start: None,
        loop_end: None,
        clip_rig: None,
        expected_rig_pin: expected_pin.map(str::to_string),
        rig_check: RigCheck::NoPinSupplied,
        playback_allowed: false,
        channels_total: 0,
        joint_channels: 0,
        parameter_channels: 0,
        channels: Vec::new(),
        unresolved_targets: Vec::new(),
        morph_sliders: Vec::new(),
        facecurves: face_label.map(str::to_string),
        facecurves_routed: Vec::new(),
        facecurves_unrouted: Vec::new(),
    };
    let Some(clip) = clip else {
        census.morph_sliders = morphs.to_vec();
        if let Some(face) = face {
            for ch in &face.channels {
                if morph_name_set.contains(&ch.name.as_str()) {
                    census.facecurves_routed.push(ch.name.clone());
                } else {
                    census.facecurves_unrouted.push(ch.name.clone());
                }
            }
        }
        return census;
    };
    census.clip_format = Some(clip.format.clone());
    census.format_ok = clip.format_ok();
    census.clip_name = Some(clip.name.clone());
    census.rate_num = Some(clip.rate.num);
    census.rate_den = Some(clip.rate.den);
    census.range_start = Some(clip.range.start);
    census.range_end = Some(clip.range.end);
    census.loop_start = Some(clip.loop_range.start);
    census.loop_end = Some(clip.loop_range.end);
    census.clip_rig = Some(clip.rig.clone());
    census.rig_check = match expected_pin {
        Some(pin) if pin == clip.rig => RigCheck::Match,
        Some(_) => RigCheck::Mismatch,
        None => RigCheck::NoPinSupplied,
    };
    census.playback_allowed = census.format_ok && census.rig_check != RigCheck::Mismatch;
    census.channels_total = clip.channels.len();
    census.joint_channels = clip.joint_count();
    census.parameter_channels = clip.parameter_count();

    let mut covered_morphs: Vec<String> = Vec::new();
    for (index, ch) in clip.channels.iter().enumerate() {
        let range = ch.key_range();
        let (resolved, route, carriers) = match ch.target.kind {
            TargetKind::Joint => {
                let ok = node_names.iter().any(|n| n == &ch.target.name);
                (ok, None, Vec::new())
            }
            TargetKind::Parameter => {
                if morph_name_set.contains(&ch.target.name.as_str()) {
                    covered_morphs.push(ch.target.name.clone());
                    (true, Some(ParamRoute::Direct), vec![ch.target.name.clone()])
                } else if let Some((route, carriers)) = grammar_route(&ch.target.name) {
                    for c in &carriers {
                        covered_morphs.push(c.clone());
                    }
                    (true, Some(route), carriers)
                } else {
                    (true, Some(ParamRoute::StateOnly), Vec::new())
                }
            }
        };
        if !resolved {
            census.unresolved_targets.push(ch.target.name.clone());
        }
        census.channels.push(ChannelCensus {
            index,
            kind: match ch.target.kind {
                TargetKind::Joint => "joint".to_string(),
                TargetKind::Parameter => "parameter".to_string(),
            },
            name: ch.target.name.clone(),
            property: ch.target.property.clone(),
            components: ch.components(),
            keys: ch.keys.len(),
            key_min: range.iter().map(|r| r.0).collect(),
            key_max: range.iter().map(|r| r.1).collect(),
            resolved,
            route,
            carriers,
        });
    }
    // Morph sliders: every morph not covered by a parameter
    // channel (directly or as a grammar carrier).
    census.morph_sliders = morphs
        .iter()
        .filter(|m| !covered_morphs.contains(&m.name))
        .cloned()
        .collect();
    // Facecurves routing: a channel routes when its name is a
    // morph target or a clip parameter; else it is listed.
    if let Some(face) = face {
        let param_names: Vec<&str> = clip
            .channels
            .iter()
            .filter(|c| c.target.kind == TargetKind::Parameter)
            .map(|c| c.target.name.as_str())
            .collect();
        for ch in &face.channels {
            if morph_name_set.contains(&ch.name.as_str()) || param_names.contains(&ch.name.as_str())
            {
                census.facecurves_routed.push(ch.name.clone());
            } else {
                census.facecurves_unrouted.push(ch.name.clone());
            }
        }
    }
    census
}
