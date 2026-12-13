//! The AP-13 toon asset kit: the four measured asset
//! classes of the corpus's toon architecture (programme
//! MINING item T-1; criteria Z-15/Z-16/Z-21), built as
//! named, deterministic assets in the estate render
//! path's own contract shapes ([`crate::toon`]).
//!
//! The classes:
//! - **Ramp LUT** — a per-material-ID two-band ramp in
//!   the contract's 256x32 warm/cool banks. The band
//!   threshold and shadow level are the kit's authored
//!   constants below; the corpus mechanism (Canon-10
//!   Z-01, confirmed in CRITERIA Z-16) is that the band
//!   is carried by the ramp bitmap, one per material
//!   class.
//! - **Sphere map** — a 256x256 hair sheen map of the
//!   `spa` class: a single view-locked hotspot, black
//!   elsewhere (the shader adds it, gated by the spec
//!   mask, for material ID 2 only).
//! - **SDF face** — a 256x256 painted face field in the
//!   contract's channel assignment (R = SDF, G = blush,
//!   B = nose, A = lip). The field is an analytic
//!   left/right sweep field: the face plate's UV space
//!   is authored so the field's 0.5 contour is the
//!   face's vertical midline, which is the shape the
//!   shader's head-relative sweep threshold consumes.
//! - **Outline flags** — one width scale per material
//!   ID, mirroring the corpus draw-flag classes
//!   (MINING T-1: full on body/garment/hair, reduced on
//!   face sub-parts, off on inner/overlay shells). The
//!   render path consumes the flags through the
//!   per-vertex outline width channel (COLOR_0 alpha,
//!   Amendment A4): a caller scales each vertex's
//!   authored width by the flag of the material ID its
//!   packed-lightmap texel carries.
//!
//! Determinism: every asset is a pure function of
//! [`KitSpec`]; no clock, no codec, no randomness.
//! Identical specs build byte-identical assets.

use crate::error::RenderError;
use crate::toon::{RAMP_HEIGHT, RAMP_WIDTH, ToonImage, ToonTextures};

/// Sphere-map dimension (the corpus `hair_s.bmp` class
/// is 256x256; the estate fixture's sphere is 256x256).
pub const KIT_SPHERE_DIM: u32 = 256;
/// Face-SDF dimension (kit v1 analytic field; the
/// contract accepts any size, the fixture's painted
/// plate is 1024x1024 — see the record for the
/// resolution remainder).
pub const KIT_SDF_DIM: u32 = 256;
/// The kit ramp's band threshold in ramp-u units: the
/// lighting term at which the warm bank crosses from
/// the shadow plateau to the lit plateau. Authored at
/// the estate fixture's measured 0.502 class (the
/// rung-8 bundle ramp reads threshold 0.502, shadow
/// ratio 0.500 — AP-13 record §2).
pub const KIT_RAMP_THRESHOLD: f32 = 0.50;
/// The kit ramp's shadow plateau level, as a fraction
/// of the lit plateau. The estate fixture's measured
/// class is ~0.46 (110.5/240.3 on row 0); the kit
/// authors 0.45.
pub const KIT_SHADOW_LEVEL: f32 = 0.45;
/// Half-width of the ramp's band transition, in
/// ramp-u units. At 256 steps this is ~8 texels: a
/// band, not a gradient.
pub const KIT_BAND_SOFTNESS: f32 = 0.03;

/// One of the kit's four asset classes. Ablation
/// replaces exactly one class with its neutral form;
/// a class whose ablation changes nothing in the
/// region it governs is not built (the AP-13 kit
/// verifier).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KitClass {
    /// The per-ID two-band ramp LUT.
    RampLut,
    /// The hair sphere map.
    SphereMap,
    /// The painted face SDF texture.
    FaceSdf,
    /// The per-ID outline width flags.
    OutlineFlags,
}

/// The kit's authored parameters. Every value is
/// range-checked at build time; an out-of-range spec
/// is a typed error, never a silent visual change.
#[derive(Debug, Clone, Copy)]
pub struct KitSpec {
    /// Band threshold in ramp-u, 0.05..=0.95.
    pub ramp_threshold: f32,
    /// Shadow plateau level, 0.05..=0.95 of lit.
    pub shadow_level: f32,
    /// Band transition half-width, 0.005..=0.2.
    pub band_softness: f32,
}

impl Default for KitSpec {
    fn default() -> Self {
        KitSpec {
            ramp_threshold: KIT_RAMP_THRESHOLD,
            shadow_level: KIT_SHADOW_LEVEL,
            band_softness: KIT_BAND_SOFTNESS,
        }
    }
}

impl KitSpec {
    /// Range-check the spec (see the type docs).
    pub fn validate(&self) -> Result<(), RenderError> {
        let bad = |what: &str| RenderError::Document(format!("toon kit spec {what} out of range"));
        if !(0.05..=0.95).contains(&self.ramp_threshold) {
            return Err(bad("ramp_threshold"));
        }
        if !(0.05..=0.95).contains(&self.shadow_level) {
            return Err(bad("shadow_level"));
        }
        if !(0.005..=0.2).contains(&self.band_softness) {
            return Err(bad("band_softness"));
        }
        Ok(())
    }
}

/// The built kit: three contract textures plus the
/// outline flag table. The packed lightmap is NOT a
/// kit asset — it is the character's own authored
/// lightmap (AO/spec/metal/ID) and enters at assembly
/// time through [`ToonKit::textures`].
#[derive(Debug, Clone)]
pub struct ToonKit {
    /// 256x32 ramp LUT (contract shape).
    pub ramp: ToonImage,
    /// 256x256 sphere map.
    pub sphere: ToonImage,
    /// 256x256 face SDF (contract channels).
    pub face_sdf: ToonImage,
    /// Outline width scale per material ID (0..=15).
    pub outline_flags: [f32; 16],
}

/// The corpus draw-flag classes as outline width
/// scales, by material ID: body/garment/hair full
/// (IDs 0..=9 — the fixture's measured IDs 0, 1, 2 are
/// in this class), face sub-parts reduced (10..=13),
/// inner/overlay shells off (14..=15).
fn outline_flag_for(id: u32) -> f32 {
    match id {
        0..=9 => 1.0,
        10..=13 => 0.4,
        _ => 0.0,
    }
}

/// A smoothstep over [edge0, edge1]; the caller
/// guarantees edge0 < edge1.
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The ramp's value at one (u, id, cool) sample: the
/// two-band profile with the authored tints. Warm
/// shadows lean red, cool shadows lean blue (the
/// fixture ramp's measured warm/cool split, AP-13
/// record §2: warm row lo 110.5 vs cool row lo 103.8
/// at matched shape).
fn ramp_value(spec: &KitSpec, u: f32, id: u32, cool: bool) -> [u8; 4] {
    // Per-ID threshold jitter, deterministic: IDs sit
    // within +/-0.02 of the authored threshold so the
    // band edge is not a single global contour.
    let jitter = ((id % 5) as f32 - 2.0) * 0.01;
    let threshold = spec.ramp_threshold + jitter;
    let band = smoothstep(
        threshold - spec.band_softness,
        threshold + spec.band_softness,
        u,
    );
    let level = spec.shadow_level + (1.0 - spec.shadow_level) * band;
    let tint = if cool {
        [0.88, 0.93, 1.05]
    } else {
        [1.05, 0.96, 0.90]
    };
    [
        byte(level * tint[0]),
        byte(level * tint[1]),
        byte(level * tint[2]),
        255,
    ]
}

fn build_ramp(spec: &KitSpec) -> Result<ToonImage, RenderError> {
    let mut rgba = Vec::with_capacity((RAMP_WIDTH * RAMP_HEIGHT * 4) as usize);
    for row in 0..RAMP_HEIGHT {
        let id = row % 16;
        let cool = row >= 16;
        for x in 0..RAMP_WIDTH {
            let u = x as f32 / (RAMP_WIDTH - 1) as f32;
            rgba.extend_from_slice(&ramp_value(spec, u, id, cool));
        }
    }
    ToonImage::new(RAMP_WIDTH, RAMP_HEIGHT, rgba)
}

fn build_sphere() -> Result<ToonImage, RenderError> {
    // One view-locked hotspot centred upper-left of
    // the sphere (view-space normal xy in -1..=1 maps
    // to uv 0..=1 in the shader), falling off as a
    // cubic: sheen where hair normals face up-left
    // toward the key, black elsewhere.
    let mut rgba = Vec::with_capacity((KIT_SPHERE_DIM * KIT_SPHERE_DIM * 4) as usize);
    for y in 0..KIT_SPHERE_DIM {
        for x in 0..KIT_SPHERE_DIM {
            let nx = (x as f32 / (KIT_SPHERE_DIM - 1) as f32) * 2.0 - 1.0;
            let ny = (y as f32 / (KIT_SPHERE_DIM - 1) as f32) * 2.0 - 1.0;
            let d2 = (nx + 0.35) * (nx + 0.35) + (ny - 0.45) * (ny - 0.45);
            let fall = (1.0 - d2).clamp(0.0, 1.0);
            let sheen = fall * fall * fall;
            rgba.extend_from_slice(&[byte(sheen), byte(sheen * 0.97), byte(sheen * 0.92), 255]);
        }
    }
    ToonImage::new(KIT_SPHERE_DIM, KIT_SPHERE_DIM, rgba)
}

fn build_face_sdf() -> Result<ToonImage, RenderError> {
    // R: the sweep field — a left/right field over the
    // face plate's UV space whose value runs 0 at the
    // plate's left edge to 1 at its right edge through
    // a soft midline contour, with a vertical falloff
    // so the chin/jaw reads darker than the brow band.
    // G: blush mask — two soft cheek ellipses.
    // B: nose mask — one soft central vertical ridge.
    // A: lip mask — one soft lower-centre ellipse.
    let mut rgba = Vec::with_capacity((KIT_SDF_DIM * KIT_SDF_DIM * 4) as usize);
    for y in 0..KIT_SDF_DIM {
        let v = y as f32 / (KIT_SDF_DIM - 1) as f32;
        for x in 0..KIT_SDF_DIM {
            let u = x as f32 / (KIT_SDF_DIM - 1) as f32;
            let sweep = smoothstep(0.30, 0.70, u) * (0.85 + 0.15 * (1.0 - v));
            let blush = ellipse(u, v, 0.28, 0.62, 0.16, 0.09) + ellipse(u, v, 0.72, 0.62, 0.16, 0.09);
            let nose = ellipse(u, v, 0.50, 0.52, 0.045, 0.16);
            let lip = ellipse(u, v, 0.50, 0.82, 0.11, 0.045);
            rgba.extend_from_slice(&[byte(sweep), byte(blush), byte(nose), byte(lip)]);
        }
    }
    ToonImage::new(KIT_SDF_DIM, KIT_SDF_DIM, rgba)
}

/// A soft ellipse mask: 1 at the centre, 0 at and
/// beyond the radii, smoothstep falloff between.
fn ellipse(u: f32, v: f32, cu: f32, cv: f32, ru: f32, rv: f32) -> f32 {
    let du = (u - cu) / ru;
    let dv = (v - cv) / rv;
    let d2 = du * du + dv * dv;
    1.0 - smoothstep(0.55, 1.0, d2)
}

/// Build the full kit from a spec. Pure and
/// deterministic: the same spec always builds the
/// same bytes.
pub fn build_kit(spec: &KitSpec) -> Result<ToonKit, RenderError> {
    spec.validate()?;
    let mut outline_flags = [0.0f32; 16];
    for (id, flag) in outline_flags.iter_mut().enumerate() {
        *flag = outline_flag_for(id as u32);
    }
    Ok(ToonKit {
        ramp: build_ramp(spec)?,
        sphere: build_sphere()?,
        face_sdf: build_face_sdf()?,
        outline_flags,
    })
}

impl ToonKit {
    /// Assemble the contract textures around a
    /// character's own packed lightmap.
    pub fn textures(&self, packed: ToonImage, params: Option<ToonImage>) -> ToonTextures {
        ToonTextures {
            packed,
            ramp: self.ramp.clone(),
            face_sdf: self.face_sdf.clone(),
            sphere: self.sphere.clone(),
            params,
        }
    }

    /// This kit with one class replaced by its neutral
    /// form (the ablation read): ramp → flat lit rows
    /// (no band), sphere → black (no sheen), face SDF →
    /// fully-lit field with empty masks, outline flags
    /// → all zero (no hull).
    pub fn ablated(&self, class: KitClass) -> Result<ToonKit, RenderError> {
        let mut kit = self.clone();
        match class {
            KitClass::RampLut => {
                kit.ramp = ToonImage::solid(RAMP_WIDTH, RAMP_HEIGHT, [255, 255, 255, 255])?;
            }
            KitClass::SphereMap => {
                kit.sphere = ToonImage::solid(KIT_SPHERE_DIM, KIT_SPHERE_DIM, [0, 0, 0, 255])?;
            }
            KitClass::FaceSdf => {
                kit.face_sdf = ToonImage::solid(KIT_SDF_DIM, KIT_SDF_DIM, [255, 0, 0, 0])?;
            }
            KitClass::OutlineFlags => {
                kit.outline_flags = [0.0; 16];
            }
        }
        Ok(kit)
    }

    /// The outline width scale for one material ID.
    /// IDs above 15 are a typed error, never a wrap.
    pub fn outline_flag(&self, id: u32) -> Result<f32, RenderError> {
        if id > 15 {
            return Err(RenderError::Document(format!(
                "toon kit outline flag: material id {id} outside 0..=15"
            )));
        }
        Ok(self.outline_flags[id as usize])
    }
}

/// One ramp row's measured profile (the Z-16(i)
/// bitmap-gradient sampler, shared by the kit's own
/// tests and the lane's measurement bin): the band
/// threshold, the shadow ratio, and the two plateau
/// levels, all read off the row's luma curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RampProfile {
    /// First u whose luma reaches the plateau
    /// midpoint, in 0..=1 ramp-u units.
    pub threshold_u: f32,
    /// Fraction of the row's samples below the
    /// plateau midpoint.
    pub shadow_ratio: f32,
    /// Mean luma of the row's darkest decile, 0..=1.
    pub shadow_level: f32,
    /// Mean luma of the row's brightest decile, 0..=1.
    pub lit_level: f32,
}

/// Measure one row of a ramp image. `row` must be
/// inside the image; a row outside is a typed error.
pub fn ramp_profile(ramp: &ToonImage, row: u32) -> Result<RampProfile, RenderError> {
    if row >= ramp.height {
        return Err(RenderError::Document(format!(
            "ramp profile row {row} outside height {}",
            ramp.height
        )));
    }
    let width = ramp.width as usize;
    let mut luma: Vec<f32> = Vec::with_capacity(width);
    for x in 0..width {
        let idx = (row as usize * width + x) * 4;
        let px = &ramp.rgba[idx..idx + 3];
        luma.push(
            (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]))
                / 255.0,
        );
    }
    let mut sorted = luma.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let decile = (width / 10).max(1);
    let shadow_level = sorted[..decile].iter().sum::<f32>() / decile as f32;
    let lit_level = sorted[width - decile..].iter().sum::<f32>() / decile as f32;
    let midpoint = (shadow_level + lit_level) / 2.0;
    let threshold_u = luma
        .iter()
        .position(|v| *v >= midpoint)
        .map(|x| x as f32 / (width - 1) as f32)
        .unwrap_or(1.0);
    let shadow_ratio = luma.iter().filter(|v| **v < midpoint).count() as f32 / width as f32;
    Ok(RampProfile {
        threshold_u,
        shadow_ratio,
        shadow_level,
        lit_level,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- validation half --------------------------------

    #[test]
    fn kit_builds_in_contract_shapes() {
        let kit = build_kit(&KitSpec::default()).unwrap();
        assert_eq!(kit.ramp.width, RAMP_WIDTH);
        assert_eq!(kit.ramp.height, RAMP_HEIGHT);
        assert_eq!(kit.sphere.width, KIT_SPHERE_DIM);
        assert_eq!(kit.face_sdf.width, KIT_SDF_DIM);
        let tex = kit.textures(
            ToonImage::solid(4, 4, [200, 100, 0, 0]).unwrap(),
            None,
        );
        assert!(tex.validate().is_ok());
    }

    #[test]
    fn kit_ramp_profile_matches_the_authored_band() {
        // The planted known-response control for the
        // Z-16 instrument: the kit ramp is authored
        // with threshold 0.50 (+/-0.02 per-ID jitter)
        // and shadow level 0.45, so its measured
        // profile must land inside those bands.
        let kit = build_kit(&KitSpec::default()).unwrap();
        for row in 0..16u32 {
            let p = ramp_profile(&kit.ramp, row).unwrap();
            assert!(
                (p.threshold_u - 0.50).abs() <= 0.03,
                "row {row} threshold {}",
                p.threshold_u
            );
            assert!(
                (p.shadow_ratio - 0.50).abs() <= 0.04,
                "row {row} ratio {}",
                p.shadow_ratio
            );
            assert!(
                (p.shadow_level - 0.45).abs() <= 0.06,
                "row {row} level {}",
                p.shadow_level
            );
            assert!(p.lit_level > 0.95, "row {row} lit {}", p.lit_level);
        }
    }

    #[test]
    fn outline_flags_follow_the_corpus_classes() {
        let kit = build_kit(&KitSpec::default()).unwrap();
        assert_eq!(kit.outline_flag(0).unwrap(), 1.0);
        assert_eq!(kit.outline_flag(2).unwrap(), 1.0);
        assert_eq!(kit.outline_flag(11).unwrap(), 0.4);
        assert_eq!(kit.outline_flag(14).unwrap(), 0.0);
        assert_eq!(kit.outline_flag(15).unwrap(), 0.0);
    }

    #[test]
    fn ablations_neutralise_exactly_one_class() {
        let kit = build_kit(&KitSpec::default()).unwrap();
        let no_ramp = kit.ablated(KitClass::RampLut).unwrap();
        assert!(no_ramp.ramp.rgba.iter().all(|b| *b == 255));
        assert_eq!(no_ramp.sphere.rgba, kit.sphere.rgba);
        let no_sphere = kit.ablated(KitClass::SphereMap).unwrap();
        assert!(no_sphere.sphere.rgba.chunks(4).all(|px| px[0] == 0));
        assert_eq!(no_sphere.ramp.rgba, kit.ramp.rgba);
        let no_sdf = kit.ablated(KitClass::FaceSdf).unwrap();
        assert!(no_sdf
            .face_sdf
            .rgba
            .chunks(4)
            .all(|px| px[0] == 255 && px[1] == 0));
        let no_outline = kit.ablated(KitClass::OutlineFlags).unwrap();
        assert!(no_outline.outline_flags.iter().all(|f| *f == 0.0));
        assert_eq!(no_outline.ramp.rgba, kit.ramp.rgba);
    }

    #[test]
    fn kit_build_is_deterministic() {
        let a = build_kit(&KitSpec::default()).unwrap();
        let b = build_kit(&KitSpec::default()).unwrap();
        assert_eq!(a.ramp.rgba, b.ramp.rgba);
        assert_eq!(a.sphere.rgba, b.sphere.rgba);
        assert_eq!(a.face_sdf.rgba, b.face_sdf.rgba);
        assert_eq!(a.outline_flags, b.outline_flags);
    }

    // -- adversarial half -------------------------------

    #[test]
    fn out_of_range_specs_are_typed_errors() {
        for spec in [
            KitSpec {
                ramp_threshold: 0.0,
                ..KitSpec::default()
            },
            KitSpec {
                ramp_threshold: 1.5,
                ..KitSpec::default()
            },
            KitSpec {
                shadow_level: f32::NAN,
                ..KitSpec::default()
            },
            KitSpec {
                band_softness: 0.0,
                ..KitSpec::default()
            },
        ] {
            assert!(build_kit(&spec).is_err(), "{spec:?}");
        }
    }

    #[test]
    fn profile_row_outside_the_ramp_is_a_typed_error() {
        let kit = build_kit(&KitSpec::default()).unwrap();
        assert!(ramp_profile(&kit.ramp, RAMP_HEIGHT).is_err());
        assert!(ramp_profile(&kit.ramp, u32::MAX).is_err());
    }

    #[test]
    fn outline_flag_id_outside_the_table_is_a_typed_error() {
        let kit = build_kit(&KitSpec::default()).unwrap();
        assert!(kit.outline_flag(16).is_err());
        assert!(kit.outline_flag(u32::MAX).is_err());
    }
}
