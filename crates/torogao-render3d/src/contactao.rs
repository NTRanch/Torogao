//! Contact ambient occlusion by ray query (Vulkan
//! Video/RT review item B1, ADAPT verdict, trial first):
//! short hemisphere rays from each character vertex
//! against the scene's actual posed geometry, darkening
//! the ambient (world) term where geometry grounds the
//! surface — feet at the floor, creases, crevices — and
//! leaving open space untouched.
//!
//! Shape, following the crate's standing split (skin V3,
//! fluids V4): this module is API-agnostic and holds the
//! artefact of record — the parameter block as data, the
//! deterministic ray direction table, and a CPU reference
//! integrator over a plain triangle soup. The Vulkan
//! backend mirrors the same estimator with hardware ray
//! queries (`shaders/contact_ao.comp`) against a
//! BLAS/TLAS built from the same triangles; the trial
//! gate compares the two per sample point under a bar
//! stated in the trial record before the run (one ray's
//! weight plus float slack — traversal at grazing angles
//! is the only sanctioned divergence).
//!
//! What the estimator computes is **occlusion** in
//! 0..=1: the fraction of the cosine-weighted hemisphere
//! ray set, cast from the surface point offset along its
//! normal by `bias_m`, that hits any scene triangle
//! within `radius_m`. The shading side turns occlusion
//! into a factor at shade time —
//! `1 - strength * occlusion` — so `strength` stays a
//! live uniform and a baked occlusion asset (B3) does
//! not freeze it.
//!
//! Neutral identity: at the default block (disabled)
//! the frame path runs no AO work at all and the shader
//! multiplies the ambient term by exactly 1.0, so the
//! frame is bit-identical to the pre-extension render
//! (the V1/V2 property, gated the same way).
//!
//! Determinism: the direction table is generated from
//! the ray count by fixed f64 arithmetic — no RNG, no
//! wall clock. On one GPU + driver the GPU pass is
//! twin-run hash-stable (gated). Cross-GPU traversal
//! order is implementation-defined, so cross-adapter
//! occlusion may differ on borderline rays; hashes are
//! compared per adapter, never across (the review's
//! named risk, recorded in the trial record).
//!
//! Named limits of this rung:
//! - Receivers are character-mesh vertices only. Set
//!   pieces occlude but do not receive (their reception
//!   is a follow-on, not silently absent — it is named
//!   here).
//! - The per-frame acceleration structure is rebuilt
//!   from the posed positions every AO frame (trial
//!   scale). A refit/incremental path is later work.
//! - The Toy piece is excluded from the occluder set:
//!   its model matrix is per-frame draw data and this
//!   rung does not chase it.
//! - Occlusion is per-vertex and interpolated; texel-
//!   density crevice detail below vertex density is
//!   out of reach by construction.

use serde::{Deserialize, Serialize};

use crate::error::RenderError;

/// One world-space triangle: three corner positions.
pub type Triangle = [[f32; 3]; 3];

/// Ray-set sizes the direction table supports. The set
/// is data in the parameter block; these are its legal
/// values (bounded work: the GPU pass casts at most
/// `MAX_RAYS` rays per point).
pub const RAY_COUNT_CHOICES: [u32; 4] = [8, 16, 32, 64];
/// Largest legal ray count (the GPU loop bound).
pub const MAX_RAYS: u32 = 64;
/// Standalone-pass input bounds (the trial/control and
/// bake entry points refuse larger soups by name
/// rather than allocating without limit).
pub const MAX_TRIANGLES: usize = 4_000_000;
/// Standalone-pass sample-point bound.
pub const MAX_POINTS: usize = 1_000_000;

/// The contact-AO parameter block (document format
/// `render3d-contact-ao/1` when serialized). Every
/// field is named, typed and ranged here; the same
/// struct is the hand surface (JSON at the bins) and
/// the code surface (the packet field).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AoSettings {
    /// Master switch. A scene that authors no AO block
    /// renders exactly as before the extension.
    pub enabled: bool,
    /// Ambient occlusion strength, 0..=1: the shade-
    /// time factor is `1 - strength * occlusion`.
    pub strength: f32,
    /// Ray length / grounding radius in metres,
    /// 0.02..=2.0. Occlusion is only ever gathered
    /// inside this radius — a floating object farther
    /// than this from any occluder gains nothing.
    pub radius_m: f32,
    /// Origin offset along the surface normal in
    /// metres, 0.0005..=0.05: lifts the ray origin off
    /// the surface so a point does not occlude itself
    /// on its own triangle.
    pub bias_m: f32,
    /// Hemisphere ray count: one of
    /// [`RAY_COUNT_CHOICES`].
    pub ray_count: u32,
}

impl Default for AoSettings {
    fn default() -> Self {
        AoSettings {
            enabled: false,
            strength: 1.0,
            radius_m: 0.35,
            bias_m: 0.005,
            ray_count: 32,
        }
    }
}

impl AoSettings {
    /// Range checks: every value lands in a shader or
    /// a ray length, so an out-of-range setting is a
    /// typed error here, never a silent visual
    /// corruption (the ToonSettings rule).
    pub fn validate(&self) -> Result<(), RenderError> {
        let bad =
            |what: &str| RenderError::Document(format!("contact-ao setting {what} out of range"));
        if !(0.0..=1.0).contains(&self.strength) {
            return Err(bad("strength"));
        }
        if !(0.02..=2.0).contains(&self.radius_m) {
            return Err(bad("radius_m"));
        }
        if !(0.0005..=0.05).contains(&self.bias_m) {
            return Err(bad("bias_m"));
        }
        if !RAY_COUNT_CHOICES.contains(&self.ray_count) {
            return Err(bad("ray_count"));
        }
        Ok(())
    }

    /// The uniform-block row appended to the character
    /// shader's block (identically in `backend::vulkan`
    /// and `shaders/character.frag`): x = enabled
    /// (0/1), y = strength, z = radius_m, w = bias_m.
    /// The fragment side reads x/y only; z/w ride along
    /// so a debug surface can show the full block from
    /// the one table.
    pub fn uniforms(&self) -> [f32; 4] {
        [
            if self.enabled { 1.0 } else { 0.0 },
            self.strength,
            self.radius_m,
            self.bias_m,
        ]
    }
}

/// The deterministic hemisphere direction table for a
/// ray count: cosine-weighted Fibonacci directions in
/// tangent space (z = the surface normal). Generated
/// by fixed f64 arithmetic; the GPU pass consumes this
/// exact table as a buffer, so both integrators cast
/// the same rays — the table is data, not a second
/// implementation.
pub fn direction_table(ray_count: u32) -> Vec<[f32; 4]> {
    assert!(
        RAY_COUNT_CHOICES.contains(&ray_count),
        "direction table requested for an unlisted ray count {ray_count}"
    );
    let n = f64::from(ray_count);
    let golden_angle = 2.399_963_229_728_653_f64;
    (0..ray_count)
        .map(|i| {
            let u = (f64::from(i) + 0.5) / n;
            // Cosine-weighted: z^2 uniform in (0, 1).
            let z = (1.0 - u).sqrt();
            let r = u.sqrt();
            let phi = golden_angle * f64::from(i);
            [
                (r * phi.cos()) as f32,
                (r * phi.sin()) as f32,
                z as f32,
                0.0,
            ]
        })
        .collect()
}

// -- f64 vector helpers for the CPU reference. The
// reference integrates in f64 so its hit/miss calls
// are the precise ones; the GPU mirror works in f32
// and the trial bar absorbs the borderline rays.

type V = [f64; 3];

fn v3(p: [f32; 3]) -> V {
    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalized(a: V) -> V {
    let len = dot(a, a).sqrt();
    assert!(len > 1e-12, "degenerate vector in AO reference");
    [a[0] / len, a[1] / len, a[2] / len]
}

/// The deterministic tangent frame for a normal:
/// helper axis (0,0,1) unless the normal is near it,
/// then (1,0,0). `contact_ao.comp` builds the same
/// frame from the same rule.
fn tangent_frame(n: V) -> (V, V) {
    let helper: V = if n[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let t = normalized(cross(helper, n));
    let b = cross(n, t);
    (t, b)
}

/// Möller–Trumbore, no culling (both faces occlude —
/// the GPU pass disables facing culling identically):
/// true when the ray hits the triangle with
/// `1e-9 < t <= t_max`.
fn ray_hits_triangle(origin: V, dir: V, tri: &Triangle, t_max: f64) -> bool {
    let a = v3(tri[0]);
    let e1 = sub(v3(tri[1]), a);
    let e2 = sub(v3(tri[2]), a);
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1.0 / det;
    let s = sub(origin, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = dot(e2, q) * inv;
    t > 1e-9 && t <= t_max
}

/// CPU reference occlusion for one surface point: the
/// fraction of the direction table's rays, cast from
/// `point + normal * bias_m`, that hit any triangle
/// within `radius_m`. This is the artefact of record
/// the GPU pass is gated against.
pub fn occlusion_cpu(
    triangles: &[Triangle],
    point: [f32; 3],
    normal: [f32; 3],
    settings: &AoSettings,
) -> f32 {
    let n = normalized(v3(normal));
    let (t, b) = tangent_frame(n);
    let p = v3(point);
    let origin = [
        p[0] + n[0] * f64::from(settings.bias_m),
        p[1] + n[1] * f64::from(settings.bias_m),
        p[2] + n[2] * f64::from(settings.bias_m),
    ];
    let t_max = f64::from(settings.radius_m);
    let dirs = direction_table(settings.ray_count);
    let mut hits = 0_u32;
    for d in &dirs {
        let local = [f64::from(d[0]), f64::from(d[1]), f64::from(d[2])];
        let dir = [
            t[0] * local[0] + b[0] * local[1] + n[0] * local[2],
            t[1] * local[0] + b[1] * local[1] + n[1] * local[2],
            t[2] * local[0] + b[2] * local[1] + n[2] * local[2],
        ];
        if triangles.iter().any(|tri| ray_hits_triangle(origin, dir, tri, t_max)) {
            hits += 1;
        }
    }
    hits as f32 / settings.ray_count as f32
}

/// Occlusion for a batch of (point, normal) samples,
/// with the standalone-pass input bounds enforced.
pub fn occlusion_cpu_batch(
    triangles: &[Triangle],
    points: &[([f32; 3], [f32; 3])],
    settings: &AoSettings,
) -> Result<Vec<f32>, RenderError> {
    settings.validate()?;
    if triangles.len() > MAX_TRIANGLES {
        return Err(RenderError::Document(format!(
            "contact-ao triangle count {} over the {MAX_TRIANGLES} bound",
            triangles.len()
        )));
    }
    if points.len() > MAX_POINTS {
        return Err(RenderError::Document(format!(
            "contact-ao point count {} over the {MAX_POINTS} bound",
            points.len()
        )));
    }
    Ok(points
        .iter()
        .map(|(p, n)| occlusion_cpu(triangles, *p, *n, settings))
        .collect())
}

/// Summary statistics over an occlusion field (the
/// census the trial and bake records quote).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AoCensus {
    /// Sample count.
    pub points: usize,
    /// Mean occlusion.
    pub mean: f32,
    /// Largest occlusion seen.
    pub max: f32,
    /// Samples with any occlusion at all (> 0).
    pub occluded: usize,
}

/// Census an occlusion field.
pub fn census(occlusion: &[f32]) -> AoCensus {
    let mut sum = 0.0_f64;
    let mut max = 0.0_f32;
    let mut occluded = 0_usize;
    for &o in occlusion {
        sum += f64::from(o);
        if o > max {
            max = o;
        }
        if o > 0.0 {
            occluded += 1;
        }
    }
    AoCensus {
        points: occlusion.len(),
        mean: if occlusion.is_empty() {
            0.0
        } else {
            (sum / occlusion.len() as f64) as f32
        },
        max,
        occluded,
    }
}

// -- Control scenes: the planted geometry the unit
// tests and the GPU trial both judge. One ground
// plane, one grounded box, one floating box, far
// enough apart that neither box occludes the other.

/// Two triangles forming a horizontal plane of the
/// given half-extent at height `y`.
pub fn plane_triangles(half: f32, y: f32) -> Vec<Triangle> {
    vec![
        [[-half, y, -half], [half, y, -half], [half, y, half]],
        [[-half, y, -half], [half, y, half], [-half, y, half]],
    ]
}

/// The 12 triangles of an axis-aligned box.
pub fn box_triangles(centre: [f32; 3], half: [f32; 3]) -> Vec<Triangle> {
    let (cx, cy, cz) = (centre[0], centre[1], centre[2]);
    let (hx, hy, hz) = (half[0], half[1], half[2]);
    let c = [
        [cx - hx, cy - hy, cz - hz],
        [cx + hx, cy - hy, cz - hz],
        [cx + hx, cy - hy, cz + hz],
        [cx - hx, cy - hy, cz + hz],
        [cx - hx, cy + hy, cz - hz],
        [cx + hx, cy + hy, cz - hz],
        [cx + hx, cy + hy, cz + hz],
        [cx - hx, cy + hy, cz + hz],
    ];
    let quad = |a: usize, b: usize, cc: usize, d: usize| -> [Triangle; 2] {
        [[c[a], c[b], c[cc]], [c[a], c[cc], c[d]]]
    };
    let mut out = Vec::with_capacity(12);
    out.extend(quad(0, 1, 2, 3)); // bottom
    out.extend(quad(4, 7, 6, 5)); // top
    out.extend(quad(0, 4, 5, 1)); // back
    out.extend(quad(1, 5, 6, 2)); // right
    out.extend(quad(2, 6, 7, 3)); // front
    out.extend(quad(3, 7, 4, 0)); // left
    out
}

/// One planted sample: a surface point, its normal,
/// and the occlusion class the scene guarantees.
#[derive(Debug, Clone, Copy)]
pub struct ControlPoint {
    /// Stable name (records quote it).
    pub name: &'static str,
    /// Surface point.
    pub point: [f32; 3],
    /// Surface normal (unit).
    pub normal: [f32; 3],
    /// Expected occlusion class: `Some(0.0)` = exactly
    /// zero, `Some(1.0)` = exactly full, `None` =
    /// strictly partial (0, 1).
    pub expect: Option<f32>,
}

/// The planted control scene: ground plane (half 2 m
/// at y = 0), a box resting 1 cm above it (bottom at
/// y = 0.01, top at y = 0.51), and the same box
/// floating with its bottom at y = 1.0. Sample points
/// sit on real surfaces of the scene.
pub fn control_scene() -> (Vec<Triangle>, Vec<ControlPoint>) {
    let mut triangles = plane_triangles(2.0, 0.0);
    triangles.extend(box_triangles([0.0, 0.26, 0.0], [0.25, 0.25, 0.25]));
    triangles.extend(box_triangles([1.2, 1.25, 0.0], [0.25, 0.25, 0.25]));
    let points = vec![
        ControlPoint {
            name: "grounded underside",
            point: [0.0, 0.01, 0.0],
            normal: [0.0, -1.0, 0.0],
            expect: Some(1.0),
        },
        ControlPoint {
            name: "floating underside",
            point: [1.2, 1.0, 0.0],
            normal: [0.0, -1.0, 0.0],
            expect: Some(0.0),
        },
        ControlPoint {
            name: "grounded top",
            point: [0.0, 0.51, 0.0],
            normal: [0.0, 1.0, 0.0],
            expect: Some(0.0),
        },
        ControlPoint {
            name: "open point above plane",
            point: [-1.2, 0.5, 0.0],
            normal: [0.0, 1.0, 0.0],
            expect: Some(0.0),
        },
        ControlPoint {
            name: "grounded side near floor",
            point: [0.25, 0.06, 0.0],
            normal: [1.0, 0.0, 0.0],
            expect: None,
        },
    ];
    (triangles, points)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> AoSettings {
        AoSettings {
            enabled: true,
            ..AoSettings::default()
        }
    }

    #[test]
    fn validation_refuses_out_of_range() {
        let mut s = settings();
        s.strength = 1.5;
        assert!(s.validate().is_err());
        s = settings();
        s.radius_m = 0.001;
        assert!(s.validate().is_err());
        s = settings();
        s.bias_m = 0.5;
        assert!(s.validate().is_err());
        s = settings();
        s.ray_count = 24;
        assert!(s.validate().is_err());
        assert!(settings().validate().is_ok());
        assert!(AoSettings::default().validate().is_ok());
    }

    #[test]
    fn direction_table_is_unit_and_deterministic() {
        for &n in &RAY_COUNT_CHOICES {
            let a = direction_table(n);
            let b = direction_table(n);
            assert_eq!(a, b);
            assert_eq!(a.len(), n as usize);
            for d in &a {
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                assert!((len - 1.0).abs() < 1e-6, "dir {d:?} len {len}");
                assert!(d[2] > 0.0, "hemisphere dir {d:?} must face +z");
            }
        }
    }

    #[test]
    fn control_scene_cpu_expectations() {
        let (triangles, points) = control_scene();
        let s = settings();
        for cp in &points {
            let occ = occlusion_cpu(&triangles, cp.point, cp.normal, &s);
            match cp.expect {
                Some(0.0) => assert_eq!(occ, 0.0, "{} must be unoccluded", cp.name),
                Some(1.0) => assert_eq!(occ, 1.0, "{} must be fully occluded", cp.name),
                _ => assert!(
                    occ > 0.05 && occ < 0.95,
                    "{} must be partial, got {occ}",
                    cp.name
                ),
            }
        }
    }

    #[test]
    fn radius_bounds_the_effect() {
        // The floating underside at 1.0 m from the
        // plane: a radius past 1.0 m must start to see
        // the plane; the default 0.35 m must not.
        let (triangles, points) = control_scene();
        let floating = points[1];
        let mut wide = settings();
        wide.radius_m = 1.5;
        let occ_wide = occlusion_cpu(&triangles, floating.point, floating.normal, &wide);
        assert!(occ_wide > 0.0, "wide radius must reach the plane");
        let occ_default = occlusion_cpu(
            &triangles,
            floating.point,
            floating.normal,
            &settings(),
        );
        assert_eq!(occ_default, 0.0);
    }

    #[test]
    fn batch_bounds_are_refused() {
        let s = settings();
        let too_many = vec![([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]); MAX_POINTS + 1];
        assert!(occlusion_cpu_batch(&[], &too_many, &s).is_err());
    }

    #[test]
    fn census_reports_the_field() {
        let c = census(&[0.0, 0.5, 1.0, 0.0]);
        assert_eq!(c.points, 4);
        assert_eq!(c.occluded, 2);
        assert_eq!(c.max, 1.0);
        assert!((c.mean - 0.375).abs() < 1e-6);
    }
}
