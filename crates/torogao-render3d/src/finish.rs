//! Finish tranche surgery and census (the finish
//! programme's lane scripts of record, promoted into
//! the tree as the `render3d-finish` bin — drift item
//! T3 of the 2026-12-01 skill-card audit).
//!
//! Provenance: the Prima pilot finish tranche
//! (finish-programme-20261201) executed three steps as
//! lane-local Python — `uv2_census.py` (texel-exact
//! census of the authored lightmap set), `glb_surgery.py`
//! (append-only occlusion bind with flood-fill to
//! white), and `glb_diff.py` (accessor byte-identity
//! gate). This module is the Rust port of those three
//! scripts; the scripts are the specification, and
//! where this port generalises or hardens a script
//! posture the difference is named in place:
//!
//! - The census script reads only primitive 0 of each
//!   mesh; this port censuses every primitive. On the
//!   artefact of record every mesh carries exactly one
//!   primitive, so the measures are identical there.
//! - The census script's group rule is a substring
//!   cascade over the mesh name (Hair, then Garment,
//!   then Face, else Body); carried over verbatim.
//! - The surgery script binds by hard-coded material
//!   indices; this port binds by material NAME and
//!   refuses (fail-closed) an unknown name, an
//!   ambiguous duplicate name, and a target material
//!   that already carries an `occlusionTexture` at any
//!   texCoord — the script would silently overwrite
//!   it. A finish bind is append-only or it is a
//!   refusal; rebinding is a different, named act.
//! - The surgery script resizes a mismatched census
//!   mask onto the AO image; this port rasterizes the
//!   census at the AO image's own size, so no resize
//!   exists. On the artefact of record both are
//!   1024x1024 and the paths coincide.
//! - The contact-structure gate follows the pilot
//!   record's operational reading: the AO FACTOR mean
//!   over covered texels in (0.45, 0.97) and at least
//!   2% of covered texels below 0.60. (PROGRAMME.md's
//!   wording says "mean occlusion"; the pilot record
//!   and the fleet reconciliation both bank the factor
//!   reading — Prima: factor mean 0.9615, in band.)
//!
//! GLB surgery is append-only in the script's sense:
//! the binary chunk's existing bytes are preserved
//! verbatim as a prefix, the filled AO image bytes are
//! appended, and the JSON gains only the appended
//! bufferView/image/texture entries, the buffer's
//! byteLength, and the target materials'
//! `occlusionTexture` fields. One deliberate hardening
//! over the script: the script re-serializes the JSON
//! (`json.dumps`), this port splices the original JSON
//! text by span (the lightmapuv module's rule), so
//! every untouched literal survives byte-for-byte —
//! a re-serialization round-trip moves sparse-accessor
//! min/max literals by 1 ulp under serde_json's float
//! parsing, which the gate (e) JSON hash on sparse
//! accessors catches (measured on the Prima pin,
//! accessor 1355, during this port's admission run).
//!
//! Determinism: f64 rasterization in the script's
//! exact operation order, BTreeMap group iteration,
//! no RNG, no wall clock. The same input bytes and
//! parameters produce byte-identical output (the PNG
//! payload is this crate's `png` encoder's output —
//! pixel-identical to the script's PIL encoding, not
//! byte-identical; see the admission record).

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::error::RenderError;

/// Gate (a): multi-claim fraction of covered texels,
/// per surface group, must not exceed this.
pub const MULTI_CLAIM_FRACTION_MAX: f64 = 0.01;
/// Gate (a): atlas coverage per surface group must
/// reach this fraction of the grid.
pub const COVERAGE_FRACTION_MIN: f64 = 0.08;
/// Gate (b) contact structure: AO factor mean over
/// covered texels must lie in (MIN, MAX), exclusive.
pub const CONTACT_MEAN_MIN: f64 = 0.45;
/// See [`CONTACT_MEAN_MIN`].
pub const CONTACT_MEAN_MAX: f64 = 0.97;
/// Gate (b): a covered texel counts as contact when
/// its AO factor is below this level.
pub const CONTACT_BELOW_LEVEL: f64 = 0.60;
/// Gate (b): at least this fraction of covered texels
/// must be contact texels.
pub const CONTACT_BELOW_FRACTION_MIN: f64 = 0.02;
/// Bounded work: census grid edge (texels) per axis.
pub const GRID_EDGE_MAX: u32 = 4096;
/// Bounded surface: TEXCOORD set index this step will
/// name (finish practice binds set 2).
pub const TEXCOORD_INDEX_MAX: u32 = 15;

fn refusal(detail: String) -> RenderError {
    RenderError::Document(format!("finish refusal: {detail}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

// ----------------------------------------------------------------
// GLB container access (read side), following the
// lightmapuv module's parse discipline.

struct GlbRead {
    json: serde_json::Value,
    /// The JSON chunk's original text. The surgery
    /// splices this text by span instead of
    /// re-serializing the parsed value: serde_json
    /// parses floats at reduced precision, so a
    /// round-trip moves sparse-accessor min/max
    /// literals by 1 ulp and the gate (e) JSON hash
    /// catches it (measured on the Prima pin,
    /// accessor 1355). The lightmapuv module's
    /// header states the same rule.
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
    if &bytes[16..20] != b"JSON" {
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
        let data_end = (cursor + 8)
            .checked_add(clen)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| RenderError::GltfParse("chunk overruns the file".to_string()))?;
        if ctype == b"BIN\0" {
            bin = bytes[cursor + 8..data_end].to_vec();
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

fn component_size(component_type: usize) -> Option<usize> {
    match component_type {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

fn type_components(type_name: &str) -> Option<usize> {
    match type_name {
        "SCALAR" => Some(1),
        "VEC2" => Some(2),
        "VEC3" => Some(3),
        "VEC4" => Some(4),
        "MAT2" => Some(4),
        "MAT3" => Some(9),
        "MAT4" => Some(16),
        _ => None,
    }
}

/// The (offset, byte length) an accessor occupies in
/// buffer 0's binary chunk, under the packed layout
/// the diff script assumes (byteStride is not part of
/// the finish scripts' model; accessors carrying one
/// are refused by name rather than misread).
fn accessor_span(json: &serde_json::Value, index: usize) -> Result<(usize, usize), RenderError> {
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
    if view.get("byteStride").is_some() {
        return Err(RenderError::Accessor {
            index,
            detail: "interleaved (byteStride) accessors are not supported by this step".to_string(),
        });
    }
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
    let acc_offset = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let count = json_usize(
        acc.get("count").ok_or_else(|| RenderError::Accessor {
            index,
            detail: "accessor carries no count".to_string(),
        })?,
        "count",
    )?;
    let type_name =
        acc.get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| RenderError::Accessor {
                index,
                detail: "accessor carries no type".to_string(),
            })?;
    let components = type_components(type_name).ok_or_else(|| RenderError::Accessor {
        index,
        detail: format!("unknown accessor type {type_name}"),
    })?;
    let component_type = json_usize(
        acc.get("componentType")
            .ok_or_else(|| RenderError::Accessor {
                index,
                detail: "accessor carries no componentType".to_string(),
            })?,
        "componentType",
    )?;
    let size = component_size(component_type).ok_or_else(|| RenderError::Accessor {
        index,
        detail: format!("unknown componentType {component_type}"),
    })?;
    Ok((view_offset + acc_offset, count * components * size))
}

/// Decode one accessor's raw values as f64 (all
/// component types, no normalization — the census
/// script reads the same raw values via numpy).
fn read_accessor_f64(glb: &GlbRead, index: usize) -> Result<Vec<f64>, RenderError> {
    let accessors = glb
        .json
        .get("accessors")
        .and_then(|a| a.as_array())
        .ok_or_else(|| RenderError::GltfParse("GLB carries no accessors array".to_string()))?;
    let acc = accessors.get(index).ok_or_else(|| RenderError::Accessor {
        index,
        detail: "accessor index out of range".to_string(),
    })?;
    let component_type = json_usize(
        acc.get("componentType")
            .ok_or_else(|| RenderError::Accessor {
                index,
                detail: "accessor carries no componentType".to_string(),
            })?,
        "componentType",
    )?;
    let (offset, byte_len) = accessor_span(&glb.json, index)?;
    let bytes = glb
        .bin
        .get(offset..offset + byte_len)
        .ok_or_else(|| RenderError::Accessor {
            index,
            detail: "accessor overruns the binary chunk".to_string(),
        })?;
    let mut out = Vec::with_capacity(byte_len / component_size(component_type).unwrap_or(1));
    match component_type {
        5120 => out.extend(bytes.iter().map(|b| f64::from(*b as i8))),
        5121 => out.extend(bytes.iter().map(|b| f64::from(*b))),
        5122 => out.extend(
            bytes
                .chunks_exact(2)
                .map(|c| f64::from(i16::from_le_bytes([c[0], c[1]]))),
        ),
        5123 => out.extend(
            bytes
                .chunks_exact(2)
                .map(|c| f64::from(u16::from_le_bytes([c[0], c[1]]))),
        ),
        5125 => out.extend(
            bytes
                .chunks_exact(4)
                .map(|c| f64::from(u32::from_le_bytes([c[0], c[1], c[2], c[3]]))),
        ),
        5126 => out.extend(
            bytes
                .chunks_exact(4)
                .map(|c| f64::from(f32::from_le_bytes([c[0], c[1], c[2], c[3]]))),
        ),
        other => {
            return Err(RenderError::Accessor {
                index,
                detail: format!("unknown componentType {other}"),
            });
        }
    }
    Ok(out)
}

// ----------------------------------------------------------------
// Census (uv2_census.py of record).

/// One surface group's census measures.
#[derive(Debug, Clone)]
pub struct GroupCensus {
    /// Group name (Body / Face / Garment / Hair).
    pub group: String,
    /// Texels claimed by at least one triangle.
    pub covered_texels: usize,
    /// Covered texels as a fraction of the grid.
    pub coverage: f64,
    /// Texels claimed by more than one triangle.
    pub multi_claim_texels: usize,
    /// Multi-claim texels as a fraction of covered.
    pub multi_claim_fraction: f64,
}

/// The census gate set's full outcome.
#[derive(Debug, Clone)]
pub struct CensusReport {
    /// The TEXCOORD set censused.
    pub texcoord: u32,
    /// Grid width in texels (u direction).
    pub grid_width: u32,
    /// Grid height in texels (v direction).
    pub grid_height: u32,
    /// Primitives carrying the censused set.
    pub primitives_with_set: usize,
    /// Primitives not carrying the censused set.
    pub primitives_without_set: usize,
    /// At least one primitive carries the set.
    pub set_present: bool,
    /// Per-group measures, by group name.
    pub groups: Vec<GroupCensus>,
    /// Covered texels over all groups.
    pub total_covered_texels: usize,
    /// Total covered texels as a fraction of the grid.
    pub total_coverage: f64,
    /// Multi-claim fraction over the summed claims.
    pub total_multi_claim_fraction: f64,
    /// Every present group is within the multi-claim bar.
    pub multi_claim_gate_pass: bool,
    /// Groups under the coverage bar, named.
    pub coverage_gate_failures: Vec<String>,
    /// All census gates pass.
    pub gate_pass: bool,
    /// Coverage mask, row-major (row = v texel,
    /// column = u texel), 1 = covered. The surgery's
    /// flood-fill input.
    pub mask: Vec<u8>,
}

/// The census script's group rule, verbatim: a
/// substring cascade over the mesh name.
fn group_of(mesh_name: &str) -> &'static str {
    if mesh_name.contains("Hair") {
        "Hair"
    } else if mesh_name.contains("Garment") {
        "Garment"
    } else if mesh_name.contains("Face") {
        "Face"
    } else {
        "Body"
    }
}

/// Claim one UV triangle's texels in a group's grid,
/// in the census script's exact operation order:
/// texel-centre barycentric test over the clipped
/// bounding box, degenerate triangles claim nothing,
/// triangles spanning more than half the grid are
/// skipped (the script's wrap guard).
#[allow(clippy::too_many_arguments)]
fn claim_triangle(grid: &mut [u32], grid_w: u32, grid_h: u32, tri: [[f64; 2]; 3]) {
    let scaled = [
        [tri[0][0] * f64::from(grid_w), tri[0][1] * f64::from(grid_h)],
        [tri[1][0] * f64::from(grid_w), tri[1][1] * f64::from(grid_h)],
        [tri[2][0] * f64::from(grid_w), tri[2][1] * f64::from(grid_h)],
    ];
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in &scaled {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
    let lim = [f64::from(grid_w - 1), f64::from(grid_h - 1)];
    let start = [
        lo[0].floor().clamp(0.0, lim[0]) as i64,
        lo[1].floor().clamp(0.0, lim[1]) as i64,
    ];
    let end = [
        hi[0].ceil().clamp(0.0, lim[0]) as i64,
        hi[1].ceil().clamp(0.0, lim[1]) as i64,
    ];
    let half = i64::from(grid_w.max(grid_h) / 2);
    if (end[0] - start[0]).max(end[1] - start[1]) > half {
        return;
    }
    let (x0, y0) = (scaled[0][0], scaled[0][1]);
    let (x1, y1) = (scaled[1][0], scaled[1][1]);
    let (x2, y2) = (scaled[2][0], scaled[2][1]);
    let den = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
    if den == 0.0 {
        return;
    }
    for y in start[1]..end[1] {
        for x in start[0]..end[0] {
            let px = x as f64 + 0.5;
            let py = y as f64 + 0.5;
            let a = ((y1 - y2) * (px - x2) + (x2 - x1) * (py - y2)) / den;
            let b = ((y2 - y0) * (px - x2) + (x0 - x2) * (py - y2)) / den;
            let c = 1.0 - a - b;
            if a >= 0.0 && b >= 0.0 && c >= 0.0 {
                grid[(y as u32 * grid_w + x as u32) as usize] += 1;
            }
        }
    }
}

/// Texel-exact census of one TEXCOORD set at the
/// given grid, with the finish gate set applied
/// (multi-claim per group, coverage per group, and
/// the stripped-set negative control: a GLB carrying
/// the set nowhere fails the gate by construction —
/// `set_present` false, `gate_pass` false).
pub fn census(
    bytes: &[u8],
    texcoord: u32,
    grid_width: u32,
    grid_height: u32,
) -> Result<CensusReport, RenderError> {
    if texcoord > TEXCOORD_INDEX_MAX {
        return Err(refusal(format!(
            "texcoord {texcoord} outside 0..={TEXCOORD_INDEX_MAX}"
        )));
    }
    if !(16..=GRID_EDGE_MAX).contains(&grid_width) || !(16..=GRID_EDGE_MAX).contains(&grid_height) {
        return Err(refusal(format!(
            "census grid {grid_width}x{grid_height} outside 16..={GRID_EDGE_MAX} per axis"
        )));
    }
    let glb = parse_glb(bytes)?;
    let attribute = format!("TEXCOORD_{texcoord}");
    let texel_count = (grid_width * grid_height) as usize;
    let mut claims: BTreeMap<&'static str, Vec<u32>> = BTreeMap::new();
    let mut with_set = 0usize;
    let mut without_set = 0usize;
    let meshes = glb
        .json
        .get("meshes")
        .and_then(|m| m.as_array())
        .ok_or_else(|| RenderError::GltfParse("GLB carries no meshes array".to_string()))?;
    for mesh in meshes {
        let mesh_name = mesh.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let group = group_of(mesh_name);
        let primitives = mesh
            .get("primitives")
            .and_then(|p| p.as_array())
            .ok_or_else(|| RenderError::GltfParse("mesh carries no primitives".to_string()))?;
        for prim in primitives {
            let attributes = prim.get("attributes").and_then(|a| a.as_object());
            let Some(uv_index) = attributes
                .and_then(|a| a.get(&attribute))
                .and_then(|v| v.as_u64())
            else {
                without_set += 1;
                continue;
            };
            with_set += 1;
            let uv = read_accessor_f64(&glb, uv_index as usize)?;
            if uv.len() % 2 != 0 {
                return Err(RenderError::Accessor {
                    index: uv_index as usize,
                    detail: "TEXCOORD accessor does not hold VEC2 data".to_string(),
                });
            }
            let vertex_count = uv.len() / 2;
            let triangles: Vec<[usize; 3]> = match prim.get("indices") {
                Some(idx) => {
                    let raw = read_accessor_f64(&glb, json_usize(idx, "indices")?)?;
                    raw.chunks_exact(3)
                        .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
                        .collect()
                }
                None => (0..vertex_count)
                    .collect::<Vec<_>>()
                    .chunks_exact(3)
                    .map(|t| [t[0], t[1], t[2]])
                    .collect(),
            };
            let grid = claims
                .entry(group)
                .or_insert_with(|| vec![0_u32; texel_count]);
            for tri in &triangles {
                let points = [
                    [uv[tri[0] * 2], uv[tri[0] * 2 + 1]],
                    [uv[tri[1] * 2], uv[tri[1] * 2 + 1]],
                    [uv[tri[2] * 2], uv[tri[2] * 2 + 1]],
                ];
                claim_triangle(grid, grid_width, grid_height, points);
            }
        }
    }
    Ok(summarize_census(
        texcoord,
        grid_width,
        grid_height,
        with_set,
        without_set,
        claims,
    ))
}

fn summarize_census(
    texcoord: u32,
    grid_width: u32,
    grid_height: u32,
    with_set: usize,
    without_set: usize,
    claims: BTreeMap<&'static str, Vec<u32>>,
) -> CensusReport {
    let texel_count = (grid_width * grid_height) as usize;
    let mut total = vec![0_u32; texel_count];
    let mut groups = Vec::new();
    for (group, grid) in &claims {
        let mut covered = 0usize;
        let mut multi = 0usize;
        for (i, &claim) in grid.iter().enumerate() {
            total[i] += claim;
            if claim > 0 {
                covered += 1;
            }
            if claim > 1 {
                multi += 1;
            }
        }
        groups.push(GroupCensus {
            group: (*group).to_string(),
            covered_texels: covered,
            coverage: covered as f64 / texel_count as f64,
            multi_claim_texels: multi,
            multi_claim_fraction: multi as f64 / covered.max(1) as f64,
        });
    }
    let total_covered = total.iter().filter(|&&c| c > 0).count();
    let total_multi = total.iter().filter(|&&c| c > 1).count();
    let mask: Vec<u8> = total.iter().map(|&c| u8::from(c > 0)).collect();
    let set_present = with_set > 0;
    let multi_claim_gate_pass = set_present
        && groups
            .iter()
            .all(|g| g.multi_claim_fraction <= MULTI_CLAIM_FRACTION_MAX);
    let coverage_gate_failures: Vec<String> = groups
        .iter()
        .filter(|g| g.coverage < COVERAGE_FRACTION_MIN)
        .map(|g| {
            format!(
                "{} coverage {:.4} < {COVERAGE_FRACTION_MIN}",
                g.group, g.coverage
            )
        })
        .collect();
    let gate_pass = multi_claim_gate_pass && coverage_gate_failures.is_empty();
    CensusReport {
        texcoord,
        grid_width,
        grid_height,
        primitives_with_set: with_set,
        primitives_without_set: without_set,
        set_present,
        groups,
        total_covered_texels: total_covered,
        total_coverage: total_covered as f64 / texel_count as f64,
        total_multi_claim_fraction: total_multi as f64 / total_covered.max(1) as f64,
        multi_claim_gate_pass,
        coverage_gate_failures,
        gate_pass,
        mask,
    }
}

// ----------------------------------------------------------------
// AO image IO (the surgery script's PIL surface:
// decode to luminance, encode back as grayscale PNG).

/// PIL's RGB->L conversion, measured against Pillow:
/// `(299 R + 587 G + 114 B + 500) / 1000` in integer
/// arithmetic. Greyscale input passes through exact.
fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) + 500) / 1000) as u8
}

/// Decode a PNG to (width, height, luminance bytes),
/// row-major with row 0 at the image top — the array
/// layout the surgery script's PIL code uses.
pub fn decode_ao_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), RenderError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| RenderError::Document(format!("finish: AO PNG header: {e}")))?;
    let buffer_size = reader.output_buffer_size().ok_or_else(|| {
        RenderError::Document("finish: AO PNG frame size is not yet known".to_string())
    })?;
    let mut buf = vec![0_u8; buffer_size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| RenderError::Document(format!("finish: AO PNG decode: {e}")))?;
    buf.truncate(info.buffer_size());
    let (width, height) = (info.width, info.height);
    if width == 0 || height == 0 || width > GRID_EDGE_MAX || height > GRID_EDGE_MAX {
        return Err(refusal(format!(
            "AO image {width}x{height} outside 1..={GRID_EDGE_MAX} per axis"
        )));
    }
    let gray = match info.color_type {
        png::ColorType::Grayscale => buf,
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).map(|px| px[0]).collect(),
        png::ColorType::Rgb => buf
            .chunks_exact(3)
            .map(|px| luma(px[0], px[1], px[2]))
            .collect(),
        png::ColorType::Rgba => buf
            .chunks_exact(4)
            .map(|px| luma(px[0], px[1], px[2]))
            .collect(),
        png::ColorType::Indexed => {
            return Err(refusal("AO PNG stayed indexed after expansion".to_string()));
        }
    };
    if gray.len() != (width * height) as usize {
        return Err(RenderError::Document(format!(
            "finish: AO PNG decoded {} texels for {width}x{height}",
            gray.len()
        )));
    }
    Ok((width, height, gray))
}

/// Encode luminance bytes as an 8-bit greyscale PNG.
pub fn encode_gray_png(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, RenderError> {
    if pixels.len() != (width * height) as usize {
        return Err(RenderError::Document(format!(
            "finish: {} texels for a {width}x{height} PNG",
            pixels.len()
        )));
    }
    let mut out: Vec<u8> = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| RenderError::Document(format!("finish: AO PNG encode: {e}")))?;
        writer
            .write_image_data(pixels)
            .map_err(|e| RenderError::Document(format!("finish: AO PNG encode: {e}")))?;
    }
    Ok(out)
}

// ----------------------------------------------------------------
// Surgery (glb_surgery.py of record).

/// Parameters of the occlusion bind, stated once and
/// carried into the report.
#[derive(Debug, Clone)]
pub struct BindParams {
    /// The texCoord the occlusion texture binds at
    /// (finish practice: 2, the append-only lightmap
    /// set; the pin's TEXCOORD_1 is a live toon data
    /// channel and is never the bind target).
    pub texcoord: u32,
    /// glTF occlusion strength (pilot: 1.0).
    pub strength: f64,
    /// Target materials, by name.
    pub material_names: Vec<String>,
    /// Name recorded on the appended image.
    pub image_name: String,
}

impl Default for BindParams {
    fn default() -> Self {
        BindParams {
            texcoord: 2,
            strength: 1.0,
            material_names: Vec::new(),
            image_name: "finish_ao".to_string(),
        }
    }
}

/// The surgery report — the surgery script's report
/// fields, plus hashes and the contact-gate verdict.
#[derive(Debug, Clone)]
pub struct BindReport {
    /// SHA-256 of the input GLB bytes.
    pub input_sha256: String,
    /// SHA-256 of the output GLB bytes.
    pub output_sha256: String,
    /// Covered texels under the census mask.
    pub covered_texels: usize,
    /// AO factor mean over covered texels.
    pub ao_mean_covered: f64,
    /// Fraction of covered texels below 0.60.
    pub ao_frac_below_0_60_covered: f64,
    /// Minimum AO factor over covered texels.
    pub ao_min_covered: f64,
    /// (index, name) of each bound material.
    pub materials_touched: Vec<(usize, String)>,
    /// Index of the appended image.
    pub ao_image_index: usize,
    /// Index of the appended texture.
    pub ao_texture_index: usize,
    /// Gate (b) contact-structure verdict.
    pub contact_gate_pass: bool,
}

/// Flood-fill uncovered texels to white and measure
/// the covered statistics, in the surgery script's
/// operation order. The covered sum is an exact
/// integer in f64 (each texel is a u8), so the mean
/// is bit-stable across implementations.
fn flood_fill_stats(ao: &[u8], mask: &[u8]) -> (Vec<u8>, usize, f64, f64, f64) {
    let mut filled = vec![0_u8; ao.len()];
    let mut covered = 0usize;
    let mut sum = 0.0_f64;
    let mut below = 0usize;
    let mut min = 255_u8;
    for (i, (&value, &claimed)) in ao.iter().zip(mask.iter()).enumerate() {
        if claimed > 0 {
            filled[i] = value;
            covered += 1;
            sum += f64::from(value);
            if f64::from(value) / 255.0 < CONTACT_BELOW_LEVEL {
                below += 1;
            }
            min = min.min(value);
        } else {
            filled[i] = 255;
        }
    }
    let mean = if covered > 0 {
        sum / covered as f64 / 255.0
    } else {
        0.0
    };
    let frac_below = if covered > 0 {
        below as f64 / covered as f64
    } else {
        0.0
    };
    let min_factor = if covered > 0 {
        f64::from(min) / 255.0
    } else {
        0.0
    };
    (filled, covered, mean, frac_below, min_factor)
}

/// Resolve target material names to indices,
/// fail-closed: unknown name, duplicate name in the
/// document, a repeated request, or a material that
/// already carries an occlusionTexture at any
/// texCoord all refuse by name.
fn resolve_materials(
    json: &serde_json::Value,
    names: &[String],
) -> Result<Vec<(usize, String)>, RenderError> {
    if names.is_empty() {
        return Err(refusal("no target materials named".to_string()));
    }
    let materials = json
        .get("materials")
        .and_then(|m| m.as_array())
        .ok_or_else(|| RenderError::GltfParse("GLB carries no materials array".to_string()))?;
    let mut resolved = Vec::new();
    for name in names {
        if resolved.iter().any(|(_, n)| n == name) {
            return Err(refusal(format!(
                "material '{name}' named twice in the bind request"
            )));
        }
        let hits: Vec<usize> = materials
            .iter()
            .enumerate()
            .filter(|(_, m)| m.get("name").and_then(|n| n.as_str()) == Some(name.as_str()))
            .map(|(i, _)| i)
            .collect();
        match hits.len() {
            0 => {
                return Err(refusal(format!("no material named '{name}' in the GLB")));
            }
            1 => {
                let index = hits[0];
                if let Some(existing) = materials[index].get("occlusionTexture") {
                    let existing_coord = existing
                        .get("texCoord")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    return Err(refusal(format!(
                        "material '{name}' (index {index}) already carries \
                         occlusionTexture at texCoord {existing_coord}; \
                         the finish bind is append-only and never rebinds"
                    )));
                }
                resolved.push((index, name.clone()));
            }
            _ => {
                return Err(refusal(format!(
                    "material name '{name}' is ambiguous: {} materials carry it",
                    hits.len()
                )));
            }
        }
    }
    Ok(resolved)
}

/// The finish bind: flood-fill the AO image to white
/// outside the census mask of the named TEXCOORD set,
/// append it as a new image/texture, and bind it as
/// `occlusionTexture` on the named materials.
/// Returns the output GLB bytes and the report.
pub fn bind_occlusion(
    bytes: &[u8],
    ao_png: &[u8],
    params: &BindParams,
) -> Result<(Vec<u8>, BindReport), RenderError> {
    if params.texcoord > TEXCOORD_INDEX_MAX {
        return Err(refusal(format!(
            "texcoord {} outside 0..={TEXCOORD_INDEX_MAX}",
            params.texcoord
        )));
    }
    if !params.strength.is_finite() || params.strength < 0.0 {
        return Err(refusal(format!(
            "occlusion strength {} is not a non-negative finite number",
            params.strength
        )));
    }
    let glb = parse_glb(bytes)?;
    let targets = resolve_materials(&glb.json, &params.material_names)?;
    let (ao_width, ao_height, ao) = decode_ao_png(ao_png)?;
    let census_report = census(bytes, params.texcoord, ao_width, ao_height)?;
    if census_report.total_covered_texels == 0 {
        return Err(refusal(format!(
            "census mask for TEXCOORD_{} covers no texels at {ao_width}x{ao_height}; \
             there is no covered surface to bind against",
            params.texcoord
        )));
    }
    let (filled, covered, mean, frac_below, min_factor) =
        flood_fill_stats(&ao, &census_report.mask);
    let contact_gate_pass = mean > CONTACT_MEAN_MIN
        && mean < CONTACT_MEAN_MAX
        && frac_below >= CONTACT_BELOW_FRACTION_MIN;
    let png_bytes = encode_gray_png(ao_width, ao_height, &filled)?;
    let (out_bytes, image_index, texture_index) = append_bind(&glb, &png_bytes, &targets, params)?;
    let report = BindReport {
        input_sha256: sha256_hex(bytes),
        output_sha256: sha256_hex(&out_bytes),
        covered_texels: covered,
        ao_mean_covered: mean,
        ao_frac_below_0_60_covered: frac_below,
        ao_min_covered: min_factor,
        materials_touched: targets,
        ao_image_index: image_index,
        ao_texture_index: texture_index,
        contact_gate_pass,
    };
    Ok((out_bytes, report))
}

/// One span edit over the JSON text: replace
/// `start..end` with `text` (an insertion when
/// start == end). Edits are applied in descending
/// start order so earlier spans stay valid.
type SpanEdit = (usize, usize, String);

fn skip_ws(text: &[u8], mut i: usize) -> usize {
    while i < text.len() && matches!(text[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    i
}

/// End index (exclusive) of the JSON value starting
/// at `start` (whitespace already skipped). Strings
/// are escape-aware; containers scan to their match.
fn value_end(text: &[u8], start: usize) -> Result<usize, RenderError> {
    let bad = || RenderError::GltfParse("finish: malformed JSON span".to_string());
    match text.get(start).copied().ok_or_else(bad)? {
        b'"' => {
            let mut i = start + 1;
            while i < text.len() {
                match text[i] {
                    b'\\' => i += 2,
                    b'"' => return Ok(i + 1),
                    _ => i += 1,
                }
            }
            Err(bad())
        }
        b'{' | b'[' => {
            let mut depth = 0_usize;
            let mut i = start;
            while i < text.len() {
                match text[i] {
                    b'"' => {
                        i = value_end(text, i)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Ok(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            Err(bad())
        }
        _ => {
            let mut i = start;
            while i < text.len()
                && !matches!(text[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
            {
                i += 1;
            }
            Ok(i)
        }
    }
}

/// The value span of `key` in the object whose '{'
/// is at `obj_start`, at that object's own depth.
fn object_key_value_span(
    text: &[u8],
    obj_start: usize,
    key: &str,
) -> Result<Option<(usize, usize)>, RenderError> {
    let bad = || RenderError::GltfParse("finish: malformed JSON object".to_string());
    if text.get(obj_start) != Some(&b'{') {
        return Err(bad());
    }
    let mut i = skip_ws(text, obj_start + 1);
    if text.get(i) == Some(&b'}') {
        return Ok(None);
    }
    loop {
        let key_start = i;
        let key_end = value_end(text, key_start)?;
        let found: String = serde_json::from_slice(&text[key_start..key_end])
            .map_err(|e| RenderError::GltfParse(format!("finish: JSON key: {e}")))?;
        i = skip_ws(text, key_end);
        if text.get(i) != Some(&b':') {
            return Err(bad());
        }
        let value_start = skip_ws(text, i + 1);
        let value_finish = value_end(text, value_start)?;
        if found == key {
            return Ok(Some((value_start, value_finish)));
        }
        i = skip_ws(text, value_finish);
        match text.get(i) {
            Some(b',') => i = skip_ws(text, i + 1),
            Some(b'}') => return Ok(None),
            _ => return Err(bad()),
        }
    }
}

/// The span of element `index` in the array whose
/// '[' is at `arr_start`.
fn array_element_span(
    text: &[u8],
    arr_start: usize,
    index: usize,
) -> Result<(usize, usize), RenderError> {
    let bad = || RenderError::GltfParse("finish: malformed JSON array".to_string());
    if text.get(arr_start) != Some(&b'[') {
        return Err(bad());
    }
    let mut i = skip_ws(text, arr_start + 1);
    for _ in 0..index {
        i = skip_ws(text, value_end(text, i)?);
        if text.get(i) != Some(&b',') {
            return Err(bad());
        }
        i = skip_ws(text, i + 1);
    }
    Ok((i, value_end(text, i)?))
}

/// An edit appending `element` to the array whose
/// '[' is at `arr_start` (comma handling included).
fn array_append_edit(
    text: &[u8],
    arr_start: usize,
    element: String,
) -> Result<SpanEdit, RenderError> {
    let close = value_end(text, arr_start)? - 1;
    let inner_start = skip_ws(text, arr_start + 1);
    if inner_start >= close {
        Ok((close, close, element))
    } else {
        Ok((close, close, format!(",{element}")))
    }
}

/// An edit inserting `"key":value` into the object
/// whose '{' is at `obj_start`.
fn object_insert_edit(
    text: &[u8],
    obj_start: usize,
    key: &str,
    value: String,
) -> Result<SpanEdit, RenderError> {
    let close = value_end(text, obj_start)? - 1;
    let inner_start = skip_ws(text, obj_start + 1);
    let pair = format!(
        "{}:{value}",
        serde_json::to_string(key).expect("key serializes")
    );
    if inner_start >= close {
        Ok((close, close, pair))
    } else {
        Ok((close, close, format!(",{pair}")))
    }
}

fn array_len(json: &serde_json::Value, key: &str) -> usize {
    json.get(key)
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0)
}

/// Append-only JSON/BIN surgery: existing BIN bytes
/// stay a verbatim prefix; the JSON text is spliced
/// by span (never re-serialized) and gains only the
/// appended entries, the buffer length, and the
/// targets' occlusionTexture fields.
fn append_bind(
    glb: &GlbRead,
    png_bytes: &[u8],
    targets: &[(usize, String)],
    params: &BindParams,
) -> Result<(Vec<u8>, usize, usize), RenderError> {
    let mut bin_data = glb.bin.clone();
    while bin_data.len() % 4 != 0 {
        bin_data.push(0);
    }
    let view_offset = bin_data.len();
    bin_data.extend_from_slice(png_bytes);
    while bin_data.len() % 4 != 0 {
        bin_data.push(0);
    }
    if glb
        .json
        .get("buffers")
        .and_then(|b| b.as_array())
        .map(|a| a.is_empty())
        .unwrap_or(true)
    {
        return Err(RenderError::GltfParse(
            "GLB carries no buffers array".to_string(),
        ));
    }
    let view_index = array_len(&glb.json, "bufferViews");
    let image_index = array_len(&glb.json, "images");
    let texture_index = array_len(&glb.json, "textures");
    let text = glb.json_text.as_bytes();
    let root = skip_ws(text, 0);
    let mut edits: Vec<SpanEdit> = Vec::new();
    // buffers[0].byteLength := new BIN length.
    let (buffers_start, _) = object_key_value_span(text, root, "buffers")?
        .ok_or_else(|| RenderError::GltfParse("GLB carries no buffers key".to_string()))?;
    let (buffer0_start, _) = array_element_span(text, buffers_start, 0)?;
    let (len_start, len_end) = object_key_value_span(text, buffer0_start, "byteLength")?
        .ok_or_else(|| RenderError::GltfParse("buffer 0 carries no byteLength".to_string()))?;
    edits.push((len_start, len_end, bin_data.len().to_string()));
    // Append the bufferView / image / texture entries
    // (creating the array as a new root key if absent).
    let appends = [
        (
            "bufferViews",
            format!(
                "{{\"buffer\":0,\"byteOffset\":{view_offset},\"byteLength\":{}}}",
                png_bytes.len()
            ),
        ),
        (
            "images",
            serde_json::json!({
                "bufferView": view_index, "mimeType": "image/png",
                "name": params.image_name,
            })
            .to_string(),
        ),
        (
            "textures",
            serde_json::json!({ "source": image_index }).to_string(),
        ),
    ];
    for (key, element) in appends {
        match object_key_value_span(text, root, key)? {
            Some((arr_start, _)) => edits.push(array_append_edit(text, arr_start, element)?),
            None => edits.push(object_insert_edit(text, root, key, format!("[{element}]"))?),
        }
    }
    // Bind each target material.
    let (materials_start, _) = object_key_value_span(text, root, "materials")?
        .ok_or_else(|| RenderError::GltfParse("GLB carries no materials key".to_string()))?;
    let occlusion = serde_json::json!({
        "index": texture_index, "texCoord": params.texcoord,
        "strength": params.strength,
    })
    .to_string();
    for (index, _) in targets {
        let (mat_start, _) = array_element_span(text, materials_start, *index)?;
        if object_key_value_span(text, mat_start, "occlusionTexture")?.is_some() {
            return Err(refusal(format!(
                "material index {index} gained an occlusionTexture outside \
                 the resolve step; refusing to splice"
            )));
        }
        edits.push(object_insert_edit(
            text,
            mat_start,
            "occlusionTexture",
            occlusion.clone(),
        )?);
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut json_text = glb.json_text.clone();
    for (start, end, replacement) in edits {
        json_text.replace_range(start..end, &replacement);
    }
    let mut json_bytes = json_text.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin_data.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin_data);
    Ok((out, image_index, texture_index))
}

// ----------------------------------------------------------------
// Rig preservation (glb_diff.py of record, gate (e)).

/// One differing accessor, named by its role.
#[derive(Debug, Clone)]
pub struct AccessorDiff {
    /// Accessor index in the pin.
    pub index: usize,
    /// Role: `mesh<i>:<name>:<semantic>`,
    /// `mesh<i>:<name>:target<t>:<semantic>`, or
    /// `skin<i>:IBM`.
    pub role: String,
}

/// Gate (e)'s outcome.
#[derive(Debug, Clone)]
pub struct VerifyReport {
    /// Accessors in the pin.
    pub pin_accessors: usize,
    /// Accessors in the finished GLB.
    pub finished_accessors: usize,
    /// Pin accessors whose bytes differ, by role.
    pub differing: Vec<AccessorDiff>,
    /// Every pin accessor is byte-identical and the
    /// finished GLB only appended accessors.
    pub identical: bool,
}

fn accessor_roles(json: &serde_json::Value) -> BTreeMap<usize, String> {
    let mut roles = BTreeMap::new();
    if let Some(meshes) = json.get("meshes").and_then(|m| m.as_array()) {
        for (mi, mesh) in meshes.iter().enumerate() {
            let name = mesh.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if let Some(prims) = mesh.get("primitives").and_then(|p| p.as_array()) {
                for prim in prims {
                    if let Some(attrs) = prim.get("attributes").and_then(|a| a.as_object()) {
                        for (semantic, ai) in attrs {
                            if let Some(ai) = ai.as_u64() {
                                roles.insert(ai as usize, format!("mesh{mi}:{name}:{semantic}"));
                            }
                        }
                    }
                    if let Some(ai) = prim.get("indices").and_then(|v| v.as_u64()) {
                        roles.insert(ai as usize, format!("mesh{mi}:{name}:INDICES"));
                    }
                    if let Some(targets) = prim.get("targets").and_then(|t| t.as_array()) {
                        for (ti, target) in targets.iter().enumerate() {
                            if let Some(attrs) = target.as_object() {
                                for (semantic, ai) in attrs {
                                    if let Some(ai) = ai.as_u64() {
                                        roles.insert(
                                            ai as usize,
                                            format!("mesh{mi}:{name}:target{ti}:{semantic}"),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(skins) = json.get("skins").and_then(|s| s.as_array()) {
        for (si, skin) in skins.iter().enumerate() {
            if let Some(ai) = skin.get("inverseBindMatrices").and_then(|v| v.as_u64()) {
                roles.insert(ai as usize, format!("skin{si}:IBM"));
            }
        }
    }
    roles
}

/// Canonical JSON text of a value (object keys
/// sorted recursively): the byte representation the
/// diff script hashes for a sparse accessor, which
/// carries no bufferView (`json.dumps(a,
/// sort_keys=True)` in glb_diff.py).
fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|k| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(k).expect("key serializes"),
                        canonical_json(&map[*k])
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        serde_json::Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", parts.join(","))
        }
        other => serde_json::to_string(other).expect("scalar serializes"),
    }
}

/// One accessor's compared bytes, in the diff
/// script's model: the raw binary slice for a
/// bufferView accessor (clamped to the chunk, as a
/// Python slice is), or the canonical JSON text for
/// a sparse accessor.
fn accessor_bytes(glb: &GlbRead, index: usize) -> Result<Vec<u8>, RenderError> {
    let accessors = glb
        .json
        .get("accessors")
        .and_then(|a| a.as_array())
        .ok_or_else(|| RenderError::GltfParse("GLB carries no accessors array".to_string()))?;
    let acc = accessors.get(index).ok_or_else(|| RenderError::Accessor {
        index,
        detail: "accessor index out of range".to_string(),
    })?;
    if acc.get("bufferView").is_none() {
        return Ok(canonical_json(acc).into_bytes());
    }
    let (offset, len) = accessor_span(&glb.json, index)?;
    let end = (offset + len).min(glb.bin.len());
    let start = offset.min(end);
    Ok(glb.bin[start..end].to_vec())
}

/// Gate (e): every pin accessor's raw bytes must be
/// byte-identical in the finished GLB, and the
/// finished GLB may only have appended accessors.
/// Differing accessors are reported by role — the
/// planted-control shape (one flipped WEIGHTS_0 byte
/// is caught by accessor name).
pub fn verify_accessors(
    pin_bytes: &[u8],
    finished_bytes: &[u8],
) -> Result<VerifyReport, RenderError> {
    let pin = parse_glb(pin_bytes)?;
    let finished = parse_glb(finished_bytes)?;
    let pin_count = pin
        .json
        .get("accessors")
        .and_then(|a| a.as_array())
        .ok_or_else(|| RenderError::GltfParse("pin GLB carries no accessors array".to_string()))?
        .len();
    let finished_count = finished
        .json
        .get("accessors")
        .and_then(|a| a.as_array())
        .ok_or_else(|| {
            RenderError::GltfParse("finished GLB carries no accessors array".to_string())
        })?
        .len();
    let roles = accessor_roles(&pin.json);
    let mut differing = Vec::new();
    for index in 0..pin_count {
        let pin_data = accessor_bytes(&pin, index)?;
        let same = if index < finished_count {
            accessor_bytes(&finished, index)
                .map(|data| data == pin_data)
                .unwrap_or(false)
        } else {
            false
        };
        if !same {
            differing.push(AccessorDiff {
                index,
                role: roles
                    .get(&index)
                    .cloned()
                    .unwrap_or_else(|| "?".to_string()),
            });
        }
    }
    let identical = differing.is_empty() && finished_count >= pin_count;
    Ok(VerifyReport {
        pin_accessors: pin_count,
        finished_accessors: finished_count,
        differing,
        identical,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal GLB fixture: one mesh
    /// ("Prima_Body_Test") with POSITION, TEXCOORD_2,
    /// WEIGHTS_0 and indices, plus the given materials
    /// JSON. The TEXCOORD_2 triangle spans most of a
    /// small grid.
    fn fixture_glb(materials: serde_json::Value) -> Vec<u8> {
        // Island-sized triangle: the census script's
        // wrap guard skips any triangle spanning more
        // than half the grid, so a grid-spanning
        // fixture would claim nothing — as it should.
        fixture_glb_uv(materials, [[0.05, 0.05], [0.45, 0.05], [0.05, 0.45]])
    }

    fn fixture_glb_uv(materials: serde_json::Value, uv: [[f32; 2]; 3]) -> Vec<u8> {
        let positions: Vec<f32> = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let weights: Vec<f32> = vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        let indices: Vec<u16> = vec![0, 1, 2];
        let mut bin: Vec<u8> = Vec::new();
        let mut views = Vec::new();
        let mut accessors = Vec::new();
        let mut push = |bin: &mut Vec<u8>,
                        views: &mut Vec<serde_json::Value>,
                        accessors: &mut Vec<serde_json::Value>,
                        raw: &[u8],
                        component_type: u32,
                        count: usize,
                        ty: &str| {
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let offset = bin.len();
            bin.extend_from_slice(raw);
            views.push(serde_json::json!({
                "buffer": 0, "byteOffset": offset, "byteLength": raw.len(),
            }));
            accessors.push(serde_json::json!({
                "bufferView": views.len() - 1,
                "componentType": component_type,
                "count": count,
                "type": ty,
            }));
            accessors.len() - 1
        };
        let f32_bytes = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|f| f.to_le_bytes()).collect() };
        let pos_acc = push(
            &mut bin,
            &mut views,
            &mut accessors,
            &f32_bytes(&positions),
            5126,
            3,
            "VEC3",
        );
        let uv_flat: Vec<f32> = uv.iter().flatten().copied().collect();
        let uv_acc = push(
            &mut bin,
            &mut views,
            &mut accessors,
            &f32_bytes(&uv_flat),
            5126,
            3,
            "VEC2",
        );
        let w_acc = push(
            &mut bin,
            &mut views,
            &mut accessors,
            &f32_bytes(&weights),
            5126,
            3,
            "VEC4",
        );
        let idx_bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let idx_acc = push(
            &mut bin,
            &mut views,
            &mut accessors,
            &idx_bytes,
            5123,
            3,
            "SCALAR",
        );
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": views,
            "accessors": accessors,
            "materials": materials,
            "meshes": [{
                "name": "Prima_Body_Test",
                "primitives": [{
                    "attributes": {
                        "POSITION": pos_acc,
                        "TEXCOORD_2": uv_acc,
                        "WEIGHTS_0": w_acc,
                    },
                    "indices": idx_acc,
                    "material": 0,
                }],
            }],
            "nodes": [{ "mesh": 0 }],
            "scenes": [{ "nodes": [0] }],
            "scene": 0,
        });
        let mut json_bytes = serde_json::to_vec(&json).expect("fixture json");
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = Vec::new();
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

    fn skin_materials() -> serde_json::Value {
        serde_json::json!([{ "name": "Skin" }, { "name": "DressPink" }])
    }

    fn ao_png(width: u32, height: u32, value: u8) -> Vec<u8> {
        encode_gray_png(width, height, &vec![value; (width * height) as usize])
            .expect("encode fixture AO")
    }

    // --- validation -------------------------------------------------

    #[test]
    fn census_measures_one_triangle_group() {
        let glb = fixture_glb(skin_materials());
        let report = census(&glb, 2, 16, 16).expect("census runs");
        assert!(report.set_present);
        assert_eq!(report.primitives_with_set, 1);
        assert_eq!(report.groups.len(), 1);
        let body = &report.groups[0];
        assert_eq!(body.group, "Body");
        assert!(body.covered_texels > 0);
        assert_eq!(body.multi_claim_texels, 0);
        assert_eq!(body.multi_claim_fraction, 0.0);
        assert_eq!(report.total_covered_texels, body.covered_texels);
        assert_eq!(
            report.mask.iter().filter(|&&m| m > 0).count(),
            body.covered_texels
        );
        assert!(report.multi_claim_gate_pass);
    }

    #[test]
    fn bind_binds_and_preserves_accessors() {
        let glb = fixture_glb(skin_materials());
        // AO darker in one corner: texel (0,0) is
        // covered by the fixture triangle at grid 16.
        let mut ao = vec![200_u8; 16 * 16];
        ao[0] = 30;
        let ao_bytes = encode_gray_png(16, 16, &ao).expect("encode AO");
        let params = BindParams {
            material_names: vec!["Skin".to_string()],
            ..BindParams::default()
        };
        let (out, report) = bind_occlusion(&glb, &ao_bytes, &params).expect("bind runs");
        assert_eq!(report.materials_touched, vec![(0, "Skin".to_string())]);
        assert!(report.covered_texels > 0);
        assert!(report.ao_mean_covered > 0.0 && report.ao_mean_covered < 1.0);
        // Gate (e): every pin accessor byte-identical.
        let verify = verify_accessors(&glb, &out).expect("verify runs");
        assert!(verify.identical, "diffs: {:?}", verify.differing);
        assert_eq!(verify.finished_accessors, verify.pin_accessors);
        // The bound material carries the spec fields.
        let parsed = parse_glb(&out).expect("output parses");
        let occ = &parsed.json["materials"][0]["occlusionTexture"];
        assert_eq!(occ["texCoord"], 2);
        assert_eq!(occ["index"], report.ao_texture_index as u64);
        // Flood-fill: an uncovered texel of the
        // embedded image is white.
        let image = &parsed.json["images"][report.ao_image_index];
        let view =
            &parsed.json["bufferViews"][image["bufferView"].as_u64().expect("view") as usize];
        let offset = view["byteOffset"].as_u64().expect("offset") as usize;
        let length = view["byteLength"].as_u64().expect("length") as usize;
        let (_, _, pixels) =
            decode_ao_png(&parsed.bin[offset..offset + length]).expect("embedded AO decodes");
        let census_report = census(&glb, 2, 16, 16).expect("census");
        let uncovered = census_report
            .mask
            .iter()
            .position(|&m| m == 0)
            .expect("fixture has uncovered texels");
        assert_eq!(pixels[uncovered], 255);
    }

    #[test]
    fn verify_catches_flipped_weight_byte_by_name() {
        let glb = fixture_glb(skin_materials());
        // Flip one byte inside the WEIGHTS_0 payload:
        // it is the third accessor's data; find its
        // span through the module's own census path.
        let parsed = parse_glb(&glb).expect("parse");
        let weights_index = parsed.json["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"]
            .as_u64()
            .expect("weights accessor") as usize;
        let (offset, _) = accessor_span(&parsed.json, weights_index).expect("span");
        // GLB file offset = BIN chunk header + span.
        let json_len = u32::from_le_bytes(glb[12..16].try_into().expect("len")) as usize;
        let file_offset = 20 + json_len + 8 + offset;
        let mut flipped = glb.clone();
        flipped[file_offset] ^= 0xFF;
        let report = verify_accessors(&glb, &flipped).expect("verify runs");
        assert!(!report.identical);
        assert_eq!(report.differing.len(), 1);
        assert_eq!(report.differing[0].index, weights_index);
        assert!(
            report.differing[0].role.ends_with(":WEIGHTS_0"),
            "role: {}",
            report.differing[0].role
        );
    }

    #[test]
    fn census_collapsed_primitive_covers_nothing() {
        // The gate (a) planted control shape: one
        // primitive's UV collapsed to a point must
        // show that primitive's coverage ~ 0.
        let glb = fixture_glb_uv(skin_materials(), [[0.5, 0.5], [0.5, 0.5], [0.5, 0.5]]);
        let report = census(&glb, 2, 16, 16).expect("census runs");
        assert!(report.set_present);
        assert_eq!(report.total_covered_texels, 0);
        assert_eq!(report.groups[0].coverage, 0.0);
        assert!(!report.coverage_gate_failures.is_empty());
        assert!(!report.gate_pass);
    }

    // --- adversarial ------------------------------------------------

    #[test]
    fn census_stripped_set_fails_by_name() {
        // Negative control: the authored set stripped
        // must fail the gate — no set anywhere.
        let mut json_holder = fixture_glb(skin_materials());
        let parsed = parse_glb(&json_holder).expect("parse");
        let mut json = parsed.json.clone();
        json["meshes"][0]["primitives"][0]["attributes"]
            .as_object_mut()
            .expect("attrs")
            .remove("TEXCOORD_2");
        let mut json_bytes = serde_json::to_vec(&json).expect("json");
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + parsed.bin.len();
        let mut stripped = Vec::new();
        stripped.extend_from_slice(b"glTF");
        stripped.extend_from_slice(&2_u32.to_le_bytes());
        stripped.extend_from_slice(&(total as u32).to_le_bytes());
        stripped.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        stripped.extend_from_slice(b"JSON");
        stripped.extend_from_slice(&json_bytes);
        stripped.extend_from_slice(&(parsed.bin.len() as u32).to_le_bytes());
        stripped.extend_from_slice(b"BIN\0");
        stripped.extend_from_slice(&parsed.bin);
        json_holder = stripped;
        let report = census(&json_holder, 2, 16, 16).expect("census runs");
        assert!(!report.set_present);
        assert!(!report.multi_claim_gate_pass);
        assert!(!report.gate_pass);
        assert_eq!(report.total_covered_texels, 0);
    }

    #[test]
    fn bind_refuses_existing_occlusion_at_other_texcoord() {
        let materials = serde_json::json!([
            { "name": "Skin", "occlusionTexture": { "index": 0, "texCoord": 0 } },
            { "name": "DressPink" },
        ]);
        let glb = fixture_glb(materials);
        let params = BindParams {
            material_names: vec!["Skin".to_string()],
            ..BindParams::default()
        };
        let err =
            bind_occlusion(&glb, &ao_png(16, 16, 128), &params).expect_err("rebinding must refuse");
        let text = err.to_string();
        assert!(text.contains("Skin"), "error names the material: {text}");
        assert!(
            text.contains("texCoord 0"),
            "error names the existing texCoord: {text}"
        );
    }

    #[test]
    fn bind_refuses_unknown_and_ambiguous_materials() {
        let glb = fixture_glb(skin_materials());
        let params = BindParams {
            material_names: vec!["NoSuchMaterial".to_string()],
            ..BindParams::default()
        };
        let err = bind_occlusion(&glb, &ao_png(16, 16, 128), &params)
            .expect_err("unknown material must refuse");
        assert!(err.to_string().contains("NoSuchMaterial"));
        let dup_glb = fixture_glb(serde_json::json!([
            { "name": "Skin" }, { "name": "Skin" },
        ]));
        let params = BindParams {
            material_names: vec!["Skin".to_string()],
            ..BindParams::default()
        };
        let err = bind_occlusion(&dup_glb, &ao_png(16, 16, 128), &params)
            .expect_err("ambiguous material must refuse");
        assert!(err.to_string().contains("ambiguous"), "error: {err}");
    }

    #[test]
    fn bind_flat_white_ao_fails_contact_gate() {
        // The gate (b) planted control: flat-white AO
        // has no contact structure and must FAIL.
        let glb = fixture_glb(skin_materials());
        let params = BindParams {
            material_names: vec!["Skin".to_string()],
            ..BindParams::default()
        };
        let (_, report) = bind_occlusion(&glb, &ao_png(16, 16, 255), &params).expect("bind runs");
        assert_eq!(report.ao_mean_covered, 1.0);
        assert_eq!(report.ao_frac_below_0_60_covered, 0.0);
        assert!(!report.contact_gate_pass);
    }

    fn rebuild_glb(json: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = serde_json::to_vec(json).expect("json");
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2_u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(bin);
        out
    }

    #[test]
    fn verify_handles_sparse_accessors() {
        // Real pins carry sparse accessors (no
        // bufferView); the diff script compares their
        // canonical JSON. Same sparse accessor must
        // verify identical; a changed one must differ.
        let glb = fixture_glb(skin_materials());
        let parsed = parse_glb(&glb).expect("parse");
        let mut json = parsed.json.clone();
        json["accessors"]
            .as_array_mut()
            .expect("accessors")
            .push(serde_json::json!({
                "componentType": 5126, "count": 3, "type": "VEC3",
                "sparse": { "count": 1, "indices": 4, "values": 0 },
            }));
        let with_sparse = rebuild_glb(&json, &parsed.bin);
        let report = verify_accessors(&with_sparse, &with_sparse).expect("verify runs");
        assert!(report.identical, "diffs: {:?}", report.differing);
        let mut changed = json.clone();
        changed["accessors"][4]["sparse"]["count"] = serde_json::json!(2);
        let changed_glb = rebuild_glb(&changed, &parsed.bin);
        let report = verify_accessors(&with_sparse, &changed_glb).expect("verify runs");
        assert!(!report.identical);
        assert_eq!(report.differing.len(), 1);
        assert_eq!(report.differing[0].index, 4);
    }

    #[test]
    fn bind_refuses_when_census_covers_nothing() {
        let glb = fixture_glb_uv(skin_materials(), [[0.5, 0.5], [0.5, 0.5], [0.5, 0.5]]);
        let params = BindParams {
            material_names: vec!["Skin".to_string()],
            ..BindParams::default()
        };
        let err = bind_occlusion(&glb, &ao_png(16, 16, 128), &params)
            .expect_err("zero coverage must refuse");
        assert!(err.to_string().contains("covers no texels"), "error: {err}");
    }
}
