//! Mesh importers: Wavefront OBJ, STL (binary and ASCII), and
//! binary glTF 2.0 (GLB).
//!
//! Clean-room implementations from the public format
//! specifications. Imported geometry is welded by exact bit
//! pattern (no epsilon merging), so imports are deterministic
//! and lossless at the source precision.
//!
//! Budgets (refused by name, never truncated silently):
//! at most 32 MiB of input and at most 200,000 faces per
//! import; GLB scene traversal additionally visits at most
//! 16,384 nodes.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::document::OpError;
use crate::material::Material;
use crate::mesh::{Face, Mesh, MorphTarget};
use crate::skin::{
    AnimPath, AnimTarget, AnimValues, Animation, Channel, Interpolation, Joint, Skeleton,
    check_channel_shape, mat_from_col_major, mat_gltf_to_crate, mat_inverse, mat_to_col_major,
    trs_gltf_to_crate,
};
use crate::texture::{GlbImage, GlbSampler, TextureRef};

pub const MAX_IMPORT_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_IMPORT_FACES: usize = 200_000;
const MAX_NODE_VISITS: usize = 16_384;

fn refused(msg: impl Into<String>) -> OpError {
    OpError::Refused(msg.into())
}

fn check_budget(bytes: usize, faces: usize) -> Result<(), OpError> {
    if bytes > MAX_IMPORT_BYTES {
        return Err(refused(format!(
            "import refused: input is {bytes} bytes, over the 32 MiB budget"
        )));
    }
    if faces > MAX_IMPORT_FACES {
        return Err(refused(format!(
            "import refused: {faces} faces, over the 200,000-face budget"
        )));
    }
    Ok(())
}

/// Weld key: exact IEEE-754 bit patterns of the coordinates.
type WeldKey = (u64, u64, u64);

fn weld_key(p: [f64; 3]) -> WeldKey {
    (p[0].to_bits(), p[1].to_bits(), p[2].to_bits())
}

/// Incremental vertex welder shared by the importers.
struct Welder {
    verts: Vec<[f64; 3]>,
    index: BTreeMap<WeldKey, u32>,
}

impl Welder {
    fn new() -> Welder {
        Welder {
            verts: Vec::new(),
            index: BTreeMap::new(),
        }
    }

    fn push(&mut self, p: [f64; 3]) -> u32 {
        let key = weld_key(p);
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let i = self.verts.len() as u32;
        self.verts.push(p);
        self.index.insert(key, i);
        i
    }
}

// ----------------------------------------------------------------
// OBJ
// ----------------------------------------------------------------

/// Parse Wavefront OBJ text into a single mesh. `v` lines
/// define vertices; `vt` lines define texture coordinates;
/// `f` lines define faces, fan-triangulated when they have
/// more than three corners. Face tokens may be `i`, `i/j`,
/// `i//k` or `i/j/k` (normal indices are ignored). Corners
/// weld on (position, uv) when the file carries `vt` data,
/// so a UV seam at a shared position survives as split
/// vertices; a corner without a `vt` index in a file that
/// has them takes UV (0, 0). Negative indices count back
/// from the most recently defined entry. All other lines
/// (`o`, `g`, `vn`, `usemtl`, ...) are ignored, so
/// multi-object files merge into one mesh. Malformed lines
/// and out-of-range indices are named refusals.
pub fn load_obj(text: &str) -> Result<Mesh, OpError> {
    check_budget(text.len(), 0)?;
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut texcoords: Vec<[f32; 2]> = Vec::new();
    // Corner welder on (position bits, uv bits).
    let mut weld: BTreeMap<crate::mesh::UvWeldKey, u32> = BTreeMap::new();
    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut saw_uv = false;
    let mut faces: Vec<Face> = Vec::new();
    let resolve = |raw_idx: i64, n: usize| -> Option<usize> {
        let n = n as i64;
        let resolved = if raw_idx > 0 {
            raw_idx - 1
        } else if raw_idx < 0 {
            n + raw_idx
        } else {
            -1
        };
        if resolved < 0 || resolved >= n {
            None
        } else {
            Some(resolved as usize)
        }
    };
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        let kind = fields.next().unwrap_or("");
        match kind {
            "v" => {
                let mut p = [0.0f64; 3];
                for axis in p.iter_mut() {
                    let tok = fields.next().ok_or_else(|| {
                        refused(format!("OBJ line {}: `v` needs 3 coordinates", lineno + 1))
                    })?;
                    *axis = tok.parse::<f64>().map_err(|_| {
                        refused(format!("OBJ line {}: bad coordinate {tok:?}", lineno + 1))
                    })?;
                }
                if !p.iter().all(|c| c.is_finite()) {
                    return Err(refused(format!(
                        "OBJ line {}: non-finite coordinate",
                        lineno + 1
                    )));
                }
                positions.push(p);
            }
            "vt" => {
                let mut t = [0.0f32; 2];
                for axis in t.iter_mut() {
                    let tok = fields.next().ok_or_else(|| {
                        refused(format!("OBJ line {}: `vt` needs 2 coordinates", lineno + 1))
                    })?;
                    *axis = tok.parse::<f32>().map_err(|_| {
                        refused(format!("OBJ line {}: bad texcoord {tok:?}", lineno + 1))
                    })?;
                }
                if !t.iter().all(|c| c.is_finite()) {
                    return Err(refused(format!(
                        "OBJ line {}: non-finite texcoord",
                        lineno + 1
                    )));
                }
                texcoords.push(t);
            }
            "f" => {
                let mut corners: Vec<u32> = Vec::new();
                for tok in fields {
                    let mut parts = tok.split('/');
                    let head = parts.next().unwrap_or("");
                    let raw_idx = head.parse::<i64>().map_err(|_| {
                        refused(format!("OBJ line {}: bad face index {tok:?}", lineno + 1))
                    })?;
                    let Some(pi) = resolve(raw_idx, positions.len()) else {
                        return Err(refused(format!(
                            "OBJ line {}: vertex index {raw_idx} out of range ({} vertices)",
                            lineno + 1,
                            positions.len()
                        )));
                    };
                    let uv = match parts.next() {
                        Some(s) if !s.is_empty() => {
                            let raw_t = s.parse::<i64>().map_err(|_| {
                                refused(format!(
                                    "OBJ line {}: bad texcoord index {tok:?}",
                                    lineno + 1
                                ))
                            })?;
                            let Some(ti) = resolve(raw_t, texcoords.len()) else {
                                return Err(refused(format!(
                                    "OBJ line {}: texcoord index {raw_t} out of range ({} texcoords)",
                                    lineno + 1,
                                    texcoords.len()
                                )));
                            };
                            Some(texcoords[ti])
                        }
                        _ => None,
                    };
                    if uv.is_some() {
                        saw_uv = true;
                    }
                    let p = positions[pi];
                    let key = (
                        [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()],
                        uv.map(|t| (t[0].to_bits(), t[1].to_bits())),
                    );
                    let idx = *weld.entry(key).or_insert_with(|| {
                        let id = verts.len() as u32;
                        verts.push(p);
                        uvs.push(uv.unwrap_or([0.0, 0.0]));
                        id
                    });
                    corners.push(idx);
                }
                if corners.len() < 3 {
                    return Err(refused(format!(
                        "OBJ line {}: face has fewer than 3 corners",
                        lineno + 1
                    )));
                }
                for i in 1..corners.len() - 1 {
                    faces.push(Face::new([corners[0], corners[i], corners[i + 1]]));
                    check_budget(text.len(), faces.len())?;
                }
            }
            _ => {} // vn, o, g, s, usemtl, mtllib, ...: ignored
        }
    }
    Ok(Mesh {
        verts,
        faces,
        materials: Vec::new(),
        uvs: if saw_uv { Some(uvs) } else { None },
        uvs1: None,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    })
}

// ----------------------------------------------------------------
// STL
// ----------------------------------------------------------------

/// Parse STL bytes, binary or ASCII. Binary is recognised by
/// the exact size equation `84 + 50 * count == len` (checked
/// first, because binary headers may themselves start with
/// `solid`); otherwise ASCII is recognised by a leading
/// `solid`. Vertices are welded by exact bits (binary: the
/// `f32` values widened to `f64`).
pub fn load_stl(bytes: &[u8]) -> Result<Mesh, OpError> {
    check_budget(bytes.len(), 0)?;
    if bytes.len() >= 84 {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if 84usize.saturating_add(count.saturating_mul(50)) == bytes.len() {
            return load_stl_binary(bytes, count);
        }
    }
    let head = &bytes[..bytes.len().min(5)];
    if head == b"solid" {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| refused("STL import refused: ASCII STL is not valid UTF-8"))?;
        return load_stl_ascii(text);
    }
    Err(refused(
        "STL import refused: neither binary (size/count mismatch) nor ASCII (no `solid` header)",
    ))
}

fn load_stl_binary(bytes: &[u8], count: usize) -> Result<Mesh, OpError> {
    check_budget(bytes.len(), count)?;
    let mut welder = Welder::new();
    let mut faces = Vec::with_capacity(count);
    let rd = |off: usize| -> f32 {
        f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
    };
    for i in 0..count {
        let base = 84 + i * 50 + 12; // skip the facet normal
        let mut tri = [0u32; 3];
        for (k, slot) in tri.iter_mut().enumerate() {
            let o = base + k * 12;
            let p = [f64::from(rd(o)), f64::from(rd(o + 4)), f64::from(rd(o + 8))];
            if !p.iter().all(|c| c.is_finite()) {
                return Err(refused(format!(
                    "STL import refused: non-finite coordinate in facet {i}"
                )));
            }
            *slot = welder.push(p);
        }
        faces.push(Face::new(tri));
    }
    Ok(Mesh {
        verts: welder.verts,
        faces,
        materials: Vec::new(),
        uvs: None,
        uvs1: None,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    })
}

fn load_stl_ascii(text: &str) -> Result<Mesh, OpError> {
    let mut welder = Welder::new();
    let mut faces: Vec<Face> = Vec::new();
    let mut pending: Vec<u32> = Vec::with_capacity(3);
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if !line.starts_with("vertex") {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() != 4 {
            return Err(refused(format!(
                "STL line {}: `vertex` needs 3 coordinates",
                lineno + 1
            )));
        }
        let mut p = [0.0f64; 3];
        for (axis, tok) in p.iter_mut().zip(fields[1..].iter()) {
            *axis = tok
                .parse::<f64>()
                .map_err(|_| refused(format!("STL line {}: bad coordinate {tok:?}", lineno + 1)))?;
        }
        if !p.iter().all(|c| c.is_finite()) {
            return Err(refused(format!(
                "STL line {}: non-finite coordinate",
                lineno + 1
            )));
        }
        pending.push(welder.push(p));
        if pending.len() == 3 {
            faces.push(Face::new([pending[0], pending[1], pending[2]]));
            pending.clear();
            check_budget(text.len(), faces.len())?;
        }
    }
    if !pending.is_empty() {
        return Err(refused(
            "STL import refused: ASCII file ends mid-facet (vertex count not a multiple of 3)",
        ));
    }
    Ok(Mesh {
        verts: welder.verts,
        faces,
        materials: Vec::new(),
        uvs: None,
        uvs1: None,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    })
}

// ----------------------------------------------------------------
// GLB (binary glTF 2.0)
// ----------------------------------------------------------------

/// Row-major 4x4 matrix, applied to column vectors.
type Mat4 = [[f64; 4]; 4];

const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] =
                a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + a[i][3] * b[3][j];
        }
    }
    out
}

fn mat_apply(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

/// Apply only the linear (rotation/scale) part of `m` to a
/// direction vector — the transform morph deltas undergo
/// (translations do not act on directions).
fn mat_apply_dir(m: &Mat4, d: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * d[0] + m[0][1] * d[1] + m[0][2] * d[2],
        m[1][0] * d[0] + m[1][1] * d[1] + m[1][2] * d[2],
        m[2][0] * d[0] + m[2][1] * d[1] + m[2][2] * d[2],
    ]
}

/// A node's local transform: the `matrix` array (column-major
/// in the file) when present, else composed `T * R * S`.
fn node_local_matrix(node: &Value) -> Mat4 {
    if let Some(arr) = node.get("matrix").and_then(Value::as_array)
        && arr.len() == 16
    {
        let mut m = IDENTITY;
        for col in 0..4 {
            for row in 0..4 {
                m[row][col] = arr[col * 4 + row].as_f64().unwrap_or(0.0);
            }
        }
        // Diagonal defaults lost if the array is short of
        // real values; a zero matrix collapses geometry,
        // which the caller sees as degenerate output rather
        // than a panic.
        return m;
    }
    let get3 = |key: &str, default: [f64; 3]| -> [f64; 3] {
        match node.get(key).and_then(Value::as_array) {
            Some(a) if a.len() == 3 => [
                a[0].as_f64().unwrap_or(default[0]),
                a[1].as_f64().unwrap_or(default[1]),
                a[2].as_f64().unwrap_or(default[2]),
            ],
            _ => default,
        }
    };
    let t = get3("translation", [0.0, 0.0, 0.0]);
    let s = get3("scale", [1.0, 1.0, 1.0]);
    let (qx, qy, qz, qw) = match node.get("rotation").and_then(Value::as_array) {
        Some(a) if a.len() == 4 => (
            a[0].as_f64().unwrap_or(0.0),
            a[1].as_f64().unwrap_or(0.0),
            a[2].as_f64().unwrap_or(0.0),
            a[3].as_f64().unwrap_or(1.0),
        ),
        _ => (0.0, 0.0, 0.0, 1.0),
    };
    // Rotation matrix from a unit quaternion (x, y, z, w).
    let r: Mat4 = [
        [
            1.0 - 2.0 * (qy * qy + qz * qz),
            2.0 * (qx * qy - qz * qw),
            2.0 * (qx * qz + qy * qw),
            0.0,
        ],
        [
            2.0 * (qx * qy + qz * qw),
            1.0 - 2.0 * (qx * qx + qz * qz),
            2.0 * (qy * qz - qx * qw),
            0.0,
        ],
        [
            2.0 * (qx * qz - qy * qw),
            2.0 * (qy * qz + qx * qw),
            1.0 - 2.0 * (qx * qx + qy * qy),
            0.0,
        ],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut scale_m = IDENTITY;
    scale_m[0][0] = s[0];
    scale_m[1][1] = s[1];
    scale_m[2][2] = s[2];
    let mut tr = mat_mul(&r, &scale_m);
    tr[0][3] = t[0];
    tr[1][3] = t[1];
    tr[2][3] = t[2];
    tr
}

/// Typed, bounds-checked reads over the GLB binary chunk.
struct GlbData<'a> {
    root: &'a Value,
    bin: &'a [u8],
}

impl GlbData<'_> {
    fn accessor(&self, idx: usize) -> Result<&Value, OpError> {
        self.root
            .get("accessors")
            .and_then(Value::as_array)
            .and_then(|a| a.get(idx))
            .ok_or_else(|| refused(format!("GLB import refused: no accessor {idx}")))
    }

    /// Raw bytes of one accessor element.
    fn element(&self, acc: &Value, i: usize) -> Result<&[u8], OpError> {
        let view_idx = acc
            .get("bufferView")
            .and_then(Value::as_u64)
            .ok_or_else(|| refused("GLB import refused: accessor without bufferView"))?
            as usize;
        let view = self
            .root
            .get("bufferViews")
            .and_then(Value::as_array)
            .and_then(|a| a.get(view_idx))
            .ok_or_else(|| refused(format!("GLB import refused: no bufferView {view_idx}")))?;
        if view.get("buffer").and_then(Value::as_u64).unwrap_or(0) != 0 {
            return Err(refused(
                "GLB import refused: accessor in a non-GLB buffer (external data not supported)",
            ));
        }
        let comp = acc
            .get("componentType")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let comp_size = match comp {
            5120 | 5121 => 1usize,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => {
                return Err(refused(format!(
                    "GLB import refused: unsupported componentType {comp}"
                )));
            }
        };
        let ncomp = match acc.get("type").and_then(Value::as_str).unwrap_or("") {
            "SCALAR" => 1usize,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => {
                return Err(refused(format!(
                    "GLB import refused: unsupported accessor type {other:?}"
                )));
            }
        };
        let elem_size = comp_size * ncomp;
        let stride = view
            .get("byteStride")
            .and_then(Value::as_u64)
            .map(|s| s as usize)
            .unwrap_or(elem_size);
        if stride < elem_size {
            return Err(refused(
                "GLB import refused: bufferView byteStride smaller than one element",
            ));
        }
        let base = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize
            + acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let off = base + i * stride;
        self.bin
            .get(off..off + elem_size)
            .ok_or_else(|| refused("GLB import refused: accessor read out of bounds"))
    }

    /// Read a `POSITION` accessor: `f32` VEC3 triples.
    /// A sparse accessor is honoured: the base is the dense
    /// accessor when it has a bufferView, otherwise zeros,
    /// with the sparse (index, value) overrides applied —
    /// morph target POSITION accessors are commonly sparse.
    fn positions(&self, idx: usize) -> Result<Vec<[f32; 3]>, OpError> {
        let acc = self.accessor(idx)?.clone();
        if acc.get("componentType").and_then(Value::as_u64) != Some(5126)
            || acc.get("type").and_then(Value::as_str) != Some("VEC3")
        {
            return Err(refused(
                "GLB import refused: POSITION accessor is not float VEC3",
            ));
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut out: Vec<[f32; 3]> = Vec::with_capacity(count);
        if acc.get("bufferView").is_some() {
            for i in 0..count {
                let e = self.element(&acc, i)?;
                out.push([
                    f32::from_le_bytes([e[0], e[1], e[2], e[3]]),
                    f32::from_le_bytes([e[4], e[5], e[6], e[7]]),
                    f32::from_le_bytes([e[8], e[9], e[10], e[11]]),
                ]);
            }
        } else if acc.get("sparse").is_some() {
            out.resize(count, [0.0; 3]);
        } else {
            return Err(refused("GLB import refused: accessor without bufferView"));
        }
        if let Some(sparse) = acc.get("sparse") {
            self.apply_sparse(&acc, sparse, &mut out)?;
        }
        Ok(out)
    }

    /// Apply one accessor's `sparse` overrides to a dense
    /// f32 VEC3 base. The sparse indices/values are
    /// accessor-shaped sub-objects read directly from their
    /// bufferViews.
    fn apply_sparse(
        &self,
        _acc: &Value,
        sparse: &Value,
        out: &mut [[f32; 3]],
    ) -> Result<(), OpError> {
        let count = sparse.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let idx_obj = sparse
            .get("indices")
            .ok_or_else(|| refused("GLB import refused: sparse accessor has no indices"))?;
        let val_obj = sparse
            .get("values")
            .ok_or_else(|| refused("GLB import refused: sparse accessor has no values"))?;
        let idx_view = idx_obj
            .get("bufferView")
            .and_then(Value::as_u64)
            .ok_or_else(|| refused("GLB import refused: sparse indices have no bufferView"))?
            as usize;
        let idx_off = idx_obj
            .get("byteOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let idx_comp = idx_obj
            .get("componentType")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let idx_bytes = self.buffer_view_bytes(idx_view)?;
        let val_view = val_obj
            .get("bufferView")
            .and_then(Value::as_u64)
            .ok_or_else(|| refused("GLB import refused: sparse values have no bufferView"))?
            as usize;
        let val_off = val_obj
            .get("byteOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let val_bytes = self.buffer_view_bytes(val_view)?;
        let idx_size = match idx_comp {
            5121 => 1,
            5123 => 2,
            5125 => 4,
            _ => {
                return Err(refused(format!(
                    "GLB import refused: sparse index componentType {idx_comp} is not unsigned"
                )));
            }
        };
        for i in 0..count {
            let at = idx_off + i * idx_size;
            let raw = idx_bytes
                .get(at..at + idx_size)
                .ok_or_else(|| refused("GLB import refused: sparse index read out of bounds"))?;
            let mut padded = [0u8; 4];
            padded[..idx_size].copy_from_slice(raw);
            let target = match idx_comp {
                5121 => usize::from(padded[0]),
                5123 => usize::from(u16::from_le_bytes([padded[0], padded[1]])),
                _ => u32::from_le_bytes(padded) as usize,
            };
            let vat = val_off + i * 12;
            let vraw = val_bytes
                .get(vat..vat + 12)
                .ok_or_else(|| refused("GLB import refused: sparse value read out of bounds"))?;
            let value = [
                f32::from_le_bytes([vraw[0], vraw[1], vraw[2], vraw[3]]),
                f32::from_le_bytes([vraw[4], vraw[5], vraw[6], vraw[7]]),
                f32::from_le_bytes([vraw[8], vraw[9], vraw[10], vraw[11]]),
            ];
            let n = out.len();
            let slot = out.get_mut(target).ok_or_else(|| {
                refused(format!(
                    "GLB import refused: sparse index {target} out of range ({n} elements)"
                ))
            })?;
            *slot = value;
        }
        Ok(())
    }

    /// Read a `TEXCOORD_n` accessor: `f32` VEC2 pairs, or
    /// normalised `u8`/`u16` VEC2 pairs (glTF permits integer
    /// texcoords only in normalised form). `set` names the
    /// attribute in refusals (`TEXCOORD_0`, `TEXCOORD_1`).
    fn texcoords(&self, idx: usize, set: &str) -> Result<Vec<[f32; 2]>, OpError> {
        let acc = self.accessor(idx)?;
        if acc.get("type").and_then(Value::as_str) != Some("VEC2") {
            return Err(refused(format!(
                "GLB import refused: {set} accessor is not VEC2"
            )));
        }
        let comp = acc
            .get("componentType")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let normalized = acc.get("normalized").and_then(Value::as_bool) == Some(true);
        if comp != 5126 && !normalized {
            return Err(refused(format!(
                "GLB import refused: {set} componentType {comp} is neither float nor normalised integer"
            )));
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let e = self.element(acc, i)?;
            let pair: [f32; 2] = match comp {
                5126 => [
                    f32::from_le_bytes([e[0], e[1], e[2], e[3]]),
                    f32::from_le_bytes([e[4], e[5], e[6], e[7]]),
                ],
                5121 => [f32::from(e[0]) / 255.0, f32::from(e[1]) / 255.0],
                5123 => [
                    f32::from(u16::from_le_bytes([e[0], e[1]])) / 65535.0,
                    f32::from(u16::from_le_bytes([e[2], e[3]])) / 65535.0,
                ],
                _ => {
                    return Err(refused(format!(
                        "GLB import refused: {set} componentType {comp} unsupported"
                    )));
                }
            };
            if !pair.iter().all(|c| c.is_finite()) {
                return Err(refused(format!(
                    "GLB import refused: non-finite {set} value"
                )));
            }
            out.push(pair);
        }
        Ok(out)
    }

    /// Read an inverse-bind-matrix accessor: `f32` MAT4
    /// elements, returned as column-major `f64` arrays in the
    /// file's own (glTF) space — the caller conjugates them
    /// into crate space.
    fn mat4s(&self, idx: usize) -> Result<Vec<[f64; 16]>, OpError> {
        let acc = self.accessor(idx)?;
        if acc.get("componentType").and_then(Value::as_u64) != Some(5126)
            || acc.get("type").and_then(Value::as_str) != Some("MAT4")
        {
            return Err(refused(
                "GLB import refused: inverseBindMatrices accessor is not float MAT4",
            ));
        }
        if acc.get("sparse").is_some() {
            return Err(refused(
                "GLB import refused: sparse inverseBindMatrices are not supported",
            ));
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let e = self.element(acc, i)?;
            let mut m = [0.0f64; 16];
            for (k, slot) in m.iter_mut().enumerate() {
                *slot = f64::from(f32::from_le_bytes([
                    e[k * 4],
                    e[k * 4 + 1],
                    e[k * 4 + 2],
                    e[k * 4 + 3],
                ]));
            }
            out.push(m);
        }
        Ok(out)
    }

    /// Read a `JOINTS_0` accessor: `u8` or `u16` VEC4 rows,
    /// widened to `u16`.
    fn joints_attr(&self, idx: usize) -> Result<Vec<[u16; 4]>, OpError> {
        let acc = self.accessor(idx)?;
        if acc.get("type").and_then(Value::as_str) != Some("VEC4") {
            return Err(refused(
                "GLB import refused: JOINTS_0 accessor is not VEC4",
            ));
        }
        let comp = acc
            .get("componentType")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if comp != 5121 && comp != 5123 {
            return Err(refused(format!(
                "GLB import refused: JOINTS_0 componentType {comp} is not unsigned byte/short"
            )));
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let e = self.element(acc, i)?;
            let row: [u16; 4] = match comp {
                5121 => [
                    u16::from(e[0]),
                    u16::from(e[1]),
                    u16::from(e[2]),
                    u16::from(e[3]),
                ],
                _ => [
                    u16::from_le_bytes([e[0], e[1]]),
                    u16::from_le_bytes([e[2], e[3]]),
                    u16::from_le_bytes([e[4], e[5]]),
                    u16::from_le_bytes([e[6], e[7]]),
                ],
            };
            out.push(row);
        }
        Ok(out)
    }

    /// Read a `WEIGHTS_0` accessor: `f32` VEC4 rows, or
    /// normalised integer VEC4 rows decoded per the glTF
    /// normalisation rules (unsigned: v / max; signed:
    /// max(v / max, -1)).
    fn weights_attr(&self, idx: usize) -> Result<Vec<[f32; 4]>, OpError> {
        let acc = self.accessor(idx)?;
        if acc.get("type").and_then(Value::as_str) != Some("VEC4") {
            return Err(refused(
                "GLB import refused: WEIGHTS_0 accessor is not VEC4",
            ));
        }
        let comp = acc
            .get("componentType")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let normalized = acc.get("normalized").and_then(Value::as_bool) == Some(true);
        if comp != 5126 && !normalized {
            return Err(refused(format!(
                "GLB import refused: WEIGHTS_0 componentType {comp} is neither float nor normalised integer"
            )));
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let e = self.element(acc, i)?;
            let row: [f32; 4] = match comp {
                5126 => [
                    f32::from_le_bytes([e[0], e[1], e[2], e[3]]),
                    f32::from_le_bytes([e[4], e[5], e[6], e[7]]),
                    f32::from_le_bytes([e[8], e[9], e[10], e[11]]),
                    f32::from_le_bytes([e[12], e[13], e[14], e[15]]),
                ],
                5121 => [
                    f32::from(e[0]) / 255.0,
                    f32::from(e[1]) / 255.0,
                    f32::from(e[2]) / 255.0,
                    f32::from(e[3]) / 255.0,
                ],
                5123 => [
                    f32::from(u16::from_le_bytes([e[0], e[1]])) / 65535.0,
                    f32::from(u16::from_le_bytes([e[2], e[3]])) / 65535.0,
                    f32::from(u16::from_le_bytes([e[4], e[5]])) / 65535.0,
                    f32::from(u16::from_le_bytes([e[6], e[7]])) / 65535.0,
                ],
                5120 => [
                    (f32::from(e[0] as i8) / 127.0).max(-1.0),
                    (f32::from(e[1] as i8) / 127.0).max(-1.0),
                    (f32::from(e[2] as i8) / 127.0).max(-1.0),
                    (f32::from(e[3] as i8) / 127.0).max(-1.0),
                ],
                5122 => {
                    let s = |b: &[u8]| (f32::from(i16::from_le_bytes([b[0], b[1]])) / 32767.0).max(-1.0);
                    [
                        s(&e[0..2]),
                        s(&e[2..4]),
                        s(&e[4..6]),
                        s(&e[6..8]),
                    ]
                }
                _ => {
                    return Err(refused(format!(
                        "GLB import refused: WEIGHTS_0 componentType {comp} unsupported"
                    )));
                }
            };
            if !row.iter().all(|c| c.is_finite()) {
                return Err(refused("GLB import refused: non-finite WEIGHTS_0 value"));
            }
            out.push(row);
        }
        Ok(out)
    }

    /// Read a float accessor as flat values plus its
    /// component count (animation samplers): SCALAR, VEC3 or
    /// VEC4 of `f32`. Any other shape refuses by name —
    /// animation data is float by spec.
    fn floats(&self, idx: usize, what: &str) -> Result<(Vec<f32>, usize), OpError> {
        let acc = self.accessor(idx)?;
        if acc.get("componentType").and_then(Value::as_u64) != Some(5126) {
            return Err(refused(format!(
                "GLB import refused: {what} accessor is not float"
            )));
        }
        let ncomp = match acc.get("type").and_then(Value::as_str).unwrap_or("") {
            "SCALAR" => 1usize,
            "VEC3" => 3,
            "VEC4" => 4,
            other => {
                return Err(refused(format!(
                    "GLB import refused: {what} accessor type {other:?} is not SCALAR/VEC3/VEC4"
                )));
            }
        };
        if acc.get("sparse").is_some() {
            return Err(refused(format!(
                "GLB import refused: sparse {what} accessors are not supported"
            )));
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(count * ncomp);
        for i in 0..count {
            let e = self.element(acc, i)?;
            for k in 0..ncomp {
                out.push(f32::from_le_bytes([
                    e[k * 4],
                    e[k * 4 + 1],
                    e[k * 4 + 2],
                    e[k * 4 + 3],
                ]));
            }
        }
        Ok((out, ncomp))
    }

    /// The raw bytes a bufferView covers (buffer 0 only).
    fn buffer_view_bytes(&self, view_idx: usize) -> Result<&[u8], OpError> {        let view = self
            .root
            .get("bufferViews")
            .and_then(Value::as_array)
            .and_then(|a| a.get(view_idx))
            .ok_or_else(|| refused(format!("GLB import refused: no bufferView {view_idx}")))?;
        if view.get("buffer").and_then(Value::as_u64).unwrap_or(0) != 0 {
            return Err(refused(
                "GLB import refused: image in a non-GLB buffer (external data not supported)",
            ));
        }
        let off = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let len = view.get("byteLength").and_then(Value::as_u64).unwrap_or(0) as usize;
        self.bin
            .get(off..off + len)
            .ok_or_else(|| refused("GLB import refused: bufferView read out of bounds"))
    }

    /// Read an index accessor (`u8`/`u16`/`u32` SCALAR), or
    /// synthesise sequential indices when `idx` is `None`.
    fn indices(&self, idx: Option<usize>, count: usize) -> Result<Vec<u32>, OpError> {
        let Some(idx) = idx else {
            return Ok((0..count as u32).collect());
        };
        let acc = self.accessor(idx)?;
        let comp = acc
            .get("componentType")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let n = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let e = self.element(acc, i)?;
            let v = match comp {
                5121 => u32::from(e[0]),
                5123 => u32::from(u16::from_le_bytes([e[0], e[1]])),
                5125 => u32::from_le_bytes([e[0], e[1], e[2], e[3]]),
                _ => {
                    return Err(refused(format!(
                        "GLB import refused: index componentType {comp} is not unsigned"
                    )));
                }
            };
            out.push(v);
        }
        Ok(out)
    }
}

/// The document-level texture data of one GLB file: the
/// image table and sampler table every material slot indexes
/// into.
struct TextureTables {
    images: Vec<GlbImage>,
    samplers: Vec<GlbSampler>,
}

/// Parse the file's `images` and `samplers` arrays. Images
/// must be embedded in the BIN chunk via `bufferView` — an
/// external `uri` image refuses by name (fail-closed, never
/// a silent drop). Image bytes are magic-validated by
/// [`GlbImage::new`]; a declared `mimeType` that disagrees
/// with the bytes refuses the same way.
fn glb_texture_tables(data: &GlbData<'_>) -> Result<TextureTables, OpError> {
    let mut images = Vec::new();
    if let Some(arr) = data.root.get("images").and_then(Value::as_array) {
        for (i, img) in arr.iter().enumerate() {
            if img.get("uri").is_some() {
                return Err(refused(format!(
                    "GLB import refused: image {i} uses an external uri (only BIN-embedded images are supported)"
                )));
            }
            let Some(view_idx) = img.get("bufferView").and_then(Value::as_u64) else {
                return Err(refused(format!(
                    "GLB import refused: image {i} has neither bufferView nor uri"
                )));
            };
            let bytes = data.buffer_view_bytes(view_idx as usize)?.to_vec();
            let name = img.get("name").and_then(Value::as_str).unwrap_or("");
            let mime = img.get("mimeType").and_then(Value::as_str);
            images.push(GlbImage::new(name, mime, bytes).map_err(|e| match e {
                OpError::Refused(m) => refused(format!("GLB import refused: image {i}: {m}")),
                other => other,
            })?);
        }
    }
    let mut samplers = Vec::new();
    if let Some(arr) = data.root.get("samplers").and_then(Value::as_array) {
        for s in arr {
            let u32_of = |key: &str| s.get(key).and_then(Value::as_u64).map(|v| v as u32);
            samplers.push(GlbSampler {
                name: s
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                mag_filter: u32_of("magFilter"),
                min_filter: u32_of("minFilter"),
                wrap_s: u32_of("wrapS").unwrap_or(10497),
                wrap_t: u32_of("wrapT").unwrap_or(10497),
            });
        }
    }
    Ok(TextureTables { images, samplers })
}

/// The document-level skin data of one GLB file: the
/// skeleton table plus, for animation targeting, the map
/// from a joint's node index to (skin index, joint index).
struct SkinTables {
    skeletons: Vec<Skeleton>,
    joint_of_node: BTreeMap<usize, (usize, usize)>,
}

/// A node's local TRS as stored (glTF space), refusing a
/// `matrix` node by name: a matrix cannot be decomposed
/// back into TRS reliably, and joint data must round-trip
/// as TRS.
fn node_trs(node: &Value, what: &str) -> Result<([f64; 3], [f64; 4], [f64; 3]), OpError> {
    if node.get("matrix").is_some() {
        return Err(refused(format!(
            "GLB import refused: {what} uses a matrix transform (joint nodes must carry translation/rotation/scale)"
        )));
    }
    let get = |key: &str, default: &[f64]| -> [f64; 4] {
        let mut out = [0.0; 4];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = node
                .get(key)
                .and_then(Value::as_array)
                .and_then(|a| a.get(i))
                .and_then(Value::as_f64)
                .unwrap_or(default[i]);
        }
        out
    };
    let t4 = get("translation", &[0.0, 0.0, 0.0, 0.0]);
    let r = get("rotation", &[0.0, 0.0, 0.0, 1.0]);
    let s4 = get("scale", &[1.0, 1.0, 1.0, 0.0]);
    Ok(([t4[0], t4[1], t4[2]], r, [s4[0], s4[1], s4[2]]))
}

/// Parse the file's `skins` array into the skeleton table.
/// Joint local TRS comes from the joint nodes (converted
/// into crate space); inverse bind matrices are read and
/// carried (converted likewise), or computed from the joint
/// nodes' bind-pose world matrices when the file omits
/// them. A joint's parent is its node parent when that
/// parent is itself a joint of the same skin, else `None`.
fn glb_skins(data: &GlbData<'_>, nodes: &[Value]) -> Result<SkinTables, OpError> {
    // Node parent map from the children arrays.
    let mut parent_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for c in children.iter().filter_map(Value::as_u64) {
                parent_of.insert(c as usize, i);
            }
        }
    }
    let mut skeletons: Vec<Skeleton> = Vec::new();
    let mut joint_of_node: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let Some(skins) = data.root.get("skins").and_then(Value::as_array) else {
        return Ok(SkinTables {
            skeletons,
            joint_of_node,
        });
    };
    for (si, skin) in skins.iter().enumerate() {
        let Some(joint_nodes) = skin.get("joints").and_then(Value::as_array) else {
            return Err(refused(format!(
                "GLB import refused: skin {si} has no joints array"
            )));
        };
        if joint_nodes.is_empty() {
            return Err(refused(format!(
                "GLB import refused: skin {si} has an empty joints array"
            )));
        }
        let joint_nodes: Vec<usize> = joint_nodes
            .iter()
            .map(|v| {
                v.as_u64().map(|n| n as usize).ok_or_else(|| {
                    refused(format!("GLB import refused: skin {si} has a non-index joint"))
                })
            })
            .collect::<Result<_, _>>()?;
        for &jn in &joint_nodes {
            if jn >= nodes.len() {
                return Err(refused(format!(
                    "GLB import refused: skin {si} references missing joint node {jn}"
                )));
            }
        }
        // Inverse bind matrices: carried when present
        // (count must match the joint count), else computed
        // from bind-pose world matrices.
        let ibms: Vec<[f64; 16]> = match skin.get("inverseBindMatrices").and_then(Value::as_u64) {
            Some(acc) => {
                let raw = data.mat4s(acc as usize)?;
                if raw.len() != joint_nodes.len() {
                    return Err(refused(format!(
                        "GLB import refused: skin {si} has {} inverse bind matrices for {} joints",
                        raw.len(),
                        joint_nodes.len()
                    )));
                }
                raw.iter()
                    .map(|m| mat_to_col_major(&mat_gltf_to_crate(&mat_from_col_major(m))))
                    .collect()
            }
            None => {
                let mut out = Vec::with_capacity(joint_nodes.len());
                for &jn in &joint_nodes {
                    // World matrix in glTF space, composed
                    // up the node's ancestor chain.
                    let mut chain: Vec<usize> = Vec::new();
                    let mut cur = Some(jn);
                    while let Some(n) = cur {
                        if chain.contains(&n) {
                            return Err(refused(format!(
                                "GLB import refused: node hierarchy has a cycle at node {n}"
                            )));
                        }
                        chain.push(n);
                        cur = parent_of.get(&n).copied();
                    }
                    let mut world = IDENTITY;
                    for &n in chain.iter().rev() {
                        world = mat_mul(&world, &node_local_matrix(&nodes[n]));
                    }
                    let Some(inv) = mat_inverse(&world) else {
                        return Err(refused(format!(
                            "GLB import refused: joint node {jn} has a singular bind-pose world matrix (cannot compute its inverse bind matrix)"
                        )));
                    };
                    out.push(mat_to_col_major(&mat_gltf_to_crate(&inv)));
                }
                out
            }
        };
        let mut joints: Vec<Joint> = Vec::with_capacity(joint_nodes.len());
        for (ji, &jn) in joint_nodes.iter().enumerate() {
            let node = &nodes[jn];
            let label = node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("unnamed");
            let (t, r, s) = node_trs(node, &format!("joint node {jn} ('{label}')"))?;
            let (t, r, s) = trs_gltf_to_crate(t, r, s);
            let parent = parent_of
                .get(&jn)
                .and_then(|p| joint_nodes.iter().position(|n| n == p))
                .map(|p| p as u32);
            joints.push(Joint {
                name: if label == "unnamed" && node.get("name").is_none() {
                    format!("joint_{jn}")
                } else {
                    label.to_string()
                },
                parent,
                translation: t,
                rotation: r,
                scale: s,
                inverse_bind: Some(ibms[ji]),
            });
            joint_of_node.entry(jn).or_insert((si, ji));
        }
        skeletons.push(Skeleton {
            name: skin
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("skeleton_{si}")),
            joints,
        });
    }
    Ok(SkinTables {
        skeletons,
        joint_of_node,
    })
}

/// Parse the file's `animations` array. Channel targets
/// resolve through the walk's results: a joint node becomes
/// a joint target, a node that produced a part becomes a
/// part target (or a morph-weights target for the weights
/// path). A channel targeting a node that maps to neither
/// refuses by name — fail-closed, never a silent drop.
/// Sampled values convert into crate space: translations
/// by the axis point map, rotations by quaternion
/// conjugation, scales by the axis swap; weights pass
/// through unchanged.
fn glb_animations(
    data: &GlbData<'_>,
    skins: &SkinTables,
    skeletons: &[Skeleton],
    node_parts: &BTreeMap<usize, String>,
    parts: &[(String, Mesh)],
) -> Result<Vec<Animation>, OpError> {
    let Some(anims) = data.root.get("animations").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let part_by_name: BTreeMap<&str, &Mesh> =
        parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let mut out: Vec<Animation> = Vec::with_capacity(anims.len());
    for (ai, anim) in anims.iter().enumerate() {
        let name = anim
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("anim_{ai}"));
        let samplers = anim
            .get("samplers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut channels: Vec<Channel> = Vec::new();
        let chan_arr = anim
            .get("channels")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for (ci, chan) in chan_arr.iter().enumerate() {
            let sampler_idx = chan
                .get("sampler")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    refused(format!(
                        "GLB import refused: animation '{name}' channel {ci} has no sampler"
                    ))
                })? as usize;
            let sampler = samplers.get(sampler_idx).ok_or_else(|| {
                refused(format!(
                    "GLB import refused: animation '{name}' channel {ci} references missing sampler {sampler_idx}"
                ))
            })?;
            let target_obj = chan.get("target").ok_or_else(|| {
                refused(format!(
                    "GLB import refused: animation '{name}' channel {ci} has no target"
                ))
            })?;
            let node_idx = target_obj
                .get("node")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    refused(format!(
                        "GLB import refused: animation '{name}' channel {ci} target has no node"
                    ))
                })? as usize;
            let path_str = target_obj
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("");
            let path = AnimPath::from_str(path_str).ok_or_else(|| {
                refused(format!(
                    "GLB import refused: animation '{name}' channel {ci} has unknown path {path_str:?}"
                ))
            })?;
            // Resolve the target node.
            let target = if let Some(&(skin_i, joint_i)) = skins.joint_of_node.get(&node_idx) {
                if path == AnimPath::Weights {
                    return Err(refused(format!(
                        "GLB import refused: animation '{name}' channel {ci} targets the weights path on joint node {node_idx} (weights belong on a mesh part)"
                    )));
                }
                let skel = &skeletons[skin_i];
                AnimTarget::Joint(
                    skel.name.clone(),
                    skel.joints[joint_i].name.clone(),
                )
            } else if let Some(part_name) = node_parts.get(&node_idx) {
                if path == AnimPath::Weights {
                    AnimTarget::MorphWeights(part_name.clone())
                } else {
                    AnimTarget::Part(part_name.clone())
                }
            } else {
                return Err(refused(format!(
                    "GLB import refused: animation '{name}' channel {ci} targets node {node_idx}, which is neither a joint nor a mesh part (refusing rather than dropping the channel)"
                )));
            };
            let input = sampler
                .get("input")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    refused(format!(
                        "GLB import refused: animation '{name}' sampler {sampler_idx} has no input"
                    ))
                })? as usize;
            let output = sampler
                .get("output")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    refused(format!(
                        "GLB import refused: animation '{name}' sampler {sampler_idx} has no output"
                    ))
                })? as usize;
            let (times, tcomp) = data.floats(input, "animation time")?;
            if tcomp != 1 {
                return Err(refused(format!(
                    "GLB import refused: animation '{name}' sampler {sampler_idx} input is not SCALAR"
                )));
            }
            let interpolation = match sampler
                .get("interpolation")
                .and_then(Value::as_str)
                .unwrap_or("LINEAR")
            {
                s => Interpolation::from_str(s).ok_or_else(|| {
                    refused(format!(
                        "GLB import refused: animation '{name}' sampler {sampler_idx} has unknown interpolation {s:?}"
                    ))
                })?,
            };
            let (flat, vcomp) = data.floats(output, "animation value")?;
            let factor = interpolation.factor();
            let keys = times.len();
            // Convert values into crate space by kind.
            let (values, weight_count) = match path {
                AnimPath::Translation | AnimPath::Scale => {
                    if vcomp != 3 {
                        return Err(refused(format!(
                            "GLB import refused: animation '{name}' channel {ci} path {} needs VEC3 values",
                            path.as_str()
                        )));
                    }
                    let mut vs: Vec<[f32; 3]> = Vec::with_capacity(flat.len() / 3);
                    for c in flat.as_chunks::<3>().0 {
                        let g = [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])];
                        let converted = if path == AnimPath::Translation {
                            [g[0], -g[2], g[1]]
                        } else {
                            [g[0], g[2], g[1]]
                        };
                        vs.push([
                            converted[0] as f32,
                            converted[1] as f32,
                            converted[2] as f32,
                        ]);
                    }
                    (AnimValues::Vec3s(vs), 0)
                }
                AnimPath::Rotation => {
                    if vcomp != 4 {
                        return Err(refused(format!(
                            "GLB import refused: animation '{name}' channel {ci} path rotation needs VEC4 values"
                        )));
                    }
                    let mut vs: Vec<[f32; 4]> = Vec::with_capacity(flat.len() / 4);
                    for c in flat.as_chunks::<4>().0 {
                        let q = [
                            f64::from(c[0]),
                            f64::from(c[1]),
                            f64::from(c[2]),
                            f64::from(c[3]),
                        ];
                        // Conjugation only (no translation
                        // or scale to convert): reuse the
                        // TRS converter with identity terms.
                        let (_, rq, _) = trs_gltf_to_crate([0.0; 3], q, [1.0; 3]);
                        vs.push([rq[0] as f32, rq[1] as f32, rq[2] as f32, rq[3] as f32]);
                    }
                    (AnimValues::Quats(vs), 0)
                }
                AnimPath::Weights => {
                    if vcomp != 1 {
                        return Err(refused(format!(
                            "GLB import refused: animation '{name}' channel {ci} path weights needs SCALAR values"
                        )));
                    }
                    let denom = keys * factor;
                    if denom == 0 || flat.len() % denom != 0 {
                        return Err(refused(format!(
                            "GLB import refused: animation '{name}' channel {ci} has {} weight values, not a multiple of its {keys} keys",
                            flat.len()
                        )));
                    }
                    let per_key = flat.len() / denom;
                    (AnimValues::Scalars(flat), per_key)
                }
            };
            let channel = Channel {
                target,
                path,
                times,
                values,
                weight_count,
                interpolation,
            };
            check_channel_shape(&channel)?;
            // A weights channel's count must match the part's
            // morph targets.
            if let AnimTarget::MorphWeights(part_name) = &channel.target
                && let Some(mesh) = part_by_name.get(part_name.as_str())
                && mesh.targets.len() != channel.weight_count
            {
                return Err(refused(format!(
                    "GLB import refused: animation '{name}' channel {ci} carries {} weights per key for part '{part_name}', which has {} morph target(s)",
                    channel.weight_count,
                    mesh.targets.len()
                )));
            }
            channels.push(channel);
        }
        out.push(Animation { name, channels });
    }
    Ok(out)
}

/// Resolve one glTF textureInfo object to a [`TextureRef`].
/// Fail-closed (the meshfit idiom): a `texCoord` set above 1
/// and any `KHR_texture_transform` extension refuse by name
/// rather than being silently dropped. Set 1 is accepted
/// here and validated against the referencing mesh after the
/// build (a slot naming set 1 is lawful exactly when the
/// mesh carries TEXCOORD_1; see `load_glb`).
fn glb_texture_info(
    data: &GlbData<'_>,
    tables: &TextureTables,
    info: &Value,
    slot: &str,
) -> Result<TextureRef, OpError> {
    if info
        .get("extensions")
        .and_then(|e| e.get("KHR_texture_transform"))
        .is_some()
    {
        return Err(refused(format!(
            "GLB import refused: {slot} uses KHR_texture_transform (not supported; refusing rather than dropping it)"
        )));
    }
    let tex_coord = info.get("texCoord").and_then(Value::as_u64).unwrap_or(0);
    if tex_coord > 1 {
        return Err(refused(format!(
            "GLB import refused: {slot} uses texCoord set {tex_coord} (only sets 0 and 1 are supported)"
        )));
    }
    let tex_idx = info.get("index").and_then(Value::as_u64).ok_or_else(|| {
        refused(format!(
            "GLB import refused: {slot} textureInfo has no index"
        ))
    })? as usize;
    let tex = data
        .root
        .get("textures")
        .and_then(Value::as_array)
        .and_then(|a| a.get(tex_idx))
        .ok_or_else(|| refused(format!("GLB import refused: no texture {tex_idx}")))?;
    let source = tex.get("source").and_then(Value::as_u64).ok_or_else(|| {
        refused(format!(
            "GLB import refused: texture {tex_idx} has no source"
        ))
    })? as usize;
    if source >= tables.images.len() {
        return Err(refused(format!(
            "GLB import refused: texture {tex_idx} references missing image {source}"
        )));
    }
    let sampler = match tex.get("sampler").and_then(Value::as_u64) {
        Some(s) => {
            let s = s as usize;
            if s >= tables.samplers.len() {
                return Err(refused(format!(
                    "GLB import refused: texture {tex_idx} references missing sampler {s}"
                )));
            }
            Some(s as u32)
        }
        None => None,
    };
    Ok(TextureRef {
        image: source as u32,
        tex_coord: tex_coord as u32,
        sampler,
    })
}

fn glb_material(
    data: &GlbData<'_>,
    tables: &TextureTables,
    value: &Value,
) -> Result<Material, OpError> {
    let mut mat = Material {
        name: value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        base_color: [1.0, 1.0, 1.0, 1.0],
        metallic: 1.0,  // glTF default metallicFactor
        roughness: 1.0, // glTF default roughnessFactor
        emissive: [0.0, 0.0, 0.0],
        emissive_strength: 1.0,
        double_sided: false,
        ..Material::default()
    };
    if let Some(pbr) = value.get("pbrMetallicRoughness") {
        if let Some(f) = pbr.get("baseColorFactor").and_then(Value::as_array) {
            for (i, c) in mat.base_color.iter_mut().enumerate() {
                if let Some(v) = f.get(i).and_then(Value::as_f64) {
                    *c = v as f32;
                }
            }
        }
        if let Some(v) = pbr.get("metallicFactor").and_then(Value::as_f64) {
            mat.metallic = v as f32;
        }
        if let Some(v) = pbr.get("roughnessFactor").and_then(Value::as_f64) {
            mat.roughness = v as f32;
        }
    }
    if let Some(f) = value.get("emissiveFactor").and_then(Value::as_array) {
        for (i, c) in mat.emissive.iter_mut().enumerate() {
            if let Some(v) = f.get(i).and_then(Value::as_f64) {
                *c = v as f32;
            }
        }
    }
    if let Some(v) = value
        .get("extensions")
        .and_then(|e| e.get("KHR_materials_emissive_strength"))
        .and_then(|e| e.get("emissiveStrength"))
        .and_then(Value::as_f64)
    {
        mat.emissive_strength = v as f32;
    }
    if value.get("doubleSided").and_then(Value::as_bool) == Some(true) {
        mat.double_sided = true;
    }
    if let Some(pbr) = value.get("pbrMetallicRoughness") {
        if let Some(info) = pbr.get("baseColorTexture") {
            mat.base_color_map = Some(glb_texture_info(data, tables, info, "baseColorTexture")?);
        }
        if let Some(info) = pbr.get("metallicRoughnessTexture") {
            mat.metallic_roughness_map = Some(glb_texture_info(
                data,
                tables,
                info,
                "metallicRoughnessTexture",
            )?);
        }
    }
    if let Some(info) = value.get("normalTexture") {
        mat.normal_map = Some(glb_texture_info(data, tables, info, "normalTexture")?);
    }
    if let Some(info) = value.get("emissiveTexture") {
        mat.emissive_map = Some(glb_texture_info(data, tables, info, "emissiveTexture")?);
    }
    if let Some(info) = value.get("occlusionTexture") {
        mat.occlusion_map = Some(glb_texture_info(data, tables, info, "occlusionTexture")?);
    }
    Ok(mat)
}

/// A welder on (position, uv, uv1, morph deltas): when a
/// primitive carries TEXCOORD_0 the key includes the UV
/// bits, so a UV seam at a shared position survives as split
/// vertices; without TEXCOORD_0 the key is the position
/// alone, exactly the pre-UV behaviour. TEXCOORD_1 joins the
/// key the same way when present. When the mesh carries
/// morph targets the key additionally includes the corner's
/// per-target delta bits, so two corners that share a
/// position and UV but differ in any delta stay split —
/// deltas are never silently merged away.
/// Weld key: position bits, UV bits when TEXCOORD_0 is
/// present, UV1 bits when TEXCOORD_1 is present, the
/// flattened delta bits when the mesh carries morph
/// targets, and the skin row (joint indices + weight bits)
/// when the mesh is skinned.
type UvKey = (
    WeldKey,
    Option<(u32, u32)>,
    Option<(u32, u32)>,
    Vec<u32>,
    Option<([u16; 4], [u32; 4])>,
);

struct UvWelder {
    verts: Vec<[f64; 3]>,
    uvs: Vec<[f32; 2]>,
    uvs1: Vec<[f32; 2]>,
    joints: Vec<[u16; 4]>,
    skin_weights: Vec<[f32; 4]>,
    /// Per-target welded deltas: `tgt[t][v]` is target `t`'s
    /// delta at welded vertex `v`.
    tgt: Vec<Vec<[f32; 3]>>,
    index: BTreeMap<UvKey, u32>,
}

impl UvWelder {
    fn new(n_targets: usize) -> UvWelder {
        UvWelder {
            verts: Vec::new(),
            uvs: Vec::new(),
            uvs1: Vec::new(),
            joints: Vec::new(),
            skin_weights: Vec::new(),
            tgt: vec![Vec::new(); n_targets],
            index: BTreeMap::new(),
        }
    }

    fn push(
        &mut self,
        p: [f64; 3],
        uv: Option<[f32; 2]>,
        uv1: Option<[f32; 2]>,
        deltas: Option<&[[f32; 3]]>,
        skin_row: Option<([u16; 4], [f32; 4])>,
    ) -> u32 {
        let key = (
            weld_key(p),
            uv.map(|t| (t[0].to_bits(), t[1].to_bits())),
            uv1.map(|t| (t[0].to_bits(), t[1].to_bits())),
            match deltas {
                Some(ds) => ds
                    .iter()
                    .flat_map(|d| [d[0].to_bits(), d[1].to_bits(), d[2].to_bits()])
                    .collect(),
                None => Vec::new(),
            },
            skin_row.map(|(j, w)| {
                (
                    j,
                    [
                        w[0].to_bits(),
                        w[1].to_bits(),
                        w[2].to_bits(),
                        w[3].to_bits(),
                    ],
                )
            }),
        );
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let i = self.verts.len() as u32;
        self.verts.push(p);
        self.uvs.push(uv.unwrap_or([0.0, 0.0]));
        self.uvs1.push(uv1.unwrap_or([0.0, 0.0]));
        if let Some((j, w)) = skin_row {
            self.joints.push(j);
            self.skin_weights.push(w);
        }
        if let Some(ds) = deltas {
            for (t, d) in ds.iter().enumerate() {
                self.tgt[t].push(*d);
            }
        }
        self.index.insert(key, i);
        i
    }
}

/// Build one part mesh from a glTF mesh object's primitives,
/// with world transform `world` applied and Y-up converted to
/// Z-up as `(x, -z, y)`. Non-triangle primitives and
/// primitives without `POSITION` are skipped. TEXCOORD_0 is
/// carried when present (see [`UvWelder`]); a primitive
/// without it in a mesh whose other primitives carry it
/// contributes UV (0, 0) corners.
///
/// Morph targets: each primitive's `targets` POSITION deltas
/// are read (sparse accessors honoured), transformed as
/// directions by the world matrix's linear part, and welded
/// with the corners (see [`UvWelder`]). Target names come
/// from the mesh's `extras.targetNames`; missing names are
/// synthesised `target_N` in order. The mesh's `weights`
/// become the default weights. A target carrying NORMAL or
/// TANGENT deltas has those dropped BY NAME: one note per
/// such target is appended to `notes` (only POSITION deltas
/// are carried in v1) — never a silent drop, never a refusal
/// of the whole import for data the mesh can carry without.
///
/// Skins: when the mesh's node carries a skin, `skin` is
/// `Some((skin index, joint count))` and every included
/// primitive must carry JOINTS_0 + WEIGHTS_0 (a missing pair
/// refuses by name); the rows are validated (joint indices
/// in range, weights non-negative and normalised-or-zero)
/// and welded with the corners. When the node carries no
/// skin but a primitive carries JOINTS_0/WEIGHTS_0 anyway,
/// the arrays are dropped BY NAME in a note.
#[allow(clippy::too_many_arguments)]
fn glb_mesh(
    data: &GlbData<'_>,
    tables: &TextureTables,
    mesh: &Value,
    world: &Mat4,
    skin: Option<(u32, usize)>,
    total_faces: &mut usize,
    notes: &mut Vec<String>,
) -> Result<Mesh, OpError> {
    let primitives = mesh
        .get("primitives")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // Included primitives (triangles with POSITION), in order.
    let included: Vec<&Value> = primitives
        .iter()
        .filter(|prim| {
            prim.get("mode")
                .and_then(Value::as_u64)
                .is_none_or(|mode| mode == 4)
                && prim
                    .get("attributes")
                    .and_then(|a| a.get("POSITION"))
                    .and_then(Value::as_u64)
                    .is_some()
        })
        .collect();

    // ---- morph target preparation (per included primitive) --
    // prim_targets[i] is Some(per-target deltas, per source
    // vertex, already Z-up) when primitive i carries targets.
    let mut target_count = 0usize;
    let mut prim_targets: Vec<Option<Vec<Vec<[f32; 3]>>>> = Vec::with_capacity(included.len());
    // Extra (non-POSITION) delta kinds seen per target index.
    let mut dropped_kinds: Vec<Vec<&str>> = Vec::new();
    for prim in &included {
        let Some(targets_arr) = prim.get("targets").and_then(Value::as_array) else {
            prim_targets.push(None);
            continue;
        };
        if target_count == 0 {
            target_count = targets_arr.len();
        } else if targets_arr.len() != target_count {
            return Err(refused(format!(
                "GLB import refused: primitives of one mesh disagree on morph target count ({} vs {target_count})",
                targets_arr.len()
            )));
        }
        let pos_idx = prim
            .get("attributes")
            .and_then(|a| a.get("POSITION"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let pos_count = data
            .accessor(pos_idx)?
            .get("count")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let mut per_target: Vec<Vec<[f32; 3]>> = Vec::with_capacity(targets_arr.len());
        for (ti, target) in targets_arr.iter().enumerate() {
            for kind in ["NORMAL", "TANGENT"] {
                if target.get(kind).is_some() {
                    if dropped_kinds.len() <= ti {
                        dropped_kinds.resize(ti + 1, Vec::new());
                    }
                    if !dropped_kinds[ti].contains(&kind) {
                        dropped_kinds[ti].push(kind);
                    }
                }
            }
            let Some(d_idx) = target.get("POSITION").and_then(Value::as_u64) else {
                return Err(refused(format!(
                    "GLB import refused: morph target {ti} has no POSITION deltas (only POSITION-carrying targets are supported)"
                )));
            };
            let raw = data.positions(d_idx as usize)?;
            if raw.len() != pos_count {
                return Err(refused(format!(
                    "GLB import refused: morph target {ti} POSITION accessor has {} deltas for {} positions",
                    raw.len(),
                    pos_count
                )));
            }
            per_target.push(
                raw.iter()
                    .map(|d| {
                        let w = mat_apply_dir(
                            world,
                            [f64::from(d[0]), f64::from(d[1]), f64::from(d[2])],
                        );
                        // Normalise -0.0 to 0.0 (the crate's
                        // "zero is 0, never -0" idiom): a
                        // matrix sum washes the sign of zero
                        // out, so signed zeros cannot round-
                        // trip bit-exactly and must not be
                        // treated as data.
                        let z = |v: f32| if v == 0.0 { 0.0 } else { v };
                        [z(w[0] as f32), z(-w[2] as f32), z(w[1] as f32)]
                    })
                    .collect(),
            );
        }
        prim_targets.push(Some(per_target));
    }
    // Target names from extras.targetNames; missing names are
    // synthesised in order; more names than targets refuses.
    let mut target_names: Vec<String> = Vec::with_capacity(target_count);
    if let Some(names) = mesh
        .get("extras")
        .and_then(|e| e.get("targetNames"))
        .and_then(Value::as_array)
    {
        if names.len() > target_count {
            return Err(refused(format!(
                "GLB import refused: extras.targetNames has {} names for {target_count} morph targets",
                names.len()
            )));
        }
        for n in names {
            target_names.push(n.as_str().unwrap_or("").to_string());
        }
    }
    while target_names.len() < target_count {
        target_names.push(format!("target_{}", target_names.len()));
    }
    // Default weights from mesh.weights (absent = all zero =
    // an empty vector in the crate's representation). A
    // weights array SHORTER than the target count is padded
    // with zeros — real exporters ship those (the estate's
    // Solenne fixture carries 36 weights for 57 targets, the
    // missing ones being zero in effect); a LONGER array is
    // corrupt and refuses by name.
    let weights: Vec<f32> = match mesh.get("weights").and_then(Value::as_array) {
        Some(arr) => {
            if arr.len() > target_count {
                return Err(refused(format!(
                    "GLB import refused: mesh.weights has {} entries for {target_count} morph targets (more weights than targets)",
                    arr.len()
                )));
            }
            let mut ws: Vec<f32> = arr
                .iter()
                .map(|v| v.as_f64().unwrap_or(0.0) as f32)
                .collect();
            ws.resize(target_count, 0.0);
            ws
        }
        None => Vec::new(),
    };
    let mesh_label = mesh
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("unnamed");
    for (ti, kinds) in dropped_kinds.iter().enumerate() {
        if !kinds.is_empty() {
            notes.push(format!(
                "GLB import note: morph target {ti} ('{}') on mesh '{mesh_label}': {} deltas dropped (only POSITION deltas are carried)",
                target_names.get(ti).cloned().unwrap_or_default(),
                kinds.join("/"),
            ));
        }
    }

    let mut welder = UvWelder::new(target_count);
    let mut any_uv = false;
    let mut any_uv1 = false;
    let mut skin_note_done = false;
    let mut faces: Vec<Face> = Vec::new();
    let mut materials: Vec<Material> = Vec::new();
    let mut local_mat: BTreeMap<usize, u32> = BTreeMap::new();

    for (pi, prim) in included.iter().enumerate() {
        let pos_idx = prim
            .get("attributes")
            .and_then(|a| a.get("POSITION"))
            .and_then(Value::as_u64)
            .unwrap() as usize;
        let positions = data.positions(pos_idx)?;
        let texcoords = match prim
            .get("attributes")
            .and_then(|a| a.get("TEXCOORD_0"))
            .and_then(Value::as_u64)
        {
            Some(t) => {
                any_uv = true;
                Some(data.texcoords(t as usize, "TEXCOORD_0")?)
            }
            None => None,
        };
        let texcoords1 = match prim
            .get("attributes")
            .and_then(|a| a.get("TEXCOORD_1"))
            .and_then(Value::as_u64)
        {
            Some(t) => {
                any_uv1 = true;
                Some(data.texcoords(t as usize, "TEXCOORD_1")?)
            }
            None => None,
        };
        // Skin attributes for this primitive: required as a
        // pair when the mesh's node is skinned, validated
        // against the skeleton's joint count and the weight
        // discipline; dropped by name (one note per mesh)
        // when the node carries no skin.
        let skin_attrs: Option<(Vec<[u16; 4]>, Vec<[f32; 4]>)> = match skin {
            Some((_, joint_count)) => {
                let j_idx = prim
                    .get("attributes")
                    .and_then(|a| a.get("JOINTS_0"))
                    .and_then(Value::as_u64);
                let w_idx = prim
                    .get("attributes")
                    .and_then(|a| a.get("WEIGHTS_0"))
                    .and_then(Value::as_u64);
                let (Some(j), Some(w)) = (j_idx, w_idx) else {
                    return Err(refused(format!(
                        "GLB import refused: skinned mesh '{mesh_label}' has a primitive without JOINTS_0/WEIGHTS_0 (a skinned mesh's primitives must all carry skin attributes)"
                    )));
                };
                let js = data.joints_attr(j as usize)?;
                let ws = data.weights_attr(w as usize)?;
                if js.len() != positions.len() || ws.len() != positions.len() {
                    return Err(refused(format!(
                        "GLB import refused: skin attributes of mesh '{mesh_label}' have {}/{} rows for {} positions",
                        js.len(),
                        ws.len(),
                        positions.len()
                    )));
                }
                for (vi, row) in js.iter().enumerate() {
                    for &j in row {
                        if (j as usize) >= joint_count {
                            return Err(refused(format!(
                                "GLB import refused: JOINTS_0 row {vi} of mesh '{mesh_label}' references joint {j}, but its skin has {joint_count} joints"
                            )));
                        }
                    }
                }
                for (vi, row) in ws.iter().enumerate() {
                    if row.iter().any(|c| *c < 0.0) {
                        return Err(refused(format!(
                            "GLB import refused: WEIGHTS_0 row {vi} of mesh '{mesh_label}' has a negative weight"
                        )));
                    }
                    let sum: f32 = row.iter().sum();
                    if sum != 0.0 && (sum - 1.0).abs() > 1e-3 {
                        return Err(refused(format!(
                            "GLB import refused: WEIGHTS_0 row {vi} of mesh '{mesh_label}' sums to {sum}, not 1 (rows must be normalised, or all zero for an unbound vertex)"
                        )));
                    }
                }
                Some((js, ws))
            }
            None => {
                if !skin_note_done
                    && (prim
                        .get("attributes")
                        .and_then(|a| a.get("JOINTS_0"))
                        .is_some()
                        || prim
                            .get("attributes")
                            .and_then(|a| a.get("WEIGHTS_0"))
                            .is_some())
                {
                    notes.push(format!(
                        "GLB import note: mesh '{mesh_label}' carries JOINTS_0/WEIGHTS_0 but its node has no skin; the skin attributes are dropped"
                    ));
                    skin_note_done = true;
                }
                None
            }
        };
        let idx_acc = prim
            .get("indices")
            .and_then(Value::as_u64)
            .map(|i| i as usize);
        let indices = data.indices(idx_acc, positions.len())?;
        if indices.len() % 3 != 0 {
            return Err(refused(
                "GLB import refused: index count is not a multiple of 3",
            ));
        }
        let face_mat = match prim.get("material").and_then(Value::as_u64) {
            Some(g) => {
                let g = g as usize;
                match local_mat.get(&g).copied() {
                    Some(l) => Some(l),
                    None => {
                        let src = data
                            .root
                            .get("materials")
                            .and_then(Value::as_array)
                            .and_then(|a| a.get(g))
                            .cloned()
                            .unwrap_or(Value::Null);
                        let l = materials.len() as u32;
                        materials.push(glb_material(data, tables, &src)?);
                        local_mat.insert(g, l);
                        Some(l)
                    }
                }
            }
            None => None,
        };
        for tri in indices.as_chunks::<3>().0 {
            let mut verts = [0u32; 3];
            for (k, &ix) in tri.iter().enumerate() {
                let ix = ix as usize;
                let p = positions.get(ix).ok_or_else(|| {
                    refused(format!(
                        "GLB import refused: index {ix} out of range ({} positions)",
                        positions.len()
                    ))
                })?;
                let world_p = mat_apply(world, [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
                // Y-up -> Z-up: (x, -z, y).
                let zup = [world_p[0], -world_p[2], world_p[1]];
                if !zup.iter().all(|c| c.is_finite()) {
                    return Err(refused(
                        "GLB import refused: non-finite transformed position",
                    ));
                }
                let uv = match &texcoords {
                    Some(tc) => Some(*tc.get(ix).ok_or_else(|| {
                        refused(format!(
                            "GLB import refused: index {ix} out of range ({} texcoords)",
                            tc.len()
                        ))
                    })?),
                    None => None,
                };
                let uv1 = match &texcoords1 {
                    Some(tc) => Some(*tc.get(ix).ok_or_else(|| {
                        refused(format!(
                            "GLB import refused: index {ix} out of range ({} texcoords_1)",
                            tc.len()
                        ))
                    })?),
                    None => None,
                };
                // This corner's per-target deltas: the
                // primitive's own, or zeros when the mesh has
                // targets but this primitive carries none.
                let corner_deltas: Option<Vec<[f32; 3]>> = if target_count == 0 {
                    None
                } else {
                    Some(match &prim_targets[pi] {
                        Some(per_target) => per_target.iter().map(|t| t[ix]).collect(),
                        None => vec![[0.0; 3]; target_count],
                    })
                };
                let skin_row = match &skin_attrs {
                    Some((js, ws)) => Some((js[ix], ws[ix])),
                    None => None,
                };
                verts[k] = welder.push(zup, uv, uv1, corner_deltas.as_deref(), skin_row);
            }
            let mut face = Face::new(verts);
            face.mat = face_mat;
            faces.push(face);
            *total_faces += 1;
            check_budget(0, *total_faces)?;
        }
    }
    let targets: Vec<MorphTarget> = target_names
        .into_iter()
        .zip(welder.tgt)
        .map(|(name, pos_deltas)| MorphTarget { name, pos_deltas })
        .collect();
    Ok(Mesh {
        verts: welder.verts,
        faces,
        materials,
        uvs: if any_uv { Some(welder.uvs) } else { None },
        uvs1: if any_uv1 { Some(welder.uvs1) } else { None },
        targets,
        weights,
        skin: skin.map(|(idx, _)| idx),
        joints: if skin.is_some() {
            Some(welder.joints)
        } else {
            None
        },
        skin_weights: if skin.is_some() {
            Some(welder.skin_weights)
        } else {
            None
        },
    })
}

struct GlbWalk<'a> {
    data: GlbData<'a>,
    tables: &'a TextureTables,
    skins: &'a SkinTables,
    nodes: &'a [Value],
    parts: Vec<(String, Mesh)>,
    notes: Vec<String>,
    visits: usize,
    total_faces: usize,
    /// Mesh index -> the skin its nodes bind it to (`None`
    /// for an unskinned use). A mesh used with two different
    /// skins refuses by name: one part value cannot carry
    /// two bindings.
    mesh_skin_use: BTreeMap<usize, Option<u32>>,
    /// Node index -> the part name it produced, for
    /// animation channel targeting.
    node_parts: BTreeMap<usize, String>,
}

impl GlbWalk<'_> {
    fn visit(&mut self, node_idx: usize, parent: &Mat4) -> Result<(), OpError> {
        self.visits += 1;
        if self.visits > MAX_NODE_VISITS {
            return Err(refused(format!(
                "GLB import refused: more than {MAX_NODE_VISITS} node visits"
            )));
        }
        let Some(node) = self.nodes.get(node_idx) else {
            return Err(refused(format!(
                "GLB import refused: node index {node_idx} out of range"
            )));
        };
        let node = node.clone();
        let world = mat_mul(parent, &node_local_matrix(&node));
        if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64) {
            let mesh_idx = mesh_idx as usize;
            let mesh = self
                .data
                .root
                .get("meshes")
                .and_then(Value::as_array)
                .and_then(|a| a.get(mesh_idx))
                .cloned()
                .ok_or_else(|| {
                    refused(format!(
                        "GLB import refused: node references missing mesh {mesh_idx}"
                    ))
                })?;
            // The node's skin, validated against the table.
            let skin_idx: Option<u32> = match node.get("skin").and_then(Value::as_u64) {
                Some(s) => {
                    let s = s as usize;
                    if s >= self.skins.skeletons.len() {
                        return Err(refused(format!(
                            "GLB import refused: node {node_idx} references missing skin {s}"
                        )));
                    }
                    Some(s as u32)
                }
                None => None,
            };
            match self.mesh_skin_use.get(&mesh_idx) {
                Some(&prev) if prev != skin_idx => {
                    return Err(refused(format!(
                        "GLB import refused: mesh {mesh_idx} is used by nodes with different skins ({prev:?} and {skin_idx:?}); one part cannot carry two skin bindings"
                    )));
                }
                _ => {
                    self.mesh_skin_use.insert(mesh_idx, skin_idx);
                }
            }
            // A skinned mesh's geometry is carried in bind
            // space (the glTF skinning model: joint matrices
            // place it; the mesh node's own transform does
            // not bake into it). A non-identity node world is
            // named in a note, never silently baked or
            // silently dropped.
            let (geom_world, skin_arg) = match skin_idx {
                Some(s) => {
                    if world != IDENTITY {
                        let label = node
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("unnamed");
                        self.notes.push(format!(
                            "GLB import note: skinned node '{label}' has a non-identity world transform; its geometry is carried in bind space (the node transform is not baked into skinned geometry)"
                        ));
                    }
                    (
                        IDENTITY,
                        Some((s, self.skins.skeletons[s as usize].joints.len())),
                    )
                }
                None => (world, None),
            };
            let built = glb_mesh(
                &self.data,
                self.tables,
                &mesh,
                &geom_world,
                skin_arg,
                &mut self.total_faces,
                &mut self.notes,
            )?;
            if !built.faces.is_empty() {
                let name = node
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| mesh.get("name").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| format!("part_{}", self.parts.len()));
                self.node_parts.insert(node_idx, name.clone());
                self.parts.push((name, built));
            }
        }
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            let children: Vec<usize> = children
                .iter()
                .filter_map(|c| c.as_u64().map(|v| v as usize))
                .collect();
            for child in children {
                self.visit(child, &world)?;
            }
        }
        Ok(())
    }
}

/// The result of a GLB import: the named parts plus the
/// file's document-level texture tables. Material texture
/// slots in the parts index into `images` / `samplers`
/// directly; a caller landing the parts in a
/// [`crate::document::Document`] that already holds images
/// must offset the slots by the table's prior length (the
/// DSL `load()` does exactly that).
#[derive(Debug)]
pub struct ImportedScene {
    pub parts: Vec<(String, Mesh)>,
    pub images: Vec<GlbImage>,
    pub samplers: Vec<GlbSampler>,
    /// The file's skeleton table. A part's `Mesh::skin`
    /// indexes into it directly.
    pub skeletons: Vec<Skeleton>,
    /// The file's animations, with channel targets resolved
    /// to part names / (skeleton, joint) names.
    pub animations: Vec<Animation>,
    /// Named import notes: data the importer dropped by
    /// name rather than carrying (for example a morph
    /// target's NORMAL deltas — only POSITION deltas are
    /// carried). Never a silent drop: anything not carried
    /// and not refused is named here.
    pub notes: Vec<String>,
}

/// Parse a binary glTF 2.0 (GLB) file into an
/// [`ImportedScene`].
///
/// Node world transforms are baked into the geometry; each
/// node with a mesh becomes one part (its triangle primitives
/// merged, materials carried per face). Positions convert
/// Y-up -> Z-up as `(x, -z, y)` and vertices are welded by
/// exact bits — or by (position, uv, uv1) bits when a
/// primitive carries TEXCOORD_0 / TEXCOORD_1, so UV seams
/// survive. Images, textures and samplers are read into the
/// scene's tables; external `uri` images, texCoord sets
/// above 1, a texCoord set 1 slot on a mesh without
/// TEXCOORD_1, and KHR_texture_transform refuse by name
/// rather than dropping.
///
/// Units: GLB positions are metres by definition. They are
/// returned *as* scene units — applying a scene unit scale on
/// import is the caller's job (the DSL `load()` does it).
pub fn load_glb(bytes: &[u8]) -> Result<ImportedScene, OpError> {
    check_budget(bytes.len(), 0)?;
    if bytes.len() < 12 || &bytes[0..4] != b"glTF" {
        return Err(refused("GLB import refused: missing `glTF` magic"));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(refused(format!(
            "GLB import refused: container version {version}, expected 2"
        )));
    }
    let mut json_bytes: Option<&[u8]> = None;
    let mut bin: &[u8] = &[];
    let mut off = 12usize;
    while off + 8 <= bytes.len() {
        let len = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
            as usize;
        let kind = u32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]);
        let data = bytes
            .get(off + 8..off + 8 + len)
            .ok_or_else(|| refused("GLB import refused: chunk extends past end of file"))?;
        match kind {
            0x4E4F_534A => json_bytes = Some(data), // "JSON"
            0x004E_4942 => bin = data,              // "BIN\0"
            _ => {}                                 // unknown chunk: skip
        }
        off += 8 + len;
    }
    let json_bytes = json_bytes.ok_or_else(|| refused("GLB import refused: no JSON chunk"))?;
    let root: Value = serde_json::from_slice(json_bytes).map_err(|e| {
        refused(format!(
            "GLB import refused: JSON chunk does not parse: {e}"
        ))
    })?;

    let empty: Vec<Value> = Vec::new();
    let nodes = root
        .get("nodes")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let data = GlbData { root: &root, bin };
    let tables = glb_texture_tables(&data)?;
    let skins = glb_skins(&data, nodes)?;

    let mut roots: Vec<usize> = Vec::new();
    if let Some(scenes) = root.get("scenes").and_then(Value::as_array) {
        for scene in scenes {
            if let Some(ns) = scene.get("nodes").and_then(Value::as_array) {
                roots.extend(ns.iter().filter_map(|n| n.as_u64().map(|v| v as usize)));
            }
        }
    }
    if roots.is_empty() {
        roots = (0..nodes.len()).collect();
    }

    let mut walk = GlbWalk {
        data,
        tables: &tables,
        skins: &skins,
        nodes,
        parts: Vec::new(),
        notes: Vec::new(),
        visits: 0,
        total_faces: 0,
        mesh_skin_use: BTreeMap::new(),
        node_parts: BTreeMap::new(),
    };
    if !roots.is_empty() && !nodes.is_empty() {
        for r in roots {
            walk.visit(r, &IDENTITY)?;
        }
    }
    if walk.parts.is_empty() {
        // No scene graph: fall back to bare meshes, identity
        // transform, in array order.
        let mut total_faces = 0usize;
        if let Some(meshes) = root.get("meshes").and_then(Value::as_array) {
            for (i, mesh) in meshes.iter().enumerate() {
                let built = glb_mesh(
                    &walk.data,
                    &tables,
                    mesh,
                    &IDENTITY,
                    None,
                    &mut total_faces,
                    &mut walk.notes,
                )?;
                if !built.faces.is_empty() {
                    let name = mesh
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("part_{i}"));
                    walk.parts.push((name, built));
                }
            }
        }
    }
    // A material slot naming texCoord set 1 is lawful
    // exactly when the referencing mesh carries TEXCOORD_1;
    // the slot parse accepted set 1 on that understanding, so
    // a part without the set refuses by name here (never a
    // silent drop of the slot's meaning).
    for (part_name, part) in &walk.parts {
        if part.uvs1.is_some() {
            continue;
        }
        for mat in &part.materials {
            for slot in mat.texture_slots().into_iter().flatten() {
                if slot.tex_coord == 1 {
                    return Err(refused(format!(
                        "GLB import refused: part '{part_name}' material '{}' uses texCoord set 1, but the mesh carries no TEXCOORD_1",
                        mat.name
                    )));
                }
            }
        }
    }
    if walk.parts.is_empty() {
        return Err(refused("GLB import refused: no triangle geometry found"));
    }
    // Animations resolve against the walk's results (which
    // nodes became parts, which are joints).
    let animations = glb_animations(&walk.data, &skins, &skins.skeletons, &walk.node_parts, &walk.parts)?;
    let GlbWalk { parts, notes, .. } = walk;
    Ok(ImportedScene {
        parts,
        images: tables.images,
        samplers: tables.samplers,
        skeletons: skins.skeletons,
        animations,
        notes,
    })
}
