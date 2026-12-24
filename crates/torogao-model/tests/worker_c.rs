//! Worker C acceptance tests: file formats (STL, OBJ, GLB,
//! 3MF, STEP), the PNG encoder, and the software renderer.
//!
//! Round trips go through the crate's own importers, so the
//! writer and reader halves check each other.

use std::collections::BTreeSet;

use torogao_model::export::{unit_from, write_3mf, write_glb, write_obj, write_step, write_stl};
use torogao_model::import::{load_glb, load_obj, load_stl};
use torogao_model::material::Material;
use torogao_model::mesh::Mesh;
use torogao_model::render::{View, encode_png, render_views};

fn boxed() -> Mesh {
    Mesh::box_at([2.0, 3.0, 4.0], [0.0, 0.0, 0.0])
}

/// Attach one material to every face of `mesh`.
fn with_material(mut mesh: Mesh) -> Mesh {
    mesh.materials.push(Material {
        name: "red".to_string(),
        base_color: [1.0, 0.0, 0.0, 1.0],
        metallic: 0.25,
        roughness: 0.5,
        emissive: [0.0, 0.0, 0.0],
        emissive_strength: 1.0,
        double_sided: false,
        ..Material::default()
    });
    for f in &mut mesh.faces {
        f.mat = Some(0);
    }
    mesh
}

fn bbox(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in &mesh.verts {
        for i in 0..3 {
            min[i] = min[i].min(v[i]);
            max[i] = max[i].max(v[i]);
        }
    }
    (min, max)
}

#[test]
fn unit_aliases_resolve() {
    assert_eq!(unit_from("m").unwrap().meters_per_unit, 1.0);
    assert_eq!(unit_from("MM").unwrap().meters_per_unit, 1e-3);
    assert_eq!(unit_from("millimetres").unwrap().name_3mf, "millimeter");
    assert_eq!(unit_from("micron").unwrap().meters_per_unit, 1e-6);
    assert_eq!(unit_from("Inch").unwrap().meters_per_unit, 0.0254);
    assert_eq!(unit_from("feet").unwrap().name_3mf, "foot");
    assert_eq!(unit_from("cm").unwrap().step_unit, ".CENTI.");
    assert!(unit_from("furlong").is_none());
}

#[test]
fn stl_round_trip_preserves_volume() {
    let mesh = boxed();
    let bytes = write_stl(&mesh);
    assert_eq!(bytes.len(), 84 + 12 * 50);
    let back = load_stl(&bytes).expect("STL round trip loads");
    assert_eq!(back.faces.len(), 12);
    let expected = mesh.signed_volume();
    let got = back.signed_volume();
    assert!(
        (got - expected).abs() <= expected.abs() * 0.001,
        "volume drift: expected {expected}, got {got}"
    );
}

#[test]
fn obj_round_trip_preserves_geometry() {
    let mesh = boxed();
    let text = write_obj(&[("widget", &mesh)]);
    assert!(text.contains("o widget"));
    let back = load_obj(&text).expect("OBJ round trip loads");
    assert_eq!(back.faces.len(), mesh.faces.len());
    let expected = mesh.signed_volume();
    let got = back.signed_volume();
    assert!(
        (got - expected).abs() <= expected.abs() * 0.001,
        "volume drift: expected {expected}, got {got}"
    );
    assert_eq!(bbox(&back), bbox(&mesh));
}

#[test]
fn glb_round_trip_preserves_bbox_and_material() {
    let mesh = with_material(boxed());
    let unit = unit_from("m").unwrap();
    let bytes = write_glb(&[("widget", &mesh)], &unit, &[], &[], &[], &[]).expect("export");
    assert_eq!(&bytes[0..4], b"glTF");
    let parts = load_glb(&bytes).expect("GLB round trip loads").parts;
    assert_eq!(parts.len(), 1);
    let (name, back) = &parts[0];
    assert_eq!(name, "widget");
    assert_eq!(back.faces.len(), mesh.faces.len());
    let (emin, emax) = bbox(&mesh);
    let (gmin, gmax) = bbox(back);
    for i in 0..3 {
        assert!(
            (gmin[i] - emin[i]).abs() <= 1e-6,
            "bbox min drift on axis {i}: {} vs {}",
            gmin[i],
            emin[i]
        );
        assert!(
            (gmax[i] - emax[i]).abs() <= 1e-6,
            "bbox max drift on axis {i}: {} vs {}",
            gmax[i],
            emax[i]
        );
    }
    assert_eq!(back.materials.len(), 1);
    assert_eq!(back.materials[0].name, "red");
    assert_eq!(back.materials[0].base_color, [1.0, 0.0, 0.0, 1.0]);
    assert!(back.faces.iter().all(|f| f.mat == Some(0)));
}

#[test]
fn glb_round_trip_at_millimeters_scales_to_metres() {
    // Scene authored in mm: a 1000-unit cube is 1 m across.
    // GLB stores metres, so after a metres round trip the part
    // measures 1 unit — the caller's unit rescale restores it.
    let mesh = Mesh::box_at([1000.0, 1000.0, 1000.0], [0.0, 0.0, 0.0]);
    let unit = unit_from("mm").unwrap();
    let bytes = write_glb(&[("cube", &mesh)], &unit, &[], &[], &[], &[]).expect("export");
    let parts = load_glb(&bytes).expect("GLB loads").parts;
    let (min, max) = bbox(&parts[0].1);
    for i in 0..3 {
        assert!((max[i] - min[i] - 1.0).abs() <= 1e-6);
    }
}

#[test]
fn threemf_is_a_zip_declaring_its_unit() {
    let mesh = boxed();
    let unit = unit_from("mm").unwrap();
    let bytes = write_3mf(&[("widget", &mesh)], &unit);
    assert_eq!(&bytes[0..2], b"PK");
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("unit=\"millimeter\""),
        "3MF declares its unit"
    );
    assert!(text.contains("[Content_Types].xml"));
    assert!(text.contains("3D/3dmodel.model"));
    assert!(text.contains("<triangle"));
}

#[test]
fn step_is_faceted_ap214_with_consistent_ids() {
    let mesh = boxed();
    let unit = unit_from("mm").unwrap();
    let text = write_step(&[("widget", &mesh)], &unit);
    assert!(text.contains("FILE_SCHEMA(('AP214IS'))"));
    assert!(text.contains("FACETED_BREP"));
    assert!(text.contains("CLOSED_SHELL"));
    assert!(text.contains("'widget'"), "part name present");
    assert!(text.contains("SI_UNIT(.MILLI., .METRE.)"));

    // Light self-check: entity definitions are sequential
    // from 1 with no gaps, and every referenced #id is defined.
    let mut defined: BTreeSet<u32> = BTreeSet::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix('#')
            && let Some(eq) = rest.find(" = ")
        {
            let id: u32 = rest[..eq].parse().expect("definition id parses");
            assert!(defined.insert(id), "duplicate definition #{id}");
        }
    }
    assert!(!defined.is_empty());
    let max_id = *defined.iter().max().unwrap();
    assert_eq!(
        defined.len() as u32,
        max_id,
        "definitions are sequential from 1"
    );
    assert_eq!(*defined.iter().min().unwrap(), 1);
    // Scan for every #<digits> reference anywhere in the file.
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let mut j = i + 1;
            let mut id: u32 = 0;
            let mut any = false;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                id = id * 10 + u32::from(bytes[j] - b'0');
                any = true;
                j += 1;
            }
            if any {
                assert!(defined.contains(&id), "reference #{id} is never defined");
            }
            i = j;
        } else {
            i += 1;
        }
    }
}

#[test]
fn png_encoder_writes_magic_and_ihdr() {
    let rgb: Vec<u8> = (0..18u8).collect();
    let png = encode_png(&rgb, 3, 2);
    assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_eq!(&png[12..16], b"IHDR");
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    assert_eq!((w, h), (3, 2));
}

/// Minimal decoder for this crate's own PNG flavour (8-bit
/// RGB, filter 0, zlib stored blocks) — enough to inspect
/// rendered pixels in tests.
fn decode_png_rgb(png: &[u8]) -> (u32, u32, Vec<u8>) {
    assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    let (mut w, mut h) = (0u32, 0u32);
    let mut idat: Vec<u8> = Vec::new();
    let mut off = 8usize;
    while off + 8 <= png.len() {
        let len = u32::from_be_bytes([png[off], png[off + 1], png[off + 2], png[off + 3]]) as usize;
        let kind = &png[off + 4..off + 8];
        let data = &png[off + 8..off + 8 + len];
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                h = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
            }
            b"IDAT" => idat.extend_from_slice(data),
            _ => {}
        }
        off += 8 + len + 4;
    }
    // zlib: 2-byte header, stored blocks, 4-byte Adler-32.
    assert_eq!(idat[0], 0x78);
    let mut raw: Vec<u8> = Vec::new();
    let mut pos = 2usize;
    loop {
        let header = idat[pos];
        pos += 1;
        let len = u16::from_le_bytes([idat[pos], idat[pos + 1]]) as usize;
        pos += 4; // LEN + NLEN
        raw.extend_from_slice(&idat[pos..pos + len]);
        pos += len;
        if header & 1 == 1 {
            break;
        }
    }
    let stride = w as usize * 3;
    let mut rgb = Vec::with_capacity(stride * h as usize);
    for y in 0..h as usize {
        let row = y * (stride + 1);
        assert_eq!(raw[row], 0, "filter byte is 0");
        rgb.extend_from_slice(&raw[row + 1..row + 1 + stride]);
    }
    (w, h, rgb)
}

#[test]
fn render_quad_has_geometry_in_all_quadrants() {
    let mesh = boxed();
    let png = render_views(&[("widget", &mesh)], View::Quad, 128);
    let (w, h, rgb) = decode_png_rgb(&png);
    assert_eq!((w, h), (128, 128));
    let background = [24u8, 24, 28];
    let half = 64usize;
    for (qx, qy) in [(0usize, 0usize), (1, 0), (0, 1), (1, 1)] {
        let mut non_bg = 0usize;
        for y in qy * half..(qy + 1) * half {
            for x in qx * half..(qx + 1) * half {
                let i = (y * w as usize + x) * 3;
                if rgb[i..i + 3] != background {
                    non_bg += 1;
                }
            }
        }
        assert!(
            non_bg > 100,
            "quadrant ({qx}, {qy}) has only {non_bg} non-background pixels"
        );
    }
}

#[test]
fn render_single_view_is_deterministic() {
    let mesh = with_material(boxed());
    let a = render_views(&[("widget", &mesh)], View::Iso, 96);
    let b = render_views(&[("widget", &mesh)], View::Iso, 96);
    assert_eq!(a, b, "same input, same bytes");
    let (w, h, _) = decode_png_rgb(&a);
    assert_eq!((w, h), (96, 96));
}
