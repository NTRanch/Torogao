//! Face-state measurement in morph space (Phase 2 step 6;
//! T-9 port-in of the face-state measurement gate).
//!
//! The 2D gate (`local-face-state-measurement`) measures
//! apertures and centroids on rendered faces. The 3D analogue
//! this module owns is the measurement Rule 10 demands before
//! any expression claim: *a morph's name is never evidence of
//! what it moves* — so for every face morph on a rig or a
//! candidate export, measure its actual displacement field
//! over the head region: how many vertices move, how far, and
//! where the movement's centroid sits (upper / mid / lower
//! face, left / right). A named morph with zero displacement
//! is reported as **silent** — named-but-inert is exactly the
//! failure the rule exists to catch.
//!
//! Bands are fractions of the head span (neck joint fraction
//! to the top of the head): the eye line is estimated at 55%
//! of the span and the mouth line at 25% — labelled estimates,
//! recorded as constants, not landmarks. The visual verdict
//! on any expression still belongs to judged-size stills and
//! the Owner's eye (Rule 10's other half); this module
//! produces the numbers those stills are checked against.

use serde::Serialize;

use crate::census::FrozenInput;
use crate::targetset::TargetSet;

/// Eye-line estimate as a fraction of the head span.
pub const EYE_LINE_OF_HEAD_SPAN: f32 = 0.55;
/// Mouth-line estimate as a fraction of the head span.
pub const MOUTH_LINE_OF_HEAD_SPAN: f32 = 0.25;
/// Displacements below this (rig units) count as no movement.
pub const MOVEMENT_EPSILON: f32 = 1e-7;

/// Which band of the face a displacement centroid sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FaceBand {
    /// At or above the eye line.
    Upper,
    /// Between mouth and eye lines.
    Mid,
    /// At or below the mouth line.
    Lower,
}

/// One morph's measured displacement field.
#[derive(Debug, Clone, Serialize)]
pub struct MorphMeasure {
    /// Morph name.
    pub name: String,
    /// Part carrying the largest support for this morph.
    pub part: String,
    /// Vertices with a nonzero delta.
    pub moved_vertices: usize,
    /// Vertices the morph is defined over.
    pub total_vertices: usize,
    /// Largest single-vertex displacement (rig units).
    pub max_displacement: f32,
    /// Mean displacement over moved vertices (rig units).
    pub mean_displacement: f32,
    /// Height fraction of the displacement-weighted centroid.
    pub centroid_height_fraction: f32,
    /// Lateral offset of the centroid from the part's centre
    /// line (rig units; negative = character's left in a
    /// right-handed Y-up frame is NOT assumed — the raw signed
    /// offset is reported).
    pub centroid_lateral: f32,
    /// The centroid's face band.
    pub band: FaceBand,
}

/// A face-state measurement report over one artefact.
#[derive(Debug, Clone, Serialize)]
pub struct FacestateReport {
    /// SHA-256 of the measured artefact.
    pub artefact_sha256: String,
    /// Neck height fraction used as the head-span origin.
    pub neck_fraction: f32,
    /// Per-morph measures, in first-seen order.
    pub morphs: Vec<MorphMeasure>,
    /// Named morphs whose measured displacement is zero —
    /// Rule 10 evidence, never silently dropped.
    pub silent_morphs: Vec<String>,
}

fn neck_fraction(set: &TargetSet) -> Option<f32> {
    set.joints
        .iter()
        .find(|joint| joint.name == "Neck" || joint.name.ends_with(":Neck"))
        .map(|joint| joint.height_fraction)
}

/// Measure every morph carried by `input`'s parts against the
/// target set's head span. Morphs are measured on the part
/// with the largest vertex count that carries them.
pub fn measure_facestate(input: &FrozenInput, set: &TargetSet) -> FacestateReport {
    let neck = neck_fraction(set).unwrap_or(0.84);
    let (bounds_min, bounds_max) = (set.bounds_min, {
        let mut max = set.bounds_min;
        max[1] += set.height;
        max
    });
    let height = (bounds_max[1] - bounds_min[1]).max(1e-9);
    let mut order: Vec<String> = Vec::new();
    let mut best: std::collections::HashMap<String, (String, usize)> =
        std::collections::HashMap::new();
    for part in &input.parts {
        for name in &part.data.morph_names {
            if !order.contains(name) {
                order.push(name.clone());
            }
            let entry = best
                .entry(name.clone())
                .or_insert_with(|| (part.name.clone(), 0));
            if part.data.positions.len() > entry.1 {
                *entry = (part.name.clone(), part.data.positions.len());
            }
        }
    }
    let mut morphs = Vec::new();
    let mut silent = Vec::new();
    for name in &order {
        let (part_name, _) = &best[name];
        let part = input
            .parts
            .iter()
            .find(|part| &part.name == part_name)
            .expect("part recorded above exists");
        let Some(slot) = part
            .data
            .morph_names
            .iter()
            .position(|morph_name| morph_name == name)
        else {
            continue;
        };
        let deltas = &part.data.morph_positions[slot];
        let mut moved = 0usize;
        let mut max_displacement = 0.0f32;
        let mut sum = 0.0f32;
        let mut weighted_y = 0.0f32;
        let mut weighted_x = 0.0f32;
        let centre_x = part
            .data
            .positions
            .iter()
            .map(|point| point[0])
            .sum::<f32>()
            / part.data.positions.len().max(1) as f32;
        for (index, delta) in deltas.iter().enumerate() {
            let magnitude =
                (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
            if magnitude > MOVEMENT_EPSILON {
                moved += 1;
                sum += magnitude;
                max_displacement = max_displacement.max(magnitude);
                let base = part.data.positions[index];
                weighted_y += magnitude * base[1];
                weighted_x += magnitude * base[0];
            }
        }
        if moved == 0 {
            silent.push(name.clone());
            continue;
        }
        let centroid_y = weighted_y / sum;
        let centroid_fraction = (centroid_y - bounds_min[1]) / height;
        let head_span = (1.0 - neck).max(1e-6);
        let span_fraction = (centroid_fraction - neck) / head_span;
        let band = if span_fraction >= EYE_LINE_OF_HEAD_SPAN {
            FaceBand::Upper
        } else if span_fraction >= MOUTH_LINE_OF_HEAD_SPAN {
            FaceBand::Mid
        } else {
            FaceBand::Lower
        };
        morphs.push(MorphMeasure {
            name: name.clone(),
            part: part.name.clone(),
            moved_vertices: moved,
            total_vertices: deltas.len(),
            max_displacement,
            mean_displacement: sum / moved as f32,
            centroid_height_fraction: centroid_fraction,
            centroid_lateral: weighted_x / sum - centre_x,
            band,
        });
    }
    FacestateReport {
        artefact_sha256: input.record.sha256.clone(),
        neck_fraction: neck,
        morphs,
        silent_morphs: silent,
    }
}

/// Compare a candidate report against a reference (the
/// admitted rig's own report): morphs missing, gone silent, or
/// with max displacement outside `ratio` of the reference are
/// listed. Returns the findings; an empty list is a clean
/// comparison.
pub fn compare_facestate(
    candidate: &FacestateReport,
    reference: &FacestateReport,
    ratio: f32,
) -> Vec<String> {
    let mut findings = Vec::new();
    for reference_morph in &reference.morphs {
        match candidate
            .morphs
            .iter()
            .find(|morph| morph.name == reference_morph.name)
        {
            None => {
                if candidate.silent_morphs.contains(&reference_morph.name) {
                    findings.push(format!(
                        "morph {} is SILENT on the candidate (reference max {:.5})",
                        reference_morph.name, reference_morph.max_displacement
                    ));
                } else {
                    findings.push(format!(
                        "morph {} missing on the candidate",
                        reference_morph.name
                    ));
                }
            }
            Some(candidate_morph) => {
                let measured = candidate_morph.max_displacement;
                let expected = reference_morph.max_displacement;
                if expected > 0.0 && (measured / expected - 1.0).abs() > ratio {
                    findings.push(format!(
                        "morph {} max displacement {:.5} vs reference {:.5} \
                         (outside ±{:.0}%)",
                        reference_morph.name,
                        measured,
                        expected,
                        ratio * 100.0
                    ));
                }
            }
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::morphs::CANONICAL_EXPRESSIONS;
    use crate::test_fixtures::synthetic_base_glb;

    #[test]
    fn measures_the_fixture_rigs_morphs() {
        let bytes = synthetic_base_glb();
        let dir = std::env::temp_dir().join("meshfit-facestate-test");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("base.glb");
        std::fs::write(&path, &bytes).expect("write fixture");
        let bytes_read = std::fs::read(&path).expect("read fixture");
        let frozen = crate::census::intake(&bytes_read, "base.glb", "test").expect("intake");
        let set = TargetSet::from_rig(&frozen).expect("target set");
        let report = measure_facestate(&frozen, &set);
        assert_eq!(report.morphs.len(), CANONICAL_EXPRESSIONS.len());
        assert!(report.silent_morphs.is_empty());
        let first = &report.morphs[0];
        // The fixture's face morphs displace every face vertex
        // (the box's 8) by 0.002 * (slot + 1) in +Y.
        assert_eq!(first.moved_vertices, 8);
        assert!((first.max_displacement - 0.002).abs() < 1e-6);
    }
}
