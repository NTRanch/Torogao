//! The local gallery: generated stills plus a JSON index, owned by
//! a directory the shell chooses (the phone's app data dir, the
//! desktop user's data dir). The index is the gallery — image files
//! without an index entry are not shown, and an index entry records
//! exactly which canonical request produced its image.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::client::GenError;

/// Artefact class of a gallery entry (Rule 9 labelling):
/// everything the app files is a candidate; admission is an
/// Owner act, recorded with a timestamp.
pub const CLASS_CANDIDATE: &str = "candidate";
/// The admitted class — reached only through
/// [`Gallery::admit`], the Owner's act.
pub const CLASS_ADMITTED: &str = "admitted";
/// Route name for wai txt2img origination.
pub const ROUTE_ORIGINATION: &str = "origination";
/// Route name for the primo-local edit route.
pub const ROUTE_EDIT: &str = "edit";

/// One gallery entry: a generated still and its provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GalleryEntry {
    /// File name inside the gallery directory.
    pub file: String,
    /// Cast member id (see [`crate::cast`]).
    pub character_id: String,
    /// The user scene prompt the still was generated with.
    pub prompt: String,
    /// The seed the still was generated with.
    pub seed: u64,
    /// Unix seconds when the still was filed.
    pub created_unix: u64,
    /// Route that produced the still: [`ROUTE_ORIGINATION`]
    /// or [`ROUTE_EDIT`]. Entries filed before provenance
    /// landed default to origination.
    #[serde(default = "default_route")]
    pub route: String,
    /// Artefact class: [`CLASS_CANDIDATE`] by construction;
    /// [`CLASS_ADMITTED`] only after the Owner's admit act.
    #[serde(default = "default_class")]
    pub class: String,
    /// The full composed prompt (origination) or the edit
    /// instruction verbatim (edit route) — the complete text
    /// the engine saw, not only the user's garnish.
    #[serde(default)]
    pub full_prompt: String,
    /// One-line parameter summary (checkpoint, sampler,
    /// steps, cfg, size — or the edit engine + mode + mask),
    /// so an entry can be reproduced from its index line.
    #[serde(default)]
    pub params: String,
    /// For edits: the gallery file this still was edited
    /// from. `None` for originations.
    #[serde(default)]
    pub parent_file: Option<String>,
    /// For edits: the edit mode's wire name ("faithful" /
    /// "turbo"). `None` for originations.
    #[serde(default)]
    pub edit_mode: Option<String>,
    /// The character-record revision this still was made
    /// under, when the record-driven path produced it.
    #[serde(default)]
    pub record_revision: Option<u64>,
}

fn default_route() -> String {
    ROUTE_ORIGINATION.to_string()
}

fn default_class() -> String {
    CLASS_CANDIDATE.to_string()
}

/// Full provenance for a newly filed still. The plain
/// [`Gallery::add`] files with default provenance; the
/// generation and edit paths file through
/// [`Gallery::add_with_provenance`] so the index records
/// exactly which request produced the image.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Provenance {
    /// Route name ([`ROUTE_ORIGINATION`] / [`ROUTE_EDIT`]).
    pub route: String,
    /// Full composed prompt or verbatim edit instruction.
    pub full_prompt: String,
    /// One-line parameter summary.
    pub params: String,
    /// Source gallery file for edits.
    pub parent_file: Option<String>,
    /// Edit mode wire name for edits.
    pub edit_mode: Option<String>,
    /// Character-record revision, when record-driven.
    pub record_revision: Option<u64>,
}

/// The gallery rooted at one directory.
#[derive(Debug)]
pub struct Gallery {
    dir: PathBuf,
}

const INDEX_FILE: &str = "index.json";

impl Gallery {
    /// Open (creating if needed) the gallery at `dir`.
    pub fn open(dir: &Path) -> Result<Self, GenError> {
        fs::create_dir_all(dir)?;
        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }

    /// The gallery directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Full path of an entry's image file.
    pub fn path_of(&self, entry: &GalleryEntry) -> PathBuf {
        self.dir.join(&entry.file)
    }

    /// Read the index. A gallery with no index yet is empty; a
    /// corrupt index is an error, never a silent wipe.
    pub fn list(&self) -> Result<Vec<GalleryEntry>, GenError> {
        let path = self.dir.join(INDEX_FILE);
        if !path.exists() {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&path)?;
        let entries: Vec<GalleryEntry> = serde_json::from_slice(&bytes)
            .map_err(|e| GenError::Gallery(format!("corrupt gallery index: {e}")))?;
        Ok(entries)
    }

    /// File image bytes as a new entry and append it to the index.
    /// The file lands first; the index append is the commit point.
    pub fn add(
        &self,
        image_bytes: &[u8],
        character_id: &str,
        prompt: &str,
        seed: u64,
        created_unix: u64,
    ) -> Result<GalleryEntry, GenError> {
        self.add_with_provenance(
            image_bytes,
            character_id,
            prompt,
            seed,
            created_unix,
            &Provenance::default(),
        )
    }

    /// File image bytes with full provenance. Every entry
    /// lands as [`CLASS_CANDIDATE`] — admission is a separate
    /// Owner act ([`Gallery::admit`]), never a filing option.
    pub fn add_with_provenance(
        &self,
        image_bytes: &[u8],
        character_id: &str,
        prompt: &str,
        seed: u64,
        created_unix: u64,
        provenance: &Provenance,
    ) -> Result<GalleryEntry, GenError> {
        let file = format!("tmg-{created_unix}-{seed}.png");
        fs::write(self.dir.join(&file), image_bytes)?;
        let entry = GalleryEntry {
            file,
            character_id: character_id.to_string(),
            prompt: prompt.to_string(),
            seed,
            created_unix,
            route: if provenance.route.is_empty() {
                default_route()
            } else {
                provenance.route.clone()
            },
            class: CLASS_CANDIDATE.to_string(),
            full_prompt: provenance.full_prompt.clone(),
            params: provenance.params.clone(),
            parent_file: provenance.parent_file.clone(),
            edit_mode: provenance.edit_mode.clone(),
            record_revision: provenance.record_revision,
        };
        let mut entries = self.list()?;
        entries.push(entry.clone());
        self.write_index(&entries)?;
        Ok(entry)
    }

    /// Admit an entry: the Owner's act. Flips the entry's
    /// class to [`CLASS_ADMITTED`] in the index and returns
    /// the updated entry. Admitting an entry that is not in
    /// the index, or one already admitted, is an error — an
    /// admission that did not happen is never reported.
    pub fn admit(&self, entry: &GalleryEntry) -> Result<GalleryEntry, GenError> {
        let mut entries = self.list()?;
        let Some(found) = entries.iter_mut().find(|e| e.file == entry.file) else {
            return Err(GenError::Gallery(format!(
                "no gallery entry named {}",
                entry.file
            )));
        };
        if found.class == CLASS_ADMITTED {
            return Err(GenError::Gallery(format!(
                "gallery entry {} is already admitted",
                entry.file
            )));
        }
        found.class = CLASS_ADMITTED.to_string();
        let updated = found.clone();
        self.write_index(&entries)?;
        Ok(updated)
    }

    /// Delete an entry: its index line and its image file. A
    /// missing image file is tolerated (the index is the truth);
    /// an entry that is not in the index is an error, so a shell
    /// cannot report a deletion that did not happen.
    pub fn delete(&self, entry: &GalleryEntry) -> Result<(), GenError> {
        let mut entries = self.list()?;
        let before = entries.len();
        entries.retain(|e| e.file != entry.file);
        if entries.len() == before {
            return Err(GenError::Gallery(format!(
                "no gallery entry named {}",
                entry.file
            )));
        }
        self.write_index(&entries)?;
        let path = self.path_of(entry);
        if path.exists() {
            fs::remove_file(&path)?;
        }
        Ok(())
    }

    /// Copy an entry's image into `dest_dir` (created if needed)
    /// under its gallery file name; returns the destination path.
    /// This is the export/share primitive: the shell decides
    /// where exports go (the phone's shared storage, a desktop
    /// folder); the core moves the bytes.
    pub fn export(&self, entry: &GalleryEntry, dest_dir: &Path) -> Result<PathBuf, GenError> {
        let src = self.path_of(entry);
        if !src.exists() {
            return Err(GenError::Gallery(format!(
                "gallery image {} is missing from disk",
                entry.file
            )));
        }
        fs::create_dir_all(dest_dir)?;
        let dest = dest_dir.join(&entry.file);
        fs::copy(&src, &dest)?;
        Ok(dest)
    }

    /// Read an entry's image bytes.
    pub fn read_bytes(&self, entry: &GalleryEntry) -> Result<Vec<u8>, GenError> {
        let path = self.path_of(entry);
        if !path.exists() {
            return Err(GenError::Gallery(format!(
                "gallery image {} is missing from disk",
                entry.file
            )));
        }
        Ok(fs::read(&path)?)
    }

    fn write_index(&self, entries: &[GalleryEntry]) -> Result<(), GenError> {
        let index_bytes = serde_json::to_vec_pretty(entries)
            .map_err(|e| GenError::Gallery(format!("cannot encode gallery index: {e}")))?;
        fs::write(self.dir.join(INDEX_FILE), index_bytes)?;
        Ok(())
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
        std::env::temp_dir().join(format!("tmg-gallery-test-{tag}-{nanos}"))
    }

    #[test]
    fn add_then_list_round_trips() {
        let dir = scratch("roundtrip");
        let g = Gallery::open(&dir).expect("open");
        assert!(g.list().expect("empty list").is_empty());
        let e = g
            .add(b"png-bytes", "sirena", "city night", 99, 1_700_000_000)
            .expect("add");
        assert_eq!(e.character_id, "sirena");
        assert!(g.path_of(&e).exists());
        let listed = g.list().expect("list");
        assert_eq!(listed, vec![e]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn corrupt_index_is_an_error_not_a_wipe() {
        let dir = scratch("corrupt");
        let g = Gallery::open(&dir).expect("open");
        fs::write(dir.join(INDEX_FILE), b"{not json").expect("plant corrupt index");
        assert!(g.list().is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn delete_removes_file_and_index_line() {
        let dir = scratch("delete");
        let g = Gallery::open(&dir).expect("open");
        let a = g.add(b"a", "prima", "", 1, 1_700_000_000).expect("add a");
        let b = g.add(b"b", "lana", "", 2, 1_700_000_001).expect("add b");
        g.delete(&a).expect("delete");
        assert!(!g.path_of(&a).exists());
        assert_eq!(g.list().expect("list"), vec![b]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn deleting_an_unknown_entry_is_an_error() {
        let dir = scratch("delete-unknown");
        let g = Gallery::open(&dir).expect("open");
        let ghost = GalleryEntry {
            file: "tmg-0-0.png".to_string(),
            character_id: "prima".to_string(),
            prompt: String::new(),
            seed: 0,
            created_unix: 0,
            route: ROUTE_ORIGINATION.to_string(),
            class: CLASS_CANDIDATE.to_string(),
            full_prompt: String::new(),
            params: String::new(),
            parent_file: None,
            edit_mode: None,
            record_revision: None,
        };
        assert!(g.delete(&ghost).is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn export_copies_bytes_and_read_bytes_agrees() {
        let dir = scratch("export");
        let out = scratch("export-out");
        let g = Gallery::open(&dir).expect("open");
        let e = g
            .add(b"image-bytes", "sirena", "rain", 5, 1_700_000_000)
            .expect("add");
        let dest = g.export(&e, &out).expect("export");
        assert_eq!(fs::read(&dest).expect("read dest"), b"image-bytes");
        assert_eq!(g.read_bytes(&e).expect("read"), b"image-bytes");
        fs::remove_dir_all(&dir).ok();
        fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn old_index_lines_load_as_candidates_with_default_provenance() {
        // An index written before provenance landed carries
        // only the original five fields; it must still load,
        // as candidate-class originations.
        let dir = scratch("legacy");
        let g = Gallery::open(&dir).expect("open");
        fs::write(
            dir.join(INDEX_FILE),
            br#"[{"file":"tmg-1-2.png","character_id":"prima","prompt":"rain","seed":2,"created_unix":1}]"#,
        )
        .expect("plant legacy index");
        let listed = g.list().expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].route, ROUTE_ORIGINATION);
        assert_eq!(listed[0].class, CLASS_CANDIDATE);
        assert_eq!(listed[0].parent_file, None);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn provenance_is_filed_and_admission_flips_class_once() {
        let dir = scratch("provenance");
        let g = Gallery::open(&dir).expect("open");
        let prov = Provenance {
            route: ROUTE_EDIT.to_string(),
            full_prompt: "widen the straps".to_string(),
            params: "qwen-image-2.1 faithful".to_string(),
            parent_file: Some("tmg-1-2.png".to_string()),
            edit_mode: Some("faithful".to_string()),
            record_revision: Some(3),
        };
        let e = g
            .add_with_provenance(b"img", "prima", "widen the straps", 7, 1_700_000_000, &prov)
            .expect("add");
        assert_eq!(e.class, CLASS_CANDIDATE);
        assert_eq!(e.route, ROUTE_EDIT);
        assert_eq!(e.record_revision, Some(3));
        let admitted = g.admit(&e).expect("admit");
        assert_eq!(admitted.class, CLASS_ADMITTED);
        assert_eq!(g.list().expect("list")[0].class, CLASS_ADMITTED);
        assert!(g.admit(&admitted).is_err(), "double admission must fail");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn export_of_a_missing_file_is_an_error() {
        let dir = scratch("export-missing");
        let g = Gallery::open(&dir).expect("open");
        let e = g.add(b"x", "prima", "", 1, 1_700_000_000).expect("add");
        fs::remove_file(g.path_of(&e)).expect("remove file");
        assert!(g.export(&e, &dir.join("out")).is_err());
        assert!(g.read_bytes(&e).is_err());
        fs::remove_dir_all(&dir).ok();
    }
}
