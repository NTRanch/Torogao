//! The character record — `torogao-character/1`.
//!
//! One text document per girl; the record is the only thing
//! the phone edits, and every surface (prompt composition,
//! gallery provenance, the rig lane's derivation) reads it.
//! The schema is ARCHITECTURE §3 (torogao-mobile-capability,
//! 2026-11-27): the rig lane authors the schema crate
//! (`torogao-mobile-rig`); this module is the art lane's
//! consumer, written to the §3 field spec — the rig/identity
//! sections are carried verbatim and never interpreted here,
//! so an additive schema change there cannot break the art
//! path. Canonical serialisation is sorted-key JSON (the
//! torogao-format discipline): the same record always hashes
//! to the same SHA-256, which is what makes a record revision
//! hashable, diffable, and sync-checkable.
//!
//! The three records in [`crate::cast`] migrate here verbatim
//! (their `source` citations become identity-lock /
//! prompt-identity provenance). A record created in the app
//! starts `step0_status: unlocked`: it may originate all the
//! 2D art it wants, but it cannot derive a rig until the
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

/// One lock artefact cited by hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockArtefact {
    /// Artefact name or path as cited.
    pub name: String,
    /// SHA-256 of the artefact, lowercase hex.
    pub sha256: String,
}

/// The identity-lock section: gate input for derivation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IdentityLock {
    /// Source references (documents, records) the lock rests on.
    pub source_refs: Vec<String>,
    /// Lock artefacts by hash.
    #[serde(default)]
    pub artefacts: Vec<LockArtefact>,
    /// Whether Step 0 has been locked for this girl.
    pub step0_status: Step0Status,
    /// Who locked it, when known.
    #[serde(default)]
    pub locked_by: Option<String>,
    /// Unix seconds of the lock, when known.
    #[serde(default)]
    pub locked_at: Option<u64>,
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
    pub file_sha256: String,
    /// Route that produced it: "origination" or "edit".
    pub route: String,
    /// Seed it was generated with.
    pub seed: u64,
    /// SHA-256 of the prompt/document that produced it.
    pub prompt_hash: String,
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
    /// Unix seconds of the admission.
    pub at: u64,
    /// Whether the admission has synced to primo's authority
    /// copy. Until it has, the phone shows "admission pending
    /// sync", never plain "admitted" (ARCHITECTURE §7).
    #[serde(default)]
    pub synced: bool,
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
    pub name: String,
    /// Identity lock (gate input).
    pub identity_lock: IdentityLock,
    /// Prompt identity (composition source).
    pub prompt_identity: PromptIdentity,
    /// Parametric body settings by named slider — the rig
    /// lane's section; carried verbatim, never interpreted.
    #[serde(default)]
    pub body_params: BTreeMap<String, Value>,
    /// Face proportions / eye-standard axes — rig lane's
    /// section; carried verbatim.
    #[serde(default)]
    pub face_params: BTreeMap<String, Value>,
    /// Morph-target set by name + weights — rig lane's
    /// section; carried verbatim.
    #[serde(default)]
    pub expressions: BTreeMap<String, Value>,
    /// Current outfit spec reference.
    #[serde(default)]
    pub outfit: BTreeMap<String, Value>,
    /// Rig section (base ref, derivation + GLB hashes, gate
    /// verdicts) — rig lane's section; carried verbatim.
    #[serde(default)]
    pub rig: BTreeMap<String, Value>,
    /// Art candidates + admissions.
    #[serde(default)]
    pub art: ArtSection,
    /// Record revision; every saved change bumps it.
    pub revision: u64,
    /// Unix seconds of the last change.
    pub updated_at: u64,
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
        if self.name.trim().is_empty() || self.name.len() > NAME_BYTES_MAX {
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
            name: name.to_string(),
            identity_lock: IdentityLock {
                source_refs: vec!["created in Torogao Mobile (no lock artefacts yet)".to_string()],
                artefacts: Vec::new(),
                step0_status: Step0Status::Unlocked,
                locked_by: None,
                locked_at: None,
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
            expressions: BTreeMap::new(),
            outfit: BTreeMap::new(),
            rig: BTreeMap::new(),
            art: ArtSection::default(),
            revision: 1,
            updated_at: now_unix,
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
            name: character.name.to_string(),
            identity_lock: IdentityLock {
                source_refs: vec![character.source.to_string()],
                artefacts: Vec::new(),
                step0_status: Step0Status::Locked,
                locked_by: Some("Owner (per the cited record of record)".to_string()),
                locked_at: None,
            },
            prompt_identity: PromptIdentity {
                identity: character.identity.to_string(),
                signature: character.signature.to_string(),
                negative_guards: character.negative_guards.to_string(),
                source: character.source.to_string(),
            },
            body_params: BTreeMap::new(),
            face_params: BTreeMap::new(),
            expressions: BTreeMap::new(),
            outfit: BTreeMap::new(),
            rig: BTreeMap::new(),
            art: ArtSection::default(),
            revision: 1,
            updated_at: now_unix,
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
        assert_eq!(record.identity_lock.step0_status, Step0Status::Locked);
        assert_eq!(record.identity_lock.source_refs, vec![LANA.source]);
        let builtins = builtin_records(0);
        let ids: Vec<&str> = builtins.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["prima", "lana", "sirena"]);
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
        assert_eq!(record.identity_lock.step0_status, Step0Status::Unlocked);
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
