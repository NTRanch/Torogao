//! The canonical corpus model.
//!
//! These types mirror wolfparse's parsed output field-for-field.
//! The converter proves the mirror is lossless on the real corpus
//! (typed model -> JSON value must equal the source JSON value for
//! every one of the 409 files) before any bundle is written, so a
//! field added to wolfparse's output fails the conversion loudly
//! instead of being silently dropped here.
//!
//! Every type also implements [`BundleCodec`]: the same struct is
//! the bundle's in-memory form, so there is exactly one model of
//! the data in the whole pipeline.

use serde::{Deserialize, Serialize};

use crate::codec::{BundleCodec, Reader, Writer};
use crate::error::DataResult;
use crate::lang::LangClass;

/// Struct codec from field lists, in declaration order. The decode
/// side relies on the field types to drive `BundleCodec::decode`.
macro_rules! codec_for {
    ($t:ty { $($field:ident),+ $(,)? }) => {
        impl BundleCodec for $t {
            fn encode(&self, w: &mut Writer) {
                $( self.$field.encode(w); )+
            }
            fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
                Ok(Self { $( $field: BundleCodec::decode(r)? ),+ })
            }
        }
    };
}

// ---------------------------------------------------------------------------
// Project name tables (*.project): type/field/record names, field
// type bytes, choice lists, defaults.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub layout: String,
    pub types: Vec<ProjectType>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectType {
    pub name: String,
    pub field_names: Vec<String>,
    pub data_names: Vec<String>,
    pub description: String,
    pub field_type_list: Vec<i64>,
    pub unknown1: Vec<String>,
    pub string_args: Vec<Vec<String>>,
    pub args: Vec<Vec<i64>>,
    pub defaults: Vec<i64>,
}

codec_for!(ProjectFile { layout, types });
codec_for!(ProjectType {
    name,
    field_names,
    data_names,
    description,
    field_type_list,
    unknown1,
    string_args,
    args,
    defaults
});

// ---------------------------------------------------------------------------
// Databases (*.dat): records of int cells + string cells. The
// per-type `field_info` codes declare which cells exist: 1000+k is
// int storage ordinal k, 2000+k is string storage ordinal k.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Database {
    pub layout: String,
    pub types: Vec<DbType>,
    pub utf8_flag: i64,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DbType {
    pub field_info: Vec<i64>,
    pub note: Option<String>,
    pub records: Vec<DbRecord>,
    /// Null in the basic2006 layout (SysDataBaseBasic).
    pub separator: Option<i64>,
    /// Null in the basic2006 layout (SysDataBaseBasic).
    pub unknown1: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DbRecord {
    pub ints: Vec<i64>,
    pub strings: Vec<String>,
}

codec_for!(Database {
    layout,
    types,
    utf8_flag,
    version
});
codec_for!(DbType {
    field_info,
    note,
    records,
    separator,
    unknown1
});
codec_for!(DbRecord { ints, strings });

// ---------------------------------------------------------------------------
// Commands and common events.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub args: Vec<i64>,
    pub code: i64,
    pub indent: i64,
    pub route: Option<Route>,
    pub strings: Vec<String>,
    pub v35_extra: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub commands: Vec<RouteCmd>,
    pub flags: i64,
    pub unknown: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteCmd {
    pub args: Vec<i64>,
    pub id: i64,
}

codec_for!(Command {
    args,
    code,
    indent,
    route,
    strings,
    v35_extra
});
codec_for!(Route {
    commands,
    flags,
    unknown
});
codec_for!(RouteCmd { args, id });

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommonEvents {
    pub events: Vec<CeEvent>,
    pub terminator: i64,
    pub utf8_flag: i64,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CeEvent {
    pub byte_array: Vec<i64>,
    pub commands: Vec<Command>,
    pub description: String,
    pub fixed_strings: Vec<String>,
    pub id: i64,
    pub int_arrays: Vec<Vec<i64>>,
    pub name: String,
    pub string_after: String,
    pub string_arrays: Vec<Vec<String>>,
    pub strings1: Vec<String>,
    /// (return-value name, self-variable index) — the event's
    /// return declaration (adaptation RECORD, R6).
    pub tail_extra: (String, i64),
    pub unknown11: String,
    pub unknown_a: Vec<i64>,
    pub unknown_b: Vec<i64>,
    pub unknown_c: Vec<i64>,
}

codec_for!(CommonEvents {
    events,
    terminator,
    utf8_flag,
    version
});
codec_for!(CeEvent {
    byte_array,
    commands,
    description,
    fixed_strings,
    id,
    int_arrays,
    name,
    string_after,
    string_arrays,
    strings1,
    tail_extra,
    unknown11,
    unknown_a,
    unknown_b,
    unknown_c
});

// ---------------------------------------------------------------------------
// Maps.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapData {
    pub events: Vec<MapEvent>,
    pub header_flag: i64,
    pub height: i64,
    pub layer_count: i64,
    pub name: String,
    /// Flat tile ids, layer-major, `width * height * layer_count`
    /// entries — or `None` when the source stores no tiles for
    /// this map (the `-1` marker in the `.mps` tile section; 29
    /// of the 395 maps, per wolfparse's format documentation).
    pub tiles: Option<Vec<i64>>,
    pub tileset_id: i64,
    /// Null in 49 of the 395 maps.
    pub unknown_v35: Option<i64>,
    pub utf8_flag: i64,
    pub version: i64,
    pub width: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapEvent {
    pub id: i64,
    pub name: String,
    pub pages: Vec<MapPage>,
    pub x: i64,
    pub y: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapPage {
    pub collision_height: i64,
    pub collision_width: i64,
    pub commands: Vec<Command>,
    /// 37-byte activation-condition block (kind byte + four
    /// condition slots), preserved verbatim.
    pub conditions: Vec<i64>,
    pub features: i64,
    pub flags: i64,
    pub graphic: String,
    pub graphic_direction: i64,
    pub graphic_frame: i64,
    pub graphic_opacity: i64,
    pub graphic_render_mode: i64,
    /// [type, speed, frequency, spare] movement defaults.
    pub movement: Vec<i64>,
    pub page_transfer: Option<i64>,
    /// The page's own move route (bare route-command list).
    pub route: Vec<RouteCmd>,
    pub route_flags: i64,
    pub shadow_graphic_num: i64,
    pub unknown1: i64,
}

codec_for!(MapData {
    events,
    header_flag,
    height,
    layer_count,
    name,
    tiles,
    tileset_id,
    unknown_v35,
    utf8_flag,
    version,
    width
});
codec_for!(MapEvent {
    id,
    name,
    pages,
    x,
    y
});
codec_for!(MapPage {
    collision_height,
    collision_width,
    commands,
    conditions,
    features,
    flags,
    graphic,
    graphic_direction,
    graphic_frame,
    graphic_opacity,
    graphic_render_mode,
    movement,
    page_transfer,
    route,
    route_flags,
    shadow_graphic_num,
    unknown1
});

// ---------------------------------------------------------------------------
// Map tree, open status, tilesets.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapTree {
    pub end_byte: i64,
    pub nodes: Vec<TreeNode>,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    pub id: i64,
    pub parent: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenStatus {
    pub end_byte: i64,
    pub flags: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileSets {
    pub end_byte: i64,
    pub header_byte: i64,
    pub header_unknown: i64,
    pub tilesets: Vec<TileSet>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileSet {
    pub autotile_graphics: Vec<String>,
    pub chip_graphic: String,
    pub name: String,
    pub tile_attributes: Vec<i64>,
    pub tile_settings: Vec<i64>,
}

codec_for!(MapTree {
    end_byte,
    nodes,
    version
});
codec_for!(TreeNode { id, parent });
codec_for!(OpenStatus { end_byte, flags });
codec_for!(TileSets {
    end_byte,
    header_byte,
    header_unknown,
    tilesets
});
codec_for!(TileSet {
    autotile_graphics,
    chip_graphic,
    name,
    tile_attributes,
    tile_settings
});

// ---------------------------------------------------------------------------
// Game.dat (project settings) and Game.wolf (archive key file).
// The two `ByteStats` members are wolfparse's measured
// characterisations of opaque byte regions (GAP-3): the regions
// have no gameplay semantics, and their hashes are the operative
// content, so the summary is what the bundle carries.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ByteStats {
    pub distinct: i64,
    pub entropy_milli: i64,
    pub len: i64,
    pub max: i64,
    pub min: i64,
    pub prefix_hex: String,
    pub sha256: String,
    pub zero_count: i64,
}

codec_for!(ByteStats {
    distinct,
    entropy_milli,
    len,
    max,
    min,
    prefix_hex,
    sha256,
    zero_count
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameConfig {
    pub decrypt_key: Vec<i64>,
    pub default_pc_graphic: String,
    pub end_byte: i64,
    pub file_size_field: i64,
    pub font_name: String,
    pub gauge: String,
    pub int_offset1: i64,
    pub int_offset2: i64,
    pub magic_string: String,
    pub pro_tail: ByteStats,
    pub road: String,
    pub startup_msg: String,
    pub string14: String,
    pub string_count: i64,
    pub sub_fonts: Vec<String>,
    pub title: String,
    pub title_msg: String,
    pub title_plus: String,
    pub unknown1: Vec<i64>,
    pub unknown_size: i64,
    pub word_data: Vec<i64>,
    pub word_size: i64,
}

codec_for!(GameConfig {
    decrypt_key,
    default_pc_graphic,
    end_byte,
    file_size_field,
    font_name,
    gauge,
    int_offset1,
    int_offset2,
    magic_string,
    pro_tail,
    road,
    startup_msg,
    string14,
    string_count,
    sub_fonts,
    title,
    title_msg,
    title_plus,
    unknown1,
    unknown_size,
    word_data,
    word_size
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameWolf {
    pub aes_iv_hex: String,
    pub aes_key_hex: String,
    pub crypt_version: i64,
    pub derived_key_hex: String,
    pub derived_key_len: i64,
    pub file_len: i64,
    pub header_hex: String,
    pub key_len: i64,
    pub pool: ByteStats,
    pub route: String,
    pub sample_base: i64,
    pub seed_bytes_hex: String,
    pub size: i64,
    pub size_key_bytes_hex: String,
    pub size_v1: i64,
    pub size_v2: i64,
    pub size_v3: i64,
    pub size_v4: i64,
    pub stride: i64,
    pub stride_seed: i64,
    pub trailing_byte: i64,
}

codec_for!(GameWolf {
    aes_iv_hex,
    aes_key_hex,
    crypt_version,
    derived_key_hex,
    derived_key_len,
    file_len,
    header_hex,
    key_len,
    pool,
    route,
    sample_base,
    seed_bytes_hex,
    size,
    size_key_bytes_hex,
    size_v1,
    size_v2,
    size_v3,
    size_v4,
    stride,
    stride_seed,
    trailing_byte
});

// ---------------------------------------------------------------------------
// Bundle-level types (not wolfparse shapes): corpus counts, the
// string table, and the asset manifest.
// ---------------------------------------------------------------------------

/// Corpus census recorded in the bundle's META section. The
/// converter measures these; the loader re-measures and compares.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CorpusCounts {
    /// Per-database type counts, in `DB_ORDER`.
    pub db_types: [u64; 4],
    /// Per-database record totals, in `DB_ORDER`.
    pub db_records: [u64; 4],
    pub ce_events: u64,
    pub ce_commands: u64,
    pub maps: u64,
    pub map_events: u64,
    pub map_pages: u64,
    pub map_commands: u64,
    pub tilesets: u64,
    pub tiles: u64,
    pub text_files: u64,
    pub text_jp_blocks: u64,
    pub string_entries: u64,
    pub wolfparse_files: u64,
}

/// The four databases in their fixed bundle order.
pub const DB_ORDER: [&str; 4] = ["DataBase", "CDataBase", "SysDatabase", "SysDataBaseBasic"];

/// One row of the B4 string table: an embedded string, the stable
/// location id it binds to, and its source-language classification
/// with the evidence that produced it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StringEntry {
    /// Stable location id, e.g. `db:DataBase:t3:r128:s1`,
    /// `ce:421:cmd:88:s0`, `map:Map037:ev2:pg1:cmd:15:s0`.
    pub id: String,
    /// Coarse source class: `db`, `proj`, `ce`, `map`, `tset`,
    /// `game`.
    pub source: String,
    pub text: String,
    pub lang: LangClass,
    /// Evidence bitmask (see `crate::lang`): which scripts and
    /// signals were actually observed in `text`.
    pub evidence: u8,
    /// The QA-clean English translation of `text` from the
    /// consolidated B4 table, when one exists. Attached by
    /// `lanhua-convert --translations` at convert time; `None`
    /// in bundles converted without the table, and for texts the
    /// table rule-disposed as pass-through (asset identifiers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub en: Option<String>,
}

impl BundleCodec for StringEntry {
    fn encode(&self, w: &mut Writer) {
        self.id.encode(w);
        self.source.encode(w);
        self.text.encode(w);
        w.u8(self.lang.tag());
        w.u8(self.evidence);
        w.u8(u8::from(self.en.is_some()));
        if let Some(en) = &self.en {
            en.encode(w);
        }
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        Ok(Self {
            id: String::decode(r)?,
            source: String::decode(r)?,
            text: String::decode(r)?,
            lang: LangClass::from_tag(r.u8()?, "string entry lang")?,
            evidence: r.u8()?,
            en: match r.u8()? {
                0 => None,
                1 => Some(String::decode(r)?),
                other => {
                    return Err(crate::error::DataError::InvalidTag {
                        what: "string entry en flag",
                        value: u64::from(other),
                    });
                }
            },
        })
    }
}

/// One packed asset: its path in the extracted tree, its size and
/// SHA-256, and where its bytes live in the asset pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetEntry {
    pub path: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub pack_offset: u64,
}

impl BundleCodec for AssetEntry {
    fn encode(&self, w: &mut Writer) {
        self.path.encode(w);
        w.u64(self.size);
        w.bytes32(&self.sha256);
        w.u64(self.pack_offset);
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        Ok(Self {
            path: String::decode(r)?,
            size: r.u64()?,
            sha256: r.bytes32()?,
            pack_offset: r.u64()?,
        })
    }
}

/// The bundle's META section (JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BundleMeta {
    pub format_version: u32,
    pub title: String,
    /// wolfparse output file name -> SHA-256 hex of the JSON file.
    pub source_hashes: std::collections::BTreeMap<String, String>,
    /// wolfparse output file name -> its `stats` object, verbatim.
    pub source_stats: std::collections::BTreeMap<String, serde_json::Value>,
    /// Cured Text corpus relative path -> SHA-256 hex.
    pub text_hashes: std::collections::BTreeMap<String, String>,
    pub command_dict_sha256: String,
    pub database_dict_sha256: String,
    pub counts: CorpusCounts,
    pub asset_count_packed: u64,
    pub asset_bytes_packed: u64,
}
