//! The moc3 version-5 reader: torogao's own implementation
//! of the estate's recovered format map (the same section
//! layout and count identities fathom's census reader
//! verifies). Geometry publishes only when every count
//! identity reconciles — a file whose geometry sections do
//! not reconcile is refused, never partially published.
//!
//! Binding key values are read from offset-table entry 77
//! (f32), indexed by entry 75 (per-binding key begins,
//! cumulative over entry 76's key counts) — this crate's own
//! recovery extension, verified arithmetically against
//! atomholly (see the design note). Files written before keys
//! were emitted into the binary (fathom's C2 writer leaves
//! entries 75/77 at EOF) parse with `keys: None` on every
//! binding; the evaluator reports those bindings and the
//! caller may supply keys from the authoring spec.
//!
//! Deformer keyform data and the shipped keyform-binding
//! layer are recovered under fathom's G-T5/deformer
//! identification (fathom `4698181e` + `020c0ad0`), the spec
//! of record: warp keyform grids pack the head of the
//! keyform-position array (entry 71) in warp-ordinal order,
//! each window named by entry 60 and zero-padded to a
//! multiple of 16 floats, with entry 59 the per-record
//! opacity scalar; rotation keyforms are the parallel f32
//! arrays at entries 61–67 (61 opacity, 62 angle in
//! degrees, 63/64 origin, 65 scale — 1/pixelsPerUnit for a
//! root deformer, 1.0 nested — 66/67 zero). The keyform-
//! binding layer is entries 72 (parameter-binding indices),
//! 73/74 (per-binding begins/counts partitioning entry 72),
//! with objects referencing bindings at entry 34 (meshes)
//! and entry 12 (deformers, unified; cross-checked against
//! entries 19/25 via the specific indices at entry 18).
//! Note the dual reading of entries 72/73: `parse_bindings`
//! reads them under the estate writer's convention (target /
//! keyform begin per parameter binding, the form this
//! crate's own writer emits, with count fields 11/12 left
//! zero); the deformer layer reads them under the shipped
//! layout, which exists only when fields 11/12 are non-zero.
//! The layer parses whole or not at all — any failed
//! identity leaves `Moc3::deformer_data` empty and the
//! deformers census-only, exactly as fathom's reader
//! declines the section. The new-generation entry-60
//! records and entry-70 slots past the identified regions
//! are bounded and counted, never interpreted.
//!
//! The glue layer (entries 90/94–100) is this crate's own
//! recovery, identified against the commercial runtime in
//! the B3 mechanism programme (leg 1): entry 90 holds the
//! glue IDs; entries 94/95 hold, per glue, the follower
//! and target drawable indices; entries 96/97 partition
//! entry 99's (follower vertex, target vertex) u16 pairs
//! by per-glue begins/counts in u16 units; entry 98 holds
//! one f32 weight pair per pair — (target weight, own
//! weight), summing to 1 — and entry 100 one f32 intensity
//! per glue. Count fields 20/21/22 carry the glue count,
//! the pair-pool u16 total, and the glue keyform total;
//! the verified layout has exactly one keyform per glue
//! (field 22 == field 20). The layer parses whole or not
//! at all, under the same discipline as the deformer
//! layer: any failed identity leaves `Moc3::glues` empty.
//! Glue-region entries 88/89 and 91–93 are not
//! interpreted.

use crate::error::{Live2dError, Result};

// Offset-table entry indices — the recovered version-5 map.
const COUNT_INFO_ENTRY: usize = 0;
const CANVAS_INFO_ENTRY: usize = 1;
const PART_IDS_ENTRY: usize = 3;
const PART_PARENT_INDICES_ENTRY: usize = 9;
const DEFORMER_IDS_ENTRY: usize = 11;
const DEFORMER_KEYFORM_BINDING_ENTRY: usize = 12;
const DEFORMER_PARENT_PART_ENTRY: usize = 15;
const DEFORMER_PARENT_DEFORMER_ENTRY: usize = 16;
const DEFORMER_TYPES_ENTRY: usize = 17;
const DEFORMER_SPECIFIC_INDICES_ENTRY: usize = 18;
const WARP_KEYFORM_BINDING_ENTRY: usize = 19;
const WARP_KEYFORM_BEGINS_ENTRY: usize = 20;
const WARP_KEYFORM_COUNTS_ENTRY: usize = 21;
const WARP_ROWS_ENTRY: usize = 23;
const WARP_COLS_ENTRY: usize = 24;
const ROTATION_KEYFORM_BINDING_ENTRY: usize = 25;
const ROTATION_KEYFORM_BEGINS_ENTRY: usize = 26;
const ROTATION_KEYFORM_COUNTS_ENTRY: usize = 27;
const ROTATION_BASE_ANGLES_ENTRY: usize = 28;
const DRAWABLE_IDS_ENTRY: usize = 33;
const MESH_KEYFORM_BINDING_ENTRY: usize = 34;
const MESH_KEYFORM_BEGINS_ENTRY: usize = 35;
const MESH_KEYFORM_COUNTS_ENTRY: usize = 36;
const MESH_PARENT_PART_INDICES_ENTRY: usize = 39;
const MESH_PARENT_DEFORMER_INDICES_ENTRY: usize = 40;
const MESH_TEXTURE_NUMBERS_ENTRY: usize = 41;
const DRAWABLE_FLAGS_ENTRY: usize = 42;
const MESH_VERTEX_COUNTS_ENTRY: usize = 43;
const MESH_UV_BEGIN_INDICES_ENTRY: usize = 44;
const MESH_POSITION_INDEX_BEGIN_INDICES_ENTRY: usize = 45;
const MESH_POSITION_INDEX_COUNTS_ENTRY: usize = 46;
const MESH_MASK_BEGIN_INDICES_ENTRY: usize = 47;
const MESH_MASK_COUNTS_ENTRY: usize = 48;
const PARAMETER_IDS_ENTRY: usize = 50;
const PARAMETER_MAXIMA_ENTRY: usize = 51;
const PARAMETER_MINIMA_ENTRY: usize = 52;
const PARAMETER_DEFAULTS_ENTRY: usize = 53;
const PARAM_BINDING_BEGINS_ENTRY: usize = 56;
const PARAM_BINDING_COUNTS_ENTRY: usize = 57;
const DEFORMER_KEYFORM_SCALARS_ENTRY: usize = 59;
const DEFORMER_KEYFORM_POSITION_BEGINS_ENTRY: usize = 60;
const ROTATION_KEYFORM_OPACITY_ENTRY: usize = 61;
const ROTATION_KEYFORM_ANGLES_ENTRY: usize = 62;
const ROTATION_KEYFORM_ORIGIN_X_ENTRY: usize = 63;
const ROTATION_KEYFORM_ORIGIN_Y_ENTRY: usize = 64;
const ROTATION_KEYFORM_SCALE_ENTRY: usize = 65;
const ROTATION_KEYFORM_FIELD_66_ENTRY: usize = 66;
const ROTATION_KEYFORM_FIELD_67_ENTRY: usize = 67;
const MESH_KEYFORM_OPACITIES_ENTRY: usize = 68;
const MESH_KEYFORM_DRAW_ORDERS_ENTRY: usize = 69;
const MESH_KEYFORM_POSITION_BEGINS_ENTRY: usize = 70;
const KEYFORM_POSITIONS_ENTRY: usize = 71;
const BINDING_TARGET_INDICES_ENTRY: usize = 72;
const BINDING_KEYFORM_BEGINS_ENTRY: usize = 73;
const KEYFORM_BINDING_COUNTS_ENTRY: usize = 74;
const BINDING_KEY_BEGINS_ENTRY: usize = 75;
const BINDING_KEY_COUNTS_ENTRY: usize = 76;
const BINDING_KEYS_ENTRY: usize = 77;
const UVS_ENTRY: usize = 78;
const POSITION_INDICES_ENTRY: usize = 79;
const DRAWABLE_MASKS_ENTRY: usize = 80;
const DRAW_ORDER_GROUP_OBJECT_BEGINS_ENTRY: usize = 81;
const DRAW_ORDER_GROUP_OBJECT_COUNTS_ENTRY: usize = 82;
const DRAW_ORDER_GROUP_MAXIMUMS_ENTRY: usize = 84;
const DRAW_ORDER_GROUP_MINIMUMS_ENTRY: usize = 85;
const DRAW_ORDER_OBJECT_TYPES_ENTRY: usize = 86;
const DRAW_ORDER_OBJECT_INDICES_ENTRY: usize = 87;
const GLUE_IDS_ENTRY: usize = 90;
const GLUE_DRAWABLE_A_ENTRY: usize = 94;
const GLUE_DRAWABLE_B_ENTRY: usize = 95;
const GLUE_PAIR_BEGINS_ENTRY: usize = 96;
const GLUE_PAIR_COUNTS_ENTRY: usize = 97;
const GLUE_PAIR_WEIGHTS_ENTRY: usize = 98;
const GLUE_PAIR_INDICES_ENTRY: usize = 99;
const GLUE_INTENSITIES_ENTRY: usize = 100;

/// The highest entry index this reader consumes; a file whose
/// offset table is shorter does not carry the verified layout.
const MAX_ENTRY: usize = DRAW_ORDER_OBJECT_INDICES_ENTRY;

const ID_SLOT_BYTES: usize = 64;
const PARTS_MAX: usize = 100_000;
const PARAMETERS_MAX: usize = 100_000;
const DRAWABLES_MAX: usize = 100_000;
const DEFORMERS_MAX: usize = 100_000;
const ART_MESH_KEYFORMS_MAX: usize = 1_000_000;
const KEYFORM_POSITIONS_MAX: usize = 33_554_432;
const UV_VALUES_MAX: usize = 33_554_432;
const POSITION_INDICES_MAX: usize = 33_554_432;
const DRAWABLE_MASKS_MAX: usize = 33_554_432;
const DRAW_ORDER_GROUPS_MAX: usize = 100_000;
const DRAW_ORDER_GROUP_OBJECTS_MAX: usize = 1_000_000;
const BINDINGS_MAX: usize = 1_000_000;
const GLUES_MAX: usize = 100_000;
const GLUE_PAIRS_MAX: usize = 1_000_000;

/// The moc3 canvas: pixels per unit, origin, and pixel
/// dimensions (the shipped convention carries the origin at
/// the canvas centre).
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasInfo {
    pub pixels_per_unit: f32,
    pub origin_x: f32,
    pub origin_y: f32,
    pub width: f32,
    pub height: f32,
}

/// One part of the rig hierarchy.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub id: String,
    pub parent: i32,
}

/// One parameter with its range and default.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub id: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

/// One deformer of the deformer table. Its keyform data,
/// when the file's deformer sections reconcile, lives in
/// `Moc3::deformer_data`.
#[derive(Debug, Clone, PartialEq)]
pub struct Deformer {
    pub id: String,
    /// 0 = warp, 1 = rotation (the format's own numbering).
    pub kind: i32,
    pub parent_part: i32,
    pub parent_deformer: i32,
    /// Warp grid rows (warp deformers only).
    pub grid_rows: Option<i32>,
    /// Warp grid columns (warp deformers only).
    pub grid_cols: Option<i32>,
    /// Keyform count (per the deformer class's own table).
    pub keyform_count: i32,
    /// Rotation base angle (rotation deformers only).
    pub base_angle: Option<f32>,
}

/// One keyform of a drawable.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyform {
    /// Vertex positions, one (x, y) pair per vertex.
    pub positions: Vec<f32>,
    pub opacity: f32,
    pub draw_order: f32,
}

/// One art-mesh drawable with its full geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawable {
    pub id: String,
    pub part: i32,
    pub parent_deformer: i32,
    pub texture: i32,
    pub flags: u8,
    /// UV pairs, one per vertex.
    pub uvs: Vec<f32>,
    /// Triangle-list indices into this drawable's vertices.
    pub indices: Vec<i16>,
    /// Mask source drawable indices (-1 = the no-mask
    /// sentinel).
    pub masks: Vec<i32>,
    /// This drawable's begin in the global keyform array.
    pub keyform_begin: usize,
    pub keyforms: Vec<Keyform>,
}

impl Drawable {
    pub fn vertex_count(&self) -> usize {
        self.uvs.len() / 2
    }

    /// True when the drawable carries at least one real mask
    /// (an entry naming another drawable).
    pub fn has_real_mask(&self) -> bool {
        self.masks.iter().any(|mask| *mask >= 0)
    }
}

/// One parameter binding as the format records it. `target`
/// and `keyform_begin` are the format's own values; under the
/// estate convention the target is the drawable index and
/// the keyform begin is that drawable's keyform begin.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    /// Parameter index (from the per-parameter ranges).
    pub parameter: usize,
    pub target: i32,
    pub keyform_begin: i32,
    pub key_count: usize,
    /// The parameter values at the keys, when the file
    /// carries them (entry 77) or a caller supplied them
    /// from the authoring spec.
    pub keys: Option<Vec<f32>>,
}

/// One draw-order group.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawOrderGroup {
    pub min: i32,
    pub max: i32,
    /// (kind, index) — kind 0 = drawable, 1 = part.
    pub objects: Vec<(i32, i32)>,
}

/// One warp deformer keyform: the grid point positions
/// ((rows+1) × (cols+1) (x, y) pairs, row-major) and the
/// keyform opacity scalar (entry 59).
#[derive(Debug, Clone, PartialEq)]
pub struct WarpKeyform {
    pub grid: Vec<f32>,
    pub opacity: f32,
}

/// One rotation deformer keyform (entries 61–65; entries
/// 66/67 are zero on every specimen and are validated, not
/// carried).
#[derive(Debug, Clone, PartialEq)]
pub struct RotationKeyform {
    /// Keyform angle in degrees (entry 62); the applied
    /// angle adds the deformer's base angle (entry 28).
    pub angle_degrees: f32,
    /// Pivot the keyform rotates about (entries 63/64).
    pub origin_x: f32,
    pub origin_y: f32,
    /// Per-deformer scale (entry 65): 1/pixelsPerUnit when
    /// the deformer's parent deformer is -1, else 1.0.
    pub scale: f32,
    /// Keyform opacity scalar (entry 61).
    pub opacity: f32,
}

/// The deformer keyform data and the shipped keyform-
/// binding layer, recovered whole or not at all (see the
/// module note). Present only when every identity the
/// recovery rests on reconciles.
#[derive(Debug, Clone, PartialEq)]
pub struct DeformerKeyformData {
    /// Per warp ordinal, its keyforms in order.
    pub warp: Vec<Vec<WarpKeyform>>,
    /// Per rotation ordinal, its keyforms in order.
    pub rotation: Vec<Vec<RotationKeyform>>,
    /// Per keyform binding, its ordered axes as parameter-
    /// binding indices into `Moc3::bindings` (the global
    /// parameter-binding table). Binding 0 is the empty
    /// binding in every shipped specimen; unbound objects
    /// reference it. Stored keyforms are ordered
    /// first-listed-axis-fastest.
    pub keyform_bindings: Vec<Vec<usize>>,
    /// Per deformer (deformer-table order), the keyform
    /// binding it references (entry 12). Empty when the
    /// file carries no deformer binding tables.
    pub deformer_keyform_bindings: Vec<i32>,
    /// Per drawable (drawable-table order), the keyform
    /// binding it references (entry 34). Empty when the
    /// file carries no keyform-binding layer.
    pub mesh_keyform_bindings: Vec<i32>,
    /// Entry-60 records past the warp keyforms (new-
    /// generation files): extent counted, semantics not
    /// identified — reported, never interpreted.
    pub extra_records: usize,
    /// Keyform slots (entry 70) past the drawable-owned
    /// ones: counted, never interpreted.
    pub extra_keyform_slots: usize,
}

/// One glued vertex pair of a glue: the follower
/// drawable's vertex is pulled toward the target
/// drawable's vertex by `target_weight` (entry 98's first
/// weight of the pair; the second is the follower's own
/// weight, validated to sum with it to 1).
#[derive(Debug, Clone, PartialEq)]
pub struct GluePair {
    pub vertex: u16,
    pub target_vertex: u16,
    pub target_weight: f32,
}

/// One glue (entries 90/94–100): a follower drawable
/// whose listed vertices are pulled toward a target
/// drawable's vertices after both evaluate. `intensity`
/// is the glue's entry-100 scalar (its single keyform's
/// weight in the verified layout).
#[derive(Debug, Clone, PartialEq)]
pub struct Glue {
    pub id: String,
    /// Follower drawable index (entry 94).
    pub drawable: usize,
    /// Target drawable index (entry 95); its vertices
    /// never move.
    pub target: usize,
    pub intensity: f32,
    pub pairs: Vec<GluePair>,
}

/// A parsed moc3: the whole model the format records,
/// validated as one body.
#[derive(Debug, Clone, PartialEq)]
pub struct Moc3 {
    pub canvas: CanvasInfo,
    /// The 32 count-info fields, as recorded.
    pub counts: [i32; 32],
    pub parts: Vec<Part>,
    pub parameters: Vec<Parameter>,
    pub deformers: Vec<Deformer>,
    pub drawables: Vec<Drawable>,
    pub bindings: Vec<Binding>,
    pub draw_order_groups: Vec<DrawOrderGroup>,
    /// Deformer keyform data + the keyform-binding layer,
    /// when the file carries them and they reconcile.
    pub deformer_data: Option<DeformerKeyformData>,
    /// The glue layer, when the file carries it and it
    /// reconciles.
    pub glues: Option<Vec<Glue>>,
}

// ------------------------------------------------------------
// Byte readers: every read is bounds-checked; a short read is
// a named truncation, never a panic or a partial value.
// ------------------------------------------------------------

fn read_u32(bytes: &[u8], at: usize) -> Result<u32> {
    let slice = bytes
        .get(at..at + 4)
        .ok_or_else(|| Live2dError::truncated(format!("u32 read at {at} overruns the moc3")))?;
    Ok(u32::from_le_bytes(slice.try_into().expect("4 bytes")))
}

fn read_i32_array(bytes: &[u8], at: u32, count: usize) -> Result<Vec<i32>> {
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        out.push(read_u32(bytes, at as usize + index * 4)? as i32);
    }
    Ok(out)
}

fn read_f32_array(bytes: &[u8], at: u32, count: usize) -> Result<Vec<f32>> {
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        out.push(f32::from_bits(read_u32(bytes, at as usize + index * 4)?));
    }
    Ok(out)
}

fn read_u16_array(bytes: &[u8], at: u32, count: usize) -> Result<Vec<u16>> {
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let offset = at as usize + index * 2;
        let slice = bytes.get(offset..offset + 2).ok_or_else(|| {
            Live2dError::truncated(format!("u16 read at {offset} overruns the moc3"))
        })?;
        out.push(u16::from_le_bytes(slice.try_into().expect("2 bytes")));
    }
    Ok(out)
}

fn read_i16_array(bytes: &[u8], at: u32, count: usize) -> Result<Vec<i16>> {
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let offset = at as usize + index * 2;
        let slice = bytes.get(offset..offset + 2).ok_or_else(|| {
            Live2dError::truncated(format!("i16 read at {offset} overruns the moc3"))
        })?;
        out.push(i16::from_le_bytes(slice.try_into().expect("2 bytes")));
    }
    Ok(out)
}

fn read_id_table(bytes: &[u8], at: u32, count: usize, what: &str) -> Result<Vec<String>> {
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let begin = at as usize + index * ID_SLOT_BYTES;
        let slot = bytes.get(begin..begin + ID_SLOT_BYTES).ok_or_else(|| {
            Live2dError::truncated(format!("{what} ID slot {index} overruns the moc3"))
        })?;
        let end = slot
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(ID_SLOT_BYTES);
        let id = std::str::from_utf8(&slot[..end]).map_err(|_| {
            Live2dError::invalid_model(format!("{what} ID {index} is not valid UTF-8"))
        })?;
        out.push(id.to_string());
    }
    Ok(out)
}

fn bounded(value: i32, max: usize, what: &str) -> Result<usize> {
    if value < 0 || value as usize > max {
        return Err(Live2dError::invalid_model(format!(
            "moc3 count for {what} is {value}, outside [0, {max}]"
        )));
    }
    Ok(value as usize)
}

/// A checked [begin, begin+count) window inside a total.
fn window(begin: i32, count: i32, total: usize, what: &str) -> Result<(usize, usize)> {
    if begin < 0 || count < 0 {
        return Err(Live2dError::invalid_model(format!(
            "moc3 {what} window begins at {begin} with count {count}"
        )));
    }
    let (begin, count) = (begin as usize, count as usize);
    let end = begin
        .checked_add(count)
        .ok_or_else(|| Live2dError::invalid_model(format!("moc3 {what} window overflows")))?;
    if end > total {
        return Err(Live2dError::invalid_model(format!(
            "moc3 {what} window [{begin}, {end}) overruns its array of {total}"
        )));
    }
    Ok((begin, end))
}

impl Moc3 {
    /// Parse and validate one moc3's bytes.
    pub fn parse(bytes: &[u8]) -> Result<Moc3> {
        if bytes.len() < 68 {
            return Err(Live2dError::truncated(
                "moc3 is shorter than its header and offset table",
            ));
        }
        if &bytes[..4] != b"MOC3" {
            return Err(Live2dError::unsupported("not a moc3 (bad magic)"));
        }
        let version = bytes[4];
        if version != 5 {
            return Err(Live2dError::unsupported(format!(
                "moc3 version {version} is not implemented (supported: 5 — the \
                 offset-table layout is verified only for version 5)"
            )));
        }
        if bytes[5] != 0 {
            return Err(Live2dError::unsupported(format!(
                "moc3 byte-order flag {} is not implemented (supported: 0, little-endian)",
                bytes[5]
            )));
        }
        let count_info_at = read_u32(bytes, 64 + COUNT_INFO_ENTRY * 4)? as usize;
        if count_info_at < 68 || (count_info_at - 64) % 4 != 0 {
            return Err(Live2dError::invalid_model(format!(
                "moc3 count-info offset {count_info_at} does not follow the offset table"
            )));
        }
        let entry_count = (count_info_at - 64) / 4;
        if entry_count <= MAX_ENTRY {
            return Err(Live2dError::unsupported(format!(
                "moc3 offset table holds {entry_count} entries; the verified version-5 \
                 layout needs at least {}",
                MAX_ENTRY + 1
            )));
        }
        let mut offsets = Vec::with_capacity(entry_count);
        for index in 0..entry_count {
            let offset = read_u32(bytes, 64 + index * 4)?;
            if offset as usize > bytes.len() {
                return Err(Live2dError::invalid_model(format!(
                    "moc3 offset table entry {index} points at {offset}, beyond the {} \
                     bytes present (truncated or inconsistent)",
                    bytes.len()
                )));
            }
            offsets.push(offset);
        }
        if count_info_at + 32 * 4 > bytes.len() {
            return Err(Live2dError::truncated(
                "moc3 count-info block overruns the file",
            ));
        }
        let mut counts = [0_i32; 32];
        for (index, count) in counts.iter_mut().enumerate() {
            *count = read_u32(bytes, count_info_at + index * 4)? as i32;
        }
        let (
            part_count,
            deformer_count,
            warp_count,
            rotation_count,
            drawable_count,
            parameter_count,
        ) = (
            bounded(counts[0], PARTS_MAX, "parts")?,
            bounded(counts[1], DEFORMERS_MAX, "deformers")?,
            bounded(counts[2], DEFORMERS_MAX, "warp deformers")?,
            bounded(counts[3], DEFORMERS_MAX, "rotation deformers")?,
            bounded(counts[4], DRAWABLES_MAX, "drawables")?,
            bounded(counts[5], PARAMETERS_MAX, "parameters")?,
        );
        if deformer_count != warp_count + rotation_count {
            return Err(Live2dError::invalid_model(format!(
                "moc3 deformer count {deformer_count} is not warp {warp_count} + \
                 rotation {rotation_count}"
            )));
        }
        let keyform_total = bounded(counts[9], ART_MESH_KEYFORMS_MAX, "art-mesh keyforms")?;
        let keyform_positions_total =
            bounded(counts[10], KEYFORM_POSITIONS_MAX, "keyform positions")?;
        let binding_total = bounded(counts[13], BINDINGS_MAX, "parameter bindings")?;
        let uv_total = bounded(counts[15], UV_VALUES_MAX, "UV values")?;
        let index_total = bounded(counts[16], POSITION_INDICES_MAX, "position indices")?;
        let mask_total = bounded(counts[17], DRAWABLE_MASKS_MAX, "drawable masks")?;
        let group_total = bounded(counts[18], DRAW_ORDER_GROUPS_MAX, "draw-order groups")?;
        let group_object_total = bounded(
            counts[19],
            DRAW_ORDER_GROUP_OBJECTS_MAX,
            "draw-order group objects",
        )?;

        // Canvas.
        let canvas_values = read_f32_array(bytes, offsets[CANVAS_INFO_ENTRY], 5)?;
        let canvas = CanvasInfo {
            pixels_per_unit: canvas_values[0],
            origin_x: canvas_values[1],
            origin_y: canvas_values[2],
            width: canvas_values[3],
            height: canvas_values[4],
        };
        if !canvas_values.iter().all(|value| value.is_finite())
            || canvas.pixels_per_unit <= 0.0
            || canvas.width <= 0.0
            || canvas.height <= 0.0
        {
            return Err(Live2dError::invalid_model(
                "moc3 canvas info is not finite positive geometry",
            ));
        }

        // Parts and parameters.
        let part_ids = read_id_table(bytes, offsets[PART_IDS_ENTRY], part_count, "part")?;
        let part_parents = read_i32_array(bytes, offsets[PART_PARENT_INDICES_ENTRY], part_count)?;
        let mut parts = Vec::with_capacity(part_count);
        for (index, id) in part_ids.into_iter().enumerate() {
            let parent = part_parents[index];
            if parent < -1
                || (parent >= 0 && (parent as usize >= part_count || parent == index as i32))
            {
                return Err(Live2dError::invalid_model(format!(
                    "part '{id}' parent {parent} does not name another part (or -1)"
                )));
            }
            parts.push(Part { id, parent });
        }
        let parameter_ids = read_id_table(
            bytes,
            offsets[PARAMETER_IDS_ENTRY],
            parameter_count,
            "parameter",
        )?;
        let maxima = read_f32_array(bytes, offsets[PARAMETER_MAXIMA_ENTRY], parameter_count)?;
        let minima = read_f32_array(bytes, offsets[PARAMETER_MINIMA_ENTRY], parameter_count)?;
        let defaults = read_f32_array(bytes, offsets[PARAMETER_DEFAULTS_ENTRY], parameter_count)?;
        let mut parameters = Vec::with_capacity(parameter_count);
        for (index, id) in parameter_ids.into_iter().enumerate() {
            let (min, max, default) = (minima[index], maxima[index], defaults[index]);
            if !min.is_finite() || !max.is_finite() || !default.is_finite() {
                return Err(Live2dError::invalid_model(format!(
                    "parameter '{id}' range values are not finite"
                )));
            }
            parameters.push(Parameter {
                id,
                min,
                max,
                default,
            });
        }

        let deformers = parse_deformers(
            bytes,
            &offsets,
            deformer_count,
            warp_count,
            rotation_count,
            part_count,
        )?;

        let drawables = parse_geometry(
            bytes,
            &offsets,
            &GeometryTotals {
                keyform_total,
                keyform_positions_total,
                uv_total,
                index_total,
                mask_total,
            },
            drawable_count,
            deformer_count,
            part_count,
        )?;

        let bindings = parse_bindings(bytes, &offsets, parameter_count, binding_total)?;

        let deformer_data =
            parse_deformer_data(bytes, &offsets, &counts, &deformers, &drawables, &bindings);

        let glues = parse_glue_data(bytes, &offsets, &counts, &drawables);

        let draw_order_groups = parse_draw_order(
            bytes,
            &offsets,
            group_total,
            group_object_total,
            drawable_count,
            part_count,
        )?;

        Ok(Moc3 {
            canvas,
            counts,
            parts,
            parameters,
            deformers,
            drawables,
            bindings,
            draw_order_groups,
            deformer_data,
            glues,
        })
    }
}

struct GeometryTotals {
    keyform_total: usize,
    keyform_positions_total: usize,
    uv_total: usize,
    index_total: usize,
    mask_total: usize,
}

fn parse_deformers(
    bytes: &[u8],
    offsets: &[u32],
    deformer_count: usize,
    warp_count: usize,
    rotation_count: usize,
    part_count: usize,
) -> Result<Vec<Deformer>> {
    if deformer_count == 0 {
        return Ok(Vec::new());
    }
    let ids = read_id_table(
        bytes,
        offsets[DEFORMER_IDS_ENTRY],
        deformer_count,
        "deformer",
    )?;
    let types = read_i32_array(bytes, offsets[DEFORMER_TYPES_ENTRY], deformer_count)?;
    let parent_parts = read_i32_array(bytes, offsets[DEFORMER_PARENT_PART_ENTRY], deformer_count)?;
    let parent_deformers = read_i32_array(
        bytes,
        offsets[DEFORMER_PARENT_DEFORMER_ENTRY],
        deformer_count,
    )?;
    let warp_rows = read_i32_array(bytes, offsets[WARP_ROWS_ENTRY], warp_count)?;
    let warp_cols = read_i32_array(bytes, offsets[WARP_COLS_ENTRY], warp_count)?;
    let warp_keyforms = read_i32_array(bytes, offsets[WARP_KEYFORM_COUNTS_ENTRY], warp_count)?;
    let rotation_keyforms = read_i32_array(
        bytes,
        offsets[ROTATION_KEYFORM_COUNTS_ENTRY],
        rotation_count,
    )?;
    let base_angles = read_f32_array(bytes, offsets[ROTATION_BASE_ANGLES_ENTRY], rotation_count)?;
    if types.iter().filter(|kind| **kind == 0).count() != warp_count
        || types.iter().filter(|kind| **kind == 1).count() != rotation_count
    {
        return Err(Live2dError::invalid_model(
            "moc3 deformer types do not split into the declared warp/rotation counts",
        ));
    }
    let mut deformers = Vec::with_capacity(deformer_count);
    let (mut warp_at, mut rotation_at) = (0_usize, 0_usize);
    for (index, id) in ids.into_iter().enumerate() {
        if parent_parts[index] < -1
            || parent_parts[index] >= part_count as i32
            || parent_deformers[index] < -1
            || parent_deformers[index] >= deformer_count as i32
        {
            return Err(Live2dError::invalid_model(format!(
                "deformer '{id}' parent indices are out of range"
            )));
        }
        let (grid_rows, grid_cols, keyform_count, base_angle) = match types[index] {
            0 => {
                let row = (
                    warp_rows[warp_at],
                    warp_cols[warp_at],
                    warp_keyforms[warp_at],
                );
                warp_at += 1;
                (Some(row.0), Some(row.1), row.2, None)
            }
            1 => {
                let (count, angle) = (rotation_keyforms[rotation_at], base_angles[rotation_at]);
                rotation_at += 1;
                (None, None, count, Some(angle))
            }
            other => {
                return Err(Live2dError::invalid_model(format!(
                    "deformer '{id}' type {other} is not 0 (warp) or 1 (rotation)"
                )));
            }
        };
        deformers.push(Deformer {
            id,
            kind: types[index],
            parent_part: parent_parts[index],
            parent_deformer: parent_deformers[index],
            grid_rows,
            grid_cols,
            keyform_count,
            base_angle,
        });
    }
    Ok(deformers)
}

fn parse_geometry(
    bytes: &[u8],
    offsets: &[u32],
    totals: &GeometryTotals,
    drawable_count: usize,
    deformer_count: usize,
    part_count: usize,
) -> Result<Vec<Drawable>> {
    let vertex_counts = read_i32_array(bytes, offsets[MESH_VERTEX_COUNTS_ENTRY], drawable_count)?;
    let uv_begins = read_i32_array(bytes, offsets[MESH_UV_BEGIN_INDICES_ENTRY], drawable_count)?;
    let index_begins = read_i32_array(
        bytes,
        offsets[MESH_POSITION_INDEX_BEGIN_INDICES_ENTRY],
        drawable_count,
    )?;
    let index_counts = read_i32_array(
        bytes,
        offsets[MESH_POSITION_INDEX_COUNTS_ENTRY],
        drawable_count,
    )?;
    let mask_begins = read_i32_array(
        bytes,
        offsets[MESH_MASK_BEGIN_INDICES_ENTRY],
        drawable_count,
    )?;
    let mask_counts = read_i32_array(bytes, offsets[MESH_MASK_COUNTS_ENTRY], drawable_count)?;
    let texture_numbers =
        read_i32_array(bytes, offsets[MESH_TEXTURE_NUMBERS_ENTRY], drawable_count)?;
    let parent_deformers = read_i32_array(
        bytes,
        offsets[MESH_PARENT_DEFORMER_INDICES_ENTRY],
        drawable_count,
    )?;
    let parent_parts = read_i32_array(
        bytes,
        offsets[MESH_PARENT_PART_INDICES_ENTRY],
        drawable_count,
    )?;
    let keyform_begins = read_i32_array(bytes, offsets[MESH_KEYFORM_BEGINS_ENTRY], drawable_count)?;
    let keyform_counts = read_i32_array(bytes, offsets[MESH_KEYFORM_COUNTS_ENTRY], drawable_count)?;
    let flags_at = offsets[DRAWABLE_FLAGS_ENTRY] as usize;
    let flags = bytes
        .get(flags_at..flags_at + drawable_count)
        .ok_or_else(|| Live2dError::truncated("moc3 drawable flags overrun the file"))?;
    let keyform_opacities = read_f32_array(
        bytes,
        offsets[MESH_KEYFORM_OPACITIES_ENTRY],
        totals.keyform_total,
    )?;
    let keyform_draw_orders = read_f32_array(
        bytes,
        offsets[MESH_KEYFORM_DRAW_ORDERS_ENTRY],
        totals.keyform_total,
    )?;
    let keyform_position_begins = read_i32_array(
        bytes,
        offsets[MESH_KEYFORM_POSITION_BEGINS_ENTRY],
        totals.keyform_total,
    )?;
    let keyform_positions = read_f32_array(
        bytes,
        offsets[KEYFORM_POSITIONS_ENTRY],
        totals.keyform_positions_total,
    )?;
    let uvs = read_f32_array(bytes, offsets[UVS_ENTRY], totals.uv_total)?;
    let position_indices =
        read_i16_array(bytes, offsets[POSITION_INDICES_ENTRY], totals.index_total)?;
    let all_masks = read_i32_array(bytes, offsets[DRAWABLE_MASKS_ENTRY], totals.mask_total)?;
    if !uvs.iter().all(|value| value.is_finite())
        || !keyform_positions.iter().all(|value| value.is_finite())
        || !keyform_opacities.iter().all(|value| value.is_finite())
        || !keyform_draw_orders.iter().all(|value| value.is_finite())
    {
        return Err(Live2dError::invalid_model(
            "moc3 geometry carries a non-finite value",
        ));
    }
    // Count identities: the per-drawable tables must
    // reconcile exactly with the global array totals.
    let mut uv_sum = 0_usize;
    let mut index_sum = 0_usize;
    for index in 0..drawable_count {
        if vertex_counts[index] < 0 || index_counts[index] < 0 {
            return Err(Live2dError::invalid_model(
                "moc3 drawable vertex/index counts are negative",
            ));
        }
        uv_sum += (vertex_counts[index] as usize) * 2;
        index_sum += index_counts[index] as usize;
    }
    if uv_sum != totals.uv_total || index_sum != totals.index_total {
        return Err(Live2dError::invalid_model(format!(
            "moc3 geometry totals do not reconcile (per-drawable UV sum {uv_sum} vs {}, \
             index sum {index_sum} vs {})",
            totals.uv_total, totals.index_total
        )));
    }
    let drawable_ids = read_id_table(
        bytes,
        offsets[DRAWABLE_IDS_ENTRY],
        drawable_count,
        "drawable",
    )?;
    let mut drawables = Vec::with_capacity(drawable_count);
    for index in 0..drawable_count {
        let vertex_count = vertex_counts[index];
        let (uv_begin, uv_end) = window(uv_begins[index], vertex_count * 2, totals.uv_total, "UV")?;
        let (index_begin, index_end) = window(
            index_begins[index],
            index_counts[index],
            totals.index_total,
            "position index",
        )?;
        let indices = &position_indices[index_begin..index_end];
        if indices
            .iter()
            .any(|vertex| *vertex < 0 || *vertex as i32 >= vertex_count)
        {
            return Err(Live2dError::invalid_model(format!(
                "drawable '{}' indices name a vertex outside its own {vertex_count} vertices",
                drawable_ids[index]
            )));
        }
        let (mask_begin, mask_end) = window(
            mask_begins[index],
            mask_counts[index],
            totals.mask_total,
            "mask",
        )?;
        let masks = &all_masks[mask_begin..mask_end];
        if masks
            .iter()
            .any(|mask| *mask < -1 || (*mask >= 0 && *mask as usize >= drawable_count))
        {
            return Err(Live2dError::invalid_model(format!(
                "drawable '{}' masks name a drawable outside the model (or below -1)",
                drawable_ids[index]
            )));
        }
        if texture_numbers[index] < 0
            || parent_deformers[index] < -1
            || parent_deformers[index] >= deformer_count as i32
            || parent_parts[index] < -1
            || parent_parts[index] >= part_count as i32
        {
            return Err(Live2dError::invalid_model(format!(
                "drawable '{}' texture/parent indices are out of range",
                drawable_ids[index]
            )));
        }
        let (keyform_begin, keyform_end) = window(
            keyform_begins[index],
            keyform_counts[index],
            totals.keyform_total,
            "keyform",
        )?;
        if keyform_begin == keyform_end {
            return Err(Live2dError::invalid_model(format!(
                "drawable '{}' carries no keyforms",
                drawable_ids[index]
            )));
        }
        let mut keyforms = Vec::with_capacity(keyform_end - keyform_begin);
        for keyform in keyform_begin..keyform_end {
            let (begin, end) = window(
                keyform_position_begins[keyform],
                vertex_count * 2,
                totals.keyform_positions_total,
                "keyform position",
            )?;
            keyforms.push(Keyform {
                positions: keyform_positions[begin..end].to_vec(),
                opacity: keyform_opacities[keyform],
                draw_order: keyform_draw_orders[keyform],
            });
        }
        drawables.push(Drawable {
            id: drawable_ids[index].clone(),
            part: parent_parts[index],
            parent_deformer: parent_deformers[index],
            texture: texture_numbers[index],
            flags: flags[index],
            uvs: uvs[uv_begin..uv_end].to_vec(),
            indices: indices.to_vec(),
            masks: masks.to_vec(),
            keyform_begin,
            keyforms,
        });
    }
    Ok(drawables)
}

fn parse_bindings(
    bytes: &[u8],
    offsets: &[u32],
    parameter_count: usize,
    binding_total: usize,
) -> Result<Vec<Binding>> {
    if binding_total == 0 {
        return Ok(Vec::new());
    }
    let begins = read_i32_array(bytes, offsets[PARAM_BINDING_BEGINS_ENTRY], parameter_count)?;
    let counts = read_i32_array(bytes, offsets[PARAM_BINDING_COUNTS_ENTRY], parameter_count)?;
    // The per-parameter ranges must partition [0, total).
    let mut ranges: Vec<(i32, i32)> = Vec::new();
    for index in 0..parameter_count {
        if counts[index] < 0 {
            return Err(Live2dError::invalid_model(
                "moc3 parameter binding counts are negative",
            ));
        }
        if counts[index] == 0 {
            continue;
        }
        if begins[index] < 0 {
            return Err(Live2dError::invalid_model(
                "moc3 parameter binding begins are negative",
            ));
        }
        ranges.push((begins[index], begins[index] + counts[index]));
    }
    ranges.sort_unstable();
    let mut cursor = 0_i32;
    for (begin, end) in &ranges {
        if *begin != cursor {
            return Err(Live2dError::invalid_model(
                "moc3 parameter binding ranges do not partition the binding total",
            ));
        }
        cursor = *end;
    }
    if cursor as usize != binding_total {
        return Err(Live2dError::invalid_model(
            "moc3 parameter binding ranges do not reach the binding total",
        ));
    }
    let targets = read_i32_array(bytes, offsets[BINDING_TARGET_INDICES_ENTRY], binding_total)?;
    let keyform_begins =
        read_i32_array(bytes, offsets[BINDING_KEYFORM_BEGINS_ENTRY], binding_total)?;
    let key_counts = read_i32_array(bytes, offsets[BINDING_KEY_COUNTS_ENTRY], binding_total)?;
    if targets.iter().any(|value| *value < 0)
        || key_counts.iter().any(|value| *value <= 0)
        || keyform_begins.iter().any(|value| *value < 0)
    {
        return Err(Live2dError::invalid_model(
            "moc3 binding targets/keyform begins/key counts are out of range",
        ));
    }
    // Key values (entries 75/77): present when the keys
    // section can hold every binding's keys inside the file.
    // Files written before keys were emitted into the binary
    // point both entries at EOF; those bindings parse with
    // keys absent, never with invented values.
    let total_keys: usize = key_counts.iter().map(|count| *count as usize).sum();
    let keys_at = offsets[BINDING_KEYS_ENTRY] as usize;
    let key_begins_at = offsets[BINDING_KEY_BEGINS_ENTRY] as usize;
    let keys_present = total_keys > 0
        && keys_at + total_keys * 4 <= bytes.len()
        && key_begins_at + binding_total * 4 <= bytes.len()
        && keys_at != bytes.len();
    let (key_begins, keys) = if keys_present {
        (
            Some(read_i32_array(
                bytes,
                offsets[BINDING_KEY_BEGINS_ENTRY],
                binding_total,
            )?),
            Some(read_f32_array(
                bytes,
                offsets[BINDING_KEYS_ENTRY],
                total_keys,
            )?),
        )
    } else {
        (None, None)
    };
    if let (Some(begins), Some(keys)) = (&key_begins, &keys) {
        // The begins must be the cumulative key counts, and
        // every key must be finite — the arithmetic identity
        // the recovery rests on.
        let mut expected = 0_i32;
        for (index, begin) in begins.iter().enumerate() {
            if *begin != expected {
                return Err(Live2dError::invalid_model(format!(
                    "moc3 binding key begin {index} is {begin}, not the cumulative {expected}"
                )));
            }
            expected += key_counts[index];
        }
        if !keys.iter().all(|key| key.is_finite()) {
            return Err(Live2dError::invalid_model(
                "moc3 binding keys carry a non-finite value",
            ));
        }
    }
    let mut bindings = Vec::with_capacity(binding_total);
    for parameter in 0..parameter_count {
        let (begin, end) = (
            begins[parameter] as usize,
            (begins[parameter] + counts[parameter]) as usize,
        );
        for binding in begin..end {
            let keys = match (&key_begins, &keys) {
                (Some(begins), Some(all_keys)) => {
                    let start = begins[binding] as usize;
                    Some(all_keys[start..start + key_counts[binding] as usize].to_vec())
                }
                _ => None,
            };
            bindings.push(Binding {
                parameter,
                target: targets[binding],
                keyform_begin: keyform_begins[binding],
                key_count: key_counts[binding] as usize,
                keys,
            });
        }
    }
    Ok(bindings)
}

fn parse_draw_order(
    bytes: &[u8],
    offsets: &[u32],
    group_total: usize,
    object_total: usize,
    drawable_count: usize,
    part_count: usize,
) -> Result<Vec<DrawOrderGroup>> {
    if group_total == 0 {
        return Ok(Vec::new());
    }
    let begins = read_i32_array(
        bytes,
        offsets[DRAW_ORDER_GROUP_OBJECT_BEGINS_ENTRY],
        group_total,
    )?;
    let counts = read_i32_array(
        bytes,
        offsets[DRAW_ORDER_GROUP_OBJECT_COUNTS_ENTRY],
        group_total,
    )?;
    let maximums = read_i32_array(bytes, offsets[DRAW_ORDER_GROUP_MAXIMUMS_ENTRY], group_total)?;
    let minimums = read_i32_array(bytes, offsets[DRAW_ORDER_GROUP_MINIMUMS_ENTRY], group_total)?;
    let types = read_i32_array(bytes, offsets[DRAW_ORDER_OBJECT_TYPES_ENTRY], object_total)?;
    let indices = read_i32_array(
        bytes,
        offsets[DRAW_ORDER_OBJECT_INDICES_ENTRY],
        object_total,
    )?;
    let mut groups = Vec::with_capacity(group_total);
    for group in 0..group_total {
        if minimums[group] > maximums[group] {
            return Err(Live2dError::invalid_model(
                "moc3 draw-order group minimum exceeds its maximum",
            ));
        }
        let (begin, end) = window(
            begins[group],
            counts[group],
            object_total,
            "draw-order object",
        )?;
        let mut objects = Vec::with_capacity(end - begin);
        for at in begin..end {
            let valid = match types[at] {
                0 => indices[at] >= 0 && indices[at] < drawable_count as i32,
                1 => indices[at] >= 0 && indices[at] < part_count as i32,
                _ => false,
            };
            if !valid {
                return Err(Live2dError::invalid_model(
                    "moc3 draw-order group names an object that does not exist",
                ));
            }
            objects.push((types[at], indices[at]));
        }
        groups.push(DrawOrderGroup {
            min: minimums[group],
            max: maximums[group],
            objects,
        });
    }
    Ok(groups)
}

/// Parse the deformer keyform data sections and the
/// shipped keyform-binding layer, whole or not at all:
/// any failed identity returns None and the deformers
/// stay census-only (the model itself still loads — this
/// layer is additive over the geometry the reader already
/// validated). Mirrors fathom's `parse_deformer_keyforms`
/// and its binding-layer validation (the spec of record),
/// in this crate's own code.
///
/// Identities enforced: the keyform-unit begins (entries
/// 20/26) are the cumulative sums of the class keyform
/// counts; count field 8 is the total rotation keyform
/// count; every warp keyform's entry-60 offset equals the
/// computed packing cursor ((rows+1) × (cols+1) xy points
/// per keyform, zero-padded to a multiple of 16 floats, in
/// warp-ordinal order from the head of entry 71) and the
/// padding is zero; the first keyform slot's begin (entry
/// 70) equals the warp prefix length; entries 66/67 are
/// zero; every value read is finite; the keyform-binding
/// slices (entries 73/74) partition entry 72 exactly and
/// every entry-72 value names a parameter binding; and
/// every object's keyform count equals the product of its
/// binding's axes' key counts (meshes via entry 34,
/// deformers via entry 12 cross-checked against entries
/// 19/25 by the specific indices at entry 18).
#[allow(clippy::too_many_arguments)]
fn parse_deformer_data(
    bytes: &[u8],
    offsets: &[u32],
    counts: &[i32; 32],
    deformers: &[Deformer],
    drawables: &[Drawable],
    bindings: &[Binding],
) -> Option<DeformerKeyformData> {
    if deformers.is_empty() || offsets.len() <= ROTATION_KEYFORM_FIELD_67_ENTRY {
        return None;
    }
    // Class views in class-ordinal order.
    let warps: Vec<&Deformer> = deformers.iter().filter(|d| d.kind == 0).collect();
    let rotations: Vec<&Deformer> = deformers.iter().filter(|d| d.kind == 1).collect();
    if warps.len() + rotations.len() != deformers.len() {
        return None;
    }
    let warp_total: usize = warps
        .iter()
        .map(|d| usize::try_from(d.keyform_count).ok())
        .sum::<Option<usize>>()?;
    let rotation_total: usize = rotations
        .iter()
        .map(|d| usize::try_from(d.keyform_count).ok())
        .sum::<Option<usize>>()?;
    // Count fields 7/8/9/10: the deformer-keyform record
    // space, the rotation keyform total, the global
    // keyform slot total, the keyform-position total.
    let record_space = bounded(counts[7], ART_MESH_KEYFORMS_MAX, "deformer records").ok()?;
    let slot_total = bounded(counts[9], ART_MESH_KEYFORMS_MAX, "keyform slots").ok()?;
    let positions_total = bounded(counts[10], KEYFORM_POSITIONS_MAX, "keyform positions").ok()?;
    if counts[8] < 0 || counts[8] as usize != rotation_total || record_space < warp_total {
        return None;
    }
    // The keyform-unit begins must be the cumulative sums
    // of the class keyform counts.
    let check_begins = |entry: usize, group: &[&Deformer]| -> Option<()> {
        let begins = read_i32_array(bytes, offsets[entry], group.len()).ok()?;
        let mut cursor = 0_i32;
        for (index, deformer) in group.iter().enumerate() {
            if begins[index] != cursor {
                return None;
            }
            cursor = cursor.checked_add(deformer.keyform_count)?;
        }
        Some(())
    };
    check_begins(WARP_KEYFORM_BEGINS_ENTRY, &warps)?;
    check_begins(ROTATION_KEYFORM_BEGINS_ENTRY, &rotations)?;

    let scalars =
        read_f32_array(bytes, offsets[DEFORMER_KEYFORM_SCALARS_ENTRY], record_space).ok()?;
    let record_begins = read_i32_array(
        bytes,
        offsets[DEFORMER_KEYFORM_POSITION_BEGINS_ENTRY],
        record_space,
    )
    .ok()?;
    if !scalars.iter().all(|value| value.is_finite()) {
        return None;
    }
    let positions =
        read_f32_array(bytes, offsets[KEYFORM_POSITIONS_ENTRY], positions_total).ok()?;
    let slot_begins = read_i32_array(
        bytes,
        offsets[MESH_KEYFORM_POSITION_BEGINS_ENTRY],
        slot_total,
    )
    .ok()?;
    let drawable_slots: usize = drawables.iter().map(|d| d.keyforms.len()).sum();
    if drawable_slots > slot_total {
        return None;
    }
    // The warp prefix: keyform windows in warp-ordinal
    // order, each cross-checked against entry 60.
    let mut warp_data: Vec<Vec<WarpKeyform>> = Vec::with_capacity(warps.len());
    let mut cursor: usize = 0;
    let mut record: usize = 0;
    for deformer in &warps {
        let rows = usize::try_from(deformer.grid_rows?).ok()?;
        let cols = usize::try_from(deformer.grid_cols?).ok()?;
        let grid_floats = (rows + 1).checked_mul(cols + 1)?.checked_mul(2)?;
        let padded = grid_floats.next_multiple_of(16);
        let mut keyforms = Vec::with_capacity(usize::try_from(deformer.keyform_count).ok()?);
        for _ in 0..deformer.keyform_count {
            if record_begins[record] != i32::try_from(cursor).ok()? {
                return None;
            }
            let grid_end = cursor.checked_add(grid_floats)?;
            let window_end = cursor.checked_add(padded)?;
            let grid = positions.get(cursor..grid_end)?.to_vec();
            if !grid.iter().all(|value| value.is_finite())
                || positions
                    .get(grid_end..window_end)?
                    .iter()
                    .any(|value| *value != 0.0)
            {
                return None;
            }
            keyforms.push(WarpKeyform {
                grid,
                opacity: scalars[record],
            });
            cursor = window_end;
            record += 1;
        }
        warp_data.push(keyforms);
    }
    // The drawable keyform windows start where the warp
    // prefix ends.
    if slot_total > 0 && slot_begins[0] != i32::try_from(cursor).ok()? {
        return None;
    }
    // The rotation records: seven parallel f32 arrays of
    // length R, grouped by rotation ordinal.
    let read_rotation_array = |entry: usize| -> Option<Vec<f32>> {
        let values = read_f32_array(bytes, offsets[entry], rotation_total).ok()?;
        if values.iter().all(|value| value.is_finite()) {
            Some(values)
        } else {
            None
        }
    };
    let opacity = read_rotation_array(ROTATION_KEYFORM_OPACITY_ENTRY)?;
    let angles = read_rotation_array(ROTATION_KEYFORM_ANGLES_ENTRY)?;
    let origin_xs = read_rotation_array(ROTATION_KEYFORM_ORIGIN_X_ENTRY)?;
    let origin_ys = read_rotation_array(ROTATION_KEYFORM_ORIGIN_Y_ENTRY)?;
    let scales = read_rotation_array(ROTATION_KEYFORM_SCALE_ENTRY)?;
    let field_66 = read_rotation_array(ROTATION_KEYFORM_FIELD_66_ENTRY)?;
    let field_67 = read_rotation_array(ROTATION_KEYFORM_FIELD_67_ENTRY)?;
    if field_66.iter().any(|value| *value != 0.0) || field_67.iter().any(|value| *value != 0.0) {
        return None;
    }
    let mut rotation_data: Vec<Vec<RotationKeyform>> = Vec::with_capacity(rotations.len());
    let mut at: usize = 0;
    for deformer in &rotations {
        let mut keyforms = Vec::with_capacity(usize::try_from(deformer.keyform_count).ok()?);
        for _ in 0..deformer.keyform_count {
            keyforms.push(RotationKeyform {
                angle_degrees: angles[at],
                origin_x: origin_xs[at],
                origin_y: origin_ys[at],
                scale: scales[at],
                opacity: opacity[at],
            });
            at += 1;
        }
        rotation_data.push(keyforms);
    }
    // The new-generation extra records: bounded here,
    // interpreted nowhere.
    let extra_records = record_space - warp_total;
    if extra_records > 0 {
        let begins = &record_begins[warp_total..record_space];
        if begins
            .iter()
            .any(|begin| *begin < 0 || *begin as usize > positions_total)
            || begins.windows(2).any(|pair| pair[0] > pair[1])
            || begins[0] < i32::try_from(cursor).ok()?
        {
            return None;
        }
    }

    // The shipped keyform-binding layer (entries 72/73/74
    // under the shipped reading — see the module note).
    // Absent (fields 11/12 zero, the estate writer's form)
    // the data still parses; objects are simply unbound.
    let index_len = bounded(counts[11], BINDINGS_MAX, "keyform binding indices").ok()?;
    let keyform_binding_total = bounded(counts[12], BINDINGS_MAX, "keyform bindings").ok()?;
    let mut keyform_bindings: Vec<Vec<usize>> = Vec::new();
    let mut deformer_keyform_bindings: Vec<i32> = Vec::new();
    let mut mesh_keyform_bindings: Vec<i32> = Vec::new();
    if index_len > 0 || keyform_binding_total > 0 {
        let index_table =
            read_i32_array(bytes, offsets[BINDING_TARGET_INDICES_ENTRY], index_len).ok()?;
        if index_table
            .iter()
            .any(|entry| *entry < 0 || *entry as usize >= bindings.len())
        {
            return None;
        }
        let kf_begins = read_i32_array(
            bytes,
            offsets[BINDING_KEYFORM_BEGINS_ENTRY],
            keyform_binding_total,
        )
        .ok()?;
        let kf_counts = read_i32_array(
            bytes,
            offsets[KEYFORM_BINDING_COUNTS_ENTRY],
            keyform_binding_total,
        )
        .ok()?;
        // The slices must partition entry 72 exactly.
        let mut slices: Vec<(i32, i32)> = Vec::with_capacity(keyform_binding_total);
        for binding in 0..keyform_binding_total {
            if kf_counts[binding] < 0 || kf_begins[binding] < 0 {
                return None;
            }
            slices.push((
                kf_begins[binding],
                kf_begins[binding].checked_add(kf_counts[binding])?,
            ));
        }
        let mut sorted = slices.clone();
        sorted.sort_unstable();
        let mut partition_cursor = 0_i32;
        for (begin, end) in &sorted {
            if *begin != partition_cursor {
                return None;
            }
            partition_cursor = *end;
        }
        if partition_cursor as usize != index_len {
            return None;
        }
        for (begin, end) in &slices {
            keyform_bindings.push(
                index_table[*begin as usize..*end as usize]
                    .iter()
                    .map(|entry| *entry as usize)
                    .collect(),
            );
        }
        let product_of = |binding: i32| -> Option<usize> {
            if binding == -1 {
                return Some(1);
            }
            if binding < 0 || binding as usize >= keyform_binding_total {
                return None;
            }
            keyform_bindings[binding as usize]
                .iter()
                .try_fold(1_usize, |product, axis| {
                    product.checked_mul(bindings[*axis].key_count)
                })
        };
        // Mesh references (entry 34) and the product
        // identity against entry 36's keyform counts.
        let mesh_bindings =
            read_i32_array(bytes, offsets[MESH_KEYFORM_BINDING_ENTRY], drawables.len()).ok()?;
        for (drawable, binding) in drawables.iter().zip(&mesh_bindings) {
            if product_of(*binding)? != drawable.keyforms.len() {
                return None;
            }
        }
        mesh_keyform_bindings = mesh_bindings;
        // Deformer references: the leg runs only when the
        // file carries the deformer binding tables
        // (entries 12, 18, 19, 25) sized to their classes,
        // judged by each entry's span to the next entry's
        // offset. Every shipped specimen carries them.
        let deformer_tables_present = [
            (DEFORMER_KEYFORM_BINDING_ENTRY, deformers.len()),
            (DEFORMER_SPECIFIC_INDICES_ENTRY, deformers.len()),
            (WARP_KEYFORM_BINDING_ENTRY, warps.len()),
            (ROTATION_KEYFORM_BINDING_ENTRY, rotations.len()),
        ]
        .iter()
        .all(|(entry, count)| {
            (offsets[entry + 1] as usize).saturating_sub(offsets[*entry] as usize) >= count * 4
        });
        if deformer_tables_present {
            let unified = read_i32_array(
                bytes,
                offsets[DEFORMER_KEYFORM_BINDING_ENTRY],
                deformers.len(),
            )
            .ok()?;
            let specific = read_i32_array(
                bytes,
                offsets[DEFORMER_SPECIFIC_INDICES_ENTRY],
                deformers.len(),
            )
            .ok()?;
            let warp_bindings =
                read_i32_array(bytes, offsets[WARP_KEYFORM_BINDING_ENTRY], warps.len()).ok()?;
            let rotation_bindings = read_i32_array(
                bytes,
                offsets[ROTATION_KEYFORM_BINDING_ENTRY],
                rotations.len(),
            )
            .ok()?;
            let (mut warp_seen, mut rotation_seen) = (0_usize, 0_usize);
            for (index, deformer) in deformers.iter().enumerate() {
                let (class_bindings, seen) = match deformer.kind {
                    0 => (&warp_bindings, &mut warp_seen),
                    1 => (&rotation_bindings, &mut rotation_seen),
                    _ => return None,
                };
                let specific_index = specific[index];
                if specific_index < 0 || specific_index as usize >= class_bindings.len() {
                    return None;
                }
                if class_bindings[specific_index as usize] != unified[index] {
                    return None;
                }
                if product_of(unified[index])? != usize::try_from(deformer.keyform_count).ok()? {
                    return None;
                }
                *seen += 1;
            }
            if warp_seen != warps.len() || rotation_seen != rotations.len() {
                return None;
            }
            deformer_keyform_bindings = unified;
        }
    }

    Some(DeformerKeyformData {
        warp: warp_data,
        rotation: rotation_data,
        keyform_bindings,
        deformer_keyform_bindings,
        mesh_keyform_bindings,
        extra_records,
        extra_keyform_slots: slot_total - drawable_slots,
    })
}

/// Parse the glue layer (entries 90/94–100), whole or not
/// at all: any failed identity returns None and the model
/// evaluates without glue (the layer is additive, like the
/// deformer layer). The layout is this crate's own
/// recovery, verified against the commercial runtime on
/// atomholly (26 glues, 626 pairs; see the module note).
///
/// Identities enforced: count fields 20/21/22 carry the
/// glue count, the pair-pool u16 total, and the glue
/// keyform total, and the verified layout has exactly one
/// keyform per glue (fields 20 and 22 equal); the
/// per-glue pair begins/counts (entries 96/97, in u16
/// units) start at 0, are even, and sum to field 21; the
/// follower/target drawable indices (entries 94/95) are
/// in range and distinct; every pair's vertex indices
/// (entry 99) are inside the named drawables; every
/// weight pair (entry 98) is finite, in [0, 1], and sums
/// to 1; every intensity (entry 100) is finite and in
/// [0, 1].
fn parse_glue_data(
    bytes: &[u8],
    offsets: &[u32],
    counts: &[i32; 32],
    drawables: &[Drawable],
) -> Option<Vec<Glue>> {
    if offsets.len() <= GLUE_INTENSITIES_ENTRY {
        return None;
    }
    let glue_count = bounded(counts[20], GLUES_MAX, "glues").ok()?;
    if glue_count == 0 || counts[22] != counts[20] {
        return None;
    }
    let pool_u16 = bounded(counts[21], GLUE_PAIRS_MAX * 2, "glue pair pool").ok()?;
    if pool_u16 % 2 != 0 {
        return None;
    }
    let ids = read_id_table(bytes, offsets[GLUE_IDS_ENTRY], glue_count, "glue").ok()?;
    let followers = read_i32_array(bytes, offsets[GLUE_DRAWABLE_A_ENTRY], glue_count).ok()?;
    let targets = read_i32_array(bytes, offsets[GLUE_DRAWABLE_B_ENTRY], glue_count).ok()?;
    let begins = read_i32_array(bytes, offsets[GLUE_PAIR_BEGINS_ENTRY], glue_count).ok()?;
    let pair_counts = read_i32_array(bytes, offsets[GLUE_PAIR_COUNTS_ENTRY], glue_count).ok()?;
    let intensities = read_f32_array(bytes, offsets[GLUE_INTENSITIES_ENTRY], glue_count).ok()?;
    let pair_total = pool_u16 / 2;
    let indices = read_u16_array(bytes, offsets[GLUE_PAIR_INDICES_ENTRY], pool_u16).ok()?;
    let weights = read_f32_array(bytes, offsets[GLUE_PAIR_WEIGHTS_ENTRY], pair_total * 2).ok()?;

    let mut glues = Vec::with_capacity(glue_count);
    let mut cursor: usize = 0;
    for glue in 0..glue_count {
        let follower = usize::try_from(followers[glue]).ok()?;
        let target = usize::try_from(targets[glue]).ok()?;
        if follower >= drawables.len() || target >= drawables.len() || follower == target {
            return None;
        }
        let intensity = intensities[glue];
        if !intensity.is_finite() || !(0.0..=1.0).contains(&intensity) {
            return None;
        }
        if begins[glue] < 0 || begins[glue] as usize != cursor * 2 {
            return None;
        }
        let count = pair_counts[glue];
        if count < 0 || count % 2 != 0 {
            return None;
        }
        let pair_count = count as usize / 2;
        if cursor.checked_add(pair_count)? > pair_total {
            return None;
        }
        let follower_vertices = drawables[follower].vertex_count();
        let target_vertices = drawables[target].vertex_count();
        let mut pairs = Vec::with_capacity(pair_count);
        for pair in 0..pair_count {
            let at = cursor + pair;
            let vertex = indices[at * 2] as usize;
            let target_vertex = indices[at * 2 + 1] as usize;
            if vertex >= follower_vertices || target_vertex >= target_vertices {
                return None;
            }
            let target_weight = weights[at * 2];
            let own_weight = weights[at * 2 + 1];
            if !target_weight.is_finite()
                || !own_weight.is_finite()
                || !(0.0..=1.0).contains(&target_weight)
                || !(0.0..=1.0).contains(&own_weight)
                || (target_weight + own_weight - 1.0).abs() > 1.0e-3
            {
                return None;
            }
            pairs.push(GluePair {
                vertex: indices[at * 2],
                target_vertex: indices[at * 2 + 1],
                target_weight,
            });
        }
        cursor += pair_count;
        glues.push(Glue {
            id: ids[glue].clone(),
            drawable: follower,
            target,
            intensity,
            pairs,
        });
    }
    if cursor != pair_total {
        return None;
    }
    Some(glues)
}
