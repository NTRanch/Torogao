//! Text drawing over the framebuffer with ab_glyph. The game
//! ships its own fonts in the asset pack (`Data/YujiSyuku-Regular.ttf`
//! is Game.dat's `font_name`); the app extracts that font from the
//! pack, so rendering uses the title's own typeface. Wrapping is
//! character-based (CJK text has no spaces to break on; Latin runs
//! break at spaces when one is in reach).

use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont, point};

use crate::fb::{Framebuffer, Rgb};

#[derive(Debug)]
pub struct TextDraw {
    font: FontRef<'static>,
}

impl TextDraw {
    pub fn from_bytes(bytes: &[u8]) -> Option<TextDraw> {
        // Leak the font bytes for a 'static FontRef (the house
        // pattern from the Maji shell; the font lives as long as
        // the process).
        let leaked: &'static [u8] = Box::leak(bytes.to_vec().into_boxed_slice());
        FontRef::try_from_slice(leaked)
            .ok()
            .map(|font| TextDraw { font })
    }

    pub fn measure(&self, text: &str, size: f32) -> f32 {
        let scale = PxScale::from(size);
        let scaled = self.font.as_scaled(scale);
        text.chars()
            .map(|c| scaled.h_advance(self.font.glyph_id(c)))
            .sum()
    }

    /// Wrap `text` to lines of at most `max_width` px at `size`.
    /// Explicit newlines are honoured.
    pub fn wrap(&self, text: &str, size: f32, max_width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for para in text.split('\n') {
            if para.is_empty() {
                lines.push(String::new());
                continue;
            }
            let mut cur = String::new();
            let mut cur_w = 0.0f32;
            let mut last_space: Option<usize> = None;
            for c in para.chars() {
                let w = self.measure(&c.to_string(), size);
                if c == ' ' {
                    last_space = Some(cur.len());
                }
                if cur_w + w > max_width && !cur.is_empty() {
                    // Break at the last space when it is not too
                    // far back; otherwise break here (CJK style).
                    let break_at = match last_space {
                        Some(pos) if cur.len() - pos <= 12 => pos,
                        _ => cur.len(),
                    };
                    let rest = cur.split_off(break_at);
                    lines.push(std::mem::take(&mut cur));
                    cur = rest.trim_start().to_string();
                    cur_w = self.measure(&cur, size);
                    last_space = None;
                }
                cur.push(c);
                cur_w += w;
            }
            lines.push(cur);
        }
        lines
    }

    /// Draw one line; (x, y) is the top-left of the line box.
    pub fn draw(&self, fb: &mut Framebuffer, x: i32, y: i32, size: f32, color: Rgb, text: &str) {
        let scale = PxScale::from(size);
        let scaled = self.font.as_scaled(scale);
        let ascent = scaled.ascent();
        let mut pen_x = x as f32;
        for c in text.chars() {
            let gid = self.font.glyph_id(c);
            let adv = scaled.h_advance(gid);
            let glyph: Glyph = gid.with_scale_and_position(scale, point(pen_x, y as f32 + ascent));
            if let Some(outlined) = self.font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, coverage| {
                    if coverage > 0.01 {
                        let alpha = (coverage * 255.0) as u8;
                        fb.blend(
                            bounds.min.x as i32 + gx as i32,
                            bounds.min.y as i32 + gy as i32,
                            color,
                            alpha,
                        );
                    }
                });
            }
            pen_x += adv;
        }
    }

    /// Draw wrapped text; returns the y just past the last line.
    pub fn draw_wrapped(
        &self,
        fb: &mut Framebuffer,
        x: i32,
        y: i32,
        size: f32,
        line_h: i32,
        max_width: f32,
        color: Rgb,
        text: &str,
        max_lines: usize,
    ) -> i32 {
        let lines = self.wrap(text, size, max_width);
        let mut yy = y;
        for line in lines.iter().take(max_lines) {
            self.draw(fb, x, yy, size, color, line);
            yy += line_h;
        }
        yy
    }
}
