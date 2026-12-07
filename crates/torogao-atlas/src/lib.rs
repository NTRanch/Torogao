//! torogao-atlas — the atlas packer (GAP-08, tranche T4 of the
//! Character Capability Build-Out programme).
//!
//! Finding F3 of the Pell puppet production: under a shared-canvas
//! construction, a part's texture rect contains its neighbours'
//! painting wherever rects overlap, and borrowed pixels move with
//! the wrong part. Pell cured it by one texture page per part.
//! This crate is the production form of that fix: it packs the
//! per-part pages into ONE atlas where every part owns an
//! exclusive region, and emits the region map that proves it.
//!
//! Contract:
//! - Input is an `atlas-page-manifest/1` document: per part, a raw
//!   RGBA8 page file, the page size, the source region (the part's
//!   rect on its page) and the part's pivot in page coordinates.
//!   Page assignment as a part-spec/1 fact is the GAP-01 binding
//!   (tranche T1); this crate deliberately consumes the standalone
//!   manifest until that binding lands — named follow-on, not a
//!   silent coupling.
//! - Spec binding (tranche T4-binding, [`spec`]): a
//!   `part-spec/1` document — plain or skinning-extended — may
//!   drive packing directly. Its texture-page assignments
//!   determine the manifest and the region grouping, its
//!   carried W-5 hash is verified before anything is read, and
//!   the emitted region map carries an `atlas-spec-binding/1`
//!   block binding it back to the spec by hash.
//! - Output is one raw RGBA8 atlas plus an `atlas-region-map/1`
//!   document: per part, its atlas content rect, padded rect,
//!   pivot in atlas coordinates and the UV transform.
//! - Sampling a part's content rect yields exactly that part's own
//!   source-region pixels, byte for byte. The verifier in
//!   [`verify`] checks this mechanically over every part.
//! - Packing is deterministic: same input → byte-identical atlas
//!   and region map (total sort order, shelf packing, canonical
//!   JSON with sorted keys, hash binding over the map).
//!
//! Gutter rule (bleed prevention): every part's content rect is
//! surrounded by a [`GUTTER_PX`]-wide gutter filled by edge
//! extrusion — each gutter pixel copies the nearest content pixel
//! — so bilinear sampling at a rect edge bleeds the part's own
//! edge colour, never a neighbour's and never transparent black.
//! Padded rects (content + gutter) never overlap; the map
//! validator refuses any map where they do.

#![forbid(unsafe_code)]

pub mod manifest;
pub mod pack;
pub mod regionmap;
pub mod spec;
pub mod verify;

use sha2::{Digest, Sha256};

/// Gutter width in pixels around every part's content rect.
/// Bleed prevention: wide enough that bilinear filtering at any
/// content edge samples only the part's own extruded edge pixels.
pub const GUTTER_PX: u32 = 2;

/// Largest page dimension (px) the packer accepts per axis.
pub const PAGE_DIM_MAX_PX: u32 = 16_384;
/// Largest part count in one manifest.
pub const PART_COUNT_MAX: usize = 4_096;
/// Largest atlas dimension (px) the packer will produce per axis.
pub const ATLAS_DIM_MAX_PX: u32 = 16_384;

/// An axis-aligned pixel rectangle: origin (x, y), size (w, h).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    /// Exclusive right edge, checked.
    pub fn right(&self) -> Option<u32> {
        self.x.checked_add(self.w)
    }
    /// Exclusive bottom edge, checked.
    pub fn bottom(&self) -> Option<u32> {
        self.y.checked_add(self.h)
    }
    /// True when `other` lies fully inside `self`.
    pub fn contains_rect(&self, other: &Rect) -> bool {
        match (self.right(), self.bottom(), other.right(), other.bottom()) {
            (Some(r), Some(b), Some(or), Some(ob)) => {
                other.x >= self.x && other.y >= self.y && or <= r && ob <= b
            }
            _ => false,
        }
    }
    /// True when the two rects share at least one pixel.
    pub fn overlaps(&self, other: &Rect) -> bool {
        match (self.right(), self.bottom(), other.right(), other.bottom()) {
            (Some(r), Some(b), Some(or), Some(ob)) => {
                self.x < or && other.x < r && self.y < ob && other.y < b
            }
            _ => false,
        }
    }
}

/// A point in pixel coordinates (page or atlas space).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Point {
    pub x: u32,
    pub y: u32,
}

/// Errors the packer/verifier refuse input with, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AtlasError {
    /// Manifest or map document is not the declared format.
    BadFormat(String),
    /// Two parts carry the same name.
    DuplicatePartName(String),
    /// A part name is empty.
    EmptyPartName,
    /// A region has zero width or height.
    ZeroSizeRegion(String),
    /// A region escapes its page (or a rect escapes the atlas).
    RegionOutOfBounds(String),
    /// A pivot escapes its page.
    PivotOutOfBounds(String),
    /// A page's byte length is not width*height*4.
    PageSizeMismatch {
        part: String,
        expected: usize,
        got: usize,
    },
    /// The atlas byte length is not width*height*4.
    AtlasSizeMismatch { expected: usize, got: usize },
    /// Packing cannot fit within the atlas dimension bound.
    AtlasTooLarge,
    /// A count or size exceeds a named bound.
    BoundExceeded(String),
    /// Two padded (or content) rects in a region map overlap.
    OverlappingRects { a: String, b: String },
    /// A part named in one document is absent from the other.
    PartSetMismatch(String),
    /// A spec's carried `hash_binding.spec_hash` does not
    /// recompute (W-5 binding): the spec — page assignment
    /// included — was tampered with after hashing.
    SpecHashMismatch {
        /// The hash the spec carries.
        claimed: String,
        /// The hash the spec's body recomputes to.
        recomputed: String,
    },
    /// A named spec-binding refusal (`SPEC_…: detail`).
    SpecRefusal(String),
}

impl std::fmt::Display for AtlasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AtlasError::BadFormat(m) => write!(f, "bad format: {m}"),
            AtlasError::DuplicatePartName(n) => write!(f, "duplicate part name: {n}"),
            AtlasError::EmptyPartName => write!(f, "empty part name"),
            AtlasError::ZeroSizeRegion(n) => write!(f, "zero-size region: {n}"),
            AtlasError::RegionOutOfBounds(n) => write!(f, "region out of bounds: {n}"),
            AtlasError::PivotOutOfBounds(n) => write!(f, "pivot out of bounds: {n}"),
            AtlasError::PageSizeMismatch {
                part,
                expected,
                got,
            } => {
                write!(
                    f,
                    "page size mismatch for {part}: expected {expected} bytes, got {got}"
                )
            }
            AtlasError::AtlasSizeMismatch { expected, got } => {
                write!(
                    f,
                    "atlas size mismatch: expected {expected} bytes, got {got}"
                )
            }
            AtlasError::AtlasTooLarge => write!(f, "atlas exceeds dimension bound"),
            AtlasError::BoundExceeded(m) => write!(f, "bound exceeded: {m}"),
            AtlasError::OverlappingRects { a, b } => {
                write!(f, "overlapping rects: {a} vs {b}")
            }
            AtlasError::PartSetMismatch(m) => write!(f, "part set mismatch: {m}"),
            AtlasError::SpecHashMismatch {
                claimed,
                recomputed,
            } => {
                write!(
                    f,
                    "SPEC_HASH_MISMATCH: spec_hash does not recompute (W-5 binding): \
                     claimed {claimed}, recomputed {recomputed}"
                )
            }
            AtlasError::SpecRefusal(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AtlasError {}

/// Lowercase hex sha256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Canonical JSON: sorted keys (serde_json's default map is a
/// BTreeMap in this workspace), compact separators, UTF-8.
pub fn canonical_json(value: &serde_json::Value) -> String {
    serde_json::to_string(value).expect("serializing a Value cannot fail")
}

/// Smallest power of two >= `n` (n >= 1), bounded by ATLAS_DIM_MAX_PX.
pub fn next_pow2_bounded(n: u32) -> Result<u32, AtlasError> {
    if n == 0 || n > ATLAS_DIM_MAX_PX {
        return Err(AtlasError::AtlasTooLarge);
    }
    let mut p: u32 = 1;
    while p < n {
        p = p.checked_mul(2).ok_or(AtlasError::AtlasTooLarge)?;
        if p > ATLAS_DIM_MAX_PX {
            return Err(AtlasError::AtlasTooLarge);
        }
    }
    Ok(p)
}
