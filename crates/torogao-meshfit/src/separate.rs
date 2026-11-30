//! Part separation at intake (Phase 4, S0/S1).
//!
//! A TRELLIS-class donor arrives as ONE merged part — body,
//! hair, outfit, shoes fused in a single skin with no part
//! metadata (the C3 donor: one primitive, 6.64 M vertices).
//! Everything downstream that reads "the donor" must read
//! the **body part**, never the merged bounds or the merged
//! surface: the hair mass behind the body is what mis-seats
//! bounds registration (Phase 3) and what steals shin
//! projections in the conform. This module produces the
//! named parts, geometrically, from the donor's own
//! structure:
//!
//! 1. **Components.** The part is split into connected
//!    components over its index connectivity (the donor's
//!    own structure: on the C3 donor, one main shell carrying
//!    97.6% of faces plus ~11k detached islands — hair
//!    strands and debris — that touch nothing).
//! 2. **Registration.** The merged donor is registered onto
//!    the rig body by body composition
//!    ([`crate::register`]) — band statistics, independent of
//!    this separation, so nothing here is circular.
//! 3. **Correspondence classification.** Every donor
//!    triangle, in the registered frame, is labelled by the
//!    rig part whose surface its centroid is nearest to
//!    (the rig's own part structure is the character's part
//!    definition), inside a stated cap. Rig hair → `hair`;
//!    rig body and the garment shells fused against it →
//!    `body` (the figure surface); beyond the cap →
//!    `unassigned`, reported, never forced.
//!
//! What this donor class does NOT support is stated, not
//! faked: on a TRELLIS single skin the garment surface is
//! continuous with the body surface — there is no outfit
//! shell to separate, and the foot surface is the body's own
//! (the rig's body part likewise includes the feet), so no
//! `outfit` or `shoes` part is emitted; the separation of
//! record is body / hair / unassigned, with per-part
//! censuses. A donor whose triangles no rig part claims
//! (body mass zero) is refused by name as inseparable —
//! never silently bounds-aligned as a whole.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::{MeshfitError, Result};
use crate::geom::{self, MeshPart, PrimitiveData};
use crate::hash::geometry_hash;
use crate::register::{RegistrationRecord, register_body};
use crate::surface::SurfaceIndex;
use crate::targetset::TargetSet;

/// Separation method identifier.
pub const SEPARATION_METHOD: &str = "components+correspondence/1";

/// Classification cap, as a fraction of the rig height: a
/// donor triangle whose centroid sits farther than this from
/// every rig part surface is `unassigned`. Provenance:
/// ≈3× the largest shell offset the destination rig itself
/// carries (its outfit sits ~0.01–0.02 H off its body), plus
/// headroom for the registration residuals this separation
/// reports — the measured distance quantiles ride in the
/// record, so the cap's bite is visible, never hidden.
pub const SEPARATION_CAP_H: f32 = 0.05;

/// Per-triangle budget of surface triangles tested per rig
/// part during classification. The rig parts are small
/// (≤ 16k vertices); exhaustion is counted in the record.
pub const CLASSIFY_TEST_BUDGET: usize = 65_536;

/// Components with fewer faces than this are summarised in
/// one aggregate row instead of a row each (the C3 donor
/// carries ~11k islands; the record keeps their totals).
pub const COMPONENT_ROW_MIN_FACES: usize = 100;

/// The rig's parts, resolved to the roles the classifier
/// reads. Resolution is by structure and name, recorded in
/// the separation record: body = the largest skinned part
/// (or the merged mesh, for a single-mesh fragmented rig);
/// hair = a part whose name contains "hair"
/// (case-insensitive); every other part is a garment shell
/// fused against the body for labelling purposes.
pub struct RigPartRoles {
    /// The rig body geometry (registration target, label
    /// source). Owned: for a single-mesh fragmented rig this
    /// is a merge of the mesh's primitives, not a part.
    pub body: PrimitiveData,
    /// The rig body part's census name (or the merged name).
    pub body_name: String,
    /// The rig hair part, when the rig carries one.
    pub hair: Option<PrimitiveData>,
    /// The rig hair part's census name.
    pub hair_name: Option<String>,
    /// Remaining rig parts (garment shells), census names
    /// paired with their data, in document order.
    pub shells: Vec<(String, PrimitiveData)>,
}

/// Merge the primitives of one mesh into a single geometry:
/// positions concatenated in document order, indices offset,
/// per-vertex rows (normals / uvs / joints / weights) carried
/// when every fragment carries them. Morphs do not merge (the
/// body reference is read for registration and distance only).
fn merge_fragments(parts: &[&MeshPart]) -> PrimitiveData {
    let mut merged = PrimitiveData {
        positions: Vec::new(),
        normals: if parts.iter().all(|part| part.data.normals.is_some()) {
            Some(Vec::new())
        } else {
            None
        },
        uvs: if parts.iter().all(|part| part.data.uvs.is_some()) {
            Some(Vec::new())
        } else {
            None
        },
        indices: Vec::new(),
        joints: if parts.iter().all(|part| part.data.joints.is_some()) {
            Some(Vec::new())
        } else {
            None
        },
        weights: if parts.iter().all(|part| part.data.weights.is_some()) {
            Some(Vec::new())
        } else {
            None
        },
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    };
    for part in parts {
        let offset = merged.positions.len() as u32;
        merged.positions.extend_from_slice(&part.data.positions);
        merged
            .indices
            .extend(part.data.indices.iter().map(|index| index + offset));
        if let (Some(out), Some(rows)) = (&mut merged.normals, &part.data.normals) {
            out.extend_from_slice(rows);
        }
        if let (Some(out), Some(rows)) = (&mut merged.uvs, &part.data.uvs) {
            out.extend_from_slice(rows);
        }
        if let (Some(out), Some(rows)) = (&mut merged.joints, &part.data.joints) {
            out.extend_from_slice(rows);
        }
        if let (Some(out), Some(rows)) = (&mut merged.weights, &part.data.weights) {
            out.extend_from_slice(rows);
        }
    }
    merged
}

impl RigPartRoles {
    /// Resolve roles from a frozen rig intake.
    pub fn from_rig(rig: &crate::census::FrozenInput) -> Result<RigPartRoles> {
        let skinned: Vec<&MeshPart> = rig
            .parts
            .iter()
            .filter(|part| part.data.joints.is_some())
            .collect();
        let body_part = skinned
            .iter()
            .max_by_key(|part| part.data.positions.len())
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: "rig has no skinned part to register/separate against".to_string(),
            })?;
        // Single-mesh fragmented rig (the canonical base's
        // shape: one mesh whose primitives are segments of ONE
        // figure — torso block, leg segments, head block — so
        // no single primitive spans the figure and the largest
        // primitive alone cannot answer the registration's
        // band reads; factory-line Vela S0/S1, 2026-11-29):
        // when every skinned part belongs to one mesh and that
        // mesh carries several skinned primitives, the body
        // reference is the merged mesh. Multi-mesh rigs (an
        // admitted character rig: body / hair / outfit meshes)
        // keep the per-part resolution below, unchanged.
        if skinned.len() > 1
            && skinned
                .iter()
                .all(|part| part.mesh_index == body_part.mesh_index)
        {
            let mesh_name = body_part
                .name
                .split('#')
                .next()
                .unwrap_or(&body_part.name)
                .to_string();
            return Ok(RigPartRoles {
                body: merge_fragments(&skinned),
                body_name: format!("{mesh_name}#merged({} primitives)", skinned.len()),
                hair: None,
                hair_name: None,
                shells: Vec::new(),
            });
        }
        let mut hair = None;
        let mut shells = Vec::new();
        for part in &rig.parts {
            if part.name == body_part.name {
                continue;
            }
            if part.name.to_lowercase().contains("hair") {
                hair = Some(part);
            } else {
                shells.push((part.name.clone(), part.data.clone()));
            }
        }
        Ok(RigPartRoles {
            body: body_part.data.clone(),
            body_name: body_part.name.clone(),
            hair: hair.map(|part| part.data.clone()),
            hair_name: hair.map(|part| part.name.clone()),
            shells,
        })
    }
}

/// One separated part's census row (the S0 census shape,
/// recomputed on the separated geometry).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeparatedPartRecord {
    /// Part name: `<source part>:body` / `:hair` /
    /// `:unassigned`.
    pub name: String,
    /// Label this part carries ("body" | "hair" |
    /// "unassigned").
    pub label: String,
    /// Vertex count after compaction.
    pub vertex_count: usize,
    /// Triangle count.
    pub face_count: usize,
    /// Boundary edges of the separated part.
    pub boundary_edges: usize,
    /// Non-manifold edges of the separated part.
    pub nonmanifold_edges: usize,
    /// Degenerate faces of the separated part.
    pub degenerate_faces: usize,
    /// W-5 geometry hash of the separated part.
    pub geometry_hash: String,
    /// Bounds minimum (donor native space).
    pub bounds_min: [f32; 3],
    /// Bounds maximum (donor native space).
    pub bounds_max: [f32; 3],
}

/// One connected component's row in the separation record.
#[derive(Debug, Clone, Serialize)]
pub struct ComponentRecord {
    /// Component index (first-face order).
    pub index: usize,
    /// Triangle count.
    pub face_count: usize,
    /// Vertex count (vertices incident to the component).
    pub vertex_count: usize,
    /// Bounds minimum (donor native space).
    pub bounds_min: [f32; 3],
    /// Bounds maximum (donor native space).
    pub bounds_max: [f32; 3],
    /// Faces labelled body.
    pub body_faces: usize,
    /// Faces labelled hair.
    pub hair_faces: usize,
    /// Faces labelled unassigned.
    pub unassigned_faces: usize,
}

/// The separation record: method, registration used, and
/// per-part + per-component censuses. Written beside the
/// separated GLBs and summarised into the run manifest.
#[derive(Debug, Clone, Serialize)]
pub struct SeparationRecord {
    /// Method identifier ([`SEPARATION_METHOD`]).
    pub method: String,
    /// The donor part separated (S0 census name).
    pub source_part: String,
    /// The registration the classification ran under.
    pub registration: RegistrationRecord,
    /// Classification cap applied, in rig units.
    pub cap: f32,
    /// Classification cap as a fraction of the rig height.
    pub cap_h: f32,
    /// Connected components found in the source part.
    pub component_count: usize,
    /// Faces in the largest component.
    pub main_component_faces: usize,
    /// Per-component rows (components below
    /// [`COMPONENT_ROW_MIN_FACES`] are aggregated into
    /// `small_components`).
    pub components: Vec<ComponentRecord>,
    /// Aggregate of the small components: (count, faces).
    pub small_components: (usize, usize),
    /// Per-part census rows, in label order body, hair,
    /// unassigned.
    pub parts: Vec<SeparatedPartRecord>,
    /// Faces whose nearest rig part was the body.
    pub nearest_body_faces: usize,
    /// Faces whose nearest rig part was the hair.
    pub nearest_hair_faces: usize,
    /// Faces whose nearest rig part was a garment shell
    /// (labelled body — the fused figure surface).
    pub nearest_shell_faces: usize,
    /// Labelled-face centroid distance quantiles (rig
    /// units): p50, p95, max.
    pub distance_p50: f32,
    /// p95 of the same distribution.
    pub distance_p95: f32,
    /// Max of the same distribution.
    pub distance_max: f32,
    /// Triangles whose classification search exhausted its
    /// budget on some rig part (counted, never silent).
    pub budget_exhausted_triangles: usize,
    /// Plain-words notes: what this donor's structure does
    /// and does not support.
    pub notes: Vec<String>,
}

/// The manifest-sized summary of a separation (the full
/// record, with its component rows, lives in the run's
/// separation artefact; the pipeline manifest carries this).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeparationSummary {
    /// Method identifier (see [`SEPARATION_METHOD`]).
    pub method: String,
    /// The donor part the separation ran on.
    pub source_part: String,
    /// Connected components in the source part.
    pub component_count: usize,
    /// Faces in the largest component.
    pub main_component_faces: usize,
    /// Per-part census rows.
    pub parts: Vec<SeparatedPartRecord>,
}

impl SeparationRecord {
    /// The manifest summary of this record.
    pub fn summary(&self) -> SeparationSummary {
        SeparationSummary {
            method: self.method.clone(),
            source_part: self.source_part.clone(),
            component_count: self.component_count,
            main_component_faces: self.main_component_faces,
            parts: self.parts.clone(),
        }
    }
}

/// A separated part's geometry, in donor native space.
pub struct SeparatedPart {
    /// Part name (`<source>:body` etc.).
    pub name: String,
    /// Label ("body" | "hair" | "unassigned").
    pub label: &'static str,
    /// The part's geometry (vertices compacted in first-use
    /// order — deterministic).
    pub data: PrimitiveData,
}

const LABEL_BODY: u8 = 0;
const LABEL_HAIR: u8 = 1;
const LABEL_UNASSIGNED: u8 = 2;

/// Connected components over the part's index connectivity.
/// Returns, per face, a component id assigned in first-face
/// order, plus per-component (face count, vertex count,
/// bounds). Union-find with union by smaller root and
/// path halving — a pure function of the index array.
/// One connected component's raw row: (face count, vertex
/// count, bounds min, bounds max).
type ComponentRow = (usize, usize, [f32; 3], [f32; 3]);

fn components(data: &PrimitiveData) -> (Vec<u32>, Vec<ComponentRow>) {
    let vertex_count = data.positions.len();
    let mut parent: Vec<u32> = (0..vertex_count as u32).collect();
    fn find(parent: &mut [u32], mut node: u32) -> u32 {
        let mut root = node;
        while parent[root as usize] != root {
            root = parent[root as usize];
        }
        while parent[node as usize] != root {
            let next = parent[node as usize];
            parent[node as usize] = root;
            node = next;
        }
        root
    }
    for face in data.indices.chunks_exact(3) {
        let (a, b, c) = (face[0], face[1], face[2]);
        let ra = find(&mut parent, a);
        let rb = find(&mut parent, b);
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            parent[hi as usize] = lo;
        }
        let ra = find(&mut parent, a);
        let rc = find(&mut parent, c);
        if ra != rc {
            let (lo, hi) = if ra < rc { (ra, rc) } else { (rc, ra) };
            parent[hi as usize] = lo;
        }
    }
    // Component ids in first-face order.
    let mut ids: HashMap<u32, u32> = HashMap::new();
    let mut face_component = Vec::with_capacity(data.indices.len() / 3);
    let mut rows: Vec<(usize, usize, [f32; 3], [f32; 3])> = Vec::new();
    for face in data.indices.chunks_exact(3) {
        let root = find(&mut parent, face[0]);
        let id = *ids.entry(root).or_insert_with(|| {
            rows.push((0, 0, [f32::INFINITY; 3], [f32::NEG_INFINITY; 3]));
            (rows.len() - 1) as u32
        });
        face_component.push(id);
        let row = &mut rows[id as usize];
        row.0 += 1;
        for &index in face {
            let point = data.positions[index as usize];
            for axis in 0..3 {
                row.2[axis] = row.2[axis].min(point[axis]);
                row.3[axis] = row.3[axis].max(point[axis]);
            }
        }
    }
    // Vertex counts per component: a vertex belongs to
    // exactly one component, so one pass with a per-vertex
    // slot suffices.
    let mut vertex_component = vec![u32::MAX; vertex_count];
    for (face_index, face) in data.indices.chunks_exact(3).enumerate() {
        for &index in face {
            if vertex_component[index as usize] == u32::MAX {
                vertex_component[index as usize] = face_component[face_index];
            }
        }
    }
    for component in vertex_component.iter() {
        if *component != u32::MAX {
            rows[*component as usize].1 += 1;
        }
    }
    (face_component, rows)
}

/// Extract one label's triangles into a compacted part
/// (vertices in first-use order, attributes carried).
fn extract_label(data: &PrimitiveData, labels: &[u8], wanted: u8) -> PrimitiveData {
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut positions = Vec::new();
    let mut normals = data.normals.as_ref().map(|_| Vec::new());
    let mut uvs = data.uvs.as_ref().map(|_| Vec::new());
    let mut indices = Vec::new();
    for (face_index, face) in data.indices.chunks_exact(3).enumerate() {
        if labels[face_index] != wanted {
            continue;
        }
        for &index in face {
            let slot = *remap.entry(index).or_insert_with(|| {
                positions.push(data.positions[index as usize]);
                if let (Some(out), Some(all)) = (normals.as_mut(), data.normals.as_ref()) {
                    out.push(all[index as usize]);
                }
                if let (Some(out), Some(all)) = (uvs.as_mut(), data.uvs.as_ref()) {
                    out.push(all[index as usize]);
                }
                (positions.len() - 1) as u32
            });
            indices.push(slot);
        }
    }
    PrimitiveData {
        positions,
        normals,
        uvs,
        indices,
        joints: None,
        weights: None,
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    }
}

fn part_record(name: &str, label: &str, data: &PrimitiveData) -> SeparatedPartRecord {
    let census = crate::census::census_primitive(name, data);
    let (bounds_min, bounds_max) = if data.positions.is_empty() {
        ([0.0; 3], [0.0; 3])
    } else {
        geom::bounds(&data.positions)
    };
    SeparatedPartRecord {
        name: name.to_string(),
        label: label.to_string(),
        vertex_count: census.vertex_count,
        face_count: census.face_count,
        boundary_edges: census.boundary_edges,
        nonmanifold_edges: census.nonmanifold_edges,
        degenerate_faces: census.degenerate_faces,
        geometry_hash: census.geometry_hash,
        bounds_min,
        bounds_max,
    }
}

/// Separate one donor part into body / hair / unassigned.
///
/// The donor part is registered by body composition against
/// the rig body (merged geometry — the band instrument does
/// not need the separation), then every triangle is labelled
/// by its centroid's nearest rig part in the registered
/// frame. Refuses by name when the registration refuses, or
/// when no triangle is labelled body (the donor is
/// inseparable at the stated cap).
pub fn separate_donor(
    donor_part: &MeshPart,
    roles: &RigPartRoles,
    set: &TargetSet,
) -> Result<(SeparationRecord, Vec<SeparatedPart>)> {
    let data = &donor_part.data;
    let registration = register_body(&roles.body, data, set)?;
    let (rig_min, rig_max) = geom::bounds(&roles.body.positions);
    let rig_height = (rig_max[1] - rig_min[1]).max(1e-9);
    let cap = SEPARATION_CAP_H * rig_height;

    // Rig part distance fields, in rig space.
    let body_index = SurfaceIndex::new(roles.body.positions.clone(), &roles.body.indices);
    let hair_index = roles
        .hair
        .as_ref()
        .map(|hair| SurfaceIndex::new(hair.positions.clone(), &hair.indices));
    let shell_indices: Vec<SurfaceIndex> = roles
        .shells
        .iter()
        .map(|(_, shell)| SurfaceIndex::new(shell.positions.clone(), &shell.indices))
        .collect();

    let face_count = data.indices.len() / 3;
    let mut labels = vec![LABEL_UNASSIGNED; face_count];
    let mut distances: Vec<f32> = Vec::new();
    let mut nearest_body = 0usize;
    let mut nearest_hair = 0usize;
    let mut nearest_shell = 0usize;
    let mut budget_exhausted = 0usize;
    for (face_index, face) in data.indices.chunks_exact(3).enumerate() {
        let centroid_native = {
            let (a, b, c) = (
                data.positions[face[0] as usize],
                data.positions[face[1] as usize],
                data.positions[face[2] as usize],
            );
            [
                (a[0] + b[0] + c[0]) / 3.0,
                (a[1] + b[1] + c[1]) / 3.0,
                (a[2] + b[2] + c[2]) / 3.0,
            ]
        };
        let centroid = registration.apply(centroid_native);
        // Kind: body 0, hair 1, shells 2 — the rig's own part
        // order; a strictly smaller distance wins, so exact
        // ties keep the earlier kind.
        let mut best: Option<(f32, u8)> = None;
        let mut exhausted_any = false;
        let consider = |best: &mut Option<(f32, u8)>,
                        exhausted_any: &mut bool,
                        hit: Option<crate::surface::SurfaceHit>,
                        exhausted: bool,
                        kind: u8| {
            if exhausted {
                *exhausted_any = true;
            }
            if let Some(hit) = hit {
                let better = match *best {
                    None => true,
                    Some((best_distance, _)) => hit.distance < best_distance,
                };
                if better {
                    *best = Some((hit.distance, kind));
                }
            }
        };
        let (hit, _, exhausted) = body_index.closest_point(centroid, cap, CLASSIFY_TEST_BUDGET);
        consider(&mut best, &mut exhausted_any, hit, exhausted, 0);
        if let Some(index) = &hair_index {
            let (hit, _, exhausted) = index.closest_point(centroid, cap, CLASSIFY_TEST_BUDGET);
            consider(&mut best, &mut exhausted_any, hit, exhausted, 1);
        }
        for index in &shell_indices {
            let (hit, _, exhausted) = index.closest_point(centroid, cap, CLASSIFY_TEST_BUDGET);
            consider(&mut best, &mut exhausted_any, hit, exhausted, 2);
        }
        if exhausted_any {
            budget_exhausted += 1;
        }
        if let Some((distance, kind)) = best {
            distances.push(distance);
            match kind {
                0 => {
                    nearest_body += 1;
                    labels[face_index] = LABEL_BODY;
                }
                1 => {
                    nearest_hair += 1;
                    labels[face_index] = LABEL_HAIR;
                }
                _ => {
                    nearest_shell += 1;
                    labels[face_index] = LABEL_BODY;
                }
            }
        }
    }
    let body_faces = labels.iter().filter(|label| **label == LABEL_BODY).count();
    if body_faces == 0 {
        return Err(MeshfitError::Inseparable {
            detail: format!(
                "no donor triangle lies within the {SEPARATION_CAP_H} H cap of the \
                 rig body or its garment shells after body-composition \
                 registration — the donor cannot be separated, and the merged \
                 mesh is NOT bounds-aligned as a fallback"
            ),
        });
    }

    let (face_component, component_rows) = components(data);
    let mut component_records = Vec::new();
    let mut small_count = 0usize;
    let mut small_faces = 0usize;
    let mut main_component_faces = 0usize;
    for (index, (faces, vertices, bounds_min, bounds_max)) in component_rows.iter().enumerate() {
        main_component_faces = main_component_faces.max(*faces);
        if *faces < COMPONENT_ROW_MIN_FACES {
            small_count += 1;
            small_faces += *faces;
            continue;
        }
        let (mut body, mut hair, mut unassigned) = (0usize, 0usize, 0usize);
        for (face_index, component) in face_component.iter().enumerate() {
            if *component as usize == index {
                match labels[face_index] {
                    LABEL_BODY => body += 1,
                    LABEL_HAIR => hair += 1,
                    _ => unassigned += 1,
                }
            }
        }
        component_records.push(ComponentRecord {
            index,
            face_count: *faces,
            vertex_count: *vertices,
            bounds_min: *bounds_min,
            bounds_max: *bounds_max,
            body_faces: body,
            hair_faces: hair,
            unassigned_faces: unassigned,
        });
    }

    distances.sort_by(f32::total_cmp);
    let quantile = |q: f32| -> f32 {
        if distances.is_empty() {
            0.0
        } else {
            distances[(((distances.len() - 1) as f32) * q).round() as usize]
        }
    };

    let mut parts = Vec::new();
    let mut part_records = Vec::new();
    for (label, tag) in [
        (LABEL_BODY, "body"),
        (LABEL_HAIR, "hair"),
        (LABEL_UNASSIGNED, "unassigned"),
    ] {
        let extracted = extract_label(data, &labels, label);
        let name = format!("{}:{tag}", donor_part.name);
        part_records.push(part_record(&name, tag, &extracted));
        parts.push(SeparatedPart {
            name,
            label: tag,
            data: extracted,
        });
    }

    let record = SeparationRecord {
        method: SEPARATION_METHOD.to_string(),
        source_part: donor_part.name.clone(),
        registration,
        cap,
        cap_h: SEPARATION_CAP_H,
        component_count: component_rows.len(),
        main_component_faces,
        components: component_records,
        small_components: (small_count, small_faces),
        parts: part_records,
        nearest_body_faces: nearest_body,
        nearest_hair_faces: nearest_hair,
        nearest_shell_faces: nearest_shell,
        distance_p50: quantile(0.50),
        distance_p95: quantile(0.95),
        distance_max: distances.last().copied().unwrap_or(0.0),
        budget_exhausted_triangles: budget_exhausted,
        notes: vec![
            "labels are rig-part correspondence classes in the registered \
             frame: rig hair → hair; rig body and its garment shells → body \
             (the figure surface); beyond the cap → unassigned"
                .to_string(),
            "no outfit or shoes part is emitted for this donor class: on a \
             single-skin generator mesh the garment surface is continuous \
             with the body surface and the foot surface is the body's own — \
             there is no separate shell to recover, and the record says so \
             rather than inventing one"
                .to_string(),
            format!(
                "rig roles: body = {}, hair = {}, shells = {}",
                roles.body_name,
                roles.hair_name.as_deref().unwrap_or("(none)"),
                roles
                    .shells
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ],
    };
    Ok((record, parts))
}

/// The geometry hash of a separated part, for manifest
/// summaries that do not carry the full record.
pub fn part_geometry_hash(data: &PrimitiveData) -> String {
    geometry_hash(&data.positions, &data.indices)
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
    fn merged_fixture_separates_back_into_its_planted_parts() {
        // The Phase 4 separation control: the merged fixture's
        // planted body/hair faces must come back labelled body/
        // hair. The fixture's rig parts are the planted shells
        // themselves, so a correct classifier recovers ~all
        // faces; the seam rows (hair front wall 15 mm behind
        // the body's back plane) are the only contested ones.
        let figure = merged_figure();
        let donor = MeshPart {
            name: "mesh0#0".to_string(),
            mesh_index: 0,
            primitive_index: 0,
            data: primitive(figure.donor_positions.clone(), figure.donor_indices.clone()),
        };
        let body = primitive(figure.body_positions.clone(), figure.body_indices.clone());
        let hair = primitive(figure.hair_positions.clone(), figure.hair_indices.clone());
        let roles = RigPartRoles {
            body,
            body_name: "rig-body#0".to_string(),
            hair: Some(hair),
            hair_name: Some("rig-hair#0".to_string()),
            shells: Vec::new(),
        };
        let (record, parts) = separate_donor(&donor, &roles, &fixture_set()).expect("separates");
        let body_part = parts.iter().find(|part| part.label == "body").unwrap();
        let hair_part = parts.iter().find(|part| part.label == "hair").unwrap();
        let body_recall = body_part.data.indices.len() / 3;
        let hair_recall = hair_part.data.indices.len() / 3;
        assert!(
            body_recall as f32 >= 0.98 * figure.body_faces as f32,
            "body faces recovered {body_recall} of planted {}",
            figure.body_faces
        );
        assert!(
            hair_recall as f32 >= 0.98 * figure.hair_faces as f32,
            "hair faces recovered {hair_recall} of planted {}",
            figure.hair_faces
        );
        assert_eq!(record.component_count, 2, "body shell + hair shell");
        assert_eq!(record.parts.len(), 3);
        // The separated body part's bounds are the body's own:
        // the hair's back plane (-0.32) is gone from it.
        let body_record = record
            .parts
            .iter()
            .find(|part| part.label == "body")
            .unwrap();
        assert!(
            (body_record.bounds_min[2] - (-0.12)).abs() < 0.01,
            "separated body z-min {} must be the body's own back plane",
            body_record.bounds_min[2]
        );
    }

    #[test]
    fn donor_with_no_correspondence_is_refused_by_name() {
        // A donor with no rig correspondence: two pillars
        // straddling the figure, nothing where the body is.
        // Its band centres read fine (registration is a
        // placement, and placement is not the failure — a
        // merely *translated* donor is re-seated by design),
        // but every triangle sits ~0.45 from the nearest rig
        // surface, far beyond the cap, so separation must
        // refuse by name rather than force labels.
        let (left_pos, left_idx) =
            crate::test_fixtures::box_shell(0.15, 0.15, -0.8, 0.0, 0.0, 1.75, 36, 0.03);
        let (right_pos, right_idx) =
            crate::test_fixtures::box_shell(0.15, 0.15, 0.8, 0.0, 0.0, 1.75, 36, 0.03);
        let offset = left_pos.len() as u32;
        let mut positions = left_pos;
        positions.extend_from_slice(&right_pos);
        let mut indices = left_idx;
        indices.extend(right_idx.iter().map(|index| index + offset));
        let figure = merged_figure();
        let donor = MeshPart {
            name: "mesh0#0".to_string(),
            mesh_index: 0,
            primitive_index: 0,
            data: primitive(positions, indices),
        };
        let body = primitive(figure.body_positions.clone(), figure.body_indices.clone());
        let roles = RigPartRoles {
            body,
            body_name: "rig-body#0".to_string(),
            hair: None,
            hair_name: None,
            shells: Vec::new(),
        };
        let result = separate_donor(&donor, &roles, &fixture_set());
        assert!(
            matches!(result, Err(MeshfitError::Inseparable { .. })),
            "a donor with no rig correspondence must refuse as inseparable"
        );
    }
}
