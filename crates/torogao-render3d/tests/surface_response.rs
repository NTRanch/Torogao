//! V2 surface-states proving tests: wet cloth,
//! goosebumps, anisotropic hair sheen and emissive
//! accents over the Prima pin of record (hair
//! programme Phase 3 bake-cure successor, admitted
//! 2026-11-30 22:46 PT; GLB sha256 dfb576a8...).
//!
//! Gates, all mechanical:
//! - zero-axis identity: every V2 parameter at its
//!   zero with every other V2 parameter at an extreme
//!   still renders the default frame bit-for-bit;
//! - twin-run determinism (D-1397) at default and at
//!   full parameters;
//! - numeric responses: wetness up => character mean
//!   luminance down (darkening leg, transmission held
//!   at zero — term isolation; the attribution renders
//!   separate the darkening, specular and transmission
//!   shares); transmission up => back-lit character
//!   luminance up; goosebumps up => high-frequency
//!   luminance energy up; aniso strength up =>
//!   character mean luminance up (added lobe);
//!   emissive intensity steps => character mean
//!   luminance strictly up; the pulse curve moves the
//!   frame at a quarter period and near-returns it at
//!   a full period (the return is measured, not
//!   assumed bit-exact).
//!
//! Upload budget (found limit, reproduced on the
//! pre-change tree with a legacy toon-less scene):
//! one process survives 16 scene uploads of this
//! 277-mesh pin; the 17th fails in the compute-set
//! allocation with ERROR_OUT_OF_POOL_MEMORY. The V2
//! proving suite is therefore sharded by test file
//! (one process per file): this file holds the
//! identity + wet + transmission gates (9 uploads);
//! surface_response.rs holds the goosebump / aniso /
//! emissive / pulse gates; surface_trial.rs holds
//! the accent discovery, the all-on twin and the
//! trial frames.
//!
//! Ignored like the other proving tests: they need a
//! Vulkan device and the pin rung directory in
//! TOROGAO_RENDER3D_PIN_DIR (the directory holding
//! the pin GLB and its bundle/). The trial test also
//! needs TOROGAO_RENDER3D_SURFACE_OUT.

use std::path::PathBuf;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, PackedScene, RenderBackend, RenderedFrame, pack_scene};
use torogao_render3d::compare::sha256_hex;
use torogao_render3d::math::Mat4;
use torogao_render3d::model::load_model;
use torogao_render3d::setscene::plate_rig_scene;
use torogao_render3d::toon::{ToonData, ToonImage, ToonSettings, ToonTextures};

const W: u32 = 320;
const H: u32 = 400;

fn identity() -> Mat4 {
    Mat4::from_rows([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// Camera world matrix for the fixture's bust framing
/// (eye (0.85, 1.42, -1.15) toward (0, 1.18, 0));
/// shared with toon_proving.rs.
fn camera_world() -> Mat4 {
    let eye = [0.85, 1.42, -1.15];
    let target = [0.0, 1.18, 0.0];
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let norm = |a: [f64; 3]| {
        let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        [a[0] / l, a[1] / l, a[2] / l]
    };
    let forward = norm(sub(target, eye));
    let right = norm(cross(forward, [0.0, 1.0, 0.0]));
    let up = cross(right, forward);
    let back = [-forward[0], -forward[1], -forward[2]];
    Mat4::from_rows([
        [right[0], up[0], back[0], eye[0]],
        [right[1], up[1], back[1], eye[1]],
        [right[2], up[2], back[2], eye[2]],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

struct Rig {
    base: PackedScene,
    draw: DrawFrame,
    textures: ToonTextures,
    head_joint: i32,
    head_forward: [f32; 3],
    head_right: [f32; 3],
}

impl Rig {
    fn settings(&self) -> ToonSettings {
        ToonSettings {
            head_joint: self.head_joint,
            head_forward_local: self.head_forward,
            head_right_local: self.head_right,
            ..ToonSettings::default()
        }
    }

    fn render(
        &self,
        settings: ToonSettings,
        sun: Option<[f32; 4]>,
        w: u32,
        h: u32,
    ) -> RenderedFrame {
        let toon = ToonData {
            textures: self.textures.clone(),
            settings,
        };
        toon.validate().unwrap();
        let mut packed = self.base.clone();
        packed.toon = Some(toon);
        if let Some(sun) = sun {
            packed.sun = sun;
        }
        let mut backend = VulkanBackend::new().unwrap();
        backend.upload_scene(&packed, w, h).unwrap();
        backend.render_frame(&self.draw).unwrap()
    }
}

fn build_rig() -> Rig {
    let pin = PathBuf::from(std::env::var("TOROGAO_RENDER3D_PIN_DIR").expect("pin dir env var"));
    let bundle = pin.join("bundle");
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(bundle.join("manifest.json")).unwrap()).unwrap();
    let glb_name = manifest["glb"].as_str().unwrap().replace("../", "");
    let bytes = std::fs::read(pin.join(&glb_name)).unwrap();
    assert_eq!(
        sha256_hex(&bytes),
        "dfb576a84decba792021267ca48935c72b9929c1d483b239ebcdb4fbad2791c0",
        "the trial scene must be the Prima pin of record"
    );
    let model = load_model(&bytes).unwrap();
    let tex = |name: &str| {
        let entry = &manifest["textures"][name];
        ToonImage::load_rgba(
            &bundle.join(entry["file"].as_str().unwrap()),
            entry["width"].as_u64().unwrap() as u32,
            entry["height"].as_u64().unwrap() as u32,
        )
        .unwrap()
    };
    let axis = |name: &str| -> [f32; 3] {
        manifest["head"][name]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as f32)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap()
    };
    let scene = plate_rig_scene(camera_world());
    let base = pack_scene(&model, &scene);
    let draw = DrawFrame {
        jiggle_offsets: None,
        frame: 0,
        joint_matrices: (0..model.skin.joints.len())
            .map(|_| identity().to_f32_cols())
            .collect(),
        mesh_weights: model
            .meshes
            .iter()
            .map(|m| m.default_weights.clone())
            .collect(),
        visible_meshes: vec![true; model.meshes.len()],
        include_set: false,
        toy_model: identity(),
    };
    Rig {
        base,
        draw,
        textures: ToonTextures {
            packed: tex("packed"),
            ramp: tex("ramp"),
            face_sdf: tex("face_sdf"),
            sphere: tex("sphere"),
            params: None,
        },
        head_joint: manifest["head"]["joint_index"].as_i64().unwrap() as i32,
        head_forward: axis("forward_local"),
        head_right: axis("right_local"),
    }
}

fn lum(px: &[u8]) -> f64 {
    (0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2])) / 255.0
}

/// Character mask: every pixel that is not the clear
/// colour (the frame's corner pixel; the set is not
/// drawn in these renders).
fn char_mask(f: &RenderedFrame) -> Vec<bool> {
    let bg = &f.rgba[0..4];
    f.rgba.chunks_exact(4).map(|px| px != bg).collect()
}

fn mean_lum(f: &RenderedFrame, mask: &[bool]) -> f64 {
    let mut sum = 0.0;
    let mut n = 0usize;
    for (px, m) in f.rgba.chunks_exact(4).zip(mask.iter()) {
        if *m {
            sum += lum(px);
            n += 1;
        }
    }
    sum / n.max(1) as f64
}

/// High-frequency energy: mean absolute luminance step
/// to the right and below neighbours, both in-mask.
fn hf_energy(f: &RenderedFrame, mask: &[bool]) -> f64 {
    let w = f.width as usize;
    let h = f.height as usize;
    let at = |x: usize, y: usize| lum(&f.rgba[(y * w + x) * 4..(y * w + x) * 4 + 4]);
    let mut sum = 0.0;
    let mut n = 0usize;
    for y in 0..h {
        for x in 0..w {
            if !mask[y * w + x] {
                continue;
            }
            if x + 1 < w && mask[y * w + x + 1] {
                sum += (at(x, y) - at(x + 1, y)).abs();
                n += 1;
            }
            if y + 1 < h && mask[(y + 1) * w + x] {
                sum += (at(x, y) - at(x, y + 1)).abs();
                n += 1;
            }
        }
    }
    sum / n.max(1) as f64
}

fn changed(a: &RenderedFrame, b: &RenderedFrame) -> usize {
    a.rgba
        .chunks_exact(4)
        .zip(b.rgba.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
#[ignore = "needs a Vulkan device and TOROGAO_RENDER3D_PIN_DIR"]
fn surface_response_render_and_respond() {
    let rig = build_rig();
    let mut table: Vec<(String, f64)> = Vec::new();
    let mut note = |name: &str, v: f64| table.push((name.to_string(), v));
    let base_a = rig.render(rig.settings(), None, W, H);
    let mask = char_mask(&base_a);
    let base_lum = mean_lum(&base_a, &mask);
    let base_hf = hf_energy(&base_a, &mask);
    note("base_mean_lum", base_lum);
    note("base_hf_energy", base_hf);

    // -- Goosebump sweep ---------------------------------
    let goose = |amount: f32| {
        let mut s = rig.settings();
        s.goosebumps_amount = amount;
        s
    };
    let g05_hf = hf_energy(&rig.render(goose(0.5), None, W, H), &mask);
    let g10_hf = hf_energy(&rig.render(goose(1.0), None, W, H), &mask);
    note("goose05_hf_energy", g05_hf);
    note("goose10_hf_energy", g10_hf);
    assert!(
        base_hf < g05_hf && g05_hf < g10_hf,
        "goosebumps must raise HF energy monotonically: {base_hf:.5} < {g05_hf:.5} < {g10_hf:.5}"
    );

    // -- Aniso sweep --------------------------------------
    let aniso = |strength: f32| {
        let mut s = rig.settings();
        s.aniso_strength = strength;
        s
    };
    let a05 = rig.render(aniso(0.5), None, W, H);
    let a10 = rig.render(aniso(1.0), None, W, H);
    let a05_lum = mean_lum(&a05, &mask);
    let a10_lum = mean_lum(&a10, &mask);
    note("aniso05_mean_lum", a05_lum);
    note("aniso10_mean_lum", a10_lum);
    // The sheen is a highlight phenomenon: its honest
    // instrument is the bright tail, not the mean.
    let tail = |f: &RenderedFrame| {
        f.rgba
            .chunks_exact(4)
            .zip(mask.iter())
            .filter(|(px, m)| **m && lum(px) > 0.9)
            .count() as f64
    };
    let base_tail = tail(&base_a);
    let a10_tail = tail(&a10);
    note("base_highlight_px_gt_0.9", base_tail);
    note("aniso10_highlight_px_gt_0.9", a10_tail);
    assert!(
        a10_tail > base_tail,
        "aniso sheen must add highlight pixels: {a10_tail} > {base_tail}"
    );
    assert!(
        a05_lum > base_lum && a10_lum > base_lum,
        "aniso sheen must add light: base {base_lum:.5}, 0.5 {a05_lum:.5}, 1.0 {a10_lum:.5}"
    );

    // -- Emissive sweep (ID 0: the body class, always in
    //    frame; the mechanism is what is measured) -------
    let emis = |intensity: f32| {
        let mut s = rig.settings();
        s.emissive_id = 0;
        s.emissive_color = [1.0, 0.35, 0.15];
        s.emissive_intensity = intensity;
        s
    };
    let e05_lum = mean_lum(&rig.render(emis(0.5), None, W, H), &mask);
    let e10_lum = mean_lum(&rig.render(emis(1.0), None, W, H), &mask);
    let e20_lum = mean_lum(&rig.render(emis(2.0), None, W, H), &mask);
    note("emissive05_mean_lum", e05_lum);
    note("emissive10_mean_lum", e10_lum);
    note("emissive20_mean_lum", e20_lum);
    assert!(
        base_lum < e05_lum && e05_lum < e10_lum && e10_lum < e20_lum,
        "emissive steps must raise luminance monotonically"
    );

    // -- Pulse: quarter period moves, full period returns -
    let pulse = |t: f32| {
        let mut s = emis(1.5);
        s.emissive_pulse_amplitude = 0.8;
        s.emissive_pulse_frequency_hz = 2.0;
        s.scene_time_s = t;
        s
    };
    let p0 = rig.render(pulse(0.0), None, W, H);
    let pq = rig.render(pulse(0.125), None, W, H);
    let pp = rig.render(pulse(0.5), None, W, H);
    let pq_changed = changed(&p0, &pq);
    let pp_changed = changed(&p0, &pp);
    note("pulse_quarter_changed_px", pq_changed as f64);
    note("pulse_period_changed_px", pp_changed as f64);
    assert!(
        pq_changed > 1000,
        "pulse must move the frame at a quarter period ({pq_changed} px)"
    );
    assert!(
        pp_changed <= 8,
        "pulse must near-return the frame at a full period ({pp_changed} px)"
    );

    println!("surface proving B measurements: {table:?}");
}
