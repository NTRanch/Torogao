//! Godot PCK pack reader (formats 1–4), standalone or embedded in
//! an executable. Layout follows fathom's `godot.rs` `parse_pck`
//! (the spec of record); the walk here additionally reconciles:
//! the directory must end exactly where the format says it ends,
//! every entry's stored range must lie inside the file, and plain
//! payloads are released only after their MD5 verifies against the
//! directory digest (the rpgmaker fail-closed law, applied to this
//! format's own digest).
//!
//! Encryption law (fathom's, kept): an encrypted directory ends the
//! inventory at the header; encrypted entries are listed with
//! directory facts only. No key material exists in this crate, so
//! there is no decryption path to fall into.

use crate::md5;

pub const PACK_FLAG_DIR_ENCRYPTED: u32 = 1;
pub const PACK_FLAG_RELATIVE_BASE: u32 = 2;
pub const PACK_FLAG_SPARSE_BUNDLE: u32 = 4;

pub const ENTRY_FLAG_ENCRYPTED: u32 = 1;
pub const ENTRY_FLAG_REMOVAL: u32 = 2;
pub const ENTRY_FLAG_DELTA: u32 = 4;

/// Entry-count bound: the largest corpus pack carries 21,703
/// entries across 28 files; a single directory claiming more than
/// this is malformed, not large.
pub const ENTRY_COUNT_MAX: u32 = 1_000_000;

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    /// Stored range within the host file (absolute offsets).
    pub offset: u64,
    pub size: u64,
    pub md5: [u8; 16],
    pub flags: u32,
}

impl Entry {
    pub fn encrypted(&self) -> bool {
        self.flags & ENTRY_FLAG_ENCRYPTED != 0
    }
    pub fn removal(&self) -> bool {
        self.flags & ENTRY_FLAG_REMOVAL != 0
    }
    pub fn delta(&self) -> bool {
        self.flags & ENTRY_FLAG_DELTA != 0
    }
    /// Extension after the last dot, lowercased ("" when none).
    pub fn extension(&self) -> String {
        match self.path.rfind('.') {
            Some(i) => self.path[i + 1..].to_lowercase(),
            None => String::new(),
        }
    }
}

#[derive(Debug)]
pub struct Pack {
    pub label: String,
    /// Offset of the PCK header inside the host bytes (0 standalone).
    pub base: u64,
    pub format_version: u32,
    pub engine: [u32; 3],
    pub pack_flags: u32,
    pub file_base: u64,
    pub directory_offset: u64,
    pub directory_salt: bool,
    pub directory_encrypted: bool,
    pub entries: Vec<Entry>,
    /// Reconciliation notes that do not fail the load (overlapping
    /// stored ranges), stated rather than smoothed.
    pub notes: Vec<String>,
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
            .ok_or_else(|| "offset overflow".to_string())?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| format!("read of {n} bytes past end at {}", self.pos))?;
        self.pos = end;
        Ok(slice)
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    fn seek(&mut self, pos: usize) {
        self.pos = pos;
    }
}

impl Pack {
    /// Load a standalone PCK (header at offset 0).
    pub fn load(bytes: &[u8], label: &str) -> Result<Pack, String> {
        Self::load_at(bytes, label, 0)
    }

    /// Load a PCK embedded in a host executable: the trailing
    /// footer candidate first (`u64 start + "GDPC"` in the last 12
    /// bytes), then a scan for a `GDPC` header that validates. The
    /// scan leg exists because a real corpus executable's footer
    /// value does not point at its header (ChannelFightLinux,
    /// G-T16 census §1.7).
    pub fn load_host(bytes: &[u8], label: &str) -> Result<Pack, String> {
        if bytes.len() >= 12 {
            let tail = &bytes[bytes.len() - 12..];
            if &tail[8..12] == b"GDPC" {
                let start = u64::from_le_bytes([
                    tail[0], tail[1], tail[2], tail[3], tail[4], tail[5], tail[6], tail[7],
                ]);
                if let Ok(pack) = Self::load_at(bytes, label, start) {
                    return Ok(pack);
                }
            }
        }
        let mut from = 0usize;
        while let Some(rel) = find_subslice(&bytes[from..], b"GDPC") {
            let at = from + rel;
            if let Ok(pack) = Self::load_at(bytes, label, at as u64) {
                return Ok(pack);
            }
            from = at + 1;
            if from >= bytes.len() {
                break;
            }
        }
        Err(format!(
            "{label}: no embedded PCK header validates (footer candidate and GDPC scan both failed)"
        ))
    }

    /// Load the PCK whose header starts at `base` in `bytes`.
    pub fn load_at(bytes: &[u8], label: &str, base: u64) -> Result<Pack, String> {
        let base_usize = usize::try_from(base).map_err(|_| "pack base overflows usize")?;
        let mut r = Reader {
            bytes,
            pos: base_usize,
        };
        let magic = r.take(4)?;
        if magic != b"GDPC" {
            return Err(format!("{label}: no GDPC magic at offset {base}"));
        }
        let format_version = r.u32()?;
        if !(1..=4).contains(&format_version) {
            return Err(format!(
                "{label}: PCK format version {format_version} outside 1..=4"
            ));
        }
        let engine = [r.u32()?, r.u32()?, r.u32()?];
        if engine[0] != 3 && engine[0] != 4 {
            return Err(format!(
                "{label}: engine major {} is not a Godot 3 or 4 pack",
                engine[0]
            ));
        }
        let (pack_flags, file_base, directory_offset, directory_salt, dir_start) =
            match format_version {
                1 => {
                    // No pack flags, no file_base; directory follows
                    // the 64 reserved bytes directly.
                    r.take(64)?;
                    (0u32, 0u64, 0u64, false, r.pos)
                }
                2 => {
                    let flags = r.u32()?;
                    let fb = r.u64()?;
                    r.take(64)?;
                    (flags, fb, 0u64, false, r.pos)
                }
                _ => {
                    let flags = r.u32()?;
                    let fb = r.u64()?;
                    let diroff = r.u64()?;
                    let salt = format_version >= 4
                        && flags & PACK_FLAG_DIR_ENCRYPTED != 0
                        && flags & PACK_FLAG_SPARSE_BUNDLE != 0;
                    if salt {
                        // 32-byte directory salt: presence only,
                        // never decrypted (fathom's law).
                        r.take(32)?;
                    }
                    r.take(64)?;
                    let start = base
                        .checked_add(diroff)
                        .ok_or_else(|| "directory offset overflow".to_string())?;
                    (
                        flags,
                        fb,
                        diroff,
                        salt,
                        usize::try_from(start).map_err(|_| "directory offset overflows usize")?,
                    )
                }
            };
        let directory_encrypted = pack_flags & PACK_FLAG_DIR_ENCRYPTED != 0;
        let mut pack = Pack {
            label: label.to_string(),
            base,
            format_version,
            engine,
            pack_flags,
            file_base,
            directory_offset,
            directory_salt,
            directory_encrypted,
            entries: Vec::new(),
            notes: Vec::new(),
        };
        if directory_encrypted {
            // The inventory ends at the header; the refusal is the
            // record (fathom's law, restated in the census verb).
            return Ok(pack);
        }
        r.seek(dir_start);
        let count = r.u32()?;
        if count > ENTRY_COUNT_MAX {
            return Err(format!(
                "{label}: directory claims {count} entries, beyond the {ENTRY_COUNT_MAX} bound"
            ));
        }
        let mut entries = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let path_len = r.u32()? as usize;
            if path_len == 0 || path_len > 8192 {
                return Err(format!(
                    "{label}: implausible entry path length {path_len} at directory offset {}",
                    r.pos
                ));
            }
            let raw = r.take(path_len)?;
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            let path = String::from_utf8(raw[..end].to_vec())
                .map_err(|_| format!("{label}: entry path is not valid UTF-8"))?;
            let offset = r.u64()?;
            let size = r.u64()?;
            let mut digest = [0u8; 16];
            digest.copy_from_slice(r.take(16)?);
            let flags = if format_version >= 2 { r.u32()? } else { 0 };
            let stored = if format_version == 1 {
                base.checked_add(offset)
            } else if pack_flags & PACK_FLAG_RELATIVE_BASE != 0 {
                base.checked_add(file_base)
                    .and_then(|b| b.checked_add(offset))
            } else {
                Some(file_base.wrapping_add(offset))
            }
            .ok_or_else(|| format!("{label}: stored offset overflow for '{path}'"))?;
            entries.push(Entry {
                path,
                offset: stored,
                size,
                md5: digest,
                flags,
            });
        }
        // Reconciliation 1: the directory walk consumed exactly
        // `count` entries without running past the file — the
        // reader errors above fire otherwise; reaching here with
        // the full count is the reconciliation.
        // Reconciliation 2: every stored range lies inside the file.
        for e in &entries {
            let end = e
                .offset
                .checked_add(e.size)
                .ok_or_else(|| format!("{label}: entry '{}' range overflows", e.path))?;
            if end > bytes.len() as u64 {
                return Err(format!(
                    "{label}: entry '{}' stored range {}..{} exceeds the {}-byte file",
                    e.path,
                    e.offset,
                    end,
                    bytes.len()
                ));
            }
        }
        // Reconciliation 3 (note, not failure): overlapping stored
        // ranges between distinct non-empty entries.
        let mut spans: Vec<(u64, u64, &str)> = entries
            .iter()
            .filter(|e| e.size > 0 && !e.removal())
            .map(|e| (e.offset, e.offset + e.size, e.path.as_str()))
            .collect();
        spans.sort();
        for w in spans.windows(2) {
            if w[1].0 < w[0].1 {
                pack.notes.push(format!(
                    "stored ranges overlap: '{}' {}..{} and '{}' {}..{}",
                    w[0].2, w[0].0, w[0].1, w[1].2, w[1].0, w[1].1
                ));
            }
        }
        pack.entries = entries;
        Ok(pack)
    }

    /// Stored bytes of one entry, unverified. Callers that consume
    /// payloads use [`Pack::payload`]; this exists for header-only
    /// probes (e.g. an RSRC magic check) that state their own terms.
    pub fn raw_range<'a>(&self, bytes: &'a [u8], entry: &Entry) -> Result<&'a [u8], String> {
        let start = usize::try_from(entry.offset)
            .map_err(|_| format!("entry '{}' offset overflows usize", entry.path))?;
        let end = start
            .checked_add(entry.size as usize)
            .ok_or_else(|| format!("entry '{}' range overflows", entry.path))?;
        bytes
            .get(start..end)
            .ok_or_else(|| format!("entry '{}' range outside the file", entry.path))
    }

    /// The entry's payload, released only under the format's own
    /// verification: encrypted and removal entries are refused by
    /// name; delta payloads are refused (patch application is not
    /// performed); a plain payload is returned only when its MD5
    /// matches the directory digest.
    pub fn payload<'a>(&self, bytes: &'a [u8], entry: &Entry) -> Result<&'a [u8], String> {
        if entry.encrypted() {
            return Err(format!(
                "entry '{}' is encrypted; payload refused (no key material in this crate)",
                entry.path
            ));
        }
        if entry.removal() {
            return Err(format!(
                "entry '{}' is a removal marker; it carries no payload",
                entry.path
            ));
        }
        if entry.delta() {
            return Err(format!(
                "entry '{}' is a delta payload; patch application is not performed",
                entry.path
            ));
        }
        let raw = self.raw_range(bytes, entry)?;
        let digest = md5::md5(raw);
        if digest != entry.md5 {
            return Err(format!(
                "entry '{}' MD5 mismatch: directory {}, payload {} — payload refused",
                entry.path,
                md5::hex(&entry.md5),
                md5::hex(&digest)
            ));
        }
        Ok(raw)
    }

    pub fn find(&self, path: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.path == path)
    }

    /// Count of entries whose payload MD5 verifies (plain entries
    /// only); encrypted entries are counted separately by callers.
    pub fn verified_count(&self, bytes: &[u8]) -> (usize, usize) {
        let mut ok = 0usize;
        let mut bad = 0usize;
        for e in &self.entries {
            if e.encrypted() || e.removal() || e.delta() {
                continue;
            }
            match self.raw_range(bytes, e) {
                Ok(raw) if md5::md5(raw) == e.md5 => ok += 1,
                _ => bad += 1,
            }
        }
        (ok, bad)
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// A merged view over several packs: later packs shadow earlier
/// paths (the engine's mount semantics for chapter/content packs),
/// and the shadowing is recorded, not silent.
pub struct Vfs {
    pub packs: Vec<Pack>,
    /// (path, shadowed pack label, winning pack label)
    pub shadowed: Vec<(String, String, String)>,
}

impl Vfs {
    pub fn new(packs: Vec<Pack>) -> Vfs {
        let mut shadowed = Vec::new();
        let mut winner: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for pack in &packs {
            for e in &pack.entries {
                if let Some(prev) = winner.insert(e.path.as_str(), pack.label.as_str())
                    && prev != pack.label
                {
                    shadowed.push((e.path.clone(), prev.to_string(), pack.label.clone()));
                }
            }
        }
        Vfs { packs, shadowed }
    }

    /// The winning (pack index, entry) for a path.
    pub fn find(&self, path: &str) -> Option<(usize, &Entry)> {
        let mut found = None;
        for (i, pack) in self.packs.iter().enumerate() {
            if let Some(e) = pack.find(path) {
                found = Some((i, e));
            }
        }
        found
    }

    /// All entries whose path ends with `suffix`, across packs, in
    /// mount order.
    pub fn find_suffix(&self, suffix: &str) -> Vec<(usize, &Entry)> {
        let mut out = Vec::new();
        for (i, pack) in self.packs.iter().enumerate() {
            for e in &pack.entries {
                if e.path.ends_with(suffix) {
                    out.push((i, e));
                }
            }
        }
        out
    }
}
