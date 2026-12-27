//! B10 gates: 2D light volumes over the torogao-rig rasterizer.
//! Validation: planted lights brighten their regions and only their
//! regions (pixel census inside vs outside radius / cone / layer).
//! Adversarial/control: no-light scene is byte-identical to the
//! pre-change renderer; twin renders are byte-identical.

use torogao_rig::math::Vec2;
use torogao_rig::model::{Drawable, Mesh, Node, NodeKind, Part, Puppet, TransformOffset};
use torogao_rig::texture::Texture;
use torogao_rig::{
    Canvas, Evaluator, FalloffCurve, Light2d, LightScene, SpotCone, apply_light_scene,
    render_frame, render_frame_lit,
};

fn grey_puppet() -> Puppet {
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        rgba.extend_from_slice(&[128, 128, 128, 255]);
    }
    let mesh = Mesh {
        verts: vec![
            Vec2::new(-10.0, -10.0),
            Vec2::new(10.0, -10.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(-10.0, 10.0),
        ],
        uvs: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        origin: Vec2::ZERO,
    };
    let mut root = Node {
        uuid: 1,
        name: "root".to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset::default(),
        lock_to_root: false,
        parent: None,
        children: vec![1],
        kind: NodeKind::Group,
    };
    let part = Node {
        uuid: 2,
        name: "quad".to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset::default(),
        lock_to_root: false,
        parent: Some(0),
        children: Vec::new(),
        kind: NodeKind::Part(Part {
            mesh,
            drawable: Drawable::default(),
            texture_slots: [Some(0), None, None],
        }),
    };
    root.children = vec![1];
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes: vec![root, part],
        params: Vec::new(),
        textures: vec![Texture {
            width: 4,
            height: 4,
            rgba,
        }],
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints: Vec::new(),
        softbody: None,
        skin: None,
        part_sets: Vec::new(),
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

fn evaluated() -> Evaluator {
    let mut ev = Evaluator::new(grey_puppet());
    ev.begin_frame();
    ev.end_frame(0.0);
    ev
}

/// Pixel at a model-space point on a 40x40, scale-1.0 frame.
fn px(canvas: &Canvas, model_x: f32, model_y: f32) -> [u8; 4] {
    let px = (model_x + 20.0) as usize;
    let py = (model_y + 20.0) as usize;
    let i = (py * canvas.width + px) * 4;
    [
        canvas.pixels[i],
        canvas.pixels[i + 1],
        canvas.pixels[i + 2],
        canvas.pixels[i + 3],
    ]
}

fn point(x: f32, y: f32) -> Light2d {
    Light2d {
        position: Vec2::new(x, y),
        inner_radius: 0.0,
        outer_radius: 8.0,
        color: [1.0, 1.0, 1.0],
        intensity: 0.5,
        falloff: FalloffCurve::Power(0.5), // Yusha modal m_FalloffIntensity
        spot: None,
        layers: u32::MAX,
    }
}

#[test]
fn point_light_brightens_inside_only() {
    let ev = evaluated();
    let unlit = render_frame(&ev, 40, 40, 1.0);
    let scene = LightScene {
        ambient: [1.0; 3],
        lights: vec![point(-5.0, 0.0)],
    };
    let lit = render_frame_lit(&ev, 40, 40, 1.0, &scene);
    assert_eq!(px(&unlit, -5.0, 0.0)[0], 128, "fixture sanity");
    assert!(
        px(&lit, -5.0, 0.0)[0] > 128,
        "centre brightens: {:?}",
        px(&lit, -5.0, 0.0)
    );
    // Falloff is monotone: centre > mid-radius > outside.
    assert!(px(&lit, -5.0, 0.0)[0] > px(&lit, -1.0, 0.0)[0]);
    assert!(px(&lit, -1.0, 0.0)[0] > px(&unlit, -1.0, 0.0)[0]);
    // Outside the outer radius the frame is untouched.
    assert_eq!(px(&lit, 7.0, 0.0), px(&unlit, 7.0, 0.0));
    assert_eq!(px(&lit, -5.0, 9.0), px(&unlit, -5.0, 9.0));
}

#[test]
fn spot_cone_brightens_cone_only() {
    let ev = evaluated();
    let unlit = render_frame(&ev, 40, 40, 1.0);
    let mut spot = point(5.0, 0.0);
    spot.outer_radius = 12.0;
    spot.spot = Some(SpotCone {
        direction: Vec2::new(1.0, 0.0),
        inner_angle_deg: 10.0,
        outer_angle_deg: 30.0,
    });
    let scene = LightScene {
        ambient: [1.0; 3],
        lights: vec![spot],
    };
    let lit = render_frame_lit(&ev, 40, 40, 1.0, &scene);
    assert!(
        px(&lit, 9.0, 0.0)[0] > px(&unlit, 9.0, 0.0)[0],
        "inside cone brightens"
    );
    assert_eq!(
        px(&lit, 1.0, 0.0),
        px(&unlit, 1.0, 0.0),
        "behind the cone untouched"
    );
    assert_eq!(
        px(&lit, 9.0, 8.0),
        px(&unlit, 9.0, 8.0),
        "outside cone angle untouched"
    );
}

#[test]
fn layer_mask_gates_the_light() {
    let ev = evaluated();
    let unlit = render_frame(&ev, 40, 40, 1.0);
    let mut light = point(-5.0, 0.0);
    light.layers = 0b10;
    let scene = LightScene {
        ambient: [1.0; 3],
        lights: vec![light],
    };
    // Every pixel on layer bit 0 only: the bit-1 light touches nothing.
    let bits = vec![0b01u32; 40 * 40];
    let mut canvas = unlit.clone();
    apply_light_scene(
        &mut canvas,
        &scene,
        1.0,
        torogao_rig::Placement::identity(),
        Some(&bits),
    );
    assert_eq!(canvas.pixels, unlit.pixels);
    // Same light, pixels carrying bit 1: centre brightens.
    let bits = vec![0b11u32; 40 * 40];
    let mut canvas = unlit.clone();
    apply_light_scene(
        &mut canvas,
        &scene,
        1.0,
        torogao_rig::Placement::identity(),
        Some(&bits),
    );
    assert!(px(&canvas, -5.0, 0.0)[0] > 128);
}

#[test]
fn ambient_floor_scales_the_whole_frame() {
    let ev = evaluated();
    let scene = LightScene {
        ambient: [0.5; 3],
        lights: Vec::new(),
    };
    let lit = render_frame_lit(&ev, 40, 40, 1.0, &scene);
    assert_eq!(px(&lit, 0.0, 0.0)[0], 64, "128 * 0.5 ambient");
    assert_eq!(
        px(&lit, 15.0, 15.0),
        [0, 0, 0, 0],
        "transparent stays transparent"
    );
}

#[test]
fn two_light_scene_twin_renders_byte_identical() {
    let ev = evaluated();
    let mut spot = point(5.0, 0.0);
    spot.spot = Some(SpotCone {
        direction: Vec2::new(1.0, 0.0),
        inner_angle_deg: 10.0,
        outer_angle_deg: 30.0,
    });
    let scene = LightScene {
        ambient: [0.9; 3],
        lights: vec![point(-5.0, 0.0), spot],
    };
    let a = render_frame_lit(&ev, 40, 40, 1.0, &scene);
    let b = render_frame_lit(&ev, 40, 40, 1.0, &scene);
    assert_eq!(a.pixels, b.pixels, "twin renders byte-identical");
    assert_ne!(
        a.pixels,
        render_frame(&ev, 40, 40, 1.0).pixels,
        "lights had an effect"
    );
}

#[test]
fn no_light_control_byte_identical_to_unlit_renderer() {
    let ev = evaluated();
    let plain = render_frame(&ev, 40, 40, 1.0);
    let lit = render_frame_lit(&ev, 40, 40, 1.0, &LightScene::default());
    assert_eq!(plain.pixels, lit.pixels);
}
