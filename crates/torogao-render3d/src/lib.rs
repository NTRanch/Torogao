//! Torogao's native 3D renderer — rung 1 (D-1216, amended by
//! D-1217 to a Vulkan-native substrate).
//!
//! Layering, per the backend-boundary guidance: everything
//! above [`backend`] is API-agnostic — GLB decoding, the sparse
//! morph packing, deterministic pose evaluation (reusing
//! `torogao-motion-clip`), the CPU morph+LBS reference, the
//! procedural arc scene, and the plate-comparison statistics.
//! The [`backend`] module defines the narrow packet surface
//! those layers talk through; the Vulkan implementation (ash
//! handles, memory, synchronisation) lives below it in
//! `backend::vulkan`, so a second backend could slot in as a
//! swap rather than a rewrite. Rung 1 ships the Vulkan backend
//! only.
//!
//! Determinism contract (gap analysis R6): no wall-clock input
//! anywhere in the render path; identical evaluated state must
//! produce a bit-identical frame on a fixed machine/adapter,
//! witnessed by per-frame SHA-256 of the readback pixels.

#[forbid(unsafe_code)]
pub mod accessor;
#[forbid(unsafe_code)]
pub mod arc;
// The backend module holds the boundary (safe) and its
// Vulkan implementation (the crate's one unsafe island:
// ash calls and mapped-memory writes, each with its
// safety obligations stated in place).
pub mod aobake;
pub mod backend;
#[forbid(unsafe_code)]
pub mod bakeset;
#[forbid(unsafe_code)]
pub mod cast;
/// The cel shading mode (SK-0702 law): the frozen
/// `CelSpec` data contract, its gain discipline, and
/// the CPU mirrors of the cel.glsl pure functions.
#[forbid(unsafe_code)]
pub mod cel;
/// The cel frame census (SK-0702 §9) in library
/// form: the global gate and the adjudicated
/// segmented rule (programme Phase 1).
#[forbid(unsafe_code)]
pub mod census;
/// Register binding for `cel-spec/1` (programme
/// Phase 2, Phase 1 residual 3).
#[forbid(unsafe_code)]
pub mod register_bind;
#[forbid(unsafe_code)]
pub mod compare;
/// The dot-filter render mode (pixel-art 3D trial):
/// a deterministic post chain over a G-buffer frame —
/// cel ramp, palette quantization, Bayer dithering,
/// internal-resolution outlines, snap shift-back.
#[forbid(unsafe_code)]
pub mod dotfilter;
/// Contact ambient occlusion by ray query (review
/// item B1): parameter block, CPU reference
/// integrator, and control scenes. The Vulkan
/// backend mirrors the estimator with hardware ray
/// queries.
#[forbid(unsafe_code)]
pub mod contactao;
/// The env-set package route (reconciliation,
/// 2026-12-10): verified package loading and the
/// declared survey rig over measured geometry.
#[forbid(unsafe_code)]
pub mod envpkg;
#[forbid(unsafe_code)]
pub mod envset;
/// exploded-view/1: staged exploded-view choreography
/// for scene-3d/1 assemblies — offsets, stages,
/// stagger and easings as data, evaluated
/// deterministically against the scene part table.
#[forbid(unsafe_code)]
pub mod explode3d;
#[forbid(unsafe_code)]
pub mod error;
/// Facestate player hookup (F4 hookup): the thin
/// adapter that drives a character's Fac_ panel from
/// the shared torogao_format::facestate surface —
/// baked lip-sync lines and expression recipes —
/// inside the render loop.
#[forbid(unsafe_code)]
pub mod facestate;
/// Finish tranche surgery and census (finish
/// programme): the append-only occlusionTexture
/// bind with flood-fill to white, the texel-exact
/// census gate set, and the gate (e) accessor
/// byte-identity verify - the Prima pilot's lane
/// scripts, promoted (drift item T3).
#[forbid(unsafe_code)]
pub mod finish;
/// Annex B h264 stream parser for the Vulkan Video
/// decode consumer (A1): parameter sets, slice
/// headers, POC/DPB tracking, named refusals for
/// everything outside the decode subset.
#[forbid(unsafe_code)]
pub mod glb_anim;
#[forbid(unsafe_code)]
pub mod h264;
/// Soft-tissue jiggle stage (V3): deterministic spring
/// secondary motion over skinned positions.
#[forbid(unsafe_code)]
pub mod jiggle;
#[forbid(unsafe_code)]
pub mod fluid;
#[forbid(unsafe_code)]
pub mod lightgroups;
/// Lightmap UV authoring (B3 follow-on): the
/// deterministic, append-only step that writes a
/// non-overlapping chart unwrap into a GLB's
/// TEXCOORD_1 set.
#[forbid(unsafe_code)]
pub mod lightmapuv;
#[forbid(unsafe_code)]
pub mod expr;
#[forbid(unsafe_code)]
pub mod math;
#[forbid(unsafe_code)]
pub mod model;
#[forbid(unsafe_code)]
/// Clip-parameter binding (G-3): the runtime layer
/// that binds the MoonDeep clip grammar's 22 parameters
/// - including the Solenne hand-off's 17 unbound - to
/// morph, material, bone and root mechanisms.
#[forbid(unsafe_code)]
pub mod param_binding;
pub mod morph;
#[forbid(unsafe_code)]
pub mod pose;
#[forbid(unsafe_code)]
pub mod reference;
/// scene-3d/1: the hierarchical scene document —
/// composition core, character staging, interior
/// lights and named cameras (Phase 1 of the
/// clean-room 3D capability programme).
#[forbid(unsafe_code)]
pub mod scene3d;
#[forbid(unsafe_code)]
/// The pose-stills route (pose_render.py stills half):
/// face_stills framing arithmetic and morph-set
/// resolution for the `pose-stills` bin.
pub mod stills;
pub mod setscene;
#[forbid(unsafe_code)]
pub mod skin;
pub mod splat;
#[forbid(unsafe_code)]
pub mod splat_gpu;
#[forbid(unsafe_code)]
pub mod splat_light;
#[forbid(unsafe_code)]
pub mod splat_mojo;
#[forbid(unsafe_code)]
pub mod splat_rotate;
#[forbid(unsafe_code)]
pub mod splat_spec;
#[forbid(unsafe_code)]
pub mod toon;
/// Painted-texture authoring for the toon contract
/// (P5): the deterministic spec -> texture production
/// route for the packed lightmap, ramp, face SDF,
/// sphere map and per-ID parameter table.
#[forbid(unsafe_code)]
pub mod toonauthor;

pub use error::RenderError;
