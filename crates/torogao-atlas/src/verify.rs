//! Mechanical verification: pixel identity per part, and the
//! palette-anchor re-check through the atlas.
//!
//! Pixel identity is the F3 cure's proof: for every part, every
//! pixel sampled through the region map's content rect must
//! equal the corresponding source-region pixel of that part's
//! own page, byte for byte. Counts are mechanical — mismatching
//! pixels are counted per part, never tallied by hand — so a
//! one-pixel corruption names exactly the affected part and
//! exactly one mismatching pixel.

use crate::manifest::PageManifest;
use crate::pack::{LoadedPage, sample};
use crate::regionmap::{RegionMap, map_point, validate_map};
use crate::{AtlasError, Point};

/// Per-part pixel-identity outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartIdentity {
    /// Part name.
    pub name: String,
    /// Pixels compared (region w*h).
    pub pixels_compared: u64,
    /// Pixels that differ between atlas rect and source region.
    pub pixels_mismatched: u64,
    /// First mismatching pixel, in source-region coordinates.
    pub first_mismatch: Option<(u32, u32)>,
}

/// Whole-atlas pixel-identity report.
#[derive(Debug, Clone, PartialEq)]
pub struct IdentityReport {
    /// Per-part outcomes, sorted by part name.
    pub parts: Vec<PartIdentity>,
    /// True when every part has zero mismatches.
    pub all_exact: bool,
    /// True when the atlas bytes hash to the map's recorded
    /// atlas sha256. Reported, not refused: a corrupted atlas
    /// must still be diagnosed per part by the pixel comparison
    /// below, which names exactly the affected part.
    pub atlas_sha_matches_map: bool,
}

/// Verify pixel identity of `atlas` (raw RGBA8) against every
/// part's source page, through `map`. The map is validated
/// first — an invalid map is a refusal, not a failed report.
pub fn verify_identity(
    manifest: &PageManifest,
    pages: &[LoadedPage],
    atlas: &[u8],
    atlas_width: u32,
    atlas_height: u32,
    map: &RegionMap,
) -> Result<IdentityReport, AtlasError> {
    validate_map(map)?;
    if map.atlas_width != atlas_width || map.atlas_height != atlas_height {
        return Err(AtlasError::BadFormat(
            "map atlas dims do not match the supplied atlas".to_string(),
        ));
    }
    let expected = (atlas_width as usize)
        .checked_mul(atlas_height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or(AtlasError::AtlasTooLarge)?;
    if atlas.len() != expected {
        return Err(AtlasError::AtlasSizeMismatch {
            expected,
            got: atlas.len(),
        });
    }
    let atlas_sha_matches_map = crate::sha256_hex(atlas) == map.atlas_sha256;
    let mut report_parts = Vec::with_capacity(map.parts.len());
    for map_part in &map.parts {
        let part = manifest
            .part(&map_part.name)
            .ok_or_else(|| AtlasError::PartSetMismatch(map_part.name.clone()))?;
        if part.region != map_part.source_region {
            return Err(AtlasError::PartSetMismatch(format!(
                "source region for {} differs between manifest and map",
                part.name
            )));
        }
        let page = pages
            .iter()
            .find(|loaded| loaded.name == part.name)
            .ok_or_else(|| AtlasError::PartSetMismatch(part.name.clone()))?;
        report_parts.push(compare_part(page.bytes, part, atlas, atlas_width, map_part));
    }
    report_parts.sort_by(|a, b| a.name.cmp(&b.name));
    let all_exact = report_parts.iter().all(|p| p.pixels_mismatched == 0);
    Ok(IdentityReport {
        parts: report_parts,
        all_exact,
        atlas_sha_matches_map,
    })
}

fn compare_part(
    page: &[u8],
    part: &crate::manifest::PagePart,
    atlas: &[u8],
    atlas_width: u32,
    map_part: &crate::regionmap::MapPart,
) -> PartIdentity {
    let region = part.region;
    let mut mismatched: u64 = 0;
    let mut first: Option<(u32, u32)> = None;
    for dy in 0..region.h {
        for dx in 0..region.w {
            let src = sample(
                page,
                part.page_width_px,
                Point {
                    x: region.x + dx,
                    y: region.y + dy,
                },
            );
            let dst = sample(
                atlas,
                atlas_width,
                Point {
                    x: map_part.atlas_rect.x + dx,
                    y: map_part.atlas_rect.y + dy,
                },
            );
            if src != dst {
                mismatched += 1;
                if first.is_none() {
                    first = Some((dx, dy));
                }
            }
        }
    }
    PartIdentity {
        name: part.name.clone(),
        pixels_compared: region.w as u64 * region.h as u64,
        pixels_mismatched: mismatched,
        first_mismatch: first,
    }
}

/// One palette anchor: a named point on a part's page whose RGB
/// must equal a palette hex exactly (the Pell art-gate shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    /// Part the point belongs to.
    pub part: String,
    /// Point in page (canvas) coordinates.
    pub at: Point,
    /// Expected colour, `#RRGGBB`.
    pub want_hex: String,
}

/// Per-anchor outcome through the atlas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorOutcome {
    /// Part name.
    pub part: String,
    /// Anchor point, page coordinates.
    pub at: Point,
    /// Colour found in the atlas, `#RRGGBB`.
    pub got_hex: String,
    /// Expected colour.
    pub want_hex: String,
    /// True when got == want exactly.
    pub exact: bool,
}

/// Re-run palette anchors through the atlas: each anchor's page
/// point is carried through the region map and sampled in the
/// atlas. An anchor whose point falls outside its part's source
/// region is a refusal — silently re-homing it would hide the
/// F3 defect class instead of gating it.
pub fn verify_anchors(
    anchors: &[Anchor],
    atlas: &[u8],
    atlas_width: u32,
    map: &RegionMap,
) -> Result<Vec<AnchorOutcome>, AtlasError> {
    validate_map(map)?;
    let mut outcomes = Vec::with_capacity(anchors.len());
    for anchor in anchors {
        let at = map_point(map, &anchor.part, anchor.at).ok_or_else(|| {
            AtlasError::RegionOutOfBounds(format!(
                "anchor for {} at ({},{}) is outside its source region",
                anchor.part, anchor.at.x, anchor.at.y
            ))
        })?;
        let px = sample(atlas, atlas_width, at);
        let got = format!("#{:02X}{:02X}{:02X}", px[0], px[1], px[2]);
        outcomes.push(AnchorOutcome {
            part: anchor.part.clone(),
            at: anchor.at,
            exact: got == anchor.want_hex,
            got_hex: got,
            want_hex: anchor.want_hex.clone(),
        });
    }
    Ok(outcomes)
}
