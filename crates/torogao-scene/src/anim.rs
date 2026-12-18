//! Godot-model animation playback: animation libraries bound
//! to a live tree, and an [`AnimPlayer`] that samples
//! node-path property tracks into the tree.
//!
//! The model follows the source format's semantics as the
//! extracted corpus exercises them: value tracks (continuous /
//! discrete update, nearest / linear / cubic interpolation),
//! method tracks (fired as events when playback crosses their
//! keys), animation tracks (a request to play an animation on
//! another player, delivered as an event), and the three loop
//! modes. Audio and blend-shape tracks are parsed and carried
//! but not sampled — this core has no audio device and no
//! blend-shape surface; the record names that remainder.
//!
//! Playback is deterministic: the same dt sequence against the
//! same tree yields the same property values and the same
//! event stream, bit for bit.

use std::collections::BTreeMap;

use crate::registry::Registry;
use crate::scene::{AnimationDef, ResourceRef, SceneDef, TrackKind, TrackKeys};
use crate::tree::{NodeId, SceneError, SceneTree};
use crate::value::Value;

/// Something playback asks the host to do.
#[derive(Clone, Debug, PartialEq)]
pub enum AnimEvent {
    /// A method track key was crossed: call `method` on
    /// `node` with `args`.
    MethodCall {
        node: NodeId,
        method: String,
        args: Vec<Value>,
    },
    /// A non-looping animation reached its end.
    Finished { name: String },
    /// An animation track key was crossed: the AnimationPlayer
    /// at `player` should play `name`.
    PlayRequested { player: NodeId, name: String },
}

/// A bound animation player: libraries resolved, ready to
/// play against the tree it was bound from.
#[derive(Clone, Debug)]
pub struct AnimPlayer {
    node: NodeId,
    root: NodeId,
    /// Library name ("" is the default library) -> animation
    /// name -> definition.
    libraries: BTreeMap<String, BTreeMap<String, AnimationDef>>,
    autoplay: Option<String>,
    current: Option<String>,
    current_def: Option<AnimationDef>,
    time: f64,
    playing: bool,
    paused: bool,
    speed: f64,
    direction: f64,
    events: Vec<AnimEvent>,
}

impl AnimPlayer {
    /// Bind the AnimationPlayer at `node` in `tree`: resolve
    /// its root node, its libraries (sub-resources of
    /// `scene_def`, or ext-resources through `registry`), and
    /// its autoplay. A library entry that cannot be resolved
    /// is a bind error — never a silent skip.
    pub fn bind(
        tree: &SceneTree,
        registry: &Registry,
        scene_def: &SceneDef,
        node: NodeId,
    ) -> Result<AnimPlayer, SceneError> {
        let node_ref = tree.node(node).ok_or_else(|| SceneError::NodeNotFound {
            path: format!("#{node}"),
        })?;
        // Resource references in this node's properties belong
        // to the definition that declared the node — inside an
        // instanced subtree that is the inner scene's
        // definition, not the instantiated root's. The passed
        // definition stays as the fallback (an instance root's
        // override properties are written in the outer
        // definition's context).
        let owner_def = tree.def_for_node(node).unwrap_or(scene_def);
        let root_path = node_ref
            .props
            .get("root_node")
            .and_then(|v| match v {
                Value::NodePath(p) => Some(p.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "..".to_owned());
        let root = tree
            .get_node_from(node, &root_path)
            .ok_or(SceneError::NodeNotFound { path: root_path })?;
        let mut libraries: BTreeMap<String, BTreeMap<String, AnimationDef>> = BTreeMap::new();
        let prop_keys: Vec<String> = node_ref.props.keys().cloned().collect();
        for key in prop_keys {
            let Some(lib_name) = key.strip_prefix("libraries/") else {
                continue;
            };
            let value = node_ref.props.get(&key).cloned();
            let resolved = match &value {
                Some(v) => resolve_with_fallback(owner_def, scene_def, registry, v)?,
                None => BTreeMap::new(),
            };
            libraries.insert(lib_name.to_string(), resolved);
        }
        // The current Godot 4 form: a single `libraries`
        // dictionary property mapping library names to
        // AnimationLibrary resources (the corpus carries both
        // this and the per-name `libraries/<name>` form).
        if let Some(Value::Dict(entries)) = node_ref.props.get("libraries") {
            for (key, value) in entries.clone() {
                let Some(lib_name) = key.as_str() else {
                    continue;
                };
                let resolved = resolve_with_fallback(owner_def, scene_def, registry, &value)?;
                libraries.insert(lib_name.to_string(), resolved);
            }
        }
        let autoplay = node_ref
            .props
            .get("autoplay")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        // The node's own speed_scale property is the player's
        // starting speed (the corpus writes it, e.g. 1.15).
        let speed = node_ref
            .props
            .get("speed_scale")
            .and_then(Value::as_f64)
            .filter(|s| *s > 0.0)
            .unwrap_or(1.0);
        Ok(AnimPlayer {
            node,
            root,
            libraries,
            autoplay,
            current: None,
            current_def: None,
            time: 0.0,
            playing: false,
            paused: false,
            speed,
            direction: 1.0,
            events: Vec::new(),
        })
    }

    pub fn node(&self) -> NodeId {
        self.node
    }

    pub fn root_node(&self) -> NodeId {
        self.root
    }

    pub fn autoplay(&self) -> Option<&str> {
        self.autoplay.as_deref()
    }

    /// Every animation name bound, as `library/name` (the
    /// default library's names are unqualified).
    pub fn animation_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (lib, anims) in &self.libraries {
            for name in anims.keys() {
                if lib.is_empty() {
                    out.push(name.clone());
                } else {
                    out.push(format!("{lib}/{name}"));
                }
            }
        }
        out
    }

    fn lookup(&self, name: &str) -> Option<&AnimationDef> {
        if let Some((lib, anim)) = name.split_once('/') {
            return self.libraries.get(lib)?.get(anim);
        }
        self.libraries.get("")?.get(name)
    }

    /// Start playing `name` from its beginning. An unknown
    /// name is an error, never a silent no-op.
    pub fn play(&mut self, name: &str) -> Result<(), SceneError> {
        let def = self
            .lookup(name)
            .cloned()
            .ok_or_else(|| SceneError::Animation {
                message: format!("unknown animation {name:?}"),
            })?;
        self.current = Some(name.to_string());
        self.current_def = Some(def);
        self.time = 0.0;
        self.direction = 1.0;
        self.playing = true;
        self.paused = false;
        Ok(())
    }

    /// Play the autoplay animation, when one is set.
    pub fn play_autoplay(&mut self) -> Result<bool, SceneError> {
        match self.autoplay.clone() {
            Some(name) => {
                self.play(&name)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.paused = false;
        self.time = 0.0;
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed;
    }

    /// The current playback speed (the node's `speed_scale`
    /// at bind time, or as set since).
    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn is_playing(&self) -> bool {
        self.playing && !self.paused
    }

    pub fn current_animation(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    /// Seek to `time` and, when `update` is set, sample the
    /// current animation into the tree at that position.
    pub fn seek(&mut self, tree: &mut SceneTree, time: f64, update: bool) {
        let Some(def) = self.current_def.clone() else {
            return;
        };
        self.time = time.clamp(0.0, def.length.max(0.0));
        if update {
            self.sample(tree, &def, self.time);
        }
    }

    /// Advance playback by `dt` seconds, sampling value tracks
    /// into the tree and queueing method/animation-track events.
    /// Drain events with [`AnimPlayer::take_events`].
    pub fn advance(&mut self, tree: &mut SceneTree, dt: f64) {
        if !self.playing || self.paused {
            return;
        }
        let Some(def) = self.current_def.clone() else {
            return;
        };
        let length = def.length.max(0.0);
        let prev = self.time;
        let mut next = prev + dt * self.speed * self.direction;
        let mut finished = false;
        if length <= 0.0 {
            next = 0.0;
            finished = true;
        } else {
            match def.loop_mode {
                2 => {
                    // Wrap.
                    let wrapped = next.rem_euclid(length);
                    self.fire_crossed(tree, &def, prev, length, true);
                    self.fire_crossed(tree, &def, 0.0, wrapped, false);
                    next = wrapped;
                }
                1 => {
                    // Ping-pong.
                    let period = 2.0 * length;
                    let mut phase = next.rem_euclid(period);
                    if phase > length {
                        phase = period - phase;
                        self.direction = -self.direction;
                    }
                    self.fire_crossed(tree, &def, prev, phase, false);
                    next = phase;
                }
                _ => {
                    if next >= length {
                        next = length;
                        finished = true;
                    }
                    if next < 0.0 {
                        next = 0.0;
                        finished = true;
                    }
                    self.fire_crossed(tree, &def, prev, next, true);
                }
            }
        }
        self.time = next;
        self.sample(tree, &def, next);
        if finished {
            self.playing = false;
            if let Some(name) = self.current.clone() {
                self.events.push(AnimEvent::Finished { name });
            }
        }
    }

    /// Fire method/animation track keys with times in
    /// (from, to] — or [from, to] when `inclusive_start` — in
    /// track order, then key order.
    fn fire_crossed(
        &mut self,
        tree: &SceneTree,
        def: &AnimationDef,
        from: f64,
        to: f64,
        inclusive_end: bool,
    ) {
        for track in &def.tracks {
            if !track.enabled {
                continue;
            }
            let TrackKeys::Timed { times, values, .. } = &track.keys else {
                continue;
            };
            for (i, key_time) in times.iter().enumerate() {
                let crossed = if inclusive_end {
                    *key_time > from && *key_time <= to
                } else {
                    *key_time > from && *key_time < to
                };
                if !crossed {
                    continue;
                }
                let Some(value) = values.get(i) else { continue };
                match track.kind {
                    TrackKind::Method => {
                        let Some((node, _, _)) = self.resolve_track(tree, &track.path) else {
                            continue;
                        };
                        let method = value
                            .dict_get("method")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let args = match value.dict_get("args") {
                            Some(Value::Array(items)) => items.clone(),
                            _ => Vec::new(),
                        };
                        self.events.push(AnimEvent::MethodCall {
                            node,
                            method,
                            args,
                        });
                    }
                    TrackKind::Animation => {
                        let Some((node, _, _)) = self.resolve_track(tree, &track.path) else {
                            continue;
                        };
                        if let Some(name) = value.as_str() {
                            self.events.push(AnimEvent::PlayRequested {
                                player: node,
                                name: name.to_string(),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Resolve a track path against the player's root node:
    /// (target node, property, sub-property).
    fn resolve_track(
        &self,
        tree: &SceneTree,
        path: &str,
    ) -> Option<(NodeId, String, Option<String>)> {
        let (node_part, prop_part) = match path.split_once(':') {
            Some((n, p)) => (n, p),
            None => (path, ""),
        };
        let node = if node_part.is_empty() || node_part == "." {
            Some(self.root)
        } else {
            tree.get_node_from(self.root, node_part)
        }?;
        let (property, sub) = match prop_part.split_once(':') {
            Some((p, s)) => (p.to_string(), Some(s.to_string())),
            None => (prop_part.to_string(), None),
        };
        Some((node, property, sub))
    }

    /// Sample every value/bezier track at `time` and write the
    /// results into the tree.
    fn sample(&mut self, tree: &mut SceneTree, def: &AnimationDef, time: f64) {
        for track in &def.tracks {
            if !track.enabled {
                continue;
            }
            let value = match track.kind {
                TrackKind::Value => sample_timed(track, time),
                TrackKind::Bezier => sample_bezier(track, time),
                _ => None,
            };
            let Some(value) = value else { continue };
            let Some((node, property, sub)) = self.resolve_track(tree, &track.path) else {
                continue;
            };
            if property.is_empty() {
                continue;
            }
            // A missing target property is not an error at
            // sample time: scenes routinely animate properties
            // the core does not model. A missing target NODE is
            // skipped by resolve_track above; bind-time checks
            // live in validate().
            let _ = tree.set_prop_path(node, &property, sub.as_deref(), value);
        }
    }

    /// Check every track's target node resolves. Returns the
    /// list of unresolvable track paths (empty when all bind).
    pub fn validate(&self, tree: &SceneTree) -> Vec<String> {
        let mut bad = Vec::new();
        if let Some(def) = &self.current_def {
            for track in &def.tracks {
                if self.resolve_track(tree, &track.path).is_none() {
                    bad.push(track.path.clone());
                }
            }
        }
        bad
    }

    /// Drain the queued events.
    pub fn take_events(&mut self) -> Vec<AnimEvent> {
        std::mem::take(&mut self.events)
    }
}

/// Resolve a library reference against the node's own
/// definition first, then the caller's definition: a player
/// declared inside an instanced scene references its own
/// scene's resources, while an instance root's override
/// properties reference the outer scene's. The first
/// definition's error is the one reported when both fail.
fn resolve_with_fallback(
    owner_def: &SceneDef,
    fallback_def: &SceneDef,
    registry: &Registry,
    value: &Value,
) -> Result<BTreeMap<String, AnimationDef>, SceneError> {
    match resolve_library(owner_def, registry, value) {
        Ok(resolved) => Ok(resolved),
        Err(first) => {
            if owner_def == fallback_def {
                return Err(first);
            }
            match resolve_library(fallback_def, registry, value) {
                Ok(resolved) => Ok(resolved),
                Err(_) => Err(first),
            }
        }
    }
}

/// Resolve one library reference (a SubResource or ExtResource
/// pointing at an AnimationLibrary) into its animation map.
fn resolve_library(
    scene_def: &SceneDef,
    registry: &Registry,
    value: &Value,
) -> Result<BTreeMap<String, AnimationDef>, SceneError> {
    // A library's SubResource entries resolve against the
    // definition that owns the library: the scene definition
    // for an in-scene library, the resource itself for a
    // standalone `.tres` library.
    let (entries, owner_resource) = match value {
        Value::SubResource(id) => (
            scene_def
                .animation_library(id)
                .ok_or_else(|| SceneError::Animation {
                    message: format!("library sub-resource {id} is not an AnimationLibrary"),
                })?,
            None,
        ),
        Value::ExtResource(id) => {
            let ext = scene_def
                .ext_resource(id)
                .ok_or_else(|| SceneError::Animation {
                    message: format!("library ext_resource {id} unknown"),
                })?;
            let path = ext.path.clone().ok_or_else(|| SceneError::Animation {
                message: format!("library ext_resource {id} has no path"),
            })?;
            let resource = registry
                .resource(&path)
                .ok_or(SceneError::ResourceMissing { path: path.clone() })?;
            let entries = resource.animation_library().ok_or_else(|| {
                SceneError::Animation {
                    message: format!("resource {path} is not an AnimationLibrary"),
                }
            })?;
            (entries, Some(resource.clone()))
        }
        other => {
            return Err(SceneError::Animation {
                message: format!("library reference has unsupported value {other:?}"),
            })
        }
    };
    let mut resolved = BTreeMap::new();
    for (anim_name, r) in entries {
        let def = match (&r, &owner_resource) {
            (ResourceRef::Sub(id), Some(resource)) => resource
                .animation_sub(id)
                .ok_or_else(|| SceneError::Animation {
                    message: format!("library entry sub-resource {id} is not an Animation"),
                })?,
            _ => resolve_animation(scene_def, registry, &r)?,
        };
        resolved.insert(anim_name, def);
    }
    Ok(resolved)
}

/// Resolve one animation reference from a library's entries.
fn resolve_animation(
    scene_def: &SceneDef,
    registry: &Registry,
    r: &ResourceRef,
) -> Result<AnimationDef, SceneError> {
    match r {
        ResourceRef::Sub(id) => scene_def
            .animation(id)
            .ok_or_else(|| SceneError::Animation {
                message: format!("library entry sub-resource {id} is not an Animation"),
            }),
        ResourceRef::Ext(id) => {
            let ext = scene_def
                .ext_resource(id)
                .ok_or_else(|| SceneError::Animation {
                    message: format!("library entry ext_resource {id} unknown"),
                })?;
            let path = ext.path.clone().ok_or_else(|| SceneError::Animation {
                message: format!("library entry ext_resource {id} has no path"),
            })?;
            let resource = registry
                .resource(&path)
                .ok_or_else(|| SceneError::ResourceMissing { path: path.clone() })?;
            resource
                .as_animation()
                .ok_or_else(|| SceneError::Animation {
                    message: format!("resource {path} is not an Animation"),
                })
        }
    }
}

/// Sample a timed (value) track at `time`.
fn sample_timed(track: &crate::scene::TrackDef, time: f64) -> Option<Value> {
    let TrackKeys::Timed {
        times,
        transitions,
        update,
        values,
    } = &track.keys
    else {
        return None;
    };
    if times.is_empty() || values.is_empty() {
        return None;
    }
    let n = times.len().min(values.len());
    if time <= times[0] {
        return Some(values[0].clone());
    }
    if time >= times[n - 1] {
        return Some(values[n - 1].clone());
    }
    // The segment [i, i+1] containing time.
    let mut i = 0;
    while i + 1 < n && times[i + 1] <= time {
        i += 1;
    }
    if *update == 1 || track.interp == 0 {
        // Discrete update or nearest interpolation.
        return Some(values[i].clone());
    }
    let span = times[i + 1] - times[i];
    if span <= 0.0 {
        return Some(values[i + 1].clone());
    }
    let mut w = (time - times[i]) / span;
    let transition = transitions.get(i).copied().unwrap_or(1.0);
    if transition != 1.0 && transition > 0.0 {
        w = w.powf(transition);
    }
    match track.interp {
        2 => Some(cubic_sample(values, i, w)),
        _ => Some(values[i].interpolate(&values[i + 1], w)),
    }
}

/// Cubic (Catmull-Rom) sampling over the key values, for the
/// shapes the corpus animates; other shapes fall back to
/// linear interpolation.
fn cubic_sample(values: &[Value], i: usize, w: f64) -> Value {
    let p1 = &values[i];
    let p2 = &values[i + 1];
    let p0 = if i == 0 { p1 } else { &values[i - 1] };
    let p3 = if i + 2 < values.len() {
        &values[i + 2]
    } else {
        p2
    };
    let catmull = |a: f64, b: f64, c: f64, d: f64| -> f64 {
        0.5 * ((2.0 * b)
            + (-a + c) * w
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * w * w
            + (-a + 3.0 * b - 3.0 * c + d) * w * w * w)
    };
    match (p0, p1, p2, p3) {
        (Value::Float(a), Value::Float(b), Value::Float(c), Value::Float(d)) => {
            Value::Float(catmull(*a, *b, *c, *d))
        }
        (
            Value::Vector2(a),
            Value::Vector2(b),
            Value::Vector2(c),
            Value::Vector2(d),
        ) => Value::Vector2(crate::value::Vec2 {
            x: catmull(a.x, b.x, c.x, d.x),
            y: catmull(a.y, b.y, c.y, d.y),
        }),
        (
            Value::Colour(a),
            Value::Colour(b),
            Value::Colour(c),
            Value::Colour(d),
        ) => Value::Colour(crate::value::Colour {
            r: catmull(a.r, b.r, c.r, d.r),
            g: catmull(a.g, b.g, c.g, d.g),
            b: catmull(a.b, b.b, c.b, d.b),
            a: catmull(a.a, b.a, c.a, d.a),
        }),
        _ => p1.interpolate(p2, w),
    }
}

/// Sample a bezier track at `time`. The stored layout —
/// verified against the estate corpus (PlatformLayer.tres) —
/// is a parallel `times` array plus five floats per point:
/// value, in-handle x, in-handle y, out-handle x, out-handle
/// y. Sampling solves the cubic Bezier in (time, value) space
/// between the surrounding points: control points
/// (t0 + out_x, v0 + out_y) and (t1 + in_x, v1 + in_y); the
/// curve parameter is found by bisection on the time
/// component (bounded, 40 iterations), then the value
/// component is read at that parameter.
fn sample_bezier(track: &crate::scene::TrackDef, time: f64) -> Option<Value> {
    let TrackKeys::Bezier { times, points } = &track.keys else {
        return None;
    };
    let stride = 5usize;
    let count = points.len() / stride;
    if count == 0 || times.is_empty() {
        return None;
    }
    let n = count.min(times.len());
    // Point i: (value, in_x, in_y, out_x, out_y).
    let point = |i: usize| -> (f64, f64, f64, f64, f64) {
        let o = i * stride;
        (
            points[o],
            points[o + 1],
            points[o + 2],
            points[o + 3],
            points[o + 4],
        )
    };
    if time <= times[0] {
        return Some(Value::Float(point(0).0));
    }
    if time >= times[n - 1] {
        return Some(Value::Float(point(n - 1).0));
    }
    let mut i = 0;
    while i + 1 < n && times[i + 1] <= time {
        i += 1;
    }
    let (v0, _, _, out_x0, out_y0) = point(i);
    let (v1, in_x1, in_y1, _, _) = point(i + 1);
    let (t0, t1) = (times[i], times[i + 1]);
    let cubic = |u: f64, a: f64, b: f64, c: f64, d: f64| -> f64 {
        let w = 1.0 - u;
        w * w * w * a + 3.0 * w * w * u * b + 3.0 * w * u * u * c + u * u * u * d
    };
    let (cx1, cy1) = (t0 + out_x0, v0 + out_y0);
    let (cx2, cy2) = (t1 + in_x1, v1 + in_y1);
    let mut lo = 0.0f64;
    let mut hi = 1.0f64;
    let mut u = 0.5f64;
    for _ in 0..40 {
        u = (lo + hi) / 2.0;
        let x = cubic(u, t0, cx1, cx2, t1);
        if x < time {
            lo = u;
        } else {
            hi = u;
        }
    }
    Some(Value::Float(cubic(u, v0, cy1, cy2, v1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;
    use crate::scene::define;
    use crate::text::parse;

    const SCENE: &str = "[gd_scene format=3]\n\n[sub_resource type=\"Animation\" id=\"Animation_a\"]\nresource_name = \"move\"\nlength = 1.0\ntracks/0/type = \"value\"\ntracks/0/path = NodePath(\"Box:position\")\ntracks/0/interp = 1\ntracks/0/keys = {\n\"times\": PackedFloat32Array(0, 1),\n\"transitions\": PackedFloat32Array(1, 1),\n\"update\": 0,\n\"values\": [Vector2(0, 0), Vector2(10, 0)]\n}\ntracks/1/type = \"method\"\ntracks/1/path = NodePath(\"Box\")\ntracks/1/keys = {\n\"times\": PackedFloat32Array(0.5),\n\"transitions\": PackedFloat32Array(1),\n\"values\": [{\"args\": [], \"method\": &\"Ping\"}]\n}\n\n[sub_resource type=\"AnimationLibrary\" id=\"AnimationLibrary_a\"]\n_data = {\n\"move\": SubResource(\"Animation_a\")\n}\n\n[node name=\"Root\" type=\"Node2D\"]\n\n[node name=\"Box\" type=\"Node2D\" parent=\".\"]\nposition = Vector2(0, 0)\n\n[node name=\"Player\" type=\"AnimationPlayer\" parent=\".\"]\nlibraries/ = SubResource(\"AnimationLibrary_a\")\nautoplay = &\"move\"\n";

    fn bound_player() -> (SceneTree, AnimPlayer) {
        let raw = parse(SCENE).expect("parse");
        let crate::scene::FileDef::Scene(def) = define(&raw).expect("define") else {
            panic!("scene")
        };
        let registry = Registry::new();
        let mut tree = SceneTree::new();
        tree.instantiate(&def, &registry).expect("instantiate");
        let player_node = tree.get_node("Player").expect("player node");
        let player = AnimPlayer::bind(&tree, &registry, &def, player_node).expect("bind");
        (tree, player)
    }

    #[test]
    fn autoplay_plays_and_interpolates() {
        let (mut tree, mut player) = bound_player();
        assert!(player.play_autoplay().expect("autoplay"));
        player.advance(&mut tree, 0.5);
        let box_node = tree.get_node("Box").expect("box");
        assert_eq!(
            tree.get_prop(box_node, "position"),
            Some(&Value::Vector2(crate::value::Vec2 { x: 5.0, y: 0.0 }))
        );
        // The method key at t=0.5 fired.
        let events = player.take_events();
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], AnimEvent::MethodCall { ref method, .. } if method == "Ping"));
    }

    #[test]
    fn non_looping_animation_finishes() {
        let (mut tree, mut player) = bound_player();
        player.play("move").expect("play");
        player.advance(&mut tree, 2.0);
        assert!(!player.is_playing());
        let events = player.take_events();
        assert!(
            events.iter().any(|e| matches!(e, AnimEvent::Finished { .. })),
            "events: {events:?}"
        );
    }

    #[test]
    fn unknown_animation_is_an_error() {
        let (_tree, mut player) = bound_player();
        assert!(player.play("nope").is_err());
    }

    #[test]
    fn dict_form_libraries_bind_and_play() {
        // The current Godot 4 written form: one `libraries`
        // dictionary property instead of `libraries/<name>`.
        let text = SCENE.replace(
            "libraries/ = SubResource(\"AnimationLibrary_a\")",
            "libraries = {\n&\"\": SubResource(\"AnimationLibrary_a\")\n}",
        );
        let raw = parse(&text).expect("parse");
        let crate::scene::FileDef::Scene(def) = define(&raw).expect("define") else {
            panic!("scene")
        };
        let registry = Registry::new();
        let mut tree = SceneTree::new();
        tree.instantiate(&def, &registry).expect("instantiate");
        let player_node = tree.get_node("Player").expect("player node");
        let mut player = AnimPlayer::bind(&tree, &registry, &def, player_node).expect("bind");
        assert!(player.play_autoplay().expect("autoplay"));
        player.advance(&mut tree, 0.5);
        let box_node = tree.get_node("Box").expect("box");
        assert_eq!(
            tree.get_prop(box_node, "position"),
            Some(&Value::Vector2(crate::value::Vec2 { x: 5.0, y: 0.0 }))
        );
    }

    #[test]
    fn standalone_library_tres_resolves_its_own_sub_resources() {
        // A library living in its own .tres: its _data entries
        // point at the .tres file's own sub-resources, which
        // resolve against the resource, not the scene.
        let lib_text = "[gd_resource type=\"AnimationLibrary\" format=3]\n\n[sub_resource type=\"Animation\" id=\"Animation_a\"]\nlength = 1.0\ntracks/0/type = \"value\"\ntracks/0/path = NodePath(\"Box:position\")\ntracks/0/interp = 1\ntracks/0/keys = {\n\"times\": PackedFloat32Array(0, 1),\n\"transitions\": PackedFloat32Array(1, 1),\n\"update\": 0,\n\"values\": [Vector2(0, 0), Vector2(4, 0)]\n}\n\n[resource]\n_data = {\n\"move\": SubResource(\"Animation_a\")\n}\n";
        let crate::scene::FileDef::Resource(lib) =
            define(&parse(lib_text).expect("parse lib")).expect("define lib")
        else {
            panic!("resource")
        };
        let scene_text = "[gd_scene format=3]\n\n[ext_resource type=\"AnimationLibrary\" path=\"res://lib.tres\" id=\"9\"]\n\n[node name=\"Root\" type=\"Node2D\"]\n\n[node name=\"Box\" type=\"Node2D\" parent=\".\"]\nposition = Vector2(0, 0)\n\n[node name=\"Player\" type=\"AnimationPlayer\" parent=\".\"]\nlibraries/ = ExtResource(\"9\")\nautoplay = &\"move\"\n";
        let crate::scene::FileDef::Scene(def) =
            define(&parse(scene_text).expect("parse scene")).expect("define scene")
        else {
            panic!("scene")
        };
        let mut registry = Registry::new();
        registry.insert_resource("res://lib.tres", lib);
        let mut tree = SceneTree::new();
        tree.instantiate(&def, &registry).expect("instantiate");
        let player_node = tree.get_node("Player").expect("player node");
        let mut player = AnimPlayer::bind(&tree, &registry, &def, player_node).expect("bind");
        assert!(player.play_autoplay().expect("autoplay"));
        player.advance(&mut tree, 0.5);
        let box_node = tree.get_node("Box").expect("box");
        assert_eq!(
            tree.get_prop(box_node, "position"),
            Some(&Value::Vector2(crate::value::Vec2 { x: 2.0, y: 0.0 }))
        );
    }

    #[test]
    fn speed_scale_property_sets_the_players_speed() {
        let text = SCENE.replace(
            "autoplay = &\"move\"",
            "autoplay = &\"move\"\nspeed_scale = 2.0",
        );
        let raw = parse(&text).expect("parse");
        let crate::scene::FileDef::Scene(def) = define(&raw).expect("define") else {
            panic!("scene")
        };
        let registry = Registry::new();
        let mut tree = SceneTree::new();
        tree.instantiate(&def, &registry).expect("instantiate");
        let player_node = tree.get_node("Player").expect("player node");
        let mut player = AnimPlayer::bind(&tree, &registry, &def, player_node).expect("bind");
        assert_eq!(player.speed(), 2.0);
        assert!(player.play_autoplay().expect("autoplay"));
        player.advance(&mut tree, 0.25);
        // 0.25 s at 2x speed samples t=0.5: halfway to (10, 0).
        let box_node = tree.get_node("Box").expect("box");
        assert_eq!(
            tree.get_prop(box_node, "position"),
            Some(&Value::Vector2(crate::value::Vec2 { x: 5.0, y: 0.0 }))
        );
    }

    #[test]
    fn seek_samples_without_playing() {
        let (mut tree, mut player) = bound_player();
        player.play("move").expect("play");
        player.set_paused(true);
        player.seek(&mut tree, 0.25, true);
        let box_node = tree.get_node("Box").expect("box");
        assert_eq!(
            tree.get_prop(box_node, "position"),
            Some(&Value::Vector2(crate::value::Vec2 { x: 2.5, y: 0.0 }))
        );
    }
}
