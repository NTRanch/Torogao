//! The compositor core: per-frame `FrameGeometry` emission.
//!
//! Two routes, one geometry builder:
//!
//! - [`Compositor::frame`] — the live route. The pose is evaluated
//!   with the engine's spine-pose evaluator; attachments, colours,
//!   draw order, clipping, events and deform are sampled live at
//!   time `t`. Deform travels through this compositor's OWN vertex
//!   channel (offsets sampled from the animation's deform
//!   timelines and applied to world vertices here) — never through
//!   a clip morph kind (design decision, 2026-12-08).
//! - [`Compositor::frame_clip`] — the baked route. Bone locals are
//!   sampled from a motion-clip/2's channels, colours / draw order
//!   / events / deform / sequences from its sidecar, and the same
//!   builder emits the frame.
//!
//! Determinism contract: frame output is a pure function of
//! (bound skeleton, animation or clip, skin, t). No wall clock, no
//! map iteration order in any output path (all lookups are indexed
//! or in source order). The only stateful Spine feature class,
//! physics, is not simulated here — it is baked at transcode time
//! (slice 5) and arrives as ordinary channels.

use torogao_spine_pose::model::*;
use torogao_spine_pose::pose::{
    sample4, sample_deform, sample_two_color, Evaluator, LocalPose, PoseFrame,
};

use crate::bind::{BoundClip, BoundSkeleton};
use crate::sequence::{active_key, sequence_frame, sequence_name, SequenceKey};

/// One drawable item, in draw order.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DrawItem {
    pub slot: String,
    pub slot_index: usize,
    /// The resolved attachment name (sequence frame names resolve
    /// to the numbered frame, e.g. `gem2`).
    pub attachment: String,
    /// The atlas region this item samples when textured: the
    /// attachment's `path` when it carries one, else its
    /// (sequence-resolved) display name. `None` only for
    /// items built outside the geometry builder.
    pub region: Option<String>,
    pub vertices: Vec<[f32; 2]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// Light colour (slot light × attachment colour).
    pub light: [f32; 4],
    /// Dark colour for two-colour tinting (slot dark; attachments
    /// carry no dark of their own).
    pub dark: [f32; 4],
    /// The clipping attachment clipping this item, if any.
    pub clip: Option<String>,
}

/// One event fired in this frame, namespaced `spine/<name>`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FrameEvent {
    pub name: String,
    pub int: i32,
    pub float: f32,
    pub string: Option<String>,
}

/// Everything a renderer needs for one frame.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FrameGeometry {
    pub items: Vec<DrawItem>,
    /// Clip polygons by clipping-attachment name, world space.
    pub clips: Vec<(String, Vec<[f32; 2]>)>,
    pub events: Vec<FrameEvent>,
}

/// Per-slot resolution feeding the shared builder.
struct SlotFrame {
    /// Placeholder name in the active skin, or None (hidden).
    attachment: Option<String>,
    /// Display name after sequence resolution (defaults to the
    /// placeholder).
    display: Option<String>,
    light: [f32; 4],
    dark: [f32; 4],
    /// Deform offsets in the attachment's deform space.
    deform: Option<Vec<f32>>,
}

pub struct Compositor {
    bound: BoundSkeleton,
}

impl Compositor {
    pub fn new(bound: BoundSkeleton) -> Self {
        Compositor { bound }
    }

    pub fn bound(&self) -> &BoundSkeleton {
        &self.bound
    }

    fn skin_index(&self, skin: &str) -> usize {
        self.bound.skel.skin_index(skin)
    }

    /// Live route: evaluate `anim` at time `t` under `skin`.
    pub fn frame(&self, anim: &Animation, skin: &str, t: f32) -> FrameGeometry {
        let skel = &self.bound.skel;
        let ev = Evaluator::new(skel);
        let pose = ev.evaluate(anim, t);
        let skin_idx = self.skin_index(skin);

        // Draw order: setup order with the active key's offsets.
        let mut order: Vec<usize> = (0..skel.slots.len()).collect();
        let mut active_do: Option<&Vec<(usize, i32)>> = None;
        for (time, offsets) in &anim.draw_order {
            if *time <= t {
                active_do = Some(offsets);
            } else {
                break;
            }
        }
        if let Some(offsets) = active_do {
            order = apply_draw_order_offsets(&order, offsets);
        }

        let mut slots: Vec<SlotFrame> = Vec::with_capacity(skel.slots.len());
        for (si, slot) in skel.slots.iter().enumerate() {
            // Attachment: setup, overridden by the step timeline.
            let mut att_name: Option<String> = slot.attachment.clone();
            let mut light = slot.color;
            let mut dark = slot.dark.unwrap_or([0.0, 0.0, 0.0, 1.0]);
            if let Some(tls) = anim.slots.get(&si) {
                for tl in tls {
                    match tl {
                        SlotTimeline::Attachment(keys) => {
                            for (time, name) in keys {
                                if *time <= t {
                                    att_name = name.clone();
                                } else {
                                    break;
                                }
                            }
                        }
                        SlotTimeline::Color(keys) => {
                            light = sample4(keys, t, slot.color);
                        }
                        SlotTimeline::TwoColor(keys) => {
                            let (l, d) = sample_two_color(keys, t, (slot.color, dark));
                            light = l;
                            dark = d;
                        }
                        SlotTimeline::Rgb(keys) => {
                            let (r, g, b) = sample2_rgb(keys, t, slot.color);
                            light = [r, g, b, light[3]];
                        }
                        SlotTimeline::Alpha(keys) => {
                            light[3] = torogao_spine_pose::pose::sample1(keys, t, slot.color[3]);
                        }
                    }
                }
            }
            // Sequence resolution (slice 3): if this slot's active
            // attachment carries a sequence and the animation has a
            // sequence timeline for it, the display name is the
            // numbered frame.
            let mut display: Option<String> = None;
            if let Some(name) = &att_name {
                if let Some(att) = find_att(skel, skin_idx, si, name) {
                    let seq = match att {
                        Attachment::Region { sequence, .. } => *sequence,
                        Attachment::Mesh { sequence, .. } => *sequence,
                        _ => None,
                    };
                    if let Some((count, start)) = seq {
                        for (sk_i, sl_i, placeholder, keys) in &anim.sequences {
                            if *sk_i == skin_idx && *sl_i == si && placeholder == name {
                                let pkeys: Vec<SequenceKey> = keys
                                    .iter()
                                    .map(|k| SequenceKey {
                                        time: k.time,
                                        mode: k.mode.clone(),
                                        index: k.index,
                                        delay: k.delay,
                                    })
                                    .collect();
                                if let Some(key) = active_key(&pkeys, t) {
                                    let frame_no = sequence_frame(key, count as usize, t);
                                    let digits = self
                                        .bound
                                        .sequence_digits
                                        .get(&(si, name.clone()))
                                        .copied();
                                    display =
                                        Some(sequence_name(name, start as usize, digits, frame_no));
                                }
                            }
                        }
                    }
                }
            }
            // Deform: the compositor's own vertex channel.
            let deform = att_name.as_ref().and_then(|name| {
                anim.deform
                    .iter()
                    .find(|(sk_i, sl_i, ph, _)| *sk_i == skin_idx && *sl_i == si && ph == name)
                    .and_then(|(_, _, _, keys)| {
                        let att = find_att(skel, skin_idx, si, name)?;
                        let floats = att.deform_floats(false);
                        if floats == 0 {
                            None
                        } else {
                            Some(sample_deform(keys, t, floats))
                        }
                    })
            });
            slots.push(SlotFrame {
                attachment: att_name,
                display,
                light,
                dark,
                deform,
            });
        }

        // Events in (t - step, t], step = one frame at the
        // skeleton's fps; t == 0 includes time-0 events.
        let fps = if skel.fps > 0.0 { skel.fps } else { 30.0 };
        let step = 1.0 / fps;
        let mut events = Vec::new();
        for (time, ei, int, float, string) in &anim.events {
            let in_window = if t <= 0.0 {
                *time == 0.0
            } else {
                *time > t - step && *time <= t
            };
            if in_window {
                if let Some(ed) = skel.events.get(*ei) {
                    events.push(FrameEvent {
                        name: format!("spine/{}", ed.name),
                        int: *int,
                        float: *float,
                        string: string.clone(),
                    });
                }
            }
        }

        build_geometry(skel, &pose, skin_idx, &order, &slots, events)
    }

    /// Baked route: sample `clip` at frame index `frame_idx` under
    /// `skin`.
    pub fn frame_clip(&self, clip: &BoundClip, skin: &str, frame_idx: u32) -> FrameGeometry {
        let skel = &clip.bound.skel;
        let skin_idx = skel.skin_index(skin);
        let t = frame_idx as f32 / clip.rate.max(1.0);

        // Bone locals from the clip's joint channels.
        let mut locals: Vec<LocalPose> = skel.bones.iter().map(LocalPose::from_bone).collect();
        for ch in &clip.channels {
            if ch.kind != "joint" {
                continue;
            }
            let Some(bi) = skel.bone_index(&ch.name) else {
                continue;
            };
            match ch.property.as_str() {
                "translation" => {
                    let v = sample_vec_channel(ch, frame_idx, 3);
                    locals[bi].x = v[0];
                    locals[bi].y = v[1];
                }
                "scale" => {
                    let v = sample_vec_channel(ch, frame_idx, 3);
                    locals[bi].scale_x = v[0];
                    locals[bi].scale_y = v[1];
                }
                "rotation" => {
                    let v = sample_vec_channel(ch, frame_idx, 4);
                    // z-axis quaternion (x, y, z, w) -> degrees
                    locals[bi].rotation = 2.0 * v[2].atan2(v[3]).to_degrees();
                }
                _ => {}
            }
        }
        let world = Evaluator::compose_plain(skel, &locals);
        let pose = PoseFrame {
            local: locals,
            world,
            shear_residual: vec![0.0; skel.bones.len()],
        };

        // Draw order from the sidecar (last entry at or before the
        // frame), else setup order.
        let mut order: Vec<usize> = (0..skel.slots.len()).collect();
        let mut active: Option<&Vec<String>> = None;
        for (fr, names) in &clip.sidecar.draw_order {
            if *fr <= frame_idx {
                active = Some(names);
            } else {
                break;
            }
        }
        if let Some(names) = active {
            let mut resolved: Vec<usize> = Vec::with_capacity(names.len());
            for n in names {
                if let Some(si) = skel.slot_index(n) {
                    resolved.push(si);
                }
            }
            if resolved.len() == order.len() {
                order = resolved;
            }
        }

        let mut slots: Vec<SlotFrame> = Vec::with_capacity(skel.slots.len());
        for (si, slot) in skel.slots.iter().enumerate() {
            let mut att_name: Option<String> = slot.attachment.clone();
            // Attachment switches: parameter channels carry a
            // vocabulary index into the sidecar's attachmentVocab.
            for ch in &clip.channels {
                if ch.kind == "parameter"
                    && ch.property == "value"
                    && ch.name == format!("slot/{}/attachment", slot.name)
                {
                    if let Some(idx) = sample_step_scalar(ch, frame_idx) {
                        if let Some(vocab) = clip.sidecar.attachment_vocab.get(&slot.name) {
                            if let Some(name) = vocab.get(idx) {
                                att_name = Some(name.clone());
                            }
                        }
                    }
                }
            }
            // Colours from the sidecar's per-frame tracks.
            let mut light = slot.color;
            let mut dark = slot.dark.unwrap_or([0.0, 0.0, 0.0, 1.0]);
            for track in &clip.sidecar.slot_colors {
                if track.slot == slot.name {
                    if let Some(fr) = track.frames.get(frame_idx as usize) {
                        light = *fr;
                    }
                    if let Some(fr) = track.dark_frames.get(frame_idx as usize) {
                        dark = *fr;
                    }
                }
            }
            // Sequence resolution from the sidecar's timelines.
            let mut display: Option<String> = None;
            if let Some(name) = &att_name {
                if let Some(att) = find_att(skel, skin_idx, si, name) {
                    let seq = match att {
                        Attachment::Region { sequence, .. } => *sequence,
                        Attachment::Mesh { sequence, .. } => *sequence,
                        _ => None,
                    };
                    if let Some((count, start)) = seq {
                        for sq in &clip.sidecar.sequences {
                            if sq.slot == slot.name && sq.attachment == *name {
                                if let Some(key) = active_key(&sq.keys, t) {
                                    let frame_no = sequence_frame(key, count as usize, t);
                                    let digits = clip
                                        .bound
                                        .sequence_digits
                                        .get(&(si, name.clone()))
                                        .copied();
                                    display =
                                        Some(sequence_name(name, start as usize, digits, frame_no));
                                }
                            }
                        }
                    }
                }
            }
            // Deform from the sidecar's baked tracks (step-sampled:
            // the tracks are per-frame dense by construction).
            let deform = att_name.as_ref().and_then(|name| {
                clip.sidecar
                    .deform
                    .iter()
                    .find(|d| d.slot == slot.name && d.attachment == *name)
                    .and_then(|d| {
                        let mut best: Option<&Vec<f32>> = None;
                        for (fr, offsets) in &d.frames {
                            if *fr <= frame_idx {
                                best = Some(offsets);
                            } else {
                                break;
                            }
                        }
                        best.cloned()
                    })
            });
            slots.push(SlotFrame {
                attachment: att_name,
                display,
                light,
                dark,
                deform,
            });
        }

        let mut events = Vec::new();
        for e in &clip.sidecar.events {
            if e.frame == frame_idx {
                events.push(FrameEvent {
                    name: format!("spine/{}", e.name),
                    int: e.int,
                    float: e.float,
                    string: e.string.clone(),
                });
            }
        }

        build_geometry(skel, &pose, skin_idx, &order, &slots, events)
    }
}

/// Attachment lookup with Spine's default-skin fallback: the
/// active skin first, then the default skin (index 0) for
/// placeholders the active skin does not define. Returns the skin
/// entry so callers can use the attachment's actual name (a skin
/// may map a placeholder to a differently-named attachment).
fn find_entry<'a>(
    skel: &'a SkeletonData,
    skin_idx: usize,
    slot: usize,
    name: &str,
) -> Option<&'a (usize, String, String, Attachment)> {
    let entry = skel.skins[skin_idx]
        .attachments
        .iter()
        .find(|(s, p, _, _)| *s == slot && p == name);
    if entry.is_some() || skin_idx == 0 {
        entry
    } else {
        skel.skins[0]
            .attachments
            .iter()
            .find(|(s, p, _, _)| *s == slot && p == name)
    }
}

fn find_att<'a>(
    skel: &'a SkeletonData,
    skin_idx: usize,
    slot: usize,
    name: &str,
) -> Option<&'a Attachment> {
    find_entry(skel, skin_idx, slot, name).map(|e| &e.3)
}

fn sample2_rgb(keys: &[Key<[f32; 3]>], t: f32, setup: [f32; 4]) -> (f32, f32, f32) {
    let mut out = (setup[0], setup[1], setup[2]);
    for (i, target) in [&mut out.0, &mut out.1, &mut out.2].into_iter().enumerate() {
        let ks: Vec<Key1> = keys
            .iter()
            .map(|k| Key {
                time: k.time,
                value: k.value[i],
                curve: k.curve.clone(),
            })
            .collect();
        *target = torogao_spine_pose::pose::sample1(&ks, t, [setup[0], setup[1], setup[2]][i]);
    }
    out
}

/// Apply Spine draw-order offsets: each (slot, offset) moves that
/// slot by `offset` positions from its setup position; unlisted
/// slots fill the remaining positions in setup order.
fn apply_draw_order_offsets(setup: &[usize], offsets: &[(usize, i32)]) -> Vec<usize> {
    let n = setup.len();
    let mut placed: Vec<Option<usize>> = vec![None; n];
    let mut moved: Vec<bool> = vec![false; n];
    for (slot, offset) in offsets {
        let setup_pos = setup.iter().position(|s| s == slot).unwrap_or(0) as i32;
        let target = (setup_pos + offset).clamp(0, n as i32 - 1) as usize;
        let mut pos = target;
        while placed[pos].is_some() {
            pos = (pos + 1) % n;
        }
        placed[pos] = Some(*slot);
        moved[*slot] = true;
    }
    let mut fill = setup.iter().filter(|s| !moved[**s]);
    for cell in placed.iter_mut() {
        if cell.is_none() {
            *cell = fill.next().copied();
        }
    }
    placed.iter().map(|c| c.unwrap_or(0)).collect()
}

/// Sample a numeric-vector channel at a frame: step holds the last
/// key, linear interpolates between keys.
fn sample_vec_channel(ch: &crate::bind::Channel, frame: u32, n: usize) -> Vec<f32> {
    let get = |v: &serde_json::Value| -> Vec<f32> {
        let mut out = vec![0.0f32; n];
        if let Some(a) = v.as_array() {
            for (i, x) in a.iter().take(n).enumerate() {
                out[i] = x.as_f64().unwrap_or(0.0) as f32;
            }
        }
        out
    };
    if ch.keys.is_empty() {
        return vec![0.0; n];
    }
    let mut cur = &ch.keys[0];
    let mut next: Option<&(u32, String, serde_json::Value)> = None;
    for k in &ch.keys {
        if k.0 <= frame {
            cur = k;
        } else {
            next = Some(k);
            break;
        }
    }
    if frame < ch.keys[0].0 {
        return get(&ch.keys[0].2);
    }
    if cur.1 == "linear" {
        if let Some(nx) = next {
            let span = (nx.0 - cur.0) as f32;
            if span > 0.0 {
                let f = (frame - cur.0) as f32 / span;
                let a = get(&cur.2);
                let b = get(&nx.2);
                return a
                    .iter()
                    .zip(b.iter())
                    .map(|(x, y)| x + (y - x) * f)
                    .collect();
            }
        }
    }
    get(&cur.2)
}

/// Sample a step-interpolated scalar channel (attachment indices).
fn sample_step_scalar(ch: &crate::bind::Channel, frame: u32) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (fr, _, v) in &ch.keys {
        if *fr <= frame {
            best = v.as_f64().map(|x| x as usize);
        } else {
            break;
        }
    }
    best
}

/// The shared geometry builder: resolve each slot's attachment in
/// draw order, compute world vertices, apply clipping state.
fn build_geometry(
    skel: &SkeletonData,
    pose: &PoseFrame,
    skin_idx: usize,
    order: &[usize],
    slots: &[SlotFrame],
    events: Vec<FrameEvent>,
) -> FrameGeometry {
    let mut items: Vec<DrawItem> = Vec::new();
    let mut clips: Vec<(String, Vec<[f32; 2]>)> = Vec::new();
    let mut active_clip: Option<String> = None;
    let mut clip_end_pos: usize = 0;

    for (pos, &si) in order.iter().enumerate() {
        if active_clip.is_some() && pos > clip_end_pos {
            active_clip = None;
        }
        let sf = &slots[si];
        let Some(placeholder) = &sf.attachment else {
            continue;
        };
        // Resolve the attachment object: sequence display names
        // fall back to the base attachment's geometry.
        let entry = find_entry(skel, skin_idx, si, placeholder);
        let display = sf.display.clone().unwrap_or_else(|| {
            entry
                .map(|e| e.2.clone())
                .unwrap_or_else(|| placeholder.clone())
        });
        let att = find_att(skel, skin_idx, si, &display)
            .or_else(|| find_att(skel, skin_idx, si, placeholder));
        let Some(att) = att else { continue };
        match att {
            Attachment::Clipping { end_slot, .. } => {
                let verts = torogao_spine_pose::pose::world_vertices(
                    skel,
                    pose,
                    si,
                    att,
                    sf.deform.as_deref(),
                );
                let poly: Vec<[f32; 2]> = verts.iter().map(|(x, y)| [*x, *y]).collect();
                clips.push((display.clone(), poly));
                active_clip = Some(display.clone());
                clip_end_pos = order
                    .iter()
                    .position(|s| s == end_slot)
                    .unwrap_or(order.len() - 1);
            }
            Attachment::Region {
                path,
                color,
                x,
                y,
                rotation,
                scale_x,
                scale_y,
                width,
                height,
                ..
            } => {
                let verts = region_vertices(
                    skel, pose, si, *x, *y, *rotation, *scale_x, *scale_y, *width, *height,
                );
                items.push(DrawItem {
                    slot: skel.slots[si].name.clone(),
                    slot_index: si,
                    attachment: display.clone(),
                    region: Some(path.clone().unwrap_or_else(|| display.clone())),
                    vertices: verts.iter().map(|(x, y)| [*x, *y]).collect(),
                    // Region-space corner UVs in the runtime's
                    // regionUV convention (s right, t down from
                    // the top of the original image), matching
                    // the quad's vertex order BL, BR, TR, TL.
                    // (Was a unit placeholder in (s, 1-t) form
                    // before atlas texturing landed.)
                    uvs: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                    indices: vec![0, 1, 2, 0, 2, 3],
                    light: mul4(sf.light, *color),
                    dark: sf.dark,
                    clip: active_clip.clone(),
                });
            }
            Attachment::Mesh { color, .. } | Attachment::LinkedMesh { color, .. } => {
                let att_path = match att {
                    Attachment::Mesh { path, .. } | Attachment::LinkedMesh { path, .. } => {
                        path.clone()
                    }
                    _ => None,
                };
                let resolved = if matches!(att, Attachment::LinkedMesh { .. }) {
                    torogao_spine_pose::pose::resolve_mesh(skel, skin_idx, si, placeholder)
                } else {
                    Some(att)
                };
                let Some(mesh) = resolved else { continue };
                let verts = torogao_spine_pose::pose::world_vertices(
                    skel,
                    pose,
                    si,
                    mesh,
                    sf.deform.as_deref(),
                );
                let (muvs, tris) = match mesh {
                    Attachment::Mesh { uvs, triangles, .. } => (uvs.clone(), triangles.clone()),
                    _ => (Vec::new(), Vec::new()),
                };
                let uv_pairs: Vec<[f32; 2]> = muvs
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| [c[0], c[1]])
                    .collect();
                items.push(DrawItem {
                    slot: skel.slots[si].name.clone(),
                    slot_index: si,
                    attachment: display.clone(),
                    region: Some(att_path.unwrap_or_else(|| display.clone())),
                    vertices: verts.iter().map(|(x, y)| [*x, *y]).collect(),
                    uvs: uv_pairs,
                    indices: tris.iter().map(|i| *i as u32).collect(),
                    light: mul4(sf.light, *color),
                    dark: sf.dark,
                    clip: active_clip.clone(),
                });
            }
            // Points, paths and bounding boxes draw nothing.
            _ => {}
        }
    }
    FrameGeometry {
        items,
        clips,
        events,
    }
}

fn mul4(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]]
}

/// World corners of a region attachment: the pose mechanism's
/// `world_vertices` covers vertex attachments only, so the
/// compositor computes region quads itself — local corners
/// (±w/2, ±h/2) scaled, rotated by the attachment rotation,
/// translated to the attachment position, then carried by the
/// slot bone's world matrix.
#[allow(clippy::too_many_arguments)]
fn region_vertices(
    skel: &SkeletonData,
    pose: &PoseFrame,
    slot: usize,
    x: f32,
    y: f32,
    rotation: f32,
    scale_x: f32,
    scale_y: f32,
    width: f32,
    height: f32,
) -> Vec<(f32, f32)> {
    let m = pose.world[skel.slots[slot].bone];
    let hw = width / 2.0 * scale_x;
    let hh = height / 2.0 * scale_y;
    let rad = rotation.to_radians();
    let (cos, sin) = (rad.cos(), rad.sin());
    [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
        .iter()
        .map(|(cx, cy)| {
            let lx = x + cx * cos - cy * sin;
            let ly = y + cx * sin + cy * cos;
            m.apply(lx, ly)
        })
        .collect()
}
