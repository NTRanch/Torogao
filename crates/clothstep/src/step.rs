//! The minimiser: a [`Proposer`] trait seam, its one classical
//! implementation, and the bounded step loop (DAT truncation +
//! Armijo backtracking line search).

use crate::vec;
use crate::{Cloth, ClothError, Params, Vec3};
use clothcontact::{Collider, dat_truncate_all};

/// Armijo sufficient-decrease constant.
const ARMIJO_C1: f64 = 1e-4;
/// Maximum backtracking halvings per iteration.
const LINE_SEARCH_BACKTRACKS_MAX: usize = 24;
/// Backtracking factor applied per halving.
const BACKTRACK_FACTOR: f64 = 0.5;

/// A proposer of position updates from the current gradient. This
/// is the seam a future learned proposer would occupy; the only
/// implementation in this crate is classical.
pub trait Proposer {
    /// Propose a displacement for every vertex (same length and
    /// order as `gradient`). Implementations must return finite
    /// values; the step loop enforces pinned vertices itself.
    fn propose(&self, cloth: &Cloth, params: &Params, gradient: &[Vec3]) -> Vec<Vec3>;
}

/// Classical gradient proposer: descent preconditioned by the
/// inverse inertia Hessian, `direction = -h^2 * M^-1 * gradient`.
/// The `h^2` factor is what makes the step exact for the pure
/// inertia term (whose Hessian is `M / h^2`): with `Psi = 0` one
/// iteration lands on the ballistic predictor. Pinned vertices
/// (inverse mass zero) propose exactly zero displacement.
#[derive(Debug, Clone, Copy, Default)]
pub struct GradientProposer;

impl Proposer for GradientProposer {
    fn propose(&self, cloth: &Cloth, params: &Params, gradient: &[Vec3]) -> Vec<Vec3> {
        let scale = -params.dt * params.dt;
        gradient
            .iter()
            .enumerate()
            .map(|(index, component)| vec::scale(*component, scale * cloth.inv_masses()[index]))
            .collect()
    }
}

/// Outcome of one [`Cloth::step`].
#[derive(Debug, Clone, PartialEq)]
pub struct StepReport {
    /// Minimiser iterations actually performed (accepted steps).
    pub iterations: usize,
    /// Incremental potential at the step's initial iterate `x^n`.
    pub energy_before: f64,
    /// Incremental potential at the committed positions.
    pub energy_after: f64,
    /// L2 norm of the constrained gradient at the final iterate.
    pub gradient_norm: f64,
    /// Whether DAT truncated any proposed displacement.
    pub dat_truncated: bool,
}

impl Cloth {
    /// Advance one implicit-Euler step of size `params.dt` with the
    /// classical [`GradientProposer`]. See
    /// [`Cloth::step_with_proposer`] for the full contract.
    ///
    /// # Errors
    /// Invalid parameters. On error the cloth state is unchanged.
    pub fn step(
        &mut self,
        params: &Params,
        colliders: &[Collider],
    ) -> Result<StepReport, ClothError> {
        self.step_with_proposer(params, colliders, &GradientProposer)
    }

    /// Advance one step minimising the incremental potential:
    /// predictor, then iterate { gradient, proposer direction,
    /// DAT truncation against `colliders` at margin
    /// `params.contact_thickness`, Armijo backtracking on the
    /// truncated direction } until the gradient tolerance is met
    /// or `params.iterations_max` iterations have run. Positions
    /// are then committed and velocities set to
    /// `(x_new - x_old) / h` (zero for pinned vertices).
    ///
    /// Every accepted iterate keeps each vertex at least the DAT
    /// margin from every collider, provided the step started
    /// outside that margin: DAT truncates the full proposed
    /// displacement first, and the line search only shortens it.
    ///
    /// With `iterations_max == 0` no iteration runs: positions are
    /// unchanged and velocities become zero. Bounded by
    /// construction in all cases.
    ///
    /// # Errors
    /// Invalid parameters. On error the cloth state is unchanged.
    pub fn step_with_proposer(
        &mut self,
        params: &Params,
        colliders: &[Collider],
        proposer: &dyn Proposer,
    ) -> Result<StepReport, ClothError> {
        params.validate()?;
        let old_positions = self.positions.clone();
        let predictor = self.predictor(params);
        let mut current = old_positions.clone();
        let mut eval = self.incremental_energy_gradient(&current, &predictor, params, colliders)?;
        let energy_before = eval.energy;
        let mut dat_truncated = false;
        let mut iterations = 0usize;
        for _ in 0..params.iterations_max {
            if gradient_norm(&eval.gradient) <= params.gradient_tolerance {
                break;
            }
            let Some(outcome) =
                self.try_iteration(&current, &predictor, &eval, params, colliders, proposer)
            else {
                break;
            };
            dat_truncated |= outcome.truncated;
            current = outcome.positions;
            eval = outcome.eval;
            iterations += 1;
        }
        let report = StepReport {
            iterations,
            energy_before,
            energy_after: eval.energy,
            gradient_norm: gradient_norm(&eval.gradient),
            dat_truncated,
        };
        self.commit(current, &old_positions, params.dt);
        Ok(report)
    }

    /// One minimiser iteration from `current`. Returns `None` when
    /// no acceptable descent step exists (non-descent direction or
    /// exhausted line search); the caller then stops, bounded.
    fn try_iteration(
        &self,
        current: &[Vec3],
        predictor: &[Vec3],
        eval: &crate::EnergyGradient,
        params: &Params,
        colliders: &[Collider],
        proposer: &dyn Proposer,
    ) -> Option<IterationOutcome> {
        let mut direction = proposer.propose(self, params, &eval.gradient);
        if direction.len() != current.len() {
            return None;
        }
        for (index, component) in direction.iter_mut().enumerate() {
            if self.pinned[index] || !vec::is_finite(*component) {
                *component = vec::ZERO;
            }
        }
        let alphas = truncate(current, &direction, colliders, params.contact_thickness);
        let truncated = alphas.iter().any(|alpha| *alpha < 1.0);
        let delta: Vec<Vec3> = direction
            .iter()
            .zip(alphas.iter())
            .map(|(component, alpha)| vec::scale(*component, *alpha))
            .collect();
        let slope: f64 = eval
            .gradient
            .iter()
            .zip(delta.iter())
            .map(|(gradient, step)| vec::dot(*gradient, *step))
            .sum();
        if !slope.is_finite() || slope >= 0.0 {
            return None;
        }
        self.line_search(
            current, predictor, eval, &delta, slope, params, colliders, truncated,
        )
    }

    /// Bounded Armijo backtracking along the (already truncated)
    /// direction `delta`.
    #[allow(clippy::too_many_arguments)]
    fn line_search(
        &self,
        current: &[Vec3],
        predictor: &[Vec3],
        eval: &crate::EnergyGradient,
        delta: &[Vec3],
        slope: f64,
        params: &Params,
        colliders: &[Collider],
        truncated: bool,
    ) -> Option<IterationOutcome> {
        let mut factor = 1.0f64;
        for _ in 0..LINE_SEARCH_BACKTRACKS_MAX {
            let candidate: Vec<Vec3> = current
                .iter()
                .zip(delta.iter())
                .map(|(position, step)| vec::add(*position, vec::scale(*step, factor)))
                .collect();
            let finite = candidate.iter().all(|position| vec::is_finite(*position));
            let candidate_eval = if finite {
                self.incremental_energy_gradient(&candidate, predictor, params, colliders)
                    .ok()
            } else {
                None
            };
            if let Some(candidate_eval) = candidate_eval {
                let bound = eval.energy + ARMIJO_C1 * factor * slope;
                if candidate_eval.energy <= bound {
                    return Some(IterationOutcome {
                        positions: candidate,
                        eval: candidate_eval,
                        truncated,
                    });
                }
            }
            factor *= BACKTRACK_FACTOR;
        }
        None
    }

    /// Commit externally computed step positions, recomputing
    /// velocities exactly as [`Cloth::step_with_proposer`]
    /// does. This is the seam an unrolled training loop (which
    /// mirrors the step loop to differentiate through it)
    /// advances the cloth through; the step loop itself does
    /// not use it.
    ///
    /// # Errors
    /// [`ClothError::LengthMismatch`] or
    /// [`ClothError::NonFinite`] on bad input; the cloth is
    /// unchanged.
    pub fn commit_step(&mut self, new_positions: Vec<Vec3>, dt: f64) -> Result<(), ClothError> {
        if new_positions.len() != self.positions.len() {
            return Err(ClothError::LengthMismatch {
                what: "commit positions",
                expected: self.positions.len(),
                actual: new_positions.len(),
            });
        }
        if let Some(index) = new_positions
            .iter()
            .position(|position| !vec::is_finite(*position))
        {
            return Err(ClothError::NonFinite {
                what: "commit positions",
                index,
            });
        }
        let old_positions = self.positions.clone();
        self.commit(new_positions, &old_positions, dt);
        Ok(())
    }

    /// Commit positions and recompute velocities. Pinned vertices
    /// keep their old position exactly and get zero velocity.
    fn commit(&mut self, new_positions: Vec<Vec3>, old_positions: &[Vec3], dt: f64) {
        let mut velocities = vec![vec::ZERO; new_positions.len()];
        let mut positions = new_positions;
        for index in 0..positions.len() {
            if self.pinned[index] {
                positions[index] = old_positions[index];
            } else {
                let delta = vec::sub(positions[index], old_positions[index]);
                velocities[index] = vec::scale(delta, 1.0 / dt);
            }
        }
        self.positions = positions;
        self.velocities = velocities;
    }
}

struct IterationOutcome {
    positions: Vec<Vec3>,
    eval: crate::EnergyGradient,
    truncated: bool,
}

/// DAT truncation of every vertex's displacement. Skipped (all
/// alphas 1) when there are no colliders or no vertices, so an
/// empty cloth never depends on the broad contact machinery.
fn truncate(positions: &[Vec3], deltas: &[Vec3], colliders: &[Collider], margin: f64) -> Vec<f64> {
    if colliders.is_empty() || positions.is_empty() {
        return vec![1.0; positions.len()];
    }
    dat_truncate_all(positions, deltas, colliders, margin)
}

/// L2 norm of the full gradient vector, fixed index order.
fn gradient_norm(gradient: &[Vec3]) -> f64 {
    gradient
        .iter()
        .map(|component| vec::dot(*component, *component))
        .sum::<f64>()
        .sqrt()
}
