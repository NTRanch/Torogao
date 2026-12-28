//! Light-groups gate: render the G1 toon parity
//! fixture's passes and prove the decomposition against
//! synthetic ground truth.
//!
//! Usage:
//!   render3d-light-groups --fixture DIR --out DIR
//!
//! Ground truth is by construction: the fixture rig's
//! two lights are tagged into two groups (sun = key,
//! fill = fill) and the ambient wash is group 0, so
//! every identity below has an independently built
//! right-hand side:
//!   sum          group passes sum to the full linear
//!                render;
//!   attribution  each group's pass equals the solo
//!                render(s) of the light(s) the
//!                expectation assigns to it (solo
//!                renders select by identity, not tag);
//!   rebalance    a composite with a group's gain
//!                changed equals a re-render with that
//!                group's energies scaled by the gain;
//!   census       a planted mis-tag (fill tagged as
//!                key) is reported by name, and the
//!                attribution identity trips on it.
//! The rig's energies are scaled down from the
//! fixture's declared values so every linear value
//! lands inside the 8-bit capture's [0, 1] (ratios
//! preserved); the gate asserts no captured pixel
//! saturated, so the tolerance is the quantization
//! bound, not a fudge: each captured value is within
//! half an LSB of the true linear value, so a three-
//! pass sum vs one render differs by at most 2 LSB;
//! the gate allows 3 (4 for rebalance, where a doubled
//! pass doubles its own quantization error).

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, PackedScene, RenderBackend, RenderedFrame, pack_scene};
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::lightgroups::{
    AMBIENT_GROUP, LinearImage, SceneLight, WeightedPass, census_tags, composite,
    full_linear_scene, group_scene, solo_scene,
};
use torogao_render3d::math::{Mat4, V3};
use torogao_render3d::model::load_model;
use torogao_render3d::setscene::{DirectionalLight, plate_rig_scene};
use torogao_render3d::toon::{ToonData, ToonImage, ToonSettings, ToonTextures};

/// Sum/attribution tolerance: 3 LSB of the 8-bit
/// linear capture (see the module doc).
const TOL_SUM: f64 = 3.0 / 255.0;
/// Rebalance tolerance: 4 LSB (a doubled pass doubles
/// its quantization error).
const TOL_REBALANCE: f64 = 4.0 / 255.0;
/// The planted mis-tag must trip attribution clear of
/// both the sum tolerance and the measured noise floor
/// (CONTROL_NOISE_MULTIPLE x the largest honest
/// identity delta). The trip magnitude is bounded by
/// the mis-tagged light's own peak contribution, so an
/// absolute margin over the tolerance would be a
/// miscalibrated demand, not a stronger gate: what
/// "caught, not silently absorbed" means is that the
/// corrupted comparison fails the identity the honest
/// comparison passes.
const CONTROL_NOISE_MULTIPLE: f64 = 5.0;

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

/// World -> camera view matrix (the toon-still
/// harness's construction, from the manifest camera).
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
/// toon-still pattern: one upload per variant keeps
/// each variant's packets exactly as constructed).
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

/// Count captured pixels with any RGB byte at 255 —
/// in a linear pass those may be clipped larger
/// values, which would void the identities.
fn saturated_pixels(frame: &RenderedFrame) -> u64 {
    let mut count = 0_u64;
    for px in frame.rgba.chunks_exact(4) {
        if px[0] == 255 || px[1] == 255 || px[2] == 255 {
            count += 1;
        }
    }
    count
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
            .ok_or("usage: render3d-light-groups --fixture DIR --out DIR")?,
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
    // The gate rig: the fixture's declared directions,
    // energies scaled so every linear value lands in
    // the capture's [0, 1] (module doc). Ratios of the
    // declared rig are preserved approximately; the
    // identities hold for any energies, so the scale
    // is a capture constraint, not a shading choice.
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
    // The gate's tags: sun is the key (group 1), fill
    // its own group (2); the ambient wash is group 0
    // by definition. The expectation table below is
    // authored from the manifest rig, independently
    // of these assignments.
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
    let expected = [(SceneLight::Sun, 1), (SceneLight::Fill, 2)];

    // Census, honest packet: the tags match the
    // expectation table.
    let honest = census_tags(&packed, &expected);
    gate.check(
        "census-clean",
        honest.is_empty(),
        format!("{} mismatch(es) on the honest packet", honest.len()),
    );

    // -- Renders --------------------------------------
    let full_scene = full_linear_scene(&packed);
    let full_a = render_variant(&full_scene, &draw, width, height)?;
    let full_b = render_variant(&full_scene, &draw, width, height)?;
    let hash_a = sha256_hex(&full_a.rgba);
    let hash_b = sha256_hex(&full_b.rgba);
    gate.check(
        "determinism",
        hash_a == hash_b,
        format!("twin full-linear renders: {hash_a} vs {hash_b}"),
    );

    let pass0_scene = group_scene(&packed, AMBIENT_GROUP).map_err(|e| e.to_string())?;
    let pass1_scene = group_scene(&packed, 1).map_err(|e| e.to_string())?;
    let pass2_scene = group_scene(&packed, 2).map_err(|e| e.to_string())?;
    let pass0_f = render_variant(&pass0_scene, &draw, width, height)?;
    let pass1_f = render_variant(&pass1_scene, &draw, width, height)?;
    let pass2_f = render_variant(&pass2_scene, &draw, width, height)?;
    let solo_sun_f = render_variant(&solo_scene(&packed, SceneLight::Sun), &draw, width, height)?;
    let solo_fill_f = render_variant(&solo_scene(&packed, SceneLight::Fill), &draw, width, height)?;

    // Rebalance ground truths: re-renders with the
    // group's energies scaled, in linear mode.
    let mut truth_half_key = full_scene.clone();
    truth_half_key.sun[3] *= 0.5;
    let truth_half_f = render_variant(&truth_half_key, &draw, width, height)?;
    let mut truth_double_fill = full_scene.clone();
    truth_double_fill.fill[3] *= 2.0;
    let truth_double_f = render_variant(&truth_double_fill, &draw, width, height)?;

    // Saturation witness over every render the
    // identities consume.
    let mut saturated = 0_u64;
    for frame in [
        &full_a,
        &pass0_f,
        &pass1_f,
        &pass2_f,
        &solo_sun_f,
        &solo_fill_f,
        &truth_half_f,
        &truth_double_f,
    ] {
        saturated += saturated_pixels(frame);
    }
    gate.check(
        "no-saturation",
        saturated == 0,
        format!("{saturated} captured pixel(s) at 255 across the gate renders"),
    );

    let full = LinearImage::from_rendered(&full_a);
    let pass0 = LinearImage::from_rendered(&pass0_f);
    let pass1 = LinearImage::from_rendered(&pass1_f);
    let pass2 = LinearImage::from_rendered(&pass2_f);
    let solo_sun = LinearImage::from_rendered(&solo_sun_f);
    let solo_fill = LinearImage::from_rendered(&solo_fill_f);
    println!("full-linear max value: {:.4}", full.max_value());

    // -- Identities -----------------------------------
    let summed = composite(&[
        WeightedPass {
            group: 0,
            gain: 1.0,
            pass: &pass0,
        },
        WeightedPass {
            group: 1,
            gain: 1.0,
            pass: &pass1,
        },
        WeightedPass {
            group: 2,
            gain: 1.0,
            pass: &pass2,
        },
    ])
    .map_err(|e| e.to_string())?;
    let sum_max = summed.max_abs_delta(&full).map_err(|e| e.to_string())?;
    let sum_mean = summed.mean_abs_delta(&full).map_err(|e| e.to_string())?;
    gate.check(
        "sum-identity",
        sum_max <= TOL_SUM,
        format!("max delta {sum_max:.5}, mean {sum_mean:.6}, tol {TOL_SUM:.5}"),
    );

    let attr1 = pass1.max_abs_delta(&solo_sun).map_err(|e| e.to_string())?;
    let attr2 = pass2.max_abs_delta(&solo_fill).map_err(|e| e.to_string())?;
    gate.check(
        "attribution-identity",
        attr1 <= TOL_SUM && attr2 <= TOL_SUM,
        format!("key vs solo sun {attr1:.5}, fill vs solo fill {attr2:.5}, tol {TOL_SUM:.5}"),
    );

    let rebal_half = composite(&[
        WeightedPass {
            group: 0,
            gain: 1.0,
            pass: &pass0,
        },
        WeightedPass {
            group: 1,
            gain: 0.5,
            pass: &pass1,
        },
        WeightedPass {
            group: 2,
            gain: 1.0,
            pass: &pass2,
        },
    ])
    .map_err(|e| e.to_string())?;
    let truth_half = LinearImage::from_rendered(&truth_half_f);
    let reb1 = rebal_half
        .max_abs_delta(&truth_half)
        .map_err(|e| e.to_string())?;
    gate.check(
        "rebalance-key-half",
        reb1 <= TOL_REBALANCE,
        format!("composite(key x0.5) vs re-render: max delta {reb1:.5}, tol {TOL_REBALANCE:.5}"),
    );

    let rebal_double = composite(&[
        WeightedPass {
            group: 0,
            gain: 1.0,
            pass: &pass0,
        },
        WeightedPass {
            group: 1,
            gain: 1.0,
            pass: &pass1,
        },
        WeightedPass {
            group: 2,
            gain: 2.0,
            pass: &pass2,
        },
    ])
    .map_err(|e| e.to_string())?;
    let truth_double = LinearImage::from_rendered(&truth_double_f);
    let reb2 = rebal_double
        .max_abs_delta(&truth_double)
        .map_err(|e| e.to_string())?;
    gate.check(
        "rebalance-fill-double",
        reb2 <= TOL_REBALANCE,
        format!("composite(fill x2) vs re-render: max delta {reb2:.5}, tol {TOL_REBALANCE:.5}"),
    );

    // -- Positive control: the planted mis-tag --------
    let mut corrupted = packed.clone();
    corrupted.fill_group = 1; // fill planted into the key group
    let found = census_tags(&corrupted, &expected);
    let census_trips = found.len() == 1
        && found[0].light == SceneLight::Fill
        && found[0].tagged == 1
        && found[0].expected == 2;
    gate.check(
        "control-census-names-mistag",
        census_trips,
        format!("planted fill->group1: census reports {found:?}"),
    );
    // Under the corrupted tags, group 1's pass contains
    // sun + fill; the expectation assigns only the sun
    // to group 1, so attribution against the solo sun
    // must fail the identity the honest tags pass.
    let corrupt_pass1_scene = group_scene(&corrupted, 1).map_err(|e| e.to_string())?;
    let corrupt_pass1_f = render_variant(&corrupt_pass1_scene, &draw, width, height)?;
    let corrupt_pass1 = LinearImage::from_rendered(&corrupt_pass1_f);
    let corrupt_delta = corrupt_pass1
        .max_abs_delta(&solo_sun)
        .map_err(|e| e.to_string())?;
    let control_threshold = TOL_SUM.max(CONTROL_NOISE_MULTIPLE * sum_max);
    gate.check(
        "control-attribution-trips",
        corrupt_delta > control_threshold,
        format!("corrupted group-1 pass vs solo sun: max delta {corrupt_delta:.5} (needs > {control_threshold:.5} = max(tol, {CONTROL_NOISE_MULTIPLE} x honest noise {sum_max:.5}))"),
    );

    // -- Artefacts ------------------------------------
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let write = |name: &str, image: &Image| -> Result<(), String> {
        write_png(&out.join(name), image).map_err(|e| e.to_string())
    };
    write("full_linear.png", &full.to_display_image())?;
    write("pass_group0_ambient.png", &pass0.to_display_image())?;
    write("pass_group1_key.png", &pass1.to_display_image())?;
    write("pass_group2_fill.png", &pass2.to_display_image())?;
    write("composite_key_half.png", &rebal_half.to_display_image())?;
    write(
        "composite_fill_double.png",
        &rebal_double.to_display_image(),
    )?;

    let report = serde_json::json!({
        "gate": "light-groups-synthetic-v1",
        "fixture": fixture.display().to_string(),
        "backend_note": "one Vulkan backend per variant render",
        "rig": {"sun_energy": 0.20, "fill_energy": 0.07, "world": [0.08, 0.075, 0.10]},
        "groups": {"0": "ambient", "1": "key (sun)", "2": "fill"},
        "tolerances": {"sum": TOL_SUM, "rebalance": TOL_REBALANCE},
        "determinism_sha256": hash_a,
        "saturated_pixels": saturated,
        "full_linear_max_value": full.max_value(),
        "sum_max_delta": sum_max,
        "sum_mean_delta": sum_mean,
        "attribution_max_delta": {"key": attr1, "fill": attr2},
        "rebalance_max_delta": {"key_half": reb1, "fill_double": reb2},
        "control_corrupt_delta": corrupt_delta,
        "control_threshold": control_threshold,
        "failures": gate.failures,
    });
    std::fs::write(
        out.join("report.json"),
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("wrote {}", out.display());
    if gate.failures.is_empty() {
        println!("LIGHT-GROUPS GATE: PASS");
        Ok(())
    } else {
        Err(format!("LIGHT-GROUPS GATE: FAIL ({:?})", gate.failures))
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("render3d-light-groups: {detail}");
            ExitCode::FAILURE
        }
    }
}
