// SPDX-License-Identifier: BSD-2-Clause
// Copyright (c) 2026, Nice Thoughts Ranch

//! `torogao-paint`: the deterministic raster document
//! core of the torogao paint surface (SPEC Phase 1,
//! D-991). Everything here is CPU integer math over a
//! sparse tile grid; the op log is the document's source
//! of truth, and replaying it re-derives every pixel
//! bit-identically on any machine. The conditioning
//! extension (`condition`, OpenToonz walk Item 3) adds
//! saved intake profiles — register → normalize →
//! threshold → split — recorded as ops in the same log.
//!
//! The surface crates (editor, verbs) consume this core;
//! nothing here touches a GPU, a window, or a clock.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod brush;
pub mod color;
pub mod condition;
pub mod document;
pub mod editor;
pub mod error;
pub mod fill;
pub mod format;
pub mod hash;
pub mod hatch;
pub mod layer;
pub mod onion;
pub mod ops;
pub mod palette;
pub mod png_io;
pub mod script;
pub mod sequence;
pub mod shared_style;
pub mod stroke;
pub mod tile;

pub use brush::{
    BrushParams, BrushType, MarkerTip, PathPiece, PressureModel, RotateMode, Step, StrokeSpec,
    TipTexture, pressure_at, pressure_model_at, render_stroke, sample_curve_table,
    spec_to_canonical_json, standard_brush, standard_brushes, stroke_bbox, validate_spec,
    walk_steps,
};
pub use condition::{
    ConditionProfile, ConditionReport, PROFILE_VERSION, ProfileSplit, ProfileStep, StepReport,
    apply_profile, from_png_bytes_conditioned, profile_from_ron, profile_to_ron,
};
pub use document::{BaseRaster, Document, SourceRef};
pub use editor::{EditorCommand, SequenceEditor, StackEntry};
pub use error::{PaintError, PaintResult};
pub use fill::{FillCensus, GapCensus};
pub use format::{FORMAT_MAJOR, FORMAT_MINOR, FORMAT_TAG, load_document, save_document};
pub use hatch::{HatchFillRule, HatchParams, hatch_pieces};
pub use layer::{BlendMode, LayerId};
pub use onion::{ONION_RANGE_MAX, OnionSettings, render_onion};
pub use ops::{LayerPropsChange, Op, Rect, SplitPart};
pub use palette::Palette;
pub use script::SessionScript;
pub use sequence::{
    CelSequence, SEQ_FORMAT_MAJOR, SEQ_FORMAT_MINOR, SEQ_FORMAT_TAG, SeqOp, load_sequence,
    save_sequence,
};
pub use shared_style::{ResolvedShared, SharedStyleTable};
pub use stroke::{Stamp, StampMode, StampStyle, StrokeParams, StrokeSample, build_stamp_run};
pub use tile::{TILE_BYTES, TILE_PX};
