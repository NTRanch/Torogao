//! torogao-lookview — diagnostic look-switching viewport with
//! synchronized side-by-side candidate comparison (clean-room,
//! gap commission item 06 / T10).
//!
//! A single software-rendered viewport over a mesh asset whose shading
//! can be switched between diagnostic looks (PBR, cel, clay,
//! UV-checker, normal-map), whose animation clip can be scrubbed at
//! any speed in the admitted range (slow motion included), and which
//! can place 2–4 candidate assets side-by-side at one clip, one time
//! and one look so the comparison measures the assets only.
//!
//! Two surfaces, per estate doctrine: this library for code-driven use
//! (pure, deterministic functions) and the `torogao-lookview` binary
//! for use by hand. All entry points validate and fail with a named
//! [`ViewError`]; bad input never panics.

use std::fmt;

/// Admitted bounds.
pub const SIZE_MIN: u32 = 16;
pub const SIZE_MAX: u32 = 1024;
pub const CANDIDATES_MIN: usize = 2;
pub const CANDIDATES_MAX: usize = 4;
pub const SPEED_MIN: f32 = 0.05;
pub const SPEED_MAX: f32 = 2.0;
pub const VERTEX_LIMIT: usize = 1_000_000;
pub const FRAME_LIMIT: usize = 10_000;

/// Triangle mesh with per-vertex normals and UVs.
#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub verts: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tris: Vec<u32>,
}

/// Animation clip: one full vertex-position set per frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    pub fps: f32,
    pub frames: Vec<Vec<[f32; 3]>>,
}

/// Diagnostic shading looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Pbr,
    Cel,
    Clay,
    UvChecker,
    NormalMap,
}

impl Look {
    pub fn label(self) -> &'static str {
        match self {
            Look::Pbr => "pbr",
            Look::Cel => "cel",
            Look::Clay => "clay",
            Look::UvChecker => "uv-checker",
            Look::NormalMap => "normal-map",
        }
    }

    pub fn catalogue() -> [Look; 5] {
        [
            Look::Pbr,
            Look::Cel,
            Look::Clay,
            Look::UvChecker,
            Look::NormalMap,
        ]
    }

    pub fn from_label(s: &str) -> Result<Look, ViewError> {
        Ok(match s {
            "pbr" => Look::Pbr,
            "cel" => Look::Cel,
            "clay" => Look::Clay,
            "uv-checker" | "uvchecker" | "uv" => Look::UvChecker,
            "normal-map" | "normalmap" | "normals" => Look::NormalMap,
            other => return Err(ViewError::Look(other.to_string())),
        })
    }
}

/// Per-cell render settings.
#[derive(Debug, Clone, Copy)]
pub struct CellOpts {
    pub width: u32,
    pub height: u32,
    pub look: Look,
    /// Depth-discontinuity outline pass.
    pub outline: bool,
}

impl Default for CellOpts {
    fn default() -> Self {
        CellOpts {
            width: 256,
            height: 256,
            look: Look::Pbr,
            outline: false,
        }
    }
}

/// Rendered RGB frame, row-major.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

const BG: [u8; 3] = [26, 22, 30];
const BASE: [f32; 3] = [0.72, 0.48, 0.62];
const KEY_LIGHT: [f32; 3] = [0.55, 0.65, 0.52];

impl Frame {
    /// 24-bit BMP encoding (bottom-up rows, BGR).
    pub fn bmp(&self) -> Vec<u8> {
        let (w, h) = (self.width as usize, self.height as usize);
        let stride = (w * 3 + 3) & !3;
        let pixels = stride * h;
        let mut buf = Vec::with_capacity(54 + pixels);
        buf.extend_from_slice(b"BM");
        buf.extend_from_slice(&((54 + pixels) as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&54u32.to_le_bytes());
        buf.extend_from_slice(&40u32.to_le_bytes());
        buf.extend_from_slice(&(self.width as i32).to_le_bytes());
        buf.extend_from_slice(&(self.height as i32).to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&24u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(pixels as u32).to_le_bytes());
        buf.extend_from_slice(&[0u8; 16]);
        for row in (0..h).rev() {
            for x in 0..w {
                let s = (row * w + x) * 3;
                buf.extend_from_slice(&[self.rgb[s + 2], self.rgb[s + 1], self.rgb[s]]);
            }
            buf.resize(buf.len() + (stride - w * 3), 0);
        }
        buf
    }

    pub fn covered(&self) -> usize {
        self.rgb.chunks_exact(3).filter(|p| *p != BG).count()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ViewError {
    EmptyAsset,
    TooManyVerts(usize),
    AttrMismatch(&'static str),
    IndexRange(u32),
    NonFinite(usize),
    EmptyClip,
    TooManyFrames(usize),
    FrameVerts {
        frame: usize,
        want: usize,
        got: usize,
    },
    Fps(f32),
    Time(f32),
    Speed(f32),
    Size(u32),
    Candidates(usize),
    Look(String),
    Fixture(String),
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ViewError::EmptyAsset => write!(f, "asset has no vertices"),
            ViewError::TooManyVerts(n) => write!(f, "vertex count {n} exceeds {VERTEX_LIMIT}"),
            ViewError::AttrMismatch(w) => write!(f, "attribute count mismatch: {w}"),
            ViewError::IndexRange(i) => write!(f, "index {i} out of range"),
            ViewError::NonFinite(i) => write!(f, "vertex {i} is not finite"),
            ViewError::EmptyClip => write!(f, "clip has no frames"),
            ViewError::TooManyFrames(n) => write!(f, "frame count {n} exceeds {FRAME_LIMIT}"),
            ViewError::FrameVerts { frame, want, got } => {
                write!(f, "clip frame {frame}: {got} vertices, asset has {want}")
            }
            ViewError::Fps(v) => write!(f, "fps {v} outside (0, 240]"),
            ViewError::Time(v) => write!(f, "time {v} negative or non-finite"),
            ViewError::Speed(v) => write!(f, "speed {v} outside [{SPEED_MIN}, {SPEED_MAX}]"),
            ViewError::Size(v) => write!(f, "size {v} outside [{SIZE_MIN}, {SIZE_MAX}]"),
            ViewError::Candidates(n) => {
                write!(
                    f,
                    "candidate count {n} outside [{CANDIDATES_MIN}, {CANDIDATES_MAX}]"
                )
            }
            ViewError::Look(s) => write!(f, "unknown look '{s}'"),
            ViewError::Fixture(s) => write!(f, "unknown fixture '{s}'"),
        }
    }
}

impl std::error::Error for ViewError {}

fn all_finite(v: [f32; 3]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l <= f32::EPSILON {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / l, v[1] / l, v[2] / l]
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Asset {
    pub fn check(&self) -> Result<(), ViewError> {
        if self.verts.is_empty() {
            return Err(ViewError::EmptyAsset);
        }
        if self.verts.len() > VERTEX_LIMIT {
            return Err(ViewError::TooManyVerts(self.verts.len()));
        }
        if self.normals.len() != self.verts.len() {
            return Err(ViewError::AttrMismatch("normals"));
        }
        if self.uvs.len() != self.verts.len() {
            return Err(ViewError::AttrMismatch("uvs"));
        }
        if self.tris.len() % 3 != 0 {
            return Err(ViewError::AttrMismatch("tris not a multiple of 3"));
        }
        for (i, v) in self.verts.iter().enumerate() {
            if !all_finite(*v) {
                return Err(ViewError::NonFinite(i));
            }
        }
        let limit = self.verts.len() as u32;
        for &t in &self.tris {
            if t >= limit {
                return Err(ViewError::IndexRange(t));
            }
        }
        Ok(())
    }
}

impl Clip {
    pub fn check(&self, verts: usize) -> Result<(), ViewError> {
        if self.frames.is_empty() {
            return Err(ViewError::EmptyClip);
        }
        if self.frames.len() > FRAME_LIMIT {
            return Err(ViewError::TooManyFrames(self.frames.len()));
        }
        if !(self.fps > 0.0 && self.fps <= 240.0) {
            return Err(ViewError::Fps(self.fps));
        }
        for (fi, frame) in self.frames.iter().enumerate() {
            if frame.len() != verts {
                return Err(ViewError::FrameVerts {
                    frame: fi,
                    want: verts,
                    got: frame.len(),
                });
            }
            if frame.iter().any(|p| !all_finite(*p)) {
                return Err(ViewError::NonFinite(fi));
            }
        }
        Ok(())
    }
}

/// Scrub to an interpolated pose. Looping; speed multiplies time, so
/// slow motion is exact time scaling.
pub fn scrub(
    asset: &Asset,
    clip: &Clip,
    time_s: f32,
    speed: f32,
) -> Result<Vec<[f32; 3]>, ViewError> {
    asset.check()?;
    clip.check(asset.verts.len())?;
    if !time_s.is_finite() || time_s < 0.0 {
        return Err(ViewError::Time(time_s));
    }
    if !(SPEED_MIN..=SPEED_MAX).contains(&speed) {
        return Err(ViewError::Speed(speed));
    }
    let count = clip.frames.len();
    let mut cursor = (time_s * speed * clip.fps).rem_euclid(count as f32);
    if cursor >= count as f32 {
        cursor = 0.0;
    }
    let lo = cursor.floor() as usize % count;
    let hi = (lo + 1) % count;
    let mix = cursor - cursor.floor();
    Ok(clip.frames[lo]
        .iter()
        .zip(&clip.frames[hi])
        .map(|(a, b)| {
            [
                a[0] + (b[0] - a[0]) * mix,
                a[1] + (b[1] - a[1]) * mix,
                a[2] + (b[2] - a[2]) * mix,
            ]
        })
        .collect())
}

fn paint(look: Look, n: [f32; 3], uv: [f32; 2]) -> [u8; 3] {
    let key = unit(KEY_LIGHT);
    let ndotl = dot(n, key).clamp(0.0, 1.0);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    match look {
        Look::NormalMap => [
            byte(n[0] * 0.5 + 0.5),
            byte(n[1] * 0.5 + 0.5),
            byte(n[2] * 0.5 + 0.5),
        ],
        Look::UvChecker => {
            let cell = ((uv[0] * 6.0).floor() as i32 + (uv[1] * 6.0).floor() as i32).rem_euclid(2);
            let tone = if cell == 0 {
                [0.88, 0.85, 0.30]
            } else {
                [0.10, 0.28, 0.30]
            };
            let s = 0.30 + 0.70 * ndotl;
            [byte(tone[0] * s), byte(tone[1] * s), byte(tone[2] * s)]
        }
        Look::Clay => {
            let g = 0.22 + 0.78 * ndotl;
            [byte(g * 0.58), byte(g * 0.58), byte(g * 0.60)]
        }
        Look::Cel => {
            let steps = (ndotl * 3.0).floor() / 2.0;
            let s = 0.32 + 0.68 * steps.clamp(0.0, 1.0);
            [byte(BASE[0] * s), byte(BASE[1] * s), byte(BASE[2] * s)]
        }
        Look::Pbr => {
            let view = [0.0f32, 0.0, 1.0];
            let half = unit([key[0] + view[0], key[1] + view[1], key[2] + view[2]]);
            let spec = dot(n, half).clamp(0.0, 1.0).powf(24.0) * 0.30;
            let s = 0.16 + 0.84 * ndotl;
            [
                byte(BASE[0] * s + spec),
                byte(BASE[1] * s + spec),
                byte(BASE[2] * s + spec),
            ]
        }
    }
}

/// Render one posed asset. Orthographic front view fitted to the pose
/// bounds, z-buffered, deterministic.
pub fn draw(asset: &Asset, pose: &[[f32; 3]], opts: &CellOpts) -> Result<Frame, ViewError> {
    asset.check()?;
    if pose.len() != asset.verts.len() {
        return Err(ViewError::AttrMismatch("pose vertex count"));
    }
    if !(SIZE_MIN..=SIZE_MAX).contains(&opts.width) || !(SIZE_MIN..=SIZE_MAX).contains(&opts.height)
    {
        return Err(ViewError::Size(opts.width.max(opts.height)));
    }
    let (w, h) = (opts.width as usize, opts.height as usize);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for _ in 0..w * h {
        rgb.extend_from_slice(&BG);
    }
    let mut depth = vec![f32::NEG_INFINITY; w * h];

    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for p in pose {
        lo[0] = lo[0].min(p[0]);
        lo[1] = lo[1].min(p[1]);
        hi[0] = hi[0].max(p[0]);
        hi[1] = hi[1].max(p[1]);
    }
    let span = ((hi[0] - lo[0]).max(hi[1] - lo[1])).max(1e-6);
    let scale = (w.min(h) as f32 * 0.88) / span;
    let (cx, cy) = ((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
    let to_screen = |p: [f32; 3]| {
        [
            (p[0] - cx) * scale + w as f32 / 2.0,
            h as f32 / 2.0 - (p[1] - cy) * scale,
            p[2],
        ]
    };

    for tri in asset.tris.chunks_exact(3) {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let (a, b, c) = (
            to_screen(pose[ia]),
            to_screen(pose[ib]),
            to_screen(pose[ic]),
        );
        let area = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        if area.abs() < 1e-9 {
            continue;
        }
        // Front-face test from the posed geometry (skipped for the
        // normal look, which reads back faces either way).
        let u = [
            pose[ib][0] - pose[ia][0],
            pose[ib][1] - pose[ia][1],
            pose[ib][2] - pose[ia][2],
        ];
        let v = [
            pose[ic][0] - pose[ia][0],
            pose[ic][1] - pose[ia][1],
            pose[ic][2] - pose[ia][2],
        ];
        let facing = unit([
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ])[2];
        if facing <= 0.0 && opts.look != Look::NormalMap {
            continue;
        }
        let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let x1 = a[0].max(b[0]).max(c[0]).ceil().min((w - 1) as f32) as usize;
        let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let y1 = a[1].max(b[1]).max(c[1]).ceil().min((h - 1) as f32) as usize;
        if x1 < x0 || y1 < y0 {
            continue;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let l0 = ((b[1] - c[1]) * (px - c[0]) + (c[0] - b[0]) * (py - c[1])) / area;
                let l1 = ((c[1] - a[1]) * (px - c[0]) + (a[0] - c[0]) * (py - c[1])) / area;
                let l2 = 1.0 - l0 - l1;
                if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                    continue;
                }
                let z = l0 * a[2] + l1 * b[2] + l2 * c[2];
                let at = y * w + x;
                if z <= depth[at] {
                    continue;
                }
                depth[at] = z;
                let n = unit([
                    l0 * asset.normals[ia][0]
                        + l1 * asset.normals[ib][0]
                        + l2 * asset.normals[ic][0],
                    l0 * asset.normals[ia][1]
                        + l1 * asset.normals[ib][1]
                        + l2 * asset.normals[ic][1],
                    l0 * asset.normals[ia][2]
                        + l1 * asset.normals[ib][2]
                        + l2 * asset.normals[ic][2],
                ]);
                let uv = [
                    l0 * asset.uvs[ia][0] + l1 * asset.uvs[ib][0] + l2 * asset.uvs[ic][0],
                    l0 * asset.uvs[ia][1] + l1 * asset.uvs[ib][1] + l2 * asset.uvs[ic][1],
                ];
                let col = paint(opts.look, n, uv);
                rgb[at * 3] = col[0];
                rgb[at * 3 + 1] = col[1];
                rgb[at * 3 + 2] = col[2];
            }
        }
    }

    if opts.outline {
        let mut marks = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let at = y * w + x;
                if !depth[at].is_finite() {
                    continue;
                }
                marks[at] = x + 1 >= w
                    || y + 1 >= h
                    || (depth[at] - depth[at + 1]).abs() > 0.05
                    || (depth[at] - depth[at + w]).abs() > 0.05;
            }
        }
        for (at, &m) in marks.iter().enumerate() {
            if m {
                rgb[at * 3] = 10;
                rgb[at * 3 + 1] = 8;
                rgb[at * 3 + 2] = 12;
            }
        }
    }

    Ok(Frame {
        width: opts.width,
        height: opts.height,
        rgb,
    })
}

/// Draw one candidate at a moment in its clip (rest pose without one).
pub fn draw_at(
    asset: &Asset,
    clip: Option<&Clip>,
    time_s: f32,
    speed: f32,
    opts: &CellOpts,
) -> Result<Frame, ViewError> {
    match clip {
        Some(c) => draw(asset, &scrub(asset, c, time_s, speed)?, opts),
        None => draw(asset, &asset.verts, opts),
    }
}

/// One entry of a synchronized comparison.
pub struct Entry<'a> {
    pub asset: &'a Asset,
    pub clip: Option<&'a Clip>,
}

/// Side-by-side comparison of 2–4 candidates at one time, one speed,
/// one look — synchronization is structural, not by convention.
/// Four candidates tile 2×2; fewer tile in one row.
pub fn compare(
    entries: &[Entry<'_>],
    time_s: f32,
    speed: f32,
    opts: &CellOpts,
) -> Result<Frame, ViewError> {
    if !(CANDIDATES_MIN..=CANDIDATES_MAX).contains(&entries.len()) {
        return Err(ViewError::Candidates(entries.len()));
    }
    let mut cells = Vec::with_capacity(entries.len());
    for e in entries {
        cells.push(draw_at(e.asset, e.clip, time_s, speed, opts)?);
    }
    let (cw, ch) = (opts.width as usize, opts.height as usize);
    let (cols, rows) = if entries.len() == 4 {
        (2, 2)
    } else {
        (entries.len(), 1)
    };
    let (gw, gh) = (cw * cols, ch * rows);
    let mut rgb = Vec::with_capacity(gw * gh * 3);
    for _ in 0..gw * gh {
        rgb.extend_from_slice(&BG);
    }
    for (i, cell) in cells.iter().enumerate() {
        let (ox, oy) = ((i % cols) * cw, (i / cols) * ch);
        for y in 0..ch {
            let src = y * cw * 3;
            let dst = ((oy + y) * gw + ox) * 3;
            rgb[dst..dst + cw * 3].copy_from_slice(&cell.rgb[src..src + cw * 3]);
        }
    }
    Ok(Frame {
        width: gw as u32,
        height: gh as u32,
        rgb,
    })
}

/// Built-in fixtures (`a`–`d`): procedural UV spheres with a looping
/// pulse clip, proportions differing per letter. No assets on disk.
pub fn fixture(name: &str) -> Result<(Asset, Clip), ViewError> {
    let (wide, tall, phase) = match name {
        "a" => (1.0f32, 1.30f32, 0.0f32),
        "b" => (1.25f32, 1.05f32, 1.1f32),
        "c" => (0.85f32, 1.50f32, 2.4f32),
        "d" => (1.40f32, 0.95f32, 3.9f32),
        _ => return Err(ViewError::Fixture(name.to_string())),
    };
    let (sectors, rings) = (24usize, 16usize);
    let mut verts = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let theta = v * std::f32::consts::PI;
        for s in 0..=sectors {
            let u = s as f32 / sectors as f32;
            let phi = u * std::f32::consts::TAU;
            let n = [
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            ];
            normals.push(n);
            verts.push([n[0] * wide, n[1] * tall, n[2] * wide]);
            uvs.push([u, v]);
        }
    }
    let stride = sectors + 1;
    let mut tris = Vec::new();
    for r in 0..rings {
        for s in 0..sectors {
            let (i0, i1) = (r * stride + s, r * stride + s + 1);
            let (i2, i3) = (i0 + stride, i1 + stride);
            tris.extend_from_slice(&[
                i0 as u32, i2 as u32, i1 as u32, i1 as u32, i2 as u32, i3 as u32,
            ]);
        }
    }
    let asset = Asset {
        verts,
        normals,
        uvs,
        tris,
    };
    let frames = (0..8)
        .map(|f| {
            let t = f as f32 / 8.0 * std::f32::consts::TAU + phase;
            asset
                .verts
                .iter()
                .zip(&asset.normals)
                .map(|(p, n)| {
                    let d = 0.06 * (t + p[1] * 2.2).sin();
                    [p[0] + n[0] * d, p[1] + n[1] * d, p[2] + n[2] * d]
                })
                .collect()
        })
        .collect();
    Ok((
        asset,
        Clip {
            name: format!("fixture-{name}-pulse"),
            fps: 8.0,
            frames,
        },
    ))
}
