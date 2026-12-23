//! Tile-id decoding and passage, from the leg-3 corpus census
//! (see the leg-3 record). Tile size is 40x40 px (measured by seam
//! energy over the chip sheets, not the 32 px of other engines);
//! chip sheets are 8 cells wide.
//!
//! Id spaces (census over all 395 maps, 8,826,127 stored ids):
//! * `id < 0`: the `.mps` "no tiles stored" sentinel lives at the
//!   map level (leg 1 models it as `tiles: None`); a negative id
//!   inside a stored map is treated as empty.
//! * `0 <= id < 100,000`: a normal chip — the id is the index into
//!   the tileset's settings/graphic, row-major over 8 columns.
//! * `100,000`-family and `1,000,000`-family: autotiles,
//!   `id = family_base + index * 100,000 + pattern`, where the
//!   pattern is four decimal digits (one per quadrant, 0..=4).
//!   Pattern 0 is the empty cell — id 100,000 alone is 7.7M of the
//!   corpus's tiles. Anything outside these spaces is drawn as
//!   empty and never blocks.

/// Tile edge length in pixels.
pub const TILE_PX: i32 = 40;
/// Chip-sheet columns.
pub const CHIP_COLS: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKind {
    Empty,
    Chip(i64),
    Auto {
        family: i64,
        index: i64,
        pattern: i64,
    },
}

pub fn decode_tile(id: i64) -> TileKind {
    if id < 0 {
        return TileKind::Empty;
    }
    if id < 100_000 {
        return TileKind::Chip(id);
    }
    let (family, rest) = if id >= 1_000_000 {
        (1, id - 1_000_000)
    } else {
        (0, id - 100_000)
    };
    let index = rest / 100_000;
    let pattern = rest % 100_000;
    if pattern == 0 {
        return TileKind::Empty;
    }
    TileKind::Auto {
        family,
        index,
        pattern,
    }
}

/// Source pixel position of a chip cell in its sheet.
pub fn chip_cell(index: i64) -> (i32, i32) {
    (
        (index % CHIP_COLS) as i32 * TILE_PX,
        (index / CHIP_COLS) as i32 * TILE_PX,
    )
}

/// Passage under the leg-3 named approximation: a chip blocks iff
/// its tileset settings byte has the low bit set; autotiles never
/// block (their filled/edge distinction is a visual matter the
/// pattern alone does not settle); empty never blocks. Tile
/// *attribute* words (the second per-tile array) have no proven
/// passage semantics yet and are not consulted.
pub fn tile_passable(settings: &[i64], id: i64) -> bool {
    match decode_tile(id) {
        TileKind::Chip(index) => settings
            .get(index as usize)
            .map(|s| s & 1 == 0)
            .unwrap_or(true),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_spaces() {
        assert_eq!(decode_tile(-1), TileKind::Empty);
        assert_eq!(decode_tile(56), TileKind::Chip(56));
        assert_eq!(decode_tile(100_000), TileKind::Empty);
        assert_eq!(
            decode_tile(104_444),
            TileKind::Auto {
                family: 0,
                index: 0,
                pattern: 4444
            }
        );
        assert_eq!(
            decode_tile(404_444),
            TileKind::Auto {
                family: 0,
                index: 3,
                pattern: 4444
            }
        );
        assert_eq!(
            decode_tile(1_704_444),
            TileKind::Auto {
                family: 1,
                index: 7,
                pattern: 4444
            }
        );
        assert_eq!(decode_tile(1_600_000), TileKind::Empty);
    }

    #[test]
    fn passable_rule() {
        let settings = [0i64, 1, 14, 5];
        assert!(tile_passable(&settings, 0));
        assert!(!tile_passable(&settings, 1));
        assert!(tile_passable(&settings, 2)); // 14: low bit clear
        assert!(!tile_passable(&settings, 3)); // 5: low bit set
        assert!(tile_passable(&settings, 999)); // unlisted: pass
        assert!(tile_passable(&settings, 104_444)); // autotile: pass
    }
}
