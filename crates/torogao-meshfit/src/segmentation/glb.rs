//! Minimal fail-closed GLB (glTF 2.0 binary) reader, std-only.
//! Mirrors the meshfit intake posture: lengths checked before use,
//! non-triangle primitives refused by name, nothing approximated.
//! Face order = meshes in JSON order, primitives in order, triangles
//! in index order (PARTMAP-CONTRACT §2). Positions are transformed
//! by the world matrix of the first scene node referencing the mesh
//! (identity when unreferenced), so all parts share one frame.

use crate::segmentation::mesh::Mesh;

// ---------- tiny JSON value parser (glTF JSON is plain data) ----------

#[derive(Debug, Clone)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_usize(&self) -> Option<usize> {
        self.as_f64().map(|n| n as usize)
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
}

pub fn parse_json(text: &str) -> Result<Json, String> {
    let b = text.as_bytes();
    let mut i = 0usize;
    let v = parse_value(b, &mut i)?;
    skip_ws(b, &mut i);
    if i != b.len() {
        return Err("trailing bytes after JSON value".into());
    }
    Ok(v)
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\n' | b'\r') {
        *i += 1;
    }
}

fn parse_value(b: &[u8], i: &mut usize) -> Result<Json, String> {
    skip_ws(b, i);
    match *b.get(*i).ok_or("unexpected end of JSON")? {
        b'{' => {
            *i += 1;
            let mut kv = Vec::new();
            skip_ws(b, i);
            if b.get(*i) == Some(&b'}') {
                *i += 1;
                return Ok(Json::Obj(kv));
            }
            loop {
                let k = match parse_value(b, i)? {
                    Json::Str(s) => s,
                    _ => return Err("object key is not a string".into()),
                };
                skip_ws(b, i);
                if b.get(*i) != Some(&b':') {
                    return Err("expected ':' in object".into());
                }
                *i += 1;
                let v = parse_value(b, i)?;
                kv.push((k, v));
                skip_ws(b, i);
                match b.get(*i) {
                    Some(b',') => *i += 1,
                    Some(b'}') => {
                        *i += 1;
                        return Ok(Json::Obj(kv));
                    }
                    _ => return Err("expected ',' or '}' in object".into()),
                }
            }
        }
        b'[' => {
            *i += 1;
            let mut a = Vec::new();
            skip_ws(b, i);
            if b.get(*i) == Some(&b']') {
                *i += 1;
                return Ok(Json::Arr(a));
            }
            loop {
                a.push(parse_value(b, i)?);
                skip_ws(b, i);
                match b.get(*i) {
                    Some(b',') => *i += 1,
                    Some(b']') => {
                        *i += 1;
                        return Ok(Json::Arr(a));
                    }
                    _ => return Err("expected ',' or ']' in array".into()),
                }
            }
        }
        b'"' => Ok(Json::Str(parse_string(b, i)?)),
        b't' => {
            expect(b, i, "true")?;
            Ok(Json::Bool(true))
        }
        b'f' => {
            expect(b, i, "false")?;
            Ok(Json::Bool(false))
        }
        b'n' => {
            expect(b, i, "null")?;
            Ok(Json::Null)
        }
        _ => {
            let start = *i;
            while *i < b.len() && matches!(b[*i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                *i += 1;
            }
            let s = std::str::from_utf8(&b[start..*i]).map_err(|_| "bad number")?;
            s.parse::<f64>()
                .map(Json::Num)
                .map_err(|_| format!("bad number {s}"))
        }
    }
}

fn expect(b: &[u8], i: &mut usize, lit: &str) -> Result<(), String> {
    if b[*i..].starts_with(lit.as_bytes()) {
        *i += lit.len();
        Ok(())
    } else {
        Err(format!("expected {lit}"))
    }
}

fn parse_string(b: &[u8], i: &mut usize) -> Result<String, String> {
    if b.get(*i) != Some(&b'"') {
        return Err("expected string".into());
    }
    *i += 1;
    let mut out = String::new();
    loop {
        let c = *b.get(*i).ok_or("unterminated string")?;
        *i += 1;
        match c {
            b'"' => return Ok(out),
            b'\\' => {
                let e = *b.get(*i).ok_or("unterminated escape")?;
                *i += 1;
                match e {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = |b: &[u8], i: &mut usize| -> Result<u32, String> {
                            let s =
                                std::str::from_utf8(b.get(*i..*i + 4).ok_or("short \\u escape")?)
                                    .map_err(|_| "bad \\u escape")?;
                            *i += 4;
                            u32::from_str_radix(s, 16).map_err(|_| "bad \\u escape".into())
                        };
                        let mut cp = hex(b, i)?;
                        if (0xD800..0xDC00).contains(&cp) {
                            if b.get(*i) == Some(&b'\\') && b.get(*i + 1) == Some(&b'u') {
                                *i += 2;
                                let lo = hex(b, i)?;
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                            }
                        }
                        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                    }
                    _ => return Err("bad escape".into()),
                }
            }
            _ => {
                // UTF-8 passthrough: collect the full sequence.
                let start = *i - 1;
                let extra = if c >= 0xF0 {
                    3
                } else if c >= 0xE0 {
                    2
                } else if c >= 0xC0 {
                    1
                } else {
                    0
                };
                let end = start + 1 + extra;
                let s = std::str::from_utf8(b.get(start..end).ok_or("bad utf-8")?)
                    .map_err(|_| "bad utf-8")?;
                out.push_str(s);
                *i = end;
            }
        }
    }
}

// ---------- GLB container ----------

pub struct Glb {
    pub json: Json,
    pub bin: Vec<u8>,
}

pub fn parse_glb(bytes: &[u8]) -> Result<Glb, String> {
    if bytes.len() < 20 {
        return Err("glb too small".into());
    }
    let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    if magic != 0x4654_6C67 {
        return Err("bad glb magic".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != 2 {
        return Err(format!("unsupported glb version {version}"));
    }
    let mut json = None;
    let mut bin = Vec::new();
    let mut off = 12usize;
    while off + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        let ty = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
        let data = bytes
            .get(off + 8..off + 8 + len)
            .ok_or("chunk overruns file")?;
        match ty {
            0x4E4F_534A => {
                json = Some(parse_json(
                    std::str::from_utf8(data).map_err(|_| "json chunk not utf-8")?,
                )?);
            }
            0x004E_4942 => bin = data.to_vec(),
            _ => return Err(format!("unknown chunk type {ty:#x}")),
        }
        off += 8 + len;
    }
    Ok(Glb {
        json: json.ok_or("no JSON chunk")?,
        bin,
    })
}

// ---------- accessors ----------

fn accessor<'a>(g: &'a Glb, idx: usize) -> Result<&'a Json, String> {
    g.json
        .get("accessors")
        .and_then(|a| a.as_arr())
        .and_then(|a| a.get(idx))
        .ok_or_else(|| format!("accessor {idx} missing"))
}

fn buffer_slice<'a>(g: &'a Glb, view_idx: usize) -> Result<&'a [u8], String> {
    let views = g
        .json
        .get("bufferViews")
        .and_then(|v| v.as_arr())
        .ok_or("no bufferViews")?;
    let view = views.get(view_idx).ok_or("bufferView missing")?;
    let buffer = view.get("buffer").and_then(|v| v.as_usize()).unwrap_or(0);
    if buffer != 0 {
        return Err("external buffers are not supported (GLB BIN only)".into());
    }
    let off = view
        .get("byteOffset")
        .and_then(|v| v.as_usize())
        .unwrap_or(0);
    let len = view
        .get("byteLength")
        .and_then(|v| v.as_usize())
        .ok_or("bufferView missing byteLength")?;
    g.bin
        .get(off..off + len)
        .ok_or_else(|| "bufferView overruns BIN chunk".to_string())
}

fn read_accessor_f32_vec3(g: &Glb, idx: usize) -> Result<Vec<[f32; 3]>, String> {
    let acc = accessor(g, idx)?;
    if acc.get("type").and_then(|t| t.as_str()) != Some("VEC3")
        || acc.get("componentType").and_then(|t| t.as_usize()) != Some(5126)
    {
        return Err(format!("accessor {idx}: expected VEC3 f32"));
    }
    let count = acc
        .get("count")
        .and_then(|c| c.as_usize())
        .ok_or("accessor missing count")?;
    let view_idx = acc
        .get("bufferView")
        .and_then(|v| v.as_usize())
        .ok_or("accessor missing bufferView")?;
    let view = g
        .json
        .get("bufferViews")
        .and_then(|v| v.as_arr())
        .and_then(|a| a.get(view_idx))
        .ok_or("bufferView missing")?;
    let stride = view
        .get("byteStride")
        .and_then(|v| v.as_usize())
        .unwrap_or(12);
    let base = acc
        .get("byteOffset")
        .and_then(|v| v.as_usize())
        .unwrap_or(0);
    let data = buffer_slice(g, view_idx)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = base + i * stride;
        let raw = data
            .get(o..o + 12)
            .ok_or("position read overruns bufferView")?;
        out.push([
            f32::from_le_bytes(raw[0..4].try_into().unwrap()),
            f32::from_le_bytes(raw[4..8].try_into().unwrap()),
            f32::from_le_bytes(raw[8..12].try_into().unwrap()),
        ]);
    }
    Ok(out)
}

fn read_accessor_indices(g: &Glb, idx: usize) -> Result<Vec<u32>, String> {
    let acc = accessor(g, idx)?;
    if acc.get("type").and_then(|t| t.as_str()) != Some("SCALAR") {
        return Err(format!("accessor {idx}: expected SCALAR indices"));
    }
    let ct = acc
        .get("componentType")
        .and_then(|t| t.as_usize())
        .ok_or("index accessor missing componentType")?;
    let count = acc
        .get("count")
        .and_then(|c| c.as_usize())
        .ok_or("accessor missing count")?;
    let view_idx = acc
        .get("bufferView")
        .and_then(|v| v.as_usize())
        .ok_or("accessor missing bufferView")?;
    let base = acc
        .get("byteOffset")
        .and_then(|v| v.as_usize())
        .unwrap_or(0);
    let data = buffer_slice(g, view_idx)?;
    let mut out = Vec::with_capacity(count);
    match ct {
        5123 => {
            for i in 0..count {
                let o = base + 2 * i;
                let raw = data.get(o..o + 2).ok_or("index read overruns")?;
                out.push(u16::from_le_bytes(raw.try_into().unwrap()) as u32);
            }
        }
        5125 => {
            for i in 0..count {
                let o = base + 4 * i;
                let raw = data.get(o..o + 4).ok_or("index read overruns")?;
                out.push(u32::from_le_bytes(raw.try_into().unwrap()));
            }
        }
        5121 => {
            for i in 0..count {
                out.push(*data.get(base + i).ok_or("index read overruns")? as u32);
            }
        }
        _ => return Err(format!("unsupported index componentType {ct}")),
    }
    Ok(out)
}

// ---------- node transforms ----------

type Mat4 = [[f64; 4]; 4]; // column-major storage: m[col][row]

fn mat_identity() -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for i in 0..4 {
        m[i][i] = 1.0;
    }
    m
}

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for col in 0..4 {
        for row in 0..4 {
            out[col][row] = (0..4).map(|k| a[k][row] * b[col][k]).sum();
        }
    }
    out
}

fn mat_apply(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
    let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
    let w = m[0][3] * x + m[1][3] * y + m[2][3] * z + m[3][3];
    let iw = if w.abs() > 1e-12 { 1.0 / w } else { 1.0 };
    [
        ((m[0][0] * x + m[1][0] * y + m[2][0] * z + m[3][0]) * iw) as f32,
        ((m[0][1] * x + m[1][1] * y + m[2][1] * z + m[3][1]) * iw) as f32,
        ((m[0][2] * x + m[1][2] * y + m[2][2] * z + m[3][2]) * iw) as f32,
    ]
}

fn node_local(node: &Json) -> Mat4 {
    if let Some(m) = node.get("matrix").and_then(|v| v.as_arr()) {
        if m.len() == 16 {
            let mut out = [[0.0; 4]; 4];
            for col in 0..4 {
                for row in 0..4 {
                    out[col][row] = m[col * 4 + row].as_f64().unwrap_or(0.0);
                }
            }
            return out;
        }
    }
    let t = node
        .get("translation")
        .and_then(|v| v.as_arr())
        .map(|a| {
            [
                a.first().and_then(|x| x.as_f64()).unwrap_or(0.0),
                a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0),
                a.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0),
            ]
        })
        .unwrap_or([0.0; 3]);
    let r = node
        .get("rotation")
        .and_then(|v| v.as_arr())
        .map(|a| {
            [
                a.first().and_then(|x| x.as_f64()).unwrap_or(0.0),
                a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0),
                a.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0),
                a.get(3).and_then(|x| x.as_f64()).unwrap_or(1.0),
            ]
        })
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let s = node
        .get("scale")
        .and_then(|v| v.as_arr())
        .map(|a| {
            [
                a.first().and_then(|x| x.as_f64()).unwrap_or(1.0),
                a.get(1).and_then(|x| x.as_f64()).unwrap_or(1.0),
                a.get(2).and_then(|x| x.as_f64()).unwrap_or(1.0),
            ]
        })
        .unwrap_or([1.0; 3]);
    // M = T * R * S
    let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
    let rot: Mat4 = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            0.0,
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            0.0,
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
        ],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut scale = mat_identity();
    scale[0][0] = s[0];
    scale[1][1] = s[1];
    scale[2][2] = s[2];
    let mut trans = mat_identity();
    trans[3][0] = t[0];
    trans[3][1] = t[1];
    trans[3][2] = t[2];
    mat_mul(&trans, &mat_mul(&rot, &scale))
}

/// World matrix per node index, via scene traversal (roots of the
/// first scene; unvisited nodes get their local matrix only).
pub fn node_world_matrices(g: &Glb) -> Vec<Mat4> {
    let nodes = g
        .json
        .get("nodes")
        .and_then(|n| n.as_arr())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let mut world: Vec<Option<Mat4>> = vec![None; nodes.len()];
    fn walk(nodes: &[Json], world: &mut Vec<Option<Mat4>>, idx: usize, parent: &Mat4) {
        if world.get(idx).and_then(|w| w.as_ref()).is_some() {
            return;
        }
        let local = node_local(&nodes[idx]);
        let w = mat_mul(parent, &local);
        world[idx] = Some(w);
        if let Some(children) = nodes[idx].get("children").and_then(|c| c.as_arr()) {
            let kids: Vec<usize> = children.iter().filter_map(|c| c.as_usize()).collect();
            for k in kids {
                walk(nodes, world, k, &w);
            }
        }
    }
    let roots: Vec<usize> = g
        .json
        .get("scenes")
        .and_then(|s| s.as_arr())
        .and_then(|a| a.first())
        .and_then(|s| s.get("nodes"))
        .and_then(|n| n.as_arr())
        .map(|a| a.iter().filter_map(|x| x.as_usize()).collect())
        .unwrap_or_default();
    let ident = mat_identity();
    for r in roots {
        if r < nodes.len() {
            walk(&nodes, &mut world, r, &ident);
        }
    }
    world
        .into_iter()
        .enumerate()
        .map(|(i, w)| w.unwrap_or_else(|| node_local(&nodes[i])))
        .collect()
}

/// (name, world position, parent index) per node — used by the gate
/// harness to build nearest-bone ground truth for skinned estate
/// meshes, independent of the segmentation algorithm.
pub fn node_info(g: &Glb) -> Vec<(String, [f64; 3], Option<usize>)> {
    let nodes = g
        .json
        .get("nodes")
        .and_then(|n| n.as_arr())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let world = node_world_matrices(g);
    let mut parent: Vec<Option<usize>> = vec![None; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        if let Some(children) = n.get("children").and_then(|c| c.as_arr()) {
            for c in children.iter().filter_map(|c| c.as_usize()) {
                if c < nodes.len() {
                    parent[c] = Some(i);
                }
            }
        }
    }
    nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let name = n
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let m = &world[i];
            (name, [m[3][0], m[3][1], m[3][2]], parent[i])
        })
        .collect()
}

// ---------- mesh extraction ----------

pub fn parse(bytes: &[u8]) -> Result<Mesh, String> {
    let g = parse_glb(bytes)?;
    let world = node_world_matrices(&g);
    // mesh index -> world matrix of first node referencing it
    let nodes = g
        .json
        .get("nodes")
        .and_then(|n| n.as_arr())
        .map(|a| a.to_vec())
        .unwrap_or_default();
    let meshes = g
        .json
        .get("meshes")
        .and_then(|m| m.as_arr())
        .ok_or("glb has no meshes")?;
    let mut mesh_mat: Vec<Option<Mat4>> = vec![None; meshes.len()];
    for (ni, n) in nodes.iter().enumerate() {
        if let Some(mi) = n.get("mesh").and_then(|v| v.as_usize()) {
            if mi < meshes.len() && mesh_mat[mi].is_none() {
                mesh_mat[mi] = Some(world[ni]);
            }
        }
    }
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut faces: Vec<[u32; 3]> = Vec::new();
    for (mi, m) in meshes.iter().enumerate() {
        let mat = mesh_mat[mi].unwrap_or_else(mat_identity);
        let prims = m
            .get("primitives")
            .and_then(|p| p.as_arr())
            .ok_or("mesh missing primitives")?;
        for prim in prims {
            let mode = prim.get("mode").and_then(|v| v.as_usize()).unwrap_or(4);
            if mode != 4 {
                return Err(format!(
                    "refused: primitive draw mode {mode} is not triangles (4)"
                ));
            }
            let pos_idx = prim
                .get("attributes")
                .and_then(|a| a.get("POSITION"))
                .and_then(|v| v.as_usize())
                .ok_or("primitive missing POSITION")?;
            let verts = read_accessor_f32_vec3(&g, pos_idx)?;
            let base = positions.len() as u32;
            for v in &verts {
                positions.push(mat_apply(&mat, *v));
            }
            match prim.get("indices").and_then(|v| v.as_usize()) {
                Some(ii) => {
                    let idx = read_accessor_indices(&g, ii)?;
                    if idx.len() % 3 != 0 {
                        return Err("index count not a multiple of 3".into());
                    }
                    for t in idx.chunks_exact(3) {
                        faces.push([base + t[0], base + t[1], base + t[2]]);
                    }
                }
                None => {
                    if verts.len() % 3 != 0 {
                        return Err("non-indexed vertex count not a multiple of 3".into());
                    }
                    for i in (0..verts.len() as u32).step_by(3) {
                        faces.push([base + i, base + i + 1, base + i + 2]);
                    }
                }
            }
        }
    }
    if faces.is_empty() {
        return Err("glb contains no triangles".into());
    }
    Ok(Mesh { positions, faces })
}
