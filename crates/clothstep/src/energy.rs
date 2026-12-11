//! Energy and analytic-gradient evaluation for every term of the
//! incremental potential, each exposed separately so tests and
//! tooling can inspect them in isolation.

use crate::mesh::UnitSpring;
use crate::vec;
use crate::{Cloth, ClothError, EnergyGradient, Params, Vec3};
use clothcontact::{Collider, point_triangle_closest, vertex_triangle_pairs};

/// Distance below which a direction (spring axis, contact normal)
/// is treated as undefined and its gradient contribution is zero.
const DIRECTION_EPS: f64 = 1e-12;

impl Cloth {
    /// Validate an evaluation point: exact vertex count, finite.
    fn check_point(&self, positions: &[Vec3]) -> Result<(), ClothError> {
        if positions.len() != self.positions.len() {
            return Err(ClothError::LengthMismatch {
                what: "evaluation positions",
                expected: self.positions.len(),
                actual: positions.len(),
            });
        }
        for (index, position) in positions.iter().enumerate() {
            if !vec::is_finite(*position) {
                return Err(ClothError::NonFinite {
                    what: "evaluation positions",
                    index,
                });
            }
        }
        Ok(())
    }

    fn fresh_gradient(&self) -> Vec<Vec3> {
        vec![vec::ZERO; self.positions.len()]
    }

    /// Membrane energy and gradient at `positions`, under the
    /// formulation stated in the crate docs.
    ///
    /// # Errors
    /// Invalid parameters or evaluation point.
    pub fn psi_membrane(
        &self,
        positions: &[Vec3],
        params: &Params,
    ) -> Result<EnergyGradient, ClothError> {
        params.validate()?;
        self.check_point(positions)?;
        let mut gradient = self.fresh_gradient();
        let mut energy = 0.0;
        for (index, triangle) in self.triangles.iter().enumerate() {
            energy += membrane_triangle(
                positions,
                triangle,
                &self.tri_rest[index],
                params.membrane_stiffness,
                &mut gradient,
            );
        }
        Ok(EnergyGradient { energy, gradient })
    }

    /// Bending energy and gradient: quadratic springs across
    /// interior edges between the two non-shared vertices (the
    /// discrete hinge approximation).
    ///
    /// # Errors
    /// Invalid parameters or evaluation point.
    pub fn psi_bending(
        &self,
        positions: &[Vec3],
        params: &Params,
    ) -> Result<EnergyGradient, ClothError> {
        params.validate()?;
        self.check_point(positions)?;
        let mut gradient = self.fresh_gradient();
        let mut energy = 0.0;
        for spring in &self.bending_springs {
            energy += spring_term(positions, spring, params.bending_stiffness, &mut gradient);
        }
        Ok(EnergyGradient { energy, gradient })
    }

    /// Stitch-spring energy and gradient. Each spring's own
    /// stiffness is scaled by `params.stitch_stiffness`.
    ///
    /// # Errors
    /// Invalid parameters or evaluation point.
    pub fn psi_stitches(
        &self,
        positions: &[Vec3],
        params: &Params,
    ) -> Result<EnergyGradient, ClothError> {
        params.validate()?;
        self.check_point(positions)?;
        let mut gradient = self.fresh_gradient();
        let mut energy = 0.0;
        for stitch in &self.stitches {
            let spring = UnitSpring {
                a: stitch.a,
                b: stitch.b,
                rest_length: stitch.rest_length,
            };
            energy += spring_term(
                positions,
                &spring,
                stitch.stiffness * params.stitch_stiffness,
                &mut gradient,
            );
        }
        Ok(EnergyGradient { energy, gradient })
    }

    /// Anchor-spring energy and gradient:
    /// `(k / 2) * ||x_vertex - target||^2` per anchor, with `k`
    /// scaled by `params.stitch_stiffness`.
    ///
    /// # Errors
    /// Invalid parameters or evaluation point.
    pub fn psi_anchors(
        &self,
        positions: &[Vec3],
        params: &Params,
    ) -> Result<EnergyGradient, ClothError> {
        params.validate()?;
        self.check_point(positions)?;
        let mut gradient = self.fresh_gradient();
        let mut energy = 0.0;
        for anchor in &self.anchors {
            let k = anchor.stiffness * params.stitch_stiffness;
            let delta = vec::sub(positions[anchor.vertex], anchor.target);
            energy += 0.5 * k * vec::dot(delta, delta);
            gradient[anchor.vertex] = vec::add(gradient[anchor.vertex], vec::scale(delta, k));
        }
        Ok(EnergyGradient { energy, gradient })
    }

    /// Contact penalty against analytic colliders:
    /// `(k_c / 2) * max(0, d_hat - d)^2` per vertex–collider pair,
    /// where `d` is the collider's signed distance.
    ///
    /// # Errors
    /// Invalid parameters or evaluation point.
    pub fn psi_contact_colliders(
        &self,
        positions: &[Vec3],
        params: &Params,
        colliders: &[Collider],
    ) -> Result<EnergyGradient, ClothError> {
        params.validate()?;
        self.check_point(positions)?;
        let mut gradient = self.fresh_gradient();
        let mut energy = 0.0;
        if params.contact_stiffness == 0.0 {
            return Ok(EnergyGradient { energy, gradient });
        }
        for (index, position) in positions.iter().enumerate() {
            for collider in colliders {
                let distance = collider.signed_distance(*position);
                if distance < params.contact_thickness {
                    let gap = params.contact_thickness - distance;
                    energy += 0.5 * params.contact_stiffness * gap * gap;
                    let normal = collider_normal(collider, *position);
                    let force = params.contact_stiffness * gap;
                    gradient[index] = vec::add(gradient[index], vec::scale(normal, -force));
                }
            }
        }
        Ok(EnergyGradient { energy, gradient })
    }

    /// Self-contact penalty: `(k_c / 2) * max(0, d_hat - d)^2` per
    /// vertex–triangle pair from `clothcontact`'s broad phase. The
    /// gradient on the triangle side is distributed through the
    /// barycentric weights of the closest point.
    ///
    /// # Errors
    /// Invalid parameters or evaluation point.
    pub fn psi_contact_self(
        &self,
        positions: &[Vec3],
        params: &Params,
    ) -> Result<EnergyGradient, ClothError> {
        params.validate()?;
        self.check_point(positions)?;
        let mut gradient = self.fresh_gradient();
        let mut energy = 0.0;
        if params.contact_stiffness == 0.0 || self.triangles.is_empty() {
            return Ok(EnergyGradient { energy, gradient });
        }
        let pairs = vertex_triangle_pairs(positions, &self.triangles, params.contact_thickness);
        for (vertex, triangle_index) in pairs {
            energy += self.self_contact_pair(
                positions,
                vertex,
                self.triangles[triangle_index],
                params,
                &mut gradient,
            );
        }
        Ok(EnergyGradient { energy, gradient })
    }

    fn self_contact_pair(
        &self,
        positions: &[Vec3],
        vertex: usize,
        triangle: [usize; 3],
        params: &Params,
        gradient: &mut [Vec3],
    ) -> f64 {
        let point = positions[vertex];
        let (closest, bary) = point_triangle_closest(
            point,
            positions[triangle[0]],
            positions[triangle[1]],
            positions[triangle[2]],
        );
        let delta = vec::sub(point, closest);
        let distance = vec::norm(delta);
        if distance >= params.contact_thickness || distance <= DIRECTION_EPS {
            // At distance zero the contact normal is undefined; the
            // documented subgradient contribution is zero.
            return 0.0;
        }
        let gap = params.contact_thickness - distance;
        let force = params.contact_stiffness * gap;
        let normal = vec::scale(delta, 1.0 / distance);
        gradient[vertex] = vec::add(gradient[vertex], vec::scale(normal, -force));
        for corner in 0..3 {
            let share = vec::scale(normal, force * bary[corner]);
            gradient[triangle[corner]] = vec::add(gradient[triangle[corner]], share);
        }
        0.5 * params.contact_stiffness * gap * gap
    }

    /// Total potential `Psi` (all terms, no inertia) and gradient.
    /// The gradient is the unconstrained sum; the constrained
    /// gradient used by the minimiser zeroes pinned vertices (see
    /// [`Cloth::incremental_energy_gradient`]).
    ///
    /// # Errors
    /// Invalid parameters or evaluation point.
    pub fn psi_total(
        &self,
        positions: &[Vec3],
        params: &Params,
        colliders: &[Collider],
    ) -> Result<EnergyGradient, ClothError> {
        let terms = [
            self.psi_membrane(positions, params)?,
            self.psi_bending(positions, params)?,
            self.psi_stitches(positions, params)?,
            self.psi_anchors(positions, params)?,
            self.psi_contact_colliders(positions, params, colliders)?,
            self.psi_contact_self(positions, params)?,
        ];
        Ok(sum_terms(terms, self.positions.len()))
    }

    /// The inertial predictor `x_tilde = x^n + h v^n + h^2 g`.
    /// Pinned vertices predict to their current position.
    pub fn predictor(&self, params: &Params) -> Vec<Vec3> {
        let h = params.dt;
        self.positions
            .iter()
            .enumerate()
            .map(|(index, position)| {
                if self.pinned[index] {
                    *position
                } else {
                    vec::add(
                        vec::add(*position, vec::scale(self.velocities[index], h)),
                        vec::scale(params.gravity, h * h),
                    )
                }
            })
            .collect()
    }

    /// Full incremental potential `E` and its constrained gradient
    /// (pinned components exactly zero) at `positions`, for the
    /// given `predictor`.
    ///
    /// # Errors
    /// Invalid parameters, evaluation point, or predictor.
    pub fn incremental_energy_gradient(
        &self,
        positions: &[Vec3],
        predictor: &[Vec3],
        params: &Params,
        colliders: &[Collider],
    ) -> Result<EnergyGradient, ClothError> {
        params.validate()?;
        self.check_point(positions)?;
        if predictor.len() != self.positions.len() {
            return Err(ClothError::LengthMismatch {
                what: "predictor",
                expected: self.positions.len(),
                actual: predictor.len(),
            });
        }
        let mut total = self.psi_total(positions, params, colliders)?;
        let inv_h2 = 1.0 / (params.dt * params.dt);
        for index in 0..self.positions.len() {
            if self.pinned[index] {
                total.gradient[index] = vec::ZERO;
                continue;
            }
            let delta = vec::sub(positions[index], predictor[index]);
            total.energy += 0.5 * self.masses[index] * inv_h2 * vec::dot(delta, delta);
            let pull = vec::scale(delta, self.masses[index] * inv_h2);
            total.gradient[index] = vec::add(total.gradient[index], pull);
        }
        Ok(total)
    }
}

fn sum_terms(terms: [EnergyGradient; 6], count: usize) -> EnergyGradient {
    let mut energy = 0.0;
    let mut gradient = vec![vec::ZERO; count];
    for term in terms {
        energy += term.energy;
        for index in 0..count {
            gradient[index] = vec::add(gradient[index], term.gradient[index]);
        }
    }
    EnergyGradient { energy, gradient }
}

/// One membrane triangle's energy; accumulates its gradient.
/// Gradient derivation: with `Gu = dPsi/dFu`, `Gv = dPsi/dFv`,
/// `grad_Ds_i = sum_j G_j * DmInv[i][j]`, and the `Ds` columns are
/// the edge vectors `x1 - x0`, `x2 - x0`.
fn membrane_triangle(
    positions: &[Vec3],
    triangle: &[usize; 3],
    rest: &crate::mesh::TriRest,
    stiffness: f64,
    gradient: &mut [Vec3],
) -> f64 {
    let d1 = vec::sub(positions[triangle[1]], positions[triangle[0]]);
    let d2 = vec::sub(positions[triangle[2]], positions[triangle[0]]);
    let inv = rest.dm_inv;
    let fu = vec::add(vec::scale(d1, inv[0][0]), vec::scale(d2, inv[1][0]));
    let fv = vec::add(vec::scale(d1, inv[0][1]), vec::scale(d2, inv[1][1]));
    let weight = 0.5 * stiffness * rest.area;
    let (energy_density, gu, gv) = strain_density(fu, fv);
    let g_d1 = vec::add(vec::scale(gu, inv[0][0]), vec::scale(gv, inv[0][1]));
    let g_d2 = vec::add(vec::scale(gu, inv[1][0]), vec::scale(gv, inv[1][1]));
    gradient[triangle[1]] = vec::add(gradient[triangle[1]], vec::scale(g_d1, weight));
    gradient[triangle[2]] = vec::add(gradient[triangle[2]], vec::scale(g_d2, weight));
    let g0 = vec::scale(vec::add(g_d1, g_d2), -weight);
    gradient[triangle[0]] = vec::add(gradient[triangle[0]], g0);
    weight * energy_density
}

/// The strain density `(||Fu||-1)^2 + (||Fv||-1)^2 + (Fu.Fv)^2`
/// and its gradients with respect to `Fu` and `Fv` (without the
/// `k_m * A / 2` weight, which the caller applies).
fn strain_density(fu: Vec3, fv: Vec3) -> (f64, Vec3, Vec3) {
    let len_u = vec::norm(fu);
    let len_v = vec::norm(fv);
    let shear = vec::dot(fu, fv);
    let energy = (len_u - 1.0).powi(2) + (len_v - 1.0).powi(2) + shear * shear;
    let mut gu = vec::scale(fv, 2.0 * shear);
    let mut gv = vec::scale(fu, 2.0 * shear);
    if len_u > DIRECTION_EPS {
        let stretch = vec::scale(fu, 2.0 * (len_u - 1.0) / len_u);
        gu = vec::add(gu, stretch);
    }
    if len_v > DIRECTION_EPS {
        let stretch = vec::scale(fv, 2.0 * (len_v - 1.0) / len_v);
        gv = vec::add(gv, stretch);
    }
    (energy, gu, gv)
}

/// One quadratic spring's energy; accumulates its gradient.
/// At zero current length the axis is undefined: the energy is
/// still counted and the gradient contribution is zero.
fn spring_term(
    positions: &[Vec3],
    spring: &UnitSpring,
    stiffness: f64,
    gradient: &mut [Vec3],
) -> f64 {
    let delta = vec::sub(positions[spring.a], positions[spring.b]);
    let length = vec::norm(delta);
    let extension = length - spring.rest_length;
    let energy = 0.5 * stiffness * extension * extension;
    if length > DIRECTION_EPS && stiffness != 0.0 {
        let axis = vec::scale(delta, 1.0 / length);
        let force = vec::scale(axis, stiffness * extension);
        gradient[spring.a] = vec::add(gradient[spring.a], force);
        gradient[spring.b] = vec::sub(gradient[spring.b], force);
    }
    energy
}

/// Outward unit gradient of a collider's signed distance at
/// `point`, derived from the collider's analytic shape.
fn collider_normal(collider: &Collider, point: Vec3) -> Vec3 {
    match collider {
        Collider::Plane { normal, .. } => vec::unit_or(*normal, vec::ZERO),
        Collider::Sphere { center, .. } => vec::unit_or(vec::sub(point, *center), [1.0, 0.0, 0.0]),
        Collider::Capsule { a, b, .. } => {
            let axis = vec::sub(*b, *a);
            let length2 = vec::dot(axis, axis);
            let t = if length2 > DIRECTION_EPS {
                (vec::dot(vec::sub(point, *a), axis) / length2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let on_segment = vec::add(*a, vec::scale(axis, t));
            vec::unit_or(vec::sub(point, on_segment), [1.0, 0.0, 0.0])
        }
    }
}
