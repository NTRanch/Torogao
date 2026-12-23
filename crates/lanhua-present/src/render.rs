//! Scene rendering: the map view (tile layers, event sprites,
//! the player marker, pictures), the message/choice UI, the title
//! screen, and the debug overlay. Everything renders from
//! `lanhua_runtime::State` plus the decoded bundle — the present
//! layer holds no game state of its own.
//!
//! Named reductions (leg 3; visual fidelity is leg 4's gate):
//! * Autotile cells: a pattern selects one cell of the autotile
//!   strip (full pattern 4444 -> the strip's middle cell); the
//!   per-quadrant composition WOLF performs is not reproduced.
//! * Event graphics: the sheet is read as a 3-column (frame) x
//!   4-row (direction) grid over the whole image — correct for
//!   standard charachips; multi-character sheets show the first
//!   character's grid. Cells are scaled into the 40 px tile.
//! * Pictures: drawn at the framebuffer's top-left, native size,
//!   shrunk only when wider than the view; the picture position
//!   operands (codes 220-224 family) are not yet interpreted.
//! * The player has no graphic (`Game.dat default_pc_graphic` is
//!   empty), so the player is a drawn diamond marker with a
//!   facing tick.

use lanhua_data::GameData;
use lanhua_data::model::MapData;
use lanhua_runtime::State;

use crate::assets::{ImageCache, data_path};
use crate::fb::{Framebuffer, Rect, Rgb};
use crate::font::TextDraw;
use crate::pages::active_page;
use crate::strings::StringTable;
use crate::tiles::{TILE_PX, TileKind, chip_cell, decode_tile};

pub const INK: Rgb = (232, 230, 240);
pub const DIM: Rgb = (150, 148, 170);
pub const ACCENT: Rgb = (255, 196, 64);
pub const PANEL: Rgb = (12, 12, 26);

/// Extra lines the app shows in the debug overlay (state hash,
/// last run, counters). Supplied by the caller so this crate stays
/// free of shell policy.
pub struct OverlayInfo<'a> {
    pub lines: &'a [String],
    /// Debug tag naming the language of the text on screen:
    /// "en" when an English translation is displayed, otherwise
    /// the source-language label (`lang_label`).
    pub message_tag: Option<String>,
}

pub struct Scene<'a> {
    pub data: &'a GameData,
    pub state: &'a State,
    pub images: &'a mut ImageCache,
    pub font: &'a TextDraw,
    pub strings: &'a StringTable,
    pub debug: bool,
    pub message: Option<&'a str>,
    pub choice_note: Option<(&'a [String], usize)>,
    pub overlay: OverlayInfo<'a>,
}

fn direction_row(direction: i64) -> i32 {
    // Numpad-style directions (census: 2 down, 4 left, 6 right,
    // 8 up; diagonals fold to their vertical component).
    match direction {
        4 => 1,
        6 => 2,
        7..=9 => 3,
        _ => 0,
    }
}

fn facing_delta(facing: i64) -> (i32, i32) {
    match facing {
        4 => (-1, 0),
        6 => (1, 0),
        8 => (0, -1),
        _ => (0, 1),
    }
}

pub fn render_map(fb: &mut Framebuffer, scene: &mut Scene) {
    fb.clear((8, 8, 14));
    let Some(map_id) = scene.state.current_map else {
        scene.font.draw(fb, 24, 24, 20.0, DIM, "(no current map)");
        return;
    };
    let Some(map) = scene.data.maps.get(map_id as usize) else {
        scene
            .font
            .draw(fb, 24, 24, 20.0, DIM, &format!("(map {map_id} absent)"));
        return;
    };
    let tileset = scene.data.tilesets.tilesets.get(map.tileset_id as usize);
    let (mw, mh) = (map.width as i32, map.height as i32);
    let px = scene.state.player_x as i32;
    let py = scene.state.player_y as i32;
    // Camera: centre the player, clamped to the map.
    let cam_x = (px * TILE_PX + TILE_PX / 2 - fb.width as i32 / 2)
        .clamp(0, (mw * TILE_PX - fb.width as i32).max(0));
    let cam_y = (py * TILE_PX + TILE_PX / 2 - fb.height as i32 / 2)
        .clamp(0, (mh * TILE_PX - fb.height as i32).max(0));
    // When the map is smaller than the view, centre it instead.
    let off_x = if mw * TILE_PX < fb.width as i32 {
        (fb.width as i32 - mw * TILE_PX) / 2
    } else {
        -cam_x
    };
    let off_y = if mh * TILE_PX < fb.height as i32 {
        (fb.height as i32 - mh * TILE_PX) / 2
    } else {
        -cam_y
    };
    let to_screen = |tx: i32, ty: i32| (tx * TILE_PX + off_x, ty * TILE_PX + off_y);

    // Tile layers.
    if let (Some(tiles), Some(ts)) = (&map.tiles, tileset) {
        let chip = scene.images.get(&data_path(&ts.chip_graphic));
        let layer_len = (mw * mh) as usize;
        for layer in 0..map.layer_count as usize {
            for ty in 0..mh {
                for tx in 0..mw {
                    let idx = layer * layer_len + (ty * mw + tx) as usize;
                    let Some(&id) = tiles.get(idx) else { continue };
                    let (dx, dy) = to_screen(tx, ty);
                    if dx < -TILE_PX
                        || dy < -TILE_PX
                        || dx >= fb.width as i32
                        || dy >= fb.height as i32
                    {
                        continue;
                    }
                    match decode_tile(id) {
                        TileKind::Empty => {}
                        TileKind::Chip(ci) => {
                            if let Some(img) = &chip {
                                let (sx, sy) = chip_cell(ci);
                                fb.blit_region(
                                    img.as_ref(),
                                    Rect {
                                        x: sx,
                                        y: sy,
                                        w: TILE_PX,
                                        h: TILE_PX,
                                    },
                                    dx,
                                    dy,
                                );
                            }
                        }
                        TileKind::Auto { index, .. } => {
                            // autotile_graphics[0..2] are the record
                            // name and chip graphic; slots follow.
                            let Some(slot) = ts.autotile_graphics.get((index + 2) as usize) else {
                                continue;
                            };
                            if slot.is_empty() {
                                continue;
                            }
                            if let Some(img) = scene.images.get(&data_path(slot)) {
                                // Strip of 40 px cells; the full
                                // pattern takes the middle cell.
                                let rows = (img.height() as i32 / TILE_PX).max(1);
                                let row = if rows >= 3 { 2 } else { 0 };
                                fb.blit_region(
                                    img.as_ref(),
                                    Rect {
                                        x: 0,
                                        y: row * TILE_PX,
                                        w: TILE_PX,
                                        h: TILE_PX,
                                    },
                                    dx,
                                    dy,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    // Event sprites (active page's graphic).
    for ev in &map.events {
        let Some(page_idx) = active_page(ev) else {
            continue;
        };
        let page = &ev.pages[page_idx];
        if page.graphic.is_empty() {
            continue;
        }
        let Some(img) = scene.images.get(&data_path(&page.graphic)) else {
            continue;
        };
        let cell_w = img.width() as i32 / 3;
        let cell_h = img.height() as i32 / 4;
        if cell_w <= 0 || cell_h <= 0 {
            continue;
        }
        let col = (page.graphic_frame - 1).clamp(0, 2) as i32;
        let row = direction_row(page.graphic_direction);
        let (dx, dy) = to_screen(ev.x as i32, ev.y as i32);
        fb.blit_region_scaled(
            img.as_ref(),
            Rect {
                x: col * cell_w,
                y: row * cell_h,
                w: cell_w,
                h: cell_h,
            },
            Rect {
                x: dx,
                y: dy,
                w: TILE_PX,
                h: TILE_PX,
            },
        );
    }

    // Player marker (no shipped player graphic; see module docs).
    {
        let (dx, dy) = to_screen(px, py);
        let (cx, cy) = (dx + TILE_PX / 2, dy + TILE_PX / 2);
        for dyy in -11..=11i32 {
            let half = 11 - dyy.abs();
            fb.fill_rect(cx - half, cy + dyy, 2 * half + 1, 1, ACCENT);
            fb.set(cx - half, cy + dyy, (255, 255, 255));
            fb.set(cx + half, cy + dyy, (255, 255, 255));
        }
        let (fx, fy) = facing_delta(scene.state.facing);
        fb.fill_rect(cx + fx * 13 - 2, cy + fy * 13 - 2, 5, 5, (20, 20, 30));
    }

    // Pictures, in picture-number order.
    for (n, pic) in scene.state.pictures.iter().enumerate() {
        let Some(path) = pic.1.strings.first() else {
            continue;
        };
        let Some(img) = scene.images.get(&data_path(path)) else {
            continue;
        };
        let (iw, ih) = (img.width() as i32, img.height() as i32);
        let max_w = fb.width as i32 - 16;
        if iw > max_w {
            let dh = ih * max_w / iw;
            fb.blit_region_scaled(
                img.as_ref(),
                Rect {
                    x: 0,
                    y: 0,
                    w: iw,
                    h: ih,
                },
                Rect {
                    x: 8,
                    y: 8 + n as i32 * 6,
                    w: max_w,
                    h: dh,
                },
            );
        } else {
            fb.blit(img.as_ref(), 8, 8 + n as i32 * 6);
        }
    }

    render_message_ui(fb, scene);
    if scene.debug {
        render_debug_overlay(fb, scene, map);
    }
}

fn render_message_ui(fb: &mut Framebuffer, scene: &Scene) {
    let font = scene.font;
    if let Some((options, chosen)) = scene.choice_note {
        let w = 420;
        let h = 44 + options.len() as i32 * 26;
        let x = (fb.width as i32 - w) / 2;
        let y = 56;
        fb.fill_rect_alpha(x, y, w, h, PANEL, 225);
        fb.stroke_rect(x, y, w, h, DIM);
        font.draw(fb, x + 16, y + 10, 16.0, DIM, "CHOICE");
        for (i, opt) in options.iter().enumerate() {
            let yy = y + 36 + i as i32 * 26;
            let (color, mark) = if i == chosen {
                (ACCENT, ">")
            } else {
                (INK, " ")
            };
            font.draw(fb, x + 16, yy, 19.0, color, &format!("{mark} {opt}"));
        }
    }
    if let Some(text) = scene.message {
        let (x, y, w, h) = (16, fb.height as i32 - 128, fb.width as i32 - 32, 112);
        fb.fill_rect_alpha(x, y, w, h, PANEL, 225);
        fb.stroke_rect(x, y, w, h, DIM);
        font.draw_wrapped(fb, x + 14, y + 10, 20.0, 26, (w - 28) as f32, INK, text, 3);
        if scene.debug {
            if let Some(tag) = &scene.overlay.message_tag {
                let tag = format!("[{tag}]");
                let tw = font.measure(&tag, 14.0) as i32;
                font.draw(fb, x + w - tw - 10, y + 6, 14.0, DIM, &tag);
            }
        }
    }
}

fn render_debug_overlay(fb: &mut Framebuffer, scene: &Scene, map: &MapData) {
    let font = scene.font;
    let mut lines: Vec<String> = vec![format!(
        "Map{:03} {}  ({}, {}) facing {}",
        scene.state.current_map.unwrap_or(-1),
        map.name,
        scene.state.player_x,
        scene.state.player_y,
        scene.state.facing
    )];
    lines.extend(scene.overlay.lines.iter().cloned());
    let h = 8 + lines.len() as i32 * 17;
    fb.fill_rect_alpha(6, 6, 460, h, (0, 0, 0), 170);
    for (i, line) in lines.iter().enumerate() {
        font.draw(fb, 12, 9 + i as i32 * 17, 14.0, (180, 255, 180), line);
    }
}

/// The title screen: game title, the config's title message, and
/// a menu. `items` are the menu labels; `selected` is highlighted.
pub fn render_title(
    fb: &mut Framebuffer,
    font: &TextDraw,
    title: &str,
    title_msg: &str,
    items: &[&str],
    selected: usize,
) {
    fb.clear((14, 12, 30));
    fb.fill_rect(0, 0, fb.width as i32, 6, ACCENT);
    let tw = font.measure(title, 54.0) as i32;
    font.draw(fb, (fb.width as i32 - tw) / 2, 120, 54.0, INK, title);
    // The config title message carries engine key hints; show its
    // first line only.
    let hint = title_msg.lines().next().unwrap_or("");
    let hw = font.measure(hint, 15.0) as i32;
    font.draw(fb, (fb.width as i32 - hw) / 2, 196, 15.0, DIM, hint);
    for (i, item) in items.iter().enumerate() {
        let y = 280 + i as i32 * 44;
        let (color, mark) = if i == selected {
            (ACCENT, ">")
        } else {
            (INK, " ")
        };
        let label = format!("{mark} {item}");
        let w = font.measure(&label, 26.0) as i32;
        font.draw(fb, (fb.width as i32 - w) / 2, y, 26.0, color, &label);
    }
}
