//! Semantic material slots + baked RGBA Color-ID mask for GLB assets.
//!
//! Bake: materials named `mat_*` (or an explicit assignment) become slots.
//! Each slot gets a unique ID colour; the UV space of every primitive that
//! uses a slot material is rasterised into an RGBA mask PNG embedded in the
//! GLB, and the slot table is stored in `asset.extras["torogao_matslots"]`.
//!
//! Recolor: given a baked GLB and a slot -> tint map, produce a NEW GLB.
//! Texels of a slot material's base-colour texture whose mask texel carries
//! that slot's ID are multiply-tinted; materials without a base-colour
//! texture get their `baseColorFactor` tinted instead. The input bytes are
//! never modified. New image data is appended to the BIN chunk, so no
//! existing buffer offset shifts.
//!
//! The same mask + slot table is the data contract for one-draw-call part
//! tinting in-engine; [`tint_pixel`] and [`tint_uniforms`] are the CPU
//! reference implementation of that tint math.
//!
//! All failures are named [`MatslotError`] values; nothing here panics on
//! untrusted GLB input.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt;

pub const EXTRAS_KEY: &str = "torogao_matslots";
pub const TABLE_VERSION: u32 = 1;
pub const DEFAULT_MASK_SIZE: u32 = 256;

#[derive(Debug)]
pub enum MatslotError {
    BadMagic,
    UnsupportedVersion(u32),
    Truncated(&'static str),
    BadChunk(&'static str),
    Json(serde_json::Error),
    Png(String),
    Missing(&'static str),
    Unsupported(String),
    NoSlots,
    NoSlotTable,
    UnknownSlot(String),
    SlotMismatch(String),
    EmptyRecolor,
}

impl fmt::Display for MatslotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => write!(f, "BadMagic: not a GLB (glTF) container"),
            Self::UnsupportedVersion(v) => write!(f, "UnsupportedVersion: GLB version {v}"),
            Self::Truncated(what) => write!(f, "Truncated: {what} runs past the end of the data"),
            Self::BadChunk(what) => write!(f, "BadChunk: {what}"),
            Self::Json(e) => write!(f, "Json: {e}"),
            Self::Png(e) => write!(f, "Png: {e}"),
            Self::Missing(what) => write!(f, "Missing: {what}"),
            Self::Unsupported(what) => write!(f, "Unsupported: {what}"),
            Self::NoSlots => write!(f, "NoSlots: no mat_* materials and no explicit assignment"),
            Self::NoSlotTable => write!(
                f,
                "NoSlotTable: asset extras carry no {EXTRAS_KEY} table (bake first)"
            ),
            Self::UnknownSlot(n) => write!(f, "UnknownSlot: {n}"),
            Self::SlotMismatch(what) => write!(f, "SlotMismatch: {what}"),
            Self::EmptyRecolor => write!(f, "EmptyRecolor: no slot tints given"),
        }
    }
}
impl std::error::Error for MatslotError {}
impl From<serde_json::Error> for MatslotError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

pub type Result<T> = std::result::Result<T, MatslotError>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    pub material: usize,
    /// RGBA ID colour; RGB is unique per slot, A is 255.
    pub id: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotTable {
    pub version: u32,
    pub mask_image: usize,
    pub mask_texture: usize,
    pub mask_size: [u32; 2],
    pub slots: Vec<Slot>,
}

impl SlotTable {
    pub fn slot(&self, name: &str) -> Result<&Slot> {
        self.slots
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| MatslotError::UnknownSlot(name.to_string()))
    }
    fn validate(&self) -> Result<()> {
        if self.version != TABLE_VERSION {
            return Err(MatslotError::SlotMismatch(format!(
                "table version {} != {TABLE_VERSION}",
                self.version
            )));
        }
        for (i, a) in self.slots.iter().enumerate() {
            if a.id == [0, 0, 0, 0] || a.id[3] != 255 {
                return Err(MatslotError::SlotMismatch(format!(
                    "slot {} has a reserved ID",
                    a.name
                )));
            }
            for b in &self.slots[i + 1..] {
                if a.id == b.id {
                    return Err(MatslotError::SlotMismatch(format!(
                        "slots {} and {} share an ID colour",
                        a.name, b.name
                    )));
                }
                if a.name == b.name {
                    return Err(MatslotError::SlotMismatch(format!(
                        "duplicate slot name {}",
                        a.name
                    )));
                }
                if a.material == b.material {
                    return Err(MatslotError::SlotMismatch(format!(
                        "slots {} and {} share material {}",
                        a.name, b.name, a.material
                    )));
                }
            }
        }
        Ok(())
    }
}

/// ID colour for slot `index`: index+1 packed little-endian into RGB, A=255.
/// Index 0 is never an ID (it is the mask background), so IDs are unique
/// for up to 2^24-1 slots.
pub fn id_for_index(index: usize) -> [u8; 4] {
    let v = (index as u32).wrapping_add(1);
    [v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]
}

/// Pure tint math (the in-engine reference): per-channel multiply of the
/// base RGB by `tint`, clamped to 0..=255; alpha is preserved.
pub fn tint_pixel(base: [u8; 4], tint: [f32; 3]) -> [u8; 4] {
    let mut out = base;
    for c in 0..3 {
        out[c] = (f32::from(base[c]) * tint[c]).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// One (ID, tint) uniform pair for the one-draw-call tinting contract.
#[derive(Debug, Clone, PartialEq)]
pub struct IdTint {
    pub id_rgba: [f32; 4],
    pub tint: [f32; 3],
}

/// Build the uniform pairs a renderer needs: for each requested slot, its
/// ID colour normalised to 0..=1 beside its tint. Unknown slots fail closed.
pub fn tint_uniforms(table: &SlotTable, tints: &BTreeMap<String, [f32; 3]>) -> Result<Vec<IdTint>> {
    let mut out = Vec::with_capacity(tints.len());
    for (name, tint) in tints {
        let s = table.slot(name)?;
        out.push(IdTint {
            id_rgba: [
                f32::from(s.id[0]) / 255.0,
                f32::from(s.id[1]) / 255.0,
                f32::from(s.id[2]) / 255.0,
                1.0,
            ],
            tint: *tint,
        });
    }
    Ok(out)
}

// ---------- GLB container ----------

pub struct Glb {
    pub json: Value,
    pub bin: Vec<u8>,
}

fn u32le(b: &[u8], off: usize) -> Result<u32> {
    let s = b
        .get(off..off + 4)
        .ok_or(MatslotError::Truncated("u32 field"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn parse_glb(bytes: &[u8]) -> Result<Glb> {
    if bytes.len() < 12 {
        return Err(MatslotError::Truncated("GLB header"));
    }
    if &bytes[0..4] != b"glTF" {
        return Err(MatslotError::BadMagic);
    }
    let version = u32le(bytes, 4)?;
    if version != 2 {
        return Err(MatslotError::UnsupportedVersion(version));
    }
    let total = u32le(bytes, 8)? as usize;
    if total > bytes.len() {
        return Err(MatslotError::Truncated("GLB declared length"));
    }
    let mut off = 12usize;
    let json_len = u32le(bytes, off)? as usize;
    if u32le(bytes, off + 4)? != 0x4E4F_534A {
        return Err(MatslotError::BadChunk("first chunk is not JSON"));
    }
    let json_start = off + 8;
    let json_bytes = bytes
        .get(json_start..json_start + json_len)
        .ok_or(MatslotError::Truncated("JSON chunk"))?;
    let json: Value = serde_json::from_slice(json_bytes)?;
    off = json_start + json_len;
    let mut bin = Vec::new();
    if off < total {
        let bin_len = u32le(bytes, off)? as usize;
        if u32le(bytes, off + 4)? != 0x004E_4942 {
            return Err(MatslotError::BadChunk("second chunk is not BIN"));
        }
        bin = bytes
            .get(off + 8..off + 8 + bin_len)
            .ok_or(MatslotError::Truncated("BIN chunk"))?
            .to_vec();
    }
    Ok(Glb { json, bin })
}

pub fn assemble_glb(glb: &Glb) -> Result<Vec<u8>> {
    let mut json_bytes = serde_json::to_vec(&glb.json)?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin = glb.bin.clone();
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    Ok(out)
}

// ---------- JSON / buffer access helpers ----------

fn arr<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    v.get(key)
        .and_then(Value::as_array)
        .ok_or(MatslotError::Missing(match key {
            "materials" => "materials array",
            "meshes" => "meshes array",
            "images" => "images array",
            "textures" => "textures array",
            "accessors" => "accessors array",
            "bufferViews" => "bufferViews array",
            _ => "required array",
        }))
}

fn idx(v: &Value, key: &str) -> Result<usize> {
    v.get(key)
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .ok_or(MatslotError::Missing("index field"))
}

/// Raw bytes of bufferView `view` of buffer 0 (the only GLB buffer).
fn view_bytes(glb: &Glb, view: usize) -> Result<&[u8]> {
    let views = arr(&glb.json, "bufferViews")?;
    let v = views.get(view).ok_or(MatslotError::Missing("bufferView"))?;
    if idx(v, "buffer")? != 0 {
        return Err(MatslotError::Unsupported("buffer other than 0".into()));
    }
    let off = v.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let len = idx(v, "byteLength")?;
    glb.bin
        .get(off..off + len)
        .ok_or(MatslotError::Truncated("bufferView"))
}

/// Append `data` to the BIN chunk and register a new bufferView for it.
/// Existing offsets never shift. Returns the new bufferView index.
fn append_bin(glb: &mut Glb, data: &[u8]) -> Result<usize> {
    while glb.bin.len() % 4 != 0 {
        glb.bin.push(0);
    }
    let off = glb.bin.len();
    glb.bin.extend_from_slice(data);
    let view = json!({"buffer": 0, "byteOffset": off, "byteLength": data.len()});
    let views = glb
        .json
        .get_mut("bufferViews")
        .and_then(Value::as_array_mut)
        .ok_or(MatslotError::Missing("bufferViews array"))?;
    views.push(view);
    let view_index = views.len() - 1;
    let total = glb.bin.len();
    if let Some(b) = glb
        .json
        .get_mut("buffers")
        .and_then(Value::as_array_mut)
        .and_then(|a| a.first_mut())
    {
        b["byteLength"] = json!(total);
    }
    Ok(view_index)
}

/// Append an embedded PNG image + a texture over it. Returns (image, texture).
fn append_png_texture(glb: &mut Glb, png: &[u8]) -> Result<(usize, usize)> {
    let view = append_bin(glb, png)?;
    let images = glb
        .json
        .get_mut("images")
        .and_then(Value::as_array_mut)
        .ok_or(MatslotError::Missing("images array"))?;
    images.push(json!({"bufferView": view, "mimeType": "image/png"}));
    let image = images.len() - 1;
    let textures = glb
        .json
        .get_mut("textures")
        .and_then(Value::as_array_mut)
        .ok_or(MatslotError::Missing("textures array"))?;
    textures.push(json!({"source": image}));
    Ok((image, textures.len() - 1))
}

fn read_accessor_f32(glb: &Glb, accessor: usize) -> Result<Vec<Vec<f32>>> {
    let accessors = arr(&glb.json, "accessors")?;
    let a = accessors
        .get(accessor)
        .ok_or(MatslotError::Missing("accessor"))?;
    if idx(a, "componentType")? != 5126 {
        return Err(MatslotError::Unsupported(
            "accessor componentType is not f32".into(),
        ));
    }
    let comps = match a.get("type").and_then(Value::as_str) {
        Some("SCALAR") => 1,
        Some("VEC2") => 2,
        Some("VEC3") => 3,
        Some("VEC4") => 4,
        _ => return Err(MatslotError::Unsupported("accessor type".into())),
    };
    let count = idx(a, "count")?;
    let view_index = idx(a, "bufferView")?;
    let views = arr(&glb.json, "bufferViews")?;
    let view = &views[view_index];
    let stride = view
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize)
        .unwrap_or(comps * 4);
    let data = view_bytes(glb, view_index)?;
    let aoff = a.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let mut el = Vec::with_capacity(comps);
        for c in 0..comps {
            let o = aoff + i * stride + c * 4;
            let s = data
                .get(o..o + 4)
                .ok_or(MatslotError::Truncated("accessor element"))?;
            el.push(f32::from_le_bytes([s[0], s[1], s[2], s[3]]));
        }
        out.push(el);
    }
    Ok(out)
}

fn read_indices(glb: &Glb, accessor: usize) -> Result<Vec<u32>> {
    let accessors = arr(&glb.json, "accessors")?;
    let a = accessors
        .get(accessor)
        .ok_or(MatslotError::Missing("accessor"))?;
    let ctype = idx(a, "componentType")?;
    let (size, read): (usize, fn(&[u8]) -> u32) = match ctype {
        5121 => (1, |s| u32::from(s[0])),
        5123 => (2, |s| u32::from(u16::from_le_bytes([s[0], s[1]]))),
        5125 => (4, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        _ => return Err(MatslotError::Unsupported("index componentType".into())),
    };
    let count = idx(a, "count")?;
    let view_index = idx(a, "bufferView")?;
    let data = view_bytes(glb, view_index)?;
    let aoff = a.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = aoff + i * size;
        let s = data
            .get(o..o + size)
            .ok_or(MatslotError::Truncated("index element"))?;
        out.push(read(s));
    }
    Ok(out)
}

// ---------- PNG helpers ----------

fn png_size(bytes: &[u8]) -> Result<(u32, u32)> {
    if bytes.len() < 24 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return Err(MatslotError::Png("image is not a PNG with an IHDR".into()));
    }
    let be = |o: usize| u32::from_be_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    Ok((be(16), be(20)))
}

fn decode_png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<[u8; 4]>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| MatslotError::Png(e.to_string()))?;
    let mut buf = vec![
        0u8;
        reader
            .output_buffer_size()
            .ok_or(MatslotError::Png("no output size".into()))?
    ];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|e| MatslotError::Png(e.to_string()))?;
    let (w, h) = (frame.width, frame.height);
    let px = match frame.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => {
            return Err(MatslotError::Png("indexed PNG survived EXPAND".into()));
        }
    };
    let raw = &buf[..frame.buffer_size()];
    let mut out = Vec::with_capacity((w * h) as usize);
    for chunk in raw.chunks_exact(px) {
        out.push(match px {
            4 => [chunk[0], chunk[1], chunk[2], chunk[3]],
            3 => [chunk[0], chunk[1], chunk[2], 255],
            2 => [chunk[0], chunk[0], chunk[0], chunk[1]],
            _ => [chunk[0], chunk[0], chunk[0], 255],
        });
    }
    if out.len() != (w * h) as usize {
        return Err(MatslotError::Png("decoded pixel count mismatch".into()));
    }
    Ok((w, h, out))
}

fn encode_png_rgba(w: u32, h: u32, pixels: &[[u8; 4]]) -> Result<Vec<u8>> {
    if pixels.len() as u64 != u64::from(w) * u64::from(h) {
        return Err(MatslotError::Png("encode pixel count mismatch".into()));
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc
            .write_header()
            .map_err(|e| MatslotError::Png(e.to_string()))?;
        let raw: Vec<u8> = pixels.iter().flat_map(|p| p.iter().copied()).collect();
        writer
            .write_image_data(&raw)
            .map_err(|e| MatslotError::Png(e.to_string()))?;
    }
    Ok(out)
}

/// Bytes of the embedded image behind texture `texture_index`.
fn texture_image_bytes(glb: &Glb, texture_index: usize) -> Result<&[u8]> {
    let textures = arr(&glb.json, "textures")?;
    let t = textures
        .get(texture_index)
        .ok_or(MatslotError::Missing("texture"))?;
    let image = idx(t, "source")?;
    let images = arr(&glb.json, "images")?;
    let im = images.get(image).ok_or(MatslotError::Missing("image"))?;
    let view = idx(im, "bufferView")?;
    view_bytes(glb, view)
}

fn material_base_texture(glb: &Glb, material: usize) -> Result<Option<usize>> {
    let materials = arr(&glb.json, "materials")?;
    let m = materials
        .get(material)
        .ok_or(MatslotError::Missing("material"))?;
    Ok(m.get("pbrMetallicRoughness")
        .and_then(|p| p.get("baseColorTexture"))
        .and_then(|t| t.get("index"))
        .and_then(Value::as_u64)
        .map(|n| n as usize))
}

// ---------- Bake ----------

#[derive(Debug, Default, Clone)]
pub struct BakeOptions {
    /// Explicit (material index, slot name) assignments. When non-empty this
    /// replaces `mat_*` derivation entirely.
    pub explicit: Vec<(usize, String)>,
    /// Force the mask size; default is the first slot material's base-colour
    /// texture size, else DEFAULT_MASK_SIZE square.
    pub mask_size: Option<[u32; 2]>,
}

fn derive_slots(glb: &Glb, opts: &BakeOptions) -> Result<Vec<Slot>> {
    let materials = arr(&glb.json, "materials")?;
    let mut pairs: Vec<(usize, String)> = Vec::new();
    if !opts.explicit.is_empty() {
        pairs.clone_from(&opts.explicit);
    } else {
        for (i, m) in materials.iter().enumerate() {
            if let Some(name) = m.get("name").and_then(Value::as_str)
                && name.starts_with("mat_")
            {
                pairs.push((i, name.to_string()));
            }
        }
    }
    if pairs.is_empty() {
        return Err(MatslotError::NoSlots);
    }
    let mut slots = Vec::with_capacity(pairs.len());
    for (i, (material, name)) in pairs.into_iter().enumerate() {
        if material >= materials.len() {
            return Err(MatslotError::SlotMismatch(format!(
                "slot {name} names missing material {material}"
            )));
        }
        slots.push(Slot {
            name,
            material,
            id: id_for_index(i),
        });
    }
    Ok(slots)
}

fn rasterize_triangle(mask: &mut [[u8; 4]], w: u32, h: u32, uv: [[f32; 2]; 3], id: [u8; 4]) {
    let (w, h) = (f64::from(w), f64::from(h));
    let area = (uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1])
        - (uv[2][0] - uv[0][0]) * (uv[1][1] - uv[0][1]);
    if area.abs() < 1e-12 {
        return; // degenerate UV triangle paints nothing
    }
    let minx = uv.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    let maxx = uv.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
    let miny = uv.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let maxy = uv.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
    let x0 = ((f64::from(minx) * w).floor() as i64).max(0);
    let x1 = ((f64::from(maxx) * w).ceil() as i64).min(w as i64);
    let y0 = ((f64::from(miny) * h).floor() as i64).max(0);
    let y1 = ((f64::from(maxy) * h).ceil() as i64).min(h as i64);
    let edge = |a: [f32; 2], b: [f32; 2], p: [f64; 2]| -> f64 {
        (p[0] - f64::from(a[0])) * f64::from(b[1] - a[1])
            - (p[1] - f64::from(a[1])) * f64::from(b[0] - a[0])
    };
    for y in y0..y1 {
        for x in x0..x1 {
            let p = [(x as f64 + 0.5) / w, (y as f64 + 0.5) / h];
            let (d0, d1, d2) = (
                edge(uv[1], uv[2], p),
                edge(uv[2], uv[0], p),
                edge(uv[0], uv[1], p),
            );
            let inside =
                (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0);
            if inside {
                mask[(y as u32 * w as u32 + x as u32) as usize] = id;
            }
        }
    }
}

/// Bake slots + Color-ID mask into a GLB. Returns the new GLB bytes and the
/// slot table that was stored in its asset extras.
pub fn bake(glb_bytes: &[u8], opts: &BakeOptions) -> Result<(Vec<u8>, SlotTable)> {
    let mut glb = parse_glb(glb_bytes)?;
    let slots = derive_slots(&glb, opts)?;
    let probe = SlotTable {
        version: TABLE_VERSION,
        mask_image: 0,
        mask_texture: 0,
        mask_size: [0, 0],
        slots: slots.clone(),
    };
    probe.validate()?;

    let mask_size = if let Some(s) = opts.mask_size {
        s
    } else if let Some(tex) = material_base_texture(&glb, slots[0].material)? {
        let (w, h) = png_size(texture_image_bytes(&glb, tex)?)?;
        [w, h]
    } else {
        [DEFAULT_MASK_SIZE, DEFAULT_MASK_SIZE]
    };
    let [mw, mh] = mask_size;
    if mw == 0 || mh == 0 {
        return Err(MatslotError::SlotMismatch(
            "mask size has a zero dimension".into(),
        ));
    }
    let mut mask = vec![[0u8; 4]; (mw * mh) as usize];
    let slot_by_material: BTreeMap<usize, &Slot> = slots.iter().map(|s| (s.material, s)).collect();
    let mut painted: BTreeMap<usize, bool> = BTreeMap::new();
    {
        let meshes = arr(&glb.json, "meshes")?.clone();
        for mesh in &meshes {
            let prims = mesh
                .get("primitives")
                .and_then(Value::as_array)
                .ok_or(MatslotError::Missing("mesh primitives"))?;
            for prim in prims {
                let Some(material) = prim.get("material").and_then(Value::as_u64) else {
                    continue;
                };
                let Some(slot) = slot_by_material.get(&(material as usize)) else {
                    continue;
                };
                let attrs = prim
                    .get("attributes")
                    .ok_or(MatslotError::Missing("primitive attributes"))?;
                let uv_acc = attrs
                    .get("TEXCOORD_0")
                    .and_then(Value::as_u64)
                    .ok_or(MatslotError::Missing("TEXCOORD_0 on a slot primitive"))?
                    as usize;
                if attrs.get("POSITION").is_none() {
                    return Err(MatslotError::Missing("POSITION on a slot primitive"));
                }
                let uvs = read_accessor_f32(&glb, uv_acc)?;
                let indices = match prim.get("indices").and_then(Value::as_u64) {
                    Some(i) => read_indices(&glb, i as usize)?,
                    None => (0..uvs.len() as u32).collect(),
                };
                if indices.len() % 3 != 0 {
                    return Err(MatslotError::SlotMismatch(
                        "index count is not a multiple of 3".into(),
                    ));
                }
                for tri in indices.chunks_exact(3) {
                    let mut tuv = [[0f32; 2]; 3];
                    for (k, &vi) in tri.iter().enumerate() {
                        let uv = uvs
                            .get(vi as usize)
                            .ok_or(MatslotError::Truncated("vertex index"))?;
                        if uv.len() < 2 {
                            return Err(MatslotError::SlotMismatch(
                                "TEXCOORD_0 element is not VEC2".into(),
                            ));
                        }
                        tuv[k] = [uv[0], uv[1]];
                    }
                    rasterize_triangle(&mut mask, mw, mh, tuv, slot.id);
                }
                painted.insert(slot.material, true);
            }
        }
    }
    for s in &slots {
        if !painted.get(&s.material).copied().unwrap_or(false) {
            return Err(MatslotError::SlotMismatch(format!(
                "slot {} (material {}) has no mesh primitive",
                s.name, s.material
            )));
        }
    }
    let mask_png = encode_png_rgba(mw, mh, &mask)?;
    let (mask_image, mask_texture) = append_png_texture(&mut glb, &mask_png)?;
    let table = SlotTable {
        version: TABLE_VERSION,
        mask_image,
        mask_texture,
        mask_size,
        slots,
    };
    table.validate()?;
    let asset = glb
        .json
        .get_mut("asset")
        .and_then(Value::as_object_mut)
        .ok_or(MatslotError::Missing("asset object"))?;
    let extras = asset.entry("extras").or_insert_with(|| json!({}));
    let extras = extras
        .as_object_mut()
        .ok_or(MatslotError::Missing("asset extras object"))?;
    extras.insert(EXTRAS_KEY.to_string(), serde_json::to_value(&table)?);
    let out = assemble_glb(&glb)?;
    Ok((out, table))
}

/// Read the slot table stored by [`bake`].
pub fn slot_table(glb: &Glb) -> Result<SlotTable> {
    let raw = glb
        .json
        .get("asset")
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get(EXTRAS_KEY))
        .ok_or(MatslotError::NoSlotTable)?;
    let table: SlotTable = serde_json::from_value(raw.clone())?;
    table.validate()?;
    Ok(table)
}

// ---------- Recolor ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecolorPath {
    Texture,
    BaseColorFactor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlotRecolor {
    pub name: String,
    pub path: RecolorPath,
    /// Texels whose value actually changed (0 on the factor path).
    pub texels_changed: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecolorReport {
    pub slots: Vec<SlotRecolor>,
}

/// Recolor a baked GLB. Returns the new GLB bytes and a per-slot report.
/// The input is untouched; recolored textures are appended as new images.
pub fn recolor(
    glb_bytes: &[u8],
    tints: &BTreeMap<String, [f32; 3]>,
) -> Result<(Vec<u8>, RecolorReport)> {
    if tints.is_empty() {
        return Err(MatslotError::EmptyRecolor);
    }
    let mut glb = parse_glb(glb_bytes)?;
    let table = slot_table(&glb)?;
    for name in tints.keys() {
        table.slot(name)?; // fail closed on unknown slots before writing anything
    }
    let (mw, mh, mask) = {
        let images = arr(&glb.json, "images")?;
        let im = images
            .get(table.mask_image)
            .ok_or(MatslotError::Missing("mask image"))?;
        let view = idx(im, "bufferView")?;
        decode_png_rgba(view_bytes(&glb, view)?)?
    };
    if [mw, mh] != table.mask_size {
        return Err(MatslotError::SlotMismatch(format!(
            "mask image is {mw}x{mh}, table says {}x{}",
            table.mask_size[0], table.mask_size[1]
        )));
    }
    let mut report = RecolorReport { slots: Vec::new() };
    for (name, tint) in tints {
        let slot = table.slot(name)?.clone();
        let has_texture = material_base_texture(&glb, slot.material)?;
        match has_texture {
            Some(tex) => {
                let (tw, th, pixels) = decode_png_rgba(texture_image_bytes(&glb, tex)?)?;
                let mut changed = 0usize;
                let mut out_px = pixels.clone();
                for y in 0..th {
                    for x in 0..tw {
                        let mx = (u64::from(x) * u64::from(mw) / u64::from(tw)) as u32;
                        let my = (u64::from(y) * u64::from(mh) / u64::from(th)) as u32;
                        let m = mask[(my * mw + mx) as usize];
                        if m[0] == slot.id[0] && m[1] == slot.id[1] && m[2] == slot.id[2] {
                            let i = (y * tw + x) as usize;
                            let new = tint_pixel(pixels[i], *tint);
                            if new != pixels[i] {
                                changed += 1;
                            }
                            out_px[i] = new;
                        }
                    }
                }
                let png = encode_png_rgba(tw, th, &out_px)?;
                let (_, new_tex) = append_png_texture(&mut glb, &png)?;
                let materials = glb
                    .json
                    .get_mut("materials")
                    .and_then(Value::as_array_mut)
                    .ok_or(MatslotError::Missing("materials array"))?;
                let mat = materials
                    .get_mut(slot.material)
                    .ok_or(MatslotError::Missing("material"))?;
                mat["pbrMetallicRoughness"]["baseColorTexture"]["index"] = json!(new_tex);
                report.slots.push(SlotRecolor {
                    name: name.clone(),
                    path: RecolorPath::Texture,
                    texels_changed: changed,
                });
            }
            None => {
                let materials = glb
                    .json
                    .get_mut("materials")
                    .and_then(Value::as_array_mut)
                    .ok_or(MatslotError::Missing("materials array"))?;
                let mat = materials
                    .get_mut(slot.material)
                    .ok_or(MatslotError::Missing("material"))?;
                let pbr = mat
                    .get_mut("pbrMetallicRoughness")
                    .ok_or(MatslotError::Missing("pbrMetallicRoughness"))?;
                let factor = pbr
                    .get("baseColorFactor")
                    .cloned()
                    .unwrap_or_else(|| json!([1.0, 1.0, 1.0, 1.0]));
                let f = factor.as_array().ok_or(MatslotError::SlotMismatch(
                    "baseColorFactor is not an array".into(),
                ))?;
                if f.len() != 4 {
                    return Err(MatslotError::SlotMismatch(
                        "baseColorFactor does not have 4 channels".into(),
                    ));
                }
                let mut nf = [0f64; 4];
                for c in 0..4 {
                    nf[c] = f[c].as_f64().ok_or(MatslotError::SlotMismatch(
                        "baseColorFactor channel is not a number".into(),
                    ))?;
                }
                for c in 0..3 {
                    nf[c] *= f64::from(tint[c]);
                }
                pbr["baseColorFactor"] = json!(nf);
                report.slots.push(SlotRecolor {
                    name: name.clone(),
                    path: RecolorPath::BaseColorFactor,
                    texels_changed: 0,
                });
            }
        }
    }
    Ok((assemble_glb(&glb)?, report))
}

// ---------- Tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(bin: &mut Vec<u8>, bytes: &[u8]) -> (usize, usize) {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(bytes);
        (off, bytes.len())
    }

    fn f32s(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|f| f.to_le_bytes()).collect()
    }
    fn u16s(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    /// Two quads side by side in UV space: mat_red covers u in [0, 0.5),
    /// mat_blue covers u in [0.5, 1]. Each has its own 8x8 solid texture.
    fn fixture(named: bool) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let pos_a = f32s(&[
            -1.0, -1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, -1.0, 1.0, 0.0,
        ]);
        let uv_a = f32s(&[0.0, 0.0, 0.5, 0.0, 0.5, 1.0, 0.0, 1.0]);
        let idx_a = u16s(&[0, 1, 2, 0, 2, 3]);
        let pos_b = f32s(&[0.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0]);
        let uv_b = f32s(&[0.5, 0.0, 1.0, 0.0, 1.0, 1.0, 0.5, 1.0]);
        let idx_b = u16s(&[0, 1, 2, 0, 2, 3]);
        let img_a = encode_png_rgba(8, 8, &vec![[200, 100, 50, 255]; 64]).expect("png a");
        let img_b = encode_png_rgba(8, 8, &vec![[10, 20, 30, 255]; 64]).expect("png b");
        let segs = [&pos_a, &uv_a, &idx_a, &pos_b, &uv_b, &idx_b, &img_a, &img_b];
        let mut views = Vec::new();
        for s in segs {
            let (off, len) = seg(&mut bin, s);
            views.push((off, len));
        }
        let view =
            |i: usize| json!({"buffer": 0, "byteOffset": views[i].0, "byteLength": views[i].1});
        let (red, blue) = if named {
            ("mat_red", "mat_blue")
        } else {
            ("red", "blue")
        };
        let js = json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": views.iter().map(|_| Value::Null).collect::<Vec<_>>(),
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2"},
                {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"},
                {"bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC3"},
                {"bufferView": 4, "componentType": 5126, "count": 4, "type": "VEC2"},
                {"bufferView": 5, "componentType": 5123, "count": 6, "type": "SCALAR"}
            ],
            "images": [
                {"bufferView": 6, "mimeType": "image/png"},
                {"bufferView": 7, "mimeType": "image/png"}
            ],
            "textures": [{"source": 0}, {"source": 1}],
            "materials": [
                {"name": red, "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
                {"name": blue, "pbrMetallicRoughness": {"baseColorTexture": {"index": 1}}}
            ],
            "meshes": [{"primitives": [
                {"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "indices": 2, "material": 0},
                {"attributes": {"POSITION": 3, "TEXCOORD_0": 4}, "indices": 5, "material": 1}
            ]}]
        });
        let mut js = js;
        js["bufferViews"] = Value::Array((0..8).map(view).collect());
        assemble_glb(&Glb { json: js, bin }).expect("fixture glb")
    }

    fn baked() -> (Vec<u8>, SlotTable) {
        bake(&fixture(true), &BakeOptions::default()).expect("bake")
    }

    #[test]
    fn slot_table_round_trip_and_ids_unique() {
        let (bytes, table) = baked();
        assert_eq!(table.slots.len(), 2);
        assert_eq!(table.slots[0].name, "mat_red");
        assert_eq!(table.slots[1].name, "mat_blue");
        assert_ne!(table.slots[0].id, table.slots[1].id);
        assert_ne!(table.slots[0].id, [0, 0, 0, 0]);
        let parsed = parse_glb(&bytes).expect("parse");
        assert_eq!(slot_table(&parsed).expect("table"), table);
    }

    #[test]
    fn mask_ids_match_slot_regions() {
        let (bytes, table) = baked();
        let glb = parse_glb(&bytes).expect("parse");
        let raw = texture_image_bytes(&glb, table.mask_texture)
            .expect("mask bytes")
            .to_vec();
        let (w, h, px) = decode_png_rgba(&raw).expect("mask png");
        assert_eq!((w, h), (8, 8));
        for y in 0..8usize {
            for x in 0..8usize {
                let want = if x < 4 {
                    table.slots[0].id
                } else {
                    table.slots[1].id
                };
                assert_eq!(px[y * 8 + x], want, "mask texel {x},{y}");
            }
        }
    }

    #[test]
    fn explicit_assignment_api() {
        let opts = BakeOptions {
            explicit: vec![(1, "mat_chosen".to_string())],
            mask_size: Some([4, 4]),
        };
        let (_, table) = bake(&fixture(false), &opts).expect("bake explicit");
        assert_eq!(table.slots.len(), 1);
        assert_eq!(table.slots[0].name, "mat_chosen");
        assert_eq!(table.slots[0].material, 1);
        assert_eq!(table.mask_size, [4, 4]);
    }

    #[test]
    fn tint_math_multiplies_and_preserves_alpha() {
        assert_eq!(
            tint_pixel([200, 100, 50, 128], [0.5, 1.0, 0.0]),
            [100, 100, 0, 128]
        );
        assert_eq!(
            tint_pixel([200, 100, 50, 255], [2.0, 1.0, 1.0]),
            [255, 100, 50, 255]
        );
        assert_eq!(
            tint_pixel([200, 100, 50, 255], [1.0, 1.0, 1.0]),
            [200, 100, 50, 255]
        );
    }

    #[test]
    fn tint_uniforms_carry_id_and_tint() {
        let (_, table) = baked();
        let mut tints = BTreeMap::new();
        tints.insert("mat_blue".to_string(), [0.0, 0.5, 1.0]);
        let u = tint_uniforms(&table, &tints).expect("uniforms");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].tint, [0.0, 0.5, 1.0]);
        assert_eq!(u[0].id_rgba[0], f32::from(table.slots[1].id[0]) / 255.0);
    }

    #[test]
    fn recolor_is_pixel_exact_and_scoped_to_the_slot() {
        let (bytes, _) = baked();
        let before = bytes.clone();
        let mut tints = BTreeMap::new();
        tints.insert("mat_red".to_string(), [0.5, 1.0, 0.0]);
        let (out, report) = recolor(&bytes, &tints).expect("recolor");
        assert_eq!(bytes, before, "input bytes must be untouched");
        assert_eq!(report.slots.len(), 1);
        assert_eq!(report.slots[0].path, RecolorPath::Texture);
        // mat_red's 8x8 texture: mask ID covers the left half -> 32 texels.
        assert_eq!(report.slots[0].texels_changed, 32);
        let glb = parse_glb(&out).expect("parse out");
        let tex0 = material_base_texture(&glb, 0).expect("tex").expect("some");
        let (_, _, px) =
            decode_png_rgba(texture_image_bytes(&glb, tex0).expect("img")).expect("decode");
        for y in 0..8usize {
            for x in 0..8usize {
                let want = if x < 4 {
                    [100, 100, 0, 255]
                } else {
                    [200, 100, 50, 255]
                };
                assert_eq!(px[y * 8 + x], want, "red texel {x},{y}");
            }
        }
        // The other slot's texture is byte-identical in content.
        let tex1 = material_base_texture(&glb, 1).expect("tex").expect("some");
        let (_, _, px1) =
            decode_png_rgba(texture_image_bytes(&glb, tex1).expect("img")).expect("decode");
        assert!(px1.iter().all(|p| *p == [10, 20, 30, 255]));
    }

    #[test]
    fn recolor_factor_path_for_textureless_material() {
        let (bytes, _) = baked();
        let mut glb = parse_glb(&bytes).expect("parse");
        glb.json["materials"][1]["pbrMetallicRoughness"] =
            json!({"baseColorFactor": [0.2, 0.4, 0.6, 1.0]});
        let stripped = assemble_glb(&glb).expect("assemble");
        let mut tints = BTreeMap::new();
        tints.insert("mat_blue".to_string(), [0.5, 0.5, 0.5]);
        let (out, report) = recolor(&stripped, &tints).expect("recolor factor");
        assert_eq!(report.slots[0].path, RecolorPath::BaseColorFactor);
        let glb2 = parse_glb(&out).expect("parse");
        let f = glb2.json["materials"][1]["pbrMetallicRoughness"]["baseColorFactor"].clone();
        assert_eq!(f, json!([0.1, 0.2, 0.3, 1.0]));
    }

    // --- adversarial half: fail closed with named errors, never panic ---

    #[test]
    fn adversarial_bad_magic_and_truncation() {
        assert!(matches!(
            parse_glb(b"nope............"),
            Err(MatslotError::BadMagic)
        ));
        assert!(matches!(parse_glb(b"gl"), Err(MatslotError::Truncated(_))));
        let good = fixture(true);
        assert!(parse_glb(&good[..good.len() / 2]).is_err());
    }

    #[test]
    fn adversarial_unknown_slot_fails_closed() {
        let (bytes, _) = baked();
        let mut tints = BTreeMap::new();
        tints.insert("mat_nope".to_string(), [1.0, 0.0, 0.0]);
        assert!(matches!(
            recolor(&bytes, &tints),
            Err(MatslotError::UnknownSlot(_))
        ));
        assert!(matches!(
            tint_uniforms(&baked().1, &tints),
            Err(MatslotError::UnknownSlot(_))
        ));
    }

    #[test]
    fn adversarial_recolor_without_bake_and_bake_without_slots() {
        let mut tints = BTreeMap::new();
        tints.insert("mat_red".to_string(), [1.0, 0.0, 0.0]);
        assert!(matches!(
            recolor(&fixture(true), &tints),
            Err(MatslotError::NoSlotTable)
        ));
        assert!(matches!(
            bake(&fixture(false), &BakeOptions::default()),
            Err(MatslotError::NoSlots)
        ));
        assert!(matches!(
            recolor(&baked().0, &BTreeMap::new()),
            Err(MatslotError::EmptyRecolor)
        ));
    }

    #[test]
    fn adversarial_mask_slot_mismatch_is_named() {
        let (bytes, _) = baked();
        let mut glb = parse_glb(&bytes).expect("parse");
        glb.json["asset"]["extras"][EXTRAS_KEY]["mask_size"] = json!([99, 99]);
        let broken = assemble_glb(&glb).expect("assemble");
        let mut tints = BTreeMap::new();
        tints.insert("mat_red".to_string(), [1.0, 0.0, 0.0]);
        assert!(matches!(
            recolor(&broken, &tints),
            Err(MatslotError::SlotMismatch(_))
        ));
    }

    #[test]
    fn adversarial_duplicate_explicit_assignment() {
        let opts = BakeOptions {
            explicit: vec![(0, "mat_a".to_string()), (0, "mat_b".to_string())],
            mask_size: None,
        };
        assert!(matches!(
            bake(&fixture(true), &opts),
            Err(MatslotError::SlotMismatch(_))
        ));
    }
}
