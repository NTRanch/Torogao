//! The canonical162 rig document (`retarget/canonical162.json`):
//! hierarchy + rest pose, parsed from JSON with bounded validation.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{Quat, Result, V3, invalid};

/// One hierarchy entry: joint name and parent name (None at the root).
#[derive(Debug, Clone)]
pub struct HierarchyEntry {
    pub name: String,
    pub parent: Option<String>,
}

/// The rig: rest positions/quaternions per joint plus the hierarchy.
#[derive(Debug, Clone)]
pub struct Rig {
    pub hierarchy: Vec<HierarchyEntry>,
    pub rest_pos: BTreeMap<String, V3>,
    pub rest_quat: BTreeMap<String, Quat>,
    pub hierarchy_sha256: String,
}

fn as_v3(v: &Value) -> Result<V3> {
    let a = v
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| crate::MocapError::Invalid("expected a 3-element array".to_string()))?;
    let mut out = [0.0; 3];
    for (i, cell) in out.iter_mut().enumerate() {
        *cell = a[i]
            .as_f64()
            .ok_or_else(|| crate::MocapError::Invalid("non-numeric vector".to_string()))?;
    }
    Ok(out)
}

fn as_quat(v: &Value) -> Result<Quat> {
    let a = v
        .as_array()
        .filter(|a| a.len() == 4)
        .ok_or_else(|| crate::MocapError::Invalid("expected a 4-element array".to_string()))?;
    let mut out = [0.0; 4];
    for (i, cell) in out.iter_mut().enumerate() {
        *cell = a[i]
            .as_f64()
            .ok_or_else(|| crate::MocapError::Invalid("non-numeric quat".to_string()))?;
    }
    Ok(out)
}

impl Rig {
    /// Parse and validate a rig document.
    pub fn from_json(doc: &Value) -> Result<Rig> {
        let hierarchy_json = doc
            .get("hierarchy")
            .and_then(Value::as_array)
            .ok_or_else(|| crate::MocapError::Invalid("rig.hierarchy missing".to_string()))?;
        if hierarchy_json.len() > 4096 {
            return invalid("rig hierarchy exceeds 4096 joints");
        }
        let mut hierarchy = Vec::with_capacity(hierarchy_json.len());
        for h in hierarchy_json {
            let name = h
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| crate::MocapError::Invalid("hierarchy name missing".to_string()))?
                .to_string();
            let parent = match h.get("parent") {
                Some(Value::Null) | None => None,
                Some(Value::String(s)) => Some(s.clone()),
                _ => return invalid("hierarchy parent must be a string or null"),
            };
            hierarchy.push(HierarchyEntry { name, parent });
        }
        let rest = doc
            .get("rest")
            .and_then(Value::as_object)
            .ok_or_else(|| crate::MocapError::Invalid("rig.rest missing".to_string()))?;
        let mut rest_pos = BTreeMap::new();
        let mut rest_quat = BTreeMap::new();
        for (name, d) in rest {
            let pos = d
                .get("pos")
                .ok_or_else(|| crate::MocapError::Invalid("rest pos missing".to_string()))?;
            let quat = d
                .get("quat_xyzw")
                .ok_or_else(|| crate::MocapError::Invalid("rest quat missing".to_string()))?;
            rest_pos.insert(name.clone(), as_v3(pos)?);
            rest_quat.insert(name.clone(), as_quat(quat)?);
        }
        let hierarchy_sha256 = doc
            .get("hierarchy_sha256")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Ok(Rig {
            hierarchy,
            rest_pos,
            rest_quat,
            hierarchy_sha256,
        })
    }

    /// Parent name of a joint, per the hierarchy.
    pub fn parent_of(&self, name: &str) -> Option<&str> {
        self.hierarchy
            .iter()
            .find(|h| h.name == name)
            .and_then(|h| h.parent.as_deref())
    }
}
