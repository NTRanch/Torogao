//! The model registry: the estate's index of record
//! for generation weights and their companions.
//!
//! Layout (in the torogao tree, under `models/`):
//! `REGISTRY.toml` is the index — one `[[artefact]]`
//! entry per artefact naming its manifest — and each
//! artefact carries a manifest at
//! `<family>/<artefact-id>/artefact.toml` stating its
//! id, family, role, on-disk path, the file names a
//! graph may call it by, its SHA-256 and byte count, and
//! its provenance (source, licence evidence, gate
//! verdict) as recorded at intake.
//!
//! The weights themselves stay where they already live
//! on disk (registered in place, never copied or
//! re-downloaded); the registry's job is identity and
//! verification: an artefact whose bytes do not hash to
//! its manifest does not load, and a name no manifest
//! claims does not resolve.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{GraphError, Result};
use crate::graph::sha256_file;

/// One artefact's manifest (`artefact.toml`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artefact {
    /// The artefact's registry id (unique, kebab-case).
    pub id: String,
    /// The model family it belongs to (`sdxl`, `qwen`,
    /// `wan`, ...).
    pub family: String,
    /// What the artefact is for the executor:
    /// `checkpoint`, `tokenizer`, `ipadapter_model`,
    /// `clip_vision`, or `input-image`.
    pub role: String,
    /// The artefact file's absolute path on this
    /// machine. Artefacts are registered in place.
    pub path: String,
    /// The file names a graph may call this artefact by
    /// (its own file name plus any alias a graph of
    /// record uses, e.g. a loader node's short name).
    #[serde(default)]
    pub file_names: Vec<String>,
    /// The artefact file's SHA-256, lowercase hex.
    pub sha256: String,
    /// The artefact file's byte count.
    pub bytes: u64,
    /// Where the artefact came from (intake record).
    pub source: String,
    /// The licence evidence of record, stated as found.
    pub licence: String,
    /// The model-gate verdict of record for this
    /// artefact.
    pub gate: String,
}

impl Artefact {
    /// The artefact file's path.
    pub fn file_path(&self) -> PathBuf {
        PathBuf::from(&self.path)
    }

    /// Does a graph-side file name resolve to this
    /// artefact (its own file name or a recorded alias)?
    pub fn answers_to(&self, name: &str) -> bool {
        if self.file_names.iter().any(|n| n == name) {
            return true;
        }
        self.file_path()
            .file_name()
            .is_some_and(|f| f.to_string_lossy() == name)
    }
}

/// One index entry in `REGISTRY.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexEntry {
    /// The artefact id (must match its manifest).
    pub id: String,
    /// The artefact's family (must match its manifest).
    pub family: String,
    /// The manifest's path, relative to the registry
    /// root.
    pub manifest: String,
}

/// The registry index document.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Index {
    /// Every registered artefact, in index order.
    #[serde(default)]
    pub artefact: Vec<IndexEntry>,
}

/// The outcome of verifying one artefact against its
/// manifest.
#[derive(Debug, Clone)]
pub struct VerifyLine {
    /// The artefact id.
    pub id: String,
    /// True exactly when the file exists, its byte count
    /// matches, and its SHA-256 matches the manifest.
    pub ok: bool,
    /// What was found, stated plainly (the matching hash,
    /// or the mismatch).
    pub detail: String,
}

/// A loaded registry: the index plus every manifest,
/// keyed by artefact id.
#[derive(Debug, Clone)]
pub struct Registry {
    root: PathBuf,
    artefacts: BTreeMap<String, Artefact>,
}

impl Registry {
    /// Load the registry rooted at `root` (the directory
    /// holding `REGISTRY.toml`).
    ///
    /// # Errors
    /// Returns `registry` on a missing or malformed
    /// index or manifest, or an index/manifest id or
    /// family disagreement.
    pub fn load(root: &Path) -> Result<Registry> {
        let index_path = root.join("REGISTRY.toml");
        let index_text = std::fs::read_to_string(&index_path)
            .map_err(|e| crate::error::io_err("registry index", &e))?;
        let index: Index = toml::from_str(&index_text).map_err(|e| GraphError::Registry {
            artefact: String::new(),
            detail: format!("index does not parse: {e}"),
        })?;
        let mut artefacts = BTreeMap::new();
        for entry in &index.artefact {
            let manifest_path = root.join(&entry.manifest);
            let text = std::fs::read_to_string(&manifest_path)
                .map_err(|e| crate::error::io_err("artefact manifest", &e))?;
            let artefact: Artefact = toml::from_str(&text).map_err(|e| GraphError::Registry {
                artefact: entry.id.clone(),
                detail: format!("manifest does not parse: {e}"),
            })?;
            if artefact.id != entry.id || artefact.family != entry.family {
                return Err(GraphError::Registry {
                    artefact: entry.id.clone(),
                    detail: format!(
                        "index/manifest disagreement: index says {}/{}, manifest says {}/{}",
                        entry.family, entry.id, artefact.family, artefact.id
                    ),
                });
            }
            if artefacts.insert(artefact.id.clone(), artefact).is_some() {
                return Err(GraphError::Registry {
                    artefact: entry.id.clone(),
                    detail: "duplicate artefact id in the index".into(),
                });
            }
        }
        Ok(Registry {
            root: root.to_path_buf(),
            artefacts,
        })
    }

    /// The registry root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Every registered artefact, by id.
    pub fn artefacts(&self) -> &BTreeMap<String, Artefact> {
        &self.artefacts
    }

    /// One artefact by id.
    pub fn by_id(&self, id: &str) -> Option<&Artefact> {
        self.artefacts.get(id)
    }

    /// The artefacts of one family with one role.
    pub fn by_role(&self, family: &str, role: &str) -> Vec<&Artefact> {
        self.artefacts
            .values()
            .filter(|a| a.family == family && a.role == role)
            .collect()
    }

    /// Resolve a graph-side file name inside one family:
    /// the artefact that answers to the name, if any.
    /// An unregistered name resolves to nothing — the
    /// executor refuses it at lint time.
    pub fn resolve_name(&self, family: &str, name: &str) -> Option<&Artefact> {
        self.artefacts
            .values()
            .find(|a| a.family == family && a.answers_to(name))
    }

    /// Verify every artefact against its manifest:
    /// existence, byte count, and SHA-256, in id order.
    /// Verification never stops at the first failure —
    /// the caller sees the whole census.
    pub fn verify(&self) -> Vec<VerifyLine> {
        self.artefacts.values().map(verify_one).collect()
    }
}

fn verify_one(artefact: &Artefact) -> VerifyLine {
    let path = artefact.file_path();
    let fail = |detail: String| VerifyLine {
        id: artefact.id.clone(),
        ok: false,
        detail,
    };
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return fail(format!("cannot stat {}: {e}", path.display())),
    };
    if meta.len() != artefact.bytes {
        return fail(format!(
            "byte count mismatch: manifest {}, file {}",
            artefact.bytes,
            meta.len()
        ));
    }
    match sha256_file(&path) {
        Ok(hash) if hash == artefact.sha256 => VerifyLine {
            id: artefact.id.clone(),
            ok: true,
            detail: format!("sha256 {} ({} bytes)", hash, meta.len()),
        },
        Ok(hash) => fail(format!(
            "sha256 mismatch: manifest {}, file {}",
            artefact.sha256, hash
        )),
        Err(e) => fail(format!("cannot hash {}: {e}", path.display())),
    }
}

/// Register one artefact: hash the file at `path`, write
/// its manifest under `root/<family>/<id>/`, and append
/// its index entry. Refuses to overwrite an existing id.
///
/// # Errors
/// Returns `registry` when the id is already registered
/// or a write fails, and `graph io` when the file cannot
/// be read.
pub fn register(root: &Path, artefact: &Artefact) -> Result<()> {
    let manifest_rel = format!("{}/{}/artefact.toml", artefact.family, artefact.id);
    let manifest_path = root.join(&manifest_rel);
    if manifest_path.exists() {
        return Err(GraphError::Registry {
            artefact: artefact.id.clone(),
            detail: "artefact id already registered".into(),
        });
    }
    if let Some(parent) = manifest_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| crate::error::io_err("artefact manifest dir", &e))?;
    }
    let manifest_text = toml::to_string_pretty(artefact).map_err(|e| GraphError::Registry {
        artefact: artefact.id.clone(),
        detail: format!("manifest does not serialise: {e}"),
    })?;
    std::fs::write(&manifest_path, manifest_text)
        .map_err(|e| crate::error::io_err("artefact manifest", &e))?;
    let index_path = root.join("REGISTRY.toml");
    let mut index: Index = match std::fs::read_to_string(&index_path) {
        Ok(text) => toml::from_str(&text).map_err(|e| GraphError::Registry {
            artefact: String::new(),
            detail: format!("index does not parse: {e}"),
        })?,
        Err(_) => Index::default(),
    };
    index.artefact.push(IndexEntry {
        id: artefact.id.clone(),
        family: artefact.family.clone(),
        manifest: manifest_rel,
    });
    let index_text = toml::to_string_pretty(&index).map_err(|e| GraphError::Registry {
        artefact: String::new(),
        detail: format!("index does not serialise: {e}"),
    })?;
    std::fs::write(&index_path, index_text)
        .map_err(|e| crate::error::io_err("registry index", &e))?;
    Ok(())
}
