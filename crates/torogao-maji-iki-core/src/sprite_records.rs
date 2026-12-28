//! Sprite records (parity row 7): consumption of the held
//! `fathom-unity-sprite/1` payloads as records, not by name.
//!
//! Measurement (2026-12-27, Lane D, over Bank 1's
//! SPRITE-MANIFEST.json + all 5,544 payloads): the records
//! carry what name-sequencing discards —
//! - `rect` vs `texture_rect`: 371 of 5,544 records differ
//!   (the name path cannot express either; it draws the whole
//!   texture file it resolves);
//! - duplicate names: only 4,036 distinct names over 5,544
//!   records (1,480 names repeat) — a name alone is ambiguous,
//!   the record's `path_id` + texture `path_id` are not;
//! - per-sprite geometry: 129,529 positions / UVs in total
//!   (polygon geometry, not a quad), plus `pixels_to_units`
//!   in {1, 100, 200, 256}.
//!
//! Named non-findings, measured: every pivot is (0.5, 0.5),
//! and every `sprite_atlas` reference is the null pointer
//! (file_id 0, path_id 0), so the records carry no atlas
//! membership and no sorting/draw-order field (draw order
//! lives in the scene renderers, see [`crate::scene_graph`]).
//!
//! The catalog loads the manifest, verifies every payload's
//! SHA-256 against it, and parses each record. Resolution for
//! a still/pose name returns the record (rect, pivot, texture
//! path id, geometry counts) the renderer consumes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::part_rig::{Json, parse_json};
use crate::save::sha256_hex;

fn jf(v: &Json) -> Option<f64> {
    match v {
        Json::Float(f) => Some(*f),
        Json::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn jpair(v: &Json) -> Option<[f64; 2]> {
    let a = v.as_arr()?;
    if a.len() != 2 {
        return None;
    }
    Some([jf(&a[0])?, jf(&a[1])?])
}

fn jquad(v: &Json) -> Option<[f64; 4]> {
    let a = v.as_arr()?;
    if a.len() != 4 {
        return None;
    }
    Some([jf(&a[0])?, jf(&a[1])?, jf(&a[2])?, jf(&a[3])?])
}

/// One `fathom-unity-sprite/1` record.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteRecord {
    pub name: String,
    pub path_id: i64,
    /// Source file the record was extracted from (payload stem).
    pub source: String,
    /// Sprite rect in texture pixels, Unity order [x, y, w, h],
    /// y measured from the texture's bottom edge.
    pub rect: [f64; 4],
    /// The texture rect actually sampled (differs from `rect`
    /// on 371 records).
    pub texture_rect: [f64; 4],
    pub pivot: [f64; 2],
    pub pixels_to_units: f64,
    /// The Texture2D this sprite samples, by path id.
    pub texture_path_id: i64,
    pub vertex_count: usize,
    pub index_count: usize,
}

impl SpriteRecord {
    /// The crop this record prescribes inside a texture of
    /// `tex_w` x `tex_h` pixels, as a top-down pixel rect
    /// [x, y, w, h] (PNG order). Unity rects measure y from
    /// the bottom; the flip is the only conversion. When the
    /// texture rect covers the whole texture this returns the
    /// whole texture — exactly the old name path's draw.
    #[must_use]
    pub fn crop_px(&self, tex_w: u32, tex_h: u32) -> [u32; 4] {
        let [x, y, w, h] = self.texture_rect;
        let top = (tex_h as f64 - (y + h)).round();
        [
            x.round().clamp(0.0, tex_w as f64) as u32,
            top.clamp(0.0, tex_h as f64) as u32,
            w.round().clamp(0.0, tex_w as f64) as u32,
            h.round().clamp(0.0, tex_h as f64) as u32,
        ]
    }

    /// Whether the record's draw equals the old whole-texture
    /// draw for a texture of the given size.
    #[must_use]
    pub fn is_full_texture(&self, tex_w: u32, tex_h: u32) -> bool {
        self.crop_px(tex_w, tex_h) == [0, 0, tex_w, tex_h]
    }
}

/// The full sprite catalog: every record in the manifest,
/// hash-verified at load.
#[derive(Clone, Debug, Default)]
pub struct SpriteCatalog {
    pub records: Vec<SpriteRecord>,
    by_name: BTreeMap<String, Vec<usize>>,
}

impl SpriteCatalog {
    /// Load `<root>/SPRITE-MANIFEST.json` and every payload it
    /// names, verifying each payload's SHA-256. `root` is the
    /// holdings' `sprites-0551` directory.
    pub fn load(root: &Path) -> Result<SpriteCatalog, String> {
        let manifest_text = std::fs::read_to_string(root.join("SPRITE-MANIFEST.json"))
            .map_err(|e| format!("sprite manifest read: {e}"))?;
        let manifest = parse_json(&manifest_text)?;
        let declared = manifest
            .get("sprite_count")
            .and_then(Json::as_int)
            .ok_or_else(|| "sprite manifest: no sprite_count".to_string())?;
        let entries = manifest
            .get("entries")
            .and_then(Json::as_arr)
            .ok_or_else(|| "sprite manifest: no entries".to_string())?;
        let mut catalog = SpriteCatalog::default();
        for entry in entries {
            let file = entry
                .get("file")
                .and_then(Json::as_str)
                .ok_or_else(|| "sprite manifest entry: no file".to_string())?;
            let want_sha = entry
                .get("sha256")
                .and_then(Json::as_str)
                .ok_or_else(|| "sprite manifest entry: no sha256".to_string())?;
            let bytes = std::fs::read(root.join(file))
                .map_err(|e| format!("sprite payload {file}: {e}"))?;
            if sha256_hex(&bytes) != want_sha {
                return Err(format!("sprite payload {file}: sha256 mismatch"));
            }
            let text =
                String::from_utf8(bytes).map_err(|_| format!("sprite payload {file}: not utf8"))?;
            catalog.push(parse_record(&text, file)?);
        }
        if catalog.records.len() as i64 != declared {
            return Err(format!(
                "sprite catalog: loaded {} records, manifest declares {declared}",
                catalog.records.len()
            ));
        }
        Ok(catalog)
    }

    fn push(&mut self, rec: SpriteRecord) {
        let idx = self.records.len();
        self.by_name.entry(rec.name.clone()).or_default().push(idx);
        self.records.push(rec);
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Every record carrying `name` (names repeat: 1,480 of
    /// 5,544 records share a name with another record).
    #[must_use]
    pub fn by_name(&self, name: &str) -> Vec<&SpriteRecord> {
        self.by_name
            .get(name)
            .map(|idxs| idxs.iter().map(|&i| &self.records[i]).collect())
            .unwrap_or_default()
    }

    /// The record for a still/pose name. A unique name resolves
    /// directly; a repeated name resolves only when exactly one
    /// candidate's source payload matches `source_hint` (the
    /// payload the caller already trusts, e.g. sharedassets0) —
    /// otherwise the ambiguity is refused, never guessed.
    #[must_use]
    pub fn resolve(&self, name: &str, source_hint: Option<&str>) -> Option<&SpriteRecord> {
        let candidates = self.by_name(name);
        match candidates.len() {
            0 => None,
            1 => candidates.into_iter().next(),
            _ => {
                let hint = source_hint?;
                let mut hits = candidates.into_iter().filter(|r| r.source.contains(hint));
                let first = hits.next()?;
                if hits.next().is_some() {
                    return None;
                }
                Some(first)
            }
        }
    }
}

/// Parse one `fathom-unity-sprite/1` payload.
pub fn parse_record(text: &str, source: &str) -> Result<SpriteRecord, String> {
    let doc = parse_json(text)?;
    if doc.get("format").and_then(Json::as_str) != Some("fathom-unity-sprite/1") {
        return Err(format!("sprite payload {source}: wrong format tag"));
    }
    let source_file = PathBuf::from(source);
    let payload = source_file
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(SpriteRecord {
        name: doc
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string(),
        path_id: doc
            .get("path_id")
            .and_then(Json::as_int)
            .ok_or_else(|| "sprite: no path_id".to_string())?,
        source: payload,
        rect: doc
            .get("rect")
            .and_then(jquad)
            .ok_or_else(|| "sprite: no rect".to_string())?,
        texture_rect: doc
            .get("texture_rect")
            .and_then(jquad)
            .ok_or_else(|| "sprite: no texture_rect".to_string())?,
        pivot: doc
            .get("pivot")
            .and_then(jpair)
            .ok_or_else(|| "sprite: no pivot".to_string())?,
        pixels_to_units: doc
            .get("pixels_to_units")
            .and_then(jf)
            .ok_or_else(|| "sprite: no pixels_to_units".to_string())?,
        texture_path_id: doc
            .get("texture")
            .and_then(|t| t.get("path_id"))
            .and_then(Json::as_int)
            .ok_or_else(|| "sprite: no texture path_id".to_string())?,
        vertex_count: doc
            .get("positions")
            .and_then(Json::as_arr)
            .map_or(0, <[Json]>::len),
        index_count: doc
            .get("indices")
            .and_then(Json::as_arr)
            .map_or(0, <[Json]>::len),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"format":"fathom-unity-sprite/1","name":"S","path_id":7,
      "rect":[10.0,20.0,30.0,40.0],"texture_rect":[10.0,20.0,30.0,40.0],
      "pivot":[0.5,0.5],"pixels_to_units":100.0,"texture":{"file_id":0,"path_id":716},
      "positions":[[0.0,0.0,0.0],[1.0,0.0,0.0]],"indices":[0,1,0]}"#;

    #[test]
    fn parses_and_crops_with_bottom_up_flip() {
        let rec = parse_record(SAMPLE, "payloads-resources/sprites/x/sprite_7.json").unwrap();
        assert_eq!(rec.texture_path_id, 716);
        assert_eq!(rec.vertex_count, 2);
        // Texture 100x100: rect y=20,h=40 from bottom -> top=40.
        assert_eq!(rec.crop_px(100, 100), [10, 40, 30, 40]);
    }

    #[test]
    fn full_texture_rect_is_the_old_draw() {
        let mut rec = parse_record(SAMPLE, "a/b/c.json").unwrap();
        rec.texture_rect = [0.0, 0.0, 100.0, 100.0];
        assert!(rec.is_full_texture(100, 100));
    }
}
