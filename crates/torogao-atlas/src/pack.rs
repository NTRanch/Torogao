//! Deterministic shelf packing.
//!
//! Order is total and input-order independent: parts sort by
//! region height descending, then width descending, then name
//! ascending (names are unique — validated). Shelves run left to
//! right at the chosen atlas width; the width is the smallest
//! power of two that covers both the widest padded part and the
//! square root of the total padded area, and the height is the
//! smallest power of two covering the stacked shelves. Same
//! input → same shelves → byte-identical atlas.

use crate::manifest::{PageManifest, PagePart, page_byte_len};
use crate::{AtlasError, GUTTER_PX, Point, Rect, next_pow2_bounded};

/// A packed part's placement: content rect, padded rect, pivots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// Part name.
    pub name: String,
    /// Content rect in the atlas: exactly the part's own pixels.
    pub atlas_rect: Rect,
    /// Content rect plus the [`GUTTER_PX`] gutter on every side.
    pub padded_rect: Rect,
    /// Pivot in atlas coordinates (content origin + pivot offset;
    /// the offset may be negative, the sum may not).
    pub pivot_atlas_x: i64,
    /// Pivot in atlas coordinates, y.
    pub pivot_atlas_y: i64,
}

/// The packer's output: atlas pixels plus placements.
#[derive(Debug, Clone, PartialEq)]
pub struct PackedAtlas {
    /// Atlas width in pixels.
    pub width: u32,
    /// Atlas height in pixels.
    pub height: u32,
    /// Raw RGBA8 atlas pixels, row-major, width*height*4 bytes.
    pub pixels: Vec<u8>,
    /// Placements in packing (sorted) order.
    pub placements: Vec<Placement>,
}

/// A loaded page: the part name it belongs to and its raw bytes.
pub struct LoadedPage<'a> {
    /// Part name (must match a manifest part).
    pub name: &'a str,
    /// Raw RGBA8 page bytes.
    pub bytes: &'a [u8],
}

/// Pack every part in `manifest` from its loaded page.
/// Pure: no I/O, no clock, no hash-map iteration order.
pub fn pack(manifest: &PageManifest, pages: &[LoadedPage]) -> Result<PackedAtlas, AtlasError> {
    manifest.validate()?;
    let mut sorted: Vec<&PagePart> = manifest.parts.iter().collect();
    sorted.sort_by(|a, b| {
        b.region
            .h
            .cmp(&a.region.h)
            .then(b.region.w.cmp(&a.region.w))
            .then(a.name.cmp(&b.name))
    });
    let mut placements = Vec::with_capacity(sorted.len());
    let atlas_width = choose_width(&sorted)?;
    let mut cursor_x: u32 = 0;
    let mut shelf_y: u32 = 0;
    let mut shelf_h: u32 = 0;
    for part in &sorted {
        let padded_w = padded(part.region.w)?;
        let padded_h = padded(part.region.h)?;
        if cursor_x > 0
            && cursor_x
                .checked_add(padded_w)
                .is_none_or(|r| r > atlas_width)
        {
            shelf_y = shelf_y
                .checked_add(shelf_h)
                .ok_or(AtlasError::AtlasTooLarge)?;
            cursor_x = 0;
            shelf_h = 0;
        }
        let content = Rect {
            x: cursor_x
                .checked_add(GUTTER_PX)
                .ok_or(AtlasError::AtlasTooLarge)?,
            y: shelf_y
                .checked_add(GUTTER_PX)
                .ok_or(AtlasError::AtlasTooLarge)?,
            w: part.region.w,
            h: part.region.h,
        };
        placements.push(Placement {
            name: part.name.clone(),
            atlas_rect: content,
            padded_rect: Rect {
                x: cursor_x,
                y: shelf_y,
                w: padded_w,
                h: padded_h,
            },
            pivot_atlas_x: content.x as i64 + pivot_offset(part).0,
            pivot_atlas_y: content.y as i64 + pivot_offset(part).1,
        });
        cursor_x = cursor_x
            .checked_add(padded_w)
            .ok_or(AtlasError::AtlasTooLarge)?;
        shelf_h = shelf_h.max(padded_h);
    }
    let used_h = shelf_y
        .checked_add(shelf_h)
        .ok_or(AtlasError::AtlasTooLarge)?;
    let atlas_height = next_pow2_bounded(used_h)?;
    let mut pixels = vec![0u8; atlas_byte_len(atlas_width, atlas_height)?];
    for (part, placement) in sorted.iter().zip(placements.iter()) {
        let page = page_for(pages, part)?;
        blit_part(&mut pixels, atlas_width, page, part, placement);
    }
    for placement in placements.iter() {
        extrude_gutter(&mut pixels, atlas_width, placement);
    }
    Ok(PackedAtlas {
        width: atlas_width,
        height: atlas_height,
        pixels,
        placements,
    })
}

fn pivot_offset(part: &PagePart) -> (i64, i64) {
    (
        part.pivot.x as i64 - part.region.x as i64,
        part.pivot.y as i64 - part.region.y as i64,
    )
}

fn padded(size: u32) -> Result<u32, AtlasError> {
    size.checked_add(GUTTER_PX * 2)
        .ok_or(AtlasError::AtlasTooLarge)
}

fn atlas_byte_len(width: u32, height: u32) -> Result<usize, AtlasError> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or(AtlasError::AtlasTooLarge)
}

fn choose_width(sorted: &[&PagePart]) -> Result<u32, AtlasError> {
    let mut widest: u32 = 0;
    let mut total_area: u64 = 0;
    for part in sorted {
        widest = widest.max(padded(part.region.w)?);
        total_area = total_area
            .checked_add(padded(part.region.w)? as u64 * padded(part.region.h)? as u64)
            .ok_or(AtlasError::AtlasTooLarge)?;
    }
    let sqrt_ceil = (total_area as f64).sqrt().ceil() as u32;
    next_pow2_bounded(widest.max(sqrt_ceil).max(1))
}

fn page_for<'a>(pages: &[LoadedPage<'a>], part: &PagePart) -> Result<&'a [u8], AtlasError> {
    let page = pages
        .iter()
        .find(|loaded| loaded.name == part.name)
        .ok_or_else(|| AtlasError::PartSetMismatch(format!("no page loaded for {}", part.name)))?;
    let expected = page_byte_len(part)?;
    if page.bytes.len() != expected {
        return Err(AtlasError::PageSizeMismatch {
            part: part.name.clone(),
            expected,
            got: page.bytes.len(),
        });
    }
    Ok(page.bytes)
}

/// Copy one part's source region into its atlas content rect.
fn blit_part(atlas: &mut [u8], atlas_w: u32, page: &[u8], part: &PagePart, place: &Placement) {
    let region = part.region;
    let page_w = part.page_width_px as usize;
    for row in 0..region.h {
        let src = ((region.y + row) as usize * page_w + region.x as usize) * 4;
        let dst = ((place.atlas_rect.y + row) as usize * atlas_w as usize
            + place.atlas_rect.x as usize)
            * 4;
        let len = region.w as usize * 4;
        atlas[dst..dst + len].copy_from_slice(&page[src..src + len]);
    }
}

/// Fill a part's gutter by edge extrusion: every gutter pixel
/// copies the nearest content pixel, so filtering at the edge
/// bleeds the part's own colour inward — never a neighbour's.
fn extrude_gutter(atlas: &mut [u8], atlas_w: u32, place: &Placement) {
    let content = place.atlas_rect;
    let padded = place.padded_rect;
    for y in padded.y..padded.y + padded.h {
        for x in padded.x..padded.x + padded.w {
            if x >= content.x
                && x < content.x + content.w
                && y >= content.y
                && y < content.y + content.h
            {
                continue;
            }
            let near_x = x.clamp(content.x, content.x + content.w - 1);
            let near_y = y.clamp(content.y, content.y + content.h - 1);
            let src = (near_y as usize * atlas_w as usize + near_x as usize) * 4;
            let dst = (y as usize * atlas_w as usize + x as usize) * 4;
            let px = [atlas[src], atlas[src + 1], atlas[src + 2], atlas[src + 3]];
            atlas[dst..dst + 4].copy_from_slice(&px);
        }
    }
}

/// Sample one pixel of a raw RGBA8 image by (x, y).
pub fn sample(pixels: &[u8], width: u32, at: Point) -> [u8; 4] {
    let idx = (at.y as usize * width as usize + at.x as usize) * 4;
    [
        pixels[idx],
        pixels[idx + 1],
        pixels[idx + 2],
        pixels[idx + 3],
    ]
}
