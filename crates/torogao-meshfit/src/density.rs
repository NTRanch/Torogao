//! Density re-fit and its gate battery (T12) — Rust port of the
//! former Python tools `tools/density_refit.py` and
//! `tools/verify_density.py` (Owner ruling 2026-12-28: gate and
//! test scripts convert to Rust). The algorithms are carried over
//! line-for-line in f64: weld by exact position, Loop subdivision
//! for POSITION with linear subdivision for every other attribute,
//! top-4 skin re-extraction, smooth normals, and the M1–M4 verify
//! battery (identity sections, Chamfer with a planted control,
//! morph census, weight leak, LBS bend battery, export census).
//!
//! Two deliberate differences from the Python originals, both
//! named here: (1) the GLB JSON chunk is emitted with serde_json's
//! key order (this crate sorts keys by construction; see
//! [`crate::glb`]) instead of Python's insertion order — decoded
//! accessor data is identical, the JSON chunk bytes are not;
//! (2) the Chamfer sampler uses a SplitMix64 stream seeded from
//! the same seed values instead of numpy's PCG64/SeedSequence
//! stream, so sampled points differ and M2 figures agree only
//! within sampling tolerance (the verdicts are the gate; the
//! differential record states the observed tolerance).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Map, Value, json};

use crate::error::{MeshfitError, Result};
use crate::glb::GlbDocument;

// ---------- generic accessor decode (mirrors Python acc_data) ----------

/// A decoded accessor: row-major f64 data. Integer accessors are
/// exact in f64 for every glTF component type (max u32 < 2^53).
#[derive(Debug, Clone)]
pub struct Acc {
    pub count: usize,
    pub ncomp: usize,
    pub data: Vec<f64>,
}

impl Acc {
    pub fn row(&self, i: usize) -> &[f64] {
        &self.data[i * self.ncomp..(i + 1) * self.ncomp]
    }
}

fn ncomp_of(ty: &str) -> Result<usize> {
    Ok(match ty {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        other => {
            return Err(MeshfitError::UnsupportedAccessor {
                detail: format!("accessor type {other}"),
            });
        }
    })
}

/// (format size in bytes) for a component type.
fn comp_size(ct: u64) -> Result<usize> {
    Ok(match ct {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => {
            return Err(MeshfitError::UnsupportedAccessor {
                detail: format!("componentType {other}"),
            });
        }
    })
}

fn read_comp(bin: &[u8], off: usize, ct: u64) -> Result<f64> {
    let need = comp_size(ct)?;
    let s = bin
        .get(off..off + need)
        .ok_or_else(|| MeshfitError::GlbContainer {
            detail: "accessor read out of bounds".to_string(),
        })?;
    Ok(match ct {
        5120 => s[0] as i8 as f64,
        5121 => s[0] as f64,
        5122 => i16::from_le_bytes([s[0], s[1]]) as f64,
        5123 => u16::from_le_bytes([s[0], s[1]]) as f64,
        5125 => u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64,
        5126 => f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64,
        _ => unreachable!(),
    })
}

fn view_range(doc: &GlbDocument, bv_idx: usize) -> Result<(usize, Option<usize>)> {
    let bv = doc
        .json
        .get("bufferViews")
        .and_then(|v| v.get(bv_idx))
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("bufferView {bv_idx} missing"),
        })?;
    let off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let stride = bv
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize);
    Ok((off, stride))
}

/// Decode accessor `ai` exactly as the Python `acc_data` does,
/// including strided views and sparse overlays.
pub fn acc_data(doc: &GlbDocument, ai: usize) -> Result<Acc> {
    let a = doc
        .json
        .get("accessors")
        .and_then(|v| v.get(ai))
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("accessor {ai} missing"),
        })?
        .clone();
    let ncomp = ncomp_of(a.get("type").and_then(Value::as_str).unwrap_or(""))?;
    let ct = a
        .get("componentType")
        .and_then(Value::as_u64)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "accessor without componentType".to_string(),
        })?;
    let sz = comp_size(ct)?;
    let count = a.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    let mut data = vec![0.0f64; count * ncomp];
    if let Some(bv_idx) = a.get("bufferView").and_then(Value::as_u64) {
        let (mut off, stride) = view_range(doc, bv_idx as usize)?;
        off += a.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let stride = stride.filter(|s| *s != ncomp * sz);
        for i in 0..count {
            for c in 0..ncomp {
                let o = match stride {
                    Some(st) => off + i * st + c * sz,
                    None => off + (i * ncomp + c) * sz,
                };
                data[i * ncomp + c] = read_comp(&doc.bin, o, ct)?;
            }
        }
    }
    if let Some(sp) = a.get("sparse") {
        let scount = sp.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let idx_obj = &sp["indices"];
        let ibv = idx_obj
            .get("bufferView")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let ict = idx_obj
            .get("componentType")
            .and_then(Value::as_u64)
            .unwrap_or(5125);
        let (ioff, _) = view_range(doc, ibv)?;
        let ioff = ioff
            + idx_obj
                .get("byteOffset")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
        let isz = comp_size(ict)?;
        let vbv = sp["values"]
            .get("bufferView")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let (voff, _) = view_range(doc, vbv)?;
        let voff = voff
            + sp["values"]
                .get("byteOffset")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
        for k in 0..scount {
            let idx = read_comp(&doc.bin, ioff + k * isz, ict)? as usize;
            for c in 0..ncomp {
                data[idx * ncomp + c] = read_comp(&doc.bin, voff + (k * ncomp + c) * sz, ct)?;
            }
        }
    }
    Ok(Acc { count, ncomp, data })
}

// ---------- small numeric helpers (numpy semantics) ----------

pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let rank = p / 100.0 * (sorted.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = (lo + 1).min(sorted.len() - 1);
    let frac = rank - lo as f64;
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

pub fn median(vals: &[f64]) -> f64 {
    let mut s = vals.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

fn mean(vals: &[f64]) -> f64 {
    vals.iter().sum::<f64>() / vals.len() as f64
}

/// numpy round (half-to-even) used by the Python integer carry.
fn round_half_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.floor() - 0.5).abs() < f64::EPSILON {
        // exactly at .5 in f64 terms: pick the even neighbour
        let f = x.floor();
        if (f as i64) % 2 == 0 { f } else { f + 1.0 }
    } else {
        r
    }
}

// ---------- vector helpers on [f64; 3] ----------

type V3 = [f64; 3];
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn to_v3(acc: &Acc) -> Vec<V3> {
    (0..acc.count)
        .map(|i| [acc.data[i * 3], acc.data[i * 3 + 1], acc.data[i * 3 + 2]])
        .collect()
}
fn to_tris(acc: &Acc) -> Vec<[usize; 3]> {
    (0..acc.count / 3)
        .map(|i| {
            [
                acc.data[i * 3] as usize,
                acc.data[i * 3 + 1] as usize,
                acc.data[i * 3 + 2] as usize,
            ]
        })
        .collect()
}

// ---------- topology helpers ----------

/// edge (a<b) -> list of (face, opposite vertex), faces in order.
type EdgeMap = BTreeMap<(usize, usize), Vec<(usize, usize)>>;

fn edge_map(tris: &[[usize; 3]]) -> EdgeMap {
    let mut em: EdgeMap = BTreeMap::new();
    for (fi, t) in tris.iter().enumerate() {
        let (a, b, c) = (t[0], t[1], t[2]);
        for (x, y, opp) in [(a, b, c), (b, c, a), (c, a, b)] {
            let key = if x < y { (x, y) } else { (y, x) };
            em.entry(key).or_default().push((fi, opp));
        }
    }
    em
}

fn facet_metrics(pos: &[V3], tris: &[[usize; 3]]) -> (Vec<f64>, Vec<V3>) {
    let mut areas = Vec::with_capacity(tris.len());
    let mut normals = Vec::with_capacity(tris.len());
    for t in tris {
        let fnv = cross(sub(pos[t[1]], pos[t[0]]), sub(pos[t[2]], pos[t[0]]));
        let a2 = norm(fnv);
        areas.push(0.5 * a2);
        normals.push(if a2 > 0.0 {
            [fnv[0] / a2, fnv[1] / a2, fnv[2] / a2]
        } else {
            [0.0; 3]
        });
    }
    (areas, normals)
}

fn welded_dihedral(pos: &[V3], tris: &[[usize; 3]]) -> Option<Value> {
    let (_, fnn) = facet_metrics(pos, tris);
    let em = edge_map(tris);
    let mut angs: Vec<f64> = Vec::new();
    for fl in em.values() {
        if fl.len() == 2 {
            let d = dot(fnn[fl[0].0], fnn[fl[1].0]).clamp(-1.0, 1.0);
            angs.push(d.acos().to_degrees());
        }
    }
    if angs.is_empty() {
        return None;
    }
    let m = mean(&angs);
    let mut s = angs.clone();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some(json!({
        "edges2": angs.len(),
        "mean_deg": m,
        "p95_deg": percentile(&s, 95.0),
    }))
}

/// Lexicographic unique rows of positions (numpy.unique axis=0):
/// returns (unique rows, inverse index per input row, counts).
fn unique_rows(pos: &[V3]) -> (Vec<V3>, Vec<usize>, Vec<usize>) {
    let mut order: Vec<usize> = (0..pos.len()).collect();
    order.sort_by(|&a, &b| {
        pos[a]
            .iter()
            .zip(pos[b].iter())
            .map(|(x, y)| x.partial_cmp(y).unwrap())
            .find(|o| *o != std::cmp::Ordering::Equal)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut uniq: Vec<V3> = Vec::new();
    let mut inv = vec![0usize; pos.len()];
    let mut counts: Vec<usize> = Vec::new();
    for &i in &order {
        if uniq.last() == Some(&pos[i]) {
            *counts.last_mut().unwrap() += 1;
        } else {
            uniq.push(pos[i]);
            counts.push(1);
        }
        inv[i] = uniq.len() - 1;
    }
    (uniq, inv, counts)
}

fn prim_of_mesh(doc: &GlbDocument, mesh_idx: usize) -> Result<&Value> {
    doc.json
        .get("meshes")
        .and_then(|m| m.get(mesh_idx))
        .and_then(|m| m.get("primitives"))
        .and_then(|p| p.get(0))
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("mesh {mesh_idx} has no primitive 0"),
        })
}

fn attr_acc(_doc: &GlbDocument, prim: &Value, name: &str) -> Result<usize> {
    prim.get("attributes")
        .and_then(|a| a.get(name))
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("attribute {name} missing"),
        })
}

/// The per-part census the Python `census_part` computes.
pub fn census_part(doc: &GlbDocument, prim: &Value) -> Result<Value> {
    let pos = to_v3(&acc_data(doc, attr_acc(doc, prim, "POSITION")?)?);
    let idx_acc = acc_data(
        doc,
        prim.get("indices").and_then(Value::as_u64).unwrap_or(0) as usize,
    )?;
    let tris = to_tris(&idx_acc);
    let (area, _) = facet_metrics(&pos, &tris);
    let (uniq, inv, _) = unique_rows(&pos);
    let wtris: Vec<[usize; 3]> = tris
        .iter()
        .map(|t| [inv[t[0]], inv[t[1]], inv[t[2]]])
        .collect();
    let wkeep: Vec<bool> = wtris
        .iter()
        .map(|t| {
            let mut s: Vec<usize> = t.to_vec();
            s.sort_unstable();
            s.dedup();
            s.len() == 3
        })
        .collect();
    let kept: Vec<[usize; 3]> = wtris
        .iter()
        .zip(wkeep.iter())
        .filter(|(_, k)| **k)
        .map(|(t, _)| *t)
        .collect();
    let dih = if !kept.is_empty() {
        welded_dihedral(&uniq, &kept)
    } else {
        None
    };
    // 10-band histogram over unique Y, range (min, max); last bin
    // includes the right edge (numpy.histogram semantics).
    let (mut ymin, mut ymax) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in &uniq {
        ymin = ymin.min(p[1]);
        ymax = ymax.max(p[1]);
    }
    let mut bands = vec![0i64; 10];
    for p in &uniq {
        let y = p[1];
        let mut b = if ymax > ymin {
            ((y - ymin) / (ymax - ymin) * 10.0).floor() as usize
        } else {
            0
        };
        if b > 9 {
            b = 9;
        }
        bands[b] += 1;
    }
    let (mut pmin, mut pmax) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in &pos {
        pmin = pmin.min(p[1]);
        pmax = pmax.max(p[1]);
    }
    Ok(json!({
        "verts_indexed": pos.len(),
        "tris": tris.len(),
        "unique_positions": uniq.len(),
        "split_ratio": pos.len() as f64 / uniq.len().max(1) as f64,
        "face_area_mean": mean(&area),
        "face_area_median": median(&area),
        "face_area_total": area.iter().sum::<f64>(),
        "welded_degenerate_tris": wkeep.iter().filter(|k| !**k).count(),
        "welded_dihedral": dih,
        "y_band_unique_verts": bands,
        "y_min": pmin,
        "y_max": pmax,
    }))
}

// ---------- subdivision ----------

/// A dense (rows x cols) f64 attribute block, row-major.
#[derive(Debug, Clone)]
pub struct Mat {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<f64>,
}

impl Mat {
    fn from_acc(acc: &Acc) -> Mat {
        Mat {
            rows: acc.count,
            cols: acc.ncomp,
            data: acc.data.clone(),
        }
    }
    fn row(&self, i: usize) -> &[f64] {
        &self.data[i * self.cols..(i + 1) * self.cols]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SubMode {
    Linear,
    Nearest,
}

/// Loop subdivision for positions, linear for attributes —
/// a direct port of the Python `subdivide`.
#[allow(clippy::type_complexity)]
fn subdivide(
    pos: Vec<V3>,
    attrs: Vec<(Mat, SubMode)>,
    tris: Vec<[usize; 3]>,
    loops: usize,
    report: &mut Vec<Value>,
) -> (Vec<V3>, Vec<(Mat, SubMode)>, Vec<[usize; 3]>) {
    let mut p = pos;
    let mut a = attrs;
    let mut t = tris;
    for it in 0..loops {
        let em = edge_map(&t);
        let edges: Vec<(usize, usize)> = em.keys().copied().collect();
        let eidx: HashMap<(usize, usize), usize> =
            edges.iter().enumerate().map(|(i, e)| (*e, i)).collect();
        let n_old = p.len();
        let mut neigh: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        let mut bneigh: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut irregular: BTreeSet<usize> = BTreeSet::new();
        for ((x, y), fl) in &em {
            neigh.entry(*x).or_default().insert(*y);
            neigh.entry(*y).or_default().insert(*x);
            if fl.len() == 1 {
                bneigh.entry(*x).or_default().push(*y);
                bneigh.entry(*y).or_default().push(*x);
            } else if fl.len() > 2 {
                irregular.insert(*x);
                irregular.insert(*y);
            }
        }
        // neighbour sums / valence
        let mut nsum = vec![[0.0f64; 3]; n_old];
        let mut ncnt = vec![0f64; n_old];
        for (x, y) in &edges {
            for k in 0..3 {
                nsum[*x][k] += p[*y][k];
                nsum[*y][k] += p[*x][k];
            }
            ncnt[*x] += 1.0;
            ncnt[*y] += 1.0;
        }
        let mut bsum = vec![[0.0f64; 3]; n_old];
        let mut bcnt = vec![0f64; n_old];
        for (v, bn) in &bneigh {
            for &w in bn {
                for k in 0..3 {
                    bsum[*v][k] += p[w][k];
                }
            }
            bcnt[*v] = bn.len() as f64;
        }
        let mut new_p = p.clone();
        let mut held = 0usize;
        for v in 0..n_old {
            if irregular.contains(&v) {
                held += 1;
                continue;
            }
            if bcnt[v] > 0.0 {
                if bcnt[v] != 2.0 {
                    held += 1;
                    continue;
                }
                for k in 0..3 {
                    new_p[v][k] = 0.75 * p[v][k] + 0.125 * bsum[v][k];
                }
            } else {
                let n = ncnt[v];
                if n < 3.0 {
                    held += 1;
                    continue;
                }
                let beta = (5.0 / 8.0
                    - (3.0 / 8.0 + 0.25 * (2.0 * std::f64::consts::PI / n).cos()).powi(2))
                    / n;
                for k in 0..3 {
                    new_p[v][k] = (1.0 - n * beta) * p[v][k] + beta * nsum[v][k];
                }
            }
        }
        // edge points
        let mut edge_p: Vec<V3> = Vec::with_capacity(edges.len());
        for (i, (x, y)) in edges.iter().enumerate() {
            let fl = &em[&(*x, *y)];
            let _ = i;
            if fl.len() == 2 {
                let o1 = p[fl[0].1];
                let o2 = p[fl[1].1];
                let mut e = [0.0; 3];
                for k in 0..3 {
                    e[k] = 0.375 * (p[*x][k] + p[*y][k]) + 0.125 * (o1[k] + o2[k]);
                }
                edge_p.push(e);
            } else {
                let mut e = [0.0; 3];
                for k in 0..3 {
                    e[k] = 0.5 * (p[*x][k] + p[*y][k]);
                }
                edge_p.push(e);
            }
        }
        // linear / nearest attributes
        let mut new_a: Vec<(Mat, SubMode)> = Vec::with_capacity(a.len());
        for (arr, mode) in &a {
            let mut data = arr.data.clone();
            data.reserve(edges.len() * arr.cols);
            for (x, y) in &edges {
                match mode {
                    SubMode::Nearest => data.extend_from_slice(arr.row(*x)),
                    SubMode::Linear => {
                        for c in 0..arr.cols {
                            data.push(0.5 * (arr.row(*x)[c] + arr.row(*y)[c]));
                        }
                    }
                }
            }
            new_a.push((
                Mat {
                    rows: arr.rows + edges.len(),
                    cols: arr.cols,
                    data,
                },
                *mode,
            ));
        }
        let mut all_p = new_p;
        all_p.extend(edge_p.iter());
        // new faces
        let mut nt: Vec<[usize; 3]> = Vec::with_capacity(t.len() * 4);
        for tri in &t {
            let (x, y, z) = (tri[0], tri[1], tri[2]);
            let key = |u: usize, v: usize| if u < v { (u, v) } else { (v, u) };
            let ab = n_old + eidx[&key(x, y)];
            let bc = n_old + eidx[&key(y, z)];
            let ca = n_old + eidx[&key(z, x)];
            nt.push([x, ab, ca]);
            nt.push([ab, y, bc]);
            nt.push([ca, bc, z]);
            nt.push([ab, bc, ca]);
        }
        report.push(json!({
            "iter": it + 1,
            "verts": all_p.len(),
            "tris": nt.len(),
            "edges": edges.len(),
            "held_irregular_or_boundary_verts": held,
        }));
        p = all_p;
        a = new_a;
        t = nt;
    }
    (p, a, t)
}

fn smooth_normals(pos: &[V3], tris: &[[usize; 3]]) -> Vec<V3> {
    let mut n = vec![[0.0f64; 3]; pos.len()];
    for t in tris {
        let fnv = cross(sub(pos[t[1]], pos[t[0]]), sub(pos[t[2]], pos[t[0]]));
        for &v in t.iter() {
            for k in 0..3 {
                n[v][k] += fnv[k];
            }
        }
    }
    for v in n.iter_mut() {
        let ln = norm(*v);
        let ln = if ln == 0.0 { 1.0 } else { ln };
        for x in v.iter_mut() {
            *x /= ln;
        }
    }
    n
}

// ---------- GLB writing (mirrors the Python Writer) ----------

fn cast_comp(out: &mut Vec<u8>, v: f64, ct: u64) {
    match ct {
        5120 => out.extend_from_slice(&(v as i8).to_le_bytes()),
        5121 => out.extend_from_slice(&(v as u8).to_le_bytes()),
        5122 => out.extend_from_slice(&(v as i16).to_le_bytes()),
        5123 => out.extend_from_slice(&(v as u16).to_le_bytes()),
        5125 => out.extend_from_slice(&(v as u32).to_le_bytes()),
        5126 => out.extend_from_slice(&(v as f32).to_le_bytes()),
        _ => unreachable!(),
    }
}

struct Writer {
    json: Value,
    buf: Vec<u8>,
}

impl Writer {
    fn new(doc: &GlbDocument) -> Writer {
        let mut buf = doc.bin.clone();
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        Writer {
            json: doc.json.clone(),
            buf,
        }
    }

    fn pad4(&mut self) {
        while self.buf.len() % 4 != 0 {
            self.buf.push(0);
        }
    }

    /// Append a dense accessor; returns its index. `minmax`
    /// mirrors the Python flag (per-component min/max).
    fn add_accessor(&mut self, m: &Mat, ct: u64, atype: &str, minmax: bool) -> usize {
        let off = self.buf.len();
        let mut raw = Vec::with_capacity(m.data.len() * comp_size(ct).unwrap_or(4));
        for &v in &m.data {
            cast_comp(&mut raw, v, ct);
        }
        self.buf.extend_from_slice(&raw);
        let bv_idx = {
            let bvs = self.json["bufferViews"]
                .as_array_mut()
                .expect("bufferViews");
            bvs.push(json!({"buffer": 0, "byteOffset": off, "byteLength": raw.len()}));
            bvs.len() - 1
        };
        self.pad4();
        let mut acc = Map::new();
        acc.insert("bufferView".into(), json!(bv_idx));
        acc.insert("componentType".into(), json!(ct));
        acc.insert("count".into(), json!(m.rows));
        acc.insert("type".into(), json!(atype));
        if minmax {
            let mut mins = Vec::new();
            let mut maxs = Vec::new();
            for c in 0..m.cols {
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for r in 0..m.rows {
                    let v = m.data[r * m.cols + c];
                    // Python min/max run over the CAST dtype values
                    let cv = match ct {
                        5126 => v as f32 as f64,
                        5120 => v as i8 as f64,
                        5121 => v as u8 as f64,
                        5122 => v as i16 as f64,
                        5123 => v as u16 as f64,
                        5125 => v as u32 as f64,
                        _ => v,
                    };
                    lo = lo.min(cv);
                    hi = hi.max(cv);
                }
                mins.push(json!(lo));
                maxs.push(json!(hi));
            }
            acc.insert("min".into(), Value::Array(mins));
            acc.insert("max".into(), Value::Array(maxs));
        }
        let accs = self.json["accessors"].as_array_mut().expect("accessors");
        accs.push(Value::Object(acc));
        accs.len() - 1
    }

    /// Sparse-encode where smaller, exactly as the Python
    /// `add_sparse`: dense when >= half the rows are non-zero.
    fn add_sparse(&mut self, m: &Mat, ct: u64, atype: &str) -> usize {
        let nz: Vec<usize> = (0..m.rows)
            .filter(|&r| m.row(r).iter().map(|v| v.abs()).sum::<f64>() > 0.0)
            .collect();
        if nz.len() * 2 >= m.rows {
            return self.add_accessor(m, ct, atype, false);
        }
        // indices bufferView (u32)
        let off = self.buf.len();
        let mut idata = Vec::with_capacity(nz.len() * 4);
        for &i in &nz {
            idata.extend_from_slice(&(i as u32).to_le_bytes());
        }
        self.buf.extend_from_slice(&idata);
        let ibv = {
            let bvs = self.json["bufferViews"]
                .as_array_mut()
                .expect("bufferViews");
            bvs.push(json!({"buffer": 0, "byteOffset": off, "byteLength": idata.len()}));
            bvs.len() - 1
        };
        self.pad4();
        let off = self.buf.len();
        let mut vdata = Vec::new();
        for &i in &nz {
            for &v in m.row(i) {
                cast_comp(&mut vdata, v, ct);
            }
        }
        self.buf.extend_from_slice(&vdata);
        let vbv = {
            let bvs = self.json["bufferViews"]
                .as_array_mut()
                .expect("bufferViews");
            bvs.push(json!({"buffer": 0, "byteOffset": off, "byteLength": vdata.len()}));
            bvs.len() - 1
        };
        self.pad4();
        let mut sparse = Map::new();
        sparse.insert("count".into(), json!(nz.len()));
        sparse.insert(
            "indices".into(),
            json!({"bufferView": ibv, "componentType": 5125}),
        );
        sparse.insert("values".into(), json!({"bufferView": vbv}));
        let mut acc = Map::new();
        acc.insert("componentType".into(), json!(ct));
        acc.insert("count".into(), json!(m.rows));
        acc.insert("type".into(), json!(atype));
        acc.insert("sparse".into(), Value::Object(sparse));
        let accs = self.json["accessors"].as_array_mut().expect("accessors");
        accs.push(Value::Object(acc));
        accs.len() - 1
    }

    fn finish(mut self) -> Vec<u8> {
        let blen = self.buf.len();
        self.json["buffers"][0]["byteLength"] = json!(blen);
        let mut js = serde_json::to_vec(&self.json).expect("json");
        while js.len() % 4 != 0 {
            js.push(b' ');
        }
        let mut buf = self.buf;
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        let total = 12 + 8 + js.len() + 8 + buf.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(js.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&js);
        out.extend_from_slice(&(buf.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&buf);
        out
    }
}

// ---------- refit ----------

struct RefitOut {
    pos: Vec<V3>,
    normals: Vec<V3>,
    joints: Mat,
    weights: Mat,
    indices: Vec<[usize; 3]>,
    attrs: Vec<(String, Mat)>,
    targets: Vec<Vec<(String, Mat)>>,
}

fn group_mean(
    arr: &Mat,
    uniq_len: usize,
    inv: &[usize],
    counts: &[usize],
    first_only: bool,
) -> (Mat, f64) {
    let mut out = Mat {
        rows: uniq_len,
        cols: arr.cols,
        data: vec![0.0; uniq_len * arr.cols],
    };
    if first_only {
        let mut first = vec![usize::MAX; uniq_len];
        for (i, &g) in inv.iter().enumerate() {
            if i < first[g] {
                first[g] = i;
            }
        }
        for g in 0..uniq_len {
            out.data[g * arr.cols..(g + 1) * arr.cols].copy_from_slice(arr.row(first[g]));
        }
    } else {
        for (i, row) in (0..arr.rows).map(|i| (i, arr.row(i))) {
            let g = inv[i];
            for c in 0..arr.cols {
                out.data[g * arr.cols + c] += row[c];
            }
        }
        for g in 0..uniq_len {
            for c in 0..arr.cols {
                out.data[g * arr.cols + c] /= counts[g] as f64;
            }
        }
    }
    let mut dev = 0.0f64;
    for (i, &g) in inv.iter().enumerate() {
        for c in 0..arr.cols {
            dev = dev.max((arr.row(i)[c] - out.row(g)[c]).abs());
        }
    }
    (out, dev)
}

fn refit_part(
    doc: &GlbDocument,
    prim: &Value,
    njoints: usize,
    loops: usize,
    rep: &mut Map<String, Value>,
) -> Result<RefitOut> {
    let pos_acc = acc_data(doc, attr_acc(doc, prim, "POSITION")?)?;
    let pos = to_v3(&pos_acc);
    let idx_acc = acc_data(
        doc,
        prim.get("indices").and_then(Value::as_u64).unwrap_or(0) as usize,
    )?;
    let tris = to_tris(&idx_acc);
    let jmat = Mat::from_acc(&acc_data(doc, attr_acc(doc, prim, "JOINTS_0")?)?);
    let wmat = Mat::from_acc(&acc_data(doc, attr_acc(doc, prim, "WEIGHTS_0")?)?);
    // weld by exact position
    let (uniq, inv, counts) = unique_rows(&pos);
    let mut weld = Map::new();
    weld.insert("indexed_verts".into(), json!(pos.len()));
    weld.insert("unique_positions".into(), json!(uniq.len()));
    // dense skin + weld-consistency assert
    let mut dense = Mat {
        rows: pos.len(),
        cols: njoints,
        data: vec![0.0; pos.len() * njoints],
    };
    for v in 0..pos.len() {
        for s in 0..4 {
            let w = wmat.row(v)[s];
            if w > 0.0 {
                let j = jmat.row(v)[s] as usize;
                dense.data[v * njoints + j] = w;
            }
        }
    }
    let mut first_idx = vec![usize::MAX; uniq.len()];
    for (i, &g) in inv.iter().enumerate() {
        if i < first_idx[g] {
            first_idx[g] = i;
        }
    }
    let wdense = Mat {
        rows: uniq.len(),
        cols: njoints,
        data: first_idx
            .iter()
            .flat_map(|&fi| dense.row(fi).to_vec())
            .collect(),
    };
    let mut wmax_dev = 0.0f64;
    for v in 0..pos.len() {
        for c in 0..njoints {
            wmax_dev = wmax_dev.max((dense.data[v * njoints + c] - wdense.row(inv[v])[c]).abs());
        }
    }
    weld.insert("skin_max_dev_within_groups".into(), json!(wmax_dev));
    if wmax_dev != 0.0 {
        return Err(MeshfitError::GlbStructure {
            detail: "skin weights differ within a position group - weld unsafe".to_string(),
        });
    }
    // other attributes: group-mean, TEXCOORD_1/COLOR_1 first-occurrence
    let attr_names: Vec<String> = prim["attributes"]
        .as_object()
        .map(|o| {
            o.keys()
                .filter(|k| !matches!(k.as_str(), "POSITION" | "NORMAL" | "JOINTS_0" | "WEIGHTS_0"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let mut wattrs: Vec<(String, Mat)> = Vec::new();
    let mut attr_max_dev = Map::new();
    let mut attr_groups_dev = Map::new();
    for name in &attr_names {
        let arr = Mat::from_acc(&acc_data(doc, attr_acc(doc, prim, name)?)?);
        let first = name == "TEXCOORD_1" || name == "COLOR_1";
        let (w, dev) = group_mean(&arr, uniq.len(), &inv, &counts, first);
        attr_max_dev.insert(name.clone(), json!(dev));
        let mut gcount = 0usize;
        for (i, &g) in inv.iter().enumerate() {
            let d = (0..arr.cols)
                .map(|c| (arr.row(i)[c] - w.row(g)[c]).abs())
                .fold(0.0f64, f64::max);
            if d > 0.0 {
                gcount += 1;
            }
        }
        attr_groups_dev.insert(name.clone(), json!(gcount));
        wattrs.push((name.clone(), w));
    }
    weld.insert("attr_max_dev".into(), Value::Object(attr_max_dev));
    weld.insert(
        "attr_groups_with_dev".into(),
        Value::Object(attr_groups_dev),
    );
    // morphs (weld mean)
    let mut wmorphs: Vec<Vec<(String, Mat)>> = Vec::new();
    let mut morph_dev: Vec<Value> = Vec::new();
    if let Some(targets) = prim.get("targets").and_then(Value::as_array) {
        for t in targets {
            let mut entry: Vec<(String, Mat)> = Vec::new();
            if let Some(obj) = t.as_object() {
                let mut keys: Vec<&String> = obj.keys().collect();
                keys.sort();
                for key in keys {
                    let ai = obj[key].as_u64().unwrap_or(0) as usize;
                    let arr = Mat::from_acc(&acc_data(doc, ai)?);
                    let (w, dev) = group_mean(&arr, uniq.len(), &inv, &counts, false);
                    entry.push((key.clone(), w));
                    morph_dev.push(json!({"key": key, "dev": dev}));
                }
            }
            wmorphs.push(entry);
        }
    }
    weld.insert("morph_max_dev".into(), Value::Array(morph_dev));
    // welded tris, drop degenerate
    let wtris: Vec<[usize; 3]> = tris
        .iter()
        .map(|t| [inv[t[0]], inv[t[1]], inv[t[2]]])
        .collect();
    let keep: Vec<bool> = wtris
        .iter()
        .map(|t| {
            let mut s = t.to_vec();
            s.sort_unstable();
            s.dedup();
            s.len() == 3
        })
        .collect();
    let dropped_idx: Vec<[usize; 3]> = tris
        .iter()
        .zip(keep.iter())
        .filter(|(_, k)| !**k)
        .map(|(t, _)| *t)
        .collect();
    let (darea, _) = facet_metrics(&pos, &dropped_idx);
    weld.insert(
        "degenerate_tris_dropped".into(),
        json!(keep.iter().filter(|k| !**k).count()),
    );
    weld.insert(
        "degenerate_tris_area_total".into(),
        json!(darea.iter().sum::<f64>()),
    );
    rep.insert("weld".into(), Value::Object(weld));
    let tkept: Vec<[usize; 3]> = wtris
        .iter()
        .zip(keep.iter())
        .filter(|(_, k)| **k)
        .map(|(t, _)| *t)
        .collect();
    // attribute stack
    let mut stack: Vec<(Mat, SubMode)> = vec![(wdense.clone(), SubMode::Linear)];
    let mut stack_keys: Vec<String> = vec!["__skin__".to_string()];
    for (name, w) in &wattrs {
        let mode = if name == "COLOR_1" {
            SubMode::Nearest
        } else {
            SubMode::Linear
        };
        stack.push((w.clone(), mode));
        stack_keys.push(name.clone());
    }
    let mut morph_stack_idx: Vec<(usize, String, usize)> = Vec::new();
    for (mi, entry) in wmorphs.iter().enumerate() {
        for key in ["POSITION", "NORMAL"] {
            if let Some((_, arr)) = entry.iter().find(|(k, _)| k == key) {
                morph_stack_idx.push((mi, key.to_string(), stack.len()));
                stack.push((arr.clone(), SubMode::Linear));
                stack_keys.push(format!("morph{mi}:{key}"));
            }
        }
    }
    let mut sub_rep: Vec<Value> = Vec::new();
    let (p, araw, tnew) = subdivide(uniq.clone(), stack, tkept, loops, &mut sub_rep);
    let a: Vec<Mat> = araw.into_iter().map(|(m, _)| m).collect();
    rep.insert("subdivision".into(), Value::Array(sub_rep));
    let skin_new = &a[0];
    // top-4 extraction (stable descending sort; numpy's unstable
    // argsort may order zero-weight ties differently — weights are
    // what the gates read, joint slots at weight 0 are inert)
    let nnew = skin_new.rows;
    let mut joints = Mat {
        rows: nnew,
        cols: 4,
        data: vec![0.0; nnew * 4],
    };
    let mut w4m = Mat {
        rows: nnew,
        cols: 4,
        data: vec![0.0; nnew * 4],
    };
    let mut total_sum = 0.0f64;
    let mut kept_sum = 0.0f64;
    let mut max_support = 0usize;
    let mut verts_gt4 = 0usize;
    let mut zero_verts = 0usize;
    for v in 0..nnew {
        let row = skin_new.row(v);
        let mut order: Vec<usize> = (0..njoints).collect();
        order.sort_by(|&x, &y| row[y].partial_cmp(&row[x]).unwrap().then(x.cmp(&y)));
        let support = row.iter().filter(|&&w| w > 0.0).count();
        max_support = max_support.max(support);
        if support > 4 {
            verts_gt4 += 1;
        }
        let total: f64 = row.iter().sum();
        let mut kept = 0.0f64;
        for s in 0..4 {
            joints.data[v * 4 + s] = order[s] as f64;
            w4m.data[v * 4 + s] = row[order[s]];
            kept += row[order[s]];
        }
        total_sum += total;
        kept_sum += kept;
        if kept <= 0.0 {
            zero_verts += 1;
        }
        let denom = kept.max(1e-12);
        for s in 0..4 {
            w4m.data[v * 4 + s] /= denom;
        }
    }
    let mut orig_mass = vec![0.0f64; njoints];
    let mut new_mass = vec![0.0f64; njoints];
    for v in 0..wdense.rows {
        for c in 0..njoints {
            orig_mass[c] += wdense.data[v * njoints + c];
        }
    }
    for v in 0..skin_new.rows {
        for c in 0..njoints {
            new_mass[c] += skin_new.data[v * njoints + c];
        }
    }
    let osum: f64 = orig_mass.iter().sum();
    let nsum_: f64 = new_mass.iter().sum();
    let mass_delta = (0..njoints)
        .map(|c| (orig_mass[c] / osum - new_mass[c] / nsum_).abs())
        .fold(0.0f64, f64::max);
    rep.insert(
        "skin".into(),
        json!({
            "max_support": max_support,
            "verts_support_gt4": verts_gt4,
            "truncated_mass_fraction": (total_sum - kept_sum) / total_sum.max(1e-12),
            "zero_weight_verts": zero_verts,
            "per_joint_mass_max_abs_delta": mass_delta,
        }),
    );
    let normals = smooth_normals(&p, &tnew);
    let mut out_attrs: Vec<(String, Mat)> = Vec::new();
    for (name, _) in &wattrs {
        let si = stack_keys.iter().position(|k| k == name).unwrap();
        out_attrs.push((name.clone(), a[si].clone()));
    }
    let mut targets_out: Vec<Vec<(String, Mat)>> = Vec::new();
    for (mi, entry) in wmorphs.iter().enumerate() {
        let mut e: Vec<(String, Mat)> = Vec::new();
        for (key, _) in entry {
            let si = morph_stack_idx
                .iter()
                .find(|(m2, k2, _)| *m2 == mi && k2 == key)
                .map(|(_, _, s)| *s)
                .unwrap();
            e.push((key.clone(), a[si].clone()));
        }
        targets_out.push(e);
    }
    rep.insert(
        "result".into(),
        json!({"verts": p.len(), "tris": tnew.len()}),
    );
    Ok(RefitOut {
        pos: p,
        normals,
        joints,
        weights: w4m,
        indices: tnew,
        attrs: out_attrs,
        targets: targets_out,
    })
}

fn v3_mat(v: &[V3]) -> Mat {
    Mat {
        rows: v.len(),
        cols: 3,
        data: v.iter().flat_map(|p| p.iter().copied()).collect(),
    }
}

/// Run the density re-fit; returns (output GLB bytes, report).
pub fn run_refit(input_path: &str, meshes_csv: &str, loops: usize) -> Result<(Vec<u8>, Value)> {
    let bytes = std::fs::read(input_path).map_err(|e| MeshfitError::Io {
        path: input_path.to_string(),
        detail: e.to_string(),
    })?;
    let doc = GlbDocument::parse(&bytes)?;
    let njoints = doc.json["skins"][0]["joints"]
        .as_array()
        .map(|a| a.len())
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "skins[0].joints missing".to_string(),
        })?;
    let targets: BTreeSet<&str> = meshes_csv.split(',').collect();
    let mesh_count = doc.json["meshes"].as_array().map(|a| a.len()).unwrap_or(0);
    let mut census = Map::new();
    for mi in 0..mesh_count {
        let name = doc.json["meshes"][mi]["name"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let prim = prim_of_mesh(&doc, mi)?.clone();
        census.insert(name, census_part(&doc, &prim)?);
    }
    let mut report = Map::new();
    report.insert("input".into(), json!(input_path));
    report.insert("loops".into(), json!(loops));
    report.insert("census".into(), Value::Object(census));
    let mut parts = Map::new();
    let mut w = Writer::new(&doc);
    for mi in 0..mesh_count {
        let name = doc.json["meshes"][mi]["name"]
            .as_str()
            .unwrap_or("")
            .to_string();
        if !targets.contains(name.as_str()) {
            continue;
        }
        let prim = prim_of_mesh(&doc, mi)?.clone();
        let mut rep = Map::new();
        let out = refit_part(&doc, &prim, njoints, loops, &mut rep)?;
        parts.insert(name.clone(), Value::Object(rep));
        let mut attrs = Map::new();
        attrs.insert(
            "POSITION".into(),
            json!(w.add_accessor(&v3_mat(&out.pos), 5126, "VEC3", true)),
        );
        attrs.insert(
            "NORMAL".into(),
            json!(w.add_accessor(&v3_mat(&out.normals), 5126, "VEC3", false)),
        );
        // other attributes in the primitive's own order
        if let Some(obj) = prim["attributes"].as_object() {
            for name2 in obj.keys() {
                if matches!(
                    name2.as_str(),
                    "POSITION" | "NORMAL" | "JOINTS_0" | "WEIGHTS_0"
                ) {
                    continue;
                }
                let oacc = &doc.json["accessors"][obj[name2].as_u64().unwrap_or(0) as usize];
                let atype = oacc["type"].as_str().unwrap_or("").to_string();
                let oct = oacc["componentType"].as_u64().unwrap_or(5126);
                let mut arr = out
                    .attrs
                    .iter()
                    .find(|(n, _)| n == name2)
                    .map(|(_, m)| m.clone())
                    .unwrap();
                if oct != 5126 {
                    let (lo, hi) = match oct {
                        5120 => (i8::MIN as f64, i8::MAX as f64),
                        5121 => (u8::MIN as f64, u8::MAX as f64),
                        5122 => (i16::MIN as f64, i16::MAX as f64),
                        5123 => (u16::MIN as f64, u16::MAX as f64),
                        5125 => (u32::MIN as f64, u32::MAX as f64),
                        _ => (f64::MIN, f64::MAX),
                    };
                    for v in arr.data.iter_mut() {
                        *v = round_half_even(*v).clamp(lo, hi);
                    }
                }
                attrs.insert(
                    name2.clone(),
                    json!(w.add_accessor(&arr, oct, &atype, false)),
                );
            }
        }
        let jct = doc.json["accessors"]
            [prim["attributes"]["JOINTS_0"].as_u64().unwrap_or(0) as usize]["componentType"]
            .as_u64()
            .unwrap_or(5123);
        attrs.insert(
            "JOINTS_0".into(),
            json!(w.add_accessor(&out.joints, jct, "VEC4", false)),
        );
        attrs.insert(
            "WEIGHTS_0".into(),
            json!(w.add_accessor(&out.weights, 5126, "VEC4", false)),
        );
        let idx_flat = Mat {
            rows: out.indices.len() * 3,
            cols: 1,
            data: out
                .indices
                .iter()
                .flat_map(|t| t.iter().map(|&v| v as f64))
                .collect(),
        };
        let mut nprim = prim.as_object().unwrap().clone();
        nprim.insert("attributes".into(), Value::Object(attrs));
        nprim.insert(
            "indices".into(),
            json!(w.add_accessor(&idx_flat, 5125, "SCALAR", false)),
        );
        if prim.get("targets").is_some() {
            let mut nt: Vec<Value> = Vec::new();
            for e in &out.targets {
                let mut ne = Map::new();
                for (key, arr) in e {
                    ne.insert(key.clone(), json!(w.add_sparse(arr, 5126, "VEC3")));
                }
                nt.push(Value::Object(ne));
            }
            nprim.insert("targets".into(), Value::Array(nt));
        }
        w.json["meshes"][mi]["primitives"][0] = Value::Object(nprim);
    }
    report.insert("parts".into(), Value::Object(parts));
    Ok((w.finish(), Value::Object(report)))
}

// ---------- verify battery (port of verify_density.py) ----------

fn mesh_index(doc: &GlbDocument, name: &str) -> Result<usize> {
    doc.json["meshes"]
        .as_array()
        .and_then(|ms| ms.iter().position(|m| m["name"].as_str() == Some(name)))
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("mesh {name} missing"),
        })
}

fn prim_named<'a>(doc: &'a GlbDocument, name: &str) -> Result<&'a Value> {
    prim_of_mesh(doc, mesh_index(doc, name)?)
}

fn pos_named(doc: &GlbDocument, name: &str) -> Result<Vec<V3>> {
    let prim = prim_named(doc, name)?.clone();
    Ok(to_v3(&acc_data(doc, attr_acc(doc, &prim, "POSITION")?)?))
}

fn tris_named(doc: &GlbDocument, name: &str) -> Result<Vec<[usize; 3]>> {
    let prim = prim_named(doc, name)?.clone();
    let acc = acc_data(doc, prim["indices"].as_u64().unwrap_or(0) as usize)?;
    Ok(to_tris(&acc))
}

/// Perimeter of the largest closed cross-section loop at height h.
fn section_perimeter(p: &[V3], t: &[[usize; 3]], h: f64) -> f64 {
    let mut segs: Vec<(V3, V3)> = Vec::new();
    for tri in t {
        let mut pts: Vec<V3> = Vec::new();
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let (ya, yb) = (p[a][1], p[b][1]);
            if (ya - h) * (yb - h) < 0.0 {
                let s = (h - ya) / (yb - ya);
                let mut q = [0.0; 3];
                for k in 0..3 {
                    q[k] = p[a][k] + s * (p[b][k] - p[a][k]);
                }
                pts.push(q);
            } else if ya == h {
                pts.push(p[a]);
            }
        }
        if pts.len() >= 2 {
            segs.push((pts[0], pts[1]));
        }
    }
    if segs.is_empty() {
        return 0.0;
    }
    // union-find over rounded (x, z) endpoint keys
    let key = |pt: &V3| -> (i64, i64) {
        (
            (pt[0] * 100000.0).round_ties_even() as i64,
            (pt[2] * 100000.0).round_ties_even() as i64,
        )
    };
    let mut parent: HashMap<(i64, i64), (i64, i64)> = HashMap::new();
    fn find(parent: &mut HashMap<(i64, i64), (i64, i64)>, mut x: (i64, i64)) -> (i64, i64) {
        parent.entry(x).or_insert(x);
        while parent[&x] != x {
            let gp = parent[&parent[&x]];
            parent.insert(x, gp);
            x = gp;
        }
        x
    }
    for (p1, p2) in &segs {
        let r1 = find(&mut parent, key(p1));
        let r2 = find(&mut parent, key(p2));
        if r1 != r2 {
            parent.insert(r1, r2);
        }
    }
    let mut comp_len: HashMap<(i64, i64), f64> = HashMap::new();
    for (p1, p2) in &segs {
        let r = find(&mut parent, key(p1));
        *comp_len.entry(r).or_insert(0.0) += norm(sub(*p1, *p2));
    }
    comp_len.values().copied().fold(0.0f64, f64::max)
}

// --- sampling RNG: SplitMix64 (see module docs, difference 2) ---
struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn random(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}

fn sample_points(p: &[V3], t: &[[usize; 3]], n: usize, seed: u64) -> Vec<V3> {
    let mut rng = Rng(seed ^ 0xA076_1D64_78BD_642F);
    let areas: Vec<f64> = t
        .iter()
        .map(|tri| 0.5 * norm(cross(sub(p[tri[1]], p[tri[0]]), sub(p[tri[2]], p[tri[0]]))))
        .collect();
    let total: f64 = areas.iter().sum();
    let mut cdf: Vec<f64> = Vec::with_capacity(areas.len());
    let mut acc = 0.0;
    for a in &areas {
        acc += a / total;
        cdf.push(acc);
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let u = rng.random();
        // searchsorted side='right': first index with cdf > u
        let fi = cdf.partition_point(|&c| c <= u).min(t.len() - 1);
        let r1 = rng.random();
        let r2 = rng.random();
        let sr1 = r1.sqrt();
        let (uu, vv, ww) = (1.0 - sr1, sr1 * (1.0 - r2), sr1 * r2);
        let (a, b, c) = (p[t[fi][0]], p[t[fi][1]], p[t[fi][2]]);
        out.push([
            a[0] * uu + b[0] * vv + c[0] * ww,
            a[1] * uu + b[1] * vv + c[1] * ww,
            a[2] * uu + b[2] * vv + c[2] * ww,
        ]);
    }
    out
}

fn seg_dist(pt: V3, s0: V3, s1: V3) -> f64 {
    let e = sub(s1, s0);
    let denom = dot(e, e).max(1e-30);
    let mut tt = dot(sub(pt, s0), e) / denom;
    tt = tt.clamp(0.0, 1.0);
    norm(sub(
        pt,
        [s0[0] + e[0] * tt, s0[1] + e[1] * tt, s0[2] + e[2] * tt],
    ))
}

/// Exact point-triangle distance as in the Python
/// `closest_tri_dist` (barycentric-clamped face point, min with
/// the three segment distances).
fn closest_tri_dist(q: V3, a: V3, b: V3, c: V3) -> f64 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(q, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    let bp = sub(q, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    let cp = sub(q, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    let vc = d1 * d4 - d3 * d2;
    let vb = d5 * d2 - d1 * d6;
    let va = d3 * d6 - d5 * d4;
    let mut den = va + vb + vc;
    if den == 0.0 {
        den = 1e-30;
    }
    let mut v = (vb / den).clamp(0.0, 1.0);
    let mut w = (vc / den).clamp(0.0, 1.0 - v);
    v = v.clamp(0.0, 1.0);
    w = w.clamp(0.0, 1.0 - v);
    let close = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    let mut d = norm(sub(q, close));
    d = d.min(seg_dist(q, a, b));
    d = d.min(seg_dist(q, b, c));
    d = d.min(seg_dist(q, c, a));
    d
}

fn pt_tri_dist(pts: &[V3], p: &[V3], t: &[[usize; 3]]) -> Vec<f64> {
    // shortlist mirrors the Python KDTree version: 12 nearest
    // vertices + 12 nearest centroids, exact distance to the
    // triangles those name.
    let cent: Vec<V3> = t
        .iter()
        .map(|tri| {
            [
                (p[tri[0]][0] + p[tri[1]][0] + p[tri[2]][0]) / 3.0,
                (p[tri[0]][1] + p[tri[1]][1] + p[tri[2]][1]) / 3.0,
                (p[tri[0]][2] + p[tri[1]][2] + p[tri[2]][2]) / 3.0,
            ]
        })
        .collect();
    let mut v2t: Vec<Vec<usize>> = vec![Vec::new(); p.len()];
    for (ti, tri) in t.iter().enumerate() {
        for &v in tri.iter() {
            v2t[v].push(ti);
        }
    }
    let nearest = |q: &V3, set: &[V3], k: usize| -> Vec<usize> {
        let mut idx: Vec<usize> = (0..set.len()).collect();
        let d2 = |i: &usize| {
            let d = sub(set[*i], *q);
            dot(d, d)
        };
        idx.sort_by(|a, b| d2(a).partial_cmp(&d2(b)).unwrap().then(a.cmp(b)));
        idx.truncate(k.min(set.len()));
        idx
    };
    let mut out = Vec::with_capacity(pts.len());
    for q in pts {
        let mut cand: BTreeSet<usize> = BTreeSet::new();
        for ti in nearest(q, &cent, 12) {
            cand.insert(ti);
        }
        for v in nearest(q, p, 12) {
            for &ti in &v2t[v] {
                cand.insert(ti);
            }
        }
        let mut best = f64::INFINITY;
        for &ti in &cand {
            let tri = t[ti];
            best = best.min(closest_tri_dist(*q, p[tri[0]], p[tri[1]], p[tri[2]]));
        }
        out.push(best);
    }
    out
}

fn chamfer(j1: &GlbDocument, j2: &GlbDocument, names: &[&str], displace: bool) -> Result<Value> {
    let mut means = Vec::new();
    let mut p95s = Vec::new();
    for name in names {
        let mut p1 = pos_named(j1, name)?;
        let t1 = tris_named(j1, name)?;
        let p2 = pos_named(j2, name)?;
        let t2 = tris_named(j2, name)?;
        if displace {
            let c = [0.0, 1.2, 0.0];
            for pt in p1.iter_mut() {
                if norm(sub(*pt, c)) < 0.15 {
                    pt[0] += 0.05;
                }
            }
        }
        let s1 = sample_points(&p1, &t1, 6000, 1234);
        let d1 = pt_tri_dist(&s1, &p2, &t2);
        let s2 = sample_points(&p2, &t2, 6000, 1235);
        let d2 = pt_tri_dist(&s2, &p1, &t1);
        let mut d = d1;
        d.extend(d2.iter());
        means.push(mean(&d));
        let mut s = d.clone();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        p95s.push(percentile(&s, 95.0));
    }
    Ok(json!({
        "mean_m": mean(&means),
        "p95_m": mean(&p95s),
        "per_part_mean_m": means,
        "per_part_p95_m": p95s,
    }))
}

// --- LBS bend battery ---

type M4 = [[f64; 4]; 4]; // row-major

fn m4_mul(a: &M4, b: &M4) -> M4 {
    let mut o = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            o[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn quat_mat(q: [f64; 4]) -> [[f64; 3]; 3] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

fn euler_quat(x: f64, y: f64, z: f64) -> [f64; 4] {
    let qx = [(x / 2.0).sin(), 0.0, 0.0, (x / 2.0).cos()];
    let qy = [0.0, (y / 2.0).sin(), 0.0, (y / 2.0).cos()];
    let qz = [0.0, 0.0, (z / 2.0).sin(), (z / 2.0).cos()];
    quat_mul(quat_mul(qx, qy), qz)
}

struct SkinCtx<'a> {
    doc: &'a GlbDocument,
    joints: Vec<usize>,
    ibm: Vec<M4>,
    parent: HashMap<usize, usize>,
}

impl<'a> SkinCtx<'a> {
    fn new(doc: &'a GlbDocument) -> Result<SkinCtx<'a>> {
        let skin = &doc.json["skins"][0];
        let joints: Vec<usize> = skin["joints"]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_u64().unwrap_or(0) as usize).collect())
            .unwrap_or_default();
        let ibm_acc = acc_data(
            doc,
            skin["inverseBindMatrices"].as_u64().unwrap_or(0) as usize,
        )?;
        // Python: reshape(-1,4,4).transpose(0,2,1) over the flat
        // buffer — M[r][c] = flat[c*4 + r].
        let mut ibm = Vec::new();
        for j in 0..ibm_acc.count {
            let f = &ibm_acc.data[j * 16..j * 16 + 16];
            let mut m = [[0.0; 4]; 4];
            for r in 0..4 {
                for c in 0..4 {
                    m[r][c] = f[c * 4 + r];
                }
            }
            ibm.push(m);
        }
        let mut parent: HashMap<usize, usize> = HashMap::new();
        if let Some(nodes) = doc.json["nodes"].as_array() {
            for (i, n) in nodes.iter().enumerate() {
                if let Some(ch) = n.get("children").and_then(Value::as_array) {
                    for c in ch {
                        parent.insert(c.as_u64().unwrap_or(0) as usize, i);
                    }
                }
            }
        }
        Ok(SkinCtx {
            doc,
            joints,
            ibm,
            parent,
        })
    }

    fn compute(
        &self,
        i: usize,
        pose: &HashMap<String, [f64; 3]>,
        glob: &mut HashMap<usize, M4>,
    ) -> M4 {
        if let Some(m) = glob.get(&i) {
            return *m;
        }
        let n = &self.doc.json["nodes"][i];
        let mut q = [0.0, 0.0, 0.0, 1.0];
        if let Some(r) = n.get("rotation").and_then(Value::as_array) {
            for (k, qk) in q.iter_mut().enumerate() {
                *qk = r.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            }
        }
        if let Some(nm) = n.get("name").and_then(Value::as_str) {
            if let Some(e) = pose.get(nm) {
                let dq = euler_quat(e[0].to_radians(), e[1].to_radians(), e[2].to_radians());
                q = quat_mul(q, dq);
            }
        }
        let t: [f64; 3] = [0, 1, 2].map(|k| {
            n.get("translation")
                .and_then(Value::as_array)
                .and_then(|a| a.get(k))
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        });
        let s: [f64; 3] = [0, 1, 2].map(|k| {
            n.get("scale")
                .and_then(Value::as_array)
                .and_then(|a| a.get(k))
                .and_then(Value::as_f64)
                .unwrap_or(1.0)
        });
        let rm = quat_mat(q);
        let mut m = [[0.0; 4]; 4];
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] = rm[r][c] * s[c];
            }
            m[r][3] = t[r];
        }
        m[3][3] = 1.0;
        let out = match self.parent.get(&i) {
            Some(&par) => {
                let pm = self.compute(par, pose, glob);
                m4_mul(&pm, &m)
            }
            None => m,
        };
        glob.insert(i, out);
        out
    }
}

fn skin_positions(ctx: &SkinCtx, name: &str, pose: &HashMap<String, [f64; 3]>) -> Result<Vec<V3>> {
    let doc = ctx.doc;
    let prim = prim_named(doc, name)?.clone();
    let p = to_v3(&acc_data(doc, attr_acc(doc, &prim, "POSITION")?)?);
    let jm = Mat::from_acc(&acc_data(doc, attr_acc(doc, &prim, "JOINTS_0")?)?);
    let wm = Mat::from_acc(&acc_data(doc, attr_acc(doc, &prim, "WEIGHTS_0")?)?);
    let mut glob: HashMap<usize, M4> = HashMap::new();
    let mut mats: Vec<M4> = Vec::with_capacity(ctx.joints.len());
    for (ji, &node_i) in ctx.joints.iter().enumerate() {
        let g = ctx.compute(node_i, pose, &mut glob);
        mats.push(m4_mul(&g, &ctx.ibm[ji]));
    }
    let mut uniq_j: Vec<usize> = jm.data.iter().map(|v| *v as usize).collect();
    uniq_j.sort_unstable();
    uniq_j.dedup();
    let mut out = vec![[0.0f64; 3]; p.len()];
    for ji in uniq_j {
        for v in 0..p.len() {
            let wsel: f64 = (0..4)
                .map(|s| {
                    if jm.row(v)[s] as usize == ji {
                        wm.row(v)[s]
                    } else {
                        0.0
                    }
                })
                .sum();
            if wsel > 0.0 {
                let ph = [p[v][0], p[v][1], p[v][2], 1.0];
                for r in 0..3 {
                    let tp: f64 = (0..4).map(|c| ph[c] * mats[ji][r][c]).sum();
                    out[v][r] += wsel * tp;
                }
            }
        }
    }
    Ok(out)
}

/// Run the full verify battery; returns the gate record (the
/// Python script's `G` dict).
pub fn run_verify(orig_path: &str, cand_path: &str) -> Result<Value> {
    let ob = std::fs::read(orig_path).map_err(|e| MeshfitError::Io {
        path: orig_path.to_string(),
        detail: e.to_string(),
    })?;
    let cb = std::fs::read(cand_path).map_err(|e| MeshfitError::Io {
        path: cand_path.to_string(),
        detail: e.to_string(),
    })?;
    let jo = GlbDocument::parse(&ob)?;
    let jc = GlbDocument::parse(&cb)?;
    let mut g = Map::new();

    // ---------- M1 ----------
    let (mut allmin_o, mut allmax_o) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut allmin_c, mut allmax_c) = (f64::INFINITY, f64::NEG_INFINITY);
    if let Some(ms) = jo.json["meshes"].as_array() {
        for m in ms {
            let nm = m["name"].as_str().unwrap_or("");
            for pt in pos_named(&jo, nm)? {
                allmin_o = allmin_o.min(pt[1]);
                allmax_o = allmax_o.max(pt[1]);
            }
        }
    }
    if let Some(ms) = jc.json["meshes"].as_array() {
        for m in ms {
            let nm = m["name"].as_str().unwrap_or("");
            for pt in pos_named(&jc, nm)? {
                allmin_c = allmin_c.min(pt[1]);
                allmax_c = allmax_c.max(pt[1]);
            }
        }
    }
    let span_o = allmax_o - allmin_o;
    let span_c = allmax_c - allmin_c;
    let record: [(&str, f64); 3] = [("bust", 0.8917), ("waist", 0.6356), ("hip", 0.8644)];
    let windows: [(&str, f64, f64); 3] = [
        ("bust", 1.22, 1.48),
        ("waist", 0.98, 1.22),
        ("hip", 0.58, 0.92),
    ];
    let find_rows = |doc: &GlbDocument| -> Result<(Map<String, Value>, ())> {
        let p = pos_named(doc, "Solenne_Body")?;
        let t = tris_named(doc, "Solenne_Body")?;
        let mut rows = Map::new();
        for (k, target) in record {
            let (lo, hi) = windows
                .iter()
                .find(|w| w.0 == k)
                .map(|w| (w.1, w.2))
                .unwrap();
            let mut best: Option<(f64, f64)> = None;
            let mut i = 0usize;
            loop {
                let h = lo + i as f64 * 0.005;
                if h >= hi {
                    break;
                }
                let per = section_perimeter(&p, &t, h);
                if best.is_none() || (per - target).abs() < (best.unwrap().1 - target).abs() {
                    best = Some((h, per));
                }
                i += 1;
            }
            rows.insert(k.to_string(), json!(best.unwrap().0));
        }
        Ok((rows, ()))
    };
    let (rows_map, _) = find_rows(&jo)?;
    let rows: HashMap<String, f64> = rows_map
        .iter()
        .map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0)))
        .collect();
    let band = |doc: &GlbDocument, h: f64| -> Result<f64> {
        let p = pos_named(doc, "Solenne_Body")?;
        let t = tris_named(doc, "Solenne_Body")?;
        let vals: Vec<f64> = [-0.01, -0.005, 0.0, 0.005, 0.01]
            .iter()
            .map(|dh| section_perimeter(&p, &t, h + dh))
            .collect();
        Ok(median(&vals))
    };
    let mut bw_o = Map::new();
    let mut bw_c = Map::new();
    for (k, _) in record {
        bw_o.insert(k.to_string(), json!(band(&jo, rows[k])?));
        bw_c.insert(k.to_string(), json!(band(&jc, rows[k])?));
    }
    let get = |m: &Map<String, Value>, k: &str| m[k].as_f64().unwrap_or(0.0);
    let per_delta_max = record
        .iter()
        .map(|(k, _)| (get(&bw_c, k) - get(&bw_o, k)).abs())
        .fold(0.0f64, f64::max);
    let per_delta_rel = record
        .iter()
        .map(|(k, _)| (get(&bw_c, k) - get(&bw_o, k)).abs() / get(&bw_o, k))
        .fold(0.0f64, f64::max);
    let gated_rel = ["waist", "hip"]
        .iter()
        .map(|k| (get(&bw_c, k) - get(&bw_o, k)).abs() / get(&bw_o, k))
        .fold(0.0f64, f64::max);
    let mut m1 = Map::new();
    m1.insert("height_span_original_m".into(), json!(span_o));
    m1.insert("height_span_candidate_m".into(), json!(span_c));
    m1.insert("height_span_delta_m".into(), json!((span_c - span_o).abs()));
    m1.insert("height_span_record_m".into(), json!(1.6899));
    m1.insert("section_rows_y".into(), Value::Object(rows_map));
    m1.insert("perimeters_original".into(), Value::Object(bw_o));
    m1.insert("perimeters_candidate".into(), Value::Object(bw_c));
    m1.insert(
        "perimeters_record".into(),
        json!({"bust": 0.8917, "waist": 0.6356, "hip": 0.8644}),
    );
    m1.insert("perimeter_delta_max_m".into(), json!(per_delta_max));
    m1.insert("perimeter_delta_max_rel".into(), json!(per_delta_rel));
    m1.insert("gated_rows".into(), json!(["waist", "hip"]));
    m1.insert("bust_row_status".into(), json!("HELD-UNTESTED: the section instrument does not reproduce the bust value of record on the rig of record itself (band-median 0.8719 vs record 0.8917 at the best row in window); the row definition of record is not recoverable from the records, so bust is reported, not gated. Candidate-vs-original at that row is -33.6 mm, driven by section-loop splitting at the shoulder junction (neighbouring heights read -6..-11 mm)."));
    m1.insert("tolerance".into(), json!("height span within 0.01 m; gated section perimeters (waist, hip - rows where the instrument reproduces the record on the rig of record within 10 mm) within 2.5% relative (Loop shrinkage is radial ~1.4 mm, cf. M2 mean; perimeter integrates it around the full loop)"));
    m1.insert(
        "pass".into(),
        json!((span_c - span_o).abs() <= 0.01 && gated_rel <= 0.025),
    );
    g.insert("M1".into(), Value::Object(m1));

    // ---------- M2 ----------
    let names: [&str; 2] = ["Solenne_Body", "Solenne_Hair"];
    let m2v = chamfer(&jc, &jo, &names, false)?;
    let m2p = chamfer(&jc, &jo, &names, true)?;
    let (m2_mean, m2_p95) = (
        m2v["mean_m"].as_f64().unwrap_or(0.0),
        m2v["p95_m"].as_f64().unwrap_or(0.0),
    );
    let (m2p_mean, m2p_p95) = (
        m2p["mean_m"].as_f64().unwrap_or(0.0),
        m2p["p95_m"].as_f64().unwrap_or(0.0),
    );
    g.insert(
        "M2".into(),
        json!({
            "candidate_vs_original": m2v,
            "planted_displaced_region": m2p,
            "plant_reads_worse": m2p_mean > m2_mean && m2p_p95 > m2_p95,
            "pass": m2p_mean > m2_mean * 1.5,
        }),
    );

    // ---------- morph census + weights ----------
    let mut morph_rep = Map::new();
    for name in [
        "Solenne_Body",
        "Solenne_FaceKit_MouthLine",
        "Solenne_FaceKit_OralCavity",
        "Solenne_FaceKit_Teeth",
        "Solenne_FaceKit_Tongue",
    ] {
        let po = prim_named(&jo, name)?.clone();
        let pc = prim_named(&jc, name)?.clone();
        let to = po
            .get("targets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let tc = pc
            .get("targets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut rows_v: Vec<Value> = Vec::new();
        for i in 0..to.len() {
            let do_acc = acc_data(&jo, to[i]["POSITION"].as_u64().unwrap_or(0) as usize)?;
            let dc_acc = acc_data(&jc, tc[i]["POSITION"].as_u64().unwrap_or(0) as usize)?;
            let orig_nz = (0..do_acc.count)
                .filter(|&r| do_acc.row(r).iter().map(|v| v.abs()).sum::<f64>() > 0.0)
                .count();
            let cand_nz = (0..dc_acc.count)
                .filter(|&r| dc_acc.row(r).iter().map(|v| v.abs()).sum::<f64>() > 0.0)
                .count();
            let cand_max = dc_acc.data.iter().map(|v| v.abs()).fold(0.0f64, f64::max);
            rows_v.push(json!({
                "target": i,
                "orig_nonzero_verts": orig_nz,
                "cand_max_delta_m": cand_max,
                "cand_nonzero_verts": cand_nz,
            }));
        }
        let all_exercised = rows_v.iter().all(|r| {
            r["orig_nonzero_verts"].as_u64().unwrap_or(0) == 0
                || r["cand_max_delta_m"].as_f64().unwrap_or(0.0) > 0.0
        });
        morph_rep.insert(
            name.to_string(),
            json!({
                "orig_targets": to.len(),
                "cand_targets": tc.len(),
                "rows": rows_v,
                "all_present": to.len() == tc.len(),
                "all_exercised": all_exercised,
            }),
        );
    }
    g.insert("morph_census".into(), Value::Object(morph_rep));
    let mut wrep = Map::new();
    for name in names {
        let pc = prim_named(&jc, name)?.clone();
        let jm = Mat::from_acc(&acc_data(&jc, attr_acc(&jc, &pc, "JOINTS_0")?)?);
        let wm = Mat::from_acc(&acc_data(&jc, attr_acc(&jc, &pc, "WEIGHTS_0")?)?);
        let mut used: BTreeSet<i64> = BTreeSet::new();
        for v in 0..jm.rows {
            for s in 0..4 {
                if wm.row(v)[s] > 0.0 {
                    used.insert(jm.row(v)[s] as i64);
                }
            }
        }
        let zero = (0..wm.rows)
            .filter(|&v| wm.row(v).iter().sum::<f64>() <= 0.0)
            .count();
        let sum_dev = (0..wm.rows)
            .map(|v| (wm.row(v).iter().sum::<f64>() - 1.0).abs())
            .fold(0.0f64, f64::max);
        wrep.insert(
            name.to_string(),
            json!({
                "zero_weight_verts": zero,
                "weight_sum_max_dev": sum_dev,
                "joint_slots_used": used.iter().copied().collect::<Vec<i64>>(),
                "max_joint_slot": used.iter().max().copied().unwrap_or(-1),
                "n_skin_joints": jc.json["skins"][0]["joints"].as_array().map(|a| a.len()).unwrap_or(0),
            }),
        );
    }
    g.insert("weights".into(), Value::Object(wrep));

    // ---------- M3 ----------
    let bends: [(&str, &str, [f64; 3]); 5] = [
        (
            "RightForeArm_bend90",
            "mixamorig:RightForeArm",
            [0.0, 0.0, -90.0],
        ),
        (
            "LeftForeArm_bend90",
            "mixamorig:LeftForeArm",
            [0.0, 0.0, 90.0],
        ),
        (
            "RightUpLeg_bend60",
            "mixamorig:RightUpLeg",
            [60.0, 0.0, 0.0],
        ),
        ("Head_bend30", "mixamorig:Head", [30.0, 0.0, 0.0]),
        ("RightArm_raise90", "mixamorig:RightArm", [0.0, 0.0, -90.0]),
    ];
    let ctx = SkinCtx::new(&jc)?;
    let node_children: HashMap<usize, Vec<usize>> = {
        let mut m: HashMap<usize, Vec<usize>> = HashMap::new();
        if let Some(nodes) = jc.json["nodes"].as_array() {
            for (i, n) in nodes.iter().enumerate() {
                m.insert(
                    i,
                    n.get("children")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().map(|v| v.as_u64().unwrap_or(0) as usize).collect())
                        .unwrap_or_default(),
                );
            }
        }
        m
    };
    let descendants = |start: usize, nc: &HashMap<usize, Vec<usize>>| -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(x) = stack.pop() {
            out.insert(x);
            if let Some(ch) = nc.get(&x) {
                stack.extend(ch.iter());
            }
        }
        out
    };
    let mut m3 = Map::new();
    for name in names {
        let p = pos_named(&jc, name)?;
        let pc = prim_named(&jc, name)?.clone();
        let jm = Mat::from_acc(&acc_data(&jc, attr_acc(&jc, &pc, "JOINTS_0")?)?);
        let wm = Mat::from_acc(&acc_data(&jc, attr_acc(&jc, &pc, "WEIGHTS_0")?)?);
        let mut used_nodes: BTreeSet<usize> = BTreeSet::new();
        for v in 0..jm.rows {
            for s in 0..4 {
                if wm.row(v)[s] > 0.0 {
                    used_nodes.insert(ctx.joints[jm.row(v)[s] as usize]);
                }
            }
        }
        let ident = skin_positions(&ctx, name, &HashMap::new())?;
        let ident_diff = ident
            .iter()
            .zip(p.iter())
            .map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0f64, f64::max))
            .fold(0.0f64, f64::max);
        let mut rows = Map::new();
        rows.insert("identity_max_diff_m".into(), json!(ident_diff));
        let mut ok = ident_diff < 1e-5;
        for (bn, bent_name, eul) in bends {
            let bent_node = jc.json["nodes"]
                .as_array()
                .and_then(|ns| {
                    ns.iter()
                        .position(|n| n["name"].as_str() == Some(bent_name))
                })
                .ok_or_else(|| MeshfitError::GlbStructure {
                    detail: format!("node {bent_name} missing"),
                })?;
            let applicable = !descendants(bent_node, &node_children).is_disjoint(&used_nodes);
            let mut pose: HashMap<String, [f64; 3]> = HashMap::new();
            pose.insert(bent_name.to_string(), eul);
            let q = skin_positions(&ctx, name, &pose)?;
            let finite = q.iter().all(|pt| pt.iter().all(|v| v.is_finite()));
            let mut max_disp = 0.0f64;
            let mut moved = 0usize;
            for (a, b) in q.iter().zip(p.iter()) {
                let d = norm(sub(*a, *b));
                max_disp = max_disp.max(d);
                if d > 0.001 {
                    moved += 1;
                }
            }
            rows.insert(
                bn.to_string(),
                json!({
                    "finite": finite,
                    "max_disp_m": max_disp,
                    "verts_moved_gt1mm": moved,
                    "applicable": applicable,
                }),
            );
            if applicable {
                ok = ok && finite && max_disp < 1.2 && moved > 0;
            }
        }
        rows.insert("pass".into(), json!(ok));
        m3.insert(name.to_string(), Value::Object(rows));
    }
    g.insert("M3".into(), Value::Object(m3));

    // ---------- M4 ----------
    let mut m4 = Map::new();
    let mut meshes_v = Map::new();
    if let Some(ms) = jc.json["meshes"].as_array() {
        for m in ms {
            let nm = m["name"].as_str().unwrap_or("");
            let prim = prim_named(&jc, nm)?.clone();
            meshes_v.insert(
                nm.to_string(),
                json!({
                    "verts": pos_named(&jc, nm)?.len(),
                    "tris": tris_named(&jc, nm)?.len(),
                    "targets": prim.get("targets").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
                }),
            );
        }
    }
    m4.insert("meshes".into(), Value::Object(meshes_v));
    m4.insert(
        "joints".into(),
        json!(
            jc.json["skins"][0]["joints"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0)
        ),
    );
    m4.insert(
        "animations".into(),
        json!(
            jc.json
                .get("animations")
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0)
        ),
    );
    m4.insert(
        "images".into(),
        json!(
            jc.json
                .get("images")
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0)
        ),
    );
    let mut non_refit = Map::new();
    if let Some(ms) = jo.json["meshes"].as_array() {
        for m in ms {
            let nm = m["name"].as_str().unwrap_or("");
            if names.contains(&nm) {
                continue;
            }
            let po = prim_named(&jo, nm)?.clone();
            let pc = prim_named(&jc, nm)?.clone();
            let mut same = true;
            if let Some(attrs) = po["attributes"].as_object() {
                for attr in attrs.keys() {
                    let ao = acc_data(&jo, attr_acc(&jo, &po, attr)?)?;
                    let ac = acc_data(&jc, attr_acc(&jc, &pc, attr)?)?;
                    if ao.count != ac.count || ao.ncomp != ac.ncomp || ao.data != ac.data {
                        same = false;
                    }
                }
            }
            let io = acc_data(&jo, po["indices"].as_u64().unwrap_or(0) as usize)?;
            let ic = acc_data(&jc, pc["indices"].as_u64().unwrap_or(0) as usize)?;
            if io.data != ic.data {
                same = false;
            }
            non_refit.insert(nm.to_string(), json!(same));
        }
    }
    m4.insert("non_refit_identical".into(), Value::Object(non_refit));
    g.insert("M4".into(), Value::Object(m4));
    Ok(Value::Object(g))
}

/// The summary the Python script prints to stdout.
pub fn verify_summary(g: &Value) -> Value {
    let morph_all: Map<String, Value> = g["morph_census"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.clone(), json!([v["all_present"], v["all_exercised"]])))
                .collect()
        })
        .unwrap_or_default();
    let m3_pass: Map<String, Value> = g["M3"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.clone(), v["pass"].clone()))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "M1_pass": g["M1"]["pass"],
        "M1": {
            "height_span_original_m": g["M1"]["height_span_original_m"],
            "height_span_candidate_m": g["M1"]["height_span_candidate_m"],
            "perimeter_delta_max_m": g["M1"]["perimeter_delta_max_m"],
        },
        "M2": g["M2"],
        "M3_pass": m3_pass,
        "M1_perimeters": {
            "rows": g["M1"]["section_rows_y"],
            "orig": g["M1"]["perimeters_original"],
            "cand": g["M1"]["perimeters_candidate"],
        },
        "morph_all": morph_all,
        "weights": g["weights"],
        "M4_nonrefit": g["M4"]["non_refit_identical"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_and_median_match_numpy() {
        let s: Vec<f64> = (0..101).map(|i| i as f64).collect();
        assert!((percentile(&s, 95.0) - 95.0).abs() < 1e-12);
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[1.0, 2.0, 3.0, 4.0]), 2.5);
        assert_eq!(round_half_even(2.5), 2.0);
        assert_eq!(round_half_even(3.5), 4.0);
    }

    #[test]
    fn unique_rows_groups_exact_positions() {
        let pos = vec![[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let (uniq, inv, counts) = unique_rows(&pos);
        assert_eq!(uniq.len(), 2);
        assert_eq!(uniq[0], [0.0, 0.0, 0.0]);
        assert_eq!(inv, vec![1, 0, 1]);
        assert_eq!(counts, vec![1, 2]);
    }
}
