//! Lightmap UV authoring (B3 follow-on): the
//! deterministic authoring step that writes a
//! non-overlapping chart unwrap into a GLB's
//! authored lightmap set — TEXCOORD_1 by default,
//! TEXCOORD_2 on the finish route (`target_set`) —
//! so the AO bake (and any other lightmap consumer)
//! has a bakeable atlas on real estate assets.
//!
//! Why this exists, and which set it authors: the
//! B3 gate measured on the older 4-mesh `prima.glb`
//! that it carried no lightmap UV set — TEXCOORD_0
//! an overlapping paint-space projection and
//! TEXCOORD_1 absent. That census does NOT transfer
//! to the serving pins (hero-review rule 4): the
//! finish programme measured the Prima pin
//! (finish-programme-20261201/PRIMA-RECORD.md) and
//! found every primitive already carries TEXCOORD_0
//! **and** TEXCOORD_1 — but TEXCOORD_1 there is a
//! quadrant-partitioned toon data UV, the toon
//! path's live data channel, not a lightmap atlas:
//! as a lightmap set it censuses multi-claim 0.9124
//! of covered texels at 1024^2 (Body 0.9186, Face
//! 0.8306, Garment 1.0000, Hair 1.0000), so AO baked
//! into it is not consumable. The finish route
//! therefore authors the lightmap set append-only
//! as TEXCOORD_2 (`--target-set 2`), leaving
//! TEXCOORD_1 byte-untouched; the default target
//! set stays 1 for B3-era artefacts, which carry no
//! TEXCOORD_1. Primitives whose islands cannot be
//! charted with the rest (the Prima hair chunks)
//! are excluded by name (`--exclude <name-substr>`,
//! repeatable) instead of blocking the whole run;
//! exclusions are recorded in the report.
//!
//! Mechanism, and why it has this shape: the step
//! never splits a vertex (splitting would rewrite
//! indices, skins and morph targets — everything the
//! step promises to leave byte-untouched). A vertex
//! therefore carries exactly one authored-set value,
//! so the finest island partition any no-split
//! assignment admits is the mesh's vertex-connected
//! components ("islands"). Each island is flattened
//! by projection onto a best-fit plane (the
//! covariance eigensystem's smallest axis, with the
//! other two eigen-planes as deterministic
//! fallbacks), scaled to a uniform texel density,
//! and shelf-packed with padding into [0, 1]^2.
//! Estate meshes are exploded soups of tiny
//! fragments (Prima: largest island 18 faces), for
//! which plane projection is injective; injectivity
//! is not assumed — it is censused mechanically,
//! per island and again over the packed atlas, and
//! any island that cannot be flattened without
//! overlap refuses the whole input by name.
//!
//! Degenerate faces, named plainly: a zero-area face
//! (Prima's Body and Hair carry 128 of them —
//! coincident-position seam slivers) has no surface,
//! claims no texels under any placement, and is
//! carried as a zero-area UV triangle, counted in
//! the report. What refuses an input is a face that
//! cannot be charted at all: a non-finite vertex
//! position, or a mesh with no non-degenerate face.
//! Non-manifold edges cannot block this mechanism —
//! it uses no edge adjacency — so they are not a
//! refusal class here.
//!
//! GLB surgery is append-only: one buffer view and
//! one accessor per authored primitive are appended,
//! the UV payload is appended to the binary chunk,
//! and each authored primitive's attribute map gains
//! the target set's entry. Excluded primitives gain
//! nothing and keep every byte they carried.
//! The JSON chunk is edited by span splice over its
//! original text, never re-serialized, so every
//! untouched literal (node transforms, accessor
//! bounds, sparse data) survives byte-for-byte.
//! Every pre-existing accessor index, buffer view
//! and byte range keeps its meaning, so geometry,
//! skins, morphs and materials are byte-untouched
//! by construction (the gate censuses this per
//! accessor).
//!
//! Determinism: all placement math is f64 in fixed
//! iteration order (islands by lowest face index,
//! packing by descending height with index
//! tie-breaks, a fixed-sweep Jacobi eigensolver
//! with fixed sign conventions). No maps with
//! hash-order iteration, no RNG, no wall clock:
//! the same input bytes and parameters produce
//! byte-identical output. The appended JSON
//! fragments are written as literal text in sorted
//! key order, never via `serde_json::json!`: a
//! `json!` object's key order follows serde_json's
//! `preserve_order` feature, which feature
//! unification toggles with the build graph, so a
//! package-scoped build and a workspace-scoped
//! build once emitted different bytes for the same
//! input (V2 finding F-3, cured by F23). Only the
//! accessor min/max number arrays pass through
//! serde_json — an array carries no keys, so its
//! encoding cannot depend on `preserve_order`.

use std::collections::BTreeSet;

use crate::error::RenderError;

/// Default texel density target: texels per metre
/// of surface at the atlas reference size.
pub const DEFAULT_TEXEL_DENSITY: f64 = 1024.0;
/// Default atlas reference size in texels (the UV
/// space is resolution-free; this is the size the
/// density and padding parameters are stated at).
pub const DEFAULT_ATLAS_SIZE: u32 = 1024;
/// Default chart padding in texels at the atlas
/// reference size, reserved on every side of every
/// island during packing.
pub const DEFAULT_PADDING_TEXELS: f64 = 2.0;

/// Overlap census threshold in squared UV units:
/// triangle pairs whose UV intersection area
/// exceeds this count as overlapping. Shared edges
/// and points intersect at exactly zero area.
const OVERLAP_EPS_UV2: f64 = 1e-12;
/// The same threshold in squared metres, for the
/// island-local (pre-scale) injectivity check.
const OVERLAP_EPS_M2: f64 = 1e-12;
/// Shelf-packing scale iterations (bounded work):
/// each iteration shrinks the content scale by the
/// measured overflow, so convergence is geometric.
const MAX_PACK_ITERATIONS: usize = 32;
/// Jacobi eigensolver sweep bound (bounded work).
const MAX_JACOBI_SWEEPS: usize = 24;

/// Parameters of the authoring step, stated once
/// and carried into the report so a bake can cite
/// the exact state its atlas was authored at.
#[derive(Debug, Clone)]
pub struct LightmapParams {
    /// Texel density target in texels per metre at
    /// `atlas_size`. The achieved density is lower
    /// when the atlas must shrink to fit; the report
    /// names what was achieved.
    pub texel_density: f64,
    /// Atlas reference size in texels.
    pub atlas_size: u32,
    /// Chart padding in texels at `atlas_size`,
    /// reserved on every side of every island.
    pub padding_texels: f64,
    /// The TEXCOORD set the lightmap atlas is
    /// authored into: 1 (the default; B3-era
    /// artefacts, which carry no TEXCOORD_1) or 2
    /// (the finish route: pins carry TEXCOORD_1 as
    /// live toon data, so the lightmap set is
    /// authored append-only as TEXCOORD_2).
    pub target_set: u8,
    /// Primitive exclusions by mesh-name substring
    /// (case-insensitive, repeatable on the bin):
    /// a primitive whose mesh name contains any of
    /// these is not authored, gains no target-set
    /// entry, and is recorded in the report's
    /// excluded list. The finish route excludes
    /// hair this way.
    pub excludes: Vec<String>,
}

impl Default for LightmapParams {
    fn default() -> Self {
        LightmapParams {
            texel_density: DEFAULT_TEXEL_DENSITY,
            atlas_size: DEFAULT_ATLAS_SIZE,
            padding_texels: DEFAULT_PADDING_TEXELS,
            target_set: 1,
            excludes: Vec::new(),
        }
    }
}

/// The glTF attribute name of a TEXCOORD set index
/// this step can author (1 or 2).
pub fn texcoord_set_name(target_set: u8) -> &'static str {
    match target_set {
        2 => "TEXCOORD_2",
        _ => "TEXCOORD_1",
    }
}

impl LightmapParams {
    /// Named validation of the parameter block.
    pub fn validate(&self) -> Result<(), RenderError> {
        if !self.texel_density.is_finite() || self.texel_density <= 0.0 {
            return Err(RenderError::Document(format!(
                "lightmap-uv: texel density {} is not a positive finite number",
                self.texel_density
            )));
        }
        if !(16..=16384).contains(&self.atlas_size) {
            return Err(RenderError::Document(format!(
                "lightmap-uv: atlas size {} outside 16..=16384",
                self.atlas_size
            )));
        }
        if !self.padding_texels.is_finite()
            || self.padding_texels < 0.0
            || self.padding_texels >= f64::from(self.atlas_size) / 4.0
        {
            return Err(RenderError::Document(format!(
                "lightmap-uv: padding {} texels is not within [0, atlas/4)",
                self.padding_texels
            )));
        }
        if !matches!(self.target_set, 1 | 2) {
            return Err(RenderError::Document(format!(
                "lightmap-uv: target set {} is not 1 or 2",
                self.target_set
            )));
        }
        for exclude in &self.excludes {
            if exclude.is_empty() {
                return Err(RenderError::Document(
                    "lightmap-uv: an --exclude name substring is empty; an empty \
                     substring would exclude every primitive"
                        .to_string(),
                ));
            }
        }
        Ok(())
    }

    /// The glTF attribute name this step authors.
    pub fn target_name(&self) -> &'static str {
        texcoord_set_name(self.target_set)
    }

    /// The exclusion substring matching `mesh_name`,
    /// if any (case-insensitive substring match).
    pub fn exclusion_for(&self, mesh_name: &str) -> Option<&str> {
        let lowered = mesh_name.to_lowercase();
        self.excludes
            .iter()
            .find(|e| lowered.contains(&e.to_lowercase()))
            .map(|e| e.as_str())
    }
}

/// Per-primitive outcome of the authoring step.
#[derive(Debug, Clone)]
pub struct PrimitiveReport {
    /// Mesh index in the GLB.
    pub mesh_index: usize,
    /// Primitive index within the mesh.
    pub primitive_index: usize,
    /// Mesh name ("" when the mesh is unnamed).
    pub mesh_name: String,
    /// Vertex count (the authored-set accessor count).
    pub vertices: usize,
    /// Vertices no face references (placed at the
    /// origin point; they carry no surface).
    pub unused_vertices: usize,
    /// Triangle count.
    pub faces: usize,
    /// Zero-area triangles carried as zero-area UV
    /// triangles (counted, never silent).
    pub zero_area_faces: usize,
    /// Islands (vertex-connected components).
    pub islands: usize,
    /// Fraction of the atlas covered by island
    /// content (padding excluded).
    pub coverage: f64,
    /// Achieved texel density in texels per metre
    /// at the atlas reference size, after any
    /// shrink-to-fit.
    pub achieved_density: f64,
    /// Minimum content-to-content gap between
    /// islands, in texels at the atlas size.
    pub min_gap_texels: f64,
}

/// One primitive skipped by an `--exclude` name
/// substring: it was not authored, gained no
/// target-set entry, and keeps every byte it
/// carried. Recorded, never silent.
#[derive(Debug, Clone)]
pub struct ExcludedPrimitive {
    /// Mesh index in the GLB.
    pub mesh_index: usize,
    /// Primitive index within the mesh.
    pub primitive_index: usize,
    /// Mesh name the substring matched.
    pub mesh_name: String,
    /// The exclusion substring that matched.
    pub matched_exclude: String,
}

/// The authoring step's full report.
#[derive(Debug, Clone)]
pub struct AuthorReport {
    /// The TEXCOORD set authored (1 or 2).
    pub target_set: u8,
    /// The exclusion substrings in force, in the
    /// order given.
    pub excludes: Vec<String>,
    /// One entry per authored primitive, in
    /// document order.
    pub primitives: Vec<PrimitiveReport>,
    /// One entry per excluded primitive, in
    /// document order.
    pub excluded_primitives: Vec<ExcludedPrimitive>,
    /// SHA-256 of the input GLB bytes.
    pub input_sha256: String,
    /// SHA-256 of the output GLB bytes.
    pub output_sha256: String,
    /// Bytes appended to the binary chunk (the UV
    /// payload, excluding chunk padding).
    pub appended_bytes: usize,
}

fn refusal(detail: String) -> RenderError {
    RenderError::Document(format!("lightmap-uv refusal: {detail}"))
}

// ----------------------------------------------------------------
// GLB container access (read side). The surgery is append-only, so
// decoding is needed only for POSITION and indices; everything else
// is carried as parsed JSON values and raw bytes.

struct GlbRead {
    json: serde_json::Value,
    /// The JSON chunk's original text. The surgery
    /// splices this text by span instead of
    /// re-serializing the parsed value, so every
    /// untouched literal (node transforms, accessor
    /// bounds) survives byte-for-byte — a value
    /// round-trip through f64 is not exact for all
    /// literals (serde_json parses floats at reduced
    /// precision unless built with float_roundtrip),
    /// and this step's promise is byte-untouched.
    json_text: String,
    bin: Vec<u8>,
}

fn parse_glb(bytes: &[u8]) -> Result<GlbRead, RenderError> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err(RenderError::GltfParse("not a GLB (bad magic)".to_string()));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    if version != 2 {
        return Err(RenderError::GltfParse(format!(
            "GLB version {version}, expected 2"
        )));
    }
    let total = u32::from_le_bytes(bytes[8..12].try_into().expect("4 bytes")) as usize;
    if total != bytes.len() {
        return Err(RenderError::GltfParse(format!(
            "GLB length header {total} disagrees with file length {}",
            bytes.len()
        )));
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().expect("4 bytes")) as usize;
    let json_type = &bytes[16..20];
    if json_type != b"JSON" {
        return Err(RenderError::GltfParse(
            "first GLB chunk is not JSON".to_string(),
        ));
    }
    let json_end = 20usize
        .checked_add(json_len)
        .filter(|&e| e <= bytes.len())
        .ok_or_else(|| RenderError::GltfParse("JSON chunk overruns the file".to_string()))?;
    let json_text = String::from_utf8(bytes[20..json_end].to_vec())
        .map_err(|e| RenderError::GltfParse(format!("GLB JSON is not UTF-8: {e}")))?;
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..json_end])
        .map_err(|e| RenderError::GltfParse(format!("GLB JSON: {e}")))?;
    let mut bin: Vec<u8> = Vec::new();
    let mut cursor = json_end;
    while cursor + 8 <= bytes.len() {
        let clen =
            u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().expect("4 bytes")) as usize;
        let ctype = &bytes[cursor + 4..cursor + 8];
        let data_start = cursor + 8;
        let data_end = data_start
            .checked_add(clen)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| RenderError::GltfParse("chunk overruns the file".to_string()))?;
        if ctype == b"BIN\0" {
            bin = bytes[data_start..data_end].to_vec();
        }
        cursor = data_end;
    }
    Ok(GlbRead {
        json,
        json_text,
        bin,
    })
}

fn json_usize(value: &serde_json::Value, what: &str) -> Result<usize, RenderError> {
    value
        .as_u64()
        .map(|v| v as usize)
        .ok_or_else(|| RenderError::GltfParse(format!("{what}: expected an unsigned integer")))
}

/// Decode one accessor to f64 values (all component
/// types, byte-stride aware, bounds-checked).
fn read_accessor(
    json: &serde_json::Value,
    bin: &[u8],
    index: usize,
) -> Result<(Vec<f64>, String), RenderError> {
    let accessors = json
        .get("accessors")
        .and_then(|a| a.as_array())
        .ok_or_else(|| RenderError::GltfParse("GLB carries no accessors array".to_string()))?;
    let acc = accessors.get(index).ok_or_else(|| RenderError::Accessor {
        index,
        detail: "accessor index out of range".to_string(),
    })?;
    let view_index = json_usize(
        acc.get("bufferView").ok_or_else(|| RenderError::Accessor {
            index,
            detail: "sparse accessors are not supported by this step".to_string(),
        })?,
        "bufferView",
    )?;
    let views = json
        .get("bufferViews")
        .and_then(|a| a.as_array())
        .ok_or_else(|| RenderError::GltfParse("GLB carries no bufferViews array".to_string()))?;
    let view = views.get(view_index).ok_or_else(|| RenderError::Accessor {
        index,
        detail: format!("bufferView {view_index} out of range"),
    })?;
    if json_usize(
        view.get("buffer").ok_or_else(|| RenderError::Accessor {
            index,
            detail: "bufferView carries no buffer".to_string(),
        })?,
        "buffer",
    )? != 0
    {
        return Err(RenderError::Accessor {
            index,
            detail: "accessor data is not in buffer 0".to_string(),
        });
    }
    let view_offset = view.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let view_len = json_usize(
        view.get("byteLength")
            .ok_or_else(|| RenderError::Accessor {
                index,
                detail: "bufferView carries no byteLength".to_string(),
            })?,
        "byteLength",
    )?;
    let acc_offset = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let count = json_usize(
        acc.get("count").ok_or_else(|| RenderError::Accessor {
            index,
            detail: "accessor carries no count".to_string(),
        })?,
        "count",
    )?;
    let type_name = acc
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| RenderError::Accessor {
            index,
            detail: "accessor carries no type".to_string(),
        })?
        .to_string();
    let components = match type_name.as_str() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        other => {
            return Err(RenderError::Accessor {
                index,
                detail: format!("unknown accessor type {other}"),
            });
        }
    };
    let component_type = json_usize(
        acc.get("componentType")
            .ok_or_else(|| RenderError::Accessor {
                index,
                detail: "accessor carries no componentType".to_string(),
            })?,
        "componentType",
    )?;
    let component_size = match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => {
            return Err(RenderError::Accessor {
                index,
                detail: format!("unknown componentType {other}"),
            });
        }
    };
    let element_size = component_size * components;
    let stride = view
        .get("byteStride")
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .unwrap_or(element_size);
    if stride < element_size {
        return Err(RenderError::Accessor {
            index,
            detail: format!("byteStride {stride} smaller than element size {element_size}"),
        });
    }
    let base = view_offset + acc_offset;
    if count > 0 && base + (count - 1) * stride + element_size > view_offset + view_len {
        return Err(RenderError::Accessor {
            index,
            detail: "accessor overruns its bufferView".to_string(),
        });
    }
    let mut out = Vec::with_capacity(count * components);
    for i in 0..count {
        let start = base + i * stride;
        if start + element_size > bin.len() {
            return Err(RenderError::Accessor {
                index,
                detail: format!("element {i} overruns the binary chunk"),
            });
        }
        for c in 0..components {
            let o = start + c * component_size;
            let v = match component_type {
                5120 => f64::from(bin[o] as i8),
                5121 => f64::from(bin[o]),
                5122 => f64::from(i16::from_le_bytes(
                    bin[o..o + 2].try_into().expect("2 bytes"),
                )),
                5123 => f64::from(u16::from_le_bytes(
                    bin[o..o + 2].try_into().expect("2 bytes"),
                )),
                5125 => f64::from(u32::from_le_bytes(
                    bin[o..o + 4].try_into().expect("4 bytes"),
                )),
                5126 => f64::from(f32::from_le_bytes(
                    bin[o..o + 4].try_into().expect("4 bytes"),
                )),
                _ => unreachable!("component types are matched above"),
            };
            out.push(v);
        }
    }
    Ok((out, type_name))
}

// ----------------------------------------------------------------
// Placement math (all f64, fixed iteration order).

/// Deterministic eigensystem of a symmetric 3x3
/// matrix by cyclic Jacobi rotation: eigenvalues
/// ascending (ties by original axis), eigenvectors
/// as the returned columns. Fixed sweep order and
/// sign conventions make the result a pure function
/// of the input bits.
fn jacobi_eigen(s: [[f64; 3]; 3]) -> ([f64; 3], [[f64; 3]; 3]) {
    let mut a = s;
    // v accumulates rotations; column j is the
    // eigenvector for eigenvalue a[j][j].
    let mut v = [[0.0_f64; 3]; 3];
    for (i, row) in v.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for _sweep in 0..MAX_JACOBI_SWEEPS {
        let off = (a[0][1] * a[0][1] + a[0][2] * a[0][2] + a[1][2] * a[1][2]).sqrt();
        if off < 1e-15 {
            break;
        }
        for &(p, q) in &[(0_usize, 1_usize), (0, 2), (1, 2)] {
            let apq = a[p][q];
            if apq.abs() < 1e-300 {
                continue;
            }
            let tau = (a[q][q] - a[p][p]) / (2.0 * apq);
            let t = if tau >= 0.0 {
                1.0 / (tau + (1.0 + tau * tau).sqrt())
            } else {
                -1.0 / (-tau + (1.0 + tau * tau).sqrt())
            };
            let c = 1.0 / (1.0 + t * t).sqrt();
            let sn = t * c;
            // Rotate rows/columns p and q of a.
            for row in a.iter_mut() {
                let akp = row[p];
                let akq = row[q];
                row[p] = c * akp - sn * akq;
                row[q] = sn * akp + c * akq;
            }
            for k in 0..3 {
                let apk = a[p][k];
                let aqk = a[q][k];
                a[p][k] = c * apk - sn * aqk;
                a[q][k] = sn * apk + c * aqk;
            }
            a[p][q] = 0.0;
            a[q][p] = 0.0;
            for row in v.iter_mut() {
                let vkp = row[p];
                let vkq = row[q];
                row[p] = c * vkp - sn * vkq;
                row[q] = sn * vkp + c * vkq;
            }
        }
    }
    // Sort eigenvalues ascending, ties by original
    // column index (stable, deterministic).
    let mut order = [0_usize, 1, 2];
    order.sort_by(|&x, &y| {
        a[x][x]
            .partial_cmp(&a[y][y])
            .expect("covariance eigenvalues are finite")
            .then(x.cmp(&y))
    });
    let evals = [
        a[order[0]][order[0]],
        a[order[1]][order[1]],
        a[order[2]][order[2]],
    ];
    let mut evecs = [[0.0_f64; 3]; 3];
    for (new, &old) in order.iter().enumerate() {
        for k in 0..3 {
            evecs[k][new] = v[k][old];
        }
    }
    (evals, evecs)
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// An orthonormal frame whose third axis is the
/// (sign-fixed) direction `n`: the sign convention
/// makes the largest-magnitude component of `n`
/// positive (ties to the lowest axis), and `u` is
/// built from the axis least aligned with `n`, so
/// the frame is a deterministic function of `n`.
fn frame_from_normal(n_in: [f64; 3]) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let len = dot3(n_in, n_in).sqrt();
    let mut n = if len > 0.0 {
        [n_in[0] / len, n_in[1] / len, n_in[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    };
    let mut k = 0_usize;
    for axis in 1..3 {
        if n[axis].abs() > n[k].abs() {
            k = axis;
        }
    }
    if n[k] < 0.0 {
        n = [-n[0], -n[1], -n[2]];
    }
    let mut least = 0_usize;
    for axis in 1..3 {
        if n[axis].abs() < n[least].abs() {
            least = axis;
        }
    }
    let mut axis_vec = [0.0_f64; 3];
    axis_vec[least] = 1.0;
    let u_raw = cross3(n, axis_vec);
    let u_len = dot3(u_raw, u_raw).sqrt();
    let u = [u_raw[0] / u_len, u_raw[1] / u_len, u_raw[2] / u_len];
    let v = cross3(n, u);
    (n, u, v)
}

/// Area of the intersection of two 2D triangles
/// (Sutherland–Hodgman against the second triangle,
/// normalized to counter-clockwise). Shared edges
/// and points yield exactly zero.
fn tri_intersection_area(a: [[f64; 2]; 3], b: [[f64; 2]; 3]) -> f64 {
    let signed = |t: &[[f64; 2]; 3]| {
        0.5 * ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1])
            - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1]))
    };
    if signed(&a).abs() == 0.0 || signed(&b).abs() == 0.0 {
        return 0.0;
    }
    let mut clip_tri = b;
    if signed(&clip_tri) < 0.0 {
        clip_tri.swap(1, 2);
    }
    let mut poly: Vec<[f64; 2]> = a.to_vec();
    for e in 0..3 {
        if poly.is_empty() {
            return 0.0;
        }
        let p0 = clip_tri[e];
        let p1 = clip_tri[(e + 1) % 3];
        let ex = p1[0] - p0[0];
        let ey = p1[1] - p0[1];
        let mut out: Vec<[f64; 2]> = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let cur = poly[i];
            let prv = poly[(i + poly.len() - 1) % poly.len()];
            let dc = ex * (cur[1] - p0[1]) - ey * (cur[0] - p0[0]);
            let dp = ex * (prv[1] - p0[1]) - ey * (prv[0] - p0[0]);
            if dc >= 0.0 {
                if dp < 0.0 {
                    let t = dp / (dp - dc);
                    out.push([
                        prv[0] + t * (cur[0] - prv[0]),
                        prv[1] + t * (cur[1] - prv[1]),
                    ]);
                }
                out.push(cur);
            } else if dp >= 0.0 {
                let t = dp / (dp - dc);
                out.push([
                    prv[0] + t * (cur[0] - prv[0]),
                    prv[1] + t * (cur[1] - prv[1]),
                ]);
            }
        }
        poly = out;
    }
    let mut area2 = 0.0;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        area2 += p[0] * q[1] - q[0] * p[1];
    }
    (area2 * 0.5).abs()
}

/// Candidate overlapping pairs from a uniform-grid
/// bucketing over the triangles' bounding boxes,
/// collected into a sorted set so check order (and
/// any named pair) does not depend on bucket layout.
fn candidate_pairs(tris: &[[[f64; 2]; 3]]) -> BTreeSet<(usize, usize)> {
    let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    if tris.is_empty() {
        return pairs;
    }
    let mut min_u = f64::INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for t in tris {
        for p in t {
            min_u = min_u.min(p[0]);
            max_u = max_u.max(p[0]);
            min_v = min_v.min(p[1]);
            max_v = max_v.max(p[1]);
        }
    }
    let span_u = (max_u - min_u).max(1e-30);
    let span_v = (max_v - min_v).max(1e-30);
    let cell = |x: f64, lo: f64, span: f64| -> i64 { (((x - lo) / span) * 63.0).floor() as i64 };
    let mut buckets: std::collections::HashMap<(i64, i64), Vec<usize>> =
        std::collections::HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        let tmin_u = t.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let tmax_u = t.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        let tmin_v = t.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        let tmax_v = t.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
        for cx in cell(tmin_u, min_u, span_u)..=cell(tmax_u, min_u, span_u) {
            for cy in cell(tmin_v, min_v, span_v)..=cell(tmax_v, min_v, span_v) {
                buckets.entry((cx, cy)).or_default().push(i);
            }
        }
    }
    for members in buckets.values() {
        for a in 0..members.len() {
            for b in (a + 1)..members.len() {
                let (i, j) = (members[a], members[b]);
                pairs.insert((i.min(j), i.max(j)));
            }
        }
    }
    pairs
}

/// The first pair of triangles (in index order)
/// whose intersection area exceeds `eps`, if any.
fn first_overlapping_pair(tris: &[[[f64; 2]; 3]], eps: f64) -> Option<(usize, usize)> {
    for (i, j) in candidate_pairs(tris) {
        if tri_intersection_area(tris[i], tris[j]) > eps {
            return Some((i, j));
        }
    }
    None
}

/// Count of overlapping pairs (the full census).
#[cfg(test)]
fn count_overlapping_pairs(tris: &[[[f64; 2]; 3]], eps: f64) -> usize {
    let mut count = 0;
    for (i, j) in candidate_pairs(tris) {
        if tri_intersection_area(tris[i], tris[j]) > eps {
            count += 1;
        }
    }
    count
}

// ----------------------------------------------------------------
// Island flattening and packing.

struct Island {
    /// Lowest face index (the island's deterministic
    /// identity and sort key).
    min_face: usize,
    /// Sorted unique vertex indices.
    verts: Vec<usize>,
    /// Per-vertex flattened coordinates in metres,
    /// aligned with `verts`.
    local: Vec<[f64; 2]>,
    /// Bounding box of `local`.
    min_local: [f64; 2],
    w: f64,
    h: f64,
}

/// Flatten one island by plane projection. Tries
/// the covariance eigen-planes in ascending
/// eigenvalue order; the first injective projection
/// wins. Refuses by name when none is injective.
fn flatten_island(
    positions: &[[f64; 3]],
    faces: &[[usize; 3]],
    island_faces: &[usize],
    mesh_name: &str,
    primitive_index: usize,
) -> Result<Island, RenderError> {
    let mut vert_set: BTreeSet<usize> = BTreeSet::new();
    for &fi in island_faces {
        for &v in &faces[fi] {
            vert_set.insert(v);
        }
    }
    let verts: Vec<usize> = vert_set.into_iter().collect();
    let min_face = *island_faces.iter().min().expect("islands are non-empty");
    // Centroid and covariance over the island's
    // unique vertices.
    let mut centroid = [0.0_f64; 3];
    for &v in &verts {
        for k in 0..3 {
            centroid[k] += positions[v][k];
        }
    }
    let inv = 1.0 / verts.len() as f64;
    for c in centroid.iter_mut() {
        *c *= inv;
    }
    let mut cov = [[0.0_f64; 3]; 3];
    for &v in &verts {
        let d = [
            positions[v][0] - centroid[0],
            positions[v][1] - centroid[1],
            positions[v][2] - centroid[2],
        ];
        for r in 0..3 {
            for c in 0..3 {
                cov[r][c] += d[r] * d[c];
            }
        }
    }
    let (_evals, evecs) = jacobi_eigen(cov);
    let island_tris: Vec<[usize; 3]> = island_faces.iter().map(|&fi| faces[fi]).collect();
    for axis in 0..3 {
        let n = [evecs[0][axis], evecs[1][axis], evecs[2][axis]];
        let (_n, u, w) = frame_from_normal(n);
        let local: Vec<[f64; 2]> = verts
            .iter()
            .map(|&v| {
                let d = [
                    positions[v][0] - centroid[0],
                    positions[v][1] - centroid[1],
                    positions[v][2] - centroid[2],
                ];
                [dot3(d, u), dot3(d, w)]
            })
            .collect();
        let lookup = |v: usize| -> [f64; 2] {
            let pos = verts
                .binary_search(&v)
                .expect("island triangles reference island vertices");
            local[pos]
        };
        let tris2d: Vec<[[f64; 2]; 3]> = island_tris
            .iter()
            .map(|t| [lookup(t[0]), lookup(t[1]), lookup(t[2])])
            .collect();
        if first_overlapping_pair(&tris2d, OVERLAP_EPS_M2).is_none() {
            let mut min_local = [f64::INFINITY; 2];
            let mut max_local = [f64::NEG_INFINITY; 2];
            for p in &local {
                min_local[0] = min_local[0].min(p[0]);
                min_local[1] = min_local[1].min(p[1]);
                max_local[0] = max_local[0].max(p[0]);
                max_local[1] = max_local[1].max(p[1]);
            }
            return Ok(Island {
                min_face,
                verts,
                local,
                min_local,
                w: max_local[0] - min_local[0],
                h: max_local[1] - min_local[1],
            });
        }
    }
    Err(refusal(format!(
        "mesh {mesh_name} primitive {primitive_index}: island at face {min_face} \
         cannot be flattened without overlap on any eigen-plane"
    )))
}

struct Packing {
    /// Content origin (after padding) per island,
    /// aligned with the islands slice.
    origins: Vec<[f64; 2]>,
    /// Achieved content scale in UV per metre.
    scale: f64,
    coverage: f64,
    min_gap_texels: f64,
}

/// Shelf-pack the islands into [0, 1]^2 at a
/// uniform content scale, shrinking the scale
/// (never the padding) until the packing fits.
fn pack_islands(
    islands: &[Island],
    params: &LightmapParams,
    mesh_name: &str,
    primitive_index: usize,
) -> Result<Packing, RenderError> {
    let atlas = f64::from(params.atlas_size);
    let pad_uv = params.padding_texels / atlas;
    // Packing order: descending height, then
    // descending width, then lowest face. Stated in
    // content metres — the order is invariant under
    // the uniform scale search.
    let mut order: Vec<usize> = (0..islands.len()).collect();
    order.sort_by(|&a, &b| {
        islands[b]
            .h
            .partial_cmp(&islands[a].h)
            .expect("island heights are finite")
            .then(
                islands[b]
                    .w
                    .partial_cmp(&islands[a].w)
                    .expect("island widths are finite"),
            )
            .then(islands[a].min_face.cmp(&islands[b].min_face))
    });
    let mut scale = params.texel_density / atlas;
    let mut origins: Vec<[f64; 2]> = vec![[0.0; 2]; islands.len()];
    let mut fits = false;
    for _iteration in 0..MAX_PACK_ITERATIONS {
        let mut x = 0.0_f64;
        let mut y = 0.0_f64;
        let mut shelf_h = 0.0_f64;
        let mut max_bw = 0.0_f64;
        let mut max_bh = 0.0_f64;
        for &ii in &order {
            let bw = islands[ii].w * scale + 2.0 * pad_uv;
            let bh = islands[ii].h * scale + 2.0 * pad_uv;
            max_bw = max_bw.max(bw);
            max_bh = max_bh.max(bh);
            if x > 0.0 && x + bw > 1.0 {
                y += shelf_h;
                x = 0.0;
                shelf_h = 0.0;
            }
            origins[ii] = [x + pad_uv, y + pad_uv];
            x += bw;
            shelf_h = shelf_h.max(bh);
        }
        let height = y + shelf_h;
        if height <= 1.0 && max_bw <= 1.0 && max_bh <= 1.0 {
            fits = true;
            break;
        }
        let mut shrink = 1.0_f64;
        if height > 1.0 {
            shrink = shrink.min(1.0 / height);
        }
        if max_bw > 1.0 {
            shrink = shrink.min(1.0 / max_bw);
        }
        if max_bh > 1.0 {
            shrink = shrink.min(1.0 / max_bh);
        }
        scale *= shrink * (1.0 - 1e-9);
    }
    if !fits {
        return Err(refusal(format!(
            "mesh {mesh_name} primitive {primitive_index}: atlas does not fit \
             at the stated parameters after {MAX_PACK_ITERATIONS} scale reductions"
        )));
    }
    let coverage: f64 = islands.iter().map(|i| i.w * i.h * scale * scale).sum();
    // Minimum content-to-content gap over island
    // pairs, in texels.
    let mut min_gap = f64::INFINITY;
    for a in 0..islands.len() {
        for b in (a + 1)..islands.len() {
            let (oa, ob) = (origins[a], origins[b]);
            let (sa, sb) = (&islands[a], &islands[b]);
            let dx = if oa[0] + sa.w * scale < ob[0] {
                ob[0] - (oa[0] + sa.w * scale)
            } else if ob[0] + sb.w * scale < oa[0] {
                oa[0] - (ob[0] + sb.w * scale)
            } else {
                0.0
            };
            let dy = if oa[1] + sa.h * scale < ob[1] {
                ob[1] - (oa[1] + sa.h * scale)
            } else if ob[1] + sb.h * scale < oa[1] {
                oa[1] - (ob[1] + sb.h * scale)
            } else {
                0.0
            };
            let gap = if dx > 0.0 && dy > 0.0 {
                (dx * dx + dy * dy).sqrt()
            } else {
                dx + dy
            };
            min_gap = min_gap.min(gap);
        }
    }
    let min_gap_texels = if islands.len() < 2 {
        2.0 * params.padding_texels
    } else {
        min_gap * atlas
    };
    Ok(Packing {
        origins,
        scale,
        coverage,
        min_gap_texels,
    })
}

/// Author one primitive's target-set values.
fn author_primitive(
    positions: &[[f64; 3]],
    faces: &[[usize; 3]],
    params: &LightmapParams,
    mesh_index: usize,
    primitive_index: usize,
    mesh_name: &str,
) -> Result<(Vec<[f32; 2]>, PrimitiveReport), RenderError> {
    for (v, p) in positions.iter().enumerate() {
        if !p.iter().all(|c| c.is_finite()) {
            return Err(refusal(format!(
                "mesh {mesh_name} primitive {primitive_index}: vertex {v} has a \
                 non-finite position {p:?} — the face cannot be charted"
            )));
        }
    }
    let mut zero_area_faces = 0_usize;
    for f in faces {
        let (a, b, c) = (positions[f[0]], positions[f[1]], positions[f[2]]);
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = cross3(e1, e2);
        if cr == [0.0, 0.0, 0.0] {
            zero_area_faces += 1;
        }
    }
    if !faces.is_empty() && zero_area_faces == faces.len() {
        return Err(refusal(format!(
            "mesh {mesh_name} primitive {primitive_index}: all {} faces are \
             zero-area — the mesh carries no chartable surface",
            faces.len()
        )));
    }
    // Islands: union-find over faces sharing a
    // vertex, unioning toward the lower face index
    // so island identity is deterministic.
    let mut parent: Vec<usize> = (0..faces.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut first_face_of_vertex: std::collections::HashMap<usize, usize> =
        std::collections::HashMap::new();
    for (fi, f) in faces.iter().enumerate() {
        for &v in f {
            match first_face_of_vertex.get(&v) {
                Some(&other) => {
                    let (ra, rb) = (find(&mut parent, fi), find(&mut parent, other));
                    if ra != rb {
                        let (lo, hi) = (ra.min(rb), ra.max(rb));
                        parent[hi] = lo;
                    }
                }
                None => {
                    first_face_of_vertex.insert(v, fi);
                }
            }
        }
    }
    let mut island_faces: std::collections::BTreeMap<usize, Vec<usize>> =
        std::collections::BTreeMap::new();
    for fi in 0..faces.len() {
        let root = find(&mut parent, fi);
        island_faces.entry(root).or_default().push(fi);
    }
    let mut islands: Vec<Island> = Vec::with_capacity(island_faces.len());
    for faces_of_island in island_faces.values() {
        islands.push(flatten_island(
            positions,
            faces,
            faces_of_island,
            mesh_name,
            primitive_index,
        )?);
    }
    islands.sort_by_key(|i| i.min_face);
    let packing = pack_islands(&islands, params, mesh_name, primitive_index)?;
    // Final per-vertex UVs from the packed islands.
    let mut uvs: Vec<[f32; 2]> = vec![[0.0; 2]; positions.len()];
    let mut placed = vec![false; positions.len()];
    for (ii, island) in islands.iter().enumerate() {
        for (k, &v) in island.verts.iter().enumerate() {
            let u =
                packing.origins[ii][0] + (island.local[k][0] - island.min_local[0]) * packing.scale;
            let w =
                packing.origins[ii][1] + (island.local[k][1] - island.min_local[1]) * packing.scale;
            uvs[v] = [u as f32, w as f32];
            placed[v] = true;
        }
    }
    let unused_vertices = placed.iter().filter(|&&p| !p).count();
    // The packed-atlas census over the exact values
    // being written (f32, read back as f64): the
    // mechanical non-overlap gate, inside the tool.
    let tris2d: Vec<[[f64; 2]; 3]> = faces
        .iter()
        .map(|f| {
            [
                [f64::from(uvs[f[0]][0]), f64::from(uvs[f[0]][1])],
                [f64::from(uvs[f[1]][0]), f64::from(uvs[f[1]][1])],
                [f64::from(uvs[f[2]][0]), f64::from(uvs[f[2]][1])],
            ]
        })
        .collect();
    if let Some((a, b)) = first_overlapping_pair(&tris2d, OVERLAP_EPS_UV2) {
        return Err(refusal(format!(
            "mesh {mesh_name} primitive {primitive_index}: packed atlas census \
             finds faces {a} and {b} overlapping in {}",
            params.target_name()
        )));
    }
    let report = PrimitiveReport {
        mesh_index,
        primitive_index,
        mesh_name: mesh_name.to_string(),
        vertices: positions.len(),
        unused_vertices,
        faces: faces.len(),
        zero_area_faces,
        islands: islands.len(),
        coverage: packing.coverage,
        achieved_density: packing.scale * f64::from(params.atlas_size),
        min_gap_texels: packing.min_gap_texels,
    };
    Ok((uvs, report))
}

// ----------------------------------------------------------------
// JSON span surgery. A small recursive scanner records the byte
// span of every value in the JSON chunk; the authoring step then
// splices exactly four kinds of edit into the original text —
// buffer 0's byteLength digits, one appended bufferView, the
// appended accessors, and one target-set entry per authored
// primitive attribute map — so every other literal survives
// byte-for-byte.

struct JsonSpan {
    start: usize,
    end: usize,
    kind: JsonKind,
}

enum JsonKind {
    Object(Vec<(String, JsonSpan)>),
    Array(Vec<JsonSpan>),
    Scalar,
}

impl JsonSpan {
    fn key(&self, name: &str) -> Option<&JsonSpan> {
        match &self.kind {
            JsonKind::Object(members) => members.iter().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }
    fn elements(&self) -> &[JsonSpan] {
        match &self.kind {
            JsonKind::Array(elements) => elements,
            _ => &[],
        }
    }
}

fn scan_ws(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
        pos += 1;
    }
    pos
}

/// Scan a JSON string starting at the opening
/// quote; returns the unescaped text (non-ASCII
/// escapes collapse to '?' — the keys this step
/// looks up are plain ASCII) and the end position.
fn scan_json_string(bytes: &[u8], start: usize) -> Result<(String, usize), RenderError> {
    let mut out = String::new();
    let mut pos = start + 1;
    loop {
        if pos >= bytes.len() {
            return Err(RenderError::GltfParse(
                "unterminated string in GLB JSON".to_string(),
            ));
        }
        match bytes[pos] {
            b'"' => return Ok((out, pos + 1)),
            b'\\' => {
                let esc = *bytes.get(pos + 1).ok_or_else(|| {
                    RenderError::GltfParse("truncated escape in GLB JSON".to_string())
                })?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = bytes.get(pos + 2..pos + 6).ok_or_else(|| {
                            RenderError::GltfParse("truncated \\u escape".to_string())
                        })?;
                        let code = std::str::from_utf8(hex)
                            .ok()
                            .and_then(|h| u32::from_str_radix(h, 16).ok())
                            .ok_or_else(|| {
                                RenderError::GltfParse("invalid \\u escape".to_string())
                            })?;
                        out.push(char::from_u32(code).unwrap_or('?'));
                        pos += 4;
                    }
                    _ => {
                        return Err(RenderError::GltfParse(
                            "invalid escape in GLB JSON string".to_string(),
                        ));
                    }
                }
                pos += 2;
            }
            byte => {
                // Copy the raw UTF-8 sequence through:
                // key comparisons only involve ASCII,
                // and spans (not this text) drive edits.
                let width = if byte < 0x80 {
                    1
                } else if byte >= 0xF0 {
                    4
                } else if byte >= 0xE0 {
                    3
                } else {
                    2
                };
                let chunk = bytes.get(pos..pos + width).ok_or_else(|| {
                    RenderError::GltfParse("truncated UTF-8 in GLB JSON".to_string())
                })?;
                out.push_str(std::str::from_utf8(chunk).map_err(|_| {
                    RenderError::GltfParse("invalid UTF-8 in GLB JSON".to_string())
                })?);
                pos += width;
            }
        }
    }
}

fn scan_json_value(bytes: &[u8], start: usize) -> Result<(JsonSpan, usize), RenderError> {
    let pos = scan_ws(bytes, start);
    let byte = *bytes
        .get(pos)
        .ok_or_else(|| RenderError::GltfParse("unexpected end of GLB JSON".to_string()))?;
    match byte {
        b'{' => {
            let mut members = Vec::new();
            let mut cursor = scan_ws(bytes, pos + 1);
            if bytes.get(cursor) == Some(&b'}') {
                return Ok((
                    JsonSpan {
                        start: pos,
                        end: cursor + 1,
                        kind: JsonKind::Object(members),
                    },
                    cursor + 1,
                ));
            }
            loop {
                cursor = scan_ws(bytes, cursor);
                if bytes.get(cursor) != Some(&b'"') {
                    return Err(RenderError::GltfParse(
                        "object key is not a string in GLB JSON".to_string(),
                    ));
                }
                let (key, after_key) = scan_json_string(bytes, cursor)?;
                cursor = scan_ws(bytes, after_key);
                if bytes.get(cursor) != Some(&b':') {
                    return Err(RenderError::GltfParse(
                        "object member lacks ':' in GLB JSON".to_string(),
                    ));
                }
                let (value, after_value) = scan_json_value(bytes, cursor + 1)?;
                members.push((key, value));
                cursor = scan_ws(bytes, after_value);
                match bytes.get(cursor) {
                    Some(&b',') => cursor += 1,
                    Some(&b'}') => {
                        return Ok((
                            JsonSpan {
                                start: pos,
                                end: cursor + 1,
                                kind: JsonKind::Object(members),
                            },
                            cursor + 1,
                        ));
                    }
                    _ => {
                        return Err(RenderError::GltfParse(
                            "object member lacks ',' or '}' in GLB JSON".to_string(),
                        ));
                    }
                }
            }
        }
        b'[' => {
            let mut elements = Vec::new();
            let mut cursor = scan_ws(bytes, pos + 1);
            if bytes.get(cursor) == Some(&b']') {
                return Ok((
                    JsonSpan {
                        start: pos,
                        end: cursor + 1,
                        kind: JsonKind::Array(elements),
                    },
                    cursor + 1,
                ));
            }
            loop {
                let (value, after_value) = scan_json_value(bytes, cursor)?;
                elements.push(value);
                cursor = scan_ws(bytes, after_value);
                match bytes.get(cursor) {
                    Some(&b',') => cursor += 1,
                    Some(&b']') => {
                        return Ok((
                            JsonSpan {
                                start: pos,
                                end: cursor + 1,
                                kind: JsonKind::Array(elements),
                            },
                            cursor + 1,
                        ));
                    }
                    _ => {
                        return Err(RenderError::GltfParse(
                            "array element lacks ',' or ']' in GLB JSON".to_string(),
                        ));
                    }
                }
            }
        }
        b'"' => {
            let (_, end) = scan_json_string(bytes, pos)?;
            Ok((
                JsonSpan {
                    start: pos,
                    end,
                    kind: JsonKind::Scalar,
                },
                end,
            ))
        }
        _ => {
            let mut end = pos;
            while end < bytes.len()
                && !matches!(
                    bytes[end],
                    b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r'
                )
            {
                end += 1;
            }
            if end == pos {
                return Err(RenderError::GltfParse(format!(
                    "unrecognized token at byte {pos} in GLB JSON"
                )));
            }
            Ok((
                JsonSpan {
                    start: pos,
                    end,
                    kind: JsonKind::Scalar,
                },
                end,
            ))
        }
    }
}

/// Splice the authoring step's additions into the
/// original JSON text. `texcoord_entries` carries
/// (mesh index, primitive index, accessor index)
/// in document order; each entry is written under
/// the attribute name `target_name`.
fn splice_json(
    json_text: &str,
    new_buffer_len: usize,
    new_view_texts: &[String],
    new_accessor_texts: &[String],
    texcoord_entries: &[(usize, usize, usize)],
    target_name: &str,
) -> Result<String, RenderError> {
    let bytes = json_text.as_bytes();
    let (root, root_end) = scan_json_value(bytes, 0)?;
    if !matches!(root.kind, JsonKind::Object(_)) {
        return Err(RenderError::GltfParse(
            "GLB JSON root is not an object".to_string(),
        ));
    }
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    // Buffer 0's byteLength digits.
    let buffers = root
        .key("buffers")
        .ok_or_else(|| RenderError::GltfParse("GLB JSON carries no buffers".to_string()))?;
    let buffer0 = buffers
        .elements()
        .first()
        .ok_or_else(|| RenderError::GltfParse("GLB JSON buffers is empty".to_string()))?;
    let byte_length = buffer0
        .key("byteLength")
        .ok_or_else(|| RenderError::GltfParse("buffer 0 carries no byteLength".to_string()))?;
    edits.push((
        byte_length.start,
        byte_length.end,
        new_buffer_len.to_string(),
    ));
    // The appended buffer views (one per primitive,
    // each covering exactly its accessor's payload:
    // the renderer's accessor reader slices a view
    // from the accessor's offset, so a view shared
    // across offset accessors would overrun).
    let views = root
        .key("bufferViews")
        .ok_or_else(|| RenderError::GltfParse("GLB JSON carries no bufferViews".to_string()))?;
    if !new_view_texts.is_empty() {
        let joined = new_view_texts.join(",");
        let insert = if views.elements().is_empty() {
            joined
        } else {
            format!(",{joined}")
        };
        edits.push((views.end - 1, views.end - 1, insert));
    }
    // The appended accessors.
    let accessors = root
        .key("accessors")
        .ok_or_else(|| RenderError::GltfParse("GLB JSON carries no accessors".to_string()))?;
    if !new_accessor_texts.is_empty() {
        let joined = new_accessor_texts.join(",");
        let insert = if accessors.elements().is_empty() {
            joined
        } else {
            format!(",{joined}")
        };
        edits.push((accessors.end - 1, accessors.end - 1, insert));
    }
    // One target-set entry per authored primitive.
    let meshes = root
        .key("meshes")
        .ok_or_else(|| RenderError::GltfParse("GLB JSON carries no meshes".to_string()))?;
    for &(mesh_index, primitive_index, accessor_index) in texcoord_entries {
        let mesh = meshes.elements().get(mesh_index).ok_or_else(|| {
            RenderError::GltfParse(format!("mesh {mesh_index} vanished during surgery"))
        })?;
        let primitives = mesh.key("primitives").ok_or_else(|| {
            RenderError::GltfParse(format!("mesh {mesh_index} carries no primitives"))
        })?;
        let prim = primitives.elements().get(primitive_index).ok_or_else(|| {
            RenderError::GltfParse(format!(
                "primitive {primitive_index} of mesh {mesh_index} vanished during surgery"
            ))
        })?;
        let attributes = prim.key("attributes").ok_or_else(|| {
            RenderError::GltfParse("primitive carries no attributes during surgery".to_string())
        })?;
        let insert = match &attributes.kind {
            JsonKind::Object(members) if members.is_empty() => {
                format!("\"{target_name}\":{accessor_index}")
            }
            JsonKind::Object(_) => format!(",\"{target_name}\":{accessor_index}"),
            _ => {
                return Err(RenderError::GltfParse(
                    "primitive attributes is not an object".to_string(),
                ));
            }
        };
        edits.push((attributes.end - 1, attributes.end - 1, insert));
    }
    // Apply from the last edit to the first so
    // earlier spans stay valid.
    edits.sort_by_key(|(start, _, _)| *start);
    let mut out = json_text[..root_end].to_string();
    for (start, end, replacement) in edits.iter().rev() {
        out.replace_range(start..end, replacement);
    }
    // The splice must still parse — and to the
    // document this step intends (checked in full by
    // the gate census; here: parses at all).
    serde_json::from_str::<serde_json::Value>(&out).map_err(|e| {
        RenderError::Document(format!("lightmap-uv: spliced JSON does not parse: {e}"))
    })?;
    Ok(out)
}

// ----------------------------------------------------------------
// The authoring step: GLB in, GLB + report out.

/// Author lightmap UVs into the params' target set
/// (TEXCOORD_1 by default, TEXCOORD_2 on the finish
/// route) for every non-excluded primitive of a GLB.
/// Append-only surgery: the returned bytes carry the
/// input's chunks plus one appended buffer view, one
/// appended accessor per authored primitive, and the
/// target-set attribute entries. Primitives excluded
/// by name substring are skipped and recorded. Any
/// refusal aborts the whole step — no partial
/// output exists.
pub fn author_lightmap_uv(
    glb_bytes: &[u8],
    params: &LightmapParams,
) -> Result<(Vec<u8>, AuthorReport), RenderError> {
    params.validate()?;
    let read = parse_glb(glb_bytes)?;
    let input_sha256 = crate::compare::sha256_hex(glb_bytes);
    let buffers = read
        .json
        .get("buffers")
        .and_then(|b| b.as_array())
        .ok_or_else(|| refusal("GLB carries no buffers array".to_string()))?;
    if buffers.len() != 1 {
        return Err(refusal(format!(
            "GLB carries {} buffers; this step appends to a single embedded buffer",
            buffers.len()
        )));
    }
    if buffers[0].get("uri").is_some() {
        return Err(refusal(
            "buffer 0 is external (carries a uri); this step appends to an embedded buffer"
                .to_string(),
        ));
    }
    let buffer_len = json_usize(
        buffers[0]
            .get("byteLength")
            .ok_or_else(|| refusal("buffer 0 carries no byteLength".to_string()))?,
        "buffer byteLength",
    )?;
    if read.bin.len() < buffer_len {
        return Err(RenderError::GltfParse(format!(
            "binary chunk ({} bytes) is shorter than buffer 0 ({buffer_len} bytes)",
            read.bin.len()
        )));
    }
    let meshes = read
        .json
        .get("meshes")
        .and_then(|m| m.as_array())
        .ok_or_else(|| refusal("GLB carries no meshes array".to_string()))?;
    if meshes.is_empty() {
        return Err(refusal("GLB carries no meshes".to_string()));
    }

    // Author every non-excluded primitive first; the
    // surgery happens only once all of them have UVs.
    let target_name = params.target_name();
    let mut authored: Vec<(usize, usize, Vec<[f32; 2]>)> = Vec::new();
    let mut reports: Vec<PrimitiveReport> = Vec::new();
    let mut excluded_primitives: Vec<ExcludedPrimitive> = Vec::new();
    for (mesh_index, mesh) in meshes.iter().enumerate() {
        let mesh_name = mesh
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let primitives = mesh
            .get("primitives")
            .and_then(|p| p.as_array())
            .ok_or_else(|| refusal(format!("mesh {mesh_name} carries no primitives array")))?;
        for (primitive_index, prim) in primitives.iter().enumerate() {
            // Exclusion by name comes first: an
            // excluded primitive is not authored, is
            // not refused over (even if it already
            // carries the target set), and is recorded.
            if let Some(matched) = params.exclusion_for(&mesh_name) {
                excluded_primitives.push(ExcludedPrimitive {
                    mesh_index,
                    primitive_index,
                    mesh_name: mesh_name.clone(),
                    matched_exclude: matched.to_string(),
                });
                continue;
            }
            let attributes = prim
                .get("attributes")
                .and_then(|a| a.as_object())
                .ok_or_else(|| {
                    refusal(format!(
                        "mesh {mesh_name} primitive {primitive_index} carries no attributes"
                    ))
                })?;
            if attributes.contains_key(target_name) {
                return Err(refusal(format!(
                    "mesh {mesh_name} primitive {primitive_index} already carries \
                     {target_name}; this step authors {target_name}, never overwrites it"
                )));
            }
            let position_index = attributes
                .get("POSITION")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| {
                    refusal(format!(
                        "mesh {mesh_name} primitive {primitive_index} carries no POSITION"
                    ))
                })? as usize;
            let (pos_raw, pos_type) = read_accessor(&read.json, &read.bin, position_index)?;
            if pos_type != "VEC3" {
                return Err(refusal(format!(
                    "mesh {mesh_name} primitive {primitive_index}: POSITION is \
                     {pos_type}, expected VEC3"
                )));
            }
            let positions: Vec<[f64; 3]> = pos_raw
                .chunks_exact(3)
                .map(|c| [c[0], c[1], c[2]])
                .collect();
            let indices_index = prim
                .get("indices")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| {
                    refusal(format!(
                        "mesh {mesh_name} primitive {primitive_index} is not indexed; \
                         this step authors per-vertex UVs for indexed primitives"
                    ))
                })? as usize;
            let (idx_raw, idx_type) = read_accessor(&read.json, &read.bin, indices_index)?;
            if idx_type != "SCALAR" {
                return Err(refusal(format!(
                    "mesh {mesh_name} primitive {primitive_index}: indices are \
                     {idx_type}, expected SCALAR"
                )));
            }
            if idx_raw.len() % 3 != 0 {
                return Err(refusal(format!(
                    "mesh {mesh_name} primitive {primitive_index}: index count {} \
                     is not a multiple of 3",
                    idx_raw.len()
                )));
            }
            let mut faces: Vec<[usize; 3]> = Vec::with_capacity(idx_raw.len() / 3);
            for tri in idx_raw.chunks_exact(3) {
                let mut face = [0_usize; 3];
                for (k, &raw) in tri.iter().enumerate() {
                    let v = raw as usize;
                    if raw < 0.0 || v >= positions.len() {
                        return Err(refusal(format!(
                            "mesh {mesh_name} primitive {primitive_index}: index \
                             {raw} references a vertex outside 0..{}",
                            positions.len()
                        )));
                    }
                    face[k] = v;
                }
                faces.push(face);
            }
            let (uvs, report) = author_primitive(
                &positions,
                &faces,
                params,
                mesh_index,
                primitive_index,
                &mesh_name,
            )?;
            authored.push((mesh_index, primitive_index, uvs));
            reports.push(report);
        }
    }

    if authored.is_empty() {
        return Err(refusal(format!(
            "every primitive was excluded by name ({} excluded); there is \
             nothing to author {target_name} into",
            excluded_primitives.len()
        )));
    }

    // Append-only surgery.
    let mut payload: Vec<u8> = Vec::new();
    let mut accessor_offsets: Vec<usize> = Vec::with_capacity(authored.len());
    for (_, _, uvs) in &authored {
        accessor_offsets.push(payload.len());
        for uv in uvs {
            payload.extend_from_slice(&uv[0].to_le_bytes());
            payload.extend_from_slice(&uv[1].to_le_bytes());
        }
    }
    let appended_bytes = payload.len();
    let append_start = buffer_len.div_ceil(4) * 4;
    let new_view_index = read
        .json
        .get("bufferViews")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let first_new_accessor = read
        .json
        .get("accessors")
        .and_then(|a| a.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let mut new_view_texts: Vec<String> = Vec::with_capacity(authored.len());
    for (k, (_, _, uvs)) in authored.iter().enumerate() {
        // Literal fragment text in sorted key order
        // (see the module header): build-graph-invariant
        // by construction, unlike a serde_json::json!
        // object whose key order follows preserve_order.
        new_view_texts.push(format!(
            "{{\"buffer\":0,\"byteLength\":{},\"byteOffset\":{}}}",
            uvs.len() * 8,
            append_start + accessor_offsets[k],
        ));
    }
    let mut new_accessor_texts: Vec<String> = Vec::with_capacity(authored.len());
    for (k, (_, _, uvs)) in authored.iter().enumerate() {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for uv in uvs {
            for c in 0..2 {
                min[c] = min[c].min(uv[c]);
                max[c] = max[c].max(uv[c]);
            }
        }
        // Literal fragment text in sorted key order,
        // as with the bufferView fragments above. Only
        // the min/max arrays pass through serde_json:
        // an array has no keys, so its encoding is
        // preserve_order-independent, and its numbers
        // keep serde_json's float formatting exactly.
        let min_text =
            serde_json::to_string(&[f64::from(min[0]), f64::from(min[1])]).map_err(|e| {
                RenderError::Document(format!("lightmap-uv: fragment encode failed: {e}"))
            })?;
        let max_text =
            serde_json::to_string(&[f64::from(max[0]), f64::from(max[1])]).map_err(|e| {
                RenderError::Document(format!("lightmap-uv: fragment encode failed: {e}"))
            })?;
        new_accessor_texts.push(format!(
            "{{\"bufferView\":{},\"byteOffset\":0,\"componentType\":5126,\"count\":{},\"max\":{},\"min\":{},\"type\":\"VEC2\"}}",
            new_view_index + k,
            uvs.len(),
            max_text,
            min_text,
        ));
    }
    let texcoord_entries: Vec<(usize, usize, usize)> = authored
        .iter()
        .enumerate()
        .map(|(k, (mesh_index, primitive_index, _))| {
            (*mesh_index, *primitive_index, first_new_accessor + k)
        })
        .collect();
    let spliced = splice_json(
        &read.json_text,
        append_start + appended_bytes,
        &new_view_texts,
        &new_accessor_texts,
        &texcoord_entries,
        target_name,
    )?;
    let mut json_bytes = spliced.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin_out: Vec<u8> = Vec::with_capacity(append_start + appended_bytes + 4);
    bin_out.extend_from_slice(&read.bin[..buffer_len]);
    bin_out.resize(append_start, 0);
    bin_out.extend_from_slice(&payload);
    while bin_out.len() % 4 != 0 {
        bin_out.push(0);
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin_out.len();
    let mut out: Vec<u8> = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_out.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin_out);
    let output_sha256 = crate::compare::sha256_hex(&out);
    Ok((
        out,
        AuthorReport {
            target_set: params.target_set,
            excludes: params.excludes.clone(),
            primitives: reports,
            excluded_primitives,
            input_sha256,
            output_sha256,
            appended_bytes,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal synthetic GLB: one mesh, one
    /// primitive, POSITION + indices (+ TEXCOORD_1
    /// when `with_texcoord1`).
    fn synthetic_glb(positions: &[[f32; 3]], indices: &[u32], with_texcoord1: bool) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        for p in positions {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let idx_offset = bin.len();
        for i in indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let uv_offset = bin.len();
        if with_texcoord1 {
            for _ in positions {
                bin.extend_from_slice(&0.0_f32.to_le_bytes());
                bin.extend_from_slice(&0.0_f32.to_le_bytes());
            }
        }
        let mut attributes = serde_json::json!({ "POSITION": 0 });
        let mut accessors = vec![
            serde_json::json!({
                "bufferView": 0, "componentType": 5126, "count": positions.len(),
                "type": "VEC3",
                "min": [-1.0, -1.0, -1.0], "max": [1.0, 1.0, 1.0],
            }),
            serde_json::json!({
                "bufferView": 1, "componentType": 5125, "count": indices.len(),
                "type": "SCALAR",
            }),
        ];
        let mut views = vec![
            serde_json::json!({ "buffer": 0, "byteOffset": 0, "byteLength": idx_offset }),
            serde_json::json!({
                "buffer": 0, "byteOffset": idx_offset,
                "byteLength": bin.len() - idx_offset,
            }),
        ];
        if with_texcoord1 {
            views.push(serde_json::json!({
                "buffer": 0, "byteOffset": uv_offset,
                "byteLength": bin.len() - uv_offset,
            }));
            accessors.push(serde_json::json!({
                "bufferView": 2, "componentType": 5126, "count": positions.len(),
                "type": "VEC2",
            }));
            attributes["TEXCOORD_1"] = serde_json::json!(2);
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let doc = serde_json::json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": views,
            "accessors": accessors,
            "meshes": [{
                "name": "Synthetic",
                "primitives": [{ "attributes": attributes, "indices": 1 }],
            }],
        });
        let mut json_bytes = serde_json::to_vec(&doc).expect("json");
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2_u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        out
    }

    /// Multi-mesh synthetic GLB: each entry is
    /// (mesh name, positions, indices, extra UV sets
    /// carried). Carried sets get deterministic,
    /// per-vertex distinct values so a byte change
    /// anywhere in them is visible.
    fn synthetic_glb_multi(meshes: &[(&str, &[[f32; 3]], &[u32], &[&str])]) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let mut accessors: Vec<serde_json::Value> = Vec::new();
        let mut views: Vec<serde_json::Value> = Vec::new();
        let mut mesh_docs: Vec<serde_json::Value> = Vec::new();
        for (name, positions, indices, sets) in meshes {
            let mut push_view = |bin: &mut Vec<u8>, bytes: &[u8]| -> usize {
                while bin.len() % 4 != 0 {
                    bin.push(0);
                }
                let offset = bin.len();
                bin.extend_from_slice(bytes);
                views.push(serde_json::json!({
                    "buffer": 0, "byteOffset": offset, "byteLength": bytes.len(),
                }));
                views.len() - 1
            };
            let mut pos_bytes: Vec<u8> = Vec::new();
            for p in *positions {
                for c in p {
                    pos_bytes.extend_from_slice(&c.to_le_bytes());
                }
            }
            let pos_view = push_view(&mut bin, &pos_bytes);
            accessors.push(serde_json::json!({
                "bufferView": pos_view, "componentType": 5126,
                "count": positions.len(), "type": "VEC3",
                "min": [-1.0, -1.0, -1.0], "max": [1.0, 1.0, 1.0],
            }));
            let position_accessor = accessors.len() - 1;
            let mut idx_bytes: Vec<u8> = Vec::new();
            for i in *indices {
                idx_bytes.extend_from_slice(&i.to_le_bytes());
            }
            let idx_view = push_view(&mut bin, &idx_bytes);
            accessors.push(serde_json::json!({
                "bufferView": idx_view, "componentType": 5125,
                "count": indices.len(), "type": "SCALAR",
            }));
            let index_accessor = accessors.len() - 1;
            let mut attributes = serde_json::json!({ "POSITION": position_accessor });
            for set in *sets {
                let base: f32 = if *set == "TEXCOORD_1" { 0.125 } else { 0.375 };
                let mut uv_bytes: Vec<u8> = Vec::new();
                for (i, _) in positions.iter().enumerate() {
                    let u = base + 0.0625 * i as f32;
                    let v = 0.875 - 0.0625 * i as f32;
                    uv_bytes.extend_from_slice(&u.to_le_bytes());
                    uv_bytes.extend_from_slice(&v.to_le_bytes());
                }
                let uv_view = push_view(&mut bin, &uv_bytes);
                accessors.push(serde_json::json!({
                    "bufferView": uv_view, "componentType": 5126,
                    "count": positions.len(), "type": "VEC2",
                }));
                attributes[*set] = serde_json::json!(accessors.len() - 1);
            }
            mesh_docs.push(serde_json::json!({
                "name": name,
                "primitives": [{ "attributes": attributes, "indices": index_accessor }],
            }));
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let doc = serde_json::json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": views,
            "accessors": accessors,
            "meshes": mesh_docs,
        });
        let mut json_bytes = serde_json::to_vec(&doc).expect("json");
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2_u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        out
    }

    /// The raw bytes one accessor's payload occupies
    /// in the binary chunk (VEC2 f32 accessors only —
    /// the UV sets these tests compare byte-for-byte).
    fn accessor_bytes(glb: &[u8], accessor_index: usize) -> Vec<u8> {
        let read = parse_glb(glb).expect("glb parses");
        let accessor = &read.json["accessors"][accessor_index];
        let view_index = accessor["bufferView"].as_u64().expect("view") as usize;
        let view = &read.json["bufferViews"][view_index];
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize
            + accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
        let count = accessor["count"].as_u64().expect("count") as usize;
        read.bin[start..start + count * 8].to_vec()
    }

    fn texcoord_of(glb: &[u8], mesh_index: usize, set_name: &str) -> Option<Vec<[f64; 2]>> {
        let read = parse_glb(glb).expect("glb parses");
        let acc = read.json["meshes"][mesh_index]["primitives"][0]["attributes"]
            .get(set_name)?
            .as_u64()? as usize;
        let (values, type_name) = read_accessor(&read.json, &read.bin, acc).expect("read");
        assert_eq!(type_name, "VEC2");
        Some(values.chunks_exact(2).map(|c| [c[0], c[1]]).collect())
    }

    fn texcoord1_of(glb: &[u8]) -> Vec<[f64; 2]> {
        let read = parse_glb(glb).expect("output parses");
        let acc_index = read.json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"]
            .as_u64()
            .expect("TEXCOORD_1 present") as usize;
        let (values, type_name) = read_accessor(&read.json, &read.bin, acc_index).expect("read");
        assert_eq!(type_name, "VEC2");
        values.chunks_exact(2).map(|c| [c[0], c[1]]).collect()
    }

    #[test]
    fn single_triangle_gets_a_true_shape_uv() {
        // A 3-4-5 right triangle in the z=0 plane.
        let glb = synthetic_glb(
            &[[0.0, 0.0, 0.0], [0.3, 0.0, 0.0], [0.0, 0.4, 0.0]],
            &[0, 1, 2],
            false,
        );
        let (out, report) =
            author_lightmap_uv(&glb, &LightmapParams::default()).expect("authoring succeeds");
        let uvs = texcoord1_of(&out);
        assert_eq!(uvs.len(), 3);
        for uv in &uvs {
            assert!((0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]));
        }
        // The UV triangle preserves the 3D shape up
        // to the uniform scale: side ratios 3:4:5.
        let d = |a: [f64; 2], b: [f64; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        let (d01, d02, d12) = (d(uvs[0], uvs[1]), d(uvs[0], uvs[2]), d(uvs[1], uvs[2]));
        assert!(
            (d01 / d02 - 0.75).abs() < 1e-5,
            "3:4 ratio, got {}",
            d01 / d02
        );
        assert!(
            (d12 / d02 - 1.25).abs() < 1e-5,
            "5:4 ratio, got {}",
            d12 / d02
        );
        assert_eq!(report.primitives[0].islands, 1);
        assert_eq!(report.primitives[0].zero_area_faces, 0);
    }

    #[test]
    fn twin_runs_are_byte_identical() {
        let glb = synthetic_glb(
            &[
                [0.0, 0.0, 0.0],
                [0.3, 0.0, 0.0],
                [0.0, 0.4, 0.0],
                [0.3, 0.4, 0.0],
            ],
            &[0, 1, 2, 2, 1, 3],
            false,
        );
        let (a, _) = author_lightmap_uv(&glb, &LightmapParams::default()).expect("run A");
        let (b, _) = author_lightmap_uv(&glb, &LightmapParams::default()).expect("run B");
        assert_eq!(a, b, "same input + parameters must give identical bytes");
    }

    #[test]
    fn appended_fragments_use_sorted_key_order() {
        // Regression control for V2 finding F-3: the
        // appended bufferView/accessor fragments must
        // carry sorted keys (max before min) regardless
        // of serde_json's preserve_order feature state,
        // which the build graph toggles. The fixture's
        // own objects are built with json! and may carry
        // either order; only the appended fragments —
        // the last bufferView and the last accessor —
        // are asserted.
        let glb = synthetic_glb(
            &[[0.0, 0.0, 0.0], [0.4, 0.0, 0.0], [0.0, 0.3, 0.0]],
            &[0, 1, 2],
            false,
        );
        let (out, _) = author_lightmap_uv(&glb, &LightmapParams::default()).expect("authoring");
        let read = parse_glb(&out).expect("output parses");
        let text = &read.json_text;
        // Appended accessor: the final accessor object,
        // ending in "type":"VEC2"} just before the
        // accessors array closes.
        let acc_end = text
            .rfind("\"type\":\"VEC2\"}")
            .expect("appended accessor present");
        let acc_start = text[..acc_end].rfind('{').expect("accessor object start");
        let acc = &text[acc_start..=acc_end + "\"type\":\"VEC2\"}".len()];
        assert!(
            acc.starts_with("{\"bufferView\":"),
            "accessor opens with bufferView: {acc}"
        );
        let max_at = acc.find("\"max\":").expect("max present");
        let min_at = acc.find("\"min\":").expect("min present");
        assert!(max_at < min_at, "sorted order is max before min: {acc}");
        // Appended bufferView: literal sorted text.
        assert!(
            text.contains("{\"buffer\":0,\"byteLength\":24,\"byteOffset\":"),
            "appended bufferView carries sorted literal keys"
        );
    }

    #[test]
    fn shared_vertex_islands_do_not_overlap() {
        // Two triangles sharing an edge, bent 90
        // degrees: one island, projection must stay
        // injective (checked by the tool's census;
        // here by an explicit area check).
        let glb = synthetic_glb(
            &[
                [0.0, 0.0, 0.0],
                [0.2, 0.0, 0.0],
                [0.0, 0.2, 0.0],
                [0.0, 0.0, 0.2],
            ],
            &[0, 1, 2, 1, 0, 3],
            false,
        );
        let (out, report) =
            author_lightmap_uv(&glb, &LightmapParams::default()).expect("authoring succeeds");
        assert_eq!(report.primitives[0].islands, 1);
        let uvs = texcoord1_of(&out);
        let tris = [[uvs[0], uvs[1], uvs[2]], [uvs[1], uvs[0], uvs[3]]];
        assert_eq!(count_overlapping_pairs(&tris, OVERLAP_EPS_UV2), 0);
    }

    #[test]
    fn nan_position_is_refused_by_name() {
        let glb = synthetic_glb(
            &[[0.0, 0.0, 0.0], [f32::NAN, 0.0, 0.0], [0.0, 0.4, 0.0]],
            &[0, 1, 2],
            false,
        );
        let err =
            author_lightmap_uv(&glb, &LightmapParams::default()).expect_err("NaN must refuse");
        let text = err.to_string();
        assert!(text.contains("Synthetic"), "refusal names the mesh: {text}");
        assert!(
            text.contains("non-finite"),
            "refusal names the cause: {text}"
        );
    }

    #[test]
    fn existing_texcoord1_is_refused_by_name() {
        let glb = synthetic_glb(
            &[[0.0, 0.0, 0.0], [0.3, 0.0, 0.0], [0.0, 0.4, 0.0]],
            &[0, 1, 2],
            true,
        );
        let err = author_lightmap_uv(&glb, &LightmapParams::default())
            .expect_err("existing TEXCOORD_1 must refuse");
        assert!(err.to_string().contains("already carries TEXCOORD_1"));
    }

    #[test]
    fn finish_route_authors_texcoord2_and_preserves_texcoord1_bytes() {
        // Pin-shaped fixture: a quad already carrying
        // a TEXCOORD_1 data set with distinct values.
        let quad: [[f32; 3]; 4] = [
            [0.0, 0.0, 0.0],
            [0.3, 0.0, 0.0],
            [0.0, 0.4, 0.0],
            [0.3, 0.4, 0.0],
        ];
        let glb = synthetic_glb_multi(&[("PinBody", &quad, &[0, 1, 2, 2, 1, 3], &["TEXCOORD_1"])]);
        let before = parse_glb(&glb).expect("input parses");
        let tex1_accessor = before.json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"]
            .as_u64()
            .expect("TEXCOORD_1 index") as usize;
        let tex1_bytes_before = accessor_bytes(&glb, tex1_accessor);
        let params = LightmapParams {
            target_set: 2,
            ..LightmapParams::default()
        };
        let (out, report) = author_lightmap_uv(&glb, &params).expect("finish authoring");
        assert_eq!(report.target_set, 2);
        // TEXCOORD_1 is byte-identical: same accessor
        // index, same payload bytes, and the whole
        // original binary chunk survives as a prefix.
        let after = parse_glb(&out).expect("output parses");
        assert_eq!(
            after.json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"]
                .as_u64()
                .expect("TEXCOORD_1 still present"),
            tex1_accessor as u64
        );
        assert_eq!(accessor_bytes(&out, tex1_accessor), tex1_bytes_before);
        assert_eq!(after.bin[..before.bin.len()], before.bin[..]);
        // TEXCOORD_2 was authored, in range.
        let uvs = texcoord_of(&out, 0, "TEXCOORD_2").expect("TEXCOORD_2 authored");
        assert_eq!(uvs.len(), 4);
        for uv in &uvs {
            assert!((0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]));
        }
    }

    #[test]
    fn existing_texcoord2_is_refused_for_target_set_2_only() {
        let glb = synthetic_glb_multi(&[(
            "PinBody",
            &[[0.0, 0.0, 0.0], [0.3, 0.0, 0.0], [0.0, 0.4, 0.0]],
            &[0, 1, 2],
            &["TEXCOORD_2"],
        )]);
        let params = LightmapParams {
            target_set: 2,
            ..LightmapParams::default()
        };
        let err = author_lightmap_uv(&glb, &params)
            .expect_err("existing TEXCOORD_2 must refuse for target set 2");
        assert!(
            err.to_string().contains("already carries TEXCOORD_2"),
            "refusal names the target set: {err}"
        );
        // The same fixture under the default target
        // set authors TEXCOORD_1 without complaint:
        // the refusal trips for the TARGET set only.
        let (_out, report) =
            author_lightmap_uv(&glb, &LightmapParams::default()).expect("target 1 authors");
        assert_eq!(report.target_set, 1);
    }

    #[test]
    fn invalid_target_set_is_refused() {
        let glb = synthetic_glb(
            &[[0.0, 0.0, 0.0], [0.3, 0.0, 0.0], [0.0, 0.4, 0.0]],
            &[0, 1, 2],
            false,
        );
        let params = LightmapParams {
            target_set: 3,
            ..LightmapParams::default()
        };
        let err = author_lightmap_uv(&glb, &params).expect_err("target set 3 must refuse");
        assert!(err.to_string().contains("target set 3 is not 1 or 2"));
    }

    #[test]
    fn exclude_skips_named_primitive_and_records_it() {
        let quad: [[f32; 3]; 4] = [
            [0.0, 0.0, 0.0],
            [0.3, 0.0, 0.0],
            [0.0, 0.4, 0.0],
            [0.3, 0.4, 0.0],
        ];
        let tri: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [0.3, 0.0, 0.0], [0.0, 0.4, 0.0]];
        let glb = synthetic_glb_multi(&[
            ("Prima_Body", &quad, &[0, 1, 2, 2, 1, 3], &[]),
            ("Prima_HairChunk", &tri, &[0, 1, 2], &[]),
        ]);
        let params = LightmapParams {
            excludes: vec!["hair".to_string()],
            ..LightmapParams::default()
        };
        let (out, report) = author_lightmap_uv(&glb, &params).expect("authoring with exclusion");
        // Only the body was authored; the hair
        // primitive is recorded as excluded (the
        // lowercase pattern matched case-insensitively).
        assert_eq!(report.primitives.len(), 1);
        assert_eq!(report.primitives[0].mesh_name, "Prima_Body");
        assert_eq!(report.excluded_primitives.len(), 1);
        assert_eq!(report.excluded_primitives[0].mesh_name, "Prima_HairChunk");
        assert_eq!(report.excluded_primitives[0].matched_exclude, "hair");
        assert_eq!(report.excludes, vec!["hair".to_string()]);
        // The output agrees: body carries the authored
        // set, hair carries nothing new.
        assert!(texcoord_of(&out, 0, "TEXCOORD_1").is_some());
        assert!(texcoord_of(&out, 1, "TEXCOORD_1").is_none());
    }

    #[test]
    fn excluded_primitive_carrying_target_set_does_not_refuse() {
        // The Prima shape: the hair primitive already
        // carries TEXCOORD_1. Excluded by name, it must
        // not trip the existing-set refusal, and its
        // TEXCOORD_1 bytes stay untouched.
        let tri: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [0.3, 0.0, 0.0], [0.0, 0.4, 0.0]];
        let glb = synthetic_glb_multi(&[
            ("Prima_Body", &tri, &[0, 1, 2], &[]),
            ("Prima_HairChunk", &tri, &[0, 1, 2], &["TEXCOORD_1"]),
        ]);
        let before = parse_glb(&glb).expect("input parses");
        let hair_tex1 = before.json["meshes"][1]["primitives"][0]["attributes"]["TEXCOORD_1"]
            .as_u64()
            .expect("hair TEXCOORD_1") as usize;
        let hair_bytes = accessor_bytes(&glb, hair_tex1);
        let params = LightmapParams {
            excludes: vec!["Hair".to_string()],
            ..LightmapParams::default()
        };
        let (out, report) = author_lightmap_uv(&glb, &params).expect("exclusion avoids refusal");
        assert_eq!(report.primitives.len(), 1);
        assert_eq!(accessor_bytes(&out, hair_tex1), hair_bytes);
    }

    #[test]
    fn excluding_everything_is_refused() {
        let glb = synthetic_glb(
            &[[0.0, 0.0, 0.0], [0.3, 0.0, 0.0], [0.0, 0.4, 0.0]],
            &[0, 1, 2],
            false,
        );
        let params = LightmapParams {
            excludes: vec!["Synthetic".to_string()],
            ..LightmapParams::default()
        };
        let err = author_lightmap_uv(&glb, &params).expect_err("excluding all must refuse");
        assert!(err.to_string().contains("every primitive was excluded"));
    }

    #[test]
    fn zero_area_sliver_is_carried_and_counted() {
        // One real triangle plus a coincident-
        // position sliver sharing its vertices.
        let glb = synthetic_glb(
            &[
                [0.0, 0.0, 0.0],
                [0.3, 0.0, 0.0],
                [0.0, 0.4, 0.0],
                [0.0, 0.0, 0.0],
            ],
            &[0, 1, 2, 0, 1, 3],
            false,
        );
        let (_out, report) =
            author_lightmap_uv(&glb, &LightmapParams::default()).expect("slivers are carried");
        assert_eq!(report.primitives[0].zero_area_faces, 1);
    }

    #[test]
    fn all_degenerate_mesh_is_refused_by_name() {
        let glb = synthetic_glb(
            &[[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.4, 0.0]],
            &[0, 1, 2],
            false,
        );
        let err = author_lightmap_uv(&glb, &LightmapParams::default())
            .expect_err("no chartable surface must refuse");
        assert!(err.to_string().contains("no chartable surface"));
    }

    #[test]
    fn surgery_preserves_every_original_accessor() {
        let positions = [
            [0.0, 0.0, 0.0],
            [0.3, 0.0, 0.0],
            [0.0, 0.4, 0.0],
            [0.3, 0.4, 0.0],
        ];
        let glb = synthetic_glb(&positions, &[0, 1, 2, 2, 1, 3], false);
        let before = parse_glb(&glb).expect("input parses");
        let before_accessors = before.json["accessors"]
            .as_array()
            .expect("accessors")
            .len();
        let before_views = before.json["bufferViews"].as_array().expect("views").len();
        let (out, _) = author_lightmap_uv(&glb, &LightmapParams::default()).expect("authoring");
        let after = parse_glb(&out).expect("output parses");
        // The original binary prefix is byte-identical.
        assert_eq!(after.bin[..before.bin.len()], before.bin[..]);
        // Original accessors decode identically and
        // sit at the same indices; exactly one view
        // and one accessor were appended.
        for i in 0..before_accessors {
            let (a, _) = read_accessor(&before.json, &before.bin, i).expect("before");
            let (b, _) = read_accessor(&after.json, &after.bin, i).expect("after");
            assert_eq!(a, b, "accessor {i} changed");
        }
        assert_eq!(
            after.json["bufferViews"].as_array().expect("views").len(),
            before_views + 1
        );
        assert_eq!(
            after.json["accessors"].as_array().expect("accessors").len(),
            before_accessors + 1
        );
    }

    #[test]
    fn splice_preserves_untouched_literals_byte_for_byte() {
        // A node rotation literal with more digits
        // than an f64 round-trip preserves: a
        // re-serializing surgery would rewrite its
        // last digits; the span splice must not.
        let literal = "3.1808706779656863e-09";
        let positions: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [0.3, 0.0, 0.0], [0.0, 0.4, 0.0]];
        let mut bin: Vec<u8> = Vec::new();
        for p in positions {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let idx_offset = bin.len();
        for i in [0_u32, 1, 2] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let json_text = format!(
            "{{\"asset\":{{\"version\":\"2.0\"}},\
             \"buffers\":[{{\"byteLength\":{bin_len}}}],\
             \"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":{idx_offset}}},\
             {{\"buffer\":0,\"byteOffset\":{idx_offset},\"byteLength\":12}}],\
             \"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\"}},\
             {{\"bufferView\":1,\"componentType\":5125,\"count\":3,\"type\":\"SCALAR\"}}],\
             \"meshes\":[{{\"name\":\"Lit\",\"primitives\":[{{\"attributes\":{{\"POSITION\":0}},\"indices\":1}}]}}],\
             \"nodes\":[{{\"name\":\"joint\",\"rotation\":[0.0,{literal},0.0,1.0]}}]}}",
            bin_len = bin.len(),
            idx_offset = idx_offset,
        );
        let mut json_bytes = json_text.into_bytes();
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin);
        let (out, _) = author_lightmap_uv(&glb, &LightmapParams::default()).expect("authoring");
        let read = parse_glb(&out).expect("output parses");
        assert!(
            read.json_text.contains(literal),
            "untouched literal must survive verbatim; json: {}",
            read.json_text
        );
        // And the parsed rotation value is the
        // correctly-rounded reading of that literal.
        let parsed = read.json["nodes"][0]["rotation"][1]
            .as_f64()
            .expect("number");
        assert_eq!(parsed, 3.1808706779656863e-09_f64);
    }

    #[test]
    fn intersection_area_basics() {
        let a = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let disjoint = [[2.0, 2.0], [3.0, 2.0], [2.0, 3.0]];
        assert_eq!(tri_intersection_area(a, disjoint), 0.0);
        let half = [[0.5, 0.0], [1.5, 0.0], [0.5, 1.0]];
        assert!(tri_intersection_area(a, half) > 0.1);
        // Sharing exactly one edge: zero area.
        let edge_share = [[1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];
        assert_eq!(tri_intersection_area(a, edge_share), 0.0);
    }

    #[test]
    fn jacobi_finds_the_plane_normal() {
        // Points in the z=0 plane: covariance has a
        // zero eigenvalue whose vector is +z (after
        // the sign convention).
        let mut cov = [[0.0; 3]; 3];
        for p in [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [1.0, 2.0, 0.0],
        ] {
            let d = [p[0] - 0.5, p[1] - 1.0, p[2]];
            for r in 0..3 {
                for c in 0..3 {
                    cov[r][c] += d[r] * d[c];
                }
            }
        }
        let (evals, evecs) = jacobi_eigen(cov);
        assert!(evals[0].abs() < 1e-12);
        let n = [evecs[0][0], evecs[1][0], evecs[2][0]];
        assert!(n[2].abs() > 0.999, "normal should be z, got {n:?}");
    }
}
