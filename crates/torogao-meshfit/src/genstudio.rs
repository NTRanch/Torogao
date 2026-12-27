//! genstudio — the estate generation pipeline: one image in, one
//! textured GLB out, through torogao's own stages only.
//!
//! This is the clean-room rebuild of the 3DGenStudio generation
//! pipeline (census of record: hatch
//! `~/workspace/3dgenstudio-census-20261226/CENSUS.md`), with torogao
//! standing in the slot ComfyUI occupies in the original. The stage
//! order and the exposed parameters are the original's; every stage
//! is an existing torogao surface, and no stage names ComfyUI or any
//! hosted API:
//!
//! 1. **generate** — [`crate::generate`]: the native TRELLIS.2 runner
//!    (trellis2-native/1). The runner performs the original's
//!    background-removal + centre stage itself (BiRefNet matte,
//!    estate crop), then sparse-structure and shape sampling at the
//!    caller's seeds, and writes a raw position-only GLB.
//! 2. **budget** — [`crate::lod::decimate_document`]: QEM
//!    simplification of every primitive at one ratio, landing the
//!    document at or under the caller's target face count (the
//!    original's `target_face_num`).
//! 3. **texture** — [`crate::texture`]: deterministic box unwrap and
//!    projection bake of the conditioning image (the original's
//!    unwrap-and-rasterise stage), at the caller's texture size.
//!
//! The run emits a `genstudio/1` report: the input hash, the seeds,
//! the generation definition's provenance, per-stage counts, and
//! the output hash — the harvest record the original's Preview3D
//! output node fed, as data instead of a UI.

use serde_json::{Value, json};

use crate::census;
use crate::error::Result;
use crate::generate::{GenerationRequest, RunnerClient};
use crate::glb::GlbDocument;
use crate::hash;
use crate::lod;
use crate::texture::{TextureParams, ViewInput, ViewName};

/// Version tag of the pipeline report document.
pub const REPORT_VERSION: &str = "genstudio/1";

/// One pipeline run's inputs. The four exposed parameters of the
/// original workflow — source image, seed, texture size, target
/// face number — plus the generation seed split the estate runner
/// has always taken (structure / shape).
#[derive(Debug, Clone)]
pub struct GenstudioRequest {
    /// Input image path, handed to the runner.
    pub input_image: String,
    /// The same image's bytes, for the texture stage's view.
    pub image_bytes: Vec<u8>,
    /// Seed for the sparse-structure stage.
    pub seed_structure: u64,
    /// Seed for the shape stages.
    pub seed_shape: u64,
    /// Output filename prefix for the generated GLB.
    pub output_prefix: String,
    /// Face budget for the budget stage; 0 keeps generated density.
    pub target_faces: usize,
    /// Texture atlas edge length in texels.
    pub texture_size: usize,
    /// Part name carried into the textured export.
    pub part_name: String,
}

/// The pipeline's output: the textured GLB and the `genstudio/1`
/// report.
pub struct GenstudioOutput {
    /// The final textured GLB bytes.
    pub glb_bytes: Vec<u8>,
    /// The run report.
    pub report: Value,
}

/// What the budget stage did, for the report.
#[derive(Debug, Clone, Copy)]
pub struct BudgetOutcome {
    /// Faces before the stage.
    pub faces_before: usize,
    /// Faces after the stage.
    pub faces_after: usize,
    /// Vertices after the stage.
    pub vertices_after: usize,
    /// Mean provenance error of the decimation (0 when not applied).
    pub mean_error: f32,
    /// Max provenance error of the decimation (0 when not applied).
    pub max_error: f32,
    /// Whether decimation ran at all.
    pub applied: bool,
    /// Face count after the grid-cluster pre-reduction, when it
    /// ran (generation-density inputs only).
    pub clustered_faces: Option<usize>,
}

/// Vertex/face census of a GLB, through the S0 census surface.
/// Timestamped stage marker on stderr (the stage timings are
/// part of the pipeline's operating record: generation-density
/// inputs make individual stages cost minutes, and a run must
/// show where its time went).
fn stage_mark(label: &str, started: std::time::Instant) {
    eprintln!(
        "[genstudio] {label} at {:.1}s",
        started.elapsed().as_secs_f32()
    );
}

fn census_counts(glb_bytes: &[u8], name: &str) -> Result<(usize, usize)> {
    let frozen = census::intake(glb_bytes, name, "genstudio pipeline census")?;
    let record = serde_json::to_value(&frozen.record).unwrap_or(Value::Null);
    let census = &record["census"];
    let vertices = census["vertex_count"].as_u64().unwrap_or(0) as usize;
    let faces = census["face_count"].as_u64().unwrap_or(0) as usize;
    Ok((vertices, faces))
}

/// The budget stage: decimate the document at one ratio so its
/// total face count lands at or under `target_faces`. A target of
/// 0, or a document already under target, passes through unchanged.
pub fn apply_face_budget(
    glb_bytes: &[u8],
    target_faces: usize,
) -> Result<(Vec<u8>, BudgetOutcome)> {
    let budget_started = std::time::Instant::now();
    let doc = GlbDocument::parse(glb_bytes)?;
    stage_mark("budget parse done", budget_started);
    let (vertices_before, faces_before) = census_counts(glb_bytes, "genstudio-budget-input")?;
    stage_mark("budget input census done", budget_started);
    let _ = vertices_before;
    if target_faces == 0 || faces_before <= target_faces {
        return Ok((
            glb_bytes.to_vec(),
            BudgetOutcome {
                faces_before,
                faces_after: faces_before,
                vertices_after: vertices_before,
                mean_error: 0.0,
                max_error: 0.0,
                applied: false,
                clustered_faces: None,
            },
        ));
    }
    // Generation-density inputs (tens of millions of faces) are
    // grid-clustered first: a direct QEM pass over the raw
    // generated mesh costs hours, the cluster pass is linear.
    let (doc, clustered_faces) = if faces_before > target_faces.saturating_mul(4) {
        let (clustered, faces) = lod::cluster_document(&doc, target_faces)?;
        stage_mark("budget cluster done", budget_started);
        (clustered, Some(faces))
    } else {
        (doc, None)
    };
    let current_faces = clustered_faces.unwrap_or(faces_before);
    if let Some(clustered) = clustered_faces {
        if clustered <= target_faces {
            // The cluster pass alone met the budget; no QEM pass.
            let bytes = doc.to_bytes();
            let (vertices_after, faces_after) = census_counts(&bytes, "genstudio-budget-output")?;
            return Ok((
                bytes,
                BudgetOutcome {
                    faces_before,
                    faces_after,
                    vertices_after,
                    mean_error: 0.0,
                    max_error: 0.0,
                    applied: true,
                    clustered_faces,
                },
            ));
        }
    }
    let ratio = target_faces as f32 / current_faces as f32;
    let (doc, _tris, mean_error, max_error) = lod::decimate_document(&doc, ratio)?;
    stage_mark("budget decimate done", budget_started);
    let bytes = doc.to_bytes();
    let (vertices_after, faces_after) = census_counts(&bytes, "genstudio-budget-output")?;
    Ok((
        bytes,
        BudgetOutcome {
            faces_before,
            faces_after,
            vertices_after,
            mean_error,
            max_error,
            applied: true,
            clustered_faces,
        },
    ))
}

/// Run the full pipeline. The runner client is the caller's (its
/// runner path, interpreter, and conditioning source are the
/// `generate` surface's own concerns).
pub fn run(client: &RunnerClient, request: &GenstudioRequest) -> Result<GenstudioOutput> {
    let started = std::time::Instant::now();
    stage_mark("pipeline start", started);
    // Stage 1 — generate (matte + centre inside the runner).
    let generated = crate::generate::generate(
        client,
        &GenerationRequest {
            input_image: request.input_image.clone(),
            seed_structure: request.seed_structure,
            seed_shape: request.seed_shape,
            output_prefix: request.output_prefix.clone(),
        },
    )?;
    stage_mark("generate done", started);
    let (generated_vertices, generated_faces) =
        census_counts(&generated.glb_bytes, "genstudio-generated")?;
    stage_mark("generate census done", started);

    // Stage 2 — face budget.
    let (budgeted_bytes, budget) = apply_face_budget(&generated.glb_bytes, request.target_faces)?;
    stage_mark("budget done", started);

    // Stage 3 — texture (box unwrap + projection bake of the
    // conditioning image as the front view).
    let (width, height, rgba) = crate::texture::decode_view_png(&request.image_bytes)?;
    let view = ViewInput {
        name: ViewName::Front,
        width,
        height,
        rgba,
        sha256: hash::sha256_hex(&request.image_bytes),
    };
    let params = TextureParams {
        atlas: request.texture_size,
        part: request.part_name.clone(),
        ..TextureParams::default()
    };
    let (glb_bytes, texture_report) = crate::texture::run(&budgeted_bytes, &[view], &params)?;
    stage_mark("texture done", started);
    let (out_vertices, out_faces) = census_counts(&glb_bytes, "genstudio-output")?;

    let report = json!({
        "version": REPORT_VERSION,
        "input": {
            "image_sha256": hash::sha256_hex(&request.image_bytes),
            "image_bytes": request.image_bytes.len(),
        },
        "parameters": {
            "seed_structure": request.seed_structure,
            "seed_shape": request.seed_shape,
            "target_faces": request.target_faces,
            "texture_size": request.texture_size,
        },
        "stages": [
            {
                "name": "generate",
                "surface": "torogao-meshfit generate (trellis2-native/1)",
                "definition_version": generated.definition.version,
                "definition_sha256": generated.definition.definition_sha256,
                "runner_sha256": generated.definition.runner_sha256,
                "weights_manifest_sha256": generated.definition.weights_manifest_sha256,
                "trellis2_commit": generated.definition.trellis2_commit,
                "vertices": generated_vertices,
                "faces": generated_faces,
            },
            {
                "name": "budget",
                "surface": "torogao-meshfit lod decimate (QEM)",
                "applied": budget.applied,
                "clustered_faces": budget.clustered_faces,
                "faces_before": budget.faces_before,
                "faces_after": budget.faces_after,
                "vertices_after": budget.vertices_after,
                "mean_error": budget.mean_error,
                "max_error": budget.max_error,
            },
            {
                "name": "texture",
                "surface": "torogao-meshfit texture (box unwrap + projection bake)",
                "report": texture_report,
            },
        ],
        "output": {
            "sha256": hash::sha256_hex(&glb_bytes),
            "bytes": glb_bytes.len(),
            "vertices": out_vertices,
            "faces": out_faces,
        },
    });
    Ok(GenstudioOutput { glb_bytes, report })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The budget stage lands a real generated-density fixture at
    /// or under a small target, and passes a document already
    /// under target through byte-identical.
    #[test]
    fn budget_stage_lands_under_target_and_passes_through_under_it() {
        let fixture = include_bytes!("../tests/fixtures/segmentation/prima-finished.glb");
        let (_v, faces) = census_counts(fixture, "genstudio-test-fixture").expect("census");
        assert!(faces > 100, "fixture must have substance: {faces}");

        let target = faces / 4;
        let (bytes, outcome) = apply_face_budget(fixture, target).expect("budget");
        assert!(outcome.applied);
        assert_eq!(outcome.faces_before, faces);
        assert!(
            outcome.faces_after <= target,
            "landed {} over target {target}",
            outcome.faces_after
        );
        assert!(outcome.faces_after > 0);
        // The budgeted document still parses as a GLB.
        GlbDocument::parse(&bytes).expect("parse budgeted");

        let (same, outcome) = apply_face_budget(fixture, faces).expect("budget passthrough");
        assert!(!outcome.applied);
        assert_eq!(same, fixture);
    }

    /// At a small target the cluster pre-reduction engages and
    /// the stage still lands at or under target.
    #[test]
    fn budget_stage_clusters_generation_density_inputs() {
        let fixture = include_bytes!("../tests/fixtures/segmentation/prima-finished.glb");
        let (_v, faces) = census_counts(fixture, "genstudio-test-fixture").expect("census");
        let target = (faces / 16).max(8);
        let (_bytes, outcome) = apply_face_budget(fixture, target).expect("budget");
        assert!(outcome.applied);
        let clustered = outcome
            .clustered_faces
            .expect("cluster pre-reduction must engage at this ratio");
        assert!(clustered < faces, "clustered {clustered} !< {faces}");
        assert!(outcome.faces_after <= target);
        assert!(outcome.faces_after > 0);
    }

    /// A zero target is the explicit no-budget form.
    #[test]
    fn budget_stage_zero_target_is_passthrough() {
        let fixture = include_bytes!("../tests/fixtures/segmentation/prima-finished.glb");
        let (same, outcome) = apply_face_budget(fixture, 0).expect("budget zero");
        assert!(!outcome.applied);
        assert_eq!(same, fixture);
    }
}
