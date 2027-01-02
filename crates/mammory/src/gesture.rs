//! Pure coordinate-based hand gesture recognizers (pinch and
//! freehand), adapted into mammory from the OpenOPPAI lab
//! mechanism (MIT; see `THIRD_PARTY_NOTICES.md`).
//!
//! The recognizers are decoupled from camera hardware and
//! landmark runtimes: callers pass 21 normalized hand landmarks
//! per hand and receive verdicts and contacts. No camera
//! pipeline lives in this crate.
//!
//! Pinch: the thumb–index distance normalized by hand width
//! drives a hysteresis pair — release above 0.52 (which arms
//! the recognizer), engage below 0.30 while armed; a pinch
//! held for at least 160 ms is `holding`; a frame gap over
//! 220 ms, a hand narrower than 0.035, or a wrist jump over
//! 0.26 cancels. Landmarks are mirror-corrected and temporally
//! smoothed (0.6 new / 0.4 previous).
//!
//! Freehand: up to two hands are matched to the previous frame
//! by nearest wrist (under 220 stage px); fingertips are
//! tested against the lab geometry — depth into the dome
//! silhouette, finger curl, and edge falloffs produce a force
//! per tip, floored at 0.035 — and emitted as
//! [`ContactPoint`]s ready for
//! [`crate::physics::LabPhysics::press_contacts`].

use serde::{Deserialize, Serialize};

use crate::SwayError;
use crate::physics::{ContactPoint, DOME_OFFSET_X, LabGeometry, STAGE_HEIGHT, STAGE_WIDTH};

/// Number of hand landmarks expected per detected hand (21-point topology).
pub const HAND_LANDMARK_COUNT: usize = 21;

/// One 2D landmark point in normalized image coordinates (`[0, 1]`) or stage pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point2 {
    /// Horizontal coordinate.
    pub x: f64,
    /// Vertical coordinate.
    pub y: f64,
}

/// Output emitted by [`PinchRecognizer::sample`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinchOutput {
    /// Whether a hand was accepted and tracked on this frame.
    pub tracked: bool,
    /// Whether thumb and index finger are currently pinched.
    pub pinched: bool,
    /// Whether the pinch has been held long enough (`>= 160 ms`) to engage press-and-drag.
    pub holding: bool,
    /// Gesture event action: `"none"`, `"begin"`, `"move"`, `"end"`, or `"cancel"`.
    pub action: String,
    /// Horizontal midpoint of thumb and index tip relative to stage center (`-600..=600`).
    pub stage_x: f64,
    /// Smoothed 21-point hand coordinates in stage space (`1200 x 750`).
    pub hand: Vec<Point2>,
}

/// Stateful single-hand pinch recognizer.
#[derive(Clone, Debug)]
pub struct PinchRecognizer {
    armed: bool,
    pinch_start_ms: Option<f64>,
    previous: Option<[Point2; HAND_LANDMARK_COUNT]>,
    last_ms: f64,
}

impl Default for PinchRecognizer {
    fn default() -> Self {
        Self::new()
    }
}

impl PinchRecognizer {
    /// Creates an idle pinch recognizer.
    pub fn new() -> Self {
        Self {
            armed: false,
            pinch_start_ms: None,
            previous: None,
            last_ms: f64::NEG_INFINITY,
        }
    }

    /// Cancels any active gesture and clears temporal smoothing state.
    pub fn cancel(&mut self) {
        self.armed = false;
        self.pinch_start_ms = None;
        self.previous = None;
    }

    /// Processes one optional 21-point normalized hand landmark frame.
    ///
    /// - `landmarks`: 21 normalized coordinates (`x, y in [0, 1]`), or `None` when no hand is visible.
    /// - `time_ms`: monotonic timestamp in milliseconds.
    /// - `aspect`: camera frame width / height (`> 0`).
    pub fn sample(
        &mut self,
        landmarks: Option<&[Point2]>,
        time_ms: f64,
        aspect: f64,
    ) -> Result<PinchOutput, SwayError> {
        if !time_ms.is_finite() || !aspect.is_finite() || aspect <= 0.0 {
            return Err(SwayError::InvalidArgument(
                "time_ms must be finite and aspect must be finite and > 0".to_owned(),
            ));
        }

        // Validate landmarks before mutating recognizer state.
        let validated_raw = match landmarks {
            None => None,
            Some(points) => {
                if points.len() != HAND_LANDMARK_COUNT {
                    return Err(SwayError::InvalidArgument(format!(
                        "expected {HAND_LANDMARK_COUNT} hand landmarks, got {}",
                        points.len()
                    )));
                }
                let mut raw = [Point2 { x: 0.0, y: 0.0 }; HAND_LANDMARK_COUNT];
                for (dst, src) in raw.iter_mut().zip(points.iter()) {
                    if !src.x.is_finite() || !src.y.is_finite() {
                        return Err(SwayError::InvalidArgument(
                            "hand landmarks must be finite".to_owned(),
                        ));
                    }
                    *dst = Point2 {
                        x: 1.0 - src.x,
                        y: src.y / aspect,
                    };
                }
                Some(raw)
            }
        };

        let mut cancelled = false;
        if time_ms - self.last_ms > 220.0 {
            if self.pinch_start_ms.is_some() || self.previous.is_some() {
                cancelled = true;
            }
            self.cancel();
        }

        let Some(raw) = validated_raw else {
            return Ok(PinchOutput {
                tracked: false,
                pinched: false,
                holding: false,
                action: if cancelled { "cancel" } else { "none" }.to_owned(),
                stage_x: 0.0,
                hand: Vec::new(),
            });
        };

        self.last_ms = self.last_ms.max(time_ms);

        let width = distance(raw[5], raw[17]);
        let jumped = self
            .previous
            .is_some_and(|prev| distance(prev[0], raw[0]) > 0.26);
        if width < 0.035 || jumped {
            self.cancel();
            return Ok(PinchOutput {
                tracked: false,
                pinched: false,
                holding: false,
                action: "cancel".to_owned(),
                stage_x: 0.0,
                hand: Vec::new(),
            });
        }

        let ratio = distance(raw[4], raw[8]) / width;
        let mut smoothed = [Point2 { x: 0.0, y: 0.0 }; HAND_LANDMARK_COUNT];
        for i in 0..HAND_LANDMARK_COUNT {
            smoothed[i] = match self.previous {
                Some(prev) => Point2 {
                    x: 0.6 * raw[i].x + 0.4 * prev[i].x,
                    y: 0.6 * raw[i].y + 0.4 * prev[i].y,
                },
                None => raw[i],
            };
        }
        self.previous = Some(smoothed);

        let hand: Vec<Point2> = smoothed
            .iter()
            .map(|p| Point2 {
                x: p.x * STAGE_WIDTH,
                y: p.y * STAGE_HEIGHT * aspect,
            })
            .collect();
        let stage_x = (hand[4].x + hand[8].x) * 0.5 - (STAGE_WIDTH * 0.5);

        let mut action = if cancelled { "cancel" } else { "none" };
        if ratio > 0.52 {
            if self.pinch_start_ms.is_some() {
                action = "end";
            }
            self.pinch_start_ms = None;
            self.armed = true;
        } else if self.armed && ratio < 0.30 {
            self.armed = false;
            self.pinch_start_ms = Some(time_ms);
            action = "begin";
        } else if self.pinch_start_ms.is_some() {
            action = "move";
        }

        let pinched = self.pinch_start_ms.is_some();
        let holding = self
            .pinch_start_ms
            .is_some_and(|start| time_ms - start >= 160.0);

        Ok(PinchOutput {
            tracked: true,
            pinched,
            holding,
            action: action.to_owned(),
            stage_x,
            hand,
        })
    }
}

/// Smoothed stage-space hand with per-landmark pressure estimates for freehand overlay rendering.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackedHand {
    /// 21 smoothed landmarks in `1200 x 750` stage coordinates.
    pub landmarks: Vec<Point2>,
    /// Per-landmark pressure `[0, 1]` (non-zero on pressing fingertips `4, 8, 12, 16, 20`).
    pub pressures: Vec<f64>,
}

/// Output emitted by [`FreehandRecognizer::sample`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FreehandOutput {
    /// Whether at least one hand was visible.
    pub visible: bool,
    /// Computed fingertip contacts ready to pass into [`crate::physics::LabPhysics::press_contacts`].
    pub contacts: Vec<ContactPoint>,
    /// Tracked hands in stage coordinates for optional skeleton visualization.
    pub hands: Vec<TrackedHand>,
}

/// Stateful multi-hand fingertip press recognizer.
#[derive(Clone, Debug)]
pub struct FreehandRecognizer {
    previous: Vec<[Point2; HAND_LANDMARK_COUNT]>,
    last_ms: f64,
}

impl Default for FreehandRecognizer {
    fn default() -> Self {
        Self::new()
    }
}

impl FreehandRecognizer {
    /// Creates an idle freehand recognizer.
    pub fn new() -> Self {
        Self {
            previous: Vec::new(),
            last_ms: f64::NEG_INFINITY,
        }
    }

    /// Resets tracking history.
    pub fn cancel(&mut self) {
        self.previous.clear();
    }

    /// Evaluates fingertip contacts for zero, one, or two hands against `geometry`.
    pub fn sample(
        &mut self,
        hands: &[Vec<Point2>],
        time_ms: f64,
        geometry: LabGeometry,
    ) -> Result<FreehandOutput, SwayError> {
        if !time_ms.is_finite()
            || !geometry.radius.is_finite()
            || geometry.radius <= 0.0
            || !geometry.height.is_finite()
            || !geometry.floor.is_finite()
        {
            return Err(SwayError::InvalidArgument(
                "time_ms and geometry must be finite with radius > 0".to_owned(),
            ));
        }

        // Validate all hands before mutating recognizer state.
        let mut raw_hands: Vec<[Point2; HAND_LANDMARK_COUNT]> = Vec::with_capacity(hands.len());
        for points in hands {
            if points.len() != HAND_LANDMARK_COUNT {
                return Err(SwayError::InvalidArgument(format!(
                    "expected {HAND_LANDMARK_COUNT} hand landmarks, got {}",
                    points.len()
                )));
            }
            let mut raw = [Point2 { x: 0.0, y: 0.0 }; HAND_LANDMARK_COUNT];
            for (dst, src) in raw.iter_mut().zip(points.iter()) {
                if !src.x.is_finite() || !src.y.is_finite() {
                    return Err(SwayError::InvalidArgument(
                        "hand landmarks must be finite".to_owned(),
                    ));
                }
                *dst = Point2 {
                    x: (1.0 - src.x) * STAGE_WIDTH,
                    y: src.y * STAGE_HEIGHT,
                };
            }
            raw_hands.push(raw);
        }

        let dt = (time_ms - self.last_ms).max(0.0) / 1000.0;
        if dt > 0.22 {
            self.cancel();
        }
        self.last_ms = self.last_ms.max(time_ms);

        let r = geometry.radius;
        let h = geometry.height;
        let floor = geometry.floor;
        let mut available = std::mem::take(&mut self.previous);
        let mut contacts = Vec::new();
        let mut tracked_hands = Vec::with_capacity(raw_hands.len());
        let mut next_previous = Vec::with_capacity(raw_hands.len());

        for raw in raw_hands {
            let best_idx = available
                .iter()
                .enumerate()
                .map(|(idx, cand)| (idx, distance(cand[0], raw[0])))
                .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .and_then(|(idx, dist)| (dist < 220.0).then_some(idx));
            let old = best_idx.map(|idx| available.swap_remove(idx));

            let mut hand = [Point2 { x: 0.0, y: 0.0 }; HAND_LANDMARK_COUNT];
            for i in 0..HAND_LANDMARK_COUNT {
                hand[i] = match old {
                    Some(prev) => Point2 {
                        x: 0.68 * raw[i].x + 0.32 * prev[i].x,
                        y: 0.68 * raw[i].y + 0.32 * prev[i].y,
                    },
                    None => raw[i],
                };
            }

            let palm = distance(hand[0], hand[9]).max(1.0);
            let curl: f64 = [8usize, 12, 16, 20]
                .into_iter()
                .map(|i| clamp01((1.5 - distance(hand[i], hand[0]) / palm) / 0.85))
                .sum::<f64>()
                / 4.0;

            let mut pressures = vec![0.0; HAND_LANDMARK_COUNT];
            for tip_idx in [4usize, 8, 12, 16, 20] {
                let tip = hand[tip_idx];
                let side_sign = if tip.x < STAGE_WIDTH * 0.5 { -1.0 } else { 1.0 };
                let u = (tip.x - STAGE_WIDTH * 0.5 - side_sign * DOME_OFFSET_X) / r;
                if u.abs() >= 1.0 || tip.y > floor + 0.4 * r {
                    continue;
                }
                let depth = tip.y - floor + h * (1.0 - u * u).sqrt();
                let force = clamp01(depth / (r * 0.52) + curl * 0.65 * clamp01(depth / (r * 0.14)))
                    * clamp01((1.0 - u.abs()) / 0.18)
                    * clamp01((floor + 0.4 * r - tip.y) / (0.3 * r));
                if force < 0.035 {
                    continue;
                }
                pressures[tip_idx] = force;
                let speed = match old {
                    Some(prev) if dt > 0.01 => clamp01((tip.y - prev[tip_idx].y) / (dt * r * 6.0)),
                    _ => 0.0,
                };
                contacts.push(ContactPoint {
                    side: if side_sign < 0.0 { "left" } else { "right" }.to_owned(),
                    u,
                    force,
                    speed,
                });
            }

            next_previous.push(hand);
            tracked_hands.push(TrackedHand {
                landmarks: hand.to_vec(),
                pressures,
            });
        }

        self.previous = next_previous;
        Ok(FreehandOutput {
            visible: !tracked_hands.is_empty(),
            contacts,
            hands: tracked_hands,
        })
    }
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

fn distance(a: Point2, b: Point2) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}
