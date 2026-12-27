//! Measurement-grade CPU rasterization of an evaluated puppet.
//!
//! The rasterizer reproduces the reference GL route's observable
//! math: world vertices are mesh verts plus deform (the shader's
//! `offset` uniform is never set), the camera maps model units to
//! pixels as `world * scale + viewport_center`, textures sample
//! bilinear with clamp-to-border, the fragment math is the shared
//! part/composite shader (`screenOut = 1 - (1 - tex) * (1 -
//! screen * tex.a)`, times tint, times opacity on all four
//! channels), and blending uses the seven INP1 blend modes with
//! per-draw quantization to RGBA8, as an RGBA8 framebuffer does.
//!
//! Coverage is pixel-center sampling, the same class of rule the
//! estate's CPU evaluator of record uses; per-frame differences
//! against the GPU route land in the cross-route noise class
//! (D-869), not in systematic offsets.
//!
//! Masks follow the stencil semantics of the reference: the mask
//! value starts at 1 when the drawable has no Mask-mode masks and
//! at 0 otherwise; each mask source, in record order, replaces the
//! value with 1 (Mask) or 0 (DodgeMask) wherever its sampled albedo
//! alpha exceeds the drawable's threshold; content draws only
//! where the final value is 1.

use crate::error::RigError;
use crate::eval::Evaluator;
use crate::math::{Mat4, Vec2, Vec3};
use crate::model::{BlendMode, Drawable, MaskMode, NodeKind, Part};
use crate::sprite::cell_rect;
use crate::texture::Texture;

/// A rigid 2D placement of one figure in a shared scene space:
/// rotation about the figure's model origin, then translation.
/// Used to composite two evaluated puppets into one frame and to
/// measure between them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Rotation in radians (counterclockwise in model space).
    pub rotation: f32,
    /// Translation in model units.
    pub translation: Vec2,
}

impl Placement {
    /// The identity placement.
    pub fn identity() -> Placement {
        Placement {
            rotation: 0.0,
            translation: Vec2::ZERO,
        }
    }

    /// The placement as a matrix (applied to model-space points).
    pub fn matrix(self) -> Mat4 {
        Mat4::from_translation(Vec3::new(self.translation.x, self.translation.y, 0.0))
            .mul_mat(Mat4::from_euler_xyz(Vec3::new(0.0, 0.0, self.rotation)))
    }

    /// Apply the placement to a model-space point.
    pub fn apply(self, point: Vec2) -> Vec2 {
        self.matrix().transform_point2(point)
    }
}

/// An RGBA8 canvas, rows top-down, transparent at birth.
#[derive(Debug, Clone, PartialEq)]
pub struct Canvas {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// RGBA bytes, row-major from the top row.
    pub pixels: Vec<u8>,
}

impl Canvas {
    /// A transparent canvas.
    pub fn new(width: usize, height: usize) -> Canvas {
        Canvas {
            width,
            height,
            pixels: vec![0; width * height * 4],
        }
    }

    /// Count of pixels with alpha > 0 (the estate's frame census
    /// metric).
    pub fn nontransparent_count(&self) -> usize {
        self.pixels.chunks_exact(4).filter(|px| px[3] > 0).count()
    }

    /// One pixel as raw RGBA8 bytes (the verifier's read-back
    /// surface for drawn-cell checks).
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let base = (y * self.width + x) * 4;
        [
            self.pixels[base],
            self.pixels[base + 1],
            self.pixels[base + 2],
            self.pixels[base + 3],
        ]
    }

    /// One pixel as normalized floats.
    fn pixel_f32(&self, index: usize) -> [f32; 4] {
        let base = index * 4;
        [
            self.pixels[base] as f32 / 255.0,
            self.pixels[base + 1] as f32 / 255.0,
            self.pixels[base + 2] as f32 / 255.0,
            self.pixels[base + 3] as f32 / 255.0,
        ]
    }

    /// Store normalized floats with round-to-nearest quantization,
    /// as an RGBA8 framebuffer does.
    fn set_pixel_f32(&mut self, index: usize, value: [f32; 4]) {
        let base = index * 4;
        for c in 0..4 {
            let quantized = (value[c].clamp(0.0, 1.0) * 255.0).round();
            self.pixels[base + c] = quantized as u8;
        }
    }
}

/// Render the evaluator's current frame onto a fresh canvas.
/// `scale` is model-units-to-pixels (the corpus contracts use 0.15
/// for 600x800 spikes and 1.0 for the staged scene); the model
/// origin projects to the canvas center.
pub fn render_frame(evaluator: &Evaluator, width: usize, height: usize, scale: f32) -> Canvas {
    let mut canvas = Canvas::new(width, height);
    render_onto(evaluator, &mut canvas, scale, Placement::identity());
    canvas
}

/// Render the evaluator's current frame onto an existing canvas
/// under a scene placement (for multi-figure composites).
pub fn render_onto(evaluator: &Evaluator, canvas: &mut Canvas, scale: f32, placement: Placement) {
    let mut rasterizer = Rasterizer {
        evaluator,
        width: canvas.width,
        height: canvas.height,
        scale,
        placement: placement.matrix(),
        atlases: None,
    };
    let root: Vec<usize> = evaluator.draw_root().to_vec();
    for node in root {
        rasterizer.draw_drawable(canvas, node);
    }
}

/// Atlas textures registered for sprite bindings, keyed by the
/// atlas path string declared in the binding
/// (`ai.qompass.torogao.sprites`). Registration is the draw-path
/// counterpart of the evaluator's cell selection: a bound part
/// whose atlas is registered samples the frame's selected cell
/// of that atlas instead of its own embedded albedo; a bound
/// part whose atlas is not registered, and every unbound part,
/// draws exactly as `render_frame` draws it. Registration order
/// never affects output (lookup is by name only), and
/// re-registering a name replaces the previous texture, so the
/// rendered frame stays a pure function of (document, frame,
/// parameters, registered atlases).
#[derive(Debug, Default, Clone)]
pub struct SpriteAtlases {
    entries: Vec<(String, Texture)>,
}

impl SpriteAtlases {
    /// An empty registry.
    pub fn new() -> SpriteAtlases {
        SpriteAtlases {
            entries: Vec::new(),
        }
    }

    /// Register (or replace) the texture for one atlas path.
    pub fn register(&mut self, atlas: impl Into<String>, texture: Texture) -> &mut Self {
        let atlas = atlas.into();
        if let Some(slot) = self.entries.iter_mut().find(|(name, _)| *name == atlas) {
            slot.1 = texture;
        } else {
            self.entries.push((atlas, texture));
        }
        self
    }

    /// The texture registered for one atlas path, if any.
    pub fn get(&self, atlas: &str) -> Option<&Texture> {
        self.entries
            .iter()
            .find(|(name, _)| name == atlas)
            .map(|(_, texture)| texture)
    }

    /// Registered atlas count.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Render the evaluator's current frame onto a fresh canvas,
/// sampling sprite cells from the registered atlases.
///
/// # Errors
/// Returns `TRG-SPR-001` (from `crate::sprite::cell_rect`) when
/// a registered atlas's pixel size does not divide into its
/// binding's grid — the draw refuses rather than sampling a
/// torn cell. Bindings whose atlas is not registered are not
/// errors: their parts draw from their embedded textures.
pub fn render_frame_with_sprites(
    evaluator: &Evaluator,
    width: usize,
    height: usize,
    scale: f32,
    atlases: &SpriteAtlases,
) -> Result<Canvas, RigError> {
    let mut canvas = Canvas::new(width, height);
    render_onto_with_sprites(
        evaluator,
        &mut canvas,
        scale,
        Placement::identity(),
        atlases,
    )?;
    Ok(canvas)
}

/// `render_onto` with sprite atlas sampling; see
/// `render_frame_with_sprites` for the contract and errors.
pub fn render_onto_with_sprites(
    evaluator: &Evaluator,
    canvas: &mut Canvas,
    scale: f32,
    placement: Placement,
    atlases: &SpriteAtlases,
) -> Result<(), RigError> {
    validate_sprite_atlases(evaluator, atlases)?;
    let mut rasterizer = Rasterizer {
        evaluator,
        width: canvas.width,
        height: canvas.height,
        scale,
        placement: placement.matrix(),
        atlases: Some(atlases),
    };
    let root: Vec<usize> = evaluator.draw_root().to_vec();
    for node in root {
        rasterizer.draw_drawable(canvas, node);
    }
    Ok(())
}

/// Refuse a registered atlas whose grid does not divide it,
/// before any pixel is drawn, so a torn cell is never sampled.
fn validate_sprite_atlases(evaluator: &Evaluator, atlases: &SpriteAtlases) -> Result<(), RigError> {
    let model = evaluator.model();
    for (binding, selection) in model.sprites.iter().zip(evaluator.sprite_selections()) {
        if let Some(texture) = atlases.get(&binding.atlas) {
            cell_rect(
                binding.columns,
                binding.cells,
                selection.cell,
                texture.width,
                texture.height,
            )?;
        }
    }
    Ok(())
}

/// Stateful renderer bound to one evaluation.
struct Rasterizer<'a> {
    evaluator: &'a Evaluator,
    width: usize,
    height: usize,
    scale: f32,
    placement: Mat4,
    atlases: Option<&'a SpriteAtlases>,
}

impl Rasterizer<'_> {
    /// Model units to screen pixels, through the scene placement.
    fn to_screen(&self, world: Vec2) -> Vec2 {
        let placed = self.placement.transform_point2(world);
        Vec2::new(
            placed.x * self.scale + self.width as f32 * 0.5,
            placed.y * self.scale + self.height as f32 * 0.5,
        )
    }

    /// Draw one drawable (part or composite) onto the canvas.
    fn draw_drawable(&mut self, canvas: &mut Canvas, node: usize) {
        let model = self.evaluator.model();
        let Some(drawable) = model.nodes[node].drawable().cloned() else {
            return;
        };
        let coverage = if drawable.masks.is_empty() {
            None
        } else {
            Some(self.compute_coverage(&drawable))
        };
        match &model.nodes[node].kind {
            NodeKind::Part(part) => {
                let sampler = self.sampler_for(node, part);
                self.draw_part(canvas, node, &drawable, sampler, coverage.as_deref());
            }
            NodeKind::Composite(_) => {
                let mut offscreen = Canvas::new(self.width, self.height);
                let children: Vec<usize> = self
                    .evaluator
                    .draw_children()
                    .iter()
                    .find(|(comp, _)| *comp == node)
                    .map(|(_, list)| list.clone())
                    .unwrap_or_default();
                for child in children {
                    self.draw_drawable(&mut offscreen, child);
                }
                self.finish_composite(canvas, &offscreen, &drawable, coverage.as_deref());
            }
            _ => {}
        }
    }

    /// The sampler for one part: when the part's node carries a
    /// sprite binding whose atlas is registered, the atlas
    /// texture remapped into the frame's selected cell;
    /// otherwise the part's embedded albedo slot, unremapped.
    /// Grid validity was established by
    /// `validate_sprite_atlases` before drawing; a rect that
    /// still fails resolution falls back to the embedded slot
    /// rather than panicking mid-frame.
    fn sampler_for<'s>(&'s self, node: usize, part: &Part) -> TextureSampler<'s> {
        let model = self.evaluator.model();
        if let Some(atlases) = self.atlases {
            for (binding, selection) in model.sprites.iter().zip(self.evaluator.sprite_selections())
            {
                if binding.node != node {
                    continue;
                }
                if let Some(texture) = atlases.get(&binding.atlas) {
                    if let Ok(rect) = cell_rect(
                        binding.columns,
                        binding.cells,
                        selection.cell,
                        texture.width,
                        texture.height,
                    ) {
                        return TextureSampler {
                            texture: Some(texture),
                            cell: Some(rect),
                        };
                    }
                }
            }
        }
        TextureSampler {
            texture: part.texture_slots[0].map(|index| &model.textures[index]),
            cell: None,
        }
    }

    /// Rasterize one part's triangles with its fragment parameters.
    fn draw_part(
        &self,
        canvas: &mut Canvas,
        node: usize,
        drawable: &Drawable,
        sampler: TextureSampler<'_>,
        coverage: Option<&[bool]>,
    ) {
        let model = self.evaluator.model();
        let NodeKind::Part(part) = &model.nodes[node].kind else {
            return;
        };
        let world = self.evaluator.world_vertices(node);
        let screen: Vec<Vec2> = world.iter().map(|&w| self.to_screen(w)).collect();
        let opacity = self.evaluator.working_opacity(node);
        let frag = FragParams {
            tint: drawable.tint,
            screen_tint: drawable.screen_tint,
            opacity,
            blend: drawable.blend_mode,
        };
        for tri in part.mesh.indices.chunks_exact(3) {
            let verts = [
                screen[tri[0] as usize],
                screen[tri[1] as usize],
                screen[tri[2] as usize],
            ];
            let uvs = [
                part.mesh.uvs[tri[0] as usize],
                part.mesh.uvs[tri[1] as usize],
                part.mesh.uvs[tri[2] as usize],
            ];
            self.rasterize(canvas, verts, uvs, &sampler, &frag, coverage);
        }
    }

    /// Draw a finished composite offscreen onto the canvas through
    /// the composite's fragment parameters. The reference route
    /// clamps a composite's tint, screen tint, and opacity to
    /// [0, 1] for this pass.
    fn finish_composite(
        &self,
        canvas: &mut Canvas,
        offscreen: &Canvas,
        drawable: &Drawable,
        coverage: Option<&[bool]>,
    ) {
        let clamp3 = |v: [f32; 3]| v.map(|c| c.clamp(0.0, 1.0));
        let frag = FragParams {
            tint: clamp3(drawable.tint),
            screen_tint: clamp3(drawable.screen_tint),
            opacity: drawable.opacity.clamp(0.0, 1.0),
            blend: drawable.blend_mode,
        };
        for index in 0..(self.width * self.height) {
            if let Some(cov) = coverage {
                if !cov[index] {
                    continue;
                }
            }
            let tex = offscreen.pixel_f32(index);
            if tex[3] == 0.0 && frag.blend == BlendMode::Normal {
                continue; // fully transparent source cannot change the pixel
            }
            let src = fragment(tex, &frag);
            blend_into(canvas, index, src, frag.blend);
        }
    }

    /// The stencil-equivalent coverage buffer for a masked
    /// drawable: per-pixel mask values after every source applied
    /// in record order.
    fn compute_coverage(&self, drawable: &Drawable) -> Vec<bool> {
        let starts_lit = !drawable.masks.iter().any(|m| m.mode == MaskMode::Mask);
        let mut value = vec![starts_lit; self.width * self.height];
        let threshold = drawable.mask_threshold.clamp(0.0, 1.0);
        for mask in &drawable.masks {
            if !self.evaluator.node_visible(mask.source) {
                // A hidden mask source stamps no coverage: an
                // unselected swap variant (or a driver-masked
                // part) must not leak into the frame through a
                // mask it sources.
                continue;
            }
            let model = self.evaluator.model();
            let NodeKind::Part(source_part) = &model.nodes[mask.source].kind else {
                // A composite mask source panics in the reference GL
                // route; the corpus contains none. It contributes no
                // coverage here either.
                continue;
            };
            let sampler = self.sampler_for(mask.source, source_part);
            let world = self.evaluator.world_vertices(mask.source);
            let screen: Vec<Vec2> = world.iter().map(|&w| self.to_screen(w)).collect();
            let set_to = mask.mode == MaskMode::Mask;
            for tri in source_part.mesh.indices.chunks_exact(3) {
                let verts = [
                    screen[tri[0] as usize],
                    screen[tri[1] as usize],
                    screen[tri[2] as usize],
                ];
                let uvs = [
                    source_part.mesh.uvs[tri[0] as usize],
                    source_part.mesh.uvs[tri[1] as usize],
                    source_part.mesh.uvs[tri[2] as usize],
                ];
                self.cover_triangle(&mut value, verts, uvs, &sampler, threshold, set_to);
            }
        }
        value
    }

    /// Mark one mask-source triangle into the coverage buffer.
    #[allow(clippy::too_many_arguments)]
    fn cover_triangle(
        &self,
        value: &mut [bool],
        verts: [Vec2; 3],
        uvs: [Vec2; 3],
        sampler: &TextureSampler<'_>,
        threshold: f32,
        set_to: bool,
    ) {
        self.for_each_pixel(verts, |index, _px, _py, bary| {
            let uv = interpolate(uvs, bary);
            if sampler.sample(uv.x, uv.y)[3] > threshold {
                value[index] = set_to;
            }
        });
    }

    /// Rasterize one textured triangle.
    fn rasterize(
        &self,
        canvas: &mut Canvas,
        verts: [Vec2; 3],
        uvs: [Vec2; 3],
        sampler: &TextureSampler<'_>,
        frag: &FragParams,
        coverage: Option<&[bool]>,
    ) {
        // Collect first: the closure borrows the canvas immutably
        // for dst reads and we write after. Per-pixel read-modify-
        // write happens in `blend_into`, so iterate directly with a
        // split: gather covered pixels, then apply.
        let mut hits: Vec<(usize, [f32; 4])> = Vec::new();
        self.for_each_pixel(verts, |index, _px, _py, bary| {
            if let Some(cov) = coverage {
                if !cov[index] {
                    return;
                }
            }
            let uv = interpolate(uvs, bary);
            let tex = sampler.sample(uv.x, uv.y);
            hits.push((index, fragment(tex, frag)));
        });
        for (index, src) in hits {
            blend_into(canvas, index, src, frag.blend);
        }
    }

    /// Visit every pixel whose center lies inside the triangle,
    /// with its barycentric weights.
    fn for_each_pixel(
        &self,
        verts: [Vec2; 3],
        mut visit: impl FnMut(usize, usize, usize, [f32; 3]),
    ) {
        let [a, b, c] = verts;
        let area = edge(a, b, c);
        if area == 0.0 {
            return;
        }
        let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
        let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
        let max_x = (a.x.max(b.x).max(c.x).ceil() as usize).min(self.width);
        let max_y = (a.y.max(b.y).max(c.y).ceil() as usize).min(self.height);
        for py in min_y..max_y {
            for px in min_x..max_x {
                let p = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
                let w0 = edge(b, c, p) / area;
                let w1 = edge(c, a, p) / area;
                let w2 = edge(a, b, p) / area;
                if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                    visit(py * self.width + px, px, py, [w0, w1, w2]);
                }
            }
        }
    }
}

/// 2D edge function (z of the cross product of (b - a) and (p - a)).
fn edge(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

/// Barycentric interpolation of per-vertex UVs.
fn interpolate(uvs: [Vec2; 3], bary: [f32; 3]) -> Vec2 {
    Vec2::new(
        uvs[0].x * bary[0] + uvs[1].x * bary[1] + uvs[2].x * bary[2],
        uvs[0].y * bary[0] + uvs[1].y * bary[1] + uvs[2].y * bary[2],
    )
}

/// Texture lookup for one part; a missing albedo slot samples the
/// transparent void, matching the reference route's empty texture.
/// With a sprite cell rect, the part's UVs are first remapped
/// into the selected cell of the atlas texture.
struct TextureSampler<'a> {
    texture: Option<&'a Texture>,
    cell: Option<crate::sprite::CellRect>,
}

impl TextureSampler<'_> {
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        match self.texture {
            Some(texture) => match self.cell {
                Some(rect) => texture.sample(
                    (rect.x as f32 + u * rect.width as f32) / texture.width as f32,
                    (rect.y as f32 + v * rect.height as f32) / texture.height as f32,
                ),
                None => texture.sample(u, v),
            },
            None => [0.0, 0.0, 0.0, 0.0],
        }
    }
}

/// Fragment parameters for one drawable.
struct FragParams {
    tint: [f32; 3],
    screen_tint: [f32; 3],
    opacity: f32,
    blend: BlendMode,
}

/// The shared part/composite fragment math.
fn fragment(tex: [f32; 4], frag: &FragParams) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    for c in 0..3 {
        let screen_out = 1.0 - (1.0 - tex[c]) * (1.0 - frag.screen_tint[c] * tex[3]);
        out[c] = screen_out * frag.tint[c] * frag.opacity;
    }
    out[3] = tex[3] * frag.opacity;
    out
}

/// Blend a fragment into a canvas pixel per the drawable's mode.
fn blend_into(canvas: &mut Canvas, index: usize, src: [f32; 4], mode: BlendMode) {
    let dst = canvas.pixel_f32(index);
    let sa = src[3];
    let da = dst[3];
    let mut out = [0.0f32; 4];
    for c in 0..4 {
        let (src_factor, dst_factor, subtract) = match mode {
            BlendMode::Normal => (1.0, 1.0 - sa, false),
            BlendMode::Multiply => (dst[c], 1.0 - sa, false),
            BlendMode::ColorDodge => (dst[c], 1.0, false),
            BlendMode::LinearDodge => (1.0, 1.0, false),
            BlendMode::Screen => (1.0, 1.0 - src[c], false),
            BlendMode::ClipToLower => (da, 1.0 - sa, false),
            BlendMode::SliceFromLower => (1.0 - da, 1.0 - sa, true),
        };
        out[c] = if subtract {
            src[c] * src_factor - dst[c] * dst_factor
        } else {
            src[c] * src_factor + dst[c] * dst_factor
        };
    }
    canvas.set_pixel_f32(index, out);
}

// ---------------------------------------------------------------------------
// 2D light volumes (B10, corpus subset from the Yusha Light2D census:
// 906 instances — Point 759, Global 64, Freeform 47, Parametric 36,
// Sprite 0). Point and spot (cone) lights are scene data over the
// rasterised frame; global lights are the scene's ambient floor.
// Named residuals: freeform/parametric shape lights, sprite-cookie
// lights, and shadow casting (m_ShadowIntensity / shadow volumes).
//
// Accumulation is multiplicative with an ambient floor: per pixel and
// channel, factor = ambient + sum over lights of
// colour * intensity * attenuation, then rgb *= factor, quantized
// once through the canvas's RGBA8 store. Alpha is untouched.
// Iteration is pixels row-major, lights in slice order — the same
// fixed-order f32 discipline the rasterizer uses — so twin renders
// are byte-identical. An empty light list with ambient [1,1,1] is an
// exact no-op, so the unlit route is byte-identical to before.

/// The falloff shape between a light's inner and outer radius (and,
/// for spots, between its inner and outer angle). `Power` carries
/// the Yusha `m_FalloffIntensity` exponent (census range 0.25–1.0,
/// modal 0.5): attenuation = (1 - t)^exponent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FalloffCurve {
    /// attenuation = 1 - t.
    Linear,
    /// Smoothstep of (1 - t).
    Smooth,
    /// attenuation = (1 - t)^exponent.
    Power(f32),
}

impl FalloffCurve {
    /// Evaluate at t in [0, 1] (0 = inner edge, 1 = outer edge).
    fn eval(self, t: f32) -> f32 {
        let base = (1.0 - t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        match self {
            FalloffCurve::Linear => base,
            FalloffCurve::Smooth => base * base * (3.0 - 2.0 * base),
            FalloffCurve::Power(e) => base.powf(e.max(0.0)),
        }
    }
}

/// One 2D light volume, in model units (the space drawables are
/// authored in; the scene placement and render scale apply to lights
/// exactly as they apply to vertices).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light2d {
    /// Centre, in model units.
    pub position: Vec2,
    /// Radius of full intensity, model units (Yusha
    /// `m_PointLightInnerRadius`).
    pub inner_radius: f32,
    /// Radius where light reaches zero (Yusha
    /// `m_PointLightOuterRadius`).
    pub outer_radius: f32,
    /// RGB tint, channels nominally in [0, 1] (Yusha `m_Color`).
    pub color: [f32; 3],
    /// Scalar multiplier (Yusha `m_Intensity`, census 0–7.5).
    pub intensity: f32,
    /// Radial (and angular) falloff shape.
    pub falloff: FalloffCurve,
    /// Spot cone, or `None` for an omnidirectional point light.
    pub spot: Option<SpotCone>,
    /// Layer mask: the light affects only pixels whose layer bits
    /// intersect this mask. `u32::MAX` (the census's common case of
    /// broad targeting) affects every pixel when no layer buffer is
    /// supplied. Mirrors Yusha `m_ApplyToSortingLayers` as a bitmask
    /// over layer indices 0–31.
    pub layers: u32,
}

/// A spot cone: direction plus inner/outer half-angles in degrees
/// (Yusha `m_PointLightInnerAngle` / `m_PointLightOuterAngle`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotCone {
    /// Facing direction in model space (normalized at use).
    pub direction: Vec2,
    /// Half-angle of full intensity, degrees.
    pub inner_angle_deg: f32,
    /// Half-angle where light reaches zero, degrees.
    pub outer_angle_deg: f32,
}

/// A 2D light scene: an ambient floor plus light volumes in
/// declaration order. The ambient floor is where Yusha's Global
/// lights land (census: 64 instances, ~2 per scene, the ambient
/// pattern) — a global light is an ambient colour × intensity, not
/// a volume.
#[derive(Debug, Clone, PartialEq)]
pub struct LightScene {
    /// Per-channel ambient floor, multiplied into every pixel
    /// before any light adds. [1,1,1] = unlit.
    pub ambient: [f32; 3],
    /// Point/spot volumes, accumulated in slice order.
    pub lights: Vec<Light2d>,
}

impl Default for LightScene {
    /// The unlit scene: ambient [1,1,1], no lights. Applying it is
    /// byte-identical to not applying it.
    fn default() -> Self {
        LightScene {
            ambient: [1.0, 1.0, 1.0],
            lights: Vec::new(),
        }
    }
}

/// Render the evaluator's current frame, then apply a light scene.
pub fn render_frame_lit(
    evaluator: &Evaluator,
    width: usize,
    height: usize,
    scale: f32,
    scene: &LightScene,
) -> Canvas {
    let mut canvas = render_frame(evaluator, width, height, scale);
    apply_light_scene(&mut canvas, scene, scale, Placement::identity(), None);
    canvas
}

/// Apply a light scene to a finished canvas. `scale` and `placement`
/// are the values the canvas was rendered with, so light positions
/// (model units) land where the corresponding geometry landed.
/// `layer_bits`, when supplied, is one layer-bit word per pixel
/// (row-major, canvas order); a light then affects only pixels whose
/// bits intersect its `layers` mask. When `None`, every light with a
/// nonzero mask affects every pixel.
pub fn apply_light_scene(
    canvas: &mut Canvas,
    scene: &LightScene,
    scale: f32,
    placement: Placement,
    layer_bits: Option<&[u32]>,
) {
    if scene.lights.is_empty() && scene.ambient == [1.0, 1.0, 1.0] {
        return; // unlit control: byte-identical by construction
    }
    if let Some(bits) = layer_bits {
        assert_eq!(
            bits.len(),
            canvas.width * canvas.height,
            "layer buffer size"
        );
    }
    // Place each light once: position through the placement matrix,
    // spot direction rotated by the placement's rotation.
    let placed: Vec<(Vec2, Option<Vec2>)> = scene
        .lights
        .iter()
        .map(|light| {
            let pos = placement.apply(light.position);
            let dir = light.spot.map(|spot| {
                let (s, c) = placement.rotation.sin_cos();
                Vec2::new(
                    spot.direction.x * c - spot.direction.y * s,
                    spot.direction.x * s + spot.direction.y * c,
                )
            });
            (pos, dir)
        })
        .collect();
    let center = Vec2::new(canvas.width as f32 * 0.5, canvas.height as f32 * 0.5);
    for py in 0..canvas.height {
        for px in 0..canvas.width {
            let index = py * canvas.width + px;
            // Pixel centre, back through scale+centre into placed
            // model space (the inverse of Rasterizer::to_screen).
            let model = Vec2::new(
                (px as f32 + 0.5 - center.x) / scale,
                (py as f32 + 0.5 - center.y) / scale,
            );
            let pixel_layers = layer_bits.map(|bits| bits[index]).unwrap_or(u32::MAX);
            let mut factor = scene.ambient;
            for (light, (pos, dir)) in scene.lights.iter().zip(placed.iter()) {
                if light.layers == 0 || light.layers & pixel_layers == 0 {
                    continue;
                }
                let atten = light_attenuation(light, *dir, model - *pos);
                if atten == 0.0 {
                    continue;
                }
                for c in 0..3 {
                    factor[c] += light.color[c] * light.intensity * atten;
                }
            }
            if factor == [1.0, 1.0, 1.0] {
                continue;
            }
            let mut value = canvas.pixel_f32(index);
            for c in 0..3 {
                value[c] *= factor[c];
            }
            canvas.set_pixel_f32(index, value);
        }
    }
}

/// Radial (and, for spots, angular) attenuation of one light at a
/// placed-model-space offset from its centre, in [0, 1].
fn light_attenuation(light: &Light2d, dir: Option<Vec2>, offset: Vec2) -> f32 {
    let dist = offset.length();
    let outer = light.outer_radius.max(light.inner_radius).max(0.0);
    if dist > outer || outer == 0.0 {
        return 0.0;
    }
    let span = (outer - light.inner_radius.max(0.0)).max(f32::EPSILON);
    let mut atten = light
        .falloff
        .eval((dist - light.inner_radius.max(0.0)) / span);
    if let (Some(spot), Some(dir)) = (light.spot, dir) {
        if dist == 0.0 {
            return atten; // at the apex every direction is inside the cone
        }
        let dir_len = dir.length();
        let spot_len = spot.direction.length();
        if dir_len == 0.0 || spot_len == 0.0 {
            return 0.0;
        }
        // cos of the angle between the offset and the cone axis.
        let cos_ang = (offset.x * dir.x + offset.y * dir.y) / (dist * dir_len);
        let inner = spot
            .inner_angle_deg
            .min(spot.outer_angle_deg)
            .to_radians()
            .cos();
        let outer_c = spot.outer_angle_deg.to_radians().cos();
        if cos_ang <= outer_c {
            return 0.0;
        }
        let t = if (inner - outer_c).abs() <= f32::EPSILON {
            0.0
        } else {
            (inner - cos_ang) / (inner - outer_c)
        };
        atten *= light.falloff.eval(t.clamp(0.0, 1.0));
    }
    atten.clamp(0.0, 1.0)
}
