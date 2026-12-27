//! KiriKiri XP3 archive reader.
//!
//! Format of record (recovered firsthand from Super Naughty Maid 2's
//! data.xp3, cross-checked against fathom's XP3 census contract):
//! 11-byte magic, then either the classic header (u64 index offset)
//! or the extended header (u64 header size, u32 flag, u64 +128
//! marker, u64 index offset). The index is one byte of flags (bit 0:
//! zlib-compressed, followed by u64 compressed + u64 plain sizes)
//! then a walk of `File` chunks; each File chunk carries `info`
//! (u32 flags, u64 original size, u64 archived size, UTF-16LE name),
//! `segm` (28-byte segment records: u32 flags, u64 offset, u64
//! archived size, u64 original size) and `adrg` sub-chunks.
//!
//! Extraction rule (fathom's): an entry is returned only at exactly
//! its declared original size; protected entries are refused by name.

use crate::inflate;

/// Bounds for archive handling (named, with units).
pub const ENTRY_COUNT_MAX: usize = 100_000;
/// Maximum accepted index size in bytes.
pub const INDEX_BYTES_MAX: usize = 64 * 1024 * 1024;
/// Maximum accepted single-entry original size in bytes.
pub const ENTRY_BYTES_MAX: usize = 512 * 1024 * 1024;

/// Errors returned by the XP3 reader.
#[derive(Debug, PartialEq, Eq)]
pub enum Xp3Error {
    /// The target lacks the XP3 magic.
    BadMagic,
    /// A read ran past the end of the archive or index.
    UnexpectedEnd,
    /// A declared size disagreed with the bytes actually produced.
    SizeMismatch {
        /// Entry name.
        name: String,
        /// Declared original size.
        declared: u64,
        /// Bytes produced.
        produced: u64,
    },
    /// The entry is flagged protected; extraction refuses it by rule.
    Protected {
        /// Entry name.
        name: String,
    },
    /// No entry with that name exists.
    NotFound {
        /// Entry name requested.
        name: String,
    },
    /// A structural limit from this module was exceeded.
    LimitExceeded(&'static str),
    /// A zlib stream failed to decode.
    Inflate(crate::inflate::InflateError),
}

impl std::fmt::Display for Xp3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Xp3Error::BadMagic => write!(f, "target lacks the XP3 magic"),
            Xp3Error::UnexpectedEnd => write!(f, "archive or index ends unexpectedly"),
            Xp3Error::SizeMismatch {
                name,
                declared,
                produced,
            } => {
                write!(
                    f,
                    "entry {name}: declared {declared} bytes, produced {produced}"
                )
            }
            Xp3Error::Protected { name } => write!(f, "entry {name} is protected; refused"),
            Xp3Error::NotFound { name } => write!(f, "entry {name} not found"),
            Xp3Error::LimitExceeded(what) => write!(f, "limit exceeded: {what}"),
            Xp3Error::Inflate(e) => write!(f, "zlib decode failed: {e:?}"),
        }
    }
}

impl std::error::Error for Xp3Error {}

const MAGIC: &[u8; 11] = b"XP3\r\n \n\x1a\x8b\x67\x01";

fn u32le(data: &[u8], at: usize) -> Result<u32, Xp3Error> {
    let bytes = data.get(at..at + 4).ok_or(Xp3Error::UnexpectedEnd)?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
}

fn u64le(data: &[u8], at: usize) -> Result<u64, Xp3Error> {
    let bytes = data.get(at..at + 8).ok_or(Xp3Error::UnexpectedEnd)?;
    Ok(u64::from_le_bytes(bytes.try_into().unwrap()))
}

/// One archive entry: name, declared sizes, segment table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Entry path inside the archive (forward slashes).
    pub name: String,
    /// info flags; bit semantics per the format (protection is bit 0
    /// of the low byte in the protected-entry convention used by
    /// fathom: flag value 1 in the first u32's low bits marks an
    /// entry whose extraction tools record but never write — this
    /// reader treats `flags & 0x1 != 0` in the *segment-independent*
    /// protection word as protected; see `is_protected`).
    pub flags: u32,
    /// Declared original (uncompressed) size in bytes.
    pub original_size: u64,
    /// Declared archived size in bytes (sum of segment archived sizes).
    pub archived_size: u64,
    /// Segments in index order.
    pub segments: Vec<Segment>,
}

/// One segment of an entry's stored data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// Segment flags; bit 0 set means the segment bytes are zlib data.
    pub flags: u32,
    /// Absolute offset of the segment in the archive file.
    pub offset: u64,
    /// Stored size in bytes.
    pub archived_size: u64,
    /// Size after inflation in bytes.
    pub original_size: u64,
}

impl Entry {
    /// Whether extraction must refuse this entry as protected.
    /// XP3 carries protection in the info chunk's first u32: the
    /// KiriKiri convention sets bit 0 (value 1) for protected files.
    pub fn is_protected(&self) -> bool {
        self.flags & 0x1 != 0
    }
}

/// A parsed XP3 archive held in memory (the archive bytes are the
/// caller's; entries borrow nothing).
pub struct Archive {
    data: Vec<u8>,
    entries: Vec<Entry>,
}

impl Archive {
    /// Parse an archive's index from its full bytes.
    pub fn parse(data: Vec<u8>) -> Result<Self, Xp3Error> {
        if data.len() < 19 || &data[..11] != MAGIC {
            return Err(Xp3Error::BadMagic);
        }
        // Header forms: classic = u64 index offset at 11. Extended =
        // u64 header size at 11 (small, e.g. 0x17), u32 flag at 19,
        // a u64 marker (128), then the u64 index offset — at 31 in
        // the documented layout, at 32 in the Super Naughty Maid 2
        // archive measured 2026-12-27 (one extra zero byte after
        // the marker). Try every candidate offset; the first whose
        // index reads AND walks wins.
        let mut last_err = Xp3Error::UnexpectedEnd;
        let mut entries = None;
        for candidate_at in [11usize, 31, 32] {
            let Ok(offset) = u64le(&data, candidate_at) else {
                continue;
            };
            match Self::read_index(&data, offset).and_then(|index| Self::walk_index(&index)) {
                Ok(walked) => {
                    entries = Some(walked);
                    break;
                }
                Err(e) => last_err = e,
            }
        }
        let entries = entries.ok_or(last_err)?;
        Ok(Self { data, entries })
    }

    fn read_index(data: &[u8], offset: u64) -> Result<Vec<u8>, Xp3Error> {
        let offset =
            usize::try_from(offset).map_err(|_| Xp3Error::LimitExceeded("index offset"))?;
        let flag = *data.get(offset).ok_or(Xp3Error::UnexpectedEnd)?;
        if flag & 0x1 != 0 {
            let compressed = u64le(data, offset + 1)?;
            let plain = u64le(data, offset + 9)?;
            if plain > INDEX_BYTES_MAX as u64 {
                return Err(Xp3Error::LimitExceeded("index size"));
            }
            let start = offset + 17;
            let end = start
                .checked_add(
                    usize::try_from(compressed)
                        .map_err(|_| Xp3Error::LimitExceeded("index size"))?,
                )
                .ok_or(Xp3Error::LimitExceeded("index size"))?;
            let slice = data.get(start..end).ok_or(Xp3Error::UnexpectedEnd)?;
            inflate::unzlib(slice, INDEX_BYTES_MAX).map_err(Xp3Error::Inflate)
        } else {
            let slice = data.get(offset + 1..).ok_or(Xp3Error::UnexpectedEnd)?;
            if slice.len() > INDEX_BYTES_MAX {
                return Err(Xp3Error::LimitExceeded("index size"));
            }
            Ok(slice.to_vec())
        }
    }

    fn walk_index(index: &[u8]) -> Result<Vec<Entry>, Xp3Error> {
        let mut entries = Vec::new();
        let mut at = 0usize;
        while at + 12 <= index.len() {
            if &index[at..at + 4] != b"File" {
                break;
            }
            let chunk_size = u64le(index, at + 4)?;
            let chunk_end = at
                + 12
                + usize::try_from(chunk_size).map_err(|_| Xp3Error::LimitExceeded("chunk size"))?;
            let chunk = index
                .get(at + 12..chunk_end)
                .ok_or(Xp3Error::UnexpectedEnd)?;
            entries.push(Self::parse_file_chunk(chunk)?);
            if entries.len() > ENTRY_COUNT_MAX {
                return Err(Xp3Error::LimitExceeded("entry count"));
            }
            at = chunk_end;
        }
        if entries.is_empty() {
            return Err(Xp3Error::UnexpectedEnd);
        }
        Ok(entries)
    }

    fn parse_file_chunk(chunk: &[u8]) -> Result<Entry, Xp3Error> {
        let mut at = 0usize;
        let mut parsed: Option<Entry> = None;
        while at + 12 <= chunk.len() {
            let kind = &chunk[at..at + 4];
            let size = u64le(chunk, at + 4)?;
            let body_start = at + 12;
            let body_end = body_start
                + usize::try_from(size).map_err(|_| Xp3Error::LimitExceeded("sub-chunk size"))?;
            let body = chunk
                .get(body_start..body_end)
                .ok_or(Xp3Error::UnexpectedEnd)?;
            match kind {
                b"info" => {
                    if body.len() < 22 {
                        return Err(Xp3Error::UnexpectedEnd);
                    }
                    let flags = u32le(body, 0)?;
                    let original_size = u64le(body, 4)?;
                    let archived_size = u64le(body, 12)?;
                    let name_len = u16::from_le_bytes([body[20], body[21]]) as usize;
                    let name_end = 22 + name_len * 2;
                    let name_bytes = body.get(22..name_end).ok_or(Xp3Error::UnexpectedEnd)?;
                    let units: Vec<u16> = (0..name_bytes.len() / 2)
                        .map(|i| u16::from_le_bytes([name_bytes[i * 2], name_bytes[i * 2 + 1]]))
                        .collect();
                    let name = String::from_utf16_lossy(&units).replace('\\', "/");
                    parsed = Some(Entry {
                        name,
                        flags,
                        original_size,
                        archived_size,
                        segments: Vec::new(),
                    });
                }
                b"segm" => {
                    let entry = parsed.as_mut().ok_or(Xp3Error::UnexpectedEnd)?;
                    if body.len() % 28 != 0 {
                        return Err(Xp3Error::UnexpectedEnd);
                    }
                    for start in (0..body.len()).step_by(28) {
                        let record = &body[start..start + 28];
                        // Field order measured on the SNM2 archive
                        // 2026-12-27: flags, offset, ORIGINAL size,
                        // archived size (the reverse of the order
                        // the field names suggest).
                        entry.segments.push(Segment {
                            flags: u32le(record, 0)?,
                            offset: u64le(record, 4)?,
                            original_size: u64le(record, 12)?,
                            archived_size: u64le(record, 20)?,
                        });
                    }
                }
                _ => {}
            }
            at = body_end;
        }
        parsed.ok_or(Xp3Error::UnexpectedEnd)
    }

    /// All entries, in index order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Find an entry by name (exact, then case-insensitive).
    pub fn find(&self, name: &str) -> Option<&Entry> {
        let wanted = name.replace('\\', "/");
        self.entries.iter().find(|e| e.name == wanted).or_else(|| {
            self.entries
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(&wanted))
        })
    }

    /// Extract one entry's bytes, enforcing the declared-size rule.
    pub fn extract(&self, entry: &Entry) -> Result<Vec<u8>, Xp3Error> {
        if entry.is_protected() {
            return Err(Xp3Error::Protected {
                name: entry.name.clone(),
            });
        }
        if entry.original_size > ENTRY_BYTES_MAX as u64 {
            return Err(Xp3Error::LimitExceeded("entry size"));
        }
        let mut out: Vec<u8> = Vec::with_capacity(entry.original_size as usize);
        for segment in &entry.segments {
            let start = usize::try_from(segment.offset)
                .map_err(|_| Xp3Error::LimitExceeded("segment offset"))?;
            let len = usize::try_from(segment.archived_size)
                .map_err(|_| Xp3Error::LimitExceeded("segment size"))?;
            let raw = self
                .data
                .get(start..start + len)
                .ok_or(Xp3Error::UnexpectedEnd)?;
            if segment.flags & 0x1 != 0 {
                let plain = inflate::unzlib(raw, ENTRY_BYTES_MAX).map_err(Xp3Error::Inflate)?;
                if plain.len() as u64 != segment.original_size {
                    return Err(Xp3Error::SizeMismatch {
                        name: entry.name.clone(),
                        declared: segment.original_size,
                        produced: plain.len() as u64,
                    });
                }
                out.extend_from_slice(&plain);
            } else {
                out.extend_from_slice(raw);
            }
        }
        if out.len() as u64 != entry.original_size {
            return Err(Xp3Error::SizeMismatch {
                name: entry.name.clone(),
                declared: entry.original_size,
                produced: out.len() as u64,
            });
        }
        Ok(out)
    }

    /// Extract by name; `NotFound` when absent.
    pub fn extract_named(&self, name: &str) -> Result<Vec<u8>, Xp3Error> {
        let entry = self.find(name).ok_or_else(|| Xp3Error::NotFound {
            name: name.to_string(),
        })?;
        self.extract(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal one-entry XP3 in memory (classic header,
    /// plain index, one stored segment) — the fixture shape mirrors
    /// the real format's field order.
    fn fixture(protected: bool, payload: &[u8]) -> Vec<u8> {
        let name = "dir/a.ks";
        let name_units: Vec<u16> = name.encode_utf16().collect();
        let mut info = Vec::new();
        info.extend_from_slice(&u32::to_le_bytes(if protected { 1 } else { 0 }));
        info.extend_from_slice(&u64::to_le_bytes(payload.len() as u64));
        info.extend_from_slice(&u64::to_le_bytes(payload.len() as u64));
        info.extend_from_slice(&u16::to_le_bytes(name_units.len() as u16));
        for unit in &name_units {
            info.extend_from_slice(&unit.to_le_bytes());
        }
        // Layout: header 19 + payload at 19.
        let mut segm = Vec::new();
        segm.extend_from_slice(&u32::to_le_bytes(0));
        segm.extend_from_slice(&u64::to_le_bytes(19));
        segm.extend_from_slice(&u64::to_le_bytes(payload.len() as u64));
        segm.extend_from_slice(&u64::to_le_bytes(payload.len() as u64));
        let mut chunk = Vec::new();
        for (kind, body) in [(&b"info"[..], &info), (&b"segm"[..], &segm)] {
            chunk.extend_from_slice(kind);
            chunk.extend_from_slice(&u64::to_le_bytes(body.len() as u64));
            chunk.extend_from_slice(body);
        }
        let mut index = Vec::new();
        index.push(0u8); // plain index flag
        index.extend_from_slice(b"File");
        index.extend_from_slice(&u64::to_le_bytes(chunk.len() as u64));
        index.extend_from_slice(&chunk);
        let index_offset = 19 + payload.len();
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&u64::to_le_bytes(index_offset as u64));
        out.extend_from_slice(payload);
        out.extend_from_slice(&index);
        out
    }

    #[test]
    fn parses_and_extracts_fixture() {
        let archive = Archive::parse(fixture(false, b"@s\n")).unwrap();
        assert_eq!(archive.entries().len(), 1);
        assert_eq!(archive.entries()[0].name, "dir/a.ks");
        assert_eq!(archive.extract_named("dir/a.ks").unwrap(), b"@s\n");
        assert_eq!(archive.extract_named("DIR/A.KS").unwrap(), b"@s\n");
    }

    #[test]
    fn refuses_protected_and_bad_magic() {
        let archive = Archive::parse(fixture(true, b"x")).unwrap();
        assert_eq!(
            archive.extract_named("dir/a.ks"),
            Err(Xp3Error::Protected {
                name: "dir/a.ks".to_string()
            })
        );
        assert_eq!(
            Archive::parse(b"not an xp3 at all........".to_vec()).err(),
            Some(Xp3Error::BadMagic)
        );
    }

    #[test]
    fn truncated_archive_errors_not_panics() {
        let mut bytes = fixture(false, b"hello");
        bytes.truncate(30);
        assert!(Archive::parse(bytes).is_err());
    }
}
