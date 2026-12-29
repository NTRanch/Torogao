//! Effekseer `.efkmat` parser (Stage 2 companion format).
//!
//! Grammar from specimen bytes (the corpus holds exactly 2 distinct
//! files, both version 1610; see the EFK-REMAINDER-S2 account):
//!
//! - Header: magic `EFKM`, i32 version (1610 observed; anything
//!   else is refused by name), 8-byte material GUID.
//! - Then chunks `tag[4] + u32 LE size + body` to exactly EOF.
//!   Observed chunk set, in order: DESC, PRM_, PRM2, E_CD, GENE,
//!   DATA. Unknown tags are refused by name.
//! - DESC: 32 bytes = 8 raw i32 words (descriptor fields; recorded
//!   verbatim, semantics not further decoded).
//! - PRM_: parameter block. Header of 6 i32 words (word 0 = 1,
//!   word 5 = texture count), then per texture three length-
//!   prefixed strings (name, internal name, path; i32 length
//!   including the NUL) plus a 5 x i32 trailer, then an i32
//!   uniform count and per uniform two strings (name, internal
//!   name) plus a trailer of 3 x i32 and a vec4 f32 default.
//!   This layout consumes both corpus specimens exactly.
//! - GENE: i32 text length (= chunk size - 4) + generated shader
//!   code text (NUL-terminated).
//! - DATA: the editor material-graph JSON text (NUL-terminated);
//!   validated for shape (braces + NUL), sized and hashed, not
//!   JSON-parsed (zero-dependency crate).
//! - PRM2 / E_CD: binary blocks whose internal layout the two
//!   specimens do not evidence; sized and hashed, not decoded
//!   (named residual).
//!
//! Bounds are checked on every read; counts are capped before
//! allocation. Refusals name the exact cause.

pub const SUPPORTED_MAT_VERSIONS: [i32; 1] = [1610];
const MAX_PARAMS: i32 = 256;
const MAX_STRING_CHARS: i32 = 4096;

#[derive(Debug, Clone, PartialEq)]
pub struct TextureParam {
    pub name: String,
    pub internal: String,
    pub path: String,
    pub trailer: [i32; 5],
}

#[derive(Debug, Clone, PartialEq)]
pub struct UniformParam {
    pub name: String,
    pub internal: String,
    pub trailer: [i32; 3],
    pub default: [f32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpaqueChunk {
    pub tag: String,
    pub size: usize,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub version: i32,
    pub guid: [u8; 8],
    pub desc: [i32; 8],
    pub prm_header: [i32; 6],
    pub textures: Vec<TextureParam>,
    pub uniforms: Vec<UniformParam>,
    pub opaque: Vec<OpaqueChunk>,
    pub gene_code: String,
    pub gene_hash: String,
    pub data_size: usize,
    pub data_hash: String,
    /// Every chunk (DESC, PRM_, PRM2, E_CD, GENE, DATA), raw and
    /// in original order — the writer's source of record. PRM2 /
    /// E_CD bodies and the DATA JSON are sized and hashed by the
    /// parser, never decoded, so their bytes cannot be re-derived.
    pub chunks: Vec<crate::RawChunk>,
}

/// Serialise a parsed material back to `.efkmat` bytes: the
/// header re-emitted from its decoded fields, then every chunk
/// body verbatim from the retained raw spans, in original order.
/// `write_mat(&parse_mat(bytes)?) == bytes` for every file the
/// parser accepts.
pub fn write_mat(mat: &Material) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"EFKM");
    out.extend_from_slice(&mat.version.to_le_bytes());
    out.extend_from_slice(&mat.guid);
    for chunk in &mat.chunks {
        out.extend_from_slice(&chunk.tag);
        out.extend_from_slice(&(chunk.body.len() as u32).to_le_bytes());
        out.extend_from_slice(&chunk.body);
    }
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    ctx: &'static str,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.bytes.len())
            .ok_or_else(|| format!("{}: truncated at byte {}", self.ctx, self.pos))?;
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
    fn string(&mut self) -> Result<String, String> {
        let len = self.i32()?;
        if !(1..=MAX_STRING_CHARS).contains(&len) {
            return Err(format!("{}: string length {len} out of bounds", self.ctx));
        }
        let raw = self.take(len as usize)?;
        if raw[len as usize - 1] != 0 {
            return Err(format!("{}: string is not NUL-terminated", self.ctx));
        }
        Ok(String::from_utf8_lossy(&raw[..len as usize - 1]).into_owned())
    }
}

/// The decoded PRM_ block: header words, textures, uniforms.
pub type PrmParts = ([i32; 6], Vec<TextureParam>, Vec<UniformParam>);

fn parse_prm(body: &[u8]) -> Result<PrmParts, String> {
    let mut r = Reader {
        bytes: body,
        pos: 0,
        ctx: "PRM_",
    };
    let mut header = [0i32; 6];
    for w in &mut header {
        *w = r.i32()?;
    }
    if header[0] != 1 {
        return Err(format!("PRM_: unsupported header word 0 ({})", header[0]));
    }
    let texture_count = header[5];
    if !(0..=MAX_PARAMS).contains(&texture_count) {
        return Err(format!("PRM_: texture count {texture_count} out of bounds"));
    }
    let mut textures = Vec::with_capacity(texture_count as usize);
    for _ in 0..texture_count {
        let name = r.string()?;
        let internal = r.string()?;
        let path = r.string()?;
        let mut trailer = [0i32; 5];
        for w in &mut trailer {
            *w = r.i32()?;
        }
        textures.push(TextureParam {
            name,
            internal,
            path,
            trailer,
        });
    }
    let uniform_count = r.i32()?;
    if !(0..=MAX_PARAMS).contains(&uniform_count) {
        return Err(format!("PRM_: uniform count {uniform_count} out of bounds"));
    }
    let mut uniforms = Vec::with_capacity(uniform_count as usize);
    for _ in 0..uniform_count {
        let name = r.string()?;
        let internal = r.string()?;
        let mut trailer = [0i32; 3];
        for w in &mut trailer {
            *w = r.i32()?;
        }
        let mut default = [0f32; 4];
        for v in &mut default {
            *v = r.f32()?;
        }
        uniforms.push(UniformParam {
            name,
            internal,
            trailer,
            default,
        });
    }
    if r.pos != body.len() {
        return Err(format!(
            "PRM_: {} trailing bytes after parameters",
            body.len() - r.pos
        ));
    }
    Ok((header, textures, uniforms))
}

/// Parse one `.efkmat` file's bytes.
pub fn parse_mat(bytes: &[u8]) -> Result<Material, String> {
    let mut r = Reader {
        bytes,
        pos: 0,
        ctx: "EFKM",
    };
    let magic = r.take(4)?;
    if magic != b"EFKM" {
        return Err("bad magic: not an EFKM material".to_string());
    }
    let version = r.i32()?;
    if !SUPPORTED_MAT_VERSIONS.contains(&version) {
        return Err(format!("unsupported efkmat version {version}"));
    }
    let guid_bytes = r.take(8)?;
    let mut guid = [0u8; 8];
    guid.copy_from_slice(guid_bytes);

    let mut desc: Option<[i32; 8]> = None;
    let mut prm: Option<PrmParts> = None;
    let mut gene: Option<String> = None;
    let mut data: Option<&[u8]> = None;
    let mut opaque: Vec<OpaqueChunk> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut raw_chunks: Vec<crate::RawChunk> = Vec::new();
    while r.pos < bytes.len() {
        let tag_bytes = r.take(4)?;
        let tag = String::from_utf8_lossy(tag_bytes).into_owned();
        let size = r.u32()? as usize;
        let body = r.take(size)?;
        raw_chunks.push(crate::RawChunk {
            tag: [tag_bytes[0], tag_bytes[1], tag_bytes[2], tag_bytes[3]],
            body: body.to_vec(),
        });
        if seen.contains(&tag) {
            return Err(format!("duplicate chunk {tag}"));
        }
        seen.push(tag.clone());
        match tag.as_str() {
            "DESC" => {
                if body.len() != 32 {
                    return Err(format!("DESC: size {} (want 32)", body.len()));
                }
                let mut words = [0i32; 8];
                for (i, w) in words.iter_mut().enumerate() {
                    *w = i32::from_le_bytes([
                        body[i * 4],
                        body[i * 4 + 1],
                        body[i * 4 + 2],
                        body[i * 4 + 3],
                    ]);
                }
                desc = Some(words);
            }
            "PRM_" => prm = Some(parse_prm(body)?),
            "GENE" => {
                let mut gr = Reader {
                    bytes: body,
                    pos: 0,
                    ctx: "GENE",
                };
                let text_len = gr.i32()?;
                if text_len < 0 || text_len as usize != body.len() - 4 {
                    return Err(format!(
                        "GENE: text length {text_len} does not match chunk size {}",
                        body.len()
                    ));
                }
                let raw = gr.take(text_len as usize)?;
                gene = Some(
                    String::from_utf8_lossy(raw)
                        .trim_end_matches('\0')
                        .to_string(),
                );
            }
            "DATA" => {
                if body.len() < 3
                    || body[0] != b'{'
                    || body[body.len() - 1] != 0
                    || body[body.len() - 2] != b'}'
                {
                    return Err("DATA: not a NUL-terminated JSON object".to_string());
                }
                data = Some(body);
            }
            "PRM2" | "E_CD" => opaque.push(OpaqueChunk {
                tag: tag.clone(),
                size: body.len(),
                hash: crate::hash_hex(body),
            }),
            other => {
                return Err(format!("unknown chunk {other:?}"));
            }
        }
    }
    let desc = desc.ok_or("missing DESC chunk")?;
    let (prm_header, textures, uniforms) = prm.ok_or("missing PRM_ chunk")?;
    let gene_code = gene.ok_or("missing GENE chunk")?;
    let data_body = data.ok_or("missing DATA chunk")?;
    Ok(Material {
        version,
        guid,
        desc,
        prm_header,
        textures,
        uniforms,
        opaque,
        gene_hash: crate::hash_hex(gene_code.as_bytes()),
        gene_code,
        data_size: data_body.len(),
        data_hash: crate::hash_hex(data_body),
        chunks: raw_chunks,
    })
}
