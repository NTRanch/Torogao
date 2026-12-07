//! `part-spec-skinning/1` — the OPTIONAL skinning declaration
//! for `part-spec/1` (GAP-01 of the Character Capability
//! Build-Out programme, 2026-12-07; standards S-A5 / M-6).
//!
//! `part-spec/1` carries pivot / seam / draw-order / palette
//! per part, but — as the Pell production findings proved
//! firsthand (finding F1) — no bone chain, no per-vertex
//! weights, and no texture-page assignment: skinning lived
//! only in harness code, and a builder fed a skinning-carrying
//! spec dropped the block silently. This module is the schema
//! of record for the declaration that closes that gap. It is
//! format-level shared-core: both engines' builders consume
//! the one implementation, neither engine depends on the
//! other.
//!
//! ## Shape
//!
//! A spec MAY carry one top-level `skinning` block:
//!
//! ```text
//! "skinning": {
//!   "extension": "part-spec-skinning/1",
//!   "stratum": "2d" | "3d",              // optional; derived
//!                                        // from the subject's
//!                                        // medium_class when
//!                                        // absent
//!   "bones": [{ "name": ..., "parent": ... | null, ... }],
//!   "texture_pages": [{ "index": 0, ... }],
//!   "parts": [{
//!     "part_id": ...,                    // a part of the host spec
//!     "chain": { "top": ..., "bottom": ..., ... }
//!       | "bone_chain": [bone, ...],     // one chain shape
//!     "texture_page": 0,                 // optional index into
//!                                        // texture_pages
//!     "weights": [[[bone, w], ...], ...] // per-vertex influences
//!       | "weights_ref": "named-ref",    // exactly one of the two
//!     "weight_distribution": {           // the M-6 class;
//!       "histogram_class": "influence-max-2",   // required with
//!       "entropy_band": [0.0, 1.0] | "diffuse"  // weights_ref,
//!     }                                    // verified when inline
//!   }]
//! }
//! ```
//!
//! ## The stratum rule (S-A5) — explicit, and gated as such
//!
//! The two strata run DIFFERENT influence regimes, and
//! applying either regime's rule to the other stratum is the
//! named error this schema exists to prevent:
//!
//! - **3D: the 4-influence ceiling is HARD.** A vertex with
//!   more than [`INFLUENCE_CEILING_3D`] influences in a
//!   3D-declared block is a schema violation, refused by name
//!   (`SKINNING_STRATUM_CEILING`) — never clamped, never
//!   silently renormalised.
//! - **2D: uncapped BY DESIGN.** A 2D-declared block may
//!   carry any influence count; applying the 3D ceiling to it
//!   is the same named error in the other direction.
//!
//! ## The M-6 weight-distribution class
//!
//! Each part's weights carry a class: the influence histogram
//! class (`influence-max-<n>`, n = the largest per-vertex
//! influence count) and an entropy band over the part's
//! normalised weight entropy (Shannon entropy of the weight
//! entries, divided by its maximum for the entry count, in
//! [0, 1]; bands in [`entropy_band_name`]). A declared class
//! is verified against the computed one; a mismatch is
//! reported on the part summary (the consuming builder's
//! DISPOSE gate fails it by name) — it is not a parse
//! refusal, because the block is well-formed, merely wrong
//! about itself.
//!
//! ## Bounds (Tiger Style)
//!
//! Validation is bounded work: at most [`MAX_BONES`] bones,
//! [`MAX_TEXTURE_PAGES`] pages, [`MAX_SKINNING_PARTS`] parts
//! and [`MAX_VERTICES_PER_PART`] vertices per part are read;
//! anything beyond is refused by name, never truncated.

#![forbid(unsafe_code)]

use serde_json::Value;

/// The extension token a skinning block declares.
pub const SKINNING_EXTENSION: &str = "part-spec-skinning/1";

/// The hard per-vertex influence ceiling of the 3D stratum
/// (S-A5). The 2D stratum has no ceiling, by design.
pub const INFLUENCE_CEILING_3D: usize = 4;

/// Validation bounds.
pub const MAX_BONES: usize = 4096;
/// Validation bounds.
pub const MAX_TEXTURE_PAGES: usize = 1024;
/// Validation bounds.
pub const MAX_SKINNING_PARTS: usize = 4096;
/// Validation bounds.
pub const MAX_VERTICES_PER_PART: usize = 1_000_000;

/// A per-vertex weight sum must recompute to 1.0 within this
/// tolerance (the estate's weight writers emit f32-rounded
/// pairs; measured deviation on the Pell block is 3e-8).
pub const WEIGHT_SUM_TOLERANCE: f64 = 1e-4;

/// A named skinning refusal: the block cannot be read as
/// `part-spec-skinning/1`, and the refusal says why, by name.
/// Refusals are distinct from gate failures — a gate failure
/// is a verdict on a well-formed block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinningError {
    /// Machine-readable refusal name (e.g.
    /// `SKINNING_STRATUM_CEILING`).
    pub name: &'static str,
    /// What, exactly, refused.
    pub detail: String,
}

impl SkinningError {
    fn new(name: &'static str, detail: impl Into<String>) -> Self {
        SkinningError {
            name,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for SkinningError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.detail)
    }
}

impl std::error::Error for SkinningError {}

/// The crate's result type for skinning validation.
pub type SkinningResult<T> = Result<T, SkinningError>;

/// The stratum a skinning block is declared under. The
/// stratum selects the influence regime (see the module
/// docs): confusing the two is the S-A5 named error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stratum {
    /// Layered / parts puppets and sprite skin: influence
    /// count uncapped, by design.
    TwoD,
    /// Skinned mesh: the 4-influence ceiling is hard.
    ThreeD,
}

impl Stratum {
    /// The declaration token (`"2d"` / `"3d"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Stratum::TwoD => "2d",
            Stratum::ThreeD => "3d",
        }
    }

    /// The influence ceiling this stratum imposes, if any.
    pub fn influence_ceiling(&self) -> Option<usize> {
        match self {
            Stratum::TwoD => None,
            Stratum::ThreeD => Some(INFLUENCE_CEILING_3D),
        }
    }

    /// Derive the stratum from a subject medium class when a
    /// block declares none: a medium naming 3D runs the 3D
    /// regime; every other medium runs the 2D regime.
    pub fn from_medium_class(medium_class: &str) -> Stratum {
        if medium_class.contains("3d") {
            Stratum::ThreeD
        } else {
            Stratum::TwoD
        }
    }
}

/// One part's M-6 weight-distribution class, computed from
/// its weights.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightClass {
    /// Influence histogram class: `influence-max-<n>`.
    pub histogram_class: String,
    /// Normalised weight entropy in [0, 1].
    pub entropy_norm: f64,
    /// The entropy band the normalised entropy falls in.
    pub entropy_band: &'static str,
}

/// The entropy band of a normalised entropy in [0, 1]:
/// `concentrated` below 1/3, `mixed` below 2/3, `diffuse`
/// from 2/3 up. A single-entry distribution has entropy 0.
pub fn entropy_band_name(entropy_norm: f64) -> &'static str {
    if entropy_norm < 1.0 / 3.0 {
        "concentrated"
    } else if entropy_norm < 2.0 / 3.0 {
        "mixed"
    } else {
        "diffuse"
    }
}

/// Compute the M-6 class of one part's per-vertex weights
/// (each vertex a list of `(bone, weight)` influences whose
/// weights sum to 1).
pub fn compute_weight_class(weights: &[Vec<(String, f64)>]) -> WeightClass {
    let max_influences = weights.iter().map(|vertex| vertex.len()).max().unwrap_or(0);
    let entry_count: usize = weights.iter().map(|vertex| vertex.len()).sum();
    let total: f64 = weights.iter().flatten().map(|(_, w)| *w).sum();
    let entropy_norm = if entry_count <= 1 || total <= 0.0 {
        0.0
    } else {
        let entropy_bits: f64 = weights
            .iter()
            .flatten()
            .map(|(_, w)| {
                let p = *w / total;
                if p > 0.0 { -p * p.log2() } else { 0.0 }
            })
            .sum();
        entropy_bits / (entry_count as f64).log2()
    };
    WeightClass {
        histogram_class: format!("influence-max-{max_influences}"),
        entropy_norm,
        entropy_band: entropy_band_name(entropy_norm),
    }
}

/// How one part's weights are carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeightsMode {
    /// Per-vertex weights inline in the declaration.
    Inline,
    /// A named reference to weights held elsewhere.
    Reference,
}

/// The validated summary of one part's skinning declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinningPartSummary {
    /// The host spec part this declaration skins.
    pub part_id: String,
    /// The bone chain, in chain order (a `chain {top, bottom}`
    /// declaration summarises to `[top, …, bottom]` endpoints).
    pub chain: Vec<String>,
    /// The texture-page index, when assigned.
    pub texture_page: Option<i64>,
    /// Inline weights or a named reference.
    pub weights_mode: WeightsMode,
    /// The named reference, for [`WeightsMode::Reference`].
    pub weights_ref: Option<String>,
    /// Vertex count (inline mode only; 0 for a reference).
    pub vertex_count: usize,
    /// Largest per-vertex influence count (inline mode; for a
    /// reference, the count parsed from the declared
    /// histogram class).
    pub max_influences: usize,
    /// The computed M-6 class (inline mode only).
    pub computed_class: Option<WeightClass>,
    /// The declared M-6 histogram class, when declared.
    pub declared_histogram_class: Option<String>,
    /// True when every declared class field recomputes (or
    /// none was declared). The consuming builder's DISPOSE
    /// gate reads this; a false here fails that gate by name.
    pub declared_class_verified: bool,
    /// Why the declared class did not verify, when it didn't.
    pub class_mismatch: Option<String>,
}

/// The validated summary of a whole skinning block.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinningSummary {
    /// The stratum the block was validated under.
    pub stratum: Stratum,
    /// True when the stratum was declared in the block;
    /// false when derived from the subject's medium class.
    pub stratum_declared: bool,
    /// Bone count of the block's skeleton.
    pub bone_count: usize,
    /// Texture-page count.
    pub texture_page_count: usize,
    /// Per-part summaries, in declaration order.
    pub parts: Vec<SkinningPartSummary>,
    /// Total skinned vertices (inline weights only).
    pub total_vertices: usize,
}

/// The spec's top-level skinning block, when it carries one.
pub fn skinning_block(spec: &Value) -> Option<&Value> {
    spec.get("skinning")
}

fn req_field<'a>(obj: &'a Value, field: &str, what: &str) -> SkinningResult<&'a Value> {
    obj.get(field).ok_or_else(|| {
        SkinningError::new(
            "SKINNING_MISSING_FIELD",
            format!("{what} carries no {field} field"),
        )
    })
}

fn req_str(obj: &Value, field: &str, what: &str) -> SkinningResult<String> {
    req_field(obj, field, what)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| {
            SkinningError::new(
                "SKINNING_FIELD_TYPE",
                format!("{what}.{field} is not a string"),
            )
        })
}

/// Read a declared `weight_distribution` object into
/// `(histogram_class, entropy_band_value)`.
fn declared_class(part: &Value, what: &str) -> SkinningResult<Option<(String, Option<Value>)>> {
    let Some(declared) = part.get("weight_distribution") else {
        return Ok(None);
    };
    let histogram = req_str(
        declared,
        "histogram_class",
        &format!("{what} weight_distribution"),
    )?;
    Ok(Some((histogram, declared.get("entropy_band").cloned())))
}

/// Check a declared entropy band against the computed class.
/// The band may be a name (`"diffuse"`) or a `[lo, hi]`
/// numeric range over normalised entropy.
fn entropy_band_matches(declared: &Value, computed: &WeightClass) -> bool {
    match declared {
        Value::String(name) => name == computed.entropy_band,
        Value::Array(range) if range.len() == 2 => {
            let lo = range[0].as_f64().unwrap_or(f64::NAN);
            let hi = range[1].as_f64().unwrap_or(f64::NAN);
            lo <= computed.entropy_norm && computed.entropy_norm <= hi
        }
        _ => false,
    }
}

/// Parse the influence count out of a declared histogram
/// class token (`influence-max-<n>`).
fn histogram_max_influences(histogram_class: &str) -> Option<usize> {
    histogram_class
        .strip_prefix("influence-max-")?
        .parse::<usize>()
        .ok()
}

/// Validate the skinning block of a `part-spec/1` document.
///
/// Returns `Ok(None)` when the spec declares no skinning —
/// the declaration is optional and its absence is not an
/// error. Structural violations (unknown bones or parts,
/// weight sums, the stratum ceiling, unresolved references)
/// refuse by name; a declared M-6 class that does not
/// recompute is reported on the summary, not refused (see
/// the module docs).
pub fn validate_skinning(spec: &Value) -> SkinningResult<Option<SkinningSummary>> {
    let Some(block) = skinning_block(spec) else {
        return Ok(None);
    };
    if !block.is_object() {
        return Err(SkinningError::new(
            "SKINNING_FIELD_TYPE",
            "the skinning block is not an object",
        ));
    }
    let extension = req_str(block, "extension", "skinning block")?;
    if extension != SKINNING_EXTENSION {
        return Err(SkinningError::new(
            "SKINNING_EXTENSION_MISMATCH",
            format!("skinning block declares extension {extension:?}, not {SKINNING_EXTENSION:?}"),
        ));
    }

    // Stratum: declared in the block, or derived from the
    // subject's medium class. The stratum selects the
    // influence regime — see the module docs (S-A5).
    let (stratum, stratum_declared) = match block.get("stratum") {
        Some(Value::String(token)) => (
            match token.as_str() {
                "2d" => Stratum::TwoD,
                "3d" => Stratum::ThreeD,
                other => {
                    return Err(SkinningError::new(
                        "SKINNING_STRATUM_UNKNOWN",
                        format!(
                            "stratum {other:?} is neither \"2d\" nor \"3d\" — the stratum \
                             must be named, because it selects the influence regime (S-A5)"
                        ),
                    ));
                }
            },
            true,
        ),
        Some(_) => {
            return Err(SkinningError::new(
                "SKINNING_FIELD_TYPE",
                "skinning.stratum is not a string",
            ));
        }
        None => {
            let medium = spec
                .get("subject")
                .and_then(|subject| subject.get("medium_class"))
                .and_then(Value::as_str)
                .unwrap_or("");
            (Stratum::from_medium_class(medium), false)
        }
    };

    // Bones: named, unique, parents within the set.
    let bones = req_field(block, "bones", "skinning block")?
        .as_array()
        .ok_or_else(|| {
            SkinningError::new("SKINNING_FIELD_TYPE", "skinning.bones is not an array")
        })?;
    if bones.len() > MAX_BONES {
        return Err(SkinningError::new(
            "SKINNING_LIMIT",
            format!(
                "skinning.bones carries {} entries, over the {MAX_BONES} bound",
                bones.len()
            ),
        ));
    }
    let mut bone_names: Vec<String> = Vec::with_capacity(bones.len());
    for (i, bone) in bones.iter().enumerate() {
        let name = req_str(bone, "name", &format!("skinning bones[{i}]"))?;
        if bone_names.contains(&name) {
            return Err(SkinningError::new(
                "SKINNING_DUPLICATE_BONE",
                format!("bone {name:?} is declared twice"),
            ));
        }
        bone_names.push(name);
    }
    for (i, bone) in bones.iter().enumerate() {
        if let Some(parent) = bone.get("parent") {
            if let Some(parent) = parent.as_str() {
                if !bone_names.iter().any(|name| name == parent) {
                    return Err(SkinningError::new(
                        "SKINNING_UNKNOWN_BONE",
                        format!("skinning bones[{i}] parent {parent:?} is not a declared bone"),
                    ));
                }
            } else if !parent.is_null() {
                return Err(SkinningError::new(
                    "SKINNING_FIELD_TYPE",
                    format!("skinning bones[{i}].parent is neither a string nor null"),
                ));
            }
        }
    }

    // Texture pages: indexed, unique.
    let pages = req_field(block, "texture_pages", "skinning block")?
        .as_array()
        .ok_or_else(|| {
            SkinningError::new(
                "SKINNING_FIELD_TYPE",
                "skinning.texture_pages is not an array",
            )
        })?;
    if pages.len() > MAX_TEXTURE_PAGES {
        return Err(SkinningError::new(
            "SKINNING_LIMIT",
            format!(
                "skinning.texture_pages carries {} entries, over the {MAX_TEXTURE_PAGES} bound",
                pages.len()
            ),
        ));
    }
    let mut page_indices: Vec<i64> = Vec::with_capacity(pages.len());
    for (i, page) in pages.iter().enumerate() {
        let index = req_field(page, "index", &format!("skinning texture_pages[{i}]"))?
            .as_i64()
            .ok_or_else(|| {
                SkinningError::new(
                    "SKINNING_FIELD_TYPE",
                    format!("skinning texture_pages[{i}].index is not an integer"),
                )
            })?;
        if page_indices.contains(&index) {
            return Err(SkinningError::new(
                "SKINNING_DUPLICATE_TEXTURE_PAGE",
                format!("texture page index {index} is declared twice"),
            ));
        }
        page_indices.push(index);
    }

    // Host part ids: `part_id` in the flat shape, `id` in
    // the pixel shape.
    let host_parts = spec.get("parts").and_then(Value::as_array).ok_or_else(|| {
        SkinningError::new(
            "SKINNING_MISSING_FIELD",
            "the host spec carries no parts array for the skinning block to skin",
        )
    })?;
    let host_part_ids: Vec<String> = host_parts
        .iter()
        .filter_map(|part| {
            part.get("part_id")
                .or_else(|| part.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();

    let parts = req_field(block, "parts", "skinning block")?
        .as_array()
        .ok_or_else(|| {
            SkinningError::new("SKINNING_FIELD_TYPE", "skinning.parts is not an array")
        })?;
    if parts.is_empty() || parts.len() > MAX_SKINNING_PARTS {
        return Err(SkinningError::new(
            "SKINNING_LIMIT",
            format!(
                "skinning.parts carries {} entries, outside 1..={MAX_SKINNING_PARTS}",
                parts.len()
            ),
        ));
    }

    let mut summaries: Vec<SkinningPartSummary> = Vec::with_capacity(parts.len());
    let mut total_vertices: usize = 0;
    for (i, part) in parts.iter().enumerate() {
        let what = format!("skinning parts[{i}]");
        let part_id = req_str(part, "part_id", &what)?;
        if !host_part_ids.iter().any(|id| id == &part_id) {
            return Err(SkinningError::new(
                "SKINNING_UNKNOWN_PART",
                format!("{what} skins part {part_id:?}, which the host spec does not carry"),
            ));
        }
        if summaries
            .iter()
            .any(|s: &SkinningPartSummary| s.part_id == part_id)
        {
            return Err(SkinningError::new(
                "SKINNING_DUPLICATE_PART",
                format!("part {part_id:?} is skinned twice"),
            ));
        }

        // Chain: `bone_chain` array, or the `chain {top,
        // bottom}` object (endpoints, in order).
        let chain: Vec<String> = if let Some(chain) = part.get("bone_chain") {
            let entries = chain.as_array().ok_or_else(|| {
                SkinningError::new(
                    "SKINNING_FIELD_TYPE",
                    format!("{what}.bone_chain is not an array"),
                )
            })?;
            let mut names = Vec::with_capacity(entries.len());
            for entry in entries {
                names.push(entry.as_str().map(str::to_string).ok_or_else(|| {
                    SkinningError::new(
                        "SKINNING_FIELD_TYPE",
                        format!("{what}.bone_chain carries a non-string entry"),
                    )
                })?);
            }
            names
        } else if let Some(chain) = part.get("chain") {
            let top = req_str(chain, "top", &format!("{what} chain"))?;
            let bottom = req_str(chain, "bottom", &format!("{what} chain"))?;
            if top == bottom {
                vec![top]
            } else {
                vec![top, bottom]
            }
        } else {
            return Err(SkinningError::new(
                "SKINNING_MISSING_FIELD",
                format!("{what} carries neither a bone_chain nor a chain declaration"),
            ));
        };
        if chain.is_empty() {
            return Err(SkinningError::new(
                "SKINNING_MISSING_FIELD",
                format!("{what} declares an empty bone chain"),
            ));
        }
        for bone in &chain {
            if !bone_names.iter().any(|name| name == bone) {
                return Err(SkinningError::new(
                    "SKINNING_UNKNOWN_BONE",
                    format!("{what} chain names bone {bone:?}, which the block does not declare"),
                ));
            }
        }

        let texture_page = match part.get("texture_page") {
            None => None,
            Some(value) => {
                let index = value.as_i64().ok_or_else(|| {
                    SkinningError::new(
                        "SKINNING_FIELD_TYPE",
                        format!("{what}.texture_page is not an integer"),
                    )
                })?;
                if !page_indices.contains(&index) {
                    return Err(SkinningError::new(
                        "SKINNING_UNKNOWN_TEXTURE_PAGE",
                        format!(
                            "{what} assigns texture page {index}, which the block does not declare"
                        ),
                    ));
                }
                Some(index)
            }
        };

        let declared = declared_class(part, &what)?;
        let (weights_mode, weights_ref, vertex_count, max_influences, computed_class) = match (
            part.get("weights"),
            part.get("weights_ref"),
        ) {
            (Some(_), Some(_)) => {
                return Err(SkinningError::new(
                    "SKINNING_WEIGHTS_AMBIGUOUS",
                    format!(
                        "{what} carries both inline weights and a weights_ref — \
                             exactly one weight carrier is allowed"
                    ),
                ));
            }
            (None, None) => {
                return Err(SkinningError::new(
                    "SKINNING_WEIGHTS_MISSING",
                    format!(
                        "{what} carries neither inline weights nor a weights_ref — \
                             a skinning declaration without weights is not a declaration"
                    ),
                ));
            }
            (None, Some(reference)) => {
                let reference = reference
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        SkinningError::new(
                            "SKINNING_FIELD_TYPE",
                            format!("{what}.weights_ref is not a non-empty string"),
                        )
                    })?;
                // A reference's distribution cannot be
                // recomputed here, so its M-6 class must
                // be declared — and the declared class is
                // itself stratum-checked below.
                let (histogram, _) = declared.clone().ok_or_else(|| {
                    SkinningError::new(
                        "SKINNING_WEIGHTS_UNRESOLVED",
                        format!(
                            "{what} refers to weights by name ({reference:?}) but \
                                 declares no weight_distribution class for them"
                        ),
                    )
                })?;
                let max_influences = histogram_max_influences(&histogram).ok_or_else(|| {
                    SkinningError::new(
                        "SKINNING_CLASS_MISMATCH",
                        format!(
                            "{what} declares histogram class {histogram:?}, \
                                     not an influence-max-<n> class"
                        ),
                    )
                })?;
                (
                    WeightsMode::Reference,
                    Some(reference.to_string()),
                    0,
                    max_influences,
                    None,
                )
            }
            (Some(weights), None) => {
                let vertices = weights.as_array().ok_or_else(|| {
                    SkinningError::new(
                        "SKINNING_FIELD_TYPE",
                        format!("{what}.weights is not an array"),
                    )
                })?;
                if vertices.len() > MAX_VERTICES_PER_PART {
                    return Err(SkinningError::new(
                        "SKINNING_LIMIT",
                        format!(
                            "{what} carries {} vertices, over the {MAX_VERTICES_PER_PART} bound",
                            vertices.len()
                        ),
                    ));
                }
                let mut parsed: Vec<Vec<(String, f64)>> = Vec::with_capacity(vertices.len());
                for (v, vertex) in vertices.iter().enumerate() {
                    let influences = vertex.as_array().ok_or_else(|| {
                        SkinningError::new(
                            "SKINNING_FIELD_TYPE",
                            format!("{what}.weights[{v}] is not an array of influences"),
                        )
                    })?;
                    if influences.is_empty() {
                        return Err(SkinningError::new(
                            "SKINNING_WEIGHT_SUM",
                            format!("{what}.weights[{v}] carries no influences (sum 0)"),
                        ));
                    }
                    // THE STRATUM RULE (S-A5): the 3D
                    // ceiling is hard; the 2D stratum is
                    // uncapped by design. Applying either
                    // regime to the other is the named
                    // error — so the ceiling is consulted
                    // only under the declared stratum.
                    if let Some(ceiling) = stratum.influence_ceiling() {
                        if influences.len() > ceiling {
                            return Err(SkinningError::new(
                                "SKINNING_STRATUM_CEILING",
                                format!(
                                    "{what} vertex {v} carries {} influences under \
                                         stratum \"3d\", whose ceiling is {ceiling} \
                                         (S-A5: the 3D ceiling is hard; the same \
                                         weights declared \"2d\" are uncapped by design)",
                                    influences.len()
                                ),
                            ));
                        }
                    }
                    let mut parsed_vertex: Vec<(String, f64)> =
                        Vec::with_capacity(influences.len());
                    let mut sum = 0.0_f64;
                    for influence in influences {
                        let pair = influence.as_array().ok_or_else(|| {
                            SkinningError::new(
                                "SKINNING_FIELD_TYPE",
                                format!(
                                    "{what}.weights[{v}] carries an influence that \
                                         is not a [bone, weight] pair"
                                ),
                            )
                        })?;
                        if pair.len() != 2 {
                            return Err(SkinningError::new(
                                "SKINNING_FIELD_TYPE",
                                format!(
                                    "{what}.weights[{v}] influence is not a \
                                         [bone, weight] pair"
                                ),
                            ));
                        }
                        let bone = pair[0].as_str().ok_or_else(|| {
                            SkinningError::new(
                                "SKINNING_FIELD_TYPE",
                                format!("{what}.weights[{v}] influence bone is not a string"),
                            )
                        })?;
                        if !bone_names.iter().any(|name| name == bone) {
                            return Err(SkinningError::new(
                                "SKINNING_UNKNOWN_BONE",
                                format!(
                                    "{what}.weights[{v}] names bone {bone:?}, which \
                                         the block does not declare"
                                ),
                            ));
                        }
                        let weight = pair[1].as_f64().ok_or_else(|| {
                            SkinningError::new(
                                "SKINNING_FIELD_TYPE",
                                format!("{what}.weights[{v}] influence weight is not a number"),
                            )
                        })?;
                        if !weight.is_finite() || weight <= 0.0 || weight > 1.0 {
                            return Err(SkinningError::new(
                                "SKINNING_WEIGHT_RANGE",
                                format!(
                                    "{what}.weights[{v}] influence weight {weight} is \
                                         outside (0, 1]"
                                ),
                            ));
                        }
                        sum += weight;
                        parsed_vertex.push((bone.to_string(), weight));
                    }
                    if (sum - 1.0).abs() > WEIGHT_SUM_TOLERANCE {
                        return Err(SkinningError::new(
                            "SKINNING_WEIGHT_SUM",
                            format!(
                                "{what}.weights[{v}] sums to {sum}, not 1.0 \
                                     (tolerance {WEIGHT_SUM_TOLERANCE})"
                            ),
                        ));
                    }
                    parsed.push(parsed_vertex);
                }
                let class = compute_weight_class(&parsed);
                let max_influences = parsed.iter().map(|vertex| vertex.len()).max().unwrap_or(0);
                total_vertices += parsed.len();
                (
                    WeightsMode::Inline,
                    None,
                    parsed.len(),
                    max_influences,
                    Some(class),
                )
            }
        };

        // The stratum ceiling also binds a reference's
        // declared class: a 3D block may not point at
        // weights whose declared class exceeds the ceiling.
        if let Some(ceiling) = stratum.influence_ceiling() {
            if max_influences > ceiling {
                return Err(SkinningError::new(
                    "SKINNING_STRATUM_CEILING",
                    format!(
                        "{what} declares {} influences under stratum \"3d\", whose \
                         ceiling is {ceiling} (S-A5)",
                        max_influences
                    ),
                ));
            }
        }

        // Declared M-6 class vs computed: a mismatch is
        // reported, not refused (module docs).
        let (declared_histogram_class, mut verified, mut mismatch) = match &declared {
            None => (None, true, None),
            Some((histogram, _)) => (Some(histogram.clone()), true, None),
        };
        if let (Some((histogram, band)), Some(computed)) = (&declared, &computed_class) {
            if histogram != &computed.histogram_class {
                verified = false;
                mismatch = Some(format!(
                    "declared histogram class {histogram:?} does not recompute \
                     (computed {:?})",
                    computed.histogram_class
                ));
            } else if let Some(band) = band {
                if !entropy_band_matches(band, computed) {
                    verified = false;
                    mismatch = Some(format!(
                        "declared entropy band {band} does not contain the computed \
                         normalised entropy {:.4} (band {:?})",
                        computed.entropy_norm, computed.entropy_band
                    ));
                }
            }
        }

        summaries.push(SkinningPartSummary {
            part_id,
            chain,
            texture_page,
            weights_mode,
            weights_ref,
            vertex_count,
            max_influences,
            computed_class,
            declared_histogram_class,
            declared_class_verified: verified,
            class_mismatch: mismatch.take(),
        });
    }

    Ok(Some(SkinningSummary {
        stratum,
        stratum_declared,
        bone_count: bone_names.len(),
        texture_page_count: page_indices.len(),
        parts: summaries,
        total_vertices,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec_with(weights: Value, stratum: &str) -> Value {
        json!({
            "format": "part-spec/1",
            "subject": {"name": "Fixture", "medium_class": "2d-flat"},
            "parts": [{"part_id": "torso"}],
            "skinning": {
                "extension": SKINNING_EXTENSION,
                "stratum": stratum,
                "bones": [
                    {"name": "root", "parent": null},
                    {"name": "spine", "parent": "root"},
                    {"name": "arm", "parent": "spine"},
                    {"name": "hand", "parent": "arm"},
                    {"name": "finger", "parent": "hand"},
                ],
                "texture_pages": [{"index": 0, "locator": "tex.rgba"}],
                "parts": [{
                    "part_id": "torso",
                    "bone_chain": ["root", "spine"],
                    "texture_page": 0,
                    "weights": weights,
                }],
            },
        })
    }

    fn five_influence_weights() -> Value {
        json!([[
            ["root", 0.2],
            ["spine", 0.2],
            ["arm", 0.2],
            ["hand", 0.2],
            ["finger", 0.2]
        ]])
    }

    #[test]
    fn absent_block_is_none_not_an_error() {
        let spec = json!({"format": "part-spec/1", "parts": []});
        assert_eq!(validate_skinning(&spec).unwrap(), None);
    }

    #[test]
    fn two_d_block_validates_and_class_computes() {
        let spec = spec_with(
            json!([[["root", 1.0]], [["root", 0.5], ["spine", 0.5]]]),
            "2d",
        );
        let summary = validate_skinning(&spec).unwrap().expect("summary");
        assert_eq!(summary.stratum, Stratum::TwoD);
        assert_eq!(summary.total_vertices, 2);
        let part = &summary.parts[0];
        assert_eq!(part.max_influences, 2);
        assert_eq!(
            part.computed_class.as_ref().unwrap().histogram_class,
            "influence-max-2"
        );
        assert!(part.declared_class_verified);
    }

    #[test]
    fn five_influences_pass_in_2d_and_refuse_in_3d() {
        // The stratum pair (S-A5): the SAME weights are
        // uncapped by design in 2D and a hard refusal in 3D.
        let spec = spec_with(five_influence_weights(), "2d");
        assert!(validate_skinning(&spec).unwrap().is_some());
        let spec = spec_with(five_influence_weights(), "3d");
        let err = validate_skinning(&spec).expect_err("3D ceiling must refuse");
        assert_eq!(err.name, "SKINNING_STRATUM_CEILING", "{err}");
    }

    #[test]
    fn four_influences_pass_in_3d() {
        let weights = json!([[
            ["root", 0.25],
            ["spine", 0.25],
            ["arm", 0.25],
            ["hand", 0.25]
        ]]);
        let spec = spec_with(weights, "3d");
        assert!(validate_skinning(&spec).unwrap().is_some());
    }

    #[test]
    fn unknown_bone_refuses_by_name() {
        let spec = spec_with(json!([[["nope", 1.0]]]), "2d");
        let err = validate_skinning(&spec).expect_err("unknown bone must refuse");
        assert_eq!(err.name, "SKINNING_UNKNOWN_BONE", "{err}");
    }

    #[test]
    fn weight_sum_refuses_by_name() {
        let spec = spec_with(json!([[["root", 0.5]]]), "2d");
        let err = validate_skinning(&spec).expect_err("bad sum must refuse");
        assert_eq!(err.name, "SKINNING_WEIGHT_SUM", "{err}");
    }

    #[test]
    fn declared_class_mismatch_is_reported_not_refused() {
        let mut spec = spec_with(json!([[["root", 1.0]]]), "2d");
        spec["skinning"]["parts"][0]["weight_distribution"] =
            json!({"histogram_class": "influence-max-4"});
        let summary = validate_skinning(&spec).unwrap().expect("summary");
        assert!(!summary.parts[0].declared_class_verified);
        assert!(summary.parts[0].class_mismatch.is_some());
    }

    #[test]
    fn weights_ref_needs_a_declared_class() {
        let mut spec = spec_with(json!([]), "2d");
        spec["skinning"]["parts"][0]
            .as_object_mut()
            .unwrap()
            .remove("weights");
        spec["skinning"]["parts"][0]["weights_ref"] = json!("torso.weights");
        let err = validate_skinning(&spec).expect_err("unresolved ref must refuse");
        assert_eq!(err.name, "SKINNING_WEIGHTS_UNRESOLVED", "{err}");
        spec["skinning"]["parts"][0]["weight_distribution"] =
            json!({"histogram_class": "influence-max-2"});
        let summary = validate_skinning(&spec).unwrap().expect("summary");
        assert_eq!(summary.parts[0].weights_mode, WeightsMode::Reference);
        assert_eq!(summary.parts[0].max_influences, 2);
    }
}
