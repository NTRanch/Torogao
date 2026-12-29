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

/// One named splice edit (Stage 4): the only edits the
/// retained-span writer can honour byte-truthfully — replace one
/// resource-path entry, or set one dynamic-input default. There
/// is no semantic re-serialisation: each edit replaces the exact
/// byte span of the old value inside the retained INFO / primary
/// BIN_ chunk bodies and leaves every other byte untouched.
#[derive(Debug, Clone, PartialEq)]
pub enum EfkEdit {
    /// Replace entry `index` of the resource list named by
    /// `kind` (one of [`RESOURCE_KINDS`], or `"curves"`).
    Resource {
        kind: String,
        index: usize,
        value: String,
    },
    /// Set the f32 default of dynamic input `index`.
    DynamicInput { index: usize, value: f32 },
}

/// Byte span of one path entry (char-count word + UTF-16LE
/// bytes) inside a chunk body, with its decoded text.
struct PathSpan {
    start: usize,
    end: usize,
    text: String,
}

/// Walk a resource table inside `body` starting at `pos`,
/// recording the span of every entry. `lists` counts the lists
/// (6, plus curves when the version gates it in).
fn table_spans(
    body: &[u8],
    mut pos: usize,
    version: i32,
    ctx: &str,
) -> Result<(Vec<Vec<PathSpan>>, usize), String> {
    let mut lists = Vec::new();
    let n_lists = if version >= 1607 { 7 } else { 6 };
    for _ in 0..n_lists {
        let mut r = Reader::new(body, "EFKE");
        r.pos = pos;
        let count = r.i32()?;
        if !(0..=MAX_RESOURCES_PER_LIST).contains(&count) {
            return Err(format!("{ctx}: resource count {count} out of bounds"));
        }
        let mut spans = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let start = r.pos;
            let chars = r.i32()?;
            if !(1..=MAX_PATH_CHARS).contains(&chars) {
                return Err(format!("{ctx}: path char count {chars} out of bounds"));
            }
            let raw = r.take((chars as usize) * 2)?;
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            let text = String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_string();
            spans.push(PathSpan {
                start,
                end: r.pos,
                text,
            });
        }
        pos = r.pos;
        lists.push(spans);
    }
    Ok((lists, pos))
}

fn encode_path(value: &str) -> Result<Vec<u8>, String> {
    if value.is_empty() {
        return Err("resource path must not be empty".to_string());
    }
    if value.contains('\0') {
        return Err("resource path must not contain a NUL character".to_string());
    }
    let units: Vec<u16> = value.encode_utf16().collect();
    let chars = units.len() + 1;
    if chars > MAX_PATH_CHARS as usize {
        return Err(format!(
            "resource path of {chars} chars exceeds the {MAX_PATH_CHARS} cap"
        ));
    }
    let mut out = Vec::with_capacity(4 + chars * 2);
    out.extend_from_slice(&(chars as i32).to_le_bytes());
    for u in units.iter().chain(std::iter::once(&0u16)) {
        out.extend_from_slice(&u.to_le_bytes());
    }
    Ok(out)
}

fn splice(body: &mut Vec<u8>, start: usize, end: usize, replacement: &[u8]) {
    body.splice(start..end, replacement.iter().copied());
}

/// Apply named splice edits to a parsed effect's retained spans
/// and return the new file bytes. The INFO chunk and the primary
/// BIN_ chunk are spliced (they carry the same table; a fallback
/// BIN_ keeps its own subset table and defaults, untouched, as
/// the parser's cross-check binds the primary only). The result
/// is re-parsed before returning: every edit must read back, or
/// the splice is an internal error. Refusals name the cause:
/// unknown list kind, index out of range, or a path entry not
/// found in the primary BIN_.
pub fn apply_edits(effect: &Effect, edits: &[EfkEdit]) -> Result<Vec<u8>, String> {
    let mut chunks = effect.chunks.clone();
    let info_idx = chunks
        .iter()
        .position(|c| &c.tag == b"INFO")
        .ok_or("missing INFO chunk")?;
    let bin_idx = chunks
        .iter()
        .position(|c| &c.tag == b"BIN_")
        .ok_or("missing BIN_ chunk")?;
    for edit in edits {
        match edit {
            EfkEdit::Resource { kind, index, value } => {
                // Runtime kind index; curves is list 6 in both
                // chunk tables when the version carries it.
                let runtime = if kind == "curves" {
                    6usize
                } else {
                    RESOURCE_KINDS
                        .iter()
                        .position(|k| k == kind)
                        .ok_or_else(|| format!("unknown resource list kind {kind:?}"))?
                };
                let replacement = encode_path(value)?;
                // INFO: disk order swaps runtime lists 3/4.
                let info_list = match runtime {
                    3 => 4,
                    4 => 3,
                    n => n,
                };
                {
                    let body = &mut chunks[info_idx].body;
                    let (lists, _) = table_spans(body, 4, effect.info_version, "INFO")?;
                    let list = lists.get(info_list).ok_or_else(|| {
                        format!(
                            "resource list {kind} not present in INFO (version {})",
                            effect.info_version
                        )
                    })?;
                    let span = list.get(*index).ok_or_else(|| {
                        format!(
                            "resource index {index} out of range for list {kind} ({} entries)",
                            list.len()
                        )
                    })?;
                    let (start, end) = (span.start, span.end);
                    splice(body, start, end, &replacement);
                }
                // BIN_: runtime order; the entry is found by its
                // old value (the exporter sorts BIN_ lists, so
                // the INFO index does not carry over).
                let old = if runtime == 6 {
                    effect.curves.get(*index)
                } else {
                    effect.resources[runtime].get(*index)
                }
                .ok_or_else(|| format!("resource index {index} out of range for list {kind}"))?;
                let body = &mut chunks[bin_idx].body;
                let (lists, _) = table_spans(body, 8, effect.skfe_version, "BIN_")?;
                let list = lists.get(runtime).ok_or_else(|| {
                    format!(
                        "resource list {kind} not present in BIN_ (version {})",
                        effect.skfe_version
                    )
                })?;
                let span = list
                    .iter()
                    .find(|s| &s.text == old)
                    .ok_or_else(|| format!("path entry not found in BIN_ list {kind}: {old}"))?;
                let (start, end) = (span.start, span.end);
                splice(body, start, end, &replacement);
            }
            EfkEdit::DynamicInput { index, value } => {
                if *index >= effect.dynamic_inputs.len() {
                    return Err(format!(
                        "dynamic input index {index} out of range ({} inputs)",
                        effect.dynamic_inputs.len()
                    ));
                }
                let body = &mut chunks[bin_idx].body;
                let (_, after_table) = table_spans(body, 8, effect.skfe_version, "BIN_")?;
                let mut r = Reader::new(body, "BIN_");
                r.pos = after_table;
                let count = r.i32()?;
                if *index >= count as usize {
                    return Err(format!(
                        "dynamic input index {index} out of range ({count} inputs)"
                    ));
                }
                let at = after_table + 4 + index * 4;
                body[at..at + 4].copy_from_slice(&value.to_bits().to_le_bytes());
            }
        }
    }
    let mut edited = effect.clone();
    edited.chunks = chunks;
    let bytes = write(&edited);
    // Self-check: the spliced bytes must re-parse with every
    // edit visible, or the splice disagreed with the parser.
    let check = parse(&bytes)?;
    for edit in edits {
        match edit {
            EfkEdit::Resource { kind, index, value } => {
                let got = if kind == "curves" {
                    check.curves.get(*index)
                } else {
                    let runtime = RESOURCE_KINDS.iter().position(|k| k == kind).unwrap();
                    check.resources[runtime].get(*index)
                };
                if got != Some(value) {
                    return Err(format!(
                        "internal: edit to {kind}[{index}] did not read back"
                    ));
                }
            }
            EfkEdit::DynamicInput { index, value } => {
                if check.dynamic_inputs.get(*index).map(|v| v.to_bits()) != Some(value.to_bits()) {
                    return Err(format!(
                        "internal: dynamic input {index} edit did not read back"
                    ));
                }
            }
        }
    }
    Ok(bytes)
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
