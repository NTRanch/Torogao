//! The content-bank object store: a RIFF/`FEV ` file whose
//! root `LIST`/`PROJ` nests every object of the FMOD
//! project — events, timelines, instruments, mixer strips —
//! as `LIST`s whose first child chunk is the object's bean.
//! A bean's payload opens with the object's GUID (see
//! [`crate::strings`] for the byte order).
//!
//! This parser walks the whole store once, registering
//! every object with its bean, its direct children and its
//! parent, collecting every `WAV ` chunk (the sound leaves),
//! and locating the embedded FSB5 (inside the `SND ` chunk)
//! for [`crate::fsb5`]. Chunk sequences must tile exactly;
//! a sequence that does not is a named refusal.

use std::collections::BTreeMap;

use crate::guid::Guid;
use crate::{Error, Result, malformed, u32_at};

/// Bean tags whose payloads open with the object's GUID
/// and which the graph joins on. Other beans are censused
/// by tag but not GUID-registered.
const GUID_BEARING: [[u8; 4]; 7] = [
    *b"EVTB", *b"TLNB", *b"WAIB", *b"MUIB", *b"IBSB", *b"MBSB", *b"GBSB",
];

/// Deepest `LIST` nesting the walker accepts.
const MAX_DEPTH: usize = 16;

/// One direct child chunk of an object.
#[derive(Clone, Debug)]
pub struct Child {
    /// Four-character chunk tag.
    pub tag: [u8; 4],
    /// File offset of the chunk header.
    pub offset: usize,
    /// Payload size in bytes (header excluded).
    pub size: usize,
}

/// One object: a `LIST` in the store.
#[derive(Clone, Debug)]
pub struct Obj {
    /// File offset of the `LIST` header.
    pub offset: usize,
    /// The bean: the object's first child chunk, when that
    /// child is not itself a `LIST`. (Group `LIST`s whose
    /// first child is a chunk carry that chunk here too —
    /// e.g. `LCNT` — but only [`GUID_BEARING`] beans are
    /// GUID-registered.)
    pub bean_tag: Option<[u8; 4]>,
    /// Bean payload range (file offsets), when a bean
    /// exists.
    pub bean_range: Option<(usize, usize)>,
    /// Direct child chunks, in file order.
    pub children: Vec<Child>,
    /// Parent object index, when nested.
    pub parent: Option<usize>,
}

/// One `WAV ` chunk: the bank's reference to one FSB5
/// subsound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WavChunk {
    /// The chunk's GUID (payload bytes 0..16).
    pub guid: Guid,
    /// FSB5 subsound ordinal (payload `u16` at byte 22).
    pub subsound: u16,
    /// The constant word at payload byte 16 (12 in the
    /// specimen; carried, not interpreted).
    pub tag_word: u32,
    /// Flags word at payload byte 24 (0 or `0x20000` in the
    /// specimen; semantics not established, carried
    /// verbatim).
    pub flags: u32,
    /// File offset of the chunk header.
    pub offset: usize,
}

/// A parsed content bank.
pub struct BankFile {
    bytes: Vec<u8>,
    /// Every object in the store, in file order.
    pub objects: Vec<Obj>,
    /// GUID → object index for GUID-bearing beans. First
    /// registration wins; repeats are counted in
    /// `duplicate_guids`.
    pub by_guid: BTreeMap<Guid, usize>,
    /// GUID-bearing beans whose GUID repeated an earlier
    /// registration.
    pub duplicate_guids: usize,
    /// Every `WAV ` chunk, in file order.
    pub wavs: Vec<WavChunk>,
    /// `WAV ` chunks whose payload was not the expected
    /// 30 bytes (skipped, counted).
    pub wav_bad_size: usize,
    /// File offset where the embedded FSB5 starts.
    pub fsb5_offset: usize,
    /// File offset of the `SND ` chunk header: the object
    /// model ends here.
    pub model_end: usize,
    /// Bean-tag histogram over all objects (tag as text;
    /// `"<none>"` for bean-less groups).
    pub bean_census: BTreeMap<String, usize>,
    /// Chunk-tag histogram over the whole model region.
    pub chunk_census: BTreeMap<String, usize>,
}

impl BankFile {
    /// Parse a whole `.bank` file.
    pub fn parse(bytes: Vec<u8>) -> Result<BankFile> {
        if bytes.len() < 12 || &bytes[0..4] != b"RIFF" {
            return Err(Error::BadMagic { section: "riff" });
        }
        if &bytes[8..12] != b"FEV " {
            return Err(Error::BadMagic { section: "fev_form" });
        }
        let riff_size = u32_at(&bytes, 4, "riff")? as usize;
        let riff_end = riff_size
            .checked_add(8)
            .filter(|e| *e <= bytes.len())
            .ok_or_else(|| malformed("riff_size_mismatch: RIFF size overflows the file"))?;

        let mut bank = BankFile {
            bytes,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            duplicate_guids: 0,
            wavs: Vec::new(),
            wav_bad_size: 0,
            fsb5_offset: 0,
            model_end: 0,
            bean_census: BTreeMap::new(),
            chunk_census: BTreeMap::new(),
        };

        // Top level: expect FMT then the PROJ root LIST.
        let top = chunk_headers(&bank.bytes, 12, riff_end)?;
        let mut root: Option<&Child> = None;
        for child in &top {
            bank.count_chunk(child.tag);
            if child.tag == *b"LIST" {
                let payload = bank.payload(child);
                if payload.len() >= 4 && &payload[..4] == b"PROJ" {
                    root = Some(child);
                }
            }
        }
        let root = root.ok_or_else(|| malformed("proj_not_found: no LIST/PROJ root"))?;
        let (root_off, root_size) = (root.offset, root.size);
        // The SND chunk is a top-level sibling of the PROJ
        // list (the object model ends where it begins).
        for child in &top {
            if child.tag == *b"SND " {
                bank.model_end = child.offset;
                bank.locate_fsb5(child)?;
            }
        }
        bank.walk_list(root_off, root_size, None, 0)?;
        if bank.model_end == 0 {
            return Err(malformed("snd_not_found: the bank carries no SND chunk"));
        }
        Ok(bank)
    }

    /// The whole file bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// A chunk's payload bytes.
    pub fn payload(&self, child: &Child) -> &[u8] {
        &self.bytes[child.offset + 8..child.offset + 8 + child.size]
    }

    /// An object's bean payload bytes.
    pub fn bean(&self, obj: &Obj) -> &[u8] {
        match obj.bean_range {
            Some((start, end)) => &self.bytes[start..end],
            None => &[],
        }
    }

    /// Find a direct child of an object by tag.
    pub fn child<'a>(&self, obj: &'a Obj, tag: &[u8; 4]) -> Option<&'a Child> {
        obj.children.iter().find(|c| &c.tag == tag)
    }

    fn count_chunk(&mut self, tag: [u8; 4]) {
        let key = tag_text(&tag);
        *self.chunk_census.entry(key).or_insert(0) += 1;
    }

    /// Walk one `LIST` (header at `offset`, declared payload
    /// `size`), registering it as an object and recursing
    /// into child `LIST`s.
    fn walk_list(
        &mut self,
        offset: usize,
        size: usize,
        parent: Option<usize>,
        depth: usize,
    ) -> Result<usize> {
        if depth > MAX_DEPTH {
            return Err(malformed(format!(
                "list_depth: nesting past {MAX_DEPTH} at offset {offset}"
            )));
        }
        let payload_start = offset + 8;
        let payload_end = payload_start + size;
        // Children live after the 4-byte list type.
        let children = chunk_headers(&self.bytes, payload_start + 4, payload_end)?;
        let index = self.objects.len();
        let mut obj = Obj {
            offset,
            bean_tag: None,
            bean_range: None,
            children: Vec::new(),
            parent,
        };
        if let Some(first) = children.first() {
            if first.tag != *b"LIST" {
                obj.bean_tag = Some(first.tag);
                obj.bean_range = Some((first.offset + 8, first.offset + 8 + first.size));
            }
        }
        obj.children = children.clone();
        let bean_key = match obj.bean_tag {
            Some(tag) => tag_text(&tag),
            None => "<none>".to_string(),
        };
        *self.bean_census.entry(bean_key).or_insert(0) += 1;
        if let Some(tag) = obj.bean_tag {
            if GUID_BEARING.contains(&tag) {
                if let Some(guid) = Guid::from_slice(self.bean(&obj)) {
                    if self.by_guid.insert(guid, index).is_some() {
                        self.duplicate_guids += 1;
                    }
                }
            }
        }
        self.objects.push(obj);

        for child in children {
            self.count_chunk(child.tag);
            if child.tag == *b"WAV " {
                self.record_wav(&child);
            } else if child.tag == *b"SND " {
                self.model_end = child.offset;
                self.locate_fsb5(&child)?;
            } else if child.tag == *b"LIST" {
                self.walk_list(child.offset, child.size, Some(index), depth + 1)?;
            }
        }
        Ok(index)
    }

    fn record_wav(&mut self, child: &Child) {
        let payload = self.payload(child);
        if payload.len() != 30 {
            self.wav_bad_size += 1;
            return;
        }
        let Some(guid) = Guid::from_slice(payload) else {
            self.wav_bad_size += 1;
            return;
        };
        let tag_word = u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]);
        let subsound = u16::from_le_bytes([payload[22], payload[23]]);
        let flags = u32::from_le_bytes([payload[24], payload[25], payload[26], payload[27]]);
        self.wavs.push(WavChunk {
            guid,
            subsound,
            tag_word,
            flags,
            offset: child.offset,
        });
    }

    fn locate_fsb5(&mut self, snd: &Child) -> Result<()> {
        let start = snd.offset + 8;
        let limit = (start + 4096).min(self.bytes.len());
        let window = &self.bytes[start..limit];
        let pos = window
            .windows(4)
            .position(|w| w == b"FSB5")
            .ok_or_else(|| malformed("fsb5_not_found: no FSB5 magic inside the SND chunk"))?;
        self.fsb5_offset = start + pos;
        Ok(())
    }
}

/// Read the chunk headers of one sequence; the sequence
/// must tile exactly.
fn chunk_headers(bytes: &[u8], start: usize, end: usize) -> Result<Vec<Child>> {
    let mut out = Vec::new();
    let mut pos = start;
    while pos < end {
        if end - pos < 8 {
            return Err(malformed(format!(
                "chunk_overrun:trailing {} bytes in chunk sequence",
                end - pos
            )));
        }
        let tag: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap_or([0; 4]);
        let size = u32_at(bytes, pos + 4, "chunk_header")? as usize;
        let payload_end = pos
            .checked_add(8)
            .and_then(|p| p.checked_add(size))
            .filter(|e| *e <= end)
            .ok_or_else(|| {
                malformed(format!(
                    "chunk_overrun:{} declares {size} bytes past its sequence",
                    String::from_utf8_lossy(&tag)
                ))
            })?;
        out.push(Child {
            tag,
            offset: pos,
            size,
        });
        pos = payload_end + (size & 1);
    }
    if pos != end {
        return Err(malformed(format!(
            "chunk_overrun:chunk sequence ends {pos} != {end}"
        )));
    }
    Ok(out)
}

/// Render a chunk tag as text (non-printable bytes as `?`).
pub fn tag_text(tag: &[u8; 4]) -> String {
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
    fn rejects_non_riff() {
        assert!(BankFile::parse(b"not a bank".to_vec()).is_err());
        assert!(BankFile::parse(vec![0u8; 64]).is_err());
    }
}
