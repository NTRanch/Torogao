//! The deterministic CPU rasterizer: what a stage state
//! looks like, as pixels a gate can hash.
//!
//! 640×360 RGBA. The background is cover-fit; sprites are
//! contain-fit, bottom-aligned, centred on their named anchor
//! (left 0.25, centre 0.5, right 0.75 of the width; unknown
//! anchors fall back to centre). Resampling is nearest
//! neighbour — chosen for bit-determinism across machines, not
//! for beauty; shells own pretty rendering. When the dialogue
//! window is shown and a line is current, a translucent text
//! band is composited over the bottom quarter. Missing files
//! are skipped and named in the report — never guessed.
//!
//! Frame identity: FNV-1a 64 over the RGBA bytes, plus the
//! lit-pixel count (pixels differing from the empty-stage
//! frame: opaque black).

use crate::core::StageSnapshot;
use crate::format::Script;
use serde::Serialize;
use std::path::Path;

/// Frame width in pixels.
pub const FRAME_W: u32 = 640;
/// Frame height in pixels.
pub const FRAME_H: u32 = 360;

/// One layer of a frame report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LayerReport {
    /// The stage name (image name, `text-band` for the band).
    pub name: String,
    /// The backing file, when the name resolved to one.
    pub file: Option<String>,
    /// Whether pixels were actually composited for this layer
    /// (false for unresolved names and movie files, which the
    /// rasterizer does not decode).
    pub drawn: bool,
}

/// What a rendered frame measured.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FrameReport {
    /// Frame width.
    pub width: u32,
    /// Frame height.
    pub height: u32,
    /// Pixels differing from the empty-stage frame.
    pub lit_pixels: usize,
    /// FNV-1a 64 over the RGBA bytes, lowercase hex.
    pub hash: String,
    /// Layers in composite order.
    pub layers: Vec<LayerReport>,
}

fn fnv1a(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn anchor_fraction(at: Option<&str>) -> (i64, i64) {
    // (numerator, denominator) so no float enters the layout.
    match at {
        Some("left") => (1, 4),
        Some("right") => (3, 4),
        _ => (1, 2),
    }
}

/// Composites `src` (RGBA, sw×sh) onto `dst` with integer
/// source-over blending. `fit_cover` scales to cover the whole
/// canvas (backgrounds); otherwise the image is contain-fit
/// into the canvas, bottom-aligned, centred at the anchor.
fn composite(dst: &mut [u8], src: &image::RgbaImage, fit_cover: bool, anchor: Option<&str>) {
    let (sw, sh) = (i64::from(src.width()), i64::from(src.height()));
    let (cw, ch) = (i64::from(FRAME_W), i64::from(FRAME_H));
    if sw <= 0 || sh <= 0 {
        return;
    }
    // Scaled size, integer: cover takes the larger ratio,
    // contain the smaller.
    let (dw, dh) = if (cw * sh > ch * sw) == fit_cover {
        (cw, sh * cw / sw)
    } else {
        (sw * ch / sh, ch)
    };
    if dw <= 0 || dh <= 0 {
        return;
    }
    let (an, ad) = anchor_fraction(anchor);
    let ox = if fit_cover {
        (cw - dw) / 2
    } else {
        cw * an / ad - dw / 2
    };
    let oy = ch - dh;
    for dy in 0..ch {
        let sy = (dy - oy) * sh / dh;
        if sy < 0 || sy >= sh {
            continue;
        }
        for dx in 0..cw {
            let sx = (dx - ox) * sw / dw;
            if sx < 0 || sx >= sw {
                continue;
            }
            let sp = src.get_pixel(sx as u32, sy as u32).0;
            let a = i64::from(sp[3]);
            if a == 0 {
                continue;
            }
            let di = ((dy * cw + dx) * 4) as usize;
            if a == 255 {
                dst[di..di + 4].copy_from_slice(&sp);
            } else {
                for c in 0..3 {
                    let s = i64::from(sp[c]);
                    let d = i64::from(dst[di + c]);
                    dst[di + c] = ((s * a + d * (255 - a)) / 255) as u8;
                }
                dst[di + 3] = 255;
            }
        }
    }
}

fn load_layer(
    script: &Script,
    assets: &Path,
    name: &str,
) -> (Option<String>, Option<image::RgbaImage>) {
    let Some(def) = script.images.get(name) else {
        return (None, None);
    };
    // A movie definition presents its poster file when it has
    // one; the movie itself is not decoded by this rasterizer.
    let Some(file) = &def.file else {
        return (def.movie.clone(), None);
    };
    let path = assets.join(file);
    match image::open(&path) {
        Ok(img) => (Some(file.clone()), Some(img.to_rgba8())),
        Err(_) => (Some(file.clone()), None),
    }
}

/// Renders one stage state to an RGBA frame plus its report.
/// `assets` is the game root the script's image files are
/// relative to.
#[must_use]
pub fn render_frame(
    script: &Script,
    stage: &StageSnapshot,
    assets: &Path,
) -> (Vec<u8>, FrameReport) {
    let mut frame = vec![0u8; (FRAME_W * FRAME_H * 4) as usize];
    for px in frame.chunks_exact_mut(4) {
        px[3] = 255;
    }
    let mut layers = Vec::new();
    if let Some(bg) = &stage.background {
        let (file, img) = load_layer(script, assets, bg);
        let drawn = img.is_some();
        if let Some(img) = img {
            composite(&mut frame, &img, true, None);
        }
        layers.push(LayerReport {
            name: bg.clone(),
            file,
            drawn,
        });
    }
    for (image_name, at) in &stage.sprites {
        let (file, img) = load_layer(script, assets, image_name);
        let drawn = img.is_some();
        if let Some(img) = img {
            composite(&mut frame, &img, false, at.as_deref());
        }
        layers.push(LayerReport {
            name: image_name.clone(),
            file,
            drawn,
        });
    }
    if stage.window_shown && stage.has_line {
        // Text band: bottom quarter at 160/255 black.
        let band_top = i64::from(FRAME_H) * 3 / 4;
        for dy in band_top..i64::from(FRAME_H) {
            for dx in 0..i64::from(FRAME_W) {
                let di = ((dy * i64::from(FRAME_W) + dx) * 4) as usize;
                for c in 0..3 {
                    let d = i64::from(frame[di + c]);
                    frame[di + c] = (d * (255 - 160) / 255) as u8;
                }
            }
        }
        layers.push(LayerReport {
            name: "text-band".to_string(),
            file: None,
            drawn: true,
        });
    }
    let lit_pixels = frame
        .chunks_exact(4)
        .filter(|px| px[0] != 0 || px[1] != 0 || px[2] != 0)
        .count();
    let report = FrameReport {
        width: FRAME_W,
        height: FRAME_H,
        lit_pixels,
        hash: fnv1a(&frame),
        layers,
    };
    (frame, report)
}
