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
/// define vertices; `f` lines define faces, fan-triangulated
/// when they have more than three corners. Face tokens may be
/// `i`, `i/j`, `i//k` or `i/j/k` (texture/normal indices are
/// ignored — geometry only). Negative indices count back from
/// the most recently defined vertex. All other lines
/// (`o`, `g`, `vt`, `vn`, `usemtl`, ...) are ignored, so
/// multi-object files merge into one mesh. Malformed lines and
/// out-of-range indices are named refusals.
pub fn load_obj(text: &str) -> Result<Mesh, OpError> {
    check_budget(text.len(), 0)?;
    let mut welder = Welder::new();
    // OBJ vertex ordinal -> welded vertex index (duplicate
    // `v` lines weld together, so ordinals are not indices).
    let mut vmap: Vec<u32> = Vec::new();
    let mut faces: Vec<Face> = Vec::new();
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
                vmap.push(welder.push(p));
            }
            "f" => {
                let mut corners: Vec<u32> = Vec::new();
                for tok in fields {
                    let head = tok.split('/').next().unwrap_or("");
                    let raw_idx = head.parse::<i64>().map_err(|_| {
                        refused(format!("OBJ line {}: bad face index {tok:?}", lineno + 1))
                    })?;
                    let n = vmap.len() as i64;
                    let resolved = if raw_idx > 0 {
                        raw_idx - 1
                    } else if raw_idx < 0 {
                        n + raw_idx
                    } else {
                        -1
                    };
                    if resolved < 0 || resolved >= n {
                        return Err(refused(format!(
                            "OBJ line {}: vertex index {raw_idx} out of range ({} vertices)",
                            lineno + 1,
                            n
                        )));
                    }
                    corners.push(vmap[resolved as usize]);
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
            _ => {} // vt, vn, o, g, s, usemtl, mtllib, ...: ignored
        }
    }
    Ok(Mesh {
        verts: welder.verts,
        faces,
        materials: Vec::new(),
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

fn glb_material(value: &Value) -> Material {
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
    mat
}

/// Build one part mesh from a glTF mesh object's primitives,
/// with world transform `world` applied and Y-up converted to
/// Z-up as `(x, -z, y)`. Non-triangle primitives and
/// primitives without `POSITION` are skipped.
fn glb_mesh(
    data: &GlbData<'_>,
    mesh: &Value,
    world: &Mat4,
    total_faces: &mut usize,
) -> Result<Mesh, OpError> {
    let mut welder = Welder::new();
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
                        materials.push(glb_material(&src));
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
                verts[k] = welder.push(zup);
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
    })
}

struct GlbWalk<'a> {
    data: GlbData<'a>,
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
            let built = glb_mesh(&self.data, &mesh, &world, &mut self.total_faces)?;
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

/// Parse a binary glTF 2.0 (GLB) file into named part meshes.
///
/// Node world transforms are baked into the geometry; each
/// node with a mesh becomes one part (its triangle primitives
/// merged, materials carried per face). Positions convert
/// Y-up -> Z-up as `(x, -z, y)` and vertices are welded by
/// exact bits.
///
/// Units: GLB positions are metres by definition. They are
/// returned *as* scene units — applying a scene unit scale on
/// import is the caller's job (the DSL `load()` does it).
pub fn load_glb(bytes: &[u8]) -> Result<Vec<(String, Mesh)>, OpError> {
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
                let built = glb_mesh(&walk.data, mesh, &IDENTITY, &mut total_faces)?;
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
    Ok(walk.parts)
}
