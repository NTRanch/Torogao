//! Integration tests for the ALSP route: the shipped
//! fac-profile data, the blink overlay end to end, and
//! known-answer checks for the smoothing and Kalman
//! legs of the post-chain.

use torogao_viseme::alsp::{AlspOptions, BlinkOverlay, convert_alsp, parse_raw};
use torogao_viseme::alsp_blink::BlinkParams;
use torogao_viseme::alsp_map::{ALSP_CHANNELS, ALSP_FAC_PROFILE_JSON, ALSP_MAP_ID, AlspMap};

const GOVERNED: [&str; 29] = [
    "Fac_Eye_Close",
    "Fac_Eye_L_Open",
    "Fac_Eye_R_Open",
    "Fac_Eye_L_Wink",
    "Fac_Eye_R_Wink",
    "Fac_Eye_HalfClose",
    "Fac_Eye_Sad",
    "Fac_Eye_Angry",
    "Fac_Eye_MidUp",
    "Fac_Eye_MidDown",
    "Fac_Eye_LowlidUp",
    "Fac_Mth_Aa",
    "Fac_Mth_Ii",
    "Fac_Mth_Uu",
    "Fac_Mth_Ee",
    "Fac_Mth_Oo",
    "Fac_Mth_L_Up",
    "Fac_Mth_R_Up",
    "Fac_Mth_L_Down",
    "Fac_Mth_R_Down",
    "Fac_Mth_L_In",
    "Fac_Mth_R_In",
    "Fac_Mth_L_Out",
    "Fac_Mth_R_Out",
    "Fac_Ebr_Up",
    "Fac_Ebr_Down",
    "Fac_Ebr_Angry",
    "Fac_Ebr_Sad",
    "Fac_Ebr_Relax",
];

fn raw_doc(frames: Vec<[f64; 61]>) -> torogao_viseme::AlspRaw {
    torogao_viseme::AlspRaw::from_frames(60, frames).expect("raw builds")
}

fn dense(track_json: &str, channel: &str, frames: usize) -> Option<Vec<f64>> {
    let parsed: serde_json::Value = serde_json::from_str(track_json).expect("track parses");
    let tracks = parsed["group"]["tracks"].as_array().expect("tracks");
    let track = tracks.iter().find(|t| t["channel"] == channel)?;
    let mut out = vec![0.0; frames];
    let keys = track["keys"].as_array().expect("keys");
    for (i, key) in keys.iter().enumerate() {
        let start = key["frame"].as_u64().expect("frame") as usize;
        let end = keys
            .get(i + 1)
            .map(|next| next["frame"].as_u64().expect("frame") as usize)
            .unwrap_or(frames);
        let value = key["value"].as_f64().expect("value");
        for slot in out.iter_mut().take(end).skip(start) {
            *slot = value;
        }
    }
    Some(out)
}

#[test]
fn shipped_profile_covers_exactly_the_governed_panel() {
    let parsed: serde_json::Value =
        serde_json::from_str(ALSP_FAC_PROFILE_JSON).expect("profile parses");
    let mappings = parsed["mappings"].as_array().expect("mappings");
    assert_eq!(mappings.len(), 29);
    let mut ids: Vec<&str> = mappings
        .iter()
        .map(|m| m["id"].as_str().expect("id"))
        .collect();
    ids.sort_unstable();
    let mut governed = GOVERNED.to_vec();
    governed.sort_unstable();
    assert_eq!(ids, governed);
    for mapping in mappings {
        assert_eq!(mapping["track"], "face");
        assert_eq!(mapping["min"], 0.0);
        assert_eq!(mapping["max"], 1.0);
        for term in mapping["terms"].as_array().expect("terms") {
            let source = term["source"].as_str().expect("source");
            assert!(
                ALSP_CHANNELS.contains(&source),
                "profile term names unknown channel {source}"
            );
            let scale = term["scale"].as_f64().expect("scale");
            assert!(scale.is_finite() && scale.abs() <= 1.0);
        }
    }
    assert_eq!(ALSP_MAP_ID, "torogao-alsp-map/1");
}

#[test]
fn parse_raw_round_trips_through_to_json() {
    let mut frame = [0.0f64; 61];
    frame[17] = 0.5;
    let raw = raw_doc(vec![frame; 30]);
    let reparsed = parse_raw(raw.to_json().as_bytes()).expect("round trip parses");
    assert_eq!(reparsed, raw);
}

#[test]
fn savitzky_golay_impulse_matches_the_literal_weights() {
    let mut frames = vec![[0.0f64; 61]; 30];
    frames[10][17] = 1.0; // JawOpen impulse
    let raw = raw_doc(frames);
    let options = AlspOptions {
        smoothing_strength: 1.0,
        ..AlspOptions::default()
    };
    let track = convert_alsp(&raw, &AlspMap::load().expect("map"), "ab12", &options, None)
        .expect("convert");
    let aa = dense(track.to_json(), "Fac_Mth_Aa", 30).expect("Aa track");
    let expect = |frame: usize, value: f64| {
        assert!(
            (aa[frame] - value).abs() < 1e-12,
            "frame {frame}: {} != {value}",
            aa[frame]
        );
    };
    expect(10, 17.0 / 35.0);
    expect(9, 12.0 / 35.0);
    expect(11, 12.0 / 35.0);
    // The negative lobes (-3/35) are clipped to zero by
    // the chain's final clip.
    expect(8, 0.0);
    expect(12, 0.0);
    expect(0, 0.0);
}

#[test]
fn kalman_step_response_starts_at_the_first_gain() {
    let mut frame = [0.0f64; 61];
    frame[17] = 1.0;
    let raw = raw_doc(vec![frame; 60]);
    let options = AlspOptions {
        kalman: true,
        ..AlspOptions::default()
    };
    let track = convert_alsp(&raw, &AlspMap::load().expect("map"), "ab12", &options, None)
        .expect("convert");
    let aa = dense(track.to_json(), "Fac_Mth_Aa", 60).expect("Aa track");
    // State starts at 0.0; first gain = 0.6 / 0.7.
    assert!((aa[0] - 6.0 / 7.0).abs() < 1e-12, "first frame {}", aa[0]);
    assert!(aa[59] > 0.999, "settles toward 1: {}", aa[59]);
    assert!(aa.windows(2).all(|pair| pair[1] >= pair[0]));
}

#[test]
fn blink_overlay_drives_only_eye_close_and_is_deterministic() {
    // Two seconds: a quiet bed plus in-band bursts —
    // the detector's candidate peaks exist, and with a
    // 0.7 s median interval at least one blink fires.
    let mut audio = vec![0.0f64; 32_000];
    for burst_start in [3_200usize, 11_200, 19_200, 27_200] {
        for (i, sample) in audio.iter_mut().skip(burst_start).take(960).enumerate() {
            let t = i as f64 / 16_000.0;
            *sample += 0.8 * (2.0 * std::f64::consts::PI * 2_000.0 * t).sin();
        }
    }
    let mut frame = [0.0f64; 61];
    frame[17] = 0.5; // JawOpen constant
    let raw = raw_doc(vec![frame; 120]);
    let params = BlinkParams {
        mean_interval_s: 0.7,
        seed: 3,
        ..BlinkParams::default()
    };
    let options = AlspOptions {
        blink: Some(BlinkOverlay {
            audio_16k: audio,
            params,
        }),
        ..AlspOptions::default()
    };
    let map = AlspMap::load().expect("map");
    let first = convert_alsp(&raw, &map, "ab12", &options, None).expect("convert");
    let second = convert_alsp(&raw, &map, "ab12", &options, None).expect("convert");
    assert_eq!(first.to_json(), second.to_json());
    assert!(first.report.blinks_applied >= 1);
    let close = dense(first.to_json(), "Fac_Eye_Close", 120).expect("Eye_Close track");
    let peak = close.iter().copied().fold(0.0f64, f64::max);
    assert!(peak >= 0.85, "blink peak {peak} reaches near full closure");
    // The overlay touches nothing else: only Aa and
    // Eye_Close tracks exist.
    let parsed: serde_json::Value = serde_json::from_str(first.to_json()).expect("track parses");
    let names: Vec<&str> = parsed["group"]["tracks"]
        .as_array()
        .expect("tracks")
        .iter()
        .map(|t| t["channel"].as_str().expect("channel"))
        .collect();
    assert_eq!(names, ["Fac_Eye_Close", "Fac_Mth_Aa"]);
}

#[test]
fn without_blink_there_is_no_eye_close_track() {
    let mut frame = [0.0f64; 61];
    frame[17] = 0.5;
    let raw = raw_doc(vec![frame; 120]);
    let track = convert_alsp(
        &raw,
        &AlspMap::load().expect("map"),
        "ab12",
        &AlspOptions::default(),
        None,
    )
    .expect("convert");
    assert_eq!(track.report.blinks_applied, 0);
    assert!(dense(track.to_json(), "Fac_Eye_Close", 120).is_none());
}
