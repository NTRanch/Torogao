//! Effekseer `.efkefc` parser: EFKE container, INFO resource
//! tables, BIN_ (SKFE) resource tables + dynamic inputs, and the
//! compiled node payload as a sized, hashed remainder.
//!
//! Grammar from specimen bytes (see README). Bounds are checked on
//! every read; counts are capped before allocation. Refusals name
//! the exact cause.
#![forbid(unsafe_code)]

pub mod mat;
pub mod model;
pub mod nodes;
pub mod play;
pub mod render;
pub mod sim;

pub const SUPPORTED_INFO_VERSIONS: [i32; 2] = [1500, 1610];
pub const SUPPORTED_SKFE_VERSIONS: [i32; 3] = [15, 1500, 1610];
const MAX_RESOURCES_PER_LIST: i32 = 1024;
const MAX_DYNAMIC_INPUTS: i32 = 64;
const MAX_PATH_CHARS: i32 = 4096;

/// Resource categories, in on-disk order.
pub const RESOURCE_KINDS: [&str; 6] = [
    "color",
    "normal",
    "distortion",
    "sound",
    "model",
    "material",
];

/// One container chunk carried verbatim through the parse: the
/// tag and the raw body, in original file order. The writer's
/// byte-fidelity obligation rests on these spans — the EDIT body
/// is never decoded, the INFO and BIN_ resource lists are stored
/// in different orders, and a fallback BIN_ body is only
/// structurally checked, so none of those bytes can be re-derived
/// from the decoded fields.
#[derive(Debug, Clone, PartialEq)]
pub struct RawChunk {
    pub tag: [u8; 4],
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    pub info_version: i32,
    pub skfe_version: i32,
    pub resources: [Vec<String>; 6],
    /// Curve paths (7th list, present when the version is >= 1607).
    pub curves: Vec<String>,
    /// SKFE version of a second BIN_ chunk (dual-version files carry
    /// a lower-version fallback payload), if present.
    pub fallback_skfe_version: Option<i32>,
    pub dynamic_inputs: Vec<f32>,
    /// First word after the dynamic inputs (opaque; recorded, not interpreted).
    pub post_dynamic_word: i32,
    pub node_payload: Vec<u8>,
    pub edit_size: usize,
    pub edit_hash: String,
    /// Every chunk of the container (INFO, EDIT, each BIN_), raw
    /// and in original order — the writer's source of record.
    pub chunks: Vec<RawChunk>,
}

/// Serialise a parsed effect back to the EFKE container bytes.
/// Chunk bodies are emitted verbatim from the raw spans the
/// parser retained, so `write(&parse(bytes)?) == bytes` for every
/// file the parser accepts.
pub fn write(effect: &Effect) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"EFKE");
    out.extend_from_slice(&0u32.to_le_bytes());
    for chunk in &effect.chunks {
        out.extend_from_slice(&chunk.tag);
        out.extend_from_slice(&(chunk.body.len() as u32).to_le_bytes());
        out.extend_from_slice(&chunk.body);
    }
    out
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn hash_hex(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a64(bytes))
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    ctx: &'static str,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], ctx: &'static str) -> Self {
        Reader { bytes, pos: 0, ctx }
    }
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
    fn tag(&mut self) -> Result<[u8; 4], String> {
        let b = self.take(4)?;
        Ok([b[0], b[1], b[2], b[3]])
    }
}

fn read_path_list(r: &mut Reader) -> Result<Vec<String>, String> {
    let count = r.i32()?;
    if !(0..=MAX_RESOURCES_PER_LIST).contains(&count) {
        return Err(format!("{}: resource count {count} out of bounds", r.ctx));
    }
    let mut out = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let chars = r.i32()?;
        if !(1..=MAX_PATH_CHARS).contains(&chars) {
            return Err(format!("{}: path char count {chars} out of bounds", r.ctx));
        }
        let raw = r.take((chars as usize) * 2)?;
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let text = String::from_utf16_lossy(&units);
        out.push(text.trim_end_matches('\0').to_string());
    }
    Ok(out)
}

/// Six lists, plus the curves list when `version >= 1607`.
fn read_resource_table(
    r: &mut Reader,
    version: i32,
) -> Result<([Vec<String>; 6], Vec<String>), String> {
    let table = [
        read_path_list(r)?,
        read_path_list(r)?,
        read_path_list(r)?,
        read_path_list(r)?,
        read_path_list(r)?,
        read_path_list(r)?,
    ];
    let curves = if version >= 1607 {
        read_path_list(r)?
    } else {
        Vec::new()
    };
    Ok((table, curves))
}

fn sorted(table: &[Vec<String>; 6], curves: &[String]) -> (Vec<Vec<String>>, Vec<String>) {
    let mut t: Vec<Vec<String>> = table
        .iter()
        .map(|l| {
            let mut v = l.clone();
            v.sort();
            v
        })
        .collect();
    let mut c = curves.to_vec();
    c.sort();
    t.push(c.clone());
    (t, c)
}

/// Parse one `.efkefc` file's bytes.
pub fn parse(bytes: &[u8]) -> Result<Effect, String> {
    let mut r = Reader::new(bytes, "EFKE");
    if r.tag()? != *b"EFKE" {
        return Err("bad magic: not an EFKE container".to_string());
    }
    let container_version = r.u32()?;
    if container_version != 0 {
        return Err(format!(
            "unsupported EFKE container version {container_version}"
        ));
    }
    let mut info: Option<(i32, [Vec<String>; 6], Vec<String>)> = None;
    let mut edit: Option<&[u8]> = None;
    let mut bins: Vec<&[u8]> = Vec::new();
    let mut raw_chunks: Vec<RawChunk> = Vec::new();
    while r.pos < bytes.len() {
        let tag = r.tag()?;
        let size = r.u32()? as usize;
        let body = r.take(size)?;
        raw_chunks.push(RawChunk {
            tag,
            body: body.to_vec(),
        });
        match &tag {
            b"INFO" => {
                let mut ir = Reader::new(body, "INFO");
                let version = ir.i32()?;
                if !SUPPORTED_INFO_VERSIONS.contains(&version) {
                    return Err(format!("unsupported INFO version {version}"));
                }
                let (table, curves) = read_resource_table(&mut ir, version)?;
                if ir.pos != body.len() {
                    return Err("INFO: trailing bytes after resource table".to_string());
                }
                info = Some((version, table, curves));
            }
            b"EDIT" => edit = Some(body),
            b"BIN_" => bins.push(body),
            other => {
                return Err(format!(
                    "unknown chunk {:?}",
                    String::from_utf8_lossy(other)
                ));
            }
        }
    }
    let (info_version, info_table, info_curves) = info.ok_or("missing INFO chunk")?;
    let edit_body = edit.ok_or("missing EDIT chunk")?;
    if bins.is_empty() {
        return Err("missing BIN_ chunk".to_string());
    }
    // INFO lists are in editor order; BIN_ lists are sorted by the
    // exporter. The cross-check is therefore per-list multiset
    // equality, applied to every BIN_ payload the file carries.
    // INFO also orders its lists [.., model, sound, ..] where BIN_
    // uses the runtime order [.., sound, model, ..] (specimen:
    // Deadly.efkefc, Model/Skull.efkmodel) — swap INFO's lists 3/4
    // into runtime order before comparing and storing.
    let info_table = [
        info_table[0].clone(),
        info_table[1].clone(),
        info_table[2].clone(),
        info_table[4].clone(),
        info_table[3].clone(),
        info_table[5].clone(),
    ];
    let (want_table, _) = sorted(&info_table, &info_curves);
    // The primary BIN_ must match INFO's table. A fallback BIN_
    // (dual-version files) is structurally parsed but its table is
    // allowed to be a subset — specimen EVFX05_05_divingT.efkefc:
    // the SKFE 1500 fallback drops two textures the 1610 primary
    // carries.
    let mut parsed_bins = Vec::new();
    for (i, bin_body) in bins.iter().enumerate() {
        let want = if i == 0 {
            Some(want_table.as_slice())
        } else {
            None
        };
        parsed_bins.push(parse_bin(bin_body, want)?);
    }
    let (skfe_version, dynamic_inputs, post_dynamic_word, node_payload) = parsed_bins
        .into_iter()
        .next()
        .expect("bins checked non-empty");
    let fallback_skfe_version = if bins.len() > 1 {
        // Re-read just the fallback version word for the report.
        let mut fr = Reader::new(bins[1], "BIN_");
        let _ = fr.tag()?;
        Some(fr.i32()?)
    } else {
        None
    };
    Ok(Effect {
        info_version,
        skfe_version,
        resources: info_table,
        curves: info_curves,
        fallback_skfe_version,
        dynamic_inputs,
        post_dynamic_word,
        node_payload,
        edit_size: edit_body.len(),
        edit_hash: hash_hex(edit_body),
        chunks: raw_chunks,
    })
}

fn parse_bin(
    bin_body: &[u8],
    want_table: Option<&[Vec<String>]>,
) -> Result<(i32, Vec<f32>, i32, Vec<u8>), String> {
    let mut br = Reader::new(bin_body, "BIN_");
    if br.tag()? != *b"SKFE" {
        return Err("bad magic: BIN_ does not start with SKFE".to_string());
    }
    let skfe_version = br.i32()?;
    if !SUPPORTED_SKFE_VERSIONS.contains(&skfe_version) {
        return Err(format!("unsupported SKFE version {skfe_version}"));
    }
    let (bin_table, bin_curves) = read_resource_table(&mut br, skfe_version)?;
    let (got_table, _) = sorted(&bin_table, &bin_curves);
    if let Some(want) = want_table
        && got_table != want
    {
        return Err("resource table mismatch between INFO and BIN_".to_string());
    }
    let dyn_count = br.i32()?;
    if !(0..=MAX_DYNAMIC_INPUTS).contains(&dyn_count) {
        return Err(format!(
            "BIN_: dynamic input count {dyn_count} out of bounds"
        ));
    }
    let mut dynamic_inputs = Vec::with_capacity(dyn_count as usize);
    for _ in 0..dyn_count {
        dynamic_inputs.push(br.f32()?);
    }
    let post_dynamic_word = br.i32()?;
    let node_payload = bin_body[br.pos..].to_vec();
    if node_payload.is_empty() {
        return Err("BIN_: empty node payload".to_string());
    }
    Ok((
        skfe_version,
        dynamic_inputs,
        post_dynamic_word,
        node_payload,
    ))
}

impl Effect {
    pub fn resource_total(&self) -> usize {
        self.resources.iter().map(Vec::len).sum::<usize>() + self.curves.len()
    }
    /// Canonical byte serialization of everything the parser
    /// decoded, for seeding the deterministic player.
    pub fn canonical_header(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.info_version.to_le_bytes());
        out.extend_from_slice(&self.skfe_version.to_le_bytes());
        for list in &self.resources {
            out.extend_from_slice(&(list.len() as u32).to_le_bytes());
            for p in list {
                out.extend_from_slice(p.as_bytes());
                out.push(0);
            }
        }
        out.extend_from_slice(&(self.curves.len() as u32).to_le_bytes());
        for p in &self.curves {
            out.extend_from_slice(p.as_bytes());
            out.push(0);
        }
        if let Some(fb) = self.fallback_skfe_version {
            out.extend_from_slice(&fb.to_le_bytes());
        }
        out.extend_from_slice(&(self.dynamic_inputs.len() as u32).to_le_bytes());
        for v in &self.dynamic_inputs {
            out.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        out.extend_from_slice(&self.post_dynamic_word.to_le_bytes());
        out
    }
}
