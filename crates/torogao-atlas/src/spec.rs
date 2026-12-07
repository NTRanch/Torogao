//! The spec binding (GAP-08 spec leg / GAP-01 field, tranche
//! T4-binding): the packer consumes a `part-spec/1` document's
//! texture-page assignments directly, instead of a hand-authored
//! `atlas-page-manifest/1`.
//!
//! Two spec shapes are honoured:
//! - **Plain `part-spec/1`:** each part's page is the file named
//!   by its `source_locator` (`... -> art/tex_<part>.rgba`), its
//!   region is the rect declared in its `proportion`, its pivot
//!   the declared canvas pivot, and the page size is the spec's
//!   canvas (`grid.canvas_px`).
//! - **Skinning-extended (`part-spec-skinning/1`, tranche T1):**
//!   the skinning block's `texture_pages` table and each part's
//!   `texture_page` index are the assignment of record. The
//!   index determines the part's page; the block's `rect_canvas`
//!   must agree with the plain part's declared rect, and the
//!   page's locator must agree with the plain part's own
//!   locator — a disagreement is a refusal by name, never a
//!   silent choice between the two declarations. Full skinning
//!   validation (weights, stratum, M-6) remains
//!   `torogao-format`'s job; this binding consumes the page
//!   assignment only, after the spec's own hash verifies.
//!
//! Tamper evidence (W-5 style): the spec's carried
//! `hash_binding.spec_hash` is recomputed over the canonical
//! JSON of the document minus `hash_binding` before anything
//! is read from it. A page assignment tampered after hashing
//! fails that recomputation and is refused as
//! `SPEC_HASH_MISMATCH`, naming claimed vs recomputed.
//!
//! Page assignment determines atlas region grouping: parts are
//! grouped by their assigned page, the groups are recorded in
//! the binding, and two parts assigned to the SAME page whose
//! regions overlap on that page are a collision the packer
//! cannot honour (their pixels would share one page region —
//! the F3 contamination shape inside a page) — refused by name
//! as `SPEC_PAGE_REGION_COLLISION`, never silently overlapped.
//!
//! The emitted region map is bound back to the spec: a
//! spec-driven map carries a `spec_binding` block
//! (`atlas-spec-binding/1`) naming the spec hash, the spec
//! file's sha256, and every part's page assignment, all under
//! the map's own W-5 hash binding. `verify_map_spec_binding`
//! re-checks a map against a spec: a map bound to a different
//! spec, or whose recorded assignment differs from the spec's,
//! is refused by name.

use serde_json::Value;

use crate::manifest::{PageManifest, PagePart};
use crate::{AtlasError, PART_COUNT_MAX, Point, Rect, canonical_json, sha256_hex};

/// Format tag of the host spec this binding consumes.
pub const SPEC_FORMAT: &str = "part-spec/1";
/// Format tag of the binding block a spec-driven region map
/// carries.
pub const SPEC_BINDING_FORMAT: &str = "atlas-spec-binding/1";
/// The skinning extension token whose page assignment this
/// binding honours (tranche T1).
pub const SKINNING_EXTENSION_OF_RECORD: &str = "part-spec-skinning/1";

/// One part's spec-derived page assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecPartBinding {
    /// Part name (the spec's `part_id`).
    pub name: String,
    /// The skinning block's `texture_page` index, when the
    /// spec is skinning-extended and assigns one.
    pub texture_page: Option<i64>,
    /// The assigned page's locator (file path, relative to the
    /// spec's directory).
    pub page: String,
    /// The part's region on its page (canvas coordinates).
    pub region: Rect,
    /// The part's pivot in page coordinates.
    pub pivot: Point,
}

/// The whole spec binding: everything a region map records to
/// be bound back to the spec it was packed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecBinding {
    /// The spec's verified `hash_binding.spec_hash`.
    pub spec_hash: String,
    /// sha256 of the spec file's raw bytes.
    pub spec_file_sha256: String,
    /// Subject name, when the spec names one.
    pub subject: Option<String>,
    /// The skinning extension token, when the spec carries a
    /// skinning block.
    pub skinning_extension: Option<String>,
    /// Per-part assignments, in spec declaration order.
    pub parts: Vec<SpecPartBinding>,
    /// Region grouping by assigned page: `(page, part names
    /// sorted ascending)`, pages sorted ascending.
    pub texture_page_groups: Vec<(String, Vec<String>)>,
}

impl SpecBinding {
    /// The binding as the JSON block a spec-driven region map
    /// carries under `spec_binding`.
    pub fn to_json(&self) -> Value {
        let groups: Vec<Value> = self
            .texture_page_groups
            .iter()
            .map(|(page, names)| serde_json::json!({"page": page, "parts": names}))
            .collect();
        let parts: Vec<Value> = self
            .parts
            .iter()
            .map(|part| {
                serde_json::json!({
                    "name": part.name,
                    "texture_page": part.texture_page,
                    "page": part.page,
                })
            })
            .collect();
        serde_json::json!({
            "format": SPEC_BINDING_FORMAT,
            "spec_format": SPEC_FORMAT,
            "spec_hash": self.spec_hash,
            "spec_file_sha256": self.spec_file_sha256,
            "subject": self.subject,
            "skinning_extension": self.skinning_extension,
            "texture_page_groups": groups,
            "parts": parts,
        })
    }
}

fn refuse(name: &'static str, detail: impl Into<String>) -> AtlasError {
    AtlasError::SpecRefusal(format!("{name}: {}", detail.into()))
}

/// `value` rebuilt with every object's keys in sorted order,
/// recursively — the estate canonical-JSON shape (the same
/// construction `torogao-part-assembly`'s W-5 binding uses),
/// so serialisation emits sorted keys regardless of the map
/// backing serde_json was compiled with.
pub fn sort_keys(value: &Value) -> Value {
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

/// The W-5-style self-hash of a spec document: sha256 of the
/// canonical JSON (sorted keys, compact separators, UTF-8) of
/// the document minus its `hash_binding` block. This is the
/// recomputation the carried `spec_hash` must survive.
pub fn compute_spec_hash(spec: &Value) -> String {
    let mut body = spec.clone();
    if let Value::Object(map) = &mut body {
        map.remove("hash_binding");
    }
    sha256_hex(canonical_json(&sort_keys(&body)).as_bytes())
}

/// Derive the page manifest and the binding from a `part-spec/1`
/// document's raw bytes. The spec's carried hash is verified
/// first; nothing is read from a spec whose hash does not
/// recompute.
pub fn manifest_from_spec(spec_bytes: &[u8]) -> Result<(PageManifest, SpecBinding), AtlasError> {
    let spec: Value = serde_json::from_slice(spec_bytes)
        .map_err(|err| refuse("SPEC_PARSE", format!("spec is not JSON: {err}")))?;
    if spec["format"].as_str() != Some(SPEC_FORMAT) {
        return Err(refuse(
            "SPEC_FORMAT_MISMATCH",
            format!("expected format {SPEC_FORMAT}, got {}", spec["format"]),
        ));
    }
    let claimed = spec["hash_binding"]["spec_hash"].as_str().ok_or_else(|| {
        refuse(
            "SPEC_HASH_BINDING_MISSING",
            "spec carries no hash_binding.spec_hash; an unbound spec cannot drive packing",
        )
    })?;
    let recomputed = compute_spec_hash(&spec);
    if recomputed != claimed {
        return Err(AtlasError::SpecHashMismatch {
            claimed: claimed.to_string(),
            recomputed,
        });
    }
    let spec_hash = claimed.to_string();

    let canvas = spec["grid"]["canvas_px"]
        .as_array()
        .ok_or_else(|| refuse("SPEC_MISSING_FIELD", "spec carries no grid.canvas_px array"))?;
    let (canvas_w, canvas_h) = (
        u32_at(canvas, 0, "grid.canvas_px")?,
        u32_at(canvas, 1, "grid.canvas_px")?,
    );

    let plain_parts = spec["parts"]
        .as_array()
        .ok_or_else(|| refuse("SPEC_MISSING_FIELD", "spec carries no parts array"))?;
    if plain_parts.len() > PART_COUNT_MAX {
        return Err(AtlasError::BoundExceeded(format!(
            "part count {} > {PART_COUNT_MAX}",
            plain_parts.len()
        )));
    }
    if plain_parts.is_empty() {
        return Err(refuse("SPEC_MISSING_FIELD", "spec declares no parts"));
    }

    // Plain declarations: name -> (region corners, pivot, page).
    let mut plain: Vec<PlainPart> = Vec::with_capacity(plain_parts.len());
    let mut seen = std::collections::BTreeSet::new();
    for entry in plain_parts {
        let name = entry["part_id"]
            .as_str()
            .ok_or_else(|| refuse("SPEC_MISSING_FIELD", "a spec part carries no part_id"))?;
        if !seen.insert(name.to_string()) {
            return Err(AtlasError::DuplicatePartName(name.to_string()));
        }
        let rect = parse_proportion(entry, name)?;
        let pivot = Point {
            x: entry["pivot"]["x"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| {
                    refuse(
                        "SPEC_FIELD_TYPE",
                        format!("part {name} pivot.x is not a u32"),
                    )
                })?,
            y: entry["pivot"]["y"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| {
                    refuse(
                        "SPEC_FIELD_TYPE",
                        format!("part {name} pivot.y is not a u32"),
                    )
                })?,
        };
        let locator = entry["source_locator"].as_str().ok_or_else(|| {
            refuse(
                "SPEC_MISSING_FIELD",
                format!("part {name} carries no source_locator"),
            )
        })?;
        let page = locator
            .rsplit("->")
            .next()
            .map(str::trim)
            .filter(|page| !page.is_empty())
            .ok_or_else(|| {
                refuse(
                    "SPEC_BAD_LOCATOR",
                    format!("part {name} source_locator names no page file: {locator}"),
                )
            })?;
        plain.push(PlainPart {
            name: name.to_string(),
            rect,
            pivot,
            page: page.to_string(),
        });
    }

    // Skinning extension: the texture-page assignment of record.
    let mut assignments: std::collections::BTreeMap<String, Option<i64>> =
        std::collections::BTreeMap::new();
    let mut skinning_extension: Option<String> = None;
    if let Some(block) = spec.get("skinning") {
        let extension = block["extension"].as_str().ok_or_else(|| {
            refuse(
                "SPEC_MISSING_FIELD",
                "skinning block carries no extension token",
            )
        })?;
        if extension != SKINNING_EXTENSION_OF_RECORD {
            return Err(refuse(
                "SPEC_SKINNING_EXTENSION_MISMATCH",
                format!(
                    "skinning block declares extension {extension:?}, not {SKINNING_EXTENSION_OF_RECORD:?}"
                ),
            ));
        }
        skinning_extension = Some(extension.to_string());
        let pages = block["texture_pages"].as_array().ok_or_else(|| {
            refuse(
                "SPEC_MISSING_FIELD",
                "skinning block carries no texture_pages array",
            )
        })?;
        let mut page_by_index: std::collections::BTreeMap<i64, String> =
            std::collections::BTreeMap::new();
        for page in pages {
            let index = page["index"].as_i64().ok_or_else(|| {
                refuse(
                    "SPEC_FIELD_TYPE",
                    "a texture_pages entry carries no integer index",
                )
            })?;
            let locator = page["locator"].as_str().ok_or_else(|| {
                refuse(
                    "SPEC_MISSING_FIELD",
                    format!("texture_pages[{index}] carries no locator"),
                )
            })?;
            if page_by_index.insert(index, locator.to_string()).is_some() {
                return Err(refuse(
                    "SPEC_DUPLICATE_TEXTURE_PAGE",
                    format!("texture page index {index} is declared twice"),
                ));
            }
        }
        let skinning_parts = block["parts"].as_array().ok_or_else(|| {
            refuse(
                "SPEC_MISSING_FIELD",
                "skinning block carries no parts array",
            )
        })?;
        for entry in skinning_parts {
            let name = entry["part_id"].as_str().ok_or_else(|| {
                refuse("SPEC_MISSING_FIELD", "a skinning part carries no part_id")
            })?;
            let host = plain.iter().find(|part| part.name == name).ok_or_else(|| {
                refuse(
                    "SPEC_UNKNOWN_PART",
                    format!("skinning part {name} is not a part of the host spec"),
                )
            })?;
            if assignments.contains_key(name) {
                return Err(refuse(
                    "SPEC_DUPLICATE_PART",
                    format!("skinning block declares part {name} twice"),
                ));
            }
            if let Some(rect_value) = entry.get("rect_canvas") {
                let rect = parse_rect_canvas(rect_value, name)?;
                if rect != host.rect {
                    return Err(refuse(
                        "SPEC_RECT_MISMATCH",
                        format!(
                            "part {name} rect_canvas {:?} disagrees with the plain part's declared rect {:?}",
                            (rect.x, rect.y, rect.w, rect.h),
                            (host.rect.x, host.rect.y, host.rect.w, host.rect.h)
                        ),
                    ));
                }
            }
            let texture_page = match entry.get("texture_page") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let index = value.as_i64().ok_or_else(|| {
                        refuse(
                            "SPEC_FIELD_TYPE",
                            format!("part {name} texture_page is not an integer"),
                        )
                    })?;
                    let locator = page_by_index.get(&index).ok_or_else(|| {
                        refuse(
                            "SPEC_UNKNOWN_TEXTURE_PAGE",
                            format!("part {name} assigns texture_page {index}, which the skinning block's texture_pages does not declare"),
                        )
                    })?;
                    if *locator != host.page {
                        return Err(refuse(
                            "SPEC_PAGE_MISMATCH",
                            format!(
                                "part {name} texture_page {index} names page {locator}, but the plain part's source_locator names {}",
                                host.page
                            ),
                        ));
                    }
                    Some(index)
                }
            };
            assignments.insert(name.to_string(), texture_page);
        }
    }

    // Region grouping by assigned page + the collision refusal:
    // two parts on the same page may not overlap on that page.
    let mut groups: std::collections::BTreeMap<String, Vec<&PlainPart>> =
        std::collections::BTreeMap::new();
    for part in &plain {
        groups.entry(part.page.clone()).or_default().push(part);
    }
    for (page, members) in &groups {
        for i in 0..members.len() {
            for j in (i + 1)..members.len() {
                if members[i].rect.overlaps(&members[j].rect) {
                    return Err(refuse(
                        "SPEC_PAGE_REGION_COLLISION",
                        format!(
                            "parts {} and {} are both assigned to page {page} and their regions overlap on that page; the packer cannot honour the assignment without overlap",
                            members[i].name, members[j].name
                        ),
                    ));
                }
            }
        }
    }

    let binding_parts: Vec<SpecPartBinding> = plain
        .iter()
        .map(|part| SpecPartBinding {
            name: part.name.clone(),
            texture_page: assignments.get(&part.name).copied().flatten(),
            page: part.page.clone(),
            region: part.rect,
            pivot: part.pivot,
        })
        .collect();
    let texture_page_groups: Vec<(String, Vec<String>)> = groups
        .iter()
        .map(|(page, members)| {
            let mut names: Vec<String> = members.iter().map(|part| part.name.clone()).collect();
            names.sort();
            (page.clone(), names)
        })
        .collect();

    let manifest = PageManifest {
        format: crate::manifest::PAGE_MANIFEST_FORMAT.to_string(),
        parts: plain
            .iter()
            .map(|part| PagePart {
                name: part.name.clone(),
                page: part.page.clone(),
                page_width_px: canvas_w,
                page_height_px: canvas_h,
                region: part.rect,
                pivot: part.pivot,
            })
            .collect(),
    };
    manifest.validate()?;

    let binding = SpecBinding {
        spec_hash,
        spec_file_sha256: sha256_hex(spec_bytes),
        subject: spec["subject"]["name"].as_str().map(str::to_string),
        skinning_extension,
        parts: binding_parts,
        texture_page_groups,
    };
    Ok((manifest, binding))
}

/// Re-check a region map against a spec binding: the map must
/// carry a `spec_binding` block, it must name this spec's hash,
/// and its recorded per-part page assignment must equal the
/// spec's. Any divergence refuses by name.
pub fn verify_map_spec_binding(map_raw: &Value, binding: &SpecBinding) -> Result<(), AtlasError> {
    let block = map_raw.get("spec_binding").ok_or_else(|| {
        refuse(
            "SPEC_BINDING_MISSING",
            "region map carries no spec_binding block; it is not bound to any spec",
        )
    })?;
    if block["format"].as_str() != Some(SPEC_BINDING_FORMAT) {
        return Err(refuse(
            "SPEC_BINDING_MISMATCH",
            format!(
                "map spec_binding format is {}, not {SPEC_BINDING_FORMAT}",
                block["format"]
            ),
        ));
    }
    let recorded_hash = block["spec_hash"].as_str().unwrap_or("");
    if recorded_hash != binding.spec_hash {
        return Err(refuse(
            "SPEC_BINDING_MISMATCH",
            format!(
                "map is bound to spec_hash {recorded_hash}, but the supplied spec's hash is {}",
                binding.spec_hash
            ),
        ));
    }
    let recorded_parts = block["parts"].as_array().ok_or_else(|| {
        refuse(
            "SPEC_BINDING_MISMATCH",
            "map spec_binding carries no parts array",
        )
    })?;
    if recorded_parts.len() != binding.parts.len() {
        return Err(refuse(
            "SPEC_BINDING_MISMATCH",
            format!(
                "map spec_binding names {} parts, the spec assigns {}",
                recorded_parts.len(),
                binding.parts.len()
            ),
        ));
    }
    for part in &binding.parts {
        let recorded = recorded_parts
            .iter()
            .find(|entry| entry["name"].as_str() == Some(part.name.as_str()))
            .ok_or_else(|| {
                refuse(
                    "SPEC_BINDING_MISMATCH",
                    format!("map spec_binding names no part {}", part.name),
                )
            })?;
        if recorded["page"].as_str() != Some(part.page.as_str())
            || recorded["texture_page"].as_i64() != part.texture_page
        {
            return Err(refuse(
                "SPEC_BINDING_MISMATCH",
                format!(
                    "map spec_binding assigns part {} to page {} (texture_page {}), but the spec assigns page {} (texture_page {})",
                    part.name,
                    recorded["page"],
                    recorded["texture_page"],
                    part.page,
                    part.texture_page
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "none".to_string())
                ),
            ));
        }
    }
    Ok(())
}

struct PlainPart {
    name: String,
    rect: Rect,
    pivot: Point,
    page: String,
}

fn u32_at(values: &[Value], index: usize, what: &str) -> Result<u32, AtlasError> {
    values
        .get(index)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| refuse("SPEC_FIELD_TYPE", format!("{what}[{index}] is not a u32")))
}

/// Parse a plain part's `proportion` rect:
/// `rect (x0, y0, x1, y1) on <W>x<H> canvas` (corner form).
fn parse_proportion(entry: &Value, name: &str) -> Result<Rect, AtlasError> {
    let text = entry["proportion"].as_str().ok_or_else(|| {
        refuse(
            "SPEC_MISSING_FIELD",
            format!("part {name} carries no proportion"),
        )
    })?;
    let inner = text
        .strip_prefix("rect (")
        .and_then(|rest| rest.split(')').next())
        .ok_or_else(|| {
            refuse(
                "SPEC_BAD_REGION",
                format!("part {name} proportion is not a rect: {text}"),
            )
        })?;
    let numbers: Vec<&str> = inner.split(',').map(str::trim).collect();
    if numbers.len() != 4 {
        return Err(refuse(
            "SPEC_BAD_REGION",
            format!("part {name} proportion rect does not carry 4 corners: {text}"),
        ));
    }
    let mut corners = [0u32; 4];
    for (slot, token) in corners.iter_mut().zip(numbers.iter()) {
        *slot = token.parse::<u32>().map_err(|_| {
            refuse(
                "SPEC_BAD_REGION",
                format!("part {name} proportion rect corner {token:?} is not a u32"),
            )
        })?;
    }
    corners_to_rect(corners, name)
}

/// Parse a skinning part's `rect_canvas: [x0, y0, x1, y1]`
/// (corner form, the Pell block of record's shape).
fn parse_rect_canvas(value: &Value, name: &str) -> Result<Rect, AtlasError> {
    let values = value.as_array().ok_or_else(|| {
        refuse(
            "SPEC_FIELD_TYPE",
            format!("part {name} rect_canvas is not an array"),
        )
    })?;
    if values.len() != 4 {
        return Err(refuse(
            "SPEC_BAD_REGION",
            format!("part {name} rect_canvas does not carry 4 corners"),
        ));
    }
    let mut corners = [0u32; 4];
    for (slot, entry) in corners.iter_mut().zip(values.iter()) {
        *slot = entry
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| {
                refuse(
                    "SPEC_FIELD_TYPE",
                    format!("part {name} rect_canvas corner is not a u32"),
                )
            })?;
    }
    corners_to_rect(corners, name)
}

fn corners_to_rect(corners: [u32; 4], name: &str) -> Result<Rect, AtlasError> {
    let [x0, y0, x1, y1] = corners;
    let w = x1.checked_sub(x0).filter(|w| *w > 0).ok_or_else(|| {
        refuse(
            "SPEC_BAD_REGION",
            format!("part {name} rect corners are not a positive rect: {corners:?}"),
        )
    })?;
    let h = y1.checked_sub(y0).filter(|h| *h > 0).ok_or_else(|| {
        refuse(
            "SPEC_BAD_REGION",
            format!("part {name} rect corners are not a positive rect: {corners:?}"),
        )
    })?;
    Ok(Rect { x: x0, y: y0, w, h })
}
