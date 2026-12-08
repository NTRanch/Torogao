//! Sprite bindings: runtime cell resolution for atlas sprite
//! sheets, mirroring the lumen extract's semantics
//! (consumer-coverage census class 5, 2026-12-08).
//!
//! A sprite binding (estate `EXT_SECT` extension
//! `ai.qompass.torogao.sprites`, parsed in `crate::inp`) ties a
//! node to an atlas sheet: the sheet is a grid of `columns`
//! columns over `cells` cells, and the binding's cell parameter's
//! x component selects the cell shown at a frame. Selection is a
//! pure function of the frame's parameter values, like swap-group
//! visibility: seeking to a frame reproduces its selections
//! exactly, and physics state never feeds it.
//!
//! Selection rule (the lumen rule, from `lumen-engine`'s
//! evaluator): the cell is the parameter's x value rounded to
//! the nearest integer, clamped into `0..cells`; a non-finite or
//! non-positive value selects cell 0.
//!
//! Cell rectangles follow the lumen renderer's grid math: rows
//! are `cells / columns`, the atlas image must divide exactly
//! into the grid, and cell `n` sits at column `n % columns`,
//! row `n / columns`, counting from the top-left, y down.
//! Torogao refuses a non-dividing grid at import (TRG-EXT-003,
//! in `crate::inp`) where lumen refuses it at render, so the
//! rectangle resolution here is total for any loaded binding;
//! it still refuses an atlas image whose pixel size does not
//! divide into the binding's grid, and a cell outside the grid.

use crate::error::RigError;

/// Maximum cells in one binding's atlas (the lumen bound).
pub const CELLS_MAX: u32 = 4096;
/// Maximum grid columns in one binding's atlas (the lumen
/// renderer's bound).
pub const COLUMNS_MAX: u32 = 1024;
/// Default cell count when a binding omits `cells` (the lumen
/// rig default).
pub const CELLS_DEFAULT: u32 = 24;

/// One sprite binding's evaluated cell selection for a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteSelection {
    /// Node arena index the sprite rides.
    pub node: usize,
    /// Atlas path as declared in the binding.
    pub atlas: String,
    /// Selected cell index, in `0..cells` of the binding.
    pub cell: u32,
}

/// One atlas cell's pixel rectangle: origin at the atlas's
/// top-left corner, y down (the lumen renderer's convention).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    /// Left edge, in atlas pixels.
    pub x: u32,
    /// Top edge, in atlas pixels.
    pub y: u32,
    /// Cell width, in atlas pixels.
    pub width: u32,
    /// Cell height, in atlas pixels.
    pub height: u32,
}

/// Select the atlas cell for one binding at one frame: the
/// parameter's x `value` rounded to the nearest integer and
/// clamped into `0..cells`; a non-finite or non-positive value
/// selects cell 0. `cells` is the binding's cell count, in
/// `1..=CELLS_MAX` (checked at import).
pub fn select_cell(value: f32, cells: u32) -> u32 {
    debug_assert!(
        (1..=CELLS_MAX).contains(&cells),
        "cells {cells} out of range"
    );
    if value.is_finite() && value > 0.0 {
        (value.round() as u32).min(cells - 1)
    } else {
        0
    }
}

/// Resolve one cell's pixel rectangle in an atlas image of
/// `atlas_width` x `atlas_height` pixels, under a grid of
/// `columns` columns over `cells` cells.
///
/// # Errors
/// Returns `TRG-SPR-001` when the grid does not divide the
/// atlas image exactly, when `columns` does not divide `cells`,
/// or when `cell` is outside `0..cells` — the same refusal
/// class the lumen renderer raises (LMN-RND-003), so a caller
/// rasterizing a selection can refuse instead of sampling a
/// torn cell.
pub fn cell_rect(
    columns: u32,
    cells: u32,
    cell: u32,
    atlas_width: u32,
    atlas_height: u32,
) -> Result<CellRect, RigError> {
    let refuse = |why: String| RigError::new("TRG-SPR-001", why);
    if columns == 0 || columns > COLUMNS_MAX {
        return Err(refuse(format!(
            "grid columns {columns} is outside 1..={COLUMNS_MAX}"
        )));
    }
    if cells == 0 || cells % columns != 0 {
        return Err(refuse(format!(
            "grid of {columns} columns does not divide the binding's {cells} cells"
        )));
    }
    if cell >= cells {
        return Err(refuse(format!(
            "cell {cell} is outside the binding's {cells} cells"
        )));
    }
    let rows = cells / columns;
    if atlas_width == 0
        || atlas_height == 0
        || atlas_width % columns != 0
        || atlas_height % rows != 0
    {
        return Err(refuse(format!(
            "atlas image {atlas_width}x{atlas_height} does not divide into a \
             {columns}x{rows} grid"
        )));
    }
    let width = atlas_width / columns;
    let height = atlas_height / rows;
    Ok(CellRect {
        x: (cell % columns) * width,
        y: (cell / columns) * height,
        width,
        height,
    })
}
