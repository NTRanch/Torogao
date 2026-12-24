//! Texture data carried by a [`crate::document::Document`]:
//! an image table, a sampler table, and the per-slot
//! references materials hold into them.
//!
//! Images are carried as opaque validated bytes — the crate
//! deliberately has no image-codec dependency. Validation at
//! bind/import time is by magic bytes only (PNG or JPEG),
//! plus a PNG IHDR dimension parse for the census lines.
//! Anything else refuses by name, fail-closed, in the same
//! idiom as the mesh importers.
//!
//! [`TextureRef`] indices index the DOCUMENT image table, not
//! a per-mesh table: parts are `Arc<Mesh>` values shared
//! across documents, so an image table inside every mesh
//! would duplicate the bytes per part. The document owns the
//! bytes exactly once; materials name slots into it.

use crate::document::OpError;

fn refused(msg: impl Into<String>) -> OpError {
    OpError::Refused(msg.into())
}

/// A reference from a material slot to one document image.
/// `tex_coord` is the glTF TEXCOORD set index: set 0 always
/// exists as a concept; set 1 is lawful exactly when the
/// referencing mesh carries a second UV set (`Mesh::uvs1`) —
/// import and export both refuse a slot naming a set the
/// mesh does not carry, and any set above 1 refuses by name.
/// `sampler` indexes the document sampler table; `None` is
/// the glTF default sampler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureRef {
    pub image: u32,
    pub tex_coord: u32,
    pub sampler: Option<u32>,
}

/// One image in the document image table: a name, its MIME
/// type (`image/png` or `image/jpeg`, proven by magic bytes
/// at bind time), and the raw bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct GlbImage {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// The MIME type proven by the magic bytes of `bytes`, or a
/// named refusal. PNG: the 8-byte signature. JPEG: SOI plus
/// the first marker byte `0xFF`.
pub fn sniff_image_mime(bytes: &[u8]) -> Result<&'static str, OpError> {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Ok("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Ok("image/jpeg");
    }
    Err(refused(
        "image refused: bytes are neither PNG nor JPEG (magic-byte check failed)",
    ))
}

/// Pixel dimensions of an image, when the format carries
/// them in a fixed header: PNG's IHDR (bytes 16..24), and
/// JPEG's first SOF0/SOF2 segment. `None` when unparseable —
/// a census gap, never a refusal (the magic check already
/// proved the format).
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        // Walk JPEG segments to the first start-of-frame.
        let mut off = 2usize;
        while off + 4 <= bytes.len() {
            if bytes[off] != 0xFF {
                return None;
            }
            let marker = bytes[off + 1];
            if marker == 0xC0 || marker == 0xC2 {
                if off + 9 > bytes.len() {
                    return None;
                }
                let h = u32::from(u16::from_be_bytes([bytes[off + 5], bytes[off + 6]]));
                let w = u32::from(u16::from_be_bytes([bytes[off + 7], bytes[off + 8]]));
                return Some((w, h));
            }
            // Standalone markers carry no length field.
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                off += 2;
                continue;
            }
            let len = usize::from(u16::from_be_bytes([bytes[off + 2], bytes[off + 3]]));
            if len < 2 {
                return None;
            }
            off += 2 + len;
        }
    }
    None
}

impl GlbImage {
    /// Bind an image: the bytes are validated by magic and
    /// the MIME type is the proven one. A caller-supplied
    /// MIME that disagrees with the magic is a named refusal
    /// (the meshfit fail-closed idiom: never carry a label
    /// the bytes do not prove).
    pub fn new(name: &str, mime: Option<&str>, bytes: Vec<u8>) -> Result<GlbImage, OpError> {
        let proven = sniff_image_mime(&bytes)?;
        if let Some(declared) = mime
            && declared != proven
        {
            return Err(refused(format!(
                "image '{name}' refused: declared mime {declared:?} does not match the magic-proven {proven:?}"
            )));
        }
        Ok(GlbImage {
            name: name.to_string(),
            mime: proven.to_string(),
            bytes,
        })
    }

    /// `(width, height)` for the census lines, when parseable.
    pub fn dimensions(&self) -> Option<(u32, u32)> {
        image_dimensions(&self.bytes)
    }
}

/// One sampler in the document sampler table: the glTF
/// sampler fields carried as data. Filters are `Option`
/// because glTF leaves them optional (the renderer chooses);
/// wraps carry the glTF default 10497 (REPEAT) when a source
/// omits them. Values are the raw glTF enums (9728 NEAREST,
/// 9729 LINEAR, 9984..=9987 mipmap filters, 33071
/// CLAMP_TO_EDGE, 10497 REPEAT, 33648 MIRRORED_REPEAT).
#[derive(Clone, Debug, PartialEq)]
pub struct GlbSampler {
    pub name: String,
    pub mag_filter: Option<u32>,
    pub min_filter: Option<u32>,
    pub wrap_s: u32,
    pub wrap_t: u32,
}

impl Default for GlbSampler {
    fn default() -> GlbSampler {
        GlbSampler {
            name: String::new(),
            mag_filter: None,
            min_filter: None,
            wrap_s: 10497,
            wrap_t: 10497,
        }
    }
}
