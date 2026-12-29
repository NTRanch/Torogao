//! GLB container handling, mirroring the Python tools' own
//! reads: the JSON chunk length at byte 12, the JSON text right
//! after its chunk header, and the BIN chunk length read from
//! the header that follows the JSON chunk (the chunk type tags
//! are not inspected, exactly as in the Python). Serialisation
//! pads the JSON chunk with spaces to a 4-byte boundary and
//! recomputes the total length, again as the Python does.

use crate::T2aError;
use crate::pyjson::{self, JVal};

fn read_u32le(bytes: &[u8], offset: usize) -> Result<u32, T2aError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| T2aError::Malformed(format!("GLB truncated at byte {offset}")))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// A parsed GLB: the glTF document as an ordered JSON value
/// plus the raw BIN chunk bytes.
pub struct Glb {
    pub gltf: JVal,
    pub bin: Vec<u8>,
}

pub fn parse_glb(raw: &[u8]) -> Result<Glb, T2aError> {
    if raw.get(0..4) != Some(b"glTF".as_slice()) {
        return Err(T2aError::Malformed("not a GLB (bad magic)".to_string()));
    }
    let json_len = read_u32le(raw, 12)? as usize;
    let json_start = 20usize;
    let json_end = json_start
        .checked_add(json_len)
        .ok_or_else(|| T2aError::Malformed("GLB JSON chunk length overflows".to_string()))?;
    let json_bytes = raw
        .get(json_start..json_end)
        .ok_or_else(|| T2aError::Malformed("GLB JSON chunk extends past the file".to_string()))?;
    let json_text = std::str::from_utf8(json_bytes)
        .map_err(|_| T2aError::Malformed("GLB JSON chunk is not UTF-8".to_string()))?;
    let gltf = pyjson::parse(json_text)?;
    let bin_off = json_end;
    let bin_len = read_u32le(raw, bin_off)? as usize;
    let bin_start = bin_off + 8;
    let bin_end = bin_start
        .checked_add(bin_len)
        .ok_or_else(|| T2aError::Malformed("GLB BIN chunk length overflows".to_string()))?;
    let bin = raw
        .get(bin_start..bin_end)
        .ok_or_else(|| T2aError::Malformed("GLB BIN chunk extends past the file".to_string()))?
        .to_vec();
    Ok(Glb { gltf, bin })
}

/// Serialise: `json.dumps(gltf, separators=(",", ":"))`, space
/// padding to a 4-byte boundary, then the two chunks with the
/// recomputed total length.
pub fn write_glb(gltf: &JVal, bin: &[u8]) -> Vec<u8> {
    let mut json_bytes = pyjson::dump_tight(gltf).into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(bin);
    out
}

/// The byte offset of an accessor's data inside the BIN chunk:
/// its bufferView's `byteOffset` (default 0) plus the
/// accessor's own `byteOffset` (default 0). Mirrors the Python
/// tools, which do not consult `byteStride` (packed data).
pub fn accessor_offset(gltf: &JVal, accessor_index: usize) -> Result<(usize, usize), T2aError> {
    let accessors = gltf
        .get("accessors")
        .and_then(JVal::as_arr)
        .ok_or(T2aError::Missing("accessors"))?;
    let accessor = accessors
        .get(accessor_index)
        .ok_or(T2aError::Missing("accessor"))?;
    let count = accessor
        .get("count")
        .and_then(JVal::as_usize)
        .ok_or(T2aError::Missing("accessor.count"))?;
    let buffer_view_index = accessor
        .get("bufferView")
        .and_then(JVal::as_usize)
        .ok_or(T2aError::Missing("accessor.bufferView"))?;
    let buffer_views = gltf
        .get("bufferViews")
        .and_then(JVal::as_arr)
        .ok_or(T2aError::Missing("bufferViews"))?;
    let buffer_view = buffer_views
        .get(buffer_view_index)
        .ok_or(T2aError::Missing("bufferView"))?;
    let view_offset = buffer_view
        .get("byteOffset")
        .and_then(JVal::as_usize)
        .unwrap_or(0);
    let own_offset = accessor
        .get("byteOffset")
        .and_then(JVal::as_usize)
        .unwrap_or(0);
    Ok((view_offset + own_offset, count))
}

/// Read an accessor as `count` VEC3 f32 triples, widened to
/// f64 — the Python tools' `read_vec3`. An accessor with no
/// `bufferView` (a sparse/zero accessor) reads as zeros.
pub fn read_vec3(
    gltf: &JVal,
    bin: &[u8],
    accessor_index: usize,
) -> Result<Vec<[f64; 3]>, T2aError> {
    let accessors = gltf
        .get("accessors")
        .and_then(JVal::as_arr)
        .ok_or(T2aError::Missing("accessors"))?;
    let accessor = accessors
        .get(accessor_index)
        .ok_or(T2aError::Missing("accessor"))?;
    let count = accessor
        .get("count")
        .and_then(JVal::as_usize)
        .ok_or(T2aError::Missing("accessor.count"))?;
    if accessor.get("bufferView").is_none() {
        return Ok(vec![[0.0; 3]; count]);
    }
    let (offset, _) = accessor_offset(gltf, accessor_index)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = offset + 12 * i;
        let slice = bin.get(at..at + 12).ok_or_else(|| {
            T2aError::Malformed(format!(
                "accessor {accessor_index} data overruns the BIN chunk"
            ))
        })?;
        out.push([
            f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]) as f64,
            f32::from_le_bytes([slice[4], slice[5], slice[6], slice[7]]) as f64,
            f32::from_le_bytes([slice[8], slice[9], slice[10], slice[11]]) as f64,
        ]);
    }
    Ok(out)
}

/// Pack f64 triples as little-endian f32 (CPython
/// `struct.pack("<3f", ...)` per vertex).
pub fn pack_vec3_f32(values: &[[f64; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 12);
    for v in values {
        for component in v {
            out.extend_from_slice(&(*component as f32).to_le_bytes());
        }
    }
    out
}

/// Pack one f64 triple as little-endian f32 (the proof
/// driver's trajectory feed unit).
pub fn pack_one_vec3_f32(v: [f64; 3]) -> [u8; 12] {
    let mut out = [0u8; 12];
    for (k, component) in v.iter().enumerate() {
        out[k * 4..k * 4 + 4].copy_from_slice(&(*component as f32).to_le_bytes());
    }
    out
}
