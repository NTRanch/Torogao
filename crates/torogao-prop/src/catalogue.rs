//! The interim prop catalogue (G-P0 DESIGN section 6.3):
//! `catalogue/props.json` in the torogao-prop home, holding
//! `(freeze, provenance, label)` entries in boudoir's
//! enrolment shape. It is a staging form of the registry, not
//! a second registry: when a boudoir-side act admits the
//! `prop` family, its entries migrate by `template_enrol`
//! calls with zero reshaping.
//!
//! Census is the catalogue's gate: every entry's record file
//! is re-read, re-validated, and re-frozen; a mismatch is
//! `PRP-FREEZE`, a duplicate id is `PRP-DUPLICATE`, and an
//! entry without manifest-grade provenance is
//! `PRP-PROVENANCE`. Enrolment writes through a temp file and
//! censuses before committing, with rollback on failure —
//! boudoir's enrolment discipline, mirrored.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::canon::{canonical_string, freeze_hex, parse_document};
use crate::refusal::{R, Refusal};
use crate::validate::{as_arr, as_obj, field_strict, req, req_str, validate_record};

/// The interim catalogue's format id.
pub const CATALOGUE_FORMAT: &str = "prop-catalogue/1";

const LABELS: [&str; 3] = ["sfw", "nsfw", "nsfw-pure"];
const ENTRIES_MAX: usize = 1024;

/// Manifest-grade provenance for one catalogue entry, in
/// boudoir's governed shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Provenance {
    /// The workflow that produced the enrolled document.
    pub source_workflow: String,
    /// The record (document of record) for the enrolment.
    pub record: String,
    /// The enrolment date (ISO calendar date).
    pub date: String,
}

impl Provenance {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "source_workflow": self.source_workflow,
            "record": self.record,
            "date": self.date,
        })
    }
}

/// A loaded interim catalogue.
#[derive(Debug, Clone)]
pub struct Catalogue {
    /// Path of the catalogue file.
    pub path: PathBuf,
    /// The catalogue document.
    pub doc: Value,
}

/// Loads a catalogue file. A missing or malformed catalogue
/// is `PRP-CATALOGUE`.
pub fn load(path: &Path) -> R<Catalogue> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        Refusal::new(
            "PRP-CATALOGUE",
            format!("catalogue {}: cannot read: {e}", path.display()),
        )
    })?;
    let doc = parse_document(&text)?;
    check_catalogue_shape(&doc)?;
    Ok(Catalogue {
        path: path.to_path_buf(),
        doc,
    })
}

/// An empty catalogue document.
pub fn empty_document() -> Value {
    serde_json::json!({"format": CATALOGUE_FORMAT, "entries": []})
}

fn check_catalogue_shape(doc: &Value) -> R<()> {
    let map = as_obj(doc, "catalogue")?;
    field_strict(map, &["format", "entries"], "catalogue")?;
    match map.get("format").and_then(Value::as_str) {
        Some(CATALOGUE_FORMAT) => {}
        other => {
            return Err(Refusal::new(
                "PRP-CATALOGUE",
                format!("catalogue: format must be {CATALOGUE_FORMAT}, got {other:?}"),
            ));
        }
    }
    let entries = as_arr(req(map, "entries", "catalogue")?, "catalogue.entries")?;
    if entries.len() > ENTRIES_MAX {
        return Err(Refusal::new(
            "PRP-CATALOGUE",
            format!(
                "catalogue: {} entries, over the {ENTRIES_MAX} bound",
                entries.len()
            ),
        ));
    }
    for (i, entry) in entries.iter().enumerate() {
        let ectx = format!("catalogue.entries[{i}]");
        let entry = as_obj(entry, &ectx)?;
        field_strict(
            entry,
            &["id", "freeze", "label", "path", "provenance"],
            &ectx,
        )?;
        req_str(entry, "id", &ectx)?;
        req_str(entry, "freeze", &ectx)?;
        req_str(entry, "path", &ectx)?;
    }
    Ok(())
}

impl Catalogue {
    /// Finds one entry by record id.
    pub fn find(&self, id: &str) -> Option<&Value> {
        self.doc
            .get("entries")
            .and_then(Value::as_array)?
            .iter()
            .find(|e| e.get("id").and_then(Value::as_str) == Some(id))
    }

    /// Resolves an entry's record-file path (entry paths are
    /// relative to the catalogue file's directory).
    pub fn record_path(&self, entry: &Value) -> PathBuf {
        let raw = entry.get("path").and_then(Value::as_str).unwrap_or("");
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        parent.join(raw)
    }

    /// Reads and parses an entry's record document.
    pub fn read_record(&self, entry: &Value) -> R<Value> {
        let path = self.record_path(entry);
        let text = std::fs::read_to_string(&path).map_err(|e| {
            Refusal::new(
                "PRP-CATALOGUE",
                format!("entry record {}: cannot read: {e}", path.display()),
            )
        })?;
        parse_document(&text)
    }

    /// The census gate over the whole catalogue. Returns the
    /// entry count on success.
    pub fn census(&self) -> R<usize> {
        let entries = self
            .doc
            .get("entries")
            .and_then(Value::as_array)
            .expect("shape-checked catalogue has entries");
        let mut seen: Vec<&str> = Vec::new();
        for entry in entries {
            let entry_map = as_obj(entry, "catalogue entry")?;
            let id = req_str(entry_map, "id", "catalogue entry")?;
            if seen.contains(&id) {
                return Err(Refusal::new(
                    "PRP-DUPLICATE",
                    format!("catalogue: duplicate entry id `{id}`"),
                ));
            }
            seen.push(id);
            check_entry_provenance(entry_map, id)?;
            let label = req_str(entry_map, "label", "catalogue entry")?;
            if !LABELS.contains(&label) {
                return Err(Refusal::new(
                    "PRP-PROVENANCE",
                    format!("catalogue: entry `{id}` has unknown label `{label}`"),
                ));
            }
            let record = self.read_record(entry)?;
            validate_record(&record)?;
            let actual = freeze_hex(&record);
            let stated = req_str(entry_map, "freeze", "catalogue entry")?;
            if actual != stated {
                return Err(Refusal::new(
                    "PRP-FREEZE",
                    format!(
                        "catalogue: entry `{id}` states freeze {stated} but its \
                         record re-freezes to {actual}; the catalogue is stale \
                         or the record was edited outside governed mutation"
                    ),
                ));
            }
        }
        Ok(entries.len())
    }
}

fn check_entry_provenance(entry: &serde_json::Map<String, Value>, id: &str) -> R<()> {
    let provenance = entry.get("provenance").ok_or_else(|| {
        Refusal::new(
            "PRP-PROVENANCE",
            format!("catalogue: entry `{id}` carries no provenance"),
        )
    })?;
    let provenance = as_obj(provenance, "catalogue entry provenance")?;
    field_strict(
        provenance,
        &["source_workflow", "record", "date"],
        "catalogue entry provenance",
    )?;
    for key in ["source_workflow", "record", "date"] {
        let value = req_str(provenance, key, "catalogue entry provenance")?;
        if value.is_empty() {
            return Err(Refusal::new(
                "PRP-PROVENANCE",
                format!("catalogue: entry `{id}` provenance field `{key}` is empty"),
            ));
        }
    }
    Ok(())
}

/// Enrols one record file into a catalogue, creating the
/// catalogue when absent. The record's path is stored
/// relative to the catalogue's directory when it lives under
/// it, verbatim otherwise. Returns the enrolled freeze.
///
/// Discipline: the new catalogue is written to a temp file,
/// censused there, and only then renamed over the target —
/// a failed census leaves the shipped catalogue untouched.
pub fn enrol(
    catalogue_path: &Path,
    record_path: &Path,
    label: &str,
    provenance: &Provenance,
) -> R<String> {
    if !LABELS.contains(&label) {
        return Err(Refusal::new(
            "PRP-PROVENANCE",
            format!("enrol: unknown Bloch label `{label}`"),
        ));
    }
    // The catalogue directory must exist before paths are
    // computed: stored entry paths are relative to it.
    let dir = catalogue_path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| {
        Refusal::new(
            "PRP-CATALOGUE",
            format!("catalogue dir: cannot create: {e}"),
        )
    })?;
    let text = std::fs::read_to_string(record_path).map_err(|e| {
        Refusal::new(
            "PRP-INPUT",
            format!("record {}: cannot read: {e}", record_path.display()),
        )
    })?;
    let record = parse_document(&text)?;
    validate_record(&record)?;
    let record_map = as_obj(&record, "record")?;
    let id = req_str(record_map, "id", "record")?.to_string();
    let freeze = freeze_hex(&record);
    let mut doc = if catalogue_path.exists() {
        load(catalogue_path)?.doc
    } else {
        empty_document()
    };
    {
        let entries = doc
            .get_mut("entries")
            .and_then(Value::as_array_mut)
            .expect("catalogue document has entries");
        if entries
            .iter()
            .any(|e| e.get("id").and_then(Value::as_str) == Some(id.as_str()))
        {
            return Err(Refusal::new(
                "PRP-DUPLICATE",
                format!("enrol: id `{id}` is already enrolled"),
            ));
        }
        entries.push(serde_json::json!({
            "id": id,
            "freeze": freeze,
            "label": label,
            "path": stored_path(catalogue_path, record_path),
            "provenance": provenance.to_value(),
        }));
    }
    // Write temp -> census -> rename (rollback on failure).
    let temp_path = dir.join("props.json.tmp");
    std::fs::write(&temp_path, canonical_string(&doc)).map_err(|e| {
        Refusal::new(
            "PRP-CATALOGUE",
            format!("catalogue: cannot write temp: {e}"),
        )
    })?;
    let staged = Catalogue {
        path: temp_path.clone(),
        doc,
    };
    // The staged catalogue's entries resolve record paths
    // relative to the temp file's directory — the same
    // directory as the target, so the census is honest.
    match staged.census() {
        Ok(_) => {}
        Err(refusal) => {
            let _ = std::fs::remove_file(&temp_path);
            return Err(refusal);
        }
    }
    std::fs::rename(&temp_path, catalogue_path)
        .map_err(|e| Refusal::new("PRP-CATALOGUE", format!("catalogue: cannot commit: {e}")))?;
    Ok(freeze)
}

/// The path stored for an enrolled record: relative to the
/// catalogue file's directory (the resolution rule
/// [`Catalogue::record_path`] applies), computed from the
/// canonicalised locations of both files so the catalogue
/// stays valid wherever the tree is checked out. Falls back
/// to the given path when either location cannot be
/// canonicalised.
fn stored_path(catalogue_path: &Path, record_path: &Path) -> String {
    let dir = catalogue_path.parent().unwrap_or_else(|| Path::new(""));
    let Ok(dir_abs) = dir.canonicalize() else {
        return record_path.to_string_lossy().into_owned();
    };
    let Ok(record_abs) = record_path.canonicalize() else {
        return record_path.to_string_lossy().into_owned();
    };
    relative_path(&dir_abs, &record_abs)
}

/// A relative path from directory `from` to path `to`, both
/// absolute, built from `..` segments and the non-common
/// tail of `to`.
fn relative_path(from: &Path, to: &Path) -> String {
    use std::path::Component;
    let from_parts: Vec<Component> = from.components().collect();
    let to_parts: Vec<Component> = to.components().collect();
    let mut common = 0usize;
    while common < from_parts.len()
        && common < to_parts.len()
        && from_parts[common] == to_parts[common]
    {
        common += 1;
    }
    let mut out = PathBuf::new();
    for _ in common..from_parts.len() {
        out.push("..");
    }
    for part in &to_parts[common..] {
        out.push(part.as_os_str());
    }
    out.to_string_lossy().into_owned()
}
