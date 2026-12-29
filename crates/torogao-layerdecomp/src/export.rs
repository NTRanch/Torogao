//! The torogao consumer export (design gate section 9.3):
//! ONE flat-rig spec JSON in the torogao-live2d consumer's
//! shape, emitted as data — this crate links nothing from
//! torogao-live2d — plus the atlas PNGs placed at the spec's
//! `textures` relative paths (the consumer's writer never
//! writes texture files; atlas ownership is this tool's).
//!
//! The exporter carries its own mirror of the consumer's
//! `Spec::validate` rules (field-level source: spec.rs at
//! torogao-live2d `da097586`) and refuses by name rather than
//! emitting a spec the consumer would refuse. Geometry lives
//! in the single keyform's `positions`, in model units
//! relative to the canvas centre: model x = (px - W/2) / ppu,
//! model y = (H/2 - py) / ppu (the consumer's renderer is
//! y-up). UVs are atlas-normalised with v = 0 at the atlas
//! top row — no flip. `deformers` is never emitted: this
//! consumer delivers layers + meshes + draw order only, and
//! the output must never be described as an articulated
//! model.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};

use crate::package::Manifest;
use crate::{Refusal, Result, read_file, refuse, write_file};

pub const VERTEX_CAP: usize = 32_767;
const KEYFORMS_MAX: usize = 1_000_000;
const VALUES_MAX: usize = 33_554_432;

#[derive(Serialize)]
struct ConsumerCanvas {
    pixels_per_unit: f32,
    width: f32,
    height: f32,
}

#[derive(Serialize)]
struct ConsumerPart {
    id: String,
    parent: i32,
}

#[derive(Serialize)]
struct ConsumerKeyform {
    positions: Vec<f32>,
    opacity: f32,
    draw_order: f32,
}

#[derive(Serialize)]
struct ConsumerDrawable {
    id: String,
    part: i32,
    texture: i32,
    flags: u8,
    uvs: Vec<f32>,
    indices: Vec<i32>,
    masks: Vec<i32>,
    keyforms: Vec<ConsumerKeyform>,
}

#[derive(Serialize)]
struct ConsumerDogObject {
    #[serde(rename = "type")]
    kind: String,
    index: i32,
}

#[derive(Serialize)]
struct ConsumerDog {
    min: i32,
    max: i32,
    objects: Vec<ConsumerDogObject>,
}

#[derive(Serialize)]
struct ConsumerGroups {
    eye_blink: Vec<String>,
    lip_sync: Vec<String>,
}

#[derive(Serialize)]
struct ConsumerSpec {
    name: String,
    canvas: ConsumerCanvas,
    textures: Vec<String>,
    parts: Vec<ConsumerPart>,
    parameters: Vec<Value>,
    drawables: Vec<ConsumerDrawable>,
    bindings: Vec<Value>,
    draw_order_groups: Vec<ConsumerDog>,
    groups: ConsumerGroups,
    physics: Option<Value>,
    motions: Vec<Value>,
    expressions: Vec<Value>,
}

fn check_id(id: &str, what: &str) -> Result<()> {
    if id.is_empty() || id.len() >= 64 || !id.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return refuse(
            "EXPORT_ID",
            format!("{what} ID '{id}' does not fit a moc3 ID slot (printable ASCII, 1-63 bytes)"),
        );
    }
    Ok(())
}

fn check_file_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('.')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return refuse(
            "EXPORT_NAME",
            format!(
                "model name '{name}' is not a plain file name ([A-Za-z0-9._-], no leading dot)"
            ),
        );
    }
    Ok(())
}

/// The mirror of the consumer's validation bounds, run over
/// the exact spec about to be written.
fn validate_consumer(spec: &ConsumerSpec) -> Result<()> {
    check_file_name(&spec.name)?;
    let canvas = &spec.canvas;
    if canvas.pixels_per_unit <= 0.0 || canvas.width <= 0.0 || canvas.height <= 0.0 {
        return refuse(
            "EXPORT_CANVAS",
            "canvas pixels_per_unit, width, and height must be positive",
        );
    }
    for (i, path) in spec.textures.iter().enumerate() {
        if path.is_empty()
            || path.starts_with('/')
            || path.split('/').any(|p| p == ".." || p.is_empty())
        {
            return refuse(
                "EXPORT_TEXTURE_PATH",
                format!("textures[{i}] '{path}' is not a plain relative texture path"),
            );
        }
    }
    if spec.parts.is_empty() || spec.parts.len() > 100_000 {
        return refuse("EXPORT_PARTS", "spec must name between 1 and 100000 parts");
    }
    let mut seen = std::collections::BTreeSet::new();
    for (i, part) in spec.parts.iter().enumerate() {
        check_id(&part.id, "part")?;
        if !seen.insert(part.id.clone()) {
            return refuse("EXPORT_ID", format!("part ID '{}' is duplicated", part.id));
        }
        if part.parent < -1
            || (part.parent >= 0
                && (part.parent as usize >= spec.parts.len() || part.parent == i as i32))
        {
            return refuse(
                "EXPORT_PART",
                format!("part '{}' parent does not name another part", part.id),
            );
        }
    }
    if spec.drawables.is_empty() || spec.drawables.len() > 100_000 {
        return refuse(
            "EXPORT_DRAWABLES",
            "spec must name between 1 and 100000 drawables",
        );
    }
    let (mut keyforms, mut positions, mut uvs_total, mut indices_total) =
        (0_usize, 0_usize, 0_usize, 0_usize);
    let mut seen = std::collections::BTreeSet::new();
    for (i, d) in spec.drawables.iter().enumerate() {
        let what = format!("drawables[{i}]");
        check_id(&d.id, "drawable")?;
        if !seen.insert(d.id.clone()) {
            return refuse("EXPORT_ID", format!("drawable ID '{}' is duplicated", d.id));
        }
        if d.part < -1 || (d.part >= 0 && d.part as usize >= spec.parts.len()) {
            return refuse("EXPORT_DRAWABLE", format!("{what} part index out of range"));
        }
        if d.texture < 0 || d.texture as usize >= spec.textures.len().max(1) {
            return refuse(
                "EXPORT_DRAWABLE",
                format!("{what} texture index out of range"),
            );
        }
        if d.uvs.len() < 2 || d.uvs.len() % 2 != 0 {
            return refuse(
                "EXPORT_DRAWABLE",
                format!("{what} uvs must hold at least one (x, y) pair"),
            );
        }
        let vertex_count = d.uvs.len() / 2;
        if vertex_count > VERTEX_CAP {
            return refuse(
                "EXPORT_VERTEX_CAP",
                format!("{what} holds {vertex_count} vertices, over the {VERTEX_CAP} cap"),
            );
        }
        if d.indices.is_empty() || d.indices.len() % 3 != 0 {
            return refuse(
                "EXPORT_DRAWABLE",
                format!("{what} indices must be a non-empty triangle list"),
            );
        }
        if d.indices
            .iter()
            .any(|v| *v < 0 || *v as usize >= vertex_count)
        {
            return refuse(
                "EXPORT_DRAWABLE",
                format!("{what} indices name a vertex outside its own vertices"),
            );
        }
        if d.masks
            .iter()
            .any(|m| *m < -1 || *m as usize >= spec.drawables.len())
        {
            return refuse(
                "EXPORT_DRAWABLE",
                format!("{what} masks name a drawable outside the spec"),
            );
        }
        if d.keyforms.len() != 1 {
            return refuse(
                "EXPORT_KEYFORMS",
                format!("{what} must carry exactly one keyform for unbound output"),
            );
        }
        let kf = &d.keyforms[0];
        if kf.positions.len() != d.uvs.len() {
            return refuse(
                "EXPORT_KEYFORMS",
                format!("{what} keyform positions length must equal its uvs length"),
            );
        }
        if !kf.opacity.is_finite() || !kf.draw_order.is_finite() {
            return refuse(
                "EXPORT_KEYFORMS",
                format!("{what} keyform values must be finite"),
            );
        }
        if kf.positions.iter().any(|v| !v.is_finite()) || d.uvs.iter().any(|v| !v.is_finite()) {
            return refuse("EXPORT_DRAWABLE", format!("{what} geometry must be finite"));
        }
        keyforms += d.keyforms.len();
        positions += kf.positions.len();
        uvs_total += d.uvs.len();
        indices_total += d.indices.len();
    }
    if keyforms > KEYFORMS_MAX
        || positions > VALUES_MAX
        || uvs_total > VALUES_MAX
        || indices_total > VALUES_MAX
    {
        return refuse(
            "EXPORT_TOTALS",
            "spec totals exceed the consumer's reader bounds",
        );
    }
    for group in &spec.draw_order_groups {
        if group.min > group.max {
            return refuse("EXPORT_DRAW_ORDER", "draw order group min exceeds max");
        }
        for obj in &group.objects {
            if obj.kind != "drawable" && obj.kind != "part" {
                return refuse(
                    "EXPORT_DRAW_ORDER",
                    "draw order object type must be drawable|part",
                );
            }
            let bound = if obj.kind == "drawable" {
                spec.drawables.len()
            } else {
                spec.parts.len()
            };
            if obj.index < 0 || obj.index as usize >= bound {
                return refuse("EXPORT_DRAW_ORDER", "draw order object index out of range");
            }
        }
    }
    Ok(())
}

/// Export a package as a consumer flat-rig spec + atlas PNGs
/// into `out_dir` (which must not already hold files).
pub fn export_package(
    dir: &Path,
    out_dir: &Path,
    name: &str,
    pixels_per_unit: f32,
) -> Result<Value> {
    check_file_name(name)?;
    if !pixels_per_unit.is_finite() || pixels_per_unit <= 0.0 {
        return refuse("EXPORT_PPU", "pixels_per_unit must be positive and finite");
    }
    if out_dir.exists() {
        let mut entries = std::fs::read_dir(out_dir).map_err(|e| {
            Refusal(format!(
                "READ_FAILED: cannot list {}: {e}",
                out_dir.display()
            ))
        })?;
        if entries.next().is_some() {
            return refuse(
                "EXPORT_TARGET_NOT_EMPTY",
                format!("export target {} already holds files", out_dir.display()),
            );
        }
    }
    let manifest = Manifest::load(dir)?;
    let canvas_w = manifest.canvas.width as f32;
    let canvas_h = manifest.canvas.height as f32;

    // Parts: one per distinct group, first-appearance order.
    let mut group_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut parts: Vec<ConsumerPart> = Vec::new();
    for ml in &manifest.layers {
        if !group_index.contains_key(&ml.group) {
            group_index.insert(ml.group.clone(), parts.len());
            parts.push(ConsumerPart {
                id: ml.group.clone(),
                parent: -1,
            });
        }
    }

    let page_count = manifest
        .layers
        .iter()
        .map(|l| l.atlas.page)
        .max()
        .map_or(0, |m| m + 1);
    let textures: Vec<String> = (0..page_count).map(|i| format!("atlas-{i}.png")).collect();

    let mut drawables: Vec<ConsumerDrawable> = Vec::with_capacity(manifest.layers.len());
    let mut total_vertices = 0_usize;
    for ml in &manifest.layers {
        let mesh_bytes = read_file(&dir.join("meshes").join(&ml.mesh), "mesh")?;
        let mesh: Value = serde_json::from_slice(&mesh_bytes)
            .map_err(|e| Refusal(format!("MESH_PARSE: {} does not parse: {e}", ml.mesh)))?;
        let mut uvs = Vec::new();
        let mut positions = Vec::new();
        let verts = mesh["vertices"].as_array().cloned().unwrap_or_default();
        let uv_arr = mesh["uvs"].as_array().cloned().unwrap_or_default();
        if verts.len() != uv_arr.len() {
            return refuse(
                "EXPORT_MESH",
                format!("mesh {} vertex/uv counts differ", ml.mesh),
            );
        }
        for (v, uv) in verts.iter().zip(uv_arr.iter()) {
            let (vx, vy) = (
                v[0].as_f64().unwrap_or(f64::NAN) as f32,
                v[1].as_f64().unwrap_or(f64::NAN) as f32,
            );
            positions.push((vx - canvas_w / 2.0) / pixels_per_unit);
            positions.push((canvas_h / 2.0 - vy) / pixels_per_unit);
            uvs.push(uv[0].as_f64().unwrap_or(f64::NAN) as f32);
            uvs.push(uv[1].as_f64().unwrap_or(f64::NAN) as f32);
        }
        total_vertices += verts.len();
        let mut indices = Vec::new();
        if let Some(tris) = mesh["triangles"].as_array() {
            for tri in tris {
                for v in tri.as_array().cloned().unwrap_or_default() {
                    indices.push(v.as_i64().unwrap_or(-1) as i32);
                }
            }
        }
        drawables.push(ConsumerDrawable {
            id: ml.id.clone(),
            part: group_index[&ml.group] as i32,
            texture: ml.atlas.page as i32,
            flags: 0,
            uvs,
            indices,
            masks: Vec::new(),
            keyforms: vec![ConsumerKeyform {
                positions,
                opacity: 1.0,
                draw_order: ml.draw_index as f32,
            }],
        });
    }

    // Draw order groups: one per part group, spanning the
    // draw-order range of its drawables.
    let mut draw_order_groups: Vec<ConsumerDog> = Vec::new();
    for (gi, part) in parts.iter().enumerate() {
        let _ = part;
        let members: Vec<usize> = manifest
            .layers
            .iter()
            .enumerate()
            .filter(|(_, ml)| group_index[&ml.group] == gi)
            .map(|(i, _)| i)
            .collect();
        if members.is_empty() {
            continue;
        }
        draw_order_groups.push(ConsumerDog {
            min: *members.iter().min().unwrap() as i32,
            max: *members.iter().max().unwrap() as i32,
            objects: members
                .iter()
                .map(|i| ConsumerDogObject {
                    kind: "drawable".to_string(),
                    index: *i as i32,
                })
                .collect(),
        });
    }

    let spec = ConsumerSpec {
        name: name.to_string(),
        canvas: ConsumerCanvas {
            pixels_per_unit,
            width: canvas_w,
            height: canvas_h,
        },
        textures: textures.clone(),
        parts,
        parameters: Vec::new(),
        drawables,
        bindings: Vec::new(),
        draw_order_groups,
        groups: ConsumerGroups {
            eye_blink: Vec::new(),
            lip_sync: Vec::new(),
        },
        physics: None,
        motions: Vec::new(),
        expressions: Vec::new(),
    };
    validate_consumer(&spec)?;

    std::fs::create_dir_all(out_dir).map_err(|e| {
        Refusal(format!(
            "WRITE_FAILED: cannot create {}: {e}",
            out_dir.display()
        ))
    })?;
    let mut text =
        serde_json::to_string_pretty(&spec).map_err(|e| Refusal(format!("EXPORT_WRITE: {e}")))?;
    text.push('\n');
    let spec_name = format!("{name}.json");
    write_file(&out_dir.join(&spec_name), text.as_bytes())?;
    for texture in &textures {
        let bytes = read_file(&dir.join(texture), "atlas page")?;
        write_file(&out_dir.join(texture), &bytes)?;
    }
    Ok(json!({
        "spec": spec_name,
        "model": name,
        "textures": textures,
        "drawables": manifest.layers.len(),
        "vertices": total_vertices,
        "pixels_per_unit": pixels_per_unit,
    }))
}
