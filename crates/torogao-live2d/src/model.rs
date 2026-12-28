//! A loaded model set: the moc3 plus its `.model3.json`
//! references and companion documents, loaded from a model
//! directory as one body. Referenced companions that are
//! missing are a named refusal; unreferenced companions are
//! simply absent.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::{Live2dError, Result};
use crate::moc3::Moc3;

/// One loaded motion companion.
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    pub group: String,
    pub file: String,
    pub document: Value,
    /// The model3 entry's FadeInTime, when it carries one.
    pub fade_in: Option<f32>,
    /// The model3 entry's FadeOutTime, when it carries one.
    pub fade_out: Option<f32>,
}

/// One loaded expression companion.
#[derive(Debug, Clone, PartialEq)]
pub struct Expression {
    pub name: String,
    pub file: String,
    pub document: Value,
}

/// A whole model set, loaded and ready to evaluate.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The model directory the set was loaded from.
    pub dir: PathBuf,
    pub moc3: Moc3,
    /// Texture paths, relative to `dir`, in model3 order.
    pub textures: Vec<String>,
    /// The physics3 document, when the model references one.
    pub physics: Option<Value>,
    /// The physics3 document's raw text, kept because the
    /// Cubism runtime's numeric parser does not round the
    /// way standard JSON parsers do — bit-parity physics
    /// parses the text (see `physics::PhysicsRig::
    /// from_json_text`).
    pub physics_text: Option<String>,
    pub motions: Vec<Motion>,
    pub expressions: Vec<Expression>,
    pub eye_blink: Vec<String>,
    pub lip_sync: Vec<String>,
}

fn read_json(path: &Path, what: &str) -> Result<Value> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        Live2dError::new(
            "io",
            format!("cannot read {what} {}: {error}", path.display()),
        )
    })?;
    Ok(serde_json::from_str(&text)?)
}

impl Model {
    /// Load the model set in `dir`: the directory must hold
    /// exactly one `*.model3.json`, whose references name the
    /// moc3, textures, and companions inside the directory.
    pub fn load_dir(dir: &Path) -> Result<Model> {
        let mut model3_path: Option<PathBuf> = None;
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".model3.json"))
            {
                if model3_path.is_some() {
                    return Err(Live2dError::invalid_model(format!(
                        "model directory {} holds more than one .model3.json",
                        dir.display()
                    )));
                }
                model3_path = Some(path);
            }
        }
        let model3_path = model3_path.ok_or_else(|| {
            Live2dError::invalid_model(format!(
                "model directory {} holds no .model3.json",
                dir.display()
            ))
        })?;
        let document = read_json(&model3_path, "model3.json")?;
        Self::load_with_model3(dir, &document)
    }

    /// Load a model set from a directory and an already-parsed
    /// model3 document (the runtime bin uses this when the
    /// document came from somewhere else; tests use it too).
    pub fn load_with_model3(dir: &Path, document: &Value) -> Result<Model> {
        let refs = document
            .get("FileReferences")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                Live2dError::invalid_model("model3.json carries no FileReferences object")
            })?;
        let moc_name = refs
            .get("Moc")
            .and_then(Value::as_str)
            .ok_or_else(|| Live2dError::invalid_model("model3.json names no Moc file"))?;
        let moc_bytes = std::fs::read(dir.join(moc_name)).map_err(|error| {
            Live2dError::new(
                "io",
                format!("cannot read moc3 {}: {error}", dir.join(moc_name).display()),
            )
        })?;
        let moc3 = Moc3::parse(&moc_bytes)?;
        let textures = match refs.get("Textures") {
            Some(value) => value
                .as_array()
                .ok_or_else(|| Live2dError::invalid_model("model3.json Textures is not an array"))?
                .iter()
                .map(|item| {
                    item.as_str().map(str::to_string).ok_or_else(|| {
                        Live2dError::invalid_model("model3.json Textures holds a non-string")
                    })
                })
                .collect::<Result<Vec<_>>>()?,
            None => Vec::new(),
        };
        let (physics, physics_text) = match refs.get("Physics").and_then(Value::as_str) {
            Some(file) => {
                let path = dir.join(file);
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    Live2dError::new(
                        "io",
                        format!("cannot read physics3.json {}: {error}", path.display()),
                    )
                })?;
                let document = serde_json::from_str(&text)?;
                (Some(document), Some(text))
            }
            None => (None, None),
        };
        let mut motions = Vec::new();
        if let Some(groups) = refs.get("Motions").and_then(Value::as_object) {
            for (group, entries) in groups {
                let entries = entries.as_array().ok_or_else(|| {
                    Live2dError::invalid_model("model3.json Motions group is not an array")
                })?;
                for entry in entries {
                    let file = entry.get("File").and_then(Value::as_str).ok_or_else(|| {
                        Live2dError::invalid_model("model3.json motion entry names no File")
                    })?;
                    let fade = |key: &str| {
                        entry
                            .get(key)
                            .and_then(Value::as_f64)
                            .map(|value| value as f32)
                    };
                    motions.push(Motion {
                        group: group.clone(),
                        file: file.to_string(),
                        document: read_json(&dir.join(file), "motion3.json")?,
                        fade_in: fade("FadeInTime"),
                        fade_out: fade("FadeOutTime"),
                    });
                }
            }
        }
        let mut expressions = Vec::new();
        if let Some(entries) = refs.get("Expressions").and_then(Value::as_array) {
            for entry in entries {
                let name = entry.get("Name").and_then(Value::as_str).ok_or_else(|| {
                    Live2dError::invalid_model("model3.json expression entry names no Name")
                })?;
                let file = entry.get("File").and_then(Value::as_str).ok_or_else(|| {
                    Live2dError::invalid_model("model3.json expression entry names no File")
                })?;
                expressions.push(Expression {
                    name: name.to_string(),
                    file: file.to_string(),
                    document: read_json(&dir.join(file), "exp3.json")?,
                });
            }
        }
        let (mut eye_blink, mut lip_sync) = (Vec::new(), Vec::new());
        if let Some(groups) = document.get("Groups").and_then(Value::as_array) {
            for group in groups {
                let ids = group
                    .get("Ids")
                    .and_then(Value::as_array)
                    .map(|ids| {
                        ids.iter()
                            .filter_map(|id| id.as_str().map(str::to_string))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                match group.get("Name").and_then(Value::as_str) {
                    Some("EyeBlink") => eye_blink = ids,
                    Some("LipSync") => lip_sync = ids,
                    _ => {}
                }
            }
        }
        Ok(Model {
            dir: dir.to_path_buf(),
            moc3,
            textures,
            physics,
            physics_text,
            motions,
            expressions,
            eye_blink,
            lip_sync,
        })
    }

    /// The model's physics rig, parsed from the raw
    /// document text so its constants carry the Cubism
    /// runtime's parsed bits; `None` when the model
    /// references no physics3 document.
    pub fn physics_rig(&self) -> Option<Result<crate::physics::PhysicsRig>> {
        match (&self.physics_text, &self.physics) {
            (Some(text), _) => Some(crate::physics::PhysicsRig::from_json_text(text)),
            (None, Some(document)) => Some(crate::physics::PhysicsRig::from_json(document)),
            (None, None) => None,
        }
    }

    /// Supply binding keys from the model set's authoring
    /// spec (for files written before keys were emitted into
    /// the binary). A spec binding supplies keys for a model
    /// binding when parameter index, drawable target, and key
    /// count all match; the number of bindings supplied is
    /// returned. Keys already in the file are never replaced.
    pub fn supply_keys_from_spec(&mut self, spec: &crate::spec::Spec) -> usize {
        let mut supplied = 0;
        for binding in self.moc3.bindings.iter_mut() {
            if binding.keys.is_some() {
                continue;
            }
            let Some(spec_binding) = spec.bindings.iter().find(|candidate| {
                candidate.parameter == binding.parameter
                    && candidate.drawable as i32 == binding.target
                    && candidate.keys.len() == binding.key_count
            }) else {
                continue;
            };
            // The estate convention also requires the keyform
            // begin to be the drawable's own.
            let Some(drawable) = self
                .moc3
                .drawables
                .get(usize::try_from(binding.target).unwrap_or(usize::MAX))
            else {
                continue;
            };
            if binding.keyform_begin as usize != drawable.keyform_begin {
                continue;
            }
            binding.keys = Some(spec_binding.keys.clone());
            supplied += 1;
        }
        supplied
    }
}
