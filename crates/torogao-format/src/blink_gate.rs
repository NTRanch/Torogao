//! Blink subsystem conformance gate (STD-F2 / GAP-10).
//!
//! The facestate recipe table declares a blink subsystem
//! ([`BlinkDeclaration`]: a randomised interval band, a pulse
//! duration, and weight-gated suppression rules), but a
//! declaration alone proves nothing about a clip. This gate
//! measures a `torogao-motion-clip/2` clip's blink channel
//! mechanically and checks the measurement against the
//! declaration:
//!
//! - **presence** — at least one blink pulse occurs;
//! - **spacing band** — every centre-to-centre gap, and the
//!   leading gap from the clip start to the first pulse
//!   centre, lies inside the declared interval band
//!   (inclusive). The trailing gap (last centre to clip end)
//!   is right-censored — the clip ends mid-interval — so it
//!   is reported, never gated;
//! - **randomisation** — the doctrine interval is *randomised*
//!   (STD-F2: Random(2, 6) s), checked mechanically, not by
//!   eye: with two or more gaps the gate refuses when every
//!   gap is identical (zero variance is deterministic
//!   spacing), and with four or more gaps it additionally
//!   requires a coefficient of variation of at least 0.05.
//!   A single gap cannot evidence randomisation, so with
//!   fewer than two gaps this sub-gate is HELD-UNTESTED;
//! - **pulse duration** — each pulse's width at half depth
//!   (the width the finished-class lane measured on the Pell
//!   long idle: a 1.0 -> 0.0 -> 1.0 pulse keyed over 6 frames
//!   measures 3 frames at half depth) lies within
//!   `max(1 frame, 25% of declared)` of the declared
//!   duration;
//! - **suppression** — where the clip carries a channel named
//!   by a `suppress_when` rule, no pulse centre may fall on a
//!   frame where that channel's sampled value exceeds the
//!   rule's threshold (the [`blink_suppressed`] semantics,
//!   evaluated at each pulse centre). Where the clip carries none of the
//!   declared suppression channels the sub-gate is
//!   HELD-UNTESTED with that reason — never passed.
//!
//! A pulse is a contiguous excursion of the blink channel
//! past the midpoint between its rest value (the per-frame
//! median) and its extreme value, in whichever direction the
//! channel travels farther from rest (Pell's `Blink`
//! parameter rests at 1.0 and dips to 0.0; a morph weight
//! would rest at 0.0 and rise). Pulse centres and half-depth
//! widths come from linear interpolation of the threshold
//! crossings, so they are fractional-frame exact for the
//! linear segments the format samples.
//!
//! Every sub-gate reports TRIPPED (named problems), PASS, or
//! HELD-UNTESTED (named reason). The overall verdict passes
//! only when no sub-gate trips; a held sub-gate never passes
//! the gate by itself and never fails it — it is named in
//! the report so the record shows exactly what was not
//! exercised.

use crate::error::TorogaoError;
use crate::facestate::BlinkDeclaration;
use crate::motion_clip_eval::Clip2;
use std::collections::BTreeMap;

/// The blink gate's typed error (the crate error).
pub type BlinkGateError = TorogaoError;
/// The blink gate's result type.
pub type BlinkGateResult<T> = Result<T, TorogaoError>;

fn refuse<T>(code: &str, message: impl Into<String>) -> BlinkGateResult<T> {
    Err(TorogaoError::new(code, message))
}

/// One measured blink pulse.
#[derive(Debug, Clone, PartialEq)]
pub struct BlinkPulse {
    /// Pulse centre in fractional frames (midpoint of the
    /// two half-depth crossings).
    pub centre_frame: f64,
    /// Pulse centre in seconds from the clip start.
    pub centre_seconds: f64,
    /// Frame of the deepest sample inside the pulse.
    pub peak_frame: i64,
    /// Deepest sampled value inside the pulse.
    pub peak_value: f64,
    /// Width at half depth, in seconds.
    pub half_depth_width_seconds: f64,
}

/// The mechanical measurement of one clip's blink channel,
/// before any declaration is applied.
#[derive(Debug, Clone, PartialEq)]
pub struct BlinkMeasurement {
    /// Blink channel name that was measured.
    pub channel: String,
    /// Rest value: the median of the per-frame samples.
    pub rest_value: f64,
    /// Full sampled range of the channel (max - min).
    pub channel_range: f64,
    /// Pulses in frame order.
    pub pulses: Vec<BlinkPulse>,
    /// Centre-to-centre gaps in seconds, in order.
    pub gaps_seconds: Vec<f64>,
    /// Clip start to first pulse centre, in seconds (`None`
    /// when there are no pulses).
    pub leading_gap_seconds: Option<f64>,
    /// Last pulse centre to clip end, in seconds. Reported
    /// only: the interval is right-censored by the clip end.
    pub trailing_gap_seconds: Option<f64>,
}

/// One sub-gate's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubGateStatus {
    /// The sub-gate ran and every check held.
    Pass,
    /// The sub-gate ran and tripped; `problems` names each
    /// failure.
    Tripped,
    /// The clip does not exercise this sub-gate; the reason
    /// is recorded, and the sub-gate is neither passed nor
    /// failed.
    HeldUntested,
}

/// One named sub-gate outcome in a conformance report.
#[derive(Debug, Clone, PartialEq)]
pub struct SubGateOutcome {
    /// Sub-gate name (stable, machine-matched by tests and
    /// trial tooling).
    pub name: String,
    /// Outcome.
    pub status: SubGateStatus,
    /// Named problems (TRIPPED) or the held reason
    /// (HELD-UNTESTED); empty on PASS.
    pub problems: Vec<String>,
}

/// The full conformance report for one clip against one
/// blink declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct BlinkReport {
    /// The measurement the verdict rests on.
    pub measurement: BlinkMeasurement,
    /// Sub-gate outcomes in gate order.
    pub sub_gates: Vec<SubGateOutcome>,
}

impl BlinkReport {
    /// True when no sub-gate tripped. HELD-UNTESTED
    /// sub-gates do not pass the gate by themselves; they
    /// are named in the report.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.sub_gates
            .iter()
            .all(|gate| gate.status != SubGateStatus::Tripped)
    }

    /// The outcome of one named sub-gate, when present.
    #[must_use]
    pub fn sub_gate(&self, name: &str) -> Option<&SubGateOutcome> {
        self.sub_gates.iter().find(|gate| gate.name == name)
    }
}

fn outcome(name: &str, status: SubGateStatus, problems: Vec<String>) -> SubGateOutcome {
    SubGateOutcome {
        name: name.to_string(),
        status,
        problems,
    }
}

/// Measures the blink channel of `clip` mechanically:
/// samples the named scalar channel at every integer frame
/// of the clip range, takes the median as the rest value,
/// and finds pulses as excursions past half depth toward
/// the channel's farther extreme. Refuses by name when the
/// channel is absent or not scalar.
pub fn measure_blink(clip: &Clip2, channel_name: &str) -> BlinkGateResult<BlinkMeasurement> {
    let Some(channel) = clip.channels.iter().find(|c| c.target.name == channel_name) else {
        return refuse(
            "blink_channel_missing",
            format!("clip {} carries no channel named {channel_name}", clip.name),
        );
    };
    if channel.components() != 1 {
        return refuse(
            "blink_channel_not_scalar",
            format!(
                "blink channel {channel_name} has {} components, expected 1",
                channel.components()
            ),
        );
    }
    let fps = clip.rate.fps();
    let start = clip.range.start;
    let end = clip.range.end;
    let samples: Vec<f64> = (start..=end)
        .map(|frame| channel.sample(frame as f64)[0])
        .collect();
    let mut sorted = samples.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rest_value = sorted[sorted.len() / 2];
    let min = sorted[0];
    let max = sorted[sorted.len() - 1];
    let channel_range = max - min;
    let mut pulses = Vec::new();
    if channel_range >= 0.25 {
        // Direction: toward whichever extreme is farther
        // from rest. `sign` maps a sample to its depth past
        // rest in that direction.
        let dip = rest_value - min >= max - rest_value;
        let extreme = if dip { min } else { max };
        let half = rest_value + (extreme - rest_value) * 0.5;
        let past = |v: f64| if dip { v <= half } else { v >= half };
        let mut i = 0usize;
        while i < samples.len() {
            if !past(samples[i]) {
                i += 1;
                continue;
            }
            let run_start = i;
            let mut peak_idx = i;
            while i < samples.len() && past(samples[i]) {
                let depth = (samples[i] - rest_value).abs();
                if depth > (samples[peak_idx] - rest_value).abs() {
                    peak_idx = i;
                }
                i += 1;
            }
            let run_end = i - 1;
            // Fractional crossing frames by linear
            // interpolation on the sampled segments.
            let cross_in = if run_start == 0 {
                start as f64
            } else {
                interpolate_crossing(
                    start as f64 + (run_start - 1) as f64,
                    samples[run_start - 1],
                    start as f64 + run_start as f64,
                    samples[run_start],
                    half,
                )
            };
            let cross_out = if run_end + 1 >= samples.len() {
                end as f64
            } else {
                interpolate_crossing(
                    start as f64 + run_end as f64,
                    samples[run_end],
                    start as f64 + (run_end + 1) as f64,
                    samples[run_end + 1],
                    half,
                )
            };
            let centre_frame = (cross_in + cross_out) / 2.0;
            pulses.push(BlinkPulse {
                centre_frame,
                centre_seconds: (centre_frame - start as f64) / fps,
                peak_frame: start + peak_idx as i64,
                peak_value: samples[peak_idx],
                half_depth_width_seconds: (cross_out - cross_in) / fps,
            });
        }
    }
    let gaps_seconds: Vec<f64> = pulses
        .windows(2)
        .map(|pair| (pair[1].centre_frame - pair[0].centre_frame) / fps)
        .collect();
    let leading_gap_seconds = pulses
        .first()
        .map(|pulse| (pulse.centre_frame - start as f64) / fps);
    let trailing_gap_seconds = pulses
        .last()
        .map(|pulse| (end as f64 - pulse.centre_frame) / fps);
    Ok(BlinkMeasurement {
        channel: channel_name.to_string(),
        rest_value,
        channel_range,
        pulses,
        gaps_seconds,
        leading_gap_seconds,
        trailing_gap_seconds,
    })
}

fn interpolate_crossing(f0: f64, v0: f64, f1: f64, v1: f64, level: f64) -> f64 {
    if (v1 - v0).abs() < f64::EPSILON {
        return f0;
    }
    f0 + (level - v0) / (v1 - v0) * (f1 - f0)
}

/// Runs the blink conformance gate: measures `clip`'s
/// `channel_name` channel and checks the measurement
/// against `declaration`. Never refuses for a nonconforming
/// clip — nonconformance is the report's content; it
/// refuses only when the channel cannot be measured at
/// all (absent or non-scalar), which the report cannot
/// express.
pub fn verify_blink_conformance(
    clip: &Clip2,
    declaration: &BlinkDeclaration,
    channel_name: &str,
) -> BlinkGateResult<BlinkReport> {
    let measurement = measure_blink(clip, channel_name)?;
    let fps = clip.rate.fps();
    let mut sub_gates = Vec::new();

    // Presence.
    if measurement.pulses.is_empty() {
        sub_gates.push(outcome(
            "blink_events_occur",
            SubGateStatus::Tripped,
            vec![format!(
                "no blink pulses in channel {} (sampled range {:.4})",
                measurement.channel, measurement.channel_range
            )],
        ));
    } else {
        sub_gates.push(outcome(
            "blink_events_occur",
            SubGateStatus::Pass,
            Vec::new(),
        ));
    }

    // Declaration sanity + spacing band.
    let interval_ok = declaration.interval_seconds.len() == 2
        && declaration.interval_seconds[0] > 0.0
        && declaration.interval_seconds[0] <= declaration.interval_seconds[1];
    if !interval_ok {
        sub_gates.push(outcome(
            "blink_spacing_band",
            SubGateStatus::Tripped,
            vec![format!(
                "declaration interval_seconds {:?} is not a [min, max] band with 0 < min <= max",
                declaration.interval_seconds
            )],
        ));
        sub_gates.push(outcome(
            "blink_spacing_randomised",
            SubGateStatus::HeldUntested,
            vec!["spacing band is malformed; randomisation cannot be judged".to_string()],
        ));
    } else {
        let (lo, hi) = (
            declaration.interval_seconds[0],
            declaration.interval_seconds[1],
        );
        if measurement.gaps_seconds.is_empty() {
            sub_gates.push(outcome(
                "blink_spacing_band",
                SubGateStatus::HeldUntested,
                vec!["fewer than two pulses: no centre-to-centre gap exists".to_string()],
            ));
        } else {
            let mut problems = Vec::new();
            if let Some(leading) = measurement.leading_gap_seconds {
                if !(lo - 1e-9..=hi + 1e-9).contains(&leading) {
                    problems.push(format!(
                        "leading gap {leading:.4} s outside declared band [{lo}, {hi}] s"
                    ));
                }
            }
            for (idx, gap) in measurement.gaps_seconds.iter().enumerate() {
                if !(lo - 1e-9..=hi + 1e-9).contains(gap) {
                    problems.push(format!(
                        "gap {} {:.4} s outside declared band [{}, {}] s",
                        idx + 1,
                        gap,
                        lo,
                        hi
                    ));
                }
            }
            let status = if problems.is_empty() {
                SubGateStatus::Pass
            } else {
                SubGateStatus::Tripped
            };
            sub_gates.push(outcome("blink_spacing_band", status, problems));
        }

        // Randomisation, mechanically: zero-variance gaps
        // are deterministic spacing; with >= 4 gaps a
        // coefficient of variation below 0.05 is refused
        // as effectively constant.
        if measurement.gaps_seconds.len() < 2 {
            sub_gates.push(outcome(
                "blink_spacing_randomised",
                SubGateStatus::HeldUntested,
                vec!["fewer than two gaps: randomisation cannot be evidenced".to_string()],
            ));
        } else {
            let gaps = &measurement.gaps_seconds;
            let all_equal = gaps.iter().all(|gap| (gap - gaps[0]).abs() <= 1e-9);
            let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
            let variance =
                gaps.iter().map(|gap| (gap - mean).powi(2)).sum::<f64>() / gaps.len() as f64;
            let cv = if mean > 0.0 {
                variance.sqrt() / mean
            } else {
                0.0
            };
            if all_equal {
                sub_gates.push(outcome(
                    "blink_spacing_randomised",
                    SubGateStatus::Tripped,
                    vec![format!(
                        "all {} gaps identical at {:.4} s: deterministic spacing, not randomised",
                        gaps.len(),
                        gaps[0]
                    )],
                ));
            } else if gaps.len() >= 4 && cv < 0.05 {
                sub_gates.push(outcome(
                    "blink_spacing_randomised",
                    SubGateStatus::Tripped,
                    vec![format!(
                        "gap coefficient of variation {cv:.4} below 0.05 over {} gaps: effectively constant spacing",
                        gaps.len()
                    )],
                ));
            } else {
                sub_gates.push(outcome(
                    "blink_spacing_randomised",
                    SubGateStatus::Pass,
                    Vec::new(),
                ));
            }
        }
    }

    // Pulse duration against the declared duration.
    if measurement.pulses.is_empty() {
        sub_gates.push(outcome(
            "blink_pulse_duration",
            SubGateStatus::HeldUntested,
            vec!["no pulses to measure".to_string()],
        ));
    } else {
        let declared = declaration.duration_seconds;
        let tolerance = (1.0 / fps).max(declared.abs() * 0.25);
        let mut problems = Vec::new();
        for (idx, pulse) in measurement.pulses.iter().enumerate() {
            if (pulse.half_depth_width_seconds - declared).abs() > tolerance + 1e-9 {
                problems.push(format!(
                    "pulse {} half-depth width {:.4} s differs from declared duration {} s by more than {:.4} s",
                    idx + 1,
                    pulse.half_depth_width_seconds,
                    declared,
                    tolerance
                ));
            }
        }
        let status = if problems.is_empty() {
            SubGateStatus::Pass
        } else {
            SubGateStatus::Tripped
        };
        sub_gates.push(outcome("blink_pulse_duration", status, problems));
    }

    // Suppression: exercised only where the clip carries a
    // channel named by a rule.
    let rule_channels: Vec<&str> = declaration
        .suppress_when
        .iter()
        .map(|rule| rule.channel.as_str())
        .collect();
    let exercised = rule_channels
        .iter()
        .any(|name| clip.channels.iter().any(|c| c.target.name == *name));
    if !exercised {
        sub_gates.push(outcome(
            "blink_suppression",
            SubGateStatus::HeldUntested,
            vec![format!(
                "clip carries none of the declared suppression channels {:?}",
                rule_channels
            )],
        ));
    } else {
        let mut problems = Vec::new();
        for (idx, pulse) in measurement.pulses.iter().enumerate() {
            let frame = pulse.centre_frame.round();
            let mut state: BTreeMap<String, f64> = BTreeMap::new();
            for name in &rule_channels {
                if let Some(channel) = clip.channels.iter().find(|c| c.target.name == *name) {
                    if channel.components() == 1 {
                        state.insert((*name).to_string(), channel.sample(frame)[0]);
                    }
                }
            }
            // The facestate module's own semantics
            // (blink_suppressed): any rule whose channel
            // weight is strictly greater than its threshold
            // suppresses.
            let suppressed = declaration
                .suppress_when
                .iter()
                .any(|rule| state.get(&rule.channel).copied().unwrap_or(0.0) > rule.gt);
            if suppressed {
                problems.push(format!(
                    "pulse {} centre at frame {} falls in a suppressed state {:?}",
                    idx + 1,
                    frame,
                    state
                ));
            }
        }
        let status = if problems.is_empty() {
            SubGateStatus::Pass
        } else {
            SubGateStatus::Tripped
        };
        sub_gates.push(outcome("blink_suppression", status, problems));
    }

    Ok(BlinkReport {
        measurement,
        sub_gates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facestate::BlinkRule;
    use crate::motion_clip_eval::parse_clip2;

    fn declaration() -> BlinkDeclaration {
        BlinkDeclaration {
            interval_seconds: vec![2.0, 6.0],
            duration_seconds: 0.16,
            suppress_when: vec![BlinkRule {
                channel: "Fac_Eye_L_Open".to_string(),
                gt: 0.12,
            }],
        }
    }

    /// A pulse keyed (c-4, rest) (c, extreme) (c+4, rest):
    /// half-depth width 4 frames = 0.1667 s at 24 fps.
    fn pulse_keys(centres: &[i64], rest: f64, extreme: f64) -> String {
        let mut keys = String::new();
        for (i, c) in centres.iter().enumerate() {
            if i > 0 {
                keys.push(',');
            }
            keys.push_str(&format!(
                "{{\"frame\":{},\"interp\":\"linear\",\"value\":{}}},{{\"frame\":{},\"interp\":\"linear\",\"value\":{}}},{{\"frame\":{},\"interp\":\"linear\",\"value\":{}}}",
                c - 4, rest, c, extreme, c + 4, rest
            ));
        }
        keys
    }

    fn clip_json(blink_keys: &str, extra_channels: &str, end: i64) -> String {
        format!(
            "{{\"format\":\"torogao-motion-clip/2\",\"name\":\"t\",\"rate\":{{\"num\":24,\"den\":1}},\"range\":{{\"start\":0,\"end\":{end}}},\"loop\":{{\"start\":0,\"end\":{end}}},\"rig\":\"r\",\"channels\":[{{\"target\":{{\"kind\":\"parameter\",\"name\":\"Blink\",\"property\":\"value\"}},\"keys\":[{blink_keys}]}}{extra_channels}]}}"
        )
    }

    fn gate(json: &str) -> BlinkReport {
        let clip = parse_clip2(json.as_bytes()).expect("clip parses");
        verify_blink_conformance(&clip, &declaration(), "Blink").expect("gate runs")
    }

    fn status(report: &BlinkReport, name: &str) -> SubGateStatus {
        report
            .sub_gate(name)
            .unwrap_or_else(|| panic!("sub-gate {name} present"))
            .status
            .clone()
    }

    // ---- validation half ----

    #[test]
    fn conforming_clip_passes_with_varied_spacing() {
        // Centres 96, 216, 336: gaps 5.0 s and 5.0 s would be
        // deterministic; use 96, 192, 336 -> gaps 4.0, 6.0.
        let json = clip_json(&pulse_keys(&[96, 192, 336], 1.0, 0.0), "", 504);
        let report = gate(&json);
        assert_eq!(report.measurement.pulses.len(), 3);
        assert_eq!(report.measurement.gaps_seconds, vec![4.0, 6.0]);
        assert_eq!(status(&report, "blink_events_occur"), SubGateStatus::Pass);
        assert_eq!(status(&report, "blink_spacing_band"), SubGateStatus::Pass);
        assert_eq!(
            status(&report, "blink_spacing_randomised"),
            SubGateStatus::Pass
        );
        assert_eq!(status(&report, "blink_pulse_duration"), SubGateStatus::Pass);
        assert_eq!(
            status(&report, "blink_suppression"),
            SubGateStatus::HeldUntested
        );
        assert!(report.passed());
    }

    #[test]
    fn suppression_honoured_where_exercised_passes() {
        // Suppression channel high (1.0 > 0.12) over frames
        // 200..300 with no pulse there; pulses at 96 and 336.
        let extra = ",{\"target\":{\"kind\":\"parameter\",\"name\":\"Fac_Eye_L_Open\",\"property\":\"value\"},\"keys\":[{\"frame\":0,\"interp\":\"step\",\"value\":0.0},{\"frame\":200,\"interp\":\"step\",\"value\":1.0},{\"frame\":300,\"interp\":\"step\",\"value\":0.0}]}";
        let json = clip_json(&pulse_keys(&[96, 336], 1.0, 0.0), extra, 504);
        let report = gate(&json);
        assert_eq!(status(&report, "blink_suppression"), SubGateStatus::Pass);
    }

    #[test]
    fn twin_run_is_deterministic() {
        let json = clip_json(&pulse_keys(&[96, 192, 336], 1.0, 0.0), "", 504);
        assert_eq!(gate(&json), gate(&json));
    }

    #[test]
    fn rising_channel_pulses_measure_the_same() {
        // Morph-style blink: rest 0.0, rises to 1.0.
        let json = clip_json(&pulse_keys(&[96, 192, 336], 0.0, 1.0), "", 504);
        let report = gate(&json);
        assert_eq!(report.measurement.pulses.len(), 3);
        assert!((report.measurement.pulses[0].half_depth_width_seconds - 4.0 / 24.0).abs() < 1e-9);
        assert!(report.passed());
    }

    // ---- adversarial half ----

    #[test]
    fn planted_control_no_blink_pulses_trips_by_name() {
        let json = clip_json(
            "{\"frame\":0,\"interp\":\"linear\",\"value\":1.0},{\"frame\":504,\"interp\":\"linear\",\"value\":1.0}",
            "",
            504,
        );
        let report = gate(&json);
        assert_eq!(
            status(&report, "blink_events_occur"),
            SubGateStatus::Tripped
        );
        assert!(!report.passed());
    }

    #[test]
    fn planted_control_spacing_outside_band_trips_by_name() {
        // Gaps of 8.0 s: centres 96, 288, 480.
        let json = clip_json(&pulse_keys(&[96, 288, 480], 1.0, 0.0), "", 504);
        let report = gate(&json);
        let sub = report.sub_gate("blink_spacing_band").expect("sub-gate");
        assert_eq!(sub.status, SubGateStatus::Tripped);
        assert!(
            sub.problems
                .iter()
                .any(|p| p.contains("outside declared band"))
        );
        assert!(!report.passed());
    }

    #[test]
    fn deterministic_spacing_trips_randomisation_by_name() {
        // The Pell pattern: gaps exactly 6.0 s and 6.0 s.
        let json = clip_json(&pulse_keys(&[132, 276, 420], 1.0, 0.0), "", 504);
        let report = gate(&json);
        assert_eq!(status(&report, "blink_spacing_band"), SubGateStatus::Pass);
        let sub = report
            .sub_gate("blink_spacing_randomised")
            .expect("sub-gate");
        assert_eq!(sub.status, SubGateStatus::Tripped);
        assert!(sub.problems[0].contains("deterministic spacing"));
        assert!(!report.passed());
    }

    #[test]
    fn pulse_inside_suppressed_window_trips_by_name() {
        let extra = ",{\"target\":{\"kind\":\"parameter\",\"name\":\"Fac_Eye_L_Open\",\"property\":\"value\"},\"keys\":[{\"frame\":0,\"interp\":\"step\",\"value\":0.0},{\"frame\":90,\"interp\":\"step\",\"value\":1.0},{\"frame\":110,\"interp\":\"step\",\"value\":0.0}]}";
        let json = clip_json(&pulse_keys(&[96, 336], 1.0, 0.0), extra, 504);
        let report = gate(&json);
        let sub = report.sub_gate("blink_suppression").expect("sub-gate");
        assert_eq!(sub.status, SubGateStatus::Tripped);
        assert!(sub.problems[0].contains("suppressed state"));
        assert!(!report.passed());
    }

    #[test]
    fn overlong_pulse_trips_duration_by_name() {
        // Keys +-12 frames: half-depth width 12 frames = 0.5 s.
        let keys = "{\"frame\":84,\"interp\":\"linear\",\"value\":1.0},{\"frame\":96,\"interp\":\"linear\",\"value\":0.0},{\"frame\":108,\"interp\":\"linear\",\"value\":1.0},{\"frame\":180,\"interp\":\"linear\",\"value\":1.0},{\"frame\":192,\"interp\":\"linear\",\"value\":0.0},{\"frame\":204,\"interp\":\"linear\",\"value\":1.0}";
        let json = clip_json(keys, "", 504);
        let report = gate(&json);
        assert_eq!(
            status(&report, "blink_pulse_duration"),
            SubGateStatus::Tripped
        );
        assert!(!report.passed());
    }

    #[test]
    fn missing_channel_refuses_by_name() {
        let json = "{\"format\":\"torogao-motion-clip/2\",\"name\":\"t\",\"rate\":{\"num\":24,\"den\":1},\"range\":{\"start\":0,\"end\":24},\"rig\":\"r\",\"channels\":[]}";
        let clip = parse_clip2(json.as_bytes()).expect("clip parses");
        let err =
            verify_blink_conformance(&clip, &declaration(), "Blink").expect_err("gate refuses");
        assert!(
            err.to_string().contains("Blink"),
            "error names the channel: {err}"
        );
    }
}
