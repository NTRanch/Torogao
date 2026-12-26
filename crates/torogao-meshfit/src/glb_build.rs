//! Deterministic GLB assembly: a BIN sink that appends accessor
//! payloads with 4-byte alignment and records the bufferView /
//! accessor tables, so the pipeline's export (S6) and the test
//! fixtures build GLBs through one code path.
//!
//! Determinism: accessors are appended in call order, padding
//! is zero bytes, and the JSON side is serialized by
//! [`crate::glb::GlbDocument::to_bytes`]. The same inputs always
//! produce the same bytes — the M5 twin-run gate relies on it.

use serde_json::{Value, json};

/// Accumulates BIN payloads and their glTF tables.
#[derive(Default)]
pub struct BinSink {
    bin: Vec<u8>,
    buffer_views: Vec<Value>,
    accessors: Vec<Value>,
}

impl BinSink {
    /// An empty sink.
    pub fn new() -> BinSink {
        BinSink::default()
    }

    fn align4(&mut self) {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
    }

    fn push_accessor(
        &mut self,
        payload: &[u8],
        component_type: u64,
        count: usize,
        accessor_type: &str,
        extra: Value,
    ) -> usize {
        self.align4();
        let offset = self.bin.len();
        self.bin.extend_from_slice(payload);
        self.buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": payload.len(),
        }));
        let view_index = self.buffer_views.len() - 1;
        let mut accessor = json!({
            "bufferView": view_index,
            "componentType": component_type,
            "count": count,
            "type": accessor_type,
        });
        if let (Some(target), Some(extra_map)) = (accessor.as_object_mut(), extra.as_object()) {
            for (key, value) in extra_map {
                target.insert(key.clone(), value.clone());
            }
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    /// Append a VEC3 f32 accessor (positions or deltas), with the
    /// min/max the glTF spec requires of POSITION accessors.
    pub fn accessor_vec3(&mut self, rows: &[[f32; 3]]) -> usize {
        let mut payload = Vec::with_capacity(rows.len() * 12);
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for row in rows {
            for (axis, component) in row.iter().enumerate() {
                min[axis] = min[axis].min(*component);
                max[axis] = max[axis].max(*component);
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(
            &payload,
            5126,
            rows.len(),
            "VEC3",
            json!({ "min": min, "max": max }),
        )
    }

    /// Append a VEC2 f32 accessor (UVs).
    pub fn accessor_vec2(&mut self, rows: &[[f32; 2]]) -> usize {
        let mut payload = Vec::with_capacity(rows.len() * 8);
        for row in rows {
            for component in row {
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(&payload, 5126, rows.len(), "VEC2", json!({}))
    }

    /// Append a VEC4 f32 accessor (weights).
    pub fn accessor_vec4_f32(&mut self, rows: &[[f32; 4]]) -> usize {
        let mut payload = Vec::with_capacity(rows.len() * 16);
        for row in rows {
            for component in row {
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(&payload, 5126, rows.len(), "VEC4", json!({}))
    }

    /// Append a VEC4 u16 accessor (joints).
    pub fn accessor_vec4_u16(&mut self, rows: &[[u16; 4]]) -> usize {
        let mut payload = Vec::with_capacity(rows.len() * 8);
        for row in rows {
            for component in row {
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(&payload, 5123, rows.len(), "VEC4", json!({}))
    }

    /// Append a SCALAR u32 index accessor.
    pub fn accessor_indices(&mut self, indices: &[u32]) -> usize {
        let mut payload = Vec::with_capacity(indices.len() * 4);
        for index in indices {
            payload.extend_from_slice(&index.to_le_bytes());
        }
        self.push_accessor(&payload, 5125, indices.len(), "SCALAR", json!({}))
    }

    /// Append a MAT4 f32 accessor (inverse bind matrices),
    /// column-major 16-tuples.
    pub fn accessor_mat4(&mut self, matrices: &[[f32; 16]]) -> usize {
        let mut payload = Vec::with_capacity(matrices.len() * 64);
        for matrix in matrices {
            for component in matrix {
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(&payload, 5126, matrices.len(), "MAT4", json!({}))
    }

    /// Append a raw payload (an embedded image, for the
    /// texture stage) as a bufferView with no accessor,
    /// returning the bufferView index.
    pub fn push_buffer_view(&mut self, payload: &[u8]) -> usize {
        self.align4();
        let offset = self.bin.len();
        self.bin.extend_from_slice(payload);
        self.buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": payload.len(),
        }));
        self.buffer_views.len() - 1
    }

    /// The accumulated BIN bytes.
    pub fn bin(&self) -> &[u8] {
        &self.bin
    }

    /// The bufferView table.
    pub fn buffer_views(&self) -> &[Value] {
        &self.buffer_views
    }

    /// The accessor table.
    pub fn accessors(&self) -> &[Value] {
        &self.accessors
    }
}
