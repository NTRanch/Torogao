//! The `atlas-region-map/1` output document and its validator.
//!
//! The map is the contract a renderer consumes: part name →
//! atlas content rect + UV transform + pivot. It carries a W-5
//! style hash binding: `map_sha256` is the sha256 of the
//! canonical JSON of the document minus the `hash_binding`
//! object, so a tampered map fails its own binding before any
//! pixel is sampled.
//!
//! The validator is the packer's own refusal surface: a map
//! whose padded rects overlap (the F3 contamination shape in
//! map form), whose parts repeat a name, or whose rects escape
//! the atlas is refused by name, never repaired silently.

use crate::manifest::PageManifest;
use crate::pack::PackedAtlas;
use crate::{AtlasError, GUTTER_PX, Point, Rect, canonical_json, sha256_hex};

/// Format tag every region map carries.
pub const REGION_MAP_FORMAT: &str = "atlas-region-map/1";

/// One part's entry in a parsed region map.
#[derive(Debug, Clone, PartialEq)]
pub struct MapPart {
    /// Part name.
    pub name: String,
    /// Content rect in the atlas.
    pub atlas_rect: Rect,
    /// Content rect plus gutter.
    pub padded_rect: Rect,
    /// Source region on the part's page.
    pub source_region: Rect,
    /// Pivot in atlas coordinates.
    pub pivot_atlas_x: i64,
    /// Pivot in atlas coordinates, y.
    pub pivot_atlas_y: i64,
}

/// A parsed region map.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionMap {
    /// Atlas width in pixels.
    pub atlas_width: u32,
    /// Atlas height in pixels.
    pub atlas_height: u32,
    /// Gutter the map was packed with.
    pub gutter_px: u32,
    /// Atlas pixel sha256 as recorded in the map.
    pub atlas_sha256: String,
    /// Parts, in the map's own order.
    pub parts: Vec<MapPart>,
    /// The raw document, for the hash-binding check.
    pub raw: serde_json::Value,
}

/// Build the canonical region-map document for a packed atlas.
/// `page_sha256` resolves a part name to its page file's sha256;
/// `manifest_sha256` is the page manifest's own file sha256.
pub fn build_map(
    manifest: &PageManifest,
    manifest_sha256: &str,
    packed: &PackedAtlas,
    page_sha256: &dyn Fn(&str) -> String,
) -> serde_json::Value {
    build_map_inner(manifest, manifest_sha256, packed, page_sha256, None)
}

/// Build the region-map document for a spec-driven pack: as
/// [`build_map`], plus a `spec_binding` block
/// (`atlas-spec-binding/1`) binding the map back to the spec
/// it was packed from — the block sits under the map's own
/// hash binding, so it is as tamper-evident as the rest of
/// the map. `manifest_sha256` is the sha256 of the canonical
/// JSON of the spec-derived page manifest.
pub fn build_map_with_spec(
    manifest: &PageManifest,
    manifest_sha256: &str,
    packed: &PackedAtlas,
    page_sha256: &dyn Fn(&str) -> String,
    binding: &crate::spec::SpecBinding,
) -> serde_json::Value {
    build_map_inner(
        manifest,
        manifest_sha256,
        packed,
        page_sha256,
        Some(binding),
    )
}

fn build_map_inner(
    manifest: &PageManifest,
    manifest_sha256: &str,
    packed: &PackedAtlas,
    page_sha256: &dyn Fn(&str) -> String,
    binding: Option<&crate::spec::SpecBinding>,
) -> serde_json::Value {
    let mut parts: Vec<&crate::pack::Placement> = packed.placements.iter().collect();
    parts.sort_by(|a, b| a.name.cmp(&b.name));
    let entries: Vec<serde_json::Value> = parts
        .iter()
        .map(|place| {
            let part = manifest
                .part(&place.name)
                .expect("placement came from the manifest");
            let w = packed.width as f64;
            let h = packed.height as f64;
            let r = place.atlas_rect;
            serde_json::json!({
                "name": place.name,
                "page": part.page,
                "page_sha256": page_sha256(&place.name),
                "source_region": {"x": part.region.x, "y": part.region.y,
                                  "w": part.region.w, "h": part.region.h},
                "pivot_source": {"x": part.pivot.x, "y": part.pivot.y},
                "atlas_rect": {"x": r.x, "y": r.y, "w": r.w, "h": r.h},
                "padded_rect": {"x": place.padded_rect.x, "y": place.padded_rect.y,
                                "w": place.padded_rect.w, "h": place.padded_rect.h},
                "pivot_offset": [place.pivot_atlas_x - r.x as i64,
                                 place.pivot_atlas_y - r.y as i64],
                "pivot_atlas": [place.pivot_atlas_x, place.pivot_atlas_y],
                "uv_rect": [r.x as f64 / w, r.y as f64 / h,
                            (r.x + r.w) as f64 / w, (r.y + r.h) as f64 / h],
                "uv_pivot": [place.pivot_atlas_x as f64 / w,
                             place.pivot_atlas_y as f64 / h],
            })
        })
        .collect();
    let mut doc = serde_json::json!({
        "format": REGION_MAP_FORMAT,
        "gutter_px": GUTTER_PX,
        "gutter_rule": "edge extrusion: every gutter pixel copies the nearest \
                        content pixel of the same part; padded rects never overlap",
        "page_manifest_sha256": manifest_sha256,
        "atlas": {
            "width_px": packed.width,
            "height_px": packed.height,
            "sha256": sha256_hex(&packed.pixels),
        },
        "parts": entries,
    });
    if let Some(binding) = binding {
        doc["spec_binding"] = binding.to_json();
    }
    let map_hash = sha256_hex(canonical_json(&doc).as_bytes());
    doc["hash_binding"] = serde_json::json!({
        "hash_method": "sha256 of canonical JSON (sorted keys, compact separators, \
                        UTF-8) of the document minus hash_binding",
        "map_sha256": map_hash,
    });
    doc
}

/// Parse a region map document and check its hash binding.
pub fn parse_map(bytes: &[u8]) -> Result<RegionMap, AtlasError> {
    let doc: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|err| AtlasError::BadFormat(format!("region map: {err}")))?;
    if doc["format"].as_str() != Some(REGION_MAP_FORMAT) {
        return Err(AtlasError::BadFormat("region map format tag".to_string()));
    }
    let recorded = doc["hash_binding"]["map_sha256"]
        .as_str()
        .ok_or_else(|| AtlasError::BadFormat("map hash_binding missing".to_string()))?
        .to_string();
    let mut stripped = doc.clone();
    if let Some(obj) = stripped.as_object_mut() {
        obj.remove("hash_binding");
    }
    if sha256_hex(canonical_json(&stripped).as_bytes()) != recorded {
        return Err(AtlasError::BadFormat(
            "map hash binding mismatch".to_string(),
        ));
    }
    let parts = doc["parts"]
        .as_array()
        .ok_or_else(|| AtlasError::BadFormat("map parts not an array".to_string()))?
        .iter()
        .map(parse_map_part)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RegionMap {
        atlas_width: u32_field(&doc["atlas"], "width_px")?,
        atlas_height: u32_field(&doc["atlas"], "height_px")?,
        gutter_px: u32_field(&doc, "gutter_px")?,
        atlas_sha256: doc["atlas"]["sha256"].as_str().unwrap_or("").to_string(),
        parts,
        raw: doc,
    })
}

fn u32_field(value: &serde_json::Value, key: &str) -> Result<u32, AtlasError> {
    value[key]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| AtlasError::BadFormat(format!("field {key} missing or out of range")))
}

fn parse_rect(value: &serde_json::Value) -> Result<Rect, AtlasError> {
    Ok(Rect {
        x: u32_field(value, "x")?,
        y: u32_field(value, "y")?,
        w: u32_field(value, "w")?,
        h: u32_field(value, "h")?,
    })
}

fn parse_map_part(value: &serde_json::Value) -> Result<MapPart, AtlasError> {
    let pivot = value["pivot_atlas"]
        .as_array()
        .ok_or_else(|| AtlasError::BadFormat("pivot_atlas not an array".to_string()))?;
    let coord = |idx: usize| -> Result<i64, AtlasError> {
        pivot
            .get(idx)
            .and_then(|n| n.as_i64())
            .ok_or_else(|| AtlasError::BadFormat("pivot_atlas coord".to_string()))
    };
    Ok(MapPart {
        name: value["name"].as_str().unwrap_or("").to_string(),
        atlas_rect: parse_rect(&value["atlas_rect"])?,
        padded_rect: parse_rect(&value["padded_rect"])?,
        source_region: parse_rect(&value["source_region"])?,
        pivot_atlas_x: coord(0)?,
        pivot_atlas_y: coord(1)?,
    })
}

/// Validate a parsed region map on its own terms: unique
/// non-empty names, every rect inside the atlas, padded rect
/// exactly the content rect grown by the gutter, and no two
/// padded rects overlapping. This is the refusal the planted
/// overlapping-map control trips.
pub fn validate_map(map: &RegionMap) -> Result<(), AtlasError> {
    let atlas_rect = Rect {
        x: 0,
        y: 0,
        w: map.atlas_width,
        h: map.atlas_height,
    };
    let mut names = std::collections::BTreeSet::new();
    for part in &map.parts {
        if part.name.is_empty() {
            return Err(AtlasError::EmptyPartName);
        }
        if !names.insert(part.name.clone()) {
            return Err(AtlasError::DuplicatePartName(part.name.clone()));
        }
        if part.atlas_rect.w == 0 || part.atlas_rect.h == 0 {
            return Err(AtlasError::ZeroSizeRegion(part.name.clone()));
        }
        if !atlas_rect.contains_rect(&part.padded_rect)
            || !atlas_rect.contains_rect(&part.atlas_rect)
        {
            return Err(AtlasError::RegionOutOfBounds(part.name.clone()));
        }
        let g = map.gutter_px;
        let expected = Rect {
            x: part
                .atlas_rect
                .x
                .checked_sub(g)
                .ok_or_else(|| AtlasError::RegionOutOfBounds(part.name.clone()))?,
            y: part
                .atlas_rect
                .y
                .checked_sub(g)
                .ok_or_else(|| AtlasError::RegionOutOfBounds(part.name.clone()))?,
            w: part.atlas_rect.w + g * 2,
            h: part.atlas_rect.h + g * 2,
        };
        if expected != part.padded_rect {
            return Err(AtlasError::BadFormat(format!(
                "padded rect is not content rect + gutter for {}",
                part.name
            )));
        }
    }
    for i in 0..map.parts.len() {
        for j in (i + 1)..map.parts.len() {
            if map.parts[i].padded_rect.overlaps(&map.parts[j].padded_rect) {
                return Err(AtlasError::OverlappingRects {
                    a: map.parts[i].name.clone(),
                    b: map.parts[j].name.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Atlas coordinates of a page-space point of one part, through
/// the map: the point's offset inside the source region, applied
/// to the part's atlas content rect.
pub fn map_point(map: &RegionMap, part_name: &str, at: Point) -> Option<Point> {
    let part = map.parts.iter().find(|p| p.name == part_name)?;
    let dx = at.x.checked_sub(part.source_region.x)?;
    let dy = at.y.checked_sub(part.source_region.y)?;
    if dx >= part.source_region.w || dy >= part.source_region.h {
        return None;
    }
    Some(Point {
        x: part.atlas_rect.x + dx,
        y: part.atlas_rect.y + dy,
    })
}
