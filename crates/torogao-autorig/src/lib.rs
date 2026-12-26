//! # torogao-autorig — clean-room auto-rig for foreign humanoid meshes
//!
//! Binds an unrigged `.glb`/`.obj` character mesh to the estate
//! `torogao-humanoid/1` skeleton (Root + 21 deform bones, the
//! vocabulary in torogao-vrm's `bones.rs`), normalizes scale to
//! 1.68 m, grounds the mesh, constructs skin weights, synthesizes
//! the starter clips (idle / walk / run) with certified ground
//! contact, and exports a skinned GLB with the three animations.
//! FBX input is out of scope — no estate FBX reader exists; that
//! is a named residual, not a silent gap.
//!
//! ## Design answers to rig-lessons L-157 (binding on this crate)
//!
//! **Failure mode (1) — silent zero-write.** A weight *transfer*
//! operator reported success while weighting nothing. This crate
//! contains no transfer operator and no external weighting call:
//! weights are CONSTRUCTED directly by [`weights::build_weights`]
//! from segment geometry. The gate is a census that verifies
//! coverage BY COUNT on the in-memory weights — every vertex
//! weighted, every sum 1 ± 1e-3 — never an operation's success
//! return ([`census::census_in_memory`] + `assert_gate`). A
//! planted zero-weight control in the test suite proves the census
//! catches exactly this failure.
//!
//! **Failure mode (2) — nearest-surface correspondence across
//! rest-pose divergence.** A foreign source body's surface assigned
//! the weights, so hand vertices took thigh weights while coverage
//! read full; the tell was per-joint mass (hand mass 0.0). This
//! crate performs NO surface correspondence to any source body.
//! Joints are placed from the target mesh's own band/cluster
//! geometry ([`skeleton::place_skeleton`]), each vertex is
//! assigned a body region from that same analysis, and weights
//! come only from bones inside the vertex's region, by
//! deterministic segment-capsule proximity (inverse-square
//! falloff, ≤ 4 influences, normalized). A hand vertex's candidate
//! set contains no leg bone, so the L-157 assignment is impossible
//! by construction. The gate keeps the original tell anyway: the
//! census reports per-bone mass and `assert_gate` requires every
//! deform bone — both hands explicitly — to carry mass > 0, and a
//! pose battery (each joint rotated ±30° in turn) requires finite,
//! bounded skinned output with no vertex following a bone whose
//! capsule it is nowhere near.
//!
//! **L-160.** Skinning is never certified from exported-GLB
//! weight sums alone (an exporter can hide zero-weight vertices
//! behind a `neutral_bone`). The census runs on the in-memory
//! weights AND on the exported joint set: the exported skin must
//! name exactly the 22 expected joints.
//!
//! ## Dual usability
//!
//! Library API ([`rig_mesh`], [`rig_file`], census functions) and
//! the `torogao-autorig` CLI (`rig` / `census` subcommands) are
//! both full surfaces over the same code path; neither is a stub.
//!
//! ## Fail-closed contract
//!
//! Segmentation that cannot identify two legs, two arms, or a
//! neck constriction with the stated confidence returns
//! [`AutoRigError::Unsegmentable`] with a named reason. The crate
//! never guesses a skeleton silently. Bounds: inputs are capped
//! at 4,000,000 vertices; all loops are over the input or the
//! fixed 22-bone set.

pub mod census;
pub mod clips;
pub mod export;
pub mod math;
pub mod mesh;
pub mod skeleton;
pub mod skin;
pub mod weights;

use mesh::Mesh;
use skeleton::Skeleton;
use weights::SkinWeights;

#[derive(Debug)]
pub enum AutoRigError {
    Io(String),
    Parse(String),
    UnsupportedFormat(String),
    /// Segmentation confidence too low — named reason, fail closed.
    Unsegmentable(String),
    Census(String),
}

impl std::fmt::Display for AutoRigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AutoRigError::Io(m) => write!(f, "io: {m}"),
            AutoRigError::Parse(m) => write!(f, "parse: {m}"),
            AutoRigError::UnsupportedFormat(m) => write!(f, "unsupported format: {m}"),
            AutoRigError::Unsegmentable(m) => write!(f, "Unsegmentable{{reason}}: {m}"),
            AutoRigError::Census(m) => write!(f, "census gate: {m}"),
        }
    }
}
impl std::error::Error for AutoRigError {}

pub const MAX_VERTICES: usize = 4_000_000;

/// A fully rigged character, in memory, before export.
pub struct Rigged {
    pub mesh: Mesh,
    pub skeleton: Skeleton,
    pub skin: SkinWeights,
    pub clips: Vec<clips::Clip>,
}

/// Rig an already-loaded mesh: normalize, place, weight, clip,
/// and run the in-memory census gate before returning.
pub fn rig_mesh(input: &Mesh) -> Result<Rigged, AutoRigError> {
    if input.positions.len() > MAX_VERTICES {
        return Err(AutoRigError::Unsegmentable(format!(
            "vertex count {} exceeds bound {MAX_VERTICES}",
            input.positions.len()
        )));
    }
    let mesh = skeleton::normalize_mesh(input)?;
    let skel = skeleton::place_skeleton(&mesh)?;
    let skin = weights::build_weights(&skel, &mesh.positions);
    let c = census::census_in_memory(&skin, mesh.positions.len());
    c.assert_gate().map_err(AutoRigError::Census)?;
    let clips = clips::starter_clips(skel.joints.len());
    // Ground-contact certification is part of the rig contract,
    // not a test-only extra: a clip that penetrates fails the rig.
    for clip in &clips {
        let min_y = clips::clip_min_foot_y(clip, &skel, &skin, &mesh.positions);
        if min_y < -1e-4 {
            return Err(AutoRigError::Census(format!(
                "clip {} penetrates ground: min foot y {min_y:.6}",
                clip.name
            )));
        }
    }
    Ok(Rigged {
        mesh,
        skeleton: skel,
        skin,
        clips,
    })
}

/// Rig a file (.glb/.obj) and return the exported GLB bytes.
pub fn rig_file(path: &std::path::Path) -> Result<(Rigged, Vec<u8>), AutoRigError> {
    let input = mesh::load_mesh(path)?;
    rig_file_bytes(&input)
}

/// Rig an in-memory mesh and return it with its exported GLB bytes.
pub fn rig_file_bytes(input: &Mesh) -> Result<(Rigged, Vec<u8>), AutoRigError> {
    let rigged = rig_mesh(input)?;
    let bytes = export::export_glb(&rigged.mesh, &rigged.skeleton, &rigged.skin, &rigged.clips)?;
    Ok((rigged, bytes))
}
