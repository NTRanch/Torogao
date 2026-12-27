//! B8 gates: fixture frame, per-effect planted on/off deltas,
//! byte-for-byte agreement with the title core's lifted
//! mechanisms, full-stack twin-run byte identity.
//!
//! The `ref_*` functions below are verbatim copies of the pixel
//! realisations in torogao-maji-iki-core::presentation at torogao
//! main 58df7992 (the spec of record) — the lifted effects must
//! match them byte-for-byte on the same input.

use torogao_postfx::{AgniettaFilter, Effect, EffectStack};

// ---- verbatim title-core reference (presentation.rs @ 58df7992) ----

struct RefRng(u32);
impl RefRng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
}
fn ref_unpack(px: u32) -> (u32, u32, u32) {
    ((px >> 16) & 0xff, (px >> 8) & 0xff, px & 0xff)
}
fn ref_pack(r: u32, g: u32, b: u32) -> u32 {
    (r.min(255) << 16) | (g.min(255) << 8) | b.min(255)
}
fn ref_blur(buf: &mut [u32], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 || buf.len() < w * h {
        return;
    }
    let src = buf.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for dy in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
                for dx in x.saturating_sub(radius)..=(x + radius).min(w - 1) {
                    let (pr, pg, pb) = ref_unpack(src[dy * w + dx]);
                    r += pr;
                    g += pg;
                    b += pb;
                    n += 1;
                }
            }
            buf[y * w + x] = ref_pack(r / n, g / n, b / n);
        }
    }
}
fn ref_glitch(buf: &mut [u32], w: usize, h: usize, seed: u32, max_shift: usize) {
    if w < 4 || h == 0 || buf.len() < w * h || max_shift == 0 {
        return;
    }
    let mut rng = RefRng(if seed == 0 { 1 } else { seed });
    let src = buf.to_vec();
    for y in 0..h {
        let r = rng.next();
        let shift = if r % 3 == 0 {
            ((r >> 8) as usize % (2 * max_shift + 1)) as i64 - max_shift as i64
        } else {
            0
        };
        let split = if r % 5 == 0 { 2i64 } else { 0 };
        for x in 0..w {
            let sx = (x as i64 - shift).rem_euclid(w as i64) as usize;
            let px = src[y * w + sx];
            if split != 0 {
                let rx = (x as i64 - split).rem_euclid(w as i64) as usize;
                let bx = (x as i64 + split).rem_euclid(w as i64) as usize;
                let (_, g, _) = ref_unpack(px);
                let (rr, _, _) = ref_unpack(src[y * w + rx]);
                let (_, _, bb) = ref_unpack(src[y * w + bx]);
                buf[y * w + x] = ref_pack(rr, g, bb);
            } else {
                buf[y * w + x] = px;
            }
        }
    }
}
fn ref_scanline(buf: &mut [u32], w: usize, h: usize, darken_milli: u32) {
    if w == 0 || buf.len() < w * h {
        return;
    }
    let keep = 1000u32.saturating_sub(darken_milli.min(1000));
    for y in (1..h).step_by(2) {
        for x in 0..w {
            let (r, g, b) = ref_unpack(buf[y * w + x]);
            buf[y * w + x] = ref_pack(r * keep / 1000, g * keep / 1000, b * keep / 1000);
        }
    }
}
fn ref_vignette_noise(buf: &mut [u32], w: usize, h: usize, seed: u32, vm: u32, nm: u32) {
    if w == 0 || h == 0 || buf.len() < w * h {
        return;
    }
    let mut rng = RefRng(if seed == 0 { 1 } else { seed });
    let cx = (w - 1) as f64 / 2.0;
    let cy = (h - 1) as f64 / 2.0;
    let max_d2 = cx * cx + cy * cy;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f64 - cx;
            let dy = y as f64 - cy;
            let d2 = if max_d2 > 0.0 { (dx * dx + dy * dy) / max_d2 } else { 0.0 };
            let vig = 1.0 - (vm as f64 / 1000.0) * d2;
            let noise = ((rng.next() % 2001) as f64 / 1000.0 - 1.0) * (nm as f64 / 1000.0);
            let f = (vig + noise).clamp(0.0, 1.0);
            let (r, g, b) = ref_unpack(buf[y * w + x]);
            buf[y * w + x] = ref_pack((r as f64 * f) as u32, (g as f64 * f) as u32, (b as f64 * f) as u32);
        }
    }
}
fn ref_low_res(buf: &mut [u32], w: usize, h: usize, factor: usize) {
    if factor < 2 || w == 0 || h == 0 || buf.len() < w * h {
        return;
    }
    let src = buf.to_vec();
    for y in 0..h {
        let sy = (y / factor * factor).min(h - 1);
        for x in 0..w {
            let sx = (x / factor * factor).min(w - 1);
            buf[y * w + x] = src[sy * w + sx];
        }
    }
}

// ---- fixture ----

const W: usize = 32;
const H: usize = 24;

fn fixture() -> Vec<u32> {
    let mut v = Vec::with_capacity(W * H);
    for y in 0..H {
        for x in 0..W {
            // high-frequency checker + gradient: blur/mosaic have
            // something measurable to remove
            let c = if (x + y) % 2 == 0 { 200 } else { 40 };
            let r = (x * 8) as u32 ^ c;
            let g = (y * 10) as u32 ^ c;
            let b = ((x + y) * 4) as u32 % 256;
            v.push((r << 16) | (g << 8) | b);
        }
    }
    v
}

fn hf_energy(buf: &[u32]) -> u64 {
    let mut e = 0u64;
    for y in 0..H {
        for x in 1..W {
            let (a, _, _) = ref_unpack(buf[y * W + x]);
            let (b, _, _) = ref_unpack(buf[y * W + x - 1]);
            e += a.abs_diff(b) as u64;
        }
    }
    e
}

fn fnv(buf: &[u32]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for px in buf {
        for byte in px.to_le_bytes() {
            h ^= byte as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

// ---- gates ----

#[test]
fn lifted_effects_match_title_core_byte_for_byte() {
    let base = fixture();
type RefFn = fn(&mut [u32], usize, usize);
    let cases: Vec<(Effect, RefFn)> = vec![
        (Effect::Blur { radius: 2 }, |b, w, h| ref_blur(b, w, h, 2)),
        (Effect::Glitch { seed: 7, max_shift: 6 }, |b, w, h| ref_glitch(b, w, h, 7, 6)),
        (Effect::Scanline { darken_milli: 350 }, |b, w, h| ref_scanline(b, w, h, 350)),
        (
            Effect::VignetteNoise { seed: 7, vignette_milli: 450, noise_milli: 90 },
            |b, w, h| ref_vignette_noise(b, w, h, 7, 450, 90),
        ),
        (Effect::LowRes { factor: 3 }, |b, w, h| ref_low_res(b, w, h, 3)),
    ];
    for (fx, reference) in cases {
        let mut a = base.clone();
        let mut b = base.clone();
        fx.apply(&mut a, W, H);
        reference(&mut b, W, H);
        assert_eq!(a, b, "{} diverges from the title core", fx.name());
        assert_ne!(a, base, "{} must change the fixture", fx.name());
    }
}

#[test]
fn blur_reduces_high_frequency_energy() {
    let base = fixture();
    let mut a = base.clone();
    Effect::Blur { radius: 2 }.apply(&mut a, W, H);
    assert!(hf_energy(&a) < hf_energy(&base), "blur must smooth");
}

#[test]
fn scanline_darkens_odd_rows_by_the_parameter_only() {
    let base = fixture();
    let mut a = base.clone();
    Effect::Scanline { darken_milli: 350 }.apply(&mut a, W, H);
    for y in 0..H {
        for x in 0..W {
            let (r, g, b) = ref_unpack(base[y * W + x]);
            let want = if y % 2 == 1 {
                ref_pack(r * 650 / 1000, g * 650 / 1000, b * 650 / 1000)
            } else {
                base[y * W + x]
            };
            assert_eq!(a[y * W + x], want, "row {y}");
        }
    }
}

#[test]
fn each_agnietta_effect_plants_a_delta_and_zero_is_identity() {
    let base = fixture();
    let on: Vec<Effect> = vec![
        Effect::Noise { seed: 3, percent: 100 },
        Effect::Mosaic { percent: 100 },
        Effect::Monochrome { percent: 100 },
        Effect::Sepia { percent: 100 },
        Effect::NegaPosiReverse { percent: 100 },
        Effect::Defocus { percent: 100 },
        Effect::ChromaticAberration { percent: 100 },
        Effect::Darkness { percent: 100 },
        Effect::Fill { r: 255, g: 255, b: 255, a: 255 },
    ];
    for fx in on {
        let mut a = base.clone();
        fx.apply(&mut a, W, H);
        assert_ne!(a, base, "{} at full strength must change the frame", fx.name());
    }
    let off: Vec<Effect> = vec![
        Effect::Noise { seed: 3, percent: 0 },
        Effect::Mosaic { percent: 0 },
        Effect::Monochrome { percent: 0 },
        Effect::Sepia { percent: 0 },
        Effect::NegaPosiReverse { percent: 0 },
        Effect::ChromaticAberration { percent: 0 },
        Effect::Darkness { percent: 0 },
        Effect::Fill { r: 255, g: 255, b: 255, a: 0 },
    ];
    for fx in off {
        let mut a = base.clone();
        fx.apply(&mut a, W, H);
        assert_eq!(a, base, "{} at zero must be identity", fx.name());
    }
    // exact-value spot checks at 100%
    let mut a = base.clone();
    Effect::NegaPosiReverse { percent: 100 }.apply(&mut a, W, H);
    let (r, g, b) = ref_unpack(base[0]);
    assert_eq!(a[0], ref_pack(255 - r, 255 - g, 255 - b));
    let mut a = base.clone();
    Effect::Monochrome { percent: 100 }.apply(&mut a, W, H);
    let l = (299 * r + 587 * g + 114 * b) / 1000;
    assert_eq!(a[0], ref_pack(l, l, l));
    let mut a = base.clone();
    Effect::Darkness { percent: 100 }.apply(&mut a, W, H);
    assert!(a.iter().all(|&px| px & 0x00ff_ffff == 0));
    // transparency writes alpha only
    let mut a = base.clone();
    Effect::Transparency { percent: 100 }.apply(&mut a, W, H);
    assert!(a.iter().zip(&base).all(|(p, o)| p & 0x00ff_ffff == o & 0x00ff_ffff && p >> 24 == 0));
    let mut a = base.clone();
    Effect::Transparency { percent: 0 }.apply(&mut a, W, H);
    assert!(a.iter().all(|&px| px >> 24 == 255));
    // mosaic blocks are constant at 100% (block edge 16)
    let mut a = base.clone();
    Effect::Mosaic { percent: 100 }.apply(&mut a, W, H);
    for by in (0..H).step_by(16) {
        for bx in (0..W).step_by(16) {
            let v = a[by * W + bx];
            for y in by..(by + 16).min(H) {
                for x in bx..(bx + 16).min(W) {
                    assert_eq!(a[y * W + x], v);
                }
            }
        }
    }
    // chromatic aberration leaves the G channel untouched
    let mut a = base.clone();
    Effect::ChromaticAberration { percent: 100 }.apply(&mut a, W, H);
    assert!(a.iter().zip(&base).all(|(p, o)| (p >> 8) & 0xff == (o >> 8) & 0xff));
    // defocus rides the blur mechanism: percent 100 == blur radius 3
    let mut a = base.clone();
    let mut b = base.clone();
    Effect::Defocus { percent: 100 }.apply(&mut a, W, H);
    ref_blur(&mut b, W, H, 3);
    assert_eq!(a, b);
}

#[test]
fn cue_document_parses_with_title_defaults_and_rejects_bad_lines() {
    let s = EffectStack::parse(
        "# comment\nblur\nglitch seed=7\nscanline\nvignette_noise seed=7\nlow_res\nsepia percent=40\nfill r=255 g=0 b=0 a=128\n",
    )
    .unwrap();
    assert_eq!(
        s.effects,
        vec![
            Effect::Blur { radius: 2 },
            Effect::Glitch { seed: 7, max_shift: 6 },
            Effect::Scanline { darken_milli: 350 },
            Effect::VignetteNoise { seed: 7, vignette_milli: 450, noise_milli: 90 },
            Effect::LowRes { factor: 3 },
            Effect::Sepia { percent: 40 },
            Effect::Fill { r: 255, g: 0, b: 0, a: 128 },
        ]
    );
    assert!(EffectStack::parse("bogus percent=1").is_err());
    assert!(EffectStack::parse("sepia percent=101").is_err());
    assert!(EffectStack::parse("sepia percent").is_err());
}

#[test]
fn full_stack_twin_run_byte_identical() {
    let doc = "blur radius=1\nglitch seed=42 max_shift=4\nscanline darken_milli=200\nvignette_noise seed=42 vignette_milli=450 noise_milli=90\nmosaic percent=30\nsepia percent=25\nchromatic_aberration percent=60\nlow_res factor=2\n";
    let stack = EffectStack::parse(doc).unwrap();
    let mut a = fixture();
    let mut b = fixture();
    stack.apply(&mut a, W, H);
    stack.apply(&mut b, W, H);
    assert_eq!(a, b);
    assert_eq!(fnv(&a), fnv(&b));
    assert_ne!(a, fixture());
}

#[test]
fn agnietta_sample_bundle_maps_to_the_nine_channels() {
    // hatch ~/workspace/agnietta-20261223/work/payload-samples.json,
    // command 17: every channel 100, blinkInterval300 0,
    // fillA 0 (fill omitted), duration300 300.
    let f = AgniettaFilter {
        noise: 100,
        mosaic: 100,
        monochrome: 100,
        sepia: 100,
        nega_posi_reverse: 100,
        defocus: 100,
        chromatic_aberration: 100,
        darkness: 100,
        transparency: 100,
        blink_interval300: 0,
        fill_a: 0,
        fill_r: 255,
        fill_g: 255,
        fill_b: 255,
        duration300: 300,
    };
    let stack = f.to_stack(9);
    assert_eq!(stack.effects.len(), 9);
    assert_eq!(stack.duration300, 300);
    let mut a = fixture();
    let mut b = fixture();
    stack.apply(&mut a, W, H);
    stack.apply(&mut b, W, H);
    assert_eq!(a, b, "bundle twin-run must be byte-identical");
    assert_ne!(a, fixture());
    // an all-zero bundle is the empty stack
    assert!(AgniettaFilter::default().to_stack(9).effects.is_empty());
}
