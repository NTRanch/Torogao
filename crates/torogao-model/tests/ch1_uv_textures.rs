//! Chapter 1 (UV editing + GLB textures) gate tests:
//! synthetic round-trip, planted refusal controls, the
//! per-op UV carry/clear table, and a real estate GLB
//! fixture round-trip.

use std::collections::BTreeSet;

use torogao_model::document::extrude_faces;
use torogao_model::export::{unit_from, write_glb, write_obj};
use torogao_model::import::{load_glb, load_obj};
use torogao_model::mesh::{Mesh, check_invariants};
use torogao_model::ops::{self, UvProjection};
use torogao_model::selector::{Selector, resolve_faces};
use torogao_model::texture::{GlbImage, TextureRef};
use torogao_model::tx::Session;

// ----------------------------------------------------------------
// A real 2x2 RGBA PNG, built byte by byte (CRC-32 + a stored
// zlib stream), so the fixture is a valid PNG any decoder
// accepts — not merely magic bytes.
// ----------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
    out
}

fn tiny_png() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&2u32.to_be_bytes()); // width
    ihdr.extend_from_slice(&2u32.to_be_bytes()); // height
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    png.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    // Two scanlines: filter byte 0 + two RGBA pixels each.
    let raw: [u8; 18] = [
        0, 255, 0, 0, 255, 0, 255, 0, 255, //
        0, 0, 0, 255, 255, 255, 255, 0, 255,
    ];
    let mut idat = vec![0x78, 0x01, 0x01];
    idat.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    idat.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
    idat.extend_from_slice(&raw);
    idat.extend_from_slice(&adler32(&raw).to_be_bytes());
    png.extend_from_slice(&png_chunk(b"IDAT", &idat));
    png.extend_from_slice(&png_chunk(b"IEND", &[]));
    png
}

fn projected_box() -> Mesh {
    let mesh = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    ops::uv_project(&mesh, UvProjection::Planar(prims_axis_z()), None, 0).expect("planar project")
}

// prims::Axis lives in the crate; a tiny local shim keeps the
// test's imports to the public surface used elsewhere.
mod prims_axis {
    pub use torogao_model::prims::Axis;
}
fn prims_axis_z() -> prims_axis::Axis {
    prims_axis::Axis::Z
}

// ----------------------------------------------------------------
// Synthetic round-trip through the DSL (the dual surface).
// ----------------------------------------------------------------

#[test]
fn synthetic_dsl_round_trip_uvs_images_slots() {
    let png = tiny_png();
    let dir = std::env::temp_dir();
    let path = dir.join(format!("torogao-ch1-{}.png", std::process::id()));
    std::fs::write(&path, &png).expect("write png fixture");
    let script = format!(
        "image(\"hero\", \"{}\")\np = box(2, 2, 2) | uv_project(\"box\") | mat(\"skin\", color=(0.9, 0.8, 0.7), map=\"hero\", mr_map=\"hero\")\n",
        path.display()
    );
    let mut session = Session::new();
    let report = session
        .eval_script(&script)
        .unwrap_or_else(|e| panic!("script should evaluate: {e}"));
    let obs = report.observations.join("\n");
    assert!(obs.contains("images=1"), "census shows image: {obs}");
    assert!(obs.contains("2x2 image/png"), "census shows dims: {obs}");
    assert!(obs.contains("UV=8"), "census shows UV count: {obs}");
    assert!(
        obs.contains("TEX[skin:base+mr]"),
        "census shows slots: {obs}"
    );

    let doc = session.document();
    let part = doc.part("p").expect("part p");
    let orig_uvs = part.uvs.clone().expect("uvs authored");
    assert_eq!(orig_uvs.len(), 8);
    let unit = unit_from("m").unwrap();
    let bytes1 = write_glb(
        &[("p", &part)],
        &unit,
        doc.images(),
        doc.samplers(),
        doc.skeletons(),
        doc.animations(),
    )
    .expect("export");
    let scene = load_glb(&bytes1).expect("first import");
    assert_eq!(scene.images.len(), 1);
    assert_eq!(scene.images[0].bytes, png, "image bytes survive");
    assert_eq!(scene.images[0].mime, "image/png");
    assert_eq!(scene.parts.len(), 1);
    let back = &scene.parts[0].1;
    let back_uvs = back.uvs.clone().expect("uvs survive import");
    assert_eq!(back_uvs.len(), orig_uvs.len());
    // Same (position -> uv) pairing, compared as sorted sets
    // (weld order is an export artefact, not data).
    let mut a: Vec<(u32, u32)> = orig_uvs
        .iter()
        .map(|t| (t[0].to_bits(), t[1].to_bits()))
        .collect();
    let mut b: Vec<(u32, u32)> = back_uvs
        .iter()
        .map(|t| (t[0].to_bits(), t[1].to_bits()))
        .collect();
    a.sort_unstable();
    b.sort_unstable();
    assert_eq!(a, b, "uv set survives the round trip");
    assert_eq!(back.materials.len(), 1);
    let want = Some(TextureRef {
        image: 0,
        tex_coord: 0,
        sampler: None,
    });
    assert_eq!(back.materials[0].base_color_map, want);
    assert_eq!(back.materials[0].metallic_roughness_map, want);
    // Second export byte-identical to the first (F-C).
    let refs: Vec<(&str, &Mesh)> = scene.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let bytes2 = write_glb(
        &refs,
        &unit,
        &scene.images,
        &scene.samplers,
        &scene.skeletons,
        &scene.animations,
    )
    .expect("export");
    assert_eq!(bytes1, bytes2, "second export is byte-identical");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn uv_transform_refuses_on_uvless_mesh() {
    let mut session = Session::new();
    let err = session
        .eval_script("q = box(1, 1, 1) | uv_transform(scale=2)")
        .expect_err("uv_transform on a UV-less mesh must refuse");
    assert!(
        err.to_string().contains("no UV set 0"),
        "refusal names the cause: {err}"
    );
    assert!(session.document().part("q").is_none(), "nothing committed");
}

#[test]
fn mat_map_with_unknown_image_refuses() {
    let mut session = Session::new();
    let err = session
        .eval_script("q = box(1, 1, 1) | mat(\"m\", map=\"nope\")")
        .expect_err("unknown image name must refuse");
    assert!(
        err.to_string().contains("unknown image 'nope'"),
        "refusal names the image: {err}"
    );
}

// ----------------------------------------------------------------
// Per-op UV carry/clear table, as implemented.
// ----------------------------------------------------------------

#[test]
fn uv_carry_clear_table() {
    let mesh = projected_box();
    assert!(mesh.uvs.is_some());
    // Carry: rigid/affine transforms and merge.
    assert!(mesh.translated([1.0, 0.0, 0.0]).uvs.is_some());
    assert!(ops::rotate(&mesh, 10.0, 0.0, 0.0).unwrap().uvs.is_some());
    assert!(
        ops::mirror(&mesh, prims_axis::Axis::X)
            .unwrap()
            .uvs
            .is_some()
    );
    let merged = ops::merge(&[mesh.clone(), mesh.clone()]).unwrap();
    assert_eq!(merged.uvs.as_ref().map(Vec::len), Some(16));
    // Mixed merge clears.
    let bare = Mesh::box_at([1.0, 1.0, 1.0], [5.0, 0.0, 0.0]);
    assert!(ops::merge(&[mesh.clone(), bare]).unwrap().uvs.is_none());
    // Interpolate/keep: extrude and inset.
    let top: BTreeSet<usize> = resolve_faces(
        &mesh,
        &Selector::Faces(torogao_model::selector::FaceDir::Top),
    )
    .unwrap();
    let extruded = extrude_faces(&mesh, &top, 0.5).unwrap();
    assert_eq!(
        extruded.uvs.as_ref().map(Vec::len),
        Some(extruded.verts.len()),
        "extrude keeps a parallel UV set"
    );
    let inset = ops::inset_faces(&mesh, &top, 0.1, 0.0).unwrap();
    assert_eq!(inset.uvs.as_ref().map(Vec::len), Some(inset.verts.len()));
    // Clear: bevel, shell, subsurf, booleans.
    let edges: BTreeSet<(u32, u32)> = mesh.edge_map().keys().copied().collect();
    assert!(ops::bevel(&mesh, &edges, 0.1, 1).unwrap().uvs.is_none());
    assert!(ops::shell(&mesh, 0.2, false).unwrap().uvs.is_none());
    assert!(ops::subsurf(&mesh, 1).unwrap().uvs.is_none());
    // The tool box must not share any plane with the base
    // box (coplanar face-on-face unions are degenerate CSG
    // input and refuse at the invariant gate, on main too).
    let tool = Mesh::box_at([1.2, 1.1, 0.9], [0.6, 0.3, 0.2]);
    let tool = ops::uv_project(&tool, UvProjection::Box, None, 0).unwrap();
    assert!(
        torogao_model::boolean(&mesh, &tool, torogao_model::BoolOp::Union)
            .unwrap()
            .uvs
            .is_none()
    );
    // Invariants hold on the kept-UV results.
    assert!(check_invariants(&extruded).ok());
    assert!(check_invariants(&inset).ok());
}

#[test]
fn uv_clear_is_reported_in_observations() {
    let mut session = Session::new();
    let report = session
        .eval_script("p = box(2, 2, 2) | uv_project(\"planar\") | bevel(all, 0.1)")
        .unwrap_or_else(|e| panic!("script should evaluate: {e}"));
    let obs = report.observations.join("\n");
    assert!(
        obs.contains("uv-cleared: stage 'bevel'"),
        "the clear is reported, never silent: {obs}"
    );
}

#[test]
fn uv_selector_scoping_keeps_unselected() {
    let mesh = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let mut session = Session::new();
    session
        .eval_script("p = box(2, 2, 2) | uv_project(\"planar\", faces=\"top\")")
        .unwrap();
    let part = session.document().part("p").unwrap();
    let uvs = part.uvs.clone().unwrap();
    assert_eq!(uvs.len(), mesh.verts.len());
    // The top face's verts (z = +1) got planar UVs from (x, y);
    // at least one bottom vert keeps the (0, 0) initial value.
    assert!(uvs.iter().any(|t| *t != [0.0, 0.0]));
    assert!(uvs.contains(&[0.0, 0.0]));
}

// ----------------------------------------------------------------
// OBJ vt round-trip.
// ----------------------------------------------------------------

#[test]
fn obj_vt_round_trip() {
    let mesh = projected_box();
    let text = write_obj(&[("w", &mesh)]);
    assert!(text.contains("vt "), "OBJ export writes vt lines");
    let back = load_obj(&text).expect("OBJ loads");
    let uvs = back.uvs.expect("uvs survive OBJ");
    assert_eq!(uvs.len(), back.verts.len());
}

// ----------------------------------------------------------------
// Planted controls (F-B: nothing drops silently).
// ----------------------------------------------------------------

#[test]
fn planted_bad_image_bytes_refuse() {
    let err = GlbImage::new("x", None, vec![0u8; 32]).expect_err("garbage bytes refuse");
    assert!(
        err.to_string().contains("neither PNG nor JPEG"),
        "refusal names the cause: {err}"
    );
    let err = GlbImage::new("x", Some("image/gif"), tiny_png())
        .expect_err("a mime the bytes do not prove refuses");
    assert!(err.to_string().contains("does not match"), "{err}");
}

/// Split a GLB into (json text, bin), mutate the JSON, and
/// rebuild a well-formed container.
fn glb_with_json(bytes: &[u8], f: impl Fn(String) -> String) -> Vec<u8> {
    let jlen = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let json = String::from_utf8(bytes[20..20 + jlen].to_vec()).unwrap();
    let bin = bytes[20 + jlen + 8..].to_vec();
    let mut json = f(json).into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

fn textured_glb() -> Vec<u8> {
    let png = tiny_png();
    let mut session = Session::new();
    let dir = std::env::temp_dir();
    // Unique per call: the planted controls run in parallel
    // threads in one process, so a pid-only name races (one
    // call removes the file while another still needs it).
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = dir.join(format!(
        "torogao-ch1-ctl-{}-{}.png",
        std::process::id(),
        seq
    ));
    std::fs::write(&path, &png).unwrap();
    let script = format!(
        "image(\"hero\", \"{}\")\np = box(2, 2, 2) | uv_project(\"box\") | mat(\"skin\", map=\"hero\")\n",
        path.display()
    );
    session.eval_script(&script).unwrap();
    let doc = session.document();
    let part = doc.part("p").unwrap();
    let unit = unit_from("m").unwrap();
    let bytes = write_glb(
        &[("p", &part)],
        &unit,
        doc.images(),
        doc.samplers(),
        doc.skeletons(),
        doc.animations(),
    )
    .expect("export");
    let _ = std::fs::remove_file(&path);
    bytes
}

#[test]
fn planted_texcoord_set_1_refuses() {
    // The synthetic mesh carries no TEXCOORD_1, so a slot
    // naming texCoord set 1 refuses by name (Chapter 3: the
    // set is lawful exactly when the mesh carries it).
    let bytes = glb_with_json(&textured_glb(), |j| {
        j.replacen("\"texCoord\":0", "\"texCoord\":1", 1)
    });
    let err = load_glb(&bytes).expect_err("texCoord set 1 must refuse");
    assert!(
        err.to_string().contains("texCoord set 1"),
        "refusal names the set: {err}"
    );
}

#[test]
fn planted_texture_transform_refuses() {
    let bytes = glb_with_json(&textured_glb(), |j| {
        j.replacen(
            "\"baseColorTexture\":{\"index\":0,\"texCoord\":0}",
            "\"baseColorTexture\":{\"extensions\":{\"KHR_texture_transform\":{}},\"index\":0,\"texCoord\":0}",
            1,
        )
    });
    let err = load_glb(&bytes).expect_err("KHR_texture_transform must refuse");
    assert!(
        err.to_string().contains("KHR_texture_transform"),
        "refusal names the extension: {err}"
    );
}

#[test]
fn planted_external_uri_image_refuses() {
    let bytes = glb_with_json(&textured_glb(), |j| {
        // Replace the whole images array with one uri image.
        let start = j.find("\"images\":[").unwrap();
        let end = j[start..].find(']').unwrap() + start;
        format!(
            "{}\"images\":[{{\"uri\":\"x.png\"}}]{}",
            &j[..start],
            &j[end + 1..]
        )
    });
    let err = load_glb(&bytes).expect_err("external uri image must refuse");
    assert!(
        err.to_string().contains("external uri"),
        "refusal names the cause: {err}"
    );
}

#[test]
fn planted_corrupt_accessor_still_refuses() {
    let bytes = glb_with_json(&textured_glb(), |j| {
        let acc = j.find("\"accessors\":[").unwrap();
        let rel = j[acc..].find("\"bufferView\":0").unwrap();
        let at = acc + rel;
        format!("{}99{}", &j[..at + 13], &j[at + 14..])
    });
    let err = load_glb(&bytes).expect_err("a bad accessor must refuse as before");
    assert!(err.to_string().contains("bufferView"), "{err}");
}

// ----------------------------------------------------------------
// Real estate fixture: import -> export -> import census
// equality. Path from TOROGAO_CH1_REAL_GLB or the estate
// default below (a Unity-exported character GLB with UVs and
// embedded textures).
// ----------------------------------------------------------------

#[test]
fn real_fixture_round_trip() {
    // The consumer-of-record's character GLB (brief fixture):
    // TEXCOORD_0 and TEXCOORD_1 on 8 primitives, 1 embedded
    // PNG, 1 skin, morph targets on 5 primitives. Its two
    // occlusion slots use texCoord set 1. Since Chapter 3
    // the file imports AS-IS (the fixture on disk is never
    // modified); the UV/texture census equality runs on the
    // file itself. Skin and morph census depth live in the
    // Chapter 2/3 fixture gates.
    let path = std::env::var("TOROGAO_CH1_REAL_GLB").unwrap_or_else(|_| {
        format!(
            "{}/.local/share/pax/solenne-20261222/ao-adoption-20261202/solenne_flip_successor.glb",
            std::env::var("HOME").unwrap_or_default()
        )
    });
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("real fixture {path} must be readable: {e}"));
    let unit = unit_from("m").unwrap();
    let s1 = load_glb(&bytes).expect("fixture imports as-is");
    assert_eq!(s1.images.len(), 1, "fixture carries one embedded image");
    assert_eq!(s1.images[0].mime, "image/png");
    assert_eq!(s1.parts.len(), 8, "eight mesh nodes become parts");
    assert!(
        s1.parts.iter().all(|(_, m)| m.uvs.is_some()),
        "fixture parts carry UVs"
    );
    assert!(
        s1.parts.iter().all(|(_, m)| m.uvs1.is_some()),
        "fixture parts carry TEXCOORD_1"
    );
    assert!(
        s1.parts.iter().any(|(_, m)| m
            .materials
            .iter()
            .any(|mat| mat.occlusion_map.is_some_and(|t| t.tex_coord == 1))),
        "the texCoord set 1 occlusion slots survive as-is"
    );
    let refs: Vec<(&str, &Mesh)> = s1.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let out1 = write_glb(
        &refs,
        &unit,
        &s1.images,
        &s1.samplers,
        &s1.skeletons,
        &s1.animations,
    )
    .expect("export");
    let s2 = load_glb(&out1).expect("re-export imports");
    assert_eq!(s1.images, s2.images, "image tables equal");
    assert_eq!(s1.samplers, s2.samplers, "sampler tables equal");
    assert_eq!(s1.parts.len(), s2.parts.len());
    for ((n1, m1), (n2, m2)) in s1.parts.iter().zip(s2.parts.iter()) {
        assert_eq!(n1, n2);
        assert_eq!(m1.verts.len(), m2.verts.len(), "{n1} verts");
        assert_eq!(m1.faces.len(), m2.faces.len(), "{n1} faces");
        assert_eq!(m1.uvs, m2.uvs, "{n1} uvs equal");
        assert_eq!(m1.uvs1, m2.uvs1, "{n1} uv1s equal");
        assert_eq!(m1.materials, m2.materials, "{n1} materials equal");
    }
    let refs2: Vec<(&str, &Mesh)> = s2.parts.iter().map(|(n, m)| (n.as_str(), m)).collect();
    let out2 = write_glb(
        &refs2,
        &unit,
        &s2.images,
        &s2.samplers,
        &s2.skeletons,
        &s2.animations,
    )
    .expect("export");
    assert_eq!(out1, out2, "second export byte-identical");
}
