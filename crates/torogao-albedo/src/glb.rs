//! GLB load/save and accessor reads with the Python originals'
//! semantics (`load_glb` / `acc` in albedo_author.py, `acc_arr` /
//! `acc_data` variants in the bundle author and lbs_pose).

use std::path::Path;

use serde_json::Value;

use crate::pyjson;
use crate::{AlbedoError, MAX_ACCESSOR_ELEMENTS, MAX_GLB_BYTES, Result, invalid};

/// A parsed GLB: JSON document plus the BIN chunk payload.
pub struct Glb {
    pub doc: Value,
    pub bin: Vec<u8>,
}

/// The Python `load_glb`: JSON chunk at offset 20, BIN chunk after.
pub fn load_glb(path: &Path) -> Result<Glb> {
    let data = std::fs::read(path).map_err(|e| crate::io(path, &e))?;
    parse_glb(&data)
}

/// Parse GLB bytes (header, JSON chunk, BIN chunk).
pub fn parse_glb(data: &[u8]) -> Result<Glb> {
    if data.len() > MAX_GLB_BYTES {
        return invalid("glb exceeds the byte cap");
    }
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return invalid("not a GLB (bad magic)");
    }
    let jl = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    let json_end = 20usize
        .checked_add(jl)
        .filter(|&e| e <= data.len())
        .ok_or_else(|| AlbedoError::Invalid("json chunk overruns file".into()))?;
    let doc: Value = serde_json::from_slice(&data[20..json_end])
        .map_err(|e| AlbedoError::Invalid(format!("glb json: {e}")))?;
    let off = json_end;
    if off + 8 > data.len() {
        return invalid("glb missing BIN chunk");
    }
    let blen = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize;
    let bin_end = (off + 8)
        .checked_add(blen)
        .filter(|&e| e <= data.len())
        .ok_or_else(|| AlbedoError::Invalid("bin chunk overruns file".into()))?;
    Ok(Glb {
        doc,
        bin: data[off + 8..bin_end].to_vec(),
    })
}

/// Serialise exactly as the Python tools do: compact JSON padded
/// with spaces to a 4-byte boundary, then header + JSON + BIN.
pub fn write_glb(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut js = pyjson::dumps_compact(doc).into_bytes();
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let total = 12 + 8 + js.len() + 8 + bin.len();
    let mut res = Vec::with_capacity(total);
    res.extend_from_slice(b"glTF");
    res.extend_from_slice(&2u32.to_le_bytes());
    res.extend_from_slice(&(total as u32).to_le_bytes());
    res.extend_from_slice(&(js.len() as u32).to_le_bytes());
    res.extend_from_slice(b"JSON");
    res.extend_from_slice(&js);
    res.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    res.extend_from_slice(b"BIN\0");
    res.extend_from_slice(bin);
    res
}

/// Components per accessor type (the maps the Python tools use).
pub fn type_components(ty: &str) -> Option<usize> {
    match ty {
        "SCALAR" => Some(1),
        "VEC2" => Some(2),
        "VEC3" => Some(3),
        "VEC4" => Some(4),
        "MAT4" => Some(16),
        _ => None,
    }
}

/// Bytes per component type.
pub fn component_size(ct: u64) -> Option<usize> {
    match ct {
        5126 => Some(4),
        5123 => Some(2),
        5125 => Some(4),
        5121 => Some(1),
        _ => None,
    }
}

fn get<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.get(key)
        .ok_or_else(|| AlbedoError::Invalid(format!("missing key {key}")))
}

fn get_arr<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    get(v, key)?
        .as_array()
        .ok_or_else(|| AlbedoError::Invalid(format!("key {key} is not an array")))
}

fn idx(v: &Value, what: &str) -> Result<usize> {
    v.as_u64()
        .map(|u| u as usize)
        .ok_or_else(|| AlbedoError::Invalid(format!("{what} is not an index")))
}

/// Byte range of an accessor's dense payload inside the BIN chunk.
pub fn accessor_range(doc: &Value, bin_len: usize, ai: usize) -> Result<(usize, usize)> {
    let accessors = get_arr(doc, "accessors")?;
    let a = accessors
        .get(ai)
        .ok_or_else(|| AlbedoError::Invalid(format!("accessor {ai} out of range")))?;
    let bvi = idx(get(a, "bufferView")?, "bufferView")?;
    let bvs = get_arr(doc, "bufferViews")?;
    let bv = bvs
        .get(bvi)
        .ok_or_else(|| AlbedoError::Invalid(format!("bufferView {bvi} out of range")))?;
    let nc = type_components(get(a, "type")?.as_str().unwrap_or(""))
        .ok_or_else(|| AlbedoError::Invalid("accessor type".into()))?;
    let ct = get(a, "componentType")?.as_u64().unwrap_or(0);
    let sz =
        component_size(ct).ok_or_else(|| AlbedoError::Invalid("accessor componentType".into()))?;
    let count = get(a, "count")?.as_u64().unwrap_or(0) as usize;
    let total = count
        .checked_mul(nc)
        .filter(|&t| t <= MAX_ACCESSOR_ELEMENTS)
        .ok_or_else(|| AlbedoError::Invalid("accessor exceeds element cap".into()))?;
    let start = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize
        + a.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let _end = start
        .checked_add(total * sz)
        .filter(|&e| e <= bin_len)
        .ok_or_else(|| AlbedoError::Invalid("accessor payload overruns bin".into()))?;
    Ok((start, total * sz))
}

/// Read one little-endian element as f64 (f32/u16/u32/u8 sources).
fn elem_f64(bin: &[u8], off: usize, ct: u64) -> f64 {
    match ct {
        5126 => f64::from(f32::from_le_bytes(bin[off..off + 4].try_into().unwrap())),
        5123 => f64::from(u16::from_le_bytes(bin[off..off + 2].try_into().unwrap())),
        5125 => f64::from(u32::from_le_bytes(bin[off..off + 4].try_into().unwrap())),
        5121 => f64::from(bin[off]),
        _ => 0.0,
    }
}

/// The Python `acc`: dense accessor read as rows of f64.
pub fn acc_f64(doc: &Value, bin: &[u8], ai: usize) -> Result<Vec<Vec<f64>>> {
    let accessors = get_arr(doc, "accessors")?;
    let a = accessors
        .get(ai)
        .ok_or_else(|| AlbedoError::Invalid(format!("accessor {ai} out of range")))?;
    let nc = type_components(get(a, "type")?.as_str().unwrap_or(""))
        .ok_or_else(|| AlbedoError::Invalid("accessor type".into()))?;
    let ct = get(a, "componentType")?.as_u64().unwrap_or(0);
    let sz =
        component_size(ct).ok_or_else(|| AlbedoError::Invalid("accessor componentType".into()))?;
    let count = get(a, "count")?.as_u64().unwrap_or(0) as usize;
    let (start, _) = accessor_range(doc, bin.len(), ai)?;
    let mut out = Vec::with_capacity(count);
    for r in 0..count {
        let mut row = Vec::with_capacity(nc);
        for c in 0..nc {
            row.push(elem_f64(bin, start + (r * nc + c) * sz, ct));
        }
        out.push(row);
    }
    Ok(out)
}

/// The bundle author's `acc_arr`: like `acc_f64`, plus optional
/// normalisation of u8/u16 data, and the payload's (start, nbytes)
/// inside the BIN chunk (for in-place TEXCOORD_1 replacement).
pub fn acc_arr_normalized(
    doc: &Value,
    bin: &[u8],
    ai: usize,
) -> Result<(Vec<Vec<f64>>, usize, usize)> {
    let accessors = get_arr(doc, "accessors")?;
    let a = accessors
        .get(ai)
        .ok_or_else(|| AlbedoError::Invalid(format!("accessor {ai} out of range")))?;
    let ct = get(a, "componentType")?.as_u64().unwrap_or(0);
    let normalized = a
        .get("normalized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (start, nbytes) = accessor_range(doc, bin.len(), ai)?;
    let mut rows = acc_f64(doc, bin, ai)?;
    if normalized && (ct == 5121 || ct == 5123) {
        let denom = if ct == 5121 { 255.0 } else { 65535.0 };
        for row in &mut rows {
            for v in row.iter_mut() {
                *v /= denom;
            }
        }
    }
    Ok((rows, start, nbytes))
}

/// Raw payload bytes of an image (bufferView offset only, as in
/// `img_bytes` in albedo_gate.py / attach_albedo.py).
pub fn image_bytes(doc: &Value, bin: &[u8], ii: usize) -> Result<Vec<u8>> {
    let images = get_arr(doc, "images")?;
    let im = images
        .get(ii)
        .ok_or_else(|| AlbedoError::Invalid(format!("image {ii} out of range")))?;
    let bvi = idx(get(im, "bufferView")?, "image bufferView")?;
    let bvs = get_arr(doc, "bufferViews")?;
    let bv = bvs
        .get(bvi)
        .ok_or_else(|| AlbedoError::Invalid(format!("bufferView {bvi} out of range")))?;
    let start = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let len = get(bv, "byteLength")?.as_u64().unwrap_or(0) as usize;
    let end = start
        .checked_add(len)
        .filter(|&e| e <= bin.len())
        .ok_or_else(|| AlbedoError::Invalid("image payload overruns bin".into()))?;
    Ok(bin[start..end].to_vec())
}

/// Encode RGB8 pixels as PNG (the `image` crate; decoded pixels match
/// Pillow's output, encoded bytes differ — see crate docs).
pub fn encode_png_rgb(w: usize, h: usize, pixels: &[u8]) -> Result<Vec<u8>> {
    encode_png(w, h, pixels, image::ExtendedColorType::Rgb8)
}

/// Encode RGBA8 pixels as PNG.
pub fn encode_png_rgba(w: usize, h: usize, pixels: &[u8]) -> Result<Vec<u8>> {
    encode_png(w, h, pixels, image::ExtendedColorType::Rgba8)
}

fn encode_png(
    w: usize,
    h: usize,
    pixels: &[u8],
    kind: image::ExtendedColorType,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let enc = image::codecs::png::PngEncoder::new(std::io::Cursor::new(&mut out));
    image::ImageEncoder::write_image(enc, pixels, w as u32, h as u32, kind)
        .map_err(|e| AlbedoError::Invalid(format!("png encode: {e}")))?;
    Ok(out)
}

/// Decode a PNG to RGB8 (Pillow `convert('RGB')` for the formats the
/// Python tools consume: alpha is dropped, palette expanded).
pub fn decode_png_rgb(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| AlbedoError::Invalid(format!("png decode: {e}")))?;
    let rgb = img.to_rgb8();
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    if w > crate::MAX_IMAGE_DIM || h > crate::MAX_IMAGE_DIM {
        return invalid("image exceeds dimension cap");
    }
    Ok((w, h, rgb.into_raw()))
}

/// Decode a PNG to RGBA8.
pub fn decode_png_rgba(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| AlbedoError::Invalid(format!("png decode: {e}")))?;
    let rgba = img.to_rgba8();
    Ok((
        rgba.width() as usize,
        rgba.height() as usize,
        rgba.into_raw(),
    ))
}
