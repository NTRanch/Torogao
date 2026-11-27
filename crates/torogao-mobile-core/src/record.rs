//! The character record — `torogao-character/1`.
//!
//! One text document per girl; the record is the only thing
//! the phone edits, and every surface (prompt composition,
//! gallery provenance, the rig lane's derivation) reads it.
//! The schema of record is the rig lane's authored
//! `SCHEMA-torogao-character-1.md` (torogao-mobile-capability,
//! 2026-11-27): this module is the art lane's consumer,
//! reconciled to that document on the day it landed — the
//! rig/identity sections are carried verbatim and never
//! interpreted here, so an additive schema change there
//! cannot break the art path. One additive extension is this
//! lane's own, announced in ARTGEN-RECORD.md per the schema's
//! additive-only rule: `art.admitted[].synced` (see
//! [`ArtAdmission`]). Canonical serialisation is compact
//! sorted-key JSON (the schema's hash discipline): the same
//! record always hashes to the same SHA-256, which is what
//! makes a record revision hashable, diffable, and
//! sync-checkable.
//!
//! The three records in [`crate::cast`] migrate here verbatim
//! (their `source` citations become identity-lock /
//! prompt-identity provenance). A record created in the app
//! starts with lock `status: unlocked`: it may originate all
//! the 2D art it wants, but it cannot derive a rig until the
//! Owner's Step 0 lock lands in the record (D-1410; the
//! asymmetry is deliberate, ARCHITECTURE §5).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cast::{Character, LANA, PRIMA, SIRENA};
use crate::client::GenError;

/// The schema tag every record carries.
pub const SCHEMA: &str = "torogao-character/1";

/// Longest character id accepted, in bytes.
pub const ID_BYTES_MAX: usize = 40;
/// Longest display name accepted, in bytes.
pub const NAME_BYTES_MAX: usize = 80;
/// Longest identity text accepted, in bytes.
pub const IDENTITY_BYTES_MAX: usize = 4000;
/// Longest signature line accepted, in bytes.
pub const SIGNATURE_BYTES_MAX: usize = 2000;

/// Step 0 identity-lock status, as recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step0Status {
    /// The Owner-approved lock artefacts are hashed into the
    /// record; derivation is permitted (rig lane's gate).
    Locked,
    /// No lock yet: art may originate, rigs may not derive.
    Unlocked,
}

/// One lock artefact cited by hash. The hash is filled
/// primo-side when the artefact lands there; empty means
/// unhashed (and an unhashed ref blocks derivation, per the
/// schema's gate order).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockRef {
    /// Artefact label as cited.
    pub label: String,
    /// SHA-256 of the artefact, lowercase hex; empty until
    /// the artefact is hashed primo-side.
    pub sha256: String,
}

/// The locked Step 0 measurements a derivation is checked
/// against (tolerance 1 cm, per the schema). Each measure is
/// optional; the object itself is optional.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Proportions {
    /// Standing height, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_m: Option<f64>,
    /// Bust circumference, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bust_circ_m: Option<f64>,
    /// Waist circumference, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waist_circ_m: Option<f64>,
    /// Hip circumference, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hip_circ_m: Option<f64>,
}

/// The identity-lock section: gate input for derivation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IdentityLock {
    /// Whether Step 0 has been locked for this girl.
    pub status: Step0Status,
    /// Lock artefacts by hash.
    #[serde(default)]
    pub refs: Vec<LockRef>,
    /// Locked proportions, when the lock recorded them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proportions: Option<Proportions>,
    /// Who held the lock act, when known.
    #[serde(default)]
    pub locked_by: Option<String>,
    /// ISO-8601 time of the lock act, when known.
    #[serde(default)]
    pub locked_at: Option<String>,
    /// The lock's citation: source document, ruling id,
    /// verbatim facts.
    pub source: String,
}

/// The prompt-identity section: replaces the cast table's
/// statics as the prompt composition source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptIdentity {
    /// Positive identity tags (Illustrious tag style).
    pub identity: String,
    /// Signature items / canonical outfit line.
    pub signature: String,
    /// Per-character additions to the shared negative prompt.
    #[serde(default)]
    pub negative_guards: String,
    /// The lock / style sheet this record was taken from.
    pub source: String,
}

/// One art candidate as the record tracks it (the gallery is
/// the artefacts' home; the record carries their hashes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtCandidate {
    /// SHA-256 of the candidate file, lowercase hex.
    pub sha256: String,
    /// Route that produced it, by the schema's route names:
    /// "wai-txt2img" for origination, "edit-local" for edits.
    pub route: String,
    /// Seed it was generated with.
    pub seed: u64,
    /// SHA-256 of the exact prompt document that produced it.
    pub prompt_sha256: String,
    /// Artefact class; candidates are "candidate" by
    /// construction (Rule 9 labelling).
    pub class: String,
}

/// One admitted artefact in the record. Admissions are Owner
/// acts, written with a timestamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtAdmission {
    /// SHA-256 of the admitted file, lowercase hex.
    pub sha256: String,
    /// Who admitted it ("Owner").
    pub admitted_by: String,
    /// ISO-8601 time of the admission.
    pub at: String,
    /// ADDITIVE EXTENSION (art lane, announced in
    /// ARTGEN-RECORD.md the day it landed, per the schema's
    /// additive-only rule): whether the admission has synced
    /// to primo's authority copy. Until it has, the phone
    /// shows "admission pending sync", never plain "admitted"
    /// (ARCHITECTURE §7). Defaults false, so records written
    /// without it parse as unsynced — the honest default.
    #[serde(default)]
    pub synced: bool,
}

/// One expression entry: a morph name (the fleet builder's
/// mechanism table is the authority for names) and its
/// weight, 0..=2 — the rig lane's section, carried verbatim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Expression {
    /// Morph name, e.g. "Fac_Mth_Smile".
    pub name: String,
    /// Weight, 0..=2.
    pub weight: f64,
}

/// The outfit section: a reference to the outfit spec of
/// record (never a second copy of it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct OutfitSection {
    /// The outfit spec of record this character wears.
    #[serde(default)]
    pub spec_ref: String,
}

/// A rig admission act: who admitted the gated GLB and when.
/// Set primo-side at the gate, never typed on the phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigAdmission {
    /// Who admitted the gated GLB.
    pub by: String,
    /// ISO-8601 time of the admission.
    pub at: String,
}

/// The rig section — the rig lane's, carried verbatim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RigSection {
    /// Builder family: "moon-deep-party" | "torogao".
    #[serde(default)]
    pub builder_family: String,
    /// The canonical base the derivation starts from
    /// (builder default when empty).
    #[serde(default)]
    pub base_ref: String,
    /// The frozen base builder spec, imported primo-side.
    /// Absent = cannot derive. Carried as opaque JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derivation_spec: Option<Value>,
    /// Optional structural expectation for A10.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_joint_count: Option<u32>,
    /// The gated GLB of the current admission, when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gated_glb_sha256: Option<String>,
    /// The last derivation's full gate results, or null.
    /// Carried as opaque JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gates: Option<Value>,
    /// The gated GLB's admission act, when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission: Option<RigAdmission>,
}

/// The art section of the record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ArtSection {
    /// Candidate artefacts by hash.
    #[serde(default)]
    pub candidates: Vec<ArtCandidate>,
    /// Admitted artefacts (Owner acts).
    #[serde(default)]
    pub admitted: Vec<ArtAdmission>,
}

/// One character record (`torogao-character/1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterRecord {
    /// Schema tag; must be [`SCHEMA`].
    pub schema: String,
    /// Stable id used in requests, gallery entries, file names.
    pub id: String,
    /// Display name for the shells' pickers.
    pub display_name: String,
    /// Identity lock (gate input).
    pub identity_lock: IdentityLock,
    /// Prompt identity (composition source).
    pub prompt_identity: PromptIdentity,
    /// Parametric body knobs by name — the rig lane's
    /// section; carried verbatim, never interpreted.
    #[serde(default)]
    pub body_params: BTreeMap<String, Value>,
    /// Face knobs by name — rig lane's section; carried
    /// verbatim.
    #[serde(default)]
    pub face_params: BTreeMap<String, Value>,
    /// Expression set: morph names + weights.
    #[serde(default)]
    pub expressions: Vec<Expression>,
    /// Outfit spec reference.
    #[serde(default)]
    pub outfit: OutfitSection,
    /// Rig section — rig lane's; carried verbatim.
    #[serde(default)]
    pub rig: RigSection,
    /// Art candidates + admissions.
    #[serde(default)]
    pub art: ArtSection,
    /// Record revision; every saved change bumps it.
    pub revision: u64,
    /// ISO-8601 time of the last change.
    pub updated_at: String,
}

impl CharacterRecord {
    /// Parse a record from its JSON text. A record whose
    /// schema tag is not `torogao-character/1` is refused.
    pub fn from_json(text: &str) -> Result<Self, GenError> {
        let record: Self = serde_json::from_str(text)
            .map_err(|e| GenError::Local(format!("unreadable character record: {e}")))?;
        if record.schema != SCHEMA {
            return Err(GenError::Local(format!(
                "character record schema is {:?}, not {SCHEMA:?}",
                record.schema
            )));
        }
        record.validate()?;
        Ok(record)
    }

    /// The record as a JSON value in canonical (sorted-key)
    /// form — the bytes the record hash covers.
    pub fn canonical_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Canonical JSON text (sorted keys, compact).
    pub fn canonical_json(&self) -> String {
        serde_json::to_string(&self.canonical_value()).unwrap_or_default()
    }

    /// SHA-256 of the canonical JSON, lowercase hex.
    pub fn record_hash(&self) -> String {
        use sha2::Digest;
        let digest = sha2::Sha256::digest(self.canonical_json().as_bytes());
        let mut out = String::with_capacity(64);
        for b in digest {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }

    /// Check the record's own invariants: id shape, bounded
    /// text fields, a non-empty identity. Returns a
    /// presentable reason for the first violation.
    pub fn validate(&self) -> Result<(), GenError> {
        validate_id(&self.id)?;
        if self.display_name.trim().is_empty() || self.display_name.len() > NAME_BYTES_MAX {
            return Err(GenError::BadRequest(format!(
                "character name must be 1..={NAME_BYTES_MAX} bytes"
            )));
        }
        if self.prompt_identity.identity.trim().is_empty()
            || self.prompt_identity.identity.len() > IDENTITY_BYTES_MAX
        {
            return Err(GenError::BadRequest(format!(
                "identity text must be 1..={IDENTITY_BYTES_MAX} bytes"
            )));
        }
        if self.prompt_identity.signature.len() > SIGNATURE_BYTES_MAX {
            return Err(GenError::BadRequest(format!(
                "signature line exceeds {SIGNATURE_BYTES_MAX} bytes"
            )));
        }
        Ok(())
    }

    /// A blank record for a new character: identity text from
    /// the creator, Step 0 unlocked, revision 1. The record
    /// may originate art immediately; derivation stays gated
    /// on the Owner's lock.
    pub fn blank(
        id: &str,
        name: &str,
        identity: &str,
        signature: &str,
        now_unix: u64,
    ) -> Result<Self, GenError> {
        let record = Self {
            schema: SCHEMA.to_string(),
            id: id.to_string(),
            display_name: name.to_string(),
            identity_lock: IdentityLock {
                status: Step0Status::Unlocked,
                refs: Vec::new(),
                proportions: None,
                locked_by: None,
                locked_at: None,
                source: "created in Torogao Mobile (no lock artefacts yet)".to_string(),
            },
            prompt_identity: PromptIdentity {
                identity: identity.to_string(),
                signature: signature.to_string(),
                negative_guards: String::new(),
                source: "created in Torogao Mobile; no governing lock or style sheet yet"
                    .to_string(),
            },
            body_params: BTreeMap::new(),
            face_params: BTreeMap::new(),
            expressions: Vec::new(),
            outfit: OutfitSection::default(),
            rig: RigSection::default(),
            art: ArtSection::default(),
            revision: 1,
            updated_at: iso8601(now_unix),
        };
        record.validate()?;
        Ok(record)
    }

    /// Migrate one compile-time cast record into a character
    /// record, verbatim: the cast record's identity, signature
    /// and guards become the prompt identity; its cited source
    /// becomes the lock provenance. The cast table holds only
    /// admitted records, so the migration is `locked`.
    pub fn from_cast(character: &Character, now_unix: u64) -> Self {
        Self {
            schema: SCHEMA.to_string(),
            id: character.id.to_string(),
            display_name: character.name.to_string(),
            identity_lock: IdentityLock {
                status: Step0Status::Locked,
                refs: Vec::new(),
                proportions: None,
                locked_by: Some("Owner (per the cited record of record)".to_string()),
                locked_at: None,
                source: character.source.to_string(),
            },
            prompt_identity: PromptIdentity {
                identity: character.identity.to_string(),
                signature: character.signature.to_string(),
                negative_guards: character.negative_guards.to_string(),
                source: character.source.to_string(),
            },
            body_params: BTreeMap::new(),
            face_params: BTreeMap::new(),
            expressions: Vec::new(),
            outfit: OutfitSection::default(),
            rig: RigSection::default(),
            art: ArtSection::default(),
            revision: 1,
            updated_at: iso8601(now_unix),
        }
    }
}

/// The migrated records for the compile-time cast, in picker
/// order. This is the migration source of truth until the
/// rig lane's schema crate lands the same records primo-side.
pub fn builtin_records(now_unix: u64) -> Vec<CharacterRecord> {
    [&PRIMA, &LANA, &SIRENA]
        .iter()
        .map(|c| CharacterRecord::from_cast(c, now_unix))
        .collect()
}

/// Format unix seconds as ISO-8601 UTC
/// (`YYYY-MM-DDTHH:MM:SSZ`) — the schema's timestamp format.
/// No date crate: the civil conversion is Howard Hinnant's
/// days-from-epoch algorithm.
pub fn iso8601(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let (hh, mm, ss) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// Character ids are file names and wire ids: lowercase
/// ASCII letters, digits and hyphens, starting with a letter.
pub fn validate_id(id: &str) -> Result<(), GenError> {
    let bad = |m: &str| GenError::BadRequest(format!("character id {id:?}: {m}"));
    if id.is_empty() || id.len() > ID_BYTES_MAX {
        return Err(bad("must be 1..=40 bytes"));
    }
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return Err(bad("must start with a lowercase letter")),
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(bad("may only carry lowercase letters, digits, hyphens"));
    }
    Ok(())
}

/// The on-device record store: one `<id>.json` per record in
/// a directory the session owns. The phone holds a synced
/// replica; primo holds the authority copy (ARCHITECTURE §3).
#[derive(Debug)]
pub struct RecordStore {
    dir: PathBuf,
}

impl RecordStore {
    /// Open (creating if needed) the store at `dir`.
    pub fn open(dir: &Path) -> Result<Self, GenError> {
        fs::create_dir_all(dir)?;
        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }

    /// The store directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_of(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// All records in the store, sorted by id for a stable
    /// picker order. A corrupt record file is an error, never
    /// a silent skip — a girl must not vanish quietly.
    pub fn list(&self) -> Result<Vec<CharacterRecord>, GenError> {
        let mut records = Vec::new();
        if !self.dir.exists() {
            return Ok(records);
        }
        let mut paths: Vec<PathBuf> = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                paths.push(path);
            }
        }
        paths.sort();
        for path in paths {
            let text = fs::read_to_string(&path)?;
            records.push(CharacterRecord::from_json(&text)?);
        }
        records.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(records)
    }

    /// One record by id, if the store carries it.
    pub fn load(&self, id: &str) -> Result<Option<CharacterRecord>, GenError> {
        let path = self.path_of(id);
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(&path)?;
        Ok(Some(CharacterRecord::from_json(&text)?))
    }

    /// Save a record (pretty JSON for diffability). The
    /// caller owns revision bumps; save writes what it is
    /// given, after validation.
    pub fn save(&self, record: &CharacterRecord) -> Result<(), GenError> {
        record.validate()?;
        let text = serde_json::to_string_pretty(&record.canonical_value())
            .map_err(|e| GenError::Local(format!("cannot encode character record: {e}")))?;
        fs::write(self.path_of(&record.id), text)?;
        Ok(())
    }

    /// Write the migrated cast records for any cast id the
    /// store does not carry yet. Existing records are never
    /// overwritten — a synced or edited replica wins.
    pub fn ensure_builtins(&self, now_unix: u64) -> Result<(), GenError> {
        for record in builtin_records(now_unix) {
            if !self.path_of(&record.id).exists() {
                self.save(&record)?;
            }
        }
        Ok(())
    }

    /// Create and save a blank record. Refuses an id the
    /// store already carries (no silent overwrite, ever).
    pub fn create_blank(
        &self,
        id: &str,
        name: &str,
        identity: &str,
        signature: &str,
        now_unix: u64,
    ) -> Result<CharacterRecord, GenError> {
        validate_id(id)?;
        if self.path_of(id).exists() {
            return Err(GenError::BadRequest(format!(
                "a character record named {id:?} already exists"
            )));
        }
        let record = CharacterRecord::blank(id, name, identity, signature, now_unix)?;
        self.save(&record)?;
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("tmg-record-test-{tag}-{nanos}"))
    }

    #[test]
    fn cast_migration_is_verbatim() {
        let record = CharacterRecord::from_cast(&LANA, 100);
        assert_eq!(record.prompt_identity.identity, LANA.identity);
        assert_eq!(record.prompt_identity.signature, LANA.signature);
        assert_eq!(record.prompt_identity.source, LANA.source);
        assert_eq!(record.identity_lock.status, Step0Status::Locked);
        assert_eq!(record.identity_lock.source, LANA.source);
        assert!(record.identity_lock.refs.is_empty());
        assert_eq!(record.display_name, LANA.name);
        let builtins = builtin_records(0);
        let ids: Vec<&str> = builtins.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["prima", "lana", "sirena"]);
    }

    #[test]
    fn iso8601_formats_known_instants() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(iso8601(1_735_689_600), "2025-01-01T00:00:00Z");
    }

    #[test]
    fn authored_schema_shape_round_trips() {
        // A record in the authored schema's exact shape —
        // including rig-lane sections this lane never
        // interprets — must parse and re-serialise intact.
        let text = r#"{
            "schema": "torogao-character/1",
            "id": "solenne",
            "display_name": "Solenne",
            "revision": 3,
            "updated_at": "2026-11-27T19:04:00Z",
            "identity_lock": {
                "status": "locked",
                "refs": [{"label": "keeper png", "sha256": "abc"}],
                "proportions": {"height_m": 1.68},
                "locked_by": "Owner",
                "locked_at": "2026-11-27T19:00:00Z",
                "source": "intake record"
            },
            "prompt_identity": {
                "identity": "1girl, solo",
                "signature": "nun habit",
                "negative_guards": "",
                "source": "canon sheet"
            },
            "body_params": {"z_scale": 1.0},
            "face_params": {"eye_x": 0.03},
            "expressions": [{"name": "Fac_Mth_Smile", "weight": 1.0}],
            "outfit": {"spec_ref": "NunBlack garment spec of record"},
            "rig": {
                "builder_family": "moon-deep-party",
                "base_ref": "",
                "expected_joint_count": 54,
                "gates": null
            },
            "art": {"candidates": [], "admitted": []}
        }"#;
        let record = CharacterRecord::from_json(text).expect("authored shape parses");
        assert_eq!(record.expressions.len(), 1);
        assert_eq!(record.expressions[0].name, "Fac_Mth_Smile");
        assert_eq!(record.outfit.spec_ref, "NunBlack garment spec of record");
        assert_eq!(record.rig.expected_joint_count, Some(54));
        let height = record
            .identity_lock
            .proportions
            .as_ref()
            .expect("proportions")
            .height_m;
        assert_eq!(height, Some(1.68));
        let again = CharacterRecord::from_json(&record.canonical_json()).expect("round trip");
        assert_eq!(again, record);
    }

    #[test]
    fn canonical_hash_is_stable_and_revision_sensitive() {
        let a = CharacterRecord::from_cast(&PRIMA, 7);
        let b = CharacterRecord::from_cast(&PRIMA, 7);
        assert_eq!(a.record_hash(), b.record_hash());
        assert_eq!(a.record_hash().len(), 64);
        let mut c = a.clone();
        c.revision += 1;
        assert_ne!(a.record_hash(), c.record_hash());
        // Field order in the source text must not matter:
        // canonical form is sorted-key.
        let text = a.canonical_json();
        let parsed = CharacterRecord::from_json(&text).expect("round trip");
        assert_eq!(parsed.record_hash(), a.record_hash());
    }

    #[test]
    fn foreign_schema_is_refused() {
        let mut record = CharacterRecord::from_cast(&PRIMA, 0);
        record.schema = "torogao-character/99".to_string();
        let text = serde_json::to_string(&record).expect("encode");
        assert!(CharacterRecord::from_json(&text).is_err());
    }

    #[test]
    fn blank_records_start_unlocked_and_validate() {
        let record =
            CharacterRecord::blank("mira", "Mira", "1girl, solo, teal hair", "lab coat", 5)
                .expect("blank");
        assert_eq!(record.identity_lock.status, Step0Status::Unlocked);
        assert_eq!(record.updated_at, "1970-01-01T00:00:05Z");
        assert_eq!(record.revision, 1);
        assert!(CharacterRecord::blank("Mira", "Mira", "x", "", 0).is_err());
        assert!(CharacterRecord::blank("mira", "Mira", "  ", "", 0).is_err());
        assert!(CharacterRecord::blank("mira", "", "x", "", 0).is_err());
        assert!(
            CharacterRecord::blank("mira", "Mira", &"x".repeat(IDENTITY_BYTES_MAX + 1), "", 0)
                .is_err()
        );
    }

    #[test]
    fn store_round_trips_and_never_overwrites() {
        let dir = scratch("store");
        let store = RecordStore::open(&dir).expect("open");
        store.ensure_builtins(10).expect("builtins");
        let listed = store.list().expect("list");
        assert_eq!(listed.len(), 3);
        let made = store
            .create_blank("mira", "Mira", "1girl, solo, teal hair", "lab coat", 11)
            .expect("create");
        assert_eq!(store.load("mira").expect("load"), Some(made));
        let err = store
            .create_blank("mira", "Mira II", "1girl", "", 12)
            .expect_err("duplicate id must refuse");
        assert!(matches!(err, GenError::BadRequest(_)), "got {err}");
        // ensure_builtins must not clobber the edited replica.
        let mut edited = store.load("prima").expect("load").expect("prima");
        edited.revision = 9;
        store.save(&edited).expect("save edit");
        store.ensure_builtins(12).expect("builtins again");
        assert_eq!(
            store.load("prima").expect("load").expect("prima").revision,
            9
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn corrupt_record_file_is_an_error_not_a_skip() {
        let dir = scratch("corrupt");
        let store = RecordStore::open(&dir).expect("open");
        fs::write(dir.join("ghost.json"), b"{nope").expect("plant");
        assert!(store.list().is_err());
        fs::remove_dir_all(&dir).ok();
    }
}
