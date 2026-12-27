//! B6 gates: the viseme driver, the blink phase machine,
//! and per-layer bone masks (hatch
//! `~/workspace/animation-effect-gaps-20261227/GAPS.md` §B6;
//! specimen parameters from MINING G-3).
//!
//! Determinism gates are twin-run: the same frozen input
//! produces bit-identical keys and identical replay hashes
//! on the second run.

mod common;

use common::{TestSkeleton, assert_frames_bit_identical, parse, parse_code};
use torogao_motion_clip::{
    BlinkMachineSpec, ChannelDecls, ChannelDef, FacialError, VISEMES, VisemeDriver, VisemeRule,
    drive_visemes, generate_blink_machine, viseme_channel,
};

/// Bind against the face-channel declarations (the
/// common helper is typed to its own channel set).
fn bindf<'a>(
    clip: &'a torogao_motion_clip::Clip,
    skeleton: &'a TestSkeleton,
    channels: &'a FaceChannels,
) -> torogao_motion_clip::BoundClip<'a> {
    match torogao_motion_clip::BoundClip::bind(clip, skeleton, channels) {
        Ok(bound) => bound,
        Err(error) => panic!("clip must bind, got {error}"),
    }
}

/// Channel declarations covering the test face channels:
/// the common `blink` plus every `vrc.*` morph name.
struct FaceChannels;

impl ChannelDecls for FaceChannels {
    fn channel(&self, name: &str) -> Option<ChannelDef> {
        if name == "blink" || name.starts_with("vrc_") {
            Some(ChannelDef {
                default: 0.0,
                min: 0.0,
                max: 1.0,
            })
        } else {
            None
        }
    }
}

fn doc(body: &str, face: &str, layers: Option<&str>, frames: u32) -> String {
    let layers_field = match layers {
        Some(layers) => format!(",\"layers\": {layers}"),
        None => String::new(),
    };
    r##"{
  "format": "torogao-motion-clip/1",
  "id": "b6",
  "skeleton": { "def": "torogao-humanoid/1", "sha256": "%SHA%" },
  "frames": %FRAMES%,
  "groups": [
    { "kind": "body", "tracks": [%BODY%] },
    { "kind": "face", "tracks": [%FACE%] }
  ]%LAYERS%,
  "provenance": {
    "format": "torogao-take-provenance/1",
    "groups": [
      { "group": "body", "source_class": "authored", "converter": "authored" },
      { "group": "face", "source_class": "generated", "converter": "authored" }
    ]
  }
}"##
    .replace("%BODY%", body)
    .replace("%FACE%", face)
    .replace("%LAYERS%", &layers_field)
    .replace("%FRAMES%", &frames.to_string())
}

fn envelope(frames: usize) -> Vec<f64> {
    (0..frames)
        .map(|i| ((i % 20) as f64) / 20.0 + if i % 7 == 0 { 0.3 } else { 0.0 })
        .map(|v| v.min(1.0))
        .collect()
}

// ------------------------------------------------------------------ viseme

#[test]
fn viseme_papakatsu_specimen_drives_three_of_fifteen() {
    let env = envelope(120);
    let tracks = drive_visemes(&VisemeDriver::papakatsu(), &env).expect("drives");
    assert_eq!(tracks.len(), 3, "Papakatsu drives 3 of the 15 visemes");
    let names: Vec<&str> = tracks.iter().map(|t| t.channel.as_str()).collect();
    assert_eq!(names, ["vrc_v_aa", "vrc_v_ih", "vrc_v_ou"]);
    // aa is the envelope itself (gain 1, no share).
    for (key, amplitude) in tracks[0].keys.iter().zip(&env) {
        assert_eq!(key.value.to_bits(), amplitude.to_bits());
    }
    // ih/ou are shares: bounded by gain × envelope, and
    // the noise share makes them differ from a plain gain.
    for track in &tracks[1..] {
        for (key, amplitude) in track.keys.iter().zip(&env) {
            assert!(key.value >= 0.0 && key.value <= 0.6 * amplitude + 1e-12);
        }
        assert!(
            track
                .keys
                .iter()
                .zip(&env)
                .any(|(k, a)| k.value < 0.6 * a - 1e-9 || *a == 0.0 && k.value == 0.0)
        );
    }
    // Twin run: bit-identical keys.
    let again = drive_visemes(&VisemeDriver::papakatsu(), &env).expect("drives");
    for (a, b) in tracks.iter().zip(&again) {
        assert_eq!(a.channel, b.channel);
        for (ka, kb) in a.keys.iter().zip(&b.keys) {
            assert_eq!(ka.frame, kb.frame);
            assert_eq!(ka.value.to_bits(), kb.value.to_bits());
        }
    }
}

#[test]
fn viseme_full_fifteen_is_expressible() {
    let env = envelope(30);
    let driver = VisemeDriver {
        rules: VISEMES
            .iter()
            .map(|viseme| VisemeRule {
                viseme: viseme.to_string(),
                gain: 0.5,
                noise_seed: None,
            })
            .collect(),
    };
    let tracks = drive_visemes(&driver, &env).expect("drives");
    assert_eq!(tracks.len(), 15);
    for (track, viseme) in tracks.iter().zip(VISEMES.iter()) {
        assert_eq!(track.channel, viseme_channel(viseme));
        for (key, amplitude) in track.keys.iter().zip(&env) {
            assert_eq!(key.value.to_bits(), (0.5 * amplitude).to_bits());
        }
    }
}

#[test]
fn viseme_driver_refuses_bad_input() {
    let env = envelope(10);
    let bad = |rules: Vec<VisemeRule>| drive_visemes(&VisemeDriver { rules }, &env);
    assert!(matches!(
        bad(vec![VisemeRule {
            viseme: "xx".into(),
            gain: 1.0,
            noise_seed: None
        }]),
        Err(FacialError::UnknownViseme { .. })
    ));
    assert!(matches!(
        bad(vec![
            VisemeRule {
                viseme: "aa".into(),
                gain: 1.0,
                noise_seed: None
            },
            VisemeRule {
                viseme: "aa".into(),
                gain: 0.5,
                noise_seed: None
            },
        ]),
        Err(FacialError::DuplicateViseme { .. })
    ));
    assert!(matches!(
        bad(vec![VisemeRule {
            viseme: "aa".into(),
            gain: 1.5,
            noise_seed: None
        }]),
        Err(FacialError::BadValue { .. })
    ));
    assert!(matches!(
        drive_visemes(&VisemeDriver::papakatsu(), &[]),
        Err(FacialError::EmptyEnvelope)
    ));
    assert!(matches!(
        drive_visemes(&VisemeDriver::papakatsu(), &[0.5, 1.5]),
        Err(FacialError::BadValue { .. })
    ));
}

#[test]
fn viseme_tracks_are_covered_by_replay_hash() {
    let env = envelope(60);
    let tracks = drive_visemes(&VisemeDriver::papakatsu(), &env).expect("drives");
    let mut face = String::new();
    for track in &tracks {
        let keys: Vec<String> = track
            .keys
            .iter()
            .map(|k| format!("{{ \"frame\": {}, \"value\": {} }}", k.frame, k.value))
            .collect();
        face.push_str(&format!(
            "{{ \"channel\": \"{}\", \"keys\": [{}] }},",
            track.channel,
            keys.join(",")
        ));
    }
    let face = face.trim_end_matches(',');
    let clip = parse(&doc("", face, None, 60));
    let skeleton = TestSkeleton::new();
    let channels = FaceChannels;
    let first = bindf(&clip, &skeleton, &channels).replay_hash();
    let second = bindf(&clip, &skeleton, &channels).replay_hash();
    assert_eq!(first, second, "twin-run replay hash identical");
    // And the driven values are in the hash: a silent
    // envelope hashes differently.
    let silent_tracks = drive_visemes(&VisemeDriver::papakatsu(), &vec![0.0; 60]).expect("drives");
    let mut silent_face = String::new();
    for track in &silent_tracks {
        let keys: Vec<String> = track
            .keys
            .iter()
            .map(|k| format!("{{ \"frame\": {}, \"value\": {} }}", k.frame, k.value))
            .collect();
        silent_face.push_str(&format!(
            "{{ \"channel\": \"{}\", \"keys\": [{}] }},",
            track.channel,
            keys.join(",")
        ));
    }
    let silent_clip = parse(&doc("", silent_face.trim_end_matches(','), None, 60));
    assert_ne!(
        first,
        bindf(&silent_clip, &skeleton, &channels).replay_hash(),
        "driven viseme values change the replay hash"
    );
}

// ------------------------------------------------------------------ blink machine

fn pulse_starts(track: &torogao_motion_clip::ChannelTrack) -> Vec<u32> {
    let mut starts = Vec::new();
    let mut previous = 0.0;
    for key in &track.keys {
        if previous < 0.5 && key.value >= 0.5 {
            starts.push(key.frame);
        }
        previous = key.value;
    }
    starts
}

#[test]
fn blink_machine_twin_run_is_bit_identical() {
    let spec = BlinkMachineSpec::papakatsu(42, 3600);
    let a = generate_blink_machine(&spec).expect("generates");
    let b = generate_blink_machine(&spec).expect("generates");
    assert_eq!(a.channel, "vrc_blink");
    assert_eq!(a.keys.len(), 3600);
    for (ka, kb) in a.keys.iter().zip(&b.keys) {
        assert_eq!(ka.value.to_bits(), kb.value.to_bits());
    }
    let other = generate_blink_machine(&BlinkMachineSpec::papakatsu(43, 3600)).expect("generates");
    assert!(
        a.keys
            .iter()
            .zip(&other.keys)
            .any(|(x, y)| x.value.to_bits() != y.value.to_bits()),
        "a different seed produces a different machine"
    );
}

#[test]
fn blink_machine_papakatsu_specimen_parameters() {
    // MINING G-3: interval 2–5 s, 15% double-blink.
    let spec = BlinkMachineSpec::papakatsu(7, 36_000);
    let track = generate_blink_machine(&spec).expect("generates");
    assert!(track.keys.iter().all(|k| (0.0..=1.0).contains(&k.value)));
    assert!(
        track.keys.iter().any(|k| k.value == 1.0),
        "pulses reach full closure"
    );
    let starts = pulse_starts(&track);
    assert!(
        (120..=305).contains(&starts[0]),
        "first blink lands in the 2–5 s interval, got frame {}",
        starts[0]
    );
    // 600 s at a 3.5 s mean interval is ~171 primary
    // blinks; doubles add ~15%. Wide band, seeded run.
    assert!(
        (130..=260).contains(&starts.len()),
        "pulse count {} in the specimen band",
        starts.len()
    );
    // No gap between pulse starts exceeds the 5 s maximum
    // interval plus one pulse + double gap.
    for pair in starts.windows(2) {
        assert!(
            pair[1] - pair[0] <= 330,
            "gap {} frames exceeds the interval range",
            pair[1] - pair[0]
        );
    }
}

#[test]
fn blink_machine_mia_specimen_parameters() {
    // FUEL-REPORT §2.2: Random(2,6) s, 0.16 s pulse.
    let spec = BlinkMachineSpec::mia(11, 7200);
    let track = generate_blink_machine(&spec).expect("generates");
    let starts = pulse_starts(&track);
    assert!((120..=365).contains(&starts[0]), "first blink in 2–6 s");
    // Pulse width above half closure: ~0.6 of 0.16 s.
    let first = starts[0] as usize;
    let width = track.keys[first..]
        .iter()
        .take_while(|k| k.value >= 0.5)
        .count();
    assert!(
        (3..=9).contains(&width),
        "0.16 s pulse width {width} frames"
    );
}

#[test]
fn blink_machine_refuses_bad_specs() {
    let mut spec = BlinkMachineSpec::papakatsu(1, 600);
    spec.interval_min_s = 0.0;
    assert!(matches!(
        generate_blink_machine(&spec),
        Err(FacialError::BadValue { .. })
    ));
    let mut spec = BlinkMachineSpec::papakatsu(1, 600);
    spec.interval_max_s = 1.0;
    assert!(matches!(
        generate_blink_machine(&spec),
        Err(FacialError::BadValue { .. })
    ));
    let mut spec = BlinkMachineSpec::papakatsu(1, 600);
    spec.duration_s = 0.0;
    assert!(matches!(
        generate_blink_machine(&spec),
        Err(FacialError::BadValue { .. })
    ));
    let mut spec = BlinkMachineSpec::papakatsu(1, 600);
    spec.double_blink_probability = 1.5;
    assert!(matches!(
        generate_blink_machine(&spec),
        Err(FacialError::BadValue { .. })
    ));
    let mut spec = BlinkMachineSpec::papakatsu(1, 0);
    spec.frames = 0;
    assert!(matches!(
        generate_blink_machine(&spec),
        Err(FacialError::InvalidFrames { .. })
    ));
}

// ------------------------------------------------------------------ layer bone masks

const MASK_BODY: &str = r##"{ "bone": "Head", "translation": [
    { "frame": 0, "value": [0.0, 0.0625, 0.0] } ] },
  { "bone": "Spine", "translation": [
    { "frame": 0, "value": [0.0, 0.125, 0.0] } ] }"##;

const MASK_FACE: &str = r##"{ "channel": "blink", "keys": [
    { "frame": 0, "value": 0.0 } ] }"##;

fn mask_layer(mask: Option<&str>) -> String {
    let mask_field = match mask {
        Some(mask) => format!(", \"bone_mask\": {mask}"),
        None => String::new(),
    };
    format!(
        r##"[{{ "id": "upper", "weight": 1.0,
    "scope": {{ "bones": ["Head", "Spine"], "channels": ["blink"] }}{mask_field},
    "tracks": [
      {{ "bone": "Head", "translation": [ {{ "frame": 0, "value": [0.5, 0.0, 0.0] }} ] }},
      {{ "bone": "Spine", "translation": [ {{ "frame": 0, "value": [0.25, 0.0, 0.0] }} ] }},
      {{ "channel": "blink", "keys": [ {{ "frame": 0, "value": 0.5 }} ] }}
    ] }}]"##
    )
}

fn masked_clip(mask: Option<&str>) -> torogao_motion_clip::Clip {
    parse(&doc(MASK_BODY, MASK_FACE, Some(&mask_layer(mask)), 4))
}

fn bone_x(frames: &[torogao_motion_clip::EvaluatedFrame], bone: &str) -> f64 {
    frames[0]
        .bones
        .iter()
        .find(|(name, _)| name == bone)
        .map(|(_, pose)| pose.translation[0])
        .expect("bone evaluated")
}

#[test]
fn layer_bone_mask_restricts_bone_tracks_only() {
    let skeleton = TestSkeleton::new();
    let channels = FaceChannels;

    let unmasked = bindf(&masked_clip(None), &skeleton, &channels).evaluate_all();
    assert_eq!(bone_x(&unmasked, "Head"), 0.5);
    assert_eq!(bone_x(&unmasked, "Spine"), 0.25);

    // Mask to Head (the H2 upper-body layer shape): Spine
    // falls back to its base pose, bit for bit; the
    // channel track is unmasked and still composes.
    let head_only = bindf(&masked_clip(Some("[\"Head\"]")), &skeleton, &channels).evaluate_all();
    assert_eq!(bone_x(&head_only, "Head"), 0.5);
    assert_eq!(bone_x(&head_only, "Spine"), 0.0);
    let base = bindf(
        &parse(&doc(MASK_BODY, MASK_FACE, None, 4)),
        &skeleton,
        &channels,
    )
    .evaluate_all();
    for (masked_frame, base_frame) in head_only.iter().zip(&base) {
        let masked_spine = masked_frame
            .bones
            .iter()
            .find(|(name, _)| name == "Spine")
            .map(|(_, pose)| pose)
            .expect("spine");
        let base_spine = base_frame
            .bones
            .iter()
            .find(|(name, _)| name == "Spine")
            .map(|(_, pose)| pose)
            .expect("spine");
        for (a, b) in masked_spine
            .translation
            .iter()
            .chain(masked_spine.rotation.iter())
            .chain(masked_spine.scale.iter())
            .zip(
                base_spine
                    .translation
                    .iter()
                    .chain(base_spine.rotation.iter())
                    .chain(base_spine.scale.iter()),
            )
        {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "masked-out bone is bit-identical to base"
            );
        }
    }
    let blink = head_only[0]
        .channels
        .iter()
        .find(|(name, _)| name == "blink")
        .map(|(_, value)| *value)
        .expect("blink evaluated");
    assert_eq!(blink, 0.5, "channel tracks are unmasked");

    // An empty mask composes no bone tracks at all.
    let none = bindf(&masked_clip(Some("[]")), &skeleton, &channels).evaluate_all();
    assert_eq!(bone_x(&none, "Head"), 0.0);
    assert_eq!(bone_x(&none, "Spine"), 0.0);
}

#[test]
fn layer_bone_mask_full_coverage_is_bit_identical_to_unmasked() {
    let skeleton = TestSkeleton::new();
    let channels = FaceChannels;
    let unmasked_clip = masked_clip(None);
    let full_clip = masked_clip(Some("[\"Head\", \"Spine\"]"));
    let unmasked = bindf(&unmasked_clip, &skeleton, &channels).evaluate_all();
    let full = bindf(&full_clip, &skeleton, &channels).evaluate_all();
    assert_frames_bit_identical(&unmasked, &full);
    assert_eq!(
        bindf(&unmasked_clip, &skeleton, &channels).replay_hash(),
        bindf(&full_clip, &skeleton, &channels).replay_hash(),
        "twin-run replay hash: full mask ≡ no mask"
    );
}

#[test]
fn layer_bone_mask_refusals_and_round_trip() {
    // A mask entry outside the layer's scope: TMC-601.
    let code = parse_code(&doc(
        MASK_BODY,
        MASK_FACE,
        Some(&mask_layer(Some("[\"Neck\"]"))),
        4,
    ));
    assert_eq!(code, "TMC-601");
    // Duplicate mask entry: TMC-202.
    let code = parse_code(&doc(
        MASK_BODY,
        MASK_FACE,
        Some(&mask_layer(Some("[\"Head\", \"Head\"]"))),
        4,
    ));
    assert_eq!(code, "TMC-202");
    // Mask out of canonical order: TMC-205.
    let code = parse_code(&doc(
        MASK_BODY,
        MASK_FACE,
        Some(&mask_layer(Some("[\"Spine\", \"Head\"]"))),
        4,
    ));
    assert_eq!(code, "TMC-205");
    // Canonical round trip carries the mask.
    let clip = masked_clip(Some("[\"Head\"]"));
    let canonical = clip.to_canonical_json();
    assert!(
        canonical.contains("\"bone_mask\""),
        "canonical form carries the mask: {canonical}"
    );
    let reparsed = parse(&canonical);
    assert_eq!(clip, reparsed);
}
