//! The binder: the front door of the compositor, and the first
//! reader of the `torogao-spine-rig/1` and
//! `torogao-spine-clip-sidecar/1` formats.
//!
//! Two binding routes produce the same [`BoundSkeleton`]:
//!
//! - [`bind_skeleton`] binds a pose-model skeleton directly (the
//!   live-evaluation route: the compositor evaluates animations
//!   with the engine's spine-pose evaluator).
//! - [`bind_rig`] reconstructs a skeleton from a transcoder rig
//!   document and pairs it with a motion-clip/2 document and its
//!   sidecar (the baked route: the compositor samples the clip's
//!   channels and the sidecar's per-frame channels). Constraint
//!   arrays are NOT reconstructed on this route — they are baked
//!   into the clip by construction; the binder's scope is bones,
//!   slots, skins, attachments, and the sidecar channels.
//!
//! On both routes, attachment switches surface as part_set-
//! compatible swap groups: for every slot, the set of attachment
//! names any skin offers for it. A host that speaks the estate
//! rig format's part_set vocabulary can drive skin/attachment
//! switching through these groups without knowing Spine.

use std::collections::BTreeMap;

use serde_json::Value;
use torogao_spine_pose::model::*;

use crate::sequence::SequenceKey;

/// One attachment swap group for a slot (part_set-compatible:
/// a named set of mutually exclusive options for one slot).
#[derive(Debug, Clone, PartialEq)]
pub struct SwapGroup {
    pub slot: String,
    pub slot_index: usize,
    pub options: Vec<String>,
}

/// Sequence frame-name digit widths: (slot index, placeholder)
/// -> zero-pad width for sequence frame names.
pub type SequenceDigits = BTreeMap<(usize, String), usize>;

/// A skeleton bound for composition: the pose model plus the
/// derived consumption surfaces (swap groups, sequence digits).
#[derive(Debug, Clone)]
pub struct BoundSkeleton {
    pub skel: SkeletonData,
    pub swap_groups: Vec<SwapGroup>,
    /// (slot index, placeholder) -> zero-pad width for sequence
    /// frame names, when the source format carries one (the rig
    /// route; the pose model's reader drops digits).
    pub sequence_digits: SequenceDigits,
}

fn swap_groups(skel: &SkeletonData) -> Vec<SwapGroup> {
    let mut groups = Vec::new();
    for (si, slot) in skel.slots.iter().enumerate() {
        let mut options: Vec<String> = Vec::new();
        for skin in &skel.skins {
            for (s, placeholder, _, _) in &skin.attachments {
                if *s == si && !options.contains(placeholder) {
                    options.push(placeholder.clone());
                }
            }
        }
        if options.len() > 1 {
            groups.push(SwapGroup {
                slot: slot.name.clone(),
                slot_index: si,
                options,
            });
        }
    }
    groups
}

/// Bind a pose-model skeleton (live-evaluation route).
pub fn bind_skeleton(skel: SkeletonData) -> BoundSkeleton {
    let groups = swap_groups(&skel);
    BoundSkeleton {
        skel,
        swap_groups: groups,
        sequence_digits: BTreeMap::new(),
    }
}

// ---------- rig route ----------

fn f(v: &Value, key: &str, d: f32) -> f32 {
    v.get(key)
        .and_then(|x| x.as_f64())
        .map(|x| x as f32)
        .unwrap_or(d)
}
fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str())
}
fn arr<'a>(v: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    v.get(key).and_then(|x| x.as_array())
}
fn col4(v: &Value, key: &str) -> Option<[f32; 4]> {
    let a = arr(v, key)?;
    if a.len() == 4 {
        Some([
            a[0].as_f64()? as f32,
            a[1].as_f64()? as f32,
            a[2].as_f64()? as f32,
            a[3].as_f64()? as f32,
        ])
    } else {
        None
    }
}
fn floats(v: &Value) -> Vec<f32> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect())
        .unwrap_or_default()
}
fn uints(v: &Value) -> Vec<u32> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0) as u32).collect())
        .unwrap_or_default()
}

fn vertices_of(v: &Value) -> Vertices {
    if v.get("weighted").and_then(|x| x.as_bool()) == Some(true) {
        let mut out = Vec::new();
        if let Some(infl) = arr(v, "influences") {
            for per_vertex in infl {
                let mut list = Vec::new();
                if let Some(entries) = per_vertex.as_array() {
                    for e in entries {
                        list.push((
                            e.get("bone").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                            f(e, "x", 0.0),
                            f(e, "y", 0.0),
                            f(e, "weight", 0.0),
                        ));
                    }
                }
                out.push(list);
            }
        }
        Vertices::Weighted(out)
    } else {
        Vertices::Unweighted(floats(&v["xy"]))
    }
}

fn attachment_of(aj: &Value) -> Option<Attachment> {
    let color = col4(aj, "color").unwrap_or([1.0, 1.0, 1.0, 1.0]);
    let seq = aj.get("sequence").map(|sq| {
        (
            sq.get("count").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            sq.get("start").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        )
    });
    match s(aj, "type")? {
        "region" => Some(Attachment::Region {
            path: s(aj, "path").map(|x| x.to_string()),
            x: f(aj, "x", 0.0),
            y: f(aj, "y", 0.0),
            rotation: f(aj, "rotation", 0.0),
            scale_x: f(aj, "scaleX", 1.0),
            scale_y: f(aj, "scaleY", 1.0),
            width: f(aj, "width", 0.0),
            height: f(aj, "height", 0.0),
            color,
            sequence: seq,
        }),
        "mesh" => Some(Attachment::Mesh {
            path: s(aj, "path").map(|x| x.to_string()),
            color,
            uvs: floats(&aj["uvs"]),
            triangles: uints(&aj["triangles"]).iter().map(|x| *x as u16).collect(),
            vertices: vertices_of(&aj["vertices"]),
            hull: aj.get("hull").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
            edges: uints(&aj["edges"]).iter().map(|x| *x as u16).collect(),
            width: f(aj, "width", 0.0),
            height: f(aj, "height", 0.0),
            sequence: seq,
        }),
        "linkedmesh" => Some(Attachment::LinkedMesh {
            path: s(aj, "path").map(|x| x.to_string()),
            color,
            skin: s(aj, "skin").map(|x| x.to_string()),
            parent: s(aj, "parent").unwrap_or("").to_string(),
            deform: aj.get("deform").and_then(|x| x.as_bool()).unwrap_or(true),
            width: f(aj, "width", 0.0),
            height: f(aj, "height", 0.0),
        }),
        "boundingbox" => Some(Attachment::BoundingBox {
            vertex_count: aj.get("vertexCount").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
            vertices: vertices_of(&aj["vertices"]),
            color,
        }),
        "path" => Some(Attachment::Path {
            closed: aj.get("closed").and_then(|x| x.as_bool()).unwrap_or(false),
            constant_speed: aj
                .get("constantSpeed")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            vertex_count: aj.get("vertexCount").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
            vertices: vertices_of(&aj["vertices"]),
            lengths: floats(&aj["lengths"]),
            color,
        }),
        "point" => Some(Attachment::Point {
            x: f(aj, "x", 0.0),
            y: f(aj, "y", 0.0),
            rotation: f(aj, "rotation", 0.0),
            color,
        }),
        "clipping" => Some(Attachment::Clipping {
            end_slot: aj.get("endSlotIndex").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
            vertex_count: aj.get("vertexCount").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
            vertices: vertices_of(&aj["vertices"]),
            color,
        }),
        _ => None,
    }
}

fn transform_mode(name: &str) -> u8 {
    match name {
        "onlyTranslation" => 1,
        "noRotationOrReflection" => 2,
        "noScale" => 3,
        "noScaleOrReflection" => 4,
        _ => 0,
    }
}

fn blend_mode(name: &str) -> u8 {
    match name {
        "additive" => 1,
        "multiply" => 2,
        "screen" => 3,
        _ => 0,
    }
}

/// One parsed motion-clip/2 channel.
#[derive(Debug, Clone)]
pub struct Channel {
    pub kind: String,
    pub name: String,
    pub property: String,
    /// (frame, interpolation, value) in frame order. Values are the
    /// raw JSON arrays/numbers of the clip format.
    pub keys: Vec<(u32, String, Value)>,
}

/// The sidecar's per-frame channels, parsed.
#[derive(Debug, Clone, Default)]
pub struct SidecarData {
    pub slot_colors: Vec<SlotColorTrack>,
    pub draw_order: Vec<(u32, Vec<String>)>,
    pub events: Vec<ClipEvent>,
    pub deform: Vec<ClipDeform>,
    pub sequences: Vec<ClipSequence>,
    pub attachment_vocab: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct SlotColorTrack {
    pub slot: String,
    pub frames: Vec<[f32; 4]>,
    pub dark_frames: Vec<[f32; 4]>,
}

#[derive(Debug, Clone)]
pub struct ClipEvent {
    pub frame: u32,
    pub time: f32,
    pub name: String,
    pub int: i32,
    pub float: f32,
    pub string: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ClipDeform {
    pub skin: String,
    pub slot: String,
    pub attachment: String,
    pub frames: Vec<(u32, Vec<f32>)>,
}

#[derive(Debug, Clone)]
pub struct ClipSequence {
    pub skin: String,
    pub slot: String,
    pub attachment: String,
    pub keys: Vec<SequenceKey>,
}

/// A rig + clip + sidecar bound for the baked route.
#[derive(Debug, Clone)]
pub struct BoundClip {
    pub bound: BoundSkeleton,
    pub channels: Vec<Channel>,
    pub sidecar: SidecarData,
    pub rate: f32,
    pub range: (u32, u32),
    pub name: String,
}

/// Reconstruct a skeleton from a `torogao-spine-rig/1` document.
pub fn skeleton_from_rig(rig: &Value) -> Result<(SkeletonData, SequenceDigits), String> {
    if s(rig, "format") != Some("torogao-spine-rig/1") {
        return Err(format!(
            "SPN-BIND: expected torogao-spine-rig/1, got {:?}",
            s(rig, "format")
        ));
    }
    let mut bone_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut bones = Vec::new();
    if let Some(bs) = arr(rig, "bones") {
        for b in bs {
            let name = s(b, "name").unwrap_or("").to_string();
            bone_idx.insert(name.clone(), bones.len());
            bones.push((b.clone(), name));
        }
    }
    let mut bone_data = Vec::new();
    for (b, name) in &bones {
        let setup = &b["setup"];
        bone_data.push(BoneData {
            name: name.clone(),
            parent: s(b, "parent").and_then(|p| bone_idx.get(p).copied()),
            length: f(b, "length", 0.0),
            x: f(setup, "x", 0.0),
            y: f(setup, "y", 0.0),
            rotation: f(setup, "rotation", 0.0),
            scale_x: f(setup, "scaleX", 1.0),
            scale_y: f(setup, "scaleY", 1.0),
            shear_x: f(setup, "shearX", 0.0),
            shear_y: f(setup, "shearY", 0.0),
            transform_mode: transform_mode(s(b, "transformMode").unwrap_or("normal")),
            skin_required: b
                .get("skinRequired")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
        });
    }
    let mut slots = Vec::new();
    if let Some(ss) = arr(rig, "slots") {
        for sl in ss {
            slots.push(SlotData {
                name: s(sl, "name").unwrap_or("").to_string(),
                bone: s(sl, "bone")
                    .and_then(|bn| bone_idx.get(bn).copied())
                    .ok_or_else(|| {
                        format!("SPN-BIND: slot {:?} names unknown bone", s(sl, "name"))
                    })?,
                color: col4(sl, "color").unwrap_or([1.0, 1.0, 1.0, 1.0]),
                dark: col4(sl, "dark"),
                attachment: sl
                    .get("setupAttachment")
                    .and_then(|x| x.as_str())
                    .map(|x| x.to_string()),
                blend: blend_mode(s(sl, "blend").unwrap_or("normal")),
            });
        }
    }
    let slot_idx: BTreeMap<String, usize> = slots
        .iter()
        .enumerate()
        .map(|(i, sl)| (sl.name.clone(), i))
        .collect();
    let mut skins = Vec::new();
    let mut digits: SequenceDigits = BTreeMap::new();
    if let Some(sks) = arr(rig, "skins") {
        for sk in sks {
            let mut skin = Skin {
                name: s(sk, "name").unwrap_or("").to_string(),
                bones: arr(sk, "bones")
                    .map(|bs| {
                        bs.iter()
                            .filter_map(|bn| bn.as_str().and_then(|n| bone_idx.get(n).copied()))
                            .collect()
                    })
                    .unwrap_or_default(),
                ik: Vec::new(),
                transform: Vec::new(),
                path: Vec::new(),
                physics: Vec::new(),
                attachments: Vec::new(),
            };
            if let Some(atts) = arr(sk, "attachments") {
                for entry in atts {
                    let slot_name = s(entry, "slot").unwrap_or("");
                    let Some(&si) = slot_idx.get(slot_name) else {
                        continue;
                    };
                    let placeholder = s(entry, "placeholder").unwrap_or("").to_string();
                    let actual = s(entry, "name").unwrap_or(&placeholder).to_string();
                    let aj = &entry["attachment"];
                    if let Some(d) = aj
                        .get("sequence")
                        .and_then(|sq| sq.get("digits"))
                        .and_then(|x| x.as_u64())
                    {
                        digits.insert((si, placeholder.clone()), d as usize);
                    }
                    if let Some(att) = attachment_of(aj) {
                        skin.attachments.push((si, placeholder, actual, att));
                    }
                }
            }
            skins.push(skin);
        }
    }
    let mut events = Vec::new();
    if let Some(evs) = arr(rig, "events") {
        for e in evs {
            events.push(EventData {
                name: s(e, "name").unwrap_or("").to_string(),
                int: e.get("int").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
                float: f(e, "float", 0.0),
                string: s(e, "string").map(|x| x.to_string()),
                audio: s(e, "audio").map(|x| x.to_string()),
                volume: f(e, "volume", 1.0),
                balance: f(e, "balance", 0.0),
            });
        }
    }
    let bounds = &rig["bounds"];
    let skel = SkeletonData {
        version: rig
            .get("source")
            .and_then(|src| s(src, "version"))
            .unwrap_or("")
            .to_string(),
        hash: String::new(),
        x: f(bounds, "x", 0.0),
        y: f(bounds, "y", 0.0),
        width: f(bounds, "width", 0.0),
        height: f(bounds, "height", 0.0),
        fps: f(rig, "fps", 30.0),
        reference_scale: 100.0,
        bones: bone_data,
        slots,
        ik: Vec::new(),
        transform: Vec::new(),
        path: Vec::new(),
        physics: Vec::new(),
        slider: Vec::new(),
        skins,
        events,
        animations: Vec::new(),
    };
    Ok((skel, digits))
}

/// Parse a `torogao-spine-clip-sidecar/1` document.
pub fn sidecar_from_json(sc: &Value) -> Result<SidecarData, String> {
    if s(sc, "format") != Some("torogao-spine-clip-sidecar/1") {
        return Err(format!(
            "SPN-BIND: expected torogao-spine-clip-sidecar/1, got {:?}",
            s(sc, "format")
        ));
    }
    let mut out = SidecarData::default();
    if let Some(vocab) = sc.get("attachmentVocab").and_then(|v| v.as_object()) {
        for (slot, names) in vocab {
            out.attachment_vocab.insert(
                slot.clone(),
                names
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|y| y.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
            );
        }
    }
    if let Some(tracks) = arr(sc, "slotColors") {
        for tr in tracks {
            let frames = arr(tr, "frames")
                .map(|fs| {
                    fs.iter()
                        .map(|fr| {
                            let a = floats(fr);
                            [
                                a.first().copied().unwrap_or(1.0),
                                a.get(1).copied().unwrap_or(1.0),
                                a.get(2).copied().unwrap_or(1.0),
                                a.get(3).copied().unwrap_or(1.0),
                            ]
                        })
                        .collect()
                })
                .unwrap_or_default();
            let dark_frames = arr(tr, "darkFrames")
                .map(|fs| {
                    fs.iter()
                        .map(|fr| {
                            let a = floats(fr);
                            [
                                a.first().copied().unwrap_or(0.0),
                                a.get(1).copied().unwrap_or(0.0),
                                a.get(2).copied().unwrap_or(0.0),
                                a.get(3).copied().unwrap_or(1.0),
                            ]
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.slot_colors.push(SlotColorTrack {
                slot: s(tr, "slot").unwrap_or("").to_string(),
                frames,
                dark_frames,
            });
        }
    }
    if let Some(dos) = arr(sc, "drawOrder") {
        for d in dos {
            out.draw_order.push((
                d.get("frame").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                arr(d, "order")
                    .map(|o| {
                        o.iter()
                            .filter_map(|x| x.as_str().map(|y| y.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
            ));
        }
    }
    if let Some(evs) = arr(sc, "events") {
        for e in evs {
            out.events.push(ClipEvent {
                frame: e.get("frame").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                time: f(e, "time", 0.0),
                name: s(e, "name").unwrap_or("").to_string(),
                int: e.get("int").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
                float: f(e, "float", 0.0),
                string: s(e, "string").map(|x| x.to_string()),
            });
        }
    }
    if let Some(defs) = arr(sc, "deform") {
        for d in defs {
            out.deform.push(ClipDeform {
                skin: s(d, "skin").unwrap_or("").to_string(),
                slot: s(d, "slot").unwrap_or("").to_string(),
                attachment: s(d, "attachment").unwrap_or("").to_string(),
                frames: arr(d, "frames")
                    .map(|fs| {
                        fs.iter()
                            .map(|fr| {
                                (
                                    fr.get("frame").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                                    floats(&fr["offsets"]),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
    }
    if let Some(seqs) = arr(sc, "sequences") {
        for sq in seqs {
            out.sequences.push(ClipSequence {
                skin: s(sq, "skin").unwrap_or("").to_string(),
                slot: s(sq, "slot").unwrap_or("").to_string(),
                attachment: s(sq, "attachment").unwrap_or("").to_string(),
                keys: arr(sq, "keys")
                    .map(|ks| {
                        ks.iter()
                            .map(|k| SequenceKey {
                                time: f(k, "time", 0.0),
                                mode: s(k, "mode").unwrap_or("").to_string(),
                                index: k.get("index").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
                                delay: f(k, "delay", 0.0),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
    }
    Ok(out)
}

/// Bind a rig document with its clip and sidecar (baked route).
pub fn bind_rig(rig: &Value, clip: &Value, sidecar: &Value) -> Result<BoundClip, String> {
    let (skel, digits) = skeleton_from_rig(rig)?;
    if s(clip, "format") != Some("torogao-motion-clip/2") {
        return Err(format!(
            "SPN-BIND: expected torogao-motion-clip/2, got {:?}",
            s(clip, "format")
        ));
    }
    let groups = swap_groups(&skel);
    let bound = BoundSkeleton {
        skel,
        swap_groups: groups,
        sequence_digits: digits,
    };
    let mut channels = Vec::new();
    if let Some(chs) = arr(clip, "channels") {
        for ch in chs {
            let target = &ch["target"];
            channels.push(Channel {
                kind: s(target, "kind").unwrap_or("").to_string(),
                name: s(target, "name").unwrap_or("").to_string(),
                property: s(target, "property").unwrap_or("").to_string(),
                keys: arr(ch, "keys")
                    .map(|ks| {
                        ks.iter()
                            .map(|k| {
                                (
                                    k.get("frame").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                                    s(k, "interp").unwrap_or("step").to_string(),
                                    k.get("value").cloned().unwrap_or(Value::Null),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
    }
    let rate = {
        let r = &clip["rate"];
        let num = r.get("num").and_then(|x| x.as_f64()).unwrap_or(30.0);
        let den = r.get("den").and_then(|x| x.as_f64()).unwrap_or(1.0);
        (num / den) as f32
    };
    let range = {
        let r = &clip["range"];
        (
            r.get("start").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            r.get("end").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        )
    };
    Ok(BoundClip {
        bound,
        channels,
        sidecar: sidecar_from_json(sidecar)?,
        rate,
        range,
        name: s(clip, "name").unwrap_or("").to_string(),
    })
}
