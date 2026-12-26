//! Typed failures for every meshfit stage.
//!
//! Contract: invalid external input (a GLB, a disposition plan, an
//! anchor set, a workflow response) is a typed error returned with
//! ordinary control flow — never a panic, never a silent default.
//! Facts a correct implementation has already established are
//! enforced with `assert!` at the call site, not modelled here.

use std::fmt;

/// Every way a meshfit operation can refuse or fail.
#[derive(Debug)]
pub enum MeshfitError {
    /// The reference-fit instrument refused its input (an empty
    /// or untriangulated surface, a degenerate section profile).
    /// The refusal names the reason; it is never a silent zero.
    RefFitRefused {
        /// Bounded context for the refusal.
        detail: String,
    },
    /// Input exceeded a named byte/element budget before any work ran.
    TooLarge {
        what: &'static str,
        limit: usize,
        actual: usize,
    },
    /// The byte stream is not a well-formed GLB container.
    GlbContainer { detail: String },
    /// The GLB JSON document is missing a structure the stage requires.
    GlbStructure { detail: String },
    /// An accessor uses an encoding this crate does not decode
    /// (interleaving beyond a declared stride, a component type
    /// outside the glTF set). Sparse accessors are decoded by
    /// `glb`; a *malformed* sparse accessor refuses as
    /// [`Self::GlbStructure`] instead.
    UnsupportedAccessor { detail: String },
    /// Geometry carries NaN or infinite values; S0 refuses it.
    NonFiniteGeometry {
        attribute: &'static str,
        index: usize,
    },
    /// A primitive uses a draw mode other than triangles.
    UnsupportedPrimitiveMode { mode: u64 },
    /// Certification (B1) refused a part: the named check
    /// (`topology`, `manifold`, or `self-intersection`) failed,
    /// so no certificate was issued. A refusal is never a pass
    /// and never a partial certificate.
    CertificationRefused {
        /// The check that refused: "topology" | "manifold" |
        /// "self-intersection".
        check: &'static str,
        /// The measured damage, in plain words.
        detail: String,
    },
    /// A Wrap W-5 correspondence/anchor hash does not match the
    /// geometry it was derived from. The transfer refuses.
    CorrespondenceHashMismatch { expected: String, actual: String },
    /// Pose-Midpoint Refinement (S3b) refused by a named guard
    /// (R1-R10). The refusal names the guard in `code`; the
    /// caller exports the S3 weights with the refusal in the
    /// record rather than a silently regressed set.
    RefineRefused { code: &'static str, detail: String },
    /// The recursive-subdivision generator (run-2 RUN2-13
    /// adaptation) refused by a named guard. The refusal names
    /// the guard in `code` (depth-bound, ratio-range,
    /// face-not-quad, ...) rather than failing silently.
    RecSubdivRefused {
        /// The guard that refused, by name.
        code: &'static str,
        /// Bounded context for the refusal.
        detail: String,
    },
    /// A disposition plan is structurally invalid — most importantly,
    /// it attempts a silent whole-mesh keep, which is not an
    /// available outcome under the pipeline design.
    InvalidDisposition { detail: String },
    /// Body-composition registration (Phase 4) could not read the
    /// donor body's band centres — the donor is unregistrable and
    /// the stage refuses by name rather than falling back to a
    /// bounds seat it has measured to be wrong.
    Unregistrable { detail: String },
    /// Part separation (Phase 4) produced no usable body part —
    /// the donor is inseparable at the stated cap and the stage
    /// refuses by name rather than silently bounds-aligning the
    /// merged mesh.
    Inseparable { detail: String },
    /// An anchor set does not cover the required joint subset, or
    /// names a joint outside the canonical skeleton.
    InvalidAnchorSet { detail: String },
    /// A fitting record's stored hash does not match its
    /// content: the record was edited outside the review
    /// surface (or its adjustment log was rewritten), and the
    /// hash chain convicts it. The record refuses to open.
    FittingRecordMismatch {
        /// The hash the record carries.
        expected: String,
        /// The hash its content actually computes to.
        actual: String,
    },
    /// A review-surface operation is invalid against the
    /// record's current state (an empty undo stack, a chain
    /// inconsistency, a record of the wrong format).
    InvalidReview { detail: String },
    /// The M1-C ceiling diagnostic refused this donor: its
    /// aligned silhouette agreement with the rig sits below
    /// the ratified screen floors (front/back 0.65, side
    /// 0.40). A screen-rejected donor is never conformed
    /// (the D-1 rule); the conform refuses by name.
    CeilingRefused {
        /// Front-view aligned IoU the diagnostic measured.
        front_iou: f32,
        /// Side-view aligned IoU.
        side_iou: f32,
        /// Back-view aligned IoU.
        back_iou: f32,
    },
    /// An M1-C ceiling record was measured on different
    /// geometry (or a different donor/rig freeze) than the
    /// one it was presented for. The binding is the Wrap W-5
    /// geometry hash; a record never launders another donor.
    CeilingMismatch {
        /// The hash/binding the record carries.
        expected: String,
        /// The hash/binding of the geometry at hand.
        actual: String,
    },
    /// A stage's measured output breached its stated budget.
    BudgetExceeded {
        what: &'static str,
        limit: f64,
        actual: f64,
    },
    /// A subprocess (Blender stage, Meshroom, curl-free HTTP peer)
    /// failed, timed out, or produced more output than its budget.
    Subprocess { tool: &'static str, detail: String },
    /// The ComfyUI driver was refused by the server or the server
    /// answered outside the expected protocol shape.
    Generation { detail: String },
    /// Filesystem failure, with the path that was being touched.
    Io { path: String, detail: String },
    /// The unwrap stage refused the input: it carries degenerate
    /// (zero-area) faces, which the optimizer cannot parameterize.
    /// The CLI maps this refusal to exit code 2 (the study
    /// stage's code).
    UnwrapDegenerate {
        /// How many degenerate faces the input carries.
        count: usize,
    },
    /// The unwrap stage refused the input: it is non-manifold —
    /// some edge has more than two incident faces. The CLI maps
    /// this refusal to exit code 3 (the study stage's code).
    UnwrapNonManifold {
        /// How many edges have more than two incident faces.
        edges: usize,
    },
    /// The unwrap stage binary is not available (not built, or
    /// the named path does not exist).
    UnwrapUnavailable {
        /// What was looked for and where.
        detail: String,
    },
    /// A construction op (boolean / bevel / solidify /
    /// array, [`crate::ops`] / [`crate::csg`]) refused its
    /// input or its parameters: the named op does not run on
    /// geometry outside its contracts, and an op whose
    /// output fails B1 certification has failed, not
    /// partially succeeded.
    OpRefused {
        /// The refusing op: "boolean" | "bevel" |
        /// "solidify" | "array" | "weld".
        op: &'static str,
        /// Why, in plain words.
        detail: String,
    },
    /// The texture stage (charakuru G1, [`crate::texture`])
    /// refused its input or parameters: a skinned part (the
    /// stage is geometry-only, pre-rig), a primitive with no
    /// POSITION, a part with zero faces, an undecodable view
    /// image, or an atlas that cannot hold the part's charts
    /// at any density in the bounded rescale loop. The refusal
    /// names the reason; it is never a silent default.
    TextureRefused {
        /// Bounded context for the refusal.
        detail: String,
    },
}

impl fmt::Display for MeshfitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MeshfitError::RefFitRefused { detail } => {
                write!(f, "reference-fit refused: {detail}")
            }
            MeshfitError::TooLarge {
                what,
                limit,
                actual,
            } => {
                write!(f, "{what} exceeds budget: {actual} > {limit}")
            }
            MeshfitError::GlbContainer { detail } => write!(f, "GLB container: {detail}"),
            MeshfitError::GlbStructure { detail } => write!(f, "GLB structure: {detail}"),
            MeshfitError::UnsupportedAccessor { detail } => {
                write!(f, "unsupported accessor: {detail}")
            }
            MeshfitError::NonFiniteGeometry { attribute, index } => {
                write!(
                    f,
                    "non-finite {attribute} at element {index}; intake refuses"
                )
            }
            MeshfitError::UnsupportedPrimitiveMode { mode } => {
                write!(f, "primitive mode {mode} is not triangles (4)")
            }
            MeshfitError::CertificationRefused { check, detail } => {
                write!(f, "certification refused ({check}): {detail}")
            }
            MeshfitError::CorrespondenceHashMismatch { expected, actual } => {
                write!(
                    f,
                    "W-5 correspondence hash mismatch: set carries {expected}, geometry hashes to {actual}"
                )
            }
            MeshfitError::RefineRefused { code, detail } => {
                write!(f, "pose-midpoint refinement refused [{code}]: {detail}")
            }
            MeshfitError::RecSubdivRefused { code, detail } => {
                write!(f, "recursive subdivision refused [{code}]: {detail}")
            }
            MeshfitError::InvalidDisposition { detail } => {
                write!(f, "invalid disposition plan: {detail}")
            }
            MeshfitError::Unregistrable { detail } => {
                write!(f, "donor unregistrable: {detail}")
            }
            MeshfitError::Inseparable { detail } => {
                write!(f, "donor inseparable: {detail}")
            }
            MeshfitError::InvalidAnchorSet { detail } => {
                write!(f, "invalid anchor set: {detail}")
            }
            MeshfitError::FittingRecordMismatch { expected, actual } => {
                write!(
                    f,
                    "fitting record hash mismatch: record carries {expected}, \
                     content hashes to {actual}"
                )
            }
            MeshfitError::InvalidReview { detail } => {
                write!(f, "invalid review operation: {detail}")
            }
            MeshfitError::CeilingRefused {
                front_iou,
                side_iou,
                back_iou,
            } => {
                write!(
                    f,
                    "M1-C ceiling refused: donor aligned IoU front {front_iou:.3} / \
                     side {side_iou:.3} / back {back_iou:.3} below the ratified screen \
                     floors (front/back 0.65, side 0.40); a screen-rejected donor is \
                     never conformed"
                )
            }
            MeshfitError::CeilingMismatch { expected, actual } => {
                write!(
                    f,
                    "M1-C ceiling record mismatch: record binds {expected}, \
                     presented geometry binds {actual}"
                )
            }
            MeshfitError::BudgetExceeded {
                what,
                limit,
                actual,
            } => {
                write!(f, "{what} breached budget: {actual} > {limit}")
            }
            MeshfitError::Subprocess { tool, detail } => write!(f, "{tool}: {detail}"),
            MeshfitError::Generation { detail } => write!(f, "generation: {detail}"),
            MeshfitError::Io { path, detail } => write!(f, "io at {path}: {detail}"),
            MeshfitError::UnwrapDegenerate { count } => {
                write!(f, "unwrap refused: {count} degenerate (zero-area) faces")
            }
            MeshfitError::UnwrapNonManifold { edges } => write!(
                f,
                "unwrap refused: non-manifold input: {edges} edges with >2 incident faces"
            ),
            MeshfitError::UnwrapUnavailable { detail } => {
                write!(f, "unwrap stage unavailable: {detail}")
            }
            MeshfitError::OpRefused { op, detail } => {
                write!(f, "op refused ({op}): {detail}")
            }
            MeshfitError::TextureRefused { detail } => {
                write!(f, "texture stage refused: {detail}")
            }
        }
    }
}

impl std::error::Error for MeshfitError {}

/// Meshfit's result alias: every fallible stage returns this.
pub type Result<T> = std::result::Result<T, MeshfitError>;
