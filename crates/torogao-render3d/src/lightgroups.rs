//! Light groups: named sets of the scene's energy
//! sources, per-group contribution passes rendered in
//! linear light, and the composite that rebalances the
//! passes after the render.
//!
//! The mechanism, in the estate's own terms. The toon
//! shader's final linear colour is a sum of independent
//! terms, one per energy source: the ambient wash (the
//! world colour), and per directional light a diffuse
//! term (the ramp evaluated at that light's own geometry
//! term, scaled by its energy and shadow), a specular
//! term, and — for the sun, which owns the shadow map —
//! the rim and hair-sheen terms. Every term is computed
//! from its own source's direction and energy and then
//! added; nothing multiplies two lights together, and
//! the only nonlinearity in the frame (the display
//! transform) is applied once, after the sum. So a
//! render with only source *k* switched on is exactly
//! part *k* of the full frame — the same arithmetic, not
//! an approximation.
//!
//! A group is a named set of sources. Rendering group
//! *g*'s contribution pass is an ordinary scene upload
//! whose packet has the non-member energies zeroed and
//! the output mode set to linear; selection lives here,
//! above the backend boundary, and the backend learns
//! only the output mode. Rebalancing is the identity
//! the gate proves: scaling group *g*'s pass by *w* is
//! the same image as re-rendering with *g*'s energies
//! multiplied by *w*, because every term is linear in
//! its source's energy.
//!
//! Declared scope (v1): the decomposition is specified
//! for the toon model; set pieces are excluded from
//! contribution renders (they shade through a shader
//! that predates the toon uniform extension), and the
//! outline ink is a finishing layer, not a light
//! contribution — the outline fragment discards in
//! linear mode, so passes carry shading only.
//!
//! Capture precision: the backend's colour target is
//! RGBA8, so a captured pass is the linear value
//! quantized to 1/255 steps over [0, 1]; values above
//! 1.0 clip in a pass. The host-side pass type is f32,
//! so a future float colour target changes only the
//! capture path (`LinearImage::from_rendered`).

use crate::backend::{OutputMode, PackedScene, RenderedFrame};
use crate::compare::Image;
use crate::error::RenderError;
use crate::setscene::display_transform_mirror;

/// Group 0: the ambient group. The world colour has no
/// direction and casts nothing; it is a light that is
/// everywhere, so it is its own group by definition and
/// no light can be tagged into it.
pub const AMBIENT_GROUP: u8 = 0;
/// Group 1: the default group. A light whose author
/// set no group belongs here.
pub const DEFAULT_GROUP: u8 = 1;
/// Hard bound on the group count (ids 0..MAX_GROUPS).
/// Sixteen groups cover any rig this renderer drives;
/// the bound keeps pass sets and gain tables finite.
pub const MAX_GROUPS: u8 = 16;
/// Hard bound on one group's rebalance gain. Gains are
/// energy multipliers; 8x is past any plausible
/// rebalance and catches sign/NaN accidents early.
pub const MAX_GROUP_GAIN: f32 = 8.0;

fn document(detail: String) -> RenderError {
    RenderError::Document(detail)
}

fn check_group(group: u8, what: &str) -> Result<(), RenderError> {
    if group >= MAX_GROUPS {
        return Err(document(format!(
            "light group {what} id {group} outside 0..{MAX_GROUPS}"
        )));
    }
    Ok(())
}

fn check_gain(gain: f32) -> Result<(), RenderError> {
    if !gain.is_finite() || !(0.0..=MAX_GROUP_GAIN).contains(&gain) {
        return Err(document(format!(
            "light group gain {gain} outside 0.0..={MAX_GROUP_GAIN}"
        )));
    }
    Ok(())
}

/// A linear-light image: RGBA f32, row-major, top row
/// first (the readback's order). The alpha channel is
/// coverage bookkeeping from the capture; the light
/// algebra runs on RGB, and a composite's alpha is 1.
#[derive(Debug, Clone)]
pub struct LinearImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<f32>,
}

impl LinearImage {
    /// A linear image from raw f32 samples, with the
    /// sample count checked by checked arithmetic.
    pub fn new(width: u32, height: u32, rgba: Vec<f32>) -> Result<LinearImage, RenderError> {
        let want = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| document(format!("linear image {width}x{height} size overflow")))?;
        if rgba.len() != want {
            return Err(document(format!(
                "linear image {width}x{height} needs {want} samples, got {}",
                rgba.len()
            )));
        }
        Ok(LinearImage {
            width,
            height,
            rgba,
        })
    }

    /// A solid-colour linear image (tests, synthetic
    /// ground truth).
    pub fn solid(width: u32, height: u32, px: [f32; 4]) -> Result<LinearImage, RenderError> {
        let count = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| document(format!("linear image {width}x{height} size overflow")))?;
        let mut rgba = Vec::with_capacity(count * 4);
        for _ in 0..count {
            rgba.extend_from_slice(&px);
        }
        LinearImage::new(width, height, rgba)
    }

    /// Decode a captured frame: bytes are the linear
    /// value quantized over [0, 1] (see the module's
    /// capture-precision note), so f32 = byte / 255.
    pub fn from_rendered(frame: &RenderedFrame) -> LinearImage {
        let rgba = frame.rgba.iter().map(|b| f32::from(*b) / 255.0).collect();
        LinearImage {
            width: frame.width,
            height: frame.height,
            rgba,
        }
    }

    fn check_same_shape(&self, other: &LinearImage) -> Result<(), RenderError> {
        if self.width != other.width || self.height != other.height {
            return Err(document(format!(
                "linear image shape mismatch: {}x{} vs {}x{}",
                self.width, self.height, other.width, other.height
            )));
        }
        Ok(())
    }

    /// Per-sample sum (the pass algebra's addition).
    pub fn add(&self, other: &LinearImage) -> Result<LinearImage, RenderError> {
        self.check_same_shape(other)?;
        let rgba = self
            .rgba
            .iter()
            .zip(&other.rgba)
            .map(|(a, b)| a + b)
            .collect();
        LinearImage::new(self.width, self.height, rgba)
    }

    /// The image with every RGB sample scaled by a
    /// validated gain (alpha is left as captured).
    pub fn scaled(&self, gain: f32) -> Result<LinearImage, RenderError> {
        check_gain(gain)?;
        let mut rgba = self.rgba.clone();
        for px in rgba.chunks_exact_mut(4) {
            px[0] *= gain;
            px[1] *= gain;
            px[2] *= gain;
        }
        LinearImage::new(self.width, self.height, rgba)
    }

    /// Largest absolute per-channel delta over RGB.
    pub fn max_abs_delta(&self, other: &LinearImage) -> Result<f64, RenderError> {
        self.check_same_shape(other)?;
        let mut max = 0.0_f64;
        for (a, b) in self.rgba.chunks_exact(4).zip(other.rgba.chunks_exact(4)) {
            for (x, y) in a.iter().zip(b.iter()).take(3) {
                let d = f64::from((x - y).abs());
                if d > max {
                    max = d;
                }
            }
        }
        Ok(max)
    }

    /// Mean absolute per-channel delta over RGB.
    pub fn mean_abs_delta(&self, other: &LinearImage) -> Result<f64, RenderError> {
        self.check_same_shape(other)?;
        let mut sum = 0.0_f64;
        let mut count = 0_u64;
        for (a, b) in self.rgba.chunks_exact(4).zip(other.rgba.chunks_exact(4)) {
            for (x, y) in a.iter().zip(b.iter()).take(3) {
                sum += f64::from((x - y).abs());
                count += 1;
            }
        }
        Ok(if count == 0 { 0.0 } else { sum / count as f64 })
    }

    /// Largest RGB sample (the saturation witness for
    /// the 8-bit linear capture: a value at 1.0 may be
    /// a clipped larger value).
    pub fn max_value(&self) -> f32 {
        let mut max = 0.0_f32;
        for px in self.rgba.chunks_exact(4) {
            for v in px.iter().take(3) {
                if *v > max {
                    max = *v;
                }
            }
        }
        max
    }

    /// The finished frame: the display transform (the
    /// setscene mirror of the shader's AgX + sRGB)
    /// applied per pixel, as RGBA8 bytes.
    pub fn to_display_image(&self) -> Image {
        let mut rgba = Vec::with_capacity(self.rgba.len());
        for px in self.rgba.chunks_exact(4) {
            let d = display_transform_mirror([px[0], px[1], px[2]]);
            for v in d {
                rgba.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            rgba.push(255);
        }
        Image {
            width: self.width,
            height: self.height,
            rgba,
        }
    }
}

/// One pass in a composite: its group, its rebalance
/// gain, and the captured linear image.
#[derive(Debug, Clone, Copy)]
pub struct WeightedPass<'a> {
    pub group: u8,
    pub gain: f32,
    pub pass: &'a LinearImage,
}

/// Sum the weighted passes into one linear image:
/// `Σ gain_g · P_g`. The display transform is the
/// caller's next step (`LinearImage::to_display_image`).
/// Rejects empty sets, more than MAX_GROUPS passes,
/// duplicate groups, out-of-range gains, and shape
/// mismatches — a composite is never silently partial.
pub fn composite(passes: &[WeightedPass<'_>]) -> Result<LinearImage, RenderError> {
    if passes.is_empty() {
        return Err(document(
            "light group composite needs at least one pass".into(),
        ));
    }
    if passes.len() > MAX_GROUPS as usize {
        return Err(document(format!(
            "light group composite takes at most {MAX_GROUPS} passes, got {}",
            passes.len()
        )));
    }
    let mut groups: Vec<u8> = passes.iter().map(|p| p.group).collect();
    groups.sort_unstable();
    if groups.windows(2).any(|w| w[0] == w[1]) {
        return Err(document(
            "light group composite has a duplicate group".into(),
        ));
    }
    let first = passes[0].pass;
    let mut acc = LinearImage::solid(first.width, first.height, [0.0, 0.0, 0.0, 1.0])?;
    for weighted in passes {
        check_group(weighted.group, "composite")?;
        let scaled = weighted.pass.scaled(weighted.gain)?;
        acc = acc.add(&scaled)?;
    }
    // The composite's alpha is 1: pass alpha is capture
    // bookkeeping, not a light quantity.
    for px in acc.rgba.chunks_exact_mut(4) {
        px[3] = 1.0;
    }
    Ok(acc)
}

/// One directional light in the scene packet, named
/// for census reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneLight {
    Sun,
    Fill,
}

impl SceneLight {
    /// The light's name in census reports.
    pub fn name(self) -> &'static str {
        match self {
            SceneLight::Sun => "sun",
            SceneLight::Fill => "fill",
        }
    }
}

/// The group a light is tagged with in the packet.
pub fn group_of(scene: &PackedScene, light: SceneLight) -> u8 {
    match light {
        SceneLight::Sun => scene.sun_group,
        SceneLight::Fill => scene.fill_group,
    }
}

/// One census finding: a light whose packet tag
/// disagrees with the expectation table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagMismatch {
    pub light: SceneLight,
    pub tagged: u8,
    pub expected: u8,
}

/// Compare the packet's light-group tags against an
/// expectation table authored independently of the
/// packet (a manifest, a scene description). A
/// mis-tagged light is algebraically invisible from
/// inside the renderer — any assignment renders
/// self-consistently — so the census checks the tags
/// against an outside record and reports every
/// disagreement by light name, in expectation order.
pub fn census_tags(scene: &PackedScene, expected: &[(SceneLight, u8)]) -> Vec<TagMismatch> {
    let mut mismatches = Vec::new();
    for &(light, want) in expected {
        let tagged = group_of(scene, light);
        if tagged != want {
            mismatches.push(TagMismatch {
                light,
                tagged,
                expected: want,
            });
        }
    }
    mismatches
}

fn zero_sun(scene: &mut PackedScene) {
    scene.sun[3] = 0.0;
}

fn zero_fill(scene: &mut PackedScene) {
    scene.fill[3] = 0.0;
}

fn zero_world(scene: &mut PackedScene) {
    scene.world[0] = 0.0;
    scene.world[1] = 0.0;
    scene.world[2] = 0.0;
}

fn linear_clear(scene: &mut PackedScene, rgb: [f32; 3]) {
    scene.output_mode = OutputMode::Linear;
    scene.clear_rgba = [rgb[0], rgb[1], rgb[2], 1.0];
}

/// The full scene as a linear render: every source on,
/// output linear, background the linear world colour.
/// The sum identity's right-hand side.
pub fn full_linear_scene(scene: &PackedScene) -> PackedScene {
    let mut out = scene.clone();
    let world = [out.world[0], out.world[1], out.world[2]];
    linear_clear(&mut out, world);
    out
}

/// Group `group`'s contribution-pass scene: every
/// source outside the group zeroed, output linear,
/// background black — except the ambient group, whose
/// background is the world colour (uncovered pixels
/// show the world, and the world belongs to group 0).
pub fn group_scene(scene: &PackedScene, group: u8) -> Result<PackedScene, RenderError> {
    check_group(group, "pass")?;
    check_group(scene.sun_group, "sun tag")?;
    check_group(scene.fill_group, "fill tag")?;
    let mut out = scene.clone();
    if group != AMBIENT_GROUP {
        zero_world(&mut out);
    }
    if scene.sun_group != group {
        zero_sun(&mut out);
    }
    if scene.fill_group != group {
        zero_fill(&mut out);
    }
    let clear = if group == AMBIENT_GROUP {
        [scene.world[0], scene.world[1], scene.world[2]]
    } else {
        [0.0, 0.0, 0.0]
    };
    linear_clear(&mut out, clear);
    Ok(out)
}

/// One light's solo scene: that light alone at its
/// authored energy, ambient and the other light
/// zeroed, output linear, background black. Solo
/// renders select a light by identity, not by tag —
/// the attribution identity's ground truth.
pub fn solo_scene(scene: &PackedScene, light: SceneLight) -> PackedScene {
    let mut out = scene.clone();
    zero_world(&mut out);
    match light {
        SceneLight::Sun => zero_fill(&mut out),
        SceneLight::Fill => zero_sun(&mut out),
    }
    linear_clear(&mut out, [0.0, 0.0, 0.0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::RenderedFrame;

    fn packet() -> PackedScene {
        PackedScene {
            meshes: Vec::new(),
            materials: Vec::new(),
            set_pieces: Vec::new(),
            view_proj: [0.0; 16],
            view: [0.0; 16],
            toon: None,
            albedos: Vec::new(),
            sun: [0.0, 1.0, 0.0, 2.0],
            sun_group: 1,
            fill: [1.0, 0.0, 0.0, 1.0],
            fill_group: 2,
            world: [0.1, 0.2, 0.3, 1.0],
            output_mode: OutputMode::Display,
            camera_pos: [0.0; 4],
            clear_rgba: [0.0, 0.0, 0.0, 1.0],
            joint_count: 0,
        }
    }

    // -- validation half -----------------------------------

    #[test]
    fn composite_sums_weighted_passes() {
        let a = LinearImage::solid(2, 1, [0.2, 0.0, 0.0, 1.0]).unwrap();
        let b = LinearImage::solid(2, 1, [0.1, 0.3, 0.0, 1.0]).unwrap();
        let out = composite(&[
            WeightedPass {
                group: 1,
                gain: 1.0,
                pass: &a,
            },
            WeightedPass {
                group: 2,
                gain: 0.5,
                pass: &b,
            },
        ])
        .unwrap();
        // 0.2 + 0.5*0.1 = 0.25; 0.0 + 0.5*0.3 = 0.15.
        assert!((out.rgba[0] - 0.25).abs() < 1e-6, "{}", out.rgba[0]);
        assert!((out.rgba[1] - 0.15).abs() < 1e-6, "{}", out.rgba[1]);
        assert_eq!(out.rgba[3], 1.0, "composite alpha is 1");
    }

    #[test]
    fn from_rendered_decodes_capture_bytes() {
        let frame = RenderedFrame {
            width: 1,
            height: 1,
            rgba: vec![0, 128, 255, 255],
        };
        let img = LinearImage::from_rendered(&frame);
        assert_eq!(img.rgba[0], 0.0);
        assert!((img.rgba[1] - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(img.rgba[2], 1.0);
    }

    #[test]
    fn group_scene_keeps_only_member_sources() {
        let scene = packet();
        let ambient = group_scene(&scene, AMBIENT_GROUP).unwrap();
        assert_eq!(ambient.sun[3], 0.0);
        assert_eq!(ambient.fill[3], 0.0);
        assert_eq!(ambient.world[0], 0.1, "ambient keeps the world");
        assert_eq!(ambient.clear_rgba, [0.1, 0.2, 0.3, 1.0]);
        let key = group_scene(&scene, 1).unwrap();
        assert_eq!(key.sun[3], 2.0, "member light keeps its energy");
        assert_eq!(key.fill[3], 0.0);
        assert_eq!(key.world[0], 0.0);
        assert_eq!(key.clear_rgba, [0.0, 0.0, 0.0, 1.0]);
        let fill = group_scene(&scene, 2).unwrap();
        assert_eq!(fill.sun[3], 0.0);
        assert_eq!(fill.fill[3], 1.0);
        // The source packet is never mutated.
        assert_eq!(scene.sun[3], 2.0);
        assert_eq!(scene.output_mode, OutputMode::Display);
        assert_eq!(key.output_mode, OutputMode::Linear);
    }

    #[test]
    fn solo_scene_selects_by_identity_not_tag() {
        let mut scene = packet();
        scene.fill_group = 1; // both lights tagged alike
        let solo_fill = solo_scene(&scene, SceneLight::Fill);
        assert_eq!(solo_fill.sun[3], 0.0);
        assert_eq!(solo_fill.fill[3], 1.0);
        assert_eq!(solo_fill.world[0], 0.0);
    }

    #[test]
    fn census_is_quiet_when_tags_match() {
        let scene = packet();
        let expected = [(SceneLight::Sun, 1), (SceneLight::Fill, 2)];
        assert!(census_tags(&scene, &expected).is_empty());
    }

    #[test]
    fn display_image_hits_the_mirror_neutral_point() {
        // The mirror's pinned neutral point: 0.18 grey
        // through AgX + sRGB is 0.5005 (setscene tests).
        let img = LinearImage::solid(1, 1, [0.18, 0.18, 0.18, 1.0]).unwrap();
        let out = img.to_display_image();
        for (c, v) in out.rgba.iter().take(3).enumerate() {
            assert!((i32::from(*v) - 128).abs() <= 1, "channel {c}: {v}");
        }
        assert_eq!(out.rgba[3], 255);
    }

    // -- adversarial half ----------------------------------

    #[test]
    fn composite_rejects_empty_and_duplicate_and_bad_gains() {
        let a = LinearImage::solid(1, 1, [0.0; 4]).unwrap();
        assert!(composite(&[]).is_err());
        let dup = [
            WeightedPass {
                group: 1,
                gain: 1.0,
                pass: &a,
            },
            WeightedPass {
                group: 1,
                gain: 1.0,
                pass: &a,
            },
        ];
        assert!(composite(&dup).is_err(), "duplicate group");
        for gain in [f32::NAN, f32::INFINITY, -0.5, MAX_GROUP_GAIN + 1.0] {
            let bad = [WeightedPass {
                group: 1,
                gain,
                pass: &a,
            }];
            assert!(composite(&bad).is_err(), "gain {gain}");
        }
    }

    #[test]
    fn composite_rejects_shape_mismatch_and_too_many_passes() {
        let a = LinearImage::solid(2, 1, [0.0; 4]).unwrap();
        let b = LinearImage::solid(1, 1, [0.0; 4]).unwrap();
        let mixed = [
            WeightedPass {
                group: 1,
                gain: 1.0,
                pass: &a,
            },
            WeightedPass {
                group: 2,
                gain: 1.0,
                pass: &b,
            },
        ];
        assert!(composite(&mixed).is_err());
        let many: Vec<WeightedPass<'_>> = (0..=MAX_GROUPS)
            .map(|g| WeightedPass {
                group: g,
                gain: 1.0,
                pass: &a,
            })
            .collect();
        assert!(composite(&many).is_err(), "17 passes exceed the bound");
    }

    #[test]
    fn group_scene_rejects_out_of_range_ids() {
        let scene = packet();
        assert!(group_scene(&scene, MAX_GROUPS).is_err());
        let mut bad = packet();
        bad.sun_group = 200;
        assert!(group_scene(&bad, 1).is_err(), "packet tag out of range");
    }

    #[test]
    fn census_names_the_mistagged_light() {
        let mut scene = packet();
        scene.fill_group = 1; // planted mis-tag
        let expected = [(SceneLight::Sun, 1), (SceneLight::Fill, 2)];
        let found = census_tags(&scene, &expected);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].light, SceneLight::Fill);
        assert_eq!(found[0].light.name(), "fill");
        assert_eq!(found[0].tagged, 1);
        assert_eq!(found[0].expected, 2);
    }

    #[test]
    fn linear_image_rejects_wrong_sample_count() {
        assert!(LinearImage::new(4, 4, vec![0.0; 63]).is_err());
        assert!(LinearImage::new(4, 4, vec![0.0; 65]).is_err());
        assert!(LinearImage::new(4, 4, vec![0.0; 64]).is_ok());
    }

    #[test]
    fn add_rejects_shape_mismatch() {
        let a = LinearImage::solid(2, 2, [0.0; 4]).unwrap();
        let b = LinearImage::solid(2, 1, [0.0; 4]).unwrap();
        assert!(a.add(&b).is_err());
        assert!(a.max_abs_delta(&b).is_err());
    }
}
