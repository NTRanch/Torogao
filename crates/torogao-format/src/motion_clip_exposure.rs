//! The `exposure` section of a `torogao-motion-clip/2`
//! document, read and resolved on the torogao side.
//!
//! A clip's channels carry continuous curves; the exposure
//! section carries the discrete half of the same timeline.
//! Each track is one column of the exposure sheet, and each
//! cell in a track names the asset exposed over an inclusive
//! span of frames — a hold, stated as data rather than left
//! to fall out of an interpolation. Cells tile their clip's
//! frame range with no holes and no double coverage, so any
//! frame of the clip has exactly one exposed asset per
//! column.
//!
//! This module owns three things: the reader that lifts the
//! section out of a document value, the census that gates it
//! (every malformed shape is a typed refusal in the format's
//! `TG-CLIP-` vocabulary; nothing is repaired, padded, or
//! clamped into validity), and the resolution of a track at
//! a frame. The section is optional — a document without an
//! `exposure` field simply has no tracks.
//!
//! The census codes and the frame law here are the format's
//! own: the same section read by the lumen sibling's core
//! refuses with the same code and resolves to the same
//! asset, which is what the cross-check harness in this
//! crate's tests pins fixture by fixture.
//!
//! Wiring (2026-12-01): the validator
//! (`super::motion_clip::validate_document`) and the
//! evaluator (`super::motion_clip_eval::parse_clip2`) both
//! consume this module — validation runs the census as one
//! of its own checks, and the evaluator carries the tracks
//! on the parsed clip — so the section has one reader and
//! one census for every surface of the format.

use serde_json::Value;

use crate::error::{FormatResult, TorogaoError};

/// Most tracks a document's exposure section may carry.
pub const EXPOSURE_TRACKS_MAX: usize = 64;
/// Most cells a single track may carry.
pub const CELLS_PER_TRACK_MAX: usize = 36_000;
/// Longest legal column name, asset id, or mark, in bytes —
/// the clip format's general name bound.
pub const NAME_BYTES_MAX: usize = 128;

/// A single hold: `asset` is what the column shows on every
/// frame from `start` through `end`, both inclusive. `mark`
/// is the sheet's marginal note on the cell ("hold", "ink",
/// …) when one was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExposureCell {
    /// The exposed asset's id.
    pub asset: String,
    /// First frame of the hold.
    pub start: i64,
    /// Last frame of the hold.
    pub end: i64,
    /// The cell's mark, if it carries one.
    pub mark: Option<String>,
}

/// One column of the sheet: its cells, in frame order,
/// tiling the clip range between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExposureTrack {
    /// The column's name.
    pub column: String,
    /// The column's cells, in frame order.
    pub cells: Vec<ExposureCell>,
}

/// Shorthand for a refusal in the exposure vocabulary.
fn refuse<T>(code: &'static str, message: String) -> FormatResult<T> {
    Err(TorogaoError::new(code, message))
}

/// A name (column, asset, mark) is legal when it is present
/// and within the byte bound.
fn name_legal(name: &str) -> bool {
    !name.is_empty() && name.len() <= NAME_BYTES_MAX
}

/// Gate one track against the clip range it must tile.
///
/// The checks run in the order a sheet reader meets the
/// faults: the column's own shape first, then cell by cell
/// in frame order — a cell's identity (asset, mark), the
/// sanity of its span, whether the span stays inside the
/// clip, and finally how it sits against the coverage the
/// earlier cells have already laid down. The first fault
/// met is the refusal reported.
pub fn census_track(track: &ExposureTrack, range: (i64, i64)) -> FormatResult<()> {
    let (range_start, range_end) = range;
    let sheet = format!("exposure column {:?}", track.column);
    if !name_legal(&track.column) {
        return refuse(
            "TG-CLIP-EXPOSURE-SHAPE",
            format!("{sheet}: column name is empty or longer than {NAME_BYTES_MAX} bytes"),
        );
    }
    if track.cells.is_empty() {
        return refuse(
            "TG-CLIP-EXPOSURE-EMPTY",
            format!("{sheet}: a column with no cells exposes nothing"),
        );
    }
    if track.cells.len() > CELLS_PER_TRACK_MAX {
        return refuse(
            "TG-CLIP-EXPOSURE-TOO-MANY",
            format!(
                "{sheet}: {} cells is over the {CELLS_PER_TRACK_MAX} per-track limit",
                track.cells.len()
            ),
        );
    }
    // `frontier` is the first frame not yet covered. A
    // well-formed tiling advances it cell by cell from the
    // range's first frame to one past its last.
    let mut frontier = range_start;
    for (index, cell) in track.cells.iter().enumerate() {
        let here = format!("{sheet} cell {index}");
        if !name_legal(&cell.asset) {
            return refuse(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{here}: asset id is empty or longer than {NAME_BYTES_MAX} bytes"),
            );
        }
        if let Some(mark) = &cell.mark {
            if !name_legal(mark) {
                return refuse(
                    "TG-CLIP-EXPOSURE-SHAPE",
                    format!("{here}: mark is empty or longer than {NAME_BYTES_MAX} bytes"),
                );
            }
        }
        if cell.start > cell.end {
            return refuse(
                "TG-CLIP-EXPOSURE-ORDER",
                format!("{here}: span {}..={} runs backwards", cell.start, cell.end),
            );
        }
        if cell.start < range_start || cell.end > range_end {
            return refuse(
                "TG-CLIP-EXPOSURE-RANGE",
                format!(
                    "{here}: span {}..={} reaches outside the clip range \
                     {range_start}..={range_end}",
                    cell.start, cell.end
                ),
            );
        }
        if cell.start < frontier {
            return refuse(
                "TG-CLIP-EXPOSURE-OVERLAP",
                format!(
                    "{here}: opens at {}, but coverage already runs through {}",
                    cell.start,
                    frontier - 1
                ),
            );
        }
        if cell.start > frontier {
            return refuse(
                "TG-CLIP-EXPOSURE-GAP",
                format!(
                    "{here}: opens at {}, and frame {frontier} before it is left uncovered",
                    cell.start
                ),
            );
        }
        frontier = cell.end + 1;
    }
    if frontier != range_end + 1 {
        return refuse(
            "TG-CLIP-EXPOSURE-GAP",
            format!(
                "{sheet}: coverage stops at {}, and frame {frontier} is left uncovered",
                frontier - 1
            ),
        );
    }
    Ok(())
}

/// Gate a whole exposure section: the track-count bound,
/// no two tracks sharing a column name, and every track
/// tiling the clip range.
pub fn census(tracks: &[ExposureTrack], range: (i64, i64)) -> FormatResult<()> {
    if tracks.len() > EXPOSURE_TRACKS_MAX {
        return refuse(
            "TG-CLIP-EXPOSURE-TOO-MANY",
            format!(
                "{} tracks is over the {EXPOSURE_TRACKS_MAX} per-document limit",
                tracks.len()
            ),
        );
    }
    let mut seen: Vec<&str> = Vec::with_capacity(tracks.len());
    for track in tracks {
        if seen.contains(&track.column.as_str()) {
            return refuse(
                "TG-CLIP-EXPOSURE-DUP-COLUMN",
                format!("exposure column {:?} appears more than once", track.column),
            );
        }
        seen.push(track.column.as_str());
        census_track(track, range)?;
    }
    Ok(())
}

/// What `track` exposes at `frame`: the asset of the one
/// cell whose span holds the frame, or `None` when no cell
/// does (for a censused track, only frames outside the clip
/// range miss).
#[must_use]
pub fn resolve(track: &ExposureTrack, frame: i64) -> Option<&str> {
    // The spans are disjoint, so at most one can hold the
    // frame; walking from the last cell backwards finds it
    // without assuming anything about the spans' order
    // beyond the census's tiling.
    track
        .cells
        .iter()
        .rev()
        .find(|cell| cell.start <= frame && frame <= cell.end)
        .map(|cell| cell.asset.as_str())
}

/// The clip frame a session frame lands on. Inside the
/// loop, the frame stands. Past the loop's end on a looping
/// clip, it wraps back into the loop with the loop's own
/// period. Everywhere else it is held to the clip range.
/// This is the integer statement of the law the evaluator
/// (`super::motion_clip_eval::Clip2::effective_frame`)
/// applies at fractional frames.
#[must_use]
pub fn effective_frame(range: (i64, i64), loop_range: Option<(i64, i64)>, frame: i64) -> i64 {
    if let Some((loop_start, loop_end)) = loop_range {
        if loop_end > loop_start {
            if frame > loop_end {
                return loop_start + (frame - loop_start).rem_euclid(loop_end - loop_start);
            }
            if (loop_start..=loop_end).contains(&frame) {
                return frame;
            }
        }
    }
    frame.clamp(range.0, range.1)
}

/// Lift the `exposure` section out of a clip document and
/// gate it against the document's clip range. No section
/// means no tracks, and is not a refusal.
pub fn tracks_from_document(doc: &Value, range: (i64, i64)) -> FormatResult<Vec<ExposureTrack>> {
    let Some(section) = doc.get("exposure") else {
        return Ok(Vec::new());
    };
    tracks_from_section(section, range)
}

/// Gate one lifted `exposure` section value against the
/// clip range it must tile: the section is an array of
/// track objects, and every track tiles the range. The
/// evaluator stages the section raw (its reader never
/// materialises the whole document), so the census is
/// reachable from the section value alone.
pub fn tracks_from_section(section: &Value, range: (i64, i64)) -> FormatResult<Vec<ExposureTrack>> {
    let Some(raw_tracks) = section.as_array() else {
        return refuse(
            "TG-CLIP-EXPOSURE-SHAPE",
            "the exposure section is not an array of tracks".to_string(),
        );
    };
    let mut tracks = Vec::with_capacity(raw_tracks.len());
    for (index, raw_track) in raw_tracks.iter().enumerate() {
        tracks.push(read_track(raw_track, index)?);
    }
    census(&tracks, range)?;
    Ok(tracks)
}

/// Read one track object: a string `column` and an array of
/// cell objects under `cells`.
fn read_track(raw: &Value, index: usize) -> FormatResult<ExposureTrack> {
    let here = format!("exposure track {index}");
    let Some(object) = raw.as_object() else {
        return refuse("TG-CLIP-EXPOSURE-SHAPE", format!("{here}: not an object"));
    };
    let column = match object.get("column") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            return refuse(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{here}: column is missing or not a string"),
            );
        }
    };
    let Some(raw_cells) = object.get("cells").and_then(Value::as_array) else {
        return refuse(
            "TG-CLIP-EXPOSURE-SHAPE",
            format!("{here}: cells is missing or not an array"),
        );
    };
    let mut cells = Vec::with_capacity(raw_cells.len());
    for (cell_index, raw_cell) in raw_cells.iter().enumerate() {
        cells.push(read_cell(raw_cell, &here, cell_index)?);
    }
    Ok(ExposureTrack { column, cells })
}

/// Read one cell object: a string `asset`, integer `start`
/// and `end` frames, and an optional string `mark`.
fn read_cell(raw: &Value, track_here: &str, index: usize) -> FormatResult<ExposureCell> {
    let here = format!("{track_here} cell {index}");
    let Some(object) = raw.as_object() else {
        return refuse("TG-CLIP-EXPOSURE-SHAPE", format!("{here}: not an object"));
    };
    let asset = match object.get("asset") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            return refuse(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{here}: asset is missing or not a string"),
            );
        }
    };
    let start = read_frame(object, "start", &here)?;
    let end = read_frame(object, "end", &here)?;
    let mark = match object.get("mark") {
        None => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => {
            return refuse(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{here}: mark is present but not a string"),
            );
        }
    };
    Ok(ExposureCell {
        asset,
        start,
        end,
        mark,
    })
}

/// Read one frame field. Frames are integers in this
/// format — a floating-point value is refused even when it
/// happens to be whole, because time here is counted in
/// whole frames and a float is a different document, not a
/// rounding of this one.
fn read_frame(
    object: &serde_json::Map<String, Value>,
    field: &str,
    here: &str,
) -> FormatResult<i64> {
    let Some(value) = object.get(field) else {
        return refuse(
            "TG-CLIP-EXPOSURE-SHAPE",
            format!("{here}: {field} is missing"),
        );
    };
    if let Some(frame) = value.as_i64() {
        return Ok(frame);
    }
    if let Some(unsigned) = value.as_u64() {
        if let Ok(frame) = i64::try_from(unsigned) {
            return Ok(frame);
        }
    }
    refuse(
        "TG-CLIP-EXPOSURE-SHAPE",
        format!("{here}: {field} is not an integer frame"),
    )
}

/// Write a track set back out as a document's `exposure`
/// section value, keys in the format's alphabetical habit.
/// The canonical writer of whichever document hosts the
/// section has the last word on byte order; this is the
/// value-level form.
#[must_use]
pub fn tracks_to_value(tracks: &[ExposureTrack]) -> Value {
    let raw_tracks: Vec<Value> = tracks
        .iter()
        .map(|track| {
            let raw_cells: Vec<Value> = track
                .cells
                .iter()
                .map(|cell| {
                    let mut object = serde_json::Map::new();
                    object.insert("asset".to_string(), Value::String(cell.asset.clone()));
                    object.insert("end".to_string(), Value::from(cell.end));
                    if let Some(mark) = &cell.mark {
                        object.insert("mark".to_string(), Value::String(mark.clone()));
                    }
                    object.insert("start".to_string(), Value::from(cell.start));
                    Value::Object(object)
                })
                .collect();
            let mut object = serde_json::Map::new();
            object.insert("cells".to_string(), Value::Array(raw_cells));
            object.insert("column".to_string(), Value::String(track.column.clone()));
            Value::Object(object)
        })
        .collect();
    Value::Array(raw_tracks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(asset: &str, start: i64, end: i64) -> ExposureCell {
        ExposureCell {
            asset: asset.to_string(),
            start,
            end,
            mark: None,
        }
    }

    fn two_hold_track() -> ExposureTrack {
        ExposureTrack {
            column: "body".to_string(),
            cells: vec![cell("a", 0, 9), cell("b", 10, 24)],
        }
    }

    #[test]
    fn an_exact_tiling_passes() {
        census_track(&two_hold_track(), (0, 24)).expect("tiles the range exactly");
        census(&[two_hold_track()], (0, 24)).expect("the section passes");
    }

    #[test]
    fn a_hole_in_the_middle_is_a_gap() {
        let mut track = two_hold_track();
        track.cells[1].start = 11;
        let error = census_track(&track, (0, 24)).expect_err("frame 10 uncovered");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-GAP");
    }

    #[test]
    fn a_short_final_cell_is_a_gap() {
        let mut track = two_hold_track();
        track.cells[1].end = 23;
        let error = census_track(&track, (0, 24)).expect_err("frame 24 uncovered");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-GAP");
    }

    #[test]
    fn a_cell_opening_early_is_an_overlap() {
        let mut track = two_hold_track();
        track.cells[1].start = 9;
        let error = census_track(&track, (0, 24)).expect_err("frame 9 covered twice");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-OVERLAP");
    }

    #[test]
    fn a_backwards_span_is_an_order_refusal() {
        let track = ExposureTrack {
            column: "body".to_string(),
            cells: vec![cell("a", 10, 5)],
        };
        let error = census_track(&track, (0, 24)).expect_err("the span runs backwards");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-ORDER");
    }

    #[test]
    fn a_span_past_the_range_is_a_range_refusal() {
        let track = ExposureTrack {
            column: "body".to_string(),
            cells: vec![cell("a", 0, 25)],
        };
        let error = census_track(&track, (0, 24)).expect_err("the span leaves the range");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-RANGE");
    }

    #[test]
    fn a_column_with_no_cells_is_empty() {
        let track = ExposureTrack {
            column: "body".to_string(),
            cells: Vec::new(),
        };
        let error = census_track(&track, (0, 24)).expect_err("no cells at all");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-EMPTY");
    }

    #[test]
    fn a_repeated_column_is_refused_before_its_cells_are_read() {
        let error = census(&[two_hold_track(), two_hold_track()], (0, 24))
            .expect_err("the same column twice");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-DUP-COLUMN");
    }

    #[test]
    fn resolve_finds_the_holding_cell() {
        let track = two_hold_track();
        assert_eq!(resolve(&track, 0), Some("a"));
        assert_eq!(resolve(&track, 9), Some("a"));
        assert_eq!(resolve(&track, 10), Some("b"));
        assert_eq!(resolve(&track, 24), Some("b"));
        assert_eq!(resolve(&track, 25), None);
        assert_eq!(resolve(&track, -1), None);
    }

    #[test]
    fn effective_frame_holds_clamps_and_wraps() {
        // No loop: the session frame is held to the range.
        assert_eq!(effective_frame((0, 120), None, -3), 0);
        assert_eq!(effective_frame((0, 120), None, 999), 120);
        assert_eq!(effective_frame((0, 120), None, 60), 60);
        // Loop 0..=40 over range 0..=120: past the loop end
        // wraps with period 40 — frame 100 lands on 20.
        assert_eq!(effective_frame((0, 120), Some((0, 40)), 100), 20);
        assert_eq!(effective_frame((0, 120), Some((0, 40)), 41), 1);
        assert_eq!(effective_frame((0, 120), Some((0, 40)), 40), 40);
        // An offset loop, 110..=119 inside 100..=130: frames
        // before the loop stand, frames past its end wrap
        // with period 9 — 125 lands on 116.
        assert_eq!(effective_frame((100, 130), Some((110, 119)), 105), 105);
        assert_eq!(effective_frame((100, 130), Some((110, 119)), 125), 116);
        assert_eq!(effective_frame((100, 130), Some((110, 119)), 98), 100);
    }

    #[test]
    fn a_document_round_trips_its_tracks() {
        let tracks = vec![two_hold_track()];
        let doc = serde_json::json!({ "exposure": tracks_to_value(&tracks) });
        let read = tracks_from_document(&doc, (0, 24)).expect("reads back");
        assert_eq!(read, tracks);
        let bare = tracks_from_document(&serde_json::json!({}), (0, 24))
            .expect("a missing section is not a refusal");
        assert!(bare.is_empty());
    }

    #[test]
    fn a_float_frame_in_a_document_is_a_shape_refusal() {
        let doc = serde_json::json!({"exposure": [{
            "column": "body",
            "cells": [{"asset": "a", "start": 0.5, "end": 24}]
        }]});
        let error = tracks_from_document(&doc, (0, 24)).expect_err("a float frame refuses");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-SHAPE");
    }
}
