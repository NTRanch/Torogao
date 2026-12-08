//! Verifier-clause positive controls and the Phase 1 dry run.
//!
//! Every gate this crate claims ships with a planted error the
//! gate must catch: corrupted GLBs that S0 must refuse, a stale
//! W-5 anchor hash the pipeline must refuse, and a full
//! synthetic end-to-end run whose twin must be byte-identical.

use torogao_meshfit::census::intake;
use torogao_meshfit::disposition::{DispositionAction, DispositionPlan, PartDisposition};
use torogao_meshfit::error::MeshfitError;
use torogao_meshfit::gates::CorrespondenceProvenance;
use torogao_meshfit::glb::GlbDocument;
use torogao_meshfit::pipeline::{
    PipelineInputs, TargetPipelineInputs, run_pipeline, run_pipeline_target, twin_check,
};
use torogao_meshfit::skeleton::{Anchor, AnchorSet};
use torogao_meshfit::test_fixtures::{
    canonical_joint_positions, synthetic_base_glb, synthetic_donor_glb,
    synthetic_single_part_base_glb,
};

#[test]
fn truncated_glb_is_refused_at_intake() {
    let bytes = synthetic_donor_glb();
    let cut = &bytes[..bytes.len() - 11];
    let refused = intake(cut, "truncated", "control").err();
    assert!(
        matches!(refused, Some(MeshfitError::GlbContainer { .. })),
        "a truncated GLB must refuse at S0, got {refused:?}"
    );
}

#[test]
fn nan_injected_glb_is_refused_at_intake() {
    // Build a one-triangle GLB whose second position is NaN.
    let mut bin = Vec::new();
    for component in [0.0f32, 0.0, 0.0, f32::NAN, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&component.to_le_bytes());
    }
    for index in [0u16, 1, 2] {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    let doc = GlbDocument {
        json: serde_json::json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 6}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ],
            "meshes": [{"name": "tri", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "nodes": [{"mesh": 0}],
            "scenes": [{"nodes": [0]}],
            "scene": 0
        }),
        bin,
    };
    let refused = intake(&doc.to_bytes(), "nan", "control").err();
    assert!(
        matches!(refused, Some(MeshfitError::NonFiniteGeometry { .. })),
        "NaN geometry must refuse at S0, got {refused:?}"
    );
}

#[test]
fn sparse_encoded_rig_now_intakes() {
    // Phase 2 step 1 positive control: the encoding that made
    // the Phase 1 dry run refuse Lana's admitted rig at base
    // intake ("accessor 8 is sparse") is now a passing intake,
    // and its morph deltas decode to the planted values.
    let bytes = torogao_meshfit::test_fixtures::sparse_morph_glb(
        &[1, 3],
        &[[0.0, 0.5, 0.0], [0.25, 0.0, 0.0]],
    );
    let frozen = intake(&bytes, "sparse rig", "not a generator output")
        .expect("sparse-encoded input must intake after Phase 2 step 1");
    assert_eq!(frozen.record.census.morph_target_count, 1);
    let part = &frozen.parts[0];
    assert_eq!(part.data.morph_names, vec!["Fac_Test".to_string()]);
    assert_eq!(part.data.morph_positions[0][1], [0.0, 0.5, 0.0]);
    assert_eq!(part.data.morph_positions[0][3], [0.25, 0.0, 0.0]);
    assert_eq!(part.data.morph_positions[0][0], [0.0, 0.0, 0.0]);
}

#[test]
fn multi_primitive_mesh_names_bind_to_the_target_carrying_primitive() {
    // Factory-line Vela S0 control (2026-11-29): the canonical
    // base's encoding — one mesh, several primitives, targets
    // on one primitive, names at mesh level — refused intake
    // before the geom fix ("28 targetNames for 0 morph
    // targets"). It must now intake, with the names on the
    // target-carrying part only.
    let bytes = torogao_meshfit::test_fixtures::multi_primitive_morph_glb(true);
    let frozen = intake(&bytes, "multi-primitive base", "not a generator output")
        .expect("multi-primitive mesh with mesh-level targetNames must intake");
    assert_eq!(frozen.record.census.morph_target_count, 1);
    assert!(frozen.parts[0].data.morph_names.is_empty());
    assert_eq!(
        frozen.parts[1].data.morph_names,
        vec!["Fac_Test".to_string()]
    );
    assert_eq!(frozen.parts[1].data.morph_positions[0][0], [0.0, 0.25, 0.0]);
}

#[test]
fn single_mesh_fragmented_rig_merges_its_body_reference() {
    // Factory-line Vela control (2026-11-29): the canonical
    // base's shape — one mesh, skinned primitives that are
    // segments of one figure. RigPartRoles must resolve the
    // body reference to the merged mesh (both primitives'
    // vertices), or registration band reads refuse on the
    // missing bands. Multi-mesh rigs keep per-part roles;
    // that path is covered by the Phase 4 controls.
    let bytes = torogao_meshfit::test_fixtures::single_mesh_fragmented_rig_glb();
    let frozen = intake(&bytes, "fragmented rig", "not a generator output")
        .expect("fragmented rig must intake");
    let roles = torogao_meshfit::separate::RigPartRoles::from_rig(&frozen).expect("roles resolve");
    assert_eq!(roles.body.positions.len(), 8);
    assert_eq!(roles.body.indices.len(), 12);
    assert!(
        roles.body_name.contains("merged"),
        "body name must record the merge, got {}",
        roles.body_name
    );
    assert!(roles.hair.is_none());
}

#[test]
fn mesh_level_target_names_without_any_targets_are_refused() {
    // The adversarial twin: names no primitive answers to stay
    // a fail-closed refusal, exactly as before the fix.
    let bytes = torogao_meshfit::test_fixtures::multi_primitive_morph_glb(false);
    let refused = intake(&bytes, "orphan names", "control").err();
    assert!(
        matches!(refused, Some(MeshfitError::GlbStructure { .. })),
        "mesh-level targetNames with no morph targets must refuse at S0, got {refused:?}"
    );
}

#[test]
fn malformed_sparse_accessor_is_refused_at_intake() {
    // The same gate, adversarial side: a sparse index outside
    // the accessor's count refuses at S0, by name.
    let bytes = torogao_meshfit::test_fixtures::sparse_morph_glb(&[9], &[[0.0, 0.5, 0.0]]);
    let refused = intake(&bytes, "malformed sparse", "control").err();
    assert!(
        matches!(refused, Some(MeshfitError::GlbStructure { .. })),
        "a malformed sparse accessor must refuse at S0, got {refused:?}"
    );
}

fn dry_run_inputs() -> PipelineInputs {
    dry_run_inputs_with_base(&synthetic_base_glb())
}

fn dry_run_inputs_with_base(base_bytes: &[u8]) -> PipelineInputs {
    let donor = intake(&synthetic_donor_glb(), "synthetic donor", "synthetic").expect("donor");
    let base = intake(base_bytes, "synthetic base", "not a generator output").expect("base");
    let body_hash = donor
        .record
        .census
        .parts
        .iter()
        .find(|part| part.name == "body#0")
        .expect("body part")
        .geometry_hash
        .clone();
    let positions = canonical_joint_positions(1.76);
    let anchors = AnchorSet {
        name: "synthetic-proportions".to_string(),
        geometry_hash: body_hash,
        anchors: torogao_meshfit::skeleton::REQUIRED_ANCHORS
            .iter()
            .map(|name| {
                let index = torogao_meshfit::skeleton::CANONICAL_JOINTS
                    .iter()
                    .position(|(joint, _)| joint == name)
                    .expect("required anchor is canonical");
                Anchor {
                    joint: name.to_string(),
                    position: positions[index],
                }
            })
            .collect(),
    };
    let plan = DispositionPlan {
        parts: vec![
            PartDisposition {
                part: "body#0".to_string(),
                action: DispositionAction::ConformToBase,
                budget_faces: None,
                note: "body conforms to the canonical base".to_string(),
            },
            PartDisposition {
                part: "hair#0".to_string(),
                action: DispositionAction::RepairAndKeep,
                budget_faces: Some(6),
                note: "hair shell kept under a decimation budget".to_string(),
            },
        ],
    };
    PipelineInputs {
        donor,
        base,
        plan,
        anchors,
        conformed: None,
        m2_reference: None,
        ceiling: None,
        units_per_metre: 1.0,
        correspondence: CorrespondenceProvenance::not_named(),
        refine: None,
    }
}

/// One-import correspondence provenance controls (D1 item T5):
/// a supplied version is recorded verbatim in BOTH the
/// manifest and the gates record; an absent flag states
/// `correspondence: not-named` explicitly in both records
/// rather than omitting the field; and the flag is
/// provenance only — the exports of a named and an unnamed
/// run are byte-identical (the M5 discipline applied across
/// the flag), with the manifest/gates JSON differing in
/// exactly the correspondence field (manifest stage timings
/// aside: they are wall-clock and differ between any two
/// runs, by the manifest's own documented contract).
#[test]
fn correspondence_named_is_recorded_verbatim_in_manifest_and_gates() {
    let sha = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let mut inputs = dry_run_inputs();
    inputs.correspondence = CorrespondenceProvenance::named("v1.8.0", Some(sha.to_string()));
    let output = run_pipeline(&inputs).expect("named-correspondence run completes");
    assert!(output.manifest.correspondence.is_named());
    assert_eq!(output.manifest.correspondence.version(), Some("v1.8.0"));
    assert_eq!(output.gates.correspondence, output.manifest.correspondence);
    let manifest_json = serde_json::to_value(&output.manifest).expect("manifest serializes");
    assert_eq!(
        manifest_json["correspondence"]["version"], "v1.8.0",
        "the manifest records the version verbatim: {manifest_json}"
    );
    assert_eq!(manifest_json["correspondence"]["sha256"], sha);
    let gates_json = serde_json::to_value(&output.gates).expect("gates serialize");
    assert_eq!(
        gates_json["correspondence"]["version"], "v1.8.0",
        "the gates record records the version verbatim: {gates_json}"
    );
    assert_eq!(gates_json["correspondence"]["sha256"], sha);
}

#[test]
fn correspondence_absent_is_explicit_not_named_and_exports_match() {
    let unnamed = run_pipeline(&dry_run_inputs()).expect("unnamed run completes");
    let gates_json = serde_json::to_value(&unnamed.gates).expect("gates serialize");
    assert_eq!(
        gates_json["correspondence"], "not-named",
        "an absent flag states correspondence: not-named explicitly, \
         never an omitted field: {gates_json}"
    );
    let manifest_json = serde_json::to_value(&unnamed.manifest).expect("manifest serializes");
    assert_eq!(manifest_json["correspondence"], "not-named");

    // The flag must not perturb the export bytes, and the
    // records must differ in exactly the new field.
    let mut named_inputs = dry_run_inputs();
    named_inputs.correspondence = CorrespondenceProvenance::named("v1.8.0", None);
    let named = run_pipeline(&named_inputs).expect("named run completes");
    assert_eq!(
        named.export_bytes, unnamed.export_bytes,
        "correspondence provenance must not change the export bytes"
    );
    assert_eq!(named.manifest.export_sha256, unnamed.manifest.export_sha256);
    let named_manifest = serde_json::to_value(&named.manifest).expect("manifest serializes");
    let strip = |mut value: serde_json::Value| {
        value
            .as_object_mut()
            .expect("record is an object")
            .remove("correspondence");
        value
            .as_object_mut()
            .expect("record is an object")
            .remove("stage_timings_ms");
        value
    };
    assert_eq!(
        strip(named_manifest),
        strip(manifest_json),
        "manifests differ in exactly the correspondence field (timings aside)"
    );
    let named_gates = serde_json::to_value(&named.gates).expect("gates serialize");
    let strip_gates = |mut value: serde_json::Value| {
        value
            .as_object_mut()
            .expect("record is an object")
            .remove("correspondence");
        value
    };
    assert_eq!(
        strip_gates(named_gates),
        strip_gates(gates_json),
        "gates records differ in exactly the correspondence field"
    );
}

#[test]
fn correspondence_is_recorded_on_the_run_target_path_too() {
    // The Phase 2 path shares the record shape: the same
    // control, driven through run_pipeline_target.
    let base = dry_run_inputs();
    let rig = intake(
        &synthetic_base_glb(),
        "synthetic rig",
        "not a generator output",
    )
    .expect("rig intakes");
    let target_set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).expect("target set measures");
    let inputs = TargetPipelineInputs {
        donor: base.donor,
        rig,
        target_set,
        plan: base.plan,
        conformed: None,
        units_per_metre: 1.0,
        donor_body: None,
        registration: None,
        separation: None,
        ceiling: None,
        correspondence: CorrespondenceProvenance::named("v1.8.0", None),
        refine: None,
    };
    let output = run_pipeline_target(&inputs).expect("run-target completes");
    let manifest_json = serde_json::to_value(&output.manifest).expect("manifest serializes");
    assert_eq!(manifest_json["correspondence"]["version"], "v1.8.0");
    let gates_json = serde_json::to_value(&output.gates).expect("gates serialize");
    assert_eq!(gates_json["correspondence"]["version"], "v1.8.0");
}

#[test]
fn dry_run_twin_is_byte_identical_and_machinery_gates_pass() {
    let inputs = dry_run_inputs();
    let output = twin_check(&inputs).expect("dry run");
    assert_eq!(output.gates.m5_determinism.status, "pass");
    assert_eq!(output.gates.m4_export_census.status, "pass");
    assert_eq!(output.gates.m1_fidelity.status, "pass");
    // No ceiling record is carried with this machinery run:
    // M1-C is honestly not-run in the record (the enforcement
    // point is the conform stage, not the pipeline).
    assert_eq!(output.gates.m1_ceiling.status, "not-run");
    // M2-Pose is a ratified report-only diagnostic: not-run
    // with the numbers carried, never a verdict.
    assert_eq!(output.gates.m2_pose.status, "not-run");
    // M2 — REVISED 2026-11-29 (TG-3), per estate Rule 13: this
    // assertion previously read "pass", and the test was named
    // ..._and_gates_pass. That pass was vacuous: with no
    // conformed artefact supplied, the M2 candidate was the
    // donor body measured against itself — the manifest note
    // asserted below says so in the open ("reads 0 by
    // construction"). The TG-3 fix makes M2 measure the
    // exported figure; in this machinery run that figure is
    // the donor body plus the base's carried face box, and the
    // fixture face floats inside the donor's torso tube (the
    // synthetic donor has no head), so the honest read is a
    // fail (measured p95 43.98 mm against the 5 mm floor).
    // The assertion pins the measured status: a future
    // narrowing of M2's scope back to the body alone — the
    // TG-3 blindness — trips this control.
    // SPLIT REVISION 2026-11-30 (gate split, Rule 13): M2 is
    // now M2-Cov + M2-Pose. The 43.98 mm above was the
    // pre-split conflated number; under the split the judged
    // coverage p95 reads 44.50 mm (the pose correction does
    // not launder this fixture — its residual is genuine
    // coverage error, the face box floating in the torso
    // tube) and still fails, while the pose component reads
    // separately as M2-Pose RMS 5.56 mm (largest segment
    // 7.89 mm), reported without a verdict. The assertion
    // below pins M2-Cov's status.
    assert_eq!(output.gates.m2_coverage.status, "fail");
    // M3 is honestly not-run in a machinery dry run.
    assert_eq!(output.gates.m3_deformation.status, "not-run");
    assert!(
        !output.gates.no_failures(),
        "M2-Cov's measured fail must show in no_failures"
    );
    // The manifest names the conform substitution in the open.
    assert!(
        output
            .manifest
            .notes
            .iter()
            .any(|note| note.contains("NOT RUN")),
        "manifest must record the conform substitution: {:?}",
        output.manifest.notes
    );
    assert_eq!(output.manifest.morphs.len(), 28);
    assert!(output.manifest.fit.max_residual_frac < 0.01);
    // The export itself re-intakes cleanly and is skinned.
    let frozen = intake(&output.export_bytes, "export", "pipeline export").expect("re-intake");
    assert!(frozen.record.census.skinned);
    assert_eq!(frozen.record.census.joint_count, 65);
    assert_eq!(frozen.record.census.morph_target_count, 28);
}

#[test]
fn stale_anchor_hash_is_refused_by_the_pipeline() {
    let mut inputs = dry_run_inputs();
    inputs.anchors.geometry_hash = "sha256:stale".to_string();
    let refused = run_pipeline(&inputs).err();
    assert!(
        matches!(
            refused,
            Some(MeshfitError::CorrespondenceHashMismatch { .. })
        ),
        "a stale W-5 anchor set must refuse, got {refused:?}"
    );
}

#[test]
fn multipart_export_carries_every_skinned_part() {
    // TG-3 (2026-11-29): the synthetic base is a two-part
    // figure — a skinned body and a skinned face carrying the
    // 28 canonical expressions. The pre-fix export carried only
    // the body, with the face's morphs resampled onto it (the
    // attenuation mechanism). The fixed export carries both
    // parts, each with its own geometry and morphs.
    let inputs = dry_run_inputs();
    let face = inputs
        .base
        .parts
        .iter()
        .find(|part| part.name == "face#0")
        .expect("face part");
    let face_positions = face.data.positions.clone();
    let face_indices = face.data.indices.clone();
    let face_morphs = face.data.morph_positions.clone();
    let output = run_pipeline(&inputs).expect("run");
    let frozen = intake(&output.export_bytes, "export", "pipeline export").expect("re-intake");
    let names: Vec<&str> = frozen.parts.iter().map(|part| part.name.as_str()).collect();
    assert_eq!(names, ["conformed-body#0", "face#0#0"]);
    let carried_face = &frozen.parts[1];
    assert_eq!(
        carried_face.data.positions, face_positions,
        "the carried part's geometry is the base part's own"
    );
    assert_eq!(carried_face.data.indices, face_indices);
    assert_eq!(
        carried_face.data.morph_positions, face_morphs,
        "the carried part's morph deltas are verbatim — no cross-part resampling"
    );
    assert_eq!(carried_face.data.morph_names.len(), 28);
    assert!(
        frozen.parts[0].data.morph_names.is_empty(),
        "the conformed body no longer carries the face's morphs stamped onto it"
    );
    assert_eq!(output.gates.m4_export_census.status, "pass");
    assert_eq!(output.manifest.morphs.len(), 28);
}

#[test]
fn single_part_export_is_byte_identical_to_the_pre_fix_export() {
    // TG-3 regression gate: a single-part base has no second
    // part to carry, so the fixed pipeline must reproduce the
    // pre-fix export byte for byte. The golden was captured
    // from the pre-fix code (branch
    // pax/factory-line-vela-20261129, commit 2db4157) running
    // this same fixture on 2026-11-29.
    let inputs = dry_run_inputs_with_base(&synthetic_single_part_base_glb());
    let output = run_pipeline(&inputs).expect("run");
    assert_eq!(output.export_bytes.len(), 31756);
    assert_eq!(
        output.manifest.export_sha256,
        "e92ea5094915fd424c8e6ccb6ec0ebc08694a4f0e9cbeb009217bd8f64125dad"
    );
}
