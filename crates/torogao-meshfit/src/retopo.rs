//! Guided retopo — the deterministic patch-fill stage for
//! `guided-retopo-strokes/1` documents (estate clean-room spec:
//! Blender-plugins study lane 4, 2026-12-05; SPEC.md in
//! `blender-plugins-studies-20261205/study-4-retopo/`).
//!
//! Strokes are data: an ordered list of surface anchors
//! (`{v: vertex}` or `{tri: face, bary: [w0, w1, w2]}` — never
//! stored 3D positions), grouped into patches by side chains,
//! explicit corner marks, and a per-patch pattern assignment.
//! Code emits the document; a hand-authoring viewer (a named
//! remainder, not part of this stage) writes the same format.
//! The fill is a pure function of (source mesh, document):
//! same inputs → byte-identical output.
//!
//! Only the `grid` pattern is implemented: side chains resampled
//! uniformly by arc length, Coons/transfinite interpolation for
//! the interior, interior vertices projected to the closest
//! point of the source mesh (exact barycentric closest point,
//! brute force — a BVH/grid index is a named performance
//! remainder, not a correctness gate). `triangle` and `strip`
//! are specified in the contract but unimplemented here and
//! refuse with `E_PATTERN_UNIMPLEMENTED`.
//!
//! Failure behaviour is the contract, not an error path: the
//! whole document is validated before any output exists; on a
//! violation the stage refuses with one named code
//! (`E_FORMAT`, `E_ANCHOR`, `E_DEGENERATE_SIDE`,
//! `E_OPEN_BOUNDARY`, `E_CORNER_MISMATCH`, `E_CORNER_COUNT`,
//! `E_PATTERN_UNIMPLEMENTED`, `E_UNKNOWN_PATTERN`) and no
//! output is produced. The Python prototype
//! (`prototype/retopo_fill.py` in the study directory) is the
//! behavioural record this port is gated against byte-for-byte.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde_json::Value;

/// A named refusal: the fill's fail-closed outcome. `code` is
/// one of the contract's refusal codes; the CLI renders it as
/// `REFUSE <CODE>: <detail>` on stderr and exits 2 without
/// writing an output file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The refusal code (e.g. `E_CORNER_COUNT`).
    pub code: &'static str,
    /// The human-readable detail, worded as the prototype's.
    pub detail: String,
}

impl Refusal {
    fn new(code: &'static str, detail: String) -> Self {
        Refusal { code, detail }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "REFUSE {}: {}", self.code, self.detail)
    }
}

impl std::error::Error for Refusal {}

/// The stage's result alias.
pub type Result<T> = std::result::Result<T, Refusal>;

/// The source triangle mesh the stroke anchors bind to:
/// positions + triangle faces (0-based indices).
#[derive(Debug, Clone, PartialEq)]
pub struct SourceMesh {
    /// Vertex positions.
    pub positions: Vec<[f64; 3]>,
    /// Triangle faces as index triples.
    pub faces: Vec<[usize; 3]>,
}

/// The filled output: welded vertices, per-patch UVs, and quad
/// faces as (vertex, uv) corner pairs — the OBJ writer's exact
/// inputs, kept inspectable for the gate battery.
#[derive(Debug, Clone, PartialEq)]
pub struct FillOutput {
    /// Welded 3D vertices, in first-use order.
    pub vertices: Vec<[f64; 3]>,
    /// UV coordinates, one per grid vertex per patch (patch
    /// boundaries are UV seams by construction).
    pub uvs: Vec<[f64; 2]>,
    /// Quad faces; each corner is (vertex index, uv index).
    pub faces: Vec<[(usize, usize); 4]>,
}

/// Mechanically counted output census.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Census {
    /// Welded vertex count.
    pub vertices: usize,
    /// UV (`vt`) count.
    pub uvs: usize,
    /// Quad face count.
    pub quads: usize,
    /// Distinct undirected edge count.
    pub edges: usize,
}

impl FillOutput {
    /// Count vertices/UVs/quads/edges mechanically from the
    /// emitted topology (never from the fill's own tallies).
    pub fn census(&self) -> Census {
        let mut edges: HashSet<(usize, usize)> = HashSet::new();
        for face in &self.faces {
            let vs: Vec<usize> = face.iter().map(|corner| corner.0).collect();
            for k in 0..4 {
                let (a, b) = (vs[k], vs[(k + 1) % 4]);
                edges.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
        Census {
            vertices: self.vertices.len(),
            uvs: self.uvs.len(),
            quads: self.faces.len(),
            edges: edges.len(),
        }
    }

    /// Render the output as OBJ text, byte-identical in shape
    /// to the prototype's writer (9-decimal fixed formatting).
    pub fn to_obj(&self) -> String {
        let mut out = String::new();
        out.push_str("# guided-retopo fill, format guided-retopo-strokes/1\n");
        for v in &self.vertices {
            out.push_str(&format!("v {} {} {}\n", fmt9(v[0]), fmt9(v[1]), fmt9(v[2])));
        }
        for uv in &self.uvs {
            out.push_str(&format!("vt {} {}\n", fmt9(uv[0]), fmt9(uv[1])));
        }
        for face in &self.faces {
            let corners: Vec<String> = face
                .iter()
                .map(|(vi, ti)| format!("{}/{}", vi + 1, ti + 1))
                .collect();
            out.push_str(&format!("f {}\n", corners.join(" ")));
        }
        out
    }
}

fn fmt9(x: f64) -> String {
    format!("{x:.9}")
}

// ---------- small vec helpers ([f64; 3], deterministic) ----------

fn vsub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vadd(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn vscale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn vdot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn vlen(a: [f64; 3]) -> f64 {
    vdot(a, a).sqrt()
}

fn lerp(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

// ---------- Python-repr rendering for refusal details ----------

fn py_repr_float(x: f64) -> String {
    if x == x.trunc() && x.abs() < 1e16 {
        format!("{x:.1}")
    } else {
        format!("{x}")
    }
}

/// Render a JSON value the way Python's `repr` would, closely
/// enough for refusal details (single-quoted strings, `None`,
/// `True`/`False`, `[a, b]`, `{'k': v}`).
fn py_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(n) => match n.as_f64() {
            Some(x) if !n.is_i64() && !n.is_u64() => py_repr_float(x),
            _ => n.to_string(),
        },
        Value::String(s) => {
            if s.contains('\'') && !s.contains('"') {
                format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
            }
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(&Value::String(k.clone())), py_repr(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

// ---------- mesh IO ----------

/// Parse OBJ text into a source mesh (fan-triangulating any
/// polygonal faces), as the prototype's reader does. A mesh
/// with no vertices or no faces is an `E_FORMAT` refusal.
pub fn parse_obj(text: &str, source_name: &str) -> Result<SourceMesh> {
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut faces: Vec<[usize; 3]> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("v ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() < 3 {
                return Err(Refusal::new(
                    "E_FORMAT",
                    format!("source mesh {source_name} has a malformed vertex line"),
                ));
            }
            let mut vertex = [0.0; 3];
            for (i, part) in parts.iter().take(3).enumerate() {
                vertex[i] = part.parse::<f64>().map_err(|_| {
                    Refusal::new(
                        "E_FORMAT",
                        format!("source mesh {source_name} has a malformed vertex line"),
                    )
                })?;
            }
            positions.push(vertex);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let mut idx: Vec<usize> = Vec::new();
            for token in rest.split_whitespace() {
                let head = token.split('/').next().unwrap_or("");
                let raw: i64 = head.parse().map_err(|_| {
                    Refusal::new(
                        "E_FORMAT",
                        format!("source mesh {source_name} has a malformed face line"),
                    )
                })?;
                let index = raw - 1;
                if index < 0 {
                    return Err(Refusal::new(
                        "E_FORMAT",
                        format!("source mesh {source_name} has a malformed face line"),
                    ));
                }
                idx.push(index as usize);
            }
            if idx.len() >= 3 {
                for k in 1..idx.len() - 1 {
                    faces.push([idx[0], idx[k], idx[k + 1]]);
                }
            }
        }
    }
    if positions.is_empty() || faces.is_empty() {
        return Err(Refusal::new(
            "E_FORMAT",
            format!("source mesh {source_name} has no vertices/faces"),
        ));
    }
    Ok(SourceMesh { positions, faces })
}

// ---------- geometry ----------

/// Standard barycentric closest point on a triangle
/// (Ericson, RTCD 5.1.5), operation order as the prototype's.
pub fn closest_point_on_triangle(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    let ab = vsub(b, a);
    let ac = vsub(c, a);
    let ap = vsub(p, a);
    let (d1, d2) = (vdot(ab, ap), vdot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = vsub(p, b);
    let (d3, d4) = (vdot(ab, bp), vdot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return vadd(a, vscale(ab, d1 / (d1 - d3)));
    }
    let cp = vsub(p, c);
    let (d5, d6) = (vdot(ab, cp), vdot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return vadd(a, vscale(ac, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return vadd(b, vscale(vsub(c, b), w));
    }
    let denom = 1.0 / (va + vb + vc);
    vadd(a, vadd(vscale(ab, vb * denom), vscale(ac, vc * denom)))
}

/// Closest point of the source mesh to `p`, brute force over
/// all triangles (first-best wins ties, as the prototype's).
/// Correct, not fast: the BVH/grid acceleration is a named
/// remainder.
pub fn project_to_mesh(p: [f64; 3], mesh: &SourceMesh) -> [f64; 3] {
    let mut best: Option<[f64; 3]> = None;
    let mut best_d2: Option<f64> = None;
    for face in &mesh.faces {
        let q = closest_point_on_triangle(
            p,
            mesh.positions[face[0]],
            mesh.positions[face[1]],
            mesh.positions[face[2]],
        );
        let d = vsub(p, q);
        let d2 = vdot(d, d);
        if best_d2.is_none() || d2 < best_d2.unwrap() {
            best = Some(q);
            best_d2 = Some(d2);
        }
    }
    best.expect("a source mesh always has at least one face")
}

/// Uniform arc-length resampling; endpoints exact. Resampling
/// the reversed polyline with the same count yields the same
/// point set — this is what makes cross-patch welding
/// well-defined.
fn resample_polyline(points: &[[f64; 3]], n_segments: usize) -> Result<Vec<[f64; 3]>> {
    if points.len() < 2 {
        return Err(Refusal::new(
            "E_DEGENERATE_SIDE",
            "side chain has fewer than 2 points".to_string(),
        ));
    }
    let seg_lens: Vec<f64> = (0..points.len() - 1)
        .map(|i| vlen(vsub(points[i + 1], points[i])))
        .collect();
    let total: f64 = seg_lens.iter().sum();
    if total <= 0.0 {
        return Err(Refusal::new(
            "E_DEGENERATE_SIDE",
            "side chain has zero arc length".to_string(),
        ));
    }
    let mut out: Vec<[f64; 3]> = vec![points[0]];
    let target_step = total / n_segments as f64;
    let mut walked = 0.0;
    let mut seg = 0usize;
    for k in 1..n_segments {
        let target = target_step * k as f64;
        while seg < seg_lens.len() - 1 && walked + seg_lens[seg] < target {
            walked += seg_lens[seg];
            seg += 1;
        }
        let t = if seg_lens[seg] > 0.0 {
            (target - walked) / seg_lens[seg]
        } else {
            0.0
        };
        out.push(lerp(points[seg], points[seg + 1], t));
    }
    out.push(points[points.len() - 1]);
    Ok(out)
}

// ---------- stroke document ----------

/// An anchor's identity for junction/corner comparison:
/// the anchor itself, never its evaluated position.
#[derive(Debug, Clone, PartialEq)]
enum AnchorKey {
    Vertex(usize),
    Tri { face: usize, bary: [f64; 3] },
}

fn py_repr_key(key: &AnchorKey) -> String {
    match key {
        AnchorKey::Vertex(i) => format!("('v', {i})"),
        AnchorKey::Tri { face, bary } => format!(
            "('tri', {}, ({}, {}, {}))",
            face,
            py_repr_float(bary[0]),
            py_repr_float(bary[1]),
            py_repr_float(bary[2])
        ),
    }
}

fn py_repr_key_list(keys: &[Option<AnchorKey>]) -> String {
    let parts: Vec<String> = keys
        .iter()
        .map(|key| match key {
            Some(key) => py_repr_key(key),
            None => "None".to_string(),
        })
        .collect();
    format!("[{}]", parts.join(", "))
}

fn json_int(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|u| i64::try_from(u).ok()))
}

fn eval_anchor(anchor: &Value, mesh: &SourceMesh) -> Result<([f64; 3], AnchorKey)> {
    let Some(obj) = anchor.as_object() else {
        return Err(Refusal::new(
            "E_ANCHOR",
            format!("anchor is not an object: {}", py_repr(anchor)),
        ));
    };
    if obj.contains_key("v") {
        let raw = &obj["v"];
        let valid = json_int(raw).filter(|i| *i >= 0 && (*i as usize) < mesh.positions.len());
        return match valid {
            Some(i) => Ok((mesh.positions[i as usize], AnchorKey::Vertex(i as usize))),
            None => Err(Refusal::new(
                "E_ANCHOR",
                format!("vertex anchor out of range: {}", py_repr(raw)),
            )),
        };
    }
    if obj.contains_key("tri") {
        let raw = &obj["tri"];
        let valid = json_int(raw).filter(|i| *i >= 0 && (*i as usize) < mesh.faces.len());
        let Some(face_index) = valid else {
            return Err(Refusal::new(
                "E_ANCHOR",
                format!("face anchor out of range: {}", py_repr(raw)),
            ));
        };
        let bary_value = obj.get("bary").cloned().unwrap_or(Value::Null);
        let bary: Option<[f64; 3]> = (|| {
            let items = bary_value.as_array()?;
            if items.len() != 3 {
                return None;
            }
            let w: Vec<f64> = items
                .iter()
                .map(|item| item.as_f64())
                .collect::<Option<Vec<f64>>>()?;
            if (w.iter().sum::<f64>() - 1.0).abs() > 1e-9 {
                return None;
            }
            Some([w[0], w[1], w[2]])
        })();
        let Some(bary) = bary else {
            return Err(Refusal::new(
                "E_ANCHOR",
                format!("bad barycentric weights: {}", py_repr(&bary_value)),
            ));
        };
        let face = mesh.faces[face_index as usize];
        let (a, b, c) = (
            mesh.positions[face[0]],
            mesh.positions[face[1]],
            mesh.positions[face[2]],
        );
        let p = vadd(
            vadd(vscale(a, bary[0]), vscale(b, bary[1])),
            vscale(c, bary[2]),
        );
        Ok((
            p,
            AnchorKey::Tri {
                face: face_index as usize,
                bary,
            },
        ))
    } else {
        Err(Refusal::new(
            "E_ANCHOR",
            format!("anchor has neither 'v' nor 'tri': {}", py_repr(anchor)),
        ))
    }
}

fn anchor_key(anchor: &Value, mesh: &SourceMesh) -> Result<AnchorKey> {
    Ok(eval_anchor(anchor, mesh)?.1)
}

/// Parse and format-check a `guided-retopo-strokes/1`
/// document. Deeper validation happens in [`fill`], over the
/// whole document, before any output exists.
pub fn load_document(text: &str) -> Result<Value> {
    let doc: Value = serde_json::from_str(text)
        .map_err(|err| Refusal::new("E_FORMAT", format!("document is not valid JSON: {err}")))?;
    let valid_format = doc
        .as_object()
        .and_then(|obj| obj.get("format"))
        .map(|format| format.as_str() == Some("guided-retopo-strokes/1"))
        .unwrap_or(false);
    if !valid_format {
        return Err(Refusal::new(
            "E_FORMAT",
            "document format is not guided-retopo-strokes/1".to_string(),
        ));
    }
    let has_lists = doc
        .as_object()
        .map(|obj| {
            obj.get("strokes").map(|v| v.is_array()).unwrap_or(false)
                && obj.get("patches").map(|v| v.is_array()).unwrap_or(false)
        })
        .unwrap_or(false);
    if !has_lists {
        return Err(Refusal::new(
            "E_FORMAT",
            "document needs 'strokes' and 'patches' lists".to_string(),
        ));
    }
    Ok(doc)
}

/// One resolved side chain: its polyline points plus the
/// anchor keys of its first and last points.
type ChainPoints = (Vec<[f64; 3]>, Option<AnchorKey>, Option<AnchorKey>);

/// Resolve one side chain (a list of possibly `-`-prefixed
/// stroke ids) to a polyline of 3D points plus its first/last
/// anchor keys. A stroke shared as a junction contributes its
/// junction anchor once.
fn chain_points(
    chain: &Value,
    strokes_by_id: &HashMap<String, &Value>,
    mesh: &SourceMesh,
) -> Result<ChainPoints> {
    let Some(entries) = chain.as_array() else {
        return Err(Refusal::new(
            "E_FORMAT",
            format!("bad side chain: {}", py_repr(chain)),
        ));
    };
    let mut points: Vec<([f64; 3], AnchorKey)> = Vec::new();
    let mut first_key: Option<AnchorKey> = None;
    let mut last_key: Option<AnchorKey> = None;
    for entry in entries {
        let Some(text) = entry.as_str() else {
            return Err(Refusal::new(
                "E_FORMAT",
                format!("bad stroke reference: {}", py_repr(entry)),
            ));
        };
        if text.is_empty() {
            return Err(Refusal::new(
                "E_FORMAT",
                format!("bad stroke reference: {}", py_repr(entry)),
            ));
        }
        let (reverse, sid) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let Some(stroke) = strokes_by_id.get(sid) else {
            return Err(Refusal::new(
                "E_FORMAT",
                format!(
                    "unknown stroke id: {}",
                    py_repr(&Value::String(sid.to_string()))
                ),
            ));
        };
        let mut pts: Vec<([f64; 3], AnchorKey)> = Vec::new();
        match stroke.get("points") {
            None => {}
            Some(Value::Array(anchors)) => {
                for anchor in anchors {
                    pts.push(eval_anchor(anchor, mesh)?);
                }
            }
            Some(other) => {
                return Err(Refusal::new(
                    "E_ANCHOR",
                    format!("anchor is not an object: {}", py_repr(other)),
                ));
            }
        }
        if reverse {
            pts.reverse();
        }
        if !points.is_empty() && !pts.is_empty() && pts[0].1 == points[points.len() - 1].1 {
            pts.remove(0);
        }
        if first_key.is_none() && !pts.is_empty() {
            first_key = Some(pts[0].1.clone());
        }
        if !pts.is_empty() {
            last_key = Some(pts[pts.len() - 1].1.clone());
        }
        points.extend(pts);
    }
    Ok((
        points.iter().map(|(p, _)| *p).collect(),
        first_key,
        last_key,
    ))
}

// ---------- fill ----------

const SPECIFIED_PATTERNS: [&str; 3] = ["grid", "triangle", "strip"];

/// Coons/transfinite fill of one 4-sided patch. `sides_pts`
/// are the 4 side polylines in loop order (side 0 bottom
/// C00→C10, side 1 right C10→C11, side 2 top C11→C01, side 3
/// left C01→C00). Returns the (nu+1)×(nv+1) grid of points,
/// rows v=0..nv; interior vertices are projected to the
/// source surface.
fn fill_patch_grid(
    sides_pts: &[Vec<[f64; 3]>],
    nu: usize,
    nv: usize,
    mesh: &SourceMesh,
) -> Result<Vec<Vec<[f64; 3]>>> {
    let bottom = resample_polyline(&sides_pts[0], nu)?;
    let right = resample_polyline(&sides_pts[1], nv)?;
    let mut top = resample_polyline(&sides_pts[2], nu)?;
    top.reverse();
    let mut left = resample_polyline(&sides_pts[3], nv)?;
    left.reverse();
    let (c00, c10, c01, c11) = (bottom[0], bottom[nu], top[0], top[nu]);
    let mut grid: Vec<Vec<[f64; 3]>> = Vec::new();
    for j in 0..=nv {
        let v = j as f64 / nv as f64;
        let mut row: Vec<[f64; 3]> = Vec::new();
        for i in 0..=nu {
            let u = i as f64 / nu as f64;
            let mut p = vadd(vscale(bottom[i], 1.0 - v), vscale(top[i], v));
            p = vadd(p, vadd(vscale(left[j], 1.0 - u), vscale(right[j], u)));
            let bilin = vadd(
                vadd(
                    vscale(c00, (1.0 - u) * (1.0 - v)),
                    vscale(c10, u * (1.0 - v)),
                ),
                vadd(vscale(c01, (1.0 - u) * v), vscale(c11, u * v)),
            );
            p = vsub(p, bilin);
            if i > 0 && i < nu && j > 0 && j < nv {
                p = project_to_mesh(p, mesh);
            }
            row.push(p);
        }
        grid.push(row);
    }
    Ok(grid)
}

fn multiset_eq(a: &[Option<AnchorKey>], b: &[Option<AnchorKey>]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut rest: Vec<Option<AnchorKey>> = b.to_vec();
    for item in a {
        match rest.iter().position(|other| other == item) {
            Some(index) => {
                rest.remove(index);
            }
            None => return false,
        }
    }
    true
}

/// Welding key: coordinates rounded to 9 decimals (the
/// prototype's weld precision), with negative zero normalized
/// (Python's `round(-0.0, 9) == 0.0`).
fn weld_key(p: [f64; 3]) -> (String, String, String) {
    let component = |x: f64| {
        let text = fmt9(x);
        if text == "-0.000000000" {
            "0.000000000".to_string()
        } else {
            text
        }
    };
    (component(p[0]), component(p[1]), component(p[2]))
}

/// The patch fill: validate the whole document, then emit the
/// welded all-quad mesh with per-patch UV cells. Any violation
/// refuses by name and no output exists.
pub fn fill(mesh: &SourceMesh, doc: &Value) -> Result<FillOutput> {
    let strokes = doc["strokes"].as_array().expect("load_document checked");
    let patches = doc["patches"].as_array().expect("load_document checked");
    let mut strokes_by_id: HashMap<String, &Value> = HashMap::new();
    for stroke in strokes {
        let valid = stroke
            .as_object()
            .map(|obj| {
                obj.contains_key("id")
                    && obj.get("kind").and_then(Value::as_str) == Some("boundary")
            })
            .unwrap_or(false);
        if !valid {
            return Err(Refusal::new(
                "E_FORMAT",
                format!("bad stroke entry: {}", py_repr(stroke)),
            ));
        }
        if let Some(id) = stroke["id"].as_str() {
            strokes_by_id.insert(id.to_string(), stroke);
        }
    }

    let mut out_vertices: Vec<[f64; 3]> = Vec::new();
    let mut out_uvs: Vec<[f64; 2]> = Vec::new();
    let mut out_faces: Vec<[(usize, usize); 4]> = Vec::new();
    let mut vert_index: HashMap<(String, String, String), usize> = HashMap::new();

    for (p_idx, patch) in patches.iter().enumerate() {
        let valid_patch = patch
            .as_object()
            .map(|obj| obj.contains_key("sides") && obj.contains_key("pattern"))
            .unwrap_or(false);
        if !valid_patch {
            return Err(Refusal::new(
                "E_FORMAT",
                format!("bad patch entry: {}", py_repr(patch)),
            ));
        }
        let id_repr = patch
            .get("id")
            .map(py_repr)
            .unwrap_or_else(|| "None".to_string());
        let pattern = &patch["pattern"];
        let ptype: Option<&str> = pattern
            .as_object()
            .and_then(|obj| obj.get("type"))
            .and_then(Value::as_str);
        if !ptype
            .map(|t| SPECIFIED_PATTERNS.contains(&t))
            .unwrap_or(false)
        {
            let ptype_repr = pattern
                .as_object()
                .and_then(|obj| obj.get("type"))
                .map(py_repr)
                .unwrap_or_else(|| "None".to_string());
            return Err(Refusal::new(
                "E_UNKNOWN_PATTERN",
                format!("patch {id_repr}: pattern {ptype_repr} not in contract"),
            ));
        }
        let ptype = ptype.unwrap();
        let Some(sides) = patch["sides"].as_array() else {
            return Err(Refusal::new(
                "E_FORMAT",
                format!("bad patch entry: {}", py_repr(patch)),
            ));
        };
        let n = sides.len();
        let mut sides_pts: Vec<Vec<[f64; 3]>> = Vec::new();
        let mut junctions: Vec<Option<AnchorKey>> = Vec::new();
        for chain in sides {
            let (pts, first_key, _) = chain_points(chain, &strokes_by_id, mesh)?;
            if pts.len() < 2 {
                return Err(Refusal::new(
                    "E_DEGENERATE_SIDE",
                    format!("patch {id_repr}: side chain has <2 points"),
                ));
            }
            sides_pts.push(pts);
            junctions.push(first_key);
        }
        // Closure: last anchor of chain k must equal first of k+1.
        for k in 0..n {
            let (_, _, last_k) = chain_points(&sides[k], &strokes_by_id, mesh)?;
            if last_k != junctions[(k + 1) % n] {
                return Err(Refusal::new(
                    "E_OPEN_BOUNDARY",
                    format!(
                        "patch {id_repr}: side {k} does not meet side {}",
                        (k + 1) % n
                    ),
                ));
            }
        }
        // Corners: the declared set must equal the junction set.
        let mut declared: Vec<Option<AnchorKey>> = Vec::new();
        match patch.get("corners") {
            None => {}
            Some(Value::Array(corners)) => {
                for anchor in corners {
                    declared.push(Some(anchor_key(anchor, mesh)?));
                }
            }
            Some(other) => {
                return Err(Refusal::new(
                    "E_ANCHOR",
                    format!("anchor is not an object: {}", py_repr(other)),
                ));
            }
        }
        if !multiset_eq(&declared, &junctions) {
            return Err(Refusal::new(
                "E_CORNER_MISMATCH",
                format!(
                    "patch {id_repr}: corners {} != junctions {}",
                    py_repr_key_list(&declared),
                    py_repr_key_list(&junctions)
                ),
            ));
        }
        if ptype == "grid" && n != 4 {
            return Err(Refusal::new(
                "E_CORNER_COUNT",
                format!("patch {id_repr}: pattern 'grid' requires exactly 4 corners, got {n}"),
            ));
        }
        if ptype != "grid" {
            return Err(Refusal::new(
                "E_PATTERN_UNIMPLEMENTED",
                format!(
                    "patch {id_repr}: pattern {} is specified but not implemented in this build",
                    py_repr(&Value::String(ptype.to_string()))
                ),
            ));
        }
        let nu = pattern
            .as_object()
            .and_then(|obj| obj.get("nu"))
            .and_then(json_int)
            .filter(|v| *v >= 1);
        let nv = pattern
            .as_object()
            .and_then(|obj| obj.get("nv"))
            .and_then(json_int)
            .filter(|v| *v >= 1);
        let (Some(nu), Some(nv)) = (nu, nv) else {
            return Err(Refusal::new(
                "E_FORMAT",
                format!("patch {id_repr}: grid needs integer nu,nv >= 1"),
            ));
        };
        let (nu, nv) = (nu as usize, nv as usize);
        let grid = fill_patch_grid(&sides_pts, nu, nv, mesh)?;
        // Per-patch UVs: cell u in [p_idx, p_idx+1]; one vt per
        // grid vertex, so patch boundaries are UV seams.
        let uv_base = out_uvs.len();
        for j in 0..=nv {
            for i in 0..=nu {
                out_uvs.push([p_idx as f64 + i as f64 / nu as f64, j as f64 / nv as f64]);
            }
        }
        let mut vidx: Vec<Vec<usize>> = Vec::new();
        for grid_row in &grid {
            let mut row: Vec<usize> = Vec::new();
            for p in grid_row {
                let key = weld_key(*p);
                let idx = match vert_index.get(&key) {
                    Some(idx) => *idx,
                    None => {
                        let idx = out_vertices.len();
                        vert_index.insert(key, idx);
                        out_vertices.push(*p);
                        idx
                    }
                };
                row.push(idx);
            }
            vidx.push(row);
        }
        for j in 0..nv {
            for i in 0..nu {
                out_faces.push([
                    (vidx[j][i], uv_base + j * (nu + 1) + i),
                    (vidx[j][i + 1], uv_base + j * (nu + 1) + i + 1),
                    (vidx[j + 1][i + 1], uv_base + (j + 1) * (nu + 1) + i + 1),
                    (vidx[j + 1][i], uv_base + (j + 1) * (nu + 1) + i),
                ]);
            }
        }
    }

    Ok(FillOutput {
        vertices: out_vertices,
        uvs: out_uvs,
        faces: out_faces,
    })
}
