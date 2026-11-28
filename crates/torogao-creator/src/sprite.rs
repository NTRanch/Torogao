//! E3 — the sprite / pixel-art sheet emitter (DESIGN §2).
//!
//! A pure function of the filled record: procedural part
//! rasterisation onto an RGBA canvas, encoded as PNG by a
//! minimal stored-block encoder (no dependency, and stored
//! blocks make the byte stream a trivially stable function
//! of the pixels). Twin emissions are byte-identical — the
//! determinism gate is a test, not a claim.
//!
//! The drawing geometry ports the prototype's emitter
//! (prototype/creator.py) and hardens it: all nine
//! catalogue hair styles are rasterised (the prototype
//! implemented three and refused six), and the expression
//! sheet draws every canonical expression's face from the
//! same parameterised face the still uses. Combinations
//! with no rasterisation — a garment whose E3 coverage is
//! a gap, a full-set outfit — refuse with a typed reason;
//! nothing is approximated silently.

use serde_json::{Value, json};
use torogao_mobile_rig::schema::{CharacterRecord, sha256_hex};

use crate::catalogue::{EXPRESSIONS, body_cm};
use crate::garments::{Coverage, garment};

/// Emitter id in sidecars and medium selections.
pub const EMITTER_ID: &str = "sprite";
/// Emitter version in sidecars.
pub const EMITTER_VERSION: &str = "torogao-creator-e3/1";

/// Canvas width of one character frame, px.
const FRAME_W: usize = 480;
/// Canvas height of one character frame, px.
const FRAME_H: usize = 640;
/// Expression-head cell size, px.
const HEAD_CELL: usize = 240;
/// Idle sheet frame count.
const IDLE_FRAMES: usize = 4;

/// One emission's artefacts and provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteEmission {
    /// The full-body still PNG (the record's dominant
    /// expression, or neutral).
    pub still_png: Vec<u8>,
    /// The idle sheet PNG (4 frames: breathe + blink).
    pub idle_sheet_png: Vec<u8>,
    /// The expression sheet PNG (one head per canonical
    /// expression, catalogue order, 4 per row).
    pub expression_sheet_png: Vec<u8>,
    /// The sidecar document (provenance + output hashes).
    pub sidecar: Value,
}

/// Emit the sprite set for a filled record.
///
/// # Errors
/// Named refusals when the record carries no creator
/// section, or a selected garment/outfit has no E3
/// rasterisation (a typed gap, never an approximation).
pub fn emit_sprite(record: &CharacterRecord) -> Result<SpriteEmission, Vec<String>> {
    let mut problems = Vec::new();
    let Some(creator) = &record.creator else {
        return Err(vec![
            "E3 sprite: record carries no creator section (not a creator record)".to_string(),
        ]);
    };
    let parts = &creator.parts;
    for (slot, id) in [
        ("top", &parts.outfit.top),
        ("bottom", &parts.outfit.bottom),
        ("footwear", &parts.outfit.footwear),
    ] {
        match garment(id) {
            Some(g) => {
                if let Coverage::Gap(reason) = g.coverage_e3 {
                    problems.push(format!(
                        "E3 sprite: outfit.{slot} garment {id:?} has no sprite \
                         rasterisation ({reason})"
                    ));
                }
            }
            None => problems.push(format!(
                "E3 sprite: outfit.{slot} garment {id:?} is not in the catalogue"
            )),
        }
    }
    if parts.outfit.full.is_some() {
        problems.push(
            "E3 sprite: full-set outfits have no sprite rasterisation in v1 \
             (typed gap)"
                .to_string(),
        );
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let style = &record.body_params.hair_style;
    let dominant = dominant_expression(record);
    let still = draw_character(record, FaceKind::Expression(dominant));
    let mut sheet = Canvas::new(FRAME_W * IDLE_FRAMES, FRAME_H);
    for i in 0..IDLE_FRAMES {
        let bob = (2.0 * (2.0 * std::f64::consts::PI * i as f64 / 4.0).sin()).round() as i32;
        let kind = if i == IDLE_FRAMES - 1 {
            FaceKind::Blink
        } else {
            FaceKind::Expression("neutral")
        };
        let frame = draw_character(record, kind);
        sheet.blit(&frame, (i * FRAME_W) as i32, bob);
    }
    let heads_per_row = 4usize;
    let rows = EXPRESSIONS.len().div_ceil(heads_per_row);
    let mut heads = Canvas::new(HEAD_CELL * heads_per_row, HEAD_CELL * rows);
    for (i, expr) in EXPRESSIONS.iter().enumerate() {
        let head = draw_head(record, expr.name);
        let x = (i % heads_per_row) * HEAD_CELL;
        let y = (i / heads_per_row) * HEAD_CELL;
        heads.blit(&head, x as i32, y as i32);
    }

    let still_png = encode_png(&still);
    let idle_sheet_png = encode_png(&sheet);
    let expression_sheet_png = encode_png(&heads);
    let sidecar = json!({
        "record_sha256": record.sha256(),
        "catalogue_sha256": creator.catalogue_sha256,
        "emitter_id": EMITTER_ID,
        "emitter_version": EMITTER_VERSION,
        "hair_style": style,
        "dominant_expression": dominant,
        "expression_sheet_order": EXPRESSIONS.iter()
            .map(|e| e.name).collect::<Vec<_>>(),
        "outputs": {
            "still": {"sha256": sha256_hex(&still_png),
                      "width": FRAME_W, "height": FRAME_H},
            "idle_sheet": {"sha256": sha256_hex(&idle_sheet_png),
                           "width": FRAME_W * IDLE_FRAMES, "height": FRAME_H,
                           "frames": IDLE_FRAMES},
            "expression_sheet": {"sha256": sha256_hex(&expression_sheet_png),
                                 "width": HEAD_CELL * heads_per_row,
                                 "height": HEAD_CELL * rows},
        },
    });
    Ok(SpriteEmission {
        still_png,
        idle_sheet_png,
        expression_sheet_png,
        sidecar,
    })
}

/// The record's highest-weight non-neutral creator
/// expression is not stored on the record (the record
/// carries morphs), so the still's face is derived from
/// the morph composition: the creator expression whose
/// morphs carry the greatest total weight in the record.
/// Neutral when no expression morph is set.
fn dominant_expression(record: &CharacterRecord) -> &'static str {
    let mut best: (&'static str, f64) = ("neutral", 0.0);
    for def in EXPRESSIONS {
        if def.name == "neutral" {
            continue;
        }
        let total: f64 = def
            .morphs
            .iter()
            .map(|(morph, _)| {
                record
                    .expressions
                    .iter()
                    .find(|e| e.name == *morph)
                    .map(|e| e.weight)
                    .unwrap_or(0.0)
            })
            .sum();
        if total > best.1 {
            best = (def.name, total);
        }
    }
    best.0
}

// ---------------------------------------------------------------- canvas

/// An RGBA pixel buffer with the drawing primitives the
/// emitter needs. Pixel-centre sampling, no anti-aliasing:
/// the medium's grammar is hard-edged, and determinism is
/// exact.
#[derive(Debug, Clone, PartialEq)]
struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

type Rgb = (u8, u8, u8);

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height * 4],
        }
    }

    fn set(&mut self, x: i32, y: i32, rgb: Rgb) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let i = (y as usize * self.width + x as usize) * 4;
        self.pixels[i] = rgb.0;
        self.pixels[i + 1] = rgb.1;
        self.pixels[i + 2] = rgb.2;
        self.pixels[i + 3] = 255;
    }

    fn blend(&mut self, x: i32, y: i32, rgb: Rgb, alpha: f64) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let i = (y as usize * self.width + x as usize) * 4;
        let mix = |dst: u8, src: u8| -> u8 {
            (dst as f64 * (1.0 - alpha) + src as f64 * alpha).round() as u8
        };
        self.pixels[i] = mix(self.pixels[i], rgb.0);
        self.pixels[i + 1] = mix(self.pixels[i + 1], rgb.1);
        self.pixels[i + 2] = mix(self.pixels[i + 2], rgb.2);
        self.pixels[i + 3] = 255;
    }

    fn blit(&mut self, src: &Canvas, ox: i32, oy: i32) {
        for sy in 0..src.height as i32 {
            for sx in 0..src.width as i32 {
                let i = (sy as usize * src.width + sx as usize) * 4;
                if src.pixels[i + 3] == 0 {
                    continue;
                }
                let rgb = (src.pixels[i], src.pixels[i + 1], src.pixels[i + 2]);
                self.set(ox + sx, oy + sy, rgb);
            }
        }
    }

    fn fill_rect(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, rgb: Rgb) {
        for y in y0.floor() as i32..=y1.ceil() as i32 {
            for x in x0.floor() as i32..=x1.ceil() as i32 {
                if (x as f64) >= x0 && (x as f64) < x1 && (y as f64) >= y0 && (y as f64) < y1 {
                    self.set(x, y, rgb);
                }
            }
        }
    }

    fn fill_ellipse(&mut self, cx: f64, cy: f64, rx: f64, ry: f64, rgb: Rgb) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        for y in (cy - ry).floor() as i32..=(cy + ry).ceil() as i32 {
            for x in (cx - rx).floor() as i32..=(cx + rx).ceil() as i32 {
                let dx = (x as f64 - cx) / rx;
                let dy = (y as f64 - cy) / ry;
                if dx * dx + dy * dy <= 1.0 {
                    self.set(x, y, rgb);
                }
            }
        }
    }

    fn fill_polygon(&mut self, points: &[(f64, f64)], rgb: Rgb) {
        if points.len() < 3 {
            return;
        }
        let min_y = points.iter().map(|p| p.1).fold(f64::MAX, f64::min);
        let max_y = points.iter().map(|p| p.1).fold(f64::MIN, f64::max);
        for y in min_y.floor() as i32..=max_y.ceil() as i32 {
            let fy = y as f64 + 0.5;
            let mut nodes: Vec<f64> = Vec::new();
            for i in 0..points.len() {
                let (x0, y0) = points[i];
                let (x1, y1) = points[(i + 1) % points.len()];
                if (y0 <= fy && y1 > fy) || (y1 <= fy && y0 > fy) {
                    nodes.push(x0 + (fy - y0) / (y1 - y0) * (x1 - x0));
                }
            }
            nodes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for pair in nodes.chunks_exact(2) {
                for x in pair[0].floor() as i32..=pair[1].ceil() as i32 {
                    if (x as f64) >= pair[0] && (x as f64) < pair[1] {
                        self.set(x, y, rgb);
                    }
                }
            }
        }
    }

    fn thick_line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, width: f64, rgb: Rgb) {
        let half = width / 2.0;
        let min_x = (x0.min(x1) - half).floor() as i32;
        let max_x = (x0.max(x1) + half).ceil() as i32;
        let min_y = (y0.min(y1) - half).floor() as i32;
        let max_y = (y0.max(y1) + half).ceil() as i32;
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = dx * dx + dy * dy;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let (px, py) = (x as f64, y as f64);
                let t = if len2 == 0.0 {
                    0.0
                } else {
                    ((px - x0) * dx + (py - y0) * dy) / len2
                }
                .clamp(0.0, 1.0);
                let (qx, qy) = (x0 + t * dx, y0 + t * dy);
                if (px - qx).hypot(py - qy) <= half {
                    self.set(x, y, rgb);
                }
            }
        }
    }

    /// Filled arc band: the ellipse ring between `r_in` and
    /// `r_out` (fractions of the radii) swept over
    /// `start..end` degrees (0 = +x, clockwise in screen
    /// space, matching PIL's pieslice convention).
    fn fill_arc(
        &mut self,
        ellipse: (f64, f64, f64, f64),
        r_in: f64,
        start_deg: f64,
        end_deg: f64,
        rgb: Rgb,
    ) {
        let (cx, cy, rx, ry) = ellipse;
        for y in (cy - ry).floor() as i32..=(cy + ry).ceil() as i32 {
            for x in (cx - rx).floor() as i32..=(cx + rx).ceil() as i32 {
                let dx = (x as f64 - cx) / rx;
                let dy = (y as f64 - cy) / ry;
                let r = (dx * dx + dy * dy).sqrt();
                if !(r_in..=1.0).contains(&r) {
                    continue;
                }
                let mut ang = dy.atan2(dx).to_degrees();
                if ang < 0.0 {
                    ang += 360.0;
                }
                let inside = if start_deg <= end_deg {
                    ang >= start_deg && ang <= end_deg
                } else {
                    ang >= start_deg || ang <= end_deg
                };
                if inside {
                    self.set(x, y, rgb);
                }
            }
        }
    }

    /// The upper half-disc of an ellipse (the hair cap: the
    /// prototype's 180..360 pieslice).
    fn fill_cap(&mut self, cx: f64, cy: f64, rx: f64, ry: f64, rgb: Rgb) {
        for y in (cy - ry).floor() as i32..=cy.ceil() as i32 {
            for x in (cx - rx).floor() as i32..=(cx + rx).ceil() as i32 {
                let dx = (x as f64 - cx) / rx;
                let dy = (y as f64 - cy) / ry;
                if dx * dx + dy * dy <= 1.0 {
                    self.set(x, y, rgb);
                }
            }
        }
    }

    fn rounded_rect(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, r: f64, rgb: Rgb) {
        self.fill_rect(x0 + r, y0, x1 - r, y1, rgb);
        self.fill_rect(x0, y0 + r, x1, y1 - r, rgb);
        for (cx, cy) in [
            (x0 + r, y0 + r),
            (x1 - r, y0 + r),
            (x0 + r, y1 - r),
            (x1 - r, y1 - r),
        ] {
            self.fill_ellipse(cx, cy, r, r, rgb);
        }
    }
}

fn hex_rgb(hex: &str) -> Rgb {
    let parse = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0);
    if hex.len() == 7 && hex.starts_with('#') {
        (parse(1), parse(3), parse(5))
    } else {
        (0, 0, 0)
    }
}

// ---------------------------------------------------------------- drawing

/// Which face a frame carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FaceKind {
    /// Closed-eye blink frame.
    Blink,
    /// A canonical expression's face (or "neutral").
    Expression(&'static str),
}

/// The figure geometry both the full-body frame and the
/// head cell share (the prototype's layout, in px).
struct Figure {
    cx: f64,
    head_cy: f64,
    head_r: f64,
    total_h: f64,
    hip_y: f64,
}

fn draw_character(record: &CharacterRecord, kind: FaceKind) -> Canvas {
    let creator = record.creator.as_ref().expect("checked by emit_sprite");
    let parts = &creator.parts;
    let b = &parts.body_pb;
    let cm = |name: &str, pb: f64| body_cm(name, pb).unwrap_or(0.0);
    let height_factor = 0.94 + b.height_scale * (1.075 - 0.94);
    let total_h = 470.0 + 130.0 * b.height_scale + 40.0 * (height_factor - 1.0);
    let top = FRAME_H as f64 - 30.0 - total_h;
    let head_r = total_h * 0.085;
    let fig = Figure {
        cx: FRAME_W as f64 / 2.0,
        head_cy: top + head_r,
        head_r,
        total_h,
        hip_y: 0.0,
    };
    let hip_w = cm("hips_width", b.hips_width) * 3.4;
    let waist_w = cm("waist_width", b.waist_width) * 3.4;
    let bust_w = (cm("underbust", b.underbust) + cm("bust_size", b.bust_size) * 2.2) * 3.4;
    let shoulder_w = hip_w * 0.92;
    let neck_y = fig.head_cy + head_r * 0.85;
    let bust_y = neck_y + total_h * 0.16;
    let waist_y = neck_y + total_h * 0.30;
    let hip_y = neck_y + total_h * 0.42;
    let hem_y = hip_y + total_h * 0.16;
    let foot_y = FRAME_H as f64 - 30.0;
    let skin = hex_rgb(&parts.palette.skin);
    let hair = hex_rgb(&parts.hair_colour);
    let prim = hex_rgb(&parts.palette.primary);
    let acc = hex_rgb(&parts.palette.accent);
    let style = record.body_params.hair_style.as_str();

    let mut c = Canvas::new(FRAME_W, FRAME_H);
    draw_back_hair(&mut c, &fig, style, hair, parts.hair_length);
    // legs + shoes
    let leg_w = cm("thigh_girth", b.thigh_girth) * 0.85;
    for s in [-1.0, 1.0] {
        let lx = fig.cx + s * hip_w * 0.26;
        c.rounded_rect(
            lx - leg_w / 2.0,
            hip_y,
            lx + leg_w / 2.0,
            foot_y - 12.0,
            12.0,
            skin,
        );
        c.fill_rect(
            lx - leg_w / 2.0,
            foot_y - 14.0,
            lx + leg_w / 2.0,
            foot_y,
            acc,
        );
    }
    // torso + skirt (the default outfit, procedurally)
    c.fill_polygon(
        &[
            (fig.cx - shoulder_w / 2.0, neck_y),
            (fig.cx + shoulder_w / 2.0, neck_y),
            (fig.cx + bust_w / 2.0, bust_y),
            (fig.cx + waist_w / 2.0, waist_y),
            (fig.cx - waist_w / 2.0, waist_y),
            (fig.cx - bust_w / 2.0, bust_y),
        ],
        prim,
    );
    c.fill_polygon(
        &[
            (fig.cx - waist_w / 2.0, waist_y),
            (fig.cx + waist_w / 2.0, waist_y),
            (fig.cx + hip_w / 2.0 + 14.0, hem_y),
            (fig.cx - hip_w / 2.0 - 14.0, hem_y),
        ],
        acc,
    );
    for s in [-1.0, 1.0] {
        c.thick_line(
            fig.cx + s * shoulder_w / 2.0,
            neck_y + 4.0,
            fig.cx + s * (hip_w / 2.0 + 16.0),
            hip_y,
            13.0,
            skin,
        );
    }
    let fig = Figure { hip_y, ..fig };
    draw_head_onto(&mut c, record, &fig, kind);
    c
}

fn draw_head(record: &CharacterRecord, expression: &'static str) -> Canvas {
    let head_r = 92.0;
    let fig = Figure {
        cx: HEAD_CELL as f64 / 2.0,
        head_cy: 108.0,
        head_r,
        total_h: head_r / 0.085,
        hip_y: HEAD_CELL as f64,
    };
    let mut c = Canvas::new(HEAD_CELL, HEAD_CELL);
    let creator = record.creator.as_ref().expect("checked by emit_sprite");
    let hair = hex_rgb(&creator.parts.hair_colour);
    draw_back_hair(
        &mut c,
        &fig,
        &record.body_params.hair_style,
        hair,
        creator.parts.hair_length,
    );
    draw_head_onto(&mut c, record, &fig, FaceKind::Expression(expression));
    c
}

/// Head + front hair + face onto an existing canvas (the
/// back hair is the caller's, since the full-body frame
/// interleaves it behind the body).
fn draw_head_onto(c: &mut Canvas, record: &CharacterRecord, fig: &Figure, kind: FaceKind) {
    let creator = record.creator.as_ref().expect("checked by emit_sprite");
    let skin = hex_rgb(&creator.parts.palette.skin);
    let hair = hex_rgb(&creator.parts.hair_colour);
    c.fill_ellipse(fig.cx, fig.head_cy, fig.head_r, fig.head_r, skin);
    // hair cap (the prototype's 180..360 pieslice)
    c.fill_cap(
        fig.cx,
        fig.head_cy - fig.head_r * 0.285,
        fig.head_r * 1.04,
        fig.head_r * 0.835,
        hair,
    );
    draw_front_hair(
        c,
        fig,
        &record.body_params.hair_style,
        hair,
        creator.parts.hair_length,
    );
    draw_face(c, record, fig, kind);
}

fn draw_back_hair(c: &mut Canvas, fig: &Figure, style: &str, hair: Rgb, length: f64) {
    let (cx, cy, r, th) = (fig.cx, fig.head_cy, fig.head_r, fig.total_h);
    let top = cy - r;
    match style {
        "waves" => {
            let ln = cy + th * (0.25 + 0.45 * length);
            c.rounded_rect(cx - r * 1.25, top - 4.0, cx + r * 1.25, ln, 26.0, hair);
        }
        "hime" => {
            let ln = cy + th * (0.30 + 0.45 * length);
            c.rounded_rect(cx - r * 1.18, top - 4.0, cx + r * 1.18, ln, 10.0, hair);
        }
        "ponytail_high" => {
            c.fill_polygon(
                &[
                    (cx, top - r * 0.9),
                    (cx + r * 0.9, top - 2.0),
                    (cx + r * 0.45, cy + th * (0.18 + 0.24 * length)),
                ],
                hair,
            );
        }
        "ponytail" => {
            c.fill_polygon(
                &[
                    (cx - r * 0.2, top - r * 0.5),
                    (cx + r * 1.15, top + r * 0.3),
                    (cx + r * 1.35, cy + th * (0.16 + 0.30 * length)),
                    (cx + r * 0.55, cy + th * (0.10 + 0.20 * length)),
                ],
                hair,
            );
        }
        "braid" => {
            c.rounded_rect(
                cx - r * 1.1,
                top - 4.0,
                cx + r * 1.1,
                cy + r * 0.9,
                18.0,
                hair,
            );
        }
        "curls" => {
            for i in 0..5 {
                let y = top + i as f64 * th * 0.085;
                for s in [-1.0, 1.0] {
                    c.fill_ellipse(cx + s * r * 1.12, y, r * 0.34, r * 0.34, hair);
                }
            }
        }
        _ => {}
    }
}

fn draw_front_hair(c: &mut Canvas, fig: &Figure, style: &str, hair: Rgb, _length: f64) {
    let (cx, cy, r) = (fig.cx, fig.head_cy, fig.head_r);
    match style {
        "waves" => {
            for s in [-1.0, 1.0] {
                let x = cx + s * r * 0.86;
                c.rounded_rect(x - 7.0, cy - 4.0, x + 7.0, cy + r * 1.5, 7.0, hair);
            }
        }
        "bob" => {
            for s in [-1.0, 1.0] {
                let x = cx + s * r * 0.82;
                c.rounded_rect(x - 8.0, cy - 6.0, x + 8.0, cy + r * 0.95, 8.0, hair);
            }
        }
        "bob_messy" => {
            for s in [-1.0, 1.0] {
                let x0 = cx + s * r * 0.82 - 8.0;
                let x1 = cx + s * r * 0.82 + 8.0;
                let yb = cy + r * 0.95;
                c.fill_polygon(
                    &[
                        (x0, cy - 6.0),
                        (x1, cy - 6.0),
                        (x1, yb - 7.0),
                        (x0 + 12.0, yb),
                        (x0 + 6.0, yb - 8.0),
                        (x0, yb),
                    ],
                    hair,
                );
            }
        }
        "hime" => {
            c.fill_rect(
                cx - r * 0.98,
                cy - r * 0.52,
                cx + r * 0.98,
                cy - r * 0.16,
                hair,
            );
            for s in [-1.0, 1.0] {
                c.fill_rect(
                    cx + s * r * 0.86 - if s < 0.0 { r * 0.2 } else { 0.0 },
                    cy - r * 0.2,
                    cx + s * r * 0.86 + if s < 0.0 { 0.0 } else { r * 0.2 },
                    cy + r * 1.7,
                    hair,
                );
            }
        }
        "ponytail_high" => {
            c.fill_ellipse(cx, cy - r * 1.9 * 0.5 - r * 0.35, r * 0.22, r * 0.24, hair);
        }
        "ponytail" => {
            c.fill_ellipse(cx + r * 0.72, cy - r * 1.35, r * 0.16, r * 0.18, hair);
        }
        "braid" => {
            // The braid falls over the character's left
            // shoulder: shrinking, alternating segments
            // from the head toward the hip.
            let mut y = cy + r * 0.35;
            let mut radius = r * 0.20;
            let mut i = 0;
            while y < fig.hip_y - r * 0.1 && i < 8 {
                let x = cx + r * 0.78 + if i % 2 == 0 { r * 0.05 } else { -r * 0.05 };
                c.fill_ellipse(x, y, radius, radius * 0.82, hair);
                y += r * 0.30;
                radius *= 0.92;
                i += 1;
            }
        }
        "scraped" => {
            for s in [-1.0, 1.0] {
                c.fill_rect(
                    cx + s * r * 0.8 - 2.5,
                    cy - r * 0.1,
                    cx + s * r * 0.8 + 2.5,
                    cy + r * 0.3,
                    hair,
                );
            }
        }
        "curls" => {
            for s in [-1.0, 1.0] {
                for i in 0..3 {
                    c.fill_ellipse(
                        cx + s * r * 0.95,
                        cy + r * (0.1 + 0.35 * i as f64),
                        r * 0.16,
                        r * 0.16,
                        hair,
                    );
                }
            }
        }
        _ => {}
    }
}

/// Face geometry shared by every face kind (the
/// prototype's layout: face params mapped onto the head).
struct FaceGeom {
    eye_dx: f64,
    eye_dy: f64,
    iris_r: f64,
    brow_dy: f64,
    mouth_dy: f64,
    iris: Rgb,
    lip: Rgb,
    hair: Rgb,
    dark: Rgb,
    skin: Rgb,
}

fn face_geom(record: &CharacterRecord, fig: &Figure) -> FaceGeom {
    let creator = record.creator.as_ref().expect("checked by emit_sprite");
    let f = &record.face_params;
    let r = fig.head_r;
    FaceGeom {
        eye_dx: r * (f.eye_x / 0.03575) * 0.52,
        eye_dy: r * 0.12 - (f.eye_z - 1.584) * r * 2.0,
        iris_r: r * (f.iris_r / 0.0062) * 0.17,
        brow_dy: r * 0.12 - (f.eye_z - 1.584) * r * 2.0 - r * ((f.brow_z - f.eye_z) / 0.021) * 0.30,
        mouth_dy: r * ((1.584 - f.mouth_z) / 0.079) * 0.55,
        iris: hex_rgb(&creator.parts.iris_colour),
        lip: hex_rgb(&creator.parts.palette.lip),
        hair: hex_rgb(&creator.parts.hair_colour),
        dark: hex_rgb(&creator.parts.palette.accent),
        skin: hex_rgb(&creator.parts.palette.skin),
    }
}

fn draw_open_eye(c: &mut Canvas, g: &FaceGeom, ex: f64, ey: f64, lid: f64) {
    let ir = g.iris_r;
    c.fill_ellipse(ex, ey, ir * 1.6, ir * 1.9, (245, 245, 250));
    c.fill_ellipse(ex, ey, ir, ir * 1.25, g.iris);
    if lid > 0.0 {
        // A lid line (skin + dark edge) cuts the eye's top
        // by the lid fraction — half-close and friends.
        let cut_y = ey - ir * 1.9 + ir * 3.8 * lid;
        c.fill_rect(ex - ir * 1.7, ey - ir * 2.0, ex + ir * 1.7, cut_y, g.skin);
        c.thick_line(ex - ir * 1.5, cut_y, ex + ir * 1.5, cut_y, 2.5, g.dark);
    }
}

fn draw_brow(c: &mut Canvas, g: &FaceGeom, ex: f64, by: f64, tilt: f64, s: f64) {
    // tilt > 0 drops the inner end (angry); tilt < 0
    // raises it (sad/worried). Inner is toward the centre.
    let ir = g.iris_r;
    c.thick_line(
        ex - s * ir * 1.1,
        by + tilt,
        ex + s * ir * 1.1,
        by - tilt,
        3.0,
        g.hair,
    );
}

fn draw_face(c: &mut Canvas, record: &CharacterRecord, fig: &Figure, kind: FaceKind) {
    let g = face_geom(record, fig);
    let (cx, cy, r) = (fig.cx, fig.head_cy, fig.head_r);
    let ey = cy + g.eye_dy;
    let by = cy + g.brow_dy;
    let my = cy + g.mouth_dy;
    let name = match kind {
        FaceKind::Blink => {
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                c.thick_line(
                    ex - g.iris_r * 1.6,
                    ey,
                    ex + g.iris_r * 1.6,
                    ey,
                    3.0,
                    g.dark,
                );
                draw_brow(c, &g, ex, by, 0.0, s);
            }
            draw_smile(c, &g, cx, my, r, 0.22);
            return;
        }
        FaceKind::Expression(name) => name,
    };
    match name {
        "happy" | "fun" => {
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                c.fill_arc(
                    (ex, ey, g.iris_r * 1.6, g.iris_r * 1.6),
                    0.68,
                    180.0,
                    360.0,
                    g.dark,
                );
                draw_brow(c, &g, ex, by, 0.0, s);
            }
            if name == "happy" {
                draw_smile(c, &g, cx, my, r, 0.30);
            } else {
                // Open laugh: a filled lower mouth + teeth.
                c.fill_ellipse(cx, my + r * 0.05, r * 0.24, r * 0.15, g.lip);
                c.fill_ellipse(cx, my - r * 0.02, r * 0.20, r * 0.06, (245, 245, 250));
            }
        }
        "angry" | "determined" => {
            let tilt = if name == "angry" { 5.0 } else { 3.0 };
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                draw_open_eye(c, &g, ex, ey, 0.25);
                draw_brow(c, &g, ex, by + 2.0, tilt, s);
            }
            if name == "angry" {
                draw_frown(c, &g, cx, my, r, 0.16);
            } else {
                c.thick_line(cx - r * 0.15, my, cx + r * 0.15, my, 3.0, g.lip);
            }
        }
        "sad" | "worried" => {
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                draw_open_eye(c, &g, ex, ey, 0.0);
                draw_brow(c, &g, ex, by - 2.0, -5.0, s);
            }
            draw_frown(c, &g, cx, my, r, 0.15);
        }
        "surprised" => {
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                c.fill_ellipse(ex, ey, g.iris_r * 1.9, g.iris_r * 2.2, (245, 245, 250));
                c.fill_ellipse(ex, ey, g.iris_r, g.iris_r * 1.25, g.iris);
                draw_brow(c, &g, ex, by - 6.0, 0.0, s);
            }
            c.fill_ellipse(cx, my + 2.0, r * 0.07, r * 0.10, g.lip);
        }
        "annoyed" => {
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                draw_open_eye(c, &g, ex, ey, 0.45);
                draw_brow(c, &g, ex, by + 3.0, 0.0, s);
            }
            c.thick_line(cx - r * 0.16, my, cx + r * 0.08, my, 3.0, g.lip);
        }
        "embarrassed" => {
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                draw_open_eye(c, &g, ex, ey, 0.3);
                draw_brow(c, &g, ex, by - 2.0, 0.0, s);
                // Blush: a soft cheek wash (alpha-blended,
                // deterministic).
                for yy in -8..=8 {
                    for xx in -16..=16 {
                        let dx = xx as f64 / 16.0;
                        let dy = yy as f64 / 8.0;
                        if dx * dx + dy * dy <= 1.0 {
                            c.blend(
                                (cx + s * r * 0.55 + xx as f64) as i32,
                                (cy + r * 0.35 + yy as f64) as i32,
                                (232, 120, 130),
                                0.30,
                            );
                        }
                    }
                }
            }
            draw_smile(c, &g, cx, my, r, 0.16);
        }
        "smug" => {
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                draw_open_eye(c, &g, ex, ey, 0.4);
                draw_brow(c, &g, ex, by, 0.0, s);
            }
            // One-sided smile (the smirk: left corner up).
            c.fill_arc((cx, my, r * 0.20, r * 0.10), 0.72, 40.0, 165.0, g.lip);
            c.thick_line(
                cx - r * 0.20,
                my - 1.0,
                cx - r * 0.24,
                my - r * 0.06,
                3.0,
                g.lip,
            );
        }
        _ => {
            // neutral (the prototype's face)
            for s in [-1.0, 1.0] {
                let ex = cx + s * g.eye_dx;
                draw_open_eye(c, &g, ex, ey, 0.0);
                draw_brow(c, &g, ex, by, 0.0, s);
            }
            draw_smile(c, &g, cx, my, r, 0.22);
        }
    }
}

fn draw_smile(c: &mut Canvas, g: &FaceGeom, cx: f64, my: f64, r: f64, half_w: f64) {
    c.fill_arc(
        (cx, my + 1.0, r * half_w, r * 0.10),
        0.70,
        15.0,
        165.0,
        g.lip,
    );
}

fn draw_frown(c: &mut Canvas, g: &FaceGeom, cx: f64, my: f64, r: f64, half_w: f64) {
    c.fill_arc(
        (cx, my + r * 0.08, r * half_w, r * 0.09),
        0.70,
        195.0,
        345.0,
        g.lip,
    );
}

// ---------------------------------------------------------------- PNG codec

/// Encode a canvas as PNG: 8-bit RGBA, one IDAT holding a
/// zlib stream of stored (uncompressed) DEFLATE blocks.
/// Stored blocks keep the encoder tiny and the bytes an
/// exact function of the pixels.
fn encode_png(canvas: &Canvas) -> Vec<u8> {
    let mut raw = Vec::with_capacity((canvas.width * 4 + 1) * canvas.height);
    for y in 0..canvas.height {
        raw.push(0); // filter: none
        raw.extend_from_slice(&canvas.pixels[y * canvas.width * 4..(y + 1) * canvas.width * 4]);
    }
    let mut zlib = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65_535).peekable();
    while let Some(block) = chunks.next() {
        let last = chunks.peek().is_none();
        zlib.push(if last { 0x01 } else { 0x00 });
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::new();
    png.extend_from_slice(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(canvas.width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(canvas.height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &ihdr);
    write_chunk(&mut png, b"IDAT", &zlib);
    write_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_chunk(png: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(name);
    crc_data.extend_from_slice(data);
    png.extend_from_slice(name);
    png.extend_from_slice(data);
    png.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::fill_profile;
    use serde_json::json;

    fn mira() -> CharacterRecord {
        fill_profile(&json!({
            "id": "mira-sample",
            "display_name": "Mira (sample — not a cast member)",
            "updated_at": "2026-11-28T00:00:00Z",
            "hair": {"style": "ponytail_high", "length": 0.7,
                     "colour": "#3f6fb5"},
            "face": {"iris_colour": "#1f8a70"},
            "body": {"bust_size": 0.52, "height_scale": 0.62,
                     "hips_width": 0.66},
            "palette": {"primary": "#7a4a56"},
        }))
        .expect("mira fills")
    }

    #[test]
    fn twin_emissions_are_byte_identical() {
        let rec = mira();
        let a = emit_sprite(&rec).expect("emit a");
        let b = emit_sprite(&rec).expect("emit b");
        assert_eq!(a.still_png, b.still_png);
        assert_eq!(a.idle_sheet_png, b.idle_sheet_png);
        assert_eq!(a.expression_sheet_png, b.expression_sheet_png);
        assert_eq!(a.sidecar, b.sidecar);
    }

    #[test]
    fn the_record_drives_the_pixels() {
        // Sensitivity control: a different hair colour and
        // a different style must change the still's bytes —
        // the emission is not a static picture.
        let base = emit_sprite(&mira()).expect("base");
        let mut other = mira();
        other.creator.as_mut().unwrap().parts.hair_colour = "#b53f3f".to_string();
        let recoloured = emit_sprite(&other).expect("recoloured");
        assert_ne!(base.still_png, recoloured.still_png);
        let mut restyled = mira();
        restyled.body_params.hair_style = "bob".to_string();
        let restyled = emit_sprite(&restyled).expect("restyled");
        assert_ne!(base.still_png, restyled.still_png);
    }

    #[test]
    fn all_catalogue_hair_styles_emit() {
        for style in torogao_mobile_rig::params::HAIR_STYLES {
            let mut rec = mira();
            rec.body_params.hair_style = (*style).to_string();
            assert!(emit_sprite(&rec).is_ok(), "style {style} refused");
        }
    }

    #[test]
    fn every_expression_head_differs_from_neutral() {
        let rec = mira();
        let neutral = draw_head(&rec, "neutral");
        for def in EXPRESSIONS {
            if def.name == "neutral" {
                continue;
            }
            let head = draw_head(&rec, def.name);
            assert_ne!(head.pixels, neutral.pixels, "{} head == neutral", def.name);
        }
    }

    #[test]
    fn a_record_without_a_creator_section_is_refused() {
        let mut rec = mira();
        rec.creator = None;
        let problems = emit_sprite(&rec).expect_err("must refuse");
        assert!(problems.iter().any(|p| p.contains("creator section")));
    }

    #[test]
    fn a_full_set_outfit_is_a_typed_gap() {
        let mut rec = mira();
        rec.creator.as_mut().unwrap().parts.outfit.full = Some("academy_blouse".to_string());
        let problems = emit_sprite(&rec).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("full-set")),
            "{problems:?}"
        );
    }

    #[test]
    fn the_pngs_are_well_formed() {
        let emission = emit_sprite(&mira()).expect("emit");
        for (png, w, h) in [
            (&emission.still_png, FRAME_W, FRAME_H),
            (&emission.idle_sheet_png, FRAME_W * 4, FRAME_H),
        ] {
            assert_eq!(
                &png[0..8],
                &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]
            );
            let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
            let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
            assert_eq!((width as usize, height as usize), (w, h));
        }
    }
}
