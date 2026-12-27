//! SWF parsing and timeline stepping.

use crate::inflate;
use std::collections::BTreeMap;
use std::fmt;

pub const FILE_BYTES_MAX: usize = 512 * 1024 * 1024;
pub const TAGS_MAX: usize = 2_000_000;
pub const FRAMES_MAX: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwfError {
    TooLarge,
    BadSignature,
    LzmaUnsupported,
    Truncated,
    BadRect,
    Inflate(String),
    TagOverrun,
    TooManyTags,
}

impl fmt::Display for SwfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SwfError::TooLarge => write!(f, "file exceeds the {FILE_BYTES_MAX}-byte bound"),
            SwfError::BadSignature => write!(f, "missing FWS/CWS/ZWS signature"),
            SwfError::LzmaUnsupported => {
                write!(f, "ZWS (LZMA) compression is not supported by this route")
            }
            SwfError::Truncated => write!(f, "file ends inside a structure"),
            SwfError::BadRect => write!(f, "frame RECT is malformed"),
            SwfError::Inflate(e) => write!(f, "zlib body: {e}"),
            SwfError::TagOverrun => write!(f, "tag body overruns the file"),
            SwfError::TooManyTags => write!(f, "tag count exceeds the bound"),
        }
    }
}

impl std::error::Error for SwfError {}

pub fn tag_name(code: u16) -> &'static str {
    match code {
        0 => "End",
        1 => "ShowFrame",
        2 => "DefineShape",
        5 => "RemoveObject",
        6 => "DefineBits",
        8 => "JPEGTables",
        9 => "SetBackgroundColor",
        10 => "DefineFont",
        11 => "DefineText",
        12 => "DoAction",
        14 => "DefineSound",
        19 => "SoundStreamBlock",
        20 => "DefineBitsLossless",
        21 => "DefineBitsJPEG2",
        22 => "DefineShape2",
        26 => "PlaceObject2",
        28 => "RemoveObject2",
        32 => "DefineShape3",
        33 => "DefineText2",
        34 => "DefineButton2",
        35 => "DefineBitsJPEG3",
        36 => "DefineBitsLossless2",
        37 => "DefineEditText",
        39 => "DefineSprite",
        43 => "FrameLabel",
        45 => "SoundStreamHead",
        46 => "DefineMorphShape",
        48 => "DefineFont2",
        56 => "ExportAssets",
        59 => "DoInitAction",
        62 => "DefineVideoStream",
        65 => "ScriptLimits",
        69 => "FileAttributes",
        70 => "PlaceObject3",
        73 => "DefineFontAlignZones",
        74 => "CSMTextSettings",
        75 => "DefineFont3",
        76 => "SymbolClass",
        77 => "Metadata",
        82 => "DoABC",
        83 => "DefineShape4",
        86 => "DefineSceneAndFrameLabelData",
        87 => "DefineBinaryData",
        88 => "DefineFontName",
        _ => "Unknown",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub code: u16,
    /// Offset of the tag body within the decompressed body.
    pub body_at: usize,
    pub body_len: usize,
}

#[derive(Debug)]
pub struct Swf {
    pub version: u8,
    pub compressed: bool,
    pub frame_rate: f32,
    pub frame_count: u16,
    pub width_twips: i32,
    pub height_twips: i32,
    body: Vec<u8>,
    pub tags: Vec<Tag>,
}

fn u16le(bytes: &[u8], at: usize) -> Result<u16, SwfError> {
    let s = bytes.get(at..at + 2).ok_or(SwfError::Truncated)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32le(bytes: &[u8], at: usize) -> Result<u32, SwfError> {
    let s = bytes.get(at..at + 4).ok_or(SwfError::Truncated)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Skip a bit-packed RECT at `at`; returns (end offset, width, height) in twips.
fn read_rect(body: &[u8], at: usize) -> Result<(usize, i32, i32), SwfError> {
    let first = *body.get(at).ok_or(SwfError::Truncated)?;
    let nbits = u32::from(first >> 3);
    if nbits == 0 || nbits > 31 {
        return Err(SwfError::BadRect);
    }
    let total_bits = 5 + 4 * nbits as usize;
    let byte_len = total_bits.div_ceil(8);
    let bytes = body.get(at..at + byte_len).ok_or(SwfError::Truncated)?;
    let bit = |index: usize| -> u32 {
        let byte = bytes[index / 8];
        u32::from((byte >> (7 - (index % 8))) & 1)
    };
    let read_signed = |start: usize| -> i32 {
        let mut value: i32 = 0;
        for i in 0..nbits as usize {
            value = (value << 1) | bit(start + i) as i32;
        }
        // Sign-extend from nbits.
        let shift = 32 - nbits;
        (value << shift) >> shift
    };
    let xmin = read_signed(5);
    let xmax = read_signed(5 + nbits as usize);
    let ymin = read_signed(5 + 2 * nbits as usize);
    let ymax = read_signed(5 + 3 * nbits as usize);
    Ok((at + byte_len, xmax - xmin, ymax - ymin))
}

fn parse_tags(body: &[u8], mut at: usize, end: usize) -> Result<Vec<Tag>, SwfError> {
    let mut tags = Vec::new();
    while at < end {
        let header = u16le(body, at)?;
        at += 2;
        let code = header >> 6;
        let mut len = usize::from(header & 0x3F);
        if len == 0x3F {
            len = u32le(body, at)? as usize;
            at += 4;
        }
        if at + len > end {
            return Err(SwfError::TagOverrun);
        }
        tags.push(Tag {
            code,
            body_at: at,
            body_len: len,
        });
        if tags.len() > TAGS_MAX {
            return Err(SwfError::TooManyTags);
        }
        at += len;
        if code == 0 {
            break;
        }
    }
    Ok(tags)
}

impl Swf {
    pub fn parse(bytes: Vec<u8>) -> Result<Swf, SwfError> {
        if bytes.len() > FILE_BYTES_MAX {
            return Err(SwfError::TooLarge);
        }
        if bytes.len() < 8 {
            return Err(SwfError::BadSignature);
        }
        let compressed = match &bytes[0..3] {
            b"FWS" => false,
            b"CWS" => true,
            b"ZWS" => return Err(SwfError::LzmaUnsupported),
            _ => return Err(SwfError::BadSignature),
        };
        let version = bytes[3];
        let declared = u32le(&bytes, 4)? as usize;
        let body: Vec<u8> = if compressed {
            let plain = inflate::unzlib(&bytes[8..], FILE_BYTES_MAX)
                .map_err(|e| SwfError::Inflate(format!("{e:?}")))?;
            if plain.len() + 8 != declared {
                return Err(SwfError::Truncated);
            }
            plain
        } else {
            if declared != bytes.len() {
                return Err(SwfError::Truncated);
            }
            bytes[8..].to_vec()
        };
        let (at, width, height) = read_rect(&body, 0)?;
        let rate_raw = u16le(&body, at)?;
        let frame_rate = f32::from(rate_raw) / 256.0;
        let frame_count = u16le(&body, at + 2)?;
        let tags = parse_tags(&body, at + 4, body.len())?;
        Ok(Swf {
            version,
            compressed,
            frame_rate,
            frame_count,
            width_twips: width,
            height_twips: height,
            body,
            tags,
        })
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Tag census: (code, name, count) sorted by code.
    pub fn census(&self) -> Vec<(u16, &'static str, usize)> {
        let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
        for tag in &self.tags {
            *counts.entry(tag.code).or_insert(0) += 1;
        }
        counts
            .into_iter()
            .map(|(code, n)| (code, tag_name(code), n))
            .collect()
    }

    /// Parse a DefineSprite tag body: (id, frame count, sub-tags).
    pub fn sprite(&self, tag: &Tag) -> Option<(u16, u16, Vec<Tag>)> {
        if tag.code != 39 || tag.body_len < 4 {
            return None;
        }
        let id = u16le(&self.body, tag.body_at).ok()?;
        let frames = u16le(&self.body, tag.body_at + 2).ok()?;
        let tags = parse_tags(&self.body, tag.body_at + 4, tag.body_at + tag.body_len).ok()?;
        Some((id, frames, tags))
    }
}

/// One timeline's placement state.
#[derive(Debug, Default)]
struct Timeline {
    depths: BTreeMap<u16, u16>,
}

impl Timeline {
    fn apply(&mut self, swf: &Swf, tag: &Tag, unsupported: &mut usize) {
        let body = &swf.body[tag.body_at..tag.body_at + tag.body_len];
        match tag.code {
            26 | 70 => {
                // PlaceObject2/3: flags, depth, [character id].
                if body.len() < 3 {
                    return;
                }
                let flags = body[0];
                let depth = u16::from_le_bytes([body[1], body[2]]);
                if flags & 0x02 != 0 && body.len() >= 5 {
                    let character = u16::from_le_bytes([body[3], body[4]]);
                    self.depths.insert(depth, character);
                }
            }
            5 => {
                // RemoveObject: character id + depth.
                if body.len() >= 4 {
                    let depth = u16::from_le_bytes([body[2], body[3]]);
                    self.depths.remove(&depth);
                }
            }
            28 => {
                if body.len() >= 2 {
                    let depth = u16::from_le_bytes([body[0], body[1]]);
                    self.depths.remove(&depth);
                }
            }
            12 | 59 | 82 => {
                *unsupported += 1;
            }
            _ => {}
        }
    }
}

/// Step a tag list as a timeline; returns (trace lines, frames stepped).
fn step_tags(swf: &Swf, tags: &[Tag], label: &str) -> (Vec<String>, usize, usize) {
    let mut timeline = Timeline::default();
    let mut trace = Vec::new();
    let mut frame = 0usize;
    let mut unsupported = 0usize;
    for tag in tags {
        if tag.code == 1 {
            let mut chars: Vec<u16> = timeline.depths.values().copied().collect();
            chars.sort_unstable();
            chars.dedup();
            trace.push(format!(
                "{label} frame {frame} depths {} chars {}",
                timeline.depths.len(),
                chars.len()
            ));
            frame += 1;
            if frame > FRAMES_MAX {
                break;
            }
        } else {
            timeline.apply(swf, tag, &mut unsupported);
        }
    }
    (trace, frame, unsupported)
}

/// Step the main timeline and every sprite timeline, in tag order.
pub fn step_all(swf: &Swf) -> Vec<String> {
    let (mut trace, frames, unsupported) = step_tags(swf, &swf.tags, "main");
    trace.push(format!(
        "main frames_stepped {frames} unsupported_actions {unsupported}"
    ));
    for tag in &swf.tags {
        if let Some((id, declared, sub)) = swf.sprite(tag) {
            let (mut sub_trace, stepped, _) = step_tags(swf, &sub, &format!("sprite {id}"));
            trace.append(&mut sub_trace);
            trace.push(format!(
                "sprite {id} declared_frames {declared} frames_stepped {stepped}"
            ));
        }
    }
    trace
}

/// FNV-1a 64 over the trace lines (same scheme as the sibling tools).
pub fn trace_hash(trace: &[String]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for line in trace {
        for byte in line.bytes().chain(std::iter::once(0u8)) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

/// Timeline bookmark: frame reached + trace prefix length/hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub frame: usize,
    pub trace_len: usize,
    pub trace_hash: u64,
}

impl Bookmark {
    pub fn to_line(&self) -> String {
        format!(
            "swf1\t{}\t{}\t{:016x}",
            self.frame, self.trace_len, self.trace_hash
        )
    }

    pub fn from_line(line: &str) -> Result<Bookmark, String> {
        let fields: Vec<&str> = line.trim().split('\t').collect();
        if fields.len() != 4 || fields[0] != "swf1" {
            return Err(format!("bad bookmark line: {line}"));
        }
        Ok(Bookmark {
            frame: fields[1].parse().map_err(|_| "bad bookmark frame")?,
            trace_len: fields[2].parse().map_err(|_| "bad bookmark length")?,
            trace_hash: u64::from_str_radix(fields[3], 16).map_err(|_| "bad bookmark hash")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    // Fixture generated by python (gen in the lane workspace):
    // RECT zero, 24 fps, 2 frames; frame 0 places char 42 at
    // depth 1, frame 1 removes it.
    const FWS_HEX: &str = "4657530a1f00000008000018020085060201002a0040000207010040000000";
    const CWS_HEX: &str =
        "4357530a1f00000078dae360609060626865636264d062706060626704920c0c0011f50165";

    #[test]
    fn parses_and_steps_fixture() {
        for bytes in [hex(FWS_HEX), hex(CWS_HEX)] {
            let swf = Swf::parse(bytes).unwrap();
            assert_eq!(swf.version, 10);
            assert_eq!(swf.frame_count, 2);
            assert!((swf.frame_rate - 24.0).abs() < f32::EPSILON);
            let trace = step_all(&swf);
            assert_eq!(
                trace,
                [
                    "main frame 0 depths 1 chars 1",
                    "main frame 1 depths 0 chars 0",
                    "main frames_stepped 2 unsupported_actions 0",
                ]
                .map(|s| s.to_string())
            );
        }
    }

    #[test]
    fn refuses_lzma_and_bad_files() {
        let mut zws = hex(FWS_HEX);
        zws[0] = b'Z';
        assert_eq!(Swf::parse(zws).unwrap_err(), SwfError::LzmaUnsupported);
        assert_eq!(
            Swf::parse(b"NOPE".to_vec()).unwrap_err(),
            SwfError::BadSignature
        );
        let mut short = hex(FWS_HEX);
        short.truncate(12);
        assert_eq!(Swf::parse(short).unwrap_err(), SwfError::Truncated);
    }

    #[test]
    fn bookmark_round_trip() {
        let bookmark = Bookmark {
            frame: 7,
            trace_len: 42,
            trace_hash: 0xdead_beef,
        };
        assert_eq!(Bookmark::from_line(&bookmark.to_line()).unwrap(), bookmark);
        assert!(Bookmark::from_line("bogus").is_err());
    }
}
