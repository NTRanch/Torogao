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

use crate::error::{Live2dError, Result};

// Offset-table entry indices — the recovered version-5 map.
const COUNT_INFO_ENTRY: usize = 0;
const CANVAS_INFO_ENTRY: usize = 1;
const PART_IDS_ENTRY: usize = 3;
const PART_PARENT_INDICES_ENTRY: usize = 9;
const DEFORMER_IDS_ENTRY: usize = 11;
const DEFORMER_PARENT_PART_ENTRY: usize = 15;
const DEFORMER_PARENT_DEFORMER_ENTRY: usize = 16;
const DEFORMER_TYPES_ENTRY: usize = 17;
const WARP_KEYFORM_COUNTS_ENTRY: usize = 21;
const WARP_ROWS_ENTRY: usize = 23;
const WARP_COLS_ENTRY: usize = 24;
const ROTATION_KEYFORM_COUNTS_ENTRY: usize = 27;
const ROTATION_BASE_ANGLES_ENTRY: usize = 28;
const DRAWABLE_IDS_ENTRY: usize = 33;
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
const MESH_KEYFORM_OPACITIES_ENTRY: usize = 68;
const MESH_KEYFORM_DRAW_ORDERS_ENTRY: usize = 69;
const MESH_KEYFORM_POSITION_BEGINS_ENTRY: usize = 70;
const KEYFORM_POSITIONS_ENTRY: usize = 71;
const BINDING_TARGET_INDICES_ENTRY: usize = 72;
const BINDING_KEYFORM_BEGINS_ENTRY: usize = 73;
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

/// One deformer of the deformer table (census only — the
/// keyform data sections are not recovered; see the crate
/// contract).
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
