//! The admitted-clips registry (`torogao-admitted-clips/1`)
//! and the playback-side admission gate.
//!
//! Freeze-hash admission is the production-library gate
//! (hand-animation programme; the animate-a-character gate
//! stack): a clip enters a production library only by
//! freeze-hash admission, and non-admitted clips are refused
//! BY NAME at playback. Until this module, admission was
//! lane-record practice only — the fleet's 48 minimum clips
//! were admitted in the fleet build-out record and nothing in
//! any tree could refuse an unlisted clip. This module makes
//! it tree machinery:
//!
//! - the registry artefact of record lives at
//!   `crates/torogao-format/data/admitted-clips.json`, seeded
//!   from the admission record of record (see its `source`
//!   field), each entry binding a clip name to the freeze
//!   SHA-256 that is its admission identity;
//! - the registry carries a `digest` over its entries payload
//!   in canonical D-JSON (the ache-replicas drift-gate shape):
//!   an entry edited without regeneration fails parsing;
//! - admitted sets that exist but bind a different rig are
//!   carried as named `exclusions` with their reason, never
//!   silently folded in and never silently dropped. A
//!   registry binds exactly one rig; the version-2 re-freeze
//!   (2026-12-12) registered the two rigs version 1 could
//!   only exclude — the estate Mixamo rig
//!   (`data/admitted-clips-sau-mixamo.json`, registry
//!   `sau-mixamo`) and the MoonDeep hierarchy
//!   (`data/admitted-clips-moondeep.json`, registry
//!   `moondeep`) — as sibling registries of the same format,
//!   and the fleet registry's exclusions now point at them;
//! - [`admit_for_playback`] is the gate: it validates the
//!   clip, then requires the caller's registry version, a
//!   freeze block, the registry's rig, an entry under the
//!   clip's exact name, and that entry's hash. Every refusal
//!   names the clip and the registry version. The evaluator
//!   surface is `motion_clip_eval::parse_clip2_admitted`,
//!   which runs this gate before any evaluation: a clip not
//!   in the registry does not play.

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{FormatResult, TorogaoError};
use crate::jsonfmt::to_d_json;
use crate::limits::{CLIP_NAME_BYTES_MAX, REGISTRY_ENTRIES_MAX, REGISTRY_EXCLUSIONS_MAX};
use crate::motion_clip::{ClipReport, validate_clip};

/// The format stamp. This constant is the one match site.
pub const ADMITTED_CLIPS_FORMAT: &str = "torogao-admitted-clips/1";

/// The committed registry artefact, embedded for consumers
/// that play admitted clips.
pub const EMBEDDED_ADMITTED_CLIPS: &str = include_str!("../data/admitted-clips.json");

/// The committed SAU Mixamo registry artefact (the
/// version-2 re-freeze's registration of the estate Mixamo
/// rig, `data/admitted-clips-sau-mixamo.json`).
pub const EMBEDDED_ADMITTED_CLIPS_SAU_MIXAMO: &str =
    include_str!("../data/admitted-clips-sau-mixamo.json");

/// The committed MoonDeep registry artefact (the version-2
/// re-freeze's registration of the MoonDeep hierarchy,
/// `data/admitted-clips-moondeep.json`).
pub const EMBEDDED_ADMITTED_CLIPS_MOONDEEP: &str =
    include_str!("../data/admitted-clips-moondeep.json");

fn refuse<T>(code: &str, message: impl Into<String>) -> FormatResult<T> {
    Err(TorogaoError::new(code, message))
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// One admitted clip: its name and its freeze hash (the
/// admission identity).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    /// The clip's document name (for example
    /// `fleet/alma/idle_breath`).
    pub name: String,
    /// The clip's freeze SHA-256, lowercase hex.
    pub sha256: String,
}

/// A named admitted set the registry does NOT carry, with
/// the reason of record. Exclusions are documentation, never
/// admission: an excluded name refuses like any unlisted one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryExclusion {
    /// The excluded set's name pattern, as recorded.
    pub name: String,
    /// Why it is not in this registry.
    pub reason: String,
}

/// A parsed, validated admitted-clips registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipRegistry {
    /// Registry format version (the `/1` document's
    /// `version`). Playback states the version it requires.
    pub version: u64,
    /// The registry's own name (for example `fleet-minimum`).
    pub registry: String,
    /// The rig identity every entry binds.
    pub rig: String,
    /// The admission record the entries were seeded from.
    pub source: String,
    /// Admitted entries, sorted by name (parse enforces the
    /// order, which also makes duplicates impossible).
    pub entries: Vec<RegistryEntry>,
    /// Named exclusions, in document order.
    pub exclusions: Vec<RegistryExclusion>,
    /// The entries digest the document carries (verified at
    /// parse).
    pub digest: String,
}

impl ClipRegistry {
    /// The admitted entry under an exact clip name, if any.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<&RegistryEntry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    /// Entry count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when the registry carries no entries (parse never
    /// produces one — the field exists for completeness).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The digest a registry's entries must carry: SHA-256 of
/// the canonical D-JSON of the entries array.
#[must_use]
pub fn registry_entries_digest(entries: &[RegistryEntry]) -> String {
    let values: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let mut object = serde_json::Map::new();
            object.insert("name".to_string(), Value::String(entry.name.clone()));
            object.insert("sha256".to_string(), Value::String(entry.sha256.clone()));
            Value::Object(object)
        })
        .collect();
    sha256_hex(to_d_json(&Value::Array(values)).as_bytes())
}

fn required_str<'a>(
    root: &'a serde_json::Map<String, Value>,
    field: &str,
    max_bytes: usize,
) -> FormatResult<&'a str> {
    match root.get(field).and_then(Value::as_str) {
        Some(text) if !text.is_empty() && text.len() <= max_bytes => Ok(text),
        _ => refuse(
            "TG-REGISTRY-FIELD",
            format!(
                "registry field {field:?} is missing, not a string, empty, or over the {max_bytes}-byte bound"
            ),
        ),
    }
}

/// Parses and validates an admitted-clips registry document.
/// Checks run in document order and stop at the first
/// failure; invalid input is a typed `TG-REGISTRY-*`
/// refusal, never a repair.
pub fn parse_registry(bytes: &[u8]) -> FormatResult<ClipRegistry> {
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        TorogaoError::new(
            "TG-REGISTRY-NOT-JSON",
            format!("registry is not JSON: {error}"),
        )
    })?;
    let root = match doc.as_object() {
        Some(root) => root,
        None => {
            return refuse(
                "TG-REGISTRY-NOT-OBJECT",
                "the registry root is not an object",
            );
        }
    };
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == ADMITTED_CLIPS_FORMAT => {}
        Some(token) => {
            return refuse(
                "TG-REGISTRY-FORMAT",
                format!("format stamp is {token:?}, not {ADMITTED_CLIPS_FORMAT:?}"),
            );
        }
        None => {
            return refuse(
                "TG-REGISTRY-FORMAT",
                "the format field is missing or not a string",
            );
        }
    }
    let version = match root.get("version").and_then(Value::as_u64) {
        Some(version) if version >= 1 => version,
        _ => {
            return refuse(
                "TG-REGISTRY-VERSION",
                "registry version is missing, not an integer, or below 1",
            );
        }
    };
    let registry = required_str(root, "registry", CLIP_NAME_BYTES_MAX)?.to_string();
    let rig = required_str(root, "rig", 64)?.to_string();
    if !is_lower_hex(&rig, 64) {
        return refuse(
            "TG-REGISTRY-RIG-IDENTITY",
            "registry rig is not a 64-digit lowercase hex SHA-256",
        );
    }
    let source = required_str(root, "source", 4096)?.to_string();
    let clips = match root.get("clips") {
        Some(Value::Array(items)) => items,
        _ => {
            return refuse(
                "TG-REGISTRY-FIELD",
                "registry field \"clips\" is missing or not an array",
            );
        }
    };
    if clips.is_empty() || clips.len() > REGISTRY_ENTRIES_MAX {
        return refuse(
            "TG-REGISTRY-ENTRIES",
            format!(
                "registry carries {} entries, outside 1..={REGISTRY_ENTRIES_MAX}",
                clips.len()
            ),
        );
    }
    let mut entries: Vec<RegistryEntry> = Vec::with_capacity(clips.len());
    for item in clips {
        let Some(object) = item.as_object() else {
            return refuse(
                "TG-REGISTRY-ENTRY-SHAPE",
                format!("registry entry {item} is not an object"),
            );
        };
        let name = match object.get("name").and_then(Value::as_str) {
            Some(name) if !name.is_empty() && name.len() <= CLIP_NAME_BYTES_MAX => name,
            _ => {
                return refuse(
                    "TG-REGISTRY-ENTRY-SHAPE",
                    format!("registry entry {item} carries no usable name"),
                );
            }
        };
        let sha256 = match object.get("sha256").and_then(Value::as_str) {
            Some(sha) if is_lower_hex(sha, 64) => sha,
            _ => {
                return refuse(
                    "TG-REGISTRY-ENTRY-SHAPE",
                    format!(
                        "registry entry for clip {name:?} carries no 64-digit lowercase hex sha256"
                    ),
                );
            }
        };
        if let Some(previous) = entries.last() {
            if previous.name.as_str() >= name {
                return refuse(
                    "TG-REGISTRY-ENTRY-ORDER",
                    format!(
                        "registry entries are not strictly sorted by name at {name:?} (duplicates and disorder both refuse)"
                    ),
                );
            }
        }
        entries.push(RegistryEntry {
            name: name.to_string(),
            sha256: sha256.to_string(),
        });
    }
    let digest = required_str(root, "digest", 64)?.to_string();
    if !is_lower_hex(&digest, 64) {
        return refuse(
            "TG-REGISTRY-DIGEST",
            "registry digest is not a 64-digit lowercase hex SHA-256",
        );
    }
    let recomputed = registry_entries_digest(&entries);
    if recomputed != digest {
        return refuse(
            "TG-REGISTRY-DIGEST",
            format!(
                "registry entries digest is {digest}, recomputed {recomputed}: an entry was edited without regeneration"
            ),
        );
    }
    let mut exclusions = Vec::new();
    if let Some(items) = root.get("exclusions") {
        let Some(items) = items.as_array() else {
            return refuse(
                "TG-REGISTRY-FIELD",
                "registry field \"exclusions\" is not an array",
            );
        };
        if items.len() > REGISTRY_EXCLUSIONS_MAX {
            return refuse(
                "TG-REGISTRY-EXCLUSIONS",
                format!(
                    "registry carries {} exclusions, over the {REGISTRY_EXCLUSIONS_MAX} bound",
                    items.len()
                ),
            );
        }
        for item in items {
            let Some(object) = item.as_object() else {
                return refuse(
                    "TG-REGISTRY-ENTRY-SHAPE",
                    format!("registry exclusion {item} is not an object"),
                );
            };
            let name = object.get("name").and_then(Value::as_str).unwrap_or("");
            let reason = object.get("reason").and_then(Value::as_str).unwrap_or("");
            if name.is_empty() || reason.is_empty() {
                return refuse(
                    "TG-REGISTRY-ENTRY-SHAPE",
                    format!("registry exclusion {item} must name the set and its reason"),
                );
            }
            exclusions.push(RegistryExclusion {
                name: name.to_string(),
                reason: reason.to_string(),
            });
        }
    }
    Ok(ClipRegistry {
        version,
        registry,
        rig,
        source,
        entries,
        exclusions,
        digest,
    })
}

/// Parses the committed admitted-clips registry.
pub fn embedded_registry() -> FormatResult<ClipRegistry> {
    parse_registry(EMBEDDED_ADMITTED_CLIPS.as_bytes())
}

/// Parses the committed SAU Mixamo registry (the estate
/// Mixamo rig's admitted clips).
pub fn sau_mixamo_registry() -> FormatResult<ClipRegistry> {
    parse_registry(EMBEDDED_ADMITTED_CLIPS_SAU_MIXAMO.as_bytes())
}

/// Parses the committed MoonDeep registry (the MoonDeep
/// hierarchy's admitted clips).
pub fn moondeep_registry() -> FormatResult<ClipRegistry> {
    parse_registry(EMBEDDED_ADMITTED_CLIPS_MOONDEEP.as_bytes())
}

/// The playback gate. Validates the clip document, then
/// admits it only when every registry condition holds:
///
/// 1. the registry's version equals `required_version`;
/// 2. the clip is frozen (an unfrozen working document has
///    no admission identity);
/// 3. the clip's rig is the registry's rig;
/// 4. an entry exists under the clip's exact name;
/// 5. the entry's hash equals the clip's freeze hash.
///
/// Every refusal names the clip and the registry version —
/// a clip not in the registry does not play, and the refusal
/// says which clip and under which registry version.
pub fn admit_for_playback(
    clip_bytes: &[u8],
    registry: &ClipRegistry,
    required_version: u64,
) -> FormatResult<ClipReport> {
    let report = validate_clip(clip_bytes).map_err(|error| {
        TorogaoError::new(error.code().to_string(), error.message().to_string())
    })?;
    if registry.version != required_version {
        return refuse(
            "TG-REGISTRY-VERSION-MISMATCH",
            format!(
                "clip {:?} refused: registry {:?} is version {}, playback requires registry version {}",
                report.name, registry.registry, registry.version, required_version
            ),
        );
    }
    let Some(freeze_sha256) = &report.freeze_sha256 else {
        return refuse(
            "TG-REGISTRY-NOT-FROZEN",
            format!(
                "clip {:?} refused by registry {:?} version {}: the clip is not frozen, so it has no admission identity",
                report.name, registry.registry, registry.version
            ),
        );
    };
    if report.rig != registry.rig {
        return refuse(
            "TG-REGISTRY-RIG-MISMATCH",
            format!(
                "clip {:?} refused by registry {:?} version {}: clip rig {} is not the registry rig {}",
                report.name, registry.registry, registry.version, report.rig, registry.rig
            ),
        );
    }
    let Some(entry) = registry.lookup(&report.name) else {
        return refuse(
            "TG-REGISTRY-NOT-ADMITTED",
            format!(
                "clip {:?} is not admitted in registry {:?} version {}: no entry under that name; playback refused",
                report.name, registry.registry, registry.version
            ),
        );
    };
    if entry.sha256 != *freeze_sha256 {
        return refuse(
            "TG-REGISTRY-HASH-MISMATCH",
            format!(
                "clip {:?} refused by registry {:?} version {}: freeze hash {freeze_sha256} does not match the admitted hash {}",
                report.name, registry.registry, registry.version, entry.sha256
            ),
        );
    }
    Ok(report)
}
