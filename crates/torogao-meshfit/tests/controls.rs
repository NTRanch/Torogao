//! Verifier-clause positive controls and the Phase 1 dry run.
//!
//! Every gate this crate claims ships with a planted error the
//! gate must catch: corrupted GLBs that S0 must refuse, a stale
//! W-5 anchor hash the pipeline must refuse, and a full
//! synthetic end-to-end run whose twin must be byte-identical.

use torogao_meshfit::census::intake;
use torogao_meshfit::disposition::{DispositionAction, DispositionPlan, PartDisposition};
use torogao_meshfit::error::MeshfitError;
use torogao_meshfit::glb::GlbDocument;
use torogao_meshfit::pipeline::{PipelineInputs, run_pipeline, twin_check};
use torogao_meshfit::skeleton::{Anchor, AnchorSet};
use torogao_meshfit::test_fixtures::{
    canonical_joint_positions, synthetic_base_glb, synthetic_donor_glb,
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
    let donor = intake(&synthetic_donor_glb(), "synthetic donor", "synthetic").expect("donor");
    let base = intake(
        &synthetic_base_glb(),
        "synthetic base",
        "not a generator output",
    )
    .expect("base");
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
        units_per_metre: 1.0,
    }
}

#[test]
fn dry_run_twin_is_byte_identical_and_gates_pass() {
    let inputs = dry_run_inputs();
    let output = twin_check(&inputs).expect("dry run");
    assert_eq!(output.gates.m5_determinism.status, "pass");
    assert_eq!(output.gates.m4_export_census.status, "pass");
    assert_eq!(output.gates.m1_identity.status, "pass");
    assert_eq!(output.gates.m2_shape.status, "pass");
    // M3 is honestly not-run in a machinery dry run.
    assert_eq!(output.gates.m3_deformation.status, "not-run");
    assert!(output.gates.no_failures());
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
