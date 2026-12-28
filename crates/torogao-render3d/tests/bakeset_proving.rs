//! C-3 bake-set proving tests.
//!
//! The always-on half runs the conformance check and
//! the `_CONTROL` loader round-trip over the
//! estate-authored fixture (a synthetic cube GLB built
//! in this file — no game texture, datum, or worked
//! example). The GPU half is ignored like the other
//! proving tests: it needs a Vulkan device, renders the
//! fixture through the toon path with the bake-set
//! applied and without it, and checks the bake-set
//! changes the frame materially while twin renders stay
//! bit-identical (D-1397). When
//! TOROGAO_RENDER3D_BAKESET_STILL names a path, the
//! bake-on frame is written there as a PNG
//! (construction-class still; no visual verdict is
//! claimed by any test here).

use torogao_render3d::bakeset::{
    BakeSlot, ColourSet, NEUTRAL_CONTROL, check_character_set, fixture_character_set,
};
use torogao_render3d::model::load_model;

/// The fixture's control rows: the conformance
/// fixture's four rows, repeated over the cube's eight
/// corners (vertex order matches POSITION order).
fn fixture_control_rows() -> Vec<[f32; 4]> {
    let rows = fixture_character_set().2;
    rows.iter().chain(rows.iter()).copied().collect()
}

/// Build the fixture GLB: one skinned cube (8 verts, 1
/// joint), COLOR_0 paint, TEXCOORD_0/1, and the C-3
/// `_CONTROL` attribute carrying the fixture rows. A
/// closed solid, not a flat quad: the inverted-hull
/// outline pass displaces along the vertex normals, and
/// a camera-facing plane's hull lands in front of the
/// plane and depth-wins over its whole area — the
/// degenerate case this shape avoids by construction.
fn fixture_glb() -> Vec<u8> {
    // Corners of a 0.8 m cube centred at (0, 1.4, 0),
    // in the bust framing the toon proving test uses.
    let corners: [[f32; 3]; 8] = [
        [-0.4, 1.0, -0.4],
        [0.4, 1.0, -0.4],
        [0.4, 1.8, -0.4],
        [-0.4, 1.8, -0.4],
        [-0.4, 1.0, 0.4],
        [0.4, 1.0, 0.4],
        [0.4, 1.8, 0.4],
        [-0.4, 1.8, 0.4],
    ];
    let positions = corners;
    // Smooth normals: the normalised corner offsets, so
    // the outline hull expands the cube evenly.
    let normals: [[f32; 3]; 8] = corners.map(|c| {
        let o = [c[0], c[1] - 1.4, c[2]];
        let l = (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt();
        [o[0] / l, o[1] / l, o[2] / l]
    });
    let color0: [[f32; 4]; 8] = [[1.0, 1.0, 1.0, 1.0]; 8];
    let uvs: [[f32; 2]; 8] = corners.map(|c| [(c[0] + 0.4) / 0.8, (c[1] - 1.0) / 0.8]);
    let joints: [[u8; 4]; 8] = [[0, 0, 0, 0]; 8];
    let weights: [[f32; 4]; 8] = [[1.0, 0.0, 0.0, 0.0]; 8];
    let control = fixture_control_rows();
    // Two triangles per face, outward winding (the
    // material is double-sided regardless).
    let indices: [u16; 36] = [
        0, 1, 2, 0, 2, 3, // -z
        5, 4, 7, 5, 7, 6, // +z
        4, 0, 3, 4, 3, 7, // -x
        1, 5, 6, 1, 6, 2, // +x
        4, 5, 1, 4, 1, 0, // -y
        3, 2, 6, 3, 6, 7, // +y
    ];
    let ibm: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ];

    // A minimal GLB builder: sections land in the BIN
    // chunk 4-aligned, one bufferView each, and every
    // accessor indexes the view its section made.
    struct GlbBuilder {
        bin: Vec<u8>,
        views: Vec<serde_json::Value>,
        accessors: Vec<serde_json::Value>,
    }
    impl GlbBuilder {
        fn new() -> Self {
            GlbBuilder {
                bin: Vec::new(),
                views: Vec::new(),
                accessors: Vec::new(),
            }
        }
        fn accessor(&mut self, bytes: &[u8], ty: &str, count: usize, component: u32) -> usize {
            while self.bin.len() % 4 != 0 {
                self.bin.push(0);
            }
            let offset = self.bin.len();
            self.bin.extend_from_slice(bytes);
            self.views.push(serde_json::json!({
                "buffer": 0, "byteOffset": offset, "byteLength": bytes.len(),
            }));
            self.accessors.push(serde_json::json!({
                "bufferView": self.views.len() - 1,
                "componentType": component, "count": count, "type": ty,
            }));
            self.accessors.len() - 1
        }
    }
    let f32_bytes = |rows: &[[f32; 4]]| -> Vec<u8> {
        rows.iter()
            .flat_map(|r| r.iter().flat_map(|v| v.to_le_bytes()))
            .collect()
    };
    let f32x3_bytes = |rows: &[[f32; 3]]| -> Vec<u8> {
        rows.iter()
            .flat_map(|r| r.iter().flat_map(|v| v.to_le_bytes()))
            .collect()
    };
    let f32x2_bytes = |rows: &[[f32; 2]]| -> Vec<u8> {
        rows.iter()
            .flat_map(|r| r.iter().flat_map(|v| v.to_le_bytes()))
            .collect()
    };

    let mut b = GlbBuilder::new();
    let a_pos = b.accessor(&f32x3_bytes(&positions), "VEC3", 8, 5126);
    // POSITION carries the spec-required min/max.
    b.accessors[a_pos]["min"] = serde_json::json!([-0.4, 1.0, -0.4]);
    b.accessors[a_pos]["max"] = serde_json::json!([0.4, 1.8, 0.4]);
    let a_nrm = b.accessor(&f32x3_bytes(&normals), "VEC3", 8, 5126);
    let a_col = b.accessor(&f32_bytes(&color0), "VEC4", 8, 5126);
    let a_uv0 = b.accessor(&f32x2_bytes(&uvs), "VEC2", 8, 5126);
    let a_uv1 = b.accessor(&f32x2_bytes(&uvs), "VEC2", 8, 5126);
    let joint_bytes: Vec<u8> = joints.iter().flat_map(|r| r.iter().copied()).collect();
    let a_joints = b.accessor(&joint_bytes, "VEC4", 8, 5121);
    let a_weights = b.accessor(&f32_bytes(&weights), "VEC4", 8, 5126);
    let a_control = b.accessor(&f32_bytes(&control), "VEC4", 8, 5126);
    let idx_bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    let a_idx = b.accessor(&idx_bytes, "SCALAR", 36, 5123);
    let ibm_bytes: Vec<u8> = ibm.iter().flat_map(|v| v.to_le_bytes()).collect();
    let a_ibm = b.accessor(&ibm_bytes, "MAT4", 1, 5126);
    let GlbBuilder {
        mut bin,
        views,
        accessors,
    } = b;

    let json = serde_json::json!({
        "asset": { "version": "2.0", "generator": "torogao-render3d bakeset fixture" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "FixtureCube", "mesh": 0, "skin": 0 }],
        "meshes": [{
            "name": "FixtureCube",
            "primitives": [{
                "attributes": {
                    "POSITION": a_pos,
                    "NORMAL": a_nrm,
                    "COLOR_0": a_col,
                    "TEXCOORD_0": a_uv0,
                    "TEXCOORD_1": a_uv1,
                    "JOINTS_0": a_joints,
                    "WEIGHTS_0": a_weights,
                    "_CONTROL": a_control,
                },
                "indices": a_idx,
                "material": 0,
            }],
        }],
        "materials": [{
            "name": "FixtureMat",
            "pbrMetallicRoughness": { "baseColorFactor": [0.9, 0.6, 0.5, 1.0] },
            "doubleSided": true,
        }],
        "skins": [{ "joints": [0], "inverseBindMatrices": a_ibm }],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }],
    });
    let mut json_bytes = serde_json::to_vec(&json).unwrap();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let mut glb = Vec::new();
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2_u32.to_le_bytes());
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    glb
}

#[test]
fn fixture_glb_carries_the_control_attribute() {
    let model = load_model(&fixture_glb()).expect("fixture GLB loads");
    assert_eq!(model.meshes.len(), 1);
    let mesh = &model.meshes[0];
    assert!(mesh.has_control, "the _CONTROL attribute is read");
    assert!(mesh.has_texcoord1, "the packed-lightmap UV set is read");
    assert_eq!(mesh.control, fixture_control_rows());
}

#[test]
fn glb_without_control_gets_neutral_rows() {
    // The same cube with the `_CONTROL` attribute
    // removed from its JSON chunk: the loader packs
    // neutral rows and says so.
    let glb = fixture_glb();
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let mut json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let removed = json["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("_CONTROL");
    assert!(removed.is_some(), "the fixture carries _CONTROL to remove");
    let mut json_bytes = serde_json::to_vec(&json).unwrap();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let bin = &glb[20 + json_len + 8..];
    let mut stripped = Vec::new();
    stripped.extend_from_slice(b"glTF");
    stripped.extend_from_slice(&2_u32.to_le_bytes());
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    stripped.extend_from_slice(&(total as u32).to_le_bytes());
    stripped.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    stripped.extend_from_slice(b"JSON");
    stripped.extend_from_slice(&json_bytes);
    stripped.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    stripped.extend_from_slice(b"BIN\0");
    stripped.extend_from_slice(bin);

    let model = load_model(&stripped).expect("stripped GLB loads");
    let mesh = &model.meshes[0];
    assert!(!mesh.has_control);
    assert_eq!(mesh.control, vec![NEUTRAL_CONTROL; 8]);
}

#[test]
fn fixture_set_conforms_through_the_public_check() {
    let (set, assignment, rows) = fixture_character_set();
    let report = check_character_set(&set, &assignment, ColourSet::Color1, Some(&rows), true);
    assert!(report.conforming(), "problems: {:?}", report.problems);
    assert!(report.missing.is_empty());
    // And the planted control, through the public API:
    // dropping the outline-width slot names it.
    let (mut partial, assignment, rows) = fixture_character_set();
    partial.outline_width = None;
    let report = check_character_set(&partial, &assignment, ColourSet::Color1, Some(&rows), true);
    assert_eq!(report.missing, vec![BakeSlot::OutlineWidth]);
    assert_eq!(report.substituted, vec![BakeSlot::OutlineWidth]);
    assert!(report.conforming());
}

// -- GPU half -------------------------------------------------

#[cfg(test)]
mod gpu {
    use super::*;
    use std::path::PathBuf;

    use torogao_render3d::backend::vulkan::VulkanBackend;
    use torogao_render3d::backend::{DrawFrame, RenderBackend, pack_scene};
    use torogao_render3d::compare::{Image, sha256_hex, write_png};
    use torogao_render3d::math::Mat4;
    use torogao_render3d::setscene::plate_rig_scene;
    use torogao_render3d::toon::{ToonData, ToonImage, ToonSettings, ToonTextures};

    fn identity() -> Mat4 {
        Mat4::from_rows([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// The toon proving test's bust framing (eye
    /// (0.85, 1.42, -1.15) toward (0, 1.18, 0)); the
    /// fixture cube stands in that frame.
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

    fn toon_data(outline_width_m: f32) -> ToonData {
        let toon = ToonData {
            textures: ToonTextures {
                packed: ToonImage::solid(4, 4, [200, 100, 0, 0]).unwrap(),
                ramp: ToonImage::solid(
                    torogao_render3d::toon::RAMP_WIDTH,
                    torogao_render3d::toon::RAMP_HEIGHT,
                    [255, 255, 255, 255],
                )
                .unwrap(),
                face_sdf: ToonImage::solid(4, 4, [128, 0, 0, 0]).unwrap(),
                sphere: ToonImage::solid(4, 4, [255, 255, 255, 255]).unwrap(),
                params: None,
            },
            settings: ToonSettings {
                outline_width_m,
                ..ToonSettings::default()
            },
        };
        toon.validate().unwrap();
        toon
    }

    fn draw_frame() -> DrawFrame {
        DrawFrame {
            jiggle_offsets: None,
            frame: 0,
            joint_matrices: vec![identity().to_f32_cols()],
            mesh_weights: vec![Vec::new()],
            visible_meshes: vec![true],
            include_set: false,
            toy_model: identity(),
        }
    }

    fn differing_pixels(
        a: &torogao_render3d::backend::RenderedFrame,
        b: &torogao_render3d::backend::RenderedFrame,
    ) -> usize {
        a.rgba
            .chunks_exact(4)
            .zip(b.rgba.chunks_exact(4))
            .filter(|(x, y)| x != y)
            .count()
    }

    #[test]
    #[ignore = "needs a Vulkan device"]
    fn bake_set_renders_through_the_toon_path() {
        let model = load_model(&fixture_glb()).expect("fixture GLB loads");
        let scene = plate_rig_scene(camera_world());
        let mut packed = pack_scene(&model, &scene);
        // The outline pass is off for the materiality
        // half (a legitimate in-range setting): on this
        // fixture and camera the inverted hull covers the
        // cube's shaded faces — pre-existing hull
        // behaviour, identical in the bake-gate-off frame
        // — and the outline term gets its own witness
        // below instead of hiding the shading terms here.
        packed.toon = Some(toon_data(0.0));
        let draw = draw_frame();

        // Toon path without the bake-set.
        let mut backend = VulkanBackend::new().unwrap();
        backend.upload_scene(&packed, 256, 320).unwrap();
        let plain = backend.render_frame(&draw).unwrap();

        // The same scene with the fixture bake-set
        // applied (resolved: the set is complete, so
        // nothing is substituted).
        let (set, _, _) = fixture_character_set();
        let resolved = set.resolved();
        assert!(resolved.substituted.is_empty());
        packed.bake_set = Some(resolved);
        let mut backend = VulkanBackend::new().unwrap();
        backend.upload_scene(&packed, 256, 320).unwrap();
        let baked_a = backend.render_frame(&draw).unwrap();
        let baked_b = backend.render_frame(&draw).unwrap();

        // Determinism witness (D-1397).
        assert_eq!(
            sha256_hex(&baked_a.rgba),
            sha256_hex(&baked_b.rgba),
            "twin bake-set renders must be bit-identical"
        );
        // The bake-set must actually change the frame:
        // at least 5% of pixels differ from the
        // bake-less toon frame (the toon proving test's
        // materiality bar).
        let differing = differing_pixels(&plain, &baked_a);
        let total = (256 * 320) as usize;
        assert!(
            differing * 20 > total,
            "bake-set frame differs in only {differing}/{total} pixels"
        );

        // Optional construction-class still for the
        // record (no visual verdict is claimed).
        if let Ok(path) = std::env::var("TOROGAO_RENDER3D_BAKESET_STILL") {
            let image = Image {
                width: 256,
                height: 320,
                rgba: baked_a.rgba.clone(),
            };
            write_png(&PathBuf::from(path), &image).unwrap();
        }
    }

    #[test]
    #[ignore = "needs a Vulkan device"]
    fn outline_width_term_moves_the_silhouette() {
        // The vertex-stage half of the bake-set: with the
        // outline pass on (the default width), toggling
        // the bake-set must move pixels — the only term
        // that can move them is the width stack (scene
        // width x A4 alpha x outline-width texel x
        // control R), since the fragment terms are
        // covered by the hull on this fixture (see the
        // sibling test's note). Any difference at all is
        // the witness; the count is reported, not gated.
        let model = load_model(&fixture_glb()).expect("fixture GLB loads");
        let scene = plate_rig_scene(camera_world());
        let mut packed = pack_scene(&model, &scene);
        packed.toon = Some(toon_data(ToonSettings::default().outline_width_m));
        let draw = draw_frame();

        let mut backend = VulkanBackend::new().unwrap();
        backend.upload_scene(&packed, 256, 320).unwrap();
        let plain = backend.render_frame(&draw).unwrap();

        let (set, _, _) = fixture_character_set();
        packed.bake_set = Some(set.resolved());
        let mut backend = VulkanBackend::new().unwrap();
        backend.upload_scene(&packed, 256, 320).unwrap();
        let baked = backend.render_frame(&draw).unwrap();

        let differing = differing_pixels(&plain, &baked);
        assert!(
            differing > 0,
            "the outline-width term moved no pixel at all"
        );
    }
}
