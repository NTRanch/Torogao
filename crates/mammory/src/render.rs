//! The lab renderer, adapted into mammory from the OpenOPPAI
//! lab mechanism (MIT; see `THIRD_PARTY_NOTICES.md`): a pure
//! `tiny-skia` software renderer for the 2D physics lab.
//!
//! Renders the canonical `1200 x 750` stage (perspective floor
//! grid, baked caustic light texture, volume-preserving
//! translucent domes deformed by the bulge kernel, geodesic
//! mesh wireframe, preview outlines, force arrows, and an
//! optional hand skeleton overlay) into straight RGBA8 pixels.
//!
//! Feature-gated behind `render` so the core crate carries no
//! rasterizer dependency.
use std::f32::consts::PI;
use std::sync::OnceLock;

use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint,
    Path, PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Rect, SpreadMode, Stroke,
    Transform,
};

use crate::SwayError;
use crate::gesture::TrackedHand;
use crate::physics::{
    DOME_OFFSET_X, DomeBody, FLOOR_Y, HemisphereMesh, LabPhysics, STAGE_HEIGHT, STAGE_WIDTH,
};

const CAUSTIC_W: u32 = 640;
const CAUSTIC_H: u32 = 320;
const MAX_RENDER_DIM: u32 = 4096;

/// Cached static rendering assets shared across all renderer instances.
struct SharedAssets {
    caustic: Pixmap,
    mesh: HemisphereMesh,
}

fn shared_assets() -> &'static SharedAssets {
    static ASSETS: OnceLock<SharedAssets> = OnceLock::new();
    ASSETS.get_or_init(|| SharedAssets {
        caustic: bake_caustic_texture(),
        mesh: HemisphereMesh::generate(),
    })
}

/// Pre-bakes the 640x320 refracted caustic highlight texture once, matching `physics.js`.
fn bake_caustic_texture() -> Pixmap {
    let mut pixmap = Pixmap::new(CAUSTIC_W, CAUSTIC_H).expect("640x320 caustic texture allocation");
    let data = pixmap.data_mut();
    for y in 0..CAUSTIC_H {
        let v = (y as f64) / (CAUSTIC_H as f64);
        for x in 0..CAUSTIC_W {
            let u = (x as f64) / (CAUSTIC_W as f64);
            let a = u * 36.0 + (v * 12.0 + u * 5.0).sin() + 0.5 * (v * 22.0 - u * 6.0).cos();
            let b = v * 21.0 + (u * 10.0 - v * 5.0).cos() + 0.5 * (u * 24.0 + v * 7.0).sin();
            let wave = (a + b).sin() + (b - a * 0.6).cos() + 0.55 * (a * 1.5 - b * 0.4).sin();
            let shine = (-18.0 * wave * wave).exp() + 0.48 * (-2.0 * wave * wave).exp();
            let fade = (1.0 - (2.0 * u - 1.0).powi(2) - (2.0 * v - 1.0).powi(2)).max(0.0);

            let r = 255.0_f64;
            let g = 255.0_f64;
            let bl = (185.0 + 60.0 * shine).clamp(0.0, 255.0);
            let alpha = (170.0 * shine * fade).clamp(0.0, 255.0);
            let a_norm = alpha / 255.0;

            let idx = ((y * CAUSTIC_W + x) as usize) * 4;
            data[idx] = (r * a_norm).round() as u8;
            data[idx + 1] = (g * a_norm).round() as u8;
            data[idx + 2] = (bl * a_norm).round() as u8;
            data[idx + 3] = alpha.round() as u8;
        }
    }
    pixmap
}

/// Renders the current OpenOPPAI lab state into a straight RGBA8 buffer of `width x height` pixels.
pub fn render_lab_rgba(
    physics: &LabPhysics,
    width: u32,
    height: u32,
    hands: &[TrackedHand],
) -> Result<Vec<u8>, SwayError> {
    if width == 0 || height == 0 || width > MAX_RENDER_DIM || height > MAX_RENDER_DIM {
        return Err(SwayError::RenderFailed(format!(
            "render dimensions must be within 1..={MAX_RENDER_DIM}: {width}x{height}"
        )));
    }

    let mut pixmap = Pixmap::new(width, height).ok_or_else(|| {
        SwayError::RenderFailed(format!("failed to allocate {width}x{height} pixmap"))
    })?;
    let mut mask = Mask::new(width, height).ok_or_else(|| {
        SwayError::RenderFailed(format!("failed to allocate {width}x{height} mask"))
    })?;
    let assets = shared_assets();
    let stage_tf = fit_stage_transform(width, height);

    draw_grid(&mut pixmap, stage_tf);
    for body in physics.bodies() {
        mask.clear();
        draw_body(
            &mut pixmap,
            &mut mask,
            stage_tf,
            physics,
            body,
            assets,
            width < 500,
        );
    }
    for hand in hands {
        draw_hand_overlay(&mut pixmap, stage_tf, hand);
    }

    let mut rgba = pixmap.take();
    unpremultiply_rgba_in_place(&mut rgba);
    Ok(rgba)
}

pub use crate::physics::viewport_x_to_stage_offset;

/// Converts premultiplied RGBA8 pixels to straight RGBA8 in place.
pub fn unpremultiply_rgba_in_place(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let a16 = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + a16 / 2) / a16).min(255) as u8;
        }
    }
}

fn fit_stage_transform(width: u32, height: u32) -> Transform {
    let wf = width as f32;
    let hf = height as f32;
    let scale = (wf / (STAGE_WIDTH as f32)).min(hf / (STAGE_HEIGHT as f32));
    let ox = (wf - (STAGE_WIDTH as f32) * scale) * 0.5;
    let oy = (hf - (STAGE_HEIGHT as f32) * scale) * 0.5;
    Transform::from_scale(scale, scale).post_translate(ox, oy)
}

fn rgba_color(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_rgba8(r, g, b, a)
}

fn draw_grid(pixmap: &mut Pixmap, stage_tf: Transform) {
    let mut pb = PathBuilder::new();
    for i in -24..=24 {
        let fi = i as f32;
        pb.move_to(600.0 + 35.0 * fi, 485.0);
        pb.line_to(600.0 + 118.0 * fi, 755.0);
    }
    let mut y = 485.0f32;
    while y < 755.0 {
        pb.move_to(0.0, y);
        pb.line_to(1200.0, y);
        y += 8.0 + (y - 485.0) * 0.155;
    }
    let Some(path) = pb.finish() else {
        return;
    };
    let Some(shader) = LinearGradient::new(
        Point::from_xy(0.0, 485.0),
        Point::from_xy(0.0, 755.0),
        vec![
            GradientStop::new(0.0, rgba_color(0x00, 0x69, 0x4E, 0x14)),
            GradientStop::new(0.6, rgba_color(0x00, 0x69, 0x4E, 0x75)),
            GradientStop::new(1.0, rgba_color(0x00, 0x69, 0x4E, 0x00)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    let paint = Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    };
    let stroke = Stroke {
        width: 1.25,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, stage_tf, None);
}

fn draw_shadow(
    pixmap: &mut Pixmap,
    stage_tf: Transform,
    cx: f32,
    r: f32,
    lift: f32,
    caustic: &Pixmap,
) {
    let tf = stage_tf
        .pre_translate(cx, (FLOOR_Y as f32) + 30.0)
        .pre_scale(1.0, 0.235);
    let w = (r * 1.16).min(264.0);
    if let Some(circle) = PathBuilder::from_circle(0.0, 0.0, w)
        && let Some(shader) = RadialGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(0.0, 0.0),
            w,
            vec![
                GradientStop::new(0.0, rgba_color(0x68, 0xD9, 0x90, 0x88)),
                GradientStop::new(0.56, rgba_color(0x11, 0x89, 0x66, 0x88)),
                GradientStop::new(0.78, rgba_color(0x00, 0x56, 0x41, 0x55)),
                GradientStop::new(1.0, rgba_color(0x00, 0x56, 0x41, 0x00)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
    {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_path(&circle, &paint, FillRule::Winding, tf, None);
    }

    let alpha = (0.95 - lift * 0.22).clamp(0.0, 1.0);
    if alpha > 0.001 {
        let sx = (w * 2.0) / (CAUSTIC_W as f32);
        let sy = (w * 1.7) / (CAUSTIC_H as f32);
        let caustic_tf = tf.pre_translate(-w, -w * 0.74).pre_scale(sx, sy);
        let paint = PixmapPaint {
            opacity: alpha,
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        pixmap.draw_pixmap(0, 0, caustic.as_ref(), &paint, caustic_tf, None);
    }
}

fn build_profile_path(
    body: &DomeBody,
    w: f64,
    h: f64,
    depth: f64,
    r: f64,
    dent: f64,
    softness: f64,
) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for i in 0..=80 {
        let t = std::f64::consts::PI * (i as f64) / 80.0;
        let u = -t.cos();
        let px = (w * u) as f32;
        let py = (-h * t.sin() + body.bulge(u, r, dent, softness)) as f32;
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    let wf = w as f32;
    let df = depth as f32;
    pb.cubic_to(wf, df * 0.78, wf * 0.76, df, 0.0, df);
    pb.cubic_to(-wf * 0.76, df, -wf, df * 0.78, -wf, 0.0);
    pb.close();
    pb.finish()
}

fn build_ellipse_arc_path(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    start_rad: f32,
    end_rad: f32,
    steps: usize,
) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let t = start_rad + (end_rad - start_rad) * (i as f32) / (steps as f32);
        let x = cx + rx * t.cos();
        let y = cy + ry * t.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.finish()
}

fn build_full_ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Option<Path> {
    let rect = Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0)?;
    PathBuilder::from_oval(rect)
}

fn draw_arrow(
    pixmap: &mut Pixmap,
    stage_tf: Transform,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    alpha: f32,
) {
    let length = dx.hypot(dy);
    if length < 24.0 || alpha <= 0.001 {
        return;
    }
    let angle_deg = dy.atan2(dx).to_degrees();
    let tf = stage_tf.pre_translate(x, y).pre_rotate(angle_deg);

    let mut pb = PathBuilder::new();
    let pts = [
        (0.0, -2.0),
        (length - 17.0, -5.0),
        (length - 23.0, -13.0),
        (length, 0.0),
        (length - 23.0, 13.0),
        (length - 17.0, 5.0),
        (0.0, 2.0),
    ];
    pb.move_to(pts[0].0, pts[0].1);
    for &(u, v) in &pts[1..] {
        pb.line_to(u, v);
    }
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };
    let Some(shader) = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(length, 0.0),
        vec![
            GradientStop::new(
                0.0,
                rgba_color(0x00, 0x6D, 0x52, (136.0 * alpha).round() as u8),
            ),
            GradientStop::new(
                1.0,
                rgba_color(0x00, 0x58, 0x42, (255.0 * alpha).round() as u8),
            ),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    let paint = Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    };
    pixmap.fill_path(&path, &paint, FillRule::Winding, tf, None);
}

#[allow(clippy::too_many_arguments)]
fn draw_body(
    pixmap: &mut Pixmap,
    mask: &mut Mask,
    stage_tf: Transform,
    physics: &LabPhysics,
    body: &DomeBody,
    assets: &SharedAssets,
    thin_viewport: bool,
) {
    let cfg = physics.config();
    let preview = physics.is_preview();
    let preview_weight = physics.preview_weight();
    let softness = cfg.softness();

    let raw_y = body.y + body.side * 0.49 * preview_weight;
    let y = 0.395 * (raw_y / 0.395).tanh();
    let x = 0.034 * (body.x / 0.034).tanh();
    let r = cfg.radius();
    let lift = y.max(0.0) * 1.92;
    let stretch = 1.0 + y * if y < 0.0 { 0.76 } else { 0.27 };
    let w = r / stretch.sqrt();
    let h = r * (1.04 + cfg.stiffness * 0.001) * stretch;
    let depth = w * 0.162;
    let cx = 600.0 + body.side * DOME_OFFSET_X + x * r;
    let base = FLOOR_Y - lift * r;
    let dent = (-y).max(0.0) * r * (0.39 + 0.2 * softness);
    let top = base - h + body.bulge(0.0, r, dent, softness);

    draw_shadow(
        pixmap,
        stage_tf,
        cx as f32,
        w as f32,
        lift as f32,
        &assets.caustic,
    );

    let body_tf = stage_tf.pre_translate(cx as f32, base as f32);
    let wf = w as f32;
    let hf = h as f32;
    let df = depth as f32;

    if preview {
        let stroke = Stroke {
            width: 1.6,
            ..Stroke::default()
        };
        for n in 1..=4 {
            let f = (n as f32) / 4.0;
            let alpha = ((0.33 - 0.18 * f) * 255.0).round() as u8;
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(rgba_color(31, 163, 119, alpha));
            let arc = if y > 0.0 {
                build_ellipse_arc_path(
                    0.0,
                    ((FLOOR_Y - base) as f32) * f,
                    wf * (1.0 - 0.09 * f),
                    df,
                    0.0,
                    PI,
                    40,
                )
            } else {
                build_ellipse_arc_path(
                    0.0,
                    0.0,
                    wf * (1.0 - 0.1 * f),
                    hf + ((r as f32) * 1.48 - hf) * f,
                    PI,
                    PI * 2.0,
                    40,
                )
            };
            if let Some(path) = arc {
                pixmap.stroke_path(&path, &paint, &stroke, body_tf, None);
            }
        }
    }

    let Some(profile) = build_profile_path(body, w, h, depth, r, dent, softness) else {
        return;
    };

    // Outline stroke.
    let mut outline_paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    outline_paint.set_color(rgba_color(0x00, 0x62, 0x44, 0x99));
    pixmap.stroke_path(
        &profile,
        &outline_paint,
        &Stroke {
            width: 2.0,
            ..Stroke::default()
        },
        body_tf,
        None,
    );

    // Clip mask for dome interior shading, caustics, wireframe mesh, and specular highlights.
    mask.fill_path(&profile, FillRule::Winding, true, body_tf);
    let mask_ref: &Mask = mask;

    let unit_rect = Rect::from_xywh(-1.0, -1.0, 2.0, 2.0).expect("unit rect");
    let scaled_tf = body_tf.pre_scale(wf, hf);

    if let Some(shader) = RadialGradient::new(
        Point::from_xy(-0.15, -0.48),
        Point::from_xy(-0.15, -0.48),
        1.23,
        vec![
            GradientStop::new(0.0, rgba_color(0x74, 0xD8, 0xA7, 0xFF)),
            GradientStop::new(0.48, rgba_color(0x49, 0xC4, 0x93, 0xFF)),
            GradientStop::new(0.68, rgba_color(0x1E, 0xAA, 0x80, 0xFF)),
            GradientStop::new(0.83, rgba_color(0x8C, 0xE5, 0xAE, 0xFF)),
            GradientStop::new(1.0, rgba_color(0xE9, 0xFF, 0xDF, 0xFF)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_rect(unit_rect, &paint, scaled_tf, Some(mask_ref));
    }

    if let Some(shader) = RadialGradient::new(
        Point::from_xy(-0.55, -0.78),
        Point::from_xy(-0.55, -0.78),
        0.89,
        vec![
            GradientStop::new(0.0, rgba_color(0xEF, 0xFF, 0xFF, 0xE3)),
            GradientStop::new(0.48, rgba_color(0xBD, 0xFF, 0xDA, 0x66)),
            GradientStop::new(1.0, rgba_color(0xFF, 0xFF, 0xFF, 0x00)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_rect(unit_rect, &paint, scaled_tf, Some(mask_ref));
    }

    if let Some(rim_rect) = Rect::from_xywh(-wf, -hf, 2.0 * wf, hf + df)
        && let Some(shader) = LinearGradient::new(
            Point::from_xy(0.0, -hf * 0.55),
            Point::from_xy(0.0, df),
            vec![
                GradientStop::new(0.0, rgba_color(0xDC, 0xFF, 0xAE, 0x00)),
                GradientStop::new(0.57, rgba_color(0x7F, 0xFF, 0x9A, 0x44)),
                GradientStop::new(0.87, rgba_color(0xBA, 0xFF, 0xAC, 0xCC)),
                GradientStop::new(0.96, rgba_color(0x2D, 0xA4, 0x79, 0xBB)),
                GradientStop::new(1.0, rgba_color(0xEB, 0xFF, 0xE1, 0xFF)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
    {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_rect(rim_rect, &paint, body_tf, Some(mask_ref));
    }

    // Internal caustic highlights shifted by lean and compression.
    let xf = x as f32;
    let yf = y as f32;
    {
        let dst_w = 2.6 * wf;
        let dst_h = hf * 0.88 + df * 1.6;
        let tf = body_tf
            .pre_translate((-1.27 + xf) * wf, (-0.61 + yf * 0.12) * hf)
            .pre_scale(dst_w / (CAUSTIC_W as f32), dst_h / (CAUSTIC_H as f32));
        let paint = PixmapPaint {
            opacity: 1.0,
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        pixmap.draw_pixmap(0, 0, assets.caustic.as_ref(), &paint, tf, Some(mask_ref));
    }
    {
        let dst_w = 2.1 * wf;
        let dst_h = hf * 0.6 + df;
        let tf = body_tf
            .pre_translate((-1.08 - xf) * wf, -hf * 0.42)
            .pre_scale(dst_w / (CAUSTIC_W as f32), dst_h / (CAUSTIC_H as f32));
        let paint = PixmapPaint {
            opacity: 0.35,
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        pixmap.draw_pixmap(0, 0, assets.caustic.as_ref(), &paint, tf, Some(mask_ref));
    }

    // Optional geodesic hemisphere mesh overlay.
    if cfg.show_mesh {
        let angle = body.side * 0.19 + x * 1.8;
        let ca = angle.cos();
        let sa = angle.sin();
        let projected: Vec<[f32; 3]> = assets
            .mesh
            .points
            .iter()
            .map(|&[a, b, c]| {
                let u = a * ca - c * sa;
                let z = a * sa + c * ca;
                let span = (1.0 - u * u).max(0.0).sqrt();
                let height = if span > 1e-5 {
                    (h - body.bulge(u, r, dent, softness) / span).max(depth + 1.0)
                } else {
                    h
                };
                let vertical = (height * height - depth * depth).max(1.0).sqrt();
                [
                    (w * u) as f32,
                    (-vertical * b + depth * z) as f32,
                    (z + depth / vertical * b) as f32,
                ]
            })
            .collect();

        let mut front_pb = PathBuilder::new();
        let mut back_pb = PathBuilder::new();
        for &(i, j) in &assets.mesh.edges {
            let pa = projected[i];
            let pb = projected[j];
            let target = if pa[2] + pb[2] >= 0.0 {
                &mut front_pb
            } else {
                &mut back_pb
            };
            target.move_to(pa[0], pa[1]);
            target.line_to(pb[0], pb[1]);
        }

        let stroke = Stroke {
            width: if thin_viewport { 2.1 } else { 1.4 },
            ..Stroke::default()
        };
        if let Some(back_path) = back_pb.finish() {
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(rgba_color(0xE6, 0xFF, 0xF7, 0x55));
            pixmap.stroke_path(&back_path, &paint, &stroke, body_tf, Some(mask_ref));
        }
        if let Some(front_path) = front_pb.finish() {
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(rgba_color(
                0x00,
                0x58,
                0x49,
                if thin_viewport { 0xC4 } else { 0xAB },
            ));
            pixmap.stroke_path(&front_path, &paint, &stroke, body_tf, Some(mask_ref));
        }

        let dot = if thin_viewport { 3.6 } else { 2.8 };
        let mut node_paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        node_paint.set_color(rgba_color(0x00, 0x4F, 0x40, 0xFF));
        for &[u, v, z] in &projected {
            if z < 0.0 {
                continue;
            }
            if let Some(circle) = PathBuilder::from_circle(u, v, dot) {
                pixmap.fill_path(
                    &circle,
                    &node_paint,
                    FillRule::Winding,
                    body_tf,
                    Some(mask_ref),
                );
            }
        }
    }

    // Top-left glossy specular highlight cluster.
    let spec_tf = body_tf
        .pre_translate(-wf * 0.5, -hf * 0.69 + (dent as f32) * 0.22)
        .pre_scale(wf, hf)
        .pre_rotate(-0.59_f32.to_degrees())
        .pre_concat(Transform::from_row(1.0, 0.0, -0.38, 1.0, 0.0, 0.0))
        .pre_scale(1.0, 0.55);

    if let Some(glow) = build_full_ellipse(0.0, 0.0, 0.34, 0.34)
        && let Some(shader) = RadialGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(0.0, 0.0),
            0.34,
            vec![
                GradientStop::new(0.0, rgba_color(0xFF, 0xFF, 0xFF, 0xA6)),
                GradientStop::new(1.0, rgba_color(0xFF, 0xFF, 0xFF, 0x00)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
    {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_path(&glow, &paint, FillRule::Winding, spec_tf, Some(mask_ref));
    }
    if let Some(core) = build_full_ellipse(0.0, 0.0, 0.18, 0.12) {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(rgba_color(0xFF, 0xFF, 0xFF, 0xCE));
        pixmap.fill_path(&core, &paint, FillRule::Winding, spec_tf, Some(mask_ref));
    }
    if let Some(dot) = build_full_ellipse(0.23, 0.0, 0.034, 0.038) {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(rgba_color(0xFF, 0xFF, 0xFF, 0xFF));
        pixmap.fill_path(&dot, &paint, FillRule::Winding, spec_tf, Some(mask_ref));
    }

    // Force vector arrows and motion-line crescents.
    let strength = if preview {
        1.0
    } else {
        (body.vy.abs() * 0.24).min(1.0)
    } as f32;
    if strength < 0.08 || (!preview && cfg.gentle()) {
        return;
    }

    let cxf = cx as f32;
    let topf = top as f32;
    let basef = base as f32;
    if if preview { y < 0.0 } else { body.vy < 0.0 } {
        draw_arrow(
            pixmap,
            stage_tf,
            cxf,
            (topf - 159.0).max(16.0),
            0.0,
            (topf - 38.0).min(132.0),
            strength,
        );
        for sign in [-1.0f32, 1.0] {
            draw_arrow(
                pixmap,
                stage_tf,
                cxf + sign * wf * 0.46,
                topf - 92.0,
                -sign * 16.0,
                74.0,
                strength,
            );
            if y < 0.0 {
                draw_arrow(
                    pixmap,
                    stage_tf,
                    cxf + sign * wf * 0.86,
                    basef - 18.0,
                    sign * (263.0 - wf * 0.86).min(70.0),
                    -9.0,
                    strength,
                );
            }
        }
    } else {
        draw_arrow(
            pixmap,
            stage_tf,
            cxf,
            topf - 10.0,
            0.0,
            -(topf - 48.0).min(94.0),
            strength,
        );
    }

    let mut ink_paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    ink_paint.set_color(rgba_color(
        0x00,
        0x58,
        0x42,
        (255.0 * strength).round() as u8,
    ));
    let mut arc_pb = PathBuilder::new();
    arc_pb.move_to(0.0, -25.0);
    arc_pb.quad_to(34.0, -19.0, 42.0, 27.0);
    arc_pb.quad_to(30.0, -11.0, 0.0, -25.0);
    arc_pb.close();
    if let Some(arc_path) = arc_pb.finish() {
        for sign in [-1.0f32, 1.0] {
            let mut tf = stage_tf
                .pre_translate(cxf + sign * wf * 0.8, basef - hf * 0.71)
                .pre_scale(sign, 1.0);
            for _ in 0..2 {
                pixmap.fill_path(&arc_path, &ink_paint, FillRule::Winding, tf, None);
                tf = tf.pre_translate(17.0, -15.0);
            }
        }
    }
}

fn draw_hand_overlay(pixmap: &mut Pixmap, stage_tf: Transform, hand: &TrackedHand) {
    if hand.landmarks.len() < 21 {
        return;
    }
    const CHAINS: [&[usize]; 6] = [
        &[0, 1, 2, 3, 4],
        &[0, 5, 6, 7, 8],
        &[5, 9, 10, 11, 12],
        &[9, 13, 14, 15, 16],
        &[13, 17, 18, 19, 20],
        &[17, 0],
    ];
    let mut pb = PathBuilder::new();
    for chain in CHAINS {
        for (j, &idx) in chain.iter().enumerate() {
            let pt = hand.landmarks[idx];
            if j == 0 {
                pb.move_to(pt.x as f32, pt.y as f32);
            } else {
                pb.line_to(pt.x as f32, pt.y as f32);
            }
        }
    }
    if let Some(path) = pb.finish() {
        let mut halo = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        halo.set_color(rgba_color(0xFF, 0xFF, 0xFF, 0x99));
        pixmap.stroke_path(
            &path,
            &halo,
            &Stroke {
                width: 13.0,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            },
            stage_tf,
            None,
        );
        let mut bone = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        bone.set_color(rgba_color(0x06, 0x4C, 0x50, 0xAA));
        pixmap.stroke_path(
            &path,
            &bone,
            &Stroke {
                width: 7.0,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            },
            stage_tf,
            None,
        );
    }

    let mut white_stroke = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    white_stroke.set_color(rgba_color(0xFF, 0xFF, 0xFF, 0xFF));
    let ring = Stroke {
        width: 3.0,
        ..Stroke::default()
    };
    for (i, pt) in hand.landmarks.iter().enumerate() {
        let tip = i > 0 && i % 4 == 0;
        let force = hand
            .pressures
            .get(i)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let radius = if tip { 14.0 } else { 6.0 };
        let color = if tip {
            if force > 0.0 {
                hsl_to_rgba(163.0 - 131.0 * force, 0.93, 0.48)
            } else {
                rgba_color(0x00, 0xBF, 0xA3, 0xFF)
            }
        } else {
            rgba_color(0x13, 0x53, 0x5B, 0xFF)
        };
        if let Some(circle) = PathBuilder::from_circle(pt.x as f32, pt.y as f32, radius) {
            let mut fill = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            fill.set_color(color);
            pixmap.fill_path(&circle, &fill, FillRule::Winding, stage_tf, None);
            pixmap.stroke_path(&circle, &white_stroke, &ring, stage_tf, None);
        }
    }
}

fn hsl_to_rgba(h_deg: f64, s: f64, l: f64) -> Color {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h_prime = (h_deg.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (h_prime % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if h_prime < 1.0 {
        (c, x, 0.0)
    } else if h_prime < 2.0 {
        (x, c, 0.0)
    } else if h_prime < 3.0 {
        (0.0, c, x)
    } else if h_prime < 4.0 {
        (0.0, x, c)
    } else if h_prime < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c * 0.5;
    rgba_color(
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        0xFF,
    )
}
