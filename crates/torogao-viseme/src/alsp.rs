//! The converter: ALSP raw predictor output in, a 60 Hz
//! morph-weight track out — the same shipping shape as
//! the Rhubarb and pyoko routes'
//! (`torogao-viseme-track/1`), so an ALSP line lands in
//! the runtime as the same kind of document.
//!
//! The estate's third lip-sync route, adopted
//! 2026-12-10 by adaptation of Audio Lip Sync Pro
//! 0.1.3 ("Audio2Blendshapes", MIT © 2024 Nick Fisher /
//! Avinium; build record in
//! `~/workspace/gumroad-extraction-decisions-20261209/`).
//! The input is a `torogao-alsp-raw/1` document: the
//! authoring-time oracle crate's (`torogao-alsp-oracle`)
//! rendering of the native worker's float32 [T, 61]
//! stream in fixed LiveLink/ARKit channel order.
//!
//! ## The conversion law (normative for `torogao-alsp/1`)
//!
//! - The raw document is validated totally: format
//!   token, native rate 50 or 60 Hz (the two rates the
//!   worker reports), the 61 channels resolved by name
//!   against the canonical LiveLink order (any order in
//!   the file), every frame a full 61 values, every
//!   value finite. Values are deliberately *not*
//!   range-checked: the reference model output is
//!   unclipped by design (it overshoots [0, 1]
//!   slightly), and the [0, 1] law is applied once, by
//!   the clip at the end of the post-chain — refusing
//!   out-of-range input here would refuse the
//!   predictor's own output.
//! - The post-chain runs in the reference's order:
//!   (1) optional 5-tap Savitzky–Golay smoothing at the
//!   native rate, blended by strength (default off);
//!   (2) linear resampling onto the canonical 60 Hz
//!   bake grid, holding the last frame to the
//!   document's end; (3) the optional legacy Kalman
//!   filter (default off; state starts at 0.0, as in
//!   the reference); (4) the optional synthetic blink
//!   overlay (spec-derived — see `alsp_blink`);
//!   (5) clip to [0, 1].
//! - Channel weights come from the mapping table
//!   `torogao-alsp-map/1` (`alsp_map`): semantic
//!   carriage — a single driver at 1.0, a bilateral
//!   pair at 0.5 per side onto its bilateral morph.
//!   The 39 channels with no governed Fac_ home are
//!   ledgered in the table and named in every
//!   conversion report.
//! - Emission mirrors the bake: `stepped` scalar keys,
//!   a key at frame 0 and wherever a channel's value
//!   changes; a channel that is zero on every frame
//!   gets no track.
//! - Same raw document in, byte-identical track out.
//!
//! The ONNX models never enter this crate: inference
//! is authoring-time, in the oracle crate, over models
//! extracted from the held artefact and verified by
//! the estate model gate before first load
//! (inference-only, hash-pinned, never training data —
//! the lane law).

use crate::alsp_blink::{BlinkParams, detect_blink_times, generate_blink_curves};
use crate::alsp_map::{ALSP_CHANNELS, ALSP_FAC_CHANNELS, AlspMap};
use crate::bake::{
    ChannelTrack, FRAMES_MAX, GroupDocument, ProvenanceDocument, ScalarKey, TrackDocument,
};
use crate::cue::TIMELINE_SECONDS_MAX;
use crate::error::{VisemeError, VisemeResult};
use serde::{Deserialize, Serialize};

/// The raw document's format token.
pub const ALSP_RAW_FORMAT: &str = "torogao-alsp-raw/1";

/// Channels in the predictor's stream.
const CHANNEL_COUNT: usize = 61;
/// Index of EyeBlinkLeft in the canonical order.
const EYE_BLINK_LEFT: usize = 0;
/// Index of EyeBlinkRight in the canonical order.
const EYE_BLINK_RIGHT: usize = 7;
/// The sample rate the blink overlay consumes.
pub const BLINK_SAMPLE_RATE: u32 = 16_000;
/// The canonical bake rate, Hz.
const BAKE_FPS: f64 = 60.0;

#[derive(Deserialize)]
struct RawFile {
    format: String,
    output_fps: u32,
    channels: Vec<String>,
    frames: Vec<Vec<f64>>,
}

#[derive(Serialize)]
struct RawFileOut {
    format: &'static str,
    output_fps: u32,
    channels: Vec<&'static str>,
    frames: Vec<Vec<f64>>,
}

/// A parsed, validated raw predictor document: the
/// worker's output at its native rate, frames aligned
/// to the canonical 61-channel order whatever order
/// the document named them in.
#[derive(Debug, Clone, PartialEq)]
pub struct AlspRaw {
    output_fps: u32,
    frames: Vec<[f64; CHANNEL_COUNT]>,
}

/// Parses and validates a raw document. Every law is
/// checked; nothing is repaired or defaulted.
pub fn parse_raw(bytes: &[u8]) -> VisemeResult<AlspRaw> {
    let file: RawFile = serde_json::from_slice(bytes).map_err(|err| {
        VisemeError::new(
            "TA-RAW-MALFORMED",
            format!("ALSP raw document does not parse: {err}"),
        )
    })?;
    if file.format != ALSP_RAW_FORMAT {
        return Err(VisemeError::new(
            "TA-RAW-UNSUPPORTED-FORMAT",
            format!("document format {:?} is not {ALSP_RAW_FORMAT}", file.format),
        ));
    }
    check_rate(file.output_fps)?;
    if file.channels.len() != CHANNEL_COUNT {
        return Err(malformed(format!(
            "channel list names {} channels, expected {CHANNEL_COUNT}",
            file.channels.len()
        )));
    }
    // Resolve the document's channel names onto the
    // canonical order once; the rest of the converter
    // reads canonical indices only.
    let mut slot_of = [usize::MAX; CHANNEL_COUNT];
    for (file_index, name) in file.channels.iter().enumerate() {
        let canonical = ALSP_CHANNELS
            .iter()
            .position(|known| known == name)
            .ok_or_else(|| {
                VisemeError::new(
                    "TA-RAW-UNMAPPED-CHANNEL",
                    format!("raw document names unknown channel {name:?}"),
                )
            })?;
        if slot_of[canonical] != usize::MAX {
            return Err(malformed(format!(
                "channel {name:?} appears twice in the raw document"
            )));
        }
        slot_of[canonical] = file_index;
    }
    if file.frames.is_empty() {
        return Err(malformed("raw document carries no frames"));
    }
    let mut frames: Vec<[f64; CHANNEL_COUNT]> = Vec::with_capacity(file.frames.len());
    for (index, row) in file.frames.iter().enumerate() {
        if row.len() != CHANNEL_COUNT {
            return Err(malformed(format!(
                "frame {index} carries {} values, expected {CHANNEL_COUNT}",
                row.len()
            )));
        }
        check_frame(index, row.iter().copied())?;
        let mut frame = [0.0; CHANNEL_COUNT];
        for (canonical, slot) in slot_of.iter().enumerate() {
            frame[canonical] = row[*slot];
        }
        frames.push(frame);
    }
    Ok(AlspRaw {
        output_fps: file.output_fps,
        frames,
    })
}

impl AlspRaw {
    /// Builds a raw document from canonical-order
    /// frames, validated on the same terms as
    /// `parse_raw`. The oracle crate constructs
    /// documents through here, so the format has
    /// exactly one owner.
    pub fn from_frames(
        output_fps: u32,
        frames: Vec<[f64; CHANNEL_COUNT]>,
    ) -> VisemeResult<AlspRaw> {
        check_rate(output_fps)?;
        if frames.is_empty() {
            return Err(malformed("raw document carries no frames"));
        }
        for (index, frame) in frames.iter().enumerate() {
            check_frame(index, frame.iter().copied())?;
        }
        Ok(AlspRaw { output_fps, frames })
    }

    /// Serialises the document deterministically — the
    /// bytes the oracle writes; their hash is the
    /// conversion's `source_sha256`.
    pub fn to_json(&self) -> String {
        let out = RawFileOut {
            format: ALSP_RAW_FORMAT,
            output_fps: self.output_fps,
            channels: ALSP_CHANNELS.to_vec(),
            frames: self.frames.iter().map(|frame| frame.to_vec()).collect(),
        };
        let mut text = serde_json::to_string_pretty(&out).expect("raw document serialises");
        text.push('\n');
        text
    }

    /// The native rate the worker reported, Hz.
    pub fn output_fps(&self) -> u32 {
        self.output_fps
    }

    /// Frames in the stream.
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// The frames, in canonical channel order.
    pub fn frames(&self) -> &[[f64; CHANNEL_COUNT]] {
        &self.frames
    }

    /// The stream's own duration: frames over rate.
    pub fn duration_seconds(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.output_fps)
    }
}

fn check_rate(output_fps: u32) -> VisemeResult<()> {
    if output_fps != 50 && output_fps != 60 {
        return Err(VisemeError::new(
            "TA-RAW-UNSUPPORTED-RATE",
            format!("native rate {output_fps} Hz is not a worker rate (50 or 60)"),
        ));
    }
    Ok(())
}

fn check_frame(index: usize, values: impl Iterator<Item = f64>) -> VisemeResult<()> {
    for (channel, value) in values.enumerate() {
        if !value.is_finite() {
            return Err(VisemeError::new(
                "TA-RAW-NONFINITE",
                format!(
                    "frame {index} channel {} is {value}, not finite",
                    ALSP_CHANNELS[channel]
                ),
            ));
        }
    }
    Ok(())
}

fn malformed(message: impl Into<String>) -> VisemeError {
    VisemeError::new("TA-RAW-MALFORMED", message.into())
}

/// The blink overlay input: decoded mono audio at
/// 16 kHz plus the overlay parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct BlinkOverlay {
    /// Mono samples at `BLINK_SAMPLE_RATE`.
    pub audio_16k: Vec<f64>,
    /// The overlay parameters.
    pub params: BlinkParams,
}

/// Conversion options — the reference operator's
/// post-chain switches, with the reference defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct AlspOptions {
    /// Savitzky–Golay blend strength in [0, 1];
    /// 0 disables smoothing (the reference default).
    pub smoothing_strength: f64,
    /// The legacy Kalman filter (default off).
    pub kalman: bool,
    /// The synthetic blink overlay (default off — in
    /// the add-on it is a full-edition feature).
    pub blink: Option<BlinkOverlay>,
}

impl Default for AlspOptions {
    fn default() -> Self {
        AlspOptions {
            smoothing_strength: 0.0,
            kalman: false,
            blink: None,
        }
    }
}

/// What a conversion did, in numbers — including the
/// channels that were *not* carried, by name, and the
/// post-chain legs that ran.
#[derive(Debug, Clone, PartialEq)]
pub struct AlspConvertReport {
    /// Native frames consumed.
    pub frames_in: usize,
    /// Frames in the converted track.
    pub frames: u32,
    /// Channel tracks emitted.
    pub tracks_emitted: usize,
    /// Channels with no governed home (from the map's
    /// ledger), named in canonical order.
    pub channels_unmapped: Vec<String>,
    /// Blinks composited by the overlay (0 when off).
    /// Spec-derived, never oracle-verified.
    pub blinks_applied: usize,
    /// Whether the Kalman leg ran.
    pub kalman_applied: bool,
    /// The smoothing strength applied (0 = off).
    pub smoothing_strength: f64,
}

/// A converted track: the canonical JSON document plus
/// the report of how it was made.
#[derive(Debug, Clone, PartialEq)]
pub struct AlspConverted {
    /// Frames in the track (also stated in the document).
    pub frames: u32,
    /// The conversion's counts.
    pub report: AlspConvertReport,
    json: String,
}

impl AlspConverted {
    /// The canonical JSON document. Byte-identical for
    /// identical inputs, by the same serialization law
    /// as the bake.
    pub fn to_json(&self) -> &str {
        &self.json
    }
}

fn frame_of(seconds: f64, frames: u32) -> u32 {
    debug_assert!(seconds.is_finite() && seconds >= 0.0);
    let rounded = (seconds * BAKE_FPS).round();
    if rounded <= 0.0 {
        0
    } else if rounded >= f64::from(frames) {
        frames
    } else {
        rounded as u32
    }
}

fn check_duration(duration_seconds: f64) -> VisemeResult<()> {
    if !duration_seconds.is_finite() || duration_seconds <= 0.0 {
        return Err(VisemeError::new(
            "TA-DURATION-INVALID",
            format!("duration {duration_seconds}s is not a positive finite time"),
        ));
    }
    if duration_seconds > TIMELINE_SECONDS_MAX {
        return Err(VisemeError::new(
            "TA-DURATION-INVALID",
            format!(
                "duration {duration_seconds}s exceeds the timeline limit {TIMELINE_SECONDS_MAX}s"
            ),
        ));
    }
    Ok(())
}

/// Converts a validated raw document into a 60 Hz
/// track document. `source_sha256` is the hex SHA-256
/// of the raw file the document came from, carried
/// into the track's provenance (motion-clip spec §6).
/// `duration_seconds` is the caller's explicit duration
/// when known; absent one, the stream's own duration
/// is used.
pub fn convert_alsp(
    raw: &AlspRaw,
    map: &AlspMap,
    source_sha256: &str,
    options: &AlspOptions,
    duration_seconds: Option<f64>,
) -> VisemeResult<AlspConverted> {
    if !options.smoothing_strength.is_finite() || !(0.0..=1.0).contains(&options.smoothing_strength)
    {
        return Err(VisemeError::new(
            "TA-OPTIONS-INVALID",
            format!(
                "smoothing strength {} is not a finite value in [0, 1]",
                options.smoothing_strength
            ),
        ));
    }
    if let Some(blink) = &options.blink {
        blink.params.validate()?;
    }
    let duration = duration_seconds.unwrap_or_else(|| raw.duration_seconds());
    check_duration(duration)?;
    let frames = frame_of(duration, FRAMES_MAX);
    if frames == 0 {
        return Err(VisemeError::new(
            "TA-DURATION-INVALID",
            format!("duration {duration}s rounds to zero frames at 60 Hz"),
        ));
    }
    let frame_count = frames as usize;

    // Post-chain leg 1: Savitzky–Golay at native rate.
    let mut grid: Vec<[f64; CHANNEL_COUNT]> = raw.frames.clone();
    if options.smoothing_strength > 0.0 {
        smooth_grid(&mut grid, options.smoothing_strength);
    }
    // Leg 2: resample onto the canonical 60 Hz grid.
    let native_fps = f64::from(raw.output_fps);
    let mut baked: Vec<[f64; CHANNEL_COUNT]> = Vec::with_capacity(frame_count);
    for f in 0..frame_count {
        let position = (f as f64 / BAKE_FPS) * native_fps;
        baked.push(sample(&grid, position));
    }
    // Leg 3: the legacy Kalman filter.
    if options.kalman {
        kalman_grid(&mut baked);
    }
    // Leg 4: the synthetic blink overlay.
    let mut blinks_applied = 0usize;
    if let Some(blink) = &options.blink {
        let times = detect_blink_times(&blink.audio_16k, BLINK_SAMPLE_RATE, &blink.params);
        let curve = generate_blink_curves(&times, frame_count, BAKE_FPS, &blink.params);
        for (frame, value) in baked.iter_mut().zip(curve.iter()) {
            if *value > frame[EYE_BLINK_LEFT] {
                frame[EYE_BLINK_LEFT] = *value;
            }
            if *value > frame[EYE_BLINK_RIGHT] {
                frame[EYE_BLINK_RIGHT] = *value;
            }
        }
        blinks_applied = times.len();
    }
    // Leg 5: clip to [0, 1] — the only range law, here
    // at the end, as in the reference.
    for frame in baked.iter_mut() {
        for value in frame.iter_mut() {
            *value = value.clamp(0.0, 1.0);
        }
    }

    // Weighted sums onto the emitted Fac_ channels.
    let mut columns: Vec<Vec<f64>> = vec![vec![0.0; frame_count]; ALSP_FAC_CHANNELS.len()];
    for (f, frame) in baked.iter().enumerate() {
        for (source, &value) in frame.iter().enumerate() {
            if value == 0.0 {
                continue;
            }
            for (channel, weight) in map.weights(source).iter().enumerate() {
                if *weight != 0.0 {
                    columns[channel][f] += value * weight;
                }
            }
        }
    }

    let mut tracks: Vec<ChannelTrack> = Vec::new();
    for (channel_index, channel) in ALSP_FAC_CHANNELS.into_iter().enumerate() {
        let mut keys: Vec<ScalarKey> = Vec::new();
        let mut previous: Option<f64> = None;
        for (frame, value) in columns[channel_index].iter().enumerate() {
            if previous != Some(*value) {
                keys.push(ScalarKey {
                    frame: frame as u32,
                    value: *value,
                    interpolation: "stepped",
                });
                previous = Some(*value);
            }
        }
        if keys.iter().any(|key| key.value != 0.0) {
            tracks.push(ChannelTrack { channel, keys });
        }
    }

    let report = AlspConvertReport {
        frames_in: raw.frame_count(),
        frames,
        tracks_emitted: tracks.len(),
        channels_unmapped: map.unmapped().to_vec(),
        blinks_applied,
        kalman_applied: options.kalman,
        smoothing_strength: options.smoothing_strength,
    };
    let document = TrackDocument {
        format: crate::bake::TRACK_FORMAT,
        frames,
        group: GroupDocument {
            kind: "face",
            tracks,
        },
        provenance: ProvenanceDocument {
            group: "face",
            source_class: "converted",
            converter: crate::ALSP_CONVERTER_ID,
            converter_version: crate::ALSP_CONVERTER_VERSION,
            source_sha256: source_sha256.to_string(),
        },
    };
    let mut json = serde_json::to_string_pretty(&document).map_err(|err| {
        VisemeError::new(
            "TA-CONVERT-FAILED",
            format!("track serialization failed: {err}"),
        )
    })?;
    json.push('\n');
    Ok(AlspConverted {
        frames,
        report,
        json,
    })
}

/// Linear sampling of the native grid at a fractional
/// frame position, holding the last frame past the end
/// — the bake law's sampler over a dense grid.
fn sample(grid: &[[f64; CHANNEL_COUNT]], position: f64) -> [f64; CHANNEL_COUNT] {
    let last = grid.len() - 1;
    if position <= 0.0 {
        return grid[0];
    }
    let index = position.floor() as usize;
    if index >= last {
        return grid[last];
    }
    let frac = position - index as f64;
    if frac == 0.0 {
        return grid[index];
    }
    let mut out = [0.0; CHANNEL_COUNT];
    for (channel, slot) in out.iter_mut().enumerate() {
        let a = grid[index][channel];
        let b = grid[index + 1][channel];
        *slot = a + (b - a) * frac;
    }
    out
}

/// The 5-tap Savitzky–Golay leg, with the reference's
/// literal weights (smoothing.py): the centre row and
/// the two edge rows over /35, blended as
/// `values + strength * (filtered - values)`. Fewer
/// than five frames pass through unchanged, as there.
fn smooth_grid(grid: &mut [[f64; CHANNEL_COUNT]], strength: f64) {
    let n = grid.len();
    if n < 5 {
        return;
    }
    const CENTER: [f64; 5] = [-3.0, 12.0, 17.0, 12.0, -3.0];
    const EDGE_A: [f64; 5] = [31.0, 9.0, -3.0, -5.0, 3.0];
    const EDGE_B: [f64; 5] = [9.0, 13.0, 12.0, 6.0, -5.0];
    let source = grid.to_vec();
    // One filtered row: `weights` applied over the
    // window starting at `start`, blended against the
    // original value at `target`.
    let filtered_row = |weights: &[f64; 5], start: usize, target: usize| {
        let mut out = source[target];
        for channel in 0..CHANNEL_COUNT {
            let mut acc = 0.0;
            for (tap, weight) in weights.iter().enumerate() {
                acc += weight * source[start + tap][channel];
            }
            let filtered = acc / 35.0;
            out[channel] =
                source[target][channel] + strength * (filtered - source[target][channel]);
        }
        out
    };
    for (i, row) in grid.iter_mut().enumerate().take(n - 2).skip(2) {
        *row = filtered_row(&CENTER, i - 2, i);
    }
    grid[0] = filtered_row(&EDGE_A, 0, 0);
    grid[1] = filtered_row(&EDGE_B, 0, 1);
    let edge_b_rev = [EDGE_B[4], EDGE_B[3], EDGE_B[2], EDGE_B[1], EDGE_B[0]];
    let edge_a_rev = [EDGE_A[4], EDGE_A[3], EDGE_A[2], EDGE_A[1], EDGE_A[0]];
    grid[n - 2] = filtered_row(&edge_b_rev, n - 5, n - 2);
    grid[n - 1] = filtered_row(&edge_a_rev, n - 5, n - 1);
}

/// The legacy Kalman leg (blendshapes.py's
/// `kalman_filter`): per channel, state starting at
/// 0.0, estimate error 0.5, measurement noise 0.1,
/// process noise 0.1.
fn kalman_grid(grid: &mut [[f64; CHANNEL_COUNT]]) {
    const INITIAL_ERROR: f64 = 0.5;
    const MEASUREMENT_NOISE: f64 = 0.1;
    const PROCESS_NOISE: f64 = 0.1;
    for channel in 0..CHANNEL_COUNT {
        let mut state = 0.0f64;
        let mut error = INITIAL_ERROR;
        for frame in grid.iter_mut() {
            let predicted_error = error + PROCESS_NOISE;
            let gain = predicted_error / (predicted_error + MEASUREMENT_NOISE);
            state += gain * (frame[channel] - state);
            error = (1.0 - gain) * predicted_error;
            frame[channel] = state;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AlspOptions, convert_alsp, parse_raw};
    use crate::alsp_map::{ALSP_CHANNELS, AlspMap};

    fn raw_json(fps: u32, frames: &str) -> Vec<u8> {
        let channels: Vec<String> = ALSP_CHANNELS
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect();
        format!(
            "{{\"format\":\"torogao-alsp-raw/1\",\"output_fps\":{fps},\
             \"channels\":[{}],\"frames\":[{frames}]}}",
            channels.join(",")
        )
        .into_bytes()
    }

    fn frame_with(index: usize, value: f64) -> String {
        let mut values = [0.0f64; 61];
        values[index] = value;
        let rendered: Vec<String> = values.iter().map(|v| v.to_string()).collect();
        format!("[{}]", rendered.join(","))
    }

    #[test]
    fn jaw_open_carries_to_aa() {
        // JawOpen (canonical 17) ramps 0 -> 1 over two
        // seconds at 60 Hz; frame 60 must read 0.5.
        let mut rows: Vec<String> = Vec::new();
        for i in 0..120 {
            rows.push(frame_with(17, i as f64 / 119.0));
        }
        let raw = parse_raw(&raw_json(60, &rows.join(","))).expect("raw parses");
        let track = convert_alsp(
            &raw,
            &AlspMap::load().expect("map"),
            "ab12",
            &AlspOptions::default(),
            None,
        )
        .expect("convert");
        assert_eq!(track.frames, 120);
        let parsed: serde_json::Value =
            serde_json::from_str(track.to_json()).expect("track parses");
        let tracks = &parsed["group"]["tracks"];
        let aa = tracks
            .as_array()
            .expect("tracks")
            .iter()
            .find(|t| t["channel"] == "Fac_Mth_Aa")
            .expect("Aa track");
        let keys = aa["keys"].as_array().expect("keys");
        let at_60 = keys
            .iter()
            .find(|key| key["frame"] == 60)
            .expect("key at 60");
        assert!((at_60["value"].as_f64().expect("value") - 60.0 / 119.0).abs() < 1e-9);
        assert_eq!(parsed["provenance"]["converter"], "torogao-alsp/1");
        assert_eq!(track.report.channels_unmapped.len(), 39);
    }

    #[test]
    fn convert_is_byte_identical_across_runs() {
        let rows = [
            frame_with(17, 0.25),
            frame_with(17, 0.75),
            frame_with(43, 0.5),
        ];
        let raw = parse_raw(&raw_json(60, &rows.join(","))).expect("raw parses");
        let map = AlspMap::load().expect("map");
        let first =
            convert_alsp(&raw, &map, "ab12", &AlspOptions::default(), None).expect("convert");
        let second =
            convert_alsp(&raw, &map, "ab12", &AlspOptions::default(), None).expect("convert");
        assert_eq!(first.to_json(), second.to_json());
    }

    #[test]
    fn out_of_range_raw_values_are_clipped_not_refused() {
        // The predictor's own output overshoots [0, 1];
        // the clip at the end of the chain is the law.
        let rows = [frame_with(17, 1.7), frame_with(17, -0.25)];
        let raw = parse_raw(&raw_json(60, &rows.join(","))).expect("raw parses");
        let track = convert_alsp(
            &raw,
            &AlspMap::load().expect("map"),
            "ab12",
            &AlspOptions::default(),
            None,
        )
        .expect("convert");
        let parsed: serde_json::Value =
            serde_json::from_str(track.to_json()).expect("track parses");
        let aa = &parsed["group"]["tracks"][0];
        assert_eq!(aa["channel"], "Fac_Mth_Aa");
        assert_eq!(aa["keys"][0]["value"], 1.0);
        assert_eq!(aa["keys"][1]["value"], 0.0);
    }

    #[test]
    fn unknown_channel_is_refused_by_name() {
        let text = String::from_utf8(raw_json(60, &frame_with(17, 0.5))).expect("utf8");
        let bytes = text.replace("\"JawOpen\"", "\"JawAgape\"").into_bytes();
        let err = parse_raw(&bytes).expect_err("JawAgape must refuse");
        assert_eq!(err.code(), "TA-RAW-UNMAPPED-CHANNEL");
    }

    #[test]
    fn unsupported_rate_is_refused() {
        let bytes = raw_json(30, &frame_with(17, 0.5));
        let err = parse_raw(&bytes).expect_err("30 Hz must refuse");
        assert_eq!(err.code(), "TA-RAW-UNSUPPORTED-RATE");
    }

    #[test]
    fn wrong_format_is_refused() {
        let text = String::from_utf8(raw_json(60, &frame_with(17, 0.5))).expect("utf8");
        let bytes = text
            .replace("torogao-alsp-raw/1", "torogao-alsp-raw/2")
            .into_bytes();
        let err = parse_raw(&bytes).expect_err("format /2 must refuse");
        assert_eq!(err.code(), "TA-RAW-UNSUPPORTED-FORMAT");
    }

    #[test]
    fn resample_from_50hz_hits_the_same_instant() {
        // JawOpen ramps 0 -> 1 over 2 s at 50 Hz (100
        // frames); at 60 Hz frame 60 is t = 1.0 s.
        let mut rows: Vec<String> = Vec::new();
        for i in 0..100 {
            rows.push(frame_with(17, i as f64 / 100.0));
        }
        let raw = parse_raw(&raw_json(50, &rows.join(","))).expect("raw parses");
        let track = convert_alsp(
            &raw,
            &AlspMap::load().expect("map"),
            "ab12",
            &AlspOptions::default(),
            None,
        )
        .expect("convert");
        assert_eq!(track.frames, 120);
        let parsed: serde_json::Value =
            serde_json::from_str(track.to_json()).expect("track parses");
        let aa = parsed["group"]["tracks"]
            .as_array()
            .expect("tracks")
            .iter()
            .find(|t| t["channel"] == "Fac_Mth_Aa")
            .expect("Aa track")
            .clone();
        let keys = aa["keys"].as_array().expect("keys");
        let at_60 = keys
            .iter()
            .find(|key| key["frame"] == 60)
            .expect("key at 60");
        // t = 1.0 -> position 50.0 -> value 50/100 = 0.5.
        assert!((at_60["value"].as_f64().expect("value") - 0.5).abs() < 1e-9);
    }
}
