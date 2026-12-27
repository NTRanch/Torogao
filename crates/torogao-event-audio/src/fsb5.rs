//! FSB5 container header census: the subsound table of an
//! embedded sample bank — names, channel counts, sample
//! rates, sample counts, loop points. Audio decoding is not
//! this crate's work (the estate decoder of record produces
//! the WAV set); the graph needs the table to name and shape
//! every subsound a `WAV ` chunk's ordinal points at.
//!
//! Layout: a base header (0x40 bytes for version 0, 0x3C
//! for version 1) declaring subsound count, sample-header
//! area size, name-table size, data size and codec; then
//! per-subsound sample headers — one `u64` mode word
//! (sample count at bits 34..64, data offset at bits 7..34,
//! channel code at bits 5..7, rate index at bits 1..5) plus
//! an optional extra-chunk chain (channel count, explicit
//! rate, loop points, Vorbis setup id, layer count); then
//! the name table of `u32` offsets into a NUL-terminated
//! string area.

use crate::{Error, Result, malformed, u32_at};

/// Sample rates by header index (the published FSB5 table).
const SAMPLE_RATES: [u32; 11] = [
    4_000, 8_000, 11_000, 11_025, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 96_000,
];

/// Hard bound on subsounds in one bank (a census bound, not
/// a format limit): a header declaring more is refused.
const SUBSOUNDS_MAX: usize = 100_000;

/// One FSB5 subsound (sample) header, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subsound {
    /// Ordinal within the bank — the value a bank `WAV `
    /// chunk carries at byte 22.
    pub index: usize,
    /// The subsound's name from the bank's name table
    /// (empty when the bank carries no name table entry).
    pub name: String,
    /// Channel count.
    pub channels: u32,
    /// Sample rate in Hz, when the header establishes one.
    pub sample_rate: Option<u32>,
    /// Samples per channel.
    pub num_samples: u64,
    /// Loop start in samples, when the header carries loop
    /// points.
    pub loop_start: Option<u64>,
    /// Loop end in samples (exclusive), when carried.
    pub loop_end: Option<u64>,
    /// Byte offset of the subsound's data within the bank's
    /// data area.
    pub data_offset: u64,
}

/// One parsed FSB5 container.
#[derive(Clone, Debug)]
pub struct Fsb5 {
    /// Container version (0 or 1).
    pub version: u32,
    /// Codec id (15 = Vorbis in the specimen).
    pub codec: u32,
    /// Declared total container size in bytes.
    pub total_size: usize,
    /// The subsound table, in ordinal order.
    pub subsounds: Vec<Subsound>,
}

/// Parse the FSB5 container starting at `bytes[0]`.
pub fn parse(bytes: &[u8]) -> Result<Fsb5> {
    if bytes.len() < 0x3C || &bytes[0..4] != b"FSB5" {
        return Err(Error::BadMagic { section: "fsb5" });
    }
    let version = u32_at(bytes, 4, "fsb5_header")?;
    let base_header_size: usize = match version {
        0 => 0x40,
        1 => 0x3C,
        other => {
            return Err(malformed(format!(
                "fsb5_version:{other} is not a published version (0 or 1)"
            )));
        }
    };
    let declared = u32_at(bytes, 8, "fsb5_header")? as usize;
    if declared > SUBSOUNDS_MAX {
        return Err(malformed(format!(
            "fsb5_subsounds:{declared} over the census bound ({SUBSOUNDS_MAX})"
        )));
    }
    let headers_size = u32_at(bytes, 12, "fsb5_header")? as usize;
    let names_size = u32_at(bytes, 16, "fsb5_header")? as usize;
    let data_size = u32_at(bytes, 20, "fsb5_header")? as usize;
    let codec = u32_at(bytes, 24, "fsb5_header")?;
    let total_size = base_header_size + headers_size + names_size + data_size;
    if total_size > bytes.len() {
        return Err(malformed(format!(
            "fsb5_size:container declares {total_size} bytes, {} available",
            bytes.len()
        )));
    }
    let area = bytes
        .get(base_header_size..base_header_size + headers_size)
        .ok_or_else(|| malformed("fsb5_size:sample-header area overruns the container"))?;

    let mut subsounds = Vec::with_capacity(declared);
    let mut cursor = 0usize;
    for index in 0..declared {
        let mode = read_u64(area, cursor)
            .ok_or_else(|| malformed(format!("fsb5_header_overrun:subsound {index}")))?;
        let mut sub = Subsound {
            index,
            name: String::new(),
            channels: match (mode >> 5) & 0x03 {
                0 => 1,
                1 => 2,
                2 => 6,
                _ => 8,
            },
            sample_rate: SAMPLE_RATES.get(((mode >> 1) & 0x0F) as usize).copied(),
            num_samples: (mode >> 34) & 0x3FFF_FFFF,
            loop_start: None,
            loop_end: None,
            data_offset: ((mode >> 7) & 0x07FF_FFFF) << 5,
        };
        let mut consumed = 8usize;
        if mode & 0x01 != 0 {
            // Extra-chunk chain: u32 header (kind at bits
            // 25..32, payload size at bits 1..25, continue
            // flag at bit 0) plus payload.
            let mut extra_at = cursor + 8;
            loop {
                let extra = read_u32(area, extra_at).ok_or_else(|| {
                    malformed(format!("fsb5_extra_overrun:subsound {index}"))
                })?;
                let kind = (extra >> 25) & 0x7F;
                let size = ((extra >> 1) & 0x00FF_FFFF) as usize;
                let payload_at = extra_at + 4;
                let payload = area.get(payload_at..payload_at + size);
                match (kind, payload) {
                    (1, Some(p)) => {
                        if let Some(ch) = p.first() {
                            sub.channels = u32::from(*ch);
                        }
                    }
                    (2, Some(p)) => {
                        if let Some(rate) = read_u32(p, 0) {
                            sub.sample_rate = Some(rate);
                        }
                    }
                    (3, Some(p)) => {
                        if let Some(start) = read_u32(p, 0) {
                            sub.loop_start = Some(u64::from(start));
                        }
                        if size > 4 {
                            if let Some(end) = read_u32(p, 4) {
                                // FMOD stores the loop end one
                                // below the exclusive end.
                                sub.loop_end = Some(u64::from(end) + 1);
                            }
                        }
                    }
                    (0x0E, Some(p)) => {
                        if let Some(layers) = read_u32(p, 0) {
                            sub.channels = sub.channels.saturating_mul(layers);
                        }
                    }
                    _ => {}
                }
                consumed += 4 + size;
                extra_at = payload_at + size;
                if extra & 0x01 == 0 {
                    break;
                }
                if extra_at >= area.len() {
                    return Err(malformed(format!(
                        "fsb5_extra_chain:subsound {index} chain does not terminate inside the header area"
                    )));
                }
            }
        }
        subsounds.push(sub);
        cursor += consumed;
        if cursor > area.len() {
            return Err(malformed(format!(
                "fsb5_header_overrun:subsound {index} parsed past the header area"
            )));
        }
    }

    // Name table: one u32 offset per subsound into a
    // NUL-terminated string area.
    if names_size > 0 {
        let table_start = base_header_size + headers_size;
        let table = bytes
            .get(table_start..table_start + names_size)
            .ok_or_else(|| malformed("fsb5_size:name table overruns the container"))?;
        for sub in &mut subsounds {
            let Some(name_offset) = read_u32(table, sub.index * 4) else {
                continue;
            };
            let Some(rest) = table.get(name_offset as usize..) else {
                continue;
            };
            let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
            sub.name = String::from_utf8_lossy(&rest[..end]).into_owned();
        }
    }

    Ok(Fsb5 {
        version,
        codec,
        total_size,
        subsounds,
    })
}

fn read_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let b = bytes.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_u64(bytes: &[u8], off: usize) -> Option<u64> {
    let b = bytes.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_fsb5() {
        assert!(parse(b"NOPE").is_err());
        assert!(parse(&[0u8; 64]).is_err());
    }
}
