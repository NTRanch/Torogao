//! Spine presentation renderer (parity cure C7): rasterizes
//! the recovered skeletons through the landed
//! `torogao-spine-compositor` straight into the front-end's
//! framebuffer. The compositor's own PNG rasterizer paints
//! an opaque dark background (a proof-harness choice); this
//! renderer composites the same `FrameGeometry` over the
//! framebuffer instead, honouring each draw item's light
//! colour and alpha. Named reduction: draw-item clip
//! polygons are not applied (clipped attachments draw whole;
//! their triangles still bound the shape).
//!
//! Atlas texturing (2026-12-24 capability build-out): each
//! draw item's atlas region is sampled from the skeleton's
//! decoded atlas page image — region UVs are mapped to page
//! UVs by the compositor's atlas model (the Spine 4.2
//! runtime mapping), texel × light colour, trim margins
//! transparent. An item whose region or page is unavailable
//! falls back to the flat light-colour fill.
//!
//! The cache is `RefCell`-backed so presentation can run
//! while the front-end holds a read borrow of the game state.

use std::cell::RefCell;
use std::collections::HashMap;

use torogao_spine_compositor::bind::bind_skeleton;
use torogao_spine_compositor::{Atlas, Compositor, PageImage};
use torogao_spine_pose::model::SkeletonData;

use crate::spine_stage;

/// The front-end framebuffer surface the renderer draws to.
pub trait BlitTarget {
    fn read_px(&self, x: i32, y: i32) -> (u8, u8, u8);
    fn write_px(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8);
}

/// One draw request for `SpineCache::draw`.
pub struct DrawCall<'a> {
    pub skeleton: &'a str,
    pub anim: &'a str,
    pub t: f32,
    pub center_x: i32,
    pub feet_y: i32,
    pub height_px: u32,
    pub flip: bool,
}

/// A prepared frame's draw items: (vertices, indices,
/// light, region name, region UVs) per item, cloned out of
/// the compositor's frame.
type PreparedItems = Vec<(
    Vec<[f32; 2]>,
    Vec<u32>,
    [f32; 4],
    Option<String>,
    Vec<[f32; 2]>,
)>;

struct Figure {
    comp: Compositor,
    skeleton: SkeletonData,
    bounds: HashMap<String, (f32, f32, f32, f32)>,
    /// Atlas + decoded page for textured draws (shared, so
    /// preparing a frame never copies page pixels); `None`
    /// when the asset's atlas or page failed to load (flat
    /// fill).
    atlas: Option<std::rc::Rc<Atlas>>,
    page: Option<std::rc::Rc<PageImage>>,
}

pub struct SpineCache {
    figures: RefCell<HashMap<String, Figure>>,
}

impl Default for SpineCache {
    fn default() -> Self {
        SpineCache::new()
    }
}

impl SpineCache {
    pub fn new() -> SpineCache {
        SpineCache {
            figures: RefCell::new(HashMap::new()),
        }
    }

    fn with_figure<R>(&self, name: &str, f: impl FnOnce(&mut Figure) -> R) -> Option<R> {
        let mut figures = self.figures.borrow_mut();
        if !figures.contains_key(name) {
            let skel = spine_stage::load(name).ok()?;
            let comp = Compositor::new(bind_skeleton(skel.clone()));
            figures.insert(
                name.to_string(),
                Figure {
                    comp,
                    skeleton: skel,
                    bounds: HashMap::new(),
                    atlas: spine_stage::atlas(name).ok().map(std::rc::Rc::new),
                    page: spine_stage::page_image(name).ok().map(std::rc::Rc::new),
                },
            );
        }
        figures.get_mut(name).map(f)
    }

    /// Whether a skeleton carries an animation of this name
    /// (presentation fallbacks: emote poses are 0-duration
    /// animations on the standing skeletons).
    pub fn has_anim(&self, skeleton: &str, anim: &str) -> bool {
        self.with_figure(skeleton, |f| {
            f.skeleton.animations.iter().any(|a| a.name == anim)
        })
        .unwrap_or(false)
    }

    fn bounds_for(&self, fig: &mut Figure, anim_name: &str) -> Option<(f32, f32, f32, f32)> {
        if let Some(b) = fig.bounds.get(anim_name) {
            return Some(*b);
        }
        let anim = fig
            .skeleton
            .animations
            .iter()
            .find(|a| a.name == anim_name)?
            .clone();
        let skin = fig
            .skeleton
            .skins
            .first()
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let duration = anim.duration();
        let samples = if duration > 0.0 { 13 } else { 1 };
        let (mut minx, mut miny) = (f32::INFINITY, f32::INFINITY);
        let (mut maxx, mut maxy) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        for i in 0..samples {
            let t = if samples > 1 {
                duration * i as f32 / (samples - 1) as f32
            } else {
                0.0
            };
            let frame = fig.comp.frame(&anim, &skin, t);
            for it in &frame.items {
                for v in &it.vertices {
                    minx = minx.min(v[0]);
                    miny = miny.min(v[1]);
                    maxx = maxx.max(v[0]);
                    maxy = maxy.max(v[1]);
                }
            }
        }
        if !minx.is_finite() {
            return None;
        }
        let pad = 0.04 * (maxx - minx).max(maxy - miny);
        let b = (
            minx - pad,
            miny - pad,
            (maxx - minx) + 2.0 * pad,
            (maxy - miny) + 2.0 * pad,
        );
        fig.bounds.insert(anim_name.to_string(), b);
        Some(b)
    }

    /// Draw one frame of `anim` on `skeleton` at time `t`
    /// (looped over the animation's duration; 0-duration pose
    /// animations draw their single pose), scaled so the
    /// figure is `height_px` tall, horizontally centred at
    /// `center_x`, feet on `feet_y`. Returns false when the
    /// skeleton or animation is unavailable.
    pub fn draw(&self, target: &mut impl BlitTarget, call: &DrawCall) -> bool {
        let DrawCall {
            skeleton,
            anim: anim_name,
            t,
            center_x,
            feet_y,
            height_px,
            flip,
        } = *call;
        let prepared = self.with_figure(skeleton, |fig| {
            let bounds = self.bounds_for(fig, anim_name)?;
            let anim = fig
                .skeleton
                .animations
                .iter()
                .find(|a| a.name == anim_name)?
                .clone();
            let skin = fig
                .skeleton
                .skins
                .first()
                .map(|s| s.name.clone())
                .unwrap_or_default();
            let duration = anim.duration();
            let tt = if duration > 0.0 { t % duration } else { 0.0 };
            let frame = fig.comp.frame(&anim, &skin, tt);
            let items: PreparedItems = frame
                .items
                .iter()
                .map(|it| {
                    (
                        it.vertices.clone(),
                        it.indices.clone(),
                        it.light,
                        it.region.clone(),
                        it.uvs.clone(),
                    )
                })
                .collect();
            let tex = match (&fig.atlas, &fig.page) {
                (Some(atlas), Some(page)) => {
                    Some((std::rc::Rc::clone(atlas), std::rc::Rc::clone(page)))
                }
                _ => None,
            };
            Some((bounds, items, tex))
        });
        let Some(Some((bounds, items, tex))) = prepared else {
            return false;
        };
        let (bx, by, bw, bh) = bounds;
        let scale = height_px as f32 / bh;
        let cx = bx + bw / 2.0;
        for (vertices, indices, light, region_name, uvs) in &items {
            let [r, g, b, a] = light;
            if *a <= 0.0 {
                continue;
            }
            let sr = (r.clamp(0.0, 1.0) * 255.0) as u8;
            let sg = (g.clamp(0.0, 1.0) * 255.0) as u8;
            let sb = (b.clamp(0.0, 1.0) * 255.0) as u8;
            let sa = a.clamp(0.0, 1.0);
            // Resolve this item's texture, if any.
            let item_tex = tex.as_ref().and_then(|(atlas, page)| {
                let region = atlas.find_region(region_name.as_ref()?)?;
                let page_info = atlas.pages.get(region.page)?;
                Some((region.clone(), page_info.clone(), page))
            });
            for tri in indices.chunks_exact(3) {
                let pts: Vec<(f32, f32)> = tri
                    .iter()
                    .map(|&i| {
                        let v = vertices[i as usize];
                        let dx = (v[0] - cx) * scale;
                        let dx = if flip { -dx } else { dx };
                        (
                            center_x as f32 + dx,
                            // Skeleton space is y-up; the
                            // framebuffer is y-down (the
                            // compositor rasterizer's own flip).
                            feet_y as f32 - (v[1] - by) * scale,
                        )
                    })
                    .collect();
                match &item_tex {
                    Some((region, page_info, page)) => {
                        let tri_uvs = [
                            uvs[tri[0] as usize],
                            uvs[tri[1] as usize],
                            uvs[tri[2] as usize],
                        ];
                        fill_triangle_textured(
                            target, pts[0], pts[1], pts[2], tri_uvs, *light, region, page_info,
                            page,
                        );
                    }
                    None => fill_triangle(target, pts[0], pts[1], pts[2], (sr, sg, sb, sa)),
                }
            }
        }
        true
    }
}

fn fill_triangle(
    target: &mut impl BlitTarget,
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    color: (u8, u8, u8, f32),
) {
    let minx = p0.0.min(p1.0).min(p2.0).floor() as i32;
    let maxx = p0.0.max(p1.0).max(p2.0).ceil() as i32;
    let miny = p0.1.min(p1.1).min(p2.1).floor() as i32;
    let maxy = p0.1.max(p1.1).max(p2.1).ceil() as i32;
    let denom = (p1.1 - p2.1) * (p0.0 - p2.0) + (p2.0 - p1.0) * (p0.1 - p2.1);
    if denom.abs() < f32::EPSILON {
        return;
    }
    let (sr, sg, sb, sa) = color;
    for y in miny..=maxy {
        for x in minx..=maxx {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let w0 = ((p1.1 - p2.1) * (px - p2.0) + (p2.0 - p1.0) * (py - p2.1)) / denom;
            let w1 = ((p2.1 - p0.1) * (px - p2.0) + (p0.0 - p2.0) * (py - p2.1)) / denom;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let (dr, dg, db) = target.read_px(x, y);
                let ia = 1.0 - sa;
                target.write_px(
                    x,
                    y,
                    (sr as f32 * sa + dr as f32 * ia).round() as u8,
                    (sg as f32 * sa + dg as f32 * ia).round() as u8,
                    (sb as f32 * sa + db as f32 * ia).round() as u8,
                );
            }
        }
    }
}

/// Textured triangle fill: barycentric-interpolate the
/// region UVs, drop trim-margin points, map to page UVs,
/// sample the page (bilinear — the pages declare
/// `filter:Linear,Linear`), tint by the item light, and
/// alpha-over onto the target.
#[allow(clippy::too_many_arguments)]
fn fill_triangle_textured(
    target: &mut impl BlitTarget,
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    uvs: [[f32; 2]; 3],
    light: [f32; 4],
    region: &torogao_spine_compositor::AtlasRegion,
    page_info: &torogao_spine_compositor::AtlasPage,
    page: &PageImage,
) {
    let minx = p0.0.min(p1.0).min(p2.0).floor() as i32;
    let maxx = p0.0.max(p1.0).max(p2.0).ceil() as i32;
    let miny = p0.1.min(p1.1).min(p2.1).floor() as i32;
    let maxy = p0.1.max(p1.1).max(p2.1).ceil() as i32;
    let denom = (p1.1 - p2.1) * (p0.0 - p2.0) + (p2.0 - p1.0) * (p0.1 - p2.1);
    if denom.abs() < f32::EPSILON {
        return;
    }
    for y in miny..=maxy {
        for x in minx..=maxx {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let w0 = ((p1.1 - p2.1) * (px - p2.0) + (p2.0 - p1.0) * (py - p2.1)) / denom;
            let w1 = ((p2.1 - p0.1) * (px - p2.0) + (p0.0 - p2.0) * (py - p2.1)) / denom;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let region_uv = [
                w0 * uvs[0][0] + w1 * uvs[1][0] + w2 * uvs[2][0],
                w0 * uvs[0][1] + w1 * uvs[1][1] + w2 * uvs[2][1],
            ];
            if !region.packed_contains(region_uv) {
                continue;
            }
            let page_uv = region.page_uv(page_info.width, page_info.height, region_uv);
            let texel = if page_info.mag_linear {
                page.sample_bilinear(page_uv)
            } else {
                page.sample_nearest(page_uv)
            };
            let sa = (texel[3] * light[3]).clamp(0.0, 1.0);
            if sa <= 0.0 {
                continue;
            }
            let (dr, dg, db) = target.read_px(x, y);
            let ia = 1.0 - sa;
            target.write_px(
                x,
                y,
                (texel[0] * light[0].clamp(0.0, 1.0) * 255.0 * sa + dr as f32 * ia).round() as u8,
                (texel[1] * light[1].clamp(0.0, 1.0) * 255.0 * sa + dg as f32 * ia).round() as u8,
                (texel[2] * light[2].clamp(0.0, 1.0) * 255.0 * sa + db as f32 * ia).round() as u8,
            );
        }
    }
}
