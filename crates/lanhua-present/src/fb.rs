//! A CPU framebuffer in softbuffer's pixel format
//! (`0x00RRGGBB` in a `u32`), so the app shell can present it
//! without a conversion pass. All drawing is clipped; coordinates
//! are signed so partially off-screen blits are natural.

use image::RgbaImage;

pub type Rgb = (u8, u8, u8);

pub fn pack(rgb: Rgb) -> u32 {
    ((rgb.0 as u32) << 16) | ((rgb.1 as u32) << 8) | rgb.2 as u32
}

fn blend_over(dst: u32, rgb: Rgb, alpha: u8) -> u32 {
    if alpha == 0 {
        return dst;
    }
    if alpha == 255 {
        return pack(rgb);
    }
    let a = alpha as u32;
    let inv = 255 - a;
    let r = (((dst >> 16) & 0xff) * inv + rgb.0 as u32 * a) / 255;
    let g = (((dst >> 8) & 0xff) * inv + rgb.1 as u32 * a) / 255;
    let b = ((dst & 0xff) * inv + rgb.2 as u32 * a) / 255;
    (r << 16) | (g << 8) | b
}

#[derive(Debug, Clone)]
pub struct Framebuffer {
    pub width: u32,
    pub height: u32,
    px: Vec<u32>,
}

impl Framebuffer {
    pub fn new(width: u32, height: u32) -> Framebuffer {
        Framebuffer {
            width,
            height,
            px: vec![0; (width * height) as usize],
        }
    }

    pub fn as_slice(&self) -> &[u32] {
        &self.px
    }

    pub fn clear(&mut self, rgb: Rgb) {
        let v = pack(rgb);
        self.px.fill(v);
    }

    pub fn set(&mut self, x: i32, y: i32, rgb: Rgb) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            self.px[(y as u32 * self.width + x as u32) as usize] = pack(rgb);
        }
    }

    pub fn blend(&mut self, x: i32, y: i32, rgb: Rgb, alpha: u8) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            let i = (y as u32 * self.width + x as u32) as usize;
            self.px[i] = blend_over(self.px[i], rgb, alpha);
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: Rgb) {
        self.fill_rect_alpha(x, y, w, h, rgb, 255);
    }

    pub fn fill_rect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: Rgb, alpha: u8) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width as i32);
        let y1 = (y + h).min(self.height as i32);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let i = (yy as u32 * self.width + xx as u32) as usize;
                self.px[i] = blend_over(self.px[i], rgb, alpha);
            }
        }
    }

    pub fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: Rgb) {
        self.fill_rect(x, y, w, 1, rgb);
        self.fill_rect(x, y + h - 1, w, 1, rgb);
        self.fill_rect(x, y, 1, h, rgb);
        self.fill_rect(x + w - 1, y, 1, h, rgb);
    }

    /// Alpha-blit a whole image at (dx, dy).
    pub fn blit(&mut self, img: &RgbaImage, dx: i32, dy: i32) {
        self.blit_region(
            img,
            Rect {
                x: 0,
                y: 0,
                w: img.width() as i32,
                h: img.height() as i32,
            },
            dx,
            dy,
        );
    }

    /// Alpha-blit a source rectangle at (dx, dy), unscaled.
    pub fn blit_region(&mut self, img: &RgbaImage, src: Rect, dx: i32, dy: i32) {
        for row in 0..src.h {
            let src_y = src.y + row;
            if src_y < 0 || src_y >= img.height() as i32 {
                continue;
            }
            for col in 0..src.w {
                let src_x = src.x + col;
                if src_x < 0 || src_x >= img.width() as i32 {
                    continue;
                }
                let p = img.get_pixel(src_x as u32, src_y as u32).0;
                if p[3] == 0 {
                    continue;
                }
                self.blend(dx + col, dy + row, (p[0], p[1], p[2]), p[3]);
            }
        }
    }

    /// Alpha-blit a source rectangle scaled (nearest) into a
    /// destination rectangle.
    pub fn blit_region_scaled(&mut self, img: &RgbaImage, src: Rect, dst: Rect) {
        if src.w <= 0 || src.h <= 0 || dst.w <= 0 || dst.h <= 0 {
            return;
        }
        for row in 0..dst.h {
            let src_y = src.y + (row * src.h) / dst.h;
            if src_y < 0 || src_y >= img.height() as i32 {
                continue;
            }
            for col in 0..dst.w {
                let src_x = src.x + (col * src.w) / dst.w;
                if src_x < 0 || src_x >= img.width() as i32 {
                    continue;
                }
                let p = img.get_pixel(src_x as u32, src_y as u32).0;
                if p[3] == 0 {
                    continue;
                }
                self.blend(dst.x + col, dst.y + row, (p[0], p[1], p[2]), p[3]);
            }
        }
    }
}

/// An axis-aligned rectangle in pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_and_clip() {
        let mut fb = Framebuffer::new(4, 4);
        fb.clear((0, 0, 0));
        fb.blend(1, 1, (255, 255, 255), 128);
        let v = fb.as_slice()[5];
        assert!(
            v > 0x007f_0000 - 0x10000 && v < 0x0081_0000 + 0x10000,
            "{v:#x}"
        );
        fb.set(-1, -1, (255, 0, 0)); // clipped, no panic
        fb.fill_rect(-2, -2, 3, 3, (10, 20, 30));
        assert_eq!(fb.as_slice()[0], pack((10, 20, 30)));
    }
}
