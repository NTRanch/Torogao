//! S1 segmentation stage — classical mesh part segmentation in
//! the Shape Diameter Function (SDF) class, producing `partmap/1`
//! part maps for the S1 topology disposition and for seam choice
//! by unwrap consumers.
//!
//! Clean-room estate implementation (landed 2026-12-05 from the
//! Study 2 prototype, `blender-plugins-studies-20261205/
//! study-2-segmentation`), built from the published technique
//! family only: Shapira, Shamir & Cohen-Or, "Consistent Mesh
//! Partitioning and Skeletonisation Using the Shape Diameter
//! Function" (2008) — local thickness (the Shape Diameter
//! Function) plus concavity-driven cutting. No ML, no learned
//! models, std-only, no third-party code.
//!
//! Pipeline: per-face SDF (local thickness, estimated by casting
//! a deterministic cone of rays inward from each face and taking
//! the median hit distance) -> SDF smoothing over the
//! face-adjacency graph -> agglomerative region merging over
//! face adjacency, where the merge cost combines the log-SDF
//! difference with a concavity penalty on the shared edge (cuts
//! prefer concave creases and thickness jumps) -> undersized-part
//! absorption -> canonical part renumbering per `partmap/1` \u00a73
//! (parts renumbered by smallest member face index; part 0
//! contains face 0).
//!
//! The output contract is `partmap/1` (the study's
//! PARTMAP-CONTRACT.md, normative): `mesh.id` is `sha256:` plus
//! the SHA-256 of the canonical mesh bytes (vertex positions as
//! little-endian f32 in reader order, then face indices as
//! little-endian u32 in face order); a consumer MUST refuse a
//! part map whose `mesh.id` does not match the mesh it is
//! applied to. Face order is primitives in file order, triangles
//! in index order; any re-triangulation, welding, or decimation
//! is a different mesh and needs a new part map. Determinism is
//! normative: same mesh plus same parameters yields a
//! byte-identical part-map document.
//!
//! Dual surface: the library API ([`segment`] with [`Params`]:
//! `target_parts`, `sdf_weight`, `concavity_weight`,
//! `min_part_faces`) is the code surface, exact and
//! deterministic; the `meshfit segment` CLI subcommand is the
//! hand surface, exposing the same parameters and printing a
//! human-readable record of the run (mesh identity, parameters,
//! per-part face counts and mean SDF) beside the `partmap/1`
//! document it writes.
//!
//! Known limits (carried from the Study 2 record, 2026-12-05 —
//! stated, not dropped):
//! - At default weights the stage's agreement with the
//!   nearest-bone-segment ground-truth proxy on estate character
//!   meshes is 0.3617 (refrig-rest.glb, 217/600 faces) and
//!   0.4862 (anchor-union.glb, 1273/2618 faces). This is a
//!   mechanism limit: where a mesh's parts have near-uniform
//!   thickness the SDF term carries almost no signal and the
//!   cuts are concavity-only, so the result is usable but not
//!   yet anatomical on such meshes. The construction ground
//!   truth battery is the trustworthy accuracy evidence
//!   (voxel humanoid 0.9902, voxel mug 0.9605, lathe vase
//!   0.9231, planted fused two-part split 1.0000).
//! - The graph-cut / boundary-refinement pass (the second half
//!   of Shapira et al.) is NOT implemented: this stage does
//!   agglomerative merging only. That refinement is the named
//!   cure for the weak estate agreement above and remains a
//!   follow-on, not part of this landing.
//!
//! Everything is deterministic: fixed ray cones, sorted
//! iteration, heap ties broken by face ids. No randomness, no
//! wall clock.

pub mod glb;
pub mod mesh;
pub mod obj;
pub mod partmap;
pub mod segment;
pub mod sha256;

pub use mesh::Mesh;
pub use segment::{Params, Segmentation, segment};

/// Load a mesh from a `.glb` or `.obj` path (chosen by extension).
pub fn load(path: &std::path::Path) -> Result<Mesh, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    match path.extension().and_then(|s| s.to_str()) {
        Some("glb") => glb::parse(&bytes),
        Some("obj") => {
            let text = String::from_utf8(bytes).map_err(|_| "obj is not utf-8".to_string())?;
            obj::parse(&text)
        }
        other => Err(format!("unsupported mesh extension: {other:?}")),
    }
}
