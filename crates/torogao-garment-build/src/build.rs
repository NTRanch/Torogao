//! BUILD orchestration (design §2): LOFT → TRANSFER →
//! CENSUS → REPORT, and the deterministic GLB writer. Gate
//! failures refuse with their GWB-* code; when measurements
//! exist at the point of failure they are placed in the
//! caller's report sink so the evidence is never lost.

use serde_json::{json, Map, Value};
use torogao_meshfit::glb::GlbDocument;
use torogao_meshfit::glb_build::BinSink;
use torogao_meshfit::transfer;

use crate::body::BodySurface;
use crate::canonical::{freeze_a, sha256_hex};
use crate::draft::{Draft, DraftPanel};
use crate::error::{GwbError, GwbResult};
use crate::inputs::{AnchorsDoc, BodyDoc, Constants, MaterialsDoc, ResolvedDoc};

/// Hard bound for the station check: beyond this the body
/// GLB is simply the wrong body, whatever the re-derived
/// bar says (design §3.9 amendment, record §4).
pub const STATION_HARD_BAR_M: f64 = 0.050;

pub struct Thresholds {
    /// Station-check bar, re-derived from the measured
    /// residual distribution (record §4).
    pub station_bar_m: f64,
    pub note: String,
}

/// Output form of a build (AUTHORING-SPEC §4 change 3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OutputForm {
    /// One mesh whose primitives group the panels by
    /// material — the form of record. State-variant panels
    /// are drafted and gated with everything else but their
    /// triangles are not sewn in: a sewn outfit is one
    /// state of each piece.
    Sewn,
    /// One skinned mesh per panel (piece), state variants
    /// as separate meshes the outfit system swaps.
    Pieces,
}

impl OutputForm {
    pub fn as_str(&self) -> &'static str {
        match self {
            OutputForm::Sewn => "sewn",
            OutputForm::Pieces => "pieces",
        }
    }
}

/// Build-time options beyond the gate thresholds: the
/// clothing-harvest implementation surface (AUTHORING-SPEC
/// §4 changes 1, 3, 4, 5).
pub struct BuildOptions {
    pub form: OutputForm,
    /// Export-time material resolution table
    /// (`garment-materials/1`). When present, every style
    /// the garment uses must resolve to a material with an
    /// albedo texture, or the build refuses GWB-MATERIAL;
    /// when absent, materials stay id-only (the draft-gate
    /// form).
    pub materials: Option<MaterialsDoc>,
    /// Emit TEXCOORD_0 from the loft's ring
    /// parameterization. The off switch exists as the
    /// planted control for the U1 acceptance check: a
    /// UV-less build must fail it.
    pub uv: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        BuildOptions {
            form: OutputForm::Sewn,
            materials: None,
            uv: true,
        }
    }
}

pub struct BuildOutput {
    pub glb_bytes: Vec<u8>,
    pub draft_doc: Value,
    pub draft_freeze: String,
    pub report_doc: Value,
    pub report_freeze: String,
}

struct PanelGeometry {
    /// Welded vertex indices per ring.
    rings: Vec<Vec<usize>>,
    /// Triangle indices grouped for this panel.
    indices: Vec<u32>,
}

/// Per-panel clearance split by ring closure kind.
#[derive(Clone)]
pub struct PanelClearance {
    pub gated_min: f64,
    pub gated_sum: f64,
    pub gated_count: usize,
    pub hull_min: f64,
    pub hull_sum: f64,
    pub hull_count: usize,
}

impl Default for PanelClearance {
    fn default() -> Self {
        PanelClearance {
            gated_min: f64::MAX,
            gated_sum: 0.0,
            gated_count: 0,
            hull_min: f64::MAX,
            hull_sum: 0.0,
            hull_count: 0,
        }
    }
}

impl PanelClearance {
    pub fn gated_mean(&self) -> f64 {
        self.gated_sum / self.gated_count.max(1) as f64
    }
    pub fn hull_mean(&self) -> f64 {
        self.hull_sum / self.hull_count.max(1) as f64
    }
}

/// Station residuals of a candidate body document against a
/// body surface, for the best-match margin test.
pub fn station_residuals(
    body: &BodySurface,
    doc: &BodyDoc,
) -> Vec<(String, f64, f64, f64)> {
    let mut out = Vec::new();
    if let Some(stations) = doc.loaded.value.get("station_z").and_then(Value::as_object) {
        for (station, z) in stations {
            let Some(doc_c) = doc.quantity(station) else {
                continue;
            };
            let Some(z) = z.as_f64() else { continue };
            let classes = station_classes(station);
            let segments = crate::body::plane_segments(
                body,
                &crate::body::Plane {
                    origin: [0.0, z, 0.0],
                    normal: [0.0, 1.0, 0.0],
                },
            );
            let filtered = crate::body::filter_classes(&segments, &classes);
            let chains = crate::body::chain_segments(&filtered);
            // Frame from the chains' centroid.
            let mut c = [0.0; 3];
            let mut n = 0usize;
            for ch in &chains {
                for p in &ch.points {
                    c[0] += p[0];
                    c[1] += p[1];
                    c[2] += p[2];
                    n += 1;
                }
            }
            if n == 0 {
                continue;
            }
            let frame = crate::body::RingFrame {
                centre: [c[0] / n as f64, z, c[2] / n as f64],
                u: [1.0, 0.0, 0.0],
                v: [0.0, 0.0, 1.0],
            };
            if let Some((loop2d, _)) = crate::body::assemble_loop(&chains, &frame) {
                let measured = crate::body::perimeter(&loop2d);
                out.push((
                    station.clone(),
                    doc_c,
                    measured,
                    (measured - doc_c).abs(),
                ));
            }
        }
    }
    out
}

fn station_classes(station: &str) -> Vec<usize> {
    use crate::body::{CLASS_ARM_L, CLASS_ARM_R, CLASS_LEG_L, CLASS_LEG_R, CLASS_TORSO};
    if station.contains("hip") {
        vec![CLASS_TORSO, CLASS_LEG_L, CLASS_LEG_R]
    } else if station.contains("thigh") {
        vec![CLASS_LEG_L, CLASS_LEG_R]
    } else if station.contains("upper_arm") {
        vec![CLASS_ARM_L, CLASS_ARM_R]
    } else {
        vec![CLASS_TORSO]
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build(
    resolved: &ResolvedDoc,
    body_doc: &BodyDoc,
    anchors: Option<&AnchorsDoc>,
    body: &BodySurface,
    constants: &Constants,
    thresholds: &Thresholds,
    draft_override: Option<Draft>,
    options: &BuildOptions,
    report_sink: &mut Option<Value>,
) -> GwbResult<BuildOutput> {
    // Identity check: the body document must be the body
    // the resolved document was resolved against.
    if body_doc.id != resolved.body_id || body_doc.loaded.freeze != resolved.body_freeze {
        return Err(GwbError::freeze(format!(
            "body document `{}` (freeze {}) does not match the resolved document's \
             body reference `{}` (freeze {})",
            body_doc.id, body_doc.loaded.freeze, resolved.body_id, resolved.body_freeze
        )));
    }
    // Station check gate (design §3.3/§3.9 as amended): the
    // body GLB's sections must match the body document.
    let draft = match draft_override {
        Some(d) => d,
        None => crate::draft::draft(resolved, body_doc, anchors, body, constants)?,
    };
    for check in &draft.station_checks {
        if check.fused {
            // Fused-silhouette station (a sleeve's arm on a
            // fused body): the measured arc + chord is not
            // the document's free-tube circumference; the
            // check is recorded in the fit report but does
            // not gate. Wrong-body discrimination rides on
            // the unfused stations and the candidate margin.
            continue;
        }
        let residual = (check.measured_m - check.doc_m).abs();
        if residual > thresholds.station_bar_m || residual > STATION_HARD_BAR_M {
            return Err(GwbError::new(
                "GWB-BODY-MISMATCH",
                format!(
                    "station check failed at `{}`: body document circumference {:.4} m vs \
                     body GLB section {:.4} m (residual {:.4} m over bar {:.4} m) — \
                     the GLB is not the document's body",
                    check.station, check.doc_m, check.measured_m, residual,
                    thresholds.station_bar_m
                ),
            ));
        }
    }

    let draft_doc = draft.to_doc(
        resolved,
        body_doc,
        &body.file_sha256,
        anchors.map(|a| a.loaded.freeze.as_str()),
        constants,
    );
    let draft_freeze = freeze_a(&draft_doc);

    // State-variant sanity (AUTHORING-SPEC A2): a variant
    // panel must name a base panel that exists and is not
    // itself a variant.
    for panel in &draft.panels {
        if let Some(base) = &panel.variant_of {
            let base_panel = draft.panels.iter().find(|p| &p.name == base);
            match base_panel {
                None => {
                    return Err(GwbError::field(format!(
                        "panel `{}` declares variant_of `{}`, which is not a panel of this draft",
                        panel.name, base
                    )));
                }
                Some(bp) if bp.variant_of.is_some() => {
                    return Err(GwbError::field(format!(
                        "panel `{}` declares variant_of `{}`, which is itself a variant",
                        panel.name, base
                    )));
                }
                _ => {}
            }
        }
    }

    // Material resolution is validated before any geometry
    // work (AUTHORING-SPEC §4 change 5): with a materials
    // document in hand, every style the garment uses must
    // resolve to a textured material, by name.
    let materials = distinct_styles(&draft.panels);
    if let Some(doc) = &options.materials {
        for style in &materials {
            match doc.style(style) {
                None => {
                    return Err(GwbError::new(
                        "GWB-MATERIAL",
                        format!(
                            "style `{style}` has no entry in the materials document \
                             (freeze {})",
                            doc.loaded.freeze
                        ),
                    ));
                }
                Some(ms) if ms.albedo.is_none() => {
                    return Err(GwbError::new(
                        "GWB-MATERIAL",
                        format!(
                            "style `{style}` resolves without an albedo texture; \
                             publish-grade export requires one (AUTHORING-SPEC M1)"
                        ),
                    ));
                }
                _ => {}
            }
        }
    }

    // ---- LOFT ----
    let grid = constants.glb_weld_grid_m;
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut vert_home: Vec<(usize, usize)> = Vec::new(); // (panel, ring)
    let mut weld: std::collections::HashMap<(i64, i64, i64), usize> =
        std::collections::HashMap::new();
    let mut panel_geoms: Vec<PanelGeometry> = Vec::new();
    for (pi, panel) in draft.panels.iter().enumerate() {
        let mut rings_idx: Vec<Vec<usize>> = Vec::new();
        for (ri, ring) in panel.rings.iter().enumerate() {
            let mut row = Vec::with_capacity(ring.points.len());
            for p in &ring.points {
                let f = [p[0] as f32, p[1] as f32, p[2] as f32];
                let key = (
                    (f[0] as f64 / grid).round() as i64,
                    (f[1] as f64 / grid).round() as i64,
                    (f[2] as f64 / grid).round() as i64,
                );
                let idx = *weld.entry(key).or_insert_with(|| {
                    verts.push(f);
                    vert_home.push((pi, ri));
                    verts.len() - 1
                });
                row.push(idx);
            }
            rings_idx.push(row);
        }
        let mut indices: Vec<u32> = Vec::new();
        for k in 0..panel.rings.len().saturating_sub(1) {
            let count = panel.rings[k].points.len();
            let top_i = if panel.kind == "wrap" { count } else { count - 1 };
            for i in 0..top_i {
                let i2 = if panel.kind == "wrap" {
                    (i + 1) % count
                } else {
                    i + 1
                };
                let a = rings_idx[k][i] as u32;
                let b = rings_idx[k][i2] as u32;
                let c = rings_idx[k + 1][i2] as u32;
                let d = rings_idx[k + 1][i] as u32;
                indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
        panel_geoms.push(PanelGeometry {
            rings: rings_idx,
            indices,
        });
    }
    // ---- CONFORM (L-201 cure): signed volumetric fit ----
    let conform = conform_to_body(&mut verts, &panel_geoms, body);
    eprintln!(
        "garment-build: CONFORM displaced {} verts, max {:.4} m, {} passes, residual signed min {:.4} m",
        conform.displaced, conform.max_displacement_m, conform.passes, conform.residual_min_m
    );

    // Normals (area-weighted), then per-panel outward flip.
    // The flip decision is recorded per panel: the strip
    // refinement below rebuilds panel indices and re-applies
    // it, so a flipped panel stays flipped.
    let mut panel_flipped: Vec<bool> = vec![false; draft.panels.len()];
    let mut normals = compute_normals(&verts, &panel_geoms);
    for (pi, panel) in draft.panels.iter().enumerate() {
        let mut dot_sum = 0.0f64;
        for (ri, ring) in panel.rings.iter().enumerate() {
            for (vi, &idx) in panel_geoms[pi].rings[ri].iter().enumerate() {
                let p = panel.rings[ri].points[vi];
                let radial = crate::body::sub(p, ring.frame.centre);
                let n = normals[idx];
                dot_sum += (n[0] as f64) * radial[0]
                    + (n[1] as f64) * radial[1]
                    + (n[2] as f64) * radial[2];
            }
        }
        if dot_sum < 0.0 {
            panel_flipped[pi] = true;
            for tri in panel_geoms[pi].indices.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
        }
    }
    // ---- LOFT STRIP REFINEMENT (L-212 cure) ----
    // The loft joins consecutive rings with one ruled quad
    // strip per segment; on a curved body the strip's
    // interior cuts inside the offset surface between the
    // rings while every ring vertex reads clean (the
    // densified class, L-212). Refine each strip with
    // intermediate rows interpolated between the rings and
    // snapped onto the body-offset surface at the
    // interpolated signed clearance of their parents, until
    // the strip's densified samples clear the floor under
    // the builder's own measure. Ring vertices are never
    // moved: refinement only inserts vertices.
    let wrap_flags: Vec<bool> = draft
        .panels
        .iter()
        .map(|p| p.kind == "wrap")
        .collect();
    let strip_stats = refine_loft_strips(
        &mut verts,
        &mut vert_home,
        &mut panel_geoms,
        &wrap_flags,
        &panel_flipped,
        body,
        grid,
    );
    eprintln!(
        "garment-build: STRIP-REFINE subdivided {} strips (max x{}), inserted {} verts, worst strip sample {:+.4} m",
        strip_stats.strips_refined,
        strip_stats.max_subdiv,
        strip_stats.inserted,
        strip_stats.worst_sample_m
    );
    normals = compute_normals(&verts, &panel_geoms);
    // Zero normals (degenerate neighbourhoods) fall back to
    // the radial direction of their home ring.
    for (idx, n) in normals.iter_mut().enumerate() {
        if n.iter().all(|v| *v == 0.0) {
            let (pi, ri) = vert_home[idx];
            let c = draft.panels[pi].rings[ri].frame.centre;
            let p = verts[idx];
            let r = crate::body::normalize([
                p[0] as f64 - c[0],
                p[1] as f64 - c[1],
                p[2] as f64 - c[2],
            ]);
            *n = [r[0] as f32, r[1] as f32, r[2] as f32];
        }
    }

    // ---- TRANSFER (meshfit S3, Wrap W-5) ----
    let base = body.as_primitive();
    let target = torogao_meshfit::geom::PrimitiveData {
        positions: verts.clone(),
        normals: None,
        uvs: None,
        indices: Vec::new(),
        joints: None,
        weights: None,
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    };
    let base_hash = torogao_meshfit::hash::geometry_hash(&base.positions, &base.indices);
    let correspondence = transfer::build_correspondence(&base, &target, &base_hash)
        .map_err(|e| GwbError::new("GWB-FIT", format!("correspondence: {e}")))?;
    let transferred = transfer::transfer_weights(&base, &correspondence)
        .map_err(|e| GwbError::new("GWB-FIT", format!("weight transfer: {e}")))?;
    // Sampled-multiset masses: the denominator the garment
    // can honestly be judged against (record §4).
    let joint_count = body.joint_names.len();
    let mut sampled_mass = vec![0.0f64; joint_count];
    let mut garment_mass = vec![0.0f64; joint_count];
    for (vi, &src) in correspondence.nearest_base_vertex.iter().enumerate() {
        let brow = base.weights.as_ref().unwrap()[src as usize];
        let bjoint = base.joints.as_ref().unwrap()[src as usize];
        for k in 0..4 {
            sampled_mass[bjoint[k] as usize] += brow[k] as f64;
            garment_mass[transferred.joints[vi][k] as usize] +=
                transferred.weights[vi][k] as f64;
        }
    }
    let mut max_delta_ratio = 0.0f64;
    let mut worst_joint = String::new();
    for j in 0..joint_count {
        if sampled_mass[j] > 0.0 {
            let ratio = (garment_mass[j] - sampled_mass[j]).abs() / sampled_mass[j];
            if ratio > max_delta_ratio {
                max_delta_ratio = ratio;
                worst_joint = body.joint_names[j].clone();
            }
        }
    }
    if max_delta_ratio > 0.05 {
        return Err(GwbError::new(
            "GWB-FIT",
            format!(
                "weight transfer: joint `{worst_joint}` loses {:.2}% of its sampled weight \
                 mass (bar 5%)",
                max_delta_ratio * 100.0
            ),
        ));
    }
    for (vi, row) in transferred.weights.iter().enumerate() {
        let sum: f32 = row.iter().sum();
        if (sum - 1.0).abs() > 1e-3 {
            return Err(GwbError::new(
                "GWB-FIT",
                format!("weight transfer: vertex {vi} weights sum to {sum}, not 1"),
            ));
        }
    }

    // ---- Seam gaps on the lofted mesh ----
    let mut seam_measurements: Vec<(String, String, String, String, f64)> = Vec::new();
    for pair in &draft.sewing {
        let pa = draft
            .panels
            .iter()
            .position(|p| p.name == pair.a_panel)
            .unwrap();
        let pb = draft
            .panels
            .iter()
            .position(|p| p.name == pair.b_panel)
            .unwrap();
        let ea = edge_points(&panel_geoms[pa], &draft.panels[pa], pair.a_edge, &verts);
        let eb = edge_points(&panel_geoms[pb], &draft.panels[pb], pair.b_edge, &verts);
        let gap = nearest_gap(&ea, &eb);
        seam_measurements.push((
            pair.a_panel.clone(),
            pair.a_edge.to_string(),
            pair.b_panel.clone(),
            pair.b_edge.to_string(),
            gap,
        ));
        if gap > constants.seam_gap_bar_m {
            return Err(GwbError::new(
                "GWB-SEAM-GAP",
                format!(
                    "sewn-required edge {}:{} to {}:{} misses by {:.4} m (bar {:.4} m)",
                    pair.a_panel, pair.a_edge, pair.b_panel, pair.b_edge, gap,
                    constants.seam_gap_bar_m
                ),
            ));
        }
    }

    // ---- Clearance against the body surface ----
    // Gated stats cover vertices on surface-true rings
    // (single / chord / hull-contained closures). Vertices on
    // hull-bridged rings are reported separately: the bridge
    // is a declared silhouette approximation and its clearance
    // profile is a property of the approximation, not of the
    // fit (record §4 amendment).
    let clearance = measure_clearance(&verts, body);
    // Per-shell floor (builder census fix, 2026-12-06;
    // BIND-REPORT-AREOLA section 8, root fix (ii)): the
    // fit floor is judged per shell at sub-shell corners,
    // not by the merged-soup M0 alone -- M0 read Prima's
    // areola groove +0.8..+4.4 mm clear where the
    // volumetric truth was -1.2..-7.2 mm, and the Torso
    // boundary-loop triplet feasible while they sat
    // -18.7..-23.0 mm inside the Torso volume. The gate's
    // per-vertex floor is the worse of the M0 reading and
    // the arbitrated per-shell census reading, and an
    // arbitrated-inside vertex fails the gate outright,
    // naming its shell.
    let clearance = {
        let grid = SoupGrid::build(body);
        let shells = shell_set(body);
        let tri_shell = tri_shell_map(body, &shells);
        let (per_shell, flips, flip_worst) =
            arbitrated_census(&grid, body, &shells, &tri_shell, &verts);
        if flips > 0 {
            let (w, name) = flip_worst.unwrap();
            return Err(GwbError::new(
                "GWB-FIT",
                format!(
                    "clearance gate: {flips} vertex(es) volumetrically inside shell \
                     `{name}` under winding+parity arbitration (worst {w:.4} m) that \
                     the closest-triangle measures read clear -- bind-position \
                     penetration (builder census fix, 2026-12-06)"
                ),
            ));
        }
        clearance
            .iter()
            .zip(per_shell.iter())
            .map(|(m0, ps)| m0.min(ps.signed_m))
            .collect::<Vec<f64>>()
    };
    let mut panel_clearance: Vec<PanelClearance> = Vec::new();
    for (pi, panel) in draft.panels.iter().enumerate() {
        let mut pc = PanelClearance::default();
        for (idx, home) in vert_home.iter().enumerate() {
            if home.0 != pi {
                continue;
            }
            let d = clearance[idx];
            // Gated bucket: surface-true rings only (Single,
            // HullContained). Hull rings bridge between
            // regions and Chord rings contain construction
            // chords through the body; both are reported in
            // the second bucket, not gated.
            if matches!(
                panel.rings[home.1].closure,
                crate::body::Closure::Hull | crate::body::Closure::Chord
            ) {
                pc.hull_min = pc.hull_min.min(d);
                pc.hull_sum += d;
                pc.hull_count += 1;
            } else {
                pc.gated_min = pc.gated_min.min(d);
                pc.gated_sum += d;
                pc.gated_count += 1;
            }
        }
        panel_clearance.push(pc);
    }

    // ---- UV generation + tangents (AUTHORING-SPEC §4
    // changes 1 and 4) ----
    // UVs are a function of the finished panel geometry
    // (post-CONFORM positions): u is the arc-length
    // fraction around each ring, v the span fraction along
    // the panel, packed per panel into one shared atlas.
    let panel_uvs = if options.uv {
        Some(panel_uv_layout(&draft, &panel_geoms, &verts))
    } else {
        None
    };
    let shared_uvs: Option<Vec<[f32; 2]>> = panel_uvs
        .as_ref()
        .map(|pu| shared_uv_array(pu, &panel_geoms, &vert_home));
    // Tangents ride on the material set (bar G3): they are
    // generated when a resolved material declares a normal
    // map — which requires UVs to derive them from.
    let tangents_wanted = options.materials.as_ref().is_some_and(|doc| {
        materials
            .iter()
            .any(|s| doc.style(s).is_some_and(|ms| ms.normal.is_some()))
    });
    let panel_tangents = if tangents_wanted && panel_uvs.is_some() {
        Some(compute_panel_tangents(
            &panel_geoms,
            &verts,
            &normals,
            panel_uvs.as_ref().unwrap(),
        ))
    } else {
        None
    };
    let shared_tangents: Option<Vec<[f32; 4]>> = panel_tangents
        .as_ref()
        .map(|pt| shared_tangent_array(pt, &vert_home, &normals));

    // ---- GLB assembly ----
    let glb = assemble_glb(
        body,
        &draft,
        &panel_geoms,
        &materials,
        &verts,
        &normals,
        &transferred.joints,
        &transferred.weights,
        shared_uvs.as_deref(),
        shared_tangents.as_deref(),
        panel_uvs.as_deref(),
        panel_tangents.as_deref(),
        options.materials.as_ref(),
        options.form,
        &draft_freeze,
        resolved,
        body_doc,
        constants,
        None, // report freeze filled below via placeholder pass
    )?;

    // ---- CENSUS of the assembled GLB ----
    let census = census_glb(&glb, body, options.form, draft.panels.len(), options.uv)?;
    let tri_count: usize = panel_geoms.iter().map(|g| g.indices.len() / 3).sum();

    // ---- REPORT ----
    let report = make_report(
        resolved,
        body_doc,
        anchors,
        body,
        constants,
        thresholds,
        &draft,
        &draft_freeze,
        &panel_clearance,
        &seam_measurements,
        max_delta_ratio,
        &census,
        verts.len(),
        tri_count,
        &panel_geoms,
        &vert_home,
        options,
        panel_uvs.as_deref(),
        panel_tangents.is_some(),
    );
    let report_freeze = freeze_a(&report);
    *report_sink = Some(report.clone());

    // Re-assemble with the report freeze embedded (census
    // counts do not depend on extras, so the census stands).
    let glb = assemble_glb(
        body,
        &draft,
        &panel_geoms,
        &materials,
        &verts,
        &normals,
        &transferred.joints,
        &transferred.weights,
        shared_uvs.as_deref(),
        shared_tangents.as_deref(),
        panel_uvs.as_deref(),
        panel_tangents.as_deref(),
        options.materials.as_ref(),
        options.form,
        &draft_freeze,
        resolved,
        body_doc,
        constants,
        Some(&report_freeze),
    )?;
    let census2 = census_glb(&glb, body, options.form, draft.panels.len(), options.uv)?;
    if census2 != census {
        return Err(GwbError::new(
            "GWB-CENSUS",
            "output census changed when the report freeze was embedded".into(),
        ));
    }

    // Clearance gate (L-201 cure): the SIGNED full-surface
    // measurement gates EVERY panel on its worst vertex,
    // over all rings. Compressive drafting (a wrap panel
    // drafted under the station circumference) and
    // hull/chord ring closures are section-plane
    // properties; neither licenses a vertex sitting inside
    // the body volume, which is what the pre-cure gate's
    // compressive exemption and surface-true-only bucket
    // allowed Prima's blouse to do. The legacy mean band
    // still applies to the surface-true bucket of
    // non-compressive panels.
    for (pi, panel) in draft.panels.iter().enumerate() {
        let pc = &panel_clearance[pi];
        let mut all_min = f64::MAX;
        if pc.gated_count > 0 {
            all_min = all_min.min(pc.gated_min);
        }
        if pc.hull_count > 0 {
            all_min = all_min.min(pc.hull_min);
        }
        if all_min < 0.0005 {
            return Err(GwbError::new(
                "GWB-FIT",
                format!(
                    "clearance gate: panel `{}` signed min {:.4} m over all rings \
                     (bar >= 0.0005 m) — volumetric penetration or sub-bar clearance",
                    panel.name, all_min
                ),
            ));
        }
        let compressive = panel.kind == "wrap"
            && body_doc
                .quantity(&panel.station)
                .map(|c| panel.target_m < c * 0.999)
                .unwrap_or(false);
        if compressive || pc.gated_count == 0 {
            continue;
        }
        let (min, mean) = (pc.gated_min, pc.gated_mean());
        if min < 0.0005 || !(0.001..=0.010).contains(&mean) {
            return Err(GwbError::new(
                "GWB-FIT",
                format!(
                    "clearance gate: panel `{}` min {:.4} m / mean {:.4} m outside \
                     min >= 0.0005, mean in [0.001, 0.010]",
                    panel.name, min, mean
                ),
            ));
        }
    }

    Ok(BuildOutput {
        glb_bytes: glb,
        draft_doc,
        draft_freeze,
        report_doc: report,
        report_freeze,
    })
}

/// Clearance floor for strip refinement: a strip is
/// accepted at the first subdivision whose densified
/// samples (edge midpoints + triangle centroids — the
/// estate densified check's sampling, L-212) AND whose
/// inserted vertices all clear this signed distance
/// under the builder's own measure. The floor is the
/// builder's own clearance-gate bar, so a strip accepted
/// here cannot trip that gate with its inserted verts.
const STRIP_SAMPLE_FLOOR_M: f64 = 0.0005;

/// Subdivision ladder per strip (sub-strips per ring gap),
/// tried in order; bounded by construction.
const STRIP_SUBDIVS: [usize; 7] = [1, 2, 4, 8, 16, 32, 64];

struct StripRefineStats {
    strips_refined: usize,
    max_subdiv: usize,
    inserted: usize,
    worst_sample_m: f64,
}

fn weld_key(p: &[f32; 3], grid: f64) -> (i64, i64, i64) {
    (
        (p[0] as f64 / grid).round() as i64,
        (p[1] as f64 / grid).round() as i64,
        (p[2] as f64 / grid).round() as i64,
    )
}

/// Intermediate rows between ring rows `ra` and `rb` at
/// subdivision `n`: each point is the linear interpolation
/// of its two parents, snapped onto the body-offset
/// surface at the interpolated signed clearance
/// tau(t) = ca + (cb - ca) * t of the parents (surface-
/// snapped interpolation). The snap projects along the
/// closest body triangle's normal from its closest point,
/// using the builder's own clearance sample.
fn snapped_rows(
    verts: &[[f32; 3]],
    body: &BodySurface,
    ra: &[usize],
    rb: &[usize],
    ca: &[f64],
    cb: &[f64],
    n: usize,
) -> Vec<Vec<[f32; 3]>> {
    let mut raw: Vec<[f32; 3]> = Vec::new();
    for s in 1..n {
        let t = s as f64 / n as f64;
        for j in 0..ra.len() {
            let a = verts[ra[j]];
            let b = verts[rb[j]];
            raw.push([
                (a[0] as f64 + (b[0] as f64 - a[0] as f64) * t) as f32,
                (a[1] as f64 + (b[1] as f64 - a[1] as f64) * t) as f32,
                (a[2] as f64 + (b[2] as f64 - a[2] as f64) * t) as f32,
            ]);
        }
    }
    if raw.is_empty() {
        return Vec::new();
    }
    let samples = measure_signed_clearance(&raw, body);
    let count = ra.len();
    let mut rows: Vec<Vec<[f32; 3]>> = Vec::new();
    for s in 1..n {
        let t = s as f64 / n as f64;
        let mut row: Vec<[f32; 3]> = Vec::with_capacity(count);
        for j in 0..count {
            let p = raw[(s - 1) * count + j];
            let smp = &samples[(s - 1) * count + j];
            let tau = ca[j] + (cb[j] - ca[j]) * t;
            let nl = (smp.normal[0].powi(2)
                + smp.normal[1].powi(2)
                + smp.normal[2].powi(2))
            .sqrt();
            if nl < 1e-12 {
                row.push(p);
            } else {
                row.push([
                    (smp.closest[0] + smp.normal[0] / nl * tau) as f32,
                    (smp.closest[1] + smp.normal[1] / nl * tau) as f32,
                    (smp.closest[2] + smp.normal[2] / nl * tau) as f32,
                ]);
            }
        }
        rows.push(row);
    }
    rows
}



/// Rounds of offset-surface relaxation for one strip's
/// intermediate rows.
const STRIP_RELAX_ROUNDS: usize = 24;

/// Offset-surface relaxation of a strip's intermediate
/// rows (positions; the parent rows are fixed). Plain
/// snapping projects each interpolated point to its
/// closest body triangle independently; where a strip
/// crosses a section-character transition (an armhole
/// span ring to a torso-only ring), neighbouring columns
/// land on opposite branches of the body (front and back
/// of the arm mass) and the sheet spears through the mass
/// between them — no per-point projection can cure that,
/// because the intermediate outline is a different
/// outline, not a blend of the two parameterizations.
/// Relaxation lets the sheet flow on the offset surface:
/// each interior point is repeatedly replaced by the mean
/// of its grid neighbours, re-snapped to its own target
/// clearance tau(t). Neighbour attraction pulls stray
/// points back onto their neighbours' branch and evens
/// the sheet out along the surface; the parent rings
/// never move. Jacobi updates (double-buffered) keep the
/// result deterministic.
fn relax_strip_rows(
    mids: &[Vec<[f32; 3]>],
    pa: &[[f32; 3]],
    pb: &[[f32; 3]],
    ca: &[f64],
    cb: &[f64],
    n: usize,
    wrap: bool,
    body: &BodySurface,
) -> Vec<Vec<[f32; 3]>> {
    if mids.is_empty() {
        return Vec::new();
    }
    let count = pa.len();
    let mut grid: Vec<Vec<[f32; 3]>> = Vec::with_capacity(n + 1);
    grid.push(pa.to_vec());
    grid.extend(mids.iter().cloned());
    grid.push(pb.to_vec());
    for _round in 0..STRIP_RELAX_ROUNDS {
        // Jacobi neighbour means for interior points.
        let mut next: Vec<Vec<[f32; 3]>> = grid.clone();
        for s in 1..n {
            for j in 0..count {
                let mut acc = [0.0f64; 3];
                let mut k = 0.0f64;
                let mut add = |p: [f32; 3]| {
                    acc[0] += p[0] as f64;
                    acc[1] += p[1] as f64;
                    acc[2] += p[2] as f64;
                    k += 1.0;
                };
                add(grid[s - 1][j]);
                add(grid[s + 1][j]);
                if wrap {
                    add(grid[s][(j + count - 1) % count]);
                    add(grid[s][(j + 1) % count]);
                } else {
                    if j > 0 {
                        add(grid[s][j - 1]);
                    }
                    if j + 1 < count {
                        add(grid[s][j + 1]);
                    }
                }
                next[s][j] = [
                    (acc[0] / k) as f32,
                    (acc[1] / k) as f32,
                    (acc[2] / k) as f32,
                ];
            }
        }
        // Re-snap every interior point to its target
        // clearance, one batched measure per round.
        let mut flat: Vec<[f32; 3]> = Vec::with_capacity((n - 1) * count);
        for s in 1..n {
            flat.extend_from_slice(&next[s]);
        }
        let samples = measure_signed_clearance(&flat, body);
        for s in 1..n {
            let t = s as f64 / n as f64;
            for j in 0..count {
                let smp = &samples[(s - 1) * count + j];
                let tau = ca[j] + (cb[j] - ca[j]) * t;
                let nl = (smp.normal[0].powi(2)
                    + smp.normal[1].powi(2)
                    + smp.normal[2].powi(2))
                .sqrt();
                if nl >= 1e-12 {
                    next[s][j] = [
                        (smp.closest[0] + smp.normal[0] / nl * tau) as f32,
                        (smp.closest[1] + smp.normal[1] / nl * tau) as f32,
                        (smp.closest[2] + smp.normal[2] / nl * tau) as f32,
                    ];
                }
            }
        }
        grid = next;
    }
    grid[1..n].to_vec()
}

/// Signed clearances of one candidate strip sheet,
/// under the builder's own measure: (minimum over the
/// inserted (interior) vertices, minimum over the
/// densified samples — edge midpoints + triangle
/// centroids of every sub-strip triangle, the sampling
/// the estate's densified check reads). The vertex
/// minimum is what the builder's clearance gate will
/// read; the sample minimum is the densified verdict.
fn strip_mins(rows: &[Vec<[f32; 3]>], wrap: bool, body: &BodySurface) -> (f64, f64) {
    let mut pts: Vec<[f32; 3]> = Vec::new();
    for row in rows.iter().skip(1).take(rows.len().saturating_sub(2)) {
        pts.extend_from_slice(row);
    }
    let nverts = pts.len();
    for k in 0..rows.len().saturating_sub(1) {
        let count = rows[k].len();
        let top_i = if wrap { count } else { count - 1 };
        for i in 0..top_i {
            let i2 = if wrap { (i + 1) % count } else { i + 1 };
            let a = rows[k][i];
            let b = rows[k][i2];
            let c = rows[k + 1][i2];
            let d = rows[k + 1][i];
            for tri in [[a, b, c], [a, c, d]] {
                let [p, q, r] = tri;
                pts.push([
                    (p[0] + q[0]) / 2.0,
                    (p[1] + q[1]) / 2.0,
                    (p[2] + q[2]) / 2.0,
                ]);
                pts.push([
                    (q[0] + r[0]) / 2.0,
                    (q[1] + r[1]) / 2.0,
                    (q[2] + r[2]) / 2.0,
                ]);
                pts.push([
                    (r[0] + p[0]) / 2.0,
                    (r[1] + p[1]) / 2.0,
                    (r[2] + p[2]) / 2.0,
                ]);
                pts.push([
                    (p[0] + q[0] + r[0]) / 3.0,
                    (p[1] + q[1] + r[1]) / 3.0,
                    (p[2] + q[2] + r[2]) / 3.0,
                ]);
            }
        }
    }
    if pts.is_empty() {
        return (f64::MAX, f64::MAX);
    }
    let ms = measure_signed_clearance(&pts, body);
    let vmin = ms[..nverts]
        .iter()
        .map(|s| s.signed_m)
        .fold(f64::MAX, f64::min);
    let smin = ms[nverts..]
        .iter()
        .map(|s| s.signed_m)
        .fold(f64::MAX, f64::min);
    (vmin, smin)
}

/// Refine every panel's loft strips in place. Ring rows
/// keep their vertex indices (drift 0 at ring verts by
/// construction); accepted intermediate rows are appended
/// through the same weld grid the loft uses, homed to
/// (panel, the strip's lower ring) so the clearance
/// buckets and the normal fallback treat them as members
/// of that ring's span. Panel indices are rebuilt with
/// the loft's own triangulation rule, re-applying the
/// recorded outward-flip decision per panel.

// ---------------------------------------------------------------------
// CORRIDOR BAND — the per-shell (G4) fit-tranche cure.
//
// The strip ladder refines against the merged-soup signed
// measure (M0): the closest body triangle overall, signed by
// that triangle's local normal. The G4 gate reads per-shell
// (per_shell_clearance): inside a shell is a volumetric fact
// (closest-signed negative AND winding number over one half).
// The two measures diverge on the estate's split factory
// shells — a strip can be M0-clean and still carry densified
// samples inside a shell (Prima's blouse Torso band: present
// at bind, pose-invariant, vertex census clean — a static
// mesh-resolution sag of flat chords against a faceted
// shell, spans whose merged-soup snap target is the wrong
// patch of the shell the sheet rides on, and sub-shells
// protruding through the riding shell's offset surface).
//
// This pass runs after the ladder, per strip, on the ladder's
// chosen sheet, and is judged throughout by the gate's own
// per-shell census. A sheet that already passes is returned
// untouched — the pass is a no-op wherever the gate passes,
// so garments without the defect build byte-identically.
// A failing sheet is repaired in two phases:
//
// 1. Subdivision on the builder's own placement. Rounds
//    of uniform row halving, inserted rows placed by the
//    builder's own M0 snap (the ladder's placement, whose
//    vertices are M0-feasible by construction — they sit
//    on the ladder's offset surface at the interpolated
//    clearance), censused per round under the gate's
//    per-shell measure. The best censused sheet is kept
//    and handed to phase 2. (Column gaps are never split:
//    the loft rebuild requires uniform row lengths across
//    the panel's shared rings; along-ring failures are
//    phase 2's to lift.)
//
// 2. Three-stage polish. Stage A polishes the
//    per-shell census alone: every negative sample
//    displaces its support vertices along the
//    implicated shell's outward normal at the sample's
//    closest point, by the measured deficit plus a
//    small margin, damped (with a slack target above
//    the bar, so stage B has room to work). Stage B
//    then lifts the vertices stage A left under the
//    builder's M0 floor, each lift sample-preserving:
//    it lands only where the vertex and every sample
//    it supports stay per-shell clear, along the wedge
//    bisector, the M0 normal, or the iterated-
//    projection target, with cross-neighbour patch
//    lifts for vertices that cannot move alone, and
//    blame-driven row splits when a vertex's blockers
//    sit a row-gap away. Stage C slides the vertices
//    still under the floor along their local span
//    direction to their own best M0 reading -- the
//    facet plane shadow is a band across the span, and
//    the slide is how a vertex leaves it; stage A
//    re-cleans the samples the slides break. The
//    stages cycle until a sheet passes both measures,
//    or the cycle budget ends. Inserted
//    vertices are freely movable; the loft's original
//    ring vertices move only when a negative sample's
//    support is entirely ring vertices — a ring edge
//    whose own chord cuts the shell, whose midpoint no
//    inserted vertex can influence — and those ring
//    moves are written back to the shared vertex list,
//    so the neighbouring strips and the panel outline
//    see one geometry. Blame-driven row splits resume a
//    stalled stage A with fresh movable vertices.
//    Iterations are bounded and the best sheet seen is
//    kept.
//
// Adoption requires the repaired sheet to pass BOTH of
// the builder's gates as the builder applies them: the
// per-shell census outright (G4), and every vertex over
// the M0 floor (the GWB-FIT clearance gate). Otherwise
// the ladder sheet stands — reported,
// never worsened, the builder's standing discipline.
// ---------------------------------------------------------------------

const BAND_MAX_ROUNDS: usize = 6;
const BAND_MAX_ROWS: usize = 257;
const BAND_AB_CYCLES: usize = 10;
const BAND_STAGE_A: usize = 48;
const BAND_WEDGE_M: f64 = 0.0015;
const BAND_TARGET_M: f64 = 0.0004;
const BAND_B_SPLITS: usize = 3;
const BAND_GUARD_MARGIN_M: f64 = 0.0002;
const BAND_SPLIT_CYCLES: usize = 3;
const BAND_COHERENCE_M: f64 = 0.008;
const BAND_MARGIN_M: f64 = 0.0001;
const BAND_DAMPING: f64 = 0.8;

struct BandCtx {
    grid: SoupGrid,
    shells: ShellSet,
    tri_shell: Vec<u32>,
}

impl BandCtx {
    fn build(body: &BodySurface) -> BandCtx {
        let shells = shell_set(body);
        let tri_shell = tri_shell_map(body, &shells);
        BandCtx {
            grid: SoupGrid::build(body),
            shells,
            tri_shell,
        }
    }
}

fn band_debug() -> bool {
    std::env::var_os("GWB_BAND_DEBUG").is_some()
}

fn band_vsub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn band_vcross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// One densified sample of a sheet: its position and its
/// SUPPORT — the sheet vertices the sample's position is
/// a function of (a vertex sample: itself; an edge
/// midpoint: the edge's two endpoints; a centroid: the
/// triangle's three vertices). Push-out displaces exactly
/// the support: moving every support vertex by a vector
/// moves the sample by the same vector.
struct BandSample {
    pt: [f32; 3],
    support: Vec<(usize, usize)>,
}

/// The densified sample set of a sheet (rows of points),
/// the gate's own set: every interior vertex, plus each
/// triangle's three edge midpoints and centroid.
fn band_sheet_samples(sheet: &[Vec<[f32; 3]>], wrap: bool) -> Vec<BandSample> {
    let f = |p: [f32; 3]| [p[0] as f64, p[1] as f64, p[2] as f64];
    let g = |p: [f64; 3]| [p[0] as f32, p[1] as f32, p[2] as f32];
    let mut samples: Vec<BandSample> = Vec::new();
    if sheet.len() > 2 {
        for (r, row) in sheet.iter().enumerate().skip(1).take(sheet.len() - 2) {
            for (c, p) in row.iter().enumerate() {
                samples.push(BandSample {
                    pt: *p,
                    support: vec![(r, c)],
                });
            }
        }
    }
    for k in 0..sheet.len() - 1 {
        let (ra, rb) = (&sheet[k], &sheet[k + 1]);
        let cnt = ra.len();
        let top_i = if wrap { cnt } else { cnt - 1 };
        for i in 0..top_i {
            let i2 = (i + 1) % cnt;
            let quad = [
                ((k, i), f(ra[i])),
                ((k, i2), f(ra[i2])),
                ((k + 1, i2), f(rb[i2])),
                ((k + 1, i), f(rb[i])),
            ];
            for tri in [[0, 1, 2], [0, 2, 3]] {
                let (p, q, r) = (
                    quad[tri[0]].1,
                    quad[tri[1]].1,
                    quad[tri[2]].1,
                );
                let (vp, vq, vr) = (quad[tri[0]].0, quad[tri[1]].0, quad[tri[2]].0);
                let mid = |a: [f64; 3], b: [f64; 3]| {
                    [
                        (a[0] + b[0]) / 2.0,
                        (a[1] + b[1]) / 2.0,
                        (a[2] + b[2]) / 2.0,
                    ]
                };
                samples.push(BandSample {
                    pt: g(mid(p, q)),
                    support: vec![vp, vq],
                });
                samples.push(BandSample {
                    pt: g(mid(q, r)),
                    support: vec![vq, vr],
                });
                samples.push(BandSample {
                    pt: g(mid(r, p)),
                    support: vec![vr, vp],
                });
                samples.push(BandSample {
                    pt: g([
                        (p[0] + q[0] + r[0]) / 3.0,
                        (p[1] + q[1] + r[1]) / 3.0,
                        (p[2] + q[2] + r[2]) / 3.0,
                    ]),
                    support: vec![vp, vq, vr],
                });
            }
        }
    }
    samples
}

/// Per-sample per-shell readings over a sheet: (signed
/// clearance, implicated shell when negative).
fn band_census_full(
    ctx: &BandCtx,
    body: &BodySurface,
    sheet: &[Vec<[f32; 3]>],
    wrap: bool,
) -> (Vec<BandSample>, Vec<(f64, Option<usize>)>) {
    let samples = band_sheet_samples(sheet, wrap);
    let points: Vec<[f32; 3]> = samples.iter().map(|s| s.pt).collect();
    let readings = shell_census(&ctx.grid, body, &ctx.shells, &ctx.tri_shell, &points, false)
        .iter()
        .map(|r| (r.signed_m, r.shell))
        .collect();
    (samples, readings)
}

/// Worst per-shell reading over a sheet's densified
/// samples: (worst signed clearance, negative count).
fn band_worst(readings: &[(f64, Option<usize>)]) -> (f64, usize) {
    let mut worst = f64::MAX;
    let mut negatives = 0usize;
    for r in readings {
        if r.0 < worst {
            worst = r.0;
        }
        if r.0 < 0.0 {
            negatives += 1;
        }
    }
    (worst, negatives)
}

/// Signed clearance of `p` against ONE shell, with that
/// shell's closest hit: the per-shell semantics of
/// per_shell_clearance restricted to shell `s` — the grid
/// walk considers only the shell's triangles; the sign is
/// the closest triangle's local sign, corrected by the
/// shell's winding number when the point reads inside.
fn band_shell_clearance(
    ctx: &BandCtx,
    body: &BodySurface,
    s: usize,
    p: [f64; 3],
) -> (f64, Option<(u32, [f64; 3])>) {
    let grid = &ctx.grid;
    let mut best: (f64, u32, [f64; 3]) = (f64::MAX, 0, [0.0; 3]);
    let consider = |ti: u32, best: &mut (f64, u32, [f64; 3])| {
        let q = point_triangle_closest(p, SoupGrid::tri_pts(body, ti)).0;
        let d = band_vsub(q, p);
        let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        if d2 < best.0 {
            *best = (d2, ti, q);
        }
    };
    for &ti in &grid.large {
        if ctx.tri_shell[ti as usize] as usize == s {
            consider(ti, &mut best);
        }
    }
    let key = |p: [f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] / grid.cell).floor() as i64,
            (p[1] / grid.cell).floor() as i64,
            (p[2] / grid.cell).floor() as i64,
        )
    };
    let c0 = key(p);
    let mut seen: std::collections::HashSet<(i64, i64, i64)> =
        std::collections::HashSet::new();
    let mut ring = 0i64;
    loop {
        for dx in -ring..=ring {
            for dy in -ring..=ring {
                for dz in -ring..=ring {
                    if dx.abs().max(dy.abs()).max(dz.abs()) != ring {
                        continue;
                    }
                    let ck = (c0.0 + dx, c0.1 + dy, c0.2 + dz);
                    if !seen.insert(ck) {
                        continue;
                    }
                    if let Some(tris) = grid.grid.get(&ck) {
                        for &ti in tris {
                            if ctx.tri_shell[ti as usize] as usize == s {
                                consider(ti, &mut best);
                            }
                        }
                    }
                }
            }
        }
        let radius = (ring as f64 + 1.0) * grid.cell;
        let settled = best.0 <= radius * radius;
        let outside = (0..3).any(|a| p[a] - radius > grid.hi[a]);
        if settled || (outside && best.0 < f64::MAX) || ring > 4096 {
            break;
        }
        ring += 1;
    }
    if best.0 == f64::MAX {
        // The shell has no triangles near the point (or none
        // at all in the grid): direct search over its range.
        let (start, count) = ctx.shells.ranges[s];
        for ti in (start / 3)..((start + count) / 3) {
            consider(ti as u32, &mut best);
        }
    }
    if best.0 == f64::MAX {
        return (f64::MAX, None);
    }
    let d = best.0.sqrt();
    let signed = signed_from(body, p, best);
    if signed < 0.0 && shell_winding(body, &ctx.shells, s, p) > 0.5 {
        (signed, Some((best.1, best.2)))
    } else {
        (d, Some((best.1, best.2)))
    }
}


/// A point's governing shell: the shell it rides closest
/// to, with its per-shell clearance against it. Shells are
/// tried in bounding-box-distance order and skipped once
/// the box distance exceeds the best clearance found (a
/// shell cannot govern from farther than the incumbent).
fn band_governing(ctx: &BandCtx, body: &BodySurface, p: [f32; 3]) -> (usize, f64) {
    let pf = [p[0] as f64, p[1] as f64, p[2] as f64];
    let box_dist = |s: usize| -> f64 {
        let mut d2 = 0.0f64;
        for a in 0..3 {
            let lo = ctx.shells.lo[s][a];
            let hi = ctx.shells.hi[s][a];
            let dd = if pf[a] < lo {
                lo - pf[a]
            } else if pf[a] > hi {
                pf[a] - hi
            } else {
                0.0
            };
            d2 += dd * dd;
        }
        d2.sqrt()
    };
    let mut order: Vec<usize> = (0..ctx.shells.ranges.len()).collect();
    order.sort_by(|&a, &b| {
        box_dist(a)
            .partial_cmp(&box_dist(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut best: (usize, f64) = (0, f64::MAX);
    for s in order {
        if box_dist(s) > best.1 {
            break;
        }
        let (sd, _) = band_shell_clearance(ctx, body, s, pf);
        if sd < best.1 {
            best = (s, sd);
        }
    }
    best
}

/// The builder's own merged-soup reading of one point
/// (the measure of the builder's GWB-FIT clearance gate,
/// which binds every panel vertex at the ladder floor).
fn band_m0(body: &BodySurface, p: [f32; 3]) -> ClearanceSample {
    measure_signed_clearance(&[p], body).into_iter().next().unwrap()
}



/// Blame assignment: every row gap adjacent to a negative
/// sample's vertices is marked for splitting. (Column gaps
/// are never split: the loft rebuild requires uniform row
/// lengths across the panel's shared rings, so along-ring
/// resolution is the ladder's own column count; failures
/// that run along the ring are cured by the polish lifting
/// the inserted rows' vertices over them.)
fn band_blame(
    samples: &[BandSample],
    readings: &[(f64, Option<usize>)],
    nrows: usize,
) -> Vec<bool> {
    let mut row_blame: Vec<bool> = vec![false; nrows - 1];
    for (sample, reading) in samples.iter().zip(readings.iter()) {
        if reading.0 >= 0.0 {
            continue;
        }
        for &(r, _) in sample.support.iter() {
            if r > 0 {
                row_blame[r - 1] = true;
            }
            if r + 1 < nrows {
                row_blame[r] = true;
            }
        }
    }
    row_blame
}

/// Place `raw` on the merged-soup offset surface at
/// clearance `tau`: the builder's own snap (the ladder's
/// placement), whose vertices are M0-feasible by
/// construction — they sit on the same offset surface
/// the ladder commits, at the interpolated clearance.
fn band_snap_m0(body: &BodySurface, raw: [f32; 3], tau: f64) -> [f32; 3] {
    let smp = band_m0(body, raw);
    let n = smp.normal;
    let ln = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if ln <= 0.0 {
        return raw;
    }
    [
        (smp.closest[0] + n[0] / ln * tau) as f32,
        (smp.closest[1] + n[1] / ln * tau) as f32,
        (smp.closest[2] + n[2] / ln * tau) as f32,
    ]
}

/// Iterated projection of a point onto the M0-feasible
/// set (signed clearance >= floor + margin): snap,
/// re-measure, snap again. One snap escapes the closest
/// facet's plane shadow only to land in a neighbour
/// facet's; the iteration walks the corner where the
/// shadows meet. Bounded; returns the last point
/// reached (feasible whenever the iteration settles).
fn band_project_m0(body: &BodySurface, p: [f32; 3]) -> [f32; 3] {
    let mut cur = p;
    for _ in 0..12 {
        let s = band_m0(body, cur);
        if s.signed_m >= STRIP_SAMPLE_FLOOR_M + BAND_MARGIN_M {
            break;
        }
        cur = band_snap_m0(body, cur, STRIP_SAMPLE_FLOOR_M + BAND_MARGIN_M);
    }
    cur
}

/// Insert one M0-placed row into every marked row
/// gap. Returns (rows, governing data, parent flags).
fn band_insert_rows(
    body: &BodySurface,
    rows: &[Vec<[f32; 3]>],
    fixed: &[Vec<bool>],
    gaps: &[bool],
) -> (Vec<Vec<[f32; 3]>>, Vec<Vec<bool>>) {
    let nrows = rows.len();
    let ncols = rows[0].len();
    // M0 clearances of every row point (the placement's
    // interpolation anchors).
    let row_clear: Vec<Vec<f64>> = rows
        .iter()
        .map(|r| {
            measure_signed_clearance(r, body)
                .iter()
                .map(|s| s.signed_m)
                .collect()
        })
        .collect();
    let added = gaps.iter().filter(|&&b| b).count();
    let mut new_rows: Vec<Vec<[f32; 3]>> = Vec::with_capacity(nrows + added);
    let mut new_fixed: Vec<Vec<bool>> = Vec::with_capacity(nrows + added);
    for k in 0..nrows {
        new_rows.push(rows[k].clone());
        new_fixed.push(fixed[k].clone());
        if k + 1 < nrows && gaps[k] {
            let mut mid: Vec<[f32; 3]> = Vec::with_capacity(ncols);
            for j in 0..ncols {
                let (a, b) = (rows[k][j], rows[k + 1][j]);
                let raw = [
                    (a[0] + b[0]) / 2.0,
                    (a[1] + b[1]) / 2.0,
                    (a[2] + b[2]) / 2.0,
                ];
                let tau = (row_clear[k][j] + row_clear[k + 1][j]) / 2.0;
                mid.push(band_snap_m0(body, raw, tau));
            }
            new_rows.push(mid);
            new_fixed.push(vec![false; ncols]);
        }
    }
    (new_rows, new_fixed)
}

/// Apply accumulated displacements to the sheet. For
/// PINNED vertices (the set stage B has lifted to M0
/// feasibility in this polish call) an M0 guard binds:
/// no step may push a pinned vertex that currently
/// meets the builder's M0 floor under it, nor worsen a
/// pinned one already under. The guard is a first-order
/// estimate from the iteration's exact M0 snapshot
/// (signed distance plus the displacement's component
/// along the closest triangle's normal); the snapshot
/// is re-measured exactly every iteration and adoption
/// re-verifies exactly, so an estimate that lies is
/// caught one iteration later and treated as bad from
/// then on. Without the guard, stage A's per-shell
/// requests re-break the valley vertices stage B just
/// lifted, every cycle (measured: a 30-vertex plateau
/// with ~60 vertices churning per cycle). Movable
/// vertices take the largest guarded scale; a fixed
/// (ring) vertex's move must additionally verify
/// per-shell before it lands, since a moved ring vertex
/// is read by every consumer of the ring.
fn band_apply_disp(
    ctx: &BandCtx,
    body: &BodySurface,
    rows: &mut [Vec<[f32; 3]>],
    fixed: &[Vec<bool>],
    disp: &std::collections::HashMap<(usize, usize), [f64; 3]>,
    m0_snap: &[Vec<ClearanceSample>],
    pinned: &std::collections::HashSet<(usize, usize)>,
) {
    let guard = |cur: &ClearanceSample, d: &[f64; 3], scale: f64| -> bool {
        let est = cur.signed_m
            + (d[0] * cur.normal[0]
                + d[1] * cur.normal[1]
                + d[2] * cur.normal[2])
                * scale;
        // A feasibility margin on top of the floor: the
        // estimate is first-order, and in the faceted
        // valley its error is the whole game — a step
        // the estimate calls exactly-feasible lands
        // under the floor when the closest triangle
        // switches mid-step.
        est >= STRIP_SAMPLE_FLOOR_M + BAND_GUARD_MARGIN_M
            || (cur.signed_m < STRIP_SAMPLE_FLOOR_M && est >= cur.signed_m)
    };
    for ((r, c), d) in disp {
        let cur = rows[*r][*c];
        let cur_m0 = &m0_snap[*r][*c];
        // The guard binds only pinned vertices (stage
        // B's lifted set): the polish's other moves must
        // stay free, since the bust band's sample cure
        // routes through positions that are temporarily
        // M0-bad — stage B repairs those afterwards. What
        // the guard forbids is the measured churn: stage
        // A re-breaking the vertices stage B already
        // lifted, cycle after cycle.
        let guarded = pinned.contains(&(*r, *c));
        let mut scale = 1.0f64;
        while scale > 0.0625 {
            if !guarded || guard(cur_m0, d, scale) {
                let cand = [
                    (cur[0] as f64 + d[0] * scale) as f32,
                    (cur[1] as f64 + d[1] * scale) as f32,
                    (cur[2] as f64 + d[2] * scale) as f32,
                ];
                if !fixed[*r][*c] {
                    rows[*r][*c] = cand;
                    break;
                }
                let readings = shell_census(
                    &ctx.grid,
                    body,
                    &ctx.shells,
                    &ctx.tri_shell,
                    &[cand],
                    false,
                );
                if readings[0].signed_m >= 0.0 {
                    rows[*r][*c] = cand;
                    break;
                }
            }
            scale *= 0.5;
        }
    }
}

/// Stage B of the polish: lift every vertex under the
/// builder's M0 floor along its wedge exit direction,
/// by the deficit plus the margin, damped. A lift is
/// SAMPLE-PRESERVING: a step lands only where the vertex
/// itself stays per-shell clear AND every densified
/// sample the vertex supports stays per-shell clear —
/// stage A's census is never traded away for M0 (the
/// un-preserved alternation measured divergent: stage
/// B's lifts broke 64 samples stage A could not
/// re-clean). Returns how many vertices were lifted.
fn band_m0_lift(
    ctx: &BandCtx,
    body: &BodySurface,
    rows: &mut [Vec<[f32; 3]>],
    samples: &[BandSample],
    wrap: bool,
) -> (usize, Vec<(usize, usize)>, Vec<(usize, usize)>) {
    // Vertex -> the samples it supports (recomputed
    // points below use the CURRENT sheet, so the map
    // stays valid as lifts land).
    let mut vert_samples: std::collections::HashMap<(usize, usize), Vec<usize>> =
        std::collections::HashMap::new();
    for (i, s) in samples.iter().enumerate() {
        for v in &s.support {
            vert_samples.entry(*v).or_default().push(i);
        }
    }
    let flat: Vec<[f32; 3]> = rows.iter().flat_map(|r| r.iter().copied()).collect();
    let m0 = measure_signed_clearance(&flat, body);
    let ncols = rows[0].len();
    let mut lifted = 0usize;
    let mut lifted_verts: Vec<(usize, usize)> = Vec::new();
    let mut stuck: Vec<(usize, usize)> = Vec::new();
    for (idx, s) in m0.iter().enumerate() {
        if s.signed_m >= STRIP_SAMPLE_FLOOR_M {
            continue;
        }
        let (r, c) = (idx / ncols, idx % ncols);
        let cur = rows[r][c];
        let mag =
            (STRIP_SAMPLE_FLOOR_M - s.signed_m + BAND_MARGIN_M) * BAND_DAMPING;
        // Direction: the summed outward normals of
        // every shell whose clearance at the vertex is
        // within BAND_WEDGE_M of the floor. At a crease
        // wedge (the bust band, where the nipple shells
        // protrude through the torso's offset surface)
        // the exit is the binding shells' bisector:
        // either shell's normal alone points across the
        // wedge into the other shell, and the per-shell
        // verification below refuses it at every scale.
        let p64 = [cur[0] as f64, cur[1] as f64, cur[2] as f64];
        let mut n = [0.0f64; 3];
        for sh in 0..ctx.shells.ranges.len() {
            let (dsh, hit) = band_shell_clearance(ctx, body, sh, p64);
            if dsh < STRIP_SAMPLE_FLOOR_M + BAND_WEDGE_M {
                if let Some((ti, _)) = hit {
                    let t = SoupGrid::tri_pts(body, ti);
                    let tn = band_vcross(band_vsub(t[1], t[0]), band_vsub(t[2], t[0]));
                    n[0] += tn[0];
                    n[1] += tn[1];
                    n[2] += tn[2];
                }
            }
        }
        let mut ln = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if ln <= 0.0 {
            n = s.normal;
            ln = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if ln <= 0.0 {
                continue;
            }
        }
        let d = [n[0] / ln * mag, n[1] / ln * mag, n[2] / ln * mag];
        // Second direction: the M0 closest triangle's own
        // normal — the direction that moves the M0
        // reading itself at full rate, for vertices whose
        // wedge is one-sided.
        let ln2 = (s.normal[0] * s.normal[0]
            + s.normal[1] * s.normal[1]
            + s.normal[2] * s.normal[2])
            .sqrt();
        let d2 = if ln2 > 0.0 {
            [
                s.normal[0] / ln2 * mag,
                s.normal[1] / ln2 * mag,
                s.normal[2] / ln2 * mag,
            ]
        } else {
            d
        };
        // First direction: the iterated-projection
        // target -- a point that is M0-feasible by
        // construction, reached along whatever curved
        // path escapes the facet shadows. The step
        // toward it is not est-gated (the path is not
        // first-order in any one facet's normal); the
        // per-shell and sample checks below are its
        // gate, and the halving ladder walks the vertex
        // along the straight segment to the target as
        // far as the samples allow, pass by pass.
        let tgt = band_project_m0(body, cur);
        let d0 = [
            tgt[0] as f64 - cur[0] as f64,
            tgt[1] as f64 - cur[1] as f64,
            tgt[2] as f64 - cur[2] as f64,
        ];
        let mut landed = false;
        let mut blocker: Option<([f32; 3], f64, Option<usize>)> = None;
        for (dir, use_est) in [(d0, false), (d, true), (d2, true)] {
            let mut scale = 1.0f64;
            while scale > 0.0625 {
                // The lift must actually progress: the
                // candidate's estimated M0 (first-order
                // from this vertex's own snapshot sample)
                // has to improve on the current reading.
                // (Requiring arrival at the floor in one
                // step was tried and is unreachable by
                // construction — the damped step is
                // 0.8 x (deficit + margin), which lands
                // short of the floor for any deficit over
                // ~0.4 mm; deep vertices drain over
                // repeated passes instead, and the pin
                // set keeps stage A from undoing them.)
                if use_est {
                    let est = s.signed_m
                        + (dir[0] * s.normal[0]
                            + dir[1] * s.normal[1]
                            + dir[2] * s.normal[2])
                            * scale;
                    if est <= s.signed_m {
                        scale *= 0.5;
                        continue;
                    }
                }
                let cand = [
                    (cur[0] as f64 + dir[0] * scale) as f32,
                    (cur[1] as f64 + dir[1] * scale) as f32,
                    (cur[2] as f64 + dir[2] * scale) as f32,
                ];
                let readings = shell_census(
                    &ctx.grid,
                    body,
                    &ctx.shells,
                    &ctx.tri_shell,
                    &[cand],
                    false,
                );
                let mut ok = readings[0].signed_m >= 0.0;
                let mut first_block: Option<([f32; 3], f64, Option<usize>)> = None;
                if !ok {
                    first_block = Some((cand, readings[0].signed_m, readings[0].shell));
                }
                if ok {
                    if let Some(aff) = vert_samples.get(&(r, c)) {
                        for &si in aff {
                            let sup = &samples[si].support;
                            let mut acc = [0.0f64; 3];
                            for v in sup {
                                let p = if *v == (r, c) {
                                    cand
                                } else {
                                    rows[v.0][v.1]
                                };
                                acc[0] += p[0] as f64;
                                acc[1] += p[1] as f64;
                                acc[2] += p[2] as f64;
                            }
                            let nv = sup.len() as f64;
                            let pt = [
                                (acc[0] / nv) as f32,
                                (acc[1] / nv) as f32,
                                (acc[2] / nv) as f32,
                            ];
                            let rd = shell_census(
                                &ctx.grid,
                                body,
                                &ctx.shells,
                                &ctx.tri_shell,
                                &[pt],
                                false,
                            );
                            if rd[0].signed_m < 0.0 {
                                ok = false;
                                if first_block.is_none() {
                                    first_block =
                                        Some((pt, rd[0].signed_m, rd[0].shell));
                                }
                                break;
                            }
                        }
                    }
                }
                if ok {
                    rows[r][c] = cand;
                    lifted += 1;
                    lifted_verts.push((r, c));
                    landed = true;
                    break;
                }
                if scale == 1.0 && !use_est && blocker.is_none() {
                    blocker = first_block;
                }
                scale *= 0.5;
            }
            if landed {
                break;
            }
        }
        if !landed {
            stuck.push((r, c));
        }
        if !landed && std::env::var("GWB_BAND_DEBUG").is_ok() {
            let mut parts = String::new();
            for sh in 0..ctx.shells.ranges.len() {
                let (dsh, _) = band_shell_clearance(ctx, body, sh, p64);
                if dsh < 0.005 {
                    parts += &format!(" shell{} {:+.4}", sh, dsh);
                }
            }
            let snap = [
                s.closest[0] + s.normal[0] * (STRIP_SAMPLE_FLOOR_M + BAND_MARGIN_M),
                s.closest[1] + s.normal[1] * (STRIP_SAMPLE_FLOOR_M + BAND_MARGIN_M),
                s.closest[2] + s.normal[2] * (STRIP_SAMPLE_FLOOR_M + BAND_MARGIN_M),
            ];
            eprintln!(
                "garment-build: BAND-DEBUG stageB stuck vertex ({:.4},{:.4},{:.4}) m0 {:+.4}{} snap ({:.4},{:.4},{:.4}) blocker {:?}",
                cur[0], cur[1], cur[2], s.signed_m, parts, snap[0], snap[1], snap[2], blocker
            );
        }
    }
    // Patch lifts: a vertex whose feasible move is
    // tangential cannot move alone — it drags its
    // along-slope samples with it. Move the vertex with
    // its cross neighbours (same row, adjacent columns;
    // same column, adjacent rows) by one vector, verified
    // as a group: every patch vertex per-shell clear and
    // every sample any patch vertex supports still clear.
    if !stuck.is_empty() {
        let nrows = rows.len();
        let ncols = rows[0].len();
        let flat: Vec<[f32; 3]> =
            rows.iter().flat_map(|r| r.iter().copied()).collect();
        let m0 = measure_signed_clearance(&flat, body);
        let mut remaining: Vec<(usize, usize)> = Vec::new();
        for &(r, c) in &stuck {
            let s = &m0[r * ncols + c];
            if s.signed_m >= STRIP_SAMPLE_FLOOR_M {
                continue;
            }
            let cur = rows[r][c];
            let mag = (STRIP_SAMPLE_FLOOR_M - s.signed_m + BAND_MARGIN_M)
                * BAND_DAMPING;
            let p64 = [cur[0] as f64, cur[1] as f64, cur[2] as f64];
            let mut n = [0.0f64; 3];
            for sh in 0..ctx.shells.ranges.len() {
                let (dsh, hit) = band_shell_clearance(ctx, body, sh, p64);
                if dsh < STRIP_SAMPLE_FLOOR_M + BAND_WEDGE_M {
                    if let Some((ti, _)) = hit {
                        let t = SoupGrid::tri_pts(body, ti);
                        let tn = band_vcross(
                            band_vsub(t[1], t[0]),
                            band_vsub(t[2], t[0]),
                        );
                        n[0] += tn[0];
                        n[1] += tn[1];
                        n[2] += tn[2];
                    }
                }
            }
            let mut ln = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if ln <= 0.0 {
                n = s.normal;
                ln = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            }
            if ln <= 0.0 {
                remaining.push((r, c));
                continue;
            }
            let d = [n[0] / ln * mag, n[1] / ln * mag, n[2] / ln * mag];
            // Prefer the projection target as the patch
            // direction: feasible by construction, where
            // the bisector is a first-order guess.
            let tgt = band_project_m0(body, cur);
            let dt = [
                tgt[0] as f64 - cur[0] as f64,
                tgt[1] as f64 - cur[1] as f64,
                tgt[2] as f64 - cur[2] as f64,
            ];
            let anchor_is_target =
                dt[0] * dt[0] + dt[1] * dt[1] + dt[2] * dt[2] > 1e-12;
            let d = if anchor_is_target { dt } else { d };
            // The patch: the vertex and its cross
            // neighbours.
            let mut patch: Vec<(usize, usize)> = vec![(r, c)];
            if wrap {
                patch.push((r, (c + 1) % ncols));
                patch.push((r, (c + ncols - 1) % ncols));
            } else {
                if c + 1 < ncols {
                    patch.push((r, c + 1));
                }
                if c > 0 {
                    patch.push((r, c - 1));
                }
            }
            if r > 0 {
                patch.push((r - 1, c));
            }
            if r + 1 < nrows {
                patch.push((r + 1, c));
            }
            // Samples touched by the patch.
            let mut aff: Vec<usize> = Vec::new();
            for v in &patch {
                if let Some(list) = vert_samples.get(v) {
                    for &si in list {
                        if !aff.contains(&si) {
                            aff.push(si);
                        }
                    }
                }
            }
            let mut landed = false;
            let mut scale = 1.0f64;
            while scale > 0.0625 && !landed {
                // Estimate guard over the patch, from the
                // pass's M0 snapshot: the anchor must
                // reach the floor; every other member must
                // not cross under it, nor worsen if
                // already under (a patch that re-breaks
                // its neighbours is the churn mechanism —
                // measured as a persistent ~29 collateral
                // vertices around the stuck core).
                let mut guard_ok = true;
                for &(pr, pc) in &patch {
                    let ms = &m0[pr * ncols + pc];
                    let est = ms.signed_m
                        + (d[0] * ms.normal[0]
                            + d[1] * ms.normal[1]
                            + d[2] * ms.normal[2])
                            * scale;
                    if (pr, pc) == (r, c) {
                        if !anchor_is_target && est <= ms.signed_m {
                            guard_ok = false;
                            break;
                        }
                    } else if est < STRIP_SAMPLE_FLOOR_M
                        && (ms.signed_m >= STRIP_SAMPLE_FLOOR_M
                            || est < ms.signed_m)
                    {
                        guard_ok = false;
                        break;
                    }
                }
                if !guard_ok {
                    scale *= 0.5;
                    continue;
                }
                let cand: Vec<[f32; 3]> = patch
                    .iter()
                    .map(|&(pr, pc)| {
                        let p = rows[pr][pc];
                        [
                            (p[0] as f64 + d[0] * scale) as f32,
                            (p[1] as f64 + d[1] * scale) as f32,
                            (p[2] as f64 + d[2] * scale) as f32,
                        ]
                    })
                    .collect();
                let vread =
                    shell_census(&ctx.grid, body, &ctx.shells, &ctx.tri_shell, &cand, false);
                let mut ok = vread.iter().all(|x| x.signed_m >= 0.0);
                if ok {
                    for &si in &aff {
                        let sup = &samples[si].support;
                        let mut acc = [0.0f64; 3];
                        for v in sup {
                            let p = match patch.iter().position(|x| x == v) {
                                Some(k) => cand[k],
                                None => rows[v.0][v.1],
                            };
                            acc[0] += p[0] as f64;
                            acc[1] += p[1] as f64;
                            acc[2] += p[2] as f64;
                        }
                        let nv = sup.len() as f64;
                        let pt = [
                            (acc[0] / nv) as f32,
                            (acc[1] / nv) as f32,
                            (acc[2] / nv) as f32,
                        ];
                        let rd = shell_census(
                            &ctx.grid,
                            body,
                            &ctx.shells,
                            &ctx.tri_shell,
                            &[pt],
                            false,
                        );
                        if rd[0].signed_m < 0.0 {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    for (k, &(pr, pc)) in patch.iter().enumerate() {
                        rows[pr][pc] = cand[k];
                        lifted_verts.push((pr, pc));
                    }
                    lifted += 1;
                    landed = true;
                }
                scale *= 0.5;
            }
            if !landed {
                remaining.push((r, c));
            }
        }
        stuck = remaining;
    }
    (lifted, lifted_verts, stuck)
}

/// Stage C of the polish: span slides. For every
/// interior vertex under the M0 floor, slide it along
/// its local span direction (the row-to-row direction
/// at its column) by the step, from a fixed ladder,
/// that maximizes its own M0 reading; apply the best
/// improving step. Samples are NOT preserved here: the
/// facet plane shadow is a band across the span, and
/// sliding along the span -- roughly tangent to the
/// body -- is how a vertex leaves it. Stage A re-cleans
/// whatever samples the slides break, next cycle; the
/// alternation converges where every sample-preserving
/// variant plateaus (measured offline on the bust band:
/// 27 bad vertices -> 0 in three slide/repair cycles,
/// after a 30-vertex plateau under stages A+B alone).
fn band_span_slide(
    body: &BodySurface,
    rows: &mut [Vec<[f32; 3]>],
) -> usize {
    let nrows = rows.len();
    let ncols = rows[0].len();
    if nrows < 3 {
        return 0;
    }
    // Span directions from the current sheet.
    let mut dirs: Vec<Vec<[f64; 3]>> = Vec::with_capacity(nrows);
    for k in 0..nrows {
        let a = &rows[k.saturating_sub(1)];
        let b = &rows[(k + 1).min(nrows - 1)];
        let mut row = Vec::with_capacity(ncols);
        for j in 0..ncols {
            let d = [
                b[j][0] as f64 - a[j][0] as f64,
                b[j][1] as f64 - a[j][1] as f64,
                b[j][2] as f64 - a[j][2] as f64,
            ];
            let ln = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            row.push(if ln > 0.0 {
                [d[0] / ln, d[1] / ln, d[2] / ln]
            } else {
                [0.0; 3]
            });
        }
        dirs.push(row);
    }
    let flat: Vec<[f32; 3]> =
        rows.iter().flat_map(|r| r.iter().copied()).collect();
    let m0 = measure_signed_clearance(&flat, body);
    let mut slid = 0usize;
    for k in 1..nrows - 1 {
        for j in 0..ncols {
            let cur_m = m0[k * ncols + j].signed_m;
            if cur_m >= STRIP_SAMPLE_FLOOR_M {
                continue;
            }
            let w = dirs[k][j];
            if w == [0.0; 3] {
                continue;
            }
            let p = rows[k][j];
            let mut best_s = 0.0f64;
            let mut best_m = cur_m;
            for s in [
                0.0005, 0.001, 0.002, 0.0035, 0.005, 0.0075,
                -0.0005, -0.001, -0.002, -0.0035, -0.005, -0.0075,
            ] {
                let cand = [
                    (p[0] as f64 + w[0] * s) as f32,
                    (p[1] as f64 + w[1] * s) as f32,
                    (p[2] as f64 + w[2] * s) as f32,
                ];
                let m = band_m0(body, cand).signed_m;
                if m > best_m {
                    best_m = m;
                    best_s = s;
                }
            }
            if best_s != 0.0 {
                rows[k][j] = [
                    (p[0] as f64 + w[0] * best_s) as f32,
                    (p[1] as f64 + w[1] * best_s) as f32,
                    (p[2] as f64 + w[2] * best_s) as f32,
                ];
                slid += 1;
            }
        }
    }
    slid
}

fn band_polish_sheet(
    ctx: &BandCtx,
    body: &BodySurface,
    rows_in: Vec<Vec<[f32; 3]>>,
    fixed_in: Vec<Vec<bool>>,
    wrap: bool,
    dbg: bool,
) -> Option<Vec<Vec<[f32; 3]>>> {
    let mut rows = rows_in;
    let mut fixed = fixed_in;
    let mut cured = false;
    // ---- Phase 2: two-stage polish ----
    // Stage A polishes the per-shell census alone
    // (support-exact push-out; it converges quickly on
    // every observed strip). Stage B then lifts the few
    // vertices stage A left under the builder's M0 floor,
    // each lift verified per-shell at the vertex, and the
    // cycle repeats: stage A re-cleans any samples stage
    // B's lifts disturbed. The stages alternate because
    // the two measures' feasible sets meet only in a thin
    // wedge over a crease — a single loop that insists on
    // both at every step freezes there (measured: three
    // designs in a row), while stage A alone leaves a
    // handful of M0-bad vertices (exactly one, at
    // -3.63 mm, on the blouse's bust band) for stage B to
    // drain.
    if !cured {
        // A sheet with no movable vertex (a two-ring strip
        // handed over bare) cannot be polished at all:
        // insert one M0-placed row into every gap first.
        if fixed.iter().flatten().all(|&f| f) {
            let gaps: Vec<bool> = vec![true; rows.len() - 1];
            let (r2, f2) = band_insert_rows(body, &rows, &fixed, &gaps);
            rows = r2;
            fixed = f2;
        }
        let m0_bad = |sheet: &[Vec<[f32; 3]>]| -> usize {
            let flat: Vec<[f32; 3]> =
                sheet.iter().flat_map(|r| r.iter().copied()).collect();
            measure_signed_clearance(&flat, body)
                .iter()
                .filter(|s| s.signed_m < STRIP_SAMPLE_FLOOR_M)
                .count()
        };
        let mut best_rows = rows.clone();
        let mut best_key: (usize, usize, f64) = {
            let (_, readings) = band_census_full(ctx, body, &rows, wrap);
            let (w, nneg) = band_worst(&readings);
            (nneg, m0_bad(&rows), -w)
        };
        let mut b_splits_left = BAND_B_SPLITS;
        let mut pinned: std::collections::HashSet<(usize, usize)> =
            std::collections::HashSet::new();
        'cycles: for _cycle in 0..BAND_AB_CYCLES {
            // ---- Stage A: per-shell polish ----
            let mut stall = 0usize;
            let mut splits_left = BAND_SPLIT_CYCLES;
            let mut a_key: (usize, f64) = (usize::MAX, f64::MAX);
            let mut stage_a_clean = false;
            for _ in 0..BAND_STAGE_A {
                let (samples, readings) = band_census_full(ctx, body, &rows, wrap);
                let (w, nneg) = band_worst(&readings);
                // The iteration's exact M0 snapshot: the
                // best-sheet key reads it, and
                // band_apply_disp's guard is anchored on
                // it.
                let m0_snap: Vec<Vec<ClearanceSample>> = {
                    let flat: Vec<[f32; 3]> =
                        rows.iter().flat_map(|r| r.iter().copied()).collect();
                    let m0 = measure_signed_clearance(&flat, body);
                    let mut it = m0.into_iter();
                    rows.iter()
                        .map(|r| it.by_ref().take(r.len()).collect())
                        .collect()
                };
                if dbg {
                    eprintln!(
                        "garment-build: BAND-DEBUG phase2A sheet {}x{} worst {:+.5} neg {}",
                        rows.len(),
                        rows[0].len(),
                        w,
                        nneg
                    );
                }
                if w >= BAND_TARGET_M {
                    stage_a_clean = true;
                    break;
                }
                {
                    let nbad = m0_snap
                        .iter()
                        .flatten()
                        .filter(|s| s.signed_m < STRIP_SAMPLE_FLOOR_M)
                        .count();
                    let key = (nneg, nbad, -w);
                    if key < best_key {
                        best_key = key;
                        best_rows = rows.clone();
                    }
                }
                let nlow = readings
                    .iter()
                    .filter(|r| r.0 < BAND_TARGET_M)
                    .count();
                if (nlow, -w) < a_key {
                    a_key = (nlow, -w);
                    stall = 0;
                } else {
                    stall += 1;
                }
                if stall >= 8 {
                    if splits_left == 0 || w >= 0.0 {
                        break;
                    }
                    splits_left -= 1;
                    stall = 0;
                    let shifted: Vec<(f64, Option<usize>)> = readings
                        .iter()
                        .map(|r| (r.0 - BAND_TARGET_M, r.1))
                        .collect();
                    let row_blame = band_blame(&samples, &shifted, rows.len());
                    let mut changed = false;
                    let blamed_rows = row_blame.iter().filter(|&&b| b).count();
                    if blamed_rows > 0 && rows.len() + blamed_rows <= BAND_MAX_ROWS {
                        let (r2, f2) =
                            band_insert_rows(body, &rows, &fixed, &row_blame);
                        rows = r2;
                        fixed = f2;
                        // Row indices shifted: pins name
                        // other vertices now.
                        pinned.clear();
                        changed = true;
                    }
                    if !changed {
                        break;
                    }
                    continue;
                }
                // Accumulate per-vertex push-out: the
                // largest requested displacement wins per
                // vertex.
                let mut disp: std::collections::HashMap<(usize, usize), [f64; 3]> =
                    std::collections::HashMap::new();
                for (sample, reading) in samples.iter().zip(readings.iter()) {
                    if reading.0 >= BAND_TARGET_M {
                        continue;
                    }
                    let s = match reading.1 {
                        Some(s) => s,
                        None => continue,
                    };
                    let (_, hit) = band_shell_clearance(
                        ctx,
                        body,
                        s,
                        [
                            sample.pt[0] as f64,
                            sample.pt[1] as f64,
                            sample.pt[2] as f64,
                        ],
                    );
                    let (ti, _q) = match hit {
                        Some(h) => h,
                        None => continue,
                    };
                    let t = SoupGrid::tri_pts(body, ti);
                    let n = band_vcross(band_vsub(t[1], t[0]), band_vsub(t[2], t[0]));
                    let ln = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    if ln <= 0.0 {
                        continue;
                    }
                    // Requests for samples already past
                    // the bar are slack-building for stage
                    // B: half heat, since a shallow sheet
                    // oscillates under full-size slack
                    // steps (measured on the bust band).
                    let heat = if reading.0 >= 0.0 { 0.5 } else { 1.0 };
                    let mag = (BAND_TARGET_M - reading.0 + BAND_MARGIN_M)
                        * BAND_DAMPING
                        * heat;
                    let d = [
                        n[0] / ln * mag,
                        n[1] / ln * mag,
                        n[2] / ln * mag,
                    ];
                    // Targets: the sample's movable
                    // support vertices. If the support is
                    // entirely fixed (a ring edge's own
                    // midpoint), the fixed vertices
                    // themselves move — a ring move,
                    // written back to the shared vertex
                    // list by the caller.
                    let any_movable =
                        sample.support.iter().any(|v| !fixed[v.0][v.1]);
                    for v in &sample.support {
                        if any_movable && fixed[v.0][v.1] {
                            continue;
                        }
                        let e = disp.entry(*v).or_insert([0.0; 3]);
                        let cur =
                            (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
                        if mag > cur {
                            *e = d;
                        }
                    }
                }
                if disp.is_empty() {
                    break;
                }
                band_apply_disp(ctx, body, &mut rows, &fixed, &disp, &m0_snap, &pinned);
            }
            // Stage B starts from the best sheet stage A
            // censused, not the last one: the slack pass
            // can oscillate on a shallow sheet, and its
            // excursions must not poison stage B's input.
            {
                let (_, readings) = band_census_full(ctx, body, &rows, wrap);
                let (w, nneg) = band_worst(&readings);
                let key = (nneg, m0_bad(&rows), -w);
                if key >= best_key {
                    rows = best_rows.clone();
                }
            }
            if !stage_a_clean {
                let (_, readings) = band_census_full(ctx, body, &rows, wrap);
                let (w, _) = band_worst(&readings);
                if w < 0.0 {
                    break 'cycles;
                }
            }
            // ---- Stage B: M0 vertex lift ----
            let (samples_now, _) = band_census_full(ctx, body, &rows, wrap);
            let (l1, v1, s1) = band_m0_lift(ctx, body, &mut rows, &samples_now, wrap);
            let (l2, v2, s2) = band_m0_lift(ctx, body, &mut rows, &samples_now, wrap);
            let lifted = l1 + l2;
            for v in v1.into_iter().chain(v2) {
                pinned.insert(v);
            }
            let mut stuck = s1;
            for v in s2 {
                if !stuck.contains(&v) {
                    stuck.push(v);
                }
            }
            let nbad = m0_bad(&rows);
            if dbg {
                eprintln!(
                    "garment-build: BAND-DEBUG phase2B lifted {}, {} still under floor",
                    lifted, nbad
                );
            }
            if nbad == 0 {
                let (_, readings) = band_census_full(ctx, body, &rows, wrap);
                let (w, _) = band_worst(&readings);
                if w >= 0.0 {
                    cured = true;
                    break 'cycles;
                }
            }
            if nbad > 0 && m0_bad(&rows) > 0 && !stuck.is_empty() && b_splits_left > 0 {
                // Stage-B blame split: a stuck vertex's
                // feasible move is tangential, and it
                // drags its along-slope samples into the
                // shell because the chords beside it are
                // long. Halve those chords: insert
                // M0-placed rows in the gaps beside every
                // stuck vertex, then let stage A re-clean
                // the finer sheet (measured: the blockers
                // sit one row-gap from the stuck vertex).
                let mut gaps = vec![false; rows.len() - 1];
                for &(r, _) in &stuck {
                    if r > 0 {
                        gaps[r - 1] = true;
                    }
                    if r + 1 < rows.len() {
                        gaps[r] = true;
                    }
                }
                let n_new = gaps.iter().filter(|&&g| g).count();
                if n_new > 0 && rows.len() + n_new <= BAND_MAX_ROWS {
                    let (r2, f2) = band_insert_rows(body, &rows, &fixed, &gaps);
                    rows = r2;
                    fixed = f2;
                    pinned.clear();
                    b_splits_left -= 1;
                    continue 'cycles;
                }
            }
            // ---- Stage C: span slides ----
            let mut slid = 0usize;
            if nbad > 0 {
                slid = band_span_slide(body, &mut rows);
                if dbg {
                    eprintln!(
                        "garment-build: BAND-DEBUG stageC slid {}",
                        slid
                    );
                }
            }
            if lifted == 0 && slid == 0 && nbad > 0 {
                // Neither stage B nor stage C can move
                // the remaining bad vertices; further
                // cycles will not help.
                break 'cycles;
            }
        }
        if !cured {
            // Adopt the best sheet seen only if IT passes
            // both measures; otherwise the ladder sheet
            // stands.
            let (_, readings) = band_census_full(ctx, body, &best_rows, wrap);
            let (w, _) = band_worst(&readings);
            let flat: Vec<[f32; 3]> =
                best_rows.iter().flat_map(|r| r.iter().copied()).collect();
            let m0 = measure_signed_clearance(&flat, body);
            if w >= 0.0
                && m0.iter().all(|s| s.signed_m >= STRIP_SAMPLE_FLOOR_M)
            {
                rows = best_rows;
                cured = true;
            }
        }
    }
    if cured {
        Some(rows)
    } else {
        None
    }
}

/// The corridor-band repair of one strip's sheet. Returns
/// (refined MID rows — the sheet without its parent rows,
/// the refined sheet's M0 vertex/sample minima, the ladder
/// sheet's per-shell worst, ring moves) when the repaired
/// sheet passes the per-shell census and stays
/// committable under M0; None when the ladder sheet
/// already passes, or when no repair within the budgets
/// qualifies (the ladder sheet then stands). Ring moves
/// are (is_bottom, column, new position) for ring-row
/// vertices the polish displaced — the caller writes them
/// into the shared vertex list.
fn band_refine_sheet(
    ctx: &BandCtx,
    body: &BodySurface,
    sheet: &[Vec<[f32; 3]>],
    wrap: bool,
) -> Option<(
    Vec<Vec<[f32; 3]>>,
    f64,
    f64,
    f64,
    Vec<(bool, usize, [f32; 3])>,
)> {
    if sheet.len() < 2 || sheet.iter().any(|r| r.len() != sheet[0].len()) {
        return None;
    }
    let (_, readings0) = band_census_full(ctx, body, sheet, wrap);
    let (worst0, _) = band_worst(&readings0);
    if worst0 >= 0.0 {
        return None;
    }
    let dbg = band_debug();
    let mut rows: Vec<Vec<[f32; 3]>> = sheet.to_vec();
    // Movability is per-vertex: the ladder sheet's ring-row
    // vertices are fixed (they are the loft's skeleton,
    // shared with the neighbouring strips); every other
    // vertex — the ladder's inserted rows, and anything
    // this pass inserts, ring rows included — is movable.
    let mut fixed: Vec<Vec<bool>> = rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            vec![r == 0 || r == rows.len() - 1; row.len()]
        })
        .collect();
    let mut cured = false;
    let ladder_rows = rows.clone();
    let ladder_fixed = fixed.clone();
    // ---- Phase 1: subdivision on the builder's own
    // placement ----
    // Rounds of uniform row halving, inserted rows placed
    // by the builder's own M0 snap (the ladder's
    // placement, whose vertices are M0-feasible by
    // construction), censused per round under the gate's
    // per-shell measure. The
    // best censused sheet is kept: a round that makes the
    // census worse (a bridge span, whose inserted midpoints
    // multiply inside-samples faster than they lift) hands
    // its predecessor to phase 2 instead.
    {
        let mut best_rows = rows.clone();
        let mut best_fixed = fixed.clone();
        // Sheets are compared by negative count, then
        // depth. (A fraction key was tried: subdivision
        // dilutes the fraction even when it deepens the
        // worst sample — the bridge class — and handed
        // phase 2 a maximal sheet whose censuses cost 4x.
        // Count-first keeps the substrate small; phase 2's
        // movable-vertex guarantee covers the bare-sheet
        // case the count key can produce.)
        let mut best_key: (usize, f64) = {
            let (_, readings) = band_census_full(ctx, body, &rows, wrap);
            let (w, nneg) = band_worst(&readings);
            (nneg, -w)
        };
        for _round in 0..BAND_MAX_ROUNDS {
            let (_, readings) = band_census_full(ctx, body, &rows, wrap);
            let (w, nneg) = band_worst(&readings);
            if dbg {
                eprintln!(
                    "garment-build: BAND-DEBUG phase1 sheet {}x{} worst {:+.5} neg {}",
                    rows.len(),
                    rows[0].len(),
                    w,
                    nneg
                );
            }
            if w >= 0.0 {
                cured = true;
                break;
            }
            let key = (nneg, -w);
            if key < best_key {
                best_key = key;
                best_rows = rows.clone();
                best_fixed = fixed.clone();
            }
            let mut changed = false;
            if rows.len() < BAND_MAX_ROWS {
                let gaps: Vec<bool> = vec![true; rows.len() - 1];
                let (r2, f2) = band_insert_rows(body, &rows, &fixed, &gaps);
                if r2.len() <= BAND_MAX_ROWS {
                    rows = r2;
                    fixed = f2;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        if !cured {
            // Phase 2 starts from the best sheet phase 1
            // censused (the ladder sheet is the round-0
            // candidate, so phase 2 never starts worse
            // than the ladder).
            let (_, readings) = band_census_full(ctx, body, &rows, wrap);
            let (w, nneg) = band_worst(&readings);
            if (nneg, -w) >= best_key {
                rows = best_rows;
                fixed = best_fixed;
            }
        }
    }
    if !cured {
        match band_polish_sheet(ctx, body, rows.clone(), fixed.clone(), wrap, dbg) {
            Some(r) => {
                rows = r;
                cured = true;
            }
            None => {
                // Second attempt from the ladder sheet
                // itself. Phase 1's subdivided substrates
                // cure the deep-sag strips, but the bust
                // band's polish converged only from the
                // ladder sheet plus its guarantee row —
                // the subdivided sheets' inserted vertices
                // sit in the crease wedge, where stage B
                // cannot drain them (measured v19/v20).
                if let Some(r) = band_polish_sheet(
                    ctx,
                    body,
                    ladder_rows.clone(),
                    ladder_fixed.clone(),
                    wrap,
                    dbg,
                ) {
                    rows = r;
                    cured = true;
                }
            }
        }
    }
    if !cured {
        return None;
    }
    // Committability is dual, mirroring the builder's own
    // gates: the per-shell census above (the G4 verdict)
    // AND the merged-soup vertex floor — the builder's
    // GWB-FIT clearance gate binds every panel vertex at
    // M0 >= floor, so a repaired sheet must pre-satisfy
    // it here (the polish enforces it iteration by
    // iteration; this is the final verification). The
    // ring-move guard below binds moved ring vertices at
    // the same bar, since the neighbouring strips' ladder
    // reads them as snap anchors.
    let (vmin, smin) = strip_mins(&rows, wrap, body);
    if dbg {
        eprintln!(
            "garment-build: BAND-DEBUG adoption gate: M0 vmin {:+.5} smin {:+.5}",
            vmin, smin
        );
    }
    if vmin < STRIP_SAMPLE_FLOOR_M {
        return None;
    }
    // The gate's vertex census includes the ring rows:
    // verify them per-shell on the repaired sheet (the
    // polish may have moved ring vertices).
    {
        let ring_pts: Vec<[f32; 3]> = rows[0]
            .iter()
            .chain(rows[rows.len() - 1].iter())
            .copied()
            .collect();
        let readings = shell_census(&ctx.grid, body, &ctx.shells, &ctx.tri_shell, &ring_pts, false);
        if let Some((bad, pt)) = readings
            .iter()
            .zip(ring_pts.iter())
            .find(|(r, _)| r.signed_m < 0.0)
        {
            if dbg {
                eprintln!(
                    "garment-build: BAND-DEBUG ring check failed: {:+.5} shell {:?} at {:?}",
                    bad.signed_m, bad.shell, pt
                );
            }
            return None;
        }
    }
    // Ring write-back: ring-row vertices whose final
    // position differs from the ladder sheet's. (The
    // repaired sheet's first/last rows are the input
    // sheet's first/last rows — the rings — whatever the
    // repaired sheet's row count.)
    let mut ring_moves: Vec<(bool, usize, [f32; 3])> = Vec::new();
    for (is_bottom, r, sr) in [
        (false, 0usize, 0usize),
        (true, rows.len() - 1, sheet.len() - 1),
    ] {
        for (c, p) in rows[r].iter().enumerate() {
            if *p != sheet[sr][c] {
                ring_moves.push((is_bottom, c, *p));
            }
        }
    }
    if !ring_moves.is_empty() {
        let moved: Vec<[f32; 3]> = ring_moves.iter().map(|m| m.2).collect();
        let smp = measure_signed_clearance(&moved, body);
        if smp.iter().any(|s| s.signed_m < STRIP_SAMPLE_FLOOR_M) {
            if dbg {
                eprintln!("garment-build: BAND-DEBUG ring-move M0 guard refused");
            }
            return None;
        }
    }
    Some((
        rows[1..rows.len() - 1].to_vec(),
        vmin,
        smin,
        worst0,
        ring_moves,
    ))
}

fn refine_loft_strips(
    verts: &mut Vec<[f32; 3]>,
    vert_home: &mut Vec<(usize, usize)>,
    panel_geoms: &mut Vec<PanelGeometry>,
    wrap_flags: &[bool],
    panel_flipped: &[bool],
    body: &BodySurface,
    grid: f64,
) -> StripRefineStats {
    let mut stats = StripRefineStats {
        strips_refined: 0,
        max_subdiv: 1,
        inserted: 0,
        worst_sample_m: f64::MAX,
    };
    // The corridor band's per-shell context (the G4
    // gate's own measure machinery), built once per
    // refine pass over the body.
    let band_ctx = BandCtx::build(body);
    // The loft's weld map, rebuilt from the welded vertex
    // list (first index wins, as in the loft).
    let mut weld: std::collections::HashMap<(i64, i64, i64), usize> =
        std::collections::HashMap::new();
    for (i, p) in verts.iter().enumerate() {
        weld.entry(weld_key(p, grid)).or_insert(i);
    }
    for (pi, geom) in panel_geoms.iter_mut().enumerate() {
        let wrap = wrap_flags[pi];
        let rows = geom.rings.clone();
        if rows.len() < 2 {
            continue;
        }
        // Signed clearance of every ring vertex, per row.
        let flat: Vec<[f32; 3]> = rows
            .iter()
            .flat_map(|r| r.iter().map(|&i| verts[i]))
            .collect();
        let smp = measure_signed_clearance(&flat, body);
        let mut row_clear: Vec<Vec<f64>> = Vec::with_capacity(rows.len());
        let mut off = 0usize;
        for r in &rows {
            row_clear.push(
                smp[off..off + r.len()]
                    .iter()
                    .map(|s| s.signed_m)
                    .collect(),
            );
            off += r.len();
        }
        let mut new_rows: Vec<Vec<usize>> = vec![rows[0].clone()];
        for k in 0..rows.len() - 1 {
            let (ra, rb) = (&rows[k], &rows[k + 1]);
            let (ca, cb) = (&row_clear[k], &row_clear[k + 1]);
            let pa: Vec<[f32; 3]> = ra.iter().map(|&i| verts[i]).collect();
            let pb: Vec<[f32; 3]> = rb.iter().map(|&i| verts[i]).collect();
            // Candidate sheets for this strip. A sheet is
            // committable only when every inserted vertex
            // clears the clearance floor (the gate bar):
            // refinement must never make a passing build
            // fail its own gate. Among committable sheets
            // the best densified-sample minimum wins, and
            // the first sheet reaching the floor on both
            // readings is accepted outright. The ruled
            // strip (n = 1, no inserted vertices) is the
            // initial incumbent, so a strip whose class
            // resists refinement keeps its baseline
            // geometry and is reported, never worsened.
            let mut chosen: Vec<Vec<[f32; 3]>> = Vec::new();
            let mut chosen_n = 1usize;
            let mut chosen_min = f64::MIN;
            'ladder: for &n in &STRIP_SUBDIVS {
                let mids = snapped_rows(verts, body, ra, rb, ca, cb, n);
                let mut cand: Vec<Vec<[f32; 3]>> = vec![pa.clone()];
                cand.extend(mids.iter().cloned());
                cand.push(pb.clone());
                let (vmin, smin) = strip_mins(&cand, wrap, body);
                if vmin >= STRIP_SAMPLE_FLOOR_M {
                    if smin >= STRIP_SAMPLE_FLOOR_M {
                        chosen = mids;
                        chosen_n = n;
                        chosen_min = smin;
                        break 'ladder;
                    }
                    if smin > chosen_min {
                        chosen = mids.clone();
                        chosen_n = n;
                        chosen_min = smin;
                    }
                }
                if n >= 2 {
                    // The strip may cross a section-
                    // character transition where
                    // independent per-column snaps land on
                    // opposite branches of the body
                    // (L-212): try offset-surface
                    // relaxation at the same subdivision.
                    let relaxed =
                        relax_strip_rows(&mids, &pa, &pb, ca, cb, n, wrap, body);
                    let mut cand2: Vec<Vec<[f32; 3]>> = vec![pa.clone()];
                    cand2.extend(relaxed.iter().cloned());
                    cand2.push(pb.clone());
                    let (vmin2, smin2) = strip_mins(&cand2, wrap, body);
                    if vmin2 >= STRIP_SAMPLE_FLOOR_M {
                        if smin2 >= STRIP_SAMPLE_FLOOR_M {
                            chosen = relaxed;
                            chosen_n = n;
                            chosen_min = smin2;
                            break 'ladder;
                        }
                        if smin2 > chosen_min {
                            chosen = relaxed;
                            chosen_n = n;
                            chosen_min = smin2;
                        }
                    }
                }
            }
            // CORRIDOR BAND: census the ladder's chosen
            // sheet per-shell (the G4 measure) and repair it
            // against the implicated shells when it fails
            // there. A sheet the gate already passes is
            // untouched, byte for byte. Ring moves are
            // written back into the shared vertex list
            // before welding, so every consumer of the ring
            // sees the repaired geometry.
            {
                let mut sheet: Vec<Vec<[f32; 3]>> = Vec::with_capacity(chosen.len() + 2);
                sheet.push(pa.clone());
                sheet.extend(chosen.iter().cloned());
                sheet.push(pb.clone());
                if let Some((mids, bv, bs, bw, ring_moves)) =
                    band_refine_sheet(&band_ctx, body, &sheet, wrap)
                {
                    for (is_bottom, col, pos) in &ring_moves {
                        let ring = if *is_bottom {
                            &rows[k + 1]
                        } else {
                            &rows[k]
                        };
                        verts[ring[*col]] = *pos;
                    }
                    eprintln!(
                        "garment-build: BAND-REFINE panel {} strip {} -> {} rows, per-shell {:+.4} m cured (M0 vertex min {:+.4} m, sample min {:+.4} m, {} ring moves)",
                        pi,
                        k,
                        mids.len() + 2,
                        bw,
                        bv,
                        bs,
                        ring_moves.len()
                    );
                    chosen = mids;
                    chosen_n = chosen.len() + 1;
                    chosen_min = bs;
                }
            }
            stats.worst_sample_m = stats.worst_sample_m.min(chosen_min);
            if chosen_n > 1 || chosen_min < STRIP_SAMPLE_FLOOR_M {
                eprintln!(
                    "garment-build: STRIP-REFINE panel {} strip {} -> x{}, sample min {:+.4} m",
                    pi, k, chosen_n, chosen_min
                );
            }
            if chosen_n > 1 {
                stats.strips_refined += 1;
                stats.max_subdiv = stats.max_subdiv.max(chosen_n);
            }
            for row_pos in &chosen {
                let mut row_idx: Vec<usize> = Vec::with_capacity(row_pos.len());
                for p in row_pos {
                    let key = weld_key(p, grid);
                    let idx = *weld.entry(key).or_insert_with(|| {
                        verts.push(*p);
                        vert_home.push((pi, k));
                        stats.inserted += 1;
                        verts.len() - 1
                    });
                    row_idx.push(idx);
                }
                new_rows.push(row_idx);
            }
            new_rows.push(rows[k + 1].clone());
        }
        // Rebuild indices with the loft's triangulation
        // rule, re-applying the panel's flip decision.
        let mut indices: Vec<u32> = Vec::new();
        for k in 0..new_rows.len() - 1 {
            let count = new_rows[k].len();
            let top_i = if wrap { count } else { count - 1 };
            for i in 0..top_i {
                let i2 = if wrap { (i + 1) % count } else { i + 1 };
                let a = new_rows[k][i] as u32;
                let b = new_rows[k][i2] as u32;
                let c = new_rows[k + 1][i2] as u32;
                let d = new_rows[k + 1][i] as u32;
                if panel_flipped[pi] {
                    indices.extend_from_slice(&[a, c, b, a, d, c]);
                } else {
                    indices.extend_from_slice(&[a, b, c, a, c, d]);
                }
            }
        }
        geom.rings = new_rows;
        geom.indices = indices;
    }
    stats
}

fn compute_normals(verts: &[[f32; 3]], geoms: &[PanelGeometry]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; verts.len()];
    for geom in geoms {
        for tri in geom.indices.chunks_exact(3) {
            let (a, b, c) = (
                verts[tri[0] as usize],
                verts[tri[1] as usize],
                verts[tri[2] as usize],
            );
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            for &idx in tri {
                let e = &mut normals[idx as usize];
                e[0] += n[0];
                e[1] += n[1];
                e[2] += n[2];
            }
        }
    }
    for n in normals.iter_mut() {
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l > 0.0 {
            n[0] /= l;
            n[1] /= l;
            n[2] /= l;
        }
    }
    normals
}

fn edge_points(
    geom: &PanelGeometry,
    panel: &DraftPanel,
    edge: &str,
    verts: &[[f32; 3]],
) -> Vec<[f64; 3]> {
    let ring = if edge == "top" {
        &geom.rings[0]
    } else {
        geom.rings.last().unwrap()
    };
    let _ = panel;
    ring.iter()
        .map(|&i| {
            let p = verts[i];
            [p[0] as f64, p[1] as f64, p[2] as f64]
        })
        .collect()
}

fn nearest_gap(a: &[[f64; 3]], b: &[[f64; 3]]) -> f64 {
    let mut max_gap = 0.0f64;
    for p in a {
        let mut best = f64::MAX;
        for q in b {
            let d = (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2);
            if d < best {
                best = d;
            }
        }
        let d = best.sqrt();
        if d > max_gap {
            max_gap = d;
        }
    }
    max_gap
}

/// One vertex's signed clearance sample: the signed
/// distance to the closest body triangle (negative INSIDE
/// the body surface — the sign is the closest triangle's
/// outward normal applied to the point), the closest point
/// on that triangle, and the triangle's unit normal.
pub struct ClearanceSample {
    pub signed_m: f64,
    pub closest: [f64; 3],
    pub normal: [f64; 3],
}

/// Signed point-to-body-surface distances for every garment
/// vertex, via a uniform grid over body triangles
/// (deterministic: candidates are reduced by (distance,
/// triangle index)). This replaces the unsigned measurement
/// whose sign-blindness certified Prima's blouse at +1.85 mm
/// while 85 of its vertices sat inside the torso (L-201):
/// the signed form is the volumetric truth the census
/// measures, and it gates every panel (see the clearance
/// gate in `build`).
pub fn measure_signed_clearance(verts: &[[f32; 3]], body: &BodySurface) -> Vec<ClearanceSample> {
    let cell = 0.05f64;
    let key = |p: [f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] / cell).floor() as i64,
            (p[1] / cell).floor() as i64,
            (p[2] / cell).floor() as i64,
        )
    };
    let mut grid: std::collections::HashMap<(i64, i64, i64), Vec<u32>> =
        std::collections::HashMap::new();
    let mut large: Vec<u32> = Vec::new();
    for (ti, tri) in body.indices.chunks_exact(3).enumerate() {
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for &vi in tri {
            let p = body.positions[vi as usize];
            for a in 0..3 {
                lo[a] = lo[a].min(p[a] as f64);
                hi[a] = hi[a].max(p[a] as f64);
            }
        }
        let klo = key(lo);
        let khi = key(hi);
        if khi.0 - klo.0 > 8 || khi.1 - klo.1 > 8 || khi.2 - klo.2 > 8 {
            large.push(ti as u32);
            continue;
        }
        for x in klo.0..=khi.0 {
            for y in klo.1..=khi.1 {
                for z in klo.2..=khi.2 {
                    grid.entry((x, y, z)).or_default().push(ti as u32);
                }
            }
        }
    }
    let tri_pts = |ti: u32| -> [[f64; 3]; 3] {
        let tri = &body.indices[(ti as usize) * 3..(ti as usize) * 3 + 3];
        tri.iter()
            .map(|&vi| {
                let p = body.positions[vi as usize];
                [p[0] as f64, p[1] as f64, p[2] as f64]
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap()
    };
    verts
        .iter()
        .map(|v| {
            let p = [v[0] as f64, v[1] as f64, v[2] as f64];
            let c = key(p);
            let mut best = (f64::MAX, u32::MAX, p);
            let mut consider = |ti: u32, best: &mut (f64, u32, [f64; 3])| {
                let (q, d) = point_triangle_closest(p, tri_pts(ti));
                if (d, ti) < (best.0, best.1) {
                    *best = (d, ti, q);
                }
            };
            for &ti in &large {
                consider(ti, &mut best);
            }
            let mut radius = 0i64;
            loop {
                for x in (c.0 - radius)..=(c.0 + radius) {
                    for y in (c.1 - radius)..=(c.1 + radius) {
                        for z in (c.2 - radius)..=(c.2 + radius) {
                            if radius > 0
                                && (x - c.0).abs() != radius
                                && (y - c.1).abs() != radius
                                && (z - c.2).abs() != radius
                            {
                                continue;
                            }
                            if let Some(list) = grid.get(&(x, y, z)) {
                                for &ti in list {
                                    consider(ti, &mut best);
                                }
                            }
                        }
                    }
                }
                if best.0 <= radius as f64 * cell || radius > 6 {
                    break;
                }
                radius += 1;
            }
            let (dist, ti, q) = best;
            if ti == u32::MAX {
                return ClearanceSample {
                    signed_m: dist,
                    closest: q,
                    normal: [0.0, 0.0, 0.0],
                };
            }
            let t = tri_pts(ti);
            let u = crate::body::sub(t[1], t[0]);
            let w = crate::body::sub(t[2], t[0]);
            let n = [
                u[1] * w[2] - u[2] * w[1],
                u[2] * w[0] - u[0] * w[2],
                u[0] * w[1] - u[1] * w[0],
            ];
            let len = crate::body::dot(n, n).sqrt();
            let normal = if len > 0.0 {
                [n[0] / len, n[1] / len, n[2] / len]
            } else {
                [0.0, 0.0, 0.0]
            };
            let side = crate::body::dot(crate::body::sub(p, q), normal);
            ClearanceSample {
                signed_m: if side < 0.0 { -dist } else { dist },
                closest: q,
                normal,
            }
        })
        .collect()
}

/// Signed clearance per garment vertex (metres; negative =
/// inside the body). Kept under the historical name: every
/// consumer of the old unsigned values (panel buckets, the
/// fit report) now reads the signed truth, which agrees
/// with the unsigned value wherever the vertex is outside.
fn measure_clearance(verts: &[[f32; 3]], body: &BodySurface) -> Vec<f64> {
    measure_signed_clearance(verts, body)
        .iter()
        .map(|s| s.signed_m)
        .collect()
}

/// A uniform grid over the body triangle soup, built once
/// per census: the acceleration the per-shell measure and
/// the union-parity diagnostic share. (The build path's
/// `measure_signed_clearance` keeps its own grid: it is the
/// fit gate's measure and does not move with the census.)
struct SoupGrid {
    cell: f64,
    grid: std::collections::HashMap<(i64, i64, i64), Vec<u32>>,
    large: Vec<u32>,
    hi: [f64; 3],
}

impl SoupGrid {
    fn build(body: &BodySurface) -> SoupGrid {
        let cell = 0.05f64;
        let key = |p: [f64; 3]| -> (i64, i64, i64) {
            (
                (p[0] / cell).floor() as i64,
                (p[1] / cell).floor() as i64,
                (p[2] / cell).floor() as i64,
            )
        };
        let mut grid: std::collections::HashMap<(i64, i64, i64), Vec<u32>> =
            std::collections::HashMap::new();
        let mut large: Vec<u32> = Vec::new();
        let mut hi = [f64::MIN; 3];
        for p in &body.positions {
            for a in 0..3 {
                hi[a] = hi[a].max(p[a] as f64);
            }
        }
        for (ti, tri) in body.indices.chunks_exact(3).enumerate() {
            let mut lo = [f64::MAX; 3];
            let mut thi = [f64::MIN; 3];
            for &vi in tri {
                let p = body.positions[vi as usize];
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a] as f64);
                    thi[a] = thi[a].max(p[a] as f64);
                }
            }
            let klo = key(lo);
            let khi = key(thi);
            if khi.0 - klo.0 > 8 || khi.1 - klo.1 > 8 || khi.2 - klo.2 > 8 {
                large.push(ti as u32);
                continue;
            }
            for x in klo.0..=khi.0 {
                for y in klo.1..=khi.1 {
                    for z in klo.2..=khi.2 {
                        grid.entry((x, y, z)).or_default().push(ti as u32);
                    }
                }
            }
        }
        SoupGrid {
            cell,
            grid,
            large,
            hi,
        }
    }

    fn tri_pts(body: &BodySurface, ti: u32) -> [[f64; 3]; 3] {
        let tri = &body.indices[(ti as usize) * 3..(ti as usize) * 3 + 3];
        tri.iter()
            .map(|&vi| {
                let p = body.positions[vi as usize];
                [p[0] as f64, p[1] as f64, p[2] as f64]
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap()
    }
}

/// The body's shells for the per-shell census: one entry
/// per part in `BodySurface::part_index_ranges` (each part
/// is one closed-ish shell, per body.rs). A body carrying
/// no part ranges (unit fixtures) is the single shell of
/// its whole surface.
struct ShellSet {
    /// (index_start, index_count) per shell, into indices.
    ranges: Vec<(usize, usize)>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    names: Vec<String>,
    /// Patch classification (builder census fix, 2026-12-06):
    /// a shell whose sampled winding ceiling (see
    /// `shell_winding_ceiling`) stays below
    /// `PATCH_WINDING_CEILING` is a PATCH: a surface whose
    /// winding number cannot reach the inside test's 0.5
    /// bar anywhere in its volume, however deep a point
    /// sits -- Prima's Areola caps (120 disjoint triangles,
    /// no shared edges; ceiling 0.398, BIND-REPORT-AREOLA
    /// section 4). Patch shells are censused at vertices
    /// by the parity fallback in `per_shell_clearance`
    /// instead, and named in the census output.
    patch: Vec<bool>,
    /// Area-weighted mean facet normal per patch shell
    /// (the body's outward winding convention, the same one
    /// `signed_from` relies on); zero for closed shells.
    patch_normal: Vec<[f64; 3]>,
}

fn shell_set(body: &BodySurface) -> ShellSet {
    let ranges: Vec<(usize, usize)> = if body.part_index_ranges.is_empty() {
        vec![(0, body.indices.len())]
    } else {
        body.part_index_ranges.clone()
    };
    let mut lo = Vec::with_capacity(ranges.len());
    let mut hi = Vec::with_capacity(ranges.len());
    for &(start, count) in &ranges {
        let mut l = [f64::MAX; 3];
        let mut h = [f64::MIN; 3];
        for &vi in &body.indices[start..start + count] {
            let p = body.positions[vi as usize];
            for a in 0..3 {
                l[a] = l[a].min(p[a] as f64);
                h[a] = h[a].max(p[a] as f64);
            }
        }
        lo.push(l);
        hi.push(h);
    }
    let names = (0..ranges.len())
        .map(|i| {
            body.part_names
                .get(i)
                .cloned()
                .unwrap_or_else(|| "body".to_string())
        })
        .collect();
    let mut patch = Vec::with_capacity(ranges.len());
    let mut patch_normal = Vec::with_capacity(ranges.len());
    for &(start, count) in &ranges {
        let is_patch = shell_winding_ceiling(body, start, count) < PATCH_WINDING_CEILING;
        patch.push(is_patch);
        patch_normal.push(if is_patch {
            shell_mean_normal(body, start, count)
        } else {
            [0.0, 0.0, 0.0]
        });
    }
    ShellSet {
        ranges,
        lo,
        hi,
        names,
        patch,
        patch_normal,
    }
}

/// A shell is censused by the winding leg only when its
/// winding number can actually reach the leg's 0.5 bar
/// somewhere in its volume. The ceiling is sampled, not
/// assumed: probes sit just inside up to 48 of the shell's
/// facets, and the ceiling is the largest winding magnitude
/// seen. A closed shell probes ~1.0 at every facet; a
/// connected open surface (the pyramid bulge fixture)
/// probes high near its facets too. Prima's Areola caps
/// peak at 0.398 (BIND-REPORT-AREOLA section 4): they are
/// disjoint-facet samplings (120 triangles, no shared
/// edges), and no probe of them gets near the bar. The
/// classification bar sits midway between the regimes.
/// (The structural property -- no shared edges -- is the
/// caps' own; it does not classify on this body, whose
/// every part is exported as unindexed triangle soup.)
const PATCH_WINDING_CEILING: f64 = 0.75;

/// Sampled winding ceiling of one shell (see above).
fn shell_winding_ceiling(body: &BodySurface, start: usize, count: usize) -> f64 {
    let tris = count / 3;
    if tris == 0 {
        return 0.0;
    }
    let probes = tris.min(48);
    let mut ceiling = 0.0f64;
    for k in 0..probes {
        let ti = (start / 3 + k * tris / probes) as u32;
        let t = SoupGrid::tri_pts(body, ti);
        let u = crate::body::sub(t[1], t[0]);
        let w = crate::body::sub(t[2], t[0]);
        let n = crate::body::cross(u, w);
        let len = crate::body::dot(n, n).sqrt();
        if len == 0.0 {
            continue;
        }
        let area = 0.5 * len;
        let eps = 0.25 * area.sqrt();
        let c = [
            (t[0][0] + t[1][0] + t[2][0]) / 3.0,
            (t[0][1] + t[1][1] + t[2][1]) / 3.0,
            (t[0][2] + t[1][2] + t[2][2]) / 3.0,
        ];
        let p = [
            c[0] - n[0] / len * eps,
            c[1] - n[1] / len * eps,
            c[2] - n[2] / len * eps,
        ];
        ceiling = ceiling.max(shell_winding_signed(body, start, count, p).abs());
    }
    ceiling
}

/// Area-weighted mean facet normal of one shell,
/// normalized (the zero vector when the shell's facets
/// cancel out; the parity fallback then reads no point
/// inside, fail-closed).
fn shell_mean_normal(body: &BodySurface, start: usize, count: usize) -> [f64; 3] {
    let mut acc = [0.0f64; 3];
    for ti in (start / 3)..((start + count) / 3) {
        let t = SoupGrid::tri_pts(body, ti as u32);
        let u = crate::body::sub(t[1], t[0]);
        let w = crate::body::sub(t[2], t[0]);
        let n = crate::body::cross(u, w);
        for a in 0..3 {
            acc[a] += n[a];
        }
    }
    let len = crate::body::dot(acc, acc).sqrt();
    if len == 0.0 {
        [0.0, 0.0, 0.0]
    } else {
        [acc[0] / len, acc[1] / len, acc[2] / len]
    }
}

/// Triangle index -> shell index, from the shell ranges.
fn tri_shell_map(body: &BodySurface, shells: &ShellSet) -> Vec<u32> {
    let mut map = vec![0u32; body.indices.len() / 3];
    for (si, &(start, count)) in shells.ranges.iter().enumerate() {
        for t in (start / 3)..((start + count) / 3) {
            if t < map.len() {
                map[t] = si as u32;
            }
        }
    }
    map
}

/// One point's per-shell signed clearance: the
/// closest-triangle signed distance when the point is
/// inside a named shell (negative, the shell's index
/// carried), else the unsigned distance to the closest
/// body triangle (positive, no shell named).
struct ShellClearance {
    signed_m: f64,
    shell: Option<usize>,
}

/// Per-shell census of a point set: one clearance per
/// point, in input order, sharing one scratch buffer.
/// `patch_parity` selects the patch-shell inside test
/// (see `per_shell_clearance`): ON for bind-vertex point
/// sets (the verdict censuses), OFF for densified
/// surface samples and for the corridor-band polish,
/// whose behaviour is unchanged from before the fix.
fn shell_census(
    grid: &SoupGrid,
    body: &BodySurface,
    shells: &ShellSet,
    tri_shell: &[u32],
    points: &[[f32; 3]],
    patch_parity: bool,
) -> Vec<ShellClearance> {
    let mut best: Vec<Option<(f64, u32, [f64; 3])>> = vec![None; shells.ranges.len()];
    points
        .iter()
        .map(|p| {
            per_shell_clearance(
                grid,
                body,
                shells,
                tri_shell,
                [p[0] as f64, p[1] as f64, p[2] as f64],
                &mut best,
                patch_parity,
            )
        })
        .collect()
}

/// How far beyond a patch shell's bounding box its
/// inside region can extend, and how deep a parity
/// reading against it can reach (metres). A patch
/// encloses no volume of its own: the region behind it
/// (Prima's Areola vertices sit below the cap's box,
/// inside the volume the cap and the chest enclose) is
/// bounded by the neighbouring shells, and 30 mm is the
/// divergence band of record -- the same reach the
/// volumetric arbitration uses. Beyond it a point's
/// clearance is some other shell's business.
const PATCH_CANDIDATE_MARGIN_M: f64 = 0.030;

/// How deep a patch parity reading can reach (metres):
/// the patch inside test is a NEAR-SURFACE instrument.
/// A ray from a point far behind a disjoint patch can
/// leak through the gaps between facets and read odd
/// where the point is another shell's business entirely
/// (the fix's first gate run read a vertex 28.8 mm from
/// Prima's Areola_R cap as inside it, through exactly
/// such a leak). The patch penetrations of record are
/// 1.2--7.2 mm deep; past 10 mm the point sits behind
/// the neighbouring volumetric shell's surface as well,
/// and that shell's own legs name it there.
const PATCH_INSIDE_REACH_M: f64 = 0.010;

/// The grid walk both per-shell readers share: the
/// candidate shells for `p` (bounding box contains it),
/// each candidate's closest-triangle hit, and the global
/// closest hit, gathered with one expanding-ring walk
/// plus a direct-search fallback for any candidate the
/// walk's radius cap could not reach. `best` is scratch,
/// reset on entry, sized to the shell count.
fn collect_hits(
    grid: &SoupGrid,
    body: &BodySurface,
    shells: &ShellSet,
    tri_shell: &[u32],
    p: [f64; 3],
    best: &mut Vec<Option<(f64, u32, [f64; 3])>>,
) -> (Vec<usize>, Option<(f64, u32, [f64; 3])>) {
    let cand: Vec<usize> = (0..shells.ranges.len())
        .filter(|&s| {
            (0..3).all(|a| shells.lo[s][a] <= p[a] && p[a] <= shells.hi[s][a])
                || (shells.patch[s]
                    && (0..3).all(|a| {
                        shells.lo[s][a] - PATCH_CANDIDATE_MARGIN_M <= p[a]
                            && p[a] <= shells.hi[s][a] + PATCH_CANDIDATE_MARGIN_M
                    }))
        })
        .collect();
    for slot in best.iter_mut() {
        *slot = None;
    }
    let mut global: Option<(f64, u32, [f64; 3])> = None;
    let mut consider = |ti: u32,
                        best: &mut Vec<Option<(f64, u32, [f64; 3])>>,
                        global: &mut Option<(f64, u32, [f64; 3])>| {
        let (q, d) = point_triangle_closest(p, SoupGrid::tri_pts(body, ti));
        if global.map_or(true, |(bd, bti, _)| (d, ti) < (bd, bti)) {
            *global = Some((d, ti, q));
        }
        let s = tri_shell[ti as usize] as usize;
        if cand.contains(&s) && best[s].map_or(true, |(bd, bti, _)| (d, ti) < (bd, bti)) {
            best[s] = Some((d, ti, q));
        }
    };
    let cell = grid.cell;
    let c = (
        (p[0] / cell).floor() as i64,
        (p[1] / cell).floor() as i64,
        (p[2] / cell).floor() as i64,
    );
    for &ti in &grid.large {
        consider(ti, best, &mut global);
    }
    let mut radius = 0i64;
    loop {
        for x in (c.0 - radius)..=(c.0 + radius) {
            for y in (c.1 - radius)..=(c.1 + radius) {
                for z in (c.2 - radius)..=(c.2 + radius) {
                    if radius > 0
                        && (x - c.0).abs() != radius
                        && (y - c.1).abs() != radius
                        && (z - c.2).abs() != radius
                    {
                        continue;
                    }
                    if let Some(list) = grid.grid.get(&(x, y, z)) {
                        for &ti in list {
                            consider(ti, best, &mut global);
                        }
                    }
                }
            }
        }
        let settled = global.is_some()
            && cand
                .iter()
                .all(|&s| best[s].map_or(false, |(d, _, _)| (radius as f64) * cell >= d));
        if settled || radius > 6 {
            break;
        }
        radius += 1;
    }
    // Any candidate shell the grid walk could not reach
    // (its closest triangle lies beyond the walk's cap) is
    // read by direct search: correctness over speed, and
    // unreachable for points near the surface.
    for &s in &cand {
        if best[s].is_none() {
            let (start, count) = shells.ranges[s];
            let mut b: Option<(f64, u32, [f64; 3])> = None;
            for t in (start / 3)..((start + count) / 3) {
                let ti = t as u32;
                let (q, d) = point_triangle_closest(p, SoupGrid::tri_pts(body, ti));
                if b.map_or(true, |(bd, bti, _)| (d, ti) < (bd, bti)) {
                    b = Some((d, ti, q));
                }
            }
            best[s] = b;
        }
    }
    (cand, global)
}

/// One point's per-shell signed clearance. Candidate
/// shells are the parts whose bounding box contains the
/// point (a point inside a shell is inside its box). A
/// point is inside a candidate shell when BOTH of the
/// shell's own tests agree: its closest-triangle signed
/// distance to the shell is negative, and the shell's
/// generalized winding number at the point exceeds one
/// half. Neither test suffices alone on these bodies:
/// the sign is a plane test, and it reads a point 93 mm
/// clear of Prima's diagonal arm tube, inside the arm
/// part's bounding slab, as -93 mm of penetration;
/// column parity (draft.rs `column_inside`) fails the
/// other way on shells with a horizontal opening -- the
/// Torso part's open bottom rim makes columns that clip
/// the torso and exit the rim read odd for points in
/// front of the chest. The winding number is the
/// volumetric truth both approximate: ~1 inside a shell
/// (open rims discount it only by their solid angle),
/// ~0 at distance, whatever the openings. Inside, the
/// signed clearance is the closest-triangle signed
/// distance; outside every shell it is the unsigned
/// distance to the closest body triangle, positive,
/// with no shell named.
fn per_shell_clearance(
    grid: &SoupGrid,
    body: &BodySurface,
    shells: &ShellSet,
    tri_shell: &[u32],
    p: [f64; 3],
    best: &mut Vec<Option<(f64, u32, [f64; 3])>>,
    patch_parity: bool,
) -> ShellClearance {
    let (cand, global) = collect_hits(grid, body, shells, tri_shell, p, best);
    if cand.is_empty() {
        return ShellClearance {
            signed_m: global.map_or(f64::MAX, |(d, _, _)| d),
            shell: None,
        };
    }
    let mut worst: Option<(f64, usize)> = None;
    for &s in &cand {
        if let Some(hit) = best[s] {
            let signed = signed_from(body, p, hit);
            let v = if shells.patch[s] {
                // Patch shell: in a VERTEX census the
                // parity fallback decides (see
                // `patch_inside`) -- the winding leg is no
                // verdict there, its ceiling being under
                // the bar. In a SAMPLE census the parity
                // fallback does not run (it reads a patch's
                // rim shadow as inside: 69 graze/shadow
                // samples on Prima's composed blouse, every
                // groove vertex cured); samples keep the
                // winding leg, which is sound where it can
                // fire at all (a sample deep in a patch's
                // throat) and silent in the low-winding
                // region where the vertex class lives.
                if patch_parity && patch_inside(body, shells, s, p, hit) {
                    -hit.0
                } else if signed < 0.0 && shell_winding(body, shells, s, p) > 0.5 {
                    signed
                } else {
                    hit.0
                }
            } else if signed < 0.0 && shell_winding(body, shells, s, p) > 0.5 {
                signed
            } else {
                hit.0
            };
            if worst.map_or(true, |(w, _)| v < w) {
                worst = Some((v, s));
            }
        }
    }
    // The global closest distance is the floor of every
    // shell's positive reading, and it can never beat a
    // negative (inside) reading: the sample's clearance
    // is the per-shell value when one is negative, and
    // the global distance otherwise.
    match worst {
        Some((v, s)) if v < 0.0 => ShellClearance {
            signed_m: v,
            shell: Some(s),
        },
        _ => ShellClearance {
            signed_m: global.map_or(f64::MAX, |(d, _, _)| d),
            shell: None,
        },
    }
}

/// Signed distance of `p` from one closest-triangle hit:
/// the hit's distance, negated when `p` lies on the
/// inner side of the triangle's winding normal (the M0
/// sign convention, applied per shell).
fn signed_from(body: &BodySurface, p: [f64; 3], hit: (f64, u32, [f64; 3])) -> f64 {
    let (d, ti, q) = hit;
    let t = SoupGrid::tri_pts(body, ti);
    let u = crate::body::sub(t[1], t[0]);
    let w = crate::body::sub(t[2], t[0]);
    let n = crate::body::cross(u, w);
    let len = crate::body::dot(n, n).sqrt();
    if len == 0.0 {
        return d;
    }
    let n = [n[0] / len, n[1] / len, n[2] / len];
    let side = crate::body::dot(crate::body::sub(p, q), n);
    if side < 0.0 {
        -d
    } else {
        d
    }
}

/// Generalized winding number of shell `s` at `p`
/// (Van Oosterom & Strackee solid angles, summed over
/// the shell's triangles; the absolute value, so shell
/// winding direction does not matter): 1 inside a closed
/// shell, discounted by the solid angle of any openings
/// in an open one, ~0 far outside. The volumetric inside
/// test the census of record pairs with the
/// closest-triangle sign.
fn shell_winding(body: &BodySurface, shells: &ShellSet, s: usize, p: [f64; 3]) -> f64 {
    let (start, count) = shells.ranges[s];
    shell_winding_signed(body, start, count, p).abs()
}

/// Signed generalized winding number of one shell given
/// by index range (no absolute value: the sign carries
/// which side of the shell's winding orientation `p`
/// sits on).
fn shell_winding_signed(body: &BodySurface, start: usize, count: usize, p: [f64; 3]) -> f64 {
    let mut sum = 0.0f64;
    for ti in (start / 3)..((start + count) / 3) {
        let t = SoupGrid::tri_pts(body, ti as u32);
        let a = crate::body::sub(t[0], p);
        let b = crate::body::sub(t[1], p);
        let c = crate::body::sub(t[2], p);
        let la = crate::body::dot(a, a).sqrt();
        let lb = crate::body::dot(b, b).sqrt();
        let lc = crate::body::dot(c, c).sqrt();
        let num = crate::body::dot(a, crate::body::cross(b, c));
        let den = la * lb * lc
            + crate::body::dot(a, b) * lc
            + crate::body::dot(b, c) * la
            + crate::body::dot(c, a) * lb;
        sum += 2.0 * num.atan2(den);
    }
    sum / (4.0 * std::f64::consts::PI)
}

/// Inside test for a PATCH shell (see `ShellSet::patch`):
/// the winding leg can never fire on a patch, and the
/// closest facet's plane sign is facet-dependent on
/// disjoint facets, so neither is consulted. Two legs,
/// both patch-global (BIND-REPORT-AREOLA sections 1, 4):
/// (1) Side: the point lies on the inner side of the
/// patch's mean plane -- the dot of (p - closest point)
/// with the patch's area-weighted mean facet normal is
/// negative. (The caps' facets wind inconsistently, so
/// the mean is a direction of record rather than an
/// orientation proof; the legs were calibrated on the
/// body of record -- they separate Prima's Areola five
/// from their clear neighbour by millimetres.) (2) Parity: a ray from the point crosses
/// the patch's triangles an odd number of times along at
/// least one of seven directions -- the six axes and the
/// mean normal. A patch is a one-sided surface, so no
/// single ray direction sees every point behind it:
/// Prima's Areola five sit under the cap's lower rim,
/// invisible to the +Y and mean-normal rays, and are seen
/// by the medial (+X, toward the midline) ray, which
/// exits through the cap's medial slope; the clear
/// neighbour 19699 crosses evenly on every axis and
/// fails the side leg besides. A point in front of,
/// above, or lateral to the patch reads even or fails
/// the side leg and stays clear. The reading is
/// reach-guarded: past `PATCH_CANDIDATE_MARGIN_M` the
/// point's clearance is some other shell's business.
fn patch_inside(
    body: &BodySurface,
    shells: &ShellSet,
    s: usize,
    p: [f64; 3],
    hit: (f64, u32, [f64; 3]),
) -> bool {
    if hit.0 > PATCH_INSIDE_REACH_M {
        return false;
    }
    let n = shells.patch_normal[s];
    if crate::body::dot(n, n) == 0.0 {
        return false;
    }
    if crate::body::dot(crate::body::sub(p, hit.2), n) >= 0.0 {
        return false;
    }
    let (start, count) = shells.ranges[s];
    if ray_crossings(body, start, count, p, n) % 2 == 1 {
        return true;
    }
    // The +Y ray is deliberately NOT a leg: a patch's
    // overhang shadow falls along it -- points below the
    // patch's rim, outside its volume and clear of every
    // shell, read odd on the vertical ray alone (the
    // fix's first gate run flagged Prima's underbust row
    // against Areola_R on exactly that leg). The remaining
    // axes and the mean normal see the defect classes of
    // record (medial ray for the rim-under points, front
    // ray for the shallow pair).
    let dirs = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    dirs.iter()
        .any(|d| ray_crossings(body, start, count, p, *d) % 2 == 1)
}

/// Crossings of the ray `p + t * dir` (t beyond a hair)
/// with one shell's triangles: Moeller-Trumbore, the
/// `union_parity_inside` formulation, range-limited to
/// the shell.
fn ray_crossings(
    body: &BodySurface,
    start: usize,
    count: usize,
    p: [f64; 3],
    dir: [f64; 3],
) -> usize {
    let mut crossings = 0usize;
    for ti in (start / 3)..((start + count) / 3) {
        let t = SoupGrid::tri_pts(body, ti as u32);
        let e1 = crate::body::sub(t[1], t[0]);
        let e2 = crate::body::sub(t[2], t[0]);
        let pv = [
            dir[1] * e2[2] - dir[2] * e2[1],
            dir[2] * e2[0] - dir[0] * e2[2],
            dir[0] * e2[1] - dir[1] * e2[0],
        ];
        let det = crate::body::dot(e1, pv);
        if det.abs() < 1e-12 {
            continue;
        }
        let inv = 1.0 / det;
        let tv = crate::body::sub(p, t[0]);
        let u = crate::body::dot(tv, pv) * inv;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let qv = [
            tv[1] * e1[2] - tv[2] * e1[1],
            tv[2] * e1[0] - tv[0] * e1[2],
            tv[0] * e1[1] - tv[1] * e1[0],
        ];
        let v = crate::body::dot(dir, qv) * inv;
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let tdist = crate::body::dot(e2, qv) * inv;
        if tdist > 1e-9 {
            crossings += 1;
        }
    }
    crossings
}

/// Six-axis parity vote for one shell: on how many of
/// the six axis rays from `p` the shell's crossing count
/// is odd. The volumetric arbitration's second leg --
/// parity in one direction can be fooled by openings and
/// stacked shells (the L-220 record); a majority of axes
/// is the robust form.
fn shell_parity_votes(body: &BodySurface, shells: &ShellSet, s: usize, p: [f64; 3]) -> usize {
    let (start, count) = shells.ranges[s];
    let dirs = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    dirs.iter()
        .filter(|d| ray_crossings(body, start, count, p, **d) % 2 == 1)
        .count()
}

/// Union ray-parity inside test (DIAGNOSTIC ONLY -- never
/// the verdict): a vertical ray from `p` crosses the
/// merged body soup an odd number of times. Over open,
/// interpenetrating shells parity reads odd in hollows
/// that are outside every shell (the L-220 armpit
/// artefact) and even inside a shell stacked under
/// another shell along the ray -- which is why parity is
/// reported beside the per-shell verdict, never as it.
fn union_parity_inside(grid: &SoupGrid, body: &BodySurface, p: [f64; 3]) -> bool {
    let cell = grid.cell;
    let cx = (p[0] / cell).floor() as i64;
    let cz = (p[2] / cell).floor() as i64;
    let y0 = (p[1] / cell).floor() as i64;
    let y1 = (grid.hi[1] / cell).floor() as i64;
    let mut ids: Vec<u32> = grid.large.clone();
    for y in y0..=y1 {
        if let Some(list) = grid.grid.get(&(cx, y, cz)) {
            ids.extend_from_slice(list);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    let dir = [0.0f64, 1.0, 0.0];
    let mut crossings = 0usize;
    for ti in ids {
        let t = SoupGrid::tri_pts(body, ti);
        let e1 = crate::body::sub(t[1], t[0]);
        let e2 = crate::body::sub(t[2], t[0]);
        let pv = [
            dir[1] * e2[2] - dir[2] * e2[1],
            dir[2] * e2[0] - dir[0] * e2[2],
            dir[0] * e2[1] - dir[1] * e2[0],
        ];
        let det = crate::body::dot(e1, pv);
        if det.abs() < 1e-12 {
            continue;
        }
        let inv = 1.0 / det;
        let tv = crate::body::sub(p, t[0]);
        let u = crate::body::dot(tv, pv) * inv;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let qv = [
            tv[1] * e1[2] - tv[2] * e1[1],
            tv[2] * e1[0] - tv[0] * e1[2],
            tv[0] * e1[1] - tv[1] * e1[0],
        ];
        let v = crate::body::dot(dir, qv) * inv;
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let tdist = crate::body::dot(e2, qv) * inv;
        if tdist > 1e-9 {
            crossings += 1;
        }
    }
    crossings % 2 == 1
}

/// The densified census of record (bar G4, clothing-harvest
/// AUTHORING-SPEC §2): every garment triangle is sampled at
/// its three edge midpoints and its centroid -- four samples
/// per triangle -- and every sample's signed clearance is
/// read PER SHELL (Owner ruling 2026-12-03, on the L-220
/// evidence): a sample counts as penetrating only when it
/// is inside a named body shell under that shell's own
/// inside tests (closest-triangle sign and generalized
/// winding number, per `per_shell_clearance`), with the
/// shell's closest-triangle distance as the depth, and
/// the shell is named in the census. The merged-soup M0 reading and the union
/// ray-parity reading are computed over the same samples
/// and reported as diagnostics only: the M0 sign can call
/// a wedge point inside on a neighbouring shell's normal,
/// and parity over open, interpenetrating shells reads
/// inside in hollows that are outside every shell (the
/// armhole6 headline of L-220: 18.3 mm of parity depth at a
/// point +16.6 mm clear of the nearest shell; the garment's
/// true per-shell worst on that freeze was -5.4 mm). The
/// vertex census is reported beside the densified census
/// from the same per-shell measure. A garment can pass the
/// vertex census while its surface cuts inside the body
/// between vertices (the loft-strip class, L-212); the
/// densified census is the bar that sees it. Pass bar:
/// worst sample >= 0; the negative-sample count is always
/// reported alongside.
pub struct DensifiedCensus {
    /// Densified samples taken (4 per triangle).
    pub samples: usize,
    /// Samples reading inside a named shell (per-shell < 0).
    pub negative: usize,
    /// Worst (minimum) densified sample, metres.
    pub worst_m: f64,
    /// Shell the worst densified sample penetrates (None
    /// when no densified sample is negative).
    pub worst_shell: Option<String>,
    /// Negative densified samples per shell, in part
    /// order, shells with none omitted.
    pub shell_negatives: Vec<(String, usize)>,
    /// Vertex-census negatives beside the densified count.
    pub vertex_negative: usize,
    /// Vertex-census worst (minimum), metres.
    pub vertex_worst_m: f64,
    /// Shell the worst vertex penetrates (None when the
    /// vertex census is clean).
    pub vertex_worst_shell: Option<String>,
    /// DIAGNOSTIC (not the verdict): merged-soup M0
    /// negatives over the same densified samples.
    pub m0_negative: usize,
    /// DIAGNOSTIC: merged-soup M0 worst over the samples.
    pub m0_worst_m: f64,
    /// DIAGNOSTIC (not the verdict): densified samples the
    /// union ray-parity test reads as inside.
    pub union_negative: usize,
    /// DIAGNOSTIC: deepest union-parity reading (negative
    /// metres; None when parity reads no sample inside).
    pub union_worst_m: Option<f64>,
    /// Vertex-census readings overturned by volumetric
    /// arbitration (see `arbitrated_census`): vertices the
    /// base per-shell measure read clear that winding AND
    /// parity both read inside a named shell. The flipped
    /// readings are already folded into `vertex_negative`
    /// and `vertex_worst_m`; this count is the divergence
    /// surfaced, never silent.
    pub vertex_divergence: usize,
    /// Worst (minimum) overturned reading, metres (None
    /// when no vertex was overturned).
    pub vertex_divergence_worst_m: Option<f64>,
    /// Shells censused by the parity fallback because
    /// their winding ceiling cannot reach the inside
    /// test's bar (patch shells), in part order. Patch
    /// shells are censused by the parity fallback at
    /// VERTICES (this census's vertex leg and the
    /// boundary-loop census). The densified sample leg
    /// judges a patch by the winding leg alone: parity
    /// at samples reads the patch's rim shadow and its
    /// sub-millimetre facet grazes as inside (measured
    /// on Prima's composed blouse: 69 flagged samples
    /// against Areola_L, 0.05--0.9 mm from the surface,
    /// with every groove vertex cured), so a surface-only
    /// cut through a patch's low-winding region between
    /// clear vertices is outside this census's reach, a
    /// stated limit.
    pub patch_shells: Vec<String>,
}

/// Signed censuses (vertex + densified, bar G4) of a garment
/// given as unique vertices and triangles, under the
/// per-shell measure of record.
pub fn densified_census(
    verts: &[[f32; 3]],
    tris: &[[[f32; 3]; 3]],
    body: &BodySurface,
) -> DensifiedCensus {
    let grid = SoupGrid::build(body);
    let shells = shell_set(body);
    let tri_shell = tri_shell_map(body, &shells);
    let (v, vertex_divergence, divergence_worst) =
        arbitrated_census(&grid, body, &shells, &tri_shell, verts);
    let vertex_divergence_worst_m = divergence_worst.map(|(w, _)| w);
    let patch_shells: Vec<String> = shells
        .patch
        .iter()
        .enumerate()
        .filter(|(_, &is_patch)| is_patch)
        .map(|(i, _)| shells.names[i].clone())
        .collect();
    let vertex_negative = v.iter().filter(|s| s.signed_m < 0.0).count();
    let (vertex_worst_m, vertex_worst_shell) = v
        .iter()
        .min_by(|a, b| a.signed_m.partial_cmp(&b.signed_m).unwrap())
        .map(|s| {
            (
                s.signed_m,
                if s.signed_m < 0.0 {
                    s.shell.map(|i| shells.names[i].clone())
                } else {
                    None
                },
            )
        })
        .unwrap_or((f64::MAX, None));
    let mut samples: Vec<[f32; 3]> = Vec::with_capacity(tris.len() * 4);
    for [a, b, c] in tris {
        let mid = |p: [f32; 3], q: [f32; 3]| {
            [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0, (p[2] + q[2]) / 2.0]
        };
        samples.push(mid(*a, *b));
        samples.push(mid(*b, *c));
        samples.push(mid(*c, *a));
        samples.push([
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ]);
    }
    let s = shell_census(&grid, body, &shells, &tri_shell, &samples, false);
    let negative = s.iter().filter(|x| x.signed_m < 0.0).count();
    let (worst_m, worst_shell) = s
        .iter()
        .min_by(|a, b| a.signed_m.partial_cmp(&b.signed_m).unwrap())
        .map(|x| {
            (
                x.signed_m,
                if x.signed_m < 0.0 {
                    x.shell.map(|i| shells.names[i].clone())
                } else {
                    None
                },
            )
        })
        .unwrap_or((f64::MAX, None));
    let mut per_shell: Vec<usize> = vec![0; shells.ranges.len()];
    for x in &s {
        if x.signed_m < 0.0 {
            if let Some(i) = x.shell {
                per_shell[i] += 1;
            }
        }
    }
    let shell_negatives: Vec<(String, usize)> = per_shell
        .iter()
        .enumerate()
        .filter(|(_, &n)| n > 0)
        .map(|(i, &n)| (shells.names[i].clone(), n))
        .collect();
    // Diagnostics over the same samples: the merged-soup
    // M0 reading (the pre-2026-12-03 census of record) and
    // the union ray-parity reading. Neither is the verdict.
    let m = measure_signed_clearance(&samples, body);
    let m0_negative = m.iter().filter(|x| x.signed_m < 0.0).count();
    let m0_worst_m = m.iter().map(|x| x.signed_m).fold(f64::MAX, f64::min);
    let mut union_negative = 0usize;
    let mut union_depth = 0.0f64;
    for (i, pt) in samples.iter().enumerate() {
        let p = [pt[0] as f64, pt[1] as f64, pt[2] as f64];
        if union_parity_inside(&grid, body, p) {
            union_negative += 1;
            union_depth = union_depth.max(m[i].signed_m.abs());
        }
    }
    DensifiedCensus {
        samples: samples.len(),
        negative,
        worst_m,
        worst_shell,
        shell_negatives,
        vertex_negative,
        vertex_worst_m,
        vertex_worst_shell,
        m0_negative,
        m0_worst_m,
        union_negative,
        union_worst_m: if union_negative > 0 {
            Some(-union_depth)
        } else {
            None
        },
        vertex_divergence,
        vertex_divergence_worst_m,
        patch_shells,
    }
}

/// Volumetric arbitration over a point census (builder
/// census fix, 2026-12-06): the per-shell measure's inside
/// test ANDs the closest-triangle sign with the winding
/// number, so a vertex volumetrically inside a shell but
/// sitting on the positive side of its closest triangle --
/// Prima's boundary-loop triplet 93/94/95, inside the
/// Torso volume against the shoulder-slope patch whose
/// plane they clear by +0.055/+1.391/+3.234 mm -- reads as
/// its unsigned distance (+18.7/+21.1/+23.0 mm) and never
/// surfaces in any verdict. For every point the base
/// census reads clear, arbitration re-asks the volumetric
/// question per candidate (non-patch) shell: the shell's
/// winding number at the point AND a six-axis ray-parity
/// majority must BOTH read inside, and the shell's closest
/// distance must lie inside the stated band -- beyond
/// `ARBITRATION_TOLERANCE_M` (at or under it, the reading
/// is a sub-bar clearance case for the clearance gates,
/// not a volumetric flip) and within
/// `ARBITRATION_REACH_M` (the divergence class on record
/// sits at 18.7--23.0 mm). Both legs agreeing flips the
/// reading to the negative distance with the shell named;
/// flips are counted and returned, never silent. Patch
/// shells are skipped here: the base measure already
/// censuses them by parity.
const ARBITRATION_TOLERANCE_M: f64 = 0.0005;
const ARBITRATION_REACH_M: f64 = 0.030;

fn arbitrated_census(
    grid: &SoupGrid,
    body: &BodySurface,
    shells: &ShellSet,
    tri_shell: &[u32],
    points: &[[f32; 3]],
) -> (Vec<ShellClearance>, usize, Option<(f64, String)>) {
    let mut out = shell_census(grid, body, shells, tri_shell, points, true);
    let mut best: Vec<Option<(f64, u32, [f64; 3])>> = vec![None; shells.ranges.len()];
    let mut flips = 0usize;
    let mut worst: Option<(f64, String)> = None;
    for (i, pt) in points.iter().enumerate() {
        if out[i].signed_m < 0.0 {
            continue;
        }
        let p = [pt[0] as f64, pt[1] as f64, pt[2] as f64];
        let (cand, _global) = collect_hits(grid, body, shells, tri_shell, p, &mut best);
        for &s in &cand {
            if shells.patch[s] {
                continue;
            }
            let Some(hit) = best[s] else { continue };
            if hit.0 <= ARBITRATION_TOLERANCE_M || hit.0 > ARBITRATION_REACH_M {
                continue;
            }
            if shell_winding(body, shells, s, p) <= 0.5 {
                continue;
            }
            if shell_parity_votes(body, shells, s, p) < 4 {
                continue;
            }
            if -hit.0 < out[i].signed_m {
                out[i] = ShellClearance {
                    signed_m: -hit.0,
                    shell: Some(s),
                };
            }
        }
        if out[i].signed_m < 0.0 {
            flips += 1;
            if worst.as_ref().map_or(true, |(w, _)| out[i].signed_m < *w) {
                worst = Some((out[i].signed_m, shells.names[out[i].shell.unwrap()].clone()));
            }
        }
    }
    (out, flips, worst)
}

/// Census of a garment's boundary-loop vertices (builder
/// census fix, 2026-12-06): the vertices on edges with
/// exactly one incident triangle -- the panel boundary
/// loops, whose vertices the build's closure path places
/// and the bind-position defect class lives on (the Torso
/// triplet 93/94/95 are boundary-loop vertices). The FULL
/// loops are censused, not a sample of them, under the
/// same arbitrated per-shell measure as the vertex
/// census.
pub struct BoundaryLoopCensus {
    /// Boundary-loop vertices censused.
    pub vertices: usize,
    /// Boundary-loop vertices reading inside a named shell.
    pub negative: usize,
    /// Worst (minimum) boundary-loop reading, metres.
    pub worst_m: f64,
    /// Shell the worst boundary-loop vertex penetrates
    /// (None when the boundary census is clean).
    pub worst_shell: Option<String>,
}

pub fn boundary_loop_census(
    verts: &[[f32; 3]],
    tris: &[[[f32; 3]; 3]],
    body: &BodySurface,
) -> BoundaryLoopCensus {
    use std::collections::HashMap;
    let index_of: HashMap<[u32; 3], usize> = verts
        .iter()
        .enumerate()
        .map(|(i, v)| ([v[0].to_bits(), v[1].to_bits(), v[2].to_bits()], i))
        .collect();
    let mut edge_count: HashMap<(usize, usize), usize> = HashMap::new();
    for tri in tris {
        let idx: Vec<usize> = tri
            .iter()
            .filter_map(|v| {
                index_of
                    .get(&[v[0].to_bits(), v[1].to_bits(), v[2].to_bits()])
                    .copied()
            })
            .collect();
        if idx.len() != 3 {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (idx[k], idx[(k + 1) % 3]);
            *edge_count.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let mut on_boundary: Vec<bool> = vec![false; verts.len()];
    for (&(a, b), &n) in &edge_count {
        if n == 1 {
            on_boundary[a] = true;
            on_boundary[b] = true;
        }
    }
    let points: Vec<[f32; 3]> = verts
        .iter()
        .zip(on_boundary.iter())
        .filter(|(_, &b)| b)
        .map(|(v, _)| *v)
        .collect();
    let grid = SoupGrid::build(body);
    let shells = shell_set(body);
    let tri_shell = tri_shell_map(body, &shells);
    let (readings, _flips, _flip_worst) =
        arbitrated_census(&grid, body, &shells, &tri_shell, &points);
    let negative = readings.iter().filter(|r| r.signed_m < 0.0).count();
    let (worst_m, worst_shell) = readings
        .iter()
        .min_by(|a, b| a.signed_m.partial_cmp(&b.signed_m).unwrap())
        .map(|r| {
            (
                r.signed_m,
                if r.signed_m < 0.0 {
                    r.shell.map(|i| shells.names[i].clone())
                } else {
                    None
                },
            )
        })
        .unwrap_or((f64::MAX, None));
    BoundaryLoopCensus {
        vertices: points.len(),
        negative,
        worst_m,
        worst_shell,
    }
}


fn point_triangle_closest(p: [f64; 3], t: [[f64; 3]; 3]) -> ([f64; 3], f64) {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = crate::body::sub(b, a);
    let ac = crate::body::sub(c, a);
    let ap = crate::body::sub(p, a);
    let dist = |q: [f64; 3]| crate::body::dot(crate::body::sub(p, q), crate::body::sub(p, q)).sqrt();
    let d1 = crate::body::dot(ab, ap);
    let d2 = crate::body::dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, dist(a));
    }
    let bp = crate::body::sub(p, b);
    let d3 = crate::body::dot(ab, bp);
    let d4 = crate::body::dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, dist(b));
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v];
        return (q, dist(q));
    }
    let cp = crate::body::sub(p, c);
    let d5 = crate::body::dot(ab, cp);
    let d6 = crate::body::dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, dist(c));
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w];
        return (q, dist(q));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let q = [
            b[0] + (c[0] - b[0]) * w,
            b[1] + (c[1] - b[1]) * w,
            b[2] + (c[2] - b[2]) * w,
        ];
        return (q, dist(q));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    (q, dist(q))
}

/// The signed clearance every garment vertex must reach
/// under CONFORM (metres).
pub const CONFORM_TARGET_M: f64 = 0.001;
/// A tapered neighbour is never pushed past this signed
/// clearance (metres).
const CONFORM_TAPER_CAP_M: f64 = 0.003;
const CONFORM_MAX_PASSES: usize = 6;

/// What CONFORM did, for the build log and the record.
pub struct ConformStats {
    pub displaced: usize,
    pub max_displacement_m: f64,
    pub passes: usize,
    pub residual_min_m: f64,
}

/// CONFORM stage (the L-201 cure's second half): displace
/// every vertex whose signed clearance is below
/// CONFORM_TARGET_M outward along its closest body
/// triangle's normal until it stands at the target, with a
/// one-ring neighbour taper (half strength, capped) so the
/// displacement field has no cliff edge. Iterated: each
/// pass re-measures the signed field, so curvature error
/// converges instead of being assumed away. Deterministic:
/// adjacency is sorted/deduped and every reduction is by
/// fixed index order. Vertices at or above the target are
/// never moved by their own deficit — only the capped
/// taper can touch a vertex below the cap.
fn conform_to_body(
    verts: &mut Vec<[f32; 3]>,
    geoms: &[PanelGeometry],
    body: &BodySurface,
) -> ConformStats {
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); verts.len()];
    for g in geoms {
        for tri in g.indices.chunks_exact(3) {
            for (a, b) in [(0usize, 1usize), (1, 2), (2, 0)] {
                adj[tri[a] as usize].push(tri[b]);
                adj[tri[b] as usize].push(tri[a]);
            }
        }
    }
    for a in adj.iter_mut() {
        a.sort_unstable();
        a.dedup();
    }
    let orig = verts.clone();
    let mut passes = 0usize;
    for pass in 0..CONFORM_MAX_PASSES {
        let samples = measure_signed_clearance(verts, body);
        let deficit: Vec<f64> = samples
            .iter()
            .map(|s| (CONFORM_TARGET_M - s.signed_m).max(0.0))
            .collect();
        if deficit.iter().all(|&d| d == 0.0) {
            break;
        }
        // Neighbour taper: one ring at half the source
        // deficit, capped so a bystander vertex is never
        // pushed past CONFORM_TAPER_CAP_M of clearance.
        let mut disp = deficit.clone();
        for (i, &d) in deficit.iter().enumerate() {
            if d > 0.0 {
                for &j in &adj[i] {
                    let j = j as usize;
                    if deficit[j] == 0.0 {
                        let cand = (0.5 * d).min((CONFORM_TAPER_CAP_M - samples[j].signed_m).max(0.0));
                        if cand > disp[j] {
                            disp[j] = cand;
                        }
                    }
                }
            }
        }
        for i in 0..verts.len() {
            if disp[i] > 0.0 {
                let n = samples[i].normal;
                verts[i] = [
                    (verts[i][0] as f64 + n[0] * disp[i]) as f32,
                    (verts[i][1] as f64 + n[1] * disp[i]) as f32,
                    (verts[i][2] as f64 + n[2] * disp[i]) as f32,
                ];
            }
        }
        passes = pass + 1;
    }
    let samples = measure_signed_clearance(verts, body);
    let residual_min_m = samples
        .iter()
        .map(|s| s.signed_m)
        .fold(f64::MAX, f64::min);
    let mut displaced = 0usize;
    let mut max_displacement_m = 0.0f64;
    for i in 0..verts.len() {
        let d = crate::body::dot(
            crate::body::sub(
                [verts[i][0] as f64, verts[i][1] as f64, verts[i][2] as f64],
                [orig[i][0] as f64, orig[i][1] as f64, orig[i][2] as f64],
            ),
            crate::body::sub(
                [verts[i][0] as f64, verts[i][1] as f64, verts[i][2] as f64],
                [orig[i][0] as f64, orig[i][1] as f64, orig[i][2] as f64],
            ),
        )
        .sqrt();
        if d > 0.0 {
            displaced += 1;
            if d > max_displacement_m {
                max_displacement_m = d;
            }
        }
    }
    ConformStats {
        displaced,
        max_displacement_m,
        passes,
        residual_min_m,
    }
}


fn distinct_styles(panels: &[DraftPanel]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in panels {
        if !out.contains(&p.style) {
            out.push(p.style.clone());
        }
    }
    out
}

/// The mesh/node name a panel exports under in the pieces
/// form: its own name, or `<base>__<state>` for a state
/// variant (AUTHORING-SPEC A2).
fn piece_name(panel: &DraftPanel) -> String {
    match &panel.variant_of {
        Some(base) => format!(
            "{}__{}",
            base,
            panel.state.as_deref().unwrap_or("variant")
        ),
        None => panel.name.clone(),
    }
}

fn p3(p: [f32; 3]) -> [f64; 3] {
    [p[0] as f64, p[1] as f64, p[2] as f64]
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = crate::body::sub(a, b);
    crate::body::dot(d, d).sqrt()
}

/// One panel's UV layout: per-vertex UVs in (ring, point)
/// order — the iteration order of `PanelGeometry.rings` —
/// already packed into the shared atlas rectangle.
pub struct PanelUv {
    pub local: Vec<[f32; 2]>,
    /// Atlas rectangle [x, y, width, height].
    pub rect: [f64; 4],
}

/// UV generation (AUTHORING-SPEC §4 change 1, bars
/// U1/U2). The station-ring loft has a natural
/// parameterization: u is the arc-length fraction around
/// each ring (cumulative chord length over the ring's
/// closed length), v is the span fraction along the panel
/// (cumulative ring-centroid distance over the panel's
/// span). Each panel's unit square is scaled by its
/// physical area share and shelf-packed into one shared
/// atlas, so pieces pack into an atlas instead of each
/// owning a full texture — the shipped population's
/// pattern (median UV-area coverage 0.116 per piece over
/// shared atlases; the atlas here is per outfit, so the
/// fill target is the outfit's total). Deterministic:
/// packing order is (height desc, panel index asc) and
/// every reduction is in fixed index order.
fn panel_uv_layout(
    draft: &Draft,
    panel_geoms: &[PanelGeometry],
    verts: &[[f32; 3]],
) -> Vec<PanelUv> {
    struct Raw {
        uv: Vec<[f64; 2]>,
        mean_ring_len: f64,
        span: f64,
    }
    let mut raws: Vec<Raw> = Vec::new();
    for (pi, panel) in draft.panels.iter().enumerate() {
        let geom = &panel_geoms[pi];
        let mut centroids: Vec<[f64; 3]> = Vec::new();
        for ring in &geom.rings {
            let mut c = [0.0f64; 3];
            for &idx in ring {
                let p = p3(verts[idx]);
                c[0] += p[0];
                c[1] += p[1];
                c[2] += p[2];
            }
            let n = ring.len().max(1) as f64;
            centroids.push([c[0] / n, c[1] / n, c[2] / n]);
        }
        let mut span_cum: Vec<f64> = Vec::with_capacity(centroids.len());
        let mut acc = 0.0f64;
        for k in 0..centroids.len() {
            if k > 0 {
                acc += dist3(centroids[k - 1], centroids[k]);
            }
            span_cum.push(acc);
        }
        let span_total = acc;
        let span_proxy = if span_total > 1e-9 {
            span_total
        } else {
            (panel.top_z - panel.bottom_z).abs().max(1e-6)
        };
        let mut uv: Vec<[f64; 2]> = Vec::new();
        let mut ring_len_sum = 0.0f64;
        for (ri, ring) in geom.rings.iter().enumerate() {
            let m = ring.len();
            let mut cum: Vec<f64> = Vec::with_capacity(m);
            let mut cacc = 0.0f64;
            for i in 0..m {
                if i > 0 {
                    cacc += dist3(p3(verts[ring[i - 1]]), p3(verts[ring[i]]));
                }
                cum.push(cacc);
            }
            let closed = if panel.kind == "wrap" && m > 1 {
                cacc + dist3(p3(verts[ring[m - 1]]), p3(verts[ring[0]]))
            } else {
                cacc
            };
            ring_len_sum += closed;
            let v = if span_total > 1e-9 {
                span_cum[ri] / span_total
            } else {
                0.0
            };
            for i in 0..m {
                let u = if closed > 1e-9 { cum[i] / closed } else { 0.0 };
                uv.push([u, v]);
            }
        }
        let mean_ring_len = if geom.rings.is_empty() {
            0.0
        } else {
            ring_len_sum / geom.rings.len() as f64
        };
        raws.push(Raw {
            uv,
            mean_ring_len,
            span: span_proxy,
        });
    }
    // Shelf packing into the unit square.
    const ATLAS_FILL: f64 = 0.62;
    let areas: Vec<f64> = raws.iter().map(|r| r.mean_ring_len * r.span).collect();
    let total_area: f64 = areas.iter().sum();
    let scale = if total_area > 0.0 {
        (ATLAS_FILL / total_area).sqrt()
    } else {
        0.0
    };
    let mut dims: Vec<[f64; 2]> = raws
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let aspect = if r.span > 1e-9 {
                (r.mean_ring_len / r.span).max(1e-6)
            } else {
                1.0
            };
            let w = (areas[i] * aspect).sqrt() * scale;
            let h = (areas[i] / aspect).sqrt() * scale;
            [w.min(1.0), h]
        })
        .collect();
    let mut order: Vec<usize> = (0..raws.len()).collect();
    order.sort_by(|&a, &b| {
        dims[b][1]
            .partial_cmp(&dims[a][1])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(&b))
    });
    let mut rects: Vec<[f64; 4]> = vec![[0.0; 4]; raws.len()];
    let mut x = 0.0f64;
    let mut y = 0.0f64;
    let mut shelf_h = 0.0f64;
    for &pi in &order {
        let [w, h] = dims[pi];
        if x > 0.0 && x + w > 1.0 {
            y += shelf_h;
            x = 0.0;
            shelf_h = 0.0;
        }
        rects[pi] = [x, y, w, h];
        x += w;
        shelf_h = shelf_h.max(h);
    }
    let total_h = y + shelf_h;
    if total_h > 1.0 {
        // Over-full atlas: one uniform scale brings the
        // packing back inside the unit square, aspect and
        // relative areas untouched.
        let s = 1.0 / total_h;
        for r in rects.iter_mut() {
            for c in r.iter_mut() {
                *c *= s;
            }
        }
        for d in dims.iter_mut() {
            d[0] *= s;
            d[1] *= s;
        }
    }
    let _ = dims;
    raws.into_iter()
        .enumerate()
        .map(|(pi, raw)| {
            let rect = rects[pi];
            let local = raw
                .uv
                .iter()
                .map(|&[u, v]| {
                    [
                        (rect[0] + u * rect[2]) as f32,
                        (rect[1] + v * rect[3]) as f32,
                    ]
                })
                .collect();
            PanelUv { local, rect }
        })
        .collect()
}

/// Per-panel UV maps keyed by welded vertex index.
fn panel_uv_maps(
    panel_uvs: &[PanelUv],
    panel_geoms: &[PanelGeometry],
) -> Vec<std::collections::HashMap<usize, [f32; 2]>> {
    panel_uvs
        .iter()
        .enumerate()
        .map(|(pi, pu)| {
            let mut map = std::collections::HashMap::new();
            let mut cursor = 0usize;
            for ring in &panel_geoms[pi].rings {
                for &idx in ring {
                    map.insert(idx, pu.local[cursor]);
                    cursor += 1;
                }
            }
            map
        })
        .collect()
}

/// The shared (sewn-form) UV array: every welded vertex
/// carries its home panel's UV. A vertex welded across a
/// seam has one UV, so the neighbouring panel's triangles
/// sample the home panel's atlas region at that vertex —
/// the welded form's known seam property; the pieces form
/// carries each panel's own UVs exactly.
fn shared_uv_array(
    panel_uvs: &[PanelUv],
    panel_geoms: &[PanelGeometry],
    vert_home: &[(usize, usize)],
) -> Vec<[f32; 2]> {
    let maps = panel_uv_maps(panel_uvs, panel_geoms);
    vert_home
        .iter()
        .enumerate()
        .map(|(idx, &(pi, _))| maps[pi].get(&idx).copied().unwrap_or([0.0, 0.0]))
        .collect()
}

/// Orthogonalize a tangent accumulation against the
/// vertex normal and attach the frame handedness. A
/// degenerate accumulation falls back to a fixed axis
/// least aligned with the normal, handedness +1.
fn finalize_tangent(n: [f64; 3], t: [f64; 3], b: [f64; 3]) -> [f32; 4] {
    let d = crate::body::dot(n, t);
    let mut tan = [t[0] - n[0] * d, t[1] - n[1] * d, t[2] - n[2] * d];
    let len = crate::body::dot(tan, tan).sqrt();
    if len < 1e-9 {
        let axis = if n[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let d = crate::body::dot(n, axis);
        tan = [axis[0] - n[0] * d, axis[1] - n[1] * d, axis[2] - n[2] * d];
        let len = crate::body::dot(tan, tan).sqrt().max(1e-12);
        tan = [tan[0] / len, tan[1] / len, tan[2] / len];
        return [tan[0] as f32, tan[1] as f32, tan[2] as f32, 1.0];
    }
    tan = [tan[0] / len, tan[1] / len, tan[2] / len];
    let cx = [
        n[1] * tan[2] - n[2] * tan[1],
        n[2] * tan[0] - n[0] * tan[2],
        n[0] * tan[1] - n[1] * tan[0],
    ];
    let w = if crate::body::dot(cx, b) < 0.0 {
        -1.0
    } else {
        1.0
    };
    [tan[0] as f32, tan[1] as f32, tan[2] as f32, w]
}

/// Per-panel tangent maps (AUTHORING-SPEC §4 change 4,
/// bar G3): per-triangle tangent/bitangent accumulation
/// from the panel's own UVs (Lengyel's method), finalized
/// against the vertex normals. Vertices a panel's
/// triangles never reach are absent from its map.
fn compute_panel_tangents(
    panel_geoms: &[PanelGeometry],
    verts: &[[f32; 3]],
    normals: &[[f32; 3]],
    panel_uvs: &[PanelUv],
) -> Vec<std::collections::HashMap<usize, [f32; 4]>> {
    let maps = panel_uv_maps(panel_uvs, panel_geoms);
    panel_geoms
        .iter()
        .enumerate()
        .map(|(pi, geom)| {
            let uv_of = |idx: usize| -> [f64; 2] {
                maps[pi]
                    .get(&idx)
                    .map(|&[u, v]| [u as f64, v as f64])
                    .unwrap_or([0.0, 0.0])
            };
            let mut tacc: std::collections::HashMap<usize, [f64; 3]> =
                std::collections::HashMap::new();
            let mut bacc: std::collections::HashMap<usize, [f64; 3]> =
                std::collections::HashMap::new();
            for tri in geom.indices.chunks_exact(3) {
                let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                let (pa, pb, pc) = (p3(verts[ia]), p3(verts[ib]), p3(verts[ic]));
                let (wa, wb, wc) = (uv_of(ia), uv_of(ib), uv_of(ic));
                let e1 = crate::body::sub(pb, pa);
                let e2 = crate::body::sub(pc, pa);
                let d1 = [wb[0] - wa[0], wb[1] - wa[1]];
                let d2 = [wc[0] - wa[0], wc[1] - wa[1]];
                let det = d1[0] * d2[1] - d2[0] * d1[1];
                if det.abs() < 1e-12 {
                    continue;
                }
                let r = 1.0 / det;
                let t = [
                    (e1[0] * d2[1] - e2[0] * d1[1]) * r,
                    (e1[1] * d2[1] - e2[1] * d1[1]) * r,
                    (e1[2] * d2[1] - e2[2] * d1[1]) * r,
                ];
                let b = [
                    (e2[0] * d1[0] - e1[0] * d2[0]) * r,
                    (e2[1] * d1[0] - e1[1] * d2[0]) * r,
                    (e2[2] * d1[0] - e1[2] * d2[0]) * r,
                ];
                for idx in [ia, ib, ic] {
                    let te = tacc.entry(idx).or_insert([0.0; 3]);
                    te[0] += t[0];
                    te[1] += t[1];
                    te[2] += t[2];
                    let be = bacc.entry(idx).or_insert([0.0; 3]);
                    be[0] += b[0];
                    be[1] += b[1];
                    be[2] += b[2];
                }
            }
            let mut out = std::collections::HashMap::new();
            for (&idx, t) in &tacc {
                let b = bacc.get(&idx).copied().unwrap_or([0.0; 3]);
                out.insert(idx, finalize_tangent(p3(normals[idx]), *t, b));
            }
            out
        })
        .collect()
}

/// The shared (sewn-form) tangent array: every welded
/// vertex carries its home panel's tangent, with the
/// deterministic fallback where the home panel's
/// triangles never reached it.
fn shared_tangent_array(
    panel_tangents: &[std::collections::HashMap<usize, [f32; 4]>],
    vert_home: &[(usize, usize)],
    normals: &[[f32; 3]],
) -> Vec<[f32; 4]> {
    vert_home
        .iter()
        .enumerate()
        .map(|(idx, &(pi, _))| {
            panel_tangents[pi]
                .get(&idx)
                .copied()
                .unwrap_or_else(|| finalize_tangent(p3(normals[idx]), [0.0; 3], [0.0; 3]))
        })
        .collect()
}

/// A compacted primitive: only the vertices a triangle
/// set references, in original welded order, indices
/// remapped. The pieces form emits one per panel; the
/// sewn form uses it per material when state variants are
/// present (their triangles are excluded, and their
/// unshared vertices leave with them).
struct PrimArrays {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Option<Vec<[f32; 2]>>,
    tangents: Option<Vec<[f32; 4]>>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
fn compact_prim(
    triangles: &[u32],
    verts: &[[f32; 3]],
    normals: &[[f32; 3]],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
    uv_of: Option<&dyn Fn(usize) -> [f32; 2]>,
    tangent_of: Option<&dyn Fn(usize) -> [f32; 4]>,
) -> PrimArrays {
    let mut order: Vec<usize> = triangles.iter().map(|&t| t as usize).collect();
    order.sort_unstable();
    order.dedup();
    let remap: std::collections::HashMap<usize, u32> = order
        .iter()
        .enumerate()
        .map(|(n, &o)| (o, n as u32))
        .collect();
    PrimArrays {
        positions: order.iter().map(|&o| verts[o]).collect(),
        normals: order.iter().map(|&o| normals[o]).collect(),
        uvs: uv_of.map(|f| order.iter().map(|&o| f(o)).collect()),
        tangents: tangent_of.map(|f| order.iter().map(|&o| f(o)).collect()),
        joints: order.iter().map(|&o| joints[o]).collect(),
        weights: order.iter().map(|&o| weights[o]).collect(),
        indices: triangles.iter().map(|&t| remap[&(t as usize)]).collect(),
    }
}

#[derive(PartialEq, Debug)]
struct CensusOut {
    meshes: usize,
    primitives: usize,
    morph_targets: usize,
    joints: usize,
    vertices: usize,
    weighted: bool,
}

fn census_glb(
    bytes: &[u8],
    body: &BodySurface,
    form: OutputForm,
    panel_count: usize,
    expect_uv: bool,
) -> GwbResult<CensusOut> {
    let doc = GlbDocument::parse(bytes)
        .map_err(|e| GwbError::new("GWB-CENSUS", format!("output GLB parse: {e}")))?;
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    match form {
        OutputForm::Sewn if meshes.len() != 1 => {
            return Err(GwbError::new(
                "GWB-CENSUS",
                format!(
                    "sewn output must carry exactly one mesh; found {}",
                    meshes.len()
                ),
            ));
        }
        OutputForm::Pieces if meshes.len() != panel_count => {
            return Err(GwbError::new(
                "GWB-CENSUS",
                format!(
                    "pieces output must carry one mesh per panel ({panel_count}); found {}",
                    meshes.len()
                ),
            ));
        }
        _ => {}
    }
    let mut prims: Vec<Value> = Vec::new();
    for mesh in &meshes {
        if let Some(ps) = mesh.get("primitives").and_then(Value::as_array) {
            prims.extend(ps.iter().cloned());
        }
    }
    let mut morphs = 0usize;
    for prim in &prims {
        if let Some(t) = prim.get("targets").and_then(Value::as_array) {
            morphs += t.len();
        }
    }
    if morphs != 0 {
        return Err(GwbError::new(
            "GWB-CENSUS",
            format!("output carries {morphs} morph targets; v1 garments carry none"),
        ));
    }
    let skins = doc
        .json
        .get("skins")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if skins.len() != 1 {
        return Err(GwbError::new(
            "GWB-CENSUS",
            format!("output must carry exactly one skin; found {}", skins.len()),
        ));
    }
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let joint_names: Vec<String> = skins[0]
        .get("joints")
        .and_then(Value::as_array)
        .map(|js| {
            js.iter()
                .map(|j| {
                    nodes[j.as_u64().unwrap_or(0) as usize]
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default();
    if joint_names != body.joint_names {
        return Err(GwbError::new(
            "GWB-CENSUS",
            "output skin joint set differs from the body input's skeleton".into(),
        ));
    }
    // Every vertex weighted, and — when UV generation is
    // on — every primitive carries TEXCOORD_0 (bar U1,
    // enforced here so an emission bug cannot slip a
    // UV-less primitive past the build's own census).
    let mut weighted = true;
    let mut vertices = 0usize;
    for prim in &prims {
        let attrs = prim
            .get("attributes")
            .ok_or_else(|| GwbError::new("GWB-CENSUS", "primitive lacks attributes".into()))?;
        if expect_uv && attrs.get("TEXCOORD_0").is_none() {
            return Err(GwbError::new(
                "GWB-CENSUS",
                "primitive lacks TEXCOORD_0 with UV generation on (bar U1)".into(),
            ));
        }
        let weights_idx = attrs["WEIGHTS_0"]
            .as_u64()
            .ok_or_else(|| GwbError::new("GWB-CENSUS", "output lacks WEIGHTS_0".into()))?
            as usize;
        let weights = doc
            .accessor_f32(weights_idx)
            .map_err(|e| GwbError::new("GWB-CENSUS", format!("weights read: {e}")))?;
        for row in weights.chunks_exact(4) {
            let sum: f32 = row.iter().sum();
            if (sum - 1.0).abs() > 1e-3 {
                weighted = false;
            }
        }
        let pos_idx = attrs["POSITION"].as_u64().unwrap_or(0) as usize;
        vertices += doc
            .accessor_count(pos_idx)
            .map_err(|e| GwbError::new("GWB-CENSUS", format!("position count: {e}")))?;
    }
    if !weighted {
        return Err(GwbError::new(
            "GWB-CENSUS",
            "output carries vertices whose weights do not sum to 1".into(),
        ));
    }
    Ok(CensusOut {
        meshes: meshes.len(),
        primitives: prims.len(),
        morph_targets: morphs,
        joints: joint_names.len(),
        vertices,
        weighted,
    })
}

/// Append an image + texture for a URI, deduplicated:
/// one image per URI, one texture per image.
fn push_texture(images: &mut Vec<Value>, textures: &mut Vec<Value>, uri: &str) -> usize {
    let source = match images
        .iter()
        .position(|im| im.get("uri").and_then(Value::as_str) == Some(uri))
    {
        Some(i) => i,
        None => {
            images.push(json!({"uri": uri}));
            images.len() - 1
        }
    };
    match textures
        .iter()
        .position(|t| t.get("source").and_then(Value::as_u64) == Some(source as u64))
    {
        Some(t) => t,
        None => {
            textures.push(json!({"source": source, "sampler": 0}));
            textures.len() - 1
        }
    }
}

/// Sink one compacted primitive and return its JSON.
fn sink_prim(sink: &mut BinSink, prim: &PrimArrays, material: usize) -> Value {
    let acc_pos = sink.accessor_vec3(&prim.positions);
    let acc_nor = sink.accessor_vec3(&prim.normals);
    let acc_uv = prim.uvs.as_ref().map(|u| sink.accessor_vec2(u));
    let acc_tan = prim.tangents.as_ref().map(|t| sink.accessor_vec4_f32(t));
    let acc_joints = sink.accessor_vec4_u16(&prim.joints);
    let acc_weights = sink.accessor_vec4_f32(&prim.weights);
    let acc_idx = sink.accessor_indices(&prim.indices);
    let mut attrs = Map::new();
    attrs.insert("POSITION".into(), json!(acc_pos));
    attrs.insert("NORMAL".into(), json!(acc_nor));
    if let Some(a) = acc_uv {
        attrs.insert("TEXCOORD_0".into(), json!(a));
    }
    if let Some(a) = acc_tan {
        attrs.insert("TANGENT".into(), json!(a));
    }
    attrs.insert("JOINTS_0".into(), json!(acc_joints));
    attrs.insert("WEIGHTS_0".into(), json!(acc_weights));
    json!({
        "attributes": Value::Object(attrs),
        "indices": acc_idx,
        "material": material,
    })
}

#[allow(clippy::too_many_arguments)]
fn assemble_glb(
    body: &BodySurface,
    draft: &Draft,
    panel_geoms: &[PanelGeometry],
    materials: &[String],
    verts: &[[f32; 3]],
    normals: &[[f32; 3]],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
    uvs: Option<&[[f32; 2]]>,
    tangents: Option<&[[f32; 4]]>,
    panel_uvs: Option<&[PanelUv]>,
    panel_tangents: Option<&[std::collections::HashMap<usize, [f32; 4]>]>,
    materials_doc: Option<&MaterialsDoc>,
    form: OutputForm,
    draft_freeze: &str,
    resolved: &ResolvedDoc,
    body_doc: &BodyDoc,
    constants: &Constants,
    report_freeze: Option<&str>,
) -> GwbResult<Vec<u8>> {
    // ---- Material resolution (AUTHORING-SPEC §4 change
    // 5): with a materials document, a style exports its
    // texture set (build() validated that every style
    // resolves); without one, the id-only form stands.
    let mut images: Vec<Value> = Vec::new();
    let mut textures: Vec<Value> = Vec::new();
    // Per material index: (baseColorTexture, normalTexture).
    let mut material_textures: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    for style in materials {
        let mut pair = (None, None);
        if let Some(ms) = materials_doc.and_then(|d| d.style(style)) {
            if let Some(uri) = &ms.albedo {
                pair.0 = Some(push_texture(&mut images, &mut textures, uri));
            }
            if let Some(uri) = &ms.normal {
                pair.1 = Some(push_texture(&mut images, &mut textures, uri));
            }
        }
        material_textures.push(pair);
    }
    let materials_json: Vec<Value> = materials
        .iter()
        .enumerate()
        .map(|(mi, style)| {
            let mut pbr = json!({"metallicFactor": 0.0, "roughnessFactor": 1.0});
            if let Some(ms) = materials_doc.and_then(|d| d.style(style)) {
                pbr["metallicFactor"] = json!(ms.metallic);
                pbr["roughnessFactor"] = json!(ms.roughness);
                if let Some(t) = material_textures[mi].0 {
                    pbr["baseColorTexture"] = json!({"index": t});
                }
            }
            let mut m = json!({
                "name": style,
                "doubleSided": true,
                "pbrMetallicRoughness": pbr,
            });
            if let Some(t) = material_textures[mi].1 {
                m["normalTexture"] = json!({"index": t});
            }
            m
        })
        .collect();

    // ---- Binary sink: meshes + garment nodes ----
    let mut sink = BinSink::new();
    let mut meshes_json: Vec<Value> = Vec::new();
    let mut node_names: Vec<String> = Vec::new();
    match form {
        OutputForm::Sewn => {
            let has_variants = draft.panels.iter().any(|p| p.variant_of.is_some());
            let mut primitives: Vec<Value> = Vec::new();
            if !has_variants {
                let acc_pos = sink.accessor_vec3(verts);
                let acc_nor = sink.accessor_vec3(normals);
                let acc_uv = uvs.map(|u| sink.accessor_vec2(u));
                let acc_tan = tangents.map(|t| sink.accessor_vec4_f32(t));
                let acc_joints = sink.accessor_vec4_u16(joints);
                let acc_weights = sink.accessor_vec4_f32(weights);
                for (mi, _) in materials.iter().enumerate() {
                    let mut idx: Vec<u32> = Vec::new();
                    for (pi, panel) in draft.panels.iter().enumerate() {
                        if panel.style == materials[mi] {
                            idx.extend_from_slice(&panel_geoms[pi].indices);
                        }
                    }
                    let acc_idx = sink.accessor_indices(&idx);
                    let mut attrs = Map::new();
                    attrs.insert("POSITION".into(), json!(acc_pos));
                    attrs.insert("NORMAL".into(), json!(acc_nor));
                    if let Some(a) = acc_uv {
                        attrs.insert("TEXCOORD_0".into(), json!(a));
                    }
                    if let (Some(a), Some(_)) = (acc_tan, material_textures[mi].1) {
                        attrs.insert("TANGENT".into(), json!(a));
                    }
                    attrs.insert("JOINTS_0".into(), json!(acc_joints));
                    attrs.insert("WEIGHTS_0".into(), json!(acc_weights));
                    primitives.push(json!({
                        "attributes": Value::Object(attrs),
                        "indices": acc_idx,
                        "material": mi,
                    }));
                }
            } else {
                // State variants are not sewn in: compact
                // per material over the worn panels only.
                let uv_closure = |i: usize| uvs.unwrap()[i];
                let tan_closure = |i: usize| tangents.unwrap()[i];
                let uv_of: Option<&dyn Fn(usize) -> [f32; 2]> =
                    if uvs.is_some() { Some(&uv_closure) } else { None };
                for (mi, _) in materials.iter().enumerate() {
                    let mut idx: Vec<u32> = Vec::new();
                    for (pi, panel) in draft.panels.iter().enumerate() {
                        if panel.variant_of.is_none() && panel.style == materials[mi] {
                            idx.extend_from_slice(&panel_geoms[pi].indices);
                        }
                    }
                    if idx.is_empty() {
                        continue;
                    }
                    let tangent_of: Option<&dyn Fn(usize) -> [f32; 4]> =
                        if tangents.is_some() && material_textures[mi].1.is_some() {
                            Some(&tan_closure)
                        } else {
                            None
                        };
                    let prim = compact_prim(
                        &idx, verts, normals, joints, weights, uv_of, tangent_of,
                    );
                    primitives.push(sink_prim(&mut sink, &prim, mi));
                }
            }
            meshes_json.push(json!({
                "name": format!("{}-garment", resolved.template_id),
                "primitives": primitives,
                "extras": {"targetNames": []},
            }));
            node_names.push(format!("{}-garment", resolved.template_id));
        }
        OutputForm::Pieces => {
            let uv_maps = panel_uvs.map(|pu| panel_uv_maps(pu, panel_geoms));
            for (pi, panel) in draft.panels.iter().enumerate() {
                let mi = materials
                    .iter()
                    .position(|s| s == &panel.style)
                    .unwrap_or(0);
                let uv_closure = |i: usize| -> [f32; 2] {
                    uv_maps
                        .as_ref()
                        .and_then(|maps| maps[pi].get(&i).copied())
                        .unwrap_or([0.0, 0.0])
                };
                let uv_of: Option<&dyn Fn(usize) -> [f32; 2]> =
                    if panel_uvs.is_some() { Some(&uv_closure) } else { None };
                let tan_closure = |i: usize| -> [f32; 4] {
                    panel_tangents
                        .and_then(|pt| pt[pi].get(&i).copied())
                        .unwrap_or_else(|| {
                            finalize_tangent(p3(normals[i]), [0.0; 3], [0.0; 3])
                        })
                };
                let tangent_of: Option<&dyn Fn(usize) -> [f32; 4]> =
                    if panel_tangents.is_some() && material_textures[mi].1.is_some() {
                        Some(&tan_closure)
                    } else {
                        None
                    };
                let prim = compact_prim(
                    &panel_geoms[pi].indices,
                    verts,
                    normals,
                    joints,
                    weights,
                    uv_of,
                    tangent_of,
                );
                let prim_json = sink_prim(&mut sink, &prim, mi);
                meshes_json.push(json!({
                    "name": piece_name(panel),
                    "primitives": [prim_json],
                    "extras": {"targetNames": []},
                }));
                node_names.push(piece_name(panel));
            }
        }
    }
    let acc_ibm = sink.accessor_mat4(&body.inverse_bind_matrices);
    let buffer_views = sink.buffer_views().to_vec();
    let accessors = sink.accessors().to_vec();
    let bin = sink.bin().to_vec();

    // Nodes: the body GLB's nodes verbatim minus mesh/skin,
    // plus the garment node appended.
    let src_nodes = body
        .glb_json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut nodes: Vec<Value> = src_nodes
        .iter()
        .map(|n| {
            let mut m = n.as_object().cloned().unwrap_or_default();
            m.remove("mesh");
            m.remove("skin");
            m.remove("camera");
            Value::Object(m)
        })
        .collect();
    let first_garment_node = nodes.len();
    for (mi, name) in node_names.iter().enumerate() {
        nodes.push(json!({
            "name": name,
            "mesh": mi,
            "skin": 0,
        }));
    }
    let mut scenes = body
        .glb_json
        .get("scenes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if scenes.is_empty() {
        scenes.push(json!({"nodes": []}));
    }
    if let Some(scene_nodes) = scenes[0].get_mut("nodes").and_then(Value::as_array_mut) {
        for mi in 0..node_names.len() {
            scene_nodes.push(Value::from((first_garment_node + mi) as u64));
        }
    }
    let src_skin = body
        .glb_json
        .get("skins")
        .and_then(Value::as_array)
        .and_then(|s| s.first().cloned())
        .unwrap_or_else(|| json!({}));
    let mut skin_obj = Map::new();
    skin_obj.insert(
        "joints".into(),
        src_skin.get("joints").cloned().unwrap_or(json!([])),
    );
    skin_obj.insert("inverseBindMatrices".into(), Value::from(acc_ibm as u64));
    if let Some(skel) = src_skin.get("skeleton") {
        skin_obj.insert("skeleton".into(), skel.clone());
    }
    if let Some(name) = src_skin.get("name") {
        skin_obj.insert("name".into(), name.clone());
    }
    let mut extras = Map::new();
    extras.insert("draft_freeze".into(), json!(draft_freeze));
    extras.insert("resolved_freeze".into(), json!(resolved.loaded.freeze));
    extras.insert("body_freeze".into(), json!(body_doc.loaded.freeze));
    extras.insert("constants_freeze".into(), json!(constants.freeze));
    extras.insert("output_form".into(), json!(form.as_str()));
    if let Some(doc) = materials_doc {
        extras.insert("materials_freeze".into(), json!(doc.loaded.freeze));
    }
    if let Some(rf) = report_freeze {
        extras.insert("fit_report_freeze".into(), json!(rf));
    }
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "torogao-garment-build/0.1.0"},
        "scene": 0,
        "scenes": scenes,
        "nodes": nodes,
        "meshes": meshes_json,
        "materials": materials_json,
        "skins": [Value::Object(skin_obj)],
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": bin.len()}],
        "extras": {"garment-build": Value::Object(extras)},
    });
    if !textures.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
        doc["samplers"] = json!([{
            "wrapS": 10497,
            "wrapT": 10497,
            "magFilter": 9729,
            "minFilter": 9987,
        }]);
    }
    let doc = sort_keys(&doc);
    let json_bytes = serde_json::to_vec(&doc)
        .map_err(|e| GwbError::field(format!("GLB json: {e}")))?;
    let json_pad = (4 - json_bytes.len() % 4) % 4;
    let bin_pad = (4 - bin.len() % 4) % 4;
    let total = 12 + 8 + json_bytes.len() + json_pad + 8 + bin.len() + bin_pad;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&((json_bytes.len() + json_pad) as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend(std::iter::repeat(b' ').take(json_pad));
    out.extend_from_slice(&((bin.len() + bin_pad) as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out.extend(std::iter::repeat(0u8).take(bin_pad));
    Ok(out)
}

fn sort_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: Map<String, Value> = map
                .iter()
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .map(|(k, v)| (k.clone(), sort_keys(v)))
                .collect();
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_keys).collect()),
        other => other.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_report(
    resolved: &ResolvedDoc,
    body_doc: &BodyDoc,
    anchors: Option<&AnchorsDoc>,
    body: &BodySurface,
    constants: &Constants,
    thresholds: &Thresholds,
    draft: &Draft,
    draft_freeze: &str,
    panel_clearance: &[PanelClearance],
    seam_measurements: &[(String, String, String, String, f64)],
    max_delta_ratio: f64,
    census: &CensusOut,
    vertex_count: usize,
    tri_count: usize,
    panel_geoms: &[PanelGeometry],
    vert_home: &[(usize, usize)],
    options: &BuildOptions,
    panel_uvs: Option<&[PanelUv]>,
    tangents_emitted: bool,
) -> Value {
    let canonical: Vec<String> = torogao_meshfit::skeleton::CANONICAL_JOINTS
        .iter()
        .map(|(name, _)| name.to_string())
        .collect();
    let body_short: Vec<String> = body
        .joint_names
        .iter()
        .map(|n| n.rsplit(':').next().unwrap_or(n).to_string())
        .collect();
    let delta: Vec<String> = canonical
        .iter()
        .filter(|j| !body_short.contains(j))
        .cloned()
        .collect();
    let extra: Vec<String> = body_short
        .iter()
        .filter(|j| !canonical.contains(j))
        .cloned()
        .collect();
    let mut panel_vertices = vec![0usize; draft.panels.len()];
    for &(pi, _) in vert_home {
        panel_vertices[pi] += 1;
    }
    let materials_report: Vec<Value> = distinct_styles(&draft.panels)
        .iter()
        .map(|style| {
            match options
                .materials
                .as_ref()
                .and_then(|d| d.style(style))
            {
                Some(ms) => json!({
                    "style": style,
                    "resolved": true,
                    "albedo": ms.albedo,
                    "normal": ms.normal,
                }),
                None => json!({
                    "style": style,
                    "resolved": false,
                    "albedo": Value::Null,
                    "normal": Value::Null,
                }),
            }
        })
        .collect();
    json!({
        "format": "garment-fit-report/1",
        "version": 1,
        "builder": "torogao-garment-build 0.1.0",
        "inputs": {
            "resolved": {"id": resolved.template_id, "freeze": resolved.loaded.freeze, "dialect": resolved.loaded.dialect},
            "body": {"id": body_doc.id, "freeze": body_doc.loaded.freeze, "dialect": body_doc.loaded.dialect},
            "body_glb_sha256": body.file_sha256,
            "anchors": anchors.map(|a| json!({"freeze": a.loaded.freeze, "dialect": a.loaded.dialect})),
            "constants_freeze": constants.freeze,
            "draft_freeze": draft_freeze,
        },
        "skeleton": {
            "class": if delta.is_empty() && extra.is_empty() { "canonical-65" } else { "body-input" },
            "joints": body.joint_names.len(),
            "missing_vs_canonical": delta,
            "extra_vs_canonical": extra,
        },
        "station_checks": draft.station_checks.iter().map(|s| json!({
            "station": s.station,
            "doc_m": s.doc_m,
            "measured_m": s.measured_m,
            "measured_at_z": s.measured_at_z,
            "fused": s.fused,
            "residual_m": (s.measured_m - s.doc_m).abs(),
        })).collect::<Vec<_>>(),
        "panels": draft.panels.iter().enumerate().map(|(pi, p)| json!({
            "name": p.name,
            "style": p.style,
            "kind": p.kind,
            "placement_rule": p.rule,
            "top_z_m": p.top_z,
            "bottom_z_m": p.bottom_z,
            "anchor_error_m": 0.0,
            "sleeve": p.sleeve,
            "budget_class": p.budget_class,
            "state": p.state,
            "variant_of": p.variant_of,
            "vertices": panel_vertices[pi],
            "triangles": panel_geoms[pi].indices.len() / 3,
            "uv_rect": panel_uvs.map(|pu| json!(pu[pi].rect)),
            "compressive": p.kind == "wrap" && body_doc.quantity(&p.station).map(|c| p.target_m < c * 0.999).unwrap_or(false),
            "rings": p.rings.iter().map(|r| json!({
                "z_m": r.z,
                "closure": r.closure.as_str(),
                "target_m": p.target_m,
                "body_perimeter_m": r.body_perimeter,
                "scaled_perimeter_m": r.scaled_perimeter,
                "final_perimeter_m": r.final_perimeter,
            })).collect::<Vec<_>>(),
            "clearance": {
                "min_m": if panel_clearance[pi].gated_count > 0 { json!(panel_clearance[pi].gated_min) } else { Value::Null },
                "mean_m": if panel_clearance[pi].gated_count > 0 { json!(panel_clearance[pi].gated_mean()) } else { Value::Null },
                "vertices": panel_clearance[pi].gated_count,
                "hull_min_m": if panel_clearance[pi].hull_count > 0 { json!(panel_clearance[pi].hull_min) } else { Value::Null },
                "hull_mean_m": if panel_clearance[pi].hull_count > 0 { json!(panel_clearance[pi].hull_mean()) } else { Value::Null },
                "hull_vertices": panel_clearance[pi].hull_count,
            },
        })).collect::<Vec<_>>(),
        "sewing": seam_measurements.iter().map(|(a, ae, b, be, gap)| json!({
            "a": {"panel": a, "edge": ae},
            "b": {"panel": b, "edge": be},
            "gap_m": gap,
        })).collect::<Vec<_>>(),
        "adjacencies": draft.adjacencies.iter().map(|a| json!({
            "a": {"panel": a.a_panel, "edge": a.a_edge},
            "b": {"panel": a.b_panel, "edge": a.b_edge},
            "reason": a.reason,
        })).collect::<Vec<_>>(),
        "transfer": {
            "max_sampled_mass_delta_ratio": max_delta_ratio,
            "bar": 0.05,
            "denominator": "sampled-multiset (body vertices the correspondence sampled)",
        },
        "census": {
            "meshes": census.meshes,
            "primitives": census.primitives,
            "morph_targets": census.morph_targets,
            "joints": census.joints,
            "vertices": vertex_count,
            "triangles": tri_count,
            "all_vertices_weighted": census.weighted,
        },
        "output": {
            "form": options.form.as_str(),
            "uv_emitted": panel_uvs.is_some(),
            "tangents_emitted": tangents_emitted,
            "atlas_coverage": panel_uvs.map(|pu| {
                pu.iter().map(|p| p.rect[2] * p.rect[3]).sum::<f64>()
            }),
            "materials": materials_report,
        },
        "thresholds": {
            "station_check_bar_m": thresholds.station_bar_m,
            "perimeter_bar_m": 0.001,
            "clearance_min_m": 0.0005,
            "clearance_mean_range_m": [0.001, 0.010],
            "seam_gap_bar_m": constants.seam_gap_bar_m,
            "transfer_mass_bar": 0.05,
            "thresholds_from_measured_distribution": false,
            "note": thresholds.note,
        },
    })
}

#[cfg(test)]
mod signed_clearance_tests {
    use super::*;

    fn plane_body() -> BodySurface {
        // Two triangles forming a 2x2 quad in the z=0 plane,
        // wound so the normal is +z (outward).
        BodySurface {
            positions: vec![
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            joints: Vec::new(),
            weights: Vec::new(),
            class_mass: Vec::new(),
            joint_names: Vec::new(),
            joint_positions: Vec::new(),
            inverse_bind_matrices: Vec::new(),
            skeleton_root: None,
            glb_json: Value::Null,
            file_sha256: String::new(),
            part_names: Vec::new(),
            part_index_ranges: Vec::new(),
            vertex_count_total: 4,
        }
    }

    #[test]
    fn signed_clearance_distinguishes_inside_from_outside() {
        let body = plane_body();
        let verts = vec![[0.0f32, 0.0, 0.005], [0.0, 0.0, -0.020]];
        let s = measure_signed_clearance(&verts, &body);
        assert!((s[0].signed_m - 0.005).abs() < 1e-9, "outside: {}", s[0].signed_m);
        assert!((s[1].signed_m + 0.020).abs() < 1e-9, "inside: {}", s[1].signed_m);
        // The unsigned measurement this replaces returned
        // +0.020 for the inside point (the L-201 defect).
        let u = measure_clearance(&verts, &body);
        assert!(u[1] < 0.0, "signed wrapper must keep the sign: {}", u[1]);
    }

    #[test]
    fn conform_lifts_inside_vertex_to_target() {
        let body = plane_body();
        let mut verts = vec![[0.0f32, 0.0, -0.020], [0.5, 0.5, 0.005], [-0.5, -0.5, 0.010]];
        let geoms = vec![PanelGeometry {
            rings: Vec::new(),
            indices: vec![0, 1, 2],
        }];
        let stats = conform_to_body(&mut verts, &geoms, &body);
        assert!(stats.residual_min_m >= CONFORM_TARGET_M - 1e-6, "residual {}", stats.residual_min_m);
        assert!((verts[0][2] as f64 - CONFORM_TARGET_M).abs() < 1e-4, "lifted z {}", verts[0][2]);
        assert_eq!(verts[2], [-0.5, -0.5, 0.010], "far vertex untouched");
    }
}

#[cfg(test)]
mod uv_tangent_tests {
    use super::*;
    use crate::draft::DraftRing;

    /// One wrap panel: two rings of four points (a square
    /// tube, radius 0.1) at heights 1.0 and 0.9.
    fn quad_panel() -> (Draft, Vec<PanelGeometry>, Vec<[f32; 3]>) {
        let ring_pts = |y: f64| -> Vec<[f64; 3]> {
            vec![
                [0.1, y, 0.0],
                [0.0, y, 0.1],
                [-0.1, y, 0.0],
                [0.0, y, -0.1],
            ]
        };
        let frame = crate::body::RingFrame {
            centre: [0.0, 0.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
        };
        let mk_ring = |y: f64| DraftRing {
            frame,
            points_uv: ring_pts(y).iter().map(|p| [p[0], p[2]]).collect(),
            points: ring_pts(y),
            body_perimeter: 0.0,
            scaled_perimeter: 0.0,
            final_perimeter: 0.0,
            closure: crate::body::Closure::Single,
            z: y,
            armhole: false,
        };
        let panel = DraftPanel {
            name: "tube".into(),
            material_slot: "m".into(),
            style: "s".into(),
            kind: "wrap",
            rule: "D-2",
            top_z: 1.0,
            bottom_z: 0.9,
            station: "circumference:waist".into(),
            classes: vec![crate::body::CLASS_TORSO],
            aspect_rad: None,
            target_m: 0.0,
            rings: vec![mk_ring(1.0), mk_ring(0.9)],
            sleeve: false,
            budget_class: "torso",
            state: None,
            variant_of: None,
        };
        let draft = Draft {
            panels: vec![panel],
            sewing: Vec::new(),
            adjacencies: Vec::new(),
            station_checks: Vec::new(),
        };
        let verts: Vec<[f32; 3]> = [ring_pts(1.0), ring_pts(0.9)]
            .concat()
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .collect();
        let mut indices: Vec<u32> = Vec::new();
        for i in 0..4u32 {
            let i2 = (i + 1) % 4;
            indices.extend_from_slice(&[i, i2, 4 + i2, i, 4 + i2, 4 + i]);
        }
        let geoms = vec![PanelGeometry {
            rings: vec![vec![0, 1, 2, 3], vec![4, 5, 6, 7]],
            indices,
        }];
        (draft, geoms, verts)
    }

    #[test]
    fn uv_layout_spans_the_panel_and_packs_inside_the_unit_square() {
        let (draft, geoms, verts) = quad_panel();
        let uvs = panel_uv_layout(&draft, &geoms, &verts);
        assert_eq!(uvs.len(), 1);
        let pu = &uvs[0];
        assert_eq!(pu.local.len(), 8);
        // v: top ring at the rect's top, bottom ring one
        // rect-height down.
        for k in 0..4 {
            assert!((pu.local[k][1] - pu.rect[1] as f32).abs() < 1e-6);
            assert!(
                (pu.local[4 + k][1] - (pu.rect[1] + pu.rect[3]) as f32).abs() < 1e-6
            );
        }
        // u increases around the ring (equal chords: exact
        // quarters before packing).
        for k in 1..4 {
            assert!(pu.local[k][0] > pu.local[k - 1][0]);
        }
        for uv in &pu.local {
            assert!(uv[0] >= 0.0 && uv[0] <= 1.0 && uv[1] >= 0.0 && uv[1] <= 1.0);
        }
        assert!(pu.rect[0] + pu.rect[2] <= 1.0 + 1e-9);
        assert!(pu.rect[1] + pu.rect[3] <= 1.0 + 1e-9);
        let cov = pu.rect[2] * pu.rect[3];
        assert!(cov > 0.0 && cov <= 1.0);
        // Deterministic: a second layout is identical.
        let again = panel_uv_layout(&draft, &geoms, &verts);
        assert_eq!(again[0].local, pu.local);
        assert_eq!(again[0].rect, pu.rect);
    }

    #[test]
    fn tangents_are_unit_orthogonal_and_signed() {
        let (draft, geoms, verts) = quad_panel();
        let uvs = panel_uv_layout(&draft, &geoms, &verts);
        let normals = compute_normals(&verts, &geoms);
        let tangents = compute_panel_tangents(&geoms, &verts, &normals, &uvs);
        assert_eq!(tangents.len(), 1);
        assert_eq!(tangents[0].len(), 8);
        for (idx, t) in &tangents[0] {
            let len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-4, "tangent len {len}");
            let n = normals[*idx];
            let d = t[0] * n[0] + t[1] * n[1] + t[2] * n[2];
            assert!(d.abs() < 1e-3, "tangent not orthogonal: {d}");
            assert!(t[3] == 1.0 || t[3] == -1.0);
        }
    }

    #[test]
    fn piece_name_marks_variants() {
        let (draft, _, _) = quad_panel();
        let mut panel = draft.panels.into_iter().next().unwrap();
        assert_eq!(piece_name(&panel), "tube");
        panel.variant_of = Some("tube".into());
        panel.state = Some("down".into());
        assert_eq!(piece_name(&panel), "tube__down");
        panel.state = None;
        assert_eq!(piece_name(&panel), "tube__variant");
    }
}

#[cfg(test)]
mod densified_census_tests {
    use super::*;

    fn pyramid_body() -> BodySurface {
        // A square base in the z=0 plane with an apex at
        // z = +0.0035 over the centre: the local model of a
        // body bulge rising between garment vertices (the
        // loft-strip class in miniature). Wound so every
        // face normal points outward (+z hemisphere).
        BodySurface {
            positions: vec![
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
                [0.0, 0.0, 0.0035],
            ],
            indices: vec![0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4],
            joints: Vec::new(),
            weights: Vec::new(),
            class_mass: Vec::new(),
            joint_names: Vec::new(),
            joint_positions: Vec::new(),
            inverse_bind_matrices: Vec::new(),
            skeleton_root: None,
            glb_json: Value::Null,
            file_sha256: String::new(),
            part_names: Vec::new(),
            part_index_ranges: Vec::new(),
            vertex_count_total: 5,
        }
    }

    #[test]
    fn densified_census_sees_between_vertices() {
        // The asymmetry that is bar G4's whole point: every
        // vertex of this garment triangle clears the bulge,
        // but the triangle's interior cuts inside it.
        let body = pyramid_body();
        let verts = vec![
            [-0.64f32, -0.64, 0.002],
            [0.64, -0.64, 0.002],
            [0.0, 0.78, 0.002],
        ];
        let tris = vec![[verts[0], verts[1], verts[2]]];
        let c = densified_census(&verts, &tris, &body);
        assert_eq!(c.vertex_negative, 0, "vertex census must be clean");
        assert!(c.vertex_worst_m > 0.0, "vertex worst {}", c.vertex_worst_m);
        assert_eq!(c.samples, 4);
        assert!(c.negative >= 1, "densified census must see the cut");
        assert!(c.worst_m < 0.0, "densified worst {}", c.worst_m);
    }

    #[test]
    fn densified_census_clean_when_clear() {
        let body = pyramid_body();
        let verts = vec![
            [-0.64f32, -0.64, 0.006],
            [0.64, -0.64, 0.006],
            [0.0, 0.78, 0.006],
        ];
        let tris = vec![[verts[0], verts[1], verts[2]]];
        let c = densified_census(&verts, &tris, &body);
        assert_eq!(c.negative, 0);
        assert!(c.worst_m > 0.0, "worst {}", c.worst_m);
        assert_eq!(c.vertex_negative, 0);
    }
    fn push_box(
        positions: &mut Vec<[f32; 3]>,
        indices: &mut Vec<u32>,
        lo: [f32; 3],
        hi: [f32; 3],
        open_bottom: bool,
    ) {
        // Corner order and face winding follow the standard
        // outward-normal cube template (verified face by
        // face in the lane record): top, front, back, left,
        // right, and the bottom unless the box is a cup.
        let base = positions.len() as u32;
        let (x0, y0, z0) = (lo[0], lo[1], lo[2]);
        let (x1, y1, z1) = (hi[0], hi[1], hi[2]);
        positions.extend_from_slice(&[
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ]);
        let mut faces: Vec<[u32; 3]> = vec![
            [3, 6, 2],
            [3, 7, 6], // top (+y)
            [0, 2, 1],
            [0, 3, 2], // front (-z)
            [4, 5, 6],
            [4, 6, 7], // back (+z)
            [0, 7, 3],
            [0, 4, 7], // left (-x)
            [1, 2, 6],
            [1, 6, 5], // right (+x)
        ];
        if !open_bottom {
            faces.push([0, 1, 5]);
            faces.push([0, 5, 4]); // bottom (-y)
        }
        for f in faces {
            indices.extend_from_slice(&[base + f[0], base + f[1], base + f[2]]);
        }
    }

    /// Two shells: a closed Torso box and an open-bottom
    /// Arm_R cup above it -- the control body for the
    /// per-shell census (the L-220 decomposition in
    /// miniature).
    fn two_shell_body() -> BodySurface {
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        push_box(
            &mut positions,
            &mut indices,
            [-0.15, 0.85, -0.15],
            [0.15, 1.15, 0.15],
            false,
        );
        let torso_count = indices.len();
        push_box(
            &mut positions,
            &mut indices,
            [-0.02, 1.30, -0.02],
            [0.02, 1.50, 0.02],
            true,
        );
        let total = indices.len();
        BodySurface {
            positions,
            indices,
            joints: Vec::new(),
            weights: Vec::new(),
            class_mass: Vec::new(),
            joint_names: Vec::new(),
            joint_positions: Vec::new(),
            inverse_bind_matrices: Vec::new(),
            skeleton_root: None,
            glb_json: Value::Null,
            file_sha256: String::new(),
            part_names: vec![
                "Ctl_Body_Torso".to_string(),
                "Ctl_Body_Arm_R".to_string(),
            ],
            part_index_ranges: vec![(0, torso_count), (torso_count, total - torso_count)],
            vertex_count_total: 16,
        }
    }


    #[test]
    fn densified_census_names_the_penetrated_shell() {
        // Planted control A: a garment triangle inside the
        // named Torso shell must count, with the shell
        // named. (Parity's stacked-shell blindness is
        // asserted beside it: the vertical ray from inside
        // Torso crosses Torso's top AND the cup's top --
        // even -- so the diagnostic reads this genuine
        // penetration as outside. Parity is not the
        // verdict in either direction.)
        let body = two_shell_body();
        let verts = vec![
            [-0.01f32, 1.0, -0.01],
            [0.01, 1.0, -0.01],
            [0.0, 1.0, 0.01],
        ];
        let tris = vec![[verts[0], verts[1], verts[2]]];
        let c = densified_census(&verts, &tris, &body);
        assert!(c.negative >= 1, "samples inside Torso must count");
        assert_eq!(c.worst_shell.as_deref(), Some("Ctl_Body_Torso"));
        assert_eq!(
            c.shell_negatives,
            vec![("Ctl_Body_Torso".to_string(), c.negative)]
        );
        assert_eq!(c.union_negative, 0);
    }

    #[test]
    fn densified_census_hollow_fringe_is_not_penetration() {
        // Planted control B (the L-220 artefact in
        // miniature): a garment triangle in the hollow
        // under the open Arm_R cup -- outside every shell,
        // yet the merged-soup M0 sign and the union parity
        // test both read it as inside. The per-shell
        // verdict must stay clean while both diagnostics
        // report the artefact.
        let body = two_shell_body();
        let verts = vec![
            [-0.005f32, 1.29, -0.005],
            [0.005, 1.29, -0.005],
            [0.0, 1.29, 0.005],
        ];
        let tris = vec![[verts[0], verts[1], verts[2]]];
        let c = densified_census(&verts, &tris, &body);
        assert_eq!(c.negative, 0, "hollow fringe must not trip the verdict");
        assert!(c.worst_m > 0.0, "worst {}", c.worst_m);
        assert!(
            c.m0_negative >= 1,
            "M0 diagnostic must show the artefact"
        );
        assert!(
            c.union_negative >= 1,
            "parity diagnostic must show the artefact"
        );
    }

    fn flare_body() -> BodySurface {
        // One shell: a small closed box (the body mass)
        // plus one large horizontal quad floating over
        // the origin with its winding normal pointing UP,
        // so a point below the quad is on the inner side
        // of the quad's plane -- the arm-root flare shape:
        // a big slanted face whose plane test alone reads
        // distant points as deep penetrations.
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        push_box(
            &mut positions,
            &mut indices,
            [0.30, 0.90, -0.03],
            [0.36, 0.96, 0.03],
            false,
        );
        let quad_base = positions.len() as u32;
        positions.extend_from_slice(&[
            [-0.1f32, 1.0, -0.1],
            [0.1, 1.0, -0.1],
            [0.1, 1.0, 0.1],
            [-0.1, 1.0, 0.1],
        ]);
        indices.extend_from_slice(&[
            quad_base,
            quad_base + 2,
            quad_base + 1,
            quad_base,
            quad_base + 3,
            quad_base + 2,
        ]);
        let total = indices.len();
        BodySurface {
            positions,
            indices,
            joints: Vec::new(),
            weights: Vec::new(),
            class_mass: Vec::new(),
            joint_names: Vec::new(),
            joint_positions: Vec::new(),
            inverse_bind_matrices: Vec::new(),
            skeleton_root: None,
            glb_json: Value::Null,
            file_sha256: String::new(),
            part_names: vec!["Ctl_Body_Flare".to_string()],
            part_index_ranges: vec![(0, total)],
            vertex_count_total: 12,
        }
    }

    #[test]
    fn densified_census_flare_plane_is_not_penetration() {
        // A sample 50 mm below the flare quad, inside the
        // shell's bounding box: the closest-triangle sign
        // reads -50 mm (the M0 diagnostic shows it), but
        // the shell's winding number there is ~0.3 -- the
        // point is inside no volume -- so the per-shell
        // verdict must not count it. (Prima's Arm_L slab
        // read -93 mm the same way.)
        let body = flare_body();
        let verts = vec![
            [-0.005f32, 0.95, -0.005],
            [0.005, 0.95, -0.005],
            [0.0, 0.95, 0.005],
        ];
        let tris = vec![[verts[0], verts[1], verts[2]]];
        let c = densified_census(&verts, &tris, &body);
        assert_eq!(c.negative, 0, "flare plane reading must not trip the verdict");
        assert!(c.worst_m > 0.0, "worst {}", c.worst_m);
        assert!(
            c.m0_negative >= 1,
            "M0 diagnostic must show the plane reading"
        );
    }

    fn baffle_body() -> BodySurface {
        // One shell: a closed box plus ONE interior baffle
        // triangle floating under the box's top face, wound
        // so its normal points UP -- toward a point resting
        // between baffle and top. Such a point is
        // volumetrically inside the shell, yet its closest
        // triangle is the baffle and the plane sign reads
        // it CLEAR: the shoulder-slope veto in miniature
        // (the Torso triplet 93/94/95's shape).
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        push_box(
            &mut positions,
            &mut indices,
            [-0.10, 0.90, -0.10],
            [0.10, 1.10, 0.10],
            false,
        );
        let baffle_base = positions.len() as u32;
        positions.extend_from_slice(&[
            [-0.08f32, 1.06, -0.08],
            [0.0, 1.06, 0.08],
            [0.08, 1.06, -0.08],
        ]);
        indices.extend_from_slice(&[baffle_base, baffle_base + 1, baffle_base + 2]);
        let total = indices.len();
        BodySurface {
            positions,
            indices,
            joints: Vec::new(),
            weights: Vec::new(),
            class_mass: Vec::new(),
            joint_names: Vec::new(),
            joint_positions: Vec::new(),
            inverse_bind_matrices: Vec::new(),
            skeleton_root: None,
            glb_json: Value::Null,
            file_sha256: String::new(),
            part_names: vec!["Ctl_Body_Baffle".to_string()],
            part_index_ranges: vec![(0, total)],
            vertex_count_total: 11,
        }
    }

    #[test]
    fn densified_census_arbitration_catches_plane_vetoed_vertex() {
        // Planted control (builder census fix, 2026-12-06):
        // a garment triangle inside the shell but on the
        // positive side of its closest (baffle) triangle.
        // The base per-shell measure reads every vertex
        // clear (+15 mm); winding+parity arbitration must
        // overturn all three vertex readings to -15 mm
        // naming the shell, and report the divergence.
        // Densified samples are NOT arbitrated (vertices
        // only -- samples are not bind geometry) and stay
        // clear.
        let body = baffle_body();
        let verts = vec![
            [0.0f32, 1.075, -0.005],
            [0.01, 1.075, 0.005],
            [-0.01, 1.075, 0.005],
        ];
        let tris = vec![[verts[0], verts[1], verts[2]]];
        let c = densified_census(&verts, &tris, &body);
        assert_eq!(
            c.vertex_negative, 3,
            "arbitration must flip all three vertices"
        );
        assert_eq!(c.vertex_worst_shell.as_deref(), Some("Ctl_Body_Baffle"));
        assert!(
            (c.vertex_worst_m + 0.015).abs() < 0.002,
            "worst {}",
            c.vertex_worst_m
        );
        assert_eq!(c.vertex_divergence, 3);
        assert_eq!(c.negative, 0, "densified samples keep the base measure");
        assert!(
            c.patch_shells.is_empty(),
            "a closed box shell is not a patch shell"
        );
    }

    fn patch_cap_body() -> BodySurface {
        // Two shells: a closed box (a real shell) and a
        // PATCH -- four disjoint triangles forming an open
        // pyramid cap, vertices duplicated per facet so no
        // edge is shared (Prima's Areola cap in miniature:
        // 120 disjoint triangles, winding ceiling 0.398 --
        // the winding leg can never fire on it).
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        push_box(
            &mut positions,
            &mut indices,
            [-0.10, 0.40, -0.10],
            [0.10, 0.60, 0.10],
            false,
        );
        let box_count = indices.len();
        // A shallow dome of small disjoint facets -- the
        // real cap's structure (120 small triangles over a
        // wide, low dome), NOT a four-facet pyramid: a
        // point just under a coarse pyramid's apex reads
        // winding > 0.5 from the huge facets alone, while
        // under the real cap's small facets the winding
        // stays well under the bar everywhere -- the
        // property the parity fallback exists for.
        let dome = |x: f32, z: f32| 1.01f32 - 0.1667 * x.abs().max(z.abs());
        for gx in 0..5usize {
            for gz in 0..5usize {
                let x0 = -0.06 + 0.024 * gx as f32;
                let x1 = x0 + 0.024;
                let z0 = -0.06 + 0.024 * gz as f32;
                let z1 = z0 + 0.024;
                let corners = [
                    [x0, dome(x0, z0), z0],
                    [x1, dome(x1, z0), z0],
                    [x1, dome(x1, z1), z1],
                    [x0, dome(x0, z1), z1],
                ];
                // Two triangles per quad, vertices
                // duplicated per triangle (no shared
                // indices: the patch's disjointness).
                // (0,2,1) / (0,3,2): outward (up) winding.
                for tri in [[0, 2, 1], [0, 3, 2]] {
                    let base = positions.len() as u32;
                    for k in tri {
                        positions.push(corners[k]);
                    }
                    indices.extend_from_slice(&[base, base + 1, base + 2]);
                }
            }
        }
        let total = indices.len();
        BodySurface {
            positions,
            indices,
            joints: Vec::new(),
            weights: Vec::new(),
            class_mass: Vec::new(),
            joint_names: Vec::new(),
            joint_positions: Vec::new(),
            inverse_bind_matrices: Vec::new(),
            skeleton_root: None,
            glb_json: Value::Null,
            file_sha256: String::new(),
            part_names: vec!["Ctl_Body_Mass".to_string(), "Ctl_Body_Cap".to_string()],
            part_index_ranges: vec![(0, box_count), (box_count, total - box_count)],
            vertex_count_total: 158,
        }
    }

    #[test]
    fn densified_census_patch_shell_uses_parity_fallback() {
        // Planted control (builder census fix, 2026-12-06):
        // a garment triangle inside the patch cap's volume.
        // The cap's winding ceiling is under the inside
        // test's bar, so the winding leg can never count
        // it; the parity fallback must -- naming the cap,
        // at vertex AND densified level (the fallback lives
        // in the base per-shell measure, over vertices).
        let body = patch_cap_body();
        // Inside the cap's volume near its RIM, ~8 mm
        // under the surface: the groove's leg geometry --
        // Prima's five sit at the cap's lower rim, where
        // the dome subtends too little solid angle for
        // the winding leg to reach its bar (their measured
        // winding: 0.013--0.048), which is what makes the
        // parity fallback the only leg that can see these
        // vertices. (Points merely 2 mm under a wide
        // surface read winding ~0.5 from the local facet
        // alone -- the bar's boundary case, not this
        // class.)
        let verts = vec![
            [0.045f32, 0.9945, 0.005],
            [0.05, 0.9940, -0.01],
            [0.038, 0.9957, -0.014],
        ];
        let tris = vec![[verts[0], verts[1], verts[2]]];
        let c = densified_census(&verts, &tris, &body);
        assert_eq!(
            c.patch_shells,
            vec!["Ctl_Body_Cap".to_string()],
            "the disjoint cap must classify as a patch shell"
        );
        assert_eq!(c.vertex_negative, 3, "parity fallback must count the vertices");
        assert_eq!(c.vertex_worst_shell.as_deref(), Some("Ctl_Body_Cap"));
        assert!(c.vertex_worst_m < 0.0, "worst {}", c.vertex_worst_m);
        // Densified samples are not parity-censused (the
        // stated limit, DensifiedCensus::patch_shells):
        // the sample leg judges a patch by the winding
        // leg alone, and this dome's winding is under the
        // bar at the sample points too.
        assert_eq!(c.negative, 0, "samples keep the winding leg for patches");
    }

    #[test]
    fn densified_census_patch_shell_outside_point_is_clean() {
        // The parity fallback's other direction: a garment
        // triangle just ABOVE the cap's surface (outside
        // its volume, inside its bounding box) must stay
        // clear -- the fallback introduces no false-positive
        // class over the patch.
        let body = patch_cap_body();
        // (Placed over the cap's flank, clear of the apex:
        // a chord straddling the apex would genuinely cut
        // the convex cap, and the census would be right to
        // count it.)
        let verts = vec![
            [0.03f32, 1.03, 0.005],
            [0.04, 1.03, -0.005],
            [0.025, 1.03, -0.01],
        ];
        let tris = vec![[verts[0], verts[1], verts[2]]];
        let c = densified_census(&verts, &tris, &body);
        assert_eq!(c.vertex_negative, 0, "above the cap must read clear");
        assert_eq!(c.negative, 0, "above the cap must read clear");
        assert!(c.vertex_worst_m > 0.0, "worst {}", c.vertex_worst_m);
    }
}
