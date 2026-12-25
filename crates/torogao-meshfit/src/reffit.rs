//! Reference-fit instrument: forward + reverse surface-gap
//! measurement for fitting a foundry character to a reference
//! mesh or drawing set.
//!
//! The instrument is deliberately two-directional. The forward
//! gap (fit surface -> reference surface) alone can look clean
//! while the fit silently omits reference surface; the reverse
//! gap (reference -> fit) is what catches the omission. Both
//! directions report p95 / max / RMS with their sample counts,
//! and every report carries the unsigned-distance caveat as a
//! field of the result type itself — not as documentation a
//! caller can skip — because an unsigned distance measures
//! surface proximity only: it cannot prove point correspondence
//! or likeness, and a low gap is necessary, not sufficient.
//!
//! Section-profile helpers reproduce the two keeper-blocking
//! section reads of record (bust centre dip, neck radius step)
//! from plain radius / front-profile slices, so a section verdict
//! is a number this instrument produced, not an eyeball.
//!
//! Pure functions of decoded geometry: deterministic, GPU-free,
//! bounded (surface sizes are refused above a fixed cap rather
//! than allowed to run unbounded).

use serde::Serialize;

use crate::error::{MeshfitError, Result};

/// Hard cap on vertices per surface. The gap computation is a
/// bounded brute-force pass; anything larger is refused by name
/// instead of running an unbounded quadratic scan.
pub const MAX_SURFACE_VERTS: usize = 262_144;

/// Hard cap on triangles per surface (see [`MAX_SURFACE_VERTS`]).
pub const MAX_SURFACE_TRIS: usize = 524_288;

/// The unsigned-distance caveat, carried verbatim in every
/// [`ReferenceFitReport`]. Stated in the result type by design:
/// a consumer serialising or displaying a report cannot drop it
/// without dropping the report.
pub const UNSIGNED_DISTANCE_CAVEAT: &str = "Unsigned distances measure surface proximity only. They cannot prove point correspondence or likeness, and they are sensitive to sampling density: a denser surface reads lower gaps for the same form. A low gap is necessary, not sufficient, for a fit.";

/// One surface under measurement: positions plus a triangle
/// index list (three indices per triangle).
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    /// Vertex positions, in metres at character scale.
    pub positions: Vec<[f32; 3]>,
    /// Triangle indices into `positions`.
    pub indices: Vec<u32>,
}

impl Surface {
    /// Validate the surface against the bounded-work caps.
    fn validate(&self) -> Result<()> {
        if self.positions.len() > MAX_SURFACE_VERTS {
            return Err(MeshfitError::RefFitRefused {
                detail: format!(
                    "reference-fit surface has {} vertices, above the {} cap",
                    self.positions.len(),
                    MAX_SURFACE_VERTS
                ),
            });
        }
        if self.indices.len() % 3 != 0 || self.indices.len() / 3 > MAX_SURFACE_TRIS {
            return Err(MeshfitError::RefFitRefused {
                detail: format!(
                    "reference-fit surface has {} indices, not a bounded triangle list",
                    self.indices.len()
                ),
            });
        }
        for &index in &self.indices {
            if index as usize >= self.positions.len() {
                return Err(MeshfitError::RefFitRefused {
                    detail: format!(
                        "reference-fit surface index {index} out of range ({} vertices)",
                        self.positions.len()
                    ),
                });
            }
        }
        Ok(())
    }

    fn triangles(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        self.indices.chunks_exact(3).map(|tri| {
            [
                self.positions[tri[0] as usize],
                self.positions[tri[1] as usize],
                self.positions[tri[2] as usize],
            ]
        })
    }
}

/// Gap statistics for one direction of the measurement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GapStats {
    /// Vertices sampled on the source surface.
    pub samples: usize,
    /// Mean unsigned distance, metres.
    pub mean_m: f32,
    /// Root-mean-square unsigned distance, metres.
    pub rms_m: f32,
    /// 95th-percentile unsigned distance, metres.
    pub p95_m: f32,
    /// Maximum unsigned distance, metres.
    pub max_m: f32,
}

/// The full two-direction reference-fit report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReferenceFitReport {
    /// Fit surface -> reference surface.
    pub forward: GapStats,
    /// Reference surface -> fit surface.
    pub reverse: GapStats,
    /// Fit vertex count / reference vertex count. Values far
    /// from 1.0 mean the two directions were sampled at very
    /// different densities; read the gaps with the caveat.
    pub sample_density_ratio: f32,
    /// The unsigned-distance caveat, in the schema (see
    /// [`UNSIGNED_DISTANCE_CAVEAT`]).
    pub unsigned_distance_caveat: &'static str,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}


/// Closest point on triangle `tri` to `p` (Ericson, Real-Time
/// Collision Detection §5.1.5 region tests).
fn closest_point_on_triangle(p: [f32; 3], tri: [[f32; 3]; 3]) -> [f32; 3] {
    let [a, b, c] = tri;
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [
            a[0] + v * ab[0],
            a[1] + v * ab[1],
            a[2] + v * ab[2],
        ];
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [
            a[0] + w * ac[0],
            a[1] + w * ac[1],
            a[2] + w * ac[2],
        ];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        return [
            b[0] + w * bc[0],
            b[1] + w * bc[1],
            b[2] + w * bc[2],
        ];
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ]
}

fn point_surface_distance(p: [f32; 3], surface: &Surface) -> f32 {
    let mut best = f32::INFINITY;
    for tri in surface.triangles() {
        let closest = closest_point_on_triangle(p, tri);
        let d = dot(sub(p, closest), sub(p, closest)).sqrt();
        if d < best {
            best = d;
        }
    }
    best
}

fn gap_stats(source: &Surface, target: &Surface) -> GapStats {
    let mut distances: Vec<f32> = Vec::with_capacity(source.positions.len());
    for &p in &source.positions {
        distances.push(point_surface_distance(p, target));
    }
    let samples = distances.len();
    if samples == 0 {
        return GapStats {
            samples: 0,
            mean_m: 0.0,
            rms_m: 0.0,
            p95_m: 0.0,
            max_m: 0.0,
        };
    }
    let sum: f32 = distances.iter().sum();
    let sq_sum: f32 = distances.iter().map(|d| d * d).sum();
    let mut sorted = distances;
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95_index = ((samples as f32 * 0.95).ceil() as usize).clamp(1, samples) - 1;
    GapStats {
        samples,
        mean_m: sum / samples as f32,
        rms_m: (sq_sum / samples as f32).sqrt(),
        p95_m: sorted[p95_index],
        max_m: sorted[samples - 1],
    }
}

/// Measure `fit` against `reference` in both directions.
pub fn measure_reference_fit(fit: &Surface, reference: &Surface) -> Result<ReferenceFitReport> {
    fit.validate()?;
    reference.validate()?;
    if fit.positions.is_empty() || reference.positions.is_empty() {
        return Err(MeshfitError::RefFitRefused {
            detail: "reference-fit measurement needs two non-empty surfaces".to_string(),
        });
    }
    if fit.indices.is_empty() || reference.indices.is_empty() {
        return Err(MeshfitError::RefFitRefused {
            detail: "reference-fit measurement needs triangulated surfaces".to_string(),
        });
    }
    Ok(ReferenceFitReport {
        forward: gap_stats(fit, reference),
        reverse: gap_stats(reference, fit),
        sample_density_ratio: fit.positions.len() as f32 / reference.positions.len() as f32,
        unsigned_distance_caveat: UNSIGNED_DISTANCE_CAVEAT,
    })
}

/// Bust centre-dip read from a front-surface profile across the
/// chest at apex height: the dip is how far the sternum (centre
/// third's minimum) sits behind the weaker of the two lobe peaks
/// (left / right third maxima), clamped at zero for a single
/// mound. Returned as an absolute dip and as a fraction of the
/// chest depth — the fraction is the comparable number.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CentreDip {
    /// Centre dip, in the profile's own units.
    pub dip: f32,
    /// Dip as a fraction of chest depth (0.0–1.0).
    pub dip_frac_of_depth: f32,
}

/// Compute the centre dip for `front_profile` (front-surface
/// offsets across the chest, ordered left to right) against the
/// measured `chest_depth` in the same units.
pub fn centre_dip(front_profile: &[f32], chest_depth: f32) -> Result<CentreDip> {
    if front_profile.len() < 3 || chest_depth <= 0.0 {
        return Err(MeshfitError::RefFitRefused {
            detail: "centre dip needs a profile of 3+ bins and a positive chest depth"
                .to_string(),
        });
    }
    let third = front_profile.len() / 3;
    let peak = |slice: &[f32]| slice.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let left_peak = peak(&front_profile[..third]);
    let right_peak = peak(&front_profile[front_profile.len() - third..]);
    let sternum = front_profile[third..front_profile.len() - third]
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);
    let dip = (left_peak.min(right_peak) - sternum).max(0.0);
    Ok(CentreDip {
        dip,
        dip_frac_of_depth: dip / chest_depth,
    })
}

/// Neck radius-step read from a radius profile (radii ordered
/// along the neck band): the largest adjacent step, absolute and
/// as a fraction of the mean radius. A stepped silhouette at
/// ring spacing reads as folds under raking light; the relative
/// step is the comparable number.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RadiusStep {
    /// Largest adjacent radius step, in the profile's units.
    pub max_step: f32,
    /// Largest step as a fraction of the mean radius.
    pub max_step_frac_of_mean: f32,
}

/// Compute the radius-step read for `radii`.
pub fn max_radius_step(radii: &[f32]) -> Result<RadiusStep> {
    if radii.len() < 2 {
        return Err(MeshfitError::RefFitRefused {
            detail: "radius step needs a profile of 2+ radii".to_string(),
        });
    }
    let mean = radii.iter().sum::<f32>() / radii.len() as f32;
    if mean <= 0.0 {
        return Err(MeshfitError::RefFitRefused {
            detail: "radius step needs a positive mean radius".to_string(),
        });
    }
    let max_step = radii
        .windows(2)
        .map(|pair| (pair[0] - pair[1]).abs())
        .fold(0.0_f32, f32::max);
    Ok(RadiusStep {
        max_step,
        max_step_frac_of_mean: max_step / mean,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed unit cube surface centred on the origin.
    fn cube(half: f32, offset: [f32; 3]) -> Surface {
        let c = |x: f32, y: f32, z: f32| [x + offset[0], y + offset[1], z + offset[2]];
        let positions = vec![
            c(-half, -half, -half),
            c(half, -half, -half),
            c(half, half, -half),
            c(-half, half, -half),
            c(-half, -half, half),
            c(half, -half, half),
            c(half, half, half),
            c(-half, half, half),
        ];
        let indices = vec![
            0, 1, 2, 0, 2, 3, // back
            4, 6, 5, 4, 7, 6, // front
            0, 4, 5, 0, 5, 1, // bottom
            3, 2, 6, 3, 6, 7, // top
            0, 3, 7, 0, 7, 4, // left
            1, 5, 6, 1, 6, 2, // right
        ];
        Surface { positions, indices }
    }

    #[test]
    fn perfect_fit_reads_zero_both_directions() {
        let surface = cube(0.5, [0.0, 0.0, 0.0]);
        let report = measure_reference_fit(&surface, &surface).expect("measure");
        assert_eq!(report.forward.samples, 8);
        assert_eq!(report.reverse.samples, 8);
        assert!(report.forward.max_m < 1e-6, "forward max {}", report.forward.max_m);
        assert!(report.reverse.max_m < 1e-6, "reverse max {}", report.reverse.max_m);
        assert!(report.forward.rms_m < 1e-6);
        assert!((report.sample_density_ratio - 1.0).abs() < 1e-6);
    }

    #[test]
    fn planted_offset_reads_at_the_planted_distance() {
        let reference = cube(0.5, [0.0, 0.0, 0.0]);
        let fit = cube(0.5, [0.01, 0.0, 0.0]);
        let report = measure_reference_fit(&fit, &reference).expect("measure");
        // The four +x corners sit exactly 0.01 m off the
        // reference's +x face; the four -x corners lie on the
        // unshifted y/z faces (offset is x-only), so they read 0.
        // Max is the planted distance; mean is half of it.
        assert!((report.forward.max_m - 0.01).abs() < 0.002, "max {}", report.forward.max_m);
        assert!((report.forward.mean_m - 0.005).abs() < 0.002, "mean {}", report.forward.mean_m);
        assert!((report.reverse.max_m - 0.01).abs() < 0.002, "reverse max {}", report.reverse.max_m);
    }

    #[test]
    fn caveat_is_in_the_serialised_schema() {
        let surface = cube(0.5, [0.0, 0.0, 0.0]);
        let report = measure_reference_fit(&surface, &surface).expect("measure");
        let json = serde_json::to_string(&report).expect("serialise");
        assert!(json.contains("unsigned_distance_caveat"), "{json}");
        assert!(json.contains("cannot prove point correspondence"), "{json}");
    }

    #[test]
    fn oversized_surface_is_refused_by_name() {
        let mut big = cube(0.5, [0.0, 0.0, 0.0]);
        big.positions
            .resize(MAX_SURFACE_VERTS + 1, [0.0, 0.0, 0.0]);
        let err = measure_reference_fit(&big, &cube(0.5, [0.0, 0.0, 0.0]))
            .expect_err("must refuse");
        assert!(err.to_string().contains("above the"), "{err}");
    }

    /// Gate of record: the instrument reproduces the banked
    /// Maren-vs-reference census reads (hatch
    /// `maren-vs-zzz-census-20261225/RECORD.md` §3 rows 3–4).
    ///
    /// Bust: the keeper build's apex front profile is a single
    /// smooth arch — centre dip 0.001 m = 0.4% of the 0.264 m
    /// depth. The instrument must read it as ~0 (within half a
    /// percent of depth), i.e. it reports the miss.
    #[test]
    fn maren_bust_profile_reproduces_the_census_miss() {
        // Apex front profile across the chest, metres, from the
        // census (body+garment surface at Spine2 height).
        let profile = [
            0.042, 0.081, 0.123, 0.150, 0.155, 0.154, 0.150, 0.123, 0.081, 0.042,
        ];
        let read = centre_dip(&profile, 0.264).expect("dip");
        assert!(
            (read.dip_frac_of_depth - 0.004).abs() <= 0.006,
            "dip fraction {} vs census 0.004",
            read.dip_frac_of_depth
        );
    }

    /// The reference class reads 45–67% on the same instrument
    /// (Nicole: dip 2.41 against depth 4.73 = 51%). A synthetic
    /// two-lobe profile at Nicole's values must land in band.
    #[test]
    fn two_lobe_profile_reads_in_the_reference_band() {
        // Peaks 3.41, sternum 1.00 -> dip 2.41; depth 4.73.
        let profile = [0.5, 2.0, 3.41, 2.0, 1.00, 1.00, 2.0, 3.41, 2.0, 0.5];
        let read = centre_dip(&profile, 4.73).expect("dip");
        assert!(
            (read.dip_frac_of_depth - 0.5095).abs() <= 0.01,
            "dip fraction {} vs 0.5095",
            read.dip_frac_of_depth
        );
        assert!((0.45..=0.67).contains(&read.dip_frac_of_depth));
    }

    /// Neck: the keeper build's radius profile steps 43% of the
    /// mean radius at the neck base (census), against the
    /// reference class's 21–24%. The instrument must reproduce
    /// the census read within three points.
    #[test]
    fn maren_neck_profile_reproduces_the_census_step() {
        // Radius profile, 1 cm slices, metres, from the census.
        let radii = [
            0.102, 0.077, 0.057, 0.047, 0.045, 0.041, 0.044, 0.047, 0.051, 0.055,
        ];
        let read = max_radius_step(&radii).expect("step");
        assert!(
            (read.max_step_frac_of_mean - 0.43).abs() <= 0.03,
            "relative step {} vs census 0.43",
            read.max_step_frac_of_mean
        );
        assert!(
            (read.max_step - 0.0246).abs() <= 0.002,
            "max step {} vs census 0.0246",
            read.max_step
        );
    }

    /// A smooth taper (the reference class's shape) reads at or
    /// below the reference band's top, 24%.
    #[test]
    fn smooth_neck_taper_reads_in_the_reference_band() {
        let radii = [0.051, 0.048, 0.045, 0.042, 0.039, 0.036, 0.033, 0.031];
        let read = max_radius_step(&radii).expect("step");
        assert!(
            read.max_step_frac_of_mean <= 0.24,
            "relative step {} above the reference band",
            read.max_step_frac_of_mean
        );
    }
}
