//! The op log's vocabulary (SPEC SS3.3), Phase 1 subset
//! plus the conditioning extension (OpenToonz walk
//! Item 3, 2026-12-01): the `Condition*` kinds are the
//! additive minor extension SS3.3 versioning provides
//! for — they transform the *effective base* (the raw
//! base raster as conditioned by the log; see
//! `document`) and never change the meaning of the
//! Phase 1 kinds.
//!
//! An op is a verb-shaped record: fully parameterized,
//! self-contained, and replayable without any session
//! state. Phase 2 adds the mask ops and the SS5 verbs as
//! an additive minor extension (SS3.3 versioning); the
//! kinds here never change meaning. The §2.4 flood fill
//! (`FillRegion`, format minor 2) landed under the same
//! additive rule.

use serde::{Deserialize, Serialize};

use crate::brush::StrokeSpec;
use crate::color::Rgba;
use crate::fill::FillCensus;
use crate::layer::{BlendMode, LayerId};
use crate::stroke::{Stamp, StampMode};

/// An axis-aligned rectangle in canvas coordinates. `x`/`y`
/// may be negative (a rect may hang off the canvas edge);
/// application intersects with the canvas and refuses a
/// rect with no intersection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    /// Left edge, canvas px.
    pub x: i32,
    /// Top edge, canvas px.
    pub y: i32,
    /// Width in px, 1..=MAX_DIM.
    pub width: u32,
    /// Height in px, 1..=MAX_DIM.
    pub height: u32,
}

/// A property change for `Op::LayerProps`: `None` leaves
/// the property as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerPropsChange {
    /// New display name.
    pub name: Option<String>,
    /// New opacity, 0-255.
    pub opacity: Option<u8>,
    /// New blend mode.
    pub blend: Option<BlendMode>,
    /// New visibility.
    pub visible: Option<bool>,
    /// New lock-alpha flag.
    pub lock_alpha: Option<bool>,
}

impl LayerPropsChange {
    /// True when the change sets no property at all (an op
    /// the document refuses as meaningless, so the log
    /// never carries no-ops).
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.opacity.is_none()
            && self.blend.is_none()
            && self.visible.is_none()
            && self.lock_alpha.is_none()
    }
}

/// One part of an `Op::ConditionSplit`: the layer a
/// colour class of the base raster moves into. Pixels
/// whose RGB channels each sit within `tolerance` of
/// `color` (alpha ignored in the match; the pixel's own
/// alpha must be non-zero) move, in part order — a pixel
/// matching several parts moves into the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitPart {
    /// The layer created for this part (issued by the
    /// document when the op is first applied; replay
    /// reuses it, like `Op::LayerAdd`).
    pub layer: LayerId,
    /// The new layer's name.
    pub name: String,
    /// The colour class to move (RGB matched; alpha byte
    /// is not part of the match).
    pub color: Rgba,
    /// Per-channel match tolerance, 0-255.
    pub tolerance: u8,
}

/// One op-log entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum Op {
    /// A brush or eraser stroke, as its recorded stamp
    /// placements (SS3.2.4) plus the deposit parameters.
    StampRun {
        /// The layer the stroke lands on.
        layer: LayerId,
        /// Paint or Erase (SS4.2).
        mode: StampMode,
        /// Deposit colour; alpha multiplies stamp alpha.
        color: Rgba,
        /// Stroke opacity ceiling.
        opacity: u8,
        /// Per-stamp deposit cap.
        flow: u8,
        /// The stamp placements, in stroke order.
        stamps: Vec<Stamp>,
    },
    /// A flat source-over fill of a rectangle (lock-alpha
    /// preserving, like stamp deposit).
    FillRect {
        /// The layer filled on.
        layer: LayerId,
        /// The rectangle, canvas coordinates.
        rect: Rect,
        /// The fill colour.
        color: Rgba,
    },
    /// A flood fill of the enclosed region around a seed
    /// pixel (the §2.4 fill): the 4-connected set of pixels
    /// equal to the seed pixel on the target layer. The
    /// census is computed at authoring time and recorded
    /// in the op; validation re-surveys the region and
    /// refuses the op when the census does not match or
    /// the region is unclosed (reaches the canvas edge),
    /// so a logged fill can never leak on replay.
    FillRegion {
        /// The layer filled on.
        layer: LayerId,
        /// Seed x, canvas px.
        seed_x: u32,
        /// Seed y, canvas px.
        seed_y: u32,
        /// The fill colour (deposit semantics as
        /// `FillRect`: source-over, lock-alpha preserving).
        color: Rgba,
        /// The region census recorded at authoring.
        census: FillCensus,
    },
    /// A natural-media brush stroke (Grill Build 5,
    /// format minor 3): the frozen stroke spec — path
    /// pieces + brush record + pressure model + seed +
    /// colour. Replay re-walks and re-renders the spec
    /// through `brush::render_stroke`, so the paint
    /// crate's replay-to-identical-hash gate covers
    /// natural-media strokes with no new machinery.
    BrushStroke {
        /// The layer the stroke lands on.
        layer: LayerId,
        /// The frozen stroke spec (boxed: the spec is
        /// the op log's largest payload, and boxing keeps
        /// the `Op` enum's size in the range the crate's
        /// clippy gates accept).
        spec: Box<StrokeSpec>,
    },
    /// Add a layer. `after: None` puts it on top; otherwise
    /// it is inserted directly above the named layer.
    LayerAdd {
        /// The new layer's id (issued by the document when
        /// the op is first applied; replay reuses it).
        id: LayerId,
        /// The new layer's name.
        name: String,
        /// Insert position anchor.
        after: Option<LayerId>,
    },
    /// Remove a layer and its tiles.
    LayerRemove {
        /// The layer to remove.
        id: LayerId,
    },
    /// Move a layer to a new stack index (0 = bottom).
    LayerReorder {
        /// The layer to move.
        id: LayerId,
        /// The destination index in the stack.
        to_index: u32,
    },
    /// Change a layer's recorded properties.
    LayerProps {
        /// The layer to change.
        id: LayerId,
        /// The properties to set.
        change: LayerPropsChange,
    },
    /// Conditioning: translate the effective base raster
    /// by a recorded shift (the registration correction a
    /// profile measured at intake; replay applies the
    /// recorded shift, never a re-measurement). Pixels
    /// shifted off the canvas are dropped; vacated pixels
    /// become transparent.
    ConditionRegister {
        /// Horizontal shift in px (positive moves right).
        shift_x: i32,
        /// Vertical shift in px (positive moves down).
        shift_y: i32,
    },
    /// Conditioning: scale the effective base's colour
    /// channels by a fixed-point gain (`gain_fixed / 256`,
    /// round-half-up, clamped to 255). Alpha is untouched.
    ConditionNormalize {
        /// Fixed-point gain, 1..=4096 (1/256..=16.0).
        gain_fixed: u32,
    },
    /// Conditioning: line extraction on the effective
    /// base — a pixel at or below `level` luminance
    /// becomes `ink`; every other pixel becomes
    /// transparent.
    ConditionThreshold {
        /// Luminance level, 0-255 (integer BT.601 luma).
        level: u8,
        /// The extracted line colour (opaque).
        ink: Rgba,
    },
    /// Conditioning: split the effective base by colour
    /// class — each part creates a layer and moves its
    /// matching base pixels into it (the base pixel
    /// becomes transparent). Parts apply in order.
    ConditionSplit {
        /// The colour classes to separate, in order.
        parts: Vec<SplitPart>,
    },
}

impl Op {
    /// The layer an op acts on, where it acts on exactly
    /// one existing layer (accounting and validation share
    /// this).
    pub fn target_layer(&self) -> Option<LayerId> {
        match self {
            Op::StampRun { layer, .. } => Some(*layer),
            Op::BrushStroke { layer, .. } => Some(*layer),
            Op::FillRect { layer, .. } => Some(*layer),
            Op::FillRegion { layer, .. } => Some(*layer),
            Op::LayerAdd { .. } => None,
            Op::LayerRemove { id } => Some(*id),
            Op::LayerReorder { id, .. } => Some(*id),
            Op::LayerProps { id, .. } => Some(*id),
            Op::ConditionRegister { .. }
            | Op::ConditionNormalize { .. }
            | Op::ConditionThreshold { .. }
            | Op::ConditionSplit { .. } => None,
        }
    }
}
