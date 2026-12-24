//! Mesh exporters: binary STL, Wavefront OBJ, binary glTF 2.0
//! (GLB), 3MF, and STEP AP214 Part 21 (faceted).
//!
//! Clean-room implementations written from the public format
//! specifications (glTF 2.0, 3MF Core, ISO 10303-21 / AP214,
//! and the de-facto STL and OBJ layouts). No third-party code.
//!
//! Conventions (per the crate design contract):
//! - Internal geometry is Z-up, in *scene units*.
//! - GLB export converts to metres and to Y-up as `(x, z, -y)`.
//! - 3MF declares its unit and writes scene-unit coordinates
//!   (3MF is natively Z-up, so no axis conversion).
//! - STL and OBJ have no unit field: raw scene units.
//! - STEP writes scene-unit coordinates and declares the
//!   matching length unit (see [`UnitScale::step_unit`]).

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::document::OpError;
use crate::mesh::Mesh;
use crate::skin::{
    AnimPath, AnimTarget, AnimValues, Animation, Interpolation, Skeleton, check_animation,
    check_skin_binding, compute_inverse_bind, mat_crate_to_gltf, mat_from_col_major,
    mat_to_col_major, trs_crate_to_gltf,
};

// ----------------------------------------------------------------
// Units
// ----------------------------------------------------------------

/// How one scene unit relates to the physical world, for the
/// formats that declare or convert units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitScale {
    /// Metres represented by one scene unit (e.g. `1e-3` when
    /// the scene is modelled in millimetres).
    pub meters_per_unit: f64,
    /// The value written to the 3MF `model/@unit` attribute
    /// (`micron`, `millimeter`, `centimeter`, `meter`, `inch`,
    /// `foot`).
    pub name_3mf: &'static str,
    /// The STEP length-unit key. For metric units this is the
    /// `SI_UNIT` prefix enum literal as it appears in Part 21
    /// text (`.MICRO.`, `.MILLI.`, `.CENTI.`, or `$` for metre,
    /// where `$` is Part 21 for "attribute omitted"). For
    /// imperial units it is the conversion-based unit name
    /// (`INCH` or `FOOT`); the STEP writer then emits a
    /// `CONVERSION_BASED_UNIT` against an SI millimetre unit
    /// with the exact conversion factor, so the declared unit
    /// always matches the written coordinates.
    pub step_unit: &'static str,
}

/// Resolve a unit symbol or alias (case-insensitive) to its
/// scale. Accepted symbols and aliases:
///
/// | symbol | aliases | metres/unit |
/// |--------|---------|-------------|
/// | `um` | `micron(s)`, `micrometer(s)`, `micrometre(s)` | 1e-6 |
/// | `mm` | `millimeter(s)`, `millimetre(s)` | 1e-3 |
/// | `cm` | `centimeter(s)`, `centimetre(s)` | 1e-2 |
/// | `m`  | `meter(s)`, `metre(s)` | 1.0 |
/// | `in` | `inch`, `inches` | 0.0254 |
/// | `ft` | `foot`, `feet` | 0.3048 |
///
/// Returns `None` for anything else.
pub fn unit_from(symbol: &str) -> Option<UnitScale> {
    let s = symbol.trim().to_ascii_lowercase();
    let scale = match s.as_str() {
        "um" | "micron" | "microns" | "micrometer" | "micrometers" | "micrometre"
        | "micrometres" => UnitScale {
            meters_per_unit: 1e-6,
            name_3mf: "micron",
            step_unit: ".MICRO.",
        },
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => UnitScale {
            meters_per_unit: 1e-3,
            name_3mf: "millimeter",
            step_unit: ".MILLI.",
        },
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => UnitScale {
            meters_per_unit: 1e-2,
            name_3mf: "centimeter",
            step_unit: ".CENTI.",
        },
        "m" | "meter" | "meters" | "metre" | "metres" => UnitScale {
            meters_per_unit: 1.0,
            name_3mf: "meter",
            step_unit: "$",
        },
        "in" | "inch" | "inches" => UnitScale {
            meters_per_unit: 0.0254,
            name_3mf: "inch",
            step_unit: "INCH",
        },
        "ft" | "foot" | "feet" => UnitScale {
            meters_per_unit: 0.3048,
            name_3mf: "foot",
            step_unit: "FOOT",
        },
        _ => return None,
    };
    Some(scale)
}

// ----------------------------------------------------------------
// Shared helpers
// ----------------------------------------------------------------

/// CRC-32 (IEEE 802.3 polynomial, reflected) as used by ZIP and
/// PNG. Table generated at compile time.
const fn make_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = make_crc_table();

pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
        crc = CRC_TABLE[idx] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Unit face normal of face `fi`, or `[0, 0, 1]` for a
/// degenerate (zero-area) face so exporters never emit NaNs.
fn unit_face_normal(mesh: &Mesh, fi: usize) -> [f64; 3] {
    let n = mesh.face_normal(fi);
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 0.0 && len.is_finite() {
        [n[0] / len, n[1] / len, n[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Shortest round-trip decimal for `v` (Rust's `Display` for
/// `f64` has exactly that property), used by the text formats.
fn fmt_num(v: f64) -> String {
    if v == 0.0 {
        // Normalise -0.0 to 0.
        "0".to_string()
    } else {
        format!("{v}")
    }
}

// ----------------------------------------------------------------
// STL (binary)
// ----------------------------------------------------------------

/// Binary STL: 80-byte header (zeroed), little-endian triangle
/// count, then per face a facet normal and three vertices as
/// `f32`, plus a zero attribute word. Scene units, Z-up as-is.
pub fn write_stl(mesh: &Mesh) -> Vec<u8> {
    let mut out = Vec::with_capacity(84 + mesh.faces.len() * 50);
    out.extend_from_slice(&[0u8; 80]);
    out.extend_from_slice(&(mesh.faces.len() as u32).to_le_bytes());
    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = unit_face_normal(mesh, fi);
        for c in n {
            out.extend_from_slice(&(c as f32).to_le_bytes());
        }
        for vi in f.verts {
            let p = mesh.verts[vi as usize];
            for c in p {
                out.extend_from_slice(&(c as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}

// ----------------------------------------------------------------
// OBJ
// ----------------------------------------------------------------

/// OBJ part names cannot contain whitespace (the `o` line is
/// space-delimited on re-import by many tools); map any
/// non-`[A-Za-z0-9_.-]` character to `_`.
fn obj_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Wavefront OBJ: one `o <name>` group per part, `v` lines for
/// every vertex (global 1-based indexing across parts), `vt`
/// lines parallel to `v` when the part carries UVs, and `f`
/// lines per face (`f a/a b/b c/c` with UVs, plain otherwise).
/// Scene units, Z-up as-is; no material library is emitted.
pub fn write_obj(parts: &[(&str, &Mesh)]) -> String {
    let mut out = String::new();
    out.push_str("# torogao-model OBJ export\n");
    let mut base: u32 = 0; // vertices emitted so far
    for (name, mesh) in parts {
        out.push_str(&format!("o {}\n", obj_name(name)));
        for v in &mesh.verts {
            out.push_str(&format!(
                "v {} {} {}\n",
                fmt_num(v[0]),
                fmt_num(v[1]),
                fmt_num(v[2])
            ));
        }
        if let Some(uvs) = &mesh.uvs {
            for t in uvs {
                out.push_str(&format!(
                    "vt {} {}\n",
                    fmt_num(f64::from(t[0])),
                    fmt_num(f64::from(t[1]))
                ));
            }
        }
        for f in &mesh.faces {
            if mesh.uvs.is_some() {
                out.push_str(&format!(
                    "f {0}/{0} {1}/{1} {2}/{2}\n",
                    base + f.verts[0] + 1,
                    base + f.verts[1] + 1,
                    base + f.verts[2] + 1
                ));
            } else {
                out.push_str(&format!(
                    "f {} {} {}\n",
                    base + f.verts[0] + 1,
                    base + f.verts[1] + 1,
                    base + f.verts[2] + 1
                ));
            }
        }
        base += mesh.verts.len() as u32;
    }
    out
}

// ----------------------------------------------------------------
// GLB (binary glTF 2.0)
// ----------------------------------------------------------------

/// Append `bytes` to the GLB binary buffer at a 4-byte aligned
/// offset; returns `(byte_offset, byte_length)` for the view.
fn push_view(bin: &mut Vec<u8>, bytes: &[u8]) -> (usize, usize) {
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let offset = bin.len();
    bin.extend_from_slice(bytes);
    (offset, bytes.len())
}

fn f32_bytes(vals: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vals.len() * 4);
    for v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn u32_bytes(vals: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vals.len() * 4);
    for v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn u16_bytes(vals: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vals.len() * 2);
    for v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn refused(msg: impl Into<String>) -> OpError {
    OpError::Refused(msg.into())
}

/// The document-visible GLB export validation, run before
/// any byte is written (a refusal writes nothing):
/// - every part's skin data is lawful (weight rows
///   normalised or all-zero, arrays parallel to verts —
///   the geometric invariant gate is NOT imposed here:
///   imported game meshes lawfully carry degenerate faces
///   and open edges);
/// - every part's skin binding resolves against the
///   skeleton table and its joint indices are in range;
/// - a skinned part carries its joint/weight arrays;
/// - every material texture slot's texCoord set is 0, or 1
///   on a part carrying a second UV set; any other set
///   refuses by name;
/// - every animation channel's shape and target resolve
///   against the exported parts and the skeleton table.
fn validate_glb_export(
    parts: &[(&str, &Mesh)],
    skeletons: &[Skeleton],
    animations: &[Animation],
) -> Result<(), OpError> {
    for (name, mesh) in parts {
        let skin_failures = crate::skin::skin_row_failures(mesh);
        if !skin_failures.is_empty() {
            return Err(refused(format!(
                "GLB export refused: part '{name}' has unlawful skin data: {}",
                skin_failures.join("; ")
            )));
        }
        check_skin_binding(name, mesh, skeletons).map_err(|e| match e {
            OpError::Refused(m) => refused(format!("GLB export refused: {m}")),
            other => other,
        })?;
        if mesh.skin.is_some() && (mesh.joints.is_none() || mesh.skin_weights.is_none()) {
            return Err(refused(format!(
                "GLB export refused: part '{name}' is bound to a skin but carries no joint/weight arrays"
            )));
        }
        for mat in &mesh.materials {
            for slot in mat.texture_slots().into_iter().flatten() {
                match slot.tex_coord {
                    0 => {}
                    1 => {
                        if mesh.uvs1.is_none() {
                            return Err(refused(format!(
                                "GLB export refused: part '{name}' material '{}' uses texCoord set 1, but the part carries no second UV set (uvs1)",
                                mat.name
                            )));
                        }
                    }
                    other => {
                        return Err(refused(format!(
                            "GLB export refused: part '{name}' material '{}' uses texCoord set {other} (only sets 0 and 1 are supported)",
                            mat.name
                        )));
                    }
                }
            }
        }
    }
    for anim in animations {
        let lookup = |name: &str| {
            parts
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, m)| std::sync::Arc::new((*m).clone()))
        };
        check_animation(anim, &lookup, skeletons).map_err(|e| match e {
            OpError::Refused(m) => refused(format!("GLB export refused: {m}")),
            other => other,
        })?;
    }
    Ok(())
}

/// Builds the glTF `textures` array for one export:
/// distinct (image, sampler) pairs in first-appearance
/// order. A slot whose image or sampler index falls outside
/// the document tables is skipped (it cannot be written
/// lawfully); slots authored through the DSL or read by the
/// importer are always in range.
struct TextureCtx<'a> {
    images: &'a [crate::texture::GlbImage],
    samplers: &'a [crate::texture::GlbSampler],
    textures: Vec<Value>,
    index: BTreeMap<(u32, Option<u32>), u32>,
}

impl TextureCtx<'_> {
    fn texture_for(&mut self, tref: crate::texture::TextureRef) -> Option<u32> {
        if (tref.image as usize) >= self.images.len() {
            return None;
        }
        if let Some(s) = tref.sampler
            && (s as usize) >= self.samplers.len()
        {
            return None;
        }
        let key = (tref.image, tref.sampler);
        if let Some(&i) = self.index.get(&key) {
            return Some(i);
        }
        let mut tex = Map::new();
        tex.insert("source".to_string(), json!(tref.image));
        if let Some(s) = tref.sampler {
            tex.insert("sampler".to_string(), json!(s));
        }
        let i = self.textures.len() as u32;
        self.textures.push(Value::Object(tex));
        self.index.insert(key, i);
        Some(i)
    }

    fn info_for(&mut self, slot: Option<crate::texture::TextureRef>) -> Option<Value> {
        let tref = slot?;
        let idx = self.texture_for(tref)?;
        Some(json!({ "index": idx, "texCoord": tref.tex_coord }))
    }
}

/// Convert one crate material to a glTF material object.
/// Colour factors are written verbatim (they are stored
/// linear; the DSL converts display sRGB to linear when a
/// material is authored). Alpha below 1 selects
/// `alphaMode: "BLEND"`. A non-default emissive strength uses
/// the `KHR_materials_emissive_strength` extension. Texture
/// slots that are set become textureInfo entries.
fn glb_material(mat: &crate::material::Material, tex: &mut TextureCtx) -> Value {
    let mut pbr = Map::new();
    pbr.insert(
        "baseColorFactor".to_string(),
        json!([
            f64::from(mat.base_color[0]),
            f64::from(mat.base_color[1]),
            f64::from(mat.base_color[2]),
            f64::from(mat.base_color[3])
        ]),
    );
    pbr.insert("metallicFactor".to_string(), json!(f64::from(mat.metallic)));
    pbr.insert(
        "roughnessFactor".to_string(),
        json!(f64::from(mat.roughness)),
    );
    if let Some(info) = tex.info_for(mat.base_color_map) {
        pbr.insert("baseColorTexture".to_string(), info);
    }
    if let Some(info) = tex.info_for(mat.metallic_roughness_map) {
        pbr.insert("metallicRoughnessTexture".to_string(), info);
    }
    let mut obj = Map::new();
    if !mat.name.is_empty() {
        obj.insert("name".to_string(), json!(mat.name));
    }
    obj.insert("pbrMetallicRoughness".to_string(), Value::Object(pbr));
    if let Some(info) = tex.info_for(mat.normal_map) {
        obj.insert("normalTexture".to_string(), info);
    }
    if let Some(info) = tex.info_for(mat.emissive_map) {
        obj.insert("emissiveTexture".to_string(), info);
    }
    if let Some(info) = tex.info_for(mat.occlusion_map) {
        obj.insert("occlusionTexture".to_string(), info);
    }
    if mat.emissive != [0.0, 0.0, 0.0] {
        obj.insert(
            "emissiveFactor".to_string(),
            json!([
                f64::from(mat.emissive[0]),
                f64::from(mat.emissive[1]),
                f64::from(mat.emissive[2])
            ]),
        );
    }
    if mat.base_color[3] < 1.0 {
        obj.insert("alphaMode".to_string(), json!("BLEND"));
    }
    if mat.double_sided {
        obj.insert("doubleSided".to_string(), json!(true));
    }
    if mat.emissive_strength != 1.0 {
        let mut ext = Map::new();
        ext.insert(
            "emissiveStrength".to_string(),
            json!(f64::from(mat.emissive_strength)),
        );
        let mut extensions = Map::new();
        extensions.insert(
            "KHR_materials_emissive_strength".to_string(),
            Value::Object(ext),
        );
        obj.insert("extensions".to_string(), Value::Object(extensions));
    }
    Value::Object(obj)
}

/// Binary glTF 2.0. One node + mesh per part; each part's faces
/// are grouped by material into primitives. Positions are
/// non-indexed triangles (three corners per face) converted
/// Z-up -> Y-up as `(x, z, -y)` and scaled to metres; normals
/// are flat face normals converted the same way; a part
/// carrying UVs writes TEXCOORD_0 (and TEXCOORD_1 for the
/// second set) from the welded verts of each corner; indices
/// are `u32` and sequential over the non-indexed corners. The
/// document's images are embedded into the same BIN buffer
/// (one bufferView each, after the geometry views) and the
/// samplers/textures arrays are written from the document
/// tables and the materials' set slots. One buffer holds all
/// views. JSON is built with `serde_json`.
///
/// Skins: after the part nodes, one node subtree per
/// skeleton is synthesised — a named root node whose
/// children are the root joints, and one node per joint
/// carrying its (converted) local TRS and its child joints.
/// A skinned part's node names its `skin`; JOINTS_0
/// (`u16` VEC4) and WEIGHTS_0 (`f32` VEC4) attributes are
/// written per primitive, and each skin writes its
/// inverseBindMatrices accessor (the carried matrices, or
/// ones computed from bind-pose world TRS where a joint
/// carries none). Animations are written last, their
/// channels referencing the same synthesised node indices.
/// All document-visible validation runs first (see
/// [`validate_glb_export`]); a refusal writes nothing.
#[allow(clippy::too_many_arguments)]
pub fn write_glb(
    parts: &[(&str, &Mesh)],
    unit: &UnitScale,
    images: &[crate::texture::GlbImage],
    samplers: &[crate::texture::GlbSampler],
    skeletons: &[Skeleton],
    animations: &[Animation],
) -> Result<Vec<u8>, OpError> {
    validate_glb_export(parts, skeletons, animations)?;
    let scale = unit.meters_per_unit;
    let conv = |p: [f64; 3]| -> [f32; 3] {
        [
            (p[0] * scale) as f32,
            (p[2] * scale) as f32,
            (-p[1] * scale) as f32,
        ]
    };
    let conv_dir = |d: [f64; 3]| -> [f32; 3] { [d[0] as f32, d[2] as f32, -d[1] as f32] };

    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let mut any_emissive_strength = false;
    let mut tex = TextureCtx {
        images,
        samplers,
        textures: Vec::new(),
        index: BTreeMap::new(),
    };
    // Node indices of the part nodes, parallel to `parts`
    // (the shared node-synthesis pass: skin and animation
    // export below reference these same indices).
    let mut part_nodes: Vec<usize> = Vec::with_capacity(parts.len());

    for (name, mesh) in parts {
        // Group face indices by material, in first-appearance
        // order. Out-of-range material indices fall back to the
        // unmaterialed group.
        let mut groups: Vec<(Option<u32>, Vec<usize>)> = Vec::new();
        for (fi, f) in mesh.faces.iter().enumerate() {
            let key = match f.mat {
                Some(mi) if (mi as usize) < mesh.materials.len() => Some(mi),
                _ => None,
            };
            match groups.iter().position(|(k, _)| *k == key) {
                Some(pos) => groups[pos].1.push(fi),
                None => groups.push((key, vec![fi])),
            }
        }
        // Map this mesh's material indices to global glTF
        // material indices, appending in group order.
        let mut global_mat: BTreeMap<u32, u32> = BTreeMap::new();
        for (key, _) in &groups {
            if let Some(mi) = key
                && !global_mat.contains_key(mi)
            {
                let mat = &mesh.materials[*mi as usize];
                if mat.emissive_strength != 1.0 {
                    any_emissive_strength = true;
                }
                global_mat.insert(*mi, materials.len() as u32);
                materials.push(glb_material(mat, &mut tex));
            }
        }

        let mut primitives: Vec<Value> = Vec::new();
        for (key, face_list) in &groups {
            let ncorner = face_list.len() * 3;
            let mut positions: Vec<f32> = Vec::with_capacity(ncorner * 3);
            let mut normals: Vec<f32> = Vec::with_capacity(ncorner * 3);
            let mut texcoords: Vec<f32> =
                Vec::with_capacity(if mesh.uvs.is_some() { ncorner * 2 } else { 0 });
            let mut texcoords1: Vec<f32> =
                Vec::with_capacity(if mesh.uvs1.is_some() { ncorner * 2 } else { 0 });
            let mut joints_flat: Vec<u16> =
                Vec::with_capacity(if mesh.skin.is_some() { ncorner * 4 } else { 0 });
            let mut weights_flat: Vec<f32> =
                Vec::with_capacity(if mesh.skin.is_some() { ncorner * 4 } else { 0 });
            let mut indices: Vec<u32> = Vec::with_capacity(ncorner);
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for &fi in face_list {
                let f = &mesh.faces[fi];
                let n = conv_dir(unit_face_normal(mesh, fi));
                for vi in f.verts {
                    let p = conv(mesh.verts[vi as usize]);
                    for axis in 0..3 {
                        min[axis] = min[axis].min(p[axis]);
                        max[axis] = max[axis].max(p[axis]);
                    }
                    positions.extend_from_slice(&p);
                    normals.extend_from_slice(&n);
                    if let Some(uvs) = &mesh.uvs {
                        texcoords.extend_from_slice(&uvs[vi as usize]);
                    }
                    if let Some(uvs1) = &mesh.uvs1 {
                        texcoords1.extend_from_slice(&uvs1[vi as usize]);
                    }
                    if let (Some(js), Some(ws)) = (&mesh.joints, &mesh.skin_weights) {
                        joints_flat.extend_from_slice(&js[vi as usize]);
                        weights_flat.extend_from_slice(&ws[vi as usize]);
                    }
                    indices.push(indices.len() as u32);
                }
            }
            let (poff, plen) = push_view(&mut bin, &f32_bytes(&positions));
            let pos_view = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0, "byteOffset": poff, "byteLength": plen,
                "target": 34962
            }));
            let pos_acc = accessors.len();
            accessors.push(json!({
                "bufferView": pos_view, "componentType": 5126,
                "count": ncorner, "type": "VEC3",
                "min": [f64::from(min[0]), f64::from(min[1]), f64::from(min[2])],
                "max": [f64::from(max[0]), f64::from(max[1]), f64::from(max[2])]
            }));
            let (noff, nlen) = push_view(&mut bin, &f32_bytes(&normals));
            let nrm_view = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0, "byteOffset": noff, "byteLength": nlen,
                "target": 34962
            }));
            let nrm_acc = accessors.len();
            accessors.push(json!({
                "bufferView": nrm_view, "componentType": 5126,
                "count": ncorner, "type": "VEC3"
            }));
            let (ioff, ilen) = push_view(&mut bin, &u32_bytes(&indices));
            let idx_view = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0, "byteOffset": ioff, "byteLength": ilen,
                "target": 34963
            }));
            let idx_acc = accessors.len();
            accessors.push(json!({
                "bufferView": idx_view, "componentType": 5125,
                "count": ncorner, "type": "SCALAR"
            }));
            let mut attributes = Map::new();
            attributes.insert("POSITION".to_string(), json!(pos_acc));
            attributes.insert("NORMAL".to_string(), json!(nrm_acc));
            if mesh.uvs.is_some() {
                let (toff, tlen) = push_view(&mut bin, &f32_bytes(&texcoords));
                let tex_view = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0, "byteOffset": toff, "byteLength": tlen,
                    "target": 34962
                }));
                let tex_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": tex_view, "componentType": 5126,
                    "count": ncorner, "type": "VEC2"
                }));
                attributes.insert("TEXCOORD_0".to_string(), json!(tex_acc));
            }
            if mesh.uvs1.is_some() {
                let (toff, tlen) = push_view(&mut bin, &f32_bytes(&texcoords1));
                let tex_view = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0, "byteOffset": toff, "byteLength": tlen,
                    "target": 34962
                }));
                let tex_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": tex_view, "componentType": 5126,
                    "count": ncorner, "type": "VEC2"
                }));
                attributes.insert("TEXCOORD_1".to_string(), json!(tex_acc));
            }
            if mesh.skin.is_some() {
                let (joff, jlen) = push_view(&mut bin, &u16_bytes(&joints_flat));
                let j_view = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0, "byteOffset": joff, "byteLength": jlen,
                    "target": 34962
                }));
                let j_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": j_view, "componentType": 5123,
                    "count": ncorner, "type": "VEC4"
                }));
                attributes.insert("JOINTS_0".to_string(), json!(j_acc));
                let (woff, wlen) = push_view(&mut bin, &f32_bytes(&weights_flat));
                let w_view = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0, "byteOffset": woff, "byteLength": wlen,
                    "target": 34962
                }));
                let w_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": w_view, "componentType": 5126,
                    "count": ncorner, "type": "VEC4"
                }));
                attributes.insert("WEIGHTS_0".to_string(), json!(w_acc));
            }
            let mut prim = Map::new();
            // Morph targets: one POSITION-delta accessor per
            // target, over this primitive's non-indexed
            // corners in the same order as POSITION. Deltas
            // are directions: converted Z-up -> Y-up and
            // scaled to metres like positions (no translation).
            if !mesh.targets.is_empty() {
                let mut target_objs: Vec<Value> = Vec::with_capacity(mesh.targets.len());
                for target in &mesh.targets {
                    let mut deltas: Vec<f32> = Vec::with_capacity(ncorner * 3);
                    for &fi in face_list {
                        let f = &mesh.faces[fi];
                        for vi in f.verts {
                            let d = target.pos_deltas[vi as usize];
                            deltas.push((f64::from(d[0]) * scale) as f32);
                            deltas.push((f64::from(d[2]) * scale) as f32);
                            deltas.push((-f64::from(d[1]) * scale) as f32);
                        }
                    }
                    let (doff, dlen) = push_view(&mut bin, &f32_bytes(&deltas));
                    let d_view = buffer_views.len();
                    buffer_views.push(json!({
                        "buffer": 0, "byteOffset": doff, "byteLength": dlen,
                        "target": 34962
                    }));
                    let d_acc = accessors.len();
                    accessors.push(json!({
                        "bufferView": d_view, "componentType": 5126,
                        "count": ncorner, "type": "VEC3"
                    }));
                    target_objs.push(json!({ "POSITION": d_acc }));
                }
                prim.insert("targets".to_string(), Value::Array(target_objs));
            }
            prim.insert("attributes".to_string(), Value::Object(attributes));
            prim.insert("indices".to_string(), json!(idx_acc));
            prim.insert("mode".to_string(), json!(4));
            if let Some(mi) = key {
                prim.insert("material".to_string(), json!(global_mat[mi]));
            }
            primitives.push(Value::Object(prim));
        }

        let mesh_idx = meshes.len();
        let mut mesh_obj = Map::new();
        mesh_obj.insert("name".to_string(), json!(name));
        mesh_obj.insert("primitives".to_string(), Value::Array(primitives));
        if !mesh.targets.is_empty() {
            // Default weights are written only when some
            // weight is non-zero (an all-zero weights array
            // and an absent one mean the same thing, and the
            // absent form keeps the round trip byte-stable).
            if mesh.weights.iter().any(|w| *w != 0.0) {
                let ws: Vec<f64> = mesh
                    .targets
                    .iter()
                    .enumerate()
                    .map(|(i, _)| f64::from(mesh.weights.get(i).copied().unwrap_or(0.0)))
                    .collect();
                mesh_obj.insert("weights".to_string(), json!(ws));
            }
            let names: Vec<&str> = mesh.targets.iter().map(|t| t.name.as_str()).collect();
            mesh_obj.insert("extras".to_string(), json!({ "targetNames": names }));
        }
        meshes.push(Value::Object(mesh_obj));
        part_nodes.push(nodes.len());
        let mut node_obj = Map::new();
        node_obj.insert("name".to_string(), json!(name));
        node_obj.insert("mesh".to_string(), json!(mesh_idx));
        if let Some(skin_idx) = mesh.skin {
            node_obj.insert("skin".to_string(), json!(skin_idx));
        }
        nodes.push(Value::Object(node_obj));
    }

    // ---- skeleton node synthesis ----------------------------
    // One subtree per skeleton, in table order: a named root
    // node (the glTF skin `skeleton`), then one node per
    // joint with its local TRS converted back to glTF space
    // (translations scaled to metres) and its child joints.
    // `joint_nodes[si][ji]` is joint `ji`'s node index.
    let mut joint_nodes: Vec<Vec<usize>> = Vec::with_capacity(skeletons.len());
    let mut skin_objs: Vec<Value> = Vec::with_capacity(skeletons.len());
    let mut scene_roots: Vec<usize> = part_nodes.clone();
    for skeleton in skeletons {
        let root_node = nodes.len();
        scene_roots.push(root_node);
        let mut this_joints: Vec<usize> = Vec::with_capacity(skeleton.joints.len());
        for (ji, _) in skeleton.joints.iter().enumerate() {
            this_joints.push(root_node + 1 + ji);
        }
        let roots: Vec<usize> = skeleton
            .joints
            .iter()
            .enumerate()
            .filter(|(_, j)| j.parent.is_none())
            .map(|(ji, _)| this_joints[ji])
            .collect();
        let mut root_obj = Map::new();
        root_obj.insert("name".to_string(), json!(skeleton.name));
        if !roots.is_empty() {
            root_obj.insert("children".to_string(), json!(roots));
        }
        nodes.push(Value::Object(root_obj));
        for (ji, joint) in skeleton.joints.iter().enumerate() {
            let children: Vec<usize> = skeleton
                .joints
                .iter()
                .enumerate()
                .filter(|(_, j)| j.parent == Some(ji as u32))
                .map(|(ci, _)| this_joints[ci])
                .collect();
            let (t, r, s) = trs_crate_to_gltf(joint.translation, joint.rotation, joint.scale);
            let mut obj = Map::new();
            obj.insert("name".to_string(), json!(joint.name));
            obj.insert(
                "translation".to_string(),
                json!([t[0] * scale, t[1] * scale, t[2] * scale]),
            );
            obj.insert("rotation".to_string(), json!([r[0], r[1], r[2], r[3]]));
            obj.insert("scale".to_string(), json!([s[0], s[1], s[2]]));
            if !children.is_empty() {
                obj.insert("children".to_string(), json!(children));
            }
            nodes.push(Value::Object(obj));
        }
        // Inverse bind matrices: the carried matrix per
        // joint, or one computed from bind-pose world TRS.
        // The crate-space matrix's translation is scaled to
        // metres before the axis conversion back (the linear
        // part is scale-free, as for positions).
        let mut ibm_bytes: Vec<u8> = Vec::with_capacity(skeleton.joints.len() * 64);
        for (ji, joint) in skeleton.joints.iter().enumerate() {
            let carried = joint
                .inverse_bind
                .unwrap_or_else(|| compute_inverse_bind(skeleton, ji));
            let mut m = mat_from_col_major(&carried);
            m[0][3] *= scale;
            m[1][3] *= scale;
            m[2][3] *= scale;
            let gltf = mat_crate_to_gltf(&m);
            for v in mat_to_col_major(&gltf) {
                ibm_bytes.extend_from_slice(&(v as f32).to_le_bytes());
            }
        }
        let (ioff, ilen) = push_view(&mut bin, &ibm_bytes);
        let ibm_view = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0, "byteOffset": ioff, "byteLength": ilen
        }));
        let ibm_acc = accessors.len();
        accessors.push(json!({
            "bufferView": ibm_view, "componentType": 5126,
            "count": skeleton.joints.len(), "type": "MAT4"
        }));
        let mut skin_obj = Map::new();
        if !skeleton.name.is_empty() {
            skin_obj.insert("name".to_string(), json!(skeleton.name));
        }
        skin_obj.insert("joints".to_string(), json!(this_joints));
        skin_obj.insert("skeleton".to_string(), json!(root_node));
        skin_obj.insert("inverseBindMatrices".to_string(), json!(ibm_acc));
        skin_objs.push(Value::Object(skin_obj));
        joint_nodes.push(this_joints);
    }

    // Embed the document images into the BIN buffer, after
    // every geometry view (deterministic order: table order).
    let mut image_objs: Vec<Value> = Vec::with_capacity(images.len());
    for img in images {
        let (off, len) = push_view(&mut bin, &img.bytes);
        let view = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0, "byteOffset": off, "byteLength": len
        }));
        let mut obj = Map::new();
        obj.insert("bufferView".to_string(), json!(view));
        obj.insert("mimeType".to_string(), json!(img.mime));
        if !img.name.is_empty() {
            obj.insert("name".to_string(), json!(img.name));
        }
        image_objs.push(Value::Object(obj));
    }
    let sampler_objs: Vec<Value> = samplers
        .iter()
        .map(|s| {
            let mut obj = Map::new();
            if !s.name.is_empty() {
                obj.insert("name".to_string(), json!(s.name));
            }
            if let Some(f) = s.mag_filter {
                obj.insert("magFilter".to_string(), json!(f));
            }
            if let Some(f) = s.min_filter {
                obj.insert("minFilter".to_string(), json!(f));
            }
            obj.insert("wrapS".to_string(), json!(s.wrap_s));
            obj.insert("wrapT".to_string(), json!(s.wrap_t));
            Value::Object(obj)
        })
        .collect();

    // ---- animations ----------------------------------------
    // Channels reference the node indices synthesised above
    // (part nodes and joint nodes) — the one shared pass.
    // Values convert back to glTF space: translations by
    // the point map (scaled to metres), rotations by
    // quaternion conjugation, scales by the axis swap,
    // weights verbatim.
    let mut anim_objs: Vec<Value> = Vec::with_capacity(animations.len());
    for anim in animations {
        let mut sampler_objs: Vec<Value> = Vec::with_capacity(anim.channels.len());
        let mut channel_objs: Vec<Value> = Vec::with_capacity(anim.channels.len());
        for channel in &anim.channels {
            let (toff, tlen) = push_view(&mut bin, &f32_bytes(&channel.times));
            let t_view = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0, "byteOffset": toff, "byteLength": tlen
            }));
            let t_min = channel.times.iter().copied().fold(f32::INFINITY, f32::min);
            let t_max = channel
                .times
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            let t_acc = accessors.len();
            accessors.push(json!({
                "bufferView": t_view, "componentType": 5126,
                "count": channel.times.len(), "type": "SCALAR",
                "min": [f64::from(t_min)], "max": [f64::from(t_max)]
            }));
            let (out_bytes, out_type) = match &channel.values {
                AnimValues::Vec3s(vs) => {
                    let mut flat: Vec<f32> = Vec::with_capacity(vs.len() * 3);
                    for v in vs {
                        let g = match channel.path {
                            AnimPath::Translation => [
                                (f64::from(v[0]) * scale) as f32,
                                (f64::from(v[2]) * scale) as f32,
                                (-f64::from(v[1]) * scale) as f32,
                            ],
                            _ => [v[0], v[2], v[1]],
                        };
                        flat.extend_from_slice(&g);
                    }
                    (f32_bytes(&flat), "VEC3")
                }
                AnimValues::Quats(vs) => {
                    let mut flat: Vec<f32> = Vec::with_capacity(vs.len() * 4);
                    for q in vs {
                        let (_, rq, _) = trs_crate_to_gltf(
                            [0.0; 3],
                            [
                                f64::from(q[0]),
                                f64::from(q[1]),
                                f64::from(q[2]),
                                f64::from(q[3]),
                            ],
                            [1.0; 3],
                        );
                        flat.extend_from_slice(&[
                            rq[0] as f32,
                            rq[1] as f32,
                            rq[2] as f32,
                            rq[3] as f32,
                        ]);
                    }
                    (f32_bytes(&flat), "VEC4")
                }
                AnimValues::Scalars(vs) => (f32_bytes(vs), "SCALAR"),
            };
            let out_count = match &channel.values {
                AnimValues::Vec3s(vs) => vs.len(),
                AnimValues::Quats(vs) => vs.len(),
                AnimValues::Scalars(vs) => vs.len(),
            };
            let (ooff, olen) = push_view(&mut bin, &out_bytes);
            let o_view = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0, "byteOffset": ooff, "byteLength": olen
            }));
            let o_acc = accessors.len();
            accessors.push(json!({
                "bufferView": o_view, "componentType": 5126,
                "count": out_count, "type": out_type
            }));
            let mut sampler_obj = Map::new();
            sampler_obj.insert("input".to_string(), json!(t_acc));
            sampler_obj.insert("output".to_string(), json!(o_acc));
            if channel.interpolation != Interpolation::Linear {
                sampler_obj.insert(
                    "interpolation".to_string(),
                    json!(channel.interpolation.as_str()),
                );
            }
            let sampler_idx = sampler_objs.len();
            sampler_objs.push(Value::Object(sampler_obj));
            let node_idx = match &channel.target {
                AnimTarget::Part(name) | AnimTarget::MorphWeights(name) => {
                    let pi = parts
                        .iter()
                        .position(|(n, _)| n == name)
                        .expect("animation target validated before export");
                    part_nodes[pi]
                }
                AnimTarget::Joint(skel_name, joint_name) => {
                    let si = skeletons
                        .iter()
                        .position(|s| &s.name == skel_name)
                        .expect("animation target validated before export");
                    let ji = skeletons[si]
                        .joint_index(joint_name)
                        .expect("animation target validated before export");
                    joint_nodes[si][ji as usize]
                }
            };
            let mut target_obj = Map::new();
            target_obj.insert("node".to_string(), json!(node_idx));
            target_obj.insert("path".to_string(), json!(channel.path.as_str()));
            let mut channel_obj = Map::new();
            channel_obj.insert("sampler".to_string(), json!(sampler_idx));
            channel_obj.insert("target".to_string(), Value::Object(target_obj));
            channel_objs.push(Value::Object(channel_obj));
        }
        let mut anim_obj = Map::new();
        if !anim.name.is_empty() {
            anim_obj.insert("name".to_string(), json!(anim.name));
        }
        anim_obj.insert("samplers".to_string(), Value::Array(sampler_objs));
        anim_obj.insert("channels".to_string(), Value::Array(channel_objs));
        anim_objs.push(Value::Object(anim_obj));
    }

    let node_ids: Vec<Value> = scene_roots.iter().map(|i| json!(i)).collect();
    let mut root = Map::new();
    root.insert(
        "asset".to_string(),
        json!({ "version": "2.0", "generator": "torogao-model" }),
    );
    root.insert("scene".to_string(), json!(0));
    root.insert("scenes".to_string(), json!([{ "nodes": node_ids }]));
    root.insert("nodes".to_string(), Value::Array(nodes));
    root.insert("meshes".to_string(), Value::Array(meshes));
    if !skin_objs.is_empty() {
        root.insert("skins".to_string(), Value::Array(skin_objs));
    }
    if !anim_objs.is_empty() {
        root.insert("animations".to_string(), Value::Array(anim_objs));
    }
    if !materials.is_empty() {
        root.insert("materials".to_string(), Value::Array(materials));
    }
    if !image_objs.is_empty() {
        root.insert("images".to_string(), Value::Array(image_objs));
    }
    if !sampler_objs.is_empty() {
        root.insert("samplers".to_string(), Value::Array(sampler_objs));
    }
    if !tex.textures.is_empty() {
        root.insert("textures".to_string(), Value::Array(tex.textures));
    }
    if any_emissive_strength {
        root.insert(
            "extensionsUsed".to_string(),
            json!(["KHR_materials_emissive_strength"]),
        );
    }
    root.insert("buffers".to_string(), json!([{ "byteLength": bin.len() }]));
    root.insert("bufferViews".to_string(), Value::Array(buffer_views));
    root.insert("accessors".to_string(), Value::Array(accessors));

    let json_text =
        serde_json::to_string(&Value::Object(root)).unwrap_or_else(|_| "{}".to_string());
    let mut json_chunk = json_text.into_bytes();
    while json_chunk.len() % 4 != 0 {
        json_chunk.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_chunk.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes()); // "JSON"
    out.extend_from_slice(&json_chunk);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes()); // "BIN\0"
    out.extend_from_slice(&bin);
    Ok(out)
}

// ----------------------------------------------------------------
// 3MF (ZIP of XML, stored entries)
// ----------------------------------------------------------------

/// Minimal ZIP writer: stored (uncompressed) entries, zeroed
/// DOS timestamps for deterministic output, CRC-32 per entry.
fn zip_store(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let crc = crc32(data);
        let local_offset = out.len() as u32;
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes()); // local header
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: stored
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra length
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&0u16.to_le_bytes()); // method
        central.extend_from_slice(&0u16.to_le_bytes()); // time
        central.extend_from_slice(&0u16.to_le_bytes()); // date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = out.len() as u32;
    let central_len = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes()); // end of central dir
    out.extend_from_slice(&0u16.to_le_bytes()); // disk
    out.extend_from_slice(&0u16.to_le_bytes()); // central disk
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_len.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment length
    out
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

const CONTENT_TYPES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
    "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
    "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
    "<Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>",
    "</Types>\n"
);

const RELS_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    "<Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" ",
    "Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>",
    "</Relationships>\n"
);

/// 3MF package: `[Content_Types].xml`, `_rels/.rels`, and
/// `3D/3dmodel.model` carrying `unit="<name_3mf>"`, one
/// `<object>` per part, and one `<item>` per part in the build.
/// Vertices and triangles are scene units, Z-up as-is (the 3MF
/// core spec is Z-up).
pub fn write_3mf(parts: &[(&str, &Mesh)], unit: &UnitScale) -> Vec<u8> {
    let mut model = String::new();
    model.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    model.push_str(&format!(
        "<model unit=\"{}\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n",
        unit.name_3mf
    ));
    model.push_str("<resources>\n");
    for (i, (name, mesh)) in parts.iter().enumerate() {
        model.push_str(&format!(
            "<object id=\"{}\" type=\"model\" name=\"{}\">\n<mesh>\n<vertices>\n",
            i + 1,
            xml_escape(name)
        ));
        for v in &mesh.verts {
            model.push_str(&format!(
                "<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n",
                fmt_num(v[0]),
                fmt_num(v[1]),
                fmt_num(v[2])
            ));
        }
        model.push_str("</vertices>\n<triangles>\n");
        for f in &mesh.faces {
            model.push_str(&format!(
                "<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n",
                f.verts[0], f.verts[1], f.verts[2]
            ));
        }
        model.push_str("</triangles>\n</mesh>\n</object>\n");
    }
    model.push_str("</resources>\n<build>\n");
    for (i, _) in parts.iter().enumerate() {
        model.push_str(&format!("<item objectid=\"{}\"/>\n", i + 1));
    }
    model.push_str("</build>\n</model>\n");

    zip_store(&[
        ("[Content_Types].xml", CONTENT_TYPES_XML.as_bytes()),
        ("_rels/.rels", RELS_XML.as_bytes()),
        ("3D/3dmodel.model", model.as_bytes()),
    ])
}

// ----------------------------------------------------------------
// STEP AP214 (Part 21, faceted B-rep)
// ----------------------------------------------------------------

/// Part 21 real literal: must contain a decimal point (or an
/// exponent) to lex as REAL rather than INTEGER.
fn fmt_real(v: f64) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    if !v.is_finite() {
        return "0.0".to_string();
    }
    let mut s = format!("{v}");
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        s.push_str(".0");
    }
    s
}

fn fmt_triple(v: [f64; 3]) -> String {
    format!(
        "({}, {}, {})",
        fmt_real(v[0]),
        fmt_real(v[1]),
        fmt_real(v[2])
    )
}

/// Part 21 string literal: single quotes, embedded quotes
/// doubled.
fn step_string(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Sequential entity-id allocator + line sink. Ids start at 1
/// and have no gaps; every id referenced is emitted exactly
/// once, so the file is self-consistent.
struct StepWriter {
    lines: Vec<String>,
    next: u32,
}

impl StepWriter {
    fn new() -> StepWriter {
        StepWriter {
            lines: Vec::new(),
            next: 0,
        }
    }

    fn emit(&mut self, body: &str) -> u32 {
        self.next += 1;
        self.lines.push(format!("#{} = {};", self.next, body));
        self.next
    }
}

/// STEP AP214 Part 21, faceted fallback (the same fallback the
/// reference behaviour uses for untagged meshes): per part, one
/// `FACETED_BREP` whose `CLOSED_SHELL` holds one `ADVANCED_FACE`
/// per triangle — a `PLANE` (location at the first vertex, axis
/// = face normal, ref direction = first edge direction) bounded
/// by a `FACE_BOUND` over a `POLY_LOOP` following the face
/// winding, orientation `.T.` throughout. `CARTESIAN_POINT`s are
/// deduplicated per part by exact `f64` bit pattern. Coordinates
/// are scene units; the global unit context declares the length
/// unit matching `unit` (an `SI_UNIT` for metric scales, a
/// `CONVERSION_BASED_UNIT` against millimetres for imperial).
pub fn write_step(parts: &[(&str, &Mesh)], unit: &UnitScale) -> String {
    let mut w = StepWriter::new();

    // --- global unit / representation context -------------------
    let dim_len = w.emit("DIMENSIONAL_EXPONENTS(1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)");
    let dim_none = w.emit("DIMENSIONAL_EXPONENTS(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)");
    let length_unit = if unit.step_unit.starts_with('.') || unit.step_unit == "$" {
        w.emit(&format!(
            "( LENGTH_UNIT() NAMED_UNIT(#{}) SI_UNIT({}, .METRE.) )",
            dim_len, unit.step_unit
        ))
    } else {
        // Imperial: conversion-based unit against SI millimetres.
        let mm = w.emit(&format!(
            "( LENGTH_UNIT() NAMED_UNIT(#{}) SI_UNIT(.MILLI., .METRE.) )",
            dim_len
        ));
        let factor_mm = unit.meters_per_unit * 1000.0;
        w.emit(&format!(
            "( CONVERSION_BASED_UNIT({}, .LENGTH_UNIT., #{}, LENGTH_MEASURE({})) LENGTH_UNIT() NAMED_UNIT(#{}) )",
            step_string(unit.step_unit),
            mm,
            fmt_real(factor_mm),
            dim_len
        ))
    };
    let plane_angle = w.emit(&format!(
        "( NAMED_UNIT(#{}) PLANE_ANGLE_UNIT() SI_UNIT($, .RADIAN.) )",
        dim_none
    ));
    let solid_angle = w.emit(&format!(
        "( NAMED_UNIT(#{}) SI_UNIT($, .STERADIAN.) SOLID_ANGLE_UNIT() )",
        dim_none
    ));
    let uncertainty = w.emit(&format!(
        "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({}), #{}, 'DISTANCE_ACCURACY_VALUE', 'Maximum Tolerance')",
        fmt_real(1e-7),
        length_unit
    ));
    let context = w.emit(&format!(
        "( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{})) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{}, #{}, #{})) REPRESENTATION_CONTEXT('Context #1', '3D Context with UNIT and UNCERTAINTY') )",
        uncertainty, length_unit, plane_angle, solid_angle
    ));

    // --- one faceted B-rep per part -----------------------------
    for (name, mesh) in parts {
        let mut point_ids: BTreeMap<(u64, u64, u64), u32> = BTreeMap::new();
        let mut point_id = |w: &mut StepWriter, p: [f64; 3]| -> u32 {
            let key = (p[0].to_bits(), p[1].to_bits(), p[2].to_bits());
            if let Some(&id) = point_ids.get(&key) {
                return id;
            }
            let id = w.emit(&format!("CARTESIAN_POINT('', {})", fmt_triple(p)));
            point_ids.insert(key, id);
            id
        };

        let mut face_ids: Vec<u32> = Vec::with_capacity(mesh.faces.len());
        for (fi, f) in mesh.faces.iter().enumerate() {
            let a = mesh.verts[f.verts[0] as usize];
            let b = mesh.verts[f.verts[1] as usize];
            let c = mesh.verts[f.verts[2] as usize];
            let pa = point_id(&mut w, a);
            let pb = point_id(&mut w, b);
            let pc = point_id(&mut w, c);

            let n = unit_face_normal(mesh, fi);
            let edge = sub(b, a);
            let elen = (edge[0] * edge[0] + edge[1] * edge[1] + edge[2] * edge[2]).sqrt();
            let ref_dir = if elen > 0.0 {
                [edge[0] / elen, edge[1] / elen, edge[2] / elen]
            } else {
                [1.0, 0.0, 0.0]
            };
            let axis_id = w.emit(&format!("DIRECTION('', {})", fmt_triple(n)));
            let ref_id = w.emit(&format!("DIRECTION('', {})", fmt_triple(ref_dir)));
            let place_id = w.emit(&format!(
                "AXIS2_PLACEMENT_3D('', #{}, #{}, #{})",
                pa, axis_id, ref_id
            ));
            let plane_id = w.emit(&format!("PLANE('', #{})", place_id));
            let loop_id = w.emit(&format!("POLY_LOOP('', (#{}, #{}, #{}))", pa, pb, pc));
            let bound_id = w.emit(&format!("FACE_BOUND('', #{}, .T.)", loop_id));
            let face_id = w.emit(&format!(
                "ADVANCED_FACE('', (#{}), #{}, .T.)",
                bound_id, plane_id
            ));
            face_ids.push(face_id);
        }

        let face_list = face_ids
            .iter()
            .map(|id| format!("#{id}"))
            .collect::<Vec<_>>()
            .join(", ");
        let shell_id = w.emit(&format!("CLOSED_SHELL('', ({}))", face_list));
        let brep_id = w.emit(&format!("FACETED_BREP('', #{})", shell_id));
        let repr_id = w.emit(&format!(
            "ADVANCED_BREP_SHAPE_REPRESENTATION('', (#{}), #{})",
            brep_id, context
        ));
        let prod_id = w.emit(&format!("PRODUCT({0}, {0}, '', ())", step_string(name)));
        // The formation references the product; the product's
        // own formation list stays empty so the pair needs no
        // forward reference.
        w.emit(&format!(
            "PRODUCT_FORMATION_WITH_SPECIFIED_SOURCE('', '', #{}, .MADE.)",
            prod_id
        ));
        let prop_id = w.emit(&format!("PROPERTY_DEFINITION('shape', '', #{})", prod_id));
        w.emit(&format!(
            "SHAPE_DEFINITION_REPRESENTATION(#{}, #{})",
            prop_id, repr_id
        ));
    }

    let mut out = String::new();
    out.push_str("ISO-10303-21;\nHEADER;\n");
    out.push_str("FILE_DESCRIPTION(('torogao-model faceted export'), '2;1');\n");
    out.push_str(
        "FILE_NAME('torogao-model', '2026-12-15T00:00:00', (''), (''), 'torogao-model', 'torogao-model', '');\n",
    );
    out.push_str("FILE_SCHEMA(('AP214IS'));\nENDSEC;\nDATA;\n");
    for line in &w.lines {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    out
}
