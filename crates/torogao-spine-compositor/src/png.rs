//! A minimal software rasterizer + PNG writer for the inspection
//! CLI's preview surface. Not a renderer: it fills each draw
//! item's triangles with the item's light colour (dark colour
//! ignored — two-colour shading is a texture-space operation that
//! belongs to engine surfaces) so a human can inspect composition,
//! draw order and clipping by eye. Clipping is honoured by a
//! point-in-polygon test per pixel centre.
//!
//! The PNG encoder is a from-scratch stored-block DEFLATE writer:
//! deterministic bytes for deterministic input, no dependencies.

use crate::compositor::FrameGeometry;

/// Rasterize a frame into an RGBA buffer of `w` x `h` pixels.
/// `bounds` is (x, y, width, height) in skeleton space; the y axis
/// is flipped (skeleton y-up, image y-down).
pub fn rasterize(
    frame: &FrameGeometry,
    bounds: (f32, f32, f32, f32),
    w: usize,
    h: usize,
) -> Vec<u8> {
    let mut buf = vec![0u8; w * h * 4];
    // background: opaque dark grey
    for px in buf.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[32, 32, 36, 255]);
    }
    let (bx, by, bw, bh) = bounds;
    if bw <= 0.0 || bh <= 0.0 || w == 0 || h == 0 {
        return buf;
    }
    let to_px = |x: f32, y: f32| -> (f32, f32) {
        (
            (x - bx) / bw * w as f32,
            h as f32 - (y - by) / bh * h as f32,
        )
    };
    for item in &frame.items {
        let clip_poly: Option<Vec<(f32, f32)>> = item.clip.as_ref().and_then(|name| {
            frame
                .clips
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, poly)| poly.iter().map(|p| to_px(p[0], p[1])).collect())
        });
        let col = [
            (item.light[0].clamp(0.0, 1.0) * 255.0) as u8,
            (item.light[1].clamp(0.0, 1.0) * 255.0) as u8,
            (item.light[2].clamp(0.0, 1.0) * 255.0) as u8,
            (item.light[3].clamp(0.0, 1.0) * 255.0) as u8,
        ];
        let pts: Vec<(f32, f32)> = item.vertices.iter().map(|v| to_px(v[0], v[1])).collect();
        for tri in item.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                pts[tri[0] as usize],
                pts[tri[1] as usize],
                pts[tri[2] as usize],
            );
            fill_triangle(&mut buf, w, h, [a, b, c], col, clip_poly.as_deref());
        }
    }
    buf
}

fn point_in_polygon(x: f32, y: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return true;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn fill_triangle(
    buf: &mut [u8],
    w: usize,
    h: usize,
    tri: [(f32, f32); 3],
    col: [u8; 4],
    clip: Option<&[(f32, f32)]>,
) {
    let (a, b, c) = (tri[0], tri[1], tri[2]);
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(w as f32 - 1.0) as usize;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(h as f32 - 1.0) as usize;
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area.abs() < 1e-9 {
        return;
    }
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((b.0 - px) * (c.1 - py) - (b.1 - py) * (c.0 - px)) / area;
            let w1 = ((c.0 - px) * (a.1 - py) - (c.1 - py) * (a.0 - px)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                if let Some(poly) = clip {
                    if !point_in_polygon(px, py, poly) {
                        continue;
                    }
                }
                let i = (y * w + x) * 4;
                // simple alpha-over onto the current pixel
                let alpha = col[3] as f32 / 255.0;
                for ch in 0..3 {
                    buf[i + ch] =
                        (col[ch] as f32 * alpha + buf[i + ch] as f32 * (1.0 - alpha)) as u8;
                }
                buf[i + 3] = 255;
            }
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, e) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB88320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *e = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

/// Encode an RGBA buffer as a PNG (filter-none rows, stored
/// DEFLATE blocks). Deterministic.
pub fn encode_png(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * 4 + 1) * h);
    for row in rgba.chunks_exact(w * 4) {
        raw.push(0u8);
        raw.extend_from_slice(row);
    }
    let mut z = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 6);
    z.extend_from_slice(&[0x78, 0x01]);
    let mut offset = 0;
    loop {
        let block = &raw[offset..(offset + 65535).min(raw.len())];
        let last = offset + block.len() >= raw.len();
        z.push(if last { 1 } else { 0 });
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
        offset += block.len();
        if last {
            break;
        }
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut png = Vec::new();
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

/// Rasterize a frame textured: each draw item samples its
/// atlas region's page image (see [`crate::atlas`]), the
/// texel multiplied by the item's light colour, alpha-over
/// in draw order, clipping honoured exactly as in
/// [`rasterize`]. `pages` is indexed by `Atlas::pages` order;
/// a `None` page (or an item whose region does not resolve)
/// falls back to the flat light-colour fill, so a partially
/// textured atlas still renders whole. Region-UV points in a
/// region's trim margin sample nothing (transparent), which
/// is what makes the compositor's full-original-size region
/// quads picture-correct. Two-colour dark tinting remains
/// unapplied, as in the flat rasterizer.
pub fn rasterize_textured(
    frame: &FrameGeometry,
    bounds: (f32, f32, f32, f32),
    w: usize,
    h: usize,
    atlas: &crate::atlas::Atlas,
    pages: &[Option<crate::atlas::PageImage>],
) -> Vec<u8> {
    let mut buf = vec![0u8; w * h * 4];
    for px in buf.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[32, 32, 36, 255]);
    }
    let (bx, by, bw, bh) = bounds;
    if bw <= 0.0 || bh <= 0.0 || w == 0 || h == 0 {
        return buf;
    }
    let to_px = |x: f32, y: f32| -> (f32, f32) {
        (
            (x - bx) / bw * w as f32,
            h as f32 - (y - by) / bh * h as f32,
        )
    };
    for item in &frame.items {
        let clip_poly: Option<Vec<(f32, f32)>> = item.clip.as_ref().and_then(|name| {
            frame
                .clips
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, poly)| poly.iter().map(|p| to_px(p[0], p[1])).collect())
        });
        let flat = [
            (item.light[0].clamp(0.0, 1.0) * 255.0) as u8,
            (item.light[1].clamp(0.0, 1.0) * 255.0) as u8,
            (item.light[2].clamp(0.0, 1.0) * 255.0) as u8,
            (item.light[3].clamp(0.0, 1.0) * 255.0) as u8,
        ];
        let textured = item
            .region
            .as_ref()
            .and_then(|name| atlas.find_region(name))
            .and_then(|region| {
                let page = atlas.pages.get(region.page)?;
                let image = pages.get(region.page)?.as_ref()?;
                Some((region, page, image))
            });
        let pts: Vec<(f32, f32)> = item.vertices.iter().map(|v| to_px(v[0], v[1])).collect();
        for tri in item.indices.as_chunks::<3>().0 {
            let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            let tpts = [pts[idx[0]], pts[idx[1]], pts[idx[2]]];
            match textured {
                Some((region, page, image)) => {
                    let uvs = [item.uvs[idx[0]], item.uvs[idx[1]], item.uvs[idx[2]]];
                    fill_triangle_textured(
                        &mut buf,
                        w,
                        h,
                        tpts,
                        uvs,
                        item.light,
                        region,
                        page,
                        image,
                        clip_poly.as_deref(),
                    );
                }
                None => fill_triangle(&mut buf, w, h, tpts, flat, clip_poly.as_deref()),
            }
        }
    }
    buf
}

#[allow(clippy::too_many_arguments)]
fn fill_triangle_textured(
    buf: &mut [u8],
    w: usize,
    h: usize,
    tri: [(f32, f32); 3],
    uvs: [[f32; 2]; 3],
    light: [f32; 4],
    region: &crate::atlas::AtlasRegion,
    page: &crate::atlas::AtlasPage,
    image: &crate::atlas::PageImage,
    clip: Option<&[(f32, f32)]>,
) {
    let (a, b, c) = (tri[0], tri[1], tri[2]);
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(w as f32 - 1.0) as usize;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(h as f32 - 1.0) as usize;
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area.abs() < 1e-9 {
        return;
    }
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((b.0 - px) * (c.1 - py) - (b.1 - py) * (c.0 - px)) / area;
            let w1 = ((c.0 - px) * (a.1 - py) - (c.1 - py) * (a.0 - px)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            if let Some(poly) = clip {
                if !point_in_polygon(px, py, poly) {
                    continue;
                }
            }
            let region_uv = [
                w0 * uvs[0][0] + w1 * uvs[1][0] + w2 * uvs[2][0],
                w0 * uvs[0][1] + w1 * uvs[1][1] + w2 * uvs[2][1],
            ];
            if !region.packed_contains(region_uv) {
                continue;
            }
            let page_uv = region.page_uv(page.width, page.height, region_uv);
            let texel = if page.mag_linear {
                image.sample_bilinear(page_uv)
            } else {
                image.sample_nearest(page_uv)
            };
            let alpha = (texel[3] * light[3]).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let i = (y * w + x) * 4;
            for ch in 0..3 {
                let src = texel[ch] * light[ch].clamp(0.0, 1.0);
                buf[i + ch] = (src * alpha * 255.0 + buf[i + ch] as f32 * (1.0 - alpha)) as u8;
            }
            buf[i + 3] = 255;
        }
    }
}
