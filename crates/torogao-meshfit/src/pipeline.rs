//! The S0–S6 runner: one deterministic pass from frozen inputs
//! to a gated export, plus the M5 twin-run check.
//!
//! Stage ownership, honestly recorded in the manifest: every
//! stage runs in this crate (the former Blender stage scripts
//! were replaced by [`crate::stages`], Class 5, 2026-12-28).
//! When no conformed artefact is supplied, the donor stands in
//! as the conform input and the manifest says so — the machinery still runs
//! end to end, and the gate record measures the exported figure
//! (donor body plus carried parts) for exactly the reason the
//! manifest names. Nothing about that substitution is silent.

use serde::Serialize;
use serde_json::{Value, json};

use crate::ceiling::CeilingRecord;
use crate::census::{FreezeRecord, FrozenInput};
use crate::disposition::DispositionPlan;
use crate::error::{MeshfitError, Result};
use crate::gates::{
    CorrespondenceProvenance, GateEntry, GateRecord, census_export, census_export_for_set,
    judge_m1_ceiling, judge_m1_fidelity, judge_m2_coverage, judge_m2_pose,
    report_m2_cas_comparison,
};
use crate::geom::{self, MeshPart, PrimitiveData};
use crate::glb::GlbDocument;
use crate::glb_build::BinSink;
use crate::hash::{geometry_hash, sha256_hex};
use crate::measure::{self, proposed_thresholds};
use crate::morphs::{
    CANONICAL_EXPRESSIONS, CarriedMorph, MorphRecord, carry_morphs_for_set, carry_morphs_verbatim,
};
use crate::register::RegistrationRecord;
use crate::separate::SeparationSummary;
use crate::skeleton::{AnchorSet, FitResult, fit_skeleton, place_target_skeleton};
use crate::targetset::TargetSet;
use crate::refine::{
    ProtocolConfig, RefineConfig, RefineDisposition, RefineInput, RefineJoint, RefinementRecord,
    binding_for, influences_from_rows, refine, rows_from_influences,
};
use crate::transfer::{
    TransferResult, build_correspondence, mass_deltas_for, transfer_weights,
};

/// One stage's wall-clock record (Owner ruling 2026-11-29
/// 15:10 PT: profile S0–S6 on the real donor before any
/// GPU-kernel decision). Timings live in the manifest only —
/// never in the export bytes — so the M5 twin-run byte
/// equality of the export is unperturbed by them. (The
/// manifest itself therefore differs between twin runs in
/// exactly this field and no other.)
#[derive(Debug, Clone, Serialize)]
pub struct StageTiming {
    /// Stage identifier ("S0", "S2", "S3", "S4", "S6", "M1",
    /// "M2", …).
    pub stage: String,
    /// Wall-clock milliseconds for the stage.
    pub wall_ms: f64,
}

/// The manifest's target-set summary (Phase 2 runs only).
#[derive(Debug, Clone, Serialize)]
pub struct TargetSummary {
    /// Target set label (the rig's source name).
    pub name: String,
    /// Freeze hash of the rig the set was measured from.
    pub source_sha256: String,
    /// Joint count of the set.
    pub joint_count: usize,
    /// Morph instances across all parts of the set.
    pub morph_instance_count: usize,
    /// Morph instances carried into this export, across all
    /// of its parts (TG-3: each part carries its own morphs;
    /// for a single-part rig this is the morph part's set,
    /// exactly as before).
    pub morphs_carried: usize,
}

/// Minimal stage timer: a named start point; `stop` appends
/// the elapsed wall-clock to the run's timing table.
struct StageTimer {
    started: std::time::Instant,
}

impl StageTimer {
    fn start() -> StageTimer {
        StageTimer {
            started: std::time::Instant::now(),
        }
    }

    fn stop(self, timings: &mut Vec<StageTiming>, stage: &str) {
        timings.push(StageTiming {
            stage: stage.to_string(),
            wall_ms: self.started.elapsed().as_secs_f64() * 1000.0,
        });
    }
}

/// Everything one pipeline run consumes. All inputs are frozen
/// (S0) before the run starts; the run is a pure function of
/// this struct.
pub struct PipelineInputs {
    /// The frozen donor (generator/capture output).
    pub donor: FrozenInput,
    /// The frozen canonical base.
    pub base: FrozenInput,
    /// The S1 disposition plan for the donor.
    pub plan: DispositionPlan,
    /// The S2 anchor set, measured on the conformed body part.
    pub anchors: AnchorSet,
    /// The Blender conform stage's output, when it has run.
    /// None = the donor stands in (recorded in the manifest).
    pub conformed: Option<FrozenInput>,
    /// Optional M2 reference: a donor-derived surface already in
    /// the rig's frame (the registered donor body the conform
    /// consumed). When supplied, M2 measures the conformed body
    /// against it instead of the raw donor part, whose frame the
    /// Phase 1 path never registers. The substitution is named
    /// in the manifest notes either way it is used.
    pub m2_reference: Option<FrozenInput>,
    /// The M1-C ceiling record for this donor, when the run's
    /// provenance carries one. When supplied it is verified
    /// at entry (it must name this donor and base, and have
    /// accepted — a screen-rejected donor refuses here too)
    /// and carried into the gate record. When absent the
    /// gate record's M1-C entry is `not-run` with the reason;
    /// the enforcement point is the conform stage, which
    /// refuses outright without a binding record.
    pub ceiling: Option<CeilingRecord>,
    /// Donor units per metre, for the M2 millimetre conversion
    /// (1.0 when the donor is authored in metres).
    pub units_per_metre: f32,
    /// One-import correspondence provenance for the run
    /// record: the version the operator named, or explicitly
    /// not named. Recorded verbatim in the manifest and the
    /// gate record; never consulted by any stage, so it cannot
    /// perturb the export bytes.
    pub correspondence: CorrespondenceProvenance,
    /// S3b Pose-Midpoint Refinement request, when the run
    /// carries one. None = the stage does not run and the
    /// gate record's M3-W entry is `not-run`.
    pub refine: Option<RefineRequest>,
}

/// An S3b refinement request for a run.
#[derive(Debug, Clone)]
pub struct RefineRequest {
    /// The `pose-midpoint-refine/1` config.
    pub config: RefineConfig,
    /// Required posture: a guard refusal halts the run by
    /// name instead of exporting the S3 weights with the
    /// refusal recorded.
    pub required: bool,
}

/// The run manifest: the serializable record of every stage.
/// Deterministic — twin runs produce identical manifests.
#[derive(Debug, Clone, Serialize)]
pub struct RunManifest {
    /// Record format identifier.
    pub format: &'static str,
    /// Producing tool.
    pub tool: &'static str,
    /// One-import correspondence provenance: the version named
    /// for this run (verbatim, with its SHA-256 when supplied),
    /// or `not-named` stated explicitly.
    pub correspondence: CorrespondenceProvenance,
    /// Donor S0 freeze record.
    pub donor_freeze: FreezeRecord,
    /// Base S0 freeze record.
    pub base_freeze: FreezeRecord,
    /// Conformed input's freeze record, when one was supplied.
    pub conformed_freeze: Option<FreezeRecord>,
    /// The S1 plan as validated.
    pub disposition: DispositionPlan,
    /// The S2 fit (joints + residuals).
    pub fit: FitResult,
    /// Largest per-joint weight-mass delta from S3.
    pub max_weight_mass_delta: f32,
    /// S4 morph records.
    pub morphs: Vec<MorphRecord>,
    /// Stage notes — substitutions and scope limits, in the open.
    pub notes: Vec<String>,
    /// Per-stage wall-clock profile (see [`StageTiming`]).
    pub stage_timings_ms: Vec<StageTiming>,
    /// Target-set summary for Phase 2 (per-character) runs;
    /// `None` for canonical-default runs.
    pub target_set: Option<TargetSummary>,
    /// The Phase 4 body-composition registration, when the
    /// run consumed a separated donor body. Absent (not null)
    /// on runs that did not — the manifest shape of earlier
    /// phases is preserved byte for byte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registration: Option<RegistrationRecord>,
    /// The Phase 4 part-separation summary, when the run
    /// consumed a separated donor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separation: Option<SeparationSummary>,
    /// The S3b refinement record, when the run requested a
    /// refinement — present on a refusal too (the record is
    /// how the refusal reaches the manifest). Absent (not
    /// null) on runs that did not — the manifest shape of
    /// earlier phases is preserved byte for byte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refinement: Option<RefinementRecord>,
    /// SHA-256 of the exported GLB.
    pub export_sha256: String,
    /// Export length in bytes.
    pub export_bytes: usize,
}

/// One run's products.
pub struct RunOutput {
    /// The exported GLB bytes (S6).
    pub export_bytes: Vec<u8>,
    /// The run manifest.
    pub manifest: RunManifest,
    /// The S5 gate record (M5 filled only by [`twin_check`]).
    pub gates: GateRecord,
}

fn largest_part(parts: &[MeshPart]) -> &MeshPart {
    parts
        .iter()
        .max_by_key(|part| part.data.positions.len())
        .expect("a frozen input always has at least one part")
}

fn largest_skinned_part(parts: &[MeshPart]) -> Result<&MeshPart> {
    parts
        .iter()
        .filter(|part| part.data.joints.is_some() && part.data.weights.is_some())
        .max_by_key(|part| part.data.positions.len())
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "base has no skinned part to transfer weights from".to_string(),
        })
}

fn morph_part(parts: &[MeshPart]) -> Result<&MeshPart> {
    parts
        .iter()
        .filter(|part| !part.data.morph_positions.is_empty())
        .max_by_key(|part| part.data.morph_positions.len())
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "base has no morph-carrying part to carry expressions from".to_string(),
        })
}

fn part_hash(part: &MeshPart) -> String {
    geometry_hash(&part.data.positions, &part.data.indices)
}

/// Two parts are the same part when their (mesh, primitive)
/// slots in the source document agree.
fn same_part(a: &MeshPart, b: &MeshPart) -> bool {
    (a.mesh_index, a.primitive_index) == (b.mesh_index, b.primitive_index)
}

/// The parts the S6 export carries beside the conformed body
/// (TG-3): every skinned part of the base/rig except the body
/// part the conformed geometry replaces, in source order.
/// Non-skinned parts are not carried — the export is one
/// skinned figure under one skin, and a part without skinning
/// has no place in it; the run paths name any such part in the
/// manifest notes rather than dropping it silently.
fn carried_parts<'a>(base: &'a FrozenInput, body: &MeshPart) -> Vec<&'a MeshPart> {
    base.parts
        .iter()
        .filter(|part| part.data.joints.is_some() && part.data.weights.is_some())
        .filter(|part| !same_part(part, body))
        .collect()
}

/// One part of the S6 export: geometry plus the skinning and
/// morphs it carries, bound to the fitted skeleton's skin.
/// The first part is always the conformed body; any further
/// parts are the base's remaining skinned parts, carried with
/// their own geometry, skinning, and morphs (TG-3).
struct AssembledPart<'a> {
    /// Mesh name in the export document. The conformed body
    /// keeps the historical "conformed-body"; a carried part is
    /// named after its source part, so its extracted part name
    /// is `<source part name>#0` and the manifest note records
    /// the mapping.
    mesh_name: String,
    /// Node name in the export document ("meshfit-export" for
    /// the conformed body, the source part name for carried
    /// parts).
    node_name: String,
    /// The part's geometry.
    data: &'a PrimitiveData,
    /// JOINTS_0 rows, parallel to `data.positions` (the S3
    /// transfer's rows for the conformed body; the source
    /// part's own rows for carried parts — one skin index
    /// space, the base's, which is the fitted skeleton's).
    joints: &'a [[u16; 4]],
    /// WEIGHTS_0 rows, parallel to `data.positions`.
    weights: &'a [[f32; 4]],
    /// Morph targets this part carries, in order.
    morphs: Vec<CarriedMorph>,
}

/// Assemble the S6 export GLB from the export parts, the
/// fitted skeleton, and each part's skinning and morphs.
/// `joint_parents` is parallel to `fit.joints` (the canonical
/// table for canonical runs, the target set's for Phase 2 runs).
///
/// With exactly one part this produces the pre-TG-3 export byte
/// for byte: same accessor order (the part's payloads, then the
/// inverse bind matrices), same node/mesh/scene shape.
fn build_export(
    parts: &[AssembledPart],
    fit: &FitResult,
    joint_parents: &[Option<usize>],
) -> GlbDocument {
    assert!(
        !parts.is_empty(),
        "an export carries at least the conformed body"
    );
    assert_eq!(
        joint_parents.len(),
        fit.joints.len(),
        "joint parent table must parallel the fit"
    );
    let mut sink = BinSink::new();
    let mut meshes: Vec<Value> = Vec::with_capacity(parts.len());
    for part in parts {
        let data = part.data;
        let position_accessor = sink.accessor_vec3(&data.positions);
        let normal_accessor = data
            .normals
            .as_ref()
            .map(|normals| sink.accessor_vec3(normals));
        let uv_accessor = data.uvs.as_ref().map(|uvs| sink.accessor_vec2(uvs));
        let joints_accessor = sink.accessor_vec4_u16(part.joints);
        let weights_accessor = sink.accessor_vec4_f32(part.weights);
        let index_accessor = sink.accessor_indices(&data.indices);
        let mut target_accessors = Vec::with_capacity(part.morphs.len());
        for morph in &part.morphs {
            target_accessors.push(sink.accessor_vec3(&morph.deltas));
        }
        let mut attributes = json!({
            "POSITION": position_accessor,
            "JOINTS_0": joints_accessor,
            "WEIGHTS_0": weights_accessor,
        });
        if let Some(accessor) = normal_accessor {
            attributes["NORMAL"] = json!(accessor);
        }
        if let Some(accessor) = uv_accessor {
            attributes["TEXCOORD_0"] = json!(accessor);
        }
        let targets: Vec<Value> = target_accessors
            .iter()
            .map(|accessor| json!({ "POSITION": accessor }))
            .collect();
        let target_names: Vec<&str> = part
            .morphs
            .iter()
            .map(|morph| morph.name.as_str())
            .collect();
        meshes.push(json!({
            "name": part.mesh_name,
            "primitives": [{
                "attributes": attributes,
                "indices": index_accessor,
                "targets": targets,
            }],
            "extras": { "targetNames": target_names },
        }));
    }
    let inverse_bind: Vec<[f32; 16]> = fit
        .joints
        .iter()
        .map(|joint| {
            let p = joint.position;
            [
                1.0, 0.0, 0.0, 0.0, //
                0.0, 1.0, 0.0, 0.0, //
                0.0, 0.0, 1.0, 0.0, //
                -p[0], -p[1], -p[2], 1.0,
            ]
        })
        .collect();
    let ibm_accessor = sink.accessor_mat4(&inverse_bind);

    let mut nodes: Vec<Value> = Vec::with_capacity(fit.joints.len() + parts.len());
    for (index, joint) in fit.joints.iter().enumerate() {
        let local = match joint_parents[index] {
            Some(parent) => {
                let p = fit.joints[parent].position;
                [
                    joint.position[0] - p[0],
                    joint.position[1] - p[1],
                    joint.position[2] - p[2],
                ]
            }
            None => joint.position,
        };
        let children: Vec<usize> = joint_parents
            .iter()
            .enumerate()
            .filter(|(_, parent)| **parent == Some(index))
            .map(|(child, _)| child)
            .collect();
        let mut node = json!({ "name": joint.name, "translation": local });
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        nodes.push(node);
    }
    let mut scene_nodes: Vec<usize> = vec![0];
    for (index, part) in parts.iter().enumerate() {
        let mesh_node_index = nodes.len();
        nodes.push(json!({ "name": part.node_name, "mesh": index, "skin": 0 }));
        scene_nodes.push(mesh_node_index);
    }

    let bin_length = sink.bin().len();
    let padded_length = bin_length.div_ceil(4) * 4;
    let document = json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit" },
        "scene": 0,
        "scenes": [{ "nodes": scene_nodes }],
        "nodes": nodes,
        "meshes": meshes,
        "skins": [{
            "joints": (0..fit.joints.len()).collect::<Vec<usize>>(),
            "inverseBindMatrices": ibm_accessor,
            "skeleton": 0,
        }],
        "buffers": [{ "byteLength": padded_length }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors(),
    });
    GlbDocument {
        json: document,
        bin: sink.bin().to_vec(),
    }
}

/// The S4 + S6 assembly shared by both run paths: split the
/// morph carry by where the morphs live (TG-3), build the
/// export parts, and return them with the morph records and
/// the manifest notes the assembly owes.
///
/// The split, plainly: when the morph part IS the body part,
/// its set is carried onto the conformed body through the
/// correspondence — the pre-TG-3 behaviour, unchanged. When
/// the morph part is its own part, it ships in the export and
/// carries its morphs verbatim; the conformed body then
/// receives only the morphs the body part itself carries,
/// through the same correspondence machinery. A morph part
/// that is not skinned cannot ship and cannot be stamped onto
/// another part (that stamping was the TG-3 defect), so it
/// refuses by name.
fn assemble_export_parts<'a>(
    base: &'a FrozenInput,
    base_body: &'a MeshPart,
    base_face: &'a MeshPart,
    conformed_body: &'a MeshPart,
    transfer: &'a TransferResult,
    expected_face_names: &[&str],
) -> Result<(Vec<AssembledPart<'a>>, Vec<MorphRecord>, Vec<String>)> {
    let extras = carried_parts(base, base_body);
    let face_is_body = same_part(base_face, base_body);
    if !face_is_body
        && !extras.iter().any(|part| same_part(part, base_face))
        && !base_face.data.morph_positions.is_empty()
    {
        return Err(MeshfitError::GlbStructure {
            detail: format!(
                "morph part {} is not skinned: the multi-part export cannot carry it, \
                 and stamping its morphs onto the body part is the TG-3 defect",
                base_face.name
            ),
        });
    }
    let (body_morphs, mut morph_records) = if face_is_body {
        let morph_correspondence =
            build_correspondence(&base_face.data, &conformed_body.data, &part_hash(base_face))?;
        carry_morphs_for_set(&base_face.data, &morph_correspondence, expected_face_names)?
    } else if base_body.data.morph_names.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let body_correspondence =
            build_correspondence(&base_body.data, &conformed_body.data, &part_hash(base_body))?;
        let names: Vec<&str> = base_body
            .data
            .morph_names
            .iter()
            .map(String::as_str)
            .collect();
        carry_morphs_for_set(&base_body.data, &body_correspondence, &names)?
    };
    let mut parts: Vec<AssembledPart> = Vec::with_capacity(1 + extras.len());
    parts.push(AssembledPart {
        mesh_name: "conformed-body".to_string(),
        node_name: "meshfit-export".to_string(),
        data: &conformed_body.data,
        joints: &transfer.joints,
        weights: &transfer.weights,
        morphs: body_morphs,
    });
    for part in &extras {
        let morphs = if part.data.morph_names.is_empty() {
            Vec::new()
        } else if same_part(part, base_face) {
            let (carried, records) = carry_morphs_verbatim(&part.data, expected_face_names)?;
            morph_records.extend(records);
            carried
        } else {
            let names: Vec<&str> = part.data.morph_names.iter().map(String::as_str).collect();
            let (carried, records) = carry_morphs_verbatim(&part.data, &names)?;
            morph_records.extend(records);
            carried
        };
        parts.push(AssembledPart {
            mesh_name: part.name.clone(),
            node_name: part.name.clone(),
            data: &part.data,
            joints: part
                .data
                .joints
                .as_deref()
                .expect("carried parts are skinned (carried_parts filters)"),
            weights: part
                .data
                .weights
                .as_deref()
                .expect("carried parts are skinned (carried_parts filters)"),
            morphs,
        });
    }
    let mut notes: Vec<String> = Vec::new();
    if !extras.is_empty() {
        let mapping: Vec<String> = extras
            .iter()
            .map(|part| {
                format!(
                    "{}#0 <- {} ({} verts, {} morphs, verbatim)",
                    part.name,
                    part.name,
                    part.data.positions.len(),
                    part.data.morph_names.len()
                )
            })
            .collect();
        notes.push(format!(
            "S6 multi-part export (TG-3): the export carries the conformed body \
             (conformed-body#0 <- base part {}) plus {} carried skinned part(s): {}. \
             Carried parts keep their own geometry, skinning, and morphs under the \
             fitted skeleton; morphs are no longer stamped across parts.",
            base_body.name,
            extras.len(),
            mapping.join("; ")
        ));
        notes.push(
            "M2 scope (TG-3): the Chamfer candidate is the exported figure — the \
             conformed body plus the carried parts above. Before the fix the export \
             was the conformed body alone, so the candidate was the body alone and \
             the reference's uncovered surface read as reverse blow-up."
                .to_string(),
        );
    }
    let unskinned: Vec<&str> = base
        .parts
        .iter()
        .filter(|part| part.data.joints.is_none() || part.data.weights.is_none())
        .filter(|part| !same_part(part, base_body))
        .map(|part| part.name.as_str())
        .collect();
    if !unskinned.is_empty() {
        notes.push(format!(
            "S6 (TG-3): base part(s) {} carry no skinning and are not in the export; \
             the export is the skinned figure only.",
            unskinned.join(", ")
        ));
    }
    Ok((parts, morph_records, notes))
}

/// Each export part's per-vertex dominant joint (the skinning
/// row's largest weight; ties resolve to the earliest slot —
/// deterministic). The M2 split's pose fit segments on these.
fn dominant_joints(parts: &[AssembledPart]) -> Vec<Vec<u16>> {
    parts
        .iter()
        .map(|part| {
            part.joints
                .iter()
                .zip(part.weights.iter())
                .map(|(joints, weights)| {
                    let mut best = 0usize;
                    for slot in 1..4 {
                        if weights[slot] > weights[best] {
                            best = slot;
                        }
                    }
                    joints[best]
                })
                .collect()
        })
        .collect()
}

/// The M2 split's view of the export parts: geometry plus
/// dominant-joint rows (which live in `storage` for the
/// measurement's duration).
fn candidate_parts<'a>(
    parts: &[AssembledPart<'a>],
    storage: &'a [Vec<u16>],
) -> Vec<measure::CandidatePart<'a>> {
    parts
        .iter()
        .zip(storage.iter())
        .map(|(part, dominant)| measure::CandidatePart {
            positions: &part.data.positions,
            indices: &part.data.indices,
            dominant_joint: Some(dominant.as_slice()),
        })
        .collect()
}

/// The manifest note both run paths record for the M2 split,
/// so a reader of any post-split run knows why M2 is two
/// numbers where it was one.
const M2_SPLIT_NOTE: &str = "M2 split (2026-11-30 ruling): the exported figure is measured as \
     M2-Cov (per-segment pose-corrected Chamfer p95 against the 5.00 mm bar) \
     plus M2-Pose (per-segment rigid pose RMS — report-only diagnostic, \
     ratified 2026-11-30: measured and recorded, never judged). The pre-split single Chamfer number is superseded; \
     the gate record carries the two entries.";

/// Run the full middle once. See the module docs for stage
/// ownership and the conformed-input substitution rule.
/// The part's S1 disposition as S3b's R8 check reads it.
fn refine_disposition(plan: &DispositionPlan, part_name: &str) -> RefineDisposition {
    match plan.parts.iter().find(|part| part.part == part_name) {
        None => RefineDisposition::NotInPlan,
        Some(part) => match part.action {
            crate::disposition::DispositionAction::RejectFallbackToBase => {
                RefineDisposition::Reject
            }
            _ => RefineDisposition::Accepted,
        },
    }
}

/// S3b: run Pose-Midpoint Refinement over the S3 transfer
/// when the run requested it. Returns the transfer to export
/// (the refined rows on an M3-W pass; the S3 rows otherwise),
/// the refinement record for the manifest, and the M3-W gate
/// entry. A refusal under the required posture is an error.
#[allow(clippy::too_many_arguments)]
fn run_refinement(
    request: Option<&RefineRequest>,
    base: &PrimitiveData,
    target: &PrimitiveData,
    transfer: &TransferResult,
    skeleton: Vec<RefineJoint>,
    disposition: RefineDisposition,
    notes: &mut Vec<String>,
) -> Result<(TransferResult, Option<RefinementRecord>, GateEntry)> {
    let Some(request) = request else {
        return Ok((
            transfer.clone(),
            None,
            GateEntry::not_run("no pose-midpoint refinement requested for this run"),
        ));
    };
    let binding = binding_for(&target.positions, &target.indices, &skeleton);
    let input = RefineInput {
        positions: target.positions.clone(),
        indices: target.indices.clone(),
        joints: skeleton,
        weights: influences_from_rows(&transfer.joints, &transfer.weights),
        binding: binding.clone(),
        disposition,
        face_path: false,
    };
    match refine(&input, &request.config, &ProtocolConfig::a10_battery()) {
        Ok(outcome) => {
            let refined = outcome.record.status == "refined";
            if !refined {
                notes.push(format!(
                    "S3b pose-midpoint refinement did not land ({}): the S3                      weights are exported and the refusal is in the refinement                      record",
                    outcome.record.status
                ));
            }
            let export_transfer = if refined {
                let (joints, weights) = rows_from_influences(&outcome.weights);
                let base_joints = base.joints.as_ref().expect("S3 source is skinned");
                let base_weights = base.weights.as_ref().expect("S3 source is skinned");
                TransferResult {
                    mass_deltas: mass_deltas_for(base_joints, base_weights, &joints, &weights),
                    joints,
                    weights,
                }
            } else {
                transfer.clone()
            };
            Ok((export_transfer, Some(outcome.record), outcome.gate))
        }
        Err(error @ MeshfitError::RefineRefused { .. }) => {
            if request.required {
                return Err(error);
            }
            let (code, detail) = match &error {
                MeshfitError::RefineRefused { code, detail } => {
                    (code.to_string(), detail.clone())
                }
                _ => unreachable!(),
            };
            notes.push(format!(
                "S3b pose-midpoint refinement refused [{code}]: {detail} — the S3                  weights are exported"
            ));
            let record =
                RefinementRecord::refused(&request.config, &binding, &code, &detail);
            let reason = format!("refinement refused [{code}]: {detail}");
            Ok((
                transfer.clone(),
                Some(record),
                GateEntry::not_run(&reason),
            ))
        }
        Err(error) => Err(error),
    }
}

pub fn run_pipeline(inputs: &PipelineInputs) -> Result<RunOutput> {
    let mut notes: Vec<String> = Vec::new();
    let mut timings: Vec<StageTiming> = Vec::new();
    inputs.plan.validate(&inputs.donor.record.census)?;
    if let Some(ceiling) = &inputs.ceiling {
        ceiling.verify_for_run(&inputs.donor.record.sha256, &inputs.base.record.sha256)?;
    }
    let conformed = match &inputs.conformed {
        Some(conformed) => conformed,
        None => {
            notes.push(
                "S1 conform execution NOT RUN (no Blender-stage artefact supplied): \
                 the frozen donor stands in as the conform input, so M2 measures \
                 the donor against itself and reads 0 by construction."
                    .to_string(),
            );
            &inputs.donor
        }
    };
    let donor_body = largest_part(&inputs.donor.parts);
    let conformed_body = largest_part(&conformed.parts);
    let base_body = largest_skinned_part(&inputs.base.parts)?;
    let base_face = morph_part(&inputs.base.parts)?;

    let (min, max) = geom::bounds(&conformed_body.data.positions);
    let character_height = (max[1] - min[1]).max(1e-9);
    let timer = StageTimer::start();
    let fit = fit_skeleton(
        &inputs.anchors,
        &part_hash(conformed_body),
        character_height,
    )?;
    timer.stop(&mut timings, "S2");

    let timer = StageTimer::start();
    let weight_correspondence =
        build_correspondence(&base_body.data, &conformed_body.data, &part_hash(base_body))?;
    let transfer = transfer_weights(&base_body.data, &weight_correspondence)?;
    let max_weight_mass_delta = transfer
        .mass_deltas
        .iter()
        .map(|row| row.delta)
        .fold(0.0f32, f32::max);
    timer.stop(&mut timings, "S3");

    let timer = StageTimer::start();
    let refine_skeleton: Vec<RefineJoint> = fit
        .joints
        .iter()
        .map(|joint| {
            let parent = crate::skeleton::CANONICAL_JOINTS
                .iter()
                .find(|(name, _)| *name == joint.name)
                .and_then(|(_, parent)| *parent);
            RefineJoint {
                name: joint.name.clone(),
                parent,
                rest_position: joint.position,
            }
        })
        .collect();
    let (transfer, refinement, m3w_entry) = run_refinement(
        inputs.refine.as_ref(),
        &base_body.data,
        &conformed_body.data,
        &transfer,
        refine_skeleton,
        refine_disposition(&inputs.plan, &conformed_body.name),
        &mut notes,
    )?;
    timer.stop(&mut timings, "S3b");

    let timer = StageTimer::start();
    let (export_parts, morph_records, assembly_notes) = assemble_export_parts(
        &inputs.base,
        base_body,
        base_face,
        conformed_body,
        &transfer,
        CANONICAL_EXPRESSIONS,
    )?;
    notes.extend(assembly_notes);
    timer.stop(&mut timings, "S4");

    let canonical_parents: Vec<Option<usize>> = crate::skeleton::CANONICAL_JOINTS
        .iter()
        .map(|(_, parent)| *parent)
        .collect();
    let timer = StageTimer::start();
    let export_doc = build_export(&export_parts, &fit, &canonical_parents);
    let export_bytes = export_doc.to_bytes();
    let export_sha256 = sha256_hex(&export_bytes);
    timer.stop(&mut timings, "S6");

    // M1-F: export geometry (== conformed body) vs the base
    // body, landmarks = anchored joints vs the base's joint
    // positions. (M1-C, the donor ceiling, was judged before
    // the conform; its entry is carried from the run's
    // ceiling record at gate assembly below.)
    let timer = StageTimer::start();
    let m1 = {
        let base_skin = geom::extract_skin(&inputs.base.doc, 0)?;
        let base_nodes = geom::node_world_transforms(&inputs.base.doc)?;
        let mut landmarks: Vec<(String, [f32; 3], [f32; 3])> = Vec::new();
        for joint in &fit.joints {
            if !joint.anchored {
                continue;
            }
            if let Some(slot) = base_skin
                .joint_names
                .iter()
                .position(|name| name == &joint.name)
            {
                let node_index = base_skin.joint_nodes[slot];
                let world = geom::transform_point(&base_nodes[node_index].world, [0.0, 0.0, 0.0]);
                landmarks.push((joint.name.clone(), joint.position, world));
            }
        }
        let landmark_refs: Vec<(&str, [f32; 3], [f32; 3])> = landmarks
            .iter()
            .map(|(name, candidate, reference)| (name.as_str(), *candidate, *reference))
            .collect();
        measure::measure_identity(
            (&conformed_body.data.positions, &conformed_body.data.indices),
            (&base_body.data.positions, &base_body.data.indices),
            &landmark_refs,
        )
    };
    timer.stop(&mut timings, "M1");
    // M2 (split, 2026-11-30): the exported figure vs the donor
    // body it was conformed from, measured as M2-Cov +
    // M2-Pose. With an M2 reference supplied (the registered
    // donor body, already in the rig's frame), the reference
    // part stands in for the raw donor part; without one the
    // Phase 1 raw-donor read stands, and the note says which
    // happened.
    let timer = StageTimer::start();
    let m2_reference_part = inputs
        .m2_reference
        .as_ref()
        .map(|frozen| largest_part(&frozen.parts));
    let (m2_reference_positions, m2_reference_indices) = match &m2_reference_part {
        Some(part) => {
            notes.push(format!(
                "M2 reference substitution: the conformed body is measured against                  part {} of the supplied M2 reference (the registered donor body,                  freeze {}), not the raw donor part — the raw donor lives in the                  generator's frame, which this path does not register.",
                part.name, inputs.m2_reference.as_ref().expect("reference checked").record.sha256
            ));
            (&part.data.positions, &part.data.indices)
        }
        None => (&donor_body.data.positions, &donor_body.data.indices),
    };
    let dominant = dominant_joints(&export_parts);
    let candidate = candidate_parts(&export_parts, &dominant);
    let m2_split =
        measure::measure_chamfer_split(&candidate, (m2_reference_positions, m2_reference_indices));
    let mm_per_unit = 1000.0 / inputs.units_per_metre.max(1e-9);
    let cov_p95_mm = m2_split.coverage.p95 * mm_per_unit;
    let pose_rms_mm = m2_split.pose_rms * mm_per_unit;
    let pose_max_segment_rms_mm = m2_split.pose_max_segment_rms * mm_per_unit;
    notes.push(M2_SPLIT_NOTE.to_string());
    // M2-CAS comparison (Owner ruling 2026-12-08): the CAS
    // Chamfer of the exported figure against the same M2
    // reference, on the geometry as exported — the CAS
    // instrument does its own normalisation and no pose
    // correction. Report-only; it feeds no verdict (see
    // gates::report_m2_cas_comparison).
    let cas_measurement = {
        let (positions, indices) = crate::cas_chamfer::merged_parts_geometry(&candidate);
        crate::cas_chamfer::measure_cas_chamfer(
            (&positions, &indices),
            (m2_reference_positions, m2_reference_indices),
        )
    };
    timer.stop(&mut timings, "M2");

    let gates = GateRecord {
        artefact_sha256: export_sha256.clone(),
        correspondence: inputs.correspondence.clone(),
        thresholds_from_measured_distribution: proposed_thresholds::FROM_MEASURED_DISTRIBUTION,
        m0_certificates: GateEntry::not_run(
            "no invariant certificates carried with this run; certificates are \
             issued by cert::certify and judged by cert::judge_certificates \
             when a run carries them (B1)",
        ),
        m1_ceiling: judge_m1_ceiling(inputs.ceiling.as_ref()),
        m1_fidelity: judge_m1_fidelity(&m1),
        m2_coverage: judge_m2_coverage(&m2_split, cov_p95_mm),
        m2_pose: judge_m2_pose(&m2_split, pose_rms_mm, pose_max_segment_rms_mm),
        m2_cas_comparison: report_m2_cas_comparison(&cas_measurement),
        m3_deformation: GateEntry::not_run(
            "A10.1 bend battery runs natively in this crate on the batteried \
             rig (battery::run_battery); it gates the Phase 2 claim, and no \
             rig was batteried in this run",
        ),
        m3w_weight_refinement: m3w_entry,
        m4_export_census: census_export(&export_doc),
        m5_determinism: GateEntry::not_run("single run; twin_check fills this gate"),
    };
    let manifest = RunManifest {
        format: "meshfit-run/1",
        tool: "torogao-meshfit",
        correspondence: inputs.correspondence.clone(),
        donor_freeze: inputs.donor.record.clone(),
        base_freeze: inputs.base.record.clone(),
        conformed_freeze: inputs.conformed.as_ref().map(|input| input.record.clone()),
        disposition: inputs.plan.clone(),
        fit,
        max_weight_mass_delta,
        morphs: morph_records,
        notes,
        stage_timings_ms: timings,
        target_set: None,
        registration: None,
        separation: None,
        refinement,
        export_sha256,
        export_bytes: export_bytes.len(),
    };
    Ok(RunOutput {
        export_bytes,
        manifest,
        gates,
    })
}

/// Everything one Phase 2 (per-character) run consumes. The
/// base is the character's admitted rig; the target set is her
/// own census measured from that rig.
pub struct TargetPipelineInputs {
    /// The frozen donor (generator output).
    pub donor: FrozenInput,
    /// The frozen admitted rig (the base).
    pub rig: FrozenInput,
    /// The target set measured from `rig` (its freeze hash must
    /// match the rig's — a set measured on another rig refuses).
    pub target_set: TargetSet,
    /// The S1 disposition plan for the donor.
    pub plan: DispositionPlan,
    /// The proportion-locked conform stage's output, when it
    /// has run. None = the donor stands in (recorded).
    pub conformed: Option<FrozenInput>,
    /// Donor units per metre, for the M2 millimetre conversion.
    pub units_per_metre: f32,
    /// Phase 4: the separated donor BODY part (frozen), when
    /// the donor arrived through part separation. With
    /// `registration`, M2's shape reference is this body under
    /// the body-composition registration instead of the merged
    /// donor under bounds-min.
    pub donor_body: Option<FrozenInput>,
    /// Phase 4: the body-composition registration of the
    /// separated donor body (see [`crate::register`]).
    pub registration: Option<RegistrationRecord>,
    /// Phase 4: the separation summary for the manifest.
    pub separation: Option<SeparationSummary>,
    /// The M1-C ceiling record for this donor, when the run's
    /// provenance carries one. Verified at entry when supplied
    /// (must name this donor and rig, and have accepted) and
    /// carried into the gate record; see
    /// [`PipelineInputs::ceiling`] for the enforcement split.
    pub ceiling: Option<CeilingRecord>,
    /// One-import correspondence provenance for the run
    /// record: the version the operator named, or explicitly
    /// not named. Recorded verbatim in the manifest and the
    /// gate record; never consulted by any stage, so it cannot
    /// perturb the export bytes.
    pub correspondence: CorrespondenceProvenance,
    /// S3b Pose-Midpoint Refinement request, when the run
    /// carries one; see [`PipelineInputs::refine`].
    pub refine: Option<RefineRequest>,
}

/// Run the middle against a per-character target set (Phase 2).
/// Stage shape mirrors [`run_pipeline`]; the differences are
/// the ruling's: S2 places the rig's own skeleton rigidly from
/// the lock, S4 carries the rig morph part's own morph set by
/// name, and M4 censuses the export against the target set.
pub fn run_pipeline_target(inputs: &TargetPipelineInputs) -> Result<RunOutput> {
    let set = &inputs.target_set;
    if set.source_sha256 != inputs.rig.record.sha256 {
        return Err(MeshfitError::CorrespondenceHashMismatch {
            expected: set.source_sha256.clone(),
            actual: inputs.rig.record.sha256.clone(),
        });
    }
    if let Some(ceiling) = &inputs.ceiling {
        ceiling.verify_for_run(&inputs.donor.record.sha256, &inputs.rig.record.sha256)?;
    }
    let mut notes: Vec<String> = Vec::new();
    let mut timings: Vec<StageTiming> = Vec::new();
    inputs.plan.validate(&inputs.donor.record.census)?;
    let conformed = match &inputs.conformed {
        Some(conformed) => conformed,
        None => {
            notes.push(
                "S1 conform execution NOT RUN (no Blender-stage artefact supplied): \
                 the frozen donor stands in as the conform input, so M2 measures \
                 the donor against itself and reads 0 by construction."
                    .to_string(),
            );
            &inputs.donor
        }
    };
    notes.push(
        "S2 target placement: joint positions are the admitted rig's measured \
         bind pose mapped rigidly (translation + uniform scale) onto the \
         conformed bounds — identity dimensions from the lock, per the \
         proportion-locked conform contract. Bone-ratio residuals are not \
         reported: a rigid map preserves them by construction."
            .to_string(),
    );
    let donor_body = largest_part(&inputs.donor.parts);
    let conformed_body = largest_part(&conformed.parts);
    let rig_body = largest_skinned_part(&inputs.rig.parts)?;
    let rig_face = morph_part(&inputs.rig.parts)?;
    let expected_morphs: Vec<String> = set
        .morph_parts
        .iter()
        .find(|part| part.part == rig_face.name)
        .map(|part| part.names.clone())
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!(
                "target set carries no morph census for rig part {}",
                rig_face.name
            ),
        })?;

    let (min, max) = geom::bounds(&conformed_body.data.positions);
    let character_height = (max[1] - min[1]).max(1e-9);
    let timer = StageTimer::start();
    let fit = place_target_skeleton(set, min, character_height)?;
    timer.stop(&mut timings, "S2");

    let timer = StageTimer::start();
    let weight_correspondence =
        build_correspondence(&rig_body.data, &conformed_body.data, &part_hash(rig_body))?;
    let transfer = transfer_weights(&rig_body.data, &weight_correspondence)?;
    let max_weight_mass_delta = transfer
        .mass_deltas
        .iter()
        .map(|row| row.delta)
        .fold(0.0f32, f32::max);
    timer.stop(&mut timings, "S3");

    let timer = StageTimer::start();
    let refine_skeleton: Vec<RefineJoint> = fit
        .joints
        .iter()
        .map(|joint| {
            let parent = set
                .joints
                .iter()
                .find(|target_joint| target_joint.name == joint.name)
                .and_then(|target_joint| target_joint.parent);
            RefineJoint {
                name: joint.name.clone(),
                parent,
                rest_position: joint.position,
            }
        })
        .collect();
    let (transfer, refinement, m3w_entry) = run_refinement(
        inputs.refine.as_ref(),
        &rig_body.data,
        &conformed_body.data,
        &transfer,
        refine_skeleton,
        refine_disposition(&inputs.plan, &conformed_body.name),
        &mut notes,
    )?;
    timer.stop(&mut timings, "S3b");

    let timer = StageTimer::start();
    let expected_refs: Vec<&str> = expected_morphs.iter().map(String::as_str).collect();
    let (export_parts, morph_records, assembly_notes) = assemble_export_parts(
        &inputs.rig,
        rig_body,
        rig_face,
        conformed_body,
        &transfer,
        &expected_refs,
    )?;
    notes.extend(assembly_notes);
    timer.stop(&mut timings, "S4");
    // The export's morph census, in export order: the body's
    // carried morphs, then each carried part's own. For a
    // single-part rig this is exactly the morph part's set,
    // as before TG-3.
    let export_morph_names: Vec<String> = export_parts
        .iter()
        .flat_map(|part| part.morphs.iter().map(|morph| morph.name.clone()))
        .collect();

    let parents: Vec<Option<usize>> = set.joints.iter().map(|joint| joint.parent).collect();
    let timer = StageTimer::start();
    let export_doc = build_export(&export_parts, &fit, &parents);
    let export_bytes = export_doc.to_bytes();
    let export_sha256 = sha256_hex(&export_bytes);
    timer.stop(&mut timings, "S6");

    // M1-F: conformed body vs the rig body; landmarks = every
    // target joint, placed position vs the rig's measured bind
    // position (both in rig space when the conform honoured the
    // proportion lock; honestly large when it did not).
    let timer = StageTimer::start();
    let landmarks: Vec<(&str, [f32; 3], [f32; 3])> = fit
        .joints
        .iter()
        .zip(set.joints.iter())
        .map(|(placed, measured)| {
            (
                measured.name.as_str(),
                placed.position,
                measured.world_position,
            )
        })
        .collect();
    let m1 = measure::measure_identity(
        (&conformed_body.data.positions, &conformed_body.data.indices),
        (&rig_body.data.positions, &rig_body.data.indices),
        &landmarks,
    );
    timer.stop(&mut timings, "M1");

    // M2 (split, 2026-11-30) compares shape in a shared space.
    // Phase 4 path: the
    // reference is the separated donor BODY under its
    // body-composition registration — the same registration
    // the conform applied. Legacy path: the merged donor body
    // pre-aligned onto the rig body's bounds (W-2: bounds-min
    // translation + uniform height scale). Without a shared
    // space the distance would measure the donor's native
    // frame, not its shape.
    let timer = StageTimer::start();
    let (donor_aligned, donor_aligned_indices): (Vec<[f32; 3]>, Vec<u32>) =
        match (&inputs.donor_body, &inputs.registration) {
            (Some(body_input), Some(registration)) => {
                let body_part = largest_part(&body_input.parts);
                notes.push(format!(
                    "M2 reference: the separated donor body under the {} registration \
                     (scale {:.6}) — not the merged donor under bounds-min.",
                    registration.method, registration.scale
                ));
                (
                    body_part
                        .data
                        .positions
                        .iter()
                        .map(|point| registration.apply(*point))
                        .collect(),
                    body_part.data.indices.clone(),
                )
            }
            _ => {
                let (rig_bounds_min, rig_bounds_max) =
                    crate::geom::bounds(&rig_body.data.positions);
                let (donor_bounds_min, donor_bounds_max) =
                    crate::geom::bounds(&donor_body.data.positions);
                let donor_scale = (rig_bounds_max[1] - rig_bounds_min[1]).max(1e-9)
                    / (donor_bounds_max[1] - donor_bounds_min[1]).max(1e-9);
                (
                    donor_body
                        .data
                        .positions
                        .iter()
                        .map(|point| {
                            [
                                rig_bounds_min[0] + (point[0] - donor_bounds_min[0]) * donor_scale,
                                rig_bounds_min[1] + (point[1] - donor_bounds_min[1]) * donor_scale,
                                rig_bounds_min[2] + (point[2] - donor_bounds_min[2]) * donor_scale,
                            ]
                        })
                        .collect(),
                    donor_body.data.indices.clone(),
                )
            }
        };
    let dominant = dominant_joints(&export_parts);
    let candidate = candidate_parts(&export_parts, &dominant);
    let m2_split =
        measure::measure_chamfer_split(&candidate, (&donor_aligned, &donor_aligned_indices));
    let mm_per_unit = 1000.0 / inputs.units_per_metre.max(1e-9);
    let cov_p95_mm = m2_split.coverage.p95 * mm_per_unit;
    let pose_rms_mm = m2_split.pose_rms * mm_per_unit;
    let pose_max_segment_rms_mm = m2_split.pose_max_segment_rms * mm_per_unit;
    notes.push(M2_SPLIT_NOTE.to_string());
    // M2-CAS comparison (Owner ruling 2026-12-08): the CAS
    // Chamfer of the exported figure against the same M2
    // reference (the aligned donor), on the geometry as
    // exported — the CAS instrument does its own
    // normalisation and no pose correction. Report-only; it
    // feeds no verdict (see gates::report_m2_cas_comparison).
    let cas_measurement = {
        let (positions, indices) = crate::cas_chamfer::merged_parts_geometry(&candidate);
        crate::cas_chamfer::measure_cas_chamfer(
            (&positions, &indices),
            (&donor_aligned, &donor_aligned_indices),
        )
    };
    timer.stop(&mut timings, "M2");

    let gates = GateRecord {
        artefact_sha256: export_sha256.clone(),
        correspondence: inputs.correspondence.clone(),
        thresholds_from_measured_distribution: proposed_thresholds::FROM_MEASURED_DISTRIBUTION,
        m0_certificates: GateEntry::not_run(
            "no invariant certificates carried with this run; certificates are \
             issued by cert::certify and judged by cert::judge_certificates \
             when a run carries them (B1)",
        ),
        m1_ceiling: judge_m1_ceiling(inputs.ceiling.as_ref()),
        m1_fidelity: judge_m1_fidelity(&m1),
        m2_coverage: judge_m2_coverage(&m2_split, cov_p95_mm),
        m2_pose: judge_m2_pose(&m2_split, pose_rms_mm, pose_max_segment_rms_mm),
        m2_cas_comparison: report_m2_cas_comparison(&cas_measurement),
        m3_deformation: GateEntry::not_run(
            "A10.1 bend battery evidence is produced by the battery module \
             (torogao-meshfit::battery) on the exported rig and patched into \
             this record by the proof driver; the pipeline itself does not \
             render",
        ),
        m3w_weight_refinement: m3w_entry,
        m4_export_census: census_export_for_set(&export_doc, set, &export_morph_names),
        m5_determinism: GateEntry::not_run("single run; twin_check_target fills this gate"),
    };
    let manifest = RunManifest {
        format: "meshfit-run/2",
        tool: "torogao-meshfit",
        correspondence: inputs.correspondence.clone(),
        donor_freeze: inputs.donor.record.clone(),
        base_freeze: inputs.rig.record.clone(),
        conformed_freeze: inputs.conformed.as_ref().map(|input| input.record.clone()),
        disposition: inputs.plan.clone(),
        fit,
        max_weight_mass_delta,
        morphs: morph_records,
        notes,
        stage_timings_ms: timings,
        target_set: Some(TargetSummary {
            name: set.name.clone(),
            source_sha256: set.source_sha256.clone(),
            joint_count: set.joint_count(),
            morph_instance_count: set.morph_instance_count(),
            morphs_carried: export_morph_names.len(),
        }),
        registration: inputs.registration.clone(),
        separation: inputs.separation.clone(),
        refinement,
        export_sha256,
        export_bytes: export_bytes.len(),
    };
    Ok(RunOutput {
        export_bytes,
        manifest,
        gates,
    })
}

/// The M5 twin-run for Phase 2 runs: byte-identical export or
/// the gate fails, exactly as [`twin_check`].
pub fn twin_check_target(inputs: &TargetPipelineInputs) -> Result<RunOutput> {
    let mut first = run_pipeline_target(inputs)?;
    let second = run_pipeline_target(inputs)?;
    let identical = first.export_bytes == second.export_bytes;
    first.gates.m5_determinism = if identical {
        GateEntry::pass(
            format!(
                "twin run byte-identical: {} bytes, sha256 {}",
                first.export_bytes.len(),
                first.gates.artefact_sha256
            ),
            json!({ "identical": true, "bytes": first.export_bytes.len() }),
        )
    } else {
        GateEntry::fail(
            "twin run diverged: exports differ (first sha256 listed in artefact_sha256)"
                .to_string(),
            json!({ "identical": false }),
        )
    };
    Ok(first)
}

/// The M5 twin-run: the full middle re-run from the same frozen
/// inputs must produce a byte-identical export (D-1397 twin
/// criterion, applied to artefacts rather than renders). The
/// returned output is the first run with its M5 gate filled.
pub fn twin_check(inputs: &PipelineInputs) -> Result<RunOutput> {
    let mut first = run_pipeline(inputs)?;
    let second = run_pipeline(inputs)?;
    let identical = first.export_bytes == second.export_bytes;
    first.gates.m5_determinism = if identical {
        GateEntry::pass(
            format!(
                "twin run byte-identical: {} bytes, sha256 {}",
                first.export_bytes.len(),
                first.gates.artefact_sha256
            ),
            json!({ "identical": true, "bytes": first.export_bytes.len() }),
        )
    } else {
        GateEntry::fail(
            "twin run diverged: exports differ (first sha256 listed in artefact_sha256)"
                .to_string(),
            json!({ "identical": false }),
        )
    };
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::census::intake;
    use crate::skeleton::FittedJoint;

    fn tiny_part(morph_name: &str, delta: [f32; 3]) -> PrimitiveData {
        PrimitiveData {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: None,
            uvs: None,
            indices: vec![0, 1, 2],
            joints: Some(vec![[0, 0, 0, 0]; 3]),
            weights: Some(vec![[1.0, 0.0, 0.0, 0.0]; 3]),
            morph_names: vec![morph_name.to_string()],
            morph_positions: vec![vec![delta; 3]],
        }
    }

    fn tiny_fit() -> FitResult {
        FitResult {
            joints: vec![
                FittedJoint {
                    name: "Hips".to_string(),
                    position: [0.0, 1.0, 0.0],
                    anchored: true,
                },
                FittedJoint {
                    name: "Head".to_string(),
                    position: [0.0, 1.7, 0.0],
                    anchored: true,
                },
            ],
            residuals: Vec::new(),
            max_residual_frac: 0.0,
        }
    }

    #[test]
    fn legacy_body_only_selection_truncates_the_export() {
        // The planted TG-3 control: force the pre-fix selection
        // (the conformed body alone) through the same assembly,
        // and the truncation is visible in the artefact census —
        // one part, the second part's geometry and morphs gone.
        // The full selection carries both parts, each with its
        // own morphs, and the two exports differ.
        let body_data = tiny_part("BodyMorph", [0.0, 0.01, 0.0]);
        let face_data = tiny_part("FaceMorph", [0.0, 0.02, 0.0]);
        let joints: Vec<[u16; 4]> = vec![[0, 0, 0, 0]; 3];
        let weights: Vec<[f32; 4]> = vec![[1.0, 0.0, 0.0, 0.0]; 3];
        let fit = tiny_fit();
        let parents: Vec<Option<usize>> = vec![None, Some(0)];
        let body_part = |morphs: Vec<CarriedMorph>| AssembledPart {
            mesh_name: "conformed-body".to_string(),
            node_name: "meshfit-export".to_string(),
            data: &body_data,
            joints: &joints,
            weights: &weights,
            morphs,
        };
        let body_morphs = vec![CarriedMorph {
            name: "BodyMorph".to_string(),
            deltas: vec![[0.0, 0.01, 0.0]; 3],
        }];

        let legacy = build_export(&[body_part(body_morphs.clone())], &fit, &parents).to_bytes();
        let legacy_frozen = intake(&legacy, "legacy export", "control").expect("intake legacy");
        assert_eq!(
            legacy_frozen.parts.len(),
            1,
            "the old selection exports exactly one part"
        );
        assert_eq!(legacy_frozen.parts[0].name, "conformed-body#0");

        let full = build_export(
            &[
                body_part(body_morphs),
                AssembledPart {
                    mesh_name: "face#0".to_string(),
                    node_name: "face#0".to_string(),
                    data: &face_data,
                    joints: &joints,
                    weights: &weights,
                    morphs: vec![CarriedMorph {
                        name: "FaceMorph".to_string(),
                        deltas: vec![[0.0, 0.02, 0.0]; 3],
                    }],
                },
            ],
            &fit,
            &parents,
        )
        .to_bytes();
        assert_ne!(
            sha256_hex(&full),
            sha256_hex(&legacy),
            "the multi-part export must differ from the truncated one"
        );
        let frozen = intake(&full, "multi-part export", "control").expect("intake full");
        assert_eq!(frozen.parts.len(), 2);
        assert_eq!(
            frozen.parts[0].data.morph_names,
            vec!["BodyMorph".to_string()]
        );
        assert_eq!(frozen.parts[1].name, "face#0#0");
        assert_eq!(
            frozen.parts[1].data.morph_names,
            vec!["FaceMorph".to_string()]
        );
        assert_eq!(
            frozen.parts[1].data.morph_positions[0],
            vec![[0.0, 0.02, 0.0]; 3],
            "the carried part's morph deltas are its own, verbatim"
        );
    }
}
