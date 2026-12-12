//! The per-sample control word: texture selection and flags packed
//! into one `u32`.
//!
//! The bit layout is adopted from the studied design's published
//! control-map format (Terrain3D `doc/docs/controlmap_format.md`):
//!
//! | Field            | Bits  | Range |
//! |------------------|-------|-------|
//! | base texture id  | 27..31| 0..31 |
//! | overlay texture  | 22..26| 0..31 |
//! | blend            | 14..21| 0..255|
//! | UV rotation step | 10..13| 0..15 |
//! | UV scale index   | 7..9  | 0..7  |
//! | hole flag        | 2     | 0..1  |
//! | navigation flag  | 1     | 0..1  |
//! | autoshader flag  | 0     | 0..1  |
//!
//! Bits 3..6 and 28..31 of the studied layout are reserved there
//! and are written as zero here; decoding ignores them.

use crate::error::TerrainError;

/// Field values for one control word, before packing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlFields {
    /// Base texture id, 0..=31.
    pub base_texture: u32,
    /// Overlay texture id, 0..=31.
    pub overlay_texture: u32,
    /// Blend toward the overlay texture, 0..=255.
    pub blend: u32,
    /// UV rotation in 22.5-degree steps, 0..=15.
    pub uv_rotation_steps: u32,
    /// UV scale table index, 0..=7.
    pub uv_scale_index: u32,
    /// Hole: no terrain surface at this sample.
    pub hole: bool,
    /// Navigation: this sample is marked navigable.
    pub navigation: bool,
    /// Autoshader: texturing is derived, not painted.
    pub autoshader: bool,
}

impl Default for ControlFields {
    fn default() -> Self {
        ControlFields {
            base_texture: 0,
            overlay_texture: 0,
            blend: 0,
            uv_rotation_steps: 0,
            uv_scale_index: 0,
            hole: false,
            navigation: false,
            autoshader: true,
        }
    }
}

fn check(field: &'static str, given: u32, max: u32) -> Result<(), TerrainError> {
    if given > max {
        return Err(TerrainError::InvalidControlField { field, given, max });
    }
    Ok(())
}

/// Pack validated fields into a control word.
///
/// # Errors
/// [`TerrainError::InvalidControlField`] for the first field whose
/// value exceeds its bit-field range.
pub fn pack(fields: ControlFields) -> Result<u32, TerrainError> {
    check("base_texture", fields.base_texture, 31)?;
    check("overlay_texture", fields.overlay_texture, 31)?;
    check("blend", fields.blend, 255)?;
    check("uv_rotation_steps", fields.uv_rotation_steps, 15)?;
    check("uv_scale_index", fields.uv_scale_index, 7)?;
    let mut word = 0u32;
    word |= (fields.base_texture & 0x1F) << 27;
    word |= (fields.overlay_texture & 0x1F) << 22;
    word |= (fields.blend & 0xFF) << 14;
    word |= (fields.uv_rotation_steps & 0xF) << 10;
    word |= (fields.uv_scale_index & 0x7) << 7;
    word |= u32::from(fields.hole) << 2;
    word |= u32::from(fields.navigation) << 1;
    word |= u32::from(fields.autoshader);
    Ok(word)
}

/// Unpack a control word into its fields. Never fails: every bit
/// pattern is a valid word.
pub fn unpack(word: u32) -> ControlFields {
    ControlFields {
        base_texture: (word >> 27) & 0x1F,
        overlay_texture: (word >> 22) & 0x1F,
        blend: (word >> 14) & 0xFF,
        uv_rotation_steps: (word >> 10) & 0xF,
        uv_scale_index: (word >> 7) & 0x7,
        hole: (word >> 2) & 0x1 == 1,
        navigation: (word >> 1) & 0x1 == 1,
        autoshader: word & 0x1 == 1,
    }
}

/// Base texture id of a control word.
pub fn base_texture(word: u32) -> u32 {
    (word >> 27) & 0x1F
}

/// Whether the hole flag is set on a control word.
pub fn is_hole(word: u32) -> bool {
    (word >> 2) & 0x1 == 1
}

#[cfg(test)]
mod tests {
    use super::{ControlFields, pack, unpack};

    #[test]
    fn pack_unpack_round_trips() {
        let fields = ControlFields {
            base_texture: 17,
            overlay_texture: 3,
            blend: 200,
            uv_rotation_steps: 9,
            uv_scale_index: 5,
            hole: true,
            navigation: false,
            autoshader: true,
        };
        let word = pack(fields).expect("fields are in range");
        assert_eq!(unpack(word), fields);
    }

    #[test]
    fn pack_matches_the_studied_bit_layout() {
        // From the studied format table: base 1 -> bit 27,
        // overlay 1 -> bit 22, blend 1 -> bit 14, rotation 1 ->
        // bit 10, scale 1 -> bit 7, hole -> bit 2, nav -> bit 1,
        // auto -> bit 0.
        let fields = ControlFields {
            base_texture: 1,
            overlay_texture: 1,
            blend: 1,
            uv_rotation_steps: 1,
            uv_scale_index: 1,
            hole: true,
            navigation: true,
            autoshader: true,
        };
        let word = pack(fields).expect("fields are in range");
        let expected: u32 = (1 << 27) | (1 << 22) | (1 << 14) | (1 << 10) | (1 << 7) | 0b111;
        assert_eq!(word, expected);
    }

    #[test]
    fn pack_rejects_out_of_range_fields() {
        let fields = ControlFields {
            base_texture: 32,
            ..ControlFields::default()
        };
        assert!(pack(fields).is_err());
    }
}
