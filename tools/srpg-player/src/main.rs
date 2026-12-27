//! SRPG Studio player — clean-room, estate-authored (G-T4,
//! 2026-12-27).
//!
//! Two layers in one tool, following the class's format of record
//! (fathom's `srpg_studio.rs` census module; all code here is
//! written fresh in torogao's tree):
//!
//! 1. A container layer that loads a real extracted SRPG Studio
//!    game tree: `environment.evs` (RC2-CBC + head XOR mask →
//!    SUPO plaintext + the resource key), `data.dts` (SDTS header,
//!    the JS script section, and the RC4-decrypted Project.srpgs
//!    tail with its frame parse), `runtime.rts` (the SRTS section /
//!    record grammar with the PNG-carve cross-check), and
//!    `language.dat` (RC2-CBC string-table records). `--census`
//!    prints the assertable facts.
//!
//! 2. A tactics core implementing the title's measured combat
//!    formula layer (read from Dominant Tale's own script corpus;
//!    the formula of record in the title's RE record §3): pow−def
//!    with physical/magic defense selection, effective weapon-power
//!    rescale, halve-after-defense, crit after halving, NOGUARD,
//!    HPMINIMUM (−1 sentinel: the blow lands but never reduces the
//!    target below 1 HP), hit−avoid clamped [0,100] with the
//!    immortal 99 cap, pursuit by agility gap, sign-preserving
//!    growth rolls, EXP baseline 100, the Dominate / Bypass / drunk
//!    skill overrides, typed damage items, wand recovery, and the
//!    durability sell-price rule. Content ships as data packs
//!    (`packs/*.json`); the DataConfig parameters the original
//!    keeps in its binary data layer are pack data, marked
//!    NOT-EXTRACTED (effective 200, critical 300, pursuit gap 4,
//!    Dominate invocation 25%).
//!
//! The project database body's per-table record grammar is NOT
//! recovered (fathom's census: characterised, not field-decoded),
//! so a title's units and maps do not flow from its own data.dts
//! into the tactics core; packs stay authored data. That boundary
//! is named, not hidden. The player does not execute the title's
//! JavaScript; it implements the script corpus's measured
//! semantics.

mod crypto;
mod json;
mod tactics;

use crypto::{hex, md5, rc2_cbc_decrypt, rc4};
use std::collections::BTreeMap;
use std::path::Path;

pub fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

fn utf16le_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

/// The EVS / language.dat key: MD5 of `"_du"` in UTF-16LE.
fn evs_key() -> [u8; 16] {
    md5(&utf16le_bytes("_du"))
}

/// The Project.srpgs RC4 key bytes: the first 8 bytes of the
/// UTF-16LE encoding of `"_dynamic"` (the RC4 key is their MD5).
fn project_rc4_key_bytes() -> [u8; 8] {
    let full = utf16le_bytes("_dynamic");
    let mut out = [0u8; 8];
    out.copy_from_slice(&full[..8]);
    out
}

/// The fixed 16-byte XOR mask over the EVS buffer head.
const EVS_XOR_MASK: [u8; 16] = [
    0x54, 0x94, 0xC1, 0x58, 0xF4, 0x4C, 0x92, 0x1B, 0xAD, 0xE0, 0x9E, 0x3A, 0x49, 0xD1, 0xC9, 0x92,
];

// ------------------------------------------------------------ EVS

pub struct Evs {
    pub version: u32,
    pub resource_key: [u8; 16],
    pub plaintext_len: usize,
}

pub fn decrypt_evs(evs: &[u8]) -> Result<Evs, String> {
    if evs.len() < 32 {
        return Err(format!(
            "environment.evs is {} bytes, too small for the masked head",
            evs.len()
        ));
    }
    let mut buf = evs.to_vec();
    for i in 0..16 {
        buf[i] ^= EVS_XOR_MASK[i];
    }
    let plain = rc2_cbc_decrypt(&evs_key(), 128, &buf)?;
    if !plain.starts_with(b"SUPO") {
        return Err(
            "environment.evs decryption did not open with the SUPO magic; the EVS key derivation does not hold for this file"
                .to_string(),
        );
    }
    let version = u32_at(&plain, 4).unwrap_or(0);
    let mut resource_key = [0u8; 16];
    resource_key.copy_from_slice(&plain[16..32]);
    Ok(Evs {
        version,
        resource_key,
        plaintext_len: plain.len(),
    })
}

// ------------------------------------------------------------ DTS

pub struct Dts {
    pub encrypted: u32,
    pub version: u32,
    pub load_runtime: u32,
    pub present_segments: u32,
    pub section_offsets_nonzero: usize,
    pub script_count: usize,
    pub script_names: Vec<String>,
    pub script_section_exact: bool,
    pub project: Vec<u8>,
    pub project_cross_verify: Option<bool>,
    pub blob: ProjectBlob,
}

pub struct ProjectBlob {
    pub head_vector: Vec<u32>,
    pub directory_count: usize,
    pub directory_japanese: usize,
    pub tail_pairs: usize,
    pub tail_count_matches: bool,
    pub tiles_exactly: bool,
}

fn parse_script_section(bytes: &[u8]) -> (usize, usize, Vec<String>) {
    let Some(count) = u32_at(bytes, 0) else {
        return (0, 0, Vec::new());
    };
    let mut pos = 4usize;
    let mut names = Vec::new();
    for _ in 0..count {
        let Some(plen) = u32_at(bytes, pos) else {
            break;
        };
        pos += 4;
        let plen = plen as usize;
        if pos + plen > bytes.len() {
            break;
        }
        let raw = &bytes[pos..pos + plen];
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|w| u16::from_le_bytes([w[0], w[1]]))
            .collect();
        names.push(
            String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_string(),
        );
        pos += plen;
        let Some(blen) = u32_at(bytes, pos) else {
            break;
        };
        pos += 4 + blen as usize;
        if pos > bytes.len() {
            break;
        }
    }
    (count as usize, pos, names)
}

fn read_utf16z_bounded(bytes: &[u8], pos: usize, max_units: usize) -> Option<(String, usize)> {
    let mut units = Vec::new();
    let mut p = pos;
    while p + 2 <= bytes.len() && units.len() <= max_units {
        let u = u16::from_le_bytes([bytes[p], bytes[p + 1]]);
        p += 2;
        if u == 0 {
            return Some((String::from_utf16_lossy(&units), p));
        }
        units.push(u);
    }
    None
}

fn parse_project_blob(blob: &[u8]) -> Result<ProjectBlob, String> {
    if blob.len() < 80 {
        return Err(format!(
            "Project.srpgs blob is {} bytes, too small for its 80-byte head",
            blob.len()
        ));
    }
    let head_vector: Vec<u32> = (0..16)
        .map(|i| u32_at(blob, 16 + 4 * i).unwrap_or(0))
        .collect();
    let mut directory_count = 0usize;
    let mut directory_japanese = 0usize;
    let mut pos = 0usize;
    while pos + 8 <= blob.len() {
        if let Some((text, next)) = read_utf16z_bounded(blob, pos, 2048) {
            let chars = text.chars().count();
            if chars >= 4 && text.chars().all(|c| !c.is_control()) {
                if text.chars().any(|c| {
                    ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c)
                }) {
                    directory_japanese += 1;
                }
                directory_count += 1;
                pos = next;
                continue;
            }
        }
        pos += 2;
    }
    let mut end = blob.len();
    let mut pairs = 0usize;
    while end >= 8 && u32_at(blob, end - 8) == Some(100) {
        pairs += 1;
        end -= 8;
    }
    if pairs < 2 || end < 16 {
        return Err("Project.srpgs blob has no terminal (100, id) index table".to_string());
    }
    let tail_offset = end - 16;
    let tail_count = u32_at(blob, tail_offset + 8).unwrap_or(0) as usize;
    Ok(ProjectBlob {
        head_vector,
        directory_count,
        directory_japanese,
        tail_pairs: pairs,
        tail_count_matches: tail_count == pairs,
        tiles_exactly: tail_offset >= 80 && tail_offset + 16 + 8 * pairs == blob.len(),
    })
}

pub fn load_dts(bytes: &[u8], resource_key: Option<[u8; 16]>) -> Result<Dts, String> {
    if bytes.len() < 168 || &bytes[0..4] != b"SDTS" {
        return Err("not an SDTS container (magic or truncated header)".to_string());
    }
    let field = |off: usize| u32_at(bytes, off).unwrap_or(0);
    let project_offset = field(20) as usize;
    let script_end = 168 + project_offset;
    let section = bytes
        .get(168..script_end)
        .ok_or_else(|| "SDTS project offset runs past the file".to_string())?;
    let (count, consumed, names) = parse_script_section(section);
    let tail = bytes
        .get(script_end..)
        .ok_or_else(|| "SDTS project offset runs past the file".to_string())?;
    let project = rc4(&md5(&project_rc4_key_bytes()), tail);
    let blob = parse_project_blob(&project)?;
    Ok(Dts {
        encrypted: field(4),
        version: field(8),
        load_runtime: field(12),
        present_segments: field(16),
        section_offsets_nonzero: (0..36).filter(|&i| field(24 + 4 * i) != 0).count(),
        script_count: count,
        script_names: names,
        script_section_exact: consumed == section.len(),
        project_cross_verify: resource_key.map(|k| project.len() >= 16 && project[..16] == k[..]),
        blob,
        project,
    })
}

// ------------------------------------------------------------ RTS

pub struct Rts {
    pub version: u32,
    pub declared_total: usize,
    pub section_count: usize,
    pub total_records: usize,
    pub total_subpayloads: usize,
    pub png_subpayloads: usize,
    pub png_iend_terminated: usize,
    pub png_carved: usize,
    pub trailer_bytes: usize,
}

fn magic_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        Some("jpeg")
    } else if bytes.starts_with(&[0xff, 0xfb]) || bytes.starts_with(b"ID3") {
        Some("mp3")
    } else if bytes.starts_with(b"OggS") {
        Some("ogg")
    } else {
        None
    }
}

fn carve_pngs(bytes: &[u8]) -> usize {
    const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    const IEND: &[u8; 8] = b"IEND\xaeB\x60\x82";
    let mut count = 0usize;
    let mut pos = 0usize;
    while let Some(rel) = bytes[pos..].windows(8).position(|w| w == SIG) {
        let start = pos + rel;
        let Some(rel_end) = bytes[start + 8..].windows(8).position(|w| w == IEND) else {
            break;
        };
        count += 1;
        pos = start + 8 + rel_end + 8;
    }
    count
}

pub fn load_rts(bytes: &[u8]) -> Result<Rts, String> {
    if bytes.len() < 16 || &bytes[0..4] != b"SRTS" {
        return Err("not an SRTS container (magic or truncated header)".to_string());
    }
    let field = |off: usize| -> Result<u32, String> {
        u32_at(bytes, off).ok_or_else(|| "SRTS header truncated".to_string())
    };
    let version = field(4)?;
    let declared_total = field(8)? as usize;
    let first = field(12)? as usize;
    if declared_total > bytes.len() {
        return Err(format!(
            "SRTS declared total {declared_total} runs past the {}-byte file",
            bytes.len()
        ));
    }
    if first < 12 || (first - 12) % 4 != 0 {
        return Err(format!(
            "SRTS first section offset {first} does not bound a u32 section directory"
        ));
    }
    let section_count = (first - 12) / 4;
    let mut offsets = Vec::with_capacity(section_count);
    for i in 0..section_count {
        offsets.push(field(12 + 4 * i)? as usize);
    }
    if offsets[0] != first {
        return Err("SRTS section directory does not start at its own end".to_string());
    }
    if offsets.windows(2).any(|w| w[1] < w[0]) || offsets[section_count - 1] > declared_total {
        return Err("SRTS section offsets are not monotonic within the declared total".to_string());
    }
    let mut total_records = 0usize;
    let mut total_subpayloads = 0usize;
    let mut png_subpayloads = 0usize;
    let mut png_iend_terminated = 0usize;
    for i in 0..section_count {
        let start = offsets[i];
        let end = if i + 1 < section_count {
            offsets[i + 1]
        } else {
            declared_total
        };
        let span = &bytes[start..end];
        if span.is_empty() {
            continue;
        }
        let count = u32_at(span, 0).ok_or_else(|| format!("SRTS section {i} truncated"))? as usize;
        if 4 + 4 * count > span.len() {
            return Err(format!(
                "SRTS section {i} record directory ({count} records) overruns the section"
            ));
        }
        let mut rec_offsets = Vec::with_capacity(count);
        for j in 0..count {
            rec_offsets.push(u32_at(span, 4 + 4 * j).unwrap_or(0) as usize);
        }
        if count > 0 && rec_offsets[0] != 4 + 4 * count {
            return Err(format!(
                "SRTS section {i} first record offset {} != directory end {}",
                rec_offsets[0],
                4 + 4 * count
            ));
        }
        if rec_offsets.windows(2).any(|w| w[1] <= w[0]) {
            return Err(format!(
                "SRTS section {i} record offsets are not strictly increasing"
            ));
        }
        for (j, &ro) in rec_offsets.iter().enumerate() {
            let rend = if j + 1 < count {
                rec_offsets[j + 1]
            } else {
                span.len()
            };
            if ro >= rend {
                return Err(format!(
                    "SRTS section {i} record {j} has an empty or inverted span"
                ));
            }
            let rec = &span[ro..rend];
            let (subs, pngs, iends) = parse_srts_record(rec, i, j)?;
            total_records += 1;
            total_subpayloads += subs;
            png_subpayloads += pngs;
            png_iend_terminated += iends;
        }
    }
    Ok(Rts {
        version,
        declared_total,
        section_count,
        total_records,
        total_subpayloads,
        png_subpayloads,
        png_iend_terminated,
        png_carved: carve_pngs(bytes),
        trailer_bytes: bytes.len() - declared_total,
    })
}

/// Parse one SRTS record span; returns (sub-payloads, PNG
/// sub-payloads, IEND-terminated PNG sub-payloads).
fn parse_srts_record(
    rec: &[u8],
    section: usize,
    index: usize,
) -> Result<(usize, usize, usize), String> {
    let bad = |what: String| format!("SRTS section {section} record {index}: {what}");
    let name_len = u32_at(rec, 0).ok_or_else(|| bad("truncated name length".to_string()))? as usize;
    if name_len < 2 || name_len % 2 != 0 || 4 + name_len > rec.len() {
        return Err(bad(format!("implausible name byte length {name_len}")));
    }
    let units: Vec<u16> = rec[4..4 + name_len]
        .chunks_exact(2)
        .map(|w| u16::from_le_bytes([w[0], w[1]]))
        .collect();
    if units.last() != Some(&0) {
        return Err(bad("name is not NUL-terminated".to_string()));
    }
    if String::from_utf16(&units[..units.len() - 1]).is_err() {
        return Err(bad("name is not valid UTF-16".to_string()));
    }
    let mut pos = 4 + name_len;
    let field_at = |pos: usize| -> Result<u32, String> {
        u32_at(rec, pos).ok_or_else(|| bad("truncated record fields".to_string()))
    };
    let _field_a = field_at(pos)?;
    let _field_b = field_at(pos + 4)?;
    let sub_count = field_at(pos + 8)? as usize;
    pos += 12;
    if sub_count > 4096 {
        return Err(bad(format!("implausible sub-payload count {sub_count}")));
    }
    let mut sub_sizes = Vec::with_capacity(sub_count);
    for k in 0..sub_count {
        sub_sizes.push(field_at(pos + 4 * k)?);
    }
    pos += 4 * sub_count;
    let mut pngs = 0usize;
    let mut iends = 0usize;
    for &size in &sub_sizes {
        let size = size as usize;
        let payload = rec
            .get(pos..pos + size)
            .ok_or_else(|| bad("sub-payload overruns the record".to_string()))?;
        if magic_kind(payload) == Some("png") {
            pngs += 1;
            if payload.ends_with(b"IEND\xaeB\x60\x82") {
                iends += 1;
            }
        }
        pos += size;
    }
    if pos != rec.len() {
        return Err(bad(format!(
            "record fields and payloads end at {pos}, record span is {}",
            rec.len()
        )));
    }
    Ok((sub_count, pngs, iends))
}

// ------------------------------------------------------- language.dat

pub struct Language {
    pub records: usize,
    pub length_mismatches: usize,
    pub terminated_exactly: bool,
    pub padding_bytes: usize,
    pub samples: Vec<String>,
}

fn read_utf16z(bytes: &[u8], pos: usize) -> Option<(String, usize)> {
    read_utf16z_bounded(bytes, pos, usize::MAX / 2)
}

pub fn load_language(ciphertext: &[u8]) -> Result<Language, String> {
    let padded = rc2_cbc_decrypt(&evs_key(), 128, ciphertext)?;
    let pad = *padded.last().unwrap_or(&0) as usize;
    if pad == 0
        || pad > 8
        || padded.len() < pad
        || !padded[padded.len() - pad..]
            .iter()
            .all(|&b| b as usize == pad)
    {
        return Err("language.dat plaintext does not end with valid PKCS#7 padding".to_string());
    }
    let plain = &padded[..padded.len() - pad];
    let Some((_, mut pos)) = read_utf16z(plain, 16) else {
        return Err("language plaintext has no first record after the head".to_string());
    };
    let mut records = 1usize;
    let mut mismatches = 0usize;
    let mut samples = Vec::new();
    loop {
        if pos + 4 > plain.len() {
            break;
        }
        let expect = u32_at(plain, pos).unwrap_or(0) as usize;
        pos += 4;
        let Some((text, next)) = read_utf16z(plain, pos) else {
            break;
        };
        if expect != next - pos {
            mismatches += 1;
        }
        pos = next;
        records += 1;
        if samples.len() < 5 {
            samples.push(text);
        }
        if pos >= plain.len() {
            break;
        }
    }
    Ok(Language {
        records,
        length_mismatches: mismatches,
        terminated_exactly: pos == plain.len(),
        padding_bytes: pad,
        samples,
    })
}

// ------------------------------------------------------------ tree

pub struct Tree {
    pub evs: Evs,
    pub dts: Dts,
    pub rts: Rts,
    pub language: Language,
    pub srk_files: usize,
    pub srk_recognised: BTreeMap<&'static str, usize>,
}

pub fn load_tree(dir: &Path) -> Result<Tree, String> {
    let read = |name: &str| -> Result<Vec<u8>, String> {
        std::fs::read(dir.join(name)).map_err(|e| format!("cannot read {name}: {e}"))
    };
    let evs = decrypt_evs(&read("environment.evs")?)?;
    let dts = load_dts(&read("data.dts")?, Some(evs.resource_key))?;
    let rts = load_rts(&read("runtime.rts")?)?;
    let language = load_language(&read("language.dat")?)?;
    // .srk resources anywhere under Graphics/: RC4 under MD5 of the
    // resource key; count recognised payload magics.
    let rc4_key = md5(&evs.resource_key);
    let mut srk_files = 0usize;
    let mut recognised: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&d) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().map(|e| e == "srk").unwrap_or(false) {
                    srk_files += 1;
                    if let Ok(bytes) = std::fs::read(&p) {
                        let plain = rc4(&rc4_key, &bytes);
                        if let Some(kind) = magic_kind(&plain) {
                            *recognised.entry(kind).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
    }
    Ok(Tree {
        evs,
        dts,
        rts,
        language,
        srk_files,
        srk_recognised: recognised,
    })
}

pub fn census_lines(tree: &Tree) -> Vec<String> {
    let mut out = vec![
        format!("evs_version={}", tree.evs.version),
        format!("evs_plaintext_bytes={}", tree.evs.plaintext_len),
        format!("resource_key_sha256={}", hex(&md5(&tree.evs.resource_key))),
        format!("dts_version={}", tree.dts.version),
        format!("dts_encrypted={}", tree.dts.encrypted),
        format!("dts_present_segments={}", tree.dts.present_segments),
        format!(
            "dts_section_offsets_nonzero={}",
            tree.dts.section_offsets_nonzero
        ),
        format!("scripts={}", tree.dts.script_count),
        format!("script_section_exact={}", tree.dts.script_section_exact),
        format!("project_bytes={}", tree.dts.project.len()),
        format!(
            "project_cross_verify={}",
            tree.dts.project_cross_verify.unwrap_or(false)
        ),
        format!(
            "project_directory_strings={}",
            tree.dts.blob.directory_count
        ),
        format!(
            "project_directory_japanese={}",
            tree.dts.blob.directory_japanese
        ),
        format!("project_tail_pairs={}", tree.dts.blob.tail_pairs),
        format!(
            "project_tail_count_matches={}",
            tree.dts.blob.tail_count_matches
        ),
        format!("project_tiles_exactly={}", tree.dts.blob.tiles_exactly),
        format!("rts_version={}", tree.rts.version),
        format!("rts_sections={}", tree.rts.section_count),
        format!("rts_records={}", tree.rts.total_records),
        format!("rts_subpayloads={}", tree.rts.total_subpayloads),
        format!("rts_png={}", tree.rts.png_subpayloads),
        format!("rts_png_iend={}", tree.rts.png_iend_terminated),
        format!("rts_png_carved={}", tree.rts.png_carved),
        format!(
            "rts_png_parse_matches_carve={}",
            tree.rts.png_subpayloads == tree.rts.png_carved
        ),
        format!("language_records={}", tree.language.records),
        format!(
            "language_length_mismatches={}",
            tree.language.length_mismatches
        ),
        format!(
            "language_terminated_exactly={}",
            tree.language.terminated_exactly
        ),
        format!("srk_files={}", tree.srk_files),
    ];
    for (kind, n) in &tree.srk_recognised {
        out.push(format!("srk_magic_{kind}={n}"));
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut content: Option<String> = None;
    let mut pack_path: Option<String> = None;
    let mut script_path: Option<String> = None;
    let mut census = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--content" => {
                content = args.get(i + 1).cloned();
                i += 2;
            }
            "--pack" => {
                pack_path = args.get(i + 1).cloned();
                i += 2;
            }
            "--script" => {
                script_path = args.get(i + 1).cloned();
                i += 2;
            }
            "--census" => {
                census = true;
                i += 1;
            }
            _ => i += 1,
        }
    }
    if census {
        let dir = content.expect("--content <tree dir> required with --census");
        match load_tree(Path::new(&dir)) {
            Ok(tree) => {
                for line in census_lines(&tree) {
                    println!("{line}");
                }
            }
            Err(e) => {
                eprintln!("CENSUS FAIL: {e}");
                std::process::exit(2);
            }
        }
        return;
    }
    let pack = pack_path.expect("--pack <pack.json> required");
    let script = script_path.expect("--script <file> required");
    let pack_text = std::fs::read_to_string(&pack).expect("pack readable");
    let script_text = std::fs::read_to_string(&script).expect("script readable");
    let (lines, result) = tactics::run_pack_script(&pack_text, &script_text);
    for l in &lines {
        println!("{l}");
    }
    if let Err(e) = result {
        eprintln!("SCRIPT FAIL: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
