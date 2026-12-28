//! Native replacement for the Blender hand surface
//! `tools/blender/garment_fit.py` (class-5 bench replacement,
//! Owner ruling 2026-12-28): the `garment-build loft`
//! subcommand. Builds the identical simple loft the Blender
//! driver built, from a `garment-draft/1` document + the
//! wearer's body GLB, with the `garment-adjustment/1`
//! recorded-adjustment workflow and the
//! `garment-hand-measure/1` parity measure.
//!
//! Loft contract (mirrors the retired driver, DESIGN.md
//! §3.5 / §4):
//!   * one skinned mesh; rings per panel from the draft's
//!     points_uv + frame:
//!     P = frame.centre + u * pu + v * pv   (glTF Y-up)
//!   * diagonal convention: ring k vertex i -> ring k+1
//!     vertex i+1 (triangles (a, b, c) and (a, c, d) per
//!     quad, as the driver emitted them);
//!   * weld: position-keyed on the 1e-4 m grid, Python
//!     round-half-even keys, deterministic draft order;
//!   * weights: transferred from the body GLB by nearest
//!     body-mesh vertex (that vertex's joint/weight slots
//!     copied verbatim);
//!   * material slots: the draft panels' `style` ids, one
//!     per distinct style, in first-appearance order;
//!   * skeleton: copied from the body GLB verbatim (nodes,
//!     skin, inverse bind matrices); the garment carries
//!     no skeleton of its own.
//!
//! Body-mesh selection replicates the driver's rule: the
//! first body-named mesh in scene traversal order, else
//! the largest mesh. Vertex positions are stored f32
//! before measuring, as Blender's mesh storage rounded
//! them; the measure is computed on the exported data.
//!
//! An unrecorded mesh edit is impossible through this
//! route: the only way to move a ring point is a recorded
//! `garment-adjustment/1` entry, and every run writes the
//! `garment-adjustment-record/1` record, hash-bound to the
//! draft (an empty applied list when no adjustments file
//! is given).

use std::collections::HashMap;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use torogao_meshfit::glb::GlbDocument;
use torogao_meshfit::glb_build::BinSink;

use crate::{GwbError, GwbResult};

const WELD_GRID: f64 = 1e-4;

fn field<T: Into<String>>(msg: T) -> GwbError {
    GwbError::field(msg.into())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn round_half_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64()
}

fn vec3_of(v: &Value) -> GwbResult<[f64; 3]> {
    let a = v.as_array().ok_or_else(|| field("expected a 3-vector"))?;
    if a.len() != 3 {
        return Err(field("expected a 3-vector"));
    }
    Ok([
        as_f64(&a[0]).ok_or_else(|| field("vector component not a number"))?,
        as_f64(&a[1]).ok_or_else(|| field("vector component not a number"))?,
        as_f64(&a[2]).ok_or_else(|| field("vector component not a number"))?,
    ])
}

/// 4x4 matrix, column-major (glTF order).
type Mat4 = [f64; 16];

fn mat_identity() -> Mat4 {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn mat_apply(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

/// Node local matrix from its TRS (or `matrix`) fields.
fn node_local(node: &Value) -> Mat4 {
    if let Some(m) = node.get("matrix").and_then(Value::as_array) {
        let mut out = [0.0; 16];
        for (i, v) in m.iter().enumerate().take(16) {
            out[i] = v.as_f64().unwrap_or(0.0);
        }
        return out;
    }
    let t = node
        .get("translation")
        .map(|v| vec3_of(v).unwrap_or([0.0; 3]))
        .unwrap_or([0.0; 3]);
    let r = node
        .get("rotation")
        .and_then(Value::as_array)
        .map(|a| {
            [
                a.first().and_then(Value::as_f64).unwrap_or(0.0),
                a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                a.get(2).and_then(Value::as_f64).unwrap_or(0.0),
                a.get(3).and_then(Value::as_f64).unwrap_or(1.0),
            ]
        })
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let s = node
        .get("scale")
        .map(|v| vec3_of(v).unwrap_or([1.0; 3]))
        .unwrap_or([1.0; 3]);
    let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    // Column-major rotation * scale, then translation.
    [
        (1.0 - 2.0 * (yy + zz)) * s[0],
        2.0 * (xy + wz) * s[0],
        2.0 * (xz - wy) * s[0],
        0.0,
        2.0 * (xy - wz) * s[1],
        (1.0 - 2.0 * (xx + zz)) * s[1],
        2.0 * (yz + wx) * s[1],
        0.0,
        2.0 * (xz + wy) * s[2],
        2.0 * (yz - wx) * s[2],
        (1.0 - 2.0 * (xx + yy)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

/// World matrices for every node, by scene traversal.
fn node_worlds(doc: &GlbDocument) -> Vec<Mat4> {
    let nodes = doc.json["nodes"].as_array().cloned().unwrap_or_default();
    let mut worlds = vec![mat_identity(); nodes.len()];
    fn walk(nodes: &[Value], worlds: &mut [Mat4], idx: usize, parent: &Mat4, seen: &mut [bool]) {
        if seen[idx] {
            return;
        }
        seen[idx] = true;
        let w = mat_mul(parent, &node_local(&nodes[idx]));
        worlds[idx] = w;
        if let Some(children) = nodes[idx].get("children").and_then(Value::as_array) {
            for c in children {
                if let Some(ci) = c.as_u64() {
                    walk(nodes, worlds, ci as usize, &w, seen);
                }
            }
        }
    }
    let mut seen = vec![false; nodes.len()];
    if let Some(scenes) = doc.json.get("scenes").and_then(Value::as_array) {
        for scene in scenes {
            if let Some(roots) = scene.get("nodes").and_then(Value::as_array) {
                for r in roots {
                    if let Some(ri) = r.as_u64() {
                        walk(&nodes, &mut worlds, ri as usize, &mat_identity(), &mut seen);
                    }
                }
            }
        }
    }
    worlds
}

/// Scene-traversal (DFS pre-order) node indices.
fn traversal_order(doc: &GlbDocument) -> Vec<usize> {
    let nodes = doc.json["nodes"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    fn dfs(nodes: &[Value], idx: usize, out: &mut Vec<usize>, seen: &mut Vec<bool>) {
        if seen[idx] {
            return;
        }
        seen[idx] = true;
        out.push(idx);
        if let Some(children) = nodes[idx].get("children").and_then(Value::as_array) {
            for c in children {
                if let Some(ci) = c.as_u64() {
                    dfs(nodes, ci as usize, out, seen);
                }
            }
        }
    }
    let mut seen = vec![false; nodes.len()];
    if let Some(scenes) = doc.json.get("scenes").and_then(Value::as_array) {
        for scene in scenes {
            if let Some(roots) = scene.get("nodes").and_then(Value::as_array) {
                for r in roots {
                    if let Some(ri) = r.as_u64() {
                        dfs(&nodes, ri as usize, &mut out, &mut seen);
                    }
                }
            }
        }
    }
    out
}

struct BodyMesh {
    /// World-space vertex positions.
    positions: Vec<[f64; 3]>,
    /// World-space triangles.
    indices: Vec<u32>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
}

/// Load the driver's body mesh: first body-named mesh in
/// scene traversal order, else the largest mesh.
fn load_body_mesh(doc: &GlbDocument) -> GwbResult<BodyMesh> {
    let meshes = doc.json["meshes"]
        .as_array()
        .ok_or_else(|| field("body GLB carries no meshes"))?;
    let worlds = node_worlds(doc);
    let order = traversal_order(doc);
    let mut candidates: Vec<(usize, usize)> = Vec::new(); // (node idx, mesh idx)
    for &ni in &order {
        if let Some(mi) = doc.json["nodes"][ni].get("mesh").and_then(Value::as_u64) {
            candidates.push((ni, mi as usize));
        }
    }
    if candidates.is_empty() {
        return Err(field("body GLB carries no mesh nodes"));
    }
    let name_of = |ni: usize, mi: usize| -> String {
        doc.json["nodes"][ni]
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                meshes[mi]
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default()
    };
    let chosen = candidates
        .iter()
        .find(|&&(ni, mi)| name_of(ni, mi).to_lowercase().contains("body"))
        .cloned()
        .or_else(|| {
            candidates
                .iter()
                .max_by_key(|&&(_, mi)| {
                    meshes[mi]["primitives"]
                        .as_array()
                        .and_then(|p| p.first())
                        .and_then(|p| p["attributes"]["POSITION"].as_u64())
                        .map(|a| doc.accessor_count(a as usize).unwrap_or(0))
                        .unwrap_or(0)
                })
                .cloned()
        })
        .ok_or_else(|| field("body GLB carries no mesh nodes"))?;
    let (node_idx, mesh_idx) = chosen;
    let world = worlds[node_idx];
    let prim = meshes[mesh_idx]["primitives"]
        .as_array()
        .and_then(|p| p.first().cloned())
        .ok_or_else(|| field("body mesh carries no primitives"))?;
    let pos_acc = prim["attributes"]["POSITION"]
        .as_u64()
        .ok_or_else(|| field("body mesh primitive carries no POSITION"))?
        as usize;
    let raw_positions = doc
        .accessor_vec3(pos_acc)
        .map_err(|e| field(format!("body POSITION: {e}")))?;
    let positions: Vec<[f64; 3]> = raw_positions
        .iter()
        .map(|p| mat_apply(&world, [p[0] as f64, p[1] as f64, p[2] as f64]))
        .collect();
    let indices = match prim.get("indices").and_then(Value::as_u64) {
        Some(acc) => doc
            .accessor_indices(acc as usize)
            .map_err(|e| field(format!("body indices: {e}")))?,
        None => (0..positions.len() as u32).collect(),
    };
    let joints = match prim["attributes"].get("JOINTS_0").and_then(Value::as_u64) {
        Some(acc) => doc
            .accessor_joints(acc as usize)
            .map_err(|e| field(format!("body JOINTS_0: {e}")))?,
        None => vec![[0; 4]; positions.len()],
    };
    let weights = match prim["attributes"].get("WEIGHTS_0").and_then(Value::as_u64) {
        Some(acc) => doc
            .accessor_weights(acc as usize)
            .map_err(|e| field(format!("body WEIGHTS_0: {e}")))?,
        None => vec![[0.0; 4]; positions.len()],
    };
    Ok(BodyMesh {
        positions,
        indices,
        joints,
        weights,
    })
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Closest point on a triangle (Ericson, Real-Time
/// Collision Detection §5.1.5); returns the distance.
fn point_triangle_distance(p: [f64; 3], tri: [[f64; 3]; 3]) -> f64 {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (a, b, c) = (tri[0], tri[1], tri[2]);
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return dist(p, a);
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return dist(p, b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return dist(p, [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]]);
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return dist(p, c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return dist(p, [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return dist(
            p,
            [
                b[0] + w * (c[0] - b[0]),
                b[1] + w * (c[1] - b[1]),
                b[2] + w * (c[2] - b[2]),
            ],
        );
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    dist(
        p,
        [
            a[0] + ab[0] * v + ac[0] * w,
            a[1] + ab[1] * v + ac[1] * w,
            a[2] + ab[2] * v + ac[2] * w,
        ],
    )
}

/// The `loft` subcommand: draft + body GLB -> garment GLB
/// plus measure and adjustment record.
///
/// Mirrors the retired Blender driver's argument surface.
pub struct LoftArgs {
    pub draft: String,
    pub body: String,
    pub out: String,
    pub adjustments: Option<String>,
    pub measure_out: Option<String>,
    pub record_out: Option<String>,
}

pub fn run_loft(args: &LoftArgs) -> GwbResult<String> {
    let draft_bytes =
        std::fs::read(&args.draft).map_err(|e| field(format!("read {}: {e}", args.draft)))?;
    let draft_sha = sha256_hex(&draft_bytes);
    let draft: Value =
        serde_json::from_slice(&draft_bytes).map_err(|e| field(format!("draft JSON: {e}")))?;
    if draft.get("format").and_then(Value::as_str) != Some("garment-draft/1") {
        return Err(field("refusing: input is not garment-draft/1"));
    }
    let panels = draft["panels"]
        .as_array()
        .ok_or_else(|| field("draft carries no panels"))?
        .clone();

    // ---- adjustments (garment-adjustment/1) ----
    let mut applied: Vec<Value> = Vec::new();
    let mut adj_sha: Option<String> = None;
    let mut offsets: HashMap<(String, usize, usize), [f64; 2]> = HashMap::new();
    if let Some(adj_path) = &args.adjustments {
        let adj_bytes =
            std::fs::read(adj_path).map_err(|e| field(format!("read {adj_path}: {e}")))?;
        adj_sha = Some(sha256_hex(&adj_bytes));
        let adj_doc: Value = serde_json::from_slice(&adj_bytes)
            .map_err(|e| field(format!("adjustments JSON: {e}")))?;
        if adj_doc.get("format").and_then(Value::as_str) != Some("garment-adjustment/1") {
            return Err(field("refusing: adjustments are not garment-adjustment/1"));
        }
        let panel_names: Vec<String> = panels
            .iter()
            .filter_map(|p| p["name"].as_str().map(str::to_string))
            .collect();
        for entry in adj_doc["adjustments"]
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            let panel = entry["panel"]
                .as_str()
                .ok_or_else(|| field("adjustment entry carries no panel"))?;
            if !panel_names.iter().any(|n| n == panel) {
                return Err(field(format!(
                    "refusing: adjustment names unknown panel {panel:?}"
                )));
            }
            let pi = panel_names.iter().position(|n| n == panel).unwrap();
            let rings = &panels[pi]["rings"];
            let n_rings = rings.as_array().map(|r| r.len()).unwrap_or(0);
            let ring_ids: Vec<usize> = match &entry["ring"] {
                Value::String(s) if s == "all" => (0..n_rings).collect(),
                v => vec![v
                    .as_u64()
                    .ok_or_else(|| field("adjustment ring is not an index or \"all\""))?
                    as usize],
            };
            let duv = entry["delta_uv"]
                .as_array()
                .ok_or_else(|| field("adjustment carries no delta_uv"))?;
            let (du, dv) = (
                duv.first().and_then(Value::as_f64).unwrap_or(0.0),
                duv.get(1).and_then(Value::as_f64).unwrap_or(0.0),
            );
            for r in ring_ids {
                let npts = panels[pi]["rings"][r]["points_uv"]
                    .as_array()
                    .map(|a| a.len())
                    .unwrap_or(0);
                let point_ids: Vec<usize> = match &entry["point"] {
                    Value::Null => (0..npts).collect(),
                    v => vec![v
                        .as_u64()
                        .ok_or_else(|| field("adjustment point is not an index or null"))?
                        as usize],
                };
                for q in point_ids {
                    let key = (panel.to_string(), r, q);
                    let old = offsets.get(&key).copied().unwrap_or([0.0, 0.0]);
                    offsets.insert(key, [old[0] + du, old[1] + dv]);
                }
            }
            applied.push(entry);
        }
    }

    // ---- body (skeleton + weight/clearance source) ----
    let body_bytes =
        std::fs::read(&args.body).map_err(|e| field(format!("read {}: {e}", args.body)))?;
    let body_doc = GlbDocument::parse(&body_bytes).map_err(|e| field(format!("body GLB: {e}")))?;
    let skins = body_doc.json["skins"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if skins.is_empty() {
        return Err(field("refusing: body GLB carries no skin/armature"));
    }
    let body = load_body_mesh(&body_doc)?;

    // ---- build the loft ----
    let mut styles: Vec<String> = Vec::new();
    for p in &panels {
        let style = p["style"].as_str().unwrap_or_default().to_string();
        if !styles.contains(&style) {
            styles.push(style);
        }
    }
    // Vertices are stored f32 before any measuring, as
    // Blender's mesh storage held them.
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut vert_panel: Vec<String> = Vec::new();
    let mut ring_index: HashMap<(String, usize), Vec<usize>> = HashMap::new();
    let mut faces: Vec<(u32, u32, u32, usize)> = Vec::new();
    let mut weld_vertex = |verts: &mut Vec<[f32; 3]>,
                           vert_panel: &mut Vec<String>,
                           co: [f64; 3],
                           panel: &str|
     -> usize {
        let key = (
            round_half_even(co[0] / WELD_GRID),
            round_half_even(co[1] / WELD_GRID),
            round_half_even(co[2] / WELD_GRID),
        );
        if let Some(&idx) = weld.get(&key) {
            return idx;
        }
        let idx = verts.len();
        weld.insert(key, idx);
        verts.push([co[0] as f32, co[1] as f32, co[2] as f32]);
        vert_panel.push(panel.to_string());
        idx
    };
    for panel in &panels {
        let pname = panel["name"].as_str().unwrap_or_default().to_string();
        let mat_idx = styles
            .iter()
            .position(|s| s == panel["style"].as_str().unwrap_or_default())
            .unwrap_or(0);
        let mut prev: Option<Vec<usize>> = None;
        for (ri, ring) in panel["rings"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let fr = &ring["frame"];
            let c = vec3_of(&fr["centre"])?;
            let u = vec3_of(&fr["u"])?;
            let v = vec3_of(&fr["v"])?;
            let mut idxs: Vec<usize> = Vec::new();
            for (qi, pt) in ring["points_uv"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .enumerate()
            {
                let mut pu = pt[0].as_f64().unwrap_or(0.0);
                let mut pv = pt[1].as_f64().unwrap_or(0.0);
                if let Some(off) = offsets.get(&(pname.clone(), ri, qi)) {
                    pu += off[0];
                    pv += off[1];
                }
                let g = [
                    c[0] + u[0] * pu + v[0] * pv,
                    c[1] + u[1] * pu + v[1] * pv,
                    c[2] + u[2] * pu + v[2] * pv,
                ];
                idxs.push(weld_vertex(&mut verts, &mut vert_panel, g, &pname));
            }
            ring_index.insert((pname.clone(), ri), idxs.clone());
            if let Some(prev_ring) = &prev {
                let n = idxs.len();
                for i in 0..n {
                    let j = (i + 1) % n;
                    let a = prev_ring[i] as u32;
                    let b = idxs[i] as u32;
                    let cc = idxs[j] as u32;
                    let dd = prev_ring[j] as u32;
                    faces.push((a, b, cc, mat_idx));
                    faces.push((a, cc, dd, mat_idx));
                }
            }
            prev = Some(idxs);
        }
    }

    // ---- smooth vertex normals (face-normal accumulation) ----
    let mut normals = vec![[0.0f64; 3]; verts.len()];
    for &(a, b, c, _) in &faces {
        let (pa, pb, pc) = (
            verts[a as usize].map(|x| x as f64),
            verts[b as usize].map(|x| x as f64),
            verts[c as usize].map(|x| x as f64),
        );
        let u = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        let v = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for idx in [a, b, c] {
            let acc = &mut normals[idx as usize];
            acc[0] += n[0];
            acc[1] += n[1];
            acc[2] += n[2];
        }
    }
    let normals: Vec<[f32; 3]> = normals
        .iter()
        .map(|n| {
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len > 0.0 {
                [
                    (n[0] / len) as f32,
                    (n[1] / len) as f32,
                    (n[2] / len) as f32,
                ]
            } else {
                [0.0, 0.0, 1.0]
            }
        })
        .collect();

    // ---- weight transfer (nearest body vertex) ----
    let mut out_joints: Vec<[u16; 4]> = Vec::with_capacity(verts.len());
    let mut out_weights: Vec<[f32; 4]> = Vec::with_capacity(verts.len());
    for co in &verts {
        let p = [co[0] as f64, co[1] as f64, co[2] as f64];
        let mut best = 0usize;
        let mut best_d = f64::INFINITY;
        for (i, bp) in body.positions.iter().enumerate() {
            let d = dist(p, *bp);
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        // The driver copied only groups with weight > 0;
        // zero-weight slots export as empty slots.
        let mut j = body.joints[best];
        let mut w = body.weights[best];
        for k in 0..4 {
            if w[k] <= 0.0 {
                j[k] = 0;
                w[k] = 0.0;
            }
        }
        out_joints.push(j);
        out_weights.push(w);
    }

    // ---- measure (on the exported vertex data) ----
    let mut panels_out: Vec<Value> = Vec::new();
    for panel in &panels {
        let pname = panel["name"].as_str().unwrap_or_default().to_string();
        let mut rings_out: Vec<Value> = Vec::new();
        for (ri, ring) in panel["rings"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let idxs = &ring_index[&(pname.clone(), ri)];
            let mut per = 0.0f64;
            for i in 0..idxs.len() {
                let a = verts[idxs[i]].map(|x| x as f64);
                let b = verts[idxs[(i + 1) % idxs.len()]].map(|x| x as f64);
                per += dist(a, b);
            }
            let draft_per = ring["final_perimeter_m"].as_f64().unwrap_or(per);
            rings_out.push(json!({
                "ring": ri,
                "z_m": ring.get("z_m").cloned().unwrap_or(Value::Null),
                "perimeter_m": per,
                "draft_final_perimeter_m": ring.get("final_perimeter_m").cloned().unwrap_or(Value::Null),
                "abs_diff_m": (per - draft_per).abs(),
            }));
        }
        let pverts: Vec<usize> = vert_panel
            .iter()
            .enumerate()
            .filter(|(_, pn)| **pn == pname)
            .map(|(i, _)| i)
            .collect();
        let mut dists: Vec<f64> = Vec::new();
        for &i in &pverts {
            let p = verts[i].map(|x| x as f64);
            let mut best = f64::INFINITY;
            for t in body.indices.as_chunks::<3>().0 {
                let tri = [
                    body.positions[t[0] as usize],
                    body.positions[t[1] as usize],
                    body.positions[t[2] as usize],
                ];
                let d = point_triangle_distance(p, tri);
                if d < best {
                    best = d;
                }
            }
            dists.push(best);
        }
        panels_out.push(json!({
            "name": pname,
            "style": panel["style"].as_str().unwrap_or_default(),
            "rings": rings_out,
            "clearance": {
                "vertices": dists.len(),
                "mean_m": if dists.is_empty() { Value::Null } else { json!(dists.iter().sum::<f64>() / dists.len() as f64) },
                "min_m": if dists.is_empty() { Value::Null } else { json!(dists.iter().cloned().fold(f64::INFINITY, f64::min)) },
            },
        }));
    }
    let joint_count = skins[0]["joints"].as_array().map(|a| a.len()).unwrap_or(0);
    let measure = json!({
        "format": "garment-hand-measure/1",
        "draft_sha256": draft_sha,
        "panels": panels_out,
        "census": {
            "vertices": verts.len(),
            "triangles": faces.len(),
            "materials": styles,
            "joints": joint_count,
        },
    });
    if let Some(path) = &args.measure_out {
        std::fs::write(
            path,
            serde_json::to_string_pretty(&measure)
                .map_err(|e| field(format!("measure JSON: {e}")))?
                + "\n",
        )
        .map_err(|e| field(format!("write {path}: {e}")))?;
    }

    // ---- adjustment record (hash-bound to the draft) ----
    let record = json!({
        "format": "garment-adjustment-record/1",
        "draft_sha256": draft_sha,
        "draft_inputs_freeze": draft.get("inputs").cloned().unwrap_or(json!({})),
        "adjustments_sha256": adj_sha,
        "applied": applied,
        "output_glb": args.out,
        "tool": "crates/torogao-garment-build (garment-build loft)",
    });
    let rec_path = args
        .record_out
        .clone()
        .unwrap_or_else(|| format!("{}.adjustment-record.json", args.out));
    std::fs::write(
        &rec_path,
        serde_json::to_string_pretty(&record).map_err(|e| field(format!("record JSON: {e}")))?
            + "\n",
    )
    .map_err(|e| field(format!("write {rec_path}: {e}")))?;

    // ---- export (garment + the body's skeleton, verbatim) ----
    let mut sink = BinSink::new();
    let acc_pos = sink.accessor_vec3(&verts);
    let acc_nor = sink.accessor_vec3(&normals);
    let acc_joints = sink.accessor_vec4_u16(&out_joints);
    let acc_weights = sink.accessor_vec4_f32(&out_weights);
    let mut primitives: Vec<Value> = Vec::new();
    for (mi, _) in styles.iter().enumerate() {
        let idx: Vec<u32> = faces
            .iter()
            .filter(|f| f.3 == mi)
            .flat_map(|f| [f.0, f.1, f.2])
            .collect();
        if idx.is_empty() {
            continue;
        }
        let acc_idx = sink.accessor_indices(&idx);
        primitives.push(json!({
            "attributes": {
                "POSITION": acc_pos,
                "NORMAL": acc_nor,
                "JOINTS_0": acc_joints,
                "WEIGHTS_0": acc_weights,
            },
            "indices": acc_idx,
            "material": mi,
        }));
    }
    // Inverse bind matrices, copied from the body skin.
    let src_skin = &skins[0];
    let ibm_flat: Vec<f32> = match src_skin.get("inverseBindMatrices").and_then(Value::as_u64) {
        Some(acc) => body_doc
            .accessor_f32(acc as usize)
            .map_err(|e| field(format!("body inverseBindMatrices: {e}")))?,
        None => Vec::new(),
    };
    let ibm: Vec<[f32; 16]> = ibm_flat.as_chunks::<16>().0.to_vec();
    let acc_ibm = sink.accessor_mat4(&ibm);
    let buffer_views = sink.buffer_views().to_vec();
    let accessors = sink.accessors().to_vec();
    let bin = sink.bin().to_vec();

    // Skeleton nodes: every body node that is a joint or an
    // ancestor of a joint, verbatim, indices remapped.
    let joint_nodes: Vec<usize> = src_skin["joints"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_u64)
        .map(|j| j as usize)
        .collect();
    let all_nodes = body_doc.json["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut parent: HashMap<usize, usize> = HashMap::new();
    for (i, n) in all_nodes.iter().enumerate() {
        if let Some(children) = n.get("children").and_then(Value::as_array) {
            for c in children {
                if let Some(ci) = c.as_u64() {
                    parent.insert(ci as usize, i);
                }
            }
        }
    }
    let mut keep: Vec<bool> = vec![false; all_nodes.len()];
    for &j in &joint_nodes {
        let mut cur = Some(j);
        while let Some(ci) = cur {
            keep[ci] = true;
            cur = parent.get(&ci).copied();
        }
    }
    let mut remap: HashMap<usize, usize> = HashMap::new();
    let mut nodes_out: Vec<Value> = Vec::new();
    for (i, n) in all_nodes.iter().enumerate() {
        if !keep[i] {
            continue;
        }
        remap.insert(i, nodes_out.len());
        let mut m = n.as_object().cloned().unwrap_or_default();
        m.remove("mesh");
        m.remove("skin");
        if let Some(children) = n.get("children").and_then(Value::as_array) {
            let kept_children: Vec<Value> = children
                .iter()
                .filter_map(Value::as_u64)
                .filter(|c| keep[*c as usize])
                .map(|c| json!(remap[&(c as usize)]))
                .collect();
            if kept_children.is_empty() {
                m.remove("children");
            } else {
                m.insert("children".into(), Value::Array(kept_children));
            }
        }
        nodes_out.push(Value::Object(m));
    }
    let garment_node = nodes_out.len();
    nodes_out.push(json!({
        "name": draft.get("id").and_then(Value::as_str).unwrap_or("garment"),
        "mesh": 0,
        "skin": 0,
    }));
    let mut scene_roots: Vec<Value> = remap
        .iter()
        .filter(|(old, _)| !parent.contains_key(old) || !keep[parent[old]])
        .map(|(_, new)| json!(new))
        .collect::<Vec<_>>();
    // Deterministic root order: by new index.
    let mut root_idx: Vec<usize> = scene_roots
        .iter()
        .filter_map(|v| v.as_u64().map(|x| x as usize))
        .collect();
    root_idx.sort_unstable();
    scene_roots = root_idx.iter().map(|i| json!(i)).collect();
    scene_roots.push(json!(garment_node));
    let mut skin_obj = Map::new();
    skin_obj.insert(
        "joints".into(),
        Value::Array(joint_nodes.iter().map(|j| json!(remap[j])).collect()),
    );
    skin_obj.insert("inverseBindMatrices".into(), json!(acc_ibm));
    if let Some(skel) = src_skin.get("skeleton").and_then(Value::as_u64) {
        if let Some(&mapped) = remap.get(&(skel as usize)) {
            skin_obj.insert("skeleton".into(), json!(mapped));
        }
    }
    if let Some(name) = src_skin.get("name") {
        skin_obj.insert("name".into(), name.clone());
    }
    let materials_json: Vec<Value> = styles
        .iter()
        .map(|style| {
            json!({
                "name": style,
                "doubleSided": true,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.8, 0.8, 0.8, 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.5,
                },
            })
        })
        .collect();
    let doc = json!({
        "asset": {"version": "2.0", "generator": "torogao-garment-build loft"},
        "scene": 0,
        "scenes": [{"name": "Scene", "nodes": scene_roots}],
        "nodes": nodes_out,
        "meshes": [{"name": draft.get("id").and_then(Value::as_str).unwrap_or("garment"), "primitives": primitives}],
        "materials": materials_json,
        "skins": [Value::Object(skin_obj)],
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": bin.len()}],
    });
    let glb = GlbDocument { json: doc, bin }.to_bytes();
    std::fs::write(&args.out, &glb).map_err(|e| field(format!("write {}: {e}", args.out)))?;
    Ok(format!(
        "GARMENT_LOFT_OK {}",
        serde_json::to_string(&measure["census"]).unwrap_or_default()
    ))
}
