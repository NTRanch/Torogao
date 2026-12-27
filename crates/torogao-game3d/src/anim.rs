//! The animation state machine (spec §3): states play one
//! clip or one segment chain; transitions evaluate once per
//! tick in document order, first match wins; crossfades
//! blend bone TRS linearly (quaternions slerp) over
//! `blend_ticks`. Clips are `torogao-motion-clip/1`
//! documents bound against the actor model's skeleton.
//!
//! Clip frame addressing: motion-clip is canonical 60 Hz
//! and the layer tick is 1/60 s, so one anim tick advances
//! a clip by exactly one frame. Segment `from`/`to` address
//! clip frames (spec §3).

use std::collections::BTreeMap;

use torogao_motion_clip::{BonePose, BoundClip, Clip, SkeletonDef};
use torogao_render3d::math::Quat;
use torogao_render3d::model::Model;

use crate::error::{Game3dError, Result};
use crate::spec::{AnimCond, AnimDoc, FlagVal, StatePlay, parse_anim_cond};

/// A `SkeletonDef` over a render3d model's skin: bones are
/// the skin joints in skin order, rest TRS from the joint
/// nodes' locals. The def document bytes are the canonical
/// JSON of that bone table — the bytes a clip's
/// `skeleton.sha256` pins.
pub struct ModelSkeleton {
    token: String,
    document: String,
    bones: Vec<torogao_motion_clip::BoneDef>,
}

impl ModelSkeleton {
    pub fn new(model: &Model, token: &str) -> ModelSkeleton {
        let mut bones = Vec::with_capacity(model.skin.joints.len());
        let mut rows = Vec::with_capacity(model.skin.joints.len());
        for &node_idx in &model.skin.joints {
            let node = &model.nodes[node_idx];
            bones.push(torogao_motion_clip::BoneDef {
                name: node.name.clone(),
                rest_translation: node.translation,
                rest_rotation: node.rotation,
                rest_scale: node.scale,
            });
            rows.push(format!(
                "{{\"name\":{},\"rest_translation\":{},\"rest_rotation\":{},\"rest_scale\":{}}}",
                serde_json::to_string(&node.name).expect("string serialisation"),
                num_arr(&node.translation),
                num_arr(&node.rotation),
                num_arr(&node.scale),
            ));
        }
        ModelSkeleton {
            token: token.to_string(),
            document: format!(
                "{{\"def\":{},\"bones\":[{}]}}",
                serde_json::to_string(token).expect("string serialisation"),
                rows.join(",")
            ),
            bones,
        }
    }
    pub fn document_bytes(&self) -> &[u8] {
        self.document.as_bytes()
    }
    pub fn sha256(&self) -> String {
        torogao_motion_clip::sha256_hex(self.document_bytes())
    }
}

fn num_arr(v: &[f64]) -> String {
    let parts: Vec<String> = v
        .iter()
        .map(|x| serde_json::to_string(x).expect("number serialisation"))
        .collect();
    format!("[{}]", parts.join(","))
}

impl SkeletonDef for ModelSkeleton {
    fn def_token(&self) -> &str {
        &self.token
    }
    fn document_bytes(&self) -> &[u8] {
        self.document.as_bytes()
    }
    fn bones(&self) -> &[torogao_motion_clip::BoneDef] {
        &self.bones
    }
}

/// No scalar channels: fixture and corpus clips for this
/// layer are body-only (face channels belong to the face
/// stack, not the game layer).
pub struct NoChannels;
impl torogao_motion_clip::ChannelDecls for NoChannels {
    fn channel(&self, _name: &str) -> Option<torogao_motion_clip::ChannelDef> {
        None
    }
}

/// Parse a motion-clip document for this layer, enforcing
/// the zero-events law (spec §3) before the format's own
/// field-strict parser runs: an `events` key anywhere in
/// the document is a refusal by name.
pub fn parse_clip_document(source: &str, bytes: &[u8]) -> Result<Clip> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| Game3dError::Clip {
        source: source.into(),
        msg: format!("JSON parse failed: {e}"),
    })?;
    if contains_events(&v) {
        return Err(Game3dError::ClipEventsForbidden {
            source: source.into(),
        });
    }
    torogao_motion_clip::parse_document(bytes).map_err(|e| Game3dError::Clip {
        source: source.into(),
        msg: e.to_string(),
    })
}

fn contains_events(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Object(m) => m.contains_key("events") || m.values().any(contains_events),
        serde_json::Value::Array(a) => a.iter().any(contains_events),
        _ => false,
    }
}

/// One actor's running animation state machine.
pub struct AnimMachine<'a> {
    doc: &'a AnimDoc,
    clips: BTreeMap<String, BoundClip<'a>>,
    state: String,
    /// Ticks since the current state was entered; the
    /// sampled frame is `tick` (clamped/wrapped by play).
    tick: u32,
    prev: Option<(String, u32)>,
    blend_left: u32,
    /// Set when a non-looping play finished on a past tick;
    /// consumed by the `end` condition and profile
    /// `anim_end`.
    ended: bool,
}

impl<'a> AnimMachine<'a> {
    /// Bind against caller-owned clips (keyed by the anim
    /// document's clip *names*): the caller keeps the
    /// `Clip`s alive for the machine's whole life, the same
    /// borrow discipline as render3d's `ArcInputs`.
    pub fn bind(
        doc: &'a AnimDoc,
        skeleton: &'a ModelSkeleton,
        clips_in: &'a BTreeMap<String, Clip>,
    ) -> Result<AnimMachine<'a>> {
        let mut clips = BTreeMap::new();
        for (name, clip_ref) in &doc.clips {
            let clip = clips_in.get(name).ok_or_else(|| Game3dError::MissingRef {
                doc: "anim".into(),
                kind: "loaded clip".into(),
                id: name.clone(),
            })?;
            if let Some(pin) = &clip_ref.sha256 {
                let actual = torogao_motion_clip::sha256_hex(clip.to_canonical_json().as_bytes());
                if &actual != pin {
                    return Err(Game3dError::Clip {
                        source: clip_ref.source.clone(),
                        msg: format!(
                            "sha256 pin mismatch: document pins {pin}, clip hashes to {actual}"
                        ),
                    });
                }
            }
            let bound =
                BoundClip::bind(clip, skeleton, &NoChannels).map_err(|e| Game3dError::Clip {
                    source: clip_ref.source.clone(),
                    msg: e.to_string(),
                })?;
            clips.insert(name.clone(), bound);
        }
        // Cross-reference validation (spec §1: missing id
        // references are named validation errors).
        for state in &doc.states {
            match &state.play {
                StatePlay::Clip { clip } => {
                    if !doc.clips.contains_key(clip) {
                        return Err(Game3dError::MissingRef {
                            doc: "anim".into(),
                            kind: "clip".into(),
                            id: clip.clone(),
                        });
                    }
                }
                StatePlay::Segments { chain } => {
                    let segs = doc
                        .segments
                        .get(chain)
                        .ok_or_else(|| Game3dError::MissingRef {
                            doc: "anim".into(),
                            kind: "segment chain".into(),
                            id: chain.clone(),
                        })?;
                    for seg in segs {
                        if !doc.clips.contains_key(&seg.clip) {
                            return Err(Game3dError::MissingRef {
                                doc: "anim".into(),
                                kind: "clip".into(),
                                id: seg.clip.clone(),
                            });
                        }
                    }
                }
            }
        }
        if doc.state(&doc.initial).is_none() {
            return Err(Game3dError::MissingRef {
                doc: "anim".into(),
                kind: "initial state".into(),
                id: doc.initial.clone(),
            });
        }
        for t in &doc.transitions {
            if t.from != "*" && doc.state(&t.from).is_none() {
                return Err(Game3dError::MissingRef {
                    doc: "anim".into(),
                    kind: "transition from-state".into(),
                    id: t.from.clone(),
                });
            }
            if doc.state(&t.to).is_none() {
                return Err(Game3dError::MissingRef {
                    doc: "anim".into(),
                    kind: "transition to-state".into(),
                    id: t.to.clone(),
                });
            }
        }
        Ok(AnimMachine {
            doc,
            clips,
            state: doc.initial.clone(),
            tick: 0,
            prev: None,
            blend_left: 0,
            ended: false,
        })
    }

    pub fn state(&self) -> &str {
        &self.state
    }
    pub fn tick(&self) -> u32 {
        self.tick
    }
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Force a state (profile entry / staging `play` /
    /// savestate restore). A no-op when already there, so a
    /// staging's opening `play` never restarts its own
    /// state's clip.
    pub fn set_state(&mut self, name: &str, tick: u32) {
        if self.state == name && tick == self.tick {
            return;
        }
        self.prev = None;
        self.blend_left = 0;
        self.state = name.to_string();
        self.tick = tick;
        self.ended = self.play_finished(name, tick);
    }

    fn play_duration(&self, state: &str) -> Option<u32> {
        let st = self.doc.state(state)?;
        match &st.play {
            StatePlay::Clip { clip } => self.clips.get(clip).map(|c| c_frames(c)),
            StatePlay::Segments { chain } => self
                .doc
                .segments
                .get(chain)
                .map(|segs| segs.iter().map(|s| s.to - s.from).sum()),
        }
    }

    fn play_finished(&self, state: &str, tick: u32) -> bool {
        let st = match self.doc.state(state) {
            Some(s) => s,
            None => return true,
        };
        if st.loop_ {
            return false;
        }
        match self.play_duration(state) {
            Some(d) => tick >= d,
            None => true,
        }
    }

    /// Advance one tick (spec §6 step 4): evaluate
    /// transitions against this tick's triggers, then
    /// advance local time. Returns the state entered this
    /// tick, if a transition fired.
    pub fn step(
        &mut self,
        triggers: &[String],
        speed: f64,
        flags: &BTreeMap<String, FlagVal>,
    ) -> Option<String> {
        let mut entered = None;
        for t in &self.doc.transitions {
            if t.from != "*" && t.from != self.state {
                continue;
            }
            if t.from == "*" && t.to == self.state {
                continue;
            }
            let cond =
                parse_anim_cond("anim", &t.on).expect("conditions are validated at parse time");
            let hit = match cond {
                AnimCond::Trigger(name) => triggers.iter().any(|x| x == &name),
                AnimCond::End => self.play_finished(&self.state, self.tick),
                AnimCond::SpeedGt(x) => speed > x,
                AnimCond::SpeedLe(x) => speed <= x,
                AnimCond::Flag(name) => flags.get(&name).map(FlagVal::truthy).unwrap_or(false),
                AnimCond::NoFlag(name) => !flags.get(&name).map(FlagVal::truthy).unwrap_or(false),
            };
            if hit {
                self.prev = Some((self.state.clone(), self.tick));
                self.blend_left = self.doc.blend_ticks;
                self.state = t.to.clone();
                self.tick = 0;
                self.ended = false;
                entered = Some(t.to.clone());
                break;
            }
        }
        if self.blend_left > 0 {
            self.blend_left -= 1;
            if self.blend_left == 0 {
                self.prev = None;
            }
        }
        self.tick += 1;
        if let Some((_, pt)) = &mut self.prev {
            *pt += 1;
        }
        if self.play_finished(&self.state, self.tick) {
            self.ended = true;
        }
        entered
    }

    fn sample_play(&self, state: &str, tick: u32) -> Result<Vec<(String, BonePose)>> {
        let st = self
            .doc
            .state(state)
            .ok_or_else(|| Game3dError::MissingRef {
                doc: "anim".into(),
                kind: "state".into(),
                id: state.into(),
            })?;
        let (clip_name, frame) = match &st.play {
            StatePlay::Clip { clip } => {
                let bound = &self.clips[clip];
                let frames = c_frames(bound);
                let f = if st.loop_ {
                    tick % frames.max(1)
                } else {
                    tick.min(frames.saturating_sub(1))
                };
                (clip.clone(), f)
            }
            StatePlay::Segments { chain } => {
                let segs = &self.doc.segments[chain];
                let total: u32 = segs.iter().map(|s| s.to - s.from).sum();
                let mut local = if st.loop_ {
                    tick % total.max(1)
                } else {
                    tick.min(total.saturating_sub(1))
                };
                let mut chosen = (&segs[segs.len() - 1].clip, segs[segs.len() - 1].to - 1);
                for seg in segs {
                    let len = seg.to - seg.from;
                    if local < len {
                        chosen = (&seg.clip, seg.from + local);
                        break;
                    }
                    local -= len;
                }
                (chosen.0.clone(), chosen.1)
            }
        };
        let bound = &self.clips[&clip_name];
        let frame = bound.evaluate_frame(frame).map_err(|e| Game3dError::Clip {
            source: clip_name.clone(),
            msg: e.to_string(),
        })?;
        Ok(frame.bones)
    }

    /// The current pose: bones in SkeletonDef order,
    /// crossfade-blended while a transition blend runs.
    pub fn pose(&self) -> Result<Vec<(String, BonePose)>> {
        let current = self.sample_play(&self.state, self.tick)?;
        if let Some((prev_state, prev_tick)) = &self.prev {
            let prev = self.sample_play(prev_state, *prev_tick)?;
            let total = self.doc.blend_ticks.max(1);
            let t = 1.0 - (self.blend_left as f64 / total as f64);
            let mut out = Vec::with_capacity(current.len());
            for ((name, cur), (_, old)) in current.iter().zip(prev.iter()) {
                out.push((name.clone(), blend_pose(old, cur, t)));
            }
            return Ok(out);
        }
        Ok(current)
    }
}

fn c_frames(bound: &BoundClip<'_>) -> u32 {
    bound.clip().frames
}

fn blend_pose(a: &BonePose, b: &BonePose, t: f64) -> BonePose {
    let lerp = |x: f64, y: f64| x + (y - x) * t;
    BonePose {
        translation: [
            lerp(a.translation[0], b.translation[0]),
            lerp(a.translation[1], b.translation[1]),
            lerp(a.translation[2], b.translation[2]),
        ],
        rotation: {
            let q = Quat::slerp(
                Quat::from_array(a.rotation),
                Quat::from_array(b.rotation),
                t,
            );
            [q.x, q.y, q.z, q.w]
        },
        scale: [
            lerp(a.scale[0], b.scale[0]),
            lerp(a.scale[1], b.scale[1]),
            lerp(a.scale[2], b.scale[2]),
        ],
    }
}
