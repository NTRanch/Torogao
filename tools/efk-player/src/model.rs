//! Effekseer `.efkmodel` parser (Stage 2 companion format).
//!
//! Grammar from specimen bytes (8 distinct files in the corpus,
//! versions 3 and 5; see the EFK-REMAINDER-S2 account):
//!
//! - i32 version (3 or 5; anything else is refused by name — the
//!   format carries no magic, the version word is its check).
//! - Version 5: f32 magnification, i32 model count, i32 extra word
//!   (observed 1; recorded, not interpreted), then the models.
//! - Version 3: i32 model count, then the models, then a trailing
//!   f32 magnification; the file must end exactly there.
//! - Per model: i32 vertex count, vertices, i32 face count, faces.
//!   A vertex is 60 bytes: position, normal, binormal, tangent
//!   (3 x f32 each), UV (2 x f32), vertex color (4 bytes).
//!   A face is 3 x i32 vertex indices, validated in range.
//!
//! Bounds are checked on every read; counts are capped before
//! allocation. Refusals name the exact cause.

pub const SUPPORTED_MODEL_VERSIONS: [i32; 2] = [3, 5];
const MAX_MODELS: i32 = 64;
const MAX_VERTICES: i32 = 1_000_000;
const MAX_FACES: i32 = 1_000_000;
pub const VERTEX_BYTES: usize = 60;

#[derive(Debug, Clone, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub binormal: [f32; 3],
    pub tangent: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubModel {
    pub vertices: Vec<Vertex>,
    pub faces: Vec<[i32; 3]>,
    /// FNV-1a hash of the raw vertex block, for census reports.
    pub vertex_hash: String,
    /// FNV-1a hash of the raw face block, for census reports.
    pub face_hash: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub version: i32,
    pub magnification: f32,
    /// Extra header word present in version 5 (observed 1).
    pub v5_extra: Option<i32>,
    pub models: Vec<SubModel>,
}

/// Serialise a parsed model back to `.efkmodel` bytes. Every
/// field the parser decoded is re-emitted from its decoded value
/// (f32s by their exact bits, the version-5 extra header word
/// verbatim), so `write_model(&parse_model(bytes)?) == bytes` for
/// every file the parser accepts.
pub fn write_model(model: &Model) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&model.version.to_le_bytes());
    if model.version >= 5 {
        out.extend_from_slice(&model.magnification.to_le_bytes());
        out.extend_from_slice(&(model.models.len() as i32).to_le_bytes());
        out.extend_from_slice(
            &model
                .v5_extra
                .expect("version >= 5 models carry the extra word")
                .to_le_bytes(),
        );
    } else {
        out.extend_from_slice(&(model.models.len() as i32).to_le_bytes());
    }
    for sub in &model.models {
        out.extend_from_slice(&(sub.vertices.len() as i32).to_le_bytes());
        for v in &sub.vertices {
            for f in v
                .position
                .iter()
                .chain(&v.normal)
                .chain(&v.binormal)
                .chain(&v.tangent)
                .chain(&v.uv)
            {
                out.extend_from_slice(&f.to_le_bytes());
            }
            out.extend_from_slice(&v.color);
        }
        out.extend_from_slice(&(sub.faces.len() as i32).to_le_bytes());
        for face in &sub.faces {
            for idx in face {
                out.extend_from_slice(&idx.to_le_bytes());
            }
        }
    }
    if model.version == 3 {
        out.extend_from_slice(&model.magnification.to_le_bytes());
    }
    out
}

impl Model {
    pub fn vertex_total(&self) -> usize {
        self.models.iter().map(|m| m.vertices.len()).sum()
    }
    pub fn face_total(&self) -> usize {
        self.models.iter().map(|m| m.faces.len()).sum()
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.bytes.len())
            .ok_or_else(|| format!("efkmodel: truncated at byte {}", self.pos))?;
        let out = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(out)
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }
}

/// Parse one `.efkmodel` file's bytes.
pub fn parse_model(bytes: &[u8]) -> Result<Model, String> {
    let mut r = Reader { bytes, pos: 0 };
    let version = r.i32()?;
    if !SUPPORTED_MODEL_VERSIONS.contains(&version) {
        return Err(format!("unsupported efkmodel version {version}"));
    }
    // Version 5 header: magnification, model count, extra word.
    // Version 3 header: model count only; magnification trails.
    let (mut magnification, model_count, v5_extra) = if version >= 5 {
        let m = r.f32()?;
        let count = r.i32()?;
        let extra = r.i32()?;
        (m, count, Some(extra))
    } else {
        (0.0, r.i32()?, None)
    };
    if !(1..=MAX_MODELS).contains(&model_count) {
        return Err(format!("efkmodel: model count {model_count} out of bounds"));
    }
    let mut models = Vec::with_capacity(model_count as usize);
    for _ in 0..model_count {
        let vertex_count = r.i32()?;
        if !(0..=MAX_VERTICES).contains(&vertex_count) {
            return Err(format!(
                "efkmodel: vertex count {vertex_count} out of bounds"
            ));
        }
        let vbytes = r.take((vertex_count as usize) * VERTEX_BYTES)?;
        let vertex_hash = crate::hash_hex(vbytes);
        let mut vertices = Vec::with_capacity(vertex_count as usize);
        for chunk in vbytes.as_chunks::<VERTEX_BYTES>().0 {
            let f =
                |i: usize| f32::from_le_bytes([chunk[i], chunk[i + 1], chunk[i + 2], chunk[i + 3]]);
            vertices.push(Vertex {
                position: [f(0), f(4), f(8)],
                normal: [f(12), f(16), f(20)],
                binormal: [f(24), f(28), f(32)],
                tangent: [f(36), f(40), f(44)],
                uv: [f(48), f(52)],
                color: [chunk[56], chunk[57], chunk[58], chunk[59]],
            });
        }
        let face_count = r.i32()?;
        if !(0..=MAX_FACES).contains(&face_count) {
            return Err(format!("efkmodel: face count {face_count} out of bounds"));
        }
        let fbytes = r.take((face_count as usize) * 12)?;
        let face_hash = crate::hash_hex(fbytes);
        let mut faces = Vec::with_capacity(face_count as usize);
        for chunk in fbytes.as_chunks::<12>().0 {
            let idx =
                |i: usize| i32::from_le_bytes([chunk[i], chunk[i + 1], chunk[i + 2], chunk[i + 3]]);
            let face = [idx(0), idx(4), idx(8)];
            if face.iter().any(|&i| i < 0 || i >= vertex_count) {
                return Err(format!(
                    "efkmodel: face index {face:?} out of range for {vertex_count} vertices"
                ));
            }
            faces.push(face);
        }
        models.push(SubModel {
            vertices,
            faces,
            vertex_hash,
            face_hash,
        });
    }
    if version == 3 {
        magnification = r.f32()?;
    }
    if r.pos != bytes.len() {
        return Err(format!(
            "efkmodel: {} trailing bytes after final model",
            bytes.len() - r.pos
        ));
    }
    Ok(Model {
        version,
        magnification,
        v5_extra,
        models,
    })
}
