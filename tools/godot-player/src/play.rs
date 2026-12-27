//! The deterministic headless stepper.
//!
//! Loads a title's main scene from its packs and steps the node
//! lifecycle at a fixed 60 Hz: `enter_tree` in tree order, `ready`
//! in reverse order, then per frame the two engine behaviours the
//! scene data itself schedules — autostart **Timer** countdowns
//! (emitting `timeout`) and autoplay **AnimationPlayer** value
//! tracks (applying keyframed property values). When an
//! engine-emitted signal has declared connections, the trace
//! records the dispatch and stops at the script boundary: the
//! method call is *not* executed (GDScript execution is a named
//! non-goal of this route).
//!
//! The checkpoint is the first frame carrying an
//! engine-scheduled event after `ready`, or the frame budget's
//! end, stated as such. The state hash (FNV-1a 64) covers the
//! full trace plus a canonical snapshot of every node's final
//! properties; a twin run must reproduce it byte-for-byte.

use crate::ecfg;
use crate::pck::{Pack, Vfs};
use crate::scene::{Node, ResRef, Scene, SubResource};
use crate::variant::Variant;
use crate::{rsrc, tscn};

pub const DT: f64 = 1.0 / 60.0;
pub const DEFAULT_FRAME_BUDGET: u32 = 3600;
pub const EXPAND_DEPTH_MAX: usize = 32;

#[derive(Debug)]
pub struct PlayOutcome {
    pub main_scene: String,
    pub project_name: Option<String>,
    pub node_count: usize,
    pub connection_count: usize,
    pub checkpoint_frame: u32,
    pub checkpoint_reason: String,
    pub trace: Vec<String>,
    pub state_hash: String,
}

struct Host {
    bytes: Vec<u8>,
}

/// One loaded title: packs over their host bytes, plus the merged
/// virtual filesystem.
struct Title {
    hosts: Vec<Host>,
    vfs: Vfs,
}

impl Title {
    fn open(hosts: Vec<(String, Vec<u8>)>) -> Result<Title, String> {
        let mut packs = Vec::new();
        let mut host_objs = Vec::new();
        for (label, bytes) in hosts {
            let pack = if bytes.starts_with(b"GDPC") {
                Pack::load(&bytes, &label)?
            } else {
                Pack::load_host(&bytes, &label)?
            };
            packs.push(pack);
            host_objs.push(Host { bytes });
        }
        Ok(Title {
            vfs: Vfs::new(packs),
            hosts: host_objs,
        })
    }

    fn payload(&self, pack_idx: usize, entry: &crate::pck::Entry) -> Result<&[u8], String> {
        let host = &self.hosts[pack_idx];
        self.vfs.packs[pack_idx].payload(&host.bytes, entry)
    }

    fn find_project_binary(&self) -> Option<(usize, &crate::pck::Entry)> {
        // Prefer the shallowest path (the pack root's own).
        let mut best: Option<(usize, &crate::pck::Entry)> = None;
        for (i, e) in self.vfs.find_suffix("project.binary") {
            let depth = e.path.matches('/').count();
            let replace = match best {
                None => true,
                Some((_, be)) => depth < be.path.matches('/').count(),
            };
            if replace {
                best = Some((i, e));
            }
        }
        best
    }

    /// Resolve a `res://` path to the pack entry that carries it:
    /// directly, by prefix-stripped match, or through a `.remap`
    /// entry (the engine's exported-form redirection).
    fn resolve_entry(&self, res_path: &str) -> Option<(usize, &crate::pck::Entry)> {
        let bare = res_path.strip_prefix("res://").unwrap_or(res_path);
        for candidate in [res_path.to_string(), bare.to_string()] {
            if let Some(found) = self.vfs.find(&candidate) {
                return Some(found);
            }
        }
        // .remap: the entry `<path>.remap` holds `path="res://…"`
        // naming the exported form.
        for remap_name in [format!("{res_path}.remap"), format!("{bare}.remap")] {
            if let Some((pi, entry)) = self.vfs.find(&remap_name)
                && let Ok(text) = self.payload(pi, entry)
            {
                let text = String::from_utf8_lossy(text);
                for line in text.lines() {
                    let line = line.trim();
                    if let Some(rest) = line.strip_prefix("path=") {
                        let target = rest.trim().trim_matches('"');
                        let tbare = target.strip_prefix("res://").unwrap_or(target);
                        for cand in [target.to_string(), tbare.to_string()] {
                            if let Some(found) = self.vfs.find(&cand) {
                                return Some(found);
                            }
                        }
                    }
                }
            }
        }
        None
    }

    /// Load the scene at a `res://` path (either scene dialect).
    fn load_scene(&self, res_path: &str) -> Result<Scene, String> {
        let (pi, entry) = self
            .resolve_entry(res_path)
            .ok_or_else(|| format!("scene {res_path} not found in any pack"))?;
        let bytes = self.payload(pi, entry)?;
        if bytes.starts_with(b"RSRC") || bytes.starts_with(b"RSCC") {
            let doc = rsrc::parse(bytes)?;
            crate::scene::from_packed_scene(&doc, res_path)
        } else {
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|_| format!("scene {res_path} is neither RSRC nor UTF-8 text"))?;
            tscn::parse(&text, res_path)
        }
    }

    /// Load an external resource (for Animation / AnimationLibrary
    /// references that leave the scene file).
    fn load_resource(&self, res_path: &str) -> Result<SubResource, String> {
        let (pi, entry) = self
            .resolve_entry(res_path)
            .ok_or_else(|| format!("resource {res_path} not found in any pack"))?;
        let bytes = self.payload(pi, entry)?;
        if bytes.starts_with(b"RSRC") || bytes.starts_with(b"RSCC") {
            let doc = rsrc::parse(bytes)?;
            let res = doc
                .resources
                .into_iter()
                .next()
                .ok_or_else(|| format!("resource {res_path} holds no resource"))?;
            Ok(SubResource {
                class: res.class,
                properties: res.properties,
            })
        } else {
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|_| format!("resource {res_path} is not UTF-8 text"))?;
            tscn::parse_resource(&text)
        }
    }
}

/// Expand instanced child scenes into one unified scene: grafted
/// nodes bring their sub/external resource tables with them,
/// indices remapped, so the stepper sees a single table set.
fn expand(
    title: &Title,
    scene: Scene,
    depth: usize,
    stack: &mut Vec<String>,
) -> Result<Scene, String> {
    if depth > EXPAND_DEPTH_MAX {
        return Err(format!(
            "scene instancing deeper than {EXPAND_DEPTH_MAX} at {}",
            scene.source_path
        ));
    }
    let mut scene = scene;
    expand_one(title, &mut scene, &[], depth, stack)?;
    resolve_detached(title, &mut scene, depth, stack)?;
    Ok(scene)
}

/// Resolve a scene's detached records (editable-instance edits)
/// against the expanded tree. A record with a class or instance
/// is an addition under its parent path; a record with neither is
/// a property override of the node at parent/name. Placement of
/// one record can unblock deeper ones, so the pass runs to a
/// fixpoint; anything left is named, never dropped.
fn resolve_detached(
    title: &Title,
    scene: &mut Scene,
    depth: usize,
    stack: &mut Vec<String>,
) -> Result<(), String> {
    let mut pending = std::mem::take(&mut scene.detached);
    while !pending.is_empty() {
        let mut progress = false;
        let mut rest = Vec::new();
        for record in pending {
            let parent_path = record.parent_path.clone();
            if scene.root.find(&parent_path).is_none() {
                rest.push(record);
                continue;
            }
            let is_addition = record.node.class.is_some() || record.node.instance.is_some();
            if is_addition {
                let parent = find_mut(&mut scene.root, &parent_path).unwrap();
                parent.children.push(record.node);
                progress = true;
            } else {
                let target_path = if parent_path == "." {
                    record.node.name.clone()
                } else {
                    format!("{parent_path}/{}", record.node.name)
                };
                match find_mut(&mut scene.root, &target_path) {
                    Some(target) => {
                        for (k, v) in record.node.properties {
                            match target.properties.iter_mut().find(|(pk, _)| *pk == k) {
                                Some((_, pv)) => *pv = v,
                                None => target.properties.push((k, v)),
                            }
                        }
                        progress = true;
                    }
                    None => rest.push(record),
                }
            }
        }
        pending = rest;
        if !progress {
            break;
        }
    }
    if !pending.is_empty() {
        let first = &pending[0];
        return Err(format!(
            "{} detached node record(s) never resolved (first: '{}' under '{}' in {})",
            pending.len(),
            first.node.name,
            first.parent_path,
            scene.source_path
        ));
    }
    // Additions may themselves instance scenes: run one more
    // expansion pass over the whole tree (already-expanded nodes
    // no longer carry instance references, so it is a no-op for
    // them).
    expand_one(title, scene, &[], depth, stack)?;
    Ok(())
}

fn node_at_mut<'a>(node: &'a mut Node, path: &[usize]) -> Option<&'a mut Node> {
    let mut cur = node;
    for &i in path {
        cur = cur.children.get_mut(i)?;
    }
    Some(cur)
}

/// Expand one node (by index path): if it instances a scene,
/// replace it with the expanded child scene's root, carrying the
/// instancing node's name, property overrides and declared
/// children. Then recurse into all children.
fn expand_one(
    title: &Title,
    scene: &mut Scene,
    path: &[usize],
    depth: usize,
    stack: &mut Vec<String>,
) -> Result<(), String> {
    let (instance, name) = {
        let node = node_at_mut(&mut scene.root, path).ok_or("expansion path out of range")?;
        (node.instance.clone(), node.name.clone())
    };
    // Resolve the instanced scene, from an external resource or
    // from a PackedScene sub-resource of the same file.
    let child_scene: Option<Scene> = match &instance {
        Some(ResRef::Ext(ext_idx)) => {
            let (class, res_path) = scene
                .ext_resources
                .get(*ext_idx)
                .cloned()
                .ok_or_else(|| format!("instance reference Ext({ext_idx}) out of range"))?;
            let is_scene =
                class == "PackedScene" || res_path.ends_with(".tscn") || res_path.ends_with(".scn");
            if is_scene {
                if stack.contains(&res_path) {
                    return Err(format!("scene instancing cycle: {} revisited", res_path));
                }
                let child = title.load_scene(&res_path)?;
                stack.push(res_path.clone());
                let expanded = expand(title, child, depth + 1, stack)?;
                stack.pop();
                Some(expanded)
            } else {
                None
            }
        }
        Some(ResRef::Sub(sub_idx)) => {
            let sub = scene
                .sub_resources
                .get(*sub_idx)
                .ok_or_else(|| format!("instance reference Sub({sub_idx}) out of range"))?;
            if sub.class == "PackedScene" {
                let bundled = sub
                    .get("_bundled")
                    .ok_or("PackedScene sub-resource has no _bundled property")?
                    .clone();
                let child = crate::scene::from_bundled(
                    &bundled,
                    scene.ext_resources.clone(),
                    scene.sub_resources.clone(),
                    &scene.source_path,
                )?;
                Some(expand(title, child, depth + 1, stack)?)
            } else {
                None
            }
        }
        None => None,
    };
    if let Some(child) = child_scene {
        // The graft point's name path in the parent, for
        // re-rooting the child scene's declared connections.
        let graft_path = name_path(&scene.root, path);
        // Merge the child's resource tables into the parent's,
        // remapping references in the child's root subtree and
        // in the child's own sub-resources.
        let ext_offset = scene.ext_resources.len();
        let sub_offset = scene.sub_resources.len();
        let mut new_root = child.root;
        remap_refs_node(&mut new_root, ext_offset, sub_offset);
        let mut child_subs = child.sub_resources;
        for sub in &mut child_subs {
            for (_, v) in &mut sub.properties {
                remap_refs(v, ext_offset, sub_offset);
            }
        }
        scene.ext_resources.extend(child.ext_resources);
        scene.sub_resources.extend(child_subs);
        // The child scene's connections re-root at the graft
        // point: its "." becomes the graft path, its "A/B"
        // becomes "<graft>/A/B".
        for conn in child.connections {
            let re = |p: &str| -> String {
                if p == "." {
                    graft_path.clone()
                } else if graft_path == "." {
                    p.to_string()
                } else {
                    format!("{graft_path}/{p}")
                }
            };
            scene.connections.push(crate::scene::Connection {
                signal: conn.signal,
                from_path: re(&conn.from_path),
                to_path: re(&conn.to_path),
                method: conn.method,
                flags: conn.flags,
                binds: conn.binds,
                unbinds: conn.unbinds,
            });
        }
        // Graft: the instancing node's overrides and children
        // apply onto the child's root.
        let node = node_at_mut(&mut scene.root, path).unwrap();
        let overrides = std::mem::take(&mut node.properties);
        let declared_children = std::mem::take(&mut node.children);
        let mut grafted = new_root;
        grafted.name = name;
        for (k, v) in overrides {
            match grafted.properties.iter_mut().find(|(pk, _)| *pk == k) {
                Some((_, pv)) => *pv = v,
                None => grafted.properties.push((k, v)),
            }
        }
        // Declared children graft under the instance root — with
        // one exception: a declared child carrying neither class
        // nor instance whose name matches an interior child is an
        // override of that interior node, not a new sibling.
        for child in declared_children {
            if child.class.is_none()
                && child.instance.is_none()
                && let Some(existing) = grafted.children.iter_mut().find(|c| c.name == child.name)
            {
                for (k, v) in child.properties {
                    match existing.properties.iter_mut().find(|(pk, _)| *pk == k) {
                        Some((_, pv)) => *pv = v,
                        None => existing.properties.push((k, v)),
                    }
                }
                existing.children.extend(child.children);
                continue;
            }
            grafted.children.push(child);
        }
        *node = grafted;
    }
    // Recurse into children.
    let child_count = node_at_mut(&mut scene.root, path)
        .map(|n| n.children.len())
        .unwrap_or(0);
    for i in 0..child_count {
        let mut child_path = path.to_vec();
        child_path.push(i);
        expand_one(title, scene, &child_path, depth, stack)?;
    }
    Ok(())
}

/// The name path ("A/B") of the node at an index path, for
/// re-rooting grafted connections. Root is ".".
fn name_path(root: &Node, index_path: &[usize]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = root;
    for &i in index_path {
        match cur.children.get(i) {
            Some(child) => {
                parts.push(child.name.clone());
                cur = child;
            }
            None => return ".".to_string(),
        }
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn remap_refs(v: &mut Variant, ext_offset: usize, sub_offset: usize) {
    match v {
        Variant::ObjectExternalIndex(i) => *i += ext_offset,
        Variant::ObjectInternal(i) => *i += sub_offset,
        Variant::Array(items) => {
            for it in items {
                remap_refs(it, ext_offset, sub_offset);
            }
        }
        Variant::Dict(pairs) => {
            for (k, val) in pairs {
                remap_refs(k, ext_offset, sub_offset);
                remap_refs(val, ext_offset, sub_offset);
            }
        }
        _ => {}
    }
}

fn remap_refs_node(node: &mut Node, ext_offset: usize, sub_offset: usize) {
    for (_, v) in &mut node.properties {
        remap_refs(v, ext_offset, sub_offset);
    }
    match &mut node.instance {
        Some(ResRef::Ext(i)) => *i += ext_offset,
        Some(ResRef::Sub(i)) => *i += sub_offset,
        None => {}
    }
    for child in &mut node.children {
        remap_refs_node(child, ext_offset, sub_offset);
    }
}

// ---------------------------------------------------------------------
// The stepper
// ---------------------------------------------------------------------

struct TimerState {
    path: String,
    wait_time: f64,
    one_shot: bool,
    time_left: f64,
    active: bool,
}

struct AnimState {
    player_path: String,
    name: String,
    length: f64,
    loop_mode: i64, // 0 none, 1 linear, 2 pingpong
    position: f64,
    direction: f64,
    steps: u32,
    finished: bool,
    /// (target path, property, keys) per value track.
    tracks: Vec<Track>,
    /// Method tracks: engine-scheduled script calls. The call
    /// times are data; the bodies are script and never execute.
    method_tracks: Vec<MethodTrack>,
}

struct MethodTrack {
    target_path: String,
    /// (time, method, rendered args) per key, in file order.
    keys: Vec<(f64, String, String)>,
    fired: Vec<bool>,
}

struct Track {
    target_path: String,
    property: String,
    subname: Option<String>,
    interp: i64,
    update: i64,
    times: Vec<f64>,
    values: Vec<Variant>,
}

fn fnv1a(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Play the main scene of the title held in `hosts` (label, bytes)
/// pairs — one per pack file or host executable.
pub fn play(hosts: Vec<(String, Vec<u8>)>, frame_budget: u32) -> Result<PlayOutcome, String> {
    let title = Title::open(hosts)?;
    let (pi, entry) = title
        .find_project_binary()
        .ok_or("no project.binary in any pack: cannot determine the main scene")?;
    let engine_major = title.vfs.packs[pi].engine[0];
    let settings = ecfg::parse_project_binary(title.payload(pi, entry)?, engine_major);
    let project_name = settings
        .get("application/config/name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let main_setting = settings
        .main_scene()
        .ok_or_else(|| {
            format!(
                "project.binary carries no application/run/main_scene (walk class: {})",
                settings.class
            )
        })?
        .to_string();
    let main_res = if let Some(uid_body) = main_setting.strip_prefix("uid://") {
        let id = ecfg::uid_text_to_id(uid_body)?;
        let mut resolved = None;
        for (ci, centry) in title.vfs.find_suffix("uid_cache.bin") {
            let cache = ecfg::parse_uid_cache(title.payload(ci, centry)?)?;
            if let Some((_, path)) = cache.iter().find(|(cid, _)| *cid == id) {
                resolved = Some(path.clone());
                break;
            }
        }
        resolved.ok_or_else(|| {
            format!("main scene {main_setting} not found in any pack's uid_cache.bin")
        })?
    } else {
        main_setting.clone()
    };
    let scene = title.load_scene(&main_res)?;
    let mut stack = vec![main_res.clone()];
    let scene = expand(&title, scene, 0, &mut stack)?;
    Ok(step(&title, scene, main_res, project_name, frame_budget))
}

fn step(
    title: &Title,
    mut scene: Scene,
    main_res: String,
    project_name: Option<String>,
    frame_budget: u32,
) -> PlayOutcome {
    let mut trace: Vec<String> = Vec::new();
    trace.push(format!(
        "scene {} nodes={} connections={}",
        main_res,
        scene.node_count(),
        scene.connections.len()
    ));
    // Lifecycle: enter_tree pre-order, ready post-order.
    let mut enter_order: Vec<String> = Vec::new();
    collect_enter(&scene.root, ".", &mut enter_order);
    for path in &enter_order {
        let node = scene.root.find(path).unwrap();
        let kind = match (&node.class, &node.instance) {
            (Some(c), _) => c.clone(),
            (None, Some(ResRef::Ext(i))) => scene
                .ext_resources
                .get(*i)
                .map(|(_, p)| format!("instance({p})"))
                .unwrap_or_else(|| "instance(?)".to_string()),
            _ => "Node".to_string(),
        };
        trace.push(format!("enter {path} {kind}"));
    }
    let mut ready_order: Vec<String> = Vec::new();
    collect_ready(&scene.root, ".", &mut ready_order);
    for path in &ready_order {
        trace.push(format!("ready {path}"));
    }

    // Collect timers and animation players.
    let mut timers: Vec<TimerState> = Vec::new();
    let mut anims: Vec<AnimState> = Vec::new();
    let paths = scene.root.paths();
    for path in &paths {
        let node = scene.root.find(path).unwrap();
        if node.class.as_deref() == Some("Timer") {
            let wait_time = node
                .get("wait_time")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0);
            let one_shot = node
                .get("one_shot")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let autostart = node
                .get("autostart")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if autostart && wait_time > 0.0 {
                timers.push(TimerState {
                    path: path.clone(),
                    wait_time,
                    one_shot,
                    time_left: wait_time,
                    active: true,
                });
            }
        }
        if node.class.as_deref() == Some("AnimationPlayer")
            && let Some(anim) = build_anim_state(title, &scene, node, path)
        {
            anims.push(anim);
        }
    }

    let mut checkpoint: Option<(u32, String)> = None;
    let mut frame = 0u32;
    while frame < frame_budget {
        frame += 1;
        let mut events: Vec<String> = Vec::new();
        // Checkpoint events are the engine-scheduled ones: a
        // Timer timeout, an autoplay animation finishing, or a
        // method-track key reaching its call time (the point
        // where script takes over). Animation property
        // applications are trace content, not checkpoint events.
        let mut checkpoint_event = false;
        // Timers.
        for t in timers.iter_mut() {
            if !t.active {
                continue;
            }
            t.time_left -= DT;
            if t.time_left <= 0.0 {
                checkpoint_event = true;
                events.push(format!("frame {frame} timeout {}", t.path));
                for conn in scene
                    .connections
                    .iter()
                    .filter(|c| c.from_path == t.path && c.signal == "timeout")
                {
                    events.push(format!(
                        "frame {frame} signal {}:timeout -> {}:{} [script boundary: not executed]",
                        conn.from_path, conn.to_path, conn.method
                    ));
                }
                if t.one_shot {
                    t.active = false;
                } else {
                    t.time_left += t.wait_time;
                }
            }
        }
        // Animations.
        for a in anims.iter_mut() {
            if a.finished {
                continue;
            }
            let prev_position = a.position;
            a.position += DT * a.direction;
            let mut finished_now = false;
            let mut wrapped = false;
            if a.direction > 0.0 && a.position >= a.length {
                match a.loop_mode {
                    1 => {
                        a.position %= a.length.max(f64::EPSILON);
                        wrapped = true;
                    }
                    2 => {
                        a.position = a.length - (a.position - a.length);
                        a.direction = -1.0;
                    }
                    _ => {
                        a.position = a.length;
                        finished_now = true;
                    }
                }
            } else if a.direction < 0.0 && a.position <= 0.0 {
                if a.loop_mode == 2 {
                    a.position = -a.position;
                    a.direction = 1.0;
                } else {
                    a.position = 0.0;
                    finished_now = true;
                }
            }
            // Method tracks: fire keys crossed this frame. The
            // dispatch is recorded; the method body is script
            // and does not execute.
            if wrapped {
                for mt in a.method_tracks.iter_mut() {
                    for f in mt.fired.iter_mut() {
                        *f = false;
                    }
                }
            }
            // On the first step, keys at t=0 also fire (the
            // engine dispatches them when playback starts).
            let (lo, hi) = if prev_position <= a.position {
                (
                    if a.steps == 0 { -1.0e-9 } else { prev_position },
                    a.position,
                )
            } else {
                (a.position, prev_position)
            };
            a.steps += 1;
            for mt in a.method_tracks.iter_mut() {
                for (ki, (time, method, args)) in mt.keys.iter().enumerate() {
                    if !mt.fired[ki] && *time > lo && *time <= hi {
                        mt.fired[ki] = true;
                        checkpoint_event = true;
                        events.push(format!(
                            "frame {frame} call {}:{} args={} [script boundary: not executed]",
                            mt.target_path, method, args
                        ));
                    }
                }
            }
            for track in &a.tracks {
                if let Some(value) = track_value(track, a.position) {
                    apply_track(&mut scene, track, &value, frame, &mut events);
                }
            }
            if finished_now {
                a.finished = true;
                checkpoint_event = true;
                events.push(format!(
                    "frame {frame} anim_finished {} {}",
                    a.player_path, a.name
                ));
            }
        }
        trace.extend(events);
        if checkpoint_event && checkpoint.is_none() {
            checkpoint = Some((frame, "engine-scheduled event".to_string()));
            break;
        }
    }
    let (checkpoint_frame, checkpoint_reason) = match checkpoint {
        Some((f, r)) => (f, r),
        None => (
            frame_budget,
            "frame budget exhausted with no engine-scheduled event".to_string(),
        ),
    };
    trace.push(format!(
        "checkpoint frame={checkpoint_frame} reason={checkpoint_reason}"
    ));
    // Canonical snapshot for the state hash.
    let mut snapshot_lines: Vec<String> = Vec::new();
    for path in scene.root.paths() {
        let node = scene.root.find(&path).unwrap();
        let mut props: Vec<(&String, &Variant)> =
            node.properties.iter().map(|(k, v)| (k, v)).collect();
        props.sort_by(|a, b| a.0.cmp(b.0));
        for (k, v) in props {
            snapshot_lines.push(format!("snap {path} {k} = {}", v.render()));
        }
    }
    let mut hash_input = String::new();
    for line in &trace {
        hash_input.push_str(line);
        hash_input.push('\n');
    }
    for line in &snapshot_lines {
        hash_input.push_str(line);
        hash_input.push('\n');
    }
    let state_hash = format!("{:016x}", fnv1a(hash_input.as_bytes()));
    PlayOutcome {
        main_scene: main_res,
        project_name,
        node_count: scene.node_count(),
        connection_count: scene.connections.len(),
        checkpoint_frame,
        checkpoint_reason,
        trace,
        state_hash,
    }
}

fn collect_enter(node: &Node, path: &str, out: &mut Vec<String>) {
    out.push(path.to_string());
    for child in &node.children {
        let cp = if path == "." {
            child.name.clone()
        } else {
            format!("{path}/{}", child.name)
        };
        collect_enter(child, &cp, out);
    }
}

fn collect_ready(node: &Node, path: &str, out: &mut Vec<String>) {
    for child in &node.children {
        let cp = if path == "." {
            child.name.clone()
        } else {
            format!("{path}/{}", child.name)
        };
        collect_ready(child, &cp, out);
    }
    out.push(path.to_string());
}

/// Build the runtime state for an AnimationPlayer's autoplay
/// animation, if it has one the data layer can prove.
fn build_anim_state(
    title: &Title,
    scene: &Scene,
    player: &Node,
    player_path: &str,
) -> Option<AnimState> {
    let autoplay = player
        .get("autoplay")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if autoplay.is_empty() {
        return None;
    }
    let animation = find_animation(title, scene, player, &autoplay)?;
    let length = animation
        .get("length")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0);
    let loop_mode = animation
        .get("loop_mode")
        .and_then(|v| match v {
            Variant::Int(i) => Some(*i),
            _ => None,
        })
        .unwrap_or_else(|| {
            // Godot 3 form: `loop` bool.
            match animation.get("loop") {
                Some(Variant::Bool(true)) => 1,
                _ => 0,
            }
        });
    // Animation root: the node tracks resolve against. The
    // player's `root_node` (default "..") is a path relative to
    // the player node itself, so ".." lands on its parent.
    let parent_path = player_path
        .rsplit_once('/')
        .map(|(p, _)| p.to_string())
        .unwrap_or_else(|| ".".to_string());
    let root_base = match player.get("root_node") {
        Some(Variant::NodePath { names, .. }) if !names.is_empty() => {
            resolve_relative(player_path, names)
        }
        _ => parent_path.clone(),
    };
    let mut tracks = Vec::new();
    let mut method_tracks = Vec::new();
    let mut ti = 0usize;
    loop {
        let ty = animation.get(&format!("tracks/{ti}/type"));
        let ty = match ty {
            None => break,
            Some(v) => v,
        };
        let enabled = animation
            .get(&format!("tracks/{ti}/enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if enabled
            && ty.as_str() == Some("value")
            && let Some(track) = build_track(&animation, ti, &root_base)
        {
            tracks.push(track);
        }
        if enabled
            && ty.as_str() == Some("method")
            && let Some(mt) = build_method_track(&animation, ti, &root_base)
        {
            method_tracks.push(mt);
        }
        ti += 1;
        if ti > 4096 {
            break;
        }
    }
    Some(AnimState {
        player_path: player_path.to_string(),
        name: autoplay,
        length,
        loop_mode,
        position: 0.0,
        direction: 1.0,
        steps: 0,
        finished: false,
        tracks,
        method_tracks,
    })
}

/// One method track: keys are dictionaries with `method` and
/// `args`; the target is the track path's node part.
fn build_method_track(animation: &SubResource, ti: usize, root_base: &str) -> Option<MethodTrack> {
    let path = animation.get(&format!("tracks/{ti}/path"))?;
    let names = match path {
        Variant::NodePath { names, .. } => names.clone(),
        _ => return None,
    };
    let target_path = resolve_relative(root_base, &names);
    let keys_v = animation.get(&format!("tracks/{ti}/keys"))?;
    let times_v = keys_v.get("times")?;
    let values_v = keys_v.get("values")?;
    let times: Vec<f64> = match times_v {
        Variant::PackedF32(v) => v.iter().map(|f| *f as f64).collect(),
        Variant::PackedF64(v) => v.clone(),
        Variant::Array(items) => items.iter().filter_map(|v| v.as_f64()).collect(),
        _ => return None,
    };
    let values: Vec<Variant> = match values_v {
        Variant::Array(items) => items.clone(),
        _ => return None,
    };
    if times.len() != values.len() {
        return None;
    }
    let mut keys = Vec::with_capacity(times.len());
    for (t, v) in times.iter().zip(values.iter()) {
        let method = v
            .get("method")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        let args = v
            .get("args")
            .map(|a| a.render())
            .unwrap_or_else(|| "[]".to_string());
        keys.push((*t, method, args));
    }
    let fired = vec![false; keys.len()];
    Some(MethodTrack {
        target_path,
        keys,
        fired,
    })
}

fn resolve_relative(base: &str, names: &[String]) -> String {
    let mut parts: Vec<String> = if base == "." {
        Vec::new()
    } else {
        base.split('/').map(|s| s.to_string()).collect()
    };
    for n in names {
        match n.as_str() {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            other => parts.push(other.to_string()),
        }
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn build_track(animation: &SubResource, ti: usize, root_base: &str) -> Option<Track> {
    let path = animation.get(&format!("tracks/{ti}/path"))?;
    let (names, subnames) = match path {
        Variant::NodePath {
            names, subnames, ..
        } => (names.clone(), subnames.clone()),
        _ => return None,
    };
    if subnames.is_empty() {
        return None;
    }
    let target_path = resolve_relative(root_base, &names);
    let interp = animation
        .get(&format!("tracks/{ti}/interp"))
        .and_then(|v| match v {
            Variant::Int(i) => Some(*i),
            _ => None,
        })
        .unwrap_or(1);
    let keys = animation.get(&format!("tracks/{ti}/keys"))?;
    let times_v = keys.get("times")?;
    let values_v = keys.get("values")?;
    let update = keys
        .get("update")
        .and_then(|v| match v {
            Variant::Int(i) => Some(*i),
            _ => None,
        })
        .unwrap_or(0);
    let times: Vec<f64> = match times_v {
        Variant::PackedF32(v) => v.iter().map(|f| *f as f64).collect(),
        Variant::PackedF64(v) => v.clone(),
        Variant::Array(items) => items.iter().filter_map(|v| v.as_f64()).collect(),
        _ => return None,
    };
    let values: Vec<Variant> = match values_v {
        Variant::Array(items) => items.clone(),
        _ => return None,
    };
    if times.is_empty() || times.len() != values.len() {
        return None;
    }
    Some(Track {
        target_path,
        property: subnames[0].clone(),
        subname: if subnames.len() > 1 {
            Some(subnames[1].clone())
        } else {
            None
        },
        interp,
        update,
        times,
        values,
    })
}

/// Find an Animation resource by name for a player: Godot 3
/// `anims/<name>` properties on the player, or Godot 4
/// `libraries` → AnimationLibrary `_data`.
fn find_animation(title: &Title, scene: &Scene, player: &Node, name: &str) -> Option<SubResource> {
    // Godot 3 form.
    if let Some(v) = player.get(&format!("anims/{name}"))
        && let Some(sub) = resolve_sub(title, scene, v)
    {
        return Some(sub);
    }
    // Godot 4 form.
    if let Some(libs) = player.get("libraries")
        && let Variant::Dict(lib_pairs) = libs
    {
        for (_, lib_ref) in lib_pairs {
            let Some(lib) = resolve_sub(title, scene, lib_ref) else {
                continue;
            };
            if let Some(data) = lib.get("_data")
                && let Variant::Dict(entries) = data
            {
                for (k, anim_ref) in entries {
                    let kname = match k {
                        Variant::Str(s) | Variant::StringName(s) => s.clone(),
                        _ => continue,
                    };
                    // Library keys may be plain names or
                    // StringName keys rendered by path.
                    if (kname == name || kname.ends_with(&format!("/{name}")))
                        && let Some(anim) = resolve_sub(title, scene, anim_ref)
                    {
                        return Some(anim);
                    }
                }
            }
        }
    }
    None
}

/// Resolve a resource reference: sub-resources come from the
/// scene's own table; external resources are loaded from the
/// packs (an Animation or AnimationLibrary `.res`/`.tres`).
fn resolve_sub(title: &Title, scene: &Scene, v: &Variant) -> Option<SubResource> {
    match v {
        Variant::ObjectInternal(i) => scene.sub_resources.get(*i).cloned(),
        Variant::ObjectExternalIndex(i) => {
            let (_, path) = scene.ext_resources.get(*i)?;
            title.load_resource(path).ok()
        }
        Variant::ObjectExternal { path, .. } => title.load_resource(path).ok(),
        _ => None,
    }
}

/// The value of a track at `position`, or None when the track
/// carries no key at or before it (and does not interpolate).
fn track_value(track: &Track, position: f64) -> Option<Variant> {
    let times = &track.times;
    let values = &track.values;
    if position < times[0] {
        return None;
    }
    // Latest key at or before position.
    let mut idx = 0usize;
    for (i, t) in times.iter().enumerate() {
        if *t <= position {
            idx = i;
        } else {
            break;
        }
    }
    if track.update == 1 || track.interp == 0 || idx + 1 >= times.len() {
        return Some(values[idx].clone());
    }
    let t0 = times[idx];
    let t1 = times[idx + 1];
    if t1 <= t0 {
        return Some(values[idx].clone());
    }
    let factor = (position - t0) / (t1 - t0);
    interpolate(&values[idx], &values[idx + 1], factor).or_else(|| Some(values[idx].clone()))
}

fn interpolate(a: &Variant, b: &Variant, f: f64) -> Option<Variant> {
    match (a, b) {
        (Variant::Int(x), Variant::Int(y)) => {
            Some(Variant::Float(*x as f64 + (*y as f64 - *x as f64) * f))
        }
        (Variant::Float(x), Variant::Float(y)) => Some(Variant::Float(x + (y - x) * f)),
        (Variant::Int(x), Variant::Float(y)) => {
            Some(Variant::Float(*x as f64 + (y - *x as f64) * f))
        }
        (Variant::Float(x), Variant::Int(y)) => Some(Variant::Float(x + (*y as f64 - x) * f)),
        (Variant::Vector2(x), Variant::Vector2(y)) => Some(Variant::Vector2([
            x[0] + (y[0] - x[0]) * f,
            x[1] + (y[1] - x[1]) * f,
        ])),
        (Variant::Vector3(x), Variant::Vector3(y)) => Some(Variant::Vector3([
            x[0] + (y[0] - x[0]) * f,
            x[1] + (y[1] - x[1]) * f,
            x[2] + (y[2] - x[2]) * f,
        ])),
        (Variant::Color(x), Variant::Color(y)) => Some(Variant::Color([
            x[0] + (y[0] - x[0]) * f,
            x[1] + (y[1] - x[1]) * f,
            x[2] + (y[2] - x[2]) * f,
            x[3] + (y[3] - x[3]) * f,
        ])),
        _ => None,
    }
}

/// Apply one track value to the scene, recording a trace event
/// when the value actually changes.
fn apply_track(
    scene: &mut Scene,
    track: &Track,
    value: &Variant,
    frame: u32,
    events: &mut Vec<String>,
) {
    let Some(node) = find_mut(&mut scene.root, &track.target_path) else {
        return;
    };
    let new_value = match (&track.subname, node.get(&track.property).cloned()) {
        (Some(component), Some(current)) => match set_component(&current, component, value) {
            Some(v) => v,
            None => return,
        },
        _ => value.clone(),
    };
    let changed = node.get(&track.property) != Some(&new_value);
    if changed {
        match node
            .properties
            .iter_mut()
            .find(|(k, _)| *k == track.property)
        {
            Some((_, v)) => *v = new_value.clone(),
            None => node
                .properties
                .push((track.property.clone(), new_value.clone())),
        }
        events.push(format!(
            "frame {frame} set {}:{} = {}",
            track.target_path,
            track.property,
            new_value.render()
        ));
    }
}

fn set_component(current: &Variant, component: &str, value: &Variant) -> Option<Variant> {
    let v = value.as_f64()?;
    let idx = match component {
        "x" | "r" => 0,
        "y" | "g" => 1,
        "z" | "b" => 2,
        "w" | "a" => 3,
        _ => return None,
    };
    match current {
        Variant::Vector2(a) if idx < 2 => {
            let mut a = *a;
            a[idx] = v;
            Some(Variant::Vector2(a))
        }
        Variant::Vector3(a) if idx < 3 => {
            let mut a = *a;
            a[idx] = v;
            Some(Variant::Vector3(a))
        }
        Variant::Vector4(a) => {
            let mut a = *a;
            a[idx] = v;
            Some(Variant::Vector4(a))
        }
        Variant::Color(a) => {
            let mut a = *a;
            a[idx] = v;
            Some(Variant::Color(a))
        }
        _ => None,
    }
}

fn find_mut<'a>(node: &'a mut Node, path: &str) -> Option<&'a mut Node> {
    if path == "." || path.is_empty() {
        return Some(node);
    }
    let mut cur = node;
    for part in path.split('/') {
        cur = cur.children.iter_mut().find(|c| c.name == part)?;
    }
    Some(cur)
}
