//! torogao-postfx — general post/filter effects over a frame buffer.
//!
//! Founding set lifted verbatim (same arithmetic) from
//! `torogao-maji-iki-core::presentation` (MAP §B realisations, the
//! spec of record): Blur, Glitch, Scanline, VignetteNoise, LowRes —
//! there they are parameterised by the title's phase cue table
//! (`effects_for_phase`); here they are parameterised by a cue
//! document instead. The Maji_Iki title core is NOT re-pointed at
//! this crate by the founding change; that is a follow-on.
//!
//! Second founding set: the Agnietta (PGMMV) `objectFilterEffect`
//! bundle (command 17) channels not already covered — mosaic,
//! monochrome, sepia, nega-posi reverse, defocus, chromatic
//! aberration, darkness, transparency — plus its noise channel as a
//! standalone effect, its fill colour, and the bundle's
//! blink/duration fields carried as cue metadata. Defocus rides the
//! blur mechanism with its own parameter (radius derived from the
//! 0–100 channel value); it is not a separate kernel.
//!
//! Buffers are packed `0x00RRGGBB` words (alpha byte unused by the
//! RGB effects; Transparency writes it), row-major, `w * h` words —
//! the same format as the title core's frame functions.
//!
//! Determinism: every randomised effect takes a frozen seed
//! (xorshift32, seed 0 remapped to 1 — the title core's rule). No
//! runtime randomness, no clock: the same cue stack over the same
//! frame is byte-identical on every run.
//!
//! Cue document: one effect per line, `name key=value …`, `#`
//! comments and blank lines ignored. Names and keys:
//!   blur radius=2 · glitch seed=1 max_shift=6 ·
//!   scanline darken_milli=350 ·
//!   vignette_noise seed=1 vignette_milli=450 noise_milli=90 ·
//!   low_res factor=3 · noise seed=1 percent=50 ·
//!   mosaic|monochrome|sepia|nega_posi_reverse|defocus|
//!   chromatic_aberration|darkness|transparency percent=0..=100 ·
//!   fill r=0 g=0 b=0 a=0..=255
//! Omitted parameters take the title core's default cue values
//! where one exists (blur 2, glitch 6, scanline 350, vignette
//! 450/90, low_res 3).

/// One cued effect: a named effect plus its scalar parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Blur { radius: usize },
    Glitch { seed: u32, max_shift: usize },
    Scanline { darken_milli: u32 },
    VignetteNoise { seed: u32, vignette_milli: u32, noise_milli: u32 },
    LowRes { factor: usize },
    /// Standalone frozen-seed grain (Agnietta `noise` channel).
    Noise { seed: u32, percent: u32 },
    Mosaic { percent: u32 },
    Monochrome { percent: u32 },
    Sepia { percent: u32 },
    NegaPosiReverse { percent: u32 },
    /// Rides [`fx_blur`]: radius = 1 + percent/34 (1..=3).
    Defocus { percent: u32 },
    ChromaticAberration { percent: u32 },
    Darkness { percent: u32 },
    /// Writes the alpha byte: 255 at 0, 0 at 100. RGB untouched.
    Transparency { percent: u32 },
    /// Blend RGB toward the fill colour by a/255 (Agnietta fill).
    Fill { r: u32, g: u32, b: u32, a: u32 },
}

impl Effect {
    pub fn name(&self) -> &'static str {
        match self {
            Effect::Blur { .. } => "blur",
            Effect::Glitch { .. } => "glitch",
            Effect::Scanline { .. } => "scanline",
            Effect::VignetteNoise { .. } => "vignette_noise",
            Effect::LowRes { .. } => "low_res",
            Effect::Noise { .. } => "noise",
            Effect::Mosaic { .. } => "mosaic",
            Effect::Monochrome { .. } => "monochrome",
            Effect::Sepia { .. } => "sepia",
            Effect::NegaPosiReverse { .. } => "nega_posi_reverse",
            Effect::Defocus { .. } => "defocus",
            Effect::ChromaticAberration { .. } => "chromatic_aberration",
            Effect::Darkness { .. } => "darkness",
            Effect::Transparency { .. } => "transparency",
            Effect::Fill { .. } => "fill",
        }
    }

    pub fn apply(&self, buf: &mut [u32], w: usize, h: usize) {
        match *self {
            Effect::Blur { radius } => fx_blur(buf, w, h, radius),
            Effect::Glitch { seed, max_shift } => fx_glitch(buf, w, h, seed, max_shift),
            Effect::Scanline { darken_milli } => fx_scanline(buf, w, h, darken_milli),
            Effect::VignetteNoise { seed, vignette_milli, noise_milli } => {
                fx_vignette_noise(buf, w, h, seed, vignette_milli, noise_milli)
            }
            Effect::LowRes { factor } => fx_low_res(buf, w, h, factor),
            Effect::Noise { seed, percent } => fx_noise(buf, w, h, seed, percent),
            Effect::Mosaic { percent } => fx_mosaic(buf, w, h, percent),
            Effect::Monochrome { percent } => {
                fx_blend_map(buf, percent, |r, g, b| {
                    let l = (299 * r + 587 * g + 114 * b) / 1000;
                    (l, l, l)
                })
            }
            Effect::Sepia { percent } => fx_blend_map(buf, percent, |r, g, b| {
                (
                    (393 * r + 769 * g + 189 * b) / 1000,
                    (349 * r + 686 * g + 168 * b) / 1000,
                    (272 * r + 534 * g + 131 * b) / 1000,
                )
            }),
            Effect::NegaPosiReverse { percent } => {
                fx_blend_map(buf, percent, |r, g, b| (255 - r, 255 - g, 255 - b))
            }
            Effect::Defocus { percent } => {
                fx_blur(buf, w, h, 1 + (percent.min(100) as usize) / 34)
            }
            Effect::ChromaticAberration { percent } => fx_chromatic(buf, w, h, percent),
            Effect::Darkness { percent } => fx_fade_to_black(buf, percent.min(100) * 10),
            Effect::Transparency { percent } => {
                let a = 255 - (percent.min(100) * 255) / 100;
                for px in buf.iter_mut() {
                    *px = (a << 24) | (*px & 0x00ff_ffff);
                }
            }
            Effect::Fill { r, g, b, a } => {
                let a = a.min(255);
                for px in buf.iter_mut() {
                    let (pr, pg, pb) = fx_unpack(*px);
                    *px = fx_pack(
                        (pr * (255 - a) + r.min(255) * a) / 255,
                        (pg * (255 - a) + g.min(255) * a) / 255,
                        (pb * (255 - a) + b.min(255) * a) / 255,
                    ) | (*px & 0xff00_0000);
                }
            }
        }
    }
}

/// An ordered effect stack: effects apply in document order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectStack {
    pub effects: Vec<Effect>,
    /// Agnietta bundle metadata, when the stack came from one:
    /// blink interval and duration, both in Duration300 units.
    /// Carried, not applied — blinking is a temporal policy of the
    /// player, not a per-frame pixel function.
    pub blink_interval300: u32,
    pub duration300: u32,
}

impl EffectStack {
    pub fn apply(&self, buf: &mut [u32], w: usize, h: usize) {
        for e in &self.effects {
            e.apply(buf, w, h);
        }
    }

    /// Parse a cue document. Errors name the 1-based line.
    pub fn parse(text: &str) -> Result<EffectStack, String> {
        let mut stack = EffectStack::default();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let at = |msg: &str| format!("line {}: {msg}", i + 1);
            let mut parts = line.split_whitespace();
            let name = parts.next().unwrap();
            let pairs: Vec<(&str, &str)> = parts
                .map(|p| p.split_once('=').ok_or_else(|| at("expected key=value")))
                .collect::<Result<_, _>>()?;
            let get = |key: &str, default: i64| -> Result<i64, String> {
                match pairs.iter().find(|(k, _)| *k == key) {
                    Some((_, v)) => v.parse::<i64>().map_err(|_| at("bad integer")),
                    None => Ok(default),
                }
            };
            let pct = |key: &str| -> Result<u32, String> {
                let v = get(key, 0)?;
                if !(0..=100).contains(&v) {
                    return Err(at("percent out of range 0..=100"));
                }
                Ok(v as u32)
            };
            let fx = match name {
                "blur" => Effect::Blur { radius: get("radius", 2)? as usize },
                "glitch" => Effect::Glitch {
                    seed: get("seed", 1)? as u32,
                    max_shift: get("max_shift", 6)? as usize,
                },
                "scanline" => Effect::Scanline { darken_milli: get("darken_milli", 350)? as u32 },
                "vignette_noise" => Effect::VignetteNoise {
                    seed: get("seed", 1)? as u32,
                    vignette_milli: get("vignette_milli", 450)? as u32,
                    noise_milli: get("noise_milli", 90)? as u32,
                },
                "low_res" => Effect::LowRes { factor: get("factor", 3)? as usize },
                "noise" => Effect::Noise { seed: get("seed", 1)? as u32, percent: pct("percent")? },
                "mosaic" => Effect::Mosaic { percent: pct("percent")? },
                "monochrome" => Effect::Monochrome { percent: pct("percent")? },
                "sepia" => Effect::Sepia { percent: pct("percent")? },
                "nega_posi_reverse" => Effect::NegaPosiReverse { percent: pct("percent")? },
                "defocus" => Effect::Defocus { percent: pct("percent")? },
                "chromatic_aberration" => {
                    Effect::ChromaticAberration { percent: pct("percent")? }
                }
                "darkness" => Effect::Darkness { percent: pct("percent")? },
                "transparency" => Effect::Transparency { percent: pct("percent")? },
                "fill" => Effect::Fill {
                    r: get("r", 0)? as u32,
                    g: get("g", 0)? as u32,
                    b: get("b", 0)? as u32,
                    a: get("a", 0)? as u32,
                },
                other => return Err(at(&format!("unknown effect '{other}'"))),
            };
            stack.effects.push(fx);
        }
        Ok(stack)
    }
}

/// The Agnietta `objectFilterEffect` payload (command 17), fields
/// as decoded by the PGMMV census: nine 0–100 channels, blink
/// interval and duration in Duration300 units, fill RGBA.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgniettaFilter {
    pub noise: u32,
    pub mosaic: u32,
    pub monochrome: u32,
    pub sepia: u32,
    pub nega_posi_reverse: u32,
    pub defocus: u32,
    pub chromatic_aberration: u32,
    pub darkness: u32,
    pub transparency: u32,
    pub blink_interval300: u32,
    pub fill_a: u32,
    pub fill_r: u32,
    pub fill_g: u32,
    pub fill_b: u32,
    pub duration300: u32,
}

impl AgniettaFilter {
    /// The bundle as an ordered stack, in payload field order;
    /// zero channels are omitted, the fill applies only when
    /// fill_a > 0, blink/duration ride as stack metadata.
    pub fn to_stack(&self, seed: u32) -> EffectStack {
        let mut s = EffectStack {
            blink_interval300: self.blink_interval300,
            duration300: self.duration300,
            ..Default::default()
        };
        let mut push = |e: Effect, on: bool| {
            if on {
                s.effects.push(e);
            }
        };
        push(Effect::Noise { seed, percent: self.noise }, self.noise > 0);
        push(Effect::Mosaic { percent: self.mosaic }, self.mosaic > 0);
        push(Effect::Monochrome { percent: self.monochrome }, self.monochrome > 0);
        push(Effect::Sepia { percent: self.sepia }, self.sepia > 0);
        push(
            Effect::NegaPosiReverse { percent: self.nega_posi_reverse },
            self.nega_posi_reverse > 0,
        );
        push(Effect::Defocus { percent: self.defocus }, self.defocus > 0);
        push(
            Effect::ChromaticAberration { percent: self.chromatic_aberration },
            self.chromatic_aberration > 0,
        );
        push(Effect::Darkness { percent: self.darkness }, self.darkness > 0);
        push(Effect::Transparency { percent: self.transparency }, self.transparency > 0);
        push(
            Effect::Fill { r: self.fill_r, g: self.fill_g, b: self.fill_b, a: self.fill_a },
            self.fill_a > 0,
        );
        s
    }
}

// ---------------------------------------------------------------------------
// Pixel realisations. Blur/Glitch/Scanline/VignetteNoise/LowRes and
// the fade are lifted verbatim from torogao-maji-iki-core's
// presentation module (MAP §B); the rest are new, integer-only.
// ---------------------------------------------------------------------------

/// The estate's deterministic RNG for effect seeds (xorshift32;
/// the same family the source's FrameSpurt uses, seed never 0).
struct FxRng(u32);

impl FxRng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
}

fn fx_unpack(px: u32) -> (u32, u32, u32) {
    ((px >> 16) & 0xff, (px >> 8) & 0xff, px & 0xff)
}

fn fx_pack(r: u32, g: u32, b: u32) -> u32 {
    (r.min(255) << 16) | (g.min(255) << 8) | b.min(255)
}

/// MAP B-1 (Blur, NATIVE): image-space box blur over the frame.
pub fn fx_blur(buf: &mut [u32], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 || buf.len() < w * h {
        return;
    }
    let src = buf.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for dy in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
                for dx in x.saturating_sub(radius)..=(x + radius).min(w - 1) {
                    let (pr, pg, pb) = fx_unpack(src[dy * w + dx]);
                    r += pr;
                    g += pg;
                    b += pb;
                    n += 1;
                }
            }
            buf[y * w + x] = fx_pack(r / n, g / n, b / n);
        }
    }
}

/// MAP B-2 (Glitch, NATIVE): seeded horizontal slice
/// displacement + channel split.
pub fn fx_glitch(buf: &mut [u32], w: usize, h: usize, seed: u32, max_shift: usize) {
    if w < 4 || h == 0 || buf.len() < w * h || max_shift == 0 {
        return;
    }
    let mut rng = FxRng(if seed == 0 { 1 } else { seed });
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
                let (_, g, _) = fx_unpack(px);
                let (rr, _, _) = fx_unpack(src[y * w + rx]);
                let (_, _, bb) = fx_unpack(src[y * w + bx]);
                buf[y * w + x] = fx_pack(rr, g, bb);
            } else {
                buf[y * w + x] = px;
            }
        }
    }
}

/// MAP B-3 (Scanline, NATIVE): odd rows darkened by
/// `darken_milli` / 1000.
pub fn fx_scanline(buf: &mut [u32], w: usize, h: usize, darken_milli: u32) {
    if w == 0 || buf.len() < w * h {
        return;
    }
    let keep = 1000u32.saturating_sub(darken_milli.min(1000));
    for y in (1..h).step_by(2) {
        for x in 0..w {
            let (r, g, b) = fx_unpack(buf[y * w + x]);
            buf[y * w + x] = fx_pack(r * keep / 1000, g * keep / 1000, b * keep / 1000);
        }
    }
}

/// MAP B-4 (VignetteNoise, ADAPTED): radial darkening toward the
/// corners plus frozen-seed noise.
pub fn fx_vignette_noise(
    buf: &mut [u32],
    w: usize,
    h: usize,
    seed: u32,
    vignette_milli: u32,
    noise_milli: u32,
) {
    if w == 0 || h == 0 || buf.len() < w * h {
        return;
    }
    let mut rng = FxRng(if seed == 0 { 1 } else { seed });
    let cx = (w - 1) as f64 / 2.0;
    let cy = (h - 1) as f64 / 2.0;
    let max_d2 = cx * cx + cy * cy;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f64 - cx;
            let dy = y as f64 - cy;
            let d2 = if max_d2 > 0.0 {
                (dx * dx + dy * dy) / max_d2
            } else {
                0.0
            };
            let vig = 1.0 - (vignette_milli as f64 / 1000.0) * d2;
            let noise = ((rng.next() % 2001) as f64 / 1000.0 - 1.0) * (noise_milli as f64 / 1000.0);
            let f = (vig + noise).clamp(0.0, 1.0);
            let (r, g, b) = fx_unpack(buf[y * w + x]);
            buf[y * w + x] = fx_pack(
                (r as f64 * f) as u32,
                (g as f64 * f) as u32,
                (b as f64 * f) as u32,
            );
        }
    }
}

/// MAP B-5 (LowResScaler, NATIVE): downscale by `factor` and
/// nearest-neighbour upscale back, baked into the frame.
pub fn fx_low_res(buf: &mut [u32], w: usize, h: usize, factor: usize) {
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

/// MAP B-11 (Fades, ADAPTED — the visual arm): toward black by
/// `milli` / 1000. Darkness is this with milli = percent * 10.
pub fn fx_fade_to_black(buf: &mut [u32], milli: u32) {
    let keep = 1000u32.saturating_sub(milli.min(1000));
    for px in buf.iter_mut() {
        let (r, g, b) = fx_unpack(*px);
        *px = fx_pack(r * keep / 1000, g * keep / 1000, b * keep / 1000);
    }
}

/// Frozen-seed grain: one draw per pixel, the same delta on all
/// three channels, amplitude percent-scaled to ±64 at 100.
fn fx_noise(buf: &mut [u32], w: usize, h: usize, seed: u32, percent: u32) {
    if w == 0 || h == 0 || buf.len() < w * h || percent == 0 {
        return;
    }
    let amp = (percent.min(100) * 64 / 100) as i64;
    let mut rng = FxRng(if seed == 0 { 1 } else { seed });
    for px in buf.iter_mut().take(w * h) {
        let d = (rng.next() % (2 * amp as u32 + 1)) as i64 - amp;
        let (r, g, b) = fx_unpack(*px);
        let adj = |c: u32| (c as i64 + d).clamp(0, 255) as u32;
        *px = (*px & 0xff00_0000) | fx_pack(adj(r), adj(g), adj(b));
    }
}

/// Block-average mosaic: block edge 1 + percent*15/100 (16 at 100).
fn fx_mosaic(buf: &mut [u32], w: usize, h: usize, percent: u32) {
    if w == 0 || h == 0 || buf.len() < w * h || percent == 0 {
        return;
    }
    let block = 1 + (percent.min(100) as usize * 15) / 100;
    if block < 2 {
        return;
    }
    let src = buf.to_vec();
    for by in (0..h).step_by(block) {
        for bx in (0..w).step_by(block) {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for y in by..(by + block).min(h) {
                for x in bx..(bx + block).min(w) {
                    let (pr, pg, pb) = fx_unpack(src[y * w + x]);
                    r += pr;
                    g += pg;
                    b += pb;
                    n += 1;
                }
            }
            let avg = fx_pack(r / n, g / n, b / n);
            for y in by..(by + block).min(h) {
                for x in bx..(bx + block).min(w) {
                    buf[y * w + x] = avg;
                }
            }
        }
    }
}

/// Blend every pixel toward a per-pixel target colour by percent.
fn fx_blend_map(buf: &mut [u32], percent: u32, target: impl Fn(u32, u32, u32) -> (u32, u32, u32)) {
    let p = percent.min(100);
    if p == 0 {
        return;
    }
    for px in buf.iter_mut() {
        let (r, g, b) = fx_unpack(*px);
        let (tr, tg, tb) = target(r, g, b);
        let mix = |c: u32, t: u32| (c * (100 - p) + t.min(255) * p) / 100;
        *px = (*px & 0xff00_0000) | fx_pack(mix(r, tr), mix(g, tg), mix(b, tb));
    }
}

/// Channel split: R sampled shift px left, B shift px right,
/// shift = 1 + percent/34 (1..=3). G passes through.
fn fx_chromatic(buf: &mut [u32], w: usize, h: usize, percent: u32) {
    if w < 4 || h == 0 || buf.len() < w * h || percent == 0 {
        return;
    }
    let shift = (1 + percent.min(100) / 34) as i64;
    let src = buf.to_vec();
    for y in 0..h {
        for x in 0..w {
            let rx = (x as i64 - shift).rem_euclid(w as i64) as usize;
            let bx = (x as i64 + shift).rem_euclid(w as i64) as usize;
            let (rr, _, _) = fx_unpack(src[y * w + rx]);
            let (_, g, _) = fx_unpack(src[y * w + x]);
            let (_, _, bb) = fx_unpack(src[y * w + bx]);
            buf[y * w + x] = fx_pack(rr, g, bb);
        }
    }
}
