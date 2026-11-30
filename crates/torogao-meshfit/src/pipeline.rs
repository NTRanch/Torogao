//! The S0–S6 runner: one deterministic pass from frozen inputs
//! to a gated export, plus the M5 twin-run check.
//!
//! Stage ownership, honestly recorded in the manifest: S0/S2/S3/
//! S4/S5/S6 run in this crate. S1's conform *execution* is the
//! Blender stage's (tools/blender/conform.py); when no conformed
//! artefact is supplied, the donor stands in as the conform
//! input and the manifest says so — the machinery still runs
//! end to end, and the gate record's M2 reads 0 for exactly the
//! reason the manifest names. Nothing about that substitution
//! is silent.

use serde::Serialize;
use serde_json::{Value, json};

use crate::census::{FreezeRecord, FrozenInput};
use crate::disposition::DispositionPlan;
use crate::error::{MeshfitError, Result};
use crate::gates::{
    GateEntry, GateRecord, census_export, census_export_for_set, judge_m1, judge_m2,
};
use crate::geom::{self, MeshPart};
use crate::glb::GlbDocument;
use crate::glb_build::BinSink;
use crate::hash::{geometry_hash, sha256_hex};
use crate::measure::{self, proposed_thresholds};
use crate::morphs::{CarriedMorph, MorphRecord, carry_morphs, carry_morphs_for_set};
use crate::register::RegistrationRecord;
use crate::separate::SeparationSummary;
use crate::skeleton::{AnchorSet, FitResult, fit_skeleton, place_target_skeleton};
use crate::targetset::TargetSet;
use crate::transfer::{TransferResult, build_correspondence, transfer_weights};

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
    /// Morph instances carried into this export (the source
    /// morph part's set).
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
    /// Donor units per metre, for the M2 millimetre conversion
    /// (1.0 when the donor is authored in metres).
    pub units_per_metre: f32,
}

/// The run manifest: the serializable record of every stage.
/// Deterministic — twin runs produce identical manifests.
#[derive(Debug, Clone, Serialize)]
pub struct RunManifest {
    /// Record format identifier.
    pub format: &'static str,
    /// Producing tool.
    pub tool: &'static str,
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

/// Assemble the S6 export GLB from the conformed body part, the
/// fitted skeleton, transferred skinning, and carried morphs.
/// `joint_parents` is parallel to `fit.joints` (the canonical
/// table for canonical runs, the target set's for Phase 2 runs).
fn build_export(
    body: &MeshPart,
    fit: &FitResult,
    joint_parents: &[Option<usize>],
    transfer: &TransferResult,
    morphs: &[CarriedMorph],
) -> GlbDocument {
    assert_eq!(
        joint_parents.len(),
        fit.joints.len(),
        "joint parent table must parallel the fit"
    );
    let data = &body.data;
    let mut sink = BinSink::new();
    let position_accessor = sink.accessor_vec3(&data.positions);
    let normal_accessor = data
        .normals
        .as_ref()
        .map(|normals| sink.accessor_vec3(normals));
    let uv_accessor = data.uvs.as_ref().map(|uvs| sink.accessor_vec2(uvs));
    let joints_accessor = sink.accessor_vec4_u16(&transfer.joints);
    let weights_accessor = sink.accessor_vec4_f32(&transfer.weights);
    let index_accessor = sink.accessor_indices(&data.indices);
    let mut target_accessors = Vec::with_capacity(morphs.len());
    for morph in morphs {
        target_accessors.push(sink.accessor_vec3(&morph.deltas));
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
    let target_names: Vec<&str> = morphs.iter().map(|morph| morph.name.as_str()).collect();

    let mut nodes: Vec<Value> = Vec::with_capacity(fit.joints.len() + 1);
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
    let mesh_node_index = nodes.len();
    nodes.push(json!({ "name": "meshfit-export", "mesh": 0, "skin": 0 }));

    let bin_length = sink.bin().len();
    let padded_length = bin_length.div_ceil(4) * 4;
    let document = json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit" },
        "scene": 0,
        "scenes": [{ "nodes": [0, mesh_node_index] }],
        "nodes": nodes,
        "meshes": [{
            "name": "conformed-body",
            "primitives": [{
                "attributes": attributes,
                "indices": index_accessor,
                "targets": targets,
            }],
            "extras": { "targetNames": target_names },
        }],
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

/// Run the full middle once. See the module docs for stage
/// ownership and the conformed-input substitution rule.
pub fn run_pipeline(inputs: &PipelineInputs) -> Result<RunOutput> {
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
    let morph_correspondence =
        build_correspondence(&base_face.data, &conformed_body.data, &part_hash(base_face))?;
    let (carried, morph_records) = carry_morphs(&base_face.data, &morph_correspondence)?;
    timer.stop(&mut timings, "S4");

    let canonical_parents: Vec<Option<usize>> = crate::skeleton::CANONICAL_JOINTS
        .iter()
        .map(|(_, parent)| *parent)
        .collect();
    let timer = StageTimer::start();
    let export_doc = build_export(
        conformed_body,
        &fit,
        &canonical_parents,
        &transfer,
        &carried,
    );
    let export_bytes = export_doc.to_bytes();
    let export_sha256 = sha256_hex(&export_bytes);
    timer.stop(&mut timings, "S6");

    // M1: export geometry (== conformed body) vs the base body,
    // landmarks = anchored joints vs the base's joint positions.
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
    // M2: conformed body vs the donor body it was conformed from.
    // With an M2 reference supplied (the registered donor body,
    // already in the rig's frame), the reference part stands in
    // for the raw donor part; without one the Phase 1 raw-donor
    // read stands, and the note says which happened.
    let timer = StageTimer::start();
    let m2_reference_part = inputs.m2_reference.as_ref().map(|frozen| largest_part(&frozen.parts));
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
    let m2_measurement = measure::measure_chamfer(
        (&conformed_body.data.positions, &conformed_body.data.indices),
        (m2_reference_positions, m2_reference_indices),
    );
    let p95_mm = m2_measurement.p95 * 1000.0 / inputs.units_per_metre.max(1e-9);
    timer.stop(&mut timings, "M2");

    let gates = GateRecord {
        artefact_sha256: export_sha256.clone(),
        thresholds_from_measured_distribution: proposed_thresholds::FROM_MEASURED_DISTRIBUTION,
        m1_identity: judge_m1(&m1),
        m2_shape: judge_m2(&m2_measurement, p95_mm),
        m3_deformation: GateEntry::not_run(
            "A10.1 bend battery runs in the Blender stage on the batteried rig \
             (tools/blender/bend_battery.py); it gates the Phase 2 claim, and \
             no rig was batteried in this run",
        ),
        m4_export_census: census_export(&export_doc),
        m5_determinism: GateEntry::not_run("single run; twin_check fills this gate"),
    };
    let manifest = RunManifest {
        format: "meshfit-run/1",
        tool: "torogao-meshfit",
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
    let morph_correspondence =
        build_correspondence(&rig_face.data, &conformed_body.data, &part_hash(rig_face))?;
    let expected_refs: Vec<&str> = expected_morphs.iter().map(String::as_str).collect();
    let (carried, morph_records) =
        carry_morphs_for_set(&rig_face.data, &morph_correspondence, &expected_refs)?;
    timer.stop(&mut timings, "S4");

    let parents: Vec<Option<usize>> = set.joints.iter().map(|joint| joint.parent).collect();
    let timer = StageTimer::start();
    let export_doc = build_export(conformed_body, &fit, &parents, &transfer, &carried);
    let export_bytes = export_doc.to_bytes();
    let export_sha256 = sha256_hex(&export_bytes);
    timer.stop(&mut timings, "S6");

    // M1: conformed body vs the rig body; landmarks = every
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

    // M2 compares shape in a shared space. Phase 4 path: the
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
    let m2_measurement = measure::measure_chamfer(
        (&conformed_body.data.positions, &conformed_body.data.indices),
        (&donor_aligned, &donor_aligned_indices),
    );
    let p95_mm = m2_measurement.p95 * 1000.0 / inputs.units_per_metre.max(1e-9);
    timer.stop(&mut timings, "M2");

    let gates = GateRecord {
        artefact_sha256: export_sha256.clone(),
        thresholds_from_measured_distribution: proposed_thresholds::FROM_MEASURED_DISTRIBUTION,
        m1_identity: judge_m1(&m1),
        m2_shape: judge_m2(&m2_measurement, p95_mm),
        m3_deformation: GateEntry::not_run(
            "A10.1 bend battery evidence is produced by the battery module \
             (torogao-meshfit::battery) on the exported rig and patched into \
             this record by the proof driver; the pipeline itself does not \
             render",
        ),
        m4_export_census: census_export_for_set(&export_doc, set, &expected_morphs),
        m5_determinism: GateEntry::not_run("single run; twin_check_target fills this gate"),
    };
    let manifest = RunManifest {
        format: "meshfit-run/2",
        tool: "torogao-meshfit",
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
            morphs_carried: expected_morphs.len(),
        }),
        registration: inputs.registration.clone(),
        separation: inputs.separation.clone(),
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
