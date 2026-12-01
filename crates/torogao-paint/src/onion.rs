//! The onion-skin overlay (OpenToonz adaptation Item
//! 10, INVENTORY SS2.10): while a cel-sequence frame is
//! being edited, the neighbouring frames show through it
//! — previous frames in one tint, next frames in another,
//! at configurable range, opacity, and tint strength.
//!
//! The overlay is a *view state*, nothing more. It holds
//! no document data, writes nothing, and freezes nothing:
//! [`render_onion`] is a pure function from (sequence,
//! current frame, settings) to pixels, in the paint
//! core's exact integer arithmetic, and rendering with
//! any settings leaves every frame's composite hash
//! bit-identical. Settings change only through the
//! editor's named commands (see `crate::editor`); this
//! module is the value those commands carry.
//!
//! Ghost strength falls off with distance: a frame `d`
//! steps away contributes at `255 / d` strength (255,
//! 127, 85, 63, ...), multiplied by the settings'
//! opacity. Ghosts are composited far-to-near over the
//! current frame's composite, previous frames first, so
//! the nearest ghost of each direction lies on top.

use crate::color::{Rgba, composite_over, lerp_rgba, mul255};
use crate::error::{PaintError, PaintResult};
use crate::sequence::CelSequence;

/// Per-direction ghost range ceiling, in frames.
pub const ONION_RANGE_MAX: u32 = 8;

/// The classic previous-frame tint (red).
pub const PREV_TINT_DEFAULT: Rgba = [255, 64, 64, 255];
/// The classic next-frame tint (green).
pub const NEXT_TINT_DEFAULT: Rgba = [64, 255, 64, 255];

/// Onion-skin view settings. Every field is a command
/// payload in the editor's vocabulary; the struct itself
/// is plain data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnionSettings {
    /// Whether the overlay is shown at all.
    pub enabled: bool,
    /// How many previous frames show through (0..=MAX).
    pub prev_frames: u32,
    /// How many next frames show through (0..=MAX).
    pub next_frames: u32,
    /// Ghost opacity ceiling, 0-255, before the distance
    /// falloff is applied.
    pub opacity: u8,
    /// How far a ghost's colour is bent toward its tint:
    /// 0 = the ghost's own colour, 255 = solid tint.
    pub tint_mix: u8,
    /// The tint previous frames are bent toward.
    pub prev_tint: Rgba,
    /// The tint next frames are bent toward.
    pub next_tint: Rgba,
}

impl Default for OnionSettings {
    fn default() -> Self {
        OnionSettings {
            enabled: true,
            prev_frames: 1,
            next_frames: 1,
            opacity: 128,
            tint_mix: 96,
            prev_tint: PREV_TINT_DEFAULT,
            next_tint: NEXT_TINT_DEFAULT,
        }
    }
}

impl OnionSettings {
    /// Validate the settings' domains (the ranges are
    /// the only fields that can leave theirs; the rest
    /// are bytes, total by construction).
    pub fn validate(&self) -> PaintResult<()> {
        if self.prev_frames > ONION_RANGE_MAX {
            return Err(PaintError::limit(
                "onion previous range",
                u64::from(self.prev_frames),
                u64::from(ONION_RANGE_MAX),
            ));
        }
        if self.next_frames > ONION_RANGE_MAX {
            return Err(PaintError::limit(
                "onion next range",
                u64::from(self.next_frames),
                u64::from(ONION_RANGE_MAX),
            ));
        }
        Ok(())
    }
}

/// The distance falloff for a ghost `distance` frames
/// away (1-based): `255 / distance`, exact integer
/// division — 255, 127, 85, 63, 51, 42, 36, 31.
fn falloff(distance: u32) -> u32 {
    debug_assert!(distance >= 1);
    255 / distance
}

/// Render the onion-skin view of `current`: the current
/// frame's composite with the neighbouring frames'
/// ghosts laid over it per `settings`. Pure: the
/// sequence is only read, through the documents' own
/// composite path, so the output is exactly as
/// deterministic as a composite.
pub fn render_onion(
    seq: &CelSequence,
    current: usize,
    settings: &OnionSettings,
) -> PaintResult<Vec<u8>> {
    settings.validate()?;
    let frame = seq.frame(current).ok_or_else(|| {
        PaintError::invalid(format!(
            "onion view frame {current} is outside the {}-frame sequence",
            seq.frame_count()
        ))
    })?;
    let mut out = frame.composite();
    if !settings.enabled || (settings.prev_frames == 0 && settings.next_frames == 0) {
        return Ok(out);
    }
    // Previous frames, far to near.
    for distance in (1..=settings.prev_frames).rev() {
        if current >= distance as usize {
            let ghost = seq
                .frame(current - distance as usize)
                .expect("range checked")
                .composite();
            apply_ghost(&mut out, &ghost, distance, settings.prev_tint, settings);
        }
    }
    // Next frames, far to near.
    for distance in (1..=settings.next_frames).rev() {
        if current + (distance as usize) < seq.frame_count() {
            let ghost = seq
                .frame(current + distance as usize)
                .expect("range checked")
                .composite();
            apply_ghost(&mut out, &ghost, distance, settings.next_tint, settings);
        }
    }
    Ok(out)
}

/// Lay one ghost frame's pixels over the view: each
/// ghost pixel is bent toward the tint by `tint_mix`,
/// its alpha scaled by opacity and the distance
/// falloff, then composited source-over.
fn apply_ghost(out: &mut [u8], ghost: &[u8], distance: u32, tint: Rgba, settings: &OnionSettings) {
    let strength = falloff(distance);
    for (dest, source) in out.chunks_exact_mut(4).zip(ghost.chunks_exact(4)) {
        let source: Rgba = [source[0], source[1], source[2], source[3]];
        if source[3] == 0 {
            continue;
        }
        let alpha = mul255(
            mul255(u32::from(source[3]), u32::from(settings.opacity)),
            strength,
        ) as u8;
        if alpha == 0 {
            continue;
        }
        let bent = lerp_rgba(tint, source, settings.tint_mix);
        let dest_rgba: Rgba = [dest[0], dest[1], dest[2], dest[3]];
        let mixed = composite_over([bent[0], bent[1], bent[2], alpha], dest_rgba);
        dest.copy_from_slice(&mixed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::BaseRaster;
    use crate::layer::LayerId;
    use crate::ops::{Op, Rect};

    /// A two-frame sequence of solid 4x4 cels: frame 0
    /// red, frame 1 blue.
    fn two_frame_seq() -> CelSequence {
        let mut seq = CelSequence::new(4, 4).expect("seq");
        for (index, color) in [[200, 0, 0, 255], [0, 0, 200, 255]].iter().enumerate() {
            seq.insert_frame(index, BaseRaster::Empty, 1)
                .expect("insert");
            seq.paint(
                index,
                Op::LayerAdd {
                    id: LayerId(1),
                    name: "cel".to_string(),
                    after: None,
                },
            )
            .expect("layer");
            seq.paint(
                index,
                Op::FillRect {
                    layer: LayerId(1),
                    rect: Rect {
                        x: 0,
                        y: 0,
                        width: 4,
                        height: 4,
                    },
                    color: *color,
                },
            )
            .expect("fill");
        }
        seq
    }

    #[test]
    fn disabled_or_rangeless_view_is_the_current_frame_exactly() {
        let seq = two_frame_seq();
        let current = seq.frame(1).expect("frame").composite();
        let settings = OnionSettings {
            enabled: false,
            ..OnionSettings::default()
        };
        assert_eq!(render_onion(&seq, 1, &settings).expect("render"), current);
        let settings = OnionSettings {
            prev_frames: 0,
            next_frames: 0,
            ..OnionSettings::default()
        };
        assert_eq!(render_onion(&seq, 1, &settings).expect("render"), current);
        // Opacity zero also shows the current frame alone.
        let settings = OnionSettings {
            opacity: 0,
            ..OnionSettings::default()
        };
        assert_eq!(render_onion(&seq, 1, &settings).expect("render"), current);
    }

    #[test]
    fn ghost_math_matches_the_hand_computation() {
        let seq = two_frame_seq();
        // Full opacity, no tint bend, distance 1 (falloff
        // 255): the opaque red ghost covers the blue
        // current frame exactly.
        let settings = OnionSettings {
            enabled: true,
            prev_frames: 1,
            next_frames: 0,
            opacity: 255,
            tint_mix: 0,
            ..OnionSettings::default()
        };
        let view = render_onion(&seq, 1, &settings).expect("render");
        assert_eq!(view, seq.frame(0).expect("frame").composite());
        // Full tint bend at the same strength: the ghost
        // is the solid previous tint.
        let settings = OnionSettings {
            tint_mix: 255,
            ..settings
        };
        let view = render_onion(&seq, 1, &settings).expect("render");
        assert!(
            view.chunks_exact(4)
                .all(|pixel| pixel == [255, 64, 64, 255]),
            "every pixel is the previous tint at full strength"
        );
    }

    #[test]
    fn rendering_is_deterministic_and_refuses_bad_frames() {
        let seq = two_frame_seq();
        let settings = OnionSettings::default();
        let a = render_onion(&seq, 0, &settings).expect("render a");
        let b = render_onion(&seq, 0, &settings).expect("render b");
        assert_eq!(a, b);
        assert!(render_onion(&seq, 2, &settings).is_err());
        let bad = OnionSettings {
            prev_frames: ONION_RANGE_MAX + 1,
            ..OnionSettings::default()
        };
        assert!(render_onion(&seq, 0, &bad).is_err());
    }
}
