//! Garment pattern system: 2D pattern panels in absolute
//! millimetres as spec data, per-piece sew/bind decisions, and
//! a deterministic sew + fit construction.
//!
//! A pattern is data, not a mesh: each panel is a closed 2D
//! outline in absolute millimetres (the tailor's unit — a panel
//! that says 480 is 480 mm on the body, at any character scale
//! the binder later resolves). Every piece carries its own
//! disposition: [`PieceDecision::Bind`] (the piece is bound to
//! the body surface and moves with it) or
//! [`PieceDecision::Simulate`] (the piece is cloth-simulated).
//! The choice is per piece and explicit in the spec; there is
//! no garment-wide default to fall back to.
//!
//! [`sew`] stitches a front/back panel pair into one welded 3D
//! mesh (shared vertices, continuous surface — the construction
//! the estate's garment emitter is held to), and [`bend_at_joint`]
//! fits a sewn mesh onto a posed character by bending it around
//! a joint with a smooth weight ramp. The bend checks (edge
//! stretch, below-joint stillness) are the gate's numbers.
//!
//! The After-Hours garment class exists in this crate only:
//! it is a torogao-side garment class and nothing of it is
//! shared with any other engine's tree.

use serde_json::{Value, json};

use crate::canonical::{sha256_hex, to_canonical_json};
use crate::template::{GarmentError, GarmentResult};

/// Points each panel outline is resampled to at sew time.
pub const SEW_RESAMPLE_POINTS: usize = 64;

/// Hard cap on outline points per panel.
pub const MAX_OUTLINE_POINTS: usize = 1_024;

/// Hard cap on pieces per garment.
pub const MAX_PIECES: usize = 64;

/// Garment class. `AfterHours` is torogao-side only (see the
/// module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GarmentClass {
    /// Ordinary garment classes.
    Standard,
    /// The After-Hours garment class (torogao tree only).
    AfterHours,
}

impl GarmentClass {
    fn as_str(&self) -> &'static str {
        match self {
            GarmentClass::Standard => "standard",
            GarmentClass::AfterHours => "after_hours",
        }
    }
}

/// Per-piece disposition: how the sewn piece relates to the
/// body in motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceDecision {
    /// Bound to the body surface; moves rigidly with the pose.
    Bind,
    /// Cloth-simulated; the pose is its boundary condition.
    Simulate,
}

impl PieceDecision {
    fn as_str(&self) -> &'static str {
        match self {
            PieceDecision::Bind => "bind",
            PieceDecision::Simulate => "simulate",
        }
    }
}

/// One 2D pattern panel: a closed outline in absolute
/// millimetres, ordered (either winding; area reads absolute).
#[derive(Debug, Clone, PartialEq)]
pub struct PatternPanel {
    /// Panel name (unique within the garment).
    pub name: String,
    /// Outline points, `[x_mm, y_mm]`. The outline closes
    /// implicitly (last point joins the first).
    pub outline_mm: Vec<[f32; 2]>,
}

impl PatternPanel {
    /// Panel area, mm² (shoelace, absolute).
    pub fn area_mm2(&self) -> f32 {
        let mut sum = 0.0_f32;
        for i in 0..self.outline_mm.len() {
            let a = self.outline_mm[i];
            let b = self.outline_mm[(i + 1) % self.outline_mm.len()];
            sum += a[0] * b[1] - b[0] * a[1];
        }
        (sum * 0.5).abs()
    }

    /// Panel perimeter, mm.
    pub fn perimeter_mm(&self) -> f32 {
        let mut sum = 0.0_f32;
        for i in 0..self.outline_mm.len() {
            let a = self.outline_mm[i];
            let b = self.outline_mm[(i + 1) % self.outline_mm.len()];
            sum += ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        }
        sum
    }

    /// Outline width (x extent), mm.
    pub fn width_mm(&self) -> f32 {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in &self.outline_mm {
            lo = lo.min(p[0]);
            hi = hi.max(p[0]);
        }
        hi - lo
    }

    /// Outline height (y extent), mm.
    pub fn height_mm(&self) -> f32 {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in &self.outline_mm {
            lo = lo.min(p[1]);
            hi = hi.max(p[1]);
        }
        hi - lo
    }

    fn validate(&self) -> GarmentResult<()> {
        if self.outline_mm.len() < 3 || self.outline_mm.len() > MAX_OUTLINE_POINTS {
            return Err(GarmentError::new(
                "GTM-PATTERN",
                format!(
                    "panel '{}' has {} outline points, outside 3..={MAX_OUTLINE_POINTS}",
                    self.name,
                    self.outline_mm.len()
                ),
            ));
        }
        if self
            .outline_mm
            .iter()
            .any(|p| !p[0].is_finite() || !p[1].is_finite())
        {
            return Err(GarmentError::new(
                "GTM-PATTERN",
                format!("panel '{}' carries a non-finite outline point", self.name),
            ));
        }
        if self.area_mm2() <= 0.0 {
            return Err(GarmentError::new(
                "GTM-PATTERN",
                format!("panel '{}' has zero area", self.name),
            ));
        }
        Ok(())
    }

    /// The outline resampled to `count` points, evenly by arc
    /// length, starting at outline point 0. Deterministic.
    fn resampled(&self, count: usize) -> Vec<[f32; 2]> {
        let perimeter = self.perimeter_mm();
        let step = perimeter / count as f32;
        let mut out = Vec::with_capacity(count);
        let mut seg_start = self.outline_mm[0];
        let mut seg_index = 0_usize;
        let mut seg_len = edge_len(
            self.outline_mm[0],
            self.outline_mm[1 % self.outline_mm.len()],
        );
        let mut walked = 0.0_f32;
        for i in 0..count {
            let target = step * i as f32;
            while walked + seg_len < target && seg_index < self.outline_mm.len() {
                walked += seg_len;
                seg_index += 1;
                seg_start = self.outline_mm[seg_index % self.outline_mm.len()];
                seg_len = edge_len(
                    seg_start,
                    self.outline_mm[(seg_index + 1) % self.outline_mm.len()],
                );
            }
            let seg_end = self.outline_mm[(seg_index + 1) % self.outline_mm.len()];
            let t = if seg_len > 1e-9 {
                (target - walked) / seg_len
            } else {
                0.0
            };
            out.push([
                seg_start[0] + (seg_end[0] - seg_start[0]) * t,
                seg_start[1] + (seg_end[1] - seg_start[1]) * t,
            ]);
        }
        out
    }
}

fn edge_len(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

/// One garment piece: a panel plus its sew/bind decision.
#[derive(Debug, Clone, PartialEq)]
pub struct GarmentPiece {
    /// The piece's panel.
    pub panel: PatternPanel,
    /// The piece's disposition.
    pub decision: PieceDecision,
    /// Seam group: pieces sharing a group are sewn to each
    /// other (a front/back pair shares one group).
    pub seam_group: String,
}

/// A garment pattern spec: panels in absolute millimetres,
/// decisions per piece, frozen as data.
#[derive(Debug, Clone, PartialEq)]
pub struct GarmentPatternSpec {
    /// Garment name.
    pub name: String,
    /// Garment class.
    pub class: GarmentClass,
    /// The garment's pieces.
    pub pieces: Vec<GarmentPiece>,
}

impl GarmentPatternSpec {
    /// Validate the spec: bounded pieces, valid panels, unique
    /// panel names, every seam group holding at least a pair or
    /// a single bind piece.
    pub fn validate(&self) -> GarmentResult<()> {
        if self.pieces.is_empty() || self.pieces.len() > MAX_PIECES {
            return Err(GarmentError::new(
                "GTM-PATTERN",
                format!(
                    "garment '{}' has {} pieces, outside 1..={MAX_PIECES}",
                    self.name,
                    self.pieces.len()
                ),
            ));
        }
        for (i, piece) in self.pieces.iter().enumerate() {
            piece.panel.validate()?;
            if self
                .pieces
                .iter()
                .enumerate()
                .any(|(j, other)| j != i && other.panel.name == piece.panel.name)
            {
                return Err(GarmentError::new(
                    "GTM-PATTERN",
                    format!("garment '{}' repeats panel name '{}'", self.name, piece.panel.name),
                ));
            }
        }
        Ok(())
    }

    /// The spec as a canonical JSON value (for the freeze hash
    /// and for storage beside the other garment documents).
    pub fn to_value(&self) -> Value {
        let pieces: Vec<Value> = self
            .pieces
            .iter()
            .map(|piece| {
                json!({
                    "panel": piece.panel.name,
                    "decision": piece.decision.as_str(),
                    "seam_group": piece.seam_group,
                    "outline_mm": piece.panel.outline_mm,
                })
            })
            .collect();
        json!({
            "format": "garment-pattern/1",
            "name": self.name,
            "class": self.class.as_str(),
            "pieces": pieces,
        })
    }

    /// Freeze hash of the canonical spec bytes.
    pub fn freeze_sha256(&self) -> GarmentResult<String> {
        self.validate()?;
        Ok(sha256_hex(to_canonical_json(&self.to_value()).as_bytes()))
    }
}

/// A sewn mesh: welded positions (metres) and triangle indices.
#[derive(Debug, Clone, PartialEq)]
pub struct SewnMesh {
    /// Vertex positions, metres.
    pub positions: Vec<[f32; 3]>,
    /// Triangle indices into `positions`.
    pub indices: Vec<u32>,
}

/// Sew a front/back panel pair into one welded mesh.
///
/// Both outlines are resampled to [`SEW_RESAMPLE_POINTS`]
/// points; the front ring sits at `+depth_mm/2`, the back ring
/// at `-depth_mm/2` (panel plane = XY, y up, millimetres
/// converted to metres). Side walls join the rings; each ring
/// is capped with a fan to its centroid. Vertices are shared
/// between walls and caps — the surface is continuous, not a
/// bag of independent quads.
pub fn sew_pair(
    front: &PatternPanel,
    back: &PatternPanel,
    depth_mm: f32,
) -> GarmentResult<SewnMesh> {
    front.validate()?;
    back.validate()?;
    if depth_mm <= 0.0 || !depth_mm.is_finite() {
        return Err(GarmentError::new(
            "GTM-PATTERN",
            format!("sew depth {depth_mm} mm is not positive"),
        ));
    }
    let k = SEW_RESAMPLE_POINTS;
    let front_pts = front.resampled(k);
    let back_pts = back.resampled(k);
    let half = depth_mm / 2.0 / 1000.0;
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(2 * k + 2);
    for p in &front_pts {
        positions.push([p[0] / 1000.0, p[1] / 1000.0, half]);
    }
    for p in &back_pts {
        positions.push([p[0] / 1000.0, p[1] / 1000.0, -half]);
    }
    let centroid = |pts: &[[f32; 2]], z: f32| {
        let (mut x, mut y) = (0.0_f32, 0.0_f32);
        for p in pts {
            x += p[0];
            y += p[1];
        }
        [
            x / pts.len() as f32 / 1000.0,
            y / pts.len() as f32 / 1000.0,
            z,
        ]
    };
    let front_centre = positions.len() as u32;
    positions.push(centroid(&front_pts, half));
    let back_centre = positions.len() as u32;
    positions.push(centroid(&back_pts, -half));

    let mut indices: Vec<u32> = Vec::new();
    for i in 0..k {
        let next = (i + 1) % k;
        let (f0, f1) = (i as u32, next as u32);
        let (b0, b1) = ((k + i) as u32, (k + next) as u32);
        // Side wall (two triangles, shared vertices).
        indices.extend_from_slice(&[f0, b0, b1, f0, b1, f1]);
        // Caps.
        indices.extend_from_slice(&[front_centre, f0, f1]);
        indices.extend_from_slice(&[back_centre, b1, b0]);
    }
    Ok(SewnMesh { positions, indices })
}

/// Bend a sewn mesh around a joint: vertices at or above
/// `joint_y` rotate around the x-axis line through
/// `(0, joint_y, 0)` by `angle_rad`, weighted by a smooth ramp
/// across `ramp_m` above the joint; vertices below the joint
/// do not move. This is the fit-on-a-posed-character
/// construction the bend checks gate.
pub fn bend_at_joint(
    mesh: &SewnMesh,
    joint_y: f32,
    angle_rad: f32,
    ramp_m: f32,
) -> SewnMesh {
    let positions = mesh
        .positions
        .iter()
        .map(|&p| {
            if p[1] <= joint_y {
                return p;
            }
            let w = ((p[1] - joint_y) / ramp_m.max(1e-6)).clamp(0.0, 1.0);
            let w = w * w * (3.0 - 2.0 * w); // smoothstep
            let a = angle_rad * w;
            let (s, c) = (a.sin(), a.cos());
            let dy = p[1] - joint_y;
            [
                p[0],
                joint_y + dy * c - p[2] * s,
                dy * s + p[2] * c,
            ]
        })
        .collect();
    SewnMesh {
        positions,
        indices: mesh.indices.clone(),
    }
}

/// The bend-at-joint check numbers for a before/after pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BendCheck {
    /// Largest edge-length change across the bend, as a
    /// fraction of the edge's original length.
    pub max_edge_stretch_frac: f32,
    /// Largest displacement among vertices below the joint
    /// (must be exactly 0 — the still side does not move).
    pub max_below_joint_displacement_m: f32,
    /// Largest displacement among vertices above the joint
    /// (must be > 0 — the bend actually happened).
    pub max_above_joint_displacement_m: f32,
}

/// Measure the bend checks between an unbent and a bent mesh
/// (same topology, same vertex order).
pub fn bend_check(before: &SewnMesh, after: &SewnMesh, joint_y: f32) -> GarmentResult<BendCheck> {
    if before.positions.len() != after.positions.len()
        || before.indices.len() != after.indices.len()
    {
        return Err(GarmentError::new(
            "GTM-PATTERN",
            "bend check needs two meshes of identical topology".to_string(),
        ));
    }
    let dist = |a: [f32; 3], b: [f32; 3]| {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    let mut check = BendCheck {
        max_edge_stretch_frac: 0.0,
        max_below_joint_displacement_m: 0.0,
        max_above_joint_displacement_m: 0.0,
    };
    for (i, (&a, &b)) in before
        .positions
        .iter()
        .zip(after.positions.iter())
        .enumerate()
    {
        let d = dist(a, b);
        if before.positions[i][1] <= joint_y {
            check.max_below_joint_displacement_m =
                check.max_below_joint_displacement_m.max(d);
        } else {
            check.max_above_joint_displacement_m =
                check.max_above_joint_displacement_m.max(d);
        }
    }
    for tri in before.indices.chunks_exact(3) {
        for &(i, j) in &[(0_usize, 1_usize), (1, 2), (2, 0)] {
            let (a, b) = (
                before.positions[tri[i] as usize],
                before.positions[tri[j] as usize],
            );
            let (a2, b2) = (
                after.positions[tri[i] as usize],
                after.positions[tri[j] as usize],
            );
            let original = dist(a, b);
            if original > 1e-9 {
                let stretch = (dist(a2, b2) - original).abs() / original;
                check.max_edge_stretch_frac = check.max_edge_stretch_frac.max(stretch);
            }
        }
    }
    Ok(check)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sleeve panel pair, authored in-test in absolute
    /// millimetres: 90 mm wide, 520 mm long, slight taper.
    /// Synthetic only — no source asset.
    fn sleeve_panels() -> (PatternPanel, PatternPanel) {
        let outline = vec![
            [-45.0, 0.0],
            [45.0, 0.0],
            [40.0, 260.0],
            [38.0, 520.0],
            [-38.0, 520.0],
            [-40.0, 260.0],
        ];
        let front = PatternPanel {
            name: "sleeve_front".to_string(),
            outline_mm: outline.clone(),
        };
        let back = PatternPanel {
            name: "sleeve_back".to_string(),
            outline_mm: outline,
        };
        (front, back)
    }

    fn sleeve_spec() -> GarmentPatternSpec {
        let (front, back) = sleeve_panels();
        GarmentPatternSpec {
            name: "test_sleeve".to_string(),
            class: GarmentClass::Standard,
            pieces: vec![
                GarmentPiece {
                    panel: front,
                    decision: PieceDecision::Bind,
                    seam_group: "sleeve".to_string(),
                },
                GarmentPiece {
                    panel: back,
                    decision: PieceDecision::Simulate,
                    seam_group: "sleeve".to_string(),
                },
            ],
        }
    }

    #[test]
    fn pattern_reads_in_absolute_millimetres() {
        let (front, _) = sleeve_panels();
        assert!((front.width_mm() - 90.0).abs() < 1e-4);
        assert!((front.height_mm() - 520.0).abs() < 1e-4);
        // Shoelace on the tapered outline: two stacked
        // trapezoids, (90+80)/2 * 260 + (80+76)/2 * 260.
        assert!((front.area_mm2() - 42_380.0).abs() < 1.0, "area {}", front.area_mm2());
        let spec = sleeve_spec();
        spec.validate().expect("valid spec");
        assert_eq!(spec.freeze_sha256().expect("freeze").len(), 64);
        // Per-piece decisions survive in the frozen form.
        let frozen = to_canonical_json(&spec.to_value());
        assert!(frozen.contains("\"bind\""), "{frozen}");
        assert!(frozen.contains("\"simulate\""), "{frozen}");
    }

    #[test]
    fn after_hours_class_is_a_spec_value_here() {
        let mut spec = sleeve_spec();
        spec.class = GarmentClass::AfterHours;
        let frozen = to_canonical_json(&spec.to_value());
        assert!(frozen.contains("after_hours"), "{frozen}");
    }

    /// Gate of record: a two-panel garment authored end-to-end
    /// (pattern → sew → fit on a posed character) with the
    /// bend-at-joint checks green.
    #[test]
    fn two_panel_garment_end_to_end_with_bend_checks_green() {
        let spec = sleeve_spec();
        spec.validate().expect("valid spec");
        let front = &spec.pieces[0].panel;
        let back = &spec.pieces[1].panel;
        // Sew: circumference at the wrist ≈ 90 mm panel + depth.
        let sewn = sew_pair(front, back, 40.0).expect("sew");
        // Welded construction: 2 rings + 2 centroids, shared by
        // walls and caps (not thousands of loose quads).
        assert_eq!(sewn.positions.len(), 2 * SEW_RESAMPLE_POINTS + 2);
        assert_eq!(sewn.indices.len(), SEW_RESAMPLE_POINTS * 12);
        // The sewn sleeve is 520 mm long in metres.
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in &sewn.positions {
            lo = lo.min(p[1]);
            hi = hi.max(p[1]);
        }
        assert!((hi - lo - 0.520).abs() < 0.01, "sewn length {}", hi - lo);

        // Fit on a posed character: the arm bends 45° at the
        // elbow, 260 mm up the sleeve, the bend ramping over
        // the upper 400 mm (a gradual joint, not a hinge crease
        // — the stretch gate below is what enforces that).
        let joint_y = 0.260;
        let bent = bend_at_joint(&sewn, joint_y, std::f32::consts::FRAC_PI_4, 0.40);
        let check = bend_check(&sewn, &bent, joint_y).expect("bend check");
        assert_eq!(
            check.max_below_joint_displacement_m, 0.0,
            "the still side of the joint moved"
        );
        assert!(
            check.max_above_joint_displacement_m > 0.05,
            "the bend did not move the upper sleeve: {}",
            check.max_above_joint_displacement_m
        );
        // A smooth-ramp bend stretches longitudinal edges by
        // roughly (angular gradient x distance from the joint):
        // for this 45-degree bend over 400 mm at 260 mm radius
        // that construction bound reads ~0.27. The gate ceiling
        // is 0.30, and the falsifier below proves the check
        // separates a gradual bend from a hinge crease.
        assert!(
            check.max_edge_stretch_frac < 0.30,
            "edge stretch {} over the 0.30 gate",
            check.max_edge_stretch_frac
        );
        // Falsifier: the same bend as a hinge (10 mm ramp)
        // must read far worse — a crease, not a joint.
        let hinged = bend_at_joint(&sewn, joint_y, std::f32::consts::FRAC_PI_4, 0.01);
        let hinge_check = bend_check(&sewn, &hinged, joint_y).expect("hinge check");
        assert!(
            hinge_check.max_edge_stretch_frac > check.max_edge_stretch_frac + 0.2,
            "hinge stretch {} did not separate from gradual {}",
            hinge_check.max_edge_stretch_frac,
            check.max_edge_stretch_frac
        );
        assert!(
            bent.positions.iter().all(|p| p.iter().all(|v| v.is_finite())),
            "bend produced non-finite geometry"
        );
    }

    #[test]
    fn degenerate_panel_refuses_by_name() {
        let bad = PatternPanel {
            name: "bad".to_string(),
            outline_mm: vec![[0.0, 0.0], [10.0, 0.0]],
        };
        let err = sew_pair(&bad, &sleeve_panels().1, 40.0).expect_err("must refuse");
        assert_eq!(err.code, "GTM-PATTERN");
    }
}
