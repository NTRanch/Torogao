//! The Blender adapter — a **first-class** sink/source at equal
//! rank behind the [`GeometrySink`] boundary (Owner steering 2,
//! 2026-12-09 07:12 PT), shaped against Blender's actual data
//! expectations as the read records them (§4.7, §6.5):
//!
//! - **Objects**: one Blender object per piece; OSM tags copied
//!   onto the object as custom properties; objects grouped in
//!   **collections** by layer; **one material per layer id**.
//! - **BMesh topology**: verts / edges / face loops. A single-ring
//!   polygon is handed over as one ngon loop, exactly as the
//!   original hands the ngon to BMesh (§4.7); a multipolygon ring
//!   set is filled — the original delegates the fill to
//!   `bmesh.ops.triangle_fill`; here the adapter performs the fill
//!   triangulation itself (ear clipping with hole bridging), which
//!   is precisely the conversion logic the adapter owns. Where the
//!   estate shape and the Blender shape conflict, the estate shape
//!   wins and the conversion lives here, tested here.
//! - **Units/axes**: metres, Z-up — the estate-native frame *is*
//!   the projected TM frame (x east, y north, z up), which is
//!   Blender's world frame for this data, so no axis conversion
//!   exists to hide; the conversions that do exist (fill,
//!   structure, properties) are all in this module.
//!
//! The adapter is a data model + conversion, not a `bpy` host: a
//! thin host script (Blender-side) consumes [`BlenderScene`]
//! verbatim. Import runs the other way: a Blender-shaped scene
//! (from that host script) converts back into the estate model.

use std::collections::BTreeMap;

use crate::osm_model::Tags;
use crate::set_package::{
    AnchorPoint, EnvSetPackage, GeometrySink, IndexedMesh, SetPiece, SinkError,
};

/// BMesh-shaped mesh data: verts, edges, face loops.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BMeshData {
    pub verts: Vec<[f64; 3]>,
    pub edges: Vec<[u32; 2]>,
    pub faces: Vec<Vec<u32>>,
}

/// One Blender object: a mesh, custom properties (the source tags
/// of record, §4.7), a collection, and a material slot.
#[derive(Debug, Clone, PartialEq)]
pub struct BlenderObject {
    pub name: String,
    pub collection: String,
    /// The object's origin (Blender object location).
    pub location: [f64; 3],
    pub mesh: BMeshData,
    pub custom_properties: BTreeMap<String, String>,
    pub material: Option<String>,
}

/// A Blender-shaped scene: collections, materials (one per layer
/// id), objects.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BlenderScene {
    pub collections: Vec<String>,
    pub materials: Vec<String>,
    pub objects: Vec<BlenderObject>,
}

/// A sink that builds a [`BlenderScene`] from emitted pieces.
#[derive(Debug, Default)]
pub struct BlenderSink {
    scene: BlenderScene,
}

impl BlenderSink {
    pub fn new() -> BlenderSink {
        BlenderSink::default()
    }

    pub fn finish(self) -> BlenderScene {
        self.scene
    }
}

impl GeometrySink for BlenderSink {
    fn emit_piece(&mut self, piece: SetPiece) -> Result<(), SinkError> {
        let object = piece_to_object(&piece)?;
        if !self.scene.collections.contains(&object.collection) {
            self.scene.collections.push(object.collection.clone());
        }
        if let Some(material) = &object.material
            && !self.scene.materials.contains(material)
        {
            self.scene.materials.push(material.clone());
        }
        self.scene.objects.push(object);
        Ok(())
    }
}

/// Export a whole package to a Blender-shaped scene.
pub fn export_scene(package: &EnvSetPackage) -> Result<BlenderScene, SinkError> {
    let mut sink = BlenderSink::new();
    for piece in &package.pieces {
        sink.emit_piece(piece.clone())?;
    }
    Ok(sink.finish())
}

/// Convert one piece to a Blender object. The fill conversion: a
/// piece whose face loops are coplanar horizontal rings (≥ 2 loops:
/// outers + inners together) is triangulated here — the adapter's
/// `triangle_fill` — while a single loop stays an ngon, and
/// non-coplanar faces (walls, terrain) pass through as loops.
pub fn piece_to_object(piece: &SetPiece) -> Result<BlenderObject, SinkError> {
    let mesh = &piece.mesh;
    let mut faces = mesh.faces.clone();
    if is_ring_set(mesh) {
        faces = triangulate_ring_set(mesh)?;
    }
    let mut custom_properties: BTreeMap<String, String> = piece.tags.clone();
    custom_properties.insert("blosm:layer".to_string(), piece.layer.clone());
    custom_properties.insert("blosm:piece".to_string(), piece.name.clone());
    let origin = piece
        .origin()
        .map(|a| a.position)
        .unwrap_or([0.0, 0.0, 0.0]);
    Ok(BlenderObject {
        name: piece.name.clone(),
        collection: piece.layer.clone(),
        location: origin,
        mesh: BMeshData {
            verts: mesh.positions.clone(),
            edges: mesh.edges.clone(),
            faces,
        },
        custom_properties,
        material: Some(piece.layer.clone()),
    })
}

/// Is this mesh a polygon ring set (the fill-delegated shape)?
/// All face loops coplanar in one horizontal plane, no edges.
fn is_ring_set(mesh: &IndexedMesh) -> bool {
    if mesh.faces.len() < 2 || !mesh.edges.is_empty() || mesh.positions.is_empty() {
        return false;
    }
    let z = mesh.positions[0][2];
    mesh.positions.iter().all(|p| (p[2] - z).abs() <= 1e-9)
        && mesh.faces.iter().all(|face| face.len() >= 3)
}

/// Triangulate a ring set: the first loop is the outer ring, the
/// rest are inner rings (holes) — the estate emission order of
/// `PolygonFact`. Holes are bridged into the outer ring and the
/// merged polygon is ear-clipped. Output faces index into the
/// mesh's own vertex list.
pub fn triangulate_ring_set(mesh: &IndexedMesh) -> Result<Vec<Vec<u32>>, SinkError> {
    let points: Vec<(f64, f64)> = mesh.positions.iter().map(|p| (p[0], p[1])).collect();
    let mut rings: Vec<Vec<usize>> = mesh
        .faces
        .iter()
        .map(|face| face.iter().map(|&i| i as usize).collect())
        .collect();
    if rings.is_empty() {
        return Ok(Vec::new());
    }
    // Orientation: outer CCW, holes CW (ear-clipping convention).
    let outer = rings.remove(0);
    let mut merged = orient(outer, &points, true);
    for hole in rings {
        let hole = orient(hole, &points, false);
        merged = bridge_hole(merged, hole, &points)?;
    }
    let triangles = ear_clip(&merged, &points)?;
    Ok(triangles
        .into_iter()
        .map(|tri| tri.iter().map(|&i| i as u32).collect())
        .collect())
}

fn ring_area(ring: &[usize], points: &[(f64, f64)]) -> f64 {
    let mut sum = 0.0;
    for i in 0..ring.len() {
        let (x1, y1) = points[ring[i]];
        let (x2, y2) = points[ring[(i + 1) % ring.len()]];
        sum += x1 * y2 - x2 * y1;
    }
    sum / 2.0
}

fn orient(mut ring: Vec<usize>, points: &[(f64, f64)], ccw: bool) -> Vec<usize> {
    let area = ring_area(&ring, points);
    if (ccw && area < 0.0) || (!ccw && area > 0.0) {
        ring.reverse();
    }
    ring
}

/// Bridge one hole into the merged polygon: connect the hole's
/// rightmost vertex to the nearest visible merged-polygon vertex
/// (segment must not properly cross any edge). The bridge vertices
/// are duplicated in the merged sequence, per ear-clipping
/// convention.
fn bridge_hole(
    merged: Vec<usize>,
    hole: Vec<usize>,
    points: &[(f64, f64)],
) -> Result<Vec<usize>, SinkError> {
    // The hole's rightmost vertex (max x, then max y).
    let mut hole_pos = 0usize;
    for i in 0..hole.len() {
        let p = points[hole[i]];
        let best = points[hole[hole_pos]];
        if p.0 > best.0 || (p.0 == best.0 && p.1 > best.1) {
            hole_pos = i;
        }
    }
    let m = hole[hole_pos];
    // Candidates by distance; the first whose bridge segment does
    // not properly cross any edge of either ring wins.
    let mut candidates: Vec<usize> = (0..merged.len()).collect();
    candidates.sort_by(|&a, &b| {
        let da = dist2(points[m], points[merged[a]]);
        let db = dist2(points[m], points[merged[b]]);
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut chosen: Option<usize> = None;
    for candidate_pos in candidates {
        let v = merged[candidate_pos];
        if v == m {
            continue;
        }
        if !segment_crosses_any(points[m], points[v], &merged, points)
            && !segment_crosses_any(points[m], points[v], &hole, points)
        {
            chosen = Some(candidate_pos);
            break;
        }
    }
    let Some(at) = chosen else {
        return Err(SinkError(
            "blender fill: no visible bridge vertex for a hole".to_string(),
        ));
    };
    // Splice: merged[..=at] + hole rotated to start at m + [m, merged[at]] + merged[at+1..]
    let mut out: Vec<usize> = Vec::with_capacity(merged.len() + hole.len() + 2);
    out.extend_from_slice(&merged[..=at]);
    for i in 0..hole.len() {
        out.push(hole[(hole_pos + i) % hole.len()]);
    }
    out.push(m);
    out.push(merged[at]);
    out.extend_from_slice(&merged[at + 1..]);
    Ok(out)
}

fn dist2(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)
}

/// Does segment `p -> q` properly cross any edge of `ring` (edges
/// incident to p or q are exempt)?
fn segment_crosses_any(
    p: (f64, f64),
    q: (f64, f64),
    ring: &[usize],
    points: &[(f64, f64)],
) -> bool {
    for i in 0..ring.len() {
        let a = points[ring[i]];
        let b = points[ring[(i + 1) % ring.len()]];
        if a == p || a == q || b == p || b == q {
            continue;
        }
        if segments_properly_cross(p, q, a, b) {
            return true;
        }
    }
    false
}

fn segments_properly_cross(p1: (f64, f64), p2: (f64, f64), p3: (f64, f64), p4: (f64, f64)) -> bool {
    let d1 = cross2(p3, p4, p1);
    let d2 = cross2(p3, p4, p2);
    let d3 = cross2(p1, p2, p3);
    let d4 = cross2(p1, p2, p4);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn cross2(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// Ear-clip a simple polygon (indices into `points`). Convex ears
/// with no other vertex inside are clipped one at a time; the loop
/// is bounded by the vertex count squared, and failure to find an
/// ear is a typed refusal, never a hang.
fn ear_clip(polygon: &[usize], points: &[(f64, f64)]) -> Result<Vec<[usize; 3]>, SinkError> {
    let mut ring: Vec<usize> = polygon.to_vec();
    let mut triangles = Vec::new();
    if ring.len() < 3 {
        return Err(SinkError(
            "blender fill: polygon has fewer than 3 vertices".to_string(),
        ));
    }
    let mut guard = ring.len() * ring.len() + 16;
    while ring.len() > 3 {
        guard -= 1;
        if guard == 0 {
            return Err(SinkError(
                "blender fill: ear clipping did not converge".to_string(),
            ));
        }
        let n = ring.len();
        let mut clipped = false;
        for i in 0..n {
            let prev = ring[(i + n - 1) % n];
            let cur = ring[i];
            let next = ring[(i + 1) % n];
            let (a, b, c) = (points[prev], points[cur], points[next]);
            if cross2(a, b, c) <= 0.0 {
                continue; // reflex or degenerate: not an ear
            }
            let mut contains = false;
            for &other in &ring {
                if other == prev || other == cur || other == next {
                    continue;
                }
                if point_in_triangle(points[other], a, b, c) {
                    contains = true;
                    break;
                }
            }
            if contains {
                continue;
            }
            triangles.push([prev, cur, next]);
            ring.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            return Err(SinkError(
                "blender fill: no ear found (self-intersecting ring?)".to_string(),
            ));
        }
    }
    triangles.push([ring[0], ring[1], ring[2]]);
    Ok(triangles)
}

fn point_in_triangle(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    let d1 = cross2(a, b, p);
    let d2 = cross2(b, c, p);
    let d3 = cross2(c, a, p);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

/// Import a Blender-shaped scene back into the estate model: the
/// adapter's other direction. Objects become pieces (collection =
/// layer, custom properties = tags with adapter-owned keys
/// stripped, object location = the piece's `origin` anchor).
pub fn import_scene(scene: &BlenderScene, env_id: &str) -> EnvSetPackage {
    let mut pieces = Vec::with_capacity(scene.objects.len());
    for object in &scene.objects {
        let mut tags: Tags = object.custom_properties.clone();
        tags.remove("blosm:layer");
        tags.remove("blosm:piece");
        pieces.push(SetPiece {
            name: object.name.clone(),
            layer: object.collection.clone(),
            mesh: IndexedMesh {
                positions: object.mesh.verts.clone(),
                faces: object.mesh.faces.clone(),
                edges: object.mesh.edges.clone(),
            },
            anchors: vec![AnchorPoint {
                name: "origin".to_string(),
                position: object.location,
            }],
            tags,
            height_offset: 0.0,
        });
    }
    EnvSetPackage {
        env_id: env_id.to_string(),
        pieces,
    }
}

/// Scene JSON (the host script's input format): deterministic,
/// same writer discipline as the package documents.
pub fn scene_json(scene: &BlenderScene) -> String {
    let mut out = String::new();
    out.push_str("{\n  \"format\": \"blosm-blender-scene/1\",\n  \"collections\": [");
    for (i, name) in scene.collections.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&crate::json::escape(name));
    }
    out.push_str("],\n  \"materials\": [");
    for (i, name) in scene.materials.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&crate::json::escape(name));
    }
    out.push_str("],\n  \"objects\": [");
    for (i, object) in scene.objects.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("\n    {\"name\": ");
        out.push_str(&crate::json::escape(&object.name));
        out.push_str(", \"collection\": ");
        out.push_str(&crate::json::escape(&object.collection));
        out.push_str(", \"location\": [");
        out.push_str(&crate::json::number(object.location[0]));
        out.push_str(", ");
        out.push_str(&crate::json::number(object.location[1]));
        out.push_str(", ");
        out.push_str(&crate::json::number(object.location[2]));
        out.push_str("], \"verts\": [");
        for (j, v) in object.mesh.verts.iter().enumerate() {
            if j > 0 {
                out.push_str(", ");
            }
            out.push_str(&format!(
                "[{}, {}, {}]",
                crate::json::number(v[0]),
                crate::json::number(v[1]),
                crate::json::number(v[2])
            ));
        }
        out.push_str("], \"edges\": [");
        for (j, e) in object.mesh.edges.iter().enumerate() {
            if j > 0 {
                out.push_str(", ");
            }
            out.push_str(&format!("[{}, {}]", e[0], e[1]));
        }
        out.push_str("], \"faces\": [");
        for (j, face) in object.mesh.faces.iter().enumerate() {
            if j > 0 {
                out.push_str(", ");
            }
            out.push('[');
            for (k, index) in face.iter().enumerate() {
                if k > 0 {
                    out.push_str(", ");
                }
                out.push_str(&index.to_string());
            }
            out.push(']');
        }
        out.push_str("], \"custom_properties\": {");
        for (j, (key, value)) in object.custom_properties.iter().enumerate() {
            if j > 0 {
                out.push_str(", ");
            }
            out.push_str(&crate::json::escape(key));
            out.push_str(": ");
            out.push_str(&crate::json::escape(value));
        }
        out.push_str("}, \"material\": ");
        match &object.material {
            Some(material) => out.push_str(&crate::json::escape(material)),
            None => out.push_str("null"),
        }
        out.push('}');
    }
    if !scene.objects.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("]\n}\n");
    out
}
