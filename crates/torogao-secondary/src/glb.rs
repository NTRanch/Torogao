//! Minimal, fail-closed GLB (glTF 2.0 binary) container access for
//! the secondary authoring route. Every length is checked before
//! use; encodings this crate does not decode are refused by name.
//! Serialisation is append-only at the BIN level: the original BIN
//! bytes are kept as an exact prefix and new buffer data is only
//! ever appended, so every original accessor's bytes are provably
//! unchanged in the candidate.

use serde_json::Value;

use crate::error::{Result, SecondaryError};

pub const GLB_BYTES_MAX: usize = 512 * 1024 * 1024;

const GLB_MAGIC: u32 = 0x4654_6C67;
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

#[derive(Debug, Clone)]
pub struct GlbDocument {
    pub json: Value,
    pub bin: Vec<u8>,
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| SecondaryError::Glb {
            detail: "truncated chunk header".to_string(),
        })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

impl GlbDocument {
    pub fn parse(bytes: &[u8]) -> Result<GlbDocument> {
        if bytes.len() > GLB_BYTES_MAX {
            return Err(SecondaryError::Glb {
                detail: format!("GLB is {} bytes, over the {GLB_BYTES_MAX} cap", bytes.len()),
            });
        }
        if bytes.len() < 12
            || read_u32(bytes, 0)? != GLB_MAGIC
            || read_u32(bytes, 4)? != GLB_VERSION
        {
            return Err(SecondaryError::Glb {
                detail: "bad GLB magic or version".to_string(),
            });
        }
        if read_u32(bytes, 8)? as usize != bytes.len() {
            return Err(SecondaryError::Glb {
                detail: "declared length disagrees with actual length".to_string(),
            });
        }
        let mut offset = 12usize;
        let mut json: Option<Value> = None;
        let mut bin: Vec<u8> = Vec::new();
        while offset < bytes.len() {
            let chunk_len = read_u32(bytes, offset)? as usize;
            let chunk_type = read_u32(bytes, offset + 4)?;
            let start = offset + 8;
            let data = bytes
                .get(start..start + chunk_len)
                .ok_or_else(|| SecondaryError::Glb {
                    detail: "chunk overruns file".to_string(),
                })?;
            match chunk_type {
                CHUNK_JSON => {
                    if json.is_some() {
                        return Err(SecondaryError::Glb {
                            detail: "two JSON chunks".to_string(),
                        });
                    }
                    let text = std::str::from_utf8(data).map_err(|_| SecondaryError::Glb {
                        detail: "JSON chunk is not UTF-8".to_string(),
                    })?;
                    json = Some(serde_json::from_str(text).map_err(|e| SecondaryError::Glb {
                        detail: format!("JSON chunk does not parse: {e}"),
                    })?);
                }
                CHUNK_BIN => bin = data.to_vec(),
                _ => {}
            }
            offset = start + chunk_len;
        }
        let json = json.ok_or_else(|| SecondaryError::Glb {
            detail: "no JSON chunk".to_string(),
        })?;
        Ok(GlbDocument { json, bin })
    }

    /// Serialise: JSON chunk (serde_json over the document value;
    /// the workspace serde_json map is key-sorted, so the output is
    /// deterministic), BIN chunk as held. Both chunks 4-padded.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut json_bytes = serde_json::to_vec(&self.json).expect("document serialises");
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let mut bin_bytes = self.bin.clone();
        while bin_bytes.len() % 4 != 0 {
            bin_bytes.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        out.extend_from_slice(&GLB_VERSION.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        out.extend_from_slice(&bin_bytes);
        out
    }

    /// Append raw bytes to the BIN chunk (4-aligned start) and add a
    /// bufferView for them; returns the bufferView index. Also grows
    /// buffers[0].byteLength to cover the (unpadded) data end.
    pub fn append_bin(&mut self, data: &[u8]) -> Result<usize> {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(data);
        let root = self
            .json
            .as_object_mut()
            .ok_or_else(|| SecondaryError::Glb {
                detail: "JSON root is not an object".to_string(),
            })?;
        let views = root
            .get_mut("bufferViews")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| SecondaryError::Glb {
                detail: "no bufferViews array".to_string(),
            })?;
        views
            .push(serde_json::json!({"buffer": 0, "byteOffset": offset, "byteLength": data.len()}));
        let view_index = views.len() - 1;
        let buffers = root
            .get_mut("buffers")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| SecondaryError::Glb {
                detail: "no buffers array".to_string(),
            })?;
        buffers[0]["byteLength"] = serde_json::json!(self.bin.len());
        Ok(view_index)
    }

    /// Add an accessor over an existing bufferView; returns its index.
    pub fn add_accessor(
        &mut self,
        buffer_view: usize,
        component_type: u32,
        ty: &str,
        count: usize,
    ) -> Result<usize> {
        let root = self
            .json
            .as_object_mut()
            .ok_or_else(|| SecondaryError::Glb {
                detail: "JSON root is not an object".to_string(),
            })?;
        let accessors = root
            .get_mut("accessors")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| SecondaryError::Glb {
                detail: "no accessors array".to_string(),
            })?;
        accessors.push(serde_json::json!({
            "bufferView": buffer_view, "componentType": component_type, "type": ty, "count": count
        }));
        Ok(accessors.len() - 1)
    }
}

/// Byte range of an accessor inside the BIN chunk. Refuses sparse
/// accessors and strided bufferViews by name: this route does not
/// decode them, and the rig of record carries neither in the
/// attributes it rewrites.
pub fn accessor_range(
    doc: &GlbDocument,
    accessor_index: usize,
) -> Result<(usize, usize, u32, String, usize)> {
    let accessor = &doc.json["accessors"][accessor_index];
    if accessor.get("sparse").is_some() {
        return Err(SecondaryError::Glb {
            detail: format!("accessor {accessor_index} is sparse; refused"),
        });
    }
    let view_index = accessor["bufferView"]
        .as_u64()
        .ok_or_else(|| SecondaryError::Glb {
            detail: format!("accessor {accessor_index} has no bufferView"),
        })? as usize;
    let view = &doc.json["bufferViews"][view_index];
    if view.get("byteStride").is_some() {
        return Err(SecondaryError::Glb {
            detail: format!("bufferView {view_index} is strided; refused"),
        });
    }
    let component_type = accessor["componentType"].as_u64().unwrap_or(0) as u32;
    let ty = accessor["type"].as_str().unwrap_or("").to_string();
    let count = accessor["count"].as_u64().unwrap_or(0) as usize;
    let comp_size = match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => {
            return Err(SecondaryError::Glb {
                detail: format!("componentType {other} not decoded"),
            });
        }
    };
    let n_comp = match ty.as_str() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        other => {
            return Err(SecondaryError::Glb {
                detail: format!("accessor type {other} not decoded"),
            });
        }
    };
    let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize
        + accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
    let len = count * n_comp * comp_size;
    if offset + len > doc.bin.len() {
        return Err(SecondaryError::Glb {
            detail: format!("accessor {accessor_index} overruns BIN chunk"),
        });
    }
    Ok((offset, len, component_type, ty, count))
}

pub fn read_f32s(doc: &GlbDocument, accessor_index: usize) -> Result<Vec<f32>> {
    let (offset, len, ct, _, _) = accessor_range(doc, accessor_index)?;
    if ct != 5126 {
        return Err(SecondaryError::Glb {
            detail: format!("accessor {accessor_index} is not f32"),
        });
    }
    Ok(doc.bin[offset..offset + len]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect())
}

/// Read an integer accessor (u8 or u16) as u32 values.
pub fn read_ints(doc: &GlbDocument, accessor_index: usize) -> Result<Vec<u32>> {
    let (offset, len, ct, _, _) = accessor_range(doc, accessor_index)?;
    match ct {
        5121 => Ok(doc.bin[offset..offset + len]
            .iter()
            .map(|b| *b as u32)
            .collect()),
        5123 => Ok(doc.bin[offset..offset + len]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]) as u32)
            .collect()),
        other => Err(SecondaryError::Glb {
            detail: format!(
                "accessor {accessor_index} componentType {other} is not an integer joint type"
            ),
        }),
    }
}

pub fn f32_bytes(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 4);
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn int_bytes(values: &[u32], component_type: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for v in values {
        match component_type {
            5121 => out.push(*v as u8),
            5123 => out.extend_from_slice(&(*v as u16).to_le_bytes()),
            _ => unreachable!(),
        }
    }
    out
}
