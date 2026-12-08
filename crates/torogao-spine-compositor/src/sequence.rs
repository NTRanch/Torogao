//! Sequence resolution (consumer-coverage flagship slice 3).
//!
//! A Spine sequence attachment is one attachment whose texture is a
//! numbered series of frames (`gem1`, `gem2`, ...). A sequence
//! timeline on an animation switches which frame of the series is
//! shown, by mode:
//!
//! - `hold`: the key's index, frozen.
//! - `once`: advance from the key's index by elapsed/delay, clamped
//!   at the last frame.
//! - `loop`: advance and wrap modulo the frame count.
//! - `pingpong`: advance and bounce at both ends.
//! - the `*Reverse` variants walk the series backwards.
//!
//! The resolution itself is a pure function of (key, count, t) —
//! the compositor's determinism contract covers it like everything
//! else. Frame naming follows the attachment's own setup: the base
//! attachment name plus `start + index`, zero-padded to the
//! attachment's digit count when the model carries one.

/// One sequence timeline key, as carried by the pose model and by
/// the clip sidecar (same shape in both).
#[derive(Debug, Clone, PartialEq)]
pub struct SequenceKey {
    pub time: f32,
    pub mode: String,
    pub index: i32,
    pub delay: f32,
}

/// The frame index (0-based within the series) a sequence key
/// selects at time `t`, for a series of `count` frames.
pub fn sequence_frame(key: &SequenceKey, count: usize, t: f32) -> usize {
    if count == 0 {
        return 0;
    }
    let last = (count - 1) as i32;
    let steps = if key.delay > 0.0 {
        ((t - key.time) / key.delay).floor() as i32
    } else {
        0
    };
    let idx = match key.mode.as_str() {
        "hold" => key.index,
        "once" => (key.index + steps.max(0)).min(last),
        "onceReverse" => (key.index - steps.max(0)).max(0),
        "loop" => (key.index + steps).rem_euclid(count as i32),
        "loopReverse" => (key.index - steps).rem_euclid(count as i32),
        "pingpong" => {
            if count == 1 {
                0
            } else {
                let period = 2 * last;
                let p = (key.index + steps).rem_euclid(period);
                if p > last {
                    period - p
                } else {
                    p
                }
            }
        }
        "pingpongReverse" => {
            if count == 1 {
                0
            } else {
                let period = 2 * last;
                let p = (key.index - steps).rem_euclid(period);
                if p > last {
                    period - p
                } else {
                    p
                }
            }
        }
        _ => key.index,
    };
    idx.clamp(0, last) as usize
}

/// The attachment name a sequence frame resolves to: base name +
/// (start + frame), zero-padded to `digits` when the setup carries
/// a digit count.
pub fn sequence_name(base: &str, start: usize, digits: Option<usize>, frame: usize) -> String {
    let n = start + frame;
    match digits {
        Some(d) if d > 0 => format!("{base}{n:0width$}", width = d),
        _ => format!("{base}{n}"),
    }
}

/// Pick the active sequence key at time `t` (last key at or before
/// `t`; keys are stored in time order).
pub fn active_key<'a>(keys: &'a [SequenceKey], t: f32) -> Option<&'a SequenceKey> {
    let mut active = None;
    for k in keys {
        if k.time <= t {
            active = Some(k);
        } else {
            break;
        }
    }
    active
}
