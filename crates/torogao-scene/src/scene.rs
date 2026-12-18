//! Semantic definitions built from a parsed text resource: the
//! scene definition (nodes, resources, connections), standalone
//! resources, and the animation model (animations, tracks,
//! libraries) that the runtime consumes.
//!
//! Building a definition never guesses: a section whose shape
//! the format requires but the file does not provide is a named
//! [`DefineError`].

use crate::text::{RawFile, RawSection};
use crate::value::Value;

/// A definition-building failure.
#[derive(Clone, Debug, PartialEq)]
pub struct DefineError {
    pub message: String,
}

impl std::fmt::Display for DefineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for DefineError {}

fn err(message: impl Into<String>) -> DefineError {
    DefineError {
        message: message.into(),
    }
}

/// An external resource reference: `path` is the `res://` path
/// the file points at, when it declares one.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtResourceDef {
    pub id: String,
    pub type_name: String,
    pub path: Option<String>,
    pub uid: Option<String>,
}

/// A sub-resource defined inside the file.
#[derive(Clone, Debug, PartialEq)]
pub struct SubResourceDef {
    pub id: String,
    pub type_name: String,
    pub props: Vec<(String, Value)>,
}

impl SubResourceDef {
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

/// One node of a scene definition.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeDef {
    pub name: String,
    /// The node's type; absent when the node instances another
    /// scene and inherits its root type.
    pub type_name: Option<String>,
    /// Parent path as written (`.` for the root's children);
    /// `None` for the scene root itself.
    pub parent: Option<String>,
    /// The ext-resource id of the instanced scene, when this
    /// node instances one.
    pub instance: Option<String>,
    pub groups: Vec<String>,
    pub props: Vec<(String, Value)>,
    pub line: usize,
}

impl NodeDef {
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

/// One `[connection]` entry: a signal wired in the scene file.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionDef {
    pub signal: String,
    pub from: String,
    pub to: String,
    pub method: String,
    pub flags: i64,
    pub binds: Vec<Value>,
}

/// A scene definition: everything a `.tscn` declares.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneDef {
    pub uid: Option<String>,
    pub ext_resources: Vec<ExtResourceDef>,
    pub sub_resources: Vec<SubResourceDef>,
    pub nodes: Vec<NodeDef>,
    pub connections: Vec<ConnectionDef>,
}

impl SceneDef {
    pub fn ext_resource(&self, id: &str) -> Option<&ExtResourceDef> {
        self.ext_resources.iter().find(|r| r.id == id)
    }

    pub fn sub_resource(&self, id: &str) -> Option<&SubResourceDef> {
        self.sub_resources.iter().find(|r| r.id == id)
    }

    /// The animation carried by sub-resource `id`, when that
    /// sub-resource is an Animation.
    pub fn animation(&self, id: &str) -> Option<AnimationDef> {
        let sub = self.sub_resource(id)?;
        if sub.type_name != "Animation" {
            return None;
        }
        Some(animation_from_props(&sub.props))
    }

    /// The animation library carried by sub-resource `id`:
    /// (animation name, resource reference) pairs, where the
    /// reference is a sub-resource or ext-resource id.
    pub fn animation_library(&self, id: &str) -> Option<Vec<(String, ResourceRef)>> {
        let sub = self.sub_resource(id)?;
        if sub.type_name != "AnimationLibrary" {
            return None;
        }
        Some(library_entries(&sub.props))
    }
}

/// A reference to a resource by id, tagged by which resource
/// table it indexes.
#[derive(Clone, Debug, PartialEq)]
pub enum ResourceRef {
    Sub(String),
    Ext(String),
}

/// A standalone resource (a `.tres` file's `[resource]` body).
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceDef {
    pub type_name: String,
    pub props: Vec<(String, Value)>,
    /// Sub-resources defined in the same file. A standalone
    /// AnimationLibrary `.tres` references its animations as
    /// its own sub-resources; without them the library's
    /// entries cannot resolve.
    pub sub_resources: Vec<SubResourceDef>,
}

impl ResourceDef {
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// This resource as an animation, when it is one.
    pub fn as_animation(&self) -> Option<AnimationDef> {
        if self.type_name != "Animation" {
            return None;
        }
        Some(animation_from_props(&self.props))
    }

    /// This resource as an animation library, when it is one:
    /// (animation name, resource reference) pairs.
    pub fn animation_library(&self) -> Option<Vec<(String, ResourceRef)>> {
        if self.type_name != "AnimationLibrary" {
            return None;
        }
        Some(library_entries(&self.props))
    }

    /// One of this file's own sub-resources as an animation,
    /// by id — the resolution target for a standalone
    /// library's SubResource entries.
    pub fn animation_sub(&self, id: &str) -> Option<AnimationDef> {
        let sub = self.sub_resources.iter().find(|s| s.id == id)?;
        if sub.type_name != "Animation" {
            return None;
        }
        Some(animation_from_props(&sub.props))
    }
}

/// What a parsed file defines.
#[derive(Clone, Debug, PartialEq)]
pub enum FileDef {
    Scene(SceneDef),
    Resource(ResourceDef),
}

/// Build the semantic definition for a parsed file.
pub fn define(raw: &RawFile) -> Result<FileDef, DefineError> {
    match raw.kind.as_str() {
        "gd_scene" => Ok(FileDef::Scene(define_scene(raw)?)),
        "gd_resource" => Ok(FileDef::Resource(define_resource(raw)?)),
        other => Err(err(format!("unsupported file kind {other:?}"))),
    }
}

fn define_scene(raw: &RawFile) -> Result<SceneDef, DefineError> {
    let mut def = SceneDef {
        uid: None,
        ext_resources: Vec::new(),
        sub_resources: Vec::new(),
        nodes: Vec::new(),
        connections: Vec::new(),
    };
    for section in &raw.sections {
        match section.kind.as_str() {
            "gd_scene" => {
                def.uid = section
                    .attr("uid")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
            "ext_resource" => {
                let id = section
                    .attr("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| err("ext_resource section without an id"))?
                    .to_string();
                let type_name = section
                    .attr("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                def.ext_resources.push(ExtResourceDef {
                    id,
                    type_name,
                    path: section
                        .attr("path")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    uid: section
                        .attr("uid")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                });
            }
            "sub_resource" => {
                let id = section
                    .attr("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| err("sub_resource section without an id"))?
                    .to_string();
                let type_name = section
                    .attr("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                def.sub_resources.push(SubResourceDef {
                    id,
                    type_name,
                    props: section.props.clone(),
                });
            }
            "node" => {
                def.nodes.push(define_node(section)?);
            }
            "connection" => {
                def.connections.push(define_connection(section)?);
            }
            // `editable` sections and any other kinds carry no
            // runtime semantics for this core; they are kept in
            // the raw parse and skipped here, by design.
            _ => {}
        }
    }
    if def.nodes.is_empty() {
        return Err(err("scene declares no nodes"));
    }
    Ok(def)
}

fn define_node(section: &RawSection) -> Result<NodeDef, DefineError> {
    let name = section
        .attr("name")
        .and_then(Value::as_str)
        .ok_or_else(|| err("node section without a name"))?
        .to_string();
    let instance = match section.attr("instance") {
        Some(Value::ExtResource(id)) => Some(id.clone()),
        Some(other) => {
            return Err(err(format!(
                "node {name:?}: instance is not an ExtResource: {other:?}"
            )));
        }
        None => None,
    };
    let groups = match section.attr("groups") {
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                match item.as_str() {
                    Some(s) => out.push(s.to_string()),
                    None => return Err(err(format!("node {name:?}: group is not a string"))),
                }
            }
            out
        }
        _ => Vec::new(),
    };
    Ok(NodeDef {
        name,
        type_name: section
            .attr("type")
            .and_then(Value::as_str)
            .map(str::to_string),
        parent: section
            .attr("parent")
            .and_then(Value::as_str)
            .map(str::to_string),
        instance,
        groups,
        props: section.props.clone(),
        line: section.line,
    })
}

fn define_connection(section: &RawSection) -> Result<ConnectionDef, DefineError> {
    let need = |key: &str| -> Result<String, DefineError> {
        section
            .attr(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| err(format!("connection section without {key}")))
    };
    let binds = match section.attr("binds") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    Ok(ConnectionDef {
        signal: need("signal")?,
        from: need("from")?,
        to: need("to")?,
        method: need("method")?,
        flags: section.attr("flags").and_then(Value::as_f64).unwrap_or(0.0) as i64,
        binds,
    })
}

fn define_resource(raw: &RawFile) -> Result<ResourceDef, DefineError> {
    let header = &raw.sections[0];
    let type_name = header
        .attr("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    // A .tres may define sub-resources before its [resource]
    // body; the body is the section of kind "resource". When the
    // file has no such section, the header's own type with no
    // properties is the whole definition.
    let props = raw
        .sections
        .iter()
        .find(|s| s.kind == "resource")
        .map(|s| s.props.clone())
        .unwrap_or_default();
    let mut sub_resources = Vec::new();
    for section in &raw.sections {
        if section.kind != "sub_resource" {
            continue;
        }
        let Some(id) = section.attr("id").and_then(Value::as_str) else {
            continue;
        };
        let sub_type = section
            .attr("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        sub_resources.push(SubResourceDef {
            id: id.to_string(),
            type_name: sub_type,
            props: section.props.clone(),
        });
    }
    Ok(ResourceDef {
        type_name,
        props,
        sub_resources,
    })
}

/// Animation-library `_data` entries: a dictionary mapping
/// animation names to resource references.
fn library_entries(props: &[(String, Value)]) -> Vec<(String, ResourceRef)> {
    let mut out = Vec::new();
    let data = props.iter().find(|(k, _)| k == "_data").map(|(_, v)| v);
    if let Some(Value::Dict(entries)) = data {
        for (key, value) in entries {
            let Some(name) = key.as_str() else { continue };
            match value {
                Value::SubResource(id) => {
                    out.push((name.to_string(), ResourceRef::Sub(id.clone())))
                }
                Value::ExtResource(id) => {
                    out.push((name.to_string(), ResourceRef::Ext(id.clone())))
                }
                _ => {}
            }
        }
    }
    out
}

/// The kind of an animation track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Value,
    Method,
    Animation,
    Bezier,
    Audio,
    BlendShape,
    Unknown,
}

/// The keys of one track.
#[derive(Clone, Debug, PartialEq)]
pub enum TrackKeys {
    /// Timed keys: parallel times / transitions / values, plus
    /// the update mode (0 continuous, 1 discrete, 2 capture).
    Timed {
        times: Vec<f64>,
        transitions: Vec<f64>,
        update: i64,
        values: Vec<Value>,
    },
    /// Bezier keys: key times in a parallel array, and five
    /// floats per point — value, in-handle x, in-handle y,
    /// out-handle x, out-handle y (the layout verified against
    /// the estate corpus: PlatformLayer.tres, whose bezier
    /// tracks carry times (0, 1) beside 5-float points).
    Bezier { times: Vec<f64>, points: Vec<f64> },
    /// A track with no keys dictionary the core understands.
    Empty,
}

/// One animation track.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackDef {
    pub kind: TrackKind,
    /// The node-path-with-property the track drives, as written
    /// (e.g. `Top/Sprite:modulate`, `.:position`).
    pub path: String,
    /// Interpolation: 0 nearest, 1 linear, 2 cubic.
    pub interp: i64,
    pub loop_wrap: bool,
    pub enabled: bool,
    pub keys: TrackKeys,
}

/// An animation: length, loop mode, and tracks.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationDef {
    pub name: String,
    pub length: f64,
    /// Loop mode: 0 none, 1 ping-pong, 2 wrap.
    pub loop_mode: i64,
    pub step: f64,
    pub tracks: Vec<TrackDef>,
}

/// Build an animation from a property list (a sub-resource's or
/// a standalone resource's properties).
pub fn animation_from_props(props: &[(String, Value)]) -> AnimationDef {
    let get = |key: &str| props.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let mut indices: Vec<usize> = Vec::new();
    for (key, _) in props {
        if let Some(rest) = key.strip_prefix("tracks/") {
            if let Some(num) = rest.split('/').next() {
                if let Ok(n) = num.parse::<usize>() {
                    if !indices.contains(&n) {
                        indices.push(n);
                    }
                }
            }
        }
    }
    indices.sort_unstable();
    let mut tracks = Vec::new();
    for n in indices {
        tracks.push(track_from_props(props, n));
    }
    AnimationDef {
        name: get("resource_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        length: get("length").and_then(Value::as_f64).unwrap_or(1.0),
        loop_mode: get("loop_mode").and_then(Value::as_f64).unwrap_or(0.0) as i64,
        step: get("step").and_then(Value::as_f64).unwrap_or(0.0),
        tracks,
    }
}

fn track_from_props(props: &[(String, Value)], n: usize) -> TrackDef {
    let prefix = format!("tracks/{n}/");
    let get = |suffix: &str| {
        let key = format!("{prefix}{suffix}");
        props.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    };
    let kind = match get("type").and_then(Value::as_str) {
        Some("value") => TrackKind::Value,
        Some("method") => TrackKind::Method,
        Some("animation") => TrackKind::Animation,
        Some("bezier") => TrackKind::Bezier,
        Some("audio") => TrackKind::Audio,
        Some("blend_shape") => TrackKind::BlendShape,
        _ => TrackKind::Unknown,
    };
    let keys = match get("keys") {
        Some(value) => track_keys(Some(value), kind),
        None => TrackKeys::Empty,
    };
    TrackDef {
        kind,
        path: match get("path") {
            Some(Value::NodePath(p)) => p.clone(),
            Some(Value::Str(p)) => p.clone(),
            _ => String::new(),
        },
        interp: get("interp").and_then(Value::as_f64).unwrap_or(1.0) as i64,
        loop_wrap: matches!(get("loop_wrap"), Some(Value::Bool(true))),
        enabled: !matches!(get("enabled"), Some(Value::Bool(false))),
        keys,
    }
}

fn track_keys(keys: Option<&Value>, kind: TrackKind) -> TrackKeys {
    let Some(keys) = keys else {
        return TrackKeys::Empty;
    };
    if kind == TrackKind::Bezier {
        let times = match keys.dict_get("times") {
            Some(Value::PackedFloat32Array(t)) => t.clone(),
            _ => Vec::new(),
        };
        return match keys.dict_get("points") {
            Some(Value::PackedFloat32Array(points)) => TrackKeys::Bezier {
                times,
                points: points.clone(),
            },
            _ => TrackKeys::Empty,
        };
    }
    let times = match keys.dict_get("times") {
        Some(Value::PackedFloat32Array(t)) => t.clone(),
        _ => Vec::new(),
    };
    let transitions = match keys.dict_get("transitions") {
        Some(Value::PackedFloat32Array(t)) => t.clone(),
        _ => Vec::new(),
    };
    let update = keys
        .dict_get("update")
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as i64;
    let values = match keys.dict_get("values") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    TrackKeys::Timed {
        times,
        transitions,
        update,
        values,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::parse;

    #[test]
    fn defines_a_scene_with_an_animation() {
        let text = "[gd_scene format=3]\n\n[sub_resource type=\"Animation\" id=\"Animation_a\"]\nresource_name = \"idle\"\nlength = 2.0\nloop_mode = 2\ntracks/0/type = \"value\"\ntracks/0/path = NodePath(\".:position\")\ntracks/0/keys = {\n\"times\": PackedFloat32Array(0, 1),\n\"transitions\": PackedFloat32Array(1, 1),\n\"update\": 0,\n\"values\": [Vector2(0, 0), Vector2(4, 0)]\n}\n\n[node name=\"Root\" type=\"Node2D\"]\n";
        let raw = parse(text).expect("parse");
        let FileDef::Scene(def) = define(&raw).expect("define") else {
            panic!("expected a scene")
        };
        let anim = def.animation("Animation_a").expect("animation");
        assert_eq!(anim.name, "idle");
        assert_eq!(anim.length, 2.0);
        assert_eq!(anim.loop_mode, 2);
        assert_eq!(anim.tracks.len(), 1);
        assert_eq!(anim.tracks[0].kind, TrackKind::Value);
    }

    #[test]
    fn scene_without_nodes_is_refused() {
        let raw = parse("[gd_scene format=3]\n").expect("parse");
        assert!(define(&raw).is_err());
    }
}
