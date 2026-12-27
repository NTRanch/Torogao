//! Minimal ZIP reader over an in-memory archive: central-directory
//! walk, then per-member extraction (stored or raw DEFLATE via
//! `crate::inflate`). Only what the rbpack main zip needs.

use crate::inflate;

#[derive(Debug, PartialEq, Eq)]
pub enum ZipError {
    /// No end-of-central-directory record in the tail window.
    NoEndOfCentralDir,
    /// A structure ran past the end of the archive.
    Truncated(&'static str),
    /// A signature did not match.
    BadSignature(&'static str),
    /// A member used a compression method other than 0 or 8.
    UnsupportedMethod(u16),
    /// The inflate layer refused the member payload.
    Inflate(inflate::InflateError),
}

impl std::fmt::Display for ZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZipError::NoEndOfCentralDir => write!(f, "no end-of-central-directory record"),
            ZipError::Truncated(what) => write!(f, "zip truncated at {what}"),
            ZipError::BadSignature(what) => write!(f, "bad zip signature at {what}"),
            ZipError::UnsupportedMethod(m) => write!(f, "unsupported zip method {m}"),
            ZipError::Inflate(e) => write!(f, "inflate failed: {e:?}"),
        }
    }
}

impl std::error::Error for ZipError {}

/// One central-directory entry.
#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    pub method: u16,
    pub comp_size: usize,
    pub orig_size: usize,
    local_header_offset: usize,
}

fn u16le(b: &[u8], at: usize) -> Result<u16, ZipError> {
    let s = b.get(at..at + 2).ok_or(ZipError::Truncated("u16 field"))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32le(b: &[u8], at: usize) -> Result<u32, ZipError> {
    let s = b.get(at..at + 4).ok_or(ZipError::Truncated("u32 field"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Read the central directory of a complete in-memory zip.
pub fn members(zip: &[u8]) -> Result<Vec<Member>, ZipError> {
    // EOCD: scan the last 64 KiB + 22 bytes for PK\x05\x06.
    let window = zip.len().min(65_557);
    let tail = &zip[zip.len() - window..];
    let mut eocd = None;
    for i in (0..tail.len().saturating_sub(3)).rev() {
        if tail[i..].starts_with(b"PK\x05\x06") {
            eocd = Some(zip.len() - window + i);
            break;
        }
    }
    let eocd = eocd.ok_or(ZipError::NoEndOfCentralDir)?;
    let count = u16le(zip, eocd + 10)? as usize;
    let mut pos = u32le(zip, eocd + 16)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if !zip.get(pos..pos + 4).is_some_and(|s| s == b"PK\x01\x02") {
            return Err(ZipError::BadSignature("central directory entry"));
        }
        let method = u16le(zip, pos + 10)?;
        let comp_size = u32le(zip, pos + 20)? as usize;
        let orig_size = u32le(zip, pos + 24)? as usize;
        let name_len = u16le(zip, pos + 28)? as usize;
        let extra_len = u16le(zip, pos + 30)? as usize;
        let comment_len = u16le(zip, pos + 32)? as usize;
        let local_header_offset = u32le(zip, pos + 42)? as usize;
        let name_bytes = zip
            .get(pos + 46..pos + 46 + name_len)
            .ok_or(ZipError::Truncated("member name"))?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        out.push(Member {
            name,
            method,
            comp_size,
            orig_size,
            local_header_offset,
        });
        pos += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

/// Extract one member's payload, bounded by `max_out`.
pub fn extract(zip: &[u8], member: &Member, max_out: usize) -> Result<Vec<u8>, ZipError> {
    let pos = member.local_header_offset;
    if !zip.get(pos..pos + 4).is_some_and(|s| s == b"PK\x03\x04") {
        return Err(ZipError::BadSignature("local file header"));
    }
    let name_len = u16le(zip, pos + 26)? as usize;
    let extra_len = u16le(zip, pos + 28)? as usize;
    let data_start = pos + 30 + name_len + extra_len;
    let data = zip
        .get(data_start..data_start + member.comp_size)
        .ok_or(ZipError::Truncated("member payload"))?;
    match member.method {
        0 => {
            if data.len() > max_out {
                return Err(ZipError::Inflate(inflate::InflateError::OutputTooLarge));
            }
            Ok(data.to_vec())
        }
        8 => inflate::inflate(data, max_out).map_err(ZipError::Inflate),
        other => Err(ZipError::UnsupportedMethod(other)),
    }
}
