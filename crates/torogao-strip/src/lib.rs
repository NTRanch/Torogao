//! Strip / GIF authoring tooling for torogao.
//!
//! The behavioural specification is the estate's strip
//! tooling of record, the lumen root library's animation
//! module (`src/animation.rs` in lumen, pinned by the
//! consumer-coverage census of 2026-12-08): 12-frame idle
//! loops at 144x288, 200 ms per frame, loops forever.
//! This crate is torogao's own implementation of that
//! mechanism, in torogao's idiom (typed refusals, bounded
//! work, no hidden behaviour) — no lumen source crosses
//! trees; the two engines stay independently usable and
//! each carries the mechanism in its own code.
//!
//! Contract summary:
//! - Accepted: RGBA images; strips must have width
//!   divisible by frame count.
//! - Bounds: frame count 1..=64; image dimensions at
//!   most [`MAX_DIMENSION`] on either axis.
//! - Failure behaviour: parameters are validated before
//!   any file is created; a refused input produces no
//!   output artefact, partial or otherwise. Per-frame
//!   GIF assembly writes atomically (temp file + rename).

#![forbid(unsafe_code)]

use std::fmt;
use std::path::Path;

use image::{Rgba, RgbaImage};

/// Standard idle GIF output width (matches the README table).
pub const IDLE_GIF_WIDTH: u32 = 144;
/// Standard idle GIF output height (matches the README table).
pub const IDLE_GIF_HEIGHT: u32 = 288;
/// Standard frame duration for a breathing idle (ms).
/// 12 frames = ~2.4 s loop.
pub const IDLE_FRAME_DURATION_MS: u32 = 200;
/// Alpha threshold below which pixels are forced fully
/// transparent. Kills the edge "traces" from generation
/// and scaling.
pub const ALPHA_CLEAN_THRESHOLD: u8 = 16;
/// Maximum frame count accepted by [`split_strip`].
pub const MAX_FRAMES: u32 = 64;
/// Maximum accepted image dimension (either axis).
pub const MAX_DIMENSION: u32 = 8192;
/// Floor applied to per-frame delays in
/// [`build_gif_with_delays`] (ms). Mirrors the lumen CLI's
/// per-frame GIF writer, which clamps each duration to at
/// least 20 ms; the uniform-delay writer does not clamp.
pub const MIN_FRAME_DURATION_MS: u32 = 20;

/// A named refusal from the strip tooling. Every variant
/// message names the offending parameter or frame.
#[derive(Debug)]
pub enum StripError {
    /// A parameter failed validation (named in the message).
    BadParam(String),
    /// A filesystem operation failed.
    Io(String),
    /// An image failed to decode or encode.
    Image(String),
}

impl fmt::Display for StripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StripError::BadParam(m) => write!(f, "bad parameter: {m}"),
            StripError::Io(m) => write!(f, "io: {m}"),
            StripError::Image(m) => write!(f, "image: {m}"),
        }
    }
}

impl std::error::Error for StripError {}

/// Result alias for the strip tooling.
pub type Result<T> = std::result::Result<T, StripError>;

fn bad_param(msg: String) -> StripError {
    StripError::BadParam(msg)
}

/// Force near-transparent pixels to fully transparent.
///
/// Pixels below [`ALPHA_CLEAN_THRESHOLD`] become
/// `(0, 0, 0, 0)`; surviving pixels get full opacity to
/// prevent halos.
pub fn clean_transparency(img: &mut RgbaImage) {
    for px in img.pixels_mut() {
        if px[3] < ALPHA_CLEAN_THRESHOLD {
            *px = Rgba([0, 0, 0, 0]);
        } else {
            px[3] = 255;
        }
    }
}

/// Trim to the content bounding box, scale to fit within
/// the target preserving aspect ratio, and centre on a
/// transparent canvas of exactly the target size. An
/// image with no opaque content yields a blank canvas.
pub fn trim_scale_center(img: &RgbaImage, target_w: u32, target_h: u32) -> RgbaImage {
    let (w, h) = (img.width(), img.height());
    let mut min_x = w;
    let mut max_x = 0;
    let mut min_y = h;
    let mut max_y = 0;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y)[3] > 0 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if max_x < min_x || max_y < min_y {
        return RgbaImage::new(target_w, target_h);
    }
    let cw = max_x - min_x + 1;
    let ch = max_y - min_y + 1;
    let scale = (target_w as f32 / cw as f32).min(target_h as f32 / ch as f32);
    let nw = ((cw as f32 * scale) as u32).max(1);
    let nh = ((ch as f32 * scale) as u32).max(1);
    let trimmed = image::imageops::crop_imm(img, min_x, min_y, cw, ch).to_image();
    let resized = image::imageops::resize(&trimmed, nw, nh, image::imageops::FilterType::Lanczos3);
    let mut canvas = RgbaImage::new(target_w, target_h);
    let ox = (target_w.saturating_sub(nw)) / 2;
    let oy = (target_h.saturating_sub(nh)) / 2;
    image::imageops::overlay(&mut canvas, &resized, ox as i64, oy as i64);
    canvas
}

/// Split a horizontal strip into individual frames.
///
/// Each frame is cleaned (transparency), trimmed to
/// content, scaled to fit within `target_w` x `target_h`
/// preserving aspect ratio, and centred on a transparent
/// canvas of exactly that size. This is what guarantees
/// consistent sizing across strips whose content occupies
/// different amounts of each raw frame.
///
/// # Errors
/// Named refusals: frame count outside 1..=64, a zero
/// target dimension, or a strip width not divisible by
/// the frame count. Nothing is written by this function.
pub fn split_strip(
    strip: &RgbaImage,
    frame_count: u32,
    target_w: u32,
    target_h: u32,
) -> Result<Vec<RgbaImage>> {
    if frame_count == 0 || frame_count > MAX_FRAMES {
        return Err(bad_param(format!(
            "frame_count must be 1..={MAX_FRAMES}, got {frame_count}"
        )));
    }
    if target_w == 0 || target_h == 0 {
        return Err(bad_param(format!(
            "target size must be non-zero, got {target_w}x{target_h}"
        )));
    }
    let (sw, sh) = (strip.width(), strip.height());
    if sw % frame_count != 0 {
        return Err(bad_param(format!(
            "strip width {sw} not divisible by frame_count {frame_count}"
        )));
    }
    let fw = sw / frame_count;
    let mut out = Vec::with_capacity(frame_count as usize);
    for i in 0..frame_count {
        let x0 = i * fw;
        let mut frame = RgbaImage::new(fw, sh);
        for y in 0..sh {
            for x in 0..fw {
                frame.put_pixel(x, y, *strip.get_pixel(x0 + x, y));
            }
        }
        clean_transparency(&mut frame);
        out.push(trim_scale_center(&frame, target_w, target_h));
    }
    Ok(out)
}

/// Count pixels with alpha above `threshold`
/// (blank-image detection).
pub fn count_opaque(img: &RgbaImage, threshold: u8) -> u32 {
    img.pixels().filter(|px| px[3] > threshold).count() as u32
}

fn check_frames(frames: &[RgbaImage]) -> Result<(u32, u32)> {
    if frames.is_empty() {
        return Err(bad_param("build_gif requires at least one frame".into()));
    }
    let (w, h) = (frames[0].width(), frames[0].height());
    for (i, f) in frames.iter().enumerate() {
        if f.width() != w || f.height() != h {
            return Err(bad_param(format!(
                "frame {i} is {}x{}, expected {w}x{h}",
                f.width(),
                f.height()
            )));
        }
    }
    Ok((w, h))
}

fn encode_gif(frames: &[RgbaImage], delays_ms: &[u32], sink: impl std::io::Write) -> Result<()> {
    let (w, h) = check_frames(frames)?;
    let mut encoder = image::codecs::gif::GifEncoder::new(sink);
    encoder
        .set_repeat(image::codecs::gif::Repeat::Infinite)
        .map_err(|e| StripError::Image(format!("setting GIF repeat: {e}")))?;
    for (frame, &dur) in frames.iter().zip(delays_ms.iter()) {
        let buffer = image::ImageBuffer::from_fn(w, h, |x, y| *frame.get_pixel(x, y));
        let delay = image::Delay::from_numer_denom_ms(dur, 1);
        let gif_frame = image::Frame::from_parts(buffer, 0, 0, delay);
        encoder
            .encode_frame(gif_frame)
            .map_err(|e| StripError::Image(format!("encoding GIF frame: {e}")))?;
    }
    Ok(())
}

/// Assemble frames into an animated GIF with one uniform
/// frame duration. Loops forever.
///
/// # Errors
/// Named refusals, all raised before the output file is
/// created: no frames, or a frame whose dimensions differ
/// from frame 0 (the message names the frame index).
pub fn build_gif(frames: &[RgbaImage], output: &Path, frame_duration_ms: u32) -> Result<()> {
    check_frames(frames)?;
    let delays = vec![frame_duration_ms; frames.len()];
    let file = std::fs::File::create(output)
        .map_err(|e| StripError::Io(format!("creating GIF {}: {e}", output.display())))?;
    encode_gif(frames, &delays, file)
}

/// Assemble frames into an animated GIF with per-frame
/// durations (ms). Each duration is clamped to at least
/// [`MIN_FRAME_DURATION_MS`], mirroring the lumen CLI's
/// per-frame writer. Loops forever. The write is atomic:
/// a temp file beside the target, renamed on success, so
/// a failed encode never leaves a partial GIF.
///
/// # Errors
/// Named refusals, all raised before any file is created:
/// no frames, a frame-dimension mismatch, or a durations
/// slice whose length differs from the frame count.
pub fn build_gif_with_delays(
    frames: &[RgbaImage],
    output: &Path,
    durations_ms: &[u32],
) -> Result<()> {
    check_frames(frames)?;
    if durations_ms.len() != frames.len() {
        return Err(bad_param(format!(
            "durations count {} does not match frame count {}",
            durations_ms.len(),
            frames.len()
        )));
    }
    let delays: Vec<u32> = durations_ms
        .iter()
        .map(|d| (*d).max(MIN_FRAME_DURATION_MS))
        .collect();
    let tmp = output.with_extension("gif.tmp");
    let file = std::fs::File::create(&tmp)
        .map_err(|e| StripError::Io(format!("creating {}: {e}", tmp.display())))?;
    encode_gif(frames, &delays, file)?;
    std::fs::rename(&tmp, output)
        .map_err(|e| StripError::Io(format!("renaming {}: {e}", tmp.display())))?;
    Ok(())
}

/// Playback direction for [`expand_sequence`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequenceDirection {
    /// `f, f+1, ..., t`
    Forward,
    /// `t, t-1, ..., f`
    Reverse,
    /// `f, ..., t, t-1, ..., f` (the far endpoint is not
    /// duplicated; the near endpoint closes the loop, so
    /// a two-frame range yields `f, t, f`).
    PingPong,
}

/// Expand an inclusive frame range into an ordered frame
/// sequence honouring its loop direction. Mirrors the
/// playback semantics of the specification's tag-frame
/// expansion, without the Aseprite dependency.
///
/// # Errors
/// A named refusal when `from_frame > to_frame`.
pub fn expand_sequence(
    from_frame: u32,
    to_frame: u32,
    direction: SequenceDirection,
) -> Result<Vec<u32>> {
    if from_frame > to_frame {
        return Err(bad_param(format!(
            "frame range inverted: from_frame {from_frame} > to_frame {to_frame}"
        )));
    }
    let mut frames: Vec<u32> = Vec::new();
    match direction {
        SequenceDirection::Forward => {
            for f in from_frame..=to_frame {
                frames.push(f);
            }
        }
        SequenceDirection::Reverse => {
            for f in (from_frame..=to_frame).rev() {
                frames.push(f);
            }
        }
        SequenceDirection::PingPong => {
            for f in from_frame..=to_frame {
                frames.push(f);
            }
            if from_frame < to_frame {
                for f in (from_frame..to_frame).rev() {
                    frames.push(f);
                }
            }
        }
    }
    Ok(frames)
}

/// Loop behaviour read back from a GIF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopCount {
    /// No looping extension present: play once.
    Once,
    /// NETSCAPE loop count 0: loop forever.
    Infinite,
    /// NETSCAPE loop count n: loop n times.
    Times(u16),
}

/// An inspection report over a written GIF: the preview /
/// inspection surface for assembled output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GifReport {
    /// Canvas width in px.
    pub width: u32,
    /// Canvas height in px.
    pub height: u32,
    /// Number of frames.
    pub frame_count: usize,
    /// Per-frame delays in ms, in playback order.
    pub delays_ms: Vec<u32>,
    /// Loop behaviour from the NETSCAPE2.0 extension.
    pub loop_count: LoopCount,
}

/// Read the NETSCAPE2.0 loop count out of raw GIF bytes.
/// Returns `None` when no looping extension is present.
fn parse_loop_count(bytes: &[u8]) -> Option<LoopCount> {
    let needle: &[u8] = b"NETSCAPE2.0";
    let pos = bytes.windows(needle.len()).position(|w| w == needle)?;
    // Extension layout after the app identifier:
    // sub-block size (3), sub-block id (1), loop count u16 LE.
    let i = pos + needle.len();
    let count = u16::from_le_bytes([*bytes.get(i + 2)?, *bytes.get(i + 3)?]);
    Some(if count == 0 {
        LoopCount::Infinite
    } else {
        LoopCount::Times(count)
    })
}

/// Inspect a GIF file: dimensions, frame count, per-frame
/// delays, and loop behaviour. Decodes every frame, so a
/// corrupt GIF refuses by name instead of reporting a
/// partial inspection.
///
/// # Errors
/// Named refusals on I/O failure or a decode failure.
pub fn inspect_gif(path: &Path) -> Result<GifReport> {
    use image::AnimationDecoder;
    let bytes = std::fs::read(path)
        .map_err(|e| StripError::Io(format!("reading {}: {e}", path.display())))?;
    let cursor = std::io::Cursor::new(bytes.clone());
    let decoder = image::codecs::gif::GifDecoder::new(cursor)
        .map_err(|e| StripError::Image(format!("decoding {}: {e}", path.display())))?;
    let frames = decoder
        .into_frames()
        .collect_frames()
        .map_err(|e| StripError::Image(format!("decoding frames of {}: {e}", path.display())))?;
    if frames.is_empty() {
        return Err(StripError::Image(format!(
            "no frames decoded from {}",
            path.display()
        )));
    }
    let (width, height) = (frames[0].buffer().width(), frames[0].buffer().height());
    let delays_ms: Vec<u32> = frames
        .iter()
        .map(|f| {
            let (numer, denom) = f.delay().numer_denom_ms();
            numer.checked_div(denom).unwrap_or(0)
        })
        .collect();
    Ok(GifReport {
        width,
        height,
        frame_count: frames.len(),
        delays_ms,
        loop_count: parse_loop_count(&bytes).unwrap_or(LoopCount::Once),
    })
}

/// Load an image file as RGBA, bounded by [`MAX_DIMENSION`].
///
/// # Errors
/// Named refusals on I/O failure, decode failure, or an
/// image exceeding the dimension bound.
pub fn load_rgba(path: &Path) -> Result<RgbaImage> {
    let img = image::open(path)
        .map_err(|e| StripError::Image(format!("loading {}: {e}", path.display())))?;
    if img.width() > MAX_DIMENSION || img.height() > MAX_DIMENSION {
        return Err(bad_param(format!(
            "image {} is {}x{}, exceeding MAX_DIMENSION {MAX_DIMENSION}",
            path.display(),
            img.width(),
            img.height()
        )));
    }
    Ok(img.to_rgba8())
}

/// Save an RGBA image as PNG.
///
/// # Errors
/// Named refusal on encode/write failure.
pub fn save_png(img: &RgbaImage, path: &Path) -> Result<()> {
    img.save_with_format(path, image::ImageFormat::Png)
        .map_err(|e| StripError::Image(format!("writing {}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([255, 0, 0, 255]))
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("torogao-strip-test-{name}"))
    }

    // Validation: split divides evenly and sizes every frame.
    #[test]
    fn split_even_division() {
        let strip = solid(120, 30);
        let frames = split_strip(&strip, 4, 144, 288).unwrap();
        assert_eq!(frames.len(), 4);
        for f in &frames {
            assert_eq!((f.width(), f.height()), (144, 288));
        }
    }

    // Validation: clean_transparency kills faint, keeps solid.
    #[test]
    fn clean_kills_faint() {
        let mut img = RgbaImage::from_pixel(2, 1, Rgba([0, 0, 0, 0]));
        img.put_pixel(0, 0, Rgba([255, 255, 255, 10]));
        img.put_pixel(1, 0, Rgba([255, 255, 255, 200]));
        clean_transparency(&mut img);
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(img.get_pixel(1, 0)[3], 255);
    }

    // Validation: count_opaque.
    #[test]
    fn opaque_count() {
        assert_eq!(count_opaque(&solid(10, 10), 16), 100);
        assert_eq!(count_opaque(&RgbaImage::new(10, 10), 16), 0);
    }

    // Validation: trim of an empty image is a blank canvas.
    #[test]
    fn trim_empty_gives_blank() {
        let out = trim_scale_center(&RgbaImage::new(50, 50), 144, 288);
        assert_eq!((out.width(), out.height()), (144, 288));
        assert_eq!(count_opaque(&out, 16), 0);
    }

    // Validation: sequence expansion in all directions.
    #[test]
    fn expand_directions() {
        assert_eq!(
            expand_sequence(2, 5, SequenceDirection::Forward).unwrap(),
            vec![2, 3, 4, 5]
        );
        assert_eq!(
            expand_sequence(2, 5, SequenceDirection::Reverse).unwrap(),
            vec![5, 4, 3, 2]
        );
        assert_eq!(
            expand_sequence(2, 5, SequenceDirection::PingPong).unwrap(),
            vec![2, 3, 4, 5, 4, 3, 2]
        );
        assert_eq!(
            expand_sequence(0, 1, SequenceDirection::PingPong).unwrap(),
            vec![0, 1, 0]
        );
        for d in [
            SequenceDirection::Forward,
            SequenceDirection::Reverse,
            SequenceDirection::PingPong,
        ] {
            assert_eq!(expand_sequence(3, 3, d).unwrap(), vec![3]);
        }
    }

    // Validation: GIF roundtrip — delays, loop, dims, count.
    #[test]
    fn gif_roundtrip_report() {
        let frames: Vec<RgbaImage> = (0..12)
            .map(|i| RgbaImage::from_pixel(144, 288, Rgba([i as u8 * 20, 40, 200, 255])))
            .collect();
        let out = temp_path("roundtrip.gif");
        build_gif(&frames, &out, IDLE_FRAME_DURATION_MS).unwrap();
        let report = inspect_gif(&out).unwrap();
        assert_eq!((report.width, report.height), (144, 288));
        assert_eq!(report.frame_count, 12);
        assert_eq!(report.delays_ms, vec![200; 12]);
        assert_eq!(report.loop_count, LoopCount::Infinite);
        let _ = std::fs::remove_file(&out);
    }

    // Planted control: a timing change changes the delays.
    #[test]
    fn gif_delay_change_reflected() {
        let frames = vec![solid(20, 20), solid(20, 20)];
        let out = temp_path("delay-change.gif");
        build_gif(&frames, &out, 100).unwrap();
        assert_eq!(inspect_gif(&out).unwrap().delays_ms, vec![100, 100]);
        build_gif(&frames, &out, 350).unwrap();
        assert_eq!(inspect_gif(&out).unwrap().delays_ms, vec![350, 350]);
        let _ = std::fs::remove_file(&out);
    }

    // Planted control: per-frame delays, with the 20 ms floor.
    #[test]
    fn gif_per_frame_delays() {
        let frames = vec![solid(20, 20), solid(20, 20), solid(20, 20)];
        let out = temp_path("per-frame.gif");
        build_gif_with_delays(&frames, &out, &[100, 5, 300]).unwrap();
        assert_eq!(inspect_gif(&out).unwrap().delays_ms, vec![100, 20, 300]);
        let _ = std::fs::remove_file(&out);
    }

    // Twin-run: identical input assembles byte-identically.
    #[test]
    fn gif_twin_run_byte_identical() {
        let frames: Vec<RgbaImage> = (0..4)
            .map(|i| RgbaImage::from_pixel(30, 17, Rgba([10 + i * 30, 90, 160, 255])))
            .collect();
        let a = temp_path("twin-a.gif");
        let b = temp_path("twin-b.gif");
        build_gif(&frames, &a, 200).unwrap();
        build_gif(&frames, &b, 200).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        let _ = std::fs::remove_file(&a);
        let _ = std::fs::remove_file(&b);
    }

    // Adversarial: zero frames refused by split.
    #[test]
    fn split_zero_frames_rejected() {
        assert!(split_strip(&solid(120, 30), 0, 144, 288).is_err());
    }

    // Adversarial: too many frames refused by split.
    #[test]
    fn split_too_many_frames_rejected() {
        assert!(split_strip(&solid(120, 30), 65, 144, 288).is_err());
    }

    // Adversarial: non-divisible strip refused by name.
    #[test]
    fn split_uneven_rejected() {
        let err = split_strip(&solid(121, 30), 4, 144, 288).unwrap_err();
        assert!(err.to_string().contains("not divisible"), "got: {err}");
    }

    // Adversarial: zero target refused.
    #[test]
    fn split_zero_target_rejected() {
        assert!(split_strip(&solid(120, 30), 4, 0, 288).is_err());
    }

    // Adversarial: empty frames refused for GIF, no file made.
    #[test]
    fn gif_empty_rejected_no_file() {
        let out = temp_path("should-not-exist.gif");
        let _ = std::fs::remove_file(&out);
        assert!(build_gif(&[], &out, 200).is_err());
        assert!(!out.exists());
    }

    // Adversarial: mismatched frame sizes refused, no file made.
    #[test]
    fn gif_mismatch_rejected_no_file() {
        let out = temp_path("should-not-exist-2.gif");
        let _ = std::fs::remove_file(&out);
        let err = build_gif(&[solid(144, 288), solid(100, 100)], &out, 200).unwrap_err();
        assert!(err.to_string().contains("frame 1"), "got: {err}");
        assert!(!out.exists());
    }

    // Adversarial: durations/frame count mismatch refused.
    #[test]
    fn gif_delay_count_mismatch_rejected() {
        let out = temp_path("should-not-exist-3.gif");
        let err = build_gif_with_delays(&[solid(20, 20)], &out, &[100, 100]).unwrap_err();
        assert!(err.to_string().contains("does not match"), "got: {err}");
        assert!(!out.exists());
    }

    // Adversarial: inverted sequence range refused.
    #[test]
    fn expand_inverted_rejected() {
        assert!(expand_sequence(5, 2, SequenceDirection::Forward).is_err());
    }

    // Adversarial: inspecting a missing file refuses by name.
    #[test]
    fn inspect_missing_rejected() {
        let err = inspect_gif(Path::new("/tmp/torogao-strip-no-such.gif")).unwrap_err();
        assert!(err.to_string().contains("reading"), "got: {err}");
    }
}
