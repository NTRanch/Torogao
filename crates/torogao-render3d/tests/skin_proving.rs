//! V1 skin-extension proving test: the neutral
//! identity control and the numeric parameter
//! response, measured on the rendered frame — never
//! eyeballed.
//!
//! - Control: the skin block enabled with every
//!   dynamic value at zero renders bit-identical to
//!   the block disabled (which is the pre-extension
//!   behaviour; the lane record carries the
//!   pre-extension baseline hash for the same
//!   fixture).
//! - Flush: arousal 0 / 0.5 / 1 raises the character
//!   mask's red-channel mean monotonically.
//! - Wetness: wetness 0 vs 1 raises the mask's
//!   top-decile luminance mean (the sheen lobe).
//! - Every configuration renders twice; the twins
//!   must be bit-identical (D-1397).
//!
//! Ignored like the other proving tests: it needs a
//! Vulkan device and the fixture directory in
//! TOROGAO_RENDER3D_SKIN_FIXTURE (the bundle manifest
//! shape render3d-skin-still reads).

use std::path::PathBuf;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, RenderBackend, RenderedFrame, pack_scene};
use torogao_render3d::compare::sha256_hex;
use torogao_render3d::math::{Mat4, V3};
use torogao_render3d::model::{Model, load_model};
use torogao_render3d::setscene::{DirectionalLight, plate_rig_scene};
use torogao_render3d::skin::SkinSettings;
use torogao_render3d::toon::{ToonData, ToonImage, ToonSettings, ToonTextures};

fn identity() -> Mat4 {
    Mat4::from_rows([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

fn vec3(value: &serde_json::Value) -> [f64; 3] {
    let a = value.as_array().expect("manifest vector");
    [
        a[0].as_f64().unwrap(),
        a[1].as_f64().unwrap(),
        a[2].as_f64().unwrap(),
    ]
}

fn vec3f(value: &serde_json::Value) -> [f32; 3] {
    let v = vec3(value);
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

/// The skin-still metrics, mirrored: channel means
/// and top-decile luminance over the character mask
/// (pixels differing from the top-left clear pixel).
fn metrics(frame: &RenderedFrame) -> (f64, f64) {
    let bg = &frame.rgba[0..4];
    let mut count = 0usize;
    let mut red = 0f64;
    let mut lumas: Vec<f64> = Vec::new();
    for px in frame.rgba.chunks_exact(4) {
        if px == bg {
            continue;
        }
        count += 1;
        red += f64::from(px[0]);
        lumas.push(
            0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]),
        );
    }
    assert!(count > 0, "character mask is empty");
    lumas.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let start = lumas.len() * 9 / 10;
    let top = lumas[start..].iter().sum::<f64>() / (lumas.len() - start) as f64;
    (red / count as f64, top)
}

struct Rig {
    model: Model,
    toon: ToonData,
    scene: torogao_render3d::setscene::ArcScene,
    width: u32,
    height: u32,
}

fn rig() -> Rig {
    let fixture =
        PathBuf::from(std::env::var("TOROGAO_RENDER3D_SKIN_FIXTURE").expect("fixture dir env var"));
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.join("manifest.json")).unwrap()).unwrap();
    let bytes = std::fs::read(fixture.join(manifest["glb"].as_str().unwrap())).unwrap();
    let model = load_model(&bytes).unwrap();
    let tex = |name: &str| {
        let entry = &manifest["textures"][name];
        ToonImage::load_rgba(
            &fixture.join(entry["file"].as_str().unwrap()),
            entry["width"].as_u64().unwrap() as u32,
            entry["height"].as_u64().unwrap() as u32,
        )
        .unwrap()
    };
    let head = &manifest["head"];
    let toon = ToonData {
        textures: ToonTextures {
            packed: tex("packed"),
            ramp: tex("ramp"),
            face_sdf: tex("face_sdf"),
            sphere: tex("sphere"),
            params: None,
        },
        settings: ToonSettings {
            head_joint: head["joint_index"].as_i64().unwrap() as i32,
            head_forward_local: vec3f(&head["forward_local"]),
            head_right_local: vec3f(&head["right_local"]),
            ..ToonSettings::default()
        },
    };
    toon.validate().unwrap();

    // Camera: the skin-still view construction over
    // the manifest's eye/target/up.
    let camera = &manifest["camera_gltf"];
    let (eye, target, up) = (
        vec3(&camera["eye"]),
        vec3(&camera["target"]),
        vec3(&camera["up"]),
    );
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
    let right = norm(cross(forward, up));
    let true_up = cross(right, forward);
    let view = Mat4::from_rows([
        [
            right[0],
            right[1],
            right[2],
            -sub(eye, [0.0; 3])
                .iter()
                .zip(right.iter())
                .map(|(e, r)| e * r)
                .sum::<f64>(),
        ],
        [
            true_up[0],
            true_up[1],
            true_up[2],
            -eye.iter()
                .zip(true_up.iter())
                .map(|(e, u)| e * u)
                .sum::<f64>(),
        ],
        [
            -forward[0],
            -forward[1],
            -forward[2],
            eye.iter()
                .zip(forward.iter())
                .map(|(e, f)| e * f)
                .sum::<f64>(),
        ],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let mut scene = plate_rig_scene(view.inverse());
    let lights = &manifest["lights"];
    let sun = vec3(&lights["sun_to_light_gltf"]);
    let fill = vec3(&lights["fill_to_light_gltf"]);
    let world = vec3(&lights["world"]);
    scene.sun = DirectionalLight {
        to_light: V3::new(sun[0], sun[1], sun[2]),
        energy: lights["sun_energy"].as_f64().unwrap() as f32,
    };
    scene.fill = DirectionalLight {
        to_light: V3::new(fill[0], fill[1], fill[2]),
        energy: lights["fill_energy"].as_f64().unwrap() as f32,
    };
    scene.world = [world[0] as f32, world[1] as f32, world[2] as f32];
    Rig {
        model,
        toon,
        scene,
        width: manifest["render"]["width"].as_u64().unwrap() as u32,
        height: manifest["render"]["height"].as_u64().unwrap() as u32,
    }
}

/// Render one configuration twice; the twins must be
/// bit-identical. Returns (hash, red mean, top-decile
/// luminance mean).
fn render(rig: &Rig, skin: SkinSettings) -> (String, f64, f64) {
    skin.validate().unwrap();
    let mut packed = pack_scene(&rig.model, &rig.scene);
    packed.toon = Some(rig.toon.clone());
    packed.skin = skin;
    let draw = DrawFrame {
        jiggle_offsets: None,
        frame: 0,
        joint_matrices: (0..rig.model.skin.joints.len())
            .map(|_| identity().to_f32_cols())
            .collect(),
        mesh_weights: rig
            .model
            .meshes
            .iter()
            .map(|m| m.default_weights.clone())
            .collect(),
        visible_meshes: vec![true; rig.model.meshes.len()],
        include_set: false,
        toy_model: identity(),
    };
    let mut backend = VulkanBackend::new().unwrap();
    backend
        .upload_scene(&packed, rig.width, rig.height)
        .unwrap();
    let a = backend.render_frame(&draw).unwrap();
    let b = backend.render_frame(&draw).unwrap();
    assert_eq!(
        sha256_hex(&a.rgba),
        sha256_hex(&b.rgba),
        "twin renders must be bit-identical"
    );
    let (red, top) = metrics(&a);
    (sha256_hex(&a.rgba), red, top)
}

#[test]
#[ignore = "needs a Vulkan device and TOROGAO_RENDER3D_SKIN_FIXTURE"]
fn skin_neutral_identity_and_parameter_response() {
    let rig = rig();

    // Control: disabled == enabled-at-zero, bit for
    // bit. (Disabled is the pre-extension behaviour.)
    let (hash_off, _, _) = render(&rig, SkinSettings::default());
    let neutral = SkinSettings {
        enabled: true,
        ..SkinSettings::default()
    };
    let (hash_neutral, _, _) = render(&rig, neutral);
    assert_eq!(
        hash_off, hash_neutral,
        "enabled-at-zero must render bit-identical to disabled"
    );

    // Flush response: red mean strictly rises with
    // arousal across three steps.
    let mut reds = Vec::new();
    for arousal in [0.0, 0.5, 1.0] {
        let (_, red, _) = render(
            &rig,
            SkinSettings {
                enabled: true,
                arousal,
                ..SkinSettings::default()
            },
        );
        reds.push(red);
    }
    assert!(
        reds[0] < reds[1] && reds[1] < reds[2],
        "flush red response not monotonic: {reds:?}"
    );

    // Wetness response: the sheen raises the mask's
    // top-decile luminance. The probe isolates the
    // sheen term (wet_darken 0): the default block's
    // albedo darkening is a separate, also-specified
    // response that dominates whole-mask statistics
    // and would confound this measurement (lane
    // record, 2026-12-01: with the default darken the
    // top decile falls while the isolated sheen rises
    // monotonically).
    let (_, _, dry_top) = render(
        &rig,
        SkinSettings {
            enabled: true,
            wet_darken: 0.0,
            ..SkinSettings::default()
        },
    );
    let (_, _, wet_top) = render(
        &rig,
        SkinSettings {
            enabled: true,
            wetness: 1.0,
            wet_darken: 0.0,
            ..SkinSettings::default()
        },
    );
    assert!(
        wet_top > dry_top,
        "wet sheen did not raise top-decile luminance: dry {dry_top}, wet {wet_top}"
    );
}
