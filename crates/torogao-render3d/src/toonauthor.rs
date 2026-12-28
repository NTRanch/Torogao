//! Painted-texture authoring for the toon contract (P5):
//! the production route for the textures [`crate::toon`]
//! defines and the character/set shaders consume.
//!
//! Before this module the contract textures existed only
//! as hand-made fixture `.rgba` files (the `toon_still`
//! Prima fixture). Nothing in the tree could PRODUCE a
//! packed lightmap, a ramp, a face SDF or a sphere map
//! from authored data. This module is that route: one
//! JSON document (`torogao-toontex/1`) in, the four
//! contract textures plus the per-ID parameter table
//! out, deterministically — the same spec bytes always
//! author byte-identical textures (pure integer/f32
//! math over the spec, no clock, no codec, no ambient
//! state).
//!
//! The spec's shapes are the contract's own:
//!
//! - `materials[]`: one entry per material ID the scene
//!   paints. `ramp` bands are `{up_to, tint}` steps over
//!   the remapped lighting term u (the exact quantity
//!   `toon.glsl`'s `toon_ramp` samples); the warm bank is
//!   rows 0..15, the cool bank rows 16..31. A material
//!   with no `ramp` gets the neutral ramp (tint = u, the
//!   continuous multiplier); a ramp with no `cool` bank
//!   reuses its warm bands for the cool rows. `params`
//!   overrides [`ToonMaterialParams`] field by field over
//!   the contract defaults; the table is encoded by
//!   [`ToonParams::to_image`], whose range checks are the
//!   authoring-time refusal.
//! - `packed`: the packed lightmap as a background texel
//!   plus constant-channel rectangular islands (the
//!   per-island constant form a UV atlas paints before
//!   any per-texel work). Channels are the contract's:
//!   R = AO, G = specular mask, B = metalness, A =
//!   material ID in steps of 1/15 (authored as
//!   `material_id`, encoded `id * 17`). Overlapping
//!   islands are refused by name: which island wins a
//!   texel is an authoring decision, never a coin flip.
//! - `face_sdf`: the painted face plate. The `sdf` raster
//!   is a required explicit input — a face's SDF cannot
//!   be derived from parameters, so it is authored as
//!   data (rows of 0..=1 values, exactly `size` texels).
//!   `blush` / `nose` / `lip` are optional masks in the
//!   same shape; an absent mask authors as all-zero (the
//!   contract's neutral: no tint contribution).
//! - `sphere`: the hair sheen sphere map, authored as a
//!   radial sheen disc: `background` everywhere, ramping
//!   to `color` inside `radius` of `center` (UV space)
//!   with the rim softened over the outer `softness`
//!   fraction of the radius. Intensity at normalized
//!   distance d is `1 - smoothstep(1 - softness, 1, d)`.
//! - `settings` (optional): the finish-relevant
//!   [`ToonSettings`] fields (rim master strength,
//!   warm/cool blend, outline width, SDF softness, the
//!   GAP-6/7 calibration and GAP-9 face tints) as
//!   overrides over the contract defaults, validated by
//!   [`ToonSettings::validate`] at authoring time. The
//!   head-axis, hair-band, surface-state and emissive
//!   settings are NOT authored here: they belong to the
//!   character/scene rigs that own those stages, and
//!   keep their contract defaults on this route.
//!
//! Every section is required: a spec that omits
//! `packed`, `face_sdf` or `sphere` is refused by name
//! rather than silently synthesizing the missing
//! texture. Sizes are bounded by [`MAX_AUTHOR_DIM`]
//! (the contract's largest texture), values by their
//! channel ranges; every refusal is a typed
//! [`RenderError::Document`] naming the field.

use serde::Deserialize;

use crate::error::RenderError;
use crate::toon::{
    ToonData, ToonImage, ToonMaterialParams, ToonParams, ToonSettings, ToonTextures, RAMP_HEIGHT,
    RAMP_WIDTH,
};

/// The authoring format token.
pub const TOONTEX_FORMAT: &str = "torogao-toontex/1";
/// Authoring bound on one texture dimension: the
/// contract's largest texture is 1024 (see
/// [`crate::toon::MAX_TEXTURE_DIM`] for the upload bound).
pub const MAX_AUTHOR_DIM: u32 = 1024;

/// One ramp band: lighting terms up to `up_to` shade
/// with `tint`. Bands ascend; the last band's `up_to`
/// must be exactly 1.0 so every u has a band.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RampBand {
    pub up_to: f64,
    pub tint: [f64; 3],
}

/// One material's ramp: warm-bank bands, and the
/// cool-bank bands when they differ (absent = the warm
/// bands serve both banks).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RampSpec {
    pub warm: Vec<RampBand>,
    pub cool: Option<Vec<RampBand>>,
}

/// Per-ID parameter overrides over
/// [`ToonMaterialParams::default`]; every field is
/// optional, an absent field keeps the default.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamsSpec {
    pub sss_color: Option<[f64; 3]>,
    pub sss_width: Option<f64>,
    pub rim_color: Option<[f64; 3]>,
    pub rim_size: Option<f64>,
    pub rim_smooth: Option<f64>,
    pub spec_exponent: Option<f64>,
    pub spec_tint: Option<f64>,
    pub back_color: Option<[f64; 3]>,
    pub highlight_color: Option<[f64; 3]>,
    pub highlight_strength: Option<f64>,
}

/// One material's authoring entry.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialSpec {
    pub id: u8,
    pub ramp: Option<RampSpec>,
    pub params: Option<ParamsSpec>,
}

/// One packed-lightmap texel value, in contract
/// channels.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackedTexel {
    pub material_id: u8,
    pub ao: f64,
    pub spec: f64,
    pub metal: f64,
}

/// One constant-channel island of the packed lightmap:
/// `rect` is `[x, y, width, height]` in texels.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackedIsland {
    pub rect: [u32; 4],
    pub material_id: u8,
    pub ao: f64,
    pub spec: f64,
    pub metal: f64,
}

/// The packed lightmap section.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackedSpec {
    pub size: [u32; 2],
    pub background: PackedTexel,
    #[serde(default)]
    pub islands: Vec<PackedIsland>,
}

/// The face-SDF section: explicit rasters, one row per
/// texture row, each row exactly `size[0]` values in
/// 0..=1.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceSdfSpec {
    pub size: [u32; 2],
    pub sdf: Vec<Vec<f64>>,
    pub blush: Option<Vec<Vec<f64>>>,
    pub nose: Option<Vec<Vec<f64>>>,
    pub lip: Option<Vec<Vec<f64>>>,
}

/// The sphere-map section: a radial sheen disc over a
/// background colour, in UV space.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SphereSpec {
    pub size: [u32; 2],
    pub background: [f64; 3],
    pub center: [f64; 2],
    pub radius: f64,
    pub softness: f64,
    pub color: [f64; 3],
}

/// Finish-settings overrides over
/// [`ToonSettings::default`]; every field is optional,
/// an absent field keeps the contract default. Only
/// the finish-relevant fields are authorable on this
/// route (see the module doc for the named exclusions).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsSpec {
    pub warm_cool: Option<f64>,
    pub outline_width_m: Option<f64>,
    pub rim_strength: Option<f64>,
    pub sdf_softness: Option<f64>,
    pub shadow_tint: Option<[f64; 3]>,
    pub shadow_tint_factor: Option<f64>,
    pub exposure: Option<f64>,
    pub world_saturation: Option<f64>,
    pub world_value: Option<f64>,
    pub value_enhance: Option<f64>,
    pub blush_color: Option<[f64; 3]>,
    pub blush_strength: Option<f64>,
    pub nose_strength: Option<f64>,
    pub lip_color: Option<[f64; 3]>,
    pub lip_strength: Option<f64>,
}

/// A complete `torogao-toontex/1` authoring document.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToonTexSpec {
    pub format: String,
    pub materials: Vec<MaterialSpec>,
    pub packed: PackedSpec,
    pub face_sdf: FaceSdfSpec,
    pub sphere: SphereSpec,
    pub settings: Option<SettingsSpec>,
}

fn bad(what: &str) -> RenderError {
    RenderError::Document(format!("toontex spec: {what}"))
}

fn byte(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn check_unit(what: &str, v: f64) -> Result<(), RenderError> {
    if !(0.0..=1.0).contains(&v) {
        return Err(bad(&format!("{what} value {v} outside 0..=1")));
    }
    Ok(())
}

fn check_colour(what: &str, c: [f64; 3]) -> Result<(), RenderError> {
    for v in c {
        check_unit(what, v)?;
    }
    Ok(())
}

fn check_size(what: &str, size: [u32; 2]) -> Result<(), RenderError> {
    if size.iter().any(|&d| d == 0 || d > MAX_AUTHOR_DIM) {
        return Err(bad(&format!(
            "{what} size {}x{} outside 1..={MAX_AUTHOR_DIM}",
            size[0], size[1]
        )));
    }
    Ok(())
}

fn check_bands(what: &str, bands: &[RampBand]) -> Result<(), RenderError> {
    if bands.is_empty() {
        return Err(bad(&format!("{what}: at least one band is required")));
    }
    let mut prev = 0.0;
    for band in bands {
        if !(band.up_to > prev && band.up_to <= 1.0) {
            return Err(bad(&format!(
                "{what}: band up_to {} does not ascend within (0, 1]",
                band.up_to
            )));
        }
        check_colour(what, band.tint)?;
        prev = band.up_to;
    }
    if prev != 1.0 {
        return Err(bad(&format!(
            "{what}: last band up_to is {prev}, must be exactly 1.0 (every lighting term needs a band)"
        )));
    }
    Ok(())
}

/// The tint a band list gives lighting term `u`
/// (bands are validated ascending, ending at 1.0).
fn band_tint(bands: &[RampBand], u: f64) -> [f64; 3] {
    for band in bands {
        if u <= band.up_to {
            return band.tint;
        }
    }
    bands[bands.len() - 1].tint
}

fn check_texel(what: &str, t: &PackedTexel) -> Result<(), RenderError> {
    if t.material_id > 15 {
        return Err(bad(&format!(
            "{what}: material_id {} outside 0..=15",
            t.material_id
        )));
    }
    check_unit(&format!("{what} ao"), t.ao)?;
    check_unit(&format!("{what} spec"), t.spec)?;
    check_unit(&format!("{what} metal"), t.metal)?;
    Ok(())
}

fn texel_bytes(t: &PackedTexel) -> [u8; 4] {
    [
        byte(t.ao),
        byte(t.spec),
        byte(t.metal),
        t.material_id * 17,
    ]
}

fn check_raster(
    what: &str,
    raster: &[Vec<f64>],
    size: [u32; 2],
) -> Result<(), RenderError> {
    if raster.len() != size[1] as usize {
        return Err(bad(&format!(
            "{what}: {} rows, size declares {}",
            raster.len(),
            size[1]
        )));
    }
    for (y, row) in raster.iter().enumerate() {
        if row.len() != size[0] as usize {
            return Err(bad(&format!(
                "{what}: row {y} has {} values, size declares {}",
                row.len(),
                size[0]
            )));
        }
        for v in row {
            check_unit(&format!("{what} texel"), *v)?;
        }
    }
    Ok(())
}

/// Parse a `torogao-toontex/1` document from JSON
/// bytes. Structural refusals name the offending field
/// (serde's message); the format token is checked here.
pub fn parse_spec(bytes: &[u8]) -> Result<ToonTexSpec, RenderError> {
    let spec: ToonTexSpec = serde_json::from_slice(bytes)
        .map_err(|e| RenderError::Document(format!("toontex spec: {e}")))?;
    spec.check_format()?;
    Ok(spec)
}

/// Parse a `torogao-toontex/1` document from an already
/// parsed JSON value (the game3d scene loader's route:
/// the scene document carries the authoring spec as a
/// sub-document).
pub fn spec_from_value(value: &serde_json::Value) -> Result<ToonTexSpec, RenderError> {
    let spec: ToonTexSpec = serde_json::from_value(value.clone())
        .map_err(|e| RenderError::Document(format!("toontex spec: {e}")))?;
    spec.check_format()?;
    Ok(spec)
}

impl ToonTexSpec {
    fn check_format(&self) -> Result<(), RenderError> {
        if self.format != TOONTEX_FORMAT {
            return Err(bad(&format!(
                "format `{}` is not `{TOONTEX_FORMAT}`",
                self.format
            )));
        }
        Ok(())
    }

    /// Author the contract data (textures + settings)
    /// from this spec. Pure and deterministic: the same
    /// spec always produces byte-identical textures.
    pub fn author(&self) -> Result<ToonData, RenderError> {
        self.check_format()?;
        // Material table: unique IDs, valid ramps.
        let mut by_id: [Option<&MaterialSpec>; 16] = [None; 16];
        for m in &self.materials {
            if m.id > 15 {
                return Err(bad(&format!("material id {} outside 0..=15", m.id)));
            }
            if by_id[m.id as usize].is_some() {
                return Err(bad(&format!("material id {} authored twice", m.id)));
            }
            if let Some(ramp) = &m.ramp {
                check_bands(&format!("material {} warm ramp", m.id), &ramp.warm)?;
                if let Some(cool) = &ramp.cool {
                    check_bands(&format!("material {} cool ramp", m.id), cool)?;
                }
            }
            by_id[m.id as usize] = Some(m);
        }

        // -- Ramp (256x32; warm rows 0..15, cool 16..31).
        let mut ramp_rgba = vec![0u8; (RAMP_WIDTH * RAMP_HEIGHT * 4) as usize];
        for id in 0..16usize {
            let entry = by_id[id];
            for bank in 0..2usize {
                let bands = entry.and_then(|m| m.ramp.as_ref()).map(|r| {
                    if bank == 0 {
                        &r.warm
                    } else {
                        r.cool.as_ref().unwrap_or(&r.warm)
                    }
                });
                let row = bank * 16 + id;
                for x in 0..RAMP_WIDTH as usize {
                    let u = (x as f64 + 0.5) / f64::from(RAMP_WIDTH);
                    let tint = match bands {
                        Some(b) => band_tint(b, u),
                        None => [u, u, u],
                    };
                    let idx = (row * RAMP_WIDTH as usize + x) * 4;
                    ramp_rgba[idx] = byte(tint[0]);
                    ramp_rgba[idx + 1] = byte(tint[1]);
                    ramp_rgba[idx + 2] = byte(tint[2]);
                    ramp_rgba[idx + 3] = 255;
                }
            }
        }
        let ramp = ToonImage::new(RAMP_WIDTH, RAMP_HEIGHT, ramp_rgba)?;

        // -- Packed lightmap.
        check_size("packed", self.packed.size)?;
        check_texel("packed background", &self.packed.background)?;
        let (pw, ph) = (self.packed.size[0], self.packed.size[1]);
        let bg = texel_bytes(&self.packed.background);
        let mut packed_rgba = Vec::with_capacity((pw * ph * 4) as usize);
        for _ in 0..pw * ph {
            packed_rgba.extend_from_slice(&bg);
        }
        let mut covered = vec![false; (pw * ph) as usize];
        for (i, island) in self.packed.islands.iter().enumerate() {
            let what = format!("packed island {i}");
            check_texel(
                &what,
                &PackedTexel {
                    material_id: island.material_id,
                    ao: island.ao,
                    spec: island.spec,
                    metal: island.metal,
                },
            )?;
            let [x, y, w, h] = island.rect;
            if w == 0 || h == 0 || x + w > pw || y + h > ph {
                return Err(bad(&format!(
                    "{what}: rect {island:?} outside the {}x{} texture",
                    pw, ph
                )));
            }
            let px = texel_bytes(&PackedTexel {
                material_id: island.material_id,
                ao: island.ao,
                spec: island.spec,
                metal: island.metal,
            });
            for yy in y..y + h {
                for xx in x..x + w {
                    let cell = (yy * pw + xx) as usize;
                    if covered[cell] {
                        return Err(bad(&format!(
                            "{what}: overlaps an earlier island at texel ({xx}, {yy}); overlapping islands are refused, never blended"
                        )));
                    }
                    covered[cell] = true;
                    packed_rgba[cell * 4..cell * 4 + 4].copy_from_slice(&px);
                }
            }
        }
        let packed = ToonImage::new(pw, ph, packed_rgba)?;

        // -- Face SDF plate.
        check_size("face_sdf", self.face_sdf.size)?;
        let (fw, fh) = (self.face_sdf.size[0], self.face_sdf.size[1]);
        check_raster("face_sdf sdf", &self.face_sdf.sdf, self.face_sdf.size)?;
        for (name, raster) in [
            ("blush", &self.face_sdf.blush),
            ("nose", &self.face_sdf.nose),
            ("lip", &self.face_sdf.lip),
        ] {
            if let Some(r) = raster {
                check_raster(&format!("face_sdf {name}"), r, self.face_sdf.size)?;
            }
        }
        let channel = |raster: &Option<Vec<Vec<f64>>>, x: usize, y: usize| -> u8 {
            match raster {
                Some(r) => byte(r[y][x]),
                None => 0,
            }
        };
        let mut face_rgba = Vec::with_capacity((fw * fh * 4) as usize);
        for y in 0..fh as usize {
            for x in 0..fw as usize {
                face_rgba.push(byte(self.face_sdf.sdf[y][x]));
                face_rgba.push(channel(&self.face_sdf.blush, x, y));
                face_rgba.push(channel(&self.face_sdf.nose, x, y));
                face_rgba.push(channel(&self.face_sdf.lip, x, y));
            }
        }
        let face_sdf = ToonImage::new(fw, fh, face_rgba)?;

        // -- Sphere map: radial sheen disc.
        check_size("sphere", self.sphere.size)?;
        check_colour("sphere background", self.sphere.background)?;
        check_colour("sphere color", self.sphere.color)?;
        for (axis, v) in [("x", self.sphere.center[0]), ("y", self.sphere.center[1])] {
            check_unit(&format!("sphere center {axis}"), v)?;
        }
        if !(self.sphere.radius > 0.0 && self.sphere.radius <= 2.0) {
            return Err(bad(&format!(
                "sphere radius {} outside (0, 2]",
                self.sphere.radius
            )));
        }
        if !(self.sphere.softness > 0.0 && self.sphere.softness <= 1.0) {
            return Err(bad(&format!(
                "sphere softness {} outside (0, 1]",
                self.sphere.softness
            )));
        }
        let (sw, sh) = (self.sphere.size[0], self.sphere.size[1]);
        let mut sphere_rgba = Vec::with_capacity((sw * sh * 4) as usize);
        for y in 0..sh {
            for x in 0..sw {
                let uv = [
                    (f64::from(x) + 0.5) / f64::from(sw),
                    (f64::from(y) + 0.5) / f64::from(sh),
                ];
                let dx = uv[0] - self.sphere.center[0];
                let dy = uv[1] - self.sphere.center[1];
                let d = (dx * dx + dy * dy).sqrt() / self.sphere.radius;
                // smoothstep(1 - softness, 1, d), inverted:
                // full sheen inside, none at the rim.
                let t = ((d - (1.0 - self.sphere.softness)) / self.sphere.softness)
                    .clamp(0.0, 1.0);
                let smooth = t * t * (3.0 - 2.0 * t);
                let intensity = 1.0 - smooth;
                for c in 0..3 {
                    let v = self.sphere.background[c]
                        + (self.sphere.color[c] - self.sphere.background[c]) * intensity;
                    sphere_rgba.push(byte(v));
                }
                sphere_rgba.push(255);
            }
        }
        let sphere = ToonImage::new(sw, sh, sphere_rgba)?;

        // -- Per-ID parameter table (only when some
        // material authors params; otherwise the
        // contract's None = backend defaults).
        let params = if self.materials.iter().any(|m| m.params.is_some()) {
            let mut table = ToonParams::default();
            for m in &self.materials {
                if let Some(p) = &m.params {
                    let e = &mut table.entries[m.id as usize];
                    apply_params(e, p);
                }
            }
            Some(
                table
                    .to_image()
                    .map_err(|e| bad(&format!("params table: {e}")))?,
            )
        } else {
            None
        };

        let textures = ToonTextures {
            packed,
            ramp,
            face_sdf,
            sphere,
            params,
        };
        let mut settings = ToonSettings::default();
        if let Some(s) = &self.settings {
            apply_settings(&mut settings, s);
        }
        let data = ToonData {
            textures,
            settings,
        };
        data.validate()?;
        Ok(data)
    }
}

fn apply_settings(e: &mut ToonSettings, s: &SettingsSpec) {
    let c3 = |v: [f64; 3]| [v[0] as f32, v[1] as f32, v[2] as f32];
    if let Some(v) = s.warm_cool {
        e.warm_cool = v as f32;
    }
    if let Some(v) = s.outline_width_m {
        e.outline_width_m = v as f32;
    }
    if let Some(v) = s.rim_strength {
        e.rim_strength = v as f32;
    }
    if let Some(v) = s.sdf_softness {
        e.sdf_softness = v as f32;
    }
    if let Some(v) = s.shadow_tint {
        e.shadow_tint = c3(v);
    }
    if let Some(v) = s.shadow_tint_factor {
        e.shadow_tint_factor = v as f32;
    }
    if let Some(v) = s.exposure {
        e.exposure = v as f32;
    }
    if let Some(v) = s.world_saturation {
        e.world_saturation = v as f32;
    }
    if let Some(v) = s.world_value {
        e.world_value = v as f32;
    }
    if let Some(v) = s.value_enhance {
        e.value_enhance = v as f32;
    }
    if let Some(v) = s.blush_color {
        e.blush_color = c3(v);
    }
    if let Some(v) = s.blush_strength {
        e.blush_strength = v as f32;
    }
    if let Some(v) = s.nose_strength {
        e.nose_strength = v as f32;
    }
    if let Some(v) = s.lip_color {
        e.lip_color = c3(v);
    }
    if let Some(v) = s.lip_strength {
        e.lip_strength = v as f32;
    }
}

fn apply_params(e: &mut ToonMaterialParams, p: &ParamsSpec) {
    let c3 = |v: [f64; 3]| [v[0] as f32, v[1] as f32, v[2] as f32];
    if let Some(v) = p.sss_color {
        e.sss_color = c3(v);
    }
    if let Some(v) = p.sss_width {
        e.sss_width = v as f32;
    }
    if let Some(v) = p.rim_color {
        e.rim_color = c3(v);
    }
    if let Some(v) = p.rim_size {
        e.rim_size = v as f32;
    }
    if let Some(v) = p.rim_smooth {
        e.rim_smooth = v as f32;
    }
    if let Some(v) = p.spec_exponent {
        e.spec_exponent = v as f32;
    }
    if let Some(v) = p.spec_tint {
        e.spec_tint = v as f32;
    }
    if let Some(v) = p.back_color {
        e.back_color = c3(v);
    }
    if let Some(v) = p.highlight_color {
        e.highlight_color = c3(v);
    }
    if let Some(v) = p.highlight_strength {
        e.highlight_strength = v as f32;
    }
}

/// Author the contract data straight from JSON bytes
/// (the `toon-texgen` bin's route).
pub fn data_from_bytes(bytes: &[u8]) -> Result<ToonData, RenderError> {
    parse_spec(bytes)?.author()
}

/// Author the contract data from a JSON value (the
/// game3d scene loader's route).
pub fn data_from_value(value: &serde_json::Value) -> Result<ToonData, RenderError> {
    spec_from_value(value)?.author()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::sha256_hex;
    use crate::toon::{PARAMS_HEIGHT, PARAMS_WIDTH};

    const FIXTURE: &str = r##"{
        "format": "torogao-toontex/1",
        "materials": [
            {"id": 3,
             "ramp": {"warm": [{"up_to": 0.35, "tint": [0.45, 0.40, 0.52]},
                               {"up_to": 1.0, "tint": [1.0, 0.98, 0.95]}],
                      "cool": [{"up_to": 0.35, "tint": [0.35, 0.40, 0.60]},
                               {"up_to": 1.0, "tint": [0.90, 0.95, 1.0]}]},
             "params": {"spec_exponent": 96.0, "rim_color": [0.9, 0.95, 1.0]}},
            {"id": 7, "ramp": {"warm": [{"up_to": 1.0, "tint": [0.8, 0.8, 0.8]}]}}
        ],
        "packed": {"size": [8, 8],
                   "background": {"material_id": 3, "ao": 1.0, "spec": 0.0, "metal": 0.0},
                   "islands": [{"rect": [2, 2, 3, 2], "material_id": 7, "ao": 0.5, "spec": 0.25, "metal": 1.0}]},
        "face_sdf": {"size": [4, 4],
                     "sdf": [[0.0, 0.25, 0.75, 1.0],
                             [0.1, 0.4, 0.6, 0.9],
                             [0.2, 0.45, 0.55, 0.8],
                             [0.3, 0.5, 0.5, 0.7]],
                     "blush": [[0.0, 0.0, 0.0, 0.0],
                               [0.0, 0.5, 0.5, 0.0],
                               [0.0, 0.5, 0.5, 0.0],
                               [0.0, 0.0, 0.0, 0.0]]},
        "sphere": {"size": [16, 16], "background": [0.0, 0.0, 0.0],
                   "center": [0.5, 0.5], "radius": 0.4, "softness": 0.5,
                   "color": [1.0, 1.0, 1.0]},
        "settings": {"rim_strength": 0.25}
    }"##;

    fn fixture() -> ToonData {
        data_from_bytes(FIXTURE.as_bytes()).expect("fixture spec authors")
    }

    // -- validation half --------------------------------

    #[test]
    fn fixture_authors_contract_valid_textures() {
        let data = fixture();
        let tex = &data.textures;
        assert!(tex.validate().is_ok());
        assert_eq!((tex.ramp.width, tex.ramp.height), (RAMP_WIDTH, RAMP_HEIGHT));
        assert_eq!((tex.packed.width, tex.packed.height), (8, 8));
        let params = tex.params.as_ref().expect("params authored");
        assert_eq!((params.width, params.height), (PARAMS_WIDTH, PARAMS_HEIGHT));
    }

    #[test]
    fn settings_overrides_land_and_defaults_hold() {
        let data = fixture();
        assert_eq!(data.settings.rim_strength, 0.25);
        assert_eq!(data.settings.exposure, ToonSettings::default().exposure);
        // An out-of-range settings override is refused
        // by the contract's own validation.
        let mut v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        v["settings"]["rim_strength"] = serde_json::json!(9.0);
        assert!(data_from_value(&v).is_err());
    }

    #[test]
    fn authoring_is_byte_deterministic() {
        let a = fixture();
        let b = fixture();
        let (a, b) = (&a.textures, &b.textures);
        for (x, y) in [
            (&a.packed, &b.packed),
            (&a.ramp, &b.ramp),
            (&a.face_sdf, &b.face_sdf),
            (&a.sphere, &b.sphere),
        ] {
            assert_eq!(sha256_hex(&x.rgba), sha256_hex(&y.rgba));
        }
        assert_eq!(
            sha256_hex(&a.params.clone().unwrap().rgba),
            sha256_hex(&b.params.clone().unwrap().rgba)
        );
    }

    #[test]
    fn ramp_bands_land_where_the_shader_samples() {
        let data = fixture();
        let tex = &data.textures;
        let texel = |x: u32, row: u32| -> [u8; 4] {
            let idx = ((row * RAMP_WIDTH + x) * 4) as usize;
            tex.ramp.rgba[idx..idx + 4].try_into().unwrap()
        };
        // Material 3 warm row (3): u = 0.1 is in the first
        // band, u = 0.9 in the second.
        assert_eq!(texel(25, 3), [115, 102, 133, 255]);
        assert_eq!(texel(230, 3), [255, 250, 242, 255]);
        // Cool bank is row 3 + 16.
        assert_eq!(texel(25, 19), [89, 102, 153, 255]);
        // Material 7 authored warm only: cool row (23)
        // reuses the warm bands.
        assert_eq!(texel(100, 7), texel(100, 23));
        // Unauthored material 5: the neutral ramp, tint = u.
        let u = (100.5) / 256.0;
        assert_eq!(texel(100, 5), [byte(u), byte(u), byte(u), 255]);
    }

    #[test]
    fn packed_islands_and_ids_round_trip() {
        let data = fixture();
        let tex = &data.textures;
        // Background texel: id 3.
        assert_eq!(tex.packed.material_id_at(0, 0), 3);
        // Island texel: id 7, AO 0.5 -> 128, spec 0.25 -> 64.
        assert_eq!(tex.packed.material_id_at(3, 3), 7);
        let idx = ((3 * 8 + 3) * 4) as usize;
        assert_eq!(tex.packed.rgba[idx..idx + 3], [128, 64, 255]);
    }

    #[test]
    fn face_and_sphere_texels_match_the_spec() {
        let data = fixture();
        let tex = &data.textures;
        // SDF raster is copied verbatim (0.25 -> 64);
        // blush present, nose/lip absent = zero masks.
        let idx = (1 * 4) as usize;
        assert_eq!(tex.face_sdf.rgba[idx..idx + 4], [64, 0, 0, 0]);
        let idx = ((1 * 4 + 1) * 4) as usize;
        assert_eq!(tex.face_sdf.rgba[idx + 1], 128, "blush 0.5 -> 128");
        // Sphere centre texel is the full sheen colour;
        // the corner is background.
        let c = ((8 * 16 + 8) * 4) as usize;
        assert_eq!(tex.sphere.rgba[c..c + 3], [255, 255, 255]);
        assert_eq!(tex.sphere.rgba[0..3], [0, 0, 0]);
    }

    #[test]
    fn params_overrides_reach_the_table() {
        let data = fixture();
        let tex = &data.textures;
        let params = tex.params.as_ref().unwrap();
        // Material 3, row 2, B channel: (96 - 1) / 255 of
        // the byte range (the toon.rs decode mirror).
        let idx = ((2 * PARAMS_WIDTH + 3) * 4 + 2) as usize;
        assert_eq!(params.rgba[idx], 95);
        // Material 0 (unauthored): contract default 48 -> 47.
        let idx = ((2 * PARAMS_WIDTH) * 4 + 2) as usize;
        assert_eq!(params.rgba[idx], 47);
    }

    // -- adversarial half -------------------------------

    #[test]
    fn missing_section_is_refused_by_name() {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        for section in ["packed", "face_sdf", "sphere", "materials"] {
            let mut v = v.clone();
            v.as_object_mut().unwrap().remove(section);
            let err = data_from_value(&v).unwrap_err().to_string();
            assert!(err.contains(section), "{section}: {err}");
        }
    }

    #[test]
    fn wrong_format_token_is_refused() {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let mut v = v.clone();
        v["format"] = serde_json::json!("torogao-toontex/2");
        assert!(data_from_value(&v).is_err());
    }

    #[test]
    fn duplicate_and_out_of_range_ids_are_refused() {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let mut dup = v.clone();
        dup["materials"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"id": 3}));
        let err = data_from_value(&dup).unwrap_err().to_string();
        assert!(err.contains("authored twice"), "{err}");
        let mut big = v;
        big["materials"][0]["id"] = serde_json::json!(16);
        assert!(data_from_value(&big).is_err());
    }

    #[test]
    fn ramp_not_ending_at_one_is_refused() {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let mut v = v.clone();
        v["materials"][0]["ramp"]["warm"][1]["up_to"] = serde_json::json!(0.9);
        let err = data_from_value(&v).unwrap_err().to_string();
        assert!(err.contains("exactly 1.0"), "{err}");
    }

    #[test]
    fn overlapping_islands_are_refused() {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let mut v = v.clone();
        v["packed"]["islands"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"rect": [4, 3, 2, 2], "material_id": 3, "ao": 1.0, "spec": 0.0, "metal": 0.0}));
        let err = data_from_value(&v).unwrap_err().to_string();
        assert!(err.contains("overlaps"), "{err}");
    }

    #[test]
    fn face_raster_shape_mismatch_is_refused() {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let mut v = v.clone();
        v["face_sdf"]["sdf"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!([0.0, 0.0, 0.0, 0.0]));
        assert!(data_from_value(&v).is_err());
        let mut v2: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        v2["face_sdf"]["sdf"][0]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!(0.5));
        assert!(data_from_value(&v2).is_err());
    }

    #[test]
    fn out_of_range_values_are_refused() {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let mut a = v.clone();
        a["packed"]["background"]["ao"] = serde_json::json!(1.5);
        assert!(data_from_value(&a).is_err());
        let mut b = v.clone();
        b["sphere"]["softness"] = serde_json::json!(0.0);
        assert!(data_from_value(&b).is_err());
        let mut c = v;
        c["materials"][0]["params"]["spec_exponent"] = serde_json::json!(300.0);
        assert!(data_from_value(&c).is_err());
    }
}
