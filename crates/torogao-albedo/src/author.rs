//! The albedo author, gate and attach tools (ports of
//! albedo_author.py, albedo_gate.py, attach_albedo.py).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::glb::{self, Glb};
use crate::pyjson;
use crate::{AlbedoError, Result, hex2rgb, invalid, lin2srgb, np_str_f64, shift_hue};

/// Texture size for the material-ID maps (the Python `TEX`).
pub const TEX: usize = 1024;

/// Region ID colours (the Python `ID_COLORS`).
pub fn id_color(region: &str) -> [u8; 3] {
    match region {
        "skin" => [255, 0, 0],
        "iris" => [255, 128, 0],
        "sclera" => [255, 255, 0],
        "hair" => [0, 200, 0],
        "cloth_white" => [0, 0, 255],
        "garment_black" => [128, 0, 255],
        "belt_black" => [255, 0, 255],
        "stocking" => [0, 255, 255],
        "iron" => [128, 128, 128],
        "iron_cross" => [64, 64, 64],
        "sandal" => [128, 64, 0],
        _ => [255, 255, 255], // solid
    }
}

/// The Python `classify`: bindpose spatial rules -> region per vertex.
pub fn classify(mesh_name: &str, pos: &[[f64; 3]]) -> Vec<String> {
    let n = pos.len();
    match mesh_name {
        "Solenne_Body" => {
            let mut r = vec!["skin".to_string(); n];
            for (i, p) in pos.iter().enumerate() {
                let (x, y, z) = (p[0], p[1], p[2]);
                let eye = x.abs() > 0.018 && x.abs() < 0.050 && y > 1.580 && y < 1.615 && z > 0.026;
                if eye {
                    r[i] = if z >= 0.0505 { "iris" } else { "sclera" }.to_string();
                }
            }
            r
        }
        "Solenne_Hair" => vec!["hair".to_string(); n],
        "Solenne_Outfit" | "Solenne_OutfitEnd" => {
            let mut r = vec!["cloth_white".to_string(); n];
            for (i, p) in pos.iter().enumerate() {
                let (x, y, z) = (p[0], p[1], p[2]);
                if (1.205..1.56).contains(&y) && z > 0.052 && (x.abs().abs() - 0.056).abs() < 0.030
                {
                    r[i] = "garment_black".to_string();
                }
            }
            for (i, p) in pos.iter().enumerate() {
                let (x, y, z) = (p[0], p[1], p[2]);
                if (1.47..1.57).contains(&y) && x.abs() < 0.022 && z > 0.045 {
                    r[i] = "iron_cross".to_string();
                }
                if (1.135..1.205).contains(&y) {
                    r[i] = "belt_black".to_string();
                }
                if (0.96..1.135).contains(&y) {
                    r[i] = "garment_black".to_string();
                }
            }
            // panel / stocking pass
            let mut panel = vec![false; n];
            for (i, p) in pos.iter().enumerate() {
                let (x, y, z) = (p[0], p[1], p[2]);
                panel[i] = y < 0.96 && x.abs() < 0.105 && z > 0.005;
                if panel[i] {
                    r[i] = "garment_black".to_string();
                }
            }
            for (i, p) in pos.iter().enumerate() {
                if p[1] < 0.96 && !panel[i] {
                    r[i] = "stocking".to_string();
                }
            }
            for (i, p) in pos.iter().enumerate() {
                let (x, y, _) = (p[0], p[1], p[2]);
                if x.abs() > 0.19 && (1.24..1.47).contains(&y) {
                    r[i] = "iron".to_string();
                }
                if y < 0.14 {
                    r[i] = "sandal".to_string();
                }
            }
            r
        }
        _ => vec!["solid".to_string(); n],
    }
}

/// The Python `tri_regions`: majority of vertices, tie -> first.
pub fn tri_regions(regions: &[String], idx: &[[u32; 3]]) -> Vec<String> {
    idx.iter()
        .map(|tri| {
            let a = &regions[tri[0] as usize];
            let b = &regions[tri[1] as usize];
            let c = &regions[tri[2] as usize];
            if a == b || a == c {
                a.clone()
            } else if b == c {
                b.clone()
            } else {
                a.clone()
            }
        })
        .collect()
}

/// Pillow `ImageDraw.polygon` fill, replicated faithfully from
/// Pillow 13.0.0's `polygon_generic` (src/libImaging/Draw.c): the
/// vertices are truncated to ints (the C cast in the binding),
/// horizontal edges are drawn directly during edge-table
/// construction, and each scanline collects edge intersections in
/// float32 — with a corner-connection adjustment at shared vertices
/// and a duplicated intersection at an edge's bottom vertex — then
/// fills sorted pairs with `hline(ROUND_UP(x0), y, ROUND_DOWN(x1))`,
/// both macros being round-half-away-from-zero. Validated against
/// Pillow on random triangles (60/60 exact) and on the ground-truth
/// idmaps (0 mismatched pixels) before this port was written.
struct PilEdge {
    xmin: i32,
    xmax: i32,
    ymin: i32,
    ymax: i32,
    dx: f32,
    x0: i32,
    y0: i32,
    horizontal: bool,
}

fn pil_roundf(f: f32) -> f32 {
    // C roundf(): round half away from zero
    if f >= 0.0 {
        (f + 0.5f32).floor()
    } else {
        -((-f + 0.5f32).floor())
    }
}

fn pil_round_up(f: f32) -> i32 {
    // Draw.c ROUND_UP: round half away from zero
    pil_roundf(f) as i32
}

fn pil_round_down(f: f32) -> i32 {
    // Draw.c ROUND_DOWN: ceil(f - 0.5) for f >= 0 — the same value as
    // round half away from zero; kept as its own function to mirror
    // the C macros.
    if f >= 0.0 {
        (f - 0.5f32).ceil() as i32
    } else {
        -((-f - 0.5f32).ceil() as i32)
    }
}

fn pil_hline(img: &mut [u8], w: usize, x0: i32, y: i32, x1: i32, color: [u8; 3]) {
    let h = (img.len() / (w * 3)) as i32;
    if y < 0 || y >= h {
        return;
    }
    let lo = x0.max(0);
    let hi = x1.min(w as i32 - 1);
    if hi < lo {
        return;
    }
    for x in lo..=hi {
        let o = (y as usize * w + x as usize) * 3;
        img[o..o + 3].copy_from_slice(&color);
    }
}

fn fill_polygon(img: &mut [u8], w: usize, pts: &[(f64, f64)], color: [u8; 3]) {
    let n = pts.len();
    if n == 0 {
        return;
    }
    let ipts: Vec<(i32, i32)> = pts.iter().map(|p| (p.0 as i32, p.1 as i32)).collect();
    let mut edges: Vec<PilEdge> = Vec::with_capacity(n);
    for i in 0..n {
        let (x0, y0) = ipts[i];
        let (x1, y1) = ipts[(i + 1) % n];
        let horizontal = y0 == y1;
        let dx = if horizontal {
            0.0f32
        } else {
            (x1 - x0) as f32 / (y1 - y0) as f32
        };
        edges.push(PilEdge {
            xmin: x0.min(x1),
            xmax: x0.max(x1),
            ymin: y0.min(y1),
            ymax: y0.max(y1),
            dx,
            x0,
            y0,
            horizontal,
        });
    }
    for e in &edges {
        if e.horizontal {
            pil_hline(img, w, e.xmin, e.ymin, e.xmax, color);
        }
    }
    let table: Vec<&PilEdge> = edges.iter().filter(|e| !e.horizontal).collect();
    if table.is_empty() {
        return;
    }
    let h = (img.len() / (w * 3)) as i32;
    let gymin = table.iter().map(|e| e.ymin).min().unwrap_or(0);
    let gymax = table.iter().map(|e| e.ymax).max().unwrap_or(0);
    let ymin = gymin.max(0);
    let ymax = gymax.min(h);
    let mut xx: Vec<f32> = Vec::new();
    for y in ymin..=ymax {
        xx.clear();
        for (i, cur) in table.iter().enumerate() {
            if y < cur.ymin || y > cur.ymax {
                continue;
            }
            let mut x = (y - cur.y0) as f32 * cur.dx + cur.x0 as f32;
            let mut dup = false;
            if y == cur.ymax && y < ymax {
                dup = true;
            } else if (y == cur.ymin || y == cur.ymax) && cur.dx != 0.0 {
                for oth in table.iter().take(i) {
                    if (y != oth.ymin && y != oth.ymax) || oth.dx == 0.0 {
                        continue;
                    }
                    let xo = (y - oth.y0) as f32 * oth.dx + oth.x0 as f32;
                    if pil_roundf(x) == pil_roundf(xo) {
                        let off: i32 = if y == cur.ymax { -1 } else { 1 };
                        let adjc = (y + off - cur.y0) as f32 * cur.dx + cur.x0 as f32;
                        if y + off >= oth.ymin && y + off <= oth.ymax {
                            let adjo = (y + off - oth.y0) as f32 * oth.dx + oth.x0 as f32;
                            if x > adjc + 1.0 && x > adjo + 1.0 {
                                x = pil_roundf(adjc.max(adjo)) + 1.0;
                            } else if x < adjc - 1.0 && x < adjo - 1.0 {
                                x = pil_roundf(adjc.min(adjo)) - 1.0;
                            }
                            break;
                        }
                    }
                }
            }
            xx.push(x);
            if dup {
                xx.push(x);
            }
        }
        xx.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut i = 1;
        while i < xx.len() {
            pil_hline(
                img,
                w,
                pil_round_up(xx[i - 1]),
                y,
                pil_round_down(xx[i]),
                color,
            );
            i += 2;
        }
    }
}

/// The Python `rasterize_idmap`: UV-space material-ID map with 3x3
/// wrap tiling, as an RGB pixel buffer.
pub fn rasterize_idmap(uv: &[[f64; 2]], idx: &[[u32; 3]], treg: &[String]) -> Vec<u8> {
    let mut img = vec![0u8; TEX * TEX * 3];
    let uvw: Vec<[f64; 2]> = uv
        .iter()
        .map(|p| [p[0] - p[0].floor(), p[1] - p[1].floor()])
        .collect();
    for (k, tri) in idx.iter().enumerate() {
        let pts: Vec<(f64, f64)> = tri
            .iter()
            .map(|&t| {
                let p = uvw[t as usize];
                (p[0] * TEX as f64, (1.0 - p[1]) * TEX as f64)
            })
            .collect();
        let color = id_color(&treg[k]);
        for ox in [-1024.0, 0.0, 1024.0] {
            for oy in [-1024.0, 0.0, 1024.0] {
                let shifted: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| (x + ox, y + oy)).collect();
                fill_polygon(&mut img, TEX, &shifted, color);
            }
        }
    }
    img
}

fn anchors_map(path: &Path) -> Result<Map<String, Value>> {
    let text = std::fs::read_to_string(path).map_err(|e| crate::io(path, &e))?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| AlbedoError::Invalid(format!("anchors json: {e}")))?;
    v.get("anchors")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| AlbedoError::Invalid("anchors key missing".into()))
}

fn anchor_rgb(anchors: &Map<String, Value>, name: &str) -> Result<(u8, u8, u8)> {
    let hex = anchors
        .get(name)
        .and_then(|a| a.get("hex"))
        .and_then(Value::as_str)
        .ok_or_else(|| AlbedoError::Invalid(format!("anchor {name} missing")))?;
    hex2rgb(hex)
}

fn rows3(rows: &[Vec<f64>]) -> Vec<[f64; 3]> {
    rows.iter().map(|r| [r[0], r[1], r[2]]).collect()
}
fn rows2(rows: &[Vec<f64>]) -> Vec<[f64; 2]> {
    rows.iter().map(|r| [r[0], r[1]]).collect()
}
fn rows_idx(rows: &[Vec<f64>]) -> Vec<[u32; 3]> {
    // indices accessors are SCALAR: acc_f64 yields one-element rows;
    // the Python reshape(-1, 3) works on the flattened sequence.
    let flat: Vec<u32> = rows.iter().flatten().map(|v| *v as u32).collect();
    flat.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect()
}

fn idx_acc(prim: &Value) -> Result<usize> {
    prim["indices"]
        .as_u64()
        .map(|u| u as usize)
        .ok_or_else(|| AlbedoError::Invalid("indices missing".into()))
}

fn prim0(doc: &Value, mi: usize) -> Result<Value> {
    doc["meshes"]
        .get(mi)
        .and_then(|m| m["primitives"].get(0))
        .cloned()
        .ok_or_else(|| AlbedoError::Invalid(format!("mesh {mi} primitive 0 missing")))
}

fn attr_acc(_doc: &Value, prim: &Value, attr: &str) -> Result<usize> {
    prim["attributes"][attr]
        .as_u64()
        .map(|u| u as usize)
        .ok_or_else(|| AlbedoError::Invalid(format!("attribute {attr} missing")))
}

/// Port of `albedo_author.py` main. `shifts` preserves CLI order.
#[allow(clippy::too_many_arguments)]
pub fn author_run(
    rig_p: &Path,
    anchors_p: &Path,
    out_p: &Path,
    workdir: &Path,
    shifts: &[(String, f64)],
    out: &mut dyn Write,
) -> Result<()> {
    std::fs::create_dir_all(workdir).map_err(|e| crate::io(workdir, &e))?;
    let anchors = anchors_map(anchors_p)?;
    let a = |n: &str| anchor_rgb(&anchors, n);
    let Glb { doc, bin } = glb::load_glb(rig_p)?;
    let rig_mats = doc["materials"]
        .as_array()
        .ok_or_else(|| AlbedoError::Invalid("materials missing".into()))?
        .clone();
    let factor_rgb = |mi: usize| -> Result<(u8, u8, u8)> {
        let f = rig_mats
            .get(mi)
            .and_then(|m| m["pbrMetallicRoughness"]["baseColorFactor"].as_array())
            .ok_or_else(|| AlbedoError::Invalid(format!("material {mi} factor missing")))?;
        let g = |i: usize| f.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        Ok((lin2srgb(g(0)), lin2srgb(g(1)), lin2srgb(g(2))))
    };
    let mut region_color: BTreeMap<String, (u8, u8, u8)> = BTreeMap::new();
    for (reg, anch) in [
        ("skin", "skin"),
        ("iris", "iris"),
        ("sclera", "veil_white"),
        ("hair", "hair"),
        ("cloth_white", "cloth_white"),
        ("garment_black", "garment_black"),
        ("belt_black", "belt_black"),
        ("stocking", "stocking"),
        ("iron", "iron"),
        ("iron_cross", "iron_cross"),
        ("sandal", "sandal"),
    ] {
        region_color.insert(reg.to_string(), a(anch)?);
    }
    let mut shifts_applied = Map::new();
    for (reg, deg) in shifts {
        let cur = region_color
            .get(reg)
            .copied()
            .ok_or_else(|| AlbedoError::Invalid(format!("shift region {reg} unknown")))?;
        let shifted = shift_hue(cur, *deg);
        region_color.insert(reg.clone(), shifted);
        shifts_applied.insert(reg.clone(), json!(*deg));
        writeln!(
            out,
            "PLANTED SHIFT: {reg} hue {deg:+.0}deg -> ({}, {}, {})",
            shifted.0, shifted.1, shifted.2
        )
        .map_err(|e| AlbedoError::Invalid(e.to_string()))?;
    }
    let mut mesh_solid: BTreeMap<String, (u8, u8, u8)> = BTreeMap::new();
    mesh_solid.insert("Solenne_FaceKit_MouthLine".into(), a("lip_deep")?);
    mesh_solid.insert("Solenne_FaceKit_OralCavity".into(), factor_rgb(3)?);
    mesh_solid.insert("Solenne_FaceKit_Teeth".into(), factor_rgb(4)?);
    mesh_solid.insert("Solenne_FaceKit_Tongue".into(), factor_rgb(5)?);

    // (mesh, region) -> (colour, flat indices), in Python group order.
    type Groups = BTreeMap<(usize, String), ((u8, u8, u8), Vec<u32>)>;
    let mut groups: Groups = BTreeMap::new();
    let mut census = Map::new();
    let meshes = doc["meshes"]
        .as_array()
        .ok_or_else(|| AlbedoError::Invalid("meshes missing".into()))?
        .clone();
    for (mi, m) in meshes.iter().enumerate() {
        let pr = prim0(&doc, mi)?;
        let pos = rows3(&glb::acc_f64(&doc, &bin, attr_acc(&doc, &pr, "POSITION")?)?);
        let uv = rows2(&glb::acc_f64(
            &doc,
            &bin,
            attr_acc(&doc, &pr, "TEXCOORD_0")?,
        )?);
        let idx = rows_idx(&glb::acc_f64(&doc, &bin, idx_acc(&pr)?)?);
        let name = m["name"].as_str().unwrap_or("").to_string();
        if let Some(&color) = mesh_solid.get(&name) {
            let flat: Vec<u32> = idx.iter().flat_map(|t| t.iter().copied()).collect();
            groups.insert((mi, "solid".into()), (color, flat));
            let mut c = Map::new();
            c.insert("solid".into(), json!(idx.len()));
            census.insert(name.clone(), Value::Object(c));
            let px = solid_pixels(256, id_color("solid"));
            save_png(workdir, &format!("idmap_{name}.png"), 256, 256, &px)?;
            continue;
        }
        let regions = classify(&name, &pos);
        let treg = tri_regions(&regions, &idx);
        let idmap = rasterize_idmap(&uv, &idx, &treg);
        save_png(workdir, &format!("idmap_{name}.png"), TEX, TEX, &idmap)?;
        let mut mc = Map::new();
        let mut regs_sorted: Vec<String> = treg.clone();
        regs_sorted.sort();
        regs_sorted.dedup();
        for reg in &regs_sorted {
            let sel: Vec<[u32; 3]> = idx
                .iter()
                .zip(treg.iter())
                .filter(|(_, t)| *t == reg)
                .map(|(t, _)| *t)
                .collect();
            let color = region_color.get(reg).copied().ok_or_else(|| {
                AlbedoError::Invalid(format!(
                    "region {reg} has no anchor colour (Python KeyError)"
                ))
            })?;
            let flat: Vec<u32> = sel.iter().flat_map(|t| t.iter().copied()).collect();
            groups.insert((mi, reg.clone()), (color, flat));
            mc.insert(reg.clone(), json!(sel.len()));
        }
        // _vertex_regions from np.unique (sorted)
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for r in &regions {
            *counts.entry(r.clone()).or_insert(0) += 1;
        }
        let mut vr = Map::new();
        for (k, v) in &counts {
            vr.insert(k.clone(), json!(*v));
        }
        mc.insert("_vertex_regions".into(), Value::Object(vr));
        writeln!(out, "{name} {}", py_dict_repr(&mc))
            .map_err(|e| AlbedoError::Invalid(e.to_string()))?;
        census.insert(name.clone(), Value::Object(mc));
    }

    // ---- assemble candidate ----
    let mut out_doc = doc.clone();
    let mut bin_new = bin.clone();
    let align4 = |b: &mut Vec<u8>| {
        while b.len() % 4 != 0 {
            b.push(0)
        }
    };
    align4(&mut bin_new);
    let group_keys: Vec<(usize, String)> = groups.keys().cloned().collect();
    let mut tex_index_of: BTreeMap<(usize, String), usize> = BTreeMap::new();
    {
        let samplers = out_doc
            .as_object_mut()
            .ok_or_else(|| AlbedoError::Invalid("doc not object".into()))?
            .entry("samplers")
            .or_insert_with(|| json!([]));
        let arr = samplers
            .as_array_mut()
            .ok_or_else(|| AlbedoError::Invalid("samplers not array".into()))?;
        arr.push(json!({"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}));
    }
    let sampler_idx = out_doc["samplers"]
        .as_array()
        .map(|a| a.len() - 1)
        .unwrap_or(0);
    for key in &group_keys {
        let (color, _) = groups[key];
        let pb = glb::encode_png_rgb(256, 256, &solid_pixels(256, [color.0, color.1, color.2]))?;
        align4(&mut bin_new);
        let bv_i = out_doc["bufferViews"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0);
        let off = bin_new.len();
        bin_new.extend_from_slice(&pb);
        out_doc["bufferViews"]
            .as_array_mut()
            .ok_or_else(|| AlbedoError::Invalid("bufferViews missing".into()))?
            .push(json!({"buffer": 0, "byteOffset": off, "byteLength": pb.len()}));
        let img_i = out_doc["images"].as_array().map(|a| a.len()).unwrap_or(0);
        let mesh_name = out_doc["meshes"][key.0]["name"]
            .as_str()
            .unwrap_or("")
            .to_string();
        out_doc["images"]
            .as_array_mut()
            .ok_or_else(|| AlbedoError::Invalid("images missing".into()))?
            .push(json!({"bufferView": bv_i, "mimeType": "image/png",
                         "name": format!("albedo_{mesh_name}_{}", key.1)}));
        tex_index_of.insert(
            key.clone(),
            out_doc["textures"].as_array().map(|a| a.len()).unwrap_or(0),
        );
        out_doc["textures"]
            .as_array_mut()
            .ok_or_else(|| AlbedoError::Invalid("textures missing".into()))?
            .push(json!({"sampler": sampler_idx, "source": img_i}));
        save_png(
            workdir,
            &format!("albedo_{mesh_name}_{}.png", key.1),
            256,
            256,
            &solid_pixels(256, [color.0, color.1, color.2]),
        )?;
    }
    // materials + split primitives
    let mut new_mats: Vec<Value> = Vec::new();
    for (mi, m) in meshes.iter().enumerate() {
        let orig = prim0(&doc, mi)?;
        let old_mat_idx = orig["material"]
            .as_u64()
            .ok_or_else(|| AlbedoError::Invalid("primitive material missing".into()))?
            as usize;
        let old_mat = rig_mats
            .get(old_mat_idx)
            .cloned()
            .ok_or_else(|| AlbedoError::Invalid("material out of range".into()))?;
        let mesh_name = m["name"].as_str().unwrap_or("").to_string();
        let mut prims: Vec<Value> = Vec::new();
        for key in group_keys.iter().filter(|k| k.0 == mi) {
            let (_, flat) = &groups[key];
            let mut bytes = Vec::with_capacity(flat.len() * 4);
            for v in flat {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            align4(&mut bin_new);
            let bv_i = out_doc["bufferViews"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0);
            let off = bin_new.len();
            bin_new.extend_from_slice(&bytes);
            out_doc["bufferViews"]
                .as_array_mut()
                .ok_or_else(|| AlbedoError::Invalid("bufferViews missing".into()))?
                .push(json!({"buffer": 0, "byteOffset": off, "byteLength": bytes.len()}));
            let acc_i = out_doc["accessors"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0);
            out_doc["accessors"]
                .as_array_mut()
                .ok_or_else(|| AlbedoError::Invalid("accessors missing".into()))?
                .push(json!({"bufferView": bv_i, "componentType": 5125,
                             "count": flat.len(), "type": "SCALAR"}));
            let mut mat = old_mat.clone();
            let base_name = old_mat["name"].as_str().unwrap_or("mat").to_string();
            mat.as_object_mut()
                .ok_or_else(|| AlbedoError::Invalid("material not object".into()))?
                .insert(
                    "name".into(),
                    json!(format!("{base_name}__{mesh_name}__{}", key.1)),
                );
            let pbr = mat
                .as_object_mut()
                .unwrap()
                .entry("pbrMetallicRoughness")
                .or_insert_with(|| json!({}));
            let pbr = pbr
                .as_object_mut()
                .ok_or_else(|| AlbedoError::Invalid("pbr not object".into()))?;
            pbr.insert("baseColorFactor".into(), json!([1.0, 1.0, 1.0, 1.0]));
            pbr.insert(
                "baseColorTexture".into(),
                json!({"index": tex_index_of[key], "texCoord": 0}),
            );
            let mat_i = new_mats.len();
            new_mats.push(mat);
            let mut np_ = Map::new();
            np_.insert("attributes".into(), orig["attributes"].clone());
            np_.insert("indices".into(), json!(acc_i));
            np_.insert("material".into(), json!(mat_i));
            np_.insert("mode".into(), orig.get("mode").cloned().unwrap_or(json!(4)));
            if let Some(t) = orig.get("targets") {
                np_.insert("targets".into(), t.clone());
            }
            prims.push(Value::Object(np_));
        }
        out_doc["meshes"][mi]["primitives"] = Value::Array(prims);
    }
    out_doc["materials"] = Value::Array(new_mats);
    out_doc["buffers"][0]["byteLength"] = json!(bin_new.len());
    let res = glb::write_glb(&out_doc, &bin_new);
    std::fs::write(out_p, &res).map_err(|e| crate::io(out_p, &e))?;
    let sha = format!("{:x}", Sha256::digest(&res));
    let mut census_doc = Map::new();
    census_doc.insert("region_triangle_counts".into(), Value::Object(census));
    census_doc.insert("candidate_sha256".into(), json!(sha));
    census_doc.insert(
        "groups".into(),
        json!(
            group_keys
                .iter()
                .map(|k| format!("{}/{}", meshes[k.0]["name"].as_str().unwrap_or(""), k.1))
                .collect::<Vec<_>>()
        ),
    );
    census_doc.insert("shifts_applied".into(), Value::Object(shifts_applied));
    let census_path = workdir.join("author_census.json");
    std::fs::write(
        &census_path,
        pyjson::dumps_indent(&Value::Object(census_doc), 1, false),
    )
    .map_err(|e| crate::io(&census_path, &e))?;
    writeln!(
        out,
        "candidate sha256 {sha} bytes {} groups {}",
        res.len(),
        group_keys.len()
    )
    .map_err(|e| AlbedoError::Invalid(e.to_string()))?;
    Ok(())
}

fn solid_pixels(n: usize, color: [u8; 3]) -> Vec<u8> {
    let mut v = vec![0u8; n * n * 3];
    for px in v.chunks_exact_mut(3) {
        px.copy_from_slice(&color);
    }
    v
}

fn save_png(dir: &Path, name: &str, w: usize, h: usize, pixels: &[u8]) -> Result<()> {
    let bytes = glb::encode_png_rgb(w, h, pixels)?;
    let p = dir.join(name);
    std::fs::write(&p, bytes).map_err(|e| crate::io(&p, &e))
}

/// Python dict repr for the census print: `{'skin': 2, ...}` with
/// nested dicts, single-quoted strings, plain ints.
fn py_dict_repr(m: &Map<String, Value>) -> String {
    let parts: Vec<String> = m
        .iter()
        .map(|(k, v)| format!("'{k}': {}", py_value_repr(v)))
        .collect();
    format!("{{{}}}", parts.join(", "))
}

fn py_value_repr(v: &Value) -> String {
    match v {
        Value::Object(m) => py_dict_repr(m),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("'{s}'"),
        _ => v.to_string(),
    }
}

// ---------------- gate ----------------

fn bv_bytes(doc: &Value, bin: &[u8], bvi: usize, count: usize, sz: usize) -> Result<Vec<u8>> {
    let bv = &doc["bufferViews"][bvi];
    if bv.is_null() {
        return invalid(format!("bufferView {bvi} out of range"));
    }
    let start = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
    let end = start
        .checked_add(count * sz)
        .filter(|&e| e <= bin.len())
        .ok_or_else(|| AlbedoError::Invalid("payload overruns bin".into()))?;
    Ok(bin[start..end].to_vec())
}

/// The Python gate's `payload`: dense bytes, sparse payload, or empty.
pub fn accessor_payload(doc: &Value, bin: &[u8], ai: usize) -> Result<Vec<u8>> {
    let a = &doc["accessors"][ai];
    if a.is_null() {
        return invalid(format!("accessor {ai} out of range"));
    }
    let nc = glb::type_components(a["type"].as_str().unwrap_or(""))
        .ok_or_else(|| AlbedoError::Invalid("accessor type".into()))?;
    let ct = a["componentType"].as_u64().unwrap_or(0);
    let sz = glb::component_size(ct)
        .ok_or_else(|| AlbedoError::Invalid("accessor componentType".into()))?;
    if let Some(bvi) = a.get("bufferView").and_then(Value::as_u64) {
        let bv = &doc["bufferViews"][bvi as usize];
        let start = bv["byteOffset"].as_u64().unwrap_or(0) as usize
            + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let count = a["count"].as_u64().unwrap_or(0) as usize;
        let end = start
            .checked_add(count * nc * sz)
            .filter(|&e| e <= bin.len())
            .ok_or_else(|| AlbedoError::Invalid("payload overruns bin".into()))?;
        return Ok(bin[start..end].to_vec());
    }
    if let Some(sp) = a.get("sparse") {
        let scount = sp["count"].as_u64().unwrap_or(0) as usize;
        let ict = sp["indices"]["componentType"].as_u64().unwrap_or(0);
        let isz = glb::component_size(ict)
            .ok_or_else(|| AlbedoError::Invalid("sparse index type".into()))?;
        let ibv = sp["indices"]["bufferView"].as_u64().unwrap_or(0) as usize;
        let vbv = sp["values"]["bufferView"].as_u64().unwrap_or(0) as usize;
        let mut out = bv_bytes(doc, bin, ibv, scount, isz)?;
        out.extend_from_slice(&bv_bytes(doc, bin, vbv, scount * nc, sz)?);
        return Ok(out);
    }
    Ok(Vec::new())
}

const TOL: f64 = 4.0;

/// Port of `albedo_gate.py` main. Returns the ALL verdict.
pub fn gate_run(
    rig_p: &Path,
    cand_p: &Path,
    anchors_p: &Path,
    out: &mut dyn Write,
) -> Result<bool> {
    let anchors = anchors_map(anchors_p)?;
    let a = |n: &str| -> Result<[f64; 3]> {
        let (r, g, b) = anchor_rgb(&anchors, n)?;
        Ok([f64::from(r), f64::from(g), f64::from(b)])
    };
    let rig = glb::load_glb(rig_p)?;
    let cand = glb::load_glb(cand_p)?;
    let (rdoc, rbin) = (&rig.doc, &rig.bin);
    let (cdoc, cbin) = (&cand.doc, &cand.bin);
    let mut ok = true;
    let w = |s: String, out: &mut dyn Write| -> Result<()> {
        writeln!(out, "{s}").map_err(|e| AlbedoError::Invalid(e.to_string()))
    };
    // ---- gate 1 ----
    let nprim: usize = cdoc["meshes"]
        .as_array()
        .map(|ms| {
            ms.iter()
                .map(|m| m["primitives"].as_array().map(|p| p.len()).unwrap_or(0))
                .sum()
        })
        .unwrap_or(0);
    let n_img = cdoc["images"].as_array().map(|a| a.len()).unwrap_or(0);
    let n_mat = cdoc["materials"].as_array().map(|a| a.len()).unwrap_or(0);
    w(
        format!(
            "GATE1 images cand={n_img} (expect 19) textures={} materials={n_mat} primitives={nprim}",
            cdoc["textures"].as_array().map(|a| a.len()).unwrap_or(0)
        ),
        out,
    )?;
    let mut g1 = n_img == 19 && n_mat == nprim;
    for m in cdoc["meshes"].as_array().cloned().unwrap_or_default() {
        for pr in m["primitives"].as_array().cloned().unwrap_or_default() {
            let mat = &cdoc["materials"][pr["material"].as_u64().unwrap_or(0) as usize];
            let bct = mat["pbrMetallicRoughness"].get("baseColorTexture");
            let bound = bct
                .map(|b| b["texCoord"].as_u64() == Some(0))
                .unwrap_or(false);
            if !bound {
                g1 = false;
                w(
                    format!(
                        "  unbound prim {} {}",
                        m["name"].as_str().unwrap_or(""),
                        mat["name"].as_str().unwrap_or("")
                    ),
                    out,
                )?;
            }
        }
    }
    for m in cdoc["meshes"].as_array().cloned().unwrap_or_default() {
        if m["name"]
            .as_str()
            .unwrap_or("")
            .starts_with("Solenne_FaceKit")
        {
            continue;
        }
        for pr in m["primitives"].as_array().cloned().unwrap_or_default() {
            let mat = &cdoc["materials"][pr["material"].as_u64().unwrap_or(0) as usize];
            if mat.get("occlusionTexture").is_none() {
                g1 = false;
                w(
                    format!("  occlusion lost {}", m["name"].as_str().unwrap_or("")),
                    out,
                )?;
            }
        }
    }
    w(format!("GATE1 {}", if g1 { "PASS" } else { "FAIL" }), out)?;
    ok = ok && g1;
    // ---- gate 3 ----
    let joint_names = |doc: &Value| -> Vec<Option<String>> {
        doc["skins"][0]["joints"]
            .as_array()
            .map(|js| {
                js.iter()
                    .map(|n| {
                        doc["nodes"][n.as_u64().unwrap_or(0) as usize]["name"]
                            .as_str()
                            .map(|s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let rj = joint_names(rdoc);
    let cj = joint_names(cdoc);
    let mut g3 = rj == cj && cj.len() == 54;
    let n_rig_acc = rdoc["accessors"].as_array().map(|a| a.len()).unwrap_or(0);
    let n_cand_acc = cdoc["accessors"].as_array().map(|a| a.len()).unwrap_or(0);
    g3 = g3 && n_cand_acc >= n_rig_acc;
    for i in 0..n_rig_acc {
        let ra = &rdoc["accessors"][i];
        let ca = &cdoc["accessors"][i];
        for k in ["type", "componentType", "count", "min", "max"] {
            if ra.get(k) != ca.get(k) {
                g3 = false;
                w(format!("  accessor meta diff {i} {k}"), out)?;
            }
        }
        if accessor_payload(rdoc, rbin, i)? != accessor_payload(cdoc, cbin, i)? {
            g3 = false;
            w(format!("  accessor payload diff {i}"), out)?;
        }
    }
    let mut mins = Vec::new();
    let mut maxs = Vec::new();
    for m in cdoc["meshes"].as_array().cloned().unwrap_or_default() {
        let pai = m["primitives"][0]["attributes"]["POSITION"]
            .as_u64()
            .unwrap_or(0) as usize;
        let acc = &cdoc["accessors"][pai];
        mins.push(acc["min"][1].as_f64().unwrap_or(0.0));
        maxs.push(acc["max"][1].as_f64().unwrap_or(0.0));
    }
    let span = maxs.iter().copied().fold(f64::MIN, f64::max)
        - mins.iter().copied().fold(f64::MAX, f64::min);
    let body_targets: Vec<usize> = cdoc["meshes"][0]["primitives"]
        .as_array()
        .map(|ps| {
            ps.iter()
                .map(|pr| pr["targets"].as_array().map(|t| t.len()).unwrap_or(0))
                .collect()
        })
        .unwrap_or_default();
    let fk: usize = cdoc["meshes"]
        .as_array()
        .map(|ms| {
            ms.iter()
                .filter(|m| m["name"].as_str().unwrap_or("").contains("FaceKit"))
                .map(|m| {
                    m["primitives"]
                        .as_array()
                        .map(|ps| {
                            ps.iter()
                                .map(|pr| pr["targets"].as_array().map(|t| t.len()).unwrap_or(0))
                                .sum::<usize>()
                        })
                        .unwrap_or(0)
                })
                .sum()
        })
        .unwrap_or(0);
    let body_list = format!(
        "[{}]",
        body_targets
            .iter()
            .map(|t| t.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    w(
        format!(
            "GATE3 joints={} span={span:.4} body targets per prim={body_list} FaceKit targets total={fk} orig accessors={n_rig_acc} cand accessors={n_cand_acc}",
            cj.len()
        ),
        out,
    )?;
    g3 = g3 && (span - 1.6899).abs() < 0.001 && body_targets.iter().all(|&t| t == 61) && fk == 51;
    w(format!("GATE3 {}", if g3 { "PASS" } else { "FAIL" }), out)?;
    ok = ok && g3;
    // ---- gate 6 ----
    let ao_r = glb::image_bytes(rdoc, rbin, 0)?;
    let ao_c = glb::image_bytes(cdoc, cbin, 0)?;
    let g6 = ao_r == ao_c;
    w(
        format!(
            "GATE6 AO bytes {} identical={}",
            ao_r.len(),
            if g6 { "True" } else { "False" }
        ),
        out,
    )?;
    w(format!("GATE6 {}", if g6 { "PASS" } else { "FAIL" }), out)?;
    ok = ok && g6;
    // ---- gate 2 ----
    let mut region_anchor: BTreeMap<String, [f64; 3]> = BTreeMap::new();
    for (reg, anch) in [
        ("skin", "skin"),
        ("iris", "iris"),
        ("sclera", "veil_white"),
        ("hair", "hair"),
        ("cloth_white", "cloth_white"),
        ("garment_black", "garment_black"),
        ("belt_black", "belt_black"),
        ("stocking", "stocking"),
        ("iron", "iron"),
        ("iron_cross", "iron_cross"),
        ("sandal", "sandal"),
    ] {
        region_anchor.insert(reg.into(), a(anch)?);
    }
    let solid_of = |f: [f64; 3]| -> [f64; 3] {
        [
            f64::from(lin2srgb(f[0])),
            f64::from(lin2srgb(f[1])),
            f64::from(lin2srgb(f[2])),
        ]
    };
    let mut solids: BTreeMap<String, [f64; 3]> = BTreeMap::new();
    solids.insert("Solenne_FaceKit_MouthLine".into(), a("lip_deep")?);
    solids.insert(
        "Solenne_FaceKit_OralCavity".into(),
        solid_of([0.107, 0.018, 0.029]),
    );
    solids.insert(
        "Solenne_FaceKit_Teeth".into(),
        solid_of([0.931, 0.931, 0.888]),
    );
    solids.insert(
        "Solenne_FaceKit_Tongue".into(),
        solid_of([0.52, 0.16, 0.168]),
    );
    let mut g2 = true;
    let cmeshes = cdoc["meshes"].as_array().cloned().unwrap_or_default();
    for (mi, m) in cmeshes.iter().enumerate() {
        let rpr = prim0(rdoc, mi)?;
        let pos = rows3(&glb::acc_f64(
            rdoc,
            rbin,
            attr_acc(rdoc, &rpr, "POSITION")?,
        )?);
        let ridx = rows_idx(&glb::acc_f64(rdoc, rbin, idx_acc(&rpr)?)?);
        let name = m["name"].as_str().unwrap_or("").to_string();
        let groups: Vec<(Value, String, [f64; 3])>;
        if let Some(&expected) = solids.get(&name) {
            groups = vec![(m["primitives"][0].clone(), "solid".into(), expected)];
        } else {
            let treg = tri_regions(&classify(&name, &pos), &ridx);
            let mut expect_by_reg: BTreeMap<String, std::collections::BTreeSet<[u32; 3]>> =
                BTreeMap::new();
            for (t, tri) in ridx.iter().enumerate() {
                let mut s = *tri;
                s.sort();
                expect_by_reg.entry(treg[t].clone()).or_default().insert(s);
            }
            let mut gs = Vec::new();
            for pr in m["primitives"].as_array().cloned().unwrap_or_default() {
                let mat = &cdoc["materials"][pr["material"].as_u64().unwrap_or(0) as usize];
                let mname = mat["name"].as_str().unwrap_or("");
                let reg = mname.rsplit("__").next().unwrap_or("").to_string();
                let expected = region_anchor
                    .get(&reg)
                    .copied()
                    .ok_or_else(|| AlbedoError::Invalid(format!("gate: unknown region {reg}")))?;
                gs.push((pr, reg, expected));
            }
            for (pr, reg, _) in &gs {
                let cidx = rows_idx(&glb::acc_f64(cdoc, cbin, idx_acc(pr)?)?);
                let got: std::collections::BTreeSet<[u32; 3]> = cidx
                    .iter()
                    .map(|t| {
                        let mut s = *t;
                        s.sort();
                        s
                    })
                    .collect();
                let expect = expect_by_reg.get(reg).cloned().unwrap_or_default();
                if got != expect {
                    g2 = false;
                    w(
                        format!(
                            "  {name}/{reg} TRIANGLE PARTITION MISMATCH got={} expect={}",
                            got.len(),
                            expect.len()
                        ),
                        out,
                    )?;
                }
            }
            groups = gs;
        }
        for (pr, reg, expected) in &groups {
            let mat = &cdoc["materials"][pr["material"].as_u64().unwrap_or(0) as usize];
            let tex_i = mat["pbrMetallicRoughness"]["baseColorTexture"]["index"]
                .as_u64()
                .ok_or_else(|| AlbedoError::Invalid("gate: baseColorTexture missing".into()))?
                as usize;
            let src = cdoc["textures"][tex_i]["source"].as_u64().unwrap_or(0) as usize;
            let bytes = glb::image_bytes(cdoc, cbin, src)?;
            let (_, _, px) = glb::decode_png_rgb(&bytes)?;
            let n = (px.len() / 3) as f64;
            let mut mean = [0.0f64; 3];
            for ch in px.chunks_exact(3) {
                mean[0] += f64::from(ch[0]);
                mean[1] += f64::from(ch[1]);
                mean[2] += f64::from(ch[2]);
            }
            mean = [mean[0] / n, mean[1] / n, mean[2] / n];
            let diff = (0..3)
                .map(|i| (mean[i] - expected[i]).abs())
                .fold(0.0f64, f64::max);
            let good = diff <= TOL;
            let mean_r: Vec<f64> = mean
                .iter()
                .map(|v| (v * 10.0).round_ties_even() / 10.0)
                .collect();
            w(
                format!(
                    "  {name}/{reg} mean={} anchor={} maxdiff={diff:.2} {}",
                    np_str_f64(&mean_r),
                    np_str_f64(expected.as_ref()),
                    if good { "OK" } else { "FAIL" }
                ),
                out,
            )?;
            g2 = g2 && good;
        }
    }
    w(format!("GATE2 {}", if g2 { "PASS" } else { "FAIL" }), out)?;
    ok = ok && g2;
    w(format!("ALL {}", if ok { "PASS" } else { "FAIL" }), out)?;
    Ok(ok)
}

// ---------------- attach ----------------

/// Port of `attach_albedo.py` main.
pub fn attach_run(bun_p: &Path, cand_p: &Path, out_p: &Path, out: &mut dyn Write) -> Result<()> {
    let bun = glb::load_glb(bun_p)?;
    let cand = glb::load_glb(cand_p)?;
    let mut out_doc = bun.doc.clone();
    let mut bin_new = bun.bin.clone();
    let align4 = |b: &mut Vec<u8>| {
        while b.len() % 4 != 0 {
            b.push(0)
        }
    };
    if out_doc.get("samplers").is_none() {
        out_doc
            .as_object_mut()
            .ok_or_else(|| AlbedoError::Invalid("doc not object".into()))?
            .insert("samplers".into(), json!([]));
    }
    let mut samp_map: BTreeMap<usize, usize> = BTreeMap::new();
    let csamplers = cand.doc["samplers"].as_array().cloned().unwrap_or_default();
    for (si, s) in csamplers.iter().enumerate() {
        let n = out_doc["samplers"].as_array().map(|a| a.len()).unwrap_or(0);
        samp_map.insert(si, n);
        out_doc["samplers"]
            .as_array_mut()
            .ok_or_else(|| AlbedoError::Invalid("samplers not array".into()))?
            .push(s.clone());
    }
    let mut img_map: BTreeMap<usize, usize> = BTreeMap::new();
    let n_cimg = cand.doc["images"].as_array().map(|a| a.len()).unwrap_or(0);
    for ii in 1..n_cimg {
        let pb = glb::image_bytes(&cand.doc, &cand.bin, ii)?;
        align4(&mut bin_new);
        let bv_i = out_doc["bufferViews"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0);
        let off = bin_new.len();
        bin_new.extend_from_slice(&pb);
        out_doc["bufferViews"]
            .as_array_mut()
            .ok_or_else(|| AlbedoError::Invalid("bufferViews missing".into()))?
            .push(json!({"buffer": 0, "byteOffset": off, "byteLength": pb.len()}));
        img_map.insert(
            ii,
            out_doc["images"].as_array().map(|a| a.len()).unwrap_or(0),
        );
        let mut nim = cand.doc["images"][ii]
            .as_object()
            .cloned()
            .ok_or_else(|| AlbedoError::Invalid("image not object".into()))?;
        nim.insert("bufferView".into(), json!(bv_i));
        out_doc["images"]
            .as_array_mut()
            .ok_or_else(|| AlbedoError::Invalid("images missing".into()))?
            .push(Value::Object(nim));
    }
    let mut tex_map: BTreeMap<usize, usize> = BTreeMap::new();
    let ctex = cand.doc["textures"].as_array().cloned().unwrap_or_default();
    for (ti, t) in ctex.iter().enumerate() {
        let src = t["source"].as_u64().unwrap_or(0) as usize;
        if src == 0 {
            continue;
        }
        let mut nt = Map::new();
        nt.insert("source".into(), json!(img_map[&src]));
        if let Some(s) = t.get("sampler") {
            nt.insert(
                "sampler".into(),
                json!(samp_map[&(s.as_u64().unwrap_or(0) as usize)]),
            );
        }
        tex_map.insert(
            ti,
            out_doc["textures"].as_array().map(|a| a.len()).unwrap_or(0),
        );
        out_doc["textures"]
            .as_array_mut()
            .ok_or_else(|| AlbedoError::Invalid("textures missing".into()))?
            .push(Value::Object(nt));
    }
    let cand_mat: BTreeMap<String, Value> = cand.doc["materials"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|m| m["name"].as_str().map(|n| (n.to_string(), m.clone())))
        .collect();
    let mut n_att = 0usize;
    let mut mats = out_doc["materials"].as_array().cloned().unwrap_or_default();
    for m in &mut mats {
        let mname = m["name"].as_str().unwrap_or("").to_string();
        if let Some(cm) = cand_mat.get(&mname) {
            if let Some(bct) = cm["pbrMetallicRoughness"].get("baseColorTexture") {
                let ti = bct["index"].as_u64().unwrap_or(0) as usize;
                let tc = bct.get("texCoord").and_then(Value::as_u64).unwrap_or(0);
                let pbr = m
                    .as_object_mut()
                    .ok_or_else(|| AlbedoError::Invalid("material not object".into()))?
                    .entry("pbrMetallicRoughness")
                    .or_insert_with(|| json!({}));
                pbr.as_object_mut()
                    .ok_or_else(|| AlbedoError::Invalid("pbr not object".into()))?
                    .insert(
                        "baseColorTexture".into(),
                        json!({"index": tex_map[&ti], "texCoord": tc}),
                    );
                n_att += 1;
            }
        }
    }
    out_doc["materials"] = Value::Array(mats);
    out_doc["buffers"][0]["byteLength"] = json!(bin_new.len());
    let res = glb::write_glb(&out_doc, &bin_new);
    std::fs::write(out_p, &res).map_err(|e| crate::io(out_p, &e))?;
    writeln!(
        out,
        "attach: {n_att} materials bound, {} images appended, sha256 {:x}",
        img_map.len(),
        Sha256::digest(&res)
    )
    .map_err(|e| AlbedoError::Invalid(e.to_string()))?;
    Ok(())
}
