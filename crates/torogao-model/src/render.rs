//! Software renderer: orthographic preview renders of mesh
//! parts to PNG, plus the standalone PNG encoder.
//!
//! Clean-room implementation from the PNG specification (ISO
//! 15948) and the zlib format (RFC 1950) with stored (uncom-
//! pressed) DEFLATE blocks (RFC 1951) — no external crates.
//!
//! The rasteriser is deliberately plain: orthographic
//! projection fitted to the combined bounding box, per-face
//! flat Lambert shading under one fixed studio light, an
//! `f64` z-buffer, no anti-aliasing and no dithering, so the
//! same input always produces the same bytes.

use crate::mesh::Mesh;

/// Which preview to render. `Quad` is the 2x2 contact sheet
/// `[Front, Right; Top, Iso]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Quad,
    Front,
    Back,
    Right,
    Left,
    Top,
    Iso,
}

const BACKGROUND: [u8; 3] = [24, 24, 28];

/// Fallback face colours for parts whose faces carry no
/// material, indexed by part position. Values are linear RGB.
const PALETTE: [[f32; 3]; 8] = [
    [0.80, 0.30, 0.22],
    [0.22, 0.55, 0.85],
    [0.30, 0.75, 0.35],
    [0.95, 0.65, 0.20],
    [0.60, 0.40, 0.85],
    [0.25, 0.75, 0.75],
    [0.90, 0.45, 0.65],
    [0.55, 0.55, 0.60],
];

/// Direction *towards* the fixed studio light (not normalised;
/// [`render_into`] normalises it).
const LIGHT_DIR: [f64; 3] = [0.4, -0.6, 0.75];
const AMBIENT: f64 = 0.25;

// ----------------------------------------------------------------
// CRC-32 / Adler-32 (PNG and zlib checksums)
// ----------------------------------------------------------------

const fn make_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = make_crc_table();

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
        crc = CRC_TABLE[idx] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

// ----------------------------------------------------------------
// PNG encoder
// ----------------------------------------------------------------

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

/// zlib stream wrapping `data` in stored DEFLATE blocks of at
/// most 65535 bytes each.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 11);
    out.push(0x78); // CMF: deflate, 32K window
    out.push(0x01); // FLG: check bits valid, no dictionary
    if data.is_empty() {
        out.push(1); // final stored block, length 0
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(!0u16).to_le_bytes());
    }
    let mut chunks = data.chunks(65535).peekable();
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(if last { 1 } else { 0 }); // BFINAL, BTYPE=00
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Encode an 8-bit RGB image (`rgb` is row-major, top row
/// first, 3 bytes per pixel, at least `w * h * 3` bytes) as a
/// PNG: filter byte 0 per scanline, zlib stored blocks.
/// Returns an empty vector when either dimension is zero.
pub fn encode_png(rgb: &[u8], w: u32, h: u32) -> Vec<u8> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let (w, h) = (w as usize, h as usize);
    let stride = w * 3;
    let mut raw = Vec::with_capacity((stride + 1) * h);
    for y in 0..h {
        raw.push(0); // filter: none
        let start = y * stride;
        for x in 0..stride {
            raw.push(rgb.get(start + x).copied().unwrap_or(0));
        }
    }
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(2); // colour type: truecolour RGB
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace

    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

// ----------------------------------------------------------------
// Rasteriser
// ----------------------------------------------------------------

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(a: [f64; 3]) -> [f64; 3] {
    let len = dot(a, a).sqrt();
    if len > 0.0 {
        [a[0] / len, a[1] / len, a[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Orthographic camera: world points project to
/// `(dot(p, right), dot(p, up))` on screen, with
/// `dot(p, depth)` increasing towards the viewer.
struct Cam {
    right: [f64; 3],
    up: [f64; 3],
    depth: [f64; 3],
}

/// Build a camera from the direction the viewer looks
/// (`forward`) and a world up hint.
fn cam_from(forward: [f64; 3], up_hint: [f64; 3]) -> Cam {
    let back = [-forward[0], -forward[1], -forward[2]];
    let right = normalize(cross(up_hint, back));
    let up = cross(back, right);
    Cam {
        right,
        up,
        depth: back,
    }
}

fn cam_for(view: View) -> Cam {
    match view {
        View::Front => cam_from([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        View::Back => cam_from([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        View::Right => cam_from([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        View::Left => cam_from([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        View::Top => cam_from([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        View::Iso => cam_from(normalize([-1.0, 1.0, -1.0]), [0.0, 0.0, 1.0]),
        View::Quad => cam_for(View::Iso), // never used directly
    }
}

/// Linear RGB -> 8-bit sRGB channel, gamma approximation
/// `pow(1/2.2)` as specified for this preview renderer.
fn to_srgb(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    (c.powf(1.0 / 2.2) * 255.0).round() as u8
}

/// Rasterise `parts` from `view` into the `vw` x `vh` region
/// of `canvas` (full canvas is `cw` x `ch`) at offset
/// `(ox, oy)`.
#[allow(clippy::too_many_arguments)]
fn render_into(
    canvas: &mut [u8],
    cw: u32,
    ox: u32,
    oy: u32,
    vw: u32,
    vh: u32,
    parts: &[(&str, &Mesh)],
    view: View,
) {
    if vw == 0 || vh == 0 {
        return;
    }
    let cam = cam_for(view);
    let light = normalize(LIGHT_DIR);

    // Fit: project every vertex, find the screen-space extent.
    let (mut umin, mut umax) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut vmin, mut vmax) = (f64::INFINITY, f64::NEG_INFINITY);
    for (_, mesh) in parts {
        for p in &mesh.verts {
            let u = dot(*p, cam.right);
            let v = dot(*p, cam.up);
            umin = umin.min(u);
            umax = umax.max(u);
            vmin = vmin.min(v);
            vmax = vmax.max(v);
        }
    }
    if !umin.is_finite() {
        return; // no vertices at all: background only
    }
    let uw = (umax - umin).max(1e-12);
    let vh_extent = (vmax - vmin).max(1e-12);
    let margin = (vw.min(vh) as f64 * 0.06).max(1.0);
    let scale = ((vw as f64 - 2.0 * margin) / uw).min((vh as f64 - 2.0 * margin) / vh_extent);
    let uc = (umin + umax) / 2.0;
    let vc = (vmin + vmax) / 2.0;
    let project = |p: [f64; 3]| -> (f64, f64, f64) {
        let sx = ox as f64 + vw as f64 / 2.0 + (dot(p, cam.right) - uc) * scale;
        let sy = oy as f64 + vh as f64 / 2.0 - (dot(p, cam.up) - vc) * scale;
        (sx, sy, dot(p, cam.depth))
    };

    let mut zbuf = vec![f64::NEG_INFINITY; (vw * vh) as usize];
    let cw = cw as usize;

    for (part_idx, (_, mesh)) in parts.iter().enumerate() {
        for (fi, f) in mesh.faces.iter().enumerate() {
            // Face colour: material base colour, else palette.
            let (base, emissive) = match f.mat {
                Some(mi) => match mesh.materials.get(mi as usize) {
                    Some(m) => (
                        [
                            f64::from(m.base_color[0]),
                            f64::from(m.base_color[1]),
                            f64::from(m.base_color[2]),
                        ],
                        [
                            f64::from(m.emissive[0]) * f64::from(m.emissive_strength),
                            f64::from(m.emissive[1]) * f64::from(m.emissive_strength),
                            f64::from(m.emissive[2]) * f64::from(m.emissive_strength),
                        ],
                    ),
                    None => (to_f64_3(PALETTE[part_idx % PALETTE.len()]), [0.0; 3]),
                },
                None => (to_f64_3(PALETTE[part_idx % PALETTE.len()]), [0.0; 3]),
            };
            let n = normalize(mesh.face_normal(fi));
            let diffuse = dot(n, light).max(0.0);
            let shade = AMBIENT + (1.0 - AMBIENT) * diffuse;
            let color = [
                to_srgb(base[0] * shade + emissive[0]),
                to_srgb(base[1] * shade + emissive[1]),
                to_srgb(base[2] * shade + emissive[2]),
            ];

            let pa = mesh.verts[f.verts[0] as usize];
            let pb = mesh.verts[f.verts[1] as usize];
            let pc = mesh.verts[f.verts[2] as usize];
            let a = project(pa);
            let b = project(pb);
            let c = project(pc);

            // Barycentric denominator (textbook form, c-based).
            let denom = (b.1 - c.1) * (a.0 - c.0) + (c.0 - b.0) * (a.1 - c.1);
            if denom == 0.0 || !denom.is_finite() {
                continue; // degenerate on screen
            }
            let min_x = a.0.min(b.0).min(c.0).floor().max(ox as f64) as i64;
            let max_x = a.0.max(b.0).max(c.0).ceil().min((ox + vw) as f64 - 1.0) as i64;
            let min_y = a.1.min(b.1).min(c.1).floor().max(oy as f64) as i64;
            let max_y = a.1.max(b.1).max(c.1).ceil().min((oy + vh) as f64 - 1.0) as i64;
            if max_x < min_x || max_y < min_y {
                continue;
            }
            for py in min_y..=max_y {
                for px in min_x..=max_x {
                    let sx = px as f64 + 0.5;
                    let sy = py as f64 + 0.5;
                    let la = ((b.1 - c.1) * (sx - c.0) + (c.0 - b.0) * (sy - c.1)) / denom;
                    let lb = ((c.1 - a.1) * (sx - c.0) + (a.0 - c.0) * (sy - c.1)) / denom;
                    let lc = 1.0 - la - lb;
                    if la < -1e-9 || lb < -1e-9 || lc < -1e-9 {
                        continue;
                    }
                    let depth = la * a.2 + lb * b.2 + lc * c.2;
                    let lx = (px - i64::from(ox)) as usize;
                    let ly = (py - i64::from(oy)) as usize;
                    let zi = ly * vw as usize + lx;
                    if depth > zbuf[zi] {
                        zbuf[zi] = depth;
                        let ci = ((py as usize) * cw + px as usize) * 3;
                        canvas[ci] = color[0];
                        canvas[ci + 1] = color[1];
                        canvas[ci + 2] = color[2];
                    }
                }
            }
        }
    }
}

fn to_f64_3(v: [f32; 3]) -> [f64; 3] {
    [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]
}

/// Render `parts` to a `size` x `size` PNG. A single view
/// fills the frame; `View::Quad` renders the 2x2 sheet
/// `[Front, Right; Top, Iso]` with each quadrant `size / 2`
/// square. Background is `(24, 24, 28)`. Face colour is the
/// material base colour (linear -> sRGB) when the face has a
/// material, otherwise a per-part palette colour. `size` is
/// clamped to `1..=4096` to bound memory. Deterministic: same
/// input, same bytes.
pub fn render_views(parts: &[(&str, &Mesh)], view: View, size: u32) -> Vec<u8> {
    let size = size.clamp(1, 4096);
    let mut canvas = vec![0u8; (size * size * 3) as usize];
    for px in canvas.as_chunks_mut::<3>().0 {
        px.copy_from_slice(&BACKGROUND);
    }
    match view {
        View::Quad => {
            let half = size / 2;
            render_into(&mut canvas, size, 0, 0, half, half, parts, View::Front);
            render_into(&mut canvas, size, half, 0, half, half, parts, View::Right);
            render_into(&mut canvas, size, 0, half, half, half, parts, View::Top);
            render_into(&mut canvas, size, half, half, half, half, parts, View::Iso);
        }
        single => {
            render_into(&mut canvas, size, 0, 0, size, size, parts, single);
        }
    }
    encode_png(&canvas, size, size)
}
