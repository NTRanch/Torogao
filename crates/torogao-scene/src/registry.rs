//! The resource registry: `res://`-keyed definitions — the
//! runtime form of Godot's `load()` / `preload()`.
//!
//! A registry is built from parsed files (or a directory walk)
//! and answers three questions: is there a scene at this path,
//! a resource at this path, does this path exist at all. Paths
//! are normalised to the `res://` form Godot writes. Loading a
//! directory records per-file parse failures by name instead of
//! aborting the walk — the caller sees the full failure list
//! and decides whether it is fatal.

use std::collections::BTreeMap;
use std::path::Path;

use crate::scene::{FileDef, ResourceDef, SceneDef, define};
use crate::text::{ParseError, parse};

/// What the registry holds at one path.
#[derive(Clone, Debug, PartialEq)]
pub enum RegistryEntry {
    Scene(SceneDef),
    Resource(ResourceDef),
    /// A file that exists but is not a text resource the core
    /// parses (a texture, a script, an audio file): `load()`
    /// answers existence, the content stays the host's concern.
    External,
}

/// A per-file failure recorded while loading a directory.
#[derive(Clone, Debug)]
pub struct LoadFailure {
    pub path: String,
    pub message: String,
}

/// The resource registry.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    entries: BTreeMap<String, RegistryEntry>,
    failures: Vec<LoadFailure>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Normalise a path to the `res://` form: forward slashes,
    /// no leading `./`, the `res://` prefix present.
    pub fn normalize(path: &str) -> String {
        let mut p = path.replace('\\', "/");
        while let Some(rest) = p.strip_prefix("./") {
            p = rest.to_string();
        }
        if p.starts_with("res://") {
            p
        } else {
            format!("res://{}", p.trim_start_matches('/'))
        }
    }

    /// Insert a scene definition at `path`.
    pub fn insert_scene(&mut self, path: &str, def: SceneDef) {
        self.entries
            .insert(Self::normalize(path), RegistryEntry::Scene(def));
    }

    /// Insert a standalone resource at `path`.
    pub fn insert_resource(&mut self, path: &str, def: ResourceDef) {
        self.entries
            .insert(Self::normalize(path), RegistryEntry::Resource(def));
    }

    /// Record that `path` exists without parsing it.
    pub fn insert_external(&mut self, path: &str) {
        self.entries
            .insert(Self::normalize(path), RegistryEntry::External);
    }

    /// Parse and insert one text resource file's contents at
    /// `path`.
    pub fn insert_text(&mut self, path: &str, text: &str) -> Result<(), ParseError> {
        let raw = parse(text)?;
        match define(&raw) {
            Ok(FileDef::Scene(def)) => self.insert_scene(path, def),
            Ok(FileDef::Resource(def)) => self.insert_resource(path, def),
            Err(e) => {
                return Err(ParseError {
                    line: 0,
                    message: e.message,
                });
            }
        }
        Ok(())
    }

    /// The scene at `path`, when the registry holds one.
    pub fn scene(&self, path: &str) -> Option<&SceneDef> {
        match self.entries.get(&Self::normalize(path)) {
            Some(RegistryEntry::Scene(def)) => Some(def),
            _ => None,
        }
    }

    /// The standalone resource at `path`, when held.
    pub fn resource(&self, path: &str) -> Option<&ResourceDef> {
        match self.entries.get(&Self::normalize(path)) {
            Some(RegistryEntry::Resource(def)) => Some(def),
            _ => None,
        }
    }

    /// Whether the registry knows `path` at all (the `load()`
    /// existence question).
    pub fn exists(&self, path: &str) -> bool {
        self.entries.contains_key(&Self::normalize(path))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The per-file failures recorded by directory loads.
    pub fn failures(&self) -> &[LoadFailure] {
        &self.failures
    }

    /// Load a directory tree: `.tscn` / `.tres` files are
    /// parsed and inserted under their `res://` path relative
    /// to `root`; every other file is recorded as external.
    /// Returns the number of files seen.
    pub fn load_dir(&mut self, root: &Path) -> std::io::Result<usize> {
        let mut seen = 0usize;
        let mut stack: Vec<std::path::PathBuf> = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                seen += 1;
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let res_path = Self::normalize(&rel);
                let is_text_resource = matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("tscn") | Some("tres")
                );
                if is_text_resource {
                    match std::fs::read_to_string(&path) {
                        Ok(text) => {
                            if let Err(e) = self.insert_text(&res_path, &text) {
                                self.failures.push(LoadFailure {
                                    path: res_path,
                                    message: e.to_string(),
                                });
                            }
                        }
                        Err(e) => {
                            self.failures.push(LoadFailure {
                                path: res_path,
                                message: format!("read failed: {e}"),
                            });
                        }
                    }
                } else {
                    self.insert_external(&res_path);
                }
            }
        }
        Ok(seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_normalise_to_res_form() {
        assert_eq!(Registry::normalize("a/b.tscn"), "res://a/b.tscn");
        assert_eq!(Registry::normalize("res://a/b.tscn"), "res://a/b.tscn");
        assert_eq!(Registry::normalize("./a/b.tscn"), "res://a/b.tscn");
    }

    #[test]
    fn insert_and_lookup_round_trip() {
        let mut registry = Registry::new();
        registry
            .insert_text(
                "res://s.tscn",
                "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node\"]\n",
            )
            .expect("insert");
        assert!(registry.scene("res://s.tscn").is_some());
        assert!(registry.exists("s.tscn"));
        assert!(!registry.exists("res://other.tscn"));
    }

    #[test]
    fn bad_text_is_a_named_failure_not_a_panic() {
        let mut registry = Registry::new();
        let result = registry.insert_text(
            "res://bad.tscn",
            "[gd_scene format=3]\n\n[node name=\"R\" type=\"N\"]\nx = Wobble(1)\n",
        );
        assert!(result.is_err());
        assert!(!registry.exists("res://bad.tscn"));
    }
}
