//! Minimal, fail-closed GLB (glTF 2.0 binary) container access.
//!
//! The crate reads generated/captured GLBs — untrusted input — so
//! every length is checked before it is used, every accessor read
//! is bounds-checked against the BIN chunk, and encodings this
//! crate does not decode (non-triangle draw modes at the geometry
//! layer) are refused by name rather than approximated. Sparse
//! accessors ARE decoded (Phase 2: admitted rigs in this estate
//! encode morph targets sparsely) under strict validation —
//! sparse indices must be strictly increasing and inside the
//! accessor's count, or the read refuses. Serialization is
//! byte-deterministic: object keys are sorted explicitly by
//! construction (see `sort_keys`) — serde_json's own map
//! ordering is a feature-dependent default and is not relied
//! on — the JSON chunk is space-padded and the BIN chunk
//! zero-padded to 4-byte alignment, per the glTF spec.

use serde_json::Value;

use crate::error::{MeshfitError, Result};

/// Whole-file budget for a GLB. Sized to the estate's
/// generator output, not the fixture decode: the pinned
/// TRELLIS.2 1536 HR grid's production decode measured
/// 822,809,148 bytes (prima run record, 2026-12-16) -- the
/// former 512 MiB cap refused that file at parse, which the
/// 2026-12-25 prima intake probe reproduced. This budget
/// keeps ~2.4x headroom over the measurement and matches
/// `generate::OUTPUT_BYTES_MAX`; it still refuses a runaway
/// or wrong file by name, so a hostile or corrupt file
/// cannot force an unbounded allocation.
pub const GLB_BYTES_MAX: usize = 2 * 1024 * 1024 * 1024;
/// JSON chunk budget inside the GLB.
pub const GLB_JSON_BYTES_MAX: usize = 64 * 1024 * 1024;

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

/// A parsed GLB: the JSON document plus the binary chunk bytes.
#[derive(Debug, Clone)]
pub struct GlbDocument {
    /// The glTF JSON document, kept as a value so stages can read
    /// structure (nodes, skins, meshes) without a second schema.
    pub json: Value,
    /// The BIN chunk contents (may be empty for JSON-only GLBs).
    pub bin: Vec<u8>,
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| MeshfitError::GlbContainer {
            detail: "chunk header overflows file".to_string(),
        })?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| MeshfitError::GlbContainer {
            detail: "truncated chunk header".to_string(),
        })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// `value` rebuilt with every object's keys in sorted
/// order, recursively: keys are collected into a BTreeMap
/// and reinserted in that order, so serialisation emits
/// sorted keys whether serde_json's map is BTreeMap-backed
/// or insertion-ordered under its `preserve_order` feature,
/// which workspace feature unification can switch on from
/// another crate.
fn sort_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: serde_json::Map<String, Value> = map
                .iter()
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .map(|(key, val)| (key.clone(), sort_keys(val)))
                .collect();
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_keys).collect()),
        other => other.clone(),
    }
}

impl GlbDocument {
    /// Parse a GLB byte string. Refuses: bad magic, wrong version,
    /// declared length disagreeing with the actual length, missing
    /// or non-first JSON chunk, oversized chunks, invalid UTF-8 or
    /// JSON in the JSON chunk.
    pub fn parse(bytes: &[u8]) -> Result<GlbDocument> {
        if bytes.len() > GLB_BYTES_MAX {
            return Err(MeshfitError::TooLarge {
                what: "GLB file",
                limit: GLB_BYTES_MAX,
                actual: bytes.len(),
            });
        }
        if bytes.len() < 12 {
            return Err(MeshfitError::GlbContainer {
                detail: "shorter than the 12-byte GLB header".to_string(),
            });
        }
        if read_u32(bytes, 0)? != GLB_MAGIC {
            return Err(MeshfitError::GlbContainer {
                detail: "magic is not \"glTF\"".to_string(),
            });
        }
        if read_u32(bytes, 4)? != GLB_VERSION {
            return Err(MeshfitError::GlbContainer {
                detail: "GLB version is not 2".to_string(),
            });
        }
        let declared = read_u32(bytes, 8)? as usize;
        if declared != bytes.len() {
            return Err(MeshfitError::GlbContainer {
                detail: format!("declared length {declared} != actual {}", bytes.len()),
            });
        }
        let mut offset = 12usize;
        let mut json: Option<Value> = None;
        let mut bin: Vec<u8> = Vec::new();
        while offset < bytes.len() {
            let chunk_len = read_u32(bytes, offset)? as usize;
            let chunk_type = read_u32(bytes, offset + 4)?;
            let data_start = offset
                .checked_add(8)
                .ok_or_else(|| MeshfitError::GlbContainer {
                    detail: "chunk offset overflow".to_string(),
                })?;
            let data_end = data_start
                .checked_add(chunk_len)
                .filter(|end| *end <= bytes.len())
                .ok_or_else(|| MeshfitError::GlbContainer {
                    detail: "chunk extends past end of file".to_string(),
                })?;
            let data = &bytes[data_start..data_end];
            match chunk_type {
                CHUNK_JSON => {
                    if json.is_some() || offset != 12 {
                        return Err(MeshfitError::GlbContainer {
                            detail: "JSON chunk must be first and unique".to_string(),
                        });
                    }
                    if chunk_len > GLB_JSON_BYTES_MAX {
                        return Err(MeshfitError::TooLarge {
                            what: "GLB JSON chunk",
                            limit: GLB_JSON_BYTES_MAX,
                            actual: chunk_len,
                        });
                    }
                    let text =
                        std::str::from_utf8(data).map_err(|_| MeshfitError::GlbContainer {
                            detail: "JSON chunk is not UTF-8".to_string(),
                        })?;
                    json = Some(serde_json::from_str(text.trim_end()).map_err(|err| {
                        MeshfitError::GlbContainer {
                            detail: format!("JSON parse: {err}"),
                        }
                    })?);
                }
                CHUNK_BIN => {
                    if !bin.is_empty() {
                        return Err(MeshfitError::GlbContainer {
                            detail: "duplicate BIN chunk".to_string(),
                        });
                    }
                    bin = data.to_vec();
                }
                _ => {
                    return Err(MeshfitError::GlbContainer {
                        detail: format!("unknown chunk type {chunk_type:#010x}"),
                    });
                }
            }
            offset = data_end;
        }
        let json = json.ok_or_else(|| MeshfitError::GlbContainer {
            detail: "no JSON chunk".to_string(),
        })?;
        Ok(GlbDocument { json, bin })
    }

    /// Serialize deterministically. The same document always
    /// produces the same bytes — the M5 twin-run gate relies on
    /// it. Keys are sorted by construction (`sort_keys`), so
    /// the bytes do not depend on the build's serde_json
    /// feature set.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut json_bytes =
            serde_json::to_vec(&sort_keys(&self.json)).expect("document serializes");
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

    fn accessor(&self, index: usize) -> Result<&Value> {
        self.json
            .get("accessors")
            .and_then(Value::as_array)
            .and_then(|list| list.get(index))
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: format!("accessor {index} missing"),
            })
    }

    /// Element count declared by an accessor.
    pub fn accessor_count(&self, index: usize) -> Result<usize> {
        let accessor = self.accessor(index)?;
        accessor
            .get("count")
            .and_then(Value::as_u64)
            .map(|count| count as usize)
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: format!("accessor {index} has no count"),
            })
    }

    /// Raw decoded components of an accessor as f32, row-major,
    /// `count * components` long. Integer component types are
    /// converted by value (NOT normalized — callers that need
    /// normalized weights use [`Self::accessor_weights`]).
    pub fn accessor_f32(&self, index: usize) -> Result<Vec<f32>> {
        let raw = self.accessor_raw(index)?;
        let mut out = Vec::with_capacity(raw.values.len());
        for value in &raw.values {
            out.push(value.as_f32());
        }
        Ok(out)
    }

    /// Decode an accessor as VEC3 f32 rows.
    pub fn accessor_vec3(&self, index: usize) -> Result<Vec<[f32; 3]>> {
        let flat = self.accessor_f32(index)?;
        if flat.len() % 3 != 0 {
            return Err(MeshfitError::GlbStructure {
                detail: format!("accessor {index} component count not divisible by 3"),
            });
        }
        Ok(flat.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
    }

    /// Decode an index accessor to u32 (u8/u16/u32 sources).
    pub fn accessor_indices(&self, index: usize) -> Result<Vec<u32>> {
        let raw = self.accessor_raw(index)?;
        let mut out = Vec::with_capacity(raw.values.len());
        for value in &raw.values {
            out.push(value.as_u32()?);
        }
        Ok(out)
    }

    /// Decode a JOINTS_0 accessor to u16 rows of 4.
    pub fn accessor_joints(&self, index: usize) -> Result<Vec<[u16; 4]>> {
        let raw = self.accessor_raw(index)?;
        if raw.components != 4 {
            return Err(MeshfitError::GlbStructure {
                detail: format!("accessor {index} is not VEC4"),
            });
        }
        let mut out = Vec::with_capacity(raw.values.len() / 4);
        for row in raw.values.chunks_exact(4) {
            out.push([
                row[0].as_u16()?,
                row[1].as_u16()?,
                row[2].as_u16()?,
                row[3].as_u16()?,
            ]);
        }
        Ok(out)
    }

    /// Decode a WEIGHTS_0 accessor to f32 rows of 4, applying the
    /// glTF normalization rule for integer component types.
    pub fn accessor_weights(&self, index: usize) -> Result<Vec<[f32; 4]>> {
        let raw = self.accessor_raw(index)?;
        if raw.components != 4 {
            return Err(MeshfitError::GlbStructure {
                detail: format!("accessor {index} is not VEC4"),
            });
        }
        let mut out = Vec::with_capacity(raw.values.len() / 4);
        for row in raw.values.chunks_exact(4) {
            out.push([
                row[0].as_normalized_f32(),
                row[1].as_normalized_f32(),
                row[2].as_normalized_f32(),
                row[3].as_normalized_f32(),
            ]);
        }
        Ok(out)
    }

    fn accessor_raw(&self, index: usize) -> Result<RawAccessor> {
        let accessor = self.accessor(index)?;
        let component_type = accessor
            .get("componentType")
            .and_then(Value::as_u64)
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: format!("accessor {index} has no componentType"),
            })?;
        let type_name = accessor
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: format!("accessor {index} has no type"),
            })?;
        let components = match type_name {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => {
                return Err(MeshfitError::UnsupportedAccessor {
                    detail: format!("accessor type {other}"),
                });
            }
        };
        let count = self.accessor_count(index)?;
        let normalized = accessor
            .get("normalized")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sparse = accessor.get("sparse");
        // Dense base values: from the accessor's bufferView when
        // one is declared; an accessor with no bufferView is
        // legal only as the all-zeros base of a sparse accessor.
        let mut values = match accessor.get("bufferView").and_then(Value::as_u64) {
            Some(view_index) => {
                let byte_offset = accessor
                    .get("byteOffset")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                self.decode_dense(
                    index,
                    view_index as usize,
                    byte_offset,
                    component_type,
                    components,
                    count,
                    normalized,
                )?
            }
            None if sparse.is_some() => {
                let zero = ComponentValue::read(&[0, 0, 0, 0], component_type, normalized)?;
                vec![zero; count * components]
            }
            None => {
                return Err(MeshfitError::GlbStructure {
                    detail: format!("accessor {index} has no bufferView and is not sparse"),
                });
            }
        };
        if let Some(sparse) = sparse {
            self.apply_sparse(
                index,
                sparse,
                component_type,
                components,
                count,
                normalized,
                &mut values,
            )?;
        }
        Ok(RawAccessor { values, components })
    }

    /// Decode `count` tightly-typed elements from one bufferView
    /// of the BIN chunk, honouring the view's declared byteStride.
    /// Every read is bounds-checked against both the view and the
    /// BIN chunk before it happens.
    #[allow(clippy::too_many_arguments)]
    fn decode_dense(
        &self,
        accessor_index: usize,
        view_index: usize,
        byte_offset: usize,
        component_type: u64,
        components: usize,
        count: usize,
        normalized: bool,
    ) -> Result<Vec<ComponentValue>> {
        let view = self
            .json
            .get("bufferViews")
            .and_then(Value::as_array)
            .and_then(|list| list.get(view_index))
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: format!("bufferView {view_index} missing"),
            })?;
        if view.get("buffer").and_then(Value::as_u64) != Some(0) {
            return Err(MeshfitError::UnsupportedAccessor {
                detail: "accessor does not read the BIN chunk (buffer 0)".to_string(),
            });
        }
        let view_offset = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let view_length = view
            .get("byteLength")
            .and_then(Value::as_u64)
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: format!("bufferView {view_index} has no byteLength"),
            })? as usize;
        let component_bytes = component_size(component_type)?;
        let element_bytes = component_bytes * components;
        let stride = view
            .get("byteStride")
            .and_then(Value::as_u64)
            .map(|stride| stride as usize)
            .unwrap_or(element_bytes);
        if stride < element_bytes {
            return Err(MeshfitError::UnsupportedAccessor {
                detail: format!("byteStride {stride} < element size {element_bytes}"),
            });
        }
        let mut values = Vec::with_capacity(count * components);
        for element in 0..count {
            let element_offset = view_offset
                .checked_add(byte_offset)
                .and_then(|base| base.checked_add(element * stride))
                .ok_or_else(|| MeshfitError::GlbContainer {
                    detail: "accessor offset overflow".to_string(),
                })?;
            if element_offset + element_bytes > view_offset + view_length
                || element_offset + element_bytes > self.bin.len()
            {
                return Err(MeshfitError::GlbContainer {
                    detail: format!("accessor {accessor_index} reads past its bufferView"),
                });
            }
            for component in 0..components {
                let at = element_offset + component * component_bytes;
                values.push(ComponentValue::read(
                    &self.bin[at..at + component_bytes],
                    component_type,
                    normalized,
                )?);
            }
        }
        Ok(values)
    }

    /// Apply a sparse accessor's overrides onto its dense base
    /// values (glTF 2.0 §3.6.5). Validation is strict, per the
    /// spec's own requirements: the sparse count must be positive
    /// and no larger than the accessor count, the index component
    /// type must be an unsigned integer type, indices must be
    /// strictly increasing, and every index must address an
    /// element inside the accessor. Any violation refuses the
    /// read — a malformed sparse accessor is never approximated.
    #[allow(clippy::too_many_arguments)]
    fn apply_sparse(
        &self,
        index: usize,
        sparse: &Value,
        component_type: u64,
        components: usize,
        count: usize,
        normalized: bool,
        values: &mut [ComponentValue],
    ) -> Result<()> {
        let refuse = |detail: String| MeshfitError::GlbStructure { detail };
        let sparse_count = sparse
            .get("count")
            .and_then(Value::as_u64)
            .ok_or_else(|| refuse(format!("accessor {index} sparse has no count")))?
            as usize;
        if sparse_count == 0 || sparse_count > count {
            return Err(refuse(format!(
                "accessor {index} sparse count {sparse_count} outside 1..={count}"
            )));
        }
        let indices_spec = sparse
            .get("indices")
            .ok_or_else(|| refuse(format!("accessor {index} sparse has no indices")))?;
        let index_type = indices_spec
            .get("componentType")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                refuse(format!(
                    "accessor {index} sparse indices have no componentType"
                ))
            })?;
        if !matches!(index_type, 5121 | 5123 | 5125) {
            return Err(refuse(format!(
                "accessor {index} sparse indices componentType {index_type} \
                 is not an unsigned integer type"
            )));
        }
        let indices_view = indices_spec
            .get("bufferView")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                refuse(format!(
                    "accessor {index} sparse indices have no bufferView"
                ))
            })? as usize;
        let indices_offset = indices_spec
            .get("byteOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let raw_indices = self.decode_dense(
            index,
            indices_view,
            indices_offset,
            index_type,
            1,
            sparse_count,
            false,
        )?;
        let values_spec = sparse
            .get("values")
            .ok_or_else(|| refuse(format!("accessor {index} sparse has no values")))?;
        let values_view = values_spec
            .get("bufferView")
            .and_then(Value::as_u64)
            .ok_or_else(|| refuse(format!("accessor {index} sparse values have no bufferView")))?
            as usize;
        let values_offset = values_spec
            .get("byteOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let overrides = self.decode_dense(
            index,
            values_view,
            values_offset,
            component_type,
            components,
            sparse_count,
            normalized,
        )?;
        let mut previous: Option<u32> = None;
        for (slot, raw_index) in raw_indices.iter().enumerate() {
            let element = raw_index.as_u32()?;
            if element as usize >= count {
                return Err(refuse(format!(
                    "accessor {index} sparse index {element} outside count {count}"
                )));
            }
            if previous.is_some_and(|prior| element <= prior) {
                return Err(refuse(format!(
                    "accessor {index} sparse indices are not strictly increasing"
                )));
            }
            previous = Some(element);
            let base = element as usize * components;
            values[base..base + components]
                .copy_from_slice(&overrides[slot * components..(slot + 1) * components]);
        }
        Ok(())
    }
}

fn component_size(component_type: u64) -> Result<usize> {
    match component_type {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5125 | 5126 => Ok(4),
        other => Err(MeshfitError::UnsupportedAccessor {
            detail: format!("componentType {other}"),
        }),
    }
}

struct RawAccessor {
    values: Vec<ComponentValue>,
    components: usize,
}

#[derive(Clone, Copy)]
struct ComponentValue {
    bits: u32,
    kind: ComponentKind,
    normalized: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComponentKind {
    I8,
    U8,
    I16,
    U16,
    U32,
    F32,
}

impl ComponentValue {
    fn read(bytes: &[u8], component_type: u64, normalized: bool) -> Result<ComponentValue> {
        let (bits, kind) = match component_type {
            5120 => (
                i8::from_le_bytes([bytes[0]]) as i32 as u32,
                ComponentKind::I8,
            ),
            5121 => (bytes[0] as u32, ComponentKind::U8),
            5122 => (
                i16::from_le_bytes([bytes[0], bytes[1]]) as i32 as u32,
                ComponentKind::I16,
            ),
            5123 => (
                u16::from_le_bytes([bytes[0], bytes[1]]) as u32,
                ComponentKind::U16,
            ),
            5125 => (
                u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                ComponentKind::U32,
            ),
            5126 => (
                f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]).to_bits(),
                ComponentKind::F32,
            ),
            other => {
                return Err(MeshfitError::UnsupportedAccessor {
                    detail: format!("componentType {other}"),
                });
            }
        };
        Ok(ComponentValue {
            bits,
            kind,
            normalized,
        })
    }

    fn as_f32(self) -> f32 {
        match self.kind {
            ComponentKind::F32 => f32::from_bits(self.bits),
            ComponentKind::I8 => self.bits as i8 as i32 as f32,
            ComponentKind::U8 => self.bits as f32,
            ComponentKind::I16 => self.bits as i16 as i32 as f32,
            ComponentKind::U16 => self.bits as f32,
            ComponentKind::U32 => self.bits as f32,
        }
    }

    fn as_normalized_f32(self) -> f32 {
        if !self.normalized {
            return self.as_f32();
        }
        match self.kind {
            ComponentKind::U8 => self.bits as f32 / 255.0,
            ComponentKind::U16 => self.bits as f32 / 65_535.0,
            ComponentKind::I8 => (self.bits as i8 as f32 / 127.0).max(-1.0),
            ComponentKind::I16 => (self.bits as i16 as f32 / 32_767.0).max(-1.0),
            _ => self.as_f32(),
        }
    }

    fn as_u32(self) -> Result<u32> {
        match self.kind {
            ComponentKind::U8 | ComponentKind::U16 | ComponentKind::U32 => Ok(self.bits),
            _ => Err(MeshfitError::GlbStructure {
                detail: "index accessor is not an unsigned integer type".to_string(),
            }),
        }
    }

    fn as_u16(self) -> Result<u16> {
        match self.kind {
            ComponentKind::U8 => Ok(self.bits as u16),
            ComponentKind::U16 => Ok(self.bits as u16),
            _ => Err(MeshfitError::GlbStructure {
                detail: "joint accessor is not an unsigned byte/short type".to_string(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_glb() -> Vec<u8> {
        // One triangle: 3 VEC3 f32 positions + 3 u16 indices.
        let mut bin = Vec::new();
        for component in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&component.to_le_bytes());
        }
        for index in [0u16, 1, 2] {
            bin.extend_from_slice(&index.to_le_bytes());
        }
        let doc = GlbDocument {
            json: json!({
                "asset": {"version": "2.0"},
                "buffers": [{"byteLength": bin.len()}],
                "bufferViews": [
                    {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                    {"buffer": 0, "byteOffset": 36, "byteLength": 6}
                ],
                "accessors": [
                    {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                    {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
                ]
            }),
            bin,
        };
        doc.to_bytes()
    }

    #[test]
    fn round_trip_decodes_geometry() {
        let bytes = sample_glb();
        let doc = GlbDocument::parse(&bytes).expect("parses");
        let positions = doc.accessor_vec3(0).expect("positions");
        assert_eq!(positions.len(), 3);
        assert_eq!(positions[1], [1.0, 0.0, 0.0]);
        assert_eq!(doc.accessor_indices(1).expect("indices"), vec![0, 1, 2]);
        // Serialization is byte-stable across a parse cycle.
        assert_eq!(doc.to_bytes(), bytes);
    }

    #[test]
    fn sparse_only_accessor_decodes_its_overrides() {
        // The estate admitted-rig encoding: morph deltas live in
        // a sparse-only accessor over an all-zeros dense base.
        let bytes =
            crate::test_fixtures::sparse_morph_glb(&[1, 3], &[[0.0, 0.5, 0.0], [0.25, 0.0, 0.0]]);
        let doc = GlbDocument::parse(&bytes).expect("parses");
        let deltas = doc.accessor_vec3(2).expect("sparse accessor decodes");
        assert_eq!(deltas.len(), 5);
        assert_eq!(deltas[0], [0.0, 0.0, 0.0]);
        assert_eq!(deltas[1], [0.0, 0.5, 0.0]);
        assert_eq!(deltas[2], [0.0, 0.0, 0.0]);
        assert_eq!(deltas[3], [0.25, 0.0, 0.0]);
        assert_eq!(deltas[4], [0.0, 0.0, 0.0]);
    }

    #[test]
    fn sparse_index_outside_count_is_refused() {
        // Positive control: a planted out-of-range sparse index
        // must refuse the read, never wrap or clamp.
        let bytes = crate::test_fixtures::sparse_morph_glb(&[5], &[[0.0, 0.5, 0.0]]);
        let doc = GlbDocument::parse(&bytes).expect("parses");
        assert!(matches!(
            doc.accessor_vec3(2),
            Err(MeshfitError::GlbStructure { .. })
        ));
    }

    #[test]
    fn sparse_indices_not_increasing_are_refused() {
        // Positive control: the spec requires strictly
        // increasing sparse indices; a repeated index refuses.
        let bytes =
            crate::test_fixtures::sparse_morph_glb(&[2, 2], &[[0.0, 0.5, 0.0], [0.0, 0.25, 0.0]]);
        let doc = GlbDocument::parse(&bytes).expect("parses");
        assert!(matches!(
            doc.accessor_vec3(2),
            Err(MeshfitError::GlbStructure { .. })
        ));
    }

    #[test]
    fn truncated_glb_is_refused() {
        let bytes = sample_glb();
        let cut = &bytes[..bytes.len() - 3];
        assert!(matches!(
            GlbDocument::parse(cut),
            Err(MeshfitError::GlbContainer { .. })
        ));
    }

    #[test]
    fn bad_magic_is_refused() {
        let mut bytes = sample_glb();
        bytes[0] = b'X';
        assert!(GlbDocument::parse(&bytes).is_err());
    }
}
