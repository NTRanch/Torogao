//! Ache toy-replica registry (`ache-replicas/1`).
//!
//! The registry of record for the digital replicas of the
//! devices in ache's inventory, built for use with the cast's
//! finished avatars (fleet build 2026-11-30; see the fleet
//! record in the source tree). It is keyed on the ache toy
//! name, exactly as ache's `TOYS.md`/README spell it, and each
//! entry binds one replica to ache's reported-function
//! contract: the channels ache can drive (its unified action
//! vocabulary, with ache's ranges), the features refused a
//! channel by name, and the replica's provenance — the
//! per-toy spec hash and the GLB hash.
//!
//! The committed artefact lives at
//! `crates/torogao-format/data/ache-replicas/1.json`. The
//! per-toy specs in the source tree of record are the truth;
//! this artefact is generated from them, and the generation
//! is pinned by the `digest` field: the SHA-256 of the
//! entries payload in this crate's canonical D-JSON byte
//! form ([`crate::jsonfmt`]). Any edit to an entry that is
//! not a regeneration leaves the digest stale, and
//! [`validate_registry`] names the mismatch — that check is
//! the drift gate.
//!
//! GLB policy: the binaries are not carried in this
//! repository (this crate carries text artefacts). Each
//! entry pins its GLB by SHA-256 and names its path in the
//! source tree; the hash is the reference, so any byte
//! change is a different replica.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The format token of the committed registry document.
pub const REPLICAS_FORMAT: &str = "ache-replicas/1";

/// The registry name the document must carry.
pub const REPLICAS_REGISTRY_NAME: &str = "ache-replicas";

/// The registry version the document must carry.
pub const REPLICAS_VERSION: &str = "1";

/// One driven channel of a replica: an ache action, the
/// replica channel it maps to, and ache's range for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplicaChannel {
    /// The ache action name (ache's unified vocabulary).
    pub ache_action: String,
    /// The replica's channel for that action.
    pub replica_channel: String,
    /// Ache's inclusive range for the action, `[min, max]`.
    pub range: [u32; 2],
}

/// The replica's GLB, referenced by hash (see module docs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplicaGlb {
    /// Path in the source tree of record.
    pub file: String,
    /// SHA-256 of the GLB bytes.
    pub sha256: String,
}

/// One registry entry: one replica of one ache toy (or of
/// one published size variant of it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplicaEntry {
    /// Ache toy name — the registry key.
    pub toy: String,
    /// Source-tree slug (the per-toy directory name).
    pub slug: String,
    /// Published size variant, when the toy ships sizes.
    pub variant: Option<String>,
    /// Shape class letter from the fleet record
    /// (T/O/R/S/V).
    pub class: String,
    /// The channels ache can drive on this replica.
    pub channels: Vec<ReplicaChannel>,
    /// Features ache refuses by name; they carry no channel.
    pub refused_features: Vec<String>,
    /// SHA-256 of the per-toy `spec.json` of record.
    pub spec_sha256: String,
    /// The replica GLB, by hash.
    pub glb: ReplicaGlb,
    /// The fleet gate verdict for this replica.
    pub gate_status: String,
    /// Worst gated dimension error, metres.
    pub max_dimension_error_m: f64,
    /// The cast rig pin the replica's desk checks ran
    /// against.
    pub lana_pin_verified_against: String,
    /// The ache commit the channel contract was read from.
    pub ache_commit: String,
    /// A recorded note carried verbatim from the per-toy
    /// spec (e.g. a flagged source discrepancy). Never
    /// silently resolved here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The `ache-replicas/1` registry document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplicaRegistry {
    /// Registry name (`ache-replicas`).
    pub registry: String,
    /// Registry version (`1`).
    pub version: String,
    /// Format token (`ache-replicas/1`).
    pub format: String,
    /// Landing status of record.
    pub status: String,
    /// The keying rule, as recorded.
    pub keying: String,
    /// The GLB reference policy, as recorded.
    pub glb_policy: String,
    /// What the digest covers, as recorded.
    pub digest_of: String,
    /// SHA-256 of the entries payload in canonical D-JSON
    /// byte form — the drift gate's pin.
    pub digest: String,
    /// The entries, in source-tree slug order.
    pub entries: Vec<ReplicaEntry>,
}

/// A registry parse failure, named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaError(pub String);

impl std::fmt::Display for ReplicaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ache-replicas: {}", self.0)
    }
}

impl std::error::Error for ReplicaError {}

/// The result of a registry operation.
pub type ReplicaResult<T> = Result<T, ReplicaError>;

/// Parse an `ache-replicas/1` registry document. Unknown
/// fields are refused, so an edit cannot smuggle content
/// past the digest.
pub fn parse_registry(text: &str) -> ReplicaResult<ReplicaRegistry> {
    serde_json::from_str(text)
        .map_err(|err| ReplicaError(format!("registry does not parse: {err}")))
}

/// The drift-gate digest: SHA-256 of the entries payload
/// serialized in this crate's canonical D-JSON byte form.
pub fn entries_digest(entries: &[ReplicaEntry]) -> String {
    let value = serde_json::to_value(entries).expect("typed entries always serialize");
    let canonical = crate::jsonfmt::to_d_json(&value);
    let digest = Sha256::digest(canonical.as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// What a valid registry enumerates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrySummary {
    /// Total entries (one per replica).
    pub entries: usize,
    /// Distinct ache toy names across the entries.
    pub distinct_toys: usize,
    /// Total driven channels across the entries.
    pub total_channels: usize,
}

fn is_lower_hex_64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Validate a parsed registry against the format contract
/// and its own digest. Every failure is named; validation
/// collects all of them rather than stopping at the first.
pub fn validate_registry(registry: &ReplicaRegistry) -> Result<RegistrySummary, Vec<String>> {
    let mut failures: Vec<String> = Vec::new();

    if registry.registry != REPLICAS_REGISTRY_NAME {
        failures.push(format!(
            "registry name {:?} is not {REPLICAS_REGISTRY_NAME:?}",
            registry.registry
        ));
    }
    if registry.version != REPLICAS_VERSION {
        failures.push(format!(
            "registry version {:?} is not {REPLICAS_VERSION:?}",
            registry.version
        ));
    }
    if registry.format != REPLICAS_FORMAT {
        failures.push(format!(
            "format token {:?} is not {REPLICAS_FORMAT:?}",
            registry.format
        ));
    }

    // The drift gate: the stored digest must equal the
    // digest recomputed from the entries as parsed. An
    // entry edited without regeneration fails here, by
    // name, with both digests stated so a deliberate
    // regeneration can re-stamp from this output.
    let computed = entries_digest(&registry.entries);
    if !is_lower_hex_64(&registry.digest) {
        failures.push(format!(
            "stored digest {:?} is not a lowercase SHA-256 hex digest",
            registry.digest
        ));
    } else if computed != registry.digest {
        failures.push(format!(
            "digest mismatch: stored {} but the entries compute to {computed} \
             (an entry was edited without regenerating the registry)",
            registry.digest
        ));
    }

    if registry.entries.is_empty() {
        failures.push("registry carries no entries".to_string());
    }

    let mut slugs: Vec<&str> = Vec::new();
    let mut keys: Vec<(&str, Option<&str>)> = Vec::new();
    let mut toys: Vec<&str> = Vec::new();
    let mut total_channels = 0usize;

    for entry in &registry.entries {
        let label = match &entry.variant {
            Some(variant) => format!("{} ({variant})", entry.toy),
            None => entry.toy.clone(),
        };

        if entry.gate_status != "PASS" {
            failures.push(format!(
                "{label}: gate_status {:?} is not \"PASS\"",
                entry.gate_status
            ));
        }
        if !is_lower_hex_64(&entry.spec_sha256) {
            failures.push(format!(
                "{label}: spec_sha256 {:?} is not a lowercase SHA-256 hex digest",
                entry.spec_sha256
            ));
        }
        if !is_lower_hex_64(&entry.glb.sha256) {
            failures.push(format!(
                "{label}: glb.sha256 {:?} is not a lowercase SHA-256 hex digest",
                entry.glb.sha256
            ));
        }
        if !is_lower_hex_64(&entry.lana_pin_verified_against) {
            failures.push(format!(
                "{label}: lana_pin_verified_against {:?} is not a lowercase SHA-256 hex digest",
                entry.lana_pin_verified_against
            ));
        }
        let expected_glb = format!("toys/{}/{}.glb", entry.slug, entry.slug);
        if entry.glb.file != expected_glb {
            failures.push(format!(
                "{label}: glb.file {:?} is not the source-tree path {expected_glb:?}",
                entry.glb.file
            ));
        }
        if entry.channels.is_empty() {
            failures.push(format!("{label}: carries no channels"));
        }
        for channel in &entry.channels {
            total_channels += 1;
            if channel.range[0] >= channel.range[1] {
                failures.push(format!(
                    "{label}: channel {:?} range {:?} is empty or inverted",
                    channel.ache_action, channel.range
                ));
            }
        }
        if entry.max_dimension_error_m < 0.0 || !entry.max_dimension_error_m.is_finite() {
            failures.push(format!(
                "{label}: max_dimension_error_m {:?} is not a finite non-negative value",
                entry.max_dimension_error_m
            ));
        }

        if slugs.contains(&entry.slug.as_str()) {
            failures.push(format!("duplicate slug {:?}", entry.slug));
        }
        slugs.push(entry.slug.as_str());
        let key = (entry.toy.as_str(), entry.variant.as_deref());
        if keys.contains(&key) {
            failures.push(format!("duplicate (toy, variant) key for {label}"));
        }
        keys.push(key);
        if !toys.contains(&entry.toy.as_str()) {
            toys.push(entry.toy.as_str());
        }
    }

    if failures.is_empty() {
        Ok(RegistrySummary {
            entries: registry.entries.len(),
            distinct_toys: toys.len(),
            total_channels,
        })
    } else {
        Err(failures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(toy: &str, slug: &str, variant: Option<&str>) -> ReplicaEntry {
        ReplicaEntry {
            toy: toy.to_string(),
            slug: slug.to_string(),
            variant: variant.map(str::to_string),
            class: "V".to_string(),
            channels: vec![ReplicaChannel {
                ache_action: "Vibrate".to_string(),
                replica_channel: "vibe".to_string(),
                range: [0, 20],
            }],
            refused_features: Vec::new(),
            spec_sha256: "a".repeat(64),
            glb: ReplicaGlb {
                file: format!("toys/{slug}/{slug}.glb"),
                sha256: "b".repeat(64),
            },
            gate_status: "PASS".to_string(),
            max_dimension_error_m: 0.0,
            lana_pin_verified_against: "c".repeat(64),
            ache_commit: "c1e5a1f27627b593604d0f193ae40aba0df4cbe7".to_string(),
            note: None,
        }
    }

    fn registry_text(entries: &[ReplicaEntry]) -> String {
        let doc = serde_json::json!({
            "registry": REPLICAS_REGISTRY_NAME,
            "version": REPLICAS_VERSION,
            "format": REPLICAS_FORMAT,
            "status": "test fixture",
            "keying": "ache toy name",
            "glb_policy": "by hash",
            "digest_of": "entries",
            "digest": entries_digest(entries),
            "entries": serde_json::to_value(entries).expect("entries serialize"),
        });
        serde_json::to_string(&doc).expect("document serializes")
    }

    #[test]
    fn valid_registry_passes() {
        let entries = vec![entry("Ambi", "ambi", None), entry("Nora", "nora", None)];
        let registry = parse_registry(&registry_text(&entries)).expect("fixture parses");
        let summary = validate_registry(&registry).expect("valid registry must pass");
        assert_eq!(summary.entries, 2);
        assert_eq!(summary.distinct_toys, 2);
        assert_eq!(summary.total_channels, 2);
    }

    #[test]
    fn size_variants_count_as_one_toy() {
        let entries = vec![
            entry("Hush 2", "hush-2-1in", Some("1 in (XS)")),
            entry("Hush 2", "hush-2-1.5in", Some("1.5 in (S)")),
        ];
        let registry = parse_registry(&registry_text(&entries)).expect("fixture parses");
        let summary = validate_registry(&registry).expect("variants must pass");
        assert_eq!(summary.entries, 2);
        assert_eq!(summary.distinct_toys, 1);
    }

    #[test]
    fn edited_entry_trips_the_digest_gate() {
        // The planted control: an entry edited after the
        // digest was stamped must fail, naming the digest.
        let mut entries = vec![entry("Ambi", "ambi", None)];
        let text = registry_text(&entries);
        entries[0].channels[0].range = [0, 21];
        let mut registry = parse_registry(&text).expect("fixture parses");
        registry.entries = entries;
        let failures = validate_registry(&registry).expect_err("edited entry must fail");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("digest mismatch")),
            "failure names the digest gate: {failures:?}"
        );
    }

    #[test]
    fn failed_gate_status_fails_by_name() {
        let mut entries = vec![entry("Ambi", "ambi", None)];
        entries[0].gate_status = "FAIL".to_string();
        // Re-stamp so only the gate-status check can fire.
        let registry = parse_registry(&registry_text(&entries)).expect("fixture parses");
        let failures = validate_registry(&registry).expect_err("FAIL status must fail");
        assert!(
            failures.iter().any(|failure| failure.contains("Ambi")),
            "failure names the toy: {failures:?}"
        );
    }

    #[test]
    fn duplicate_slug_fails_by_name() {
        let entries = vec![entry("Ambi", "ambi", None), entry("Ambi 2", "ambi", None)];
        let registry = parse_registry(&registry_text(&entries)).expect("fixture parses");
        let failures = validate_registry(&registry).expect_err("duplicate slug must fail");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("duplicate slug")),
            "failure names the duplication: {failures:?}"
        );
    }

    #[test]
    fn unknown_field_is_refused() {
        let entries = vec![entry("Ambi", "ambi", None)];
        let mut doc: serde_json::Value =
            serde_json::from_str(&registry_text(&entries)).expect("fixture parses");
        doc["entries"][0]["smuggled"] = serde_json::json!(true);
        let err = parse_registry(&doc.to_string()).expect_err("unknown field must refuse");
        assert!(
            err.0.contains("smuggled") || err.0.contains("unknown field"),
            "refusal names the field: {err}"
        );
    }

    #[test]
    fn committed_registry_data_parses_and_validates() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/ache-replicas/1.json");
        let text = std::fs::read_to_string(path).expect("committed registry data exists");
        let registry = parse_registry(&text).expect("committed registry parses");
        assert_eq!(registry.format, REPLICAS_FORMAT);
        let summary = validate_registry(&registry).expect("committed registry validates");
        assert_eq!(summary.entries, 40);
        assert_eq!(summary.distinct_toys, 37);
    }
}
