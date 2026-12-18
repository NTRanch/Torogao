//! `ribbon-demo` — the dual-surface demo for `torogao-ribbon`.
//!
//! Code surface: `render <spec.json> <out-dir>` and
//! `render-motes <spec.json> <out-dir>` simulate the frozen spec's driver
//! at fixed `dt = 1/30` in `f64`, build the mesh (or the mote field) per
//! frame, rasterize with a CPU orthographic rasterizer over the spec's
//! world window, and write `frame-NNN.ppm` plus `head-positions.csv`.
//! No wall clock and no hash-map iteration anywhere in the render path:
//! two runs over one spec are byte-identical.
//!
//! By-hand surface: `inspect` is a line-mode REPL on stdin —
//! `advance <x> <y> <z>`, `points`, `sample <ratio>`, `mesh`, `quit` —
//! so a human can drive the mechanism and inspect every number.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_ribbon::{ColorGradient, RibbonBuilder, RibbonConfig, RibbonMesh, Vec3, WidthCurve};

/// Panel width in pixels (spec `panel.width`).
const PANEL_W: usize = 1280;
/// Panel height in pixels (spec `panel.height`).
const PANEL_H: usize = 240;
/// Fixed simulation step, seconds (spec fps = 30).
const DT: f64 = 1.0 / 30.0;
/// Camera position for the ribbon mesh: on +Z looking at the XY plane.
const CAMERA: Vec3 = Vec3::new(0.0, 0.0, 5.0);

// ---------------------------------------------------------------------------
// Minimal JSON reader: objects, arrays, strings, numbers, literals. Enough
// for the frozen spec; rejects anything malformed with a message.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }

    fn as_arr(&self) -> Option<&Vec<Json>> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(text: &'a str) -> Result<Json, String> {
        let mut parser = JsonParser {
            bytes: text.as_bytes(),
            pos: 0,
        };
        let value = parser.value()?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err(format!("trailing input at byte {}", parser.pos));
        }
        Ok(value)
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(_) => self.number(),
            None => Err("unexpected end of input".to_string()),
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(format!("bad literal at byte {}", self.pos))
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.pos += 1; // '{'
        let mut pairs = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(pairs));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            let value = self.value()?;
            pairs.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(pairs));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected string at byte {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let byte = self.peek().ok_or("unterminated string")?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.peek().ok_or("unterminated escape")?;
                    self.pos += 1;
                    match esc {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'/' => out.push('/'),
                        b'\\' => out.push('\\'),
                        b'"' => out.push('"'),
                        b'u' => {
                            let hex = self
                                .bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or("bad unicode escape")?;
                            let text = std::str::from_utf8(hex).map_err(|_| "bad hex")?;
                            let code = u32::from_str_radix(text, 16).map_err(|_| "bad hex")?;
                            self.pos += 4;
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err("unsupported escape".to_string()),
                    }
                }
                _ => {
                    // The spec is ASCII; pass bytes through as chars.
                    out.push(byte as char);
                }
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| "bad num")?;
        text.parse::<f64>()
            .map(Json::Num)
            .map_err(|_| format!("bad number '{text}'"))
    }
}

// ---------------------------------------------------------------------------
// The frozen spec, typed.
// ---------------------------------------------------------------------------

struct Phase {
    profile: String,
    t_from: f64,
    t_to: f64,
    x_from: f64,
    x_to: f64,
}

struct Spec {
    background_rgb: [u8; 3],
    frames: usize,
    phases: Vec<Phase>,
    base_width: f64,
    max_length: f64,
    step: f64,
    spawn_cap: usize,
    tile_world: f64,
    cells_per_tile: f64,
    tint_a: [f64; 3],
    tint_b: [f64; 3],
    width_curve: Vec<(f64, f64)>,
    gradient: Vec<(f64, [f64; 4])>,
    mote_step: f64,
    mote_cap: usize,
    mote_coast_damping_per_s: f64,
    mote_color: [f64; 4],
    mote_idle_interval_s: f64,
    mote_life_s: f64,
    mote_radius_world: f64,
    x_min: f64,
    x_max: f64,
    y_min: f64,
    y_max: f64,
}

fn need<'a>(json: &'a Json, key: &str) -> Result<&'a Json, String> {
    json.get(key)
        .ok_or_else(|| format!("spec missing key '{key}'"))
}

fn num(json: &Json, key: &str) -> Result<f64, String> {
    need(json, key)?
        .as_f64()
        .ok_or_else(|| format!("spec key '{key}' is not a number"))
}

fn num_arr(json: &Json, key: &str) -> Result<Vec<f64>, String> {
    let arr = need(json, key)?
        .as_arr()
        .ok_or_else(|| format!("'{key}' not an array"))?;
    arr.iter()
        .map(|v| {
            v.as_f64()
                .ok_or_else(|| format!("'{key}' element not a number"))
        })
        .collect()
}

fn load_spec(path: &Path) -> Result<Spec, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read spec: {e}"))?;
    let root = JsonParser::parse(&text)?;
    if need(&root, "spec")?.as_str() != Some("ribbon-comparison/1") {
        return Err("spec is not ribbon-comparison/1".to_string());
    }
    let frames_f = num(&root, "frames")?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let frames = frames_f as usize;
    let bg = num_arr(&root, "background_rgb")?;
    if bg.len() != 3 {
        return Err("background_rgb must have 3 channels".to_string());
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let background_rgb = [bg[0] as u8, bg[1] as u8, bg[2] as u8];

    let path_json = need(&root, "path")?;
    let phases_json = need(path_json, "phases")?
        .as_arr()
        .ok_or("phases not array")?;
    let mut phases = Vec::new();
    for p in phases_json {
        phases.push(Phase {
            profile: need(p, "profile")?
                .as_str()
                .ok_or("phase profile")?
                .to_string(),
            t_from: num(p, "t_from")?,
            t_to: num(p, "t_to")?,
            x_from: num(p, "x_from")?,
            x_to: num(p, "x_to")?,
        });
    }

    let ribbon = need(&root, "ribbon")?;
    let checker = need(ribbon, "checker")?;
    let tint_a_v = num_arr(checker, "tint_a_rgb")?;
    let tint_b_v = num_arr(checker, "tint_b_rgb")?;
    let mut width_curve = Vec::new();
    for pair in need(ribbon, "width_curve")?.as_arr().ok_or("width_curve")? {
        let items = pair.as_arr().ok_or("width_curve entry")?;
        if items.len() != 2 {
            return Err("width_curve entry must be [ratio, value]".to_string());
        }
        width_curve.push((
            items[0].as_f64().ok_or("width ratio")?,
            items[1].as_f64().ok_or("width value")?,
        ));
    }
    let mut gradient = Vec::new();
    for pair in need(ribbon, "color_gradient_rgba")?
        .as_arr()
        .ok_or("gradient")?
    {
        let items = pair.as_arr().ok_or("gradient entry")?;
        if items.len() != 2 {
            return Err("gradient entry must be [ratio, [r,g,b,a]]".to_string());
        }
        let rgba = items[1].as_arr().ok_or("gradient rgba")?;
        if rgba.len() != 4 {
            return Err("gradient rgba must have 4 channels".to_string());
        }
        let mut color = [0.0f64; 4];
        for (i, ch) in rgba.iter().enumerate() {
            color[i] = ch.as_f64().ok_or("gradient channel")?;
        }
        gradient.push((items[0].as_f64().ok_or("gradient ratio")?, color));
    }

    let motes = need(&root, "motes")?;
    let mote_color_v = num_arr(motes, "color_rgba")?;
    if mote_color_v.len() != 4 {
        return Err("motes.color_rgba must have 4 channels".to_string());
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let spawn_cap = num(ribbon, "estate_spawn_cap_per_frame")? as usize;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mote_cap = num(motes, "cap_per_frame")? as usize;

    let window = need(&root, "world_window")?;
    Ok(Spec {
        background_rgb,
        frames,
        phases,
        base_width: num(ribbon, "base_width")?,
        max_length: num(ribbon, "max_length")?,
        step: num(ribbon, "estate_step")?,
        spawn_cap,
        tile_world: num(checker, "tile_world")?,
        cells_per_tile: num(checker, "cells_per_tile")?,
        tint_a: [tint_a_v[0], tint_a_v[1], tint_a_v[2]],
        tint_b: [tint_b_v[0], tint_b_v[1], tint_b_v[2]],
        width_curve,
        gradient,
        mote_step: num(motes, "step")?,
        mote_cap,
        mote_coast_damping_per_s: num(motes, "coast_damping_per_s")?,
        mote_color: [
            mote_color_v[0],
            mote_color_v[1],
            mote_color_v[2],
            mote_color_v[3],
        ],
        mote_idle_interval_s: num(motes, "idle_interval_s")?,
        mote_life_s: num(motes, "life_s")?,
        mote_radius_world: num(motes, "radius_world")?,
        x_min: num(window, "x_min")?,
        x_max: num(window, "x_max")?,
        y_min: num(window, "y_min")?,
        y_max: num(window, "y_max")?,
    })
}

/// Driver position at time `t`: the spec's closed-form phases over the
/// centreline `y = 0.45 * sin(1.15 * x)`, `z = 0`.
fn driver_at(spec: &Spec, t: f64) -> Vec3 {
    let mut x = spec.phases[spec.phases.len() - 1].x_to;
    for phase in &spec.phases {
        if t <= phase.t_to || phase.t_from == phase.t_to {
            let span = phase.t_to - phase.t_from;
            let local = if span > 0.0 {
                ((t - phase.t_from) / span).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let shaped = match phase.profile.as_str() {
                "smoothstep" => local * local * (3.0 - 2.0 * local),
                "constant" => 0.0,
                _ => local, // "linear"
            };
            x = if phase.profile == "constant" {
                phase.x_from
            } else {
                phase.x_from + (phase.x_to - phase.x_from) * shaped
            };
            break;
        }
        x = phase.x_to;
    }
    Vec3::new(x, 0.45 * (1.15 * x).sin(), 0.0)
}

// ---------------------------------------------------------------------------
// Rasterizer: orthographic over the spec window, painter's algorithm.
// ---------------------------------------------------------------------------

struct Canvas {
    pixels: Vec<[f64; 3]>,
}

impl Canvas {
    fn new(background: [u8; 3]) -> Canvas {
        let bg = [
            f64::from(background[0]) / 255.0,
            f64::from(background[1]) / 255.0,
            f64::from(background[2]) / 255.0,
        ];
        Canvas {
            pixels: vec![bg; PANEL_W * PANEL_H],
        }
    }

    fn blend(&mut self, px: usize, py: usize, color: [f64; 4]) {
        if px >= PANEL_W || py >= PANEL_H {
            return;
        }
        let idx = py * PANEL_W + px;
        let alpha = color[3].clamp(0.0, 1.0);
        for ch in 0..3 {
            self.pixels[idx][ch] = color[ch] * alpha + self.pixels[idx][ch] * (1.0 - alpha);
        }
    }

    fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{PANEL_W} {PANEL_H}\n255\n").into_bytes();
        out.reserve(PANEL_W * PANEL_H * 3);
        for pixel in &self.pixels {
            for ch in pixel {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let byte = (ch.clamp(0.0, 1.0) * 255.0).round() as u8;
                out.push(byte);
            }
        }
        out
    }
}

/// Map a world point to continuous panel coordinates.
fn to_panel(spec: &Spec, p: Vec3) -> (f64, f64) {
    let fx = (p.x - spec.x_min) / (spec.x_max - spec.x_min) * (PANEL_W - 1) as f64;
    let fy = (spec.y_max - p.y) / (spec.y_max - spec.y_min) * (PANEL_H - 1) as f64;
    (fx, fy)
}

fn edge(ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64) -> f64 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

/// Rasterize one triangle with barycentric UV/colour interpolation.
#[allow(clippy::too_many_arguments)]
fn draw_triangle(canvas: &mut Canvas, spec: &Spec, verts: [(Vec3, [f64; 2], [f64; 4]); 3]) {
    let pts: [(f64, f64); 3] = [
        to_panel(spec, verts[0].0),
        to_panel(spec, verts[1].0),
        to_panel(spec, verts[2].0),
    ];
    let area = edge(pts[0].0, pts[0].1, pts[1].0, pts[1].1, pts[2].0, pts[2].1);
    if area == 0.0 {
        return;
    }
    let min_x = pts
        .iter()
        .map(|p| p.0)
        .fold(f64::INFINITY, f64::min)
        .floor();
    let max_x = pts
        .iter()
        .map(|p| p.0)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil();
    let min_y = pts
        .iter()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min)
        .floor();
    let max_y = pts
        .iter()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let x0 = (min_x.max(0.0)) as i64;
    #[allow(clippy::cast_possible_truncation)]
    let x1 = (max_x.min((PANEL_W - 1) as f64)) as i64;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let y0 = (min_y.max(0.0)) as i64;
    #[allow(clippy::cast_possible_truncation)]
    let y1 = (max_y.min((PANEL_H - 1) as f64)) as i64;
    for py in y0..=y1 {
        for px in x0..=x1 {
            let cx = px as f64 + 0.5;
            let cy = py as f64 + 0.5;
            let w0 = edge(pts[1].0, pts[1].1, pts[2].0, pts[2].1, cx, cy) / area;
            let w1 = edge(pts[2].0, pts[2].1, pts[0].0, pts[0].1, cx, cy) / area;
            let w2 = edge(pts[0].0, pts[0].1, pts[1].0, pts[1].1, cx, cy) / area;
            if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                continue;
            }
            let mut uv = [0.0f64; 2];
            let mut color = [0.0f64; 4];
            for ch in 0..2 {
                uv[ch] = w0 * verts[0].1[ch] + w1 * verts[1].1[ch] + w2 * verts[2].1[ch];
            }
            for ch in 0..4 {
                color[ch] = w0 * verts[0].2[ch] + w1 * verts[1].2[ch] + w2 * verts[2].2[ch];
            }
            // Checker shading from UV parity, per the spec: the cell is
            // floor(u * cells) + floor(v * cells); even cells take tint A.
            let cell =
                (uv[0] * spec.cells_per_tile).floor() + (uv[1] * spec.cells_per_tile).floor();
            #[allow(clippy::cast_possible_truncation)]
            let cell_i = cell as i64;
            let tint = if cell_i.rem_euclid(2) == 0 {
                spec.tint_a
            } else {
                spec.tint_b
            };
            let shaded = [
                color[0] * tint[0],
                color[1] * tint[1],
                color[2] * tint[2],
                color[3],
            ];
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            canvas.blend(px as usize, py as usize, shaded);
        }
    }
}

/// Draw the ribbon mesh tail-first so the head blends over the tail.
fn draw_mesh(canvas: &mut Canvas, spec: &Spec, mesh: &RibbonMesh) {
    let tri_count = mesh.indices.len() / 3;
    for tri in (0..tri_count).rev() {
        let mut verts = [(Vec3::ZERO, [0.0; 2], [0.0; 4]); 3];
        for (k, slot) in verts.iter_mut().enumerate() {
            let idx = mesh.indices[tri * 3 + k] as usize;
            *slot = (mesh.positions[idx], mesh.uvs[idx], mesh.colors[idx]);
        }
        draw_triangle(canvas, spec, verts);
    }
}

// ---------------------------------------------------------------------------
// Mote emitter (the estate skill's stepper, spec parameters).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Mote {
    pos: Vec3,
    vel: Vec3,
    age_s: f64,
}

/// Ring-buffer mote store with the slot-before-advance discipline.
struct MoteField {
    ring: Vec<Option<Mote>>,
    head_slot: usize,
    len: usize,
    accumulator: f64,
    idle_elapsed_s: f64,
}

impl MoteField {
    fn new(capacity: usize) -> MoteField {
        MoteField {
            ring: vec![None; capacity],
            head_slot: 0,
            len: 0,
            accumulator: 0.0,
            idle_elapsed_s: 0.0,
        }
    }

    fn spawn(&mut self, mote: Mote) {
        let slot = self.head_slot;
        self.ring[slot] = Some(mote);
        self.head_slot = (slot + 1) % self.ring.len();
        if self.len < self.ring.len() {
            self.len += 1;
        }
    }

    /// Advance one frame: lay motes by distance along the movement
    /// segment (cap per frame), coast live motes with damping, age them
    /// out, and breathe one mote per idle interval while still.
    fn advance(&mut self, spec: &Spec, start: Vec3, end: Vec3) {
        let segment = end.minus(start);
        let moved = segment.length();
        let tangent = if moved > 0.0 {
            segment.scale(1.0 / moved)
        } else {
            Vec3::ZERO
        };
        let accumulator_before = self.accumulator;
        self.accumulator += moved;
        let mut laid = 0usize;
        while self.accumulator >= spec.mote_step && laid < spec.mote_cap {
            self.accumulator -= spec.mote_step;
            laid += 1;
            #[allow(clippy::cast_precision_loss)]
            let along = (laid as f64) * spec.mote_step - accumulator_before;
            let t = if moved > 0.0 {
                (along / moved).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let pos = start.lerp(end, t);
            self.spawn(Mote {
                pos,
                vel: tangent.scale(0.05),
                age_s: 0.0,
            });
        }
        if moved == 0.0 {
            self.idle_elapsed_s += DT;
            if self.idle_elapsed_s >= spec.mote_idle_interval_s {
                self.idle_elapsed_s = 0.0;
                self.spawn(Mote {
                    pos: end,
                    vel: Vec3::ZERO,
                    age_s: 0.0,
                });
            }
        } else {
            self.idle_elapsed_s = 0.0;
        }
        let damp = 1.0 - spec.mote_coast_damping_per_s * DT;
        for slot in self.ring.iter_mut() {
            if let Some(mote) = slot {
                mote.age_s += DT;
                mote.vel = mote.vel.scale(damp);
                mote.pos = mote.pos.plus(mote.vel.scale(DT));
                if mote.age_s >= spec.mote_life_s {
                    *slot = None;
                }
            }
        }
    }

    fn draw(&self, canvas: &mut Canvas, spec: &Spec) {
        let (cx, cy) = (
            PANEL_W as f64 / (spec.x_max - spec.x_min),
            PANEL_H as f64 / (spec.y_max - spec.y_min),
        );
        let radius_px = spec.mote_radius_world * cx.min(cy);
        for slot in self.ring.iter() {
            let Some(mote) = slot else { continue };
            let life_frac = (1.0 - mote.age_s / spec.mote_life_s).clamp(0.0, 1.0);
            let mut color = spec.mote_color;
            color[3] *= life_frac;
            let (fx, fy) = to_panel(spec, mote.pos);
            #[allow(clippy::cast_possible_truncation)]
            let x0 = (fx - radius_px).floor() as i64;
            #[allow(clippy::cast_possible_truncation)]
            let x1 = (fx + radius_px).ceil() as i64;
            #[allow(clippy::cast_possible_truncation)]
            let y0 = (fy - radius_px).floor() as i64;
            #[allow(clippy::cast_possible_truncation)]
            let y1 = (fy + radius_px).ceil() as i64;
            for py in y0..=y1 {
                for px in x0..=x1 {
                    let dx = px as f64 + 0.5 - fx;
                    let dy = py as f64 + 0.5 - fy;
                    if dx * dx + dy * dy <= radius_px * radius_px {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        canvas.blend(px as usize, py as usize, color);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Render modes.
// ---------------------------------------------------------------------------

fn write_frame(out_dir: &Path, frame: usize, canvas: &Canvas) -> Result<(), String> {
    let path = out_dir.join(format!("frame-{frame:03}.ppm"));
    fs::write(&path, canvas.to_ppm()).map_err(|e| format!("write {}: {e}", path.display()))
}

fn run_render(spec_path: &Path, out_dir: &Path, motes: bool) -> Result<(), String> {
    let spec = load_spec(spec_path)?;
    fs::create_dir_all(out_dir).map_err(|e| format!("create out dir: {e}"))?;
    let width_curve = WidthCurve::new(&spec.width_curve).map_err(|e| e.to_string())?;
    let gradient = ColorGradient::new(&spec.gradient).map_err(|e| e.to_string())?;
    let config = RibbonConfig {
        step: spec.step,
        spawn_cap: spec.spawn_cap,
        max_length: spec.max_length,
        base_width: spec.base_width,
        tile_world: spec.tile_world,
    };
    let mut builder =
        RibbonBuilder::new(config, width_curve, gradient).map_err(|e| e.to_string())?;
    let mut field = MoteField::new(1024);
    let mut csv = String::from("frame,t,x,y,z\n");
    let mut previous = driver_at(&spec, 0.0);
    for frame in 0..spec.frames {
        let t = frame as f64 * DT;
        let head = driver_at(&spec, t);
        let mut canvas = Canvas::new(spec.background_rgb);
        if motes {
            field.advance(&spec, previous, head);
            field.draw(&mut canvas, &spec);
        } else {
            builder.advance(head).map_err(|e| e.to_string())?;
            let mesh = builder.build_mesh(CAMERA);
            draw_mesh(&mut canvas, &spec, &mesh);
        }
        previous = head;
        csv.push_str(&format!(
            "{frame},{t:.6},{:.6},{:.6},{:.6}\n",
            head.x, head.y, head.z
        ));
        write_frame(out_dir, frame, &canvas)?;
    }
    let csv_path = out_dir.join("head-positions.csv");
    fs::write(&csv_path, csv).map_err(|e| format!("write csv: {e}"))?;
    println!(
        "wrote {} frames + head-positions.csv to {}",
        spec.frames,
        out_dir.display()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Inspect REPL (the by-hand surface).
// ---------------------------------------------------------------------------

fn run_inspect() -> Result<(), String> {
    let width_curve = WidthCurve::new(&[(0.0, 0.35), (0.25, 1.0), (0.75, 1.0), (1.0, 0.0)])
        .map_err(|e| e.to_string())?;
    let gradient = ColorGradient::new(&[
        (0.0, [0.85, 0.98, 1.0, 1.0]),
        (0.45, [0.15, 0.85, 0.9, 1.0]),
        (1.0, [0.05, 0.2, 0.65, 0.0]),
    ])
    .map_err(|e| e.to_string())?;
    let mut builder = RibbonBuilder::new(RibbonConfig::default(), width_curve, gradient)
        .map_err(|e| e.to_string())?;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    println!("ribbon-demo inspect: advance <x> <y> <z> | points | sample <ratio> | mesh | quit");
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        match parts[0] {
            "quit" => break,
            "advance" => {
                if parts.len() != 4 {
                    println!("usage: advance <x> <y> <z>");
                    continue;
                }
                let parsed: Result<Vec<f64>, _> =
                    parts[1..].iter().map(|p| p.parse::<f64>()).collect();
                match parsed {
                    Ok(v) => match builder.advance(Vec3::new(v[0], v[1], v[2])) {
                        Ok(laid) => println!(
                            "laid {laid}; points {}; length {:.6}; travel {:.6}",
                            builder.point_count(),
                            builder.total_length(),
                            builder.travel()
                        ),
                        Err(e) => println!("error: {e}"),
                    },
                    Err(_) => println!("error: coordinates must be numbers"),
                }
            }
            "points" => {
                println!("age, x, y, z, s_abs");
                for (age, point) in builder.iter_head_first().enumerate() {
                    println!(
                        "{age}, {:.6}, {:.6}, {:.6}, {:.6}",
                        point.position.x, point.position.y, point.position.z, point.s_abs
                    );
                }
            }
            "sample" => {
                if parts.len() != 2 {
                    println!("usage: sample <ratio>");
                    continue;
                }
                match parts[1].parse::<f64>() {
                    Ok(ratio) => {
                        let width = builder.sample_width(ratio);
                        let color = builder.sample_color(ratio);
                        println!(
                            "ratio {ratio:.4}: width_mult {width:.6}; color [{:.4}, {:.4}, {:.4}, {:.4}]",
                            color[0], color[1], color[2], color[3]
                        );
                    }
                    Err(_) => println!("error: ratio must be a number"),
                }
            }
            "mesh" => {
                let mesh = builder.build_mesh(CAMERA);
                println!(
                    "vertices {}; indices {}; points {}",
                    mesh.positions.len(),
                    mesh.indices.len(),
                    builder.point_count()
                );
            }
            other => println!("unknown command: {other}"),
        }
        stdout.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("render") if args.len() == 4 => {
            run_render(Path::new(&args[2]), &PathBuf::from(&args[3]), false)
        }
        Some("render-motes") if args.len() == 4 => {
            run_render(Path::new(&args[2]), &PathBuf::from(&args[3]), true)
        }
        Some("inspect") if args.len() == 2 => run_inspect(),
        _ => Err(
            "usage: ribbon-demo <render|render-motes> <spec.json> <out-dir> | ribbon-demo inspect"
                .to_string(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ribbon-demo: {message}");
            ExitCode::FAILURE
        }
    }
}
