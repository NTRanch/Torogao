//! Minimal RIFF/WAV I/O for the offline render proof:
//! 16-bit PCM only — the shape the estate decoder of record
//! writes. Anything else is refused by name rather than
//! approximated.

use crate::{Error, Result, malformed, u32_at};

/// One decoded WAV file: interleaved `i16` samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WavData {
    /// Channel count.
    pub channels: u16,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Interleaved samples.
    pub samples: Vec<i16>,
}

/// Read a 16-bit PCM WAV file's bytes.
pub fn read_wav(bytes: &[u8]) -> Result<WavData> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(Error::BadMagic { section: "wav" });
    }
    let mut channels = None;
    let mut sample_rate = None;
    let mut data: Option<&[u8]> = None;
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let size = u32_at(bytes, pos + 4, "wav_chunk")? as usize;
        let payload = bytes
            .get(pos + 8..pos + 8 + size)
            .ok_or_else(|| malformed(format!("wav_chunk_overrun:{}", tag_text(tag))))?;
        match tag {
            b"fmt " => {
                if payload.len() < 16 {
                    return Err(malformed("wav_fmt_size"));
                }
                let format = u16::from_le_bytes([payload[0], payload[1]]);
                if format != 1 {
                    return Err(malformed(format!("wav_format:{format} (PCM only)")));
                }
                let bits = u16::from_le_bytes([payload[14], payload[15]]);
                if bits != 16 {
                    return Err(malformed(format!("wav_bits:{bits} (16 only)")));
                }
                channels = Some(u16::from_le_bytes([payload[2], payload[3]]));
                sample_rate = Some(u32::from_le_bytes([
                    payload[4], payload[5], payload[6], payload[7],
                ]));
            }
            b"data" => data = Some(payload),
            _ => {}
        }
        pos += 8 + size + (size & 1);
    }
    let (channels, sample_rate, data) = match (channels, sample_rate, data) {
        (Some(c), Some(r), Some(d)) => (c, r, d),
        _ => return Err(malformed("wav_missing_chunks")),
    };
    if data.len() % 2 != 0 {
        return Err(malformed("wav_data_odd"));
    }
    let samples = data
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    Ok(WavData {
        channels,
        sample_rate,
        samples,
    })
}

/// Write interleaved `i16` samples as a 16-bit PCM WAV.
pub fn write_wav(channels: u16, sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_size = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_size).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn tag_text(tag: &[u8]) -> String {
    tag.iter()
        .map(|b| {
            if (0x20..=0x7E).contains(b) {
                char::from(*b)
            } else {
                '?'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let samples = vec![0i16, 1000, -1000, 32767, -32768];
        let bytes = write_wav(2, 48_000, &samples);
        let back = read_wav(&bytes).expect("roundtrip");
        assert_eq!(back.channels, 2);
        assert_eq!(back.sample_rate, 48_000);
        assert_eq!(back.samples, samples);
    }

    #[test]
    fn rejects_non_wav() {
        assert!(read_wav(b"NOPE").is_err());
    }
}
