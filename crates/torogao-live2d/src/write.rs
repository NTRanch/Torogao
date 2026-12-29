//! The moc3 writer: a validated flat-rig spec in, a model
//! set out (`.moc3` v5 + `.model3.json` + the companions the
//! spec carries). The emission layout is the recovered
//! version-5 map; every count identity the reader checks
//! holds by construction.
//!
//! Differences from fathom's C2 writer, both deliberate:
//! - Entries 75/77 are emitted (per-binding key begins and
//!   the binding key values), so a torogao-emitted model is
//!   self-contained and evaluable from the binary alone.
//! - Count-info field 6 is the part count and field 8 the
//!   rotation-keyform total, following the two-specimen
//!   pattern the C2 writer recorded; every other field the
//!   recovered evidence does not verify is written 0 and
//!   named in the crate contract.
//! - A spec naming deformers or glue emits the shipped
//!   deformer/keyform-binding layer and/or the glue layer
//!   (Stage 1 writer growth, 2026-12-28), in the layout
//!   the reader recovers; a spec naming neither emits the
//!   flat form exactly as before.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::error::{Live2dError, Result};
use crate::spec::{KeyformSpec, Spec};

/// Offset-table entries in the version-5 layout (shipped
/// files carry 480; the count-info entry terminates the
/// table, so the count info lands at 64 + 480 × 4 = 1984).
const ENTRY_COUNT: usize = 480;
/// The count-info block's size in shipped files.
const COUNT_INFO_BYTES: usize = 256;
const ID_SLOT_BYTES: usize = 64;

const COUNT_INFO_ENTRY: usize = 0;
const CANVAS_INFO_ENTRY: usize = 1;
const DEFORMER_IDS_ENTRY: usize = 11;
const DEFORMER_KEYFORM_BINDINGS_ENTRY: usize = 12;
const DEFORMER_PARENT_PART_INDICES_ENTRY: usize = 15;
const DEFORMER_PARENT_DEFORMER_INDICES_ENTRY: usize = 16;
const DEFORMER_TYPES_ENTRY: usize = 17;
const DEFORMER_SPECIFIC_INDICES_ENTRY: usize = 18;
const WARP_KEYFORM_BINDINGS_ENTRY: usize = 19;
const WARP_KEYFORM_BEGINS_ENTRY: usize = 20;
const WARP_KEYFORM_COUNTS_ENTRY: usize = 21;
const WARP_ROWS_ENTRY: usize = 23;
const WARP_COLS_ENTRY: usize = 24;
const ROTATION_KEYFORM_BINDINGS_ENTRY: usize = 25;
const ROTATION_KEYFORM_BEGINS_ENTRY: usize = 26;
const ROTATION_KEYFORM_COUNTS_ENTRY: usize = 27;
const ROTATION_BASE_ANGLES_ENTRY: usize = 28;
const PART_IDS_ENTRY: usize = 3;
const PART_BLOCK_ZERO_ENTRY: usize = 4;
const PART_KEYFORM_BEGINS_ENTRY: usize = 5;
const PART_BLOCK_ONES_A_ENTRY: usize = 6;
const PART_BLOCK_ONES_B_ENTRY: usize = 7;
const PART_BLOCK_ONES_C_ENTRY: usize = 8;
const PART_PARENT_INDICES_ENTRY: usize = 9;
const DRAWABLE_IDS_ENTRY: usize = 33;
const MESH_KEYFORM_BINDINGS_ENTRY: usize = 34;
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
const WARP_KEYFORM_OPACITIES_ENTRY: usize = 59;
const WARP_KEYFORM_RECORD_BEGINS_ENTRY: usize = 60;
const ROTATION_KEYFORM_OPACITIES_ENTRY: usize = 61;
const ROTATION_KEYFORM_ANGLES_ENTRY: usize = 62;
const ROTATION_KEYFORM_ORIGIN_XS_ENTRY: usize = 63;
const ROTATION_KEYFORM_ORIGIN_YS_ENTRY: usize = 64;
const ROTATION_KEYFORM_SCALES_ENTRY: usize = 65;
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
const GLUE_FOLLOWER_INDICES_ENTRY: usize = 94;
const GLUE_TARGET_INDICES_ENTRY: usize = 95;
const GLUE_PAIR_BEGINS_ENTRY: usize = 96;
const GLUE_PAIR_COUNTS_ENTRY: usize = 97;
const GLUE_WEIGHTS_ENTRY: usize = 98;
const GLUE_PAIR_INDICES_ENTRY: usize = 99;
const GLUE_INTENSITIES_ENTRY: usize = 100;

fn i32_bytes(values: &[i32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn f32_bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn u16_bytes(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn id_table_bytes(ids: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(ids.len() * ID_SLOT_BYTES);
    for id in ids {
        let mut slot = [0_u8; ID_SLOT_BYTES];
        slot[..id.len()].copy_from_slice(id.as_bytes());
        out.extend_from_slice(&slot);
    }
    out
}

/// The keyform-binding table entry for an axis list:
/// the existing entry when an identical list is already
/// present (binding 0, the empty list, is pre-seeded by
/// the caller), else a new entry appended in first-use
/// order.
fn keyform_binding_index(table: &mut Vec<Vec<i32>>, axes: &[i32]) -> i32 {
    if let Some(at) = table.iter().position(|existing| existing == axes) {
        return at as i32;
    }
    table.push(axes.to_vec());
    (table.len() - 1) as i32
}

/// Permute keyforms from the spec order (first-listed
/// axis slowest) into the format's stored order
/// (first-listed axis fastest), given the axes' key
/// counts in axis order. Zero or one axis: the identity.
fn stored_keyform_order<T: Clone>(keyforms: &[T], key_counts: &[usize]) -> Vec<T> {
    if key_counts.len() <= 1 {
        return keyforms.to_vec();
    }
    let mut stored = keyforms.to_vec();
    for (spec_index, keyform) in keyforms.iter().enumerate() {
        let mut rest = spec_index;
        let mut stored_index = 0_usize;
        let mut fastest_stride = 1_usize;
        for (axis, count) in key_counts.iter().enumerate() {
            let slowest_stride: usize = key_counts[axis + 1..].iter().product();
            let digit = rest / slowest_stride;
            rest -= digit * slowest_stride;
            stored_index += digit * fastest_stride;
            fastest_stride *= count;
        }
        stored[stored_index] = keyform.clone();
    }
    stored
}

/// Build the moc3 bytes for a validated spec.
pub fn build_moc3(spec: &Spec) -> Vec<u8> {
    let part_count = spec.parts.len();
    let parameter_count = spec.parameters.len();
    let drawable_count = spec.drawables.len();
    // The shipped deformer/keyform-binding layer is
    // emitted exactly when the spec names deformers; the
    // glue layer exactly when it names glue.
    let shipped = !spec.deformers.is_empty();
    let has_glue = !spec.glues.is_empty();

    // Per-drawable derived tables.
    let mut vertex_counts: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut uv_begins: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut index_begins: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut index_counts: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut mask_begins: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut mask_counts: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut keyform_begins: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut keyform_counts: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut all_uvs: Vec<f32> = Vec::new();
    let mut all_indices: Vec<i16> = Vec::new();
    let mut all_masks: Vec<i32> = Vec::new();
    let mut keyform_opacities: Vec<f32> = Vec::new();
    let mut keyform_draw_orders: Vec<f32> = Vec::new();
    let mut keyform_position_begins: Vec<i32> = Vec::new();
    let mut keyform_positions: Vec<f32> = Vec::new();
    // Entry 71 opens with the warp keyform grids
    // (shipped path only): each grid in stored order,
    // zero-padded to a multiple of 16 floats; entry 60
    // records each grid's begin and entry 59 its opacity.
    // The mesh keyform positions follow, so the mesh
    // position begins below pick up the prefix by
    // construction.
    let mut warp_keyform_opacities: Vec<f32> = Vec::new();
    let mut warp_keyform_record_begins: Vec<i32> = Vec::new();
    if shipped {
        for deformer in spec.deformers.iter().filter(|deformer| deformer.is_warp()) {
            let key_counts: Vec<usize> = deformer
                .bindings
                .iter()
                .map(|binding| binding.keys.len())
                .collect();
            for keyform in stored_keyform_order(&deformer.warp_keyforms, &key_counts) {
                warp_keyform_record_begins.push(keyform_positions.len() as i32);
                warp_keyform_opacities.push(keyform.opacity);
                keyform_positions.extend_from_slice(&keyform.grid);
                while keyform_positions.len() % 16 != 0 {
                    keyform_positions.push(0.0);
                }
            }
        }
    }
    for (drawable_index, drawable) in spec.drawables.iter().enumerate() {
        vertex_counts.push((drawable.uvs.len() / 2) as i32);
        uv_begins.push(all_uvs.len() as i32);
        all_uvs.extend_from_slice(&drawable.uvs);
        index_begins.push(all_indices.len() as i32);
        index_counts.push(drawable.indices.len() as i32);
        all_indices.extend(drawable.indices.iter().map(|index| *index as i16));
        mask_begins.push(all_masks.len() as i32);
        mask_counts.push(drawable.masks.len() as i32);
        all_masks.extend_from_slice(&drawable.masks);
        keyform_begins.push(keyform_opacities.len() as i32);
        keyform_counts.push(drawable.keyforms.len() as i32);
        // Shipped path: keyforms are stored first-listed
        // axis fastest; the flat form keeps the spec order.
        let keyform_refs: Vec<&KeyformSpec> = drawable.keyforms.iter().collect();
        let ordered: Vec<&KeyformSpec> = if shipped {
            let key_counts: Vec<usize> = spec
                .bindings
                .iter()
                .filter(|binding| binding.drawable == drawable_index)
                .map(|binding| binding.keys.len())
                .collect();
            stored_keyform_order(&keyform_refs, &key_counts)
        } else {
            keyform_refs
        };
        for keyform in ordered {
            keyform_position_begins.push(keyform_positions.len() as i32);
            keyform_positions.extend_from_slice(&keyform.positions);
            keyform_opacities.push(keyform.opacity);
            keyform_draw_orders.push(keyform.draw_order);
        }
    }

    // Bindings flattened in parameter order (the reader's
    // partition check walks the per-parameter ranges). Keys
    // flatten in the same order: entry 75 is each binding's
    // begin into entry 77's key array. Shipped path: the
    // array is unified — each parameter's mesh bindings
    // (spec order) followed by its deformer bindings (spec
    // order) — because the keyform-binding layer indexes
    // this one array; the unified index of every spec
    // binding is recorded for the axis tables below.
    let mut binding_begins: Vec<i32> = Vec::with_capacity(parameter_count);
    let mut binding_counts: Vec<i32> = Vec::with_capacity(parameter_count);
    let mut binding_targets: Vec<i32> = Vec::new();
    let mut binding_keyform_begins: Vec<i32> = Vec::new();
    let mut binding_key_begins: Vec<i32> = Vec::new();
    let mut binding_key_counts: Vec<i32> = Vec::new();
    let mut binding_keys: Vec<f32> = Vec::new();
    let mut mesh_binding_unified = vec![0_i32; spec.bindings.len()];
    let mut deformer_binding_unified: Vec<Vec<i32>> = spec
        .deformers
        .iter()
        .map(|deformer| vec![0_i32; deformer.bindings.len()])
        .collect();
    for parameter in 0..parameter_count {
        binding_begins.push(binding_targets.len() as i32);
        let mut count = 0_i32;
        for (at, binding) in spec
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, binding)| binding.parameter == parameter)
        {
            mesh_binding_unified[at] = binding_targets.len() as i32;
            binding_targets.push(binding.drawable as i32);
            binding_keyform_begins.push(keyform_begins[binding.drawable]);
            binding_key_begins.push(binding_keys.len() as i32);
            binding_key_counts.push(binding.keys.len() as i32);
            binding_keys.extend_from_slice(&binding.keys);
            count += 1;
        }
        if shipped {
            for (deformer_at, deformer) in spec.deformers.iter().enumerate() {
                for (binding_at, binding) in deformer
                    .bindings
                    .iter()
                    .enumerate()
                    .filter(|(_, binding)| binding.parameter == parameter)
                {
                    deformer_binding_unified[deformer_at][binding_at] =
                        binding_targets.len() as i32;
                    // Entries 72/73 carry the keyform-binding
                    // layer in the shipped layout; the flat
                    // readings of those slots are not emitted
                    // for deformer bindings.
                    binding_targets.push(0);
                    binding_keyform_begins.push(0);
                    binding_key_begins.push(binding_keys.len() as i32);
                    binding_key_counts.push(binding.keys.len() as i32);
                    binding_keys.extend_from_slice(&binding.keys);
                    count += 1;
                }
            }
        }
        binding_counts.push(count);
    }

    // The keyform-binding layer (shipped path only):
    // binding 0 is the empty binding; identical axis lists
    // share one entry. An object's axes are its bindings'
    // unified indices in the order the spec lists them.
    let mut keyform_binding_table: Vec<Vec<i32>> = vec![Vec::new()];
    let mut mesh_keyform_bindings: Vec<i32> = vec![0; drawable_count];
    let mut deformer_keyform_bindings: Vec<i32> = vec![0; spec.deformers.len()];
    if shipped {
        for index in 0..drawable_count {
            let axes: Vec<i32> = spec
                .bindings
                .iter()
                .enumerate()
                .filter(|(_, binding)| binding.drawable == index)
                .map(|(at, _)| mesh_binding_unified[at])
                .collect();
            mesh_keyform_bindings[index] =
                keyform_binding_index(&mut keyform_binding_table, &axes);
        }
        for (index, _) in spec.deformers.iter().enumerate() {
            let axes = deformer_binding_unified[index].clone();
            deformer_keyform_bindings[index] =
                keyform_binding_index(&mut keyform_binding_table, &axes);
        }
    }
    let keyform_binding_indices: Vec<i32> = keyform_binding_table
        .iter()
        .flat_map(|axes| axes.iter().copied())
        .collect();
    let mut keyform_binding_begins: Vec<i32> = Vec::with_capacity(keyform_binding_table.len());
    let mut keyform_binding_counts: Vec<i32> = Vec::with_capacity(keyform_binding_table.len());
    {
        let mut cursor = 0_i32;
        for axes in &keyform_binding_table {
            keyform_binding_begins.push(cursor);
            keyform_binding_counts.push(axes.len() as i32);
            cursor += axes.len() as i32;
        }
    }

    // Deformer tables (shipped path only), in deformer
    // order; the class views are in per-class ordinal
    // order, and the rotation keyform arrays hold the
    // keyforms in stored order.
    let deformer_ids: Vec<String> = spec
        .deformers
        .iter()
        .map(|deformer| deformer.id.clone())
        .collect();
    let mut deformer_parent_parts: Vec<i32> = Vec::new();
    let mut deformer_parent_deformers: Vec<i32> = Vec::new();
    let mut deformer_types: Vec<i32> = Vec::new();
    let mut deformer_specifics: Vec<i32> = Vec::new();
    let mut warp_keyform_bindings: Vec<i32> = Vec::new();
    let mut warp_keyform_begins: Vec<i32> = Vec::new();
    let mut warp_keyform_counts: Vec<i32> = Vec::new();
    let mut warp_rows: Vec<i32> = Vec::new();
    let mut warp_cols: Vec<i32> = Vec::new();
    let mut rotation_keyform_bindings: Vec<i32> = Vec::new();
    let mut rotation_keyform_begins: Vec<i32> = Vec::new();
    let mut rotation_keyform_counts: Vec<i32> = Vec::new();
    let mut rotation_base_angles: Vec<f32> = Vec::new();
    let mut rotation_opacities: Vec<f32> = Vec::new();
    let mut rotation_angles: Vec<f32> = Vec::new();
    let mut rotation_origin_xs: Vec<f32> = Vec::new();
    let mut rotation_origin_ys: Vec<f32> = Vec::new();
    let mut rotation_scales: Vec<f32> = Vec::new();
    if shipped {
        let mut warp_cursor = 0_i32;
        let mut rotation_cursor = 0_i32;
        for (index, deformer) in spec.deformers.iter().enumerate() {
            deformer_parent_parts.push(deformer.parent_part);
            deformer_parent_deformers.push(deformer.parent_deformer);
            if deformer.is_warp() {
                deformer_types.push(0);
                deformer_specifics.push(warp_keyform_bindings.len() as i32);
                warp_keyform_bindings.push(deformer_keyform_bindings[index]);
                warp_keyform_begins.push(warp_cursor);
                warp_keyform_counts.push(deformer.warp_keyforms.len() as i32);
                warp_cursor += deformer.warp_keyforms.len() as i32;
                warp_rows.push(deformer.rows);
                warp_cols.push(deformer.cols);
            } else {
                deformer_types.push(1);
                deformer_specifics.push(rotation_keyform_bindings.len() as i32);
                rotation_keyform_bindings.push(deformer_keyform_bindings[index]);
                rotation_keyform_begins.push(rotation_cursor);
                rotation_keyform_counts.push(deformer.rotation_keyforms.len() as i32);
                rotation_cursor += deformer.rotation_keyforms.len() as i32;
                rotation_base_angles.push(deformer.base_angle);
                let key_counts: Vec<usize> = deformer
                    .bindings
                    .iter()
                    .map(|binding| binding.keys.len())
                    .collect();
                for keyform in stored_keyform_order(&deformer.rotation_keyforms, &key_counts) {
                    rotation_opacities.push(keyform.opacity);
                    rotation_angles.push(keyform.angle);
                    rotation_origin_xs.push(keyform.origin_x);
                    rotation_origin_ys.push(keyform.origin_y);
                    rotation_scales.push(keyform.scale);
                }
            }
        }
    }
    let warp_count = warp_keyform_bindings.len();
    let rotation_count = rotation_keyform_bindings.len();
    let rotation_keyform_total = rotation_angles.len();

    // Glue tables: pair begins/counts are in u16 units
    // (two per pair); each pair's weights are the target
    // weight and the follower's own 1 − target weight.
    let glue_ids: Vec<String> = spec.glues.iter().map(|glue| glue.id.clone()).collect();
    let mut glue_followers: Vec<i32> = Vec::new();
    let mut glue_targets: Vec<i32> = Vec::new();
    let mut glue_pair_begins: Vec<i32> = Vec::new();
    let mut glue_pair_counts: Vec<i32> = Vec::new();
    let mut glue_weights: Vec<f32> = Vec::new();
    let mut glue_pair_indices: Vec<u16> = Vec::new();
    let mut glue_intensities: Vec<f32> = Vec::new();
    {
        let mut pair_cursor = 0_i32;
        for glue in &spec.glues {
            glue_followers.push(glue.drawable as i32);
            glue_targets.push(glue.target as i32);
            glue_pair_begins.push(pair_cursor * 2);
            glue_pair_counts.push((glue.pairs.len() * 2) as i32);
            pair_cursor += glue.pairs.len() as i32;
            glue_intensities.push(glue.intensity);
            for pair in &glue.pairs {
                glue_weights.push(pair.target_weight);
                glue_weights.push(1.0 - pair.target_weight);
                glue_pair_indices.push(pair.vertex as u16);
                glue_pair_indices.push(pair.target_vertex as u16);
            }
        }
    }

    // Draw-order groups flattened.
    let mut group_begins: Vec<i32> = Vec::new();
    let mut group_counts: Vec<i32> = Vec::new();
    let mut group_maximums: Vec<i32> = Vec::new();
    let mut group_minimums: Vec<i32> = Vec::new();
    let mut object_types: Vec<i32> = Vec::new();
    let mut object_indices: Vec<i32> = Vec::new();
    for group in &spec.draw_order_groups {
        group_begins.push(object_types.len() as i32);
        group_counts.push(group.objects.len() as i32);
        group_maximums.push(group.max);
        group_minimums.push(group.min);
        for object in &group.objects {
            object_types.push(if object.kind == "drawable" { 0 } else { 1 });
            object_indices.push(object.index);
        }
    }

    let part_ids: Vec<String> = spec.parts.iter().map(|part| part.id.clone()).collect();
    let parameter_ids: Vec<String> = spec
        .parameters
        .iter()
        .map(|parameter| parameter.id.clone())
        .collect();
    let drawable_ids: Vec<String> = spec
        .drawables
        .iter()
        .map(|drawable| drawable.id.clone())
        .collect();

    let mut sections: Vec<(usize, Vec<u8>)> = vec![
        (
            CANVAS_INFO_ENTRY,
            f32_bytes(&[
                spec.canvas.pixels_per_unit,
                spec.canvas.width / 2.0,
                spec.canvas.height / 2.0,
                spec.canvas.width,
                spec.canvas.height,
            ]),
        ),
        (PART_IDS_ENTRY, id_table_bytes(&part_ids)),
        (PART_BLOCK_ZERO_ENTRY, i32_bytes(&vec![0; part_count])),
        (
            PART_KEYFORM_BEGINS_ENTRY,
            i32_bytes(&(0..part_count as i32).collect::<Vec<_>>()),
        ),
        (PART_BLOCK_ONES_A_ENTRY, i32_bytes(&vec![1; part_count])),
        (PART_BLOCK_ONES_B_ENTRY, i32_bytes(&vec![1; part_count])),
        (PART_BLOCK_ONES_C_ENTRY, i32_bytes(&vec![1; part_count])),
        (
            PART_PARENT_INDICES_ENTRY,
            i32_bytes(
                &spec
                    .parts
                    .iter()
                    .map(|part| part.parent)
                    .collect::<Vec<_>>(),
            ),
        ),
        (DRAWABLE_IDS_ENTRY, id_table_bytes(&drawable_ids)),
        (MESH_KEYFORM_BEGINS_ENTRY, i32_bytes(&keyform_begins)),
        (MESH_KEYFORM_COUNTS_ENTRY, i32_bytes(&keyform_counts)),
        (
            MESH_PARENT_PART_INDICES_ENTRY,
            i32_bytes(&spec.drawables.iter().map(|d| d.part).collect::<Vec<_>>()),
        ),
        (
            MESH_PARENT_DEFORMER_INDICES_ENTRY,
            i32_bytes(
                &spec
                    .drawables
                    .iter()
                    .map(|drawable| drawable.parent_deformer)
                    .collect::<Vec<_>>(),
            ),
        ),
        (
            MESH_TEXTURE_NUMBERS_ENTRY,
            i32_bytes(&spec.drawables.iter().map(|d| d.texture).collect::<Vec<_>>()),
        ),
        (
            DRAWABLE_FLAGS_ENTRY,
            spec.drawables.iter().map(|d| d.flags).collect::<Vec<_>>(),
        ),
        (MESH_VERTEX_COUNTS_ENTRY, i32_bytes(&vertex_counts)),
        (MESH_UV_BEGIN_INDICES_ENTRY, i32_bytes(&uv_begins)),
        (
            MESH_POSITION_INDEX_BEGIN_INDICES_ENTRY,
            i32_bytes(&index_begins),
        ),
        (MESH_POSITION_INDEX_COUNTS_ENTRY, i32_bytes(&index_counts)),
        (MESH_MASK_BEGIN_INDICES_ENTRY, i32_bytes(&mask_begins)),
        (MESH_MASK_COUNTS_ENTRY, i32_bytes(&mask_counts)),
        (PARAMETER_IDS_ENTRY, id_table_bytes(&parameter_ids)),
        (
            PARAMETER_MAXIMA_ENTRY,
            f32_bytes(&spec.parameters.iter().map(|p| p.max).collect::<Vec<_>>()),
        ),
        (
            PARAMETER_MINIMA_ENTRY,
            f32_bytes(&spec.parameters.iter().map(|p| p.min).collect::<Vec<_>>()),
        ),
        (
            PARAMETER_DEFAULTS_ENTRY,
            f32_bytes(
                &spec
                    .parameters
                    .iter()
                    .map(|p| p.default)
                    .collect::<Vec<_>>(),
            ),
        ),
        (PARAM_BINDING_BEGINS_ENTRY, i32_bytes(&binding_begins)),
        (PARAM_BINDING_COUNTS_ENTRY, i32_bytes(&binding_counts)),
        (MESH_KEYFORM_OPACITIES_ENTRY, f32_bytes(&keyform_opacities)),
        (
            MESH_KEYFORM_DRAW_ORDERS_ENTRY,
            f32_bytes(&keyform_draw_orders),
        ),
        (
            MESH_KEYFORM_POSITION_BEGINS_ENTRY,
            i32_bytes(&keyform_position_begins),
        ),
        (KEYFORM_POSITIONS_ENTRY, f32_bytes(&keyform_positions)),
        (BINDING_TARGET_INDICES_ENTRY, i32_bytes(&binding_targets)),
        (
            BINDING_KEYFORM_BEGINS_ENTRY,
            i32_bytes(&binding_keyform_begins),
        ),
        (BINDING_KEY_BEGINS_ENTRY, i32_bytes(&binding_key_begins)),
        (BINDING_KEY_COUNTS_ENTRY, i32_bytes(&binding_key_counts)),
        (BINDING_KEYS_ENTRY, f32_bytes(&binding_keys)),
        (UVS_ENTRY, f32_bytes(&all_uvs)),
        (
            POSITION_INDICES_ENTRY,
            all_indices
                .iter()
                .flat_map(|index| index.to_le_bytes())
                .collect(),
        ),
        (DRAWABLE_MASKS_ENTRY, i32_bytes(&all_masks)),
        (
            DRAW_ORDER_GROUP_OBJECT_BEGINS_ENTRY,
            i32_bytes(&group_begins),
        ),
        (
            DRAW_ORDER_GROUP_OBJECT_COUNTS_ENTRY,
            i32_bytes(&group_counts),
        ),
        (DRAW_ORDER_GROUP_MAXIMUMS_ENTRY, i32_bytes(&group_maximums)),
        (DRAW_ORDER_GROUP_MINIMUMS_ENTRY, i32_bytes(&group_minimums)),
        (DRAW_ORDER_OBJECT_TYPES_ENTRY, i32_bytes(&object_types)),
        (DRAW_ORDER_OBJECT_INDICES_ENTRY, i32_bytes(&object_indices)),
    ];
    if shipped {
        sections.push((DEFORMER_IDS_ENTRY, id_table_bytes(&deformer_ids)));
        sections.push((
            DEFORMER_KEYFORM_BINDINGS_ENTRY,
            i32_bytes(&deformer_keyform_bindings),
        ));
        sections.push((
            DEFORMER_PARENT_PART_INDICES_ENTRY,
            i32_bytes(&deformer_parent_parts),
        ));
        sections.push((
            DEFORMER_PARENT_DEFORMER_INDICES_ENTRY,
            i32_bytes(&deformer_parent_deformers),
        ));
        sections.push((DEFORMER_TYPES_ENTRY, i32_bytes(&deformer_types)));
        sections.push((
            DEFORMER_SPECIFIC_INDICES_ENTRY,
            i32_bytes(&deformer_specifics),
        ));
        sections.push((
            WARP_KEYFORM_BINDINGS_ENTRY,
            i32_bytes(&warp_keyform_bindings),
        ));
        sections.push((WARP_KEYFORM_BEGINS_ENTRY, i32_bytes(&warp_keyform_begins)));
        sections.push((WARP_KEYFORM_COUNTS_ENTRY, i32_bytes(&warp_keyform_counts)));
        sections.push((WARP_ROWS_ENTRY, i32_bytes(&warp_rows)));
        sections.push((WARP_COLS_ENTRY, i32_bytes(&warp_cols)));
        sections.push((
            ROTATION_KEYFORM_BINDINGS_ENTRY,
            i32_bytes(&rotation_keyform_bindings),
        ));
        sections.push((
            ROTATION_KEYFORM_BEGINS_ENTRY,
            i32_bytes(&rotation_keyform_begins),
        ));
        sections.push((
            ROTATION_KEYFORM_COUNTS_ENTRY,
            i32_bytes(&rotation_keyform_counts),
        ));
        sections.push((
            ROTATION_BASE_ANGLES_ENTRY,
            f32_bytes(&rotation_base_angles),
        ));
        sections.push((
            MESH_KEYFORM_BINDINGS_ENTRY,
            i32_bytes(&mesh_keyform_bindings),
        ));
        sections.push((
            WARP_KEYFORM_OPACITIES_ENTRY,
            f32_bytes(&warp_keyform_opacities),
        ));
        sections.push((
            WARP_KEYFORM_RECORD_BEGINS_ENTRY,
            i32_bytes(&warp_keyform_record_begins),
        ));
        sections.push((
            ROTATION_KEYFORM_OPACITIES_ENTRY,
            f32_bytes(&rotation_opacities),
        ));
        sections.push((ROTATION_KEYFORM_ANGLES_ENTRY, f32_bytes(&rotation_angles)));
        sections.push((
            ROTATION_KEYFORM_ORIGIN_XS_ENTRY,
            f32_bytes(&rotation_origin_xs),
        ));
        sections.push((
            ROTATION_KEYFORM_ORIGIN_YS_ENTRY,
            f32_bytes(&rotation_origin_ys),
        ));
        sections.push((ROTATION_KEYFORM_SCALES_ENTRY, f32_bytes(&rotation_scales)));
        // Entries 66/67 are read as all-zero by the reader.
        sections.push((
            ROTATION_KEYFORM_FIELD_66_ENTRY,
            f32_bytes(&vec![0.0; rotation_keyform_total]),
        ));
        sections.push((
            ROTATION_KEYFORM_FIELD_67_ENTRY,
            f32_bytes(&vec![0.0; rotation_keyform_total]),
        ));
        // Entries 72/73 in the shipped layout carry the
        // keyform-binding layer (axis table and per-binding
        // begins), replacing the flat readings pushed above;
        // entry 74 carries the per-binding axis counts.
        for (entry, bytes) in sections.iter_mut() {
            match *entry {
                BINDING_TARGET_INDICES_ENTRY => {
                    *bytes = i32_bytes(&keyform_binding_indices);
                }
                BINDING_KEYFORM_BEGINS_ENTRY => {
                    *bytes = i32_bytes(&keyform_binding_begins);
                }
                _ => {}
            }
        }
        sections.push((
            KEYFORM_BINDING_COUNTS_ENTRY,
            i32_bytes(&keyform_binding_counts),
        ));
    }
    if has_glue {
        sections.push((GLUE_IDS_ENTRY, id_table_bytes(&glue_ids)));
        sections.push((GLUE_FOLLOWER_INDICES_ENTRY, i32_bytes(&glue_followers)));
        sections.push((GLUE_TARGET_INDICES_ENTRY, i32_bytes(&glue_targets)));
        sections.push((GLUE_PAIR_BEGINS_ENTRY, i32_bytes(&glue_pair_begins)));
        sections.push((GLUE_PAIR_COUNTS_ENTRY, i32_bytes(&glue_pair_counts)));
        sections.push((GLUE_WEIGHTS_ENTRY, f32_bytes(&glue_weights)));
        sections.push((GLUE_PAIR_INDICES_ENTRY, u16_bytes(&glue_pair_indices)));
        sections.push((GLUE_INTENSITIES_ENTRY, f32_bytes(&glue_intensities)));
    }
    sections.sort_by_key(|(entry, _)| *entry);

    // Count info: the reader-verified fields carry the spec's
    // true totals; field 6 is the part count and field 8 the
    // rotation-keyform total; every other unverified field
    // is 0 (named in the crate contract).
    let mut counts = [0_i32; 32];
    counts[0] = part_count as i32;
    counts[4] = drawable_count as i32;
    counts[5] = parameter_count as i32;
    counts[6] = part_count as i32;
    counts[9] = keyform_opacities.len() as i32;
    counts[10] = keyform_positions.len() as i32;
    counts[13] = binding_targets.len() as i32;
    counts[15] = all_uvs.len() as i32;
    counts[16] = all_indices.len() as i32;
    counts[17] = all_masks.len() as i32;
    counts[18] = spec.draw_order_groups.len() as i32;
    counts[19] = object_types.len() as i32;
    if shipped {
        counts[1] = spec.deformers.len() as i32;
        counts[2] = warp_count as i32;
        counts[3] = rotation_count as i32;
        counts[7] = warp_keyform_opacities.len() as i32;
        counts[8] = rotation_keyform_total as i32;
        counts[11] = keyform_binding_indices.len() as i32;
        counts[12] = keyform_binding_table.len() as i32;
        counts[14] = binding_keys.len() as i32;
    }
    if has_glue {
        counts[20] = spec.glues.len() as i32;
        counts[21] = glue_pair_indices.len() as i32;
        counts[22] = spec.glues.len() as i32;
    }

    let count_info_at = 64 + ENTRY_COUNT * 4;
    let mut offsets = vec![0_u32; ENTRY_COUNT];
    offsets[COUNT_INFO_ENTRY] = count_info_at as u32;
    let mut cursor = count_info_at + COUNT_INFO_BYTES;
    let mut placed: Vec<(usize, Vec<u8>)> = Vec::with_capacity(sections.len());
    for (entry, bytes) in sections {
        cursor = cursor.next_multiple_of(4);
        offsets[entry] = cursor as u32;
        cursor += bytes.len();
        placed.push((entry, bytes));
    }
    let total = cursor;
    for offset in offsets.iter_mut() {
        if *offset == 0 {
            *offset = total as u32;
        }
    }

    let mut out = vec![0_u8; total];
    out[..4].copy_from_slice(b"MOC3");
    out[4] = 5; // version 5 — the only layout the reader verifies
    out[5] = 0; // little-endian flag
    for (index, offset) in offsets.iter().enumerate() {
        out[64 + index * 4..64 + index * 4 + 4].copy_from_slice(&offset.to_le_bytes());
    }
    for (index, count) in counts.iter().enumerate() {
        out[count_info_at + index * 4..count_info_at + index * 4 + 4]
            .copy_from_slice(&count.to_le_bytes());
    }
    for (entry, bytes) in &placed {
        let at = offsets[*entry] as usize;
        out[at..at + bytes.len()].copy_from_slice(bytes);
    }
    out
}

/// The model3.json document (Version 3) for a spec.
pub fn build_model3(spec: &Spec) -> Value {
    let mut refs = Map::new();
    refs.insert("Moc".to_string(), json!(format!("{}.moc3", spec.name)));
    refs.insert("Textures".to_string(), json!(spec.textures));
    if spec.physics.is_some() {
        refs.insert(
            "Physics".to_string(),
            json!(format!("{}.physics3.json", spec.name)),
        );
    }
    if !spec.expressions.is_empty() {
        let entries: Vec<Value> = spec
            .expressions
            .iter()
            .map(|expression| json!({"Name": expression.name, "File": expression.file}))
            .collect();
        refs.insert("Expressions".to_string(), json!(entries));
    }
    if !spec.motions.is_empty() {
        let mut groups = Map::new();
        for motion in &spec.motions {
            let group = motion.group.as_deref().unwrap_or("Idle");
            groups
                .entry(group.to_string())
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .expect("motion group is an array")
                .push(json!({"File": motion.file}));
        }
        refs.insert("Motions".to_string(), Value::Object(groups));
    }
    let mut groups = Vec::new();
    if !spec.groups.eye_blink.is_empty() {
        groups
            .push(json!({"Target": "Parameter", "Name": "EyeBlink", "Ids": spec.groups.eye_blink}));
    }
    if !spec.groups.lip_sync.is_empty() {
        groups.push(json!({"Target": "Parameter", "Name": "LipSync", "Ids": spec.groups.lip_sync}));
    }
    let mut doc = Map::new();
    doc.insert("Version".to_string(), json!(3));
    doc.insert("FileReferences".to_string(), Value::Object(refs));
    if !groups.is_empty() {
        doc.insert("Groups".to_string(), json!(groups));
    }
    Value::Object(doc)
}

/// Write the whole model set for a validated spec into an
/// empty directory (created when missing). Returns the
/// (file name, byte count) list written. Everything is built
/// in memory before the directory is touched: a spec that
/// fails validation writes nothing.
pub fn write_model_set(spec: &Spec, out_dir: &Path) -> Result<Vec<(String, usize)>> {
    spec.validate()?;
    let moc3 = build_moc3(spec);
    let model3 = build_model3(spec);

    std::fs::create_dir_all(out_dir)?;
    if std::fs::read_dir(out_dir)?.next().is_some() {
        return Err(Live2dError::invalid_spec(
            "output_dir must be empty (a model write is atomic per call)",
        ));
    }
    let mut written = Vec::new();
    let mut write_file = |name: &str, bytes: &[u8]| -> Result<()> {
        std::fs::write(out_dir.join(name), bytes)?;
        written.push((name.to_string(), bytes.len()));
        Ok(())
    };
    write_file(&format!("{}.moc3", spec.name), &moc3)?;
    write_file(
        &format!("{}.model3.json", spec.name),
        serde_json::to_string_pretty(&model3)?.as_bytes(),
    )?;
    if let Some(physics) = &spec.physics {
        write_file(
            &format!("{}.physics3.json", spec.name),
            serde_json::to_string_pretty(physics)?.as_bytes(),
        )?;
    }
    for companion in spec.motions.iter().chain(spec.expressions.iter()) {
        write_file(
            &companion.file,
            serde_json::to_string_pretty(&companion.document)?.as_bytes(),
        )?;
    }
    Ok(written)
}
