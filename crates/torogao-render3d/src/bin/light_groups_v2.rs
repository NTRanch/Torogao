//! Light-groups v2 gate: per-material reception
//! masks, proven against the same G1 toon parity
//! fixture as the v1 gate.
//!
//! Usage:
//!   render3d-light-groups-v2 --fixture DIR --out DIR
//!
//! The scene is the v1 gate's (same rig, energies,
//! tags: sun = group 1 "key", fill = group 2, ambient
//! = group 0). On top of it the harness authors
//! reception masks on the packet and proves:
//!   reception   hair refuses the key group: the key's
//!               whole contribution (diffuse, spec,
//!               rim, sheen — all sun-owned terms)
//!               vanishes on hair pixels and nowhere
//!               else. Ground truth is a second,
//!               independent mask arrangement (only
//!               hair receives the key) differenced
//!               against a no-key render: the two
//!               differences must agree per pixel and
//!               in their active-pixel support. The
//!               converse arrangement runs on the fill
//!               group with skin refusing.
//!   identities  with masks active, the v1 identities
//!               are re-proven: group passes sum to
//!               the full linear render, each pass
//!               equals its solo render, and a
//!               composite rebalance equals the
//!               re-render.
//!   census      the reception census is quiet on an
//!               honest masked packet, and two planted
//!               disagreements (one per direction) are
//!               each reported naming the light and
//!               the material class.
//! Tolerances are the v1 gate's: 3 LSB for sum-class
//! identities, 4 for rebalance — the quantization
//! bound of the 8-bit linear capture, with the
//! no-saturation witness asserted over every render.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, PackedScene, RenderBackend, RenderedFrame, pack_scene};
use torogao_render3d::compare::{Image, write_png};
use torogao_render3d::lightgroups::{
    CLASS_FACE, CLASS_GARMENT, CLASS_HAIR, CLASS_SKIN, LinearImage, SceneLight, WeightedPass,
    census_reception, composite, full_linear_scene, group_scene, set_reception, solo_scene,
};
use torogao_render3d::math::{Mat4, V3};
use torogao_render3d::model::load_model;
use torogao_render3d::setscene::{DirectionalLight, plate_rig_scene};
use torogao_render3d::toon::{ToonData, ToonImage, ToonSettings, ToonTextures};

/// Sum/attribution tolerance: 3 LSB of the 8-bit
/// linear capture (the v1 gate's bound).
const TOL_SUM: f64 = 3.0 / 255.0;
/// Rebalance tolerance: 4 LSB (the v1 gate's bound).
const TOL_REBALANCE: f64 = 4.0 / 255.0;
/// A difference pixel counts as active above 2 LSB —
/// clear of the honest quantization noise floor (the
/// v1 identities measure at most 1 LSB), low enough
/// to catch any real contribution in this rig.
const SUPPORT_THRESHOLD: f32 = 2.0 / 255.0;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn vec3(value: &serde_json::Value) -> [f64; 3] {
    let a = value.as_array().expect("manifest vector");
    [
        a[0].as_f64().expect("manifest vector x"),
        a[1].as_f64().expect("manifest vector y"),
        a[2].as_f64().expect("manifest vector z"),
    ]
}

fn vec3f(value: &serde_json::Value) -> [f32; 3] {
    let v = vec3(value);
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalized(a: [f64; 3]) -> [f64; 3] {
    let len = dot(a, a).sqrt();
    [a[0] / len, a[1] / len, a[2] / len]
}

/// World -> camera view matrix (the v1 harness's
/// construction, from the manifest camera).
fn view_matrix(eye: [f64; 3], target: [f64; 3], up: [f64; 3]) -> Mat4 {
    let forward = normalized(sub(target, eye));
    let right = normalized(cross(forward, up));
    let true_up = cross(right, forward);
    Mat4::from_rows([
        [right[0], right[1], right[2], -dot(right, eye)],
        [true_up[0], true_up[1], true_up[2], -dot(true_up, eye)],
        [-forward[0], -forward[1], -forward[2], dot(forward, eye)],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// Render one scene variant on a fresh backend (the
/// v1 pattern: one upload per variant).
fn render_variant(
    scene: &PackedScene,
    draw: &DrawFrame,
    w: u32,
    h: u32,
) -> Result<RenderedFrame, String> {
    let mut backend = VulkanBackend::new().map_err(|e| e.to_string())?;
    backend
        .upload_scene(scene, w, h)
        .map_err(|e| e.to_string())?;
    backend.render_frame(draw).map_err(|e| e.to_string())
}

/// Render a packet's full linear variant and add
/// its saturated pixels to the running witness.
fn render_counted(
    scene: &PackedScene,
    draw: &DrawFrame,
    w: u32,
    h: u32,
    saturated: &mut u64,
) -> Result<LinearImage, String> {
    let frame = render_variant(&full_linear_scene(scene), draw, w, h)?;
    *saturated += saturated_pixels(&frame);
    Ok(LinearImage::from_rendered(&frame))
}

fn saturated_pixels(frame: &RenderedFrame) -> u64 {
    let mut count = 0_u64;
    for px in frame.rgba.chunks_exact(4) {
        if px[0] == 255 || px[1] == 255 || px[2] == 255 {
            count += 1;
        }
    }
    count
}

/// Per-pixel active support of a difference image:
/// a pixel is active when any RGB channel clears the
/// threshold.
fn active_support(img: &LinearImage) -> Vec<bool> {
    img.rgba
        .chunks_exact(4)
        .map(|px| px.iter().take(3).any(|v| v.abs() > SUPPORT_THRESHOLD))
        .collect()
}

/// (active pixels in a, active in b, pixels where the
/// two supports disagree).
fn support_compare(a: &LinearImage, b: &LinearImage) -> (u64, u64, u64) {
    let sa = active_support(a);
    let sb = active_support(b);
    let mut count_a = 0_u64;
    let mut count_b = 0_u64;
    let mut disagree = 0_u64;
    for (x, y) in sa.iter().zip(&sb) {
        count_a += u64::from(*x);
        count_b += u64::from(*y);
        disagree += u64::from(x != y);
    }
    (count_a, count_b, disagree)
}

/// A difference image clamped at zero, for display
/// artefacts (differences carry small negative noise;
/// the display transform is a viewing step only).
fn clamped(img: &LinearImage) -> Result<LinearImage, String> {
    let rgba = img.rgba.iter().map(|v| v.max(0.0)).collect();
    LinearImage::new(img.width, img.height, rgba).map_err(|e| e.to_string())
}

struct Gate {
    failures: Vec<String>,
}

impl Gate {
    fn check(&mut self, name: &str, ok: bool, detail: String) {
        println!("[{}] {name}: {detail}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            self.failures.push(name.to_string());
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let fixture = PathBuf::from(
        arg_value(&args, "--fixture")
            .ok_or("usage: render3d-light-groups-v2 --fixture DIR --out DIR")?,
    );
    let out = PathBuf::from(arg_value(&args, "--out").ok_or("--out DIR is required")?);
    let manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(fixture.join("manifest.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let glb_path = fixture.join(manifest["glb"].as_str().ok_or("manifest glb")?);
    let bytes = std::fs::read(&glb_path).map_err(|e| e.to_string())?;
    let model = load_model(&bytes).map_err(|e| e.to_string())?;

    let tex = |name: &str| -> Result<ToonImage, String> {
        let entry = &manifest["textures"][name];
        let file = entry["file"].as_str().ok_or("texture file")?;
        let width = entry["width"].as_u64().ok_or("texture width")? as u32;
        let height = entry["height"].as_u64().ok_or("texture height")? as u32;
        ToonImage::load_rgba(&fixture.join(file), width, height).map_err(|e| e.to_string())
    };
    let head = &manifest["head"];
    let toon = ToonData {
        textures: ToonTextures {
            packed: tex("packed")?,
            ramp: tex("ramp")?,
            face_sdf: tex("face_sdf")?,
            sphere: tex("sphere")?,
            params: None,
        },
        settings: ToonSettings {
            head_joint: head["joint_index"].as_i64().ok_or("head joint")? as i32,
            head_forward_local: vec3f(&head["forward_local"]),
            head_right_local: vec3f(&head["right_local"]),
            ..ToonSettings::default()
        },
    };
    toon.validate().map_err(|e| e.to_string())?;

    let camera = &manifest["camera_gltf"];
    let view = view_matrix(
        vec3(&camera["eye"]),
        vec3(&camera["target"]),
        vec3(&camera["up"]),
    );
    let mut scene = plate_rig_scene(view.inverse());
    let lights = &manifest["lights"];
    let sun = vec3(&lights["sun_to_light_gltf"]);
    let fill = vec3(&lights["fill_to_light_gltf"]);
    // The v1 gate's rig, unchanged: the fixture's
    // declared directions, energies scaled into the
    // capture's [0, 1].
    scene.sun = DirectionalLight {
        to_light: V3::new(sun[0], sun[1], sun[2]),
        energy: 0.20,
    };
    scene.fill = DirectionalLight {
        to_light: V3::new(fill[0], fill[1], fill[2]),
        energy: 0.07,
    };
    scene.world = [0.08, 0.075, 0.10];

    let mut packed = pack_scene(&model, &scene);
    packed.toon = Some(toon);
    packed.sun_group = 1;
    packed.fill_group = 2;
    let width = manifest["render"]["width"].as_u64().ok_or("render width")? as u32;
    let height = manifest["render"]["height"]
        .as_u64()
        .ok_or("render height")? as u32;

    let identity = Mat4::from_rows([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let draw = DrawFrame {
        jiggle_offsets: None,
        frame: 0,
        joint_matrices: (0..model.skin.joints.len())
            .map(|_| identity.to_f32_cols())
            .collect(),
        mesh_weights: model
            .meshes
            .iter()
            .map(|m| m.default_weights.clone())
            .collect(),
        visible_meshes: vec![true; model.meshes.len()],
        include_set: false,
        toy_model: identity,
    };

    let mut gate = Gate {
        failures: Vec::new(),
    };
    let set = |scene: &mut PackedScene, class: u8, group: u8, on: bool| {
        set_reception(scene, class, group, on).map_err(|e| e.to_string())
    };

    // -- Mask arrangements ---------------------------
    // A: hair refuses the key group (1); every other
    // class receives it.
    let mut hair_refuses_key = packed.clone();
    set(&mut hair_refuses_key, CLASS_HAIR, 1, false)?;
    // B: only hair receives the key group — skin,
    // face and garment refuse it. (The fixture paints
    // ids 0..3 only; unnamed ids never occur.)
    let mut key_on_hair_only = packed.clone();
    for class in [CLASS_SKIN, CLASS_FACE, CLASS_GARMENT] {
        set(&mut key_on_hair_only, class, 1, false)?;
    }
    // C: skin refuses the fill group (2); hair (and
    // the rest) receive it — the converse arrangement.
    let mut skin_refuses_fill = packed.clone();
    set(&mut skin_refuses_fill, CLASS_SKIN, 2, false)?;
    // D: only skin receives the fill group.
    let mut fill_on_skin_only = packed.clone();
    for class in [CLASS_FACE, CLASS_HAIR, CLASS_GARMENT] {
        set(&mut fill_on_skin_only, class, 2, false)?;
    }

    // -- Census --------------------------------------
    // The expectation table is authored here, from
    // the arrangements above, independently of the
    // packet's table.
    let expected_masked = [
        (CLASS_HAIR, SceneLight::Sun, false),
        (CLASS_SKIN, SceneLight::Sun, true),
        (CLASS_FACE, SceneLight::Sun, true),
        (CLASS_GARMENT, SceneLight::Sun, true),
        (CLASS_HAIR, SceneLight::Fill, true),
        (CLASS_SKIN, SceneLight::Fill, true),
    ];
    let honest = census_reception(&hair_refuses_key, &expected_masked);
    gate.check(
        "census-reception-clean",
        honest.is_empty(),
        format!("{} mismatch(es) on the honest masked packet", honest.len()),
    );

    // Positive control, direction one: the packet is
    // planted so hair ACCEPTS the sun (the mask bit is
    // flipped back); the expectation still says hair
    // refuses it. The census must name sun + hair.
    let mut planted_accept = hair_refuses_key.clone();
    set(&mut planted_accept, CLASS_HAIR, 1, true)?;
    let found = census_reception(&planted_accept, &expected_masked);
    let trips_one = found.len() == 1
        && found[0].light == SceneLight::Sun
        && found[0].class == CLASS_HAIR
        && found[0].subscribed
        && !found[0].expected;
    gate.check(
        "control-census-names-accept",
        trips_one,
        format!("planted hair-accepts-sun: census reports {found:?}"),
    );

    // Positive control, direction two: the honest
    // packet subscribes skin to the fill; the
    // expectation is planted to say skin refuses it.
    // The census must name fill + skin.
    let expected_planted = [
        (CLASS_SKIN, SceneLight::Fill, false),
        (CLASS_HAIR, SceneLight::Fill, true),
    ];
    let found = census_reception(&packed, &expected_planted);
    let trips_two = found.len() == 1
        && found[0].light == SceneLight::Fill
        && found[0].class == CLASS_SKIN
        && found[0].subscribed
        && !found[0].expected;
    gate.check(
        "control-census-names-refusal",
        trips_two,
        format!("planted skin-refuses-fill expectation: census reports {found:?}"),
    );

    // -- Renders -------------------------------------
    let mut saturated = 0_u64;
    let full = render_counted(&packed, &draw, width, height, &mut saturated)?;
    let mut nokey_packet = packed.clone();
    nokey_packet.sun[3] = 0.0;
    let nokey = render_counted(&nokey_packet, &draw, width, height, &mut saturated)?;
    let mut nofill_packet = packed.clone();
    nofill_packet.fill[3] = 0.0;
    let nofill = render_counted(&nofill_packet, &draw, width, height, &mut saturated)?;
    let hair_refuses_f = render_counted(&hair_refuses_key, &draw, width, height, &mut saturated)?;
    let key_on_hair_f = render_counted(&key_on_hair_only, &draw, width, height, &mut saturated)?;
    let skin_refuses_f = render_counted(&skin_refuses_fill, &draw, width, height, &mut saturated)?;
    let fill_on_skin_f = render_counted(&fill_on_skin_only, &draw, width, height, &mut saturated)?;

    // -- Reception identities ------------------------
    // What hair's refusal removed from the full frame
    // must be exactly what the key contributes to hair
    // alone (arrangement B minus the no-key render).
    let removed_key = full.sub(&hair_refuses_f).map_err(|e| e.to_string())?;
    let key_on_hair = key_on_hair_f.sub(&nokey).map_err(|e| e.to_string())?;
    let recv_key_delta = removed_key
        .max_abs_delta(&key_on_hair)
        .map_err(|e| e.to_string())?;
    let (sup_a, sup_b, sup_dis) = support_compare(&removed_key, &key_on_hair);
    gate.check(
        "reception-key-off-hair",
        recv_key_delta <= TOL_SUM && sup_dis == 0 && sup_a > 0,
        format!(
            "full-minus-refused vs key-on-hair-only: max delta {recv_key_delta:.5} (tol {TOL_SUM:.5}); active pixels {sup_a} vs {sup_b}, support disagreements {sup_dis}"
        ),
    );

    // The converse: what skin's refusal of the fill
    // removed must be exactly the fill's contribution
    // to skin alone.
    let removed_fill = full.sub(&skin_refuses_f).map_err(|e| e.to_string())?;
    let fill_on_skin = fill_on_skin_f.sub(&nofill).map_err(|e| e.to_string())?;
    let recv_fill_delta = removed_fill
        .max_abs_delta(&fill_on_skin)
        .map_err(|e| e.to_string())?;
    let (sup_c, sup_d, sup_dis2) = support_compare(&removed_fill, &fill_on_skin);
    gate.check(
        "reception-fill-off-skin",
        recv_fill_delta <= TOL_SUM && sup_dis2 == 0 && sup_c > 0,
        format!(
            "full-minus-refused vs fill-on-skin-only: max delta {recv_fill_delta:.5} (tol {TOL_SUM:.5}); active pixels {sup_c} vs {sup_d}, support disagreements {sup_dis2}"
        ),
    );

    // -- V1 identities with masks active -------------
    let masked = &hair_refuses_key;
    let mfull_f = render_variant(&full_linear_scene(masked), &draw, width, height)?;
    saturated += saturated_pixels(&mfull_f);
    let mfull = LinearImage::from_rendered(&mfull_f);
    let mut mpasses = Vec::new();
    for group in [0_u8, 1, 2] {
        let pass_scene = group_scene(masked, group).map_err(|e| e.to_string())?;
        let f = render_variant(&pass_scene, &draw, width, height)?;
        saturated += saturated_pixels(&f);
        mpasses.push(LinearImage::from_rendered(&f));
    }
    let msolo_sun_f = render_variant(&solo_scene(masked, SceneLight::Sun), &draw, width, height)?;
    saturated += saturated_pixels(&msolo_sun_f);
    let msolo_sun = LinearImage::from_rendered(&msolo_sun_f);
    let msolo_fill_f = render_variant(&solo_scene(masked, SceneLight::Fill), &draw, width, height)?;
    saturated += saturated_pixels(&msolo_fill_f);
    let msolo_fill = LinearImage::from_rendered(&msolo_fill_f);

    let msum = composite(&[
        WeightedPass {
            group: 0,
            gain: 1.0,
            pass: &mpasses[0],
        },
        WeightedPass {
            group: 1,
            gain: 1.0,
            pass: &mpasses[1],
        },
        WeightedPass {
            group: 2,
            gain: 1.0,
            pass: &mpasses[2],
        },
    ])
    .map_err(|e| e.to_string())?;
    let msum_max = msum.max_abs_delta(&mfull).map_err(|e| e.to_string())?;
    gate.check(
        "masked-sum-identity",
        msum_max <= TOL_SUM,
        format!("masked passes sum vs masked full: max delta {msum_max:.5}, tol {TOL_SUM:.5}"),
    );
    let mattr1 = mpasses[1]
        .max_abs_delta(&msolo_sun)
        .map_err(|e| e.to_string())?;
    let mattr2 = mpasses[2]
        .max_abs_delta(&msolo_fill)
        .map_err(|e| e.to_string())?;
    gate.check(
        "masked-attribution-identity",
        mattr1 <= TOL_SUM && mattr2 <= TOL_SUM,
        format!(
            "masked key pass vs masked solo sun {mattr1:.5}, fill vs solo fill {mattr2:.5}, tol {TOL_SUM:.5}"
        ),
    );

    let mrebal = composite(&[
        WeightedPass {
            group: 0,
            gain: 1.0,
            pass: &mpasses[0],
        },
        WeightedPass {
            group: 1,
            gain: 0.5,
            pass: &mpasses[1],
        },
        WeightedPass {
            group: 2,
            gain: 1.0,
            pass: &mpasses[2],
        },
    ])
    .map_err(|e| e.to_string())?;
    let mut mtruth_scene = full_linear_scene(masked);
    mtruth_scene.sun[3] *= 0.5;
    let mtruth_f = render_variant(&mtruth_scene, &draw, width, height)?;
    saturated += saturated_pixels(&mtruth_f);
    let mtruth = LinearImage::from_rendered(&mtruth_f);
    let mreb = mrebal.max_abs_delta(&mtruth).map_err(|e| e.to_string())?;
    gate.check(
        "masked-rebalance-key-half",
        mreb <= TOL_REBALANCE,
        format!(
            "masked composite(key x0.5) vs masked re-render: max delta {mreb:.5}, tol {TOL_REBALANCE:.5}"
        ),
    );

    gate.check(
        "no-saturation",
        saturated == 0,
        format!("{saturated} captured pixel(s) at 255 across the v2 gate renders"),
    );

    // -- Artefacts -----------------------------------
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let write = |name: &str, image: &Image| -> Result<(), String> {
        write_png(&out.join(name), image).map_err(|e| e.to_string())
    };
    write(
        "full_masked_hair_refuses_key.png",
        &mfull.to_display_image(),
    )?;
    write(
        "key_on_hair_only.png",
        &clamped(&key_on_hair)?.to_display_image(),
    )?;
    write(
        "fill_on_skin_only.png",
        &clamped(&fill_on_skin)?.to_display_image(),
    )?;

    let report = serde_json::json!({
        "gate": "light-groups-reception-v2",
        "fixture": fixture.display().to_string(),
        "rig": {"sun_energy": 0.20, "fill_energy": 0.07, "world": [0.08, 0.075, 0.10]},
        "groups": {"0": "ambient", "1": "key (sun)", "2": "fill"},
        "arrangements": {
            "A": "hair refuses group 1",
            "B": "only hair receives group 1",
            "C": "skin refuses group 2",
            "D": "only skin receives group 2",
        },
        "tolerances": {"sum": TOL_SUM, "rebalance": TOL_REBALANCE, "support_threshold": SUPPORT_THRESHOLD},
        "saturated_pixels": saturated,
        "reception_key_delta": recv_key_delta,
        "reception_key_support": {"removed": sup_a, "ground_truth": sup_b, "disagreements": sup_dis},
        "reception_fill_delta": recv_fill_delta,
        "reception_fill_support": {"removed": sup_c, "ground_truth": sup_d, "disagreements": sup_dis2},
        "masked_sum_max_delta": msum_max,
        "masked_attribution_max_delta": {"key": mattr1, "fill": mattr2},
        "masked_rebalance_max_delta": mreb,
        "failures": gate.failures,
    });
    std::fs::write(
        out.join("report.json"),
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("wrote {}", out.display());
    if gate.failures.is_empty() {
        println!("LIGHT-GROUPS V2 GATE: PASS");
        Ok(())
    } else {
        Err(format!("LIGHT-GROUPS V2 GATE: FAIL ({:?})", gate.failures))
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("render3d-light-groups-v2: {detail}");
            ExitCode::FAILURE
        }
    }
}
