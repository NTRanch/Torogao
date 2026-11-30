//! Body-composition registration (Phase 4).
//!
//! Replaces bounds-min seating for donors whose parts have
//! been separated ([`crate::separate`]): the donor is aligned
//! to the rig body by the *composition* of its cross-sections
//! — per-band body centres read identically on both meshes —
//! never by the merged bounds. Phase 3 measured why: on the
//! C3 donor the merged part's z-extent is 0.605 m against the
//! rig body's 0.238 m (hair and shoes set the donor's bounds;
//! the rig's are body-only), so W-2 bounds-min alignment
//! seats the donor body at z ≈ +0.145 (torso) to +0.25 (legs)
//! against the rig, and no transfer downstream can recover
//! identity from a seat that wrong.
//!
//! The transform stays inside the Wrap contract's discipline:
//! rigid translation + uniform scale, numeric, recorded —
//! no rotation, no non-uniform scale, no per-donor tuning.
//! The alignment *statistic* changes, and that change is a
//! contract matter: **DRAFT W-2 AMENDMENT (for Owner
//! ratification; full text in the Phase 4 build log)** —
//! where a donor's body part has been separated at intake,
//! W-2's numeric pre-alignment is computed from the body
//! part's composition (this module, method
//! `body-composition/1`) instead of the merged bounds;
//! unseparated donors keep bounds-min unchanged. Until the
//! amendment is ratified this module is a distinct named
//! method, never silently "W-2".
//!
//! The band instrument, identical on both meshes: for each
//! band (a height-fraction window around a joint-derived
//! centre fraction), take the band's vertices; find the
//! robust front plane (the foremost z histogram bin holding
//! at least [`FRONT_MIN_MASS_FRAC`] of the band — the body's
//! front surface: chest, face, shin fronts; hair drapes
//! *behind* the body, per the intake of record, so the front
//! is never hair); keep the points within one rig band-depth
//! of that plane; the centre is their mean. On the rig body
//! the window covers the whole band (its depth is the rig's
//! own), so the same code reads the plain band centre there.
//! Bands whose centre cannot be read are reported by name; a
//! donor whose core bands (shin/thigh, hip, torso) cannot be
//! read is refused as unregistrable — there is no fallback
//! seat.

use serde::{Deserialize, Serialize};

use crate::error::{MeshfitError, Result};
use crate::geom::{self, PrimitiveData};
use crate::targetset::TargetSet;

/// Registration method identifier recorded wherever the
/// transform is used.
pub const REGISTRATION_METHOD: &str = "body-composition/1";

/// Half-height of a registration band, as a fraction of the
/// mesh's own height. Provenance: wide enough to hold a
/// genuine surface population at TRELLIS vertex density
/// (the C3 donor carries 35k–690k vertices per 0.05 H slab),
/// narrow enough that adjacent body regions do not mix.
pub const BAND_HALF_H: f32 = 0.04;

/// Z histogram bin width for the robust front plane, as a
/// fraction of the mesh's own height (≈3.4 mm at character
/// scale — below the smallest body feature the registration
/// must not smear, above vertex noise).
pub const FRONT_BIN_H: f32 = 0.002;

/// A z bin must hold at least this fraction of the band's
/// vertices to count as the body's front surface (a stray
/// island in front of the body cannot set the plane).
pub const FRONT_MIN_MASS_FRAC: f32 = 0.005;

/// A band with fewer vertices than this has no readable
/// centre; it is reported, not estimated.
pub const MIN_BAND_POINTS: usize = 64;

/// The triangle-centroid read's floor. Centroids are surface
/// samples, not vertices: a coarse segment-built figure (the
/// canonical base is 1,370 vertices in total) puts only a few
/// dozen centroids in a spanned band — 41 in its shin band,
/// measured — so the vertex floor would refuse a readable
/// surface. 16 still demands a population, and the median
/// vote over bands plus the recorded per-region residuals
/// remain the robustness layer.
pub const MIN_CENTROID_BAND_POINTS: usize = 16;

/// One registration band's reading, on both meshes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BandRow {
    /// Band name ("shin", "thigh", "hip", "torso",
    /// "shoulder", "head").
    pub name: String,
    /// Conform region this band evidences ("legs", "hip",
    /// "bust", "shoulder", "head").
    pub region: String,
    /// Band centre as a fraction of each mesh's own height.
    pub fraction: f32,
    /// Rig body band centre (rig units), when read.
    pub rig_centre: Option<[f32; 3]>,
    /// Donor band centre (donor units), when read.
    pub donor_centre: Option<[f32; 3]>,
    /// Fraction of the rig band's vertices inside the
    /// front-anchored window (≈1 by construction).
    pub rig_window_mass_fraction: Option<f32>,
    /// Fraction of the donor band's vertices inside the
    /// window — the contamination readout: what the window
    /// excluded was behind the body's back plane.
    pub donor_window_mass_fraction: Option<f32>,
    /// How the rig band was read: "vertices", or
    /// "triangle-centroids" when the band holds too few
    /// vertices to read (a segment-built rig whose surfaces
    /// span the band without vertices inside it — the
    /// canonical base's legs). None when unread.
    #[serde(default)]
    pub rig_read_source: Option<String>,
    /// How the donor band was read (same vocabulary).
    #[serde(default)]
    pub donor_read_source: Option<String>,
}

/// Post-registration residual for one region: how far the
/// registered donor band centre still sits from the rig's,
/// signed, in fractions of the rig height.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionResidual {
    /// Region label (see [`BandRow::region`]).
    pub region: String,
    /// Mean signed x residual over the region's bands.
    pub delta_x_h: f32,
    /// Mean signed z residual over the region's bands.
    pub delta_z_h: f32,
    /// Bands averaged into this row.
    pub bands: usize,
}

/// A body-composition registration: uniform scale +
/// translation mapping donor space onto rig space, with its
/// full evidence. A pure function of (rig body, donor, set).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistrationRecord {
    /// Method identifier ([`REGISTRATION_METHOD`], or
    /// "bounds-min (Wrap W-2)" for the legacy record the
    /// conform writes on the unseparated path).
    pub method: String,
    /// Uniform scale applied to donor points.
    pub scale: f32,
    /// Translation applied after scaling.
    pub translation: [f32; 3],
    /// Per-band readings.
    pub bands: Vec<BandRow>,
    /// Per-region residuals after this registration.
    pub residuals: Vec<RegionResidual>,
    /// Donor bounds (donor units), as measured.
    pub donor_bounds_min: [f32; 3],
    /// Donor bounds maximum.
    pub donor_bounds_max: [f32; 3],
    /// Rig body bounds (rig units), as measured.
    pub rig_body_bounds_min: [f32; 3],
    /// Rig body bounds maximum.
    pub rig_body_bounds_max: [f32; 3],
    /// Bands that could not be read, by name — reported,
    /// never silently dropped from the evidence (a core band
    /// here refuses the registration instead; see
    /// [`register_body`]).
    pub unregistrable_bands: Vec<String>,
    /// Method notes, in plain words.
    pub notes: Vec<String>,
}

impl RegistrationRecord {
    /// Apply the registration to one donor-space point.
    pub fn apply(&self, point: [f32; 3]) -> [f32; 3] {
        [
            point[0] * self.scale + self.translation[0],
            point[1] * self.scale + self.translation[1],
            point[2] * self.scale + self.translation[2],
        ]
    }
}

fn joint_fraction(set: &TargetSet, suffix: &str) -> Option<f32> {
    set.joints
        .iter()
        .find(|joint| joint.name == suffix || joint.name.ends_with(&format!(":{suffix}")))
        .map(|joint| joint.height_fraction)
}

fn mean_fraction(set: &TargetSet, suffixes: &[&str]) -> Option<f32> {
    let found: Vec<f32> = suffixes
        .iter()
        .filter_map(|suffix| joint_fraction(set, suffix))
        .collect();
    if found.is_empty() {
        None
    } else {
        Some(found.iter().sum::<f32>() / found.len() as f32)
    }
}

struct BandSpec {
    name: &'static str,
    region: &'static str,
    fraction: f32,
    core: bool,
}

/// The registration bands, derived from the destination
/// rig's own joint fractions — no donor-side constants.
fn band_specs(set: &TargetSet) -> Vec<BandSpec> {
    let hips = joint_fraction(set, "Hips");
    let leg = mean_fraction(set, &["LeftLeg", "RightLeg"]);
    let foot = mean_fraction(set, &["LeftFoot", "RightFoot"]);
    let spine2 = joint_fraction(set, "Spine2");
    let shoulder = mean_fraction(set, &["LeftShoulder", "RightShoulder"]);
    let neck = joint_fraction(set, "Neck");
    let mut specs = Vec::new();
    if let (Some(foot), Some(leg)) = (foot, leg) {
        specs.push(BandSpec {
            name: "shin",
            region: "legs",
            fraction: (foot + leg) / 2.0,
            core: true,
        });
        if let Some(hips) = hips {
            specs.push(BandSpec {
                name: "thigh",
                region: "legs",
                fraction: (leg + hips) / 2.0,
                core: true,
            });
        }
    }
    if let Some(hips) = hips {
        specs.push(BandSpec {
            name: "hip",
            region: "hip",
            fraction: hips,
            core: true,
        });
    }
    if let Some(spine2) = spine2 {
        specs.push(BandSpec {
            name: "torso",
            region: "bust",
            fraction: spine2,
            core: true,
        });
    }
    if let Some(shoulder) = shoulder {
        specs.push(BandSpec {
            name: "shoulder",
            region: "shoulder",
            fraction: shoulder,
            core: false,
        });
    }
    if let Some(neck) = neck {
        specs.push(BandSpec {
            name: "head",
            region: "head",
            fraction: (neck + 1.0) / 2.0,
            core: false,
        });
    }
    specs
}

/// Read one band's body centre: the mean of the band's
/// vertices lying within `window_depth` behind the robust
/// front plane (see the module docs), plus the fraction of
/// the band's vertices that window held. `None` when the
/// band has too few vertices to read at all.
fn band_centre(
    positions: &[[f32; 3]],
    y_lo: f32,
    y_hi: f32,
    height: f32,
    window_depth: f32,
    min_points: usize,
) -> Option<([f32; 3], f32)> {
    let band: Vec<&[f32; 3]> = positions
        .iter()
        .filter(|point| point[1] >= y_lo && point[1] <= y_hi)
        .collect();
    if band.len() < min_points {
        return None;
    }
    let (mut z_min, mut z_max) = (f32::INFINITY, f32::NEG_INFINITY);
    for point in &band {
        z_min = z_min.min(point[2]);
        z_max = z_max.max(point[2]);
    }
    // Robust front plane: foremost z bin holding a real
    // share of the band (a lone island in front of the body
    // cannot set the plane).
    let bin = FRONT_BIN_H * height;
    let n_bins = (((z_max - z_min) / bin).ceil() as usize).max(1);
    let mut counts = vec![0usize; n_bins];
    for point in &band {
        let slot = (((point[2] - z_min) / bin) as usize).min(n_bins - 1);
        counts[slot] += 1;
    }
    let threshold = (FRONT_MIN_MASS_FRAC * band.len() as f32).max(1.0);
    let mut front = z_max;
    for slot in (0..n_bins).rev() {
        if counts[slot] as f32 >= threshold {
            front = z_min + (slot + 1) as f32 * bin;
            break;
        }
    }
    let z_floor = front - window_depth;
    let mut sum = [0.0f64; 3];
    let mut inside = 0usize;
    for point in &band {
        if point[2] >= z_floor {
            for axis in 0..3 {
                sum[axis] += f64::from(point[axis]);
            }
            inside += 1;
        }
    }
    if inside < min_points {
        return None;
    }
    let centre = [
        (sum[0] / inside as f64) as f32,
        (sum[1] / inside as f64) as f32,
        (sum[2] / inside as f64) as f32,
    ];
    Some((centre, inside as f32 / band.len() as f32))
}

/// The band's triangle centroids lying inside the band: the
/// surface read for a band whose vertices cannot answer. A
/// segment-built figure (the canonical base: foot cluster,
/// knee ring, hip ring, nothing between) has no vertices in
/// its shin/thigh bands, but its triangles span them, and a
/// spanning triangle's centroid sits inside the band it
/// crosses. Deterministic (document order).
fn band_centroid_points(data: &crate::geom::PrimitiveData, y_lo: f32, y_hi: f32) -> Vec<[f32; 3]> {
    let mut points = Vec::new();
    for triangle in data.indices.chunks_exact(3) {
        let (a, b, c) = (
            data.positions[triangle[0] as usize],
            data.positions[triangle[1] as usize],
            data.positions[triangle[2] as usize],
        );
        let centroid = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        if centroid[1] >= y_lo && centroid[1] <= y_hi {
            points.push(centroid);
        }
    }
    points
}

/// One band's reading on one mesh.
struct BandRead {
    /// The band's body centre.
    centre: [f32; 3],
    /// Fraction of the reading set inside the front window.
    window_mass_fraction: f32,
    /// The reading set's z range (the window depth source).
    z_range: (f32, f32),
    /// "vertices" or "triangle-centroids".
    source: &'static str,
}

/// Read one band on one mesh: vertices first (the proven
/// read); when the band holds too few vertices, the
/// triangle-centroid surface read.
fn read_band(
    data: &crate::geom::PrimitiveData,
    y_lo: f32,
    y_hi: f32,
    height: f32,
) -> Option<BandRead> {
    if let Some(range) = band_points_range(&data.positions, y_lo, y_hi) {
        if let Some((centre, frac)) = band_centre(
            &data.positions,
            y_lo,
            y_hi,
            height,
            range.1 - range.0,
            MIN_BAND_POINTS,
        ) {
            return Some(BandRead {
                centre,
                window_mass_fraction: frac,
                z_range: range,
                source: "vertices",
            });
        }
    }
    let centroids = band_centroid_points(data, y_lo, y_hi);
    let range = band_points_range(&centroids, y_lo, y_hi)?;
    let (centre, frac) = band_centre(
        &centroids,
        y_lo,
        y_hi,
        height,
        range.1 - range.0,
        MIN_CENTROID_BAND_POINTS,
    )?;
    Some(BandRead {
        centre,
        window_mass_fraction: frac,
        z_range: range,
        source: "triangle-centroids",
    })
}

fn band_points_range(positions: &[[f32; 3]], y_lo: f32, y_hi: f32) -> Option<(f32, f32)> {
    let (mut z_min, mut z_max) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut seen = false;
    for point in positions {
        if point[1] >= y_lo && point[1] <= y_hi {
            z_min = z_min.min(point[2]);
            z_max = z_max.max(point[2]);
            seen = true;
        }
    }
    seen.then_some((z_min, z_max))
}

fn median(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted[sorted.len() / 2]
}

/// Register the donor onto the rig body by body composition.
///
/// `donor` is the donor's full merged geometry (band
/// statistics do not need the separation — the front-anchored
/// window is what keeps hair out of the reading). Refuses
/// (by name) when a core band cannot be read on either mesh:
/// a registration guessed from bounds is exactly the failure
/// this module exists to replace.
pub fn register_body(
    rig_body: &PrimitiveData,
    donor: &PrimitiveData,
    set: &TargetSet,
) -> Result<RegistrationRecord> {
    let (rig_min, rig_max) = geom::bounds(&rig_body.positions);
    let (donor_min, donor_max) = geom::bounds(&donor.positions);
    let rig_height = (rig_max[1] - rig_min[1]).max(1e-9);
    let donor_height = (donor_max[1] - donor_min[1]).max(1e-9);
    let scale = rig_height / donor_height;

    let specs = band_specs(set);
    let mut rows = Vec::new();
    let mut unregistrable = Vec::new();
    let mut dxs = Vec::new();
    let mut dzs = Vec::new();
    for spec in &specs {
        let rig_lo = rig_min[1] + (spec.fraction - BAND_HALF_H) * rig_height;
        let rig_hi = rig_min[1] + (spec.fraction + BAND_HALF_H) * rig_height;
        let donor_lo = donor_min[1] + (spec.fraction - BAND_HALF_H) * donor_height;
        let donor_hi = donor_min[1] + (spec.fraction + BAND_HALF_H) * donor_height;
        // The window depth is the rig band's own z-extent:
        // the body's depth at that height, by definition.
        let rig_read = read_band(rig_body, rig_lo, rig_hi, rig_height);
        let (donor_read, donor_source) = match &rig_read {
            Some(rig_band) => {
                let depth = (rig_band.z_range.1 - rig_band.z_range.0) / scale;
                match band_centre(
                    &donor.positions,
                    donor_lo,
                    donor_hi,
                    donor_height,
                    depth,
                    MIN_BAND_POINTS,
                ) {
                    Some(read) => (Some(read), Some("vertices")),
                    None => {
                        let centroids = band_centroid_points(donor, donor_lo, donor_hi);
                        (
                            band_centre(
                                &centroids,
                                donor_lo,
                                donor_hi,
                                donor_height,
                                depth,
                                MIN_CENTROID_BAND_POINTS,
                            ),
                            Some("triangle-centroids"),
                        )
                    }
                }
            }
            None => (None, None),
        };
        let (rig_centre, rig_frac, rig_source) = match rig_read {
            Some(band) => (
                Some(band.centre),
                Some(band.window_mass_fraction),
                Some(band.source),
            ),
            None => (None, None, None),
        };
        let (donor_centre, donor_frac) = match donor_read {
            Some((centre, frac)) => (Some(centre), Some(frac)),
            None => (None, None),
        };
        let donor_source = if donor_centre.is_some() {
            donor_source.map(str::to_string)
        } else {
            None
        };
        if let (Some(rig_c), Some(donor_c)) = (rig_centre, donor_centre) {
            dxs.push(rig_c[0] - scale * donor_c[0]);
            dzs.push(rig_c[2] - scale * donor_c[2]);
        } else {
            unregistrable.push(spec.name.to_string());
            if spec.core {
                return Err(MeshfitError::Unregistrable {
                    detail: format!(
                        "core band {} (fraction {:.3}) unreadable on {} — \
                         body-composition registration refuses rather than \
                         falling back to a bounds seat",
                        spec.name,
                        spec.fraction,
                        if rig_centre.is_none() {
                            "the rig body"
                        } else {
                            "the donor"
                        },
                    ),
                });
            }
        }
        rows.push(BandRow {
            name: spec.name.to_string(),
            region: spec.region.to_string(),
            fraction: spec.fraction,
            rig_centre,
            donor_centre,
            rig_window_mass_fraction: rig_frac,
            donor_window_mass_fraction: donor_frac,
            rig_read_source: rig_source.map(str::to_string),
            donor_read_source: donor_source,
        });
    }
    if dxs.len() < 3 {
        return Err(MeshfitError::Unregistrable {
            detail: format!(
                "only {} registration bands read on both meshes (need at least 3)",
                dxs.len()
            ),
        });
    }
    // Translation: per-axis median of the band votes (robust
    // to one band's centre reading off), y from the ground
    // plane both figures stand on.
    let translation = [
        median(&dxs),
        rig_min[1] - scale * donor_min[1],
        median(&dzs),
    ];
    let record = RegistrationRecord {
        method: REGISTRATION_METHOD.to_string(),
        scale,
        translation,
        bands: rows,
        residuals: Vec::new(),
        donor_bounds_min: donor_min,
        donor_bounds_max: donor_max,
        rig_body_bounds_min: rig_min,
        rig_body_bounds_max: rig_max,
        unregistrable_bands: unregistrable,
        notes: vec![
            "rigid translation + uniform scale only (Wrap discipline); the \
             alignment statistic is the body-composition band centre, not \
             the merged bounds — DRAFT W-2 amendment, Owner ratification \
             pending; unseparated donors keep bounds-min"
                .to_string(),
            "x/z translation is the per-axis median of the per-band votes; \
             y seats both figures on their ground plane (bounds-min in y \
             only — feet/shoes set both figures' floor)"
                .to_string(),
        ],
    };
    let residuals = region_residuals(&record, rig_height);
    Ok(RegistrationRecord {
        residuals,
        ..record
    })
}

/// Per-region residuals of a finished registration, grouped
/// from its band rows (bands that did not read are absent —
/// they are named in `unregistrable_bands`).
pub fn region_residuals(record: &RegistrationRecord, rig_height: f32) -> Vec<RegionResidual> {
    let mut regions: Vec<(String, f32, f32, usize)> = Vec::new();
    for band in &record.bands {
        let (Some(rig_c), Some(donor_c)) = (band.rig_centre, band.donor_centre) else {
            continue;
        };
        let dx = (record.scale * donor_c[0] + record.translation[0] - rig_c[0]) / rig_height;
        let dz = (record.scale * donor_c[2] + record.translation[2] - rig_c[2]) / rig_height;
        match regions.iter_mut().find(|row| row.0 == band.region) {
            Some(row) => {
                row.1 += dx;
                row.2 += dz;
                row.3 += 1;
            }
            None => regions.push((band.region.clone(), dx, dz, 1)),
        }
    }
    regions
        .into_iter()
        .map(|(region, dx, dz, bands)| RegionResidual {
            region,
            delta_x_h: dx / bands as f32,
            delta_z_h: dz / bands as f32,
            bands,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::merged_figure;

    fn fixture_set() -> TargetSet {
        let joint = |name: &str, fraction: f32| crate::targetset::TargetJoint {
            name: name.to_string(),
            parent: None,
            world_position: [0.0, fraction * 1.75, 0.0],
            height_fraction: fraction,
        };
        TargetSet {
            name: "merged-figure-control".to_string(),
            source_sha256: "sha256:test".to_string(),
            positions_measured: true,
            joint_name_prefix: None,
            joints: vec![
                joint("Hips", 0.539),
                joint("Spine2", 0.716),
                joint("Neck", 0.841),
                joint("LeftShoulder", 0.819),
                joint("RightShoulder", 0.819),
                joint("LeftLeg", 0.266),
                joint("RightLeg", 0.266),
                joint("LeftFoot", 0.039),
                joint("RightFoot", 0.039),
            ],
            morph_parts: Vec::new(),
            height: 1.75,
            bounds_min: [0.0, 0.0, 0.0],
        }
    }

    #[test]
    fn band_with_no_vertices_reads_from_triangle_centroids() {
        // Factory-line Vela control (2026-11-29): a segment-
        // built figure's band can hold zero vertices while its
        // triangles span the band (the canonical base's legs:
        // foot cluster, knee ring, hip ring, nothing between).
        // 200 triangles spanning y 0..1, no vertex inside the
        // 0.3..0.7 band; centroids sit at y 2/3, inside it.
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for i in 0..200u32 {
            let x = -0.1 + 0.002 * f32::from(i as u16);
            let base = positions.len() as u32;
            let z = 0.04 * f32::from((i % 7) as u16) / 6.0;
            positions.push([x, 0.0, -0.04]);
            positions.push([x + 0.001, 1.0, z]);
            positions.push([x, 1.0, -0.04]);
            indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
        let data = primitive(positions, indices);
        let read = read_band(&data, 0.3, 0.7, 1.0).expect("centroid read answers");
        assert_eq!(read.source, "triangle-centroids");
        assert!(
            (read.centre[1] - 2.0 / 3.0).abs() < 0.01,
            "centroid band centre y {}, expected ~2/3",
            read.centre[1]
        );
        // And the vertex read still wins when vertices exist:
        // the same data read over the full height reads
        // vertices, not centroids.
        let read = read_band(&data, -0.1, 1.1, 1.0).expect("vertex read answers");
        assert_eq!(read.source, "vertices");
    }

    fn primitive(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> PrimitiveData {
        PrimitiveData {
            positions,
            normals: None,
            uvs: None,
            indices,
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        }
    }

    #[test]
    fn bounds_min_misseats_the_fixture_body_by_the_planted_amount() {
        // The control's negative side, measured: legacy W-2
        // bounds-min alignment on the merged fixture seats
        // the body +0.20 in z (the hair's back plane sets the
        // merged bounds), 0.114 of height.
        let figure = merged_figure();
        let rig_body = primitive(figure.body_positions.clone(), figure.body_indices.clone());
        let donor = primitive(figure.donor_positions.clone(), figure.donor_indices.clone());
        let (rig_min, _) = geom::bounds(&rig_body.positions);
        let (donor_min, _) = geom::bounds(&donor.positions);
        let tz_bounds_min = rig_min[2] - donor_min[2];
        assert!(
            (tz_bounds_min - 0.20).abs() < 0.01,
            "bounds-min z translation {tz_bounds_min} must show the planted +0.20 mis-seat"
        );
        assert!(
            tz_bounds_min / 1.75 > 0.10,
            "the mis-seat must exceed 0.10 H to be a real control"
        );
    }

    #[test]
    fn body_composition_registration_seats_the_fixture_body() {
        // The control's positive side: the fixture's body sits
        // at the identity in donor space, so a correct
        // registration reads scale 1, translation ~0, with
        // every band residual under 0.01 H — while bounds-min
        // (above) is off by 0.114 H in z.
        let figure = merged_figure();
        let rig_body = primitive(figure.body_positions.clone(), figure.body_indices.clone());
        let donor = primitive(figure.donor_positions.clone(), figure.donor_indices.clone());
        let record = register_body(&rig_body, &donor, &fixture_set()).expect("registration reads");
        assert!((record.scale - 1.0).abs() < 0.01, "scale {}", record.scale);
        assert!(
            record.translation[2].abs() < 0.01 * 1.75,
            "z translation {} must be ~0 (bounds-min reads +0.20)",
            record.translation[2]
        );
        assert!(record.translation[0].abs() < 0.01 * 1.75);
        assert!(
            record.unregistrable_bands.is_empty(),
            "all bands read: {:?}",
            record.unregistrable_bands
        );
        for residual in &record.residuals {
            assert!(
                residual.delta_z_h.abs() < 0.01 && residual.delta_x_h.abs() < 0.01,
                "region {} residual ({:+.4}, {:+.4}) H must stay under 0.01 H",
                residual.region,
                residual.delta_x_h,
                residual.delta_z_h
            );
        }
        // The window evidence: at the torso band the donor
        // window must exclude the hair mass behind the body.
        let torso = record
            .bands
            .iter()
            .find(|band| band.name == "torso")
            .expect("torso band");
        let donor_frac = torso.donor_window_mass_fraction.expect("torso donor read");
        assert!(
            donor_frac < 0.95,
            "torso window mass fraction {donor_frac} must show the hair excluded"
        );
    }
}
