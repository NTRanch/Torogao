//! Verdict-sheet renderer for the G-2 worked example: runs
//! the frozen `strobe-consent-flow` state set twice through
//! the deterministic player (twin-run), asserts the trace
//! digests are equal, and renders a PNG sheet from the actual
//! evaluated output — per-frame state bands for both layers,
//! the additive layer's weight, and two composed channel
//! curves. Fixture-class artefact: it renders evaluator data,
//! not a character.
//!
//! Usage: motion-state-verdict <out-dir>

use std::path::PathBuf;

use torogao_format::FormatClipEngine;
use torogao_format::motion_state::{
    FrameSample, StatePlayer, parse_script, parse_state_set, run_script, trace_digest, trace_lines,
};

// ----------------------------------------------------------------
// A 5x7 bitmap font (rows MSB = leftmost pixel), covering the
// glyphs the sheet labels use.
// ----------------------------------------------------------------

fn glyph(c: char) -> [u8; 7] {
    match c {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A],
        'X' => [0x11, 0x0A, 0x04, 0x04, 0x04, 0x0A, 0x11],
        'Y' => [0x11, 0x0A, 0x04, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '-' => [0x00, 0x00, 0x00, 0x0E, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x0E, 0x04, 0x04, 0x00],
        _ => [0; 7],
    }
}

const W: usize = 1400;
const H: usize = 800;
const X0: usize = 170;
const PX_PER_FRAME: usize = 7;

type Rgb = [u8; 3];
const BG: Rgb = [14, 17, 22];
const INK: Rgb = [232, 232, 232];
const DIM: Rgb = [120, 130, 145];
const GRID: Rgb = [42, 47, 56];

struct Img {
    px: Vec<u8>,
}

impl Img {
    fn new() -> Img {
        let mut px = vec![0u8; W * H * 3];
        for i in 0..W * H {
            px[i * 3..i * 3 + 3].copy_from_slice(&BG);
        }
        Img { px }
    }
    fn set(&mut self, x: usize, y: usize, c: Rgb) {
        if x < W && y < H {
            let i = (y * W + x) * 3;
            self.px[i..i + 3].copy_from_slice(&c);
        }
    }
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: Rgb) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.set(xx, yy, c);
            }
        }
    }
    fn text(&mut self, x: usize, y: usize, scale: usize, text: &str, c: Rgb) {
        let mut cx = x;
        for ch in text.chars() {
            let g = glyph(ch.to_ascii_uppercase());
            for (row, bits) in g.iter().enumerate() {
                for col in 0..5 {
                    if bits & (0x10 >> col) != 0 {
                        self.rect(cx + col * scale, y + row * scale, scale, scale, c);
                    }
                }
            }
            cx += 6 * scale;
        }
    }
}

fn state_color(name: &str) -> Rgb {
    match name {
        "idle" => [110, 125, 165],
        "greet" => [230, 170, 90],
        "session" => [95, 180, 110],
        "face_calm" => [140, 125, 190],
        "face_bright" => [215, 95, 165],
        _ => [160, 160, 160],
    }
}

fn channel_value(sample: &FrameSample, kind: &str, name: &str, prop: &str, comp: usize) -> f64 {
    sample
        .channels
        .iter()
        .find(|((k, n, p), _)| k == kind && n == name && p == prop)
        .map(|(_, v)| v.get(comp).copied().unwrap_or(0.0))
        .unwrap_or(0.0)
}

fn band(img: &mut Img, samples: &[FrameSample], layer: usize, y: usize, h: usize) {
    for (f, sample) in samples.iter().enumerate() {
        let states = &sample.layers[layer].states;
        let mut color = [0.0f64; 3];
        for (name, w) in states {
            let c = state_color(name);
            for i in 0..3 {
                color[i] += f64::from(c[i]) * w;
            }
        }
        let c = [
            color[0].round() as u8,
            color[1].round() as u8,
            color[2].round() as u8,
        ];
        img.rect(X0 + f * PX_PER_FRAME, y, PX_PER_FRAME, h, c);
    }
    // Segment labels: the dominant state at each change.
    let mut last: Option<String> = None;
    for (f, sample) in samples.iter().enumerate() {
        let states = &sample.layers[layer].states;
        let dominant = states
            .iter()
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(n, _)| n.clone());
        if dominant != last {
            if f > 0 {
                if let Some(name) = &dominant {
                    img.text(X0 + f * PX_PER_FRAME + 3, y + h + 4, 1, name, DIM);
                }
            }
            last = dominant;
        }
    }
}

struct PlotBand {
    y: usize,
    h: usize,
    lo: f64,
    hi: f64,
    color: Rgb,
    zero_line: bool,
}

fn plot(img: &mut Img, values: &[f64], band: PlotBand) {
    let PlotBand {
        y,
        h,
        lo,
        hi,
        color,
        zero_line,
    } = band;
    // Frame gridlines every 24 frames.
    for f in (0..values.len()).step_by(24) {
        let x = X0 + f * PX_PER_FRAME;
        for yy in y..y + h {
            img.set(x, yy, GRID);
        }
    }
    if zero_line && lo < 0.0 && hi > 0.0 {
        let zy = y + h - ((0.0 - lo) / (hi - lo) * h as f64).round() as usize;
        for xx in X0..X0 + values.len() * PX_PER_FRAME {
            img.set(xx, zy.min(y + h - 1), GRID);
        }
    }
    for (f, v) in values.iter().enumerate() {
        let frac = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
        let yy = y + h - (frac * h as f64).round() as usize;
        let x = X0 + f * PX_PER_FRAME;
        img.rect(x, yy.saturating_sub(1), PX_PER_FRAME, 2, color);
    }
}

fn main() {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("usage: motion-state-verdict <out-dir>"),
    );
    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/motion-state-1");
    let state_bytes = std::fs::read(golden.join("strobe-consent-flow.state.json")).expect("state");
    let script_text =
        std::fs::read_to_string(golden.join("strobe-consent-flow.trace.txt")).expect("script");
    let mut clip_bytes = Vec::new();
    for name in [
        "strobe-idle",
        "strobe-greet-a",
        "strobe-greet-b",
        "strobe-session",
        "strobe-face",
    ] {
        clip_bytes.push(std::fs::read(golden.join(format!("{name}.clip.json"))).expect("clip"));
    }
    let run = || {
        let set = parse_state_set(&FormatClipEngine, &state_bytes).expect("set parses");
        let script = parse_script(&script_text, &set).expect("script parses");
        let refs: Vec<&[u8]> = clip_bytes.iter().map(Vec::as_slice).collect();
        let mut player = StatePlayer::load(&FormatClipEngine, set, &refs).expect("player loads");
        run_script(&mut player, &script).expect("script runs")
    };
    let a = run();
    let b = run();
    let digest_a = trace_digest(&a);
    let digest_b = trace_digest(&b);
    assert_eq!(digest_a, digest_b, "twin-run digests differ");
    println!("twin-run digest {digest_a} (equal across both runs)");
    println!("frames {}", a.len());

    std::fs::create_dir_all(&out_dir).expect("out dir");
    std::fs::write(
        out_dir.join("strobe-consent-flow-trace.txt"),
        trace_lines(&a).join("\n") + "\n",
    )
    .expect("trace writes");

    let mut img = Img::new();
    img.text(24, 16, 2, "STROBE CONSENT FLOW - MOTION-STATE/1", INK);
    img.text(
        24,
        44,
        1,
        "VERDICT SHEET - FIXTURE CLASS - RENDERED FROM EVALUATOR OUTPUT - TWIN-RUN EQUAL",
        DIM,
    );
    img.text(24, 96, 2, "BASE", INK);
    band(&mut img, &a, 0, 84, 56);
    img.text(24, 216, 2, "FACE", INK);
    band(&mut img, &a, 1, 204, 56);
    let look_w: Vec<f64> = a.iter().map(|s| s.layers[1].weight).collect();
    img.text(24, 330, 2, "LOOK W", INK);
    plot(
        &mut img,
        &look_w,
        PlotBand {
            y: 318,
            h: 64,
            lo: 0.0,
            hi: 1.0,
            color: [230, 200, 90],
            zero_line: false,
        },
    );
    let spine: Vec<f64> = a
        .iter()
        .map(|s| channel_value(s, "joint", "Spine", "rotation", 1))
        .collect();
    img.text(24, 450, 2, "SPINE Y", INK);
    plot(
        &mut img,
        &spine,
        PlotBand {
            y: 438,
            h: 96,
            lo: -0.2,
            hi: 0.2,
            color: [120, 200, 230],
            zero_line: true,
        },
    );
    let look: Vec<f64> = a
        .iter()
        .map(|s| channel_value(s, "morph", "Fac_Look", "weight", 0))
        .collect();
    img.text(24, 590, 2, "FAC LOOK", INK);
    plot(
        &mut img,
        &look,
        PlotBand {
            y: 578,
            h: 96,
            lo: 0.0,
            hi: 1.0,
            color: [215, 95, 165],
            zero_line: false,
        },
    );
    for f in (0..a.len()).step_by(24) {
        img.text(X0 + f * PX_PER_FRAME, 700, 1, &f.to_string(), DIM);
    }
    img.text(
        24,
        730,
        1,
        "FRAMES AT 24 FPS - DIGEST IN TRACE FILE AND LANE RECORD",
        DIM,
    );

    let png_path = out_dir.join("strobe-consent-flow-verdict.png");
    let file = std::fs::File::create(&png_path).expect("png file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), W as u32, H as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&img.px).expect("png data");
    drop(writer);
    println!("sheet {}", png_path.display());
}
