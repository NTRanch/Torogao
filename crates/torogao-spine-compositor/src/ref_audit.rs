//! The matched-pose audit suite: score a candidate measure set
//! against a registered reference-target registry
//! ([`crate::ref_registry`]) and emit bar-shaped rows.
//!
//! The rows are the point. A motion bar presupposes its quantities;
//! when a candidate has no instance of a presupposed quantity (the
//! Phase 12 failure: a slow face travel that exists in neither the
//! timeline nor the rig's vocabulary), the comparison can only say
//! MISSING. Here the quantities are *registered* first — transitions
//! with expected dynamics, angle targets, feature deltas, draw
//! orders — and the audit derives each row from the registration:
//!
//! - one rise / onset-to-settle / overshoot row per adopted
//!   registered transition, measured on the candidate's face channel
//!   by the event miner ([`crate::clip_events`]);
//! - one held-fraction row when the sheet registers an expectation;
//! - one travel row per adopted face-angle target, from candidate
//!   frames matched on the yaw/pitch channels;
//! - one delta row per adopted feature delta, from channel means
//!   over the two states' frames;
//! - one draw-order row per (adopted pose, plane), so a wrong order
//!   fails *localised to the plane and the first offending frame*
//!   instead of as one flat count;
//! - a `face_order` sidecar listing the candidate's mined transition
//!   onsets beside the registered expected onsets.
//!
//! Verdicts are `pass`, `fail`, or `missing`. `missing` is a
//! first-class outcome, never a zero-fill: a registered transition
//! the candidate never performs, a channel the candidate does not
//! carry, a pose no frame matches. Non-adopted registrations are
//! skipped and counted as `skipped`, so an exclusion on the sheet is
//! visible in the report rather than silent.
//!
//! The report ([`AuditReport`]) mirrors the motion-bar compare
//! shape (`results` rows with name/path/target/tolerance/measured/
//! delta/delta_rel/verdict, plus counts and a digest), so existing
//! verdict-pack tooling can read it.

use crate::clip_events::{held_fraction, transition_dynamics, ClipMeasure, MineParams};
use crate::ref_registry::{canonical_json, sha256_hex, Registry, Tolerance};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Wire schema identifier for an audit report document.
pub const AUDIT_SCHEMA: &str = "torogao-ref-audit/1";
/// Bar path of the transition rise row.
pub const PATH_TRANSITION_RISE: &str = "/regions/face/transition/rise_10_90_ms";
/// Bar path of the transition onset-to-settle row.
pub const PATH_TRANSITION_SETTLE: &str = "/regions/face/transition/onset_to_settle_ms";
/// Bar path of the transition overshoot row.
pub const PATH_TRANSITION_OVERSHOOT: &str = "/regions/face/transition/overshoot_ratio";
/// Bar path of the face held-fraction row.
pub const PATH_HELD_FRACTION: &str = "/regions/face/holds/held_fraction_of_time";

/// Which candidate channels the audit reads. Names are explicit
/// parameters (not conventions) so a candidate's own channel names
/// stay its own.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditOptions {
    /// Continuous channel the face transitions are measured on
    /// (e.g. a state-index channel or a face-centroid channel).
    pub face_channel: String,
    /// Channel carrying face travel in px for angle-target rows and
    /// transition notes. May equal `face_channel`.
    pub face_travel_channel: String,
    /// Channel carrying head yaw in degrees, for angle matching.
    pub yaw_channel: String,
    /// Channel carrying head pitch in degrees, for angle matching.
    pub pitch_channel: String,
    /// State series carrying the expression states.
    pub face_states: String,
    /// Mining parameters (hold epsilon, settle band, peak floor).
    pub mine: MineParams,
}

impl Default for AuditOptions {
    fn default() -> Self {
        AuditOptions {
            face_channel: "face_state_index".to_string(),
            face_travel_channel: "face_travel_px".to_string(),
            yaw_channel: "face_yaw_deg".to_string(),
            pitch_channel: "face_pitch_deg".to_string(),
            face_states: "face_state".to_string(),
            mine: MineParams::default(),
        }
    }
}

/// A row's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// Measured and inside the registered tolerance.
    Pass,
    /// Measured and outside the registered tolerance.
    Fail,
    /// Registered but not measurable in this candidate.
    Missing,
}

/// One audit row, in the motion-bar compare shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditRow {
    /// Row name (e.g. "face_transition_rise_10_90_ms").
    pub name: String,
    /// Bar-style quantity path.
    pub path: String,
    /// Registered target, when the row scores against one.
    pub target: Option<f64>,
    /// Registered tolerance, when the row scores against one.
    pub tolerance: Option<Tolerance>,
    /// Measured value; absent exactly when the verdict is `missing`.
    pub measured: Option<f64>,
    /// `measured - target`, when both exist.
    pub delta: Option<f64>,
    /// `delta / target`, when both exist and the target is non-zero.
    pub delta_rel: Option<f64>,
    /// The verdict.
    pub verdict: Verdict,
    /// Localisation and method notes (frames, planes, channels).
    pub note: String,
}

/// The `face_order` sidecar: candidate transition onsets beside the
/// registered expectations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceOrderSidecar {
    /// Mined onsets of the candidate's face-state transitions, in ms.
    pub candidate_onsets_ms: Vec<f64>,
    /// Registered expected onsets of adopted transitions, in ms.
    pub registered_onsets_ms: Vec<f64>,
}

/// Sidecars of an audit report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditSidecars {
    /// Face-transition onsets, candidate vs registered.
    pub face_order: FaceOrderSidecar,
}

/// Row counts of an audit report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditCounts {
    /// Rows with verdict `pass`.
    pub pass: usize,
    /// Rows with verdict `fail`.
    pub fail: usize,
    /// Rows with verdict `missing`.
    pub missing: usize,
    /// Registrations skipped because they are not adopted.
    pub skipped: usize,
    /// Total rows emitted (pass + fail + missing).
    pub total: usize,
}

/// An audit report document (`torogao-ref-audit/1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditReport {
    /// [`AUDIT_SCHEMA`].
    pub schema: String,
    /// Registry the rows were derived from (id + freeze digest).
    pub registry_id: String,
    /// Freeze digest of the registry.
    pub registry_digest: String,
    /// Subject of the candidate measure set.
    pub candidate_subject: String,
    /// True when every emitted row passes.
    pub all_pass: bool,
    /// The rows, in derivation order.
    pub results: Vec<AuditRow>,
    /// Sidecars (face order).
    pub sidecars: AuditSidecars,
    /// Row counts.
    pub counts: AuditCounts,
    /// SHA-256 over the canonical serialization with this field cleared.
    pub digest: Option<String>,
}

impl AuditReport {
    /// Serialize to JSON text.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("audit report serialization cannot fail")
    }

    /// Digest over the canonical report (digest field cleared).
    pub fn freeze_digest(&self) -> String {
        let mut cleared = self.clone();
        cleared.digest = None;
        let value = serde_json::to_value(&cleared).expect("audit report serialization");
        sha256_hex(canonical_json(&value).as_bytes())
    }
}

/// Why an audit could not run at all. (Row-level problems are rows,
/// not errors: a candidate that lacks a registered transition still
/// gets its report, with `missing` rows.)
#[derive(Debug, Clone, PartialEq)]
pub enum AuditError {
    /// The registry failed validation.
    Registry(crate::ref_registry::RegistryError),
    /// The candidate measure set failed validation.
    Measure(crate::clip_events::MeasureError),
    /// The state series named in the options is absent; transitions
    /// and held rows cannot be derived without it.
    MissingStateSeries(String),
}

impl fmt::Display for AuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuditError::Registry(e) => write!(f, "audit registry refused: {e}"),
            AuditError::Measure(e) => write!(f, "audit candidate refused: {e}"),
            AuditError::MissingStateSeries(name) => {
                write!(f, "candidate carries no state series named {name}")
            }
        }
    }
}

impl std::error::Error for AuditError {}

impl From<crate::ref_registry::RegistryError> for AuditError {
    fn from(error: crate::ref_registry::RegistryError) -> Self {
        AuditError::Registry(error)
    }
}

impl From<crate::clip_events::MeasureError> for AuditError {
    fn from(error: crate::clip_events::MeasureError) -> Self {
        AuditError::Measure(error)
    }
}

fn scored_row(
    name: String,
    path: &str,
    target: f64,
    tolerance: Tolerance,
    measured: Option<f64>,
    note: String,
) -> AuditRow {
    match measured {
        Some(value) => AuditRow {
            name,
            path: path.to_string(),
            target: Some(target),
            tolerance: Some(tolerance),
            measured: Some(value),
            delta: Some(value - target),
            delta_rel: if target != 0.0 {
                Some((value - target) / target)
            } else {
                None
            },
            verdict: if tolerance.accepts(target, value) {
                Verdict::Pass
            } else {
                Verdict::Fail
            },
            note,
        },
        None => AuditRow {
            name,
            path: path.to_string(),
            target: Some(target),
            tolerance: Some(tolerance),
            measured: None,
            delta: None,
            delta_rel: None,
            verdict: Verdict::Missing,
            note,
        },
    }
}

/// Run the audit: derive every row the registry registers from the
/// candidate measure set and score it.
///
/// The candidate must carry the state series named in
/// `options.face_states`; without it no transition row can be
/// derived and the audit refuses with
/// [`AuditError::MissingStateSeries`] rather than emitting an
/// all-missing report that looks like a measurement.
pub fn audit(
    registry: &Registry,
    candidate: &ClipMeasure,
    options: &AuditOptions,
) -> Result<AuditReport, AuditError> {
    registry.validate()?;
    candidate.validate()?;
    let states = candidate
        .state_series(&options.face_states)
        .ok_or_else(|| AuditError::MissingStateSeries(options.face_states.clone()))?;
    let dt = candidate.dt_ms;
    let mut rows: Vec<AuditRow> = Vec::new();
    let mut skipped = 0usize;
    let mut candidate_onsets: Vec<f64> = Vec::new();
    for index in 1..states.samples.len() {
        if states.samples[index] != states.samples[index - 1] {
            candidate_onsets.push(index as f64 * dt);
        }
    }
    let mut registered_onsets: Vec<f64> = Vec::new();

    if let Some(sheet) = &registry.expression_sheet {
        audit_transitions(
            sheet,
            candidate,
            states,
            options,
            &mut rows,
            &mut skipped,
            &mut registered_onsets,
        );
        audit_held_fraction(sheet, candidate, options, &mut rows);
        audit_feature_deltas(sheet, candidate, states, &mut rows, &mut skipped);
    }
    if let Some(sheet) = &registry.face_angle_sheet {
        audit_angle_targets(sheet, candidate, options, &mut rows, &mut skipped);
    }
    for sheet in &registry.gesture_sheets {
        audit_gesture_sheet(sheet, candidate, states, options, &mut rows, &mut skipped);
    }

    let counts = AuditCounts {
        pass: rows.iter().filter(|r| r.verdict == Verdict::Pass).count(),
        fail: rows.iter().filter(|r| r.verdict == Verdict::Fail).count(),
        missing: rows
            .iter()
            .filter(|r| r.verdict == Verdict::Missing)
            .count(),
        skipped,
        total: rows.len(),
    };
    let mut report = AuditReport {
        schema: AUDIT_SCHEMA.to_string(),
        registry_id: registry.registry_id.clone(),
        registry_digest: registry.freeze_digest(),
        candidate_subject: candidate.subject.clone(),
        all_pass: counts.fail == 0 && counts.missing == 0,
        results: rows,
        sidecars: AuditSidecars {
            face_order: FaceOrderSidecar {
                candidate_onsets_ms: candidate_onsets,
                registered_onsets_ms: registered_onsets,
            },
        },
        counts,
        digest: None,
    };
    report.digest = Some(report.freeze_digest());
    Ok(report)
}

/// First change index of `from -> to` in the state samples, plus the
/// end (exclusive) of the entered state's run.
fn find_transition(samples: &[String], from: &str, to: &str) -> Option<(usize, usize)> {
    for index in 1..samples.len() {
        if samples[index - 1] == from && samples[index] == to {
            let mut end = index + 1;
            while end < samples.len() && samples[end] == to {
                end += 1;
            }
            return Some((index, end));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn audit_transitions(
    sheet: &crate::ref_registry::ExpressionSheet,
    candidate: &ClipMeasure,
    states: &crate::clip_events::StateSeries,
    options: &AuditOptions,
    rows: &mut Vec<AuditRow>,
    skipped: &mut usize,
    registered_onsets: &mut Vec<f64>,
) {
    let face = candidate.channel(&options.face_channel);
    let travel_channel = candidate.channel(&options.face_travel_channel);
    for transition in &sheet.transitions {
        if !transition.adoption.adopted {
            *skipped += 1;
            continue;
        }
        if let Some(onset) = transition.expected_onset_ms {
            registered_onsets.push(onset);
        }
        let prefix = &transition.row_prefix;
        let found = find_transition(
            &states.samples,
            &transition.from_state,
            &transition.to_state,
        );
        let dynamics = found.and_then(|(change, run_end)| {
            face.and_then(|channel| {
                transition_dynamics(
                    &channel.samples,
                    candidate.dt_ms,
                    change,
                    run_end,
                    options.mine.settle_band_frac,
                )
                .map(|dyn_| (change, dyn_))
            })
        });
        let (rise, settle, overshoot, note) = match (&found, &dynamics) {
            (Some(_), Some((change, dyn_))) => {
                let change = *change;
                let mut note = format!(
                    "transition at frame {change} on channel {}",
                    options.face_channel
                );
                if let Some(travel) = travel_channel {
                    let window_end = (change + 1).min(travel.samples.len());
                    let start = travel.samples[change - 1];
                    let peak = travel.samples[change..window_end]
                        .iter()
                        .fold(0.0f64, |acc, v| acc.max((v - start).abs()));
                    note.push_str(&format!(
                        "; travel channel {} first-step excursion {peak} px",
                        options.face_travel_channel
                    ));
                }
                (
                    Some(dyn_.rise_10_90_ms),
                    Some(dyn_.onset_to_settle_ms),
                    Some(dyn_.overshoot_ratio),
                    note,
                )
            }
            (Some((change, _)), None) => (
                None,
                None,
                None,
                format!(
                    "state change at frame {change} carries no travel on channel {}",
                    options.face_channel
                ),
            ),
            (None, _) => (
                None,
                None,
                None,
                format!(
                    "candidate never performs {} -> {}",
                    transition.from_state, transition.to_state
                ),
            ),
        };
        rows.push(scored_row(
            format!("{prefix}_rise_10_90_ms"),
            PATH_TRANSITION_RISE,
            transition.expected_rise_10_90_ms.target,
            transition.expected_rise_10_90_ms.tolerance,
            rise,
            note.clone(),
        ));
        rows.push(scored_row(
            format!("{prefix}_onset_to_settle_ms"),
            PATH_TRANSITION_SETTLE,
            transition.expected_onset_to_settle_ms.target,
            transition.expected_onset_to_settle_ms.tolerance,
            settle,
            note.clone(),
        ));
        rows.push(scored_row(
            format!("{prefix}_overshoot_ratio"),
            PATH_TRANSITION_OVERSHOOT,
            transition.expected_overshoot_ratio.target,
            transition.expected_overshoot_ratio.tolerance,
            overshoot,
            note,
        ));
    }
}

fn audit_held_fraction(
    sheet: &crate::ref_registry::ExpressionSheet,
    candidate: &ClipMeasure,
    options: &AuditOptions,
    rows: &mut Vec<AuditRow>,
) {
    let Some(held) = &sheet.expected_held_fraction else {
        return;
    };
    let measured = candidate
        .channel(&options.face_channel)
        .and_then(|channel| held_fraction(&channel.samples, options.mine.hold_epsilon));
    rows.push(scored_row(
        "face_held_fraction".to_string(),
        PATH_HELD_FRACTION,
        held.target,
        held.tolerance,
        measured,
        match measured {
            Some(_) => format!(
                "held steps on channel {} within epsilon {}",
                options.face_channel, options.mine.hold_epsilon
            ),
            None => format!(
                "candidate carries no channel {} with two or more samples",
                options.face_channel
            ),
        },
    ));
}

fn audit_feature_deltas(
    sheet: &crate::ref_registry::ExpressionSheet,
    candidate: &ClipMeasure,
    states: &crate::clip_events::StateSeries,
    rows: &mut Vec<AuditRow>,
    skipped: &mut usize,
) {
    for delta in &sheet.feature_deltas {
        if !delta.adoption.adopted {
            *skipped += 1;
            continue;
        }
        let measured = candidate.channel(&delta.channel).and_then(|channel| {
            let mean_over = |state: &str| -> Option<f64> {
                let mut sum = 0.0f64;
                let mut count = 0usize;
                for (index, label) in states.samples.iter().enumerate() {
                    if label == state {
                        sum += channel.samples[index];
                        count += 1;
                    }
                }
                if count == 0 {
                    None
                } else {
                    Some(sum / count as f64)
                }
            };
            match (mean_over(&delta.from_state), mean_over(&delta.to_state)) {
                (Some(from), Some(to)) => Some(to - from),
                _ => None,
            }
        });
        rows.push(scored_row(
            format!("expression_{}_{}", delta.to_state, delta.feature),
            "/regions/face/expression/delta",
            delta.expected_delta.target,
            delta.expected_delta.tolerance,
            measured,
            match measured {
                Some(_) => format!(
                    "channel {} mean over {} frames minus mean over {} frames",
                    delta.channel, delta.to_state, delta.from_state
                ),
                None => format!(
                    "channel {} or one of its states is absent from the candidate",
                    delta.channel
                ),
            },
        ));
    }
}

fn audit_angle_targets(
    sheet: &crate::ref_registry::FaceAngleSheet,
    candidate: &ClipMeasure,
    options: &AuditOptions,
    rows: &mut Vec<AuditRow>,
    skipped: &mut usize,
) {
    let yaw = candidate.channel(&options.yaw_channel);
    let pitch = candidate.channel(&options.pitch_channel);
    let travel = candidate.channel(&options.face_travel_channel);
    for target in &sheet.targets {
        if !target.adoption.adopted {
            *skipped += 1;
            continue;
        }
        // A frame matches the cell when both angle channels are
        // within half a grid step (10 deg yaw, 6 deg pitch) of the
        // cell centre. Measured travel is the largest excursion of
        // the travel channel across matched frames, from the value
        // at the first matched frame.
        let measured = match (yaw, pitch, travel) {
            (Some(yaw), Some(pitch), Some(travel)) => {
                let mut baseline: Option<f64> = None;
                let mut peak = 0.0f64;
                let mut matched = false;
                for index in 0..yaw.samples.len() {
                    let dy = (yaw.samples[index] - target.yaw_deg).abs();
                    let dp = (pitch.samples[index] - target.pitch_deg).abs();
                    if dy <= 10.0 && dp <= 6.0 {
                        matched = true;
                        let base = *baseline.get_or_insert(travel.samples[index]);
                        peak = peak.max((travel.samples[index] - base).abs());
                    }
                }
                if matched {
                    Some(peak)
                } else {
                    None
                }
            }
            _ => None,
        };
        rows.push(scored_row(
            format!("face_angle_{}_travel", target.id),
            "/regions/face/angle/travel",
            target.expected_travel.target,
            target.expected_travel.tolerance,
            measured,
            match measured {
                Some(_) => format!(
                    "frames matched on {} / {} within half a grid step",
                    options.yaw_channel, options.pitch_channel
                ),
                None => "no candidate frames match this angle cell".to_string(),
            },
        ));
    }
}

fn audit_gesture_sheet(
    sheet: &crate::ref_registry::GestureSheet,
    candidate: &ClipMeasure,
    states: &crate::clip_events::StateSeries,
    _options: &AuditOptions,
    rows: &mut Vec<AuditRow>,
    skipped: &mut usize,
) {
    for pose in &sheet.poses {
        if !pose.adoption.adopted {
            *skipped += 1;
            continue;
        }
        // Frames the pose applies to: frames carrying its bound
        // state, or every frame when unbound.
        let applies: Vec<bool> = match &pose.state {
            Some(state) => states.samples.iter().map(|s| s == state).collect(),
            None => vec![true; states.samples.len()],
        };
        let applied_count = applies.iter().filter(|a| **a).count();
        for plane in &pose.draw_order {
            let (measured, note) = match &candidate.draw_order {
                None => (None, "candidate carries no draw order".to_string()),
                Some(order) => {
                    if applied_count == 0 {
                        (
                            None,
                            "no candidate frames carry the pose's state".to_string(),
                        )
                    } else {
                        let violation =
                            first_order_violation(order, &pose.draw_order, plane, &applies);
                        match violation {
                            None => (
                                Some(0.0),
                                format!(
                                    "plane {plane} keeps its registered rank in all {applied_count} applied frames"
                                ),
                            ),
                            Some((frame, detail)) => (
                                Some(1.0),
                                format!("frame {frame}: {detail}"),
                            ),
                        }
                    }
                }
            };
            rows.push(scored_row(
                format!("draw_order_{}_{}", pose.id, plane),
                "/draw_order/plane_rank_violations",
                0.0,
                Tolerance::Abs(0.0),
                measured,
                note,
            ));
        }
    }
}

/// First frame where `plane`'s relative order against the other
/// registered planes disagrees with the registered order, among
/// frames where `applies` holds. Returns the frame index and a
/// localisation naming the inverted pair.
fn first_order_violation(
    order: &crate::clip_events::DrawOrderSeries,
    registered: &[String],
    plane: &str,
    applies: &[bool],
) -> Option<(usize, String)> {
    let registered_rank: std::collections::BTreeMap<&str, usize> = registered
        .iter()
        .enumerate()
        .map(|(rank, name)| (name.as_str(), rank))
        .collect();
    for (frame_index, frame) in order.frames.iter().enumerate() {
        if !applies[frame_index] {
            continue;
        }
        // Present registered planes, in the frame's own order.
        let present: Vec<&str> = frame
            .iter()
            .map(String::as_str)
            .filter(|name| registered_rank.contains_key(name))
            .collect();
        if !present.contains(&plane) {
            return Some((
                frame_index,
                format!("plane {plane} is not drawn though the pose applies"),
            ));
        }
        for pair in present.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if registered_rank[a] > registered_rank[b] && (a == plane || b == plane) {
                return Some((
                    frame_index,
                    format!(
                        "plane order inverted: {b} drawn over {a}, registered {} below {}",
                        b, a
                    ),
                ));
            }
        }
    }
    None
}
