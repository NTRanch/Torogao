//! Spine binary (`.skel`) reader: Spine 4.2 binary format → the
//! estate skeleton model ([`SkeletonData`]), normalised exactly the
//! way [`crate::read_json`] normalises the JSON export of the same
//! version, so both readers feed the same pose evaluator and
//! compositor.
//!
//! Format facts are the Spine 4.2 binary layout as published by
//! Esoteric (spine-binary-format) and cross-checked field-by-field
//! against the 4.2 reference reader's read order (packed flag bytes,
//! per-frame IK flags, byte-quantised slot colours, influence-space
//! deform keys). Loader scale is 1 throughout: no value is rescaled.
//!
//! Scope: 4.2.x only. Other versions refuse by name — the packed
//! flag-byte grammar differs materially from 4.1 and earlier, and a
//! silent misread is worse than a refusal.
//!
//! Carriage ledger — everything the stream carries that the estate
//! model cannot hold is counted in [`BinaryCarriage`], never dropped
//! silently:
//! - `transform_constraints_expanded`: a transform constraint naming
//!   more than one bone is expanded to one model entry per bone (the
//!   read_json legacy precedent); its timelines and skin membership
//!   register on every expanded entry.
//! - `path_mix_y_dropped`: path-constraint mixY values that differ
//!   from mixX (the model carries a single translate mix, as the
//!   JSON format does). Equal values are not a loss and not counted.
//! - `two_color_curve_collapsed` / `ik_softness_curve_collapsed` /
//!   `transform_curve_collapsed` / `path_mix_curve_collapsed`:
//!   intervals whose per-channel Bézier segments differ where the
//!   model's evaluator samples a single segment (the first
//!   channel's segment is kept).
//! - `deform_influence_baked`: weighted-attachment deform keys
//!   are stored in the stream per influence (each influence's bind
//!   position has its own offset — that is how the runtime applies
//!   them), while the model carries one offset per vertex, as the
//!   JSON format does. A vertex whose influences share one offset
//!   converts exactly. Otherwise the per-influence offsets are
//!   baked to the single vertex offset that reproduces the same
//!   world-space displacement at the setup pose (solving the
//!   weight-blended bone-matrix system); under animation the two
//!   forms diverge only as the influence bones rotate relative to
//!   each other. `deform_bake_fallbacks` counts vertices whose
//!   blended matrix was singular and fell back to the
//!   weight-averaged offset.
//! - `sequences_partial`: attachment sequences; the model carries
//!   (count, start) — the stream's digits and setupIndex fields have
//!   no model home.
//! - `physics_fields_partial`: physics constraints whose six
//!   global flags have no model home. Wind and mix gained a model
//!   home in B2 (2026-12-27); the fields the model holds are
//!   carried in full, and the evaluator applies them (see
//!   `pose::Evaluator::evaluate_physics`).
//! - `curve_degenerate_intervals`: Bézier intervals with a zero
//!   time span, where the unit-space conversion would divide by
//!   zero; the time components fall back to the interval endpoints
//!   (0 for the first control point, 1 for the second). Intervals
//!   with a zero VALUE span are counted separately in
//!   `curve_flat_value_intervals`: they are exact, not a loss —
//!   the stream's writer derives the absolute control values from
//!   unit-space curves, so a flat channel's control values equal
//!   the frame value and the endpoint fallback reproduces the
//!   runtime's subdivided curve precisely.

use crate::model::*;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BinaryCarriage {
    pub transform_constraints_expanded: usize,
    pub path_mix_y_dropped: usize,
    pub two_color_curve_collapsed: usize,
    pub ik_softness_curve_collapsed: usize,
    pub transform_curve_collapsed: usize,
    pub path_mix_curve_collapsed: usize,
    pub deform_influence_baked: usize,
    pub deform_bake_fallbacks: usize,
    pub sequences_partial: usize,
    pub physics_fields_partial: usize,
    pub curve_degenerate_intervals: usize,
    pub curve_flat_value_intervals: usize,
}

/// Parse a Spine 4.2 binary skeleton into the estate model.
/// Fails unless the stream is consumed exactly: a desync anywhere
/// is an error, never a partial skeleton.
pub fn read_binary(bytes: &[u8]) -> Result<SkeletonData, String> {
    let mut carriage = BinaryCarriage::default();
    read_binary_counted(bytes, &mut carriage)
}

/// [`read_binary`] with the carriage ledger filled in.
pub fn read_binary_counted(
    bytes: &[u8],
    carriage: &mut BinaryCarriage,
) -> Result<SkeletonData, String> {
    let mut r = R { b: bytes, pos: 0 };
    let skel = parse_skeleton(&mut r, carriage)?;
    if r.pos != bytes.len() {
        return Err(format!(
            "spine binary: {} trailing bytes after final animation (offset {})",
            bytes.len() - r.pos,
            r.pos
        ));
    }
    Ok(skel)
}

// ---------------------------------------------------------------------
// Byte reader. Every read is bounds-checked; running off the end is
// an error naming the offset, which is what makes exact consumption
// a usable oracle.

struct R<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> R<'a> {
    fn err(&self, what: &str) -> String {
        format!("spine binary: {what} at offset {}", self.pos)
    }
    fn take(&mut self, n: usize, what: &str) -> Result<&'a [u8], String> {
        if self.pos + n > self.b.len() {
            return Err(self.err(&format!("unexpected end of stream reading {what}")));
        }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1, "byte")?[0])
    }
    fn bool(&mut self) -> Result<bool, String> {
        Ok(self.u8()? != 0)
    }
    fn i32(&mut self) -> Result<i32, String> {
        let s = self.take(4, "int")?;
        Ok(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn i64(&mut self) -> Result<i64, String> {
        let s = self.take(8, "long")?;
        Ok(i64::from_be_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }
    fn f32(&mut self) -> Result<f32, String> {
        let s = self.take(4, "float")?;
        Ok(f32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    /// ReadInt(true): unsigned LEB128-style varint, up to 5 bytes.
    fn varint(&mut self) -> Result<u32, String> {
        let mut result: u32 = 0;
        for i in 0..5 {
            let b = self.u8()?;
            result |= ((b & 0x7f) as u32) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(result);
            }
        }
        Ok(result)
    }
    fn count(&mut self, what: &str) -> Result<usize, String> {
        let n = self.varint()?;
        if n > 16_777_216 {
            return Err(self.err(&format!("implausible {what} count {n}")));
        }
        Ok(n as usize)
    }
    /// ReadInt(false): zigzag-decoded varint.
    fn varint_zig(&mut self) -> Result<i32, String> {
        let n = self.varint()?;
        Ok(((n >> 1) as i32) ^ -((n & 1) as i32))
    }
    /// ReadString: varint byte count; 0 = null, 1 = empty, else
    /// count-1 UTF-8 bytes.
    fn string(&mut self) -> Result<Option<String>, String> {
        let n = self.varint()?;
        match n {
            0 => Ok(None),
            1 => Ok(Some(String::new())),
            _ => {
                let bytes = self.take((n - 1) as usize, "string bytes")?;
                String::from_utf8(bytes.to_vec())
                    .map(Some)
                    .map_err(|_| self.err("invalid UTF-8 in string"))
            }
        }
    }
    fn string_req(&mut self, what: &str) -> Result<String, String> {
        self.string()?
            .ok_or_else(|| self.err(&format!("null {what}")))
    }
    /// ReadStringRef: varint index into the string table; 0 = null.
    fn string_ref(&mut self, strings: &[String]) -> Result<Option<String>, String> {
        let idx = self.varint()?;
        if idx == 0 {
            return Ok(None);
        }
        strings
            .get((idx - 1) as usize)
            .cloned()
            .map(Some)
            .ok_or_else(|| self.err(&format!("string ref {idx} out of table range")))
    }
}

fn rgba(c: i32) -> [f32; 4] {
    let c = c as u32;
    [
        ((c >> 24) & 0xff) as f32 / 255.0,
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
    ]
}

// ---------------------------------------------------------------------
// Curves. The stream stores Bézier control points in absolute
// time/value space; the model stores unit-space segments (see
// pose::bezier_y). Conversion is per channel.

fn unit_bezier(
    r: &mut R,
    t1: f32,
    v1: f32,
    t2: f32,
    v2: f32,
    carriage: &mut BinaryCarriage,
) -> Result<[f32; 4], String> {
    let cx1 = r.f32()?;
    let cy1 = r.f32()?;
    let cx2 = r.f32()?;
    let cy2 = r.f32()?;
    let dt = t2 - t1;
    let dv = v2 - v1;
    if dt == 0.0 {
        carriage.curve_degenerate_intervals += 1;
    }
    if dv == 0.0 {
        carriage.curve_flat_value_intervals += 1;
    }
    Ok([
        if dt == 0.0 { 0.0 } else { (cx1 - t1) / dt },
        if dv == 0.0 { 0.0 } else { (cy1 - v1) / dv },
        if dt == 0.0 { 1.0 } else { (cx2 - t1) / dt },
        if dv == 0.0 { 0.0 } else { (cy2 - v1) / dv },
    ])
}

/// Combine per-channel segments the way the evaluator reads them:
/// identical segments collapse to a single Bézier; differing
/// segments stay per-channel (BezierMulti).
fn combine_multi(segs: Vec<[f32; 4]>) -> Curve {
    if segs.len() > 1 && segs.iter().all(|s| *s == segs[0]) {
        return Curve::Bezier(segs[0]);
    }
    if segs.len() == 1 {
        return Curve::Bezier(segs[0]);
    }
    Curve::BezierMulti(segs)
}

/// Combine per-channel segments for a timeline whose evaluator
/// samples one segment only: identical segments collapse cleanly;
/// differing segments keep the first channel's and count the loss.
fn combine_first(segs: Vec<[f32; 4]>, counter: &mut usize) -> Curve {
    if segs.len() > 1 && !segs.iter().all(|s| *s == segs[0]) {
        *counter += 1;
    }
    Curve::Bezier(segs[0])
}

/// One read frame of a multi-channel timeline: (time, values, curve
/// of the interval that starts at this frame). The final frame's
/// curve is Linear (it starts no interval).
type FrameN = (f32, Vec<f32>, Curve);

/// The shared frame loop of the float timelines (the reference
/// reader's ReadTimeline shape): first frame's values, then per
/// interval the next frame's values followed by its curve byte and
/// any Bézier control points. `next_values` reads one frame's
/// channel values; `combiner` turns an interval's per-channel
/// unit-space Bézier segments into the frame's curve (multi-channel
/// timelines whose evaluator samples one segment only pass a
/// collapsing combiner that counts the loss).
fn read_frames(
    r: &mut R,
    frame_count: usize,
    channels: usize,
    carriage: &mut BinaryCarriage,
    mut next_values: impl FnMut(&mut R) -> Result<Vec<f32>, String>,
    combiner: &mut dyn FnMut(Vec<[f32; 4]>) -> Curve,
) -> Result<Vec<FrameN>, String> {
    let mut frames: Vec<FrameN> = Vec::new();
    if frame_count == 0 {
        return Ok(frames);
    }
    let mut time = r.f32()?;
    let mut values = next_values(r)?;
    if values.len() != channels {
        return Err(r.err("timeline frame channel count mismatch"));
    }
    for frame in 0..frame_count {
        if frame == frame_count - 1 {
            frames.push((time, values, Curve::Linear));
            break;
        }
        let time2 = r.f32()?;
        let values2 = next_values(r)?;
        let curve = match r.u8()? {
            0 => Curve::Linear,
            1 => Curve::Stepped,
            2 => {
                let mut segs = Vec::with_capacity(channels);
                for ch in 0..channels {
                    segs.push(unit_bezier(
                        r,
                        time,
                        values[ch],
                        time2,
                        values2[ch],
                        carriage,
                    )?);
                }
                combiner(segs)
            }
            c => return Err(r.err(&format!("unknown curve type {c}"))),
        };
        frames.push((time, values, curve));
        time = time2;
        values = values2;
    }
    Ok(frames)
}

fn read_frames_f32(
    r: &mut R,
    frame_count: usize,
    channels: usize,
    carriage: &mut BinaryCarriage,
    combiner: &mut dyn FnMut(Vec<[f32; 4]>) -> Curve,
) -> Result<Vec<FrameN>, String> {
    read_frames(
        r,
        frame_count,
        channels,
        carriage,
        |r| {
            let mut v = Vec::with_capacity(channels);
            for _ in 0..channels {
                v.push(r.f32()?);
            }
            Ok(v)
        },
        combiner,
    )
}

fn read_frames_bytes(
    r: &mut R,
    frame_count: usize,
    channels: usize,
    carriage: &mut BinaryCarriage,
    combiner: &mut dyn FnMut(Vec<[f32; 4]>) -> Curve,
) -> Result<Vec<FrameN>, String> {
    read_frames(
        r,
        frame_count,
        channels,
        carriage,
        |r| {
            let mut v = Vec::with_capacity(channels);
            for _ in 0..channels {
                v.push(r.u8()? as f32 / 255.0);
            }
            Ok(v)
        },
        combiner,
    )
}

/// The default combiner: per-channel segments stay per-channel.
fn combine_multi_cb(segs: Vec<[f32; 4]>) -> Curve {
    combine_multi(segs)
}

fn keys1(frames: Vec<FrameN>) -> Vec<Key1> {
    frames
        .into_iter()
        .map(|(time, v, curve)| Key {
            time,
            value: v[0],
            curve,
        })
        .collect()
}

fn keys2(frames: Vec<FrameN>) -> Vec<Key2> {
    frames
        .into_iter()
        .map(|(time, v, curve)| Key {
            time,
            value: (v[0], v[1]),
            curve,
        })
        .collect()
}

fn keys4(frames: Vec<FrameN>) -> Vec<Key4> {
    frames
        .into_iter()
        .map(|(time, v, curve)| Key {
            time,
            value: [v[0], v[1], v[2], v[3]],
            curve,
        })
        .collect()
}

// ---------------------------------------------------------------------
// Skeleton sections.

fn parse_skeleton(r: &mut R, carriage: &mut BinaryCarriage) -> Result<SkeletonData, String> {
    let hash = r.i64()?;
    let version = r.string()?.unwrap_or_default();
    if !version.starts_with("4.2") {
        return Err(format!(
            "spine binary: unsupported version {version:?} (this reader implements the 4.2 format)"
        ));
    }
    let mut skel = SkeletonData {
        version,
        hash: if hash == 0 {
            String::new()
        } else {
            hash.to_string()
        },
        x: r.f32()?,
        y: r.f32()?,
        width: r.f32()?,
        height: r.f32()?,
        fps: 30.0,
        reference_scale: r.f32()?,
        bones: Vec::new(),
        slots: Vec::new(),
        ik: Vec::new(),
        transform: Vec::new(),
        path: Vec::new(),
        physics: Vec::new(),
        slider: Vec::new(),
        skins: Vec::new(),
        events: Vec::new(),
        animations: Vec::new(),
    };
    let nonessential = r.bool()?;
    if nonessential {
        skel.fps = r.f32()?;
        let _images = r.string()?;
        let _audio = r.string()?;
    }

    // String table.
    let n_strings = r.count("string table")?;
    let mut strings: Vec<String> = Vec::new();
    for _ in 0..n_strings {
        strings.push(r.string()?.unwrap_or_default());
    }

    // Bones.
    let n_bones = r.count("bone")?;
    for i in 0..n_bones {
        let name = r.string_req("bone name")?;
        let parent = if i == 0 {
            None
        } else {
            Some(r.varint()? as usize)
        };
        let bone = BoneData {
            name,
            parent,
            rotation: r.f32()?,
            x: r.f32()?,
            y: r.f32()?,
            scale_x: r.f32()?,
            scale_y: r.f32()?,
            shear_x: r.f32()?,
            shear_y: r.f32()?,
            length: r.f32()?,
            transform_mode: r.varint()? as u8,
            skin_required: r.bool()?,
        };
        if nonessential {
            let _ = r.i32()?;
            let _ = r.string()?;
            let _ = r.bool()?;
        }
        skel.bones.push(bone);
    }

    // Slots.
    let n_slots = r.count("slot")?;
    for _ in 0..n_slots {
        let name = r.string_req("slot name")?;
        let bone = r.varint()? as usize;
        let color = rgba(r.i32()?);
        let dark_raw = r.i32()?;
        let dark = if dark_raw == -1 {
            None
        } else {
            let c = dark_raw as u32; // 0x00rrggbb — no alpha byte
            Some([
                ((c >> 16) & 0xff) as f32 / 255.0,
                ((c >> 8) & 0xff) as f32 / 255.0,
                (c & 0xff) as f32 / 255.0,
                1.0,
            ])
        };
        let attachment = r.string_ref(&strings)?;
        let blend = r.varint()? as u8;
        if nonessential {
            let _ = r.bool()?;
        }
        skel.slots.push(SlotData {
            name,
            bone,
            color,
            dark,
            attachment,
            blend,
        });
    }

    // IK constraints.
    let n_ik = r.count("IK constraint")?;
    for _ in 0..n_ik {
        let name = r.string_req("IK constraint name")?;
        let order = r.varint()?;
        let n_cb = r.count("IK constraint bone")?;
        let mut bones = Vec::new();
        for _ in 0..n_cb {
            bones.push(r.varint()? as usize);
        }
        let target = r.varint()? as usize;
        let flags = r.u8()?;
        let mix = if flags & 32 != 0 {
            if flags & 64 != 0 {
                r.f32()?
            } else {
                1.0
            }
        } else {
            0.0
        };
        let softness = if flags & 128 != 0 { r.f32()? } else { 0.0 };
        skel.ik.push(IkData {
            name,
            order,
            skin_required: flags & 1 != 0,
            bones,
            target,
            mix,
            softness,
            bend_positive: flags & 2 != 0,
            compress: flags & 4 != 0,
            stretch: flags & 8 != 0,
            uniform: flags & 16 != 0,
        });
    }

    // Transform constraints. A constraint naming several bones is
    // expanded to one model entry per bone (see the carriage
    // ledger); `transform_expand` maps each stream constraint index
    // to the model indices it produced, for skin lists and
    // animation timelines.
    let n_tf = r.count("transform constraint")?;
    let mut transform_expand: Vec<Vec<usize>> = Vec::new();
    for _ in 0..n_tf {
        let name = r.string_req("transform constraint name")?;
        let order = r.varint()?;
        let n_cb = r.count("transform constraint bone")?;
        let mut bones = Vec::new();
        for _ in 0..n_cb {
            bones.push(r.varint()? as usize);
        }
        let target = r.varint()? as usize;
        let f1 = r.u8()?;
        let offset_rotation = if f1 & 8 != 0 { r.f32()? } else { 0.0 };
        let offset_x = if f1 & 16 != 0 { r.f32()? } else { 0.0 };
        let offset_y = if f1 & 32 != 0 { r.f32()? } else { 0.0 };
        let offset_scale_x = if f1 & 64 != 0 { r.f32()? } else { 0.0 };
        let offset_scale_y = if f1 & 128 != 0 { r.f32()? } else { 0.0 };
        let f2 = r.u8()?;
        let offset_shear_y = if f2 & 1 != 0 { r.f32()? } else { 0.0 };
        let mix_rotate = if f2 & 2 != 0 { r.f32()? } else { 0.0 };
        let mix_x = if f2 & 4 != 0 { r.f32()? } else { 0.0 };
        let mix_y = if f2 & 8 != 0 { r.f32()? } else { 0.0 };
        let mix_scale_x = if f2 & 16 != 0 { r.f32()? } else { 0.0 };
        let mix_scale_y = if f2 & 32 != 0 { r.f32()? } else { 0.0 };
        let mix_shear_y = if f2 & 64 != 0 { r.f32()? } else { 0.0 };
        if bones.len() > 1 {
            carriage.transform_constraints_expanded += 1;
        }
        let mut model_idxs = Vec::new();
        for bone in bones {
            model_idxs.push(skel.transform.len());
            skel.transform.push(TransformData {
                name: name.clone(),
                order,
                skin_required: f1 & 1 != 0,
                bone,
                target,
                local: f1 & 2 != 0,
                relative: f1 & 4 != 0,
                offset_rotation,
                offset_x,
                offset_y,
                offset_scale_x,
                offset_scale_y,
                offset_shear_y,
                rotate_mix: mix_rotate,
                translate_mix: mix_x,
                scale_mix: mix_scale_x,
                shear_mix: mix_shear_y,
                translate_mix_y: mix_y,
                scale_mix_y: mix_scale_y,
                local_source: f1 & 2 != 0,
                local_target: false,
                properties_json: None,
            });
        }
        transform_expand.push(model_idxs);
    }

    // Path constraints.
    let n_path = r.count("path constraint")?;
    for _ in 0..n_path {
        let name = r.string_req("path constraint name")?;
        let order = r.varint()?;
        let skin_required = r.bool()?;
        let n_cb = r.count("path constraint bone")?;
        let mut bones = Vec::new();
        for _ in 0..n_cb {
            bones.push(r.varint()? as usize);
        }
        let target_slot = r.varint()? as usize;
        let flags = r.u8()?;
        let offset_rotation = if flags & 128 != 0 { r.f32()? } else { 0.0 };
        let position = r.f32()?;
        let spacing = r.f32()?;
        let mix_rotate = r.f32()?;
        let mix_x = r.f32()?;
        let mix_y = r.f32()?;
        if mix_y != mix_x {
            carriage.path_mix_y_dropped += 1;
        }
        skel.path.push(PathData {
            name,
            order,
            skin_required,
            bones,
            target_slot,
            position_mode: flags & 1,
            spacing_mode: (flags >> 1) & 3,
            rotate_mode: (flags >> 3) & 3,
            offset_rotation,
            position,
            spacing,
            rotate_mix: mix_rotate,
            translate_mix: mix_x,
        });
    }

    // Physics constraints.
    let n_phys = r.count("physics constraint")?;
    for _ in 0..n_phys {
        let name = r.string_req("physics constraint name")?;
        let order = r.varint()?;
        let bone = r.varint()? as usize;
        let f1 = r.u8()?;
        let x = if f1 & 2 != 0 { Some(r.f32()?) } else { None };
        let y = if f1 & 4 != 0 { Some(r.f32()?) } else { None };
        let rotate = if f1 & 8 != 0 { Some(r.f32()?) } else { None };
        let scale_x = if f1 & 16 != 0 { Some(r.f32()?) } else { None };
        let shear_x = if f1 & 32 != 0 { Some(r.f32()?) } else { None };
        let limit = if f1 & 64 != 0 { r.f32()? } else { 5000.0 };
        let step_byte = r.u8()?;
        let inertia = r.f32()?;
        let strength = r.f32()?;
        let damping = r.f32()?;
        let mass_inverse = if f1 & 128 != 0 { r.f32()? } else { 1.0 };
        let wind = r.f32()?;
        let gravity = r.f32()?;
        let f2 = r.u8()?;
        let mix = if f2 & 128 != 0 { r.f32()? } else { 1.0 };
        // The model has no home for the six global flags (see the
        // carriage ledger); wind and mix are carried since B2.
        carriage.physics_fields_partial += 1;
        skel.physics.push(PhysicsData {
            name,
            order,
            bone,
            x,
            y,
            rotate,
            scale_x,
            shear_x,
            limit: Some(limit),
            inertia: Some(inertia),
            strength: Some(strength),
            damping: Some(damping),
            mass: Some(mass_inverse),
            gravity: Some(gravity),
            wind_global: None,
            fps: Some(step_byte as f32),
            wind: Some(wind),
            mix: Some(mix),
        });
    }

    // Skins: the default skin first (present in the model even when
    // the stream carries an empty one), then the named skins.
    let mut linked_fixups: Vec<(usize, usize, usize)> = Vec::new();
    let default_slot_count = r.count("default skin slot")?;
    let mut default_skin = Skin {
        name: "default".to_string(),
        bones: Vec::new(),
        ik: Vec::new(),
        transform: Vec::new(),
        path: Vec::new(),
        physics: Vec::new(),
        attachments: Vec::new(),
    };
    {
        let mut ctx = SkinCtx {
            strings: &strings,
            nonessential,
            linked_fixups: &mut linked_fixups,
            carriage: &mut *carriage,
        };
        read_skin_body(r, &mut ctx, default_slot_count, 0, &mut default_skin)?;
    }
    skel.skins.push(default_skin);

    let n_skins = r.count("skin")?;
    for _ in 0..n_skins {
        let name = r.string_req("skin name")?;
        if nonessential {
            let _ = r.i32()?;
        }
        let skin_pos = skel.skins.len();
        let mut skin = Skin {
            name,
            bones: Vec::new(),
            ik: Vec::new(),
            transform: Vec::new(),
            path: Vec::new(),
            physics: Vec::new(),
            attachments: Vec::new(),
        };
        let n = r.count("skin bone")?;
        for _ in 0..n {
            skin.bones.push(r.varint()? as usize);
        }
        let n = r.count("skin IK constraint")?;
        for _ in 0..n {
            skin.ik.push(r.varint()? as usize);
        }
        let n = r.count("skin transform constraint")?;
        for _ in 0..n {
            let file_idx = r.varint()? as usize;
            match transform_expand.get(file_idx) {
                Some(idxs) => skin.transform.extend(idxs.iter().copied()),
                None => {
                    return Err(r.err(&format!(
                        "skin transform constraint {file_idx} out of range"
                    )))
                }
            }
        }
        let n = r.count("skin path constraint")?;
        for _ in 0..n {
            skin.path.push(r.varint()? as usize);
        }
        let n = r.count("skin physics constraint")?;
        for _ in 0..n {
            skin.physics.push(r.varint()? as usize);
        }
        let slot_count = r.count("skin slot")?;
        {
            let mut ctx = SkinCtx {
                strings: &strings,
                nonessential,
                linked_fixups: &mut linked_fixups,
                carriage: &mut *carriage,
            };
            read_skin_body(r, &mut ctx, slot_count, skin_pos, &mut skin)?;
        }
        skel.skins.push(skin);
    }

    // Linked meshes name their source skin by stream index; resolve
    // to the skin name the model carries, now that all skins exist.
    for (skin_pos, att_pos, skin_idx) in linked_fixups {
        let skin_name = skel
            .skins
            .get(skin_idx)
            .map(|s| s.name.clone())
            .ok_or_else(|| {
                format!("spine binary: linked mesh skin index {skin_idx} out of range")
            })?;
        if let Attachment::LinkedMesh { skin, .. } =
            &mut skel.skins[skin_pos].attachments[att_pos].3
        {
            *skin = Some(skin_name);
        }
    }

    // Events.
    let n_events = r.count("event")?;
    for _ in 0..n_events {
        let name = r.string_req("event name")?;
        let int = r.varint_zig()?;
        let float = r.f32()?;
        let string = r.string()?;
        let audio = r.string()?;
        let (volume, balance) = if audio.is_some() {
            (r.f32()?, r.f32()?)
        } else {
            (1.0, 0.0)
        };
        skel.events.push(EventData {
            name,
            int,
            float,
            string,
            audio,
            volume,
            balance,
        });
    }

    // Animations. Deform conversion needs the setup-pose world
    // matrices (see convert_deform), computed once here.
    let setup_world = crate::pose::Evaluator::new(&skel).setup_world;
    let n_anims = r.count("animation")?;
    for _ in 0..n_anims {
        let name = r.string()?.unwrap_or_default();
        let anim = parse_animation(
            r,
            &strings,
            &skel,
            &setup_world,
            &transform_expand,
            carriage,
        )?;
        skel.animations.push(Animation { name, ..anim });
    }

    Ok(skel)
}

/// Parse context shared by the skin readers: the string
/// table, the nonessential flag, the linked-mesh fixup list
/// and the carriage ledger.
struct SkinCtx<'a> {
    strings: &'a [String],
    nonessential: bool,
    linked_fixups: &'a mut Vec<(usize, usize, usize)>,
    carriage: &'a mut BinaryCarriage,
}

fn read_skin_body(
    r: &mut R,
    ctx: &mut SkinCtx<'_>,
    slot_count: usize,
    skin_pos: usize,
    skin: &mut Skin,
) -> Result<(), String> {
    for _ in 0..slot_count {
        let slot = r.varint()? as usize;
        let n_att = r.count("skin attachment")?;
        for _ in 0..n_att {
            let placeholder = r
                .string_ref(ctx.strings)?
                .ok_or_else(|| r.err("null attachment placeholder name"))?;
            let att = read_attachment(r, ctx, &placeholder, skin_pos, skin)?;
            skin.attachments.push((slot, placeholder, att.0, att.1));
        }
    }
    Ok(())
}

/// ReadVertices: a vertex count, then either flat x/y pairs or, for
/// weighted vertices, per-vertex influence lists of
/// (bone, bind x, bind y, weight).
fn read_vertices(r: &mut R, weighted: bool) -> Result<Vertices, String> {
    let vertex_count = r.count("vertex")?;
    if !weighted {
        let mut v = Vec::new();
        for _ in 0..vertex_count * 2 {
            v.push(r.f32()?);
        }
        return Ok(Vertices::Unweighted(v));
    }
    let mut verts = Vec::new();
    for _ in 0..vertex_count {
        let n_inf = r.count("vertex influence")?;
        let mut list = Vec::new();
        for _ in 0..n_inf {
            let bone = r.varint()? as usize;
            let x = r.f32()?;
            let y = r.f32()?;
            let w = r.f32()?;
            list.push((bone, x, y, w));
        }
        verts.push(list);
    }
    Ok(Vertices::Weighted(verts))
}

fn read_sequence(r: &mut R, carriage: &mut BinaryCarriage) -> Result<(u32, u32), String> {
    let count = r.varint()?;
    let start = r.varint()?;
    let _digits = r.varint()?;
    let _setup_index = r.varint()?;
    carriage.sequences_partial += 1;
    Ok((count, start))
}

/// Returns (actual name, attachment). The actual name differs from
/// the placeholder when the stream's flags byte carries one.
fn read_attachment(
    r: &mut R,
    ctx: &mut SkinCtx<'_>,
    placeholder: &str,
    skin_pos: usize,
    skin: &Skin,
) -> Result<(String, Attachment), String> {
    let flags = r.u8()?;
    let name = if flags & 8 != 0 {
        r.string_ref(ctx.strings)?
            .unwrap_or_else(|| placeholder.to_string())
    } else {
        placeholder.to_string()
    };
    let att = match flags & 7 {
        0 => {
            // Region.
            let path = if flags & 16 != 0 {
                r.string_ref(ctx.strings)?
            } else {
                None
            };
            let color = if flags & 32 != 0 {
                rgba(r.i32()?)
            } else {
                [1.0, 1.0, 1.0, 1.0]
            };
            let sequence = if flags & 64 != 0 {
                Some(read_sequence(r, ctx.carriage)?)
            } else {
                None
            };
            let rotation = if flags & 128 != 0 { r.f32()? } else { 0.0 };
            let x = r.f32()?;
            let y = r.f32()?;
            let scale_x = r.f32()?;
            let scale_y = r.f32()?;
            let width = r.f32()?;
            let height = r.f32()?;
            Attachment::Region {
                path: Some(path.unwrap_or_else(|| name.clone())),
                x,
                y,
                scale_x,
                scale_y,
                rotation,
                width,
                height,
                color,
                sequence,
            }
        }
        1 => {
            // Bounding box.
            let vertices = read_vertices(r, flags & 16 != 0)?;
            if ctx.nonessential {
                let _ = r.i32()?;
            }
            let vertex_count = vertices.count();
            Attachment::BoundingBox {
                vertex_count,
                vertices,
                color: [1.0, 1.0, 1.0, 1.0],
            }
        }
        2 => {
            // Mesh.
            let path = if flags & 16 != 0 {
                r.string_ref(ctx.strings)?
            } else {
                None
            };
            let color = if flags & 32 != 0 {
                rgba(r.i32()?)
            } else {
                [1.0, 1.0, 1.0, 1.0]
            };
            let sequence = if flags & 64 != 0 {
                Some(read_sequence(r, ctx.carriage)?)
            } else {
                None
            };
            let hull = r.count("mesh hull")?;
            let vertices = read_vertices(r, flags & 128 != 0)?;
            let vertex_count = vertices.count();
            let mut uvs = Vec::new();
            for _ in 0..vertex_count * 2 {
                uvs.push(r.f32()?);
            }
            let tri_count = (2 * vertex_count).saturating_sub(hull + 2) * 3;
            let mut triangles = Vec::new();
            for _ in 0..tri_count {
                let idx = r.varint()?;
                if idx > u16::MAX as u32 {
                    return Err(r.err(&format!("triangle index {idx} exceeds u16")));
                }
                triangles.push(idx as u16);
            }
            let (edges, width, height) = if ctx.nonessential {
                let n_edges = r.count("mesh edge")?;
                let mut e = Vec::new();
                for _ in 0..n_edges {
                    e.push(r.varint()? as u16);
                }
                (e, r.f32()?, r.f32()?)
            } else {
                (Vec::new(), 0.0, 0.0)
            };
            Attachment::Mesh {
                path: Some(path.unwrap_or_else(|| name.clone())),
                color,
                uvs,
                triangles,
                vertices,
                hull,
                edges,
                width,
                height,
                sequence,
            }
        }
        3 => {
            // Linked mesh. The source skin is named by stream index
            // and resolved after all skins are read (see fixups).
            let path = if flags & 16 != 0 {
                r.string_ref(ctx.strings)?
            } else {
                None
            };
            let color = if flags & 32 != 0 {
                rgba(r.i32()?)
            } else {
                [1.0, 1.0, 1.0, 1.0]
            };
            let _sequence = if flags & 64 != 0 {
                Some(read_sequence(r, ctx.carriage)?)
            } else {
                None
            };
            let inherit = flags & 128 != 0;
            let skin_idx = r.varint()? as usize;
            let parent = r.string_ref(ctx.strings)?.unwrap_or_default();
            let (width, height) = if ctx.nonessential {
                (r.f32()?, r.f32()?)
            } else {
                (0.0, 0.0)
            };
            ctx.linked_fixups
                .push((skin_pos, skin.attachments.len(), skin_idx));
            Attachment::LinkedMesh {
                path: Some(path.unwrap_or_else(|| name.clone())),
                color,
                skin: None,
                parent,
                deform: inherit,
                width,
                height,
            }
        }
        4 => {
            // Path.
            let closed = flags & 16 != 0;
            let constant_speed = flags & 32 != 0;
            let vertices = read_vertices(r, flags & 64 != 0)?;
            let vertex_count = vertices.count();
            let mut lengths = Vec::new();
            for _ in 0..vertex_count / 3 {
                lengths.push(r.f32()?);
            }
            if ctx.nonessential {
                let _ = r.i32()?;
            }
            Attachment::Path {
                closed,
                constant_speed,
                vertex_count,
                vertices,
                lengths,
                color: [1.0, 1.0, 1.0, 1.0],
            }
        }
        5 => {
            // Point.
            let rotation = r.f32()?;
            let x = r.f32()?;
            let y = r.f32()?;
            if ctx.nonessential {
                let _ = r.i32()?;
            }
            Attachment::Point {
                x,
                y,
                rotation,
                color: [1.0, 1.0, 1.0, 1.0],
            }
        }
        6 => {
            // Clipping.
            let end_slot = r.varint()? as usize;
            let vertices = read_vertices(r, flags & 16 != 0)?;
            if ctx.nonessential {
                let _ = r.i32()?;
            }
            let vertex_count = vertices.count();
            Attachment::Clipping {
                end_slot,
                vertex_count,
                vertices,
                color: [1.0, 1.0, 1.0, 1.0],
            }
        }
        t => return Err(r.err(&format!("unknown attachment type {t}"))),
    };
    Ok((name, att))
}

fn keys3(frames: Vec<FrameN>) -> Vec<Key<[f32; 3]>> {
    frames
        .into_iter()
        .map(|(time, v, curve)| Key {
            time,
            value: [v[0], v[1], v[2]],
            curve,
        })
        .collect()
}

// ---------------------------------------------------------------------
// Animations.

const SEQUENCE_MODES: [&str; 7] = [
    "hold",
    "once",
    "loop",
    "pingpong",
    "onceReverse",
    "loopReverse",
    "pingpongReverse",
];

fn parse_animation(
    r: &mut R,
    strings: &[String],
    skel: &SkeletonData,
    setup_world: &[crate::pose::Mat],
    transform_expand: &[Vec<usize>],
    carriage: &mut BinaryCarriage,
) -> Result<Animation, String> {
    let mut anim = Animation::default();
    let _timeline_capacity = r.varint()?;

    // Slot timelines.
    let n_groups = r.count("slot timeline group")?;
    for _ in 0..n_groups {
        let slot = r.varint()? as usize;
        let n_tl = r.count("slot timeline")?;
        for _ in 0..n_tl {
            let ty = r.u8()?;
            let frame_count = r.count("slot timeline frame")?;
            let tl = match ty {
                0 => {
                    let mut frames = Vec::new();
                    for _ in 0..frame_count {
                        let time = r.f32()?;
                        let name = r.string_ref(strings)?;
                        frames.push((time, name));
                    }
                    SlotTimeline::Attachment(frames)
                }
                1 => {
                    let _bezier_count = r.varint()?;
                    SlotTimeline::Color(keys4(read_frames_bytes(
                        r,
                        frame_count,
                        4,
                        carriage,
                        &mut combine_multi_cb,
                    )?))
                }
                2 => {
                    let _bezier_count = r.varint()?;
                    SlotTimeline::Rgb(keys3(read_frames_bytes(
                        r,
                        frame_count,
                        3,
                        carriage,
                        &mut combine_multi_cb,
                    )?))
                }
                3 | 4 => {
                    // Two-colour timelines. The stream carries the
                    // light colour (4 channels for RGBA2, 3 for RGB2)
                    // then the dark colour (3 channels); the model's
                    // dark alpha and (for RGB2) light alpha are not
                    // in the stream and are pinned to the slot's
                    // setup values, so sampling reproduces the setup
                    // alpha exactly.
                    let _bezier_count = r.varint()?;
                    let channels = if ty == 3 { 7 } else { 6 };
                    let light_ch = if ty == 3 { 4 } else { 3 };
                    let slot_data = skel
                        .slots
                        .get(slot)
                        .ok_or_else(|| r.err(&format!("slot timeline for unknown slot {slot}")))?;
                    let light_alpha = slot_data.color[3];
                    let dark_alpha = slot_data.dark.map(|d| d[3]).unwrap_or(1.0);
                    let mut collapsed = 0usize;
                    let frames = {
                        let mut combiner = |segs: Vec<[f32; 4]>| -> Curve {
                            let light = &segs[..light_ch];
                            let dark = &segs[light_ch..];
                            let loss = dark.iter().enumerate().any(|(i, s)| *s != light[i]);
                            if loss {
                                collapsed += 1;
                            }
                            if light.iter().all(|s| *s == light[0]) && !loss {
                                Curve::Bezier(light[0])
                            } else {
                                combine_multi(light.to_vec())
                            }
                        };
                        read_frames_bytes(r, frame_count, channels, carriage, &mut combiner)?
                    };
                    carriage.two_color_curve_collapsed += collapsed;
                    let keys = frames
                        .into_iter()
                        .map(|(time, v, curve)| {
                            let (light, dark) = if ty == 3 {
                                ([v[0], v[1], v[2], v[3]], [v[4], v[5], v[6], dark_alpha])
                            } else {
                                (
                                    [v[0], v[1], v[2], light_alpha],
                                    [v[3], v[4], v[5], dark_alpha],
                                )
                            };
                            Key {
                                time,
                                value: (light, dark),
                                curve,
                            }
                        })
                        .collect();
                    SlotTimeline::TwoColor(keys)
                }
                5 => {
                    let _bezier_count = r.varint()?;
                    SlotTimeline::Alpha(keys1(read_frames_bytes(
                        r,
                        frame_count,
                        1,
                        carriage,
                        &mut combine_multi_cb,
                    )?))
                }
                t => return Err(r.err(&format!("unknown slot timeline type {t}"))),
            };
            anim.slots.entry(slot).or_default().push(tl);
        }
    }

    // Bone timelines.
    let n_groups = r.count("bone timeline group")?;
    for _ in 0..n_groups {
        let bone = r.varint()? as usize;
        let n_tl = r.count("bone timeline")?;
        for _ in 0..n_tl {
            let ty = r.u8()?;
            let frame_count = r.count("bone timeline frame")?;
            if ty == 10 {
                let mut keys = Vec::new();
                for _ in 0..frame_count {
                    let time = r.f32()?;
                    let mode = r.u8()?;
                    keys.push(Key {
                        time,
                        value: mode,
                        curve: Curve::Linear,
                    });
                }
                anim.bones
                    .entry(bone)
                    .or_default()
                    .push(BoneTimeline::Inherit(keys));
                continue;
            }
            let _bezier_count = r.varint()?;
            let tl = match ty {
                0 => BoneTimeline::Rotate(keys1(read_frames_f32(
                    r,
                    frame_count,
                    1,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                1 => BoneTimeline::Translate(keys2(read_frames_f32(
                    r,
                    frame_count,
                    2,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                2 => BoneTimeline::TranslateX(keys1(read_frames_f32(
                    r,
                    frame_count,
                    1,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                3 => BoneTimeline::TranslateY(keys1(read_frames_f32(
                    r,
                    frame_count,
                    1,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                4 => BoneTimeline::Scale(keys2(read_frames_f32(
                    r,
                    frame_count,
                    2,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                5 => BoneTimeline::ScaleX(keys1(read_frames_f32(
                    r,
                    frame_count,
                    1,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                6 => BoneTimeline::ScaleY(keys1(read_frames_f32(
                    r,
                    frame_count,
                    1,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                7 => BoneTimeline::Shear(keys2(read_frames_f32(
                    r,
                    frame_count,
                    2,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                8 => BoneTimeline::ShearX(keys1(read_frames_f32(
                    r,
                    frame_count,
                    1,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                9 => BoneTimeline::ShearY(keys1(read_frames_f32(
                    r,
                    frame_count,
                    1,
                    carriage,
                    &mut combine_multi_cb,
                )?)),
                t => return Err(r.err(&format!("unknown bone timeline type {t}"))),
            };
            anim.bones.entry(bone).or_default().push(tl);
        }
    }

    // IK constraint timelines. Each frame opens with a flags byte:
    // bit0 mix present (bit1: float follows, else mix = 1; bit0
    // clear: mix = 0), bit2 softness follows, bit3 bend positive,
    // bit4 compress, bit5 stretch; the NEXT frame's flags carry this
    // interval's curve in bits 6 (stepped) and 7 (bezier).
    let n_groups = r.count("IK timeline group")?;
    for _ in 0..n_groups {
        let idx = r.varint()? as usize;
        let frame_count = r.count("IK timeline frame")?;
        let _bezier_count = r.varint()?;
        let mut keys: Vec<IkKey> = Vec::new();
        if frame_count > 0 {
            let read_frame = |r: &mut R, flags: u8| -> Result<(f32, f32, f32), String> {
                let time = r.f32()?;
                let mix = if flags & 1 != 0 {
                    if flags & 2 != 0 {
                        r.f32()?
                    } else {
                        1.0
                    }
                } else {
                    0.0
                };
                let softness = if flags & 4 != 0 { r.f32()? } else { 0.0 };
                Ok((time, mix, softness))
            };
            let mut flags = r.u8()?;
            let (mut time, mut mix, mut softness) = read_frame(r, flags)?;
            for frame in 0..frame_count {
                let (bend_positive, compress, stretch) =
                    (flags & 8 != 0, flags & 16 != 0, flags & 32 != 0);
                if frame == frame_count - 1 {
                    keys.push(IkKey {
                        time,
                        mix,
                        softness,
                        bend_positive,
                        compress,
                        stretch,
                        curve: Curve::Linear,
                    });
                    break;
                }
                flags = r.u8()?;
                let (time2, mix2, softness2) = read_frame(r, flags)?;
                let curve = if flags & 64 != 0 {
                    Curve::Stepped
                } else if flags & 128 != 0 {
                    let seg_mix = unit_bezier(r, time, mix, time2, mix2, carriage)?;
                    let seg_soft = unit_bezier(r, time, softness, time2, softness2, carriage)?;
                    combine_first(
                        vec![seg_mix, seg_soft],
                        &mut carriage.ik_softness_curve_collapsed,
                    )
                } else {
                    Curve::Linear
                };
                keys.push(IkKey {
                    time,
                    mix,
                    softness,
                    bend_positive,
                    compress,
                    stretch,
                    curve,
                });
                time = time2;
                mix = mix2;
                softness = softness2;
            }
        }
        anim.ik.push((idx, keys));
    }

    // Transform constraint timelines: six mix channels per frame.
    let n_groups = r.count("transform timeline group")?;
    for _ in 0..n_groups {
        let file_idx = r.varint()? as usize;
        let frame_count = r.count("transform timeline frame")?;
        let _bezier_count = r.varint()?;
        let mut collapsed = 0usize;
        let frames = {
            let mut combiner = |segs: Vec<[f32; 4]>| -> Curve {
                if segs.iter().any(|s| *s != segs[0]) {
                    collapsed += 1;
                }
                Curve::Bezier(segs[0])
            };
            read_frames_f32(r, frame_count, 6, carriage, &mut combiner)?
        };
        carriage.transform_curve_collapsed += collapsed;
        let keys: Vec<TransformKey> = frames
            .into_iter()
            .map(|(time, v, curve)| TransformKey {
                time,
                rotate_mix: v[0],
                translate_mix: v[1],
                scale_mix: v[3],
                shear_mix: v[5],
                curve,
                translate_mix_y: v[2],
                scale_mix_y: v[4],
            })
            .collect();
        match transform_expand.get(file_idx) {
            Some(idxs) => {
                for idx in idxs {
                    anim.transform.push((*idx, keys.clone()));
                }
            }
            None => {
                return Err(r.err(&format!(
                    "transform timeline for unknown constraint {file_idx}"
                )))
            }
        }
    }

    // Path constraint timelines.
    let n_groups = r.count("path timeline group")?;
    for _ in 0..n_groups {
        let idx = r.varint()? as usize;
        let n_tl = r.count("path timeline")?;
        for _ in 0..n_tl {
            let ty = r.u8()?;
            let frame_count = r.count("path timeline frame")?;
            let _bezier_count = r.varint()?;
            match ty {
                0 | 1 => {
                    let frames =
                        read_frames_f32(r, frame_count, 1, carriage, &mut combine_multi_cb)?;
                    let keys: Vec<(f32, f32, f32, Curve)> = frames
                        .into_iter()
                        .map(|(time, v, curve)| (time, v[0], 0.0, curve))
                        .collect();
                    anim.path.push((idx, ty, keys));
                }
                2 => {
                    let mut collapsed = 0usize;
                    let frames = {
                        let mut combiner = |segs: Vec<[f32; 4]>| -> Curve {
                            if segs.iter().any(|s| *s != segs[0]) {
                                collapsed += 1;
                            }
                            Curve::Bezier(segs[0])
                        };
                        read_frames_f32(r, frame_count, 3, carriage, &mut combiner)?
                    };
                    carriage.path_mix_curve_collapsed += collapsed;
                    let mut keys = Vec::new();
                    for (time, v, curve) in frames {
                        if v[2] != v[1] {
                            carriage.path_mix_y_dropped += 1;
                        }
                        keys.push((time, v[0], v[1], curve));
                    }
                    anim.path.push((idx, 2, keys));
                }
                t => return Err(r.err(&format!("unknown path timeline type {t}"))),
            }
        }
    }

    // Physics constraint timelines: presence-level carriage, as in
    // read_json — the first key of each property is recorded.
    let n_groups = r.count("physics timeline group")?;
    for _ in 0..n_groups {
        let raw_idx = r.varint()?;
        let idx = raw_idx
            .checked_sub(1)
            .ok_or_else(|| r.err("physics timeline constraint index 0"))?
            as usize;
        let n_tl = r.count("physics timeline")?;
        let mut props: Vec<(f32, String, f32)> = Vec::new();
        for _ in 0..n_tl {
            let ty = r.u8()?;
            let frame_count = r.count("physics timeline frame")?;
            if ty == 8 {
                let mut first_time = 0.0;
                for f in 0..frame_count {
                    let t = r.f32()?;
                    if f == 0 {
                        first_time = t;
                    }
                }
                if frame_count > 0 {
                    props.push((first_time, "reset".to_string(), 0.0));
                }
                continue;
            }
            let _bezier_count = r.varint()?;
            let name = match ty {
                0 => "inertia",
                1 => "strength",
                2 => "damping",
                4 => "mass",
                5 => "wind",
                6 => "gravity",
                7 => "mix",
                t => return Err(r.err(&format!("unknown physics timeline type {t}"))),
            };
            let frames = read_frames_f32(r, frame_count, 1, carriage, &mut combine_multi_cb)?;
            if let Some((time, v, _)) = frames.first() {
                props.push((*time, name.to_string(), v[0]));
            }
        }
        match anim.physics.iter_mut().find(|(i, _)| *i == idx) {
            Some((_, existing)) => existing.extend(props),
            None => anim.physics.push((idx, props)),
        }
    }

    // Attachment timelines: deform and sequence.
    let n_groups = r.count("attachment timeline skin group")?;
    for _ in 0..n_groups {
        let skin_idx = r.varint()? as usize;
        let n_slots = r.count("attachment timeline slot group")?;
        for _ in 0..n_slots {
            let slot = r.varint()? as usize;
            let n_tls = r.count("attachment timeline")?;
            for _ in 0..n_tls {
                let att_name = r
                    .string_ref(strings)?
                    .ok_or_else(|| r.err("null attachment timeline name"))?;
                let ty = r.u8()?;
                let frame_count = r.count("attachment timeline frame")?;
                match ty {
                    0 => {
                        let _bezier_count = r.varint()?;
                        let att = resolve_deform_attachment(skel, skin_idx, slot, &att_name)
                            .ok_or_else(|| {
                                r.err(&format!("deform timeline attachment not found: {att_name}"))
                            })?;
                        let mut keys: Vec<DeformKey> = Vec::new();
                        if frame_count > 0 {
                            let mut time = r.f32()?;
                            for frame in 0..frame_count {
                                let end = r.varint()? as usize;
                                let (start, values) = if end == 0 {
                                    (0usize, Vec::new())
                                } else {
                                    let start = r.varint()? as usize;
                                    let mut vals = Vec::new();
                                    for _ in 0..end {
                                        vals.push(r.f32()?);
                                    }
                                    (start, vals)
                                };
                                if frame == frame_count - 1 {
                                    keys.push(convert_deform(
                                        att,
                                        setup_world,
                                        time,
                                        start,
                                        &values,
                                        Curve::Linear,
                                        carriage,
                                    )?);
                                    break;
                                }
                                let time2 = r.f32()?;
                                let curve = match r.u8()? {
                                    0 => Curve::Linear,
                                    1 => Curve::Stepped,
                                    2 => Curve::Bezier(unit_bezier(
                                        r, time, 0.0, time2, 1.0, carriage,
                                    )?),
                                    c => return Err(r.err(&format!("unknown curve type {c}"))),
                                };
                                keys.push(convert_deform(
                                    att,
                                    setup_world,
                                    time,
                                    start,
                                    &values,
                                    curve,
                                    carriage,
                                )?);
                                time = time2;
                            }
                        }
                        anim.deform.push((skin_idx, slot, att_name, keys));
                    }
                    1 => {
                        let mut keys = Vec::new();
                        for _ in 0..frame_count {
                            let time = r.f32()?;
                            let mode_and_index = r.i32()?;
                            let delay = r.f32()?;
                            let mode = SEQUENCE_MODES
                                .get((mode_and_index & 0xf) as usize)
                                .copied()
                                .unwrap_or("hold");
                            keys.push(SequenceKey {
                                time,
                                mode: mode.to_string(),
                                index: mode_and_index >> 4,
                                delay,
                            });
                        }
                        anim.sequences.push((skin_idx, slot, att_name, keys));
                    }
                    t => return Err(r.err(&format!("unknown attachment timeline type {t}"))),
                }
            }
        }
    }

    // Draw order timeline: raw (slot, offset) pairs, as in read_json.
    let n_frames = r.count("draw order frame")?;
    for _ in 0..n_frames {
        let time = r.f32()?;
        let n_off = r.count("draw order offset")?;
        let mut changes = Vec::new();
        for _ in 0..n_off {
            let slot = r.varint()? as usize;
            let offset = r.varint()? as i32;
            changes.push((slot, offset));
        }
        anim.draw_order.push((time, changes));
    }

    // Event timeline.
    let n_frames = r.count("event timeline frame")?;
    for _ in 0..n_frames {
        let time = r.f32()?;
        let idx = r.varint()? as usize;
        let int = r.varint_zig()?;
        let float = r.f32()?;
        let string = r.string()?;
        let event = skel
            .events
            .get(idx)
            .ok_or_else(|| r.err(&format!("event timeline index {idx} out of range")))?;
        if event.audio.is_some() {
            let _volume = r.f32()?;
            let _balance = r.f32()?;
        }
        anim.events.push((time, idx, int, float, string));
    }

    Ok(anim)
}

/// Resolve the vertex attachment a deform timeline acts on. A
/// linked mesh's deform acts on its parent mesh's geometry
/// regardless of the timeline-inheritance flag (the flag governs
/// which timelines apply at runtime, not which geometry the deform
/// offsets index), so linked meshes are always followed here.
fn resolve_deform_attachment<'a>(
    skel: &'a SkeletonData,
    skin_idx: usize,
    slot: usize,
    name: &str,
) -> Option<&'a Attachment> {
    let skin = skel.skins.get(skin_idx)?;
    let att = skin.find(slot, name)?;
    match att {
        Attachment::LinkedMesh {
            parent, skin: src, ..
        } => {
            let src_idx = src.as_ref().map(|n| skel.skin_index(n)).unwrap_or(skin_idx);
            let src_skin = skel.skins.get(src_idx)?;
            match src_skin.find(slot, parent) {
                Some(
                    parent_att @ (Attachment::Mesh { .. }
                    | Attachment::BoundingBox { .. }
                    | Attachment::Path { .. }
                    | Attachment::Clipping { .. }),
                ) => Some(parent_att),
                _ => None,
            }
        }
        Attachment::Mesh { .. }
        | Attachment::BoundingBox { .. }
        | Attachment::Path { .. }
        | Attachment::Clipping { .. } => Some(att),
        _ => None,
    }
}

/// Convert one stream deform key into the model's vertex space.
/// The stream stores offsets in influence space for weighted
/// attachments (two floats per influence, in influence walk order —
/// the runtime adds each offset to that influence's bind position,
/// under that influence's bone). The model — like the JSON format —
/// carries one offset per vertex, added to every influence's bind
/// position. A vertex whose influences share one offset converts
/// exactly; otherwise the vertex offset is baked so the world-space
/// displacement at the setup pose is reproduced exactly: with
/// A_i the setup world linear matrix of influence i's bone and
/// w_i its weight, the runtime displacement is sum(w_i * A_i * d_i)
/// and the model's is (sum(w_i * A_i)) * d, so d solves the 2x2
/// system. A singular blended matrix falls back to the
/// weight-averaged offset (counted in the carriage ledger).
fn convert_deform(
    att: &Attachment,
    setup_world: &[crate::pose::Mat],
    time: f32,
    start: usize,
    values: &[f32],
    curve: Curve,
    carriage: &mut BinaryCarriage,
) -> Result<DeformKey, String> {
    let verts: &Vertices = match att {
        Attachment::Mesh { vertices, .. }
        | Attachment::BoundingBox { vertices, .. }
        | Attachment::Path { vertices, .. }
        | Attachment::Clipping { vertices, .. } => vertices,
        _ => return Err("spine binary: deform timeline on a non-vertex attachment".to_string()),
    };
    let deform_len = match verts {
        Vertices::Unweighted(v) => v.len(),
        Vertices::Weighted(v) => v.iter().map(|i| i.len()).sum::<usize>() * 2,
    };
    if start + values.len() > deform_len {
        return Err(format!(
            "spine binary: deform key window [{start}, {}) exceeds deform length {deform_len}",
            start + values.len()
        ));
    }
    let mut full = vec![0.0f32; deform_len];
    full[start..start + values.len()].copy_from_slice(values);
    let out: Vec<f32> = match verts {
        Vertices::Unweighted(_) => full,
        Vertices::Weighted(per_vertex) => {
            let mut out = vec![0.0f32; per_vertex.len() * 2];
            let mut flat = 0usize;
            for (v, influences) in per_vertex.iter().enumerate() {
                if !influences.is_empty() {
                    let first = (full[flat * 2], full[flat * 2 + 1]);
                    let uniform = influences
                        .iter()
                        .enumerate()
                        .all(|(k, _)| (full[(flat + k) * 2], full[(flat + k) * 2 + 1]) == first);
                    if uniform {
                        out[v * 2] = first.0;
                        out[v * 2 + 1] = first.1;
                    } else {
                        carriage.deform_influence_baked += 1;
                        let (mut ma, mut mb, mut mc, mut md) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                        let (mut rx, mut ry) = (0.0f32, 0.0f32);
                        let (mut ax, mut ay, mut wsum) = (0.0f32, 0.0f32, 0.0f32);
                        for (k, (bone, _, _, w)) in influences.iter().enumerate() {
                            let m = setup_world.get(*bone).ok_or_else(|| {
                                format!("spine binary: deform influence bone {bone} out of range")
                            })?;
                            let d = (full[(flat + k) * 2], full[(flat + k) * 2 + 1]);
                            ma += w * m.a;
                            mb += w * m.b;
                            mc += w * m.c;
                            md += w * m.d;
                            rx += w * (m.a * d.0 + m.b * d.1);
                            ry += w * (m.c * d.0 + m.d * d.1);
                            ax += w * d.0;
                            ay += w * d.1;
                            wsum += w;
                        }
                        let det = ma * md - mb * mc;
                        let d = if det.abs() > 1e-6 {
                            ((md * rx - mb * ry) / det, (ma * ry - mc * rx) / det)
                        } else {
                            carriage.deform_bake_fallbacks += 1;
                            if wsum != 0.0 {
                                (ax / wsum, ay / wsum)
                            } else {
                                (0.0, 0.0)
                            }
                        };
                        out[v * 2] = d.0;
                        out[v * 2 + 1] = d.1;
                    }
                }
                flat += influences.len();
            }
            out
        }
    };
    // Re-sparsify in vertex space: trim zero pairs at both ends.
    let pairs = out.len() / 2;
    let mut first = 0usize;
    while first < pairs && out[first * 2] == 0.0 && out[first * 2 + 1] == 0.0 {
        first += 1;
    }
    if first == pairs {
        return Ok(DeformKey {
            time,
            offset: 0,
            vertices: Vec::new(),
            curve,
        });
    }
    let mut last = pairs - 1;
    while out[last * 2] == 0.0 && out[last * 2 + 1] == 0.0 {
        last -= 1;
    }
    Ok(DeformKey {
        time,
        offset: first * 2,
        vertices: out[first * 2..(last + 1) * 2].to_vec(),
        curve,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal hand-built 4.2 stream: one bone, one slot, no
    /// constraints, an empty default skin, no events, one animation
    /// with a single two-frame rotate timeline.
    fn minimal_skel() -> Vec<u8> {
        let mut b: Vec<u8> = Vec::new();
        let varint = |b: &mut Vec<u8>, mut n: u32| loop {
            let mut byte = (n & 0x7f) as u8;
            n >>= 7;
            if n != 0 {
                byte |= 0x80;
            }
            b.push(byte);
            if n == 0 {
                break;
            }
        };
        let string = |b: &mut Vec<u8>, s: &str| {
            varint(b, s.len() as u32 + 1);
            b.extend_from_slice(s.as_bytes());
        };
        let float = |b: &mut Vec<u8>, f: f32| b.extend_from_slice(&f.to_be_bytes());
        b.extend_from_slice(&0x0102030405060708i64.to_be_bytes()); // hash
        string(&mut b, "4.2.43"); // version
        float(&mut b, 0.0);
        float(&mut b, 0.0);
        float(&mut b, 10.0);
        float(&mut b, 20.0); // bounds
        float(&mut b, 100.0); // reference scale
        b.push(0); // nonessential = false
        varint(&mut b, 0); // string table: empty
        varint(&mut b, 1); // bones: 1
        string(&mut b, "root");
        float(&mut b, 0.0); // rotation
        float(&mut b, 1.0);
        float(&mut b, 2.0); // x, y
        float(&mut b, 1.0);
        float(&mut b, 1.0); // scale
        float(&mut b, 0.0);
        float(&mut b, 0.0); // shear
        float(&mut b, 5.0); // length
        varint(&mut b, 0); // inherit: normal
        b.push(0); // skin required
        varint(&mut b, 1); // slots: 1
        string(&mut b, "slot0");
        varint(&mut b, 0); // bone 0
        b.extend_from_slice(&(-1i32).to_be_bytes()); // color: white (0xffffffff)
        b.extend_from_slice(&(-1i32).to_be_bytes()); // dark: none
        varint(&mut b, 0); // attachment: null
        varint(&mut b, 0); // blend: normal
        varint(&mut b, 0); // ik constraints
        varint(&mut b, 0); // transform constraints
        varint(&mut b, 0); // path constraints
        varint(&mut b, 0); // physics constraints
        varint(&mut b, 0); // default skin: no slots
        varint(&mut b, 0); // named skins
        varint(&mut b, 0); // events
        varint(&mut b, 1); // animations: 1
        string(&mut b, "idle");
        varint(&mut b, 1); // timeline capacity hint
        varint(&mut b, 0); // slot timeline groups
        varint(&mut b, 1); // bone timeline groups: 1
        varint(&mut b, 0); // bone 0
        varint(&mut b, 1); // timelines: 1
        b.push(0); // type: rotate
        varint(&mut b, 2); // frames: 2
        varint(&mut b, 0); // bezier count
        float(&mut b, 0.0);
        float(&mut b, 0.0); // frame 0: t=0, v=0
        float(&mut b, 1.0);
        float(&mut b, 90.0); // frame 1: t=1, v=90
        b.push(0); // curve: linear
        varint(&mut b, 0); // ik timeline groups
        varint(&mut b, 0); // transform timeline groups
        varint(&mut b, 0); // path timeline groups
        varint(&mut b, 0); // physics timeline groups
        varint(&mut b, 0); // attachment timeline groups
        varint(&mut b, 0); // draw order frames
        varint(&mut b, 0); // event frames
        b
    }

    #[test]
    fn minimal_skeleton_parses_exactly() {
        let bytes = minimal_skel();
        let skel = read_binary(&bytes).expect("parse");
        assert_eq!(skel.version, "4.2.43");
        assert_eq!(skel.hash, "72623859790382856");
        assert_eq!(skel.bones.len(), 1);
        assert_eq!(skel.bones[0].name, "root");
        assert_eq!(skel.bones[0].length, 5.0);
        assert_eq!(skel.slots.len(), 1);
        assert_eq!(skel.slots[0].dark, None);
        assert_eq!(skel.skins.len(), 1);
        assert_eq!(skel.animations.len(), 1);
        let anim = &skel.animations[0];
        assert_eq!(anim.name, "idle");
        assert_eq!(anim.duration(), 1.0);
        match &anim.bones.get(&0).expect("bone timelines")[0] {
            BoneTimeline::Rotate(keys) => {
                assert_eq!(keys.len(), 2);
                assert_eq!(keys[1].value, 90.0);
            }
            other => panic!("expected rotate timeline, got {other:?}"),
        }
    }

    #[test]
    fn trailing_bytes_refuse() {
        let mut bytes = minimal_skel();
        bytes.push(0);
        assert!(read_binary(&bytes).is_err());
    }

    #[test]
    fn truncated_stream_refuses() {
        let bytes = minimal_skel();
        assert!(read_binary(&bytes[..bytes.len() - 3]).is_err());
    }

    #[test]
    fn other_versions_refuse_by_name() {
        let mut bytes = minimal_skel();
        // Version string "4.2.43" sits right after the 8-byte hash:
        // byte 8 is its length prefix (7), bytes 9..15 the text.
        bytes[11] = b'1';
        let err = read_binary(&bytes).unwrap_err();
        assert!(err.contains("4.1.43"), "unexpected error: {err}");
    }
}
