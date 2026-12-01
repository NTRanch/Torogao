//! Template catalogues: a directory of template documents
//! under a versioned manifest (`template-catalogue/1`).
//! Operations: list, get, validate, freeze-census. Every
//! entry's freeze hash is verified against the manifest on
//! read: a tampered template is a refusal (`GTM-FREEZE`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::template::{GarmentError, GarmentResult, Template};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueEntry {
    pub id: String,
    pub kind: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Census {
    pub entries: usize,
    pub garments: usize,
    pub hair: usize,
    pub style_ids: BTreeSet<String>,
}

#[derive(Debug, Clone)]
pub struct Catalogue {
    dir: PathBuf,
    entries: Vec<CatalogueEntry>,
}

fn catalogue_refusal(msg: impl Into<String>) -> GarmentError {
    GarmentError::new("GTM-CATALOGUE", msg.into())
}

impl Catalogue {
    pub fn open(dir: &Path) -> GarmentResult<Catalogue> {
        let manifest_path = dir.join("catalogue.json");
        let text = std::fs::read_to_string(&manifest_path).map_err(|e| {
            catalogue_refusal(format!("cannot read {}: {e}", manifest_path.display()))
        })?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| catalogue_refusal(format!("catalogue.json is malformed: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| catalogue_refusal("catalogue.json: expected an object"))?;
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort();
        for key in keys {
            if !["format", "version", "entries"].contains(&key.as_str()) {
                return Err(GarmentError::new(
                    "GTM-FIELD",
                    format!("catalogue.json: unknown field `{key}`"),
                ));
            }
        }
        let format = obj
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| catalogue_refusal("catalogue.json: missing string field `format`"))?;
        if format != "template-catalogue/1" {
            return Err(GarmentError::new(
                "GTM-FORMAT",
                format!("catalogue: format `{format}` is not template-catalogue/1"),
            ));
        }
        let entries_raw = obj
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(|| catalogue_refusal("catalogue.json: missing array field `entries`"))?;
        let mut entries = Vec::new();
        for (i, raw) in entries_raw.iter().enumerate() {
            let ictx = format!("catalogue.entries[{i}]");
            let eobj = raw
                .as_object()
                .ok_or_else(|| catalogue_refusal(format!("{ictx}: expected an object")))?;
            let mut ekeys: Vec<&String> = eobj.keys().collect();
            ekeys.sort();
            for key in ekeys {
                if !["id", "kind", "path", "sha256"].contains(&key.as_str()) {
                    return Err(GarmentError::new(
                        "GTM-FIELD",
                        format!("{ictx}: unknown field `{key}`"),
                    ));
                }
            }
            let get_str = |field: &str| -> GarmentResult<String> {
                eobj.get(field)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| {
                        catalogue_refusal(format!("{ictx}: missing string field `{field}`"))
                    })
            };
            let entry = CatalogueEntry {
                id: get_str("id")?,
                kind: get_str("kind")?,
                path: get_str("path")?,
                sha256: get_str("sha256")?,
            };
            if entry.kind != "garment-template/1" && entry.kind != "hair-template/1" {
                return Err(GarmentError::new(
                    "GTM-FORMAT",
                    format!("{ictx}: kind `{}` is not a template format", entry.kind),
                ));
            }
            if entries.iter().any(|e: &CatalogueEntry| e.id == entry.id) {
                return Err(GarmentError::new(
                    "GTM-ID",
                    format!("{ictx}: duplicate catalogue id `{}`", entry.id),
                ));
            }
            entries.push(entry);
        }
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Catalogue {
            dir: dir.to_path_buf(),
            entries,
        })
    }

    pub fn entries(&self) -> &[CatalogueEntry] {
        &self.entries
    }

    pub fn get(&self, id: &str) -> GarmentResult<Template> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| catalogue_refusal(format!("no catalogue entry with id `{id}`")))?
            .clone();
        let path = self.dir.join(&entry.path);
        let text = std::fs::read_to_string(&path).map_err(|e| {
            catalogue_refusal(format!("entry `{id}`: cannot read {}: {e}", path.display()))
        })?;
        let template = Template::parse(&text)?;
        if template.id() != entry.id {
            return Err(GarmentError::new(
                "GTM-ID",
                format!("entry `{id}`: document id is `{}`", template.id()),
            ));
        }
        if template.format() != entry.kind {
            return Err(GarmentError::new(
                "GTM-FORMAT",
                format!(
                    "entry `{id}`: document format is `{}`, manifest kind is `{}`",
                    template.format(),
                    entry.kind
                ),
            ));
        }
        let actual = template.freeze_sha256();
        if actual != entry.sha256 {
            return Err(GarmentError::new(
                "GTM-FREEZE",
                format!(
                    "entry `{id}`: freeze hash {actual} does not match the manifest's {}",
                    entry.sha256
                ),
            ));
        }
        Ok(template)
    }

    pub fn freeze_census(&self) -> GarmentResult<Census> {
        let mut census = Census {
            entries: 0,
            garments: 0,
            hair: 0,
            style_ids: BTreeSet::new(),
        };
        for entry in &self.entries {
            let template = self.get(&entry.id)?;
            census.entries += 1;
            match template {
                Template::Garment(_) => census.garments += 1,
                Template::Hair(_) => census.hair += 1,
            }
            for style_id in template.style_ids() {
                census.style_ids.insert(style_id);
            }
        }
        Ok(census)
    }

    pub fn validate(&self) -> GarmentResult<Census> {
        self.freeze_census()
    }
}
