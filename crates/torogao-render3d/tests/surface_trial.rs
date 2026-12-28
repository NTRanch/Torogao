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
use torogao_render3d::compare::{Image, sha256_hex, write_png};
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

fn changed(a: &RenderedFrame, b: &RenderedFrame) -> usize {
    a.rgba
        .chunks_exact(4)
        .zip(b.rgba.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}

/// Wet-cloth settings at a waterline over the bust.
fn wet(rig: &Rig, wetness: f32, transmission: f32) -> ToonSettings {
    let mut s = rig.settings();
    s.wetness = wetness;
    s.wet_waterline_m = 1.45;
    s.wet_softness_m = 0.03;
    s.wet_transmission = transmission;
    s
}

/// The accent ID for the trial: the first candidate
/// whose emissive probe moves at least 200 pixels.
fn discover_accent(rig: &Rig, base: &RenderedFrame) -> i32 {
    for id in [11, 8, 7, 6, 5, 4, 3] {
        let mut s = rig.settings();
        s.emissive_id = id;
        s.emissive_color = [1.0, 0.8, 0.5];
        s.emissive_intensity = 6.0;
        let f = rig.render(s, None, W, H);
        if changed(base, &f) >= 200 {
            return id;
        }
    }
    -1
}

#[test]
#[ignore = "needs a Vulkan device, TOROGAO_RENDER3D_PIN_DIR and TOROGAO_RENDER3D_SURFACE_OUT"]
fn surface_trial_frames_and_all_on() {
    let dir = PathBuf::from(std::env::var("TOROGAO_RENDER3D_SURFACE_OUT").expect("out env var"));
    std::fs::create_dir_all(&dir).unwrap();
    let rig = build_rig();
    let base = rig.render(rig.settings(), None, W, H);
    let base_hash = sha256_hex(&base.rgba);
    let accent_id = discover_accent(&rig, &base);
    assert!(
        accent_id >= 0,
        "no accent ID is visible in the trial framing"
    );

    // All-on at parameter extremes, twin-run determinism.
    let mut all = rig.settings();
    all.wetness = 1.0;
    all.wet_waterline_m = 1.05;
    all.wet_softness_m = 0.04;
    all.wet_transmission = 1.5;
    all.goosebumps_amount = 1.0;
    all.aniso_strength = 1.0;
    all.aniso_exponent_scale = 0.35;
    all.emissive_id = accent_id;
    all.emissive_color = [1.0, 0.55, 0.2];
    all.emissive_intensity = 2.0;
    all.emissive_pulse_amplitude = 0.5;
    all.emissive_pulse_frequency_hz = 1.0;
    all.scene_time_s = 0.25;
    let all_a = rig.render(all, None, W, H);
    let all_b = rig.render(all, None, W, H);
    assert_eq!(
        sha256_hex(&all_a.rgba),
        sha256_hex(&all_b.rgba),
        "twin all-on renders differ"
    );
    println!("all-on changed px vs base: {}", changed(&base, &all_a));

    let dump = |name: &str, settings: ToonSettings, sun: Option<[f32; 4]>| {
        let f = rig.render(settings, sun, 512, 640);
        write_png(
            &dir.join(name),
            &Image {
                width: f.width,
                height: f.height,
                rgba: f.rgba,
            },
        )
        .unwrap();
    };
    dump("trial_base.png", rig.settings(), None);
    dump("trial_wet.png", wet(&rig, 1.0, 1.0), None);
    let mut g = rig.settings();
    g.goosebumps_amount = 1.0;
    dump("trial_goosebumps.png", g, None);
    let mut a = rig.settings();
    a.aniso_strength = 1.0;
    // Trial extreme: widen the lobe (exponent scale
    // below 1) so the sheen reads at judged size; the
    // measured response in surface_response is at the
    // default scale.
    a.aniso_exponent_scale = 0.35;
    dump("trial_aniso.png", a, None);
    let mut e = rig.settings();
    e.emissive_id = accent_id;
    e.emissive_color = [1.0, 0.55, 0.2];
    e.emissive_intensity = 2.0;
    dump("trial_emissive.png", e, None);
    dump("trial_all_on.png", all, None);

    let json = serde_json::json!({
        "base_hash_320x400": base_hash,
        "accent_id": accent_id,
        "frames": "512x640 renders of the trial scenes; numeric tables in the surface_proving / surface_response runs",
    });
    std::fs::write(
        dir.join("trial.json"),
        serde_json::to_string_pretty(&json).unwrap(),
    )
    .unwrap();
    println!("trial frames written to {}", dir.display());
}
