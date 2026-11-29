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
use crate::gates::{GateEntry, GateRecord, census_export, judge_m1, judge_m2};
use crate::geom::{self, MeshPart};
use crate::glb::GlbDocument;
use crate::glb_build::BinSink;
use crate::hash::{geometry_hash, sha256_hex};
use crate::measure::{self, proposed_thresholds};
use crate::morphs::{CarriedMorph, MorphRecord, carry_morphs};
use crate::skeleton::{AnchorSet, CANONICAL_JOINTS, FitResult, fit_skeleton};
use crate::transfer::{TransferResult, build_correspondence, transfer_weights};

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
fn build_export(
    body: &MeshPart,
    fit: &FitResult,
    transfer: &TransferResult,
    morphs: &[CarriedMorph],
) -> GlbDocument {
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

    let mut nodes: Vec<Value> = Vec::with_capacity(CANONICAL_JOINTS.len() + 1);
    for (index, joint) in fit.joints.iter().enumerate() {
        let local = match CANONICAL_JOINTS[index].1 {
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
        let children: Vec<usize> = CANONICAL_JOINTS
            .iter()
            .enumerate()
            .filter(|(_, (_, parent))| *parent == Some(index))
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
            "joints": (0..CANONICAL_JOINTS.len()).collect::<Vec<usize>>(),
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
    let fit = fit_skeleton(
        &inputs.anchors,
        &part_hash(conformed_body),
        character_height,
    )?;

    let weight_correspondence =
        build_correspondence(&base_body.data, &conformed_body.data, &part_hash(base_body))?;
    let transfer = transfer_weights(&base_body.data, &weight_correspondence)?;
    let max_weight_mass_delta = transfer
        .mass_deltas
        .iter()
        .map(|row| row.delta)
        .fold(0.0f32, f32::max);

    let morph_correspondence =
        build_correspondence(&base_face.data, &conformed_body.data, &part_hash(base_face))?;
    let (carried, morph_records) = carry_morphs(&base_face.data, &morph_correspondence)?;

    let export_doc = build_export(conformed_body, &fit, &transfer, &carried);
    let export_bytes = export_doc.to_bytes();
    let export_sha256 = sha256_hex(&export_bytes);

    // M1: export geometry (== conformed body) vs the base body,
    // landmarks = anchored joints vs the base's joint positions.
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
    // M2: conformed body vs the donor body it was conformed from.
    let m2_measurement = measure::measure_chamfer(
        (&conformed_body.data.positions, &conformed_body.data.indices),
        (&donor_body.data.positions, &donor_body.data.indices),
    );
    let p95_mm = m2_measurement.p95 * 1000.0 / inputs.units_per_metre.max(1e-9);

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
        export_sha256,
        export_bytes: export_bytes.len(),
    };
    Ok(RunOutput {
        export_bytes,
        manifest,
        gates,
    })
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
