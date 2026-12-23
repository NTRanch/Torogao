//! The packed bundle container (`lanhua.bundle`).
//!
//! Layout: a fixed header, a section directory, then the section
//! payloads back to back. Every directory entry carries the
//! section's SHA-256; [`read_bundle`] verifies all of them before
//! any payload is decoded, so a corrupt or tampered bundle fails
//! at load, not mid-game.
//!
//! ```text
//! offset 0   magic "LHUA"            4 bytes
//!            format version (u32)    4 bytes
//!            section count (u32)     4 bytes
//!            directory: count x { kind u32, offset u64, len u64, sha256 [32] }
//!            payloads, in directory order
//! ```
//!
//! Determinism: sections are written in the fixed [`SectionKind`]
//! order and there are no timestamps or padding bytes anywhere, so
//! the same corpus always produces the same bundle bytes.

use sha2::{Digest, Sha256};

use crate::codec::{BundleCodec, Reader, Writer};
use crate::error::{DataError, DataResult, validation};
use crate::model::*;
use crate::text::TextFile;

/// The bundle format version this build writes and reads.
/// v2: string entries carry an optional English translation
/// (`StringEntry::en`); v1 bundles are rejected, not misread.
pub const FORMAT_VERSION: u32 = 2;

const MAGIC: &[u8; 4] = b"LHUA";
const HEADER_LEN: usize = 4 + 4 + 4;
const DIR_ENTRY_LEN: usize = 4 + 8 + 8 + 32;

/// Bundle sections, in write order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SectionKind {
    Meta = 1,
    Dict = 2,
    Projects = 3,
    Databases = 4,
    CommonEvents = 5,
    Maps = 6,
    MapTree = 7,
    TileSets = 8,
    Game = 9,
    Text = 10,
    Strings = 11,
    Assets = 12,
}

impl SectionKind {
    pub fn name(self) -> &'static str {
        match self {
            SectionKind::Meta => "meta",
            SectionKind::Dict => "dict",
            SectionKind::Projects => "projects",
            SectionKind::Databases => "databases",
            SectionKind::CommonEvents => "common_events",
            SectionKind::Maps => "maps",
            SectionKind::MapTree => "map_tree",
            SectionKind::TileSets => "tilesets",
            SectionKind::Game => "game",
            SectionKind::Text => "text",
            SectionKind::Strings => "strings",
            SectionKind::Assets => "assets",
        }
    }

    fn from_tag(v: u32) -> DataResult<Self> {
        match v {
            1 => Ok(SectionKind::Meta),
            2 => Ok(SectionKind::Dict),
            3 => Ok(SectionKind::Projects),
            4 => Ok(SectionKind::Databases),
            5 => Ok(SectionKind::CommonEvents),
            6 => Ok(SectionKind::Maps),
            7 => Ok(SectionKind::MapTree),
            8 => Ok(SectionKind::TileSets),
            9 => Ok(SectionKind::Game),
            10 => Ok(SectionKind::Text),
            11 => Ok(SectionKind::Strings),
            12 => Ok(SectionKind::Assets),
            other => Err(DataError::InvalidTag {
                what: "section kind",
                value: u64::from(other),
            }),
        }
    }

    const ALL: [SectionKind; 12] = [
        SectionKind::Meta,
        SectionKind::Dict,
        SectionKind::Projects,
        SectionKind::Databases,
        SectionKind::CommonEvents,
        SectionKind::Maps,
        SectionKind::MapTree,
        SectionKind::TileSets,
        SectionKind::Game,
        SectionKind::Text,
        SectionKind::Strings,
        SectionKind::Assets,
    ];
}

/// Serialise sections (payloads already encoded) into bundle
/// bytes. Sections may be supplied in any order; they are written
/// in the canonical order.
pub fn write_bundle(sections: &[(SectionKind, Vec<u8>)]) -> DataResult<Vec<u8>> {
    let mut ordered: Vec<&(SectionKind, Vec<u8>)> = sections.iter().collect();
    ordered.sort_by_key(|(k, _)| *k);
    for pair in ordered.windows(2) {
        if pair[0].0 == pair[1].0 {
            return Err(DataError::DuplicateSection {
                section: pair[0].0.name(),
            });
        }
    }
    if ordered.len() > crate::codec::MAX_SECTIONS as usize {
        return Err(DataError::TooLarge {
            what: "bundle sections",
            value: ordered.len() as u64,
            max: crate::codec::MAX_SECTIONS,
        });
    }
    let dir_len = ordered.len() * DIR_ENTRY_LEN;
    let mut offset = (HEADER_LEN + dir_len) as u64;
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&(ordered.len() as u32).to_le_bytes());
    for (kind, payload) in &ordered {
        out.extend_from_slice(&(*kind as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        out.extend_from_slice(&Sha256::digest(payload));
        offset += payload.len() as u64;
    }
    for (_, payload) in &ordered {
        out.extend_from_slice(payload);
    }
    Ok(out)
}

/// A read bundle: the verified section payloads.
pub struct RawBundle {
    sections: Vec<(SectionKind, Vec<u8>)>,
}

impl RawBundle {
    /// The payload of one section, or a named error.
    pub fn section(&self, kind: SectionKind) -> DataResult<&[u8]> {
        match self.sections.iter().find(|(k, _)| *k == kind) {
            Some((_, payload)) => Ok(payload),
            None => Err(DataError::MissingSection {
                section: kind.name(),
            }),
        }
    }

    /// Decode one section as a `BundleCodec` value, requiring
    /// exact consumption.
    pub fn decode<T: BundleCodec>(&self, kind: SectionKind) -> DataResult<T> {
        let payload = self.section(kind)?;
        let mut r = Reader::new(payload, kind.name());
        let v = T::decode(&mut r)?;
        r.finish()?;
        Ok(v)
    }
}

/// Read and fully verify a bundle: header, directory bounds, and
/// every section's SHA-256.
pub fn read_bundle(bytes: &[u8]) -> DataResult<RawBundle> {
    if bytes.len() < HEADER_LEN || &bytes[0..4] != MAGIC {
        return Err(DataError::BadMagic);
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != FORMAT_VERSION {
        return Err(DataError::UnsupportedVersion { version });
    }
    let count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if count > crate::codec::MAX_SECTIONS as usize {
        return Err(DataError::TooLarge {
            what: "bundle sections",
            value: count as u64,
            max: crate::codec::MAX_SECTIONS,
        });
    }
    let dir_end = HEADER_LEN + count * DIR_ENTRY_LEN;
    if bytes.len() < dir_end {
        return Err(DataError::UnexpectedEof {
            what: "bundle directory",
            needed: dir_end,
            remaining: bytes.len(),
        });
    }
    let mut sections: Vec<(SectionKind, Vec<u8>)> = Vec::with_capacity(count);
    for i in 0..count {
        let at = HEADER_LEN + i * DIR_ENTRY_LEN;
        let kind = SectionKind::from_tag(u32::from_le_bytes([
            bytes[at],
            bytes[at + 1],
            bytes[at + 2],
            bytes[at + 3],
        ]))?;
        let offset = u64::from_le_bytes([
            bytes[at + 4],
            bytes[at + 5],
            bytes[at + 6],
            bytes[at + 7],
            bytes[at + 8],
            bytes[at + 9],
            bytes[at + 10],
            bytes[at + 11],
        ]);
        let len = u64::from_le_bytes([
            bytes[at + 12],
            bytes[at + 13],
            bytes[at + 14],
            bytes[at + 15],
            bytes[at + 16],
            bytes[at + 17],
            bytes[at + 18],
            bytes[at + 19],
        ]);
        let mut want = [0u8; 32];
        want.copy_from_slice(&bytes[at + 20..at + 52]);
        let start = match usize::try_from(offset) {
            Ok(v) if v >= dir_end => v,
            _ => {
                return Err(DataError::SectionOutOfBounds {
                    section: kind.name(),
                });
            }
        };
        let end = match usize::try_from(len) {
            Ok(l) => match start.checked_add(l) {
                Some(e) if e <= bytes.len() => e,
                _ => {
                    return Err(DataError::SectionOutOfBounds {
                        section: kind.name(),
                    });
                }
            },
            Err(_) => {
                return Err(DataError::SectionOutOfBounds {
                    section: kind.name(),
                });
            }
        };
        let payload = &bytes[start..end];
        if Sha256::digest(payload).as_slice() != want.as_slice() {
            return Err(DataError::SectionHashMismatch {
                section: kind.name(),
            });
        }
        if sections.iter().any(|(k, _)| *k == kind) {
            return Err(DataError::DuplicateSection {
                section: kind.name(),
            });
        }
        sections.push((kind, payload.to_vec()));
    }
    for kind in SectionKind::ALL {
        if !sections.iter().any(|(k, _)| *k == kind) {
            return Err(DataError::MissingSection {
                section: kind.name(),
            });
        }
    }
    Ok(RawBundle { sections })
}

/// The DICT section's payload shape: the two dictionary documents,
/// canonicalised (key-sorted) JSON.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DictSection {
    pub command: serde_json::Value,
    pub database: serde_json::Value,
}

/// The GAME section's payload shape.
#[derive(Debug, Clone, PartialEq)]
pub struct GameSection {
    pub config: GameConfig,
    pub wolf: GameWolf,
}

impl BundleCodec for GameSection {
    fn encode(&self, w: &mut Writer) {
        self.config.encode(w);
        self.wolf.encode(w);
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        Ok(Self {
            config: GameConfig::decode(r)?,
            wolf: GameWolf::decode(r)?,
        })
    }
}

/// The MAP_TREE section's payload shape.
#[derive(Debug, Clone, PartialEq)]
pub struct MapTreeSection {
    pub tree: MapTree,
    pub open_status: OpenStatus,
}

impl BundleCodec for MapTreeSection {
    fn encode(&self, w: &mut Writer) {
        self.tree.encode(w);
        self.open_status.encode(w);
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        Ok(Self {
            tree: MapTree::decode(r)?,
            open_status: OpenStatus::decode(r)?,
        })
    }
}

/// The whole game, decoded from a bundle.
#[derive(Debug, Clone, PartialEq)]
pub struct GameData {
    pub meta: BundleMeta,
    pub dict: DictSection,
    /// Project name tables in `DB_ORDER`.
    pub projects: Vec<ProjectFile>,
    /// Databases in `DB_ORDER`.
    pub databases: Vec<Database>,
    pub common_events: CommonEvents,
    pub maps: Vec<MapData>,
    pub map_tree: MapTreeSection,
    pub tilesets: TileSets,
    pub game: GameSection,
    pub text_files: Vec<TextFile>,
    pub strings: Vec<StringEntry>,
    pub assets: Vec<AssetEntry>,
}

impl GameData {
    /// Encode and write the bundle bytes for this game.
    pub fn to_bundle(&self) -> DataResult<Vec<u8>> {
        fn enc<T: BundleCodec>(v: &T) -> DataResult<Vec<u8>> {
            let mut w = Writer::new();
            v.encode(&mut w);
            w.finish()
        }
        let meta_json = serde_json::to_vec(&self.meta)?;
        let dict_json = serde_json::to_vec(&self.dict)?;
        write_bundle(&[
            (SectionKind::Meta, meta_json),
            (SectionKind::Dict, dict_json),
            (SectionKind::Projects, enc(&self.projects)?),
            (SectionKind::Databases, enc(&self.databases)?),
            (SectionKind::CommonEvents, enc(&self.common_events)?),
            (SectionKind::Maps, enc(&self.maps)?),
            (SectionKind::MapTree, enc(&self.map_tree)?),
            (SectionKind::TileSets, enc(&self.tilesets)?),
            (SectionKind::Game, enc(&self.game)?),
            (SectionKind::Text, enc(&self.text_files)?),
            (SectionKind::Strings, enc(&self.strings)?),
            (SectionKind::Assets, enc(&self.assets)?),
        ])
    }

    /// Load and verify a bundle, decoding every section.
    pub fn from_bundle(bytes: &[u8]) -> DataResult<GameData> {
        let raw = read_bundle(bytes)?;
        let meta: BundleMeta = serde_json::from_slice(raw.section(SectionKind::Meta)?)?;
        if meta.format_version != FORMAT_VERSION {
            return Err(validation(format!(
                "meta format_version {} != bundle format {FORMAT_VERSION}",
                meta.format_version
            )));
        }
        let dict: DictSection = serde_json::from_slice(raw.section(SectionKind::Dict)?)?;
        Ok(GameData {
            meta,
            dict,
            projects: raw.decode(SectionKind::Projects)?,
            databases: raw.decode(SectionKind::Databases)?,
            common_events: raw.decode(SectionKind::CommonEvents)?,
            maps: raw.decode(SectionKind::Maps)?,
            map_tree: raw.decode(SectionKind::MapTree)?,
            tilesets: raw.decode(SectionKind::TileSets)?,
            game: raw.decode(SectionKind::Game)?,
            text_files: raw.decode(SectionKind::Text)?,
            strings: raw.decode(SectionKind::Strings)?,
            assets: raw.decode(SectionKind::Assets)?,
        })
    }

    /// Re-measure the corpus census from the decoded data.
    pub fn measure_counts(&self) -> CorpusCounts {
        let mut c = CorpusCounts {
            wolfparse_files: self.meta.counts.wolfparse_files,
            ..CorpusCounts::default()
        };
        for (i, db) in self.databases.iter().enumerate().take(4) {
            c.db_types[i] = db.types.len() as u64;
            c.db_records[i] = db.types.iter().map(|t| t.records.len() as u64).sum();
        }
        c.ce_events = self.common_events.events.len() as u64;
        c.ce_commands = self
            .common_events
            .events
            .iter()
            .map(|e| e.commands.len() as u64)
            .sum();
        c.maps = self.maps.len() as u64;
        c.map_events = self.maps.iter().map(|m| m.events.len() as u64).sum();
        c.map_pages = self
            .maps
            .iter()
            .flat_map(|m| &m.events)
            .map(|e| e.pages.len() as u64)
            .sum();
        c.map_commands = self
            .maps
            .iter()
            .flat_map(|m| &m.events)
            .flat_map(|e| &e.pages)
            .map(|p| p.commands.len() as u64)
            .sum();
        c.tilesets = self.tilesets.tilesets.len() as u64;
        c.tiles = self
            .tilesets
            .tilesets
            .iter()
            .map(|t| t.tile_settings.len() as u64)
            .sum();
        c.text_files = self.text_files.len() as u64;
        c.text_jp_blocks = self
            .text_files
            .iter()
            .flat_map(|f| &f.blocks)
            .filter(|b| b.lang.as_deref() == Some("JP"))
            .count() as u64;
        c.string_entries = self.strings.len() as u64;
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_game() -> GameData {
        GameData {
            meta: BundleMeta {
                format_version: FORMAT_VERSION,
                title: "lanhua-xuanlan".to_string(),
                source_hashes: Default::default(),
                source_stats: Default::default(),
                text_hashes: Default::default(),
                command_dict_sha256: "00".to_string(),
                database_dict_sha256: "11".to_string(),
                counts: CorpusCounts::default(),
                asset_count_packed: 0,
                asset_bytes_packed: 0,
            },
            dict: DictSection {
                command: serde_json::json!({}),
                database: serde_json::json!({}),
            },
            projects: vec![],
            databases: vec![],
            common_events: CommonEvents {
                events: vec![],
                terminator: 0,
                utf8_flag: 0,
                version: 0,
            },
            maps: vec![],
            map_tree: MapTreeSection {
                tree: MapTree {
                    end_byte: 0,
                    nodes: vec![],
                    version: 0,
                },
                open_status: OpenStatus {
                    end_byte: 0,
                    flags: vec![],
                },
            },
            tilesets: TileSets {
                end_byte: 0,
                header_byte: 0,
                header_unknown: 0,
                tilesets: vec![],
            },
            game: GameSection {
                config: GameConfig {
                    decrypt_key: vec![],
                    default_pc_graphic: String::new(),
                    end_byte: 0,
                    file_size_field: 0,
                    font_name: String::new(),
                    gauge: String::new(),
                    int_offset1: 0,
                    int_offset2: 0,
                    magic_string: String::new(),
                    pro_tail: ByteStats {
                        distinct: 0,
                        entropy_milli: 0,
                        len: 0,
                        max: 0,
                        min: 0,
                        prefix_hex: String::new(),
                        sha256: String::new(),
                        zero_count: 0,
                    },
                    road: String::new(),
                    startup_msg: String::new(),
                    string14: String::new(),
                    string_count: 0,
                    sub_fonts: vec![],
                    title: String::new(),
                    title_msg: String::new(),
                    title_plus: String::new(),
                    unknown1: vec![],
                    unknown_size: 0,
                    word_data: vec![],
                    word_size: 0,
                },
                wolf: GameWolf {
                    aes_iv_hex: String::new(),
                    aes_key_hex: String::new(),
                    crypt_version: 0,
                    derived_key_hex: String::new(),
                    derived_key_len: 0,
                    file_len: 0,
                    header_hex: String::new(),
                    key_len: 0,
                    pool: ByteStats {
                        distinct: 0,
                        entropy_milli: 0,
                        len: 0,
                        max: 0,
                        min: 0,
                        prefix_hex: String::new(),
                        sha256: String::new(),
                        zero_count: 0,
                    },
                    route: String::new(),
                    sample_base: 0,
                    seed_bytes_hex: String::new(),
                    size: 0,
                    size_key_bytes_hex: String::new(),
                    size_v1: 0,
                    size_v2: 0,
                    size_v3: 0,
                    size_v4: 0,
                    stride: 0,
                    stride_seed: 0,
                    trailing_byte: 0,
                },
            },
            text_files: vec![],
            strings: vec![],
            assets: vec![],
        }
    }

    #[test]
    fn bundle_roundtrip() {
        let g = tiny_game();
        let bytes = g.to_bundle().unwrap();
        let back = GameData::from_bundle(&bytes).unwrap();
        assert_eq!(g, back);
        // Encoding is deterministic: same game, same bytes.
        assert_eq!(bytes, g.to_bundle().unwrap());
    }

    #[test]
    fn flipped_payload_byte_fails_the_hash_check() {
        let g = tiny_game();
        let mut bytes = g.to_bundle().unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        assert!(matches!(
            GameData::from_bundle(&bytes),
            Err(DataError::SectionHashMismatch { .. })
        ));
    }

    #[test]
    fn truncated_bundle_is_an_error_not_a_panic() {
        let g = tiny_game();
        let bytes = g.to_bundle().unwrap();
        assert!(GameData::from_bundle(&bytes[..bytes.len() / 2]).is_err());
        assert!(GameData::from_bundle(&[]).is_err());
        assert!(GameData::from_bundle(b"XXXX").is_err());
    }
}
