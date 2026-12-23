//! Access to the leg-1 asset pack: the bundle's `assets` table
//! gives (path, pack_offset, size) for every packed file; this
//! module slices bytes out of the pack and decodes PNGs on demand
//! with a cache. Asset paths are the game-tree paths of record
//! (`Data/...`); graphic strings inside the corpus are relative to
//! `Data/`, so lookups go through [`data_path`].

use std::collections::HashMap;
use std::rc::Rc;

use image::RgbaImage;
use lanhua_data::GameData;

/// Prefix a corpus graphic string (`CharaChip/x.png`) to its pack
/// path (`Data/CharaChip/x.png`).
pub fn data_path(graphic: &str) -> String {
    if graphic.starts_with("Data/") {
        graphic.to_string()
    } else {
        format!("Data/{graphic}")
    }
}

#[derive(Debug)]
pub struct AssetPack {
    bytes: Vec<u8>,
    index: HashMap<String, (usize, usize)>,
}

impl AssetPack {
    pub fn new(data: &GameData, bytes: Vec<u8>) -> AssetPack {
        let mut index = HashMap::with_capacity(data.assets.len());
        for a in &data.assets {
            index.insert(a.path.clone(), (a.pack_offset as usize, a.size as usize));
        }
        AssetPack { bytes, index }
    }

    pub fn contains(&self, path: &str) -> bool {
        self.index.contains_key(path)
    }

    pub fn bytes(&self, path: &str) -> Option<&[u8]> {
        let &(off, size) = self.index.get(path)?;
        self.bytes.get(off..off + size)
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
}

/// Decoding cache over an [`AssetPack`]. A path that is absent or
/// does not decode is cached as `None` (a missing graphic is a
/// rendering gap, never a crash).
#[derive(Debug)]
pub struct ImageCache {
    pack: Rc<AssetPack>,
    cache: HashMap<String, Option<Rc<RgbaImage>>>,
}

impl ImageCache {
    pub fn new(pack: Rc<AssetPack>) -> ImageCache {
        ImageCache {
            pack,
            cache: HashMap::new(),
        }
    }

    pub fn pack(&self) -> &AssetPack {
        &self.pack
    }

    pub fn get(&mut self, path: &str) -> Option<Rc<RgbaImage>> {
        if let Some(hit) = self.cache.get(path) {
            return hit.clone();
        }
        let decoded = self
            .pack
            .bytes(path)
            .and_then(|b| image::load_from_memory_with_format(b, image::ImageFormat::Png).ok())
            .map(|img| Rc::new(img.to_rgba8()));
        self.cache.insert(path.to_string(), decoded.clone());
        decoded
    }

    pub fn decoded_count(&self) -> usize {
        self.cache.values().filter(|v| v.is_some()).count()
    }
}
