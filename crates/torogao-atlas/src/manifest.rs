//! The `atlas-page-manifest/1` input document: one entry per
//! part naming its texture page, the region of that page that is
//! the part's own pixels, and the part's pivot in page coords.
//!
//! This is a standalone manifest by design (tranche T4): the
//! GAP-01 part-spec extension will make page assignment a spec
//! fact, and binding this manifest's production to the spec is
//! the named follow-on. Nothing here edits the part-spec schema.

use crate::{AtlasError, PAGE_DIM_MAX_PX, PART_COUNT_MAX, Point, Rect};

/// Format tag every page manifest must carry.
pub const PAGE_MANIFEST_FORMAT: &str = "atlas-page-manifest/1";

/// One part's page assignment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PagePart {
    /// Part name; unique within the manifest, non-empty.
    pub name: String,
    /// Page file path, relative to the manifest's directory.
    pub page: String,
    /// Page width in pixels (raw RGBA8, row-major, no header).
    pub page_width_px: u32,
    /// Page height in pixels.
    pub page_height_px: u32,
    /// The part's own region on its page.
    pub region: Rect,
    /// The part's pivot in page coordinates. May lie outside the
    /// region (a hip pivot for a leg part, a lantern hung off its
    /// hook); it must lie inside the page.
    pub pivot: Point,
}

/// The whole manifest document.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PageManifest {
    /// Must equal [`PAGE_MANIFEST_FORMAT`].
    pub format: String,
    /// Parts in any order; packing re-sorts deterministically.
    pub parts: Vec<PagePart>,
}

impl PageManifest {
    /// Parse and validate a manifest from JSON bytes.
    pub fn from_json(bytes: &[u8]) -> Result<PageManifest, AtlasError> {
        let manifest: PageManifest = serde_json::from_slice(bytes)
            .map_err(|err| AtlasError::BadFormat(format!("page manifest: {err}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validate every declared fact the packer relies on.
    pub fn validate(&self) -> Result<(), AtlasError> {
        if self.format != PAGE_MANIFEST_FORMAT {
            return Err(AtlasError::BadFormat(format!(
                "expected format {PAGE_MANIFEST_FORMAT}, got {}",
                self.format
            )));
        }
        if self.parts.len() > PART_COUNT_MAX {
            return Err(AtlasError::BoundExceeded(format!(
                "part count {} > {PART_COUNT_MAX}",
                self.parts.len()
            )));
        }
        if self.parts.is_empty() {
            return Err(AtlasError::BadFormat("manifest has no parts".to_string()));
        }
        let mut names = std::collections::BTreeSet::new();
        for part in &self.parts {
            validate_part(part)?;
            if part.name.is_empty() {
                return Err(AtlasError::EmptyPartName);
            }
            if !names.insert(part.name.clone()) {
                return Err(AtlasError::DuplicatePartName(part.name.clone()));
            }
        }
        Ok(())
    }

    /// The part with this name, if declared.
    pub fn part(&self, name: &str) -> Option<&PagePart> {
        self.parts.iter().find(|part| part.name == name)
    }
}

fn validate_part(part: &PagePart) -> Result<(), AtlasError> {
    if part.page_width_px == 0
        || part.page_height_px == 0
        || part.page_width_px > PAGE_DIM_MAX_PX
        || part.page_height_px > PAGE_DIM_MAX_PX
    {
        return Err(AtlasError::BoundExceeded(format!(
            "page dims {}x{} for {}",
            part.page_width_px, part.page_height_px, part.name
        )));
    }
    if part.region.w == 0 || part.region.h == 0 {
        return Err(AtlasError::ZeroSizeRegion(part.name.clone()));
    }
    let page_rect = Rect {
        x: 0,
        y: 0,
        w: part.page_width_px,
        h: part.page_height_px,
    };
    if !page_rect.contains_rect(&part.region) {
        return Err(AtlasError::RegionOutOfBounds(part.name.clone()));
    }
    if part.pivot.x >= part.page_width_px || part.pivot.y >= part.page_height_px {
        return Err(AtlasError::PivotOutOfBounds(part.name.clone()));
    }
    Ok(())
}

/// Expected byte length of a part's raw RGBA8 page.
pub fn page_byte_len(part: &PagePart) -> Result<usize, AtlasError> {
    let pixels = (part.page_width_px as usize)
        .checked_mul(part.page_height_px as usize)
        .ok_or_else(|| AtlasError::BoundExceeded("page pixel count".to_string()))?;
    pixels
        .checked_mul(4)
        .ok_or_else(|| AtlasError::BoundExceeded("page byte count".to_string()))
}
