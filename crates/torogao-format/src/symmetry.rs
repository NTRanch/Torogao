//! The versioned symmetry table (`torogao-symmetry-table/1`).
//!
//! Pose flip (DESIGN.md section 4, hand-animation programme
//! Rung H3) is a data operation on joint names plus sign
//! conventions, driven by a table that is versioned with the
//! rig it serves — the same table retargeting uses. This
//! module is that table's reader and validator: a table names
//! the rig identity it serves, the left/right joint pairs, the
//! centre joints, any paired non-joint channel names, and the
//! mirror sign law per property. The table's own identity is
//! the `digest` field: the SHA-256 of the canonical D-JSON
//! form of its `{centre, channel_pairs, pairs}` payload (the
//! ache-replicas registry's drift-gate shape). An edit to the
//! payload that is not a regeneration leaves the digest
//! stale, and parsing names the mismatch.
//!
//! The mirror law for the committed fleet table, verified
//! numerically against matrix conjugation (M·R·M for
//! M = diag(-1, 1, 1), the YZ plane, x the lateral axis):
//! a rotation quaternion `[x, y, z, w]` mirrors to
//! `[x, -y, -z, w]` (up to the quaternion's global sign, the
//! same rotation); a translation mirrors by negating its x
//! component; scale and scalar values are unchanged. The law
//! is carried as data (the `mirror` block's negate-index
//! lists), never hardcoded per rig, so a rig family whose
//! lateral axis differs declares its own table.

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{FormatResult, TorogaoError};
use crate::jsonfmt::to_d_json;
use crate::limits::{SYMMETRY_CENTRE_MAX, SYMMETRY_NAME_BYTES_MAX, SYMMETRY_PAIRS_MAX};

/// The format stamp. This constant is the one match site.
pub const SYMMETRY_TABLE_FORMAT: &str = "torogao-symmetry-table/1";

/// The committed fleet-panel table, embedded for consumers
/// that serve that rig family.
pub const EMBEDDED_FLEET_PANEL_TABLE: &str = include_str!("../data/fleet-panel-symmetry.json");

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

/// Where a joint name sits in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mirror {
    /// The joint is one half of a pair; the payload is the
    /// other half's name.
    Paired(String),
    /// The joint lies on the mirror plane.
    Centre,
}

/// A parsed, validated symmetry table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymmetryTable {
    /// Table format version (the `/1` document's `version`).
    pub version: u64,
    /// The table's own name (for example `fleet-panel`).
    pub table: String,
    /// The rig identity the table serves (lowercase hex
    /// SHA-256 of the hierarchy definition).
    pub rig: String,
    /// Left/right joint pairs, in document order.
    pub pairs: Vec<(String, String)>,
    /// Centre joint names, in document order.
    pub centre: Vec<String>,
    /// Paired non-joint channel names (morph targets and
    /// parameters whose names are themselves lateral), in
    /// document order. Empty for rig families whose morph and
    /// parameter names are symmetric singles.
    pub channel_pairs: Vec<(String, String)>,
    /// Component indices negated when mirroring a translation.
    pub translation_negate: Vec<usize>,
    /// Component indices negated when mirroring a rotation
    /// quaternion `[x, y, z, w]`.
    pub rotation_quat_negate: Vec<usize>,
    /// Component indices negated when mirroring a scale.
    pub scale_negate: Vec<usize>,
    /// The payload digest the document carries (verified at
    /// parse).
    pub digest: String,
}

impl SymmetryTable {
    /// The mirror image of a joint name, per this table:
    /// the pair partner, centre, or `None` when the table
    /// does not know the joint (the caller refuses by name —
    /// an unknown joint is never silently passed through).
    #[must_use]
    pub fn mirror_joint(&self, name: &str) -> Option<Mirror> {
        for (left, right) in &self.pairs {
            if left == name {
                return Some(Mirror::Paired(right.clone()));
            }
            if right == name {
                return Some(Mirror::Paired(left.clone()));
            }
        }
        if self.centre.iter().any(|centre| centre == name) {
            return Some(Mirror::Centre);
        }
        None
    }

    /// The mirror image of a non-joint channel name: the
    /// channel-pair partner when the name is paired, else the
    /// name itself (a symmetric single mirrors to itself, its
    /// scalar value unchanged).
    #[must_use]
    pub fn mirror_channel(&self, name: &str) -> String {
        for (left, right) in &self.channel_pairs {
            if left == name {
                return right.clone();
            }
            if right == name {
                return left.clone();
            }
        }
        name.to_string()
    }

    /// This table's identity: the verified payload digest.
    #[must_use]
    pub fn identity(&self) -> &str {
        &self.digest
    }
}

/// The digest a table's payload must carry: SHA-256 of the
/// canonical D-JSON of `{centre, channel_pairs, pairs}`.
#[must_use]
pub fn symmetry_payload_digest(
    pairs: &[(String, String)],
    centre: &[String],
    channel_pairs: &[(String, String)],
) -> String {
    let pair_values: Vec<Value> = pairs
        .iter()
        .map(|(a, b)| Value::Array(vec![Value::String(a.clone()), Value::String(b.clone())]))
        .collect();
    let channel_values: Vec<Value> = channel_pairs
        .iter()
        .map(|(a, b)| Value::Array(vec![Value::String(a.clone()), Value::String(b.clone())]))
        .collect();
    let mut payload = serde_json::Map::new();
    payload.insert(
        "centre".to_string(),
        Value::Array(centre.iter().map(|c| Value::String(c.clone())).collect()),
    );
    payload.insert("channel_pairs".to_string(), Value::Array(channel_values));
    payload.insert("pairs".to_string(), Value::Array(pair_values));
    sha256_hex(to_d_json(&Value::Object(payload)).as_bytes())
}

fn required_str<'a>(
    root: &'a serde_json::Map<String, Value>,
    field: &str,
) -> FormatResult<&'a str> {
    match root.get(field).and_then(Value::as_str) {
        Some(text) if !text.is_empty() && text.len() <= SYMMETRY_NAME_BYTES_MAX => Ok(text),
        _ => refuse(
            "TG-SYM-FIELD",
            format!(
                "symmetry table field {field:?} is missing, not a string, empty, or over the {SYMMETRY_NAME_BYTES_MAX}-byte bound"
            ),
        ),
    }
}

fn parse_pairs(
    root: &serde_json::Map<String, Value>,
    field: &str,
    seen: &mut Vec<String>,
) -> FormatResult<Vec<(String, String)>> {
    let items = match root.get(field) {
        Some(Value::Array(items)) => items,
        _ => {
            return refuse(
                "TG-SYM-FIELD",
                format!("symmetry table field {field:?} is missing or not an array"),
            );
        }
    };
    if items.len() > SYMMETRY_PAIRS_MAX {
        return refuse(
            "TG-SYM-TOO-MANY",
            format!(
                "symmetry table {field:?} carries {} pairs, over the {SYMMETRY_PAIRS_MAX} bound",
                items.len()
            ),
        );
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let pair = match item {
            Value::Array(pair) if pair.len() == 2 => pair,
            _ => {
                return refuse(
                    "TG-SYM-PAIR-SHAPE",
                    format!("symmetry table {field:?} entry {item} is not a two-name pair"),
                );
            }
        };
        let (Some(a), Some(b)) = (pair[0].as_str(), pair[1].as_str()) else {
            return refuse(
                "TG-SYM-PAIR-SHAPE",
                format!("symmetry table {field:?} entry {item} carries a non-string name"),
            );
        };
        if a.is_empty()
            || b.is_empty()
            || a.len() > SYMMETRY_NAME_BYTES_MAX
            || b.len() > SYMMETRY_NAME_BYTES_MAX
        {
            return refuse(
                "TG-SYM-PAIR-SHAPE",
                format!(
                    "symmetry table {field:?} entry {item} carries an empty or over-bound name"
                ),
            );
        }
        if a == b {
            return refuse(
                "TG-SYM-PAIR-SELF",
                format!("symmetry table {field:?} pairs joint {a:?} with itself"),
            );
        }
        for name in [a, b] {
            if seen.iter().any(|s| s == name) {
                return refuse(
                    "TG-SYM-NAME-REUSED",
                    format!("symmetry table names {name:?} more than once across pairs and centre"),
                );
            }
            seen.push(name.to_string());
        }
        out.push((a.to_string(), b.to_string()));
    }
    Ok(out)
}

fn parse_negate(
    root: &serde_json::Map<String, Value>,
    field: &str,
    width: usize,
) -> FormatResult<Vec<usize>> {
    let mirror = match root.get("mirror").and_then(Value::as_object) {
        Some(mirror) => mirror,
        None => {
            return refuse("TG-SYM-FIELD", "symmetry table carries no mirror block");
        }
    };
    let items = match mirror.get(field) {
        Some(Value::Array(items)) => items,
        _ => {
            return refuse(
                "TG-SYM-FIELD",
                format!("symmetry table mirror field {field:?} is missing or not an array"),
            );
        }
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(index) = item.as_u64() else {
            return refuse(
                "TG-SYM-NEGATE-SHAPE",
                format!("symmetry table mirror {field:?} entry {item} is not a component index"),
            );
        };
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        if index >= width || out.contains(&index) {
            return refuse(
                "TG-SYM-NEGATE-SHAPE",
                format!(
                    "symmetry table mirror {field:?} index {index} is out of range for width {width} or repeated"
                ),
            );
        }
        out.push(index);
    }
    out.sort_unstable();
    Ok(out)
}

/// Parses and validates a symmetry table document. Checks run
/// in document order and stop at the first failure; invalid
/// input is a typed `TG-SYM-*` refusal, never a repair.
pub fn parse_symmetry_table(bytes: &[u8]) -> FormatResult<SymmetryTable> {
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        TorogaoError::new(
            "TG-SYM-NOT-JSON",
            format!("symmetry table is not JSON: {error}"),
        )
    })?;
    let root = match doc.as_object() {
        Some(root) => root,
        None => {
            return refuse(
                "TG-SYM-NOT-OBJECT",
                "the symmetry table root is not an object",
            );
        }
    };
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == SYMMETRY_TABLE_FORMAT => {}
        Some(token) => {
            return refuse(
                "TG-SYM-FORMAT",
                format!("format stamp is {token:?}, not {SYMMETRY_TABLE_FORMAT:?}"),
            );
        }
        None => {
            return refuse(
                "TG-SYM-FORMAT",
                "the format field is missing or not a string",
            );
        }
    }
    let version = match root.get("version").and_then(Value::as_u64) {
        Some(version) if version >= 1 => version,
        _ => {
            return refuse(
                "TG-SYM-VERSION",
                "symmetry table version is missing, not an integer, or below 1",
            );
        }
    };
    let table = required_str(root, "table")?.to_string();
    let rig = required_str(root, "rig")?.to_string();
    if !is_lower_hex(&rig, 64) {
        return refuse(
            "TG-SYM-RIG-IDENTITY",
            "symmetry table rig is not a 64-digit lowercase hex SHA-256",
        );
    }
    let mut seen: Vec<String> = Vec::new();
    let pairs = parse_pairs(root, "pairs", &mut seen)?;
    if pairs.is_empty() {
        return refuse("TG-SYM-EMPTY", "symmetry table carries no joint pairs");
    }
    let centre_items = match root.get("centre") {
        Some(Value::Array(items)) => items,
        _ => {
            return refuse(
                "TG-SYM-FIELD",
                "symmetry table field \"centre\" is missing or not an array",
            );
        }
    };
    if centre_items.len() > SYMMETRY_CENTRE_MAX {
        return refuse(
            "TG-SYM-TOO-MANY",
            format!(
                "symmetry table centre carries {} names, over the {SYMMETRY_CENTRE_MAX} bound",
                centre_items.len()
            ),
        );
    }
    let mut centre = Vec::with_capacity(centre_items.len());
    for item in centre_items {
        let Some(name) = item.as_str() else {
            return refuse(
                "TG-SYM-PAIR-SHAPE",
                format!("symmetry table centre entry {item} is not a string"),
            );
        };
        if name.is_empty() || name.len() > SYMMETRY_NAME_BYTES_MAX || seen.iter().any(|s| s == name)
        {
            return refuse(
                "TG-SYM-NAME-REUSED",
                format!(
                    "symmetry table centre name {name:?} is empty, over-bound, or already named in pairs"
                ),
            );
        }
        seen.push(name.to_string());
        centre.push(name.to_string());
    }
    // Channel pairs live in their own namespace (morph and
    // parameter names), so they are checked against each
    // other, not against the joint names.
    let mut channel_seen: Vec<String> = Vec::new();
    let channel_pairs = match root.get("channel_pairs") {
        Some(_) => parse_pairs(root, "channel_pairs", &mut channel_seen)?,
        None => Vec::new(),
    };
    let translation_negate = parse_negate(root, "translation_negate", 3)?;
    let rotation_quat_negate = parse_negate(root, "rotation_quat_negate", 4)?;
    let scale_negate = parse_negate(root, "scale_negate", 3)?;
    let digest = required_str(root, "digest")?.to_string();
    if !is_lower_hex(&digest, 64) {
        return refuse(
            "TG-SYM-DIGEST",
            "symmetry table digest is not a 64-digit lowercase hex SHA-256",
        );
    }
    let recomputed = symmetry_payload_digest(&pairs, &centre, &channel_pairs);
    if recomputed != digest {
        return refuse(
            "TG-SYM-DIGEST",
            format!(
                "symmetry table payload digest is {digest}, recomputed {recomputed}: the table was edited without regeneration"
            ),
        );
    }
    Ok(SymmetryTable {
        version,
        table,
        rig,
        pairs,
        centre,
        channel_pairs,
        translation_negate,
        rotation_quat_negate,
        scale_negate,
        digest,
    })
}

/// Parses the committed fleet-panel symmetry table.
pub fn embedded_fleet_panel_table() -> FormatResult<SymmetryTable> {
    parse_symmetry_table(EMBEDDED_FLEET_PANEL_TABLE.as_bytes())
}
