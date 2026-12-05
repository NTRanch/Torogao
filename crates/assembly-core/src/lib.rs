//! assembly-core — runtime character assembly grammar (shared core).
//!
//! The character at runtime is an *assembly*, not a mesh:
//! - one shared [`Skeleton`] is the source of truth;
//! - body parts and wearables are separate skinned meshes ([`Part`]) bound
//!   to that skeleton and seated in named [`Slot`]s;
//! - a single pose is evaluated once on the skeleton and every part skins
//!   from the same bone matrices (leader-pose semantics);
//! - shape variation is a set of named sliders ([`MorphSet`]) applied
//!   simultaneously to the body and to every worn part that carries a
//!   conforming delta for the same morph name, plus optional per-bone
//!   scale channels on the shared skeleton — one item fits body variants;
//! - non-skinned props attach to named [`Socket`]s on bones;
//! - worn parts declare occlusion regions; body vertices in an occluded
//!   region are masked out of the posed output (hide-under-clothing).
//!
//! Contracts (Tiger Style): all collections are bounded at build time
//! ([`Limits`]); every fallible operation returns [`AssemblyError`] with a
//! named cause; nothing panics on bad input. Deterministic: identical
//! manifest + library + pose inputs give byte-identical posed output.

use std::collections::BTreeMap;
use std::fmt;

// ---------------------------------------------------------------- math

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
    pub fn new(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }
    pub fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    pub fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    pub fn scale(self, s: f32) -> Vec3 {
        Vec3::new(self.x * s, self.y * s, self.z * s)
    }
    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
}

/// Axis-angle rotation, angle in radians. Right-handed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quat {
    pub const IDENTITY: Quat = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Quat {
        let l = axis.len();
        assert!(l > 0.0, "rotation axis must be non-zero");
        let s = (angle * 0.5).sin() / l;
        Quat { x: axis.x * s, y: axis.y * s, z: axis.z * s, w: (angle * 0.5).cos() }
    }
    pub fn mul(self, o: Quat) -> Quat {
        Quat {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }
    pub fn rotate(self, v: Vec3) -> Vec3 {
        // v' = v + 2 * cross(q.xyz, cross(q.xyz, v) + w*v)
        let q = Vec3::new(self.x, self.y, self.z);
        let uv = Vec3::new(
            q.y * v.z - q.z * v.y,
            q.z * v.x - q.x * v.z,
            q.x * v.y - q.y * v.x,
        );
        let uuv = Vec3::new(
            q.y * uv.z - q.z * uv.y,
            q.z * uv.x - q.x * uv.z,
            q.x * uv.y - q.y * uv.x,
        );
        v.add(uv.scale(2.0 * self.w)).add(uuv.scale(2.0))
    }
    /// Spherical-linear interpolation; `t` clamped to [0,1].
    pub fn slerp(a: Quat, b: Quat, t: f32) -> Quat {
        let t = t.clamp(0.0, 1.0);
        let mut dot = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w;
        let mut b = b;
        if dot < 0.0 {
            dot = -dot;
            b = Quat { x: -b.x, y: -b.y, z: -b.z, w: -b.w };
        }
        if dot > 0.9995 {
            let r = Quat {
                x: a.x + t * (b.x - a.x),
                y: a.y + t * (b.y - a.y),
                z: a.z + t * (b.z - a.z),
                w: a.w + t * (b.w - a.w),
            };
            let l = (r.x * r.x + r.y * r.y + r.z * r.z + r.w * r.w).sqrt();
            return Quat { x: r.x / l, y: r.y / l, z: r.z / l, w: r.w / l };
        }
        let theta = dot.clamp(-1.0, 1.0).acos();
        let s = theta.sin();
        let wa = ((1.0 - t) * theta).sin() / s;
        let wb = (t * theta).sin() / s;
        Quat {
            x: wa * a.x + wb * b.x,
            y: wa * a.y + wb * b.y,
            z: wa * a.z + wb * b.z,
            w: wa * a.w + wb * b.w,
        }
    }
}

/// Translation + rotation + uniform scale. The only transform the grammar
/// carries; non-uniform scale is expressed through morphs, never bones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub t: Vec3,
    pub r: Quat,
    pub s: f32,
}

impl Transform {
    pub const IDENTITY: Transform = Transform { t: Vec3::ZERO, r: Quat::IDENTITY, s: 1.0 };
    pub fn apply(self, v: Vec3) -> Vec3 {
        self.r.rotate(v.scale(self.s)).add(self.t)
    }
    /// `self ∘ inner`: apply `inner` first, then `self`.
    pub fn compose(self, inner: Transform) -> Transform {
        Transform {
            t: self.apply(inner.t),
            r: self.r.mul(inner.r),
            s: self.s * inner.s,
        }
    }
    pub fn inverse(self) -> Transform {
        let inv_r = Quat { x: -self.r.x, y: -self.r.y, z: -self.r.z, w: self.r.w };
        let inv_s = 1.0 / self.s;
        Transform { t: inv_r.rotate(self.t.scale(-inv_s)), r: inv_r, s: inv_s }
    }
}

// ---------------------------------------------------------------- limits

/// Hard bounds, checked at build time. Exceeding any bound is an error,
/// never a truncation.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_bones: usize,
    pub max_parts: usize,
    pub max_verts_per_part: usize,
    pub max_morphs_per_part: usize,
    pub max_sockets: usize,
    pub max_sliders: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_bones: 256,
            max_parts: 64,
            max_verts_per_part: 200_000,
            max_morphs_per_part: 128,
            max_sockets: 64,
            max_sliders: 64,
        }
    }
}

// ---------------------------------------------------------------- errors

#[derive(Clone, Debug, PartialEq)]
pub enum AssemblyError {
    LimitExceeded(&'static str),
    SkeletonMismatch { part: String, expected: u64, found: u64 },
    DuplicateSlot { slot: Slot },
    UnknownPart { id: String },
    UnknownSlotPart { slot: Slot },
    UnknownBone { name: String },
    UnknownSocket { name: String },
    /// A worn part lacks a conforming delta for an active body morph and is
    /// not listed as exempt for it — "one item fits all" would be a lie.
    ConformMissing { part: String, morph: String },
    BadWeights { part: String, vertex: usize },
    MorphShapeMismatch { part: String, morph: String },
    EmptyAssembly,
}

impl fmt::Display for AssemblyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AssemblyError::LimitExceeded(w) => write!(f, "limit exceeded: {w}"),
            AssemblyError::SkeletonMismatch { part, expected, found } => write!(
                f,
                "part '{part}' bound to skeleton {found:#x}, assembly skeleton is {expected:#x}"
            ),
            AssemblyError::DuplicateSlot { slot } => write!(f, "slot {slot:?} filled twice"),
            AssemblyError::UnknownPart { id } => write!(f, "unknown part id '{id}'"),
            AssemblyError::UnknownSlotPart { slot } => write!(f, "no part seated in slot {slot:?}"),
            AssemblyError::UnknownBone { name } => write!(f, "unknown bone '{name}'"),
            AssemblyError::UnknownSocket { name } => write!(f, "unknown socket '{name}'"),
            AssemblyError::ConformMissing { part, morph } => {
                write!(f, "part '{part}' has no conforming delta for active morph '{morph}'")
            }
            AssemblyError::BadWeights { part, vertex } => {
                write!(f, "part '{part}' vertex {vertex}: weights do not sum to 1")
            }
            AssemblyError::MorphShapeMismatch { part, morph } => write!(
                f,
                "part '{part}' morph '{morph}': delta count != vertex count"
            ),
            AssemblyError::EmptyAssembly => write!(f, "assembly has no parts"),
        }
    }
}
impl std::error::Error for AssemblyError {}

pub type Result<T> = std::result::Result<T, AssemblyError>;

pub mod character;

// ---------------------------------------------------------------- skeleton

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_local: Transform,
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    pub bones: Vec<Bone>,
    /// FNV-1a over bone names, parents and quantised rest translations.
    /// A part authored against a different skeleton cannot seat.
    pub hash: u64,
    pub rest_world: Vec<Transform>,
    index: BTreeMap<String, usize>,
}

fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

impl Skeleton {
    pub fn new(bones: Vec<Bone>, limits: &Limits) -> Result<Skeleton> {
        if bones.len() > limits.max_bones {
            return Err(AssemblyError::LimitExceeded("bones"));
        }
        let mut index = BTreeMap::new();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for (i, b) in bones.iter().enumerate() {
            index.insert(b.name.clone(), i);
            h = fnv(h, b.name.as_bytes());
            h = fnv(h, &b.parent.unwrap_or(usize::MAX).to_le_bytes());
            for c in [b.rest_local.t.x, b.rest_local.t.y, b.rest_local.t.z] {
                h = fnv(h, &(c * 1000.0).round().to_le_bytes()[..4]);
            }
        }
        let mut rest_world = vec![Transform::IDENTITY; bones.len()];
        for (i, b) in bones.iter().enumerate() {
            rest_world[i] = match b.parent {
                Some(p) => rest_world[p].compose(b.rest_local),
                None => b.rest_local,
            };
        }
        Ok(Skeleton { bones, hash: h, rest_world, index })
    }
    pub fn bone_index(&self, name: &str) -> Result<usize> {
        self.index
            .get(name)
            .copied()
            .ok_or_else(|| AssemblyError::UnknownBone { name: name.to_string() })
    }
    /// Skinning matrix per bone for a pose: world(pose) ∘ inverse(world(rest)),
    /// with per-bone scale channels (body-variant bone scaling) folded into
    /// the posed local transform before FK.
    pub fn skin_matrices(&self, pose: &Pose) -> Vec<Transform> {
        let mut world = vec![Transform::IDENTITY; self.bones.len()];
        for (i, b) in self.bones.iter().enumerate() {
            let local = pose.local(i, b.rest_local, self.bones.len());
            world[i] = match b.parent {
                Some(p) => world[p].compose(local),
                None => local,
            };
        }
        world
            .iter()
            .zip(self.rest_world.iter())
            .map(|(w, r)| w.compose(r.inverse()))
            .collect()
    }
}

/// A pose: per-bone local rotation overrides + per-bone uniform scale
/// channels. Bones not named ride their rest transform (leader pose: the
/// one pose every part follows).
#[derive(Clone, Debug, Default)]
pub struct Pose {
    pub rotations: BTreeMap<usize, Quat>,
    pub scales: BTreeMap<usize, f32>,
}

impl Pose {
    pub fn local(&self, bone: usize, rest: Transform, _nbones: usize) -> Transform {
        Transform {
            t: rest.t,
            r: self.rotations.get(&bone).copied().unwrap_or(rest.r),
            s: rest.s * self.scales.get(&bone).copied().unwrap_or(1.0),
        }
    }
}

/// A deterministic two-keyframe clip over bone rotations. Sampling is a
/// pure function of `t` — the estate freeze rule (runtime does not go
/// neural; a clip is data).
#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    /// (time, bone name, rotation) keys, sorted by time.
    pub keys: Vec<(f32, String, Quat)>,
    pub duration: f32,
}

impl Clip {
    pub fn sample(&self, skel: &Skeleton, t: f32) -> Pose {
        let mut pose = Pose::default();
        let mut by_bone: BTreeMap<usize, Vec<(f32, Quat)>> = BTreeMap::new();
        for (kt, name, q) in &self.keys {
            if let Ok(bi) = skel.bone_index(name) {
                by_bone.entry(bi).or_default().push((*kt, *q));
            }
        }
        for (bi, mut ks) in by_bone {
            ks.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let q = if t <= ks[0].0 {
                ks[0].1
            } else if t >= ks[ks.len() - 1].0 {
                ks[ks.len() - 1].1
            } else {
                let mut out = ks[ks.len() - 1].1;
                for w in ks.windows(2) {
                    if t >= w[0].0 && t <= w[1].0 {
                        let span = w[1].0 - w[0].0;
                        let f = if span > 0.0 { (t - w[0].0) / span } else { 0.0 };
                        out = Quat::slerp(w[0].1, w[1].1, f);
                        break;
                    }
                }
                out
            };
            pose.rotations.insert(bi, q);
        }
        pose
    }
}

// ---------------------------------------------------------------- parts

/// Named body region a vertex belongs to; the unit of hide-under-clothing
/// masking. Mirrors the Y-1 partition grammar's regional split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Region {
    Head,
    Neck,
    Torso,
    ArmL,
    ArmR,
    Pelvis,
    LegL,
    LegR,
}

/// The slot table: where a part seats on the assembly. Two parts in one
/// slot is a build error; swapping is reseating a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    Head,
    Hair,
    Torso,
    Arms,
    Legs,
    GarmentTorso,
    GarmentLegs,
    AccessoryHead,
}

#[derive(Clone, Debug)]
pub struct Vertex {
    pub pos: Vec3,
    /// (bone index, weight) pairs; weights must sum to 1 (±1e-4).
    pub weights: Vec<(usize, f32)>,
    pub region: Region,
}

#[derive(Clone, Debug)]
pub struct Morph {
    pub name: String,
    pub deltas: Vec<Vec3>,
}

/// One skinned mesh bound to the shared skeleton, carrying its Y-1
/// partition class so the runtime assembly and the authoring manifest
/// speak the same vocabulary.
#[derive(Clone, Debug)]
pub struct Part {
    pub id: String,
    pub slot: Slot,
    /// Y-1 `y1-partition-vocabulary/1` class id, e.g. "garment-accessory".
    pub partition_class: String,
    pub skeleton_hash: u64,
    pub verts: Vec<Vertex>,
    pub tris: Vec<[u32; 3]>,
    pub morphs: Vec<Morph>,
    /// Regions this part hides on parts seated *below* it (garments hide
    /// body). Empty for body parts.
    pub occludes: Vec<Region>,
    /// Morph names this part is exempt from conforming to (e.g. hair does
    /// not follow a torso bulk morph). Exemption is declared, never assumed.
    pub conform_exempt: Vec<String>,
}

impl Part {
    fn validate(&self, limits: &Limits) -> Result<()> {
        if self.verts.len() > limits.max_verts_per_part {
            return Err(AssemblyError::LimitExceeded("verts per part"));
        }
        if self.morphs.len() > limits.max_morphs_per_part {
            return Err(AssemblyError::LimitExceeded("morphs per part"));
        }
        for (i, v) in self.verts.iter().enumerate() {
            let sum: f32 = v.weights.iter().map(|w| w.1).sum();
            if (sum - 1.0).abs() > 1e-4 {
                return Err(AssemblyError::BadWeights { part: self.id.clone(), vertex: i });
            }
        }
        for m in &self.morphs {
            if m.deltas.len() != self.verts.len() {
                return Err(AssemblyError::MorphShapeMismatch {
                    part: self.id.clone(),
                    morph: m.name.clone(),
                });
            }
        }
        Ok(())
    }
    fn morph_delta(&self, name: &str) -> Option<&Vec<Vec3>> {
        self.morphs.iter().find(|m| m.name == name).map(|m| &m.deltas)
    }
}

/// Non-skinned prop mount point: a bone plus a local offset.
#[derive(Clone, Debug)]
pub struct Socket {
    pub name: String,
    pub bone: usize,
    pub local: Transform,
}

/// A rigid prop mesh (positions only; it follows its socket's bone).
#[derive(Clone, Debug)]
pub struct Prop {
    pub id: String,
    pub verts: Vec<Vec3>,
}

// ---------------------------------------------------------------- manifest

/// `assembly-manifest/1`: the runtime counterpart of Y-1's
/// `partition-manifest/1`. Human-editable data: slot → part id, active
/// morph sliders, bone-scale sliders, socket → prop id.
#[derive(Clone, Debug)]
pub struct Manifest {
    pub character: String,
    pub skeleton_hash: u64,
    /// Slot → part id, in slot order.
    pub seats: Vec<(Slot, String)>,
    /// Morph name → slider value in [0,1]. Applied to body AND wearables.
    pub morph_sliders: BTreeMap<String, f32>,
    /// Bone name → uniform scale. Applied on the shared skeleton, so every
    /// bound part follows (the second conforming channel).
    pub bone_scales: BTreeMap<String, f32>,
    /// Socket name → prop id.
    pub attachments: Vec<(String, String)>,
}

// ---------------------------------------------------------------- assembly

pub struct Assembly {
    pub skeleton: Skeleton,
    pub parts: Vec<Part>,
    pub sockets: Vec<Socket>,
    pub props: BTreeMap<String, Prop>,
    pub manifest: Manifest,
    limits: Limits,
}

/// Posed output for one part: skinned, morphed positions and the mask of
/// vertices hidden by occlusion (hidden verts are still computed — the
/// mask is data, the renderer decides).
pub struct PosedPart {
    pub part_id: String,
    pub slot: Slot,
    pub positions: Vec<Vec3>,
    pub hidden: Vec<bool>,
}

pub struct PosedAssembly {
    pub parts: Vec<PosedPart>,
    /// Prop id → world positions.
    pub props: Vec<(String, Vec<Vec3>)>,
}

impl Assembly {
    /// Build and fully validate an assembly from a part library + manifest.
    /// Fail-closed: any part bound to another skeleton, any duplicate slot,
    /// any non-exempt worn part missing a conforming delta for an active
    /// morph, is a build error.
    pub fn build(
        skeleton: Skeleton,
        library: &[Part],
        sockets: Vec<Socket>,
        props: Vec<Prop>,
        manifest: Manifest,
        limits: Limits,
    ) -> Result<Assembly> {
        if manifest.seats.len() > limits.max_parts {
            return Err(AssemblyError::LimitExceeded("parts"));
        }
        if sockets.len() > limits.max_sockets {
            return Err(AssemblyError::LimitExceeded("sockets"));
        }
        if manifest.morph_sliders.len() > limits.max_sliders {
            return Err(AssemblyError::LimitExceeded("sliders"));
        }
        let mut parts: Vec<Part> = Vec::new();
        for (slot, id) in &manifest.seats {
            if parts.iter().any(|p: &Part| p.slot == *slot) {
                return Err(AssemblyError::DuplicateSlot { slot: *slot });
            }
            let part = library
                .iter()
                .find(|p| &p.id == id)
                .ok_or_else(|| AssemblyError::UnknownPart { id: id.clone() })?
                .clone();
            if part.skeleton_hash != skeleton.hash || manifest.skeleton_hash != skeleton.hash {
                return Err(AssemblyError::SkeletonMismatch {
                    part: part.id.clone(),
                    expected: skeleton.hash,
                    found: part.skeleton_hash,
                });
            }
            if part.slot != *slot {
                return Err(AssemblyError::DuplicateSlot { slot: *slot });
            }
            part.validate(&limits)?;
            parts.push(part);
        }
        if parts.is_empty() {
            return Err(AssemblyError::EmptyAssembly);
        }
        // Conformance: every active morph (slider > 0) must be carried by
        // every seated part, or the part must declare an exemption.
        for (name, value) in &manifest.morph_sliders {
            if *value <= 0.0 {
                continue;
            }
            for part in &parts {
                if part.morph_delta(name).is_none()
                    && !part.conform_exempt.iter().any(|e| e == name)
                {
                    return Err(AssemblyError::ConformMissing {
                        part: part.id.clone(),
                        morph: name.clone(),
                    });
                }
            }
        }
        // Attachments must name real sockets.
        for (sock, _) in &manifest.attachments {
            if !sockets.iter().any(|s| &s.name == sock) {
                return Err(AssemblyError::UnknownSocket { name: sock.clone() });
            }
        }
        let props = props.into_iter().map(|p| (p.id.clone(), p)).collect();
        Ok(Assembly { skeleton, parts, sockets, props, manifest, limits })
    }

    /// Runtime part-swap: reseat one slot with another library part.
    /// Re-validates skeleton binding and morph conformance for the new
    /// occupant before the swap commits; on error the assembly is
    /// unchanged (the swap is a transaction).
    pub fn swap(&mut self, library: &[Part], slot: Slot, new_id: &str) -> Result<()> {
        let part = library
            .iter()
            .find(|p| p.id == new_id)
            .ok_or_else(|| AssemblyError::UnknownPart { id: new_id.to_string() })?
            .clone();
        if part.skeleton_hash != self.skeleton.hash {
            return Err(AssemblyError::SkeletonMismatch {
                part: part.id.clone(),
                expected: self.skeleton.hash,
                found: part.skeleton_hash,
            });
        }
        if part.slot != slot {
            return Err(AssemblyError::DuplicateSlot { slot });
        }
        part.validate(&self.limits)?;
        for (name, value) in &self.manifest.morph_sliders {
            if *value > 0.0
                && part.morph_delta(name).is_none()
                && !part.conform_exempt.iter().any(|e| e == name)
            {
                return Err(AssemblyError::ConformMissing {
                    part: part.id.clone(),
                    morph: name.clone(),
                });
            }
        }
        match self.parts.iter_mut().find(|p| p.slot == slot) {
            Some(seat) => *seat = part,
            None => return Err(AssemblyError::UnknownSlotPart { slot }),
        }
        for seat in self.manifest.seats.iter_mut() {
            if seat.0 == slot {
                seat.1 = new_id.to_string();
            }
        }
        Ok(())
    }

    /// Set a morph slider at runtime. Worn parts lacking a conforming delta
    /// (and no exemption) reject the change — the slider never silently
    /// deforms the body out from under a garment.
    pub fn set_slider(&mut self, name: &str, value: f32) -> Result<()> {
        let value = value.clamp(0.0, 1.0);
        if value > 0.0 {
            for part in &self.parts {
                if part.morph_delta(name).is_none()
                    && !part.conform_exempt.iter().any(|e| e == name)
                {
                    return Err(AssemblyError::ConformMissing {
                        part: part.id.clone(),
                        morph: name.to_string(),
                    });
                }
            }
        }
        self.manifest.morph_sliders.insert(name.to_string(), value);
        Ok(())
    }

    /// Pose the whole assembly as one character: one pose evaluated on the
    /// shared skeleton; every part skins from the same matrices
    /// (leader-pose); morphs applied in bind space before skinning; bone
    /// scales ride the pose; props follow their socket bone rigidly.
    pub fn pose(&self, clip: &Clip, t: f32) -> PosedAssembly {
        let mut pose = clip.sample(&self.skeleton, t);
        for (bone_name, s) in &self.manifest.bone_scales {
            if let Ok(bi) = self.skeleton.bone_index(bone_name) {
                pose.scales.insert(bi, *s);
            }
        }
        let skin = self.skeleton.skin_matrices(&pose);
        // World bone transforms for sockets: skin ∘ rest_world.
        let world: Vec<Transform> = skin
            .iter()
            .zip(self.skeleton.rest_world.iter())
            .map(|(s, r)| s.compose(*r))
            .collect();

        // Occlusion: union of regions hidden by any seated part.
        let mut occluded: Vec<Region> = Vec::new();
        for p in &self.parts {
            for r in &p.occludes {
                if !occluded.contains(r) {
                    occluded.push(*r);
                }
            }
        }

        let mut out_parts = Vec::with_capacity(self.parts.len());
        for part in &self.parts {
            let mut positions = Vec::with_capacity(part.verts.len());
            let mut hidden = Vec::with_capacity(part.verts.len());
            for (vi, v) in part.verts.iter().enumerate() {
                let mut p = v.pos;
                for (name, value) in &self.manifest.morph_sliders {
                    if *value != 0.0 {
                        if let Some(d) = part.morph_delta(name) {
                            p = p.add(d[vi].scale(*value));
                        }
                    }
                }
                let mut skinned = Vec3::ZERO;
                for (bi, w) in &v.weights {
                    skinned = skinned.add(skin[*bi].apply(p).scale(*w));
                }
                positions.push(skinned);
                // A part never hides its own occluding surface: the garment
                // that declares the occlusion stays visible.
                hidden.push(occluded.contains(&v.region) && part.occludes.is_empty());
            }
            out_parts.push(PosedPart {
                part_id: part.id.clone(),
                slot: part.slot,
                positions,
                hidden,
            });
        }

        let mut out_props = Vec::new();
        for (sock_name, prop_id) in &self.manifest.attachments {
            if let (Some(sock), Some(prop)) = (
                self.sockets.iter().find(|s| &s.name == sock_name),
                self.props.get(prop_id),
            ) {
                let m = world[sock.bone].compose(sock.local);
                out_props.push((prop_id.clone(), prop.verts.iter().map(|v| m.apply(*v)).collect()));
            }
        }
        PosedAssembly { parts: out_parts, props: out_props }
    }
}
