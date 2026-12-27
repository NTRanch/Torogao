//! FORM container loading for GameMaker `data.win` files.
//!
//! Layout: `FORM` + u32 total size, then chunks of
//! (4-byte name, u32 size, body) tiling the FORM exactly — the
//! same contract fathom's data.win census enforces. Two string
//! forms exist: GEN8 pointers name a NUL-terminated string at the
//! pointer; STRG records are u32 length + bytes at the record.

use std::fmt;

pub const FILE_BYTES_MAX: usize = 2 * 1024 * 1024 * 1024;
pub const CHUNKS_MAX: usize = 256;
pub const ENTRIES_MAX: u32 = 1_000_000;
/// SoulQuest's STRG holds strings up to 6,293 bytes (measured
/// 2026-12-27); the cap sits well above real data, still bounded.
pub const STRING_BYTES_MAX: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormError {
    TooLarge,
    BadMagic,
    Truncated,
    ChunkOverrun { name: String },
    NotTiled,
    MissingChunk(&'static str),
    CountTooLarge { chunk: String, count: u32 },
    OffsetOutOfBounds { chunk: String },
    BadString,
}

impl fmt::Display for FormError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FormError::TooLarge => write!(f, "file exceeds the {FILE_BYTES_MAX}-byte bound"),
            FormError::BadMagic => write!(f, "missing FORM magic"),
            FormError::Truncated => write!(f, "file ends inside a structure"),
            FormError::ChunkOverrun { name } => write!(f, "chunk {name} overruns the FORM end"),
            FormError::NotTiled => write!(f, "chunk walk does not end at the FORM end"),
            FormError::MissingChunk(name) => write!(f, "no {name} chunk"),
            FormError::CountTooLarge { chunk, count } => {
                write!(f, "chunk {chunk} declares {count} entries, over the bound")
            }
            FormError::OffsetOutOfBounds { chunk } => {
                write!(f, "chunk {chunk} has an entry offset outside the file")
            }
            FormError::BadString => write!(f, "string is not valid bounded UTF-8"),
        }
    }
}

impl std::error::Error for FormError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub name: String,
    /// Absolute offset of the chunk body.
    pub offset: usize,
    pub size: usize,
}

#[derive(Debug)]
pub struct Form {
    bytes: Vec<u8>,
    chunks: Vec<Chunk>,
    pub trailing_bytes: usize,
}

pub fn u32_at(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .unwrap_or(0)
}

pub fn i32_at(bytes: &[u8], at: usize) -> i32 {
    u32_at(bytes, at) as i32
}

impl Form {
    pub fn parse(bytes: Vec<u8>) -> Result<Form, FormError> {
        if bytes.len() > FILE_BYTES_MAX {
            return Err(FormError::TooLarge);
        }
        if bytes.len() < 8 || &bytes[0..4] != b"FORM" {
            return Err(FormError::BadMagic);
        }
        let total = u32_at(&bytes, 4) as usize;
        let form_end = 8usize.checked_add(total).ok_or(FormError::Truncated)?;
        if form_end > bytes.len() {
            return Err(FormError::Truncated);
        }
        let mut chunks = Vec::new();
        let mut pos = 8usize;
        while pos < form_end {
            if pos + 8 > form_end {
                return Err(FormError::NotTiled);
            }
            let name_bytes = &bytes[pos..pos + 4];
            if !name_bytes
                .iter()
                .all(|b| b.is_ascii_graphic() || *b == b' ')
            {
                return Err(FormError::NotTiled);
            }
            let name = String::from_utf8_lossy(name_bytes).into_owned();
            let size = u32_at(&bytes, pos + 4) as usize;
            let next = pos
                .checked_add(8)
                .and_then(|p| p.checked_add(size))
                .ok_or(FormError::ChunkOverrun { name: name.clone() })?;
            if next > form_end {
                return Err(FormError::ChunkOverrun { name });
            }
            chunks.push(Chunk {
                name,
                offset: pos + 8,
                size,
            });
            if chunks.len() > CHUNKS_MAX {
                return Err(FormError::NotTiled);
            }
            pos = next;
        }
        if pos != form_end {
            return Err(FormError::NotTiled);
        }
        let trailing_bytes = bytes.len() - form_end;
        Ok(Form {
            bytes,
            chunks,
            trailing_bytes,
        })
    }

    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }

    pub fn chunk(&self, name: &str) -> Option<&Chunk> {
        self.chunks.iter().find(|c| c.name == name)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The count + offset table at a chunk body, validated:
    /// count under the bound, offsets inside the file.
    pub fn count_table(&self, chunk: &Chunk) -> Result<Vec<u32>, FormError> {
        let count = u32_at(&self.bytes, chunk.offset);
        if count > ENTRIES_MAX {
            return Err(FormError::CountTooLarge {
                chunk: chunk.name.clone(),
                count,
            });
        }
        let mut offsets = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let at = chunk.offset + 4 + i * 4;
            let value = u32_at(&self.bytes, at);
            if value as usize >= self.bytes.len() {
                return Err(FormError::OffsetOutOfBounds {
                    chunk: chunk.name.clone(),
                });
            }
            offsets.push(value);
        }
        Ok(offsets)
    }

    /// Entry count of a count-prefixed chunk (0 when absent).
    pub fn entry_count(&self, name: &str) -> u32 {
        match self.chunk(name) {
            Some(chunk) if chunk.size >= 4 => u32_at(&self.bytes, chunk.offset),
            _ => 0,
        }
    }

    /// GEN8 pointer form: NUL-terminated string at `ptr`.
    pub fn gen8_string(&self, ptr: u32) -> Result<String, FormError> {
        let start = ptr as usize;
        if start >= self.bytes.len() {
            return Err(FormError::BadString);
        }
        let room = (self.bytes.len() - start).min(STRING_BYTES_MAX);
        let slice = &self.bytes[start..start + room];
        let end = slice.iter().position(|b| *b == 0).unwrap_or(slice.len());
        String::from_utf8(slice[..end].to_vec()).map_err(|_| FormError::BadString)
    }

    /// STRG record form: u32 length + bytes at `at`.
    pub fn length_string(&self, at: usize) -> Result<String, FormError> {
        let len = u32_at(&self.bytes, at) as usize;
        if len > STRING_BYTES_MAX || at + 4 + len > self.bytes.len() {
            return Err(FormError::BadString);
        }
        String::from_utf8(self.bytes[at + 4..at + 4 + len].to_vec())
            .map_err(|_| FormError::BadString)
    }

    /// All STRG strings, in table order.
    pub fn strings(&self) -> Result<Vec<String>, FormError> {
        let Some(chunk) = self.chunk("STRG") else {
            return Err(FormError::MissingChunk("STRG"));
        };
        let offsets = self.count_table(chunk)?;
        let mut out = Vec::with_capacity(offsets.len());
        for off in offsets {
            out.push(self.length_string(off as usize)?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        // FORM { STRG with two strings }
        let mut body = Vec::new();
        body.extend_from_slice(b"STRG");
        let strg_size: u32 = 4 + 8 + (4 + 2) + (4 + 3);
        body.extend_from_slice(&strg_size.to_le_bytes());
        let strg_body_at = body.len();
        body.extend_from_slice(&2u32.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes()); // patched below
        body.extend_from_slice(&0u32.to_le_bytes());
        let s0 = body.len();
        body.extend_from_slice(&2u32.to_le_bytes());
        body.extend_from_slice(b"hi");
        let s1 = body.len();
        body.extend_from_slice(&3u32.to_le_bytes());
        body.extend_from_slice(b"bye");
        let base = 8usize; // chunk body absolute = strg_body_at + 8 (FORM header is 8, counted in body vec start)
        let _ = base;
        // Absolute offsets: the vec starts at file offset 0? No —
        // body here starts at the chunk name; file = FORM header + body.
        let abs_s0 = 8 + s0;
        let abs_s1 = 8 + s1;
        body[strg_body_at + 4..strg_body_at + 8].copy_from_slice(&(abs_s0 as u32).to_le_bytes());
        body[strg_body_at + 8..strg_body_at + 12].copy_from_slice(&(abs_s1 as u32).to_le_bytes());
        let mut file = Vec::new();
        file.extend_from_slice(b"FORM");
        file.extend_from_slice(&(body.len() as u32).to_le_bytes());
        file.extend_from_slice(&body);
        file
    }

    #[test]
    fn parses_and_reads_strings() {
        let form = Form::parse(fixture()).unwrap();
        assert_eq!(form.chunks().len(), 1);
        assert_eq!(form.entry_count("STRG"), 2);
        assert_eq!(
            form.strings().unwrap(),
            vec!["hi".to_string(), "bye".to_string()]
        );
        assert_eq!(form.trailing_bytes, 0);
    }

    #[test]
    fn rejects_bad_files() {
        assert_eq!(
            Form::parse(b"NOPE".to_vec()).unwrap_err(),
            FormError::BadMagic
        );
        let mut overrun = fixture();
        // Corrupt the chunk size to overrun the FORM.
        overrun[12] = 0xff;
        overrun[13] = 0xff;
        assert!(matches!(
            Form::parse(overrun),
            Err(FormError::ChunkOverrun { .. }) | Err(FormError::NotTiled)
        ));
        let mut short = fixture();
        short.truncate(10);
        assert_eq!(Form::parse(short).unwrap_err(), FormError::Truncated);
    }
}
