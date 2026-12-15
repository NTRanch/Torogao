//! Planted-control probes for the reference-target registry, the
//! clip event miner, and the matched-pose audit.
//!
//! The controls are the contract: a candidate that never performs a
//! registered transition MUST yield `missing` rows under the exact
//! bar names; a candidate with one inverted plane pair MUST fail
//! localised to that pair; a candidate that performs the transition
//! MUST yield measured rows.

use torogao_spine_compositor::clip_events::{
    held_fraction, mine_events, transition_dynamics, ChannelSeries, ClipEventKind, ClipMeasure,
    DrawOrderSeries, MineParams, StateSeries, CANDIDATE_SCHEMA,
};
use torogao_spine_compositor::ref_audit::{audit, AuditError, AuditOptions, Verdict};
use torogao_spine_compositor::ref_registry::{
    Adoption, ExpressionSheet, FaceAngleSheet, FaceAngleTarget, FeatureDelta, GesturePose,
    GestureSheet, RegisteredQuantity, RegisteredTransition, Registry, SourceRef, Tolerance,
};

const DT: f64 = 1000.0 / 60.0;

fn adopted() -> Adoption {
    Adoption {
        adopted: true,
        note: String::new(),
    }
}

fn rel(target: f64, tol: f64) -> RegisteredQuantity {
    RegisteredQuantity {
        target,
        tolerance: Tolerance::Rel(tol),
    }
}

fn abs(target: f64, tol: f64) -> RegisteredQuantity {
    RegisteredQuantity {
        target,
        tolerance: Tolerance::Abs(tol),
    }
}

fn test_registry() -> Registry {
    Registry {
        schema: "torogao-ref-target-registry/1".to_string(),
        registry_id: "probe-registry".to_string(),
        subject: "probe subject".to_string(),
        registered_by: "probe lane".to_string(),
        registered_at: "2026-12-15".to_string(),
        provenance: vec![SourceRef {
            path: "probe/source.json".to_string(),
            sha256: "a".repeat(64),
            role: "fixture".to_string(),
        }],
        face_angle_sheet: Some(FaceAngleSheet {
            frame_width_px: 832,
            frame_height_px: 1248,
            targets: vec![FaceAngleTarget {
                id: "yaw_pos".to_string(),
                yaw_deg: 20.0,
                pitch_deg: 0.0,
                expected_travel: rel(10.0, 0.5),
                adoption: adopted(),
            }],
        }),
        expression_sheet: Some(ExpressionSheet {
            states: vec![
                torogao_spine_compositor::ref_registry::ExpressionState {
                    name: "neutral".to_string(),
                    adoption: adopted(),
                },
                torogao_spine_compositor::ref_registry::ExpressionState {
                    name: "smiling".to_string(),
                    adoption: adopted(),
                },
            ],
            feature_deltas: vec![FeatureDelta {
                feature: "blush".to_string(),
                channel: "blush".to_string(),
                from_state: "neutral".to_string(),
                to_state: "smiling".to_string(),
                expected_delta: abs(0.35, 0.05),
                adoption: adopted(),
            }],
            transitions: vec![RegisteredTransition {
                id: "t_main".to_string(),
                from_state: "neutral".to_string(),
                to_state: "smiling".to_string(),
                row_prefix: "face_transition".to_string(),
                expected_rise_10_90_ms: abs(13.333, 0.01),
                expected_onset_to_settle_ms: abs(16.667, 0.01),
                expected_overshoot_ratio: abs(0.0, 0.01),
                expected_onset_ms: Some(83.333),
                adoption: adopted(),
            }],
            expected_held_fraction: Some(abs(0.9, 0.1)),
        }),
        gesture_sheets: vec![GestureSheet {
            id: "g_main".to_string(),
            poses: vec![GesturePose {
                id: "p_main".to_string(),
                name: "standing".to_string(),
                state: None,
                draw_order: vec![
                    "silhouette".to_string(),
                    "body".to_string(),
                    "face".to_string(),
                    "hair".to_string(),
                ],
                adoption: adopted(),
            }],
        }],
        digest: None,
    }
}

fn channel(name: &str, samples: Vec<f64>) -> ChannelSeries {
    ChannelSeries {
        name: name.to_string(),
        unit: "unit".to_string(),
        samples,
    }
}

fn step_candidate() -> ClipMeasure {
    let mut states = vec!["neutral".to_string(); 5];
    states.extend(vec!["smiling".to_string(); 7]);
    let mut index_channel = vec![0.0; 5];
    index_channel.extend(vec![1.0; 7]);
    let mut blush = vec![0.0; 5];
    blush.extend(vec![0.35; 7]);
    let order: Vec<String> = ["silhouette", "body", "face", "hair"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    ClipMeasure {
        schema: CANDIDATE_SCHEMA.to_string(),
        subject: "probe candidate".to_string(),
        dt_ms: DT,
        channels: vec![
            channel("face_state_index", index_channel),
            channel("face_travel_px", vec![0.0; 12]),
            channel("blush", blush),
        ],
        states: vec![StateSeries {
            name: "face_state".to_string(),
            samples: states,
        }],
        draw_order: Some(DrawOrderSeries {
            planes: order.clone(),
            frames: vec![order; 12],
        }),
    }
}

fn row<'a>(
    report: &'a torogao_spine_compositor::ref_audit::AuditReport,
    name: &str,
) -> &'a torogao_spine_compositor::ref_audit::AuditRow {
    report
        .results
        .iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("row {name} not emitted"))
}

#[test]
fn registry_rejects_bad_provenance_hash() {
    let mut registry = test_registry();
    registry.provenance[0].sha256 = "not-a-hash".to_string();
    assert!(registry.validate().is_err());
}

#[test]
fn registry_rejects_duplicate_row_prefix() {
    let mut registry = test_registry();
    let sheet = registry.expression_sheet.as_mut().expect("sheet");
    let mut second = sheet.transitions[0].clone();
    second.id = "t_other".to_string();
    sheet.transitions.push(second);
    assert!(registry.validate().is_err());
}

#[test]
fn registry_rejects_unknown_state_in_delta() {
    let mut registry = test_registry();
    let sheet = registry.expression_sheet.as_mut().expect("sheet");
    sheet.feature_deltas[0].to_state = "ecstatic".to_string();
    assert!(registry.validate().is_err());
}

#[test]
fn registry_rejects_negative_tolerance() {
    let mut registry = test_registry();
    let sheet = registry.face_angle_sheet.as_mut().expect("sheet");
    sheet.targets[0].expected_travel.tolerance = Tolerance::Rel(-0.5);
    assert!(registry.validate().is_err());
}

#[test]
fn registry_rejects_unknown_json_field() {
    let mut value = serde_json::to_value(test_registry()).expect("serialize");
    value
        .as_object_mut()
        .expect("object")
        .insert("surprise".to_string(), serde_json::json!(1));
    let text = serde_json::to_string(&value).expect("serialize");
    assert!(Registry::parse(&text).is_err());
}

#[test]
fn registry_digest_is_stable_and_twin_equal() {
    let a = test_registry();
    let b = test_registry();
    assert_eq!(a.freeze_digest(), b.freeze_digest());
    assert_eq!(a.to_json(), b.to_json());
    let mut sealed = a.clone();
    sealed.digest = Some(sealed.freeze_digest());
    let parsed = Registry::parse(&sealed.to_json()).expect("sealed registry parses");
    assert_eq!(
        parsed.digest.as_deref(),
        Some(sealed.freeze_digest().as_str())
    );
    let mut tampered = sealed.clone();
    tampered.subject = "someone else".to_string();
    assert!(Registry::parse(&tampered.to_json()).is_err());
}

#[test]
fn step_transition_dynamics_are_exact() {
    let samples = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let dyn_ = transition_dynamics(&samples, 10.0, 3, 6, 0.05).expect("dynamics");
    assert!((dyn_.rise_10_90_ms - 8.0).abs() < 1e-9);
    assert!((dyn_.onset_to_settle_ms - 10.0).abs() < 1e-9);
    assert!(dyn_.overshoot_ratio.abs() < 1e-9);
    assert!((dyn_.onset_ms - 20.0).abs() < 1e-9);
    assert!((dyn_.travel - 1.0).abs() < 1e-9);
}

#[test]
fn smooth_transition_dynamics() {
    let samples = [0.0, 0.25, 0.5, 0.75, 1.0, 1.0];
    let dyn_ = transition_dynamics(&samples, 10.0, 1, 6, 0.05).expect("dynamics");
    assert!((dyn_.onset_ms - 0.0).abs() < 1e-9);
    assert!((dyn_.onset_to_settle_ms - 40.0).abs() < 1e-9);
    assert!((dyn_.rise_10_90_ms - 32.0).abs() < 1e-9);
    assert!(dyn_.overshoot_ratio.abs() < 1e-9);
}

#[test]
fn overshoot_is_measured_as_travel_ratio() {
    let samples = [0.0, 1.2, 1.0, 1.0];
    let dyn_ = transition_dynamics(&samples, 10.0, 1, 4, 0.05).expect("dynamics");
    assert!((dyn_.overshoot_ratio - 0.2).abs() < 1e-9);
    assert!((dyn_.onset_to_settle_ms - 20.0).abs() < 1e-9);
}

#[test]
fn flat_channel_has_no_transition_dynamics() {
    let samples = [2.0, 2.0, 2.0, 2.0];
    assert!(transition_dynamics(&samples, 10.0, 2, 4, 0.05).is_none());
}

#[test]
fn miner_finds_transition_hold_peak_and_order_events() {
    let mut candidate = step_candidate();
    candidate.channels.push(channel(
        "pulse",
        vec![0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ));
    let params = MineParams {
        hold_epsilon: 0.5,
        min_hold_ms: 100.0,
        settle_band_frac: 0.05,
        peak_prominence: 1.0,
    };
    let index = mine_events(&candidate, &params).expect("mine");
    let transition = index
        .events
        .iter()
        .find(|e| e.kind == ClipEventKind::StateTransition)
        .expect("transition event");
    assert!((transition.start_ms - 5.0 * DT).abs() < 1e-9);
    assert!(transition.detail.contains("neutral -> smiling"));
    assert!(index
        .events
        .iter()
        .any(|e| e.kind == ClipEventKind::Hold && e.channel == "face_travel_px"));
    let peak = index
        .events
        .iter()
        .find(|e| e.kind == ClipEventKind::Peak)
        .expect("peak event");
    assert_eq!(peak.channel, "pulse");
    assert!((peak.magnitude - 3.0).abs() < 1e-9);
    assert!(index.digest.is_some());
}

#[test]
fn miner_localises_draw_order_change_and_visibility() {
    let candidate = ClipMeasure {
        schema: CANDIDATE_SCHEMA.to_string(),
        subject: "order probe".to_string(),
        dt_ms: 10.0,
        channels: vec![channel("c", vec![0.0, 0.0, 0.0])],
        states: vec![],
        draw_order: Some(DrawOrderSeries {
            planes: vec!["a".to_string(), "b".to_string(), "c".to_string()],
            frames: vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["b".to_string(), "a".to_string()],
                vec!["b".to_string(), "a".to_string(), "c".to_string()],
            ],
        }),
    };
    let index = mine_events(&candidate, &MineParams::default()).expect("mine");
    let change = index
        .events
        .iter()
        .find(|e| e.kind == ClipEventKind::DrawOrderChange)
        .expect("order change");
    assert!(change.detail.contains("b over a"));
    assert!(
        index
            .events
            .iter()
            .any(|e| e.kind == ClipEventKind::VisibilityChange
                && e.detail.contains("plane c appears"))
    );
}

#[test]
fn held_fraction_counts_steps() {
    let frac = held_fraction(&[0.0, 0.0, 1.0, 1.0], 0.5).expect("fraction");
    assert!((frac - 2.0 / 3.0).abs() < 1e-9);
    assert!(held_fraction(&[1.0], 0.5).is_none());
}

#[test]
fn audit_scores_a_performing_candidate() {
    let report = audit(
        &test_registry(),
        &step_candidate(),
        &AuditOptions::default(),
    )
    .expect("audit runs");
    for name in [
        "face_transition_rise_10_90_ms",
        "face_transition_onset_to_settle_ms",
        "face_transition_overshoot_ratio",
    ] {
        let r = row(&report, name);
        assert_eq!(r.verdict, Verdict::Pass, "{name}: {}", r.note);
        assert!(r.measured.is_some());
    }
    assert_eq!(row(&report, "face_held_fraction").verdict, Verdict::Pass);
    assert_eq!(
        row(&report, "expression_smiling_blush").verdict,
        Verdict::Pass
    );
    // No yaw/pitch channels in this candidate: the angle row is
    // missing, never zero-filled.
    let angle = row(&report, "face_angle_yaw_pos_travel");
    assert_eq!(angle.verdict, Verdict::Missing);
    assert!(angle.measured.is_none());
    for plane in ["silhouette", "body", "face", "hair"] {
        assert_eq!(
            row(&report, &format!("draw_order_p_main_{plane}")).verdict,
            Verdict::Pass,
            "plane {plane}"
        );
    }
    assert_eq!(
        report.sidecars.face_order.candidate_onsets_ms,
        vec![5.0 * DT]
    );
    assert_eq!(
        report.sidecars.face_order.registered_onsets_ms,
        vec![83.333]
    );
    assert_eq!(report.counts.missing, 1);
    assert!(!report.all_pass);
}

#[test]
fn audit_missing_transition_yields_missing_bar_rows() {
    let mut candidate = step_candidate();
    candidate.states[0].samples = vec!["neutral".to_string(); 12];
    candidate.channels[0].samples = vec![0.0; 12];
    let report = audit(&test_registry(), &candidate, &AuditOptions::default()).expect("audit runs");
    for name in [
        "face_transition_rise_10_90_ms",
        "face_transition_onset_to_settle_ms",
        "face_transition_overshoot_ratio",
    ] {
        let r = row(&report, name);
        assert_eq!(r.verdict, Verdict::Missing, "{name}");
        assert!(r.measured.is_none());
        assert!(r.note.contains("never performs"));
    }
    // The expression delta is missing too: no smiling frames exist.
    assert_eq!(
        row(&report, "expression_smiling_blush").verdict,
        Verdict::Missing
    );
}

#[test]
fn audit_wrong_draw_order_fails_localised_to_the_pair() {
    let mut candidate = step_candidate();
    let swapped: Vec<String> = ["silhouette", "body", "hair", "face"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    candidate.draw_order = Some(DrawOrderSeries {
        planes: vec![
            "silhouette".to_string(),
            "body".to_string(),
            "face".to_string(),
            "hair".to_string(),
        ],
        frames: vec![swapped; 12],
    });
    let report = audit(&test_registry(), &candidate, &AuditOptions::default()).expect("audit runs");
    let face = row(&report, "draw_order_p_main_face");
    assert_eq!(face.verdict, Verdict::Fail);
    assert!(face.note.contains("hair"), "note localises: {}", face.note);
    assert_eq!(
        row(&report, "draw_order_p_main_hair").verdict,
        Verdict::Fail
    );
    assert_eq!(
        row(&report, "draw_order_p_main_silhouette").verdict,
        Verdict::Pass
    );
    assert_eq!(
        row(&report, "draw_order_p_main_body").verdict,
        Verdict::Pass
    );
}

#[test]
fn audit_angle_row_measures_when_channels_exist() {
    let mut candidate = step_candidate();
    let mut yaw = vec![0.0; 5];
    yaw.extend(vec![20.0; 7]);
    let mut travel = vec![0.0; 5];
    travel.extend(vec![0.0, 4.0, 8.0, 12.0, 12.0, 12.0, 12.0]);
    candidate.channels.push(channel("face_yaw_deg", yaw));
    candidate
        .channels
        .push(channel("face_pitch_deg", vec![0.0; 12]));
    candidate.channels[1].samples = travel;
    let report = audit(&test_registry(), &candidate, &AuditOptions::default()).expect("audit runs");
    let angle = row(&report, "face_angle_yaw_pos_travel");
    assert_eq!(angle.verdict, Verdict::Pass, "{}", angle.note);
    assert!((angle.measured.expect("measured") - 12.0).abs() < 1e-9);
}

#[test]
fn audit_refuses_without_the_state_series() {
    let mut candidate = step_candidate();
    candidate.states = vec![];
    let result = audit(&test_registry(), &candidate, &AuditOptions::default());
    assert!(matches!(result, Err(AuditError::MissingStateSeries(_))));
}

#[test]
fn audit_report_is_deterministic() {
    let a = audit(
        &test_registry(),
        &step_candidate(),
        &AuditOptions::default(),
    )
    .expect("audit a");
    let b = audit(
        &test_registry(),
        &step_candidate(),
        &AuditOptions::default(),
    )
    .expect("audit b");
    assert_eq!(a.to_json(), b.to_json());
    assert_eq!(a.digest, b.digest);
}
