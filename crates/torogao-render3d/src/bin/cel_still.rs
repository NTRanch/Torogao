//! Render one still of the cel proof fixture through
//! the Vulkan backend, under a frozen cel spec file:
//! the cel mode's still route (SK-0702 law, landed
//! 2026-12-24), in the still-bin family of `toon_still`
//! and `plain_still`.
//!
//! Usage:
//!   cel-still --spec FILE --out DIR
//!
//! The spec file is a `cel-spec/1` document: a `cel`
//! block (the frozen [`CelSpec`] — the same named
//! fields a human edits by hand and this API writes
//! through code; neither surface is a stub) plus a
//! `scene` block (single directional key, world
//! floor, camera, and the fixture subjects: primitive
//! ellipsoids, one per cel material).
//!
//! The render is construction-class proof, never a
//! deliverable: the bin censuses the delivered frame
//! mechanically and writes `census.json` beside the
//! PNGs. The census IS the gate (SK-0702 §9, in this
//! renderer's form):
//!   - distinct subject values == materials x bands
//!     + outline (10 for the 3x3 default fixture);
//!   - every band present in every material;
//!   - top-8 share of subject pixels >= 0.95;
//!   - the adjudicated segmented census (programme
//!     Phase 1): top-8 scoped per segment at the same
//!     bar, the melt gate global, band presence
//!     floored at 1% of subject pixels;
//!   - zero intermediate values: every observed
//!     value must claim an expected value under the
//!     assignment rule in `census` (a bijection
//!     within the measured mirror-vs-GPU display
//!     tolerance of 4 counts); an unassignable value
//!     is a melt, counted by name;
//!   - the rim/spec terms, when a subject authors
//!     them (the T-G3 follow-on census): one rim
//!     value per band and the spec value over the
//!     lit band join the expected set, so a frame
//!     missing its lit rim or its banded spec fails
//!     by name — the original fixture authors
//!     neither, and its census set stays bands + ink
//!     by construction;
//!   - the hull trap test: the same scene rendered
//!     with hulls off must not show a HIGHER lit-band
//!     share than with hulls on beyond tolerance —
//!     if the hull shadowed the subject (the Blender
//!     form of the trap), the lit share would
//!     collapse with hulls on. In this renderer the
//!     hull is drawn in the main pass only and never
//!     enters the shadow pass (backend record,
//!     vulkan.rs render loop); the test proves the
//!     property on the delivered pixels, not on the
//!     code's say-so.
//!
//! The frame renders TWICE with hulls on and both
//! SHA-256 hashes print: the D-1397 determinism
//! witness. The spec's stated raw_max is verified
//! against the fixture's measured vertex maximum
//! before any render: the gain discipline is data,
//! checked, not assumed.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use serde::Deserialize;

use torogao_render3d::backend::vulkan::VulkanBackend;
use torogao_render3d::backend::{DrawFrame, RenderBackend, RenderedFrame, pack_scene};
use torogao_render3d::cel::{CelSpec, band_colour};
use torogao_render3d::census::{FrameCensus, census_frame, census_frame_segmented};
use torogao_render3d::compare::{Image, sha256_hex, write_png};
use torogao_render3d::math::{Mat4, V3};
use torogao_render3d::model::{Material, Mesh, Model, Node, Skin};
use torogao_render3d::setscene::{DirectionalLight, display_transform_mirror, plate_rig_scene};
use torogao_render3d::toon::{ToonData, ToonImage, ToonParams, ToonSettings, ToonTextures};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

/// The scene half of a `cel-spec/1` document.
#[derive(Debug, Deserialize)]
struct CelSceneSpec {
    sun_to_light: [f64; 3],
    sun_energy: f32,
    world: [f32; 3],
    camera_eye: [f64; 3],
    camera_target: [f64; 3],
    camera_up: [f64; 3],
    width: u32,
    height: u32,
    subjects: Vec<CelSubject>,
}

/// One fixture subject: a primitive ellipsoid proxy
/// (body / head / hair-cap class) wearing one cel
/// material, by index into the spec's materials.
#[derive(Debug, Deserialize)]
struct CelSubject {
    name: String,
    center: [f32; 3],
    radii: [f32; 3],
    material: usize,
    /// Authored rim colour (linear RGB) for this
    /// subject's material: the rim band then adds
    /// light, and the census expects the rim values.
    /// Absent (or black) = the original fixture's
    /// construction, where the rim band runs and adds
    /// exactly zero.
    #[serde(default)]
    rim_color: Option<[f32; 3]>,
    /// Authored packed spec mask (0..=255) for this
    /// subject: nonzero lets the banded specular fire,
    /// and the census expects it over the lit band.
    /// Absent = mask 0 (specular absent, the law's
    /// other lawful state).
    #[serde(default)]
    spec_mask: Option<u8>,
}

#[derive(Debug, Deserialize)]
struct CelFile {
    format: String,
    cel: CelSpec,
    scene: CelSceneSpec,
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

/// World -> camera view matrix (glTF space), the
/// still-bin family's shared construction.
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

fn identity() -> Mat4 {
    Mat4::from_rows([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// One ellipsoid mesh (lat/long grid, gradient
/// normals), authored from the subject and its cel
/// material: COLOR_0 carries the base colour as paint
/// and alpha 1 (full A4 outline width factor);
/// TEXCOORD_1 is constant at the material's packed
/// texel, so the packed sample reads this subject's
/// material ID everywhere.
fn ellipsoid_mesh(subject: &CelSubject, node: usize, base: [f32; 3], packed_uv: [f32; 2]) -> Mesh {
    const LAT: usize = 24;
    const LON: usize = 32;
    let [cx, cy, cz] = subject.center;
    let [rx, ry, rz] = subject.radii;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    for lat in 0..=LAT {
        let phi = std::f32::consts::PI * (lat as f32) / (LAT as f32);
        for lon in 0..=LON {
            let theta = 2.0 * std::f32::consts::PI * (lon as f32) / (LON as f32);
            let dir = [phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin()];
            positions.push([cx + dir[0] * rx, cy + dir[1] * ry, cz + dir[2] * rz]);
            // Ellipsoid gradient normal.
            let g = [dir[0] / rx, dir[1] / ry, dir[2] / rz];
            let len = (g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt();
            normals.push([g[0] / len, g[1] / len, g[2] / len]);
        }
    }
    let row = LON + 1;
    let mut indices = Vec::new();
    for lat in 0..LAT {
        for lon in 0..LON {
            let a = (lat * row + lon) as u32;
            let b = a + 1;
            let c = a + row as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    let count = positions.len();
    Mesh {
        name: subject.name.clone(),
        node,
        material: node,
        color0: vec![[base[0], base[1], base[2], 1.0]; count],
        color1: vec![[0.0; 4]; count],
        has_color1: false,
        texcoord0: vec![[0.0, 0.0]; count],
        texcoord1: vec![packed_uv; count],
        has_texcoord1: true,
        texcoord2: vec![[0.0, 0.0]; count],
        has_texcoord2: false,
        toon_normal: vec![[0.0; 4]; count],
        has_toon_normal: false,
        outline_normal: normals.clone(),
        control: vec![torogao_render3d::bakeset::NEUTRAL_CONTROL; count],
        has_control: false,
        joints: vec![[0, 0, 0, 0]; count],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; count],
        indices,
        targets: Vec::new(),
        target_names: Vec::new(),
        default_weights: Vec::new(),
        positions,
        normals,
    }
}

/// The fixture model: one ellipsoid per subject, one
/// glTF material per subject (white factor — the
/// paint carries the base colour), one root joint.
fn fixture_model(file: &CelFile) -> Model {
    let n = file.scene.subjects.len();
    let mut meshes = Vec::with_capacity(n);
    let mut nodes = Vec::with_capacity(n);
    let mut materials = Vec::with_capacity(n);
    for (i, subject) in file.scene.subjects.iter().enumerate() {
        let material = &file.cel.materials[subject.material];
        // Packed texel i of the fixture's packed
        // texture (see fixture_toon): u at its centre.
        let uv = [(i as f32 + 0.5) / (n as f32), 0.5];
        meshes.push(ellipsoid_mesh(subject, i, material.base, uv));
        nodes.push(Node {
            name: subject.name.clone(),
            parent: None,
            children: Vec::new(),
            local: identity(),
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            mesh: Some(i),
        });
        materials.push(Material {
            name: material.name.clone(),
            base_color: [1.0; 4],
            metallic: 0.0,
            roughness: 0.85,
            double_sided: true,
            alpha_overlay: false,
            base_color_image: None,
            albedo_slot: None,
        });
    }
    Model {
        meshes,
        nodes,
        skin: Skin {
            name: String::new(),
            joints: vec![0],
            inverse_bind: vec![identity()],
        },
        materials,
        albedos: Vec::new(),
    }
}

/// The fixture's master rim strength (toon0.w): the
/// one value both the fixture's `ToonSettings` and
/// the census's expected rim values derive from.
const FIXTURE_RIM_STRENGTH: f32 = 0.35;

/// The fixture's toon contract textures. The packed
/// texture is one texel per subject: AO 1, spec mask
/// as authored (0 = specular absent — the banded
/// path is gated by the mask, per the law), metal 0,
/// alpha = the subject's material ID in 1/15 steps.
/// Ramp/face/sphere are contract-shape dummies the
/// cel branch never samples.
fn fixture_toon(file: &CelFile, outline_width_m: f32) -> Result<ToonData, String> {
    let n = file.scene.subjects.len();
    let mut packed = Vec::with_capacity(n * 4);
    for subject in &file.scene.subjects {
        packed.extend_from_slice(&[
            255,
            subject.spec_mask.unwrap_or(0),
            0,
            (subject.material * 17) as u8,
        ]);
    }
    let mut params = ToonParams::default();
    for e in params.entries.iter_mut() {
        // The fixture's rim colour is black unless a
        // subject authors one: the rim band runs
        // (rim_size default) and adds exactly zero,
        // keeping the census set at bands + ink by
        // construction.
        e.rim_color = [0.0, 0.0, 0.0];
    }
    for subject in &file.scene.subjects {
        if let Some(rim) = subject.rim_color {
            params.entries[subject.material].rim_color = rim;
        }
    }
    Ok(ToonData {
        textures: ToonTextures {
            packed: ToonImage::new(n as u32, 1, packed).map_err(|e| e.to_string())?,
            ramp: ToonImage::solid(256, 32, [255, 255, 255, 255]).map_err(|e| e.to_string())?,
            face_sdf: ToonImage::solid(4, 4, [128, 0, 0, 0]).map_err(|e| e.to_string())?,
            sphere: ToonImage::solid(4, 4, [255, 255, 255, 255]).map_err(|e| e.to_string())?,
            params: Some(params.to_image().map_err(|e| e.to_string())?),
        },
        settings: ToonSettings {
            head_joint: -1,
            outline_width_m,
            rim_strength: FIXTURE_RIM_STRENGTH,
            ..ToonSettings::default()
        },
    })
}

/// A subject authors a lit rim when it names a
/// non-black rim colour (black adds exactly zero —
/// the original fixture's construction).
fn rim_authored(subject: &CelSubject) -> Option<[f32; 3]> {
    subject.rim_color.filter(|c| *c != [0.0, 0.0, 0.0])
}

/// A subject authors a lit spec when it names a
/// nonzero spec mask; the return is the mask as the
/// shader's packed sample reads it (byte / 255).
fn spec_authored(subject: &CelSubject) -> Option<f32> {
    subject
        .spec_mask
        .filter(|m| *m > 0)
        .map(|m| f32::from(m) / 255.0)
}

/// The expected display-space subject values, derived
/// from the spec alone (the census's ground truth):
/// per material and band, the band colour at the
/// fixture's one light scale, through the shared
/// display transform; plus the one ink colour; plus,
/// for subjects that author them, the rim values (one
/// per band) and the spec value (lit band).
fn expected_values(file: &CelFile) -> BTreeMap<[u8; 3], String> {
    let scene = &file.scene;
    let floor_avg = (scene.world[0] + scene.world[1] + scene.world[2]) / 3.0;
    let k = scene.sun_energy + floor_avg;
    let to_bytes = |linear: [f32; 3]| -> [u8; 3] {
        let d = display_transform_mirror(linear);
        [
            (d[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (d[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (d[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    };
    let mut out = BTreeMap::new();
    for (mi, material) in file.cel.materials.iter().enumerate() {
        for band in 0..(file.cel.steps as usize) {
            let c = band_colour(material.base, band, &file.cel);
            let key = to_bytes([c[0] * k, c[1] * k, c[2] * k]);
            out.insert(
                key,
                format!("material {mi} ({}) band {band}", material.name),
            );
        }
    }
    // The rim and spec terms (the T-G3 follow-on
    // census): additive over the band colour, in the
    // shader's own terms (`shade_cel` in
    // character.frag). Rim: rim colour x (rim
    // strength x sun energy), over every band the
    // annulus crosses. Spec: the white tint (packed
    // metal 0 and params spec_tint 0, by fixture
    // construction) x (mask x sun energy), over the
    // lit band only — the authored fixtures keep the
    // sun within ~17 degrees of the view axis, where
    // the spec disc (lobe >= threshold at exponent
    // 48) sits inside the lit band by the gain law;
    // a fixture breaking that geometry fails here on
    // a missing or unexpected value, by name.
    for subject in &file.scene.subjects {
        let mi = subject.material;
        let material = &file.cel.materials[mi];
        if let Some(rim) = rim_authored(subject) {
            let add = FIXTURE_RIM_STRENGTH * scene.sun_energy;
            for band in 0..(file.cel.steps as usize) {
                let c = band_colour(material.base, band, &file.cel);
                let key = to_bytes([
                    c[0] * k + rim[0] * add,
                    c[1] * k + rim[1] * add,
                    c[2] * k + rim[2] * add,
                ]);
                out.insert(
                    key,
                    format!("material {mi} ({}) band {band} rim", material.name),
                );
            }
        }
        if let Some(mask) = spec_authored(subject) {
            let lit = (file.cel.steps - 1) as usize;
            let c = band_colour(material.base, lit, &file.cel);
            let add = mask * scene.sun_energy;
            let key = to_bytes([c[0] * k + add, c[1] * k + add, c[2] * k + add]);
            out.insert(
                key,
                format!("material {mi} ({}) band {lit} spec", material.name),
            );
        }
    }
    out.insert(to_bytes(file.cel.outline_color), "outline ink".to_string());
    out
}

/// Census one delivered frame against the expected
/// set, shaped as the `cel-census/1` JSON the gate
/// record carries. The census itself is the library
/// census (`torogao_render3d::census`) — the same
/// counting and assignment algorithm this bin was
/// born with, lifted into the renderer, where the
/// adjudicated segmented rule also lives.
fn census(frame: &RenderedFrame, expected: &BTreeMap<[u8; 3], String>) -> serde_json::Value {
    census_json(&census_frame(frame, expected))
}

fn census_json(census: &FrameCensus) -> serde_json::Value {
    let values: Vec<serde_json::Value> = census
        .values
        .iter()
        .map(|v| {
            serde_json::json!({
                "rgb": v.rgb,
                "count": v.count,
                "label": v.label.clone().unwrap_or_else(|| "UNEXPECTED".to_string()),
            })
        })
        .collect();
    let unexpected: Vec<serde_json::Value> = census
        .unexpected_values
        .iter()
        .map(|v| serde_json::json!({"rgb": v.rgb, "count": v.count}))
        .collect();
    serde_json::json!({
        "background_rgb": census.background_rgb,
        "subject_pixels": census.subject_pixels,
        "distinct_subject_values": census.distinct_subject_values,
        "top8_share": census.top8_share,
        "unexpected_values": unexpected,
        "missing_expected": census.missing_expected,
        "values": values,
    })
}

/// The adjudicated segmented census of a frame
/// (Phase 1): the whole frame as one segment — which
/// reproduces the original gate exactly — plus one
/// segment per material, built from the census's own
/// assignment of the frame's values. Reported beside
/// the global census; its verdict is a gate check.
fn segmented_census(
    frame: &RenderedFrame,
    expected: &BTreeMap<[u8; 3], String>,
    global: &FrameCensus,
) -> serde_json::Value {
    let label_of: BTreeMap<[u8; 3], &str> = global
        .values
        .iter()
        .filter_map(|v| v.label.as_deref().map(|l| (v.rgb, l)))
        .collect();
    let material_key = |label: &str| -> String {
        match label.rfind(" band ") {
            Some(idx) => label[..idx].to_string(),
            None => label.to_string(),
        }
    };
    let mut material_names: Vec<String> = Vec::new();
    for label in expected.values() {
        let key = material_key(label);
        if key.starts_with("material ") && !material_names.contains(&key) {
            material_names.push(key);
        }
    }
    let n = (frame.width * frame.height) as usize;
    let mut masks: Vec<(String, Vec<bool>)> = Vec::new();
    masks.push(("frame".to_string(), vec![true; n]));
    for name in &material_names {
        let mut mask = vec![false; n];
        for y in 0..frame.height {
            for x in 0..frame.width {
                let i = (y * frame.width + x) as usize;
                let px = [
                    frame.rgba[i * 4],
                    frame.rgba[i * 4 + 1],
                    frame.rgba[i * 4 + 2],
                ];
                if let Some(label) = label_of.get(&px) {
                    if &material_key(label) == name {
                        mask[i] = true;
                    }
                }
            }
        }
        masks.push((name.clone(), mask));
    }
    let refs: Vec<(&str, &[bool])> = masks
        .iter()
        .map(|(name, mask)| (name.as_str(), mask.as_slice()))
        .collect();
    let segmented = census_frame_segmented(frame, expected, &refs);
    serde_json::json!({
        "segments": segmented.segments.iter().map(|s| serde_json::json!({
            "name": s.name,
            "subject_pixels": s.subject_pixels,
            "distinct_values": s.distinct_values,
            "top8_share": s.top8_share,
            "top8_pass": s.top8_pass,
        })).collect::<Vec<_>>(),
        "missing_failures": segmented.missing_failures,
        "missing_notes": segmented.missing_notes,
        "pass": segmented.pass,
    })
}

fn render_once(
    file: &CelFile,
    model: &Model,
    outline_width_m: f32,
) -> Result<RenderedFrame, String> {
    let scene_spec = &file.scene;
    let view = view_matrix(
        scene_spec.camera_eye,
        scene_spec.camera_target,
        scene_spec.camera_up,
    );
    let mut scene = plate_rig_scene(view.inverse());
    let sun = normalized(scene_spec.sun_to_light);
    scene.sun = DirectionalLight {
        to_light: V3::new(sun[0], sun[1], sun[2]),
        energy: scene_spec.sun_energy,
    };
    // Single key light (the law): the fill carries
    // zero energy in a cel scene.
    scene.fill = DirectionalLight {
        to_light: V3::new(0.0, 1.0, 0.0),
        energy: 0.0,
    };
    scene.world = scene_spec.world;
    let mut packed = pack_scene(model, &scene);
    packed.toon = Some(fixture_toon(file, outline_width_m)?);
    packed.cel = Some(file.cel.clone());
    let draw = DrawFrame {
        jiggle_offsets: None,
        frame: 0,
        joint_matrices: vec![identity().to_f32_cols()],
        mesh_weights: model
            .meshes
            .iter()
            .map(|m| m.default_weights.clone())
            .collect(),
        visible_meshes: vec![true; model.meshes.len()],
        include_set: false,
        toy_model: identity(),
    };
    let mut backend = VulkanBackend::new().map_err(|e| e.to_string())?;
    backend
        .upload_scene(&packed, scene_spec.width, scene_spec.height)
        .map_err(|e| e.to_string())?;
    backend.render_frame(&draw).map_err(|e| e.to_string())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let spec_path =
        PathBuf::from(arg_value(&args, "--spec").ok_or("usage: cel-still --spec FILE --out DIR")?);
    let out = PathBuf::from(arg_value(&args, "--out").ok_or("--out DIR is required")?);
    let bytes = std::fs::read(&spec_path).map_err(|e| e.to_string())?;
    let file: CelFile = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if file.format != "cel-spec/1" {
        return Err(format!("spec format {:?} is not cel-spec/1", file.format));
    }
    file.cel.validate().map_err(|e| e.to_string())?;
    if file.scene.subjects.is_empty() || file.scene.subjects.len() > file.cel.materials.len() {
        return Err("scene subjects must number 1..=materials".to_string());
    }
    for s in &file.scene.subjects {
        if s.material >= file.cel.materials.len() {
            return Err(format!("subject {} names a missing material", s.name));
        }
        if s.radii.iter().any(|r| *r <= 0.0) {
            return Err(format!("subject {} has a non-positive radius", s.name));
        }
    }
    // Rim/spec authoring is per material-ID (the
    // params table's grain): two subjects sharing one
    // material may not author conflicting rim/spec
    // data.
    let mut authored: BTreeMap<usize, (Option<[f32; 3]>, Option<u8>)> = BTreeMap::new();
    for s in &file.scene.subjects {
        if s.rim_color.is_none() && s.spec_mask.is_none() {
            continue;
        }
        let entry = (s.rim_color, s.spec_mask);
        if let Some(prev) = authored.insert(s.material, entry) {
            if prev != entry {
                return Err(format!(
                    "subjects sharing material {} author conflicting rim/spec data",
                    s.material
                ));
            }
        }
    }
    // The gain discipline, measured: the fixture's
    // own vertex maximum of the raw diffuse factor,
    // against the spec's stated raw_max.
    let sun = normalized(file.scene.sun_to_light);
    let model = fixture_model(&file);
    let mut measured_max = 0.0_f64;
    for mesh in &model.meshes {
        for n in &mesh.normals {
            let d = dot([f64::from(n[0]), f64::from(n[1]), f64::from(n[2])], sun).max(0.0);
            measured_max = measured_max.max(d);
        }
    }
    println!(
        "raw_max: stated {:.4}, measured (vertex) {:.4}",
        file.cel.raw_max, measured_max
    );
    if (measured_max - f64::from(file.cel.raw_max)).abs() > 0.03 {
        return Err(format!(
            "stated raw_max {} disagrees with the measured fixture maximum {measured_max:.4}: \
             the gain must be derived from the measurement",
            file.cel.raw_max
        ));
    }
    println!(
        "cel: steps={}, gain={:.4}, thresholds={:?}, ratios={:?}, outline={} m",
        file.cel.steps,
        file.cel.gain,
        file.cel.thresholds,
        file.cel.ratios,
        file.cel.outline_width_m
    );

    let expected = expected_values(&file);
    println!("expected subject values: {}", expected.len());
    let mut lawful = file.cel.materials.len() * (file.cel.steps as usize) + 1;
    for subject in &file.scene.subjects {
        if rim_authored(subject).is_some() {
            lawful += file.cel.steps as usize;
        }
        if spec_authored(subject).is_some() {
            lawful += 1;
        }
    }
    if expected.len() != lawful {
        return Err(
            "expected-value collision: two bands, materials, or rim/spec terms share a display value"
                .to_string(),
        );
    }

    // Hulls on, twice (determinism witness).
    let first = render_once(&file, &model, file.cel.outline_width_m)?;
    let second = render_once(&file, &model, file.cel.outline_width_m)?;
    let hash_a = sha256_hex(&first.rgba);
    let hash_b = sha256_hex(&second.rgba);
    println!("render 1 sha256: {hash_a}");
    println!("render 2 sha256: {hash_b}");
    if hash_a != hash_b {
        return Err("twin-render hashes differ: determinism witness FAILED".to_string());
    }
    println!("twin-render determinism: IDENTICAL");
    // Hulls off (the trap test's control arm).
    let nohull = render_once(&file, &model, 0.0)?;

    let census_on = census(&first, &expected);
    let census_off = census(&nohull, &expected);
    let lit_share = |c: &serde_json::Value| -> f64 {
        let subject = c["subject_pixels"].as_u64().unwrap_or(0) as f64;
        if subject == 0.0 {
            return 0.0;
        }
        let lit_band = format!("band {}", file.cel.steps - 1);
        let lit: u64 = c["values"]
            .as_array()
            .map(|vs| {
                vs.iter()
                    .filter(|v| v["label"].as_str().is_some_and(|l| l.ends_with(&lit_band)))
                    .map(|v| v["count"].as_u64().unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        lit as f64 / subject
    };
    let lit_on = lit_share(&census_on);
    let lit_off = lit_share(&census_off);
    println!("lit-band share: hulls on {lit_on:.4}, hulls off {lit_off:.4}");

    let distinct_on = census_on["distinct_subject_values"].as_u64().unwrap_or(0) as usize;
    let top8 = census_on["top8_share"].as_f64().unwrap_or(0.0);
    let unexpected = census_on["unexpected_values"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(usize::MAX);
    let missing = census_on["missing_expected"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(usize::MAX);
    let mut verdicts = serde_json::Map::new();
    let mut check = |name: &str, pass: bool, detail: String| {
        println!(
            "census {name}: {} ({detail})",
            if pass { "PASS" } else { "FAIL" }
        );
        verdicts.insert(
            name.to_string(),
            serde_json::json!({"pass": pass, "detail": detail}),
        );
    };
    check(
        "distinct_subject_values",
        distinct_on == expected.len(),
        format!("{distinct_on} distinct, expected {}", expected.len()),
    );
    check(
        "all_bands_present",
        missing == 0,
        format!("{missing} expected values missing"),
    );
    check("top8_share", top8 >= 0.95, format!("{top8:.4} >= 0.95"));
    check(
        "zero_intermediates",
        unexpected == 0,
        format!("{unexpected} unexpected values"),
    );
    check(
        "hull_trap",
        lit_on >= 0.8 * lit_off,
        format!("lit share on {lit_on:.4} vs off {lit_off:.4} (collapse bound 0.8x)"),
    );
    let census_on_struct = census_frame(&first, &expected);
    let segmented_on = segmented_census(&first, &expected, &census_on_struct);
    let seg_count = segmented_on["segments"].as_array().map_or(0, |a| a.len());
    let note_count = segmented_on["missing_notes"]
        .as_array()
        .map_or(0, |a| a.len());
    check(
        "segmented_census",
        segmented_on["pass"].as_bool().unwrap_or(false),
        format!(
            "{seg_count} segments at the 0.95 bar, melt global, {note_count} band notes below the 1% floor"
        ),
    );
    let all_pass = verdicts
        .values()
        .all(|v| v["pass"].as_bool().unwrap_or(false));

    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let write = |name: &str, frame: &RenderedFrame| -> Result<(), String> {
        let image =
            Image::new(frame.width, frame.height, frame.rgba.clone()).map_err(|e| e.to_string())?;
        write_png(&out.join(name), &image).map_err(|e| e.to_string())
    };
    write("cel_key.png", &first)?;
    write("cel_key_nohull.png", &nohull)?;
    let report = serde_json::json!({
        "format": "cel-census/1",
        "spec": spec_path.display().to_string(),
        "render_sha256": hash_a,
        "determinism": "IDENTICAL",
        "raw_max_stated": file.cel.raw_max,
        "raw_max_measured_vertex": measured_max,
        "gain": file.cel.gain,
        "lit_share_hulls_on": lit_on,
        "lit_share_hulls_off": lit_off,
        "verdicts": verdicts,
        "hulls_on": census_on,
        "hulls_off": census_off,
        "segmented": segmented_on,
    });
    std::fs::write(
        out.join("census.json"),
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("wrote {}/cel_key.png and census.json", out.display());
    if !all_pass {
        return Err("cel census FAILED (see census.json)".to_string());
    }
    println!("cel census: PASS");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("cel-still: {detail}");
            ExitCode::FAILURE
        }
    }
}
