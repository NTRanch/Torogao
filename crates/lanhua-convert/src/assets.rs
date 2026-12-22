//! Asset census, Phase 1 manifest verification, and pack build.
//!
//! Every file under `game/` is accounted exactly once: it is
//! either packed into `lanhua.assets` or excluded under a named
//! disposition. Files the Phase 1 manifest lists are verified
//! against its SHA-256 values (seat drift is a hard error); files
//! it does not list are the root-level artefacts (executables, the
//! save container, documentation) and are dispositioned by rule.
//! A file no rule covers fails the conversion — the census never
//! silently drops anything.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use lanhua_data::model::AssetEntry;
use sha2::{Digest, Sha256};

/// Why a file is not in the asset pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    Packed,
    /// `Data/Text/**` — superseded by the cured Text corpus, which
    /// the converter ingests from `translation/Text-cured/`.
    SupersededText,
    /// `Data/BasicData/**`, `Data/MapData/**` — source data whose
    /// content enters the bundle through wolfparse's JSON.
    ConvertedSource,
    /// `*.wolf` DXA archive stubs beside the extracted dirs;
    /// extraction is the source of truth (DESIGN §5).
    ArchiveStub,
    /// `Save/**` — the save container is wolfsave's domain, not a
    /// runtime asset.
    SaveContainer,
    /// Corpus executables/DLLs. Never executed, never shipped.
    CorpusBinary,
    /// Root-level documentation (manual, disclaimer).
    Documentation,
}

impl Disposition {
    pub fn as_str(self) -> &'static str {
        match self {
            Disposition::Packed => "packed",
            Disposition::SupersededText => "excluded_superseded_text",
            Disposition::ConvertedSource => "excluded_converted_source",
            Disposition::ArchiveStub => "excluded_archive_stub",
            Disposition::SaveContainer => "excluded_save_container",
            Disposition::CorpusBinary => "excluded_corpus_binary",
            Disposition::Documentation => "excluded_documentation",
        }
    }
}

/// One censused file.
#[derive(Debug)]
pub struct CensusRow {
    pub path: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub in_manifest: bool,
    pub disposition: Disposition,
    pub pack_offset: Option<u64>,
}

pub struct AssetOutcome {
    pub rows: Vec<CensusRow>,
    pub packed: Vec<AssetEntry>,
    pub pack_bytes: u64,
    pub manifest_entries: usize,
    pub manifest_verified: usize,
}

fn disposition_of(rel: &str) -> Result<Disposition, String> {
    let lower = rel.to_ascii_lowercase();
    if rel.starts_with("Save/") {
        return Ok(Disposition::SaveContainer);
    }
    if lower.ends_with(".exe") || lower.ends_with(".dll") {
        return Ok(Disposition::CorpusBinary);
    }
    if rel.starts_with("Data/Text/") {
        return Ok(Disposition::SupersededText);
    }
    if rel.starts_with("Data/BasicData/") || rel.starts_with("Data/MapData/") {
        return Ok(Disposition::ConvertedSource);
    }
    if lower.ends_with(".wolf") {
        return Ok(Disposition::ArchiveStub);
    }
    if !rel.contains('/') && lower.ends_with(".txt") {
        return Ok(Disposition::Documentation);
    }
    Ok(Disposition::Packed)
}

/// Recursively list files under `root`, as `/`-separated relative
/// paths sorted byte-wise (Rust `String` order is byte order).
fn walk(root: &Path) -> Result<Vec<String>, String> {
    fn rec(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<(), String> {
        let entries =
            std::fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("read_dir: {e}"))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let ty = entry
                .file_type()
                .map_err(|e| format!("file_type {rel}: {e}"))?;
            if ty.is_dir() {
                rec(&entry.path(), &rel, out)?;
            } else if ty.is_file() {
                out.push(rel);
            } else {
                return Err(format!("{rel}: neither file nor directory — not accounted"));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    rec(root, "", &mut out)?;
    out.sort();
    Ok(out)
}

/// Parse the Phase 1 `extracted-manifest.sha256` (sha256sum
/// format, paths relative to `game/`).
fn load_manifest(path: &Path) -> Result<BTreeMap<String, [u8; 32]>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read manifest {}: {e}", path.display()))?;
    let mut map = BTreeMap::new();
    for (lineno, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        if line.len() < 66 {
            return Err(format!("manifest line {}: too short", lineno + 1));
        }
        let (hex, rest) = line.split_at(64);
        let rel = rest.trim_start_matches([' ', '*']);
        let mut hash = [0u8; 32];
        for i in 0..32 {
            hash[i] = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)
                .map_err(|_| format!("manifest line {}: bad hash", lineno + 1))?;
        }
        if map.insert(rel.to_string(), hash).is_some() {
            return Err(format!("manifest: duplicate path {rel}"));
        }
    }
    Ok(map)
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&Sha256::digest(bytes));
    out
}

/// Census + verify + pack. Writes the pack file to `pack_path`.
pub fn run(
    game_dir: &Path,
    manifest_path: &Path,
    pack_path: &Path,
) -> Result<AssetOutcome, String> {
    let manifest = load_manifest(manifest_path)?;
    let files = walk(game_dir)?;
    let mut pack = std::fs::File::create(pack_path)
        .map_err(|e| format!("cannot create pack {}: {e}", pack_path.display()))?;
    let mut rows: Vec<CensusRow> = Vec::new();
    let mut packed: Vec<AssetEntry> = Vec::new();
    let mut offset: u64 = 0;
    let mut verified: usize = 0;
    for rel in &files {
        let full: PathBuf = game_dir.join(rel);
        let bytes =
            std::fs::read(&full).map_err(|e| format!("cannot read {}: {e}", full.display()))?;
        let hash = sha256(&bytes);
        let in_manifest = match manifest.get(rel) {
            Some(want) => {
                if *want != hash {
                    return Err(format!(
                        "{rel}: seat drift — file hash does not match the Phase 1 manifest"
                    ));
                }
                verified += 1;
                true
            }
            None => false,
        };
        let disposition = disposition_of(rel)?;
        let mut pack_offset = None;
        if disposition == Disposition::Packed {
            pack.write_all(&bytes)
                .map_err(|e| format!("pack write failed at {rel}: {e}"))?;
            packed.push(AssetEntry {
                path: rel.clone(),
                size: bytes.len() as u64,
                sha256: hash,
                pack_offset: offset,
            });
            pack_offset = Some(offset);
            offset += bytes.len() as u64;
        }
        rows.push(CensusRow {
            path: rel.clone(),
            size: bytes.len() as u64,
            sha256: hash,
            in_manifest,
            disposition,
            pack_offset,
        });
    }
    // Every manifest entry must name a real file (a manifest entry
    // with no file is drift in the other direction).
    for rel in manifest.keys() {
        if !files.iter().any(|f| f == rel) {
            return Err(format!(
                "manifest lists {rel} but the file is absent from game/"
            ));
        }
    }
    pack.flush().map_err(|e| format!("pack flush: {e}"))?;
    Ok(AssetOutcome {
        rows,
        packed,
        pack_bytes: offset,
        manifest_entries: manifest.len(),
        manifest_verified: verified,
    })
}

/// Verify a written pack against the bundle's asset manifest:
/// each entry's byte range must hash to the recorded SHA-256, and
/// the pack must be exactly the summed length.
pub fn verify_pack(pack_path: &Path, entries: &[AssetEntry]) -> Result<(), String> {
    let mut file = std::fs::File::open(pack_path)
        .map_err(|e| format!("cannot open pack {}: {e}", pack_path.display()))?;
    let total: u64 = entries.iter().map(|e| e.size).sum();
    let meta = file.metadata().map_err(|e| format!("pack metadata: {e}"))?;
    if meta.len() != total {
        return Err(format!(
            "pack length {} != summed asset sizes {total}",
            meta.len()
        ));
    }
    use std::io::{Read, Seek, SeekFrom};
    let mut buf: Vec<u8> = Vec::new();
    for e in entries {
        file.seek(SeekFrom::Start(e.pack_offset))
            .map_err(|e2| format!("pack seek: {e2}"))?;
        buf.clear();
        buf.resize(e.size as usize, 0);
        file.read_exact(&mut buf)
            .map_err(|e2| format!("pack read {}: {e2}", e.path))?;
        if sha256(&buf) != e.sha256 {
            return Err(format!("asset {}: pack bytes fail their SHA-256", e.path));
        }
    }
    Ok(())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
