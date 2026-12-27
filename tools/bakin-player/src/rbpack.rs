//! `.rbpack` reader (RPG Bakin published-game pack).
//!
//! Format of record (GT15-DESIGN.md), proven on RJ01129784 v1.3:
//! `"BKNPAK"` + u16 BE version (1) + u64 LE stored table offset
//! (absolute = stored + 16); then a u8-length title string, a u32
//! verify code, a u8-length md5 digest with the law
//! `md5(u32le(verify_code + 2525)) == digest`, and a u64 zip
//! length. The main zip is stored minus its first 8 bytes up to
//! the resource table; the resource table (u32 count; per entry a
//! u8-length ciphered name, u64 compressed size, u64 original
//! size) is followed by the entry payloads in order. The FORM rule
//! is the load contract: `data_start + sum(compressed) == file
//! size`, or the load fails.
//!
//! Cipher: rotate the 16-byte key left by `start % 16`, tile, and
//! subtract byte-wise (encryption adds). Two effective keys, both
//! specimen-verified; the BakinExtractor seed keys published by
//! HNIdesu do NOT decode this title — the constants below (from
//! UserUnknownFactor's reader) are the keys of record.

use crate::inflate;
use crate::md5;
use crate::zip;

/// Key for table names and entry payloads.
pub const KEY_ENTRIES: [u8; 16] = [
    0x00, 0x0e, 0x08, 0x1e, 0x18, 0x37, 0x12, 0x00, 0x48, 0x87, 0x46, 0x0b, 0x9c, 0x68, 0xa8, 0x4b,
];
/// Key for the main-zip body.
pub const KEY_ZIP: [u8; 16] = [
    0x00, 0x08, 0x0e, 0x09, 0x14, 0x3c, 0x42, 0x46, 0x48, 0x09, 0x14, 0x9a, 0x30, 0xa9, 0x54, 0xe1,
];

/// The 8 bytes the stored zip omits.
const ZIP_PREFIX: [u8; 8] = [0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00];

/// Largest payload the reader will materialise (the specimen's
/// biggest member is far below this; the bound exists so a corrupt
/// length cannot allocate without limit).
pub const MAX_PAYLOAD: usize = 1 << 29;

#[derive(Debug, PartialEq, Eq)]
pub enum PackError {
    BadMagic,
    Truncated(&'static str),
    UnsupportedVersion(u16),
    VerifyMismatch,
    BadDigestLength(u8),
    NameNotUtf8,
    /// The stored zip region does not end at the resource table.
    ZipRegionMismatch,
    /// The index walk did not reconcile with the file extent.
    ReconciliationFailed {
        walked: u64,
        file_size: u64,
    },
    EntryOutOfRange,
    Zip(zip::ZipError),
    Inflate(inflate::InflateError),
}

impl std::fmt::Display for PackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackError::BadMagic => write!(f, "bad magic (not a BKNPAK pack)"),
            PackError::Truncated(what) => write!(f, "pack truncated at {what}"),
            PackError::UnsupportedVersion(v) => write!(f, "unsupported rbpack version {v}"),
            PackError::VerifyMismatch => write!(f, "header verify digest mismatch"),
            PackError::BadDigestLength(n) => write!(f, "digest length {n}, expected 16"),
            PackError::NameNotUtf8 => write!(f, "entry name is not valid UTF-8"),
            PackError::ZipRegionMismatch => {
                write!(f, "zip region does not end at the resource table")
            }
            PackError::ReconciliationFailed { walked, file_size } => write!(
                f,
                "index walk reconciled to {walked}, file size is {file_size}"
            ),
            PackError::EntryOutOfRange => write!(f, "entry payload out of range"),
            PackError::Zip(e) => write!(f, "zip layer: {e}"),
            PackError::Inflate(e) => write!(f, "inflate layer: {e:?}"),
        }
    }
}

impl std::error::Error for PackError {}

/// Decrypt (subtract) `buf` with `key`, the key rotated left by
/// `start % 16` positions.
pub fn decrypt(buf: &[u8], key: &[u8; 16], start: u64) -> Vec<u8> {
    let rot = (start % 16) as usize;
    buf.iter()
        .enumerate()
        .map(|(i, b)| b.wrapping_sub(key[(i + rot) % 16]))
        .collect()
}

/// One resource-table entry; `offset` is the absolute payload
/// position in the pack file.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub comp_size: u64,
    pub orig_size: u64,
    pub offset: u64,
}

/// A loaded pack: header facts, the reconstructed main zip, and
/// the reconciled resource table.
pub struct Pack {
    pub title: String,
    pub verify_code: u32,
    /// The reconstructed main zip (prefix restored, decrypted).
    pub zip: Vec<u8>,
    pub zip_members: Vec<zip::Member>,
    pub entries: Vec<Entry>,
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], PackError> {
        let s = self
            .buf
            .get(self.pos..self.pos + n)
            .ok_or(PackError::Truncated(what))?;
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self, what: &'static str) -> Result<u8, PackError> {
        Ok(self.take(1, what)?[0])
    }
    fn u16be(&mut self, what: &'static str) -> Result<u16, PackError> {
        let s = self.take(2, what)?;
        Ok(u16::from_be_bytes([s[0], s[1]]))
    }
    fn u32le(&mut self, what: &'static str) -> Result<u32, PackError> {
        let s = self.take(4, what)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u64le(&mut self, what: &'static str) -> Result<u64, PackError> {
        let s = self.take(8, what)?;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }
}

impl Pack {
    /// Load and fully verify a pack: magic, version, header digest,
    /// zip region alignment, and the reconciling index walk.
    pub fn load(data: &[u8]) -> Result<Pack, PackError> {
        let mut cur = Cursor { buf: data, pos: 0 };
        if cur.take(6, "magic")? != b"BKNPAK" {
            return Err(PackError::BadMagic);
        }
        let version = cur.u16be("data version")?;
        if version != 1 {
            return Err(PackError::UnsupportedVersion(version));
        }
        let stored_table_offset = cur.u64le("table offset")?;
        let table_offset = stored_table_offset
            .checked_add(16)
            .ok_or(PackError::Truncated("table offset"))?;

        let title_len = cur.u8("title length")? as usize;
        let title_bytes = cur.take(title_len, "title")?;
        let title = String::from_utf8(title_bytes.to_vec()).map_err(|_| PackError::NameNotUtf8)?;
        let verify_code = cur.u32le("verify code")?;
        let digest_len = cur.u8("digest length")?;
        if digest_len != 16 {
            return Err(PackError::BadDigestLength(digest_len));
        }
        let digest = cur.take(16, "digest")?;
        let expect = md5::md5(&verify_code.wrapping_add(2525).to_le_bytes());
        if digest != expect {
            return Err(PackError::VerifyMismatch);
        }
        let zip_len = cur.u64le("zip length")?;
        let zip_start = cur.pos as u64;
        let zip_end = zip_start
            .checked_add(zip_len.saturating_sub(8))
            .ok_or(PackError::Truncated("zip region"))?;
        if zip_end != table_offset {
            return Err(PackError::ZipRegionMismatch);
        }
        let stored_zip = data
            .get(zip_start as usize..zip_end as usize)
            .ok_or(PackError::Truncated("zip body"))?;
        let mut zip_bytes = Vec::with_capacity(zip_len as usize);
        zip_bytes.extend_from_slice(&ZIP_PREFIX);
        zip_bytes.extend_from_slice(&decrypt(stored_zip, &KEY_ZIP, zip_start));
        let zip_members = zip::members(&zip_bytes).map_err(PackError::Zip)?;

        // Resource table.
        let mut tcur = Cursor {
            buf: data,
            pos: table_offset as usize,
        };
        let count = tcur.u32le("entry count")? as usize;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let name_len = tcur.u8("entry name length")? as usize;
            let name_start = tcur.pos;
            let ciphered = tcur.take(name_len, "entry name")?;
            let plain = decrypt(ciphered, &KEY_ENTRIES, name_start as u64);
            let name = String::from_utf8(plain).map_err(|_| PackError::NameNotUtf8)?;
            let comp_size = tcur.u64le("entry compressed size")?;
            let orig_size = tcur.u64le("entry original size")?;
            entries.push(Entry {
                name,
                comp_size,
                orig_size,
                offset: 0,
            });
        }
        // Index walk: payloads follow the table in order and must
        // reconcile exactly with the file extent (the FORM rule).
        let mut walked = tcur.pos as u64;
        for entry in &mut entries {
            entry.offset = walked;
            walked = walked
                .checked_add(entry.comp_size)
                .ok_or(PackError::Truncated("entry walk"))?;
        }
        if walked != data.len() as u64 {
            return Err(PackError::ReconciliationFailed {
                walked,
                file_size: data.len() as u64,
            });
        }

        Ok(Pack {
            title,
            verify_code,
            zip: zip_bytes,
            zip_members,
            entries,
        })
    }

    /// Decode one resource-table entry's payload: zlib-decompress
    /// when compressed, then decrypt with the entry key at start 0.
    pub fn entry_payload(&self, data: &[u8], entry: &Entry) -> Result<Vec<u8>, PackError> {
        let raw = data
            .get(entry.offset as usize..(entry.offset + entry.comp_size) as usize)
            .ok_or(PackError::EntryOutOfRange)?;
        let inflated = if entry.comp_size != entry.orig_size {
            inflate::unzlib(raw, MAX_PAYLOAD).map_err(PackError::Inflate)?
        } else {
            raw.to_vec()
        };
        if inflated.len() as u64 != entry.orig_size {
            return Err(PackError::EntryOutOfRange);
        }
        Ok(decrypt(&inflated, &KEY_ENTRIES, 0))
    }

    /// Extract one main-zip member's payload by name: decompress,
    /// then decrypt at start 0 — with the zip key for primary
    /// types (`.cg .cgh .dlp_ .exe .dll .dlp .webm`), the entry
    /// key for everything else (`.rbr` data included).
    pub fn zip_payload(&self, name: &str) -> Result<Vec<u8>, PackError> {
        let member = self
            .zip_members
            .iter()
            .find(|m| m.name == name)
            .ok_or(PackError::EntryOutOfRange)?;
        let raw = zip::extract(&self.zip, member, MAX_PAYLOAD).map_err(PackError::Zip)?;
        let lower = name.to_lowercase();
        let primary = lower.contains(".dlp_")
            || [".cg", ".cgh", ".exe", ".dll", ".dlp", ".webm"]
                .iter()
                .any(|ext| lower.ends_with(ext));
        let key = if primary { &KEY_ZIP } else { &KEY_ENTRIES };
        Ok(decrypt(&raw, key, 0))
    }
}
