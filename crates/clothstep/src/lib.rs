//! `clothstep` — deterministic implicit-Euler cloth step core.
//!
//! Clean-room implementation. The specification is the mechanism
//! description in the commissioning brief (incremental-potential
//! formulation of implicit Euler, Baraff–Witkin-style membrane
//! strain, spring bending/stitches) plus standard published cloth
//! formulations. No upstream NeDO source was read or copied.
//!
//! Provenance and homing record: see `PROVENANCE.md` in this crate.
//!
//! One step of size `h` minimises the incremental potential
//!
//! ```text
//! E(x) = (1 / 2h^2) * ||x - x_tilde||^2_M + Psi(x),
//! x_tilde = x^n + h * v^n + h^2 * g
//! ```
//!
//! where `Psi` sums membrane, bending, stitch, anchor, and contact
//! penalty energies, each with an analytic gradient. The minimiser
//! is classical gradient descent (mass-preconditioned) with
//! Divide-and-Truncate (DAT) truncation of proposed displacements
//! against colliders and a bounded Armijo backtracking line search,
//! behind a [`Proposer`] trait seam whose only implementation is
//! classical ([`GradientProposer`]).
//!
//! Determinism: f64 throughout, fixed index-order accumulation, no
//! hash-order dependence. Identical inputs produce bit-identical
//! outputs on a given platform.
//!
//! Membrane formulation (the one chosen formulation, stated per the
//! brief): per rest triangle, an orthonormal rest basis `(e1, e2)`
//! gives the 2x2 matrix `Dm` of rest edge vectors in that basis;
//! `F = Ds * Dm^-1` is the 3x2 deformation gradient with columns
//! `Fu`, `Fv`. The energy density is
//! `(k_m * A_rest / 2) * ((||Fu|| - 1)^2 + (||Fv|| - 1)^2 + (Fu.Fv)^2)`:
//! quadratic stretch in each material direction plus a quadratic
//! shear term in `Fu.Fv` (zero at rest, since rest columns are
//! orthonormal). Where a column norm is exactly zero the stretch
//! subgradient is taken as zero (documented kink).
//!
//! Bending is the discrete hinge approximation named in the brief:
//! a quadratic spring across each interior edge between the two
//! non-shared vertices, rest length from the rest pose.
#![forbid(unsafe_code)]

mod energy;
mod mesh;
mod step;
mod vec;

pub use clothcontact::{Collider, Vec3};
pub use mesh::{Anchor, Cloth, Stitch};
pub use step::{GradientProposer, Proposer, StepReport};

use std::fmt;

/// Errors returned on invalid input. Construction and parameter
/// validation never panic on bad data; every rejection is typed.
#[derive(Debug, Clone, PartialEq)]
pub enum ClothError {
    /// Two parallel arrays disagree in length.
    LengthMismatch {
        /// Name of the offending array.
        what: &'static str,
        /// Required length.
        expected: usize,
        /// Supplied length.
        actual: usize,
    },
    /// A position, velocity, target, or scalar was NaN or infinite.
    NonFinite {
        /// Name of the offending array or field.
        what: &'static str,
        /// Index within the array, or 0 for a scalar field.
        index: usize,
    },
    /// A vertex mass was not positive and finite.
    NonPositiveMass {
        /// Vertex index.
        index: usize,
        /// Supplied mass.
        mass: f64,
    },
    /// A triangle, stitch, or anchor referenced a missing vertex.
    IndexOutOfRange {
        /// Name of the referencing structure.
        what: &'static str,
        /// The offending vertex index.
        index: usize,
        /// Number of vertices in the cloth.
        vertex_count: usize,
    },
    /// A rest triangle had (near-)zero area.
    DegenerateTriangle {
        /// Triangle index.
        triangle: usize,
        /// Rest area.
        area: f64,
    },
    /// A scalar parameter failed its range check.
    InvalidParam {
        /// Parameter name.
        what: &'static str,
        /// Supplied value.
        value: f64,
    },
}

impl fmt::Display for ClothError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthMismatch {
                what,
                expected,
                actual,
            } => write!(f, "{what} has length {actual}, expected {expected}"),
            Self::NonFinite { what, index } => {
                write!(f, "{what}[{index}] is not finite")
            }
            Self::NonPositiveMass { index, mass } => {
                write!(f, "mass[{index}] = {mass} is not positive")
            }
            Self::IndexOutOfRange {
                what,
                index,
                vertex_count,
            } => write!(
                f,
                "{what} references vertex {index}, but the cloth has {vertex_count} vertices"
            ),
            Self::DegenerateTriangle { triangle, area } => {
                write!(f, "rest triangle {triangle} has area {area}")
            }
            Self::InvalidParam { what, value } => {
                write!(f, "parameter {what} = {value} is invalid")
            }
        }
    }
}

impl std::error::Error for ClothError {}

/// Step parameters. All fields are validated by [`Params::new`]
/// and re-validated on every evaluation and step, so direct field
/// mutation cannot smuggle an invalid value past the checks.
#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    /// Step size `h` in seconds; must be positive and finite.
    pub dt: f64,
    /// Gravity acceleration vector folded into the predictor.
    pub gravity: Vec3,
    /// Membrane stiffness `k_m` (energy scale per unit rest area).
    pub membrane_stiffness: f64,
    /// Bending-spring stiffness `k_b`.
    pub bending_stiffness: f64,
    /// Global scale applied to every stitch and anchor spring
    /// stiffness (1.0 = as authored on the springs themselves).
    pub stitch_stiffness: f64,
    /// Contact penalty stiffness `k_c`.
    pub contact_stiffness: f64,
    /// Contact thickness `d_hat`: penalty and DAT margin distance.
    pub contact_thickness: f64,
    /// Maximum minimiser iterations per step. Zero is a valid,
    /// bounded contract: no iteration runs, positions are
    /// unchanged, and velocities are recomputed as zero.
    pub iterations_max: usize,
    /// Convergence threshold on the L2 norm of the (constrained)
    /// gradient. Zero means only an exactly-zero gradient stops
    /// the iteration early.
    pub gradient_tolerance: f64,
}

impl Params {
    /// Construct and validate parameters.
    ///
    /// # Errors
    /// [`ClothError::InvalidParam`] or [`ClothError::NonFinite`]
    /// for any out-of-range or non-finite field.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        dt: f64,
        gravity: Vec3,
        membrane_stiffness: f64,
        bending_stiffness: f64,
        stitch_stiffness: f64,
        contact_stiffness: f64,
        contact_thickness: f64,
        iterations_max: usize,
        gradient_tolerance: f64,
    ) -> Result<Self, ClothError> {
        let params = Self {
            dt,
            gravity,
            membrane_stiffness,
            bending_stiffness,
            stitch_stiffness,
            contact_stiffness,
            contact_thickness,
            iterations_max,
            gradient_tolerance,
        };
        params.validate()?;
        Ok(params)
    }

    /// Re-check every field's range and finiteness.
    ///
    /// # Errors
    /// The first failing field, as a typed [`ClothError`].
    pub fn validate(&self) -> Result<(), ClothError> {
        if !self.dt.is_finite() || self.dt <= 0.0 {
            return Err(ClothError::InvalidParam {
                what: "dt",
                value: self.dt,
            });
        }
        for (index, component) in self.gravity.iter().enumerate() {
            if !component.is_finite() {
                return Err(ClothError::NonFinite {
                    what: "gravity",
                    index,
                });
            }
        }
        let non_negative = [
            ("membrane_stiffness", self.membrane_stiffness),
            ("bending_stiffness", self.bending_stiffness),
            ("stitch_stiffness", self.stitch_stiffness),
            ("contact_stiffness", self.contact_stiffness),
            ("contact_thickness", self.contact_thickness),
            ("gradient_tolerance", self.gradient_tolerance),
        ];
        for (what, value) in non_negative {
            if !value.is_finite() || value < 0.0 {
                return Err(ClothError::InvalidParam { what, value });
            }
        }
        Ok(())
    }
}

/// One energy value with its analytic gradient at the same point.
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyGradient {
    /// Energy value.
    pub energy: f64,
    /// Gradient, one 3-vector per vertex, in vertex index order.
    pub gradient: Vec<Vec3>,
}
