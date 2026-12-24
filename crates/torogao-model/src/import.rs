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
use crate::mesh::{Face, Mesh};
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
    fn positions(&self, idx: usize) -> Result<Vec<[f32; 3]>, OpError> {
        let acc = self.accessor(idx)?;
        if acc.get("componentType").and_then(Value::as_u64) != Some(5126)
            || acc.get("type").and_then(Value::as_str) != Some("VEC3")
        {
            return Err(refused(
                "GLB import refused: POSITION accessor is not float VEC3",
            ));
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let e = self.element(acc, i)?;
            out.push([
                f32::from_le_bytes([e[0], e[1], e[2], e[3]]),
                f32::from_le_bytes([e[4], e[5], e[6], e[7]]),
                f32::from_le_bytes([e[8], e[9], e[10], e[11]]),
            ]);
        }
        Ok(out)
    }

    /// Read a `TEXCOORD_0` accessor: `f32` VEC2 pairs, or
    /// normalised `u8`/`u16` VEC2 pairs (glTF permits integer
    /// texcoords only in normalised form).
    fn texcoords(&self, idx: usize) -> Result<Vec<[f32; 2]>, OpError> {
        let acc = self.accessor(idx)?;
        if acc.get("type").and_then(Value::as_str) != Some("VEC2") {
            return Err(refused(
                "GLB import refused: TEXCOORD_0 accessor is not VEC2",
            ));
        }
        let comp = acc
            .get("componentType")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let normalized = acc.get("normalized").and_then(Value::as_bool) == Some(true);
        if comp != 5126 && !normalized {
            return Err(refused(format!(
                "GLB import refused: TEXCOORD_0 componentType {comp} is neither float nor normalised integer"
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
                        "GLB import refused: TEXCOORD_0 componentType {comp} unsupported"
                    )));
                }
            };
            if !pair.iter().all(|c| c.is_finite()) {
                return Err(refused("GLB import refused: non-finite TEXCOORD_0 value"));
            }
            out.push(pair);
        }
        Ok(out)
    }

    /// The raw bytes a bufferView covers (buffer 0 only).
    fn buffer_view_bytes(&self, view_idx: usize) -> Result<&[u8], OpError> {
        let view = self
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

/// Resolve one glTF textureInfo object to a [`TextureRef`].
/// Fail-closed (the meshfit idiom): a `texCoord` set other
/// than 0 and any `KHR_texture_transform` extension refuse
/// by name rather than being silently dropped.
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
    if tex_coord != 0 {
        return Err(refused(format!(
            "GLB import refused: {slot} uses texCoord set {tex_coord} (only set 0 is supported)"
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
        tex_coord: 0,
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

/// A welder on (position, uv): when a primitive carries
/// TEXCOORD_0 the key includes the UV bits, so a UV seam at
/// a shared position survives as split vertices; without
/// TEXCOORD_0 the key is the position alone, exactly the
/// pre-UV behaviour.
/// Weld key for a UV-carrying primitive: position bits plus
/// UV bits when TEXCOORD_0 is present.
type UvKey = (WeldKey, Option<(u32, u32)>);

struct UvWelder {
    verts: Vec<[f64; 3]>,
    uvs: Vec<[f32; 2]>,
    index: BTreeMap<UvKey, u32>,
}

impl UvWelder {
    fn new() -> UvWelder {
        UvWelder {
            verts: Vec::new(),
            uvs: Vec::new(),
            index: BTreeMap::new(),
        }
    }

    fn push(&mut self, p: [f64; 3], uv: Option<[f32; 2]>) -> u32 {
        let key = (weld_key(p), uv.map(|t| (t[0].to_bits(), t[1].to_bits())));
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let i = self.verts.len() as u32;
        self.verts.push(p);
        self.uvs.push(uv.unwrap_or([0.0, 0.0]));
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
fn glb_mesh(
    data: &GlbData<'_>,
    tables: &TextureTables,
    mesh: &Value,
    world: &Mat4,
    total_faces: &mut usize,
) -> Result<Mesh, OpError> {
    let mut welder = UvWelder::new();
    let mut any_uv = false;
    let mut faces: Vec<Face> = Vec::new();
    let mut materials: Vec<Material> = Vec::new();
    let mut local_mat: BTreeMap<usize, u32> = BTreeMap::new();

    let primitives = mesh
        .get("primitives")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for prim in &primitives {
        if let Some(mode) = prim.get("mode").and_then(Value::as_u64)
            && mode != 4
        {
            continue; // not triangles
        }
        let Some(pos_idx) = prim
            .get("attributes")
            .and_then(|a| a.get("POSITION"))
            .and_then(Value::as_u64)
        else {
            continue;
        };
        let positions = data.positions(pos_idx as usize)?;
        let texcoords = match prim
            .get("attributes")
            .and_then(|a| a.get("TEXCOORD_0"))
            .and_then(Value::as_u64)
        {
            Some(t) => {
                any_uv = true;
                Some(data.texcoords(t as usize)?)
            }
            None => None,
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
                verts[k] = welder.push(zup, uv);
            }
            let mut face = Face::new(verts);
            face.mat = face_mat;
            faces.push(face);
            *total_faces += 1;
            check_budget(0, *total_faces)?;
        }
    }
    Ok(Mesh {
        verts: welder.verts,
        faces,
        materials,
        uvs: if any_uv { Some(welder.uvs) } else { None },
    })
}

struct GlbWalk<'a> {
    data: GlbData<'a>,
    tables: &'a TextureTables,
    nodes: &'a [Value],
    parts: Vec<(String, Mesh)>,
    visits: usize,
    total_faces: usize,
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
        let world = mat_mul(parent, &node_local_matrix(node));
        if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64) {
            let mesh = self
                .data
                .root
                .get("meshes")
                .and_then(Value::as_array)
                .and_then(|a| a.get(mesh_idx as usize))
                .cloned()
                .ok_or_else(|| {
                    refused(format!(
                        "GLB import refused: node references missing mesh {mesh_idx}"
                    ))
                })?;
            let built = glb_mesh(
                &self.data,
                self.tables,
                &mesh,
                &world,
                &mut self.total_faces,
            )?;
            if !built.faces.is_empty() {
                let name = node
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| mesh.get("name").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| format!("part_{}", self.parts.len()));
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
}

/// Parse a binary glTF 2.0 (GLB) file into an
/// [`ImportedScene`].
///
/// Node world transforms are baked into the geometry; each
/// node with a mesh becomes one part (its triangle primitives
/// merged, materials carried per face). Positions convert
/// Y-up -> Z-up as `(x, -z, y)` and vertices are welded by
/// exact bits — or by (position, uv) bits when a primitive
/// carries TEXCOORD_0, so UV seams survive. Images, textures
/// and samplers are read into the scene's tables; external
/// `uri` images, non-zero texCoord sets and
/// KHR_texture_transform refuse by name rather than dropping.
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
        nodes,
        parts: Vec::new(),
        visits: 0,
        total_faces: 0,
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
                let built = glb_mesh(&walk.data, &tables, mesh, &IDENTITY, &mut total_faces)?;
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
    if walk.parts.is_empty() {
        return Err(refused("GLB import refused: no triangle geometry found"));
    }
    Ok(ImportedScene {
        parts: walk.parts,
        images: tables.images,
        samplers: tables.samplers,
    })
}
