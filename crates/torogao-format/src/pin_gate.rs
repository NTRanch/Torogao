//! The pin gate for `torogao-paired-scene/1` (Lane F1,
//! 2026-12-06): the measurement half of the declarative pin
//! surface declared in [`crate::paired_scene`].
//!
//! A pin names a reaching rig's bone chain and endpoint, and
//! a host bone on the OTHER rig. The anchor is the host bone
//! head's world position at the pin's bind frame plus the
//! declared `bind_offset_m` (scene space); per frame the
//! anchor rides the host bone: its position is the host
//! head's current world position plus the bind offset
//! rotated by the host bone's world-rotation delta from
//! bind. The drift at a frame is the world distance between
//! the reaching endpoint and the anchor, in millimetres.
//!
//! Two measurements, two seats:
//!
//! - **Bind verification (author time).** The drift at the
//!   bind frame is the bind error. A pin whose bind error
//!   exceeds [`PIN_BIND_TOLERANCE_MM`] is refused BY NAME
//!   (`TG-SCENE-PIN-BIND`). This is the check that catches a
//!   pin declared against the wrong host bone: the offset was
//!   measured from the true host, so a wrong host's head sits
//!   a bone-length away from the anchor the endpoint holds.
//! - **Post-freeze drift gate (admission).** Run from the
//!   FROZEN artefacts alone — the frozen scene document and
//!   the rig GLBs it names by SHA-256 — the per-frame drift
//!   over the scene range must not exceed
//!   [`PIN_DRIFT_MAX_MM`] at any frame, or admission is
//!   refused BY NAME (`TG-SCENE-PIN-DRIFT`).
//!
//! A pin naming a bone the rig does not carry is refused BY
//! NAME (`TG-SCENE-PIN-BONE`) before any measurement.
//!
//! Forward kinematics here is deliberately small: GLB node
//! hierarchy + rest TRS from the artefact's JSON chunk, pose
//! from the clip evaluator of record
//! ([`crate::motion_clip_eval::parse_clip2`] and
//! [`crate::motion_clip_eval::Channel::sample`]), instance
//! placement from the scene. It measures joint origins —
//! the same skeletal measurement the IK-contact trial of
//! record made in Blender (hand bone head vs anchor).

use std::collections::HashMap;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::motion_clip_eval::{Clip2, TargetKind, parse_clip2};
use crate::paired_scene::{SceneError, SceneResult};

/// Bind tolerance: a pin whose bind error exceeds this is
/// refused at author time. The trial of record bound at
/// 0.0 mm (anchor placement) with a 0.0175 mm IK residual;
/// 1.0 mm admits honest IK residuals and refuses a
/// wrong-bone declaration (a bone-length away, ~100 mm).
pub const PIN_BIND_TOLERANCE_MM: f64 = 1.0;

/// Post-freeze admission ceiling: maximum per-frame contact
/// drift a frozen pin may show, in millimetres. The gate the
/// IK-contact trial set (its frozen take measured
/// 0.0175 mm; its IK-muted control measured 612.94 mm).
pub const PIN_DRIFT_MAX_MM: f64 = 2.0;

/// One node's world transform as (translation, rotation,
/// scale), before the gate drops scale for its measurements.
type WorldTrs = ([f64; 3], [f64; 4], [f64; 3]);

fn err<T>(code: &str, message: impl Into<String>) -> SceneResult<T> {
    Err(SceneError::new(code, message))
}

/// One parsed pin declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct PinDecl {
    /// Pin name (unique in the scene).
    pub name: String,
    /// Instance id of the reaching rig.
    pub reach_instance: String,
    /// The reaching bone chain, root-first (the IK chain the
    /// authoring solve drove; carried as provenance and
    /// existence-checked against the rig).
    pub chain: Vec<String>,
    /// The measured endpoint joint on the reaching rig.
    pub endpoint: String,
    /// Instance id of the host rig (never the reaching rig).
    pub host_instance: String,
    /// The host bone carrying the anchor.
    pub host_bone: String,
    /// Frame the pin was bound at.
    pub bind_frame: i64,
    /// Anchor offset from the host bone head at bind, in
    /// scene-space metres.
    pub bind_offset_m: [f64; 3],
}

/// Parses the scene's `pins` array into declarations. The
/// scene validator has already checked the shape; this is
/// the typed reading the gate measures from.
pub fn pin_declarations(doc: &Value) -> SceneResult<Vec<PinDecl>> {
    let root = doc
        .as_object()
        .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "the document root is not an object"))?;
    let pins = match root.get("pins") {
        None => return Ok(Vec::new()),
        Some(value) => value
            .as_array()
            .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "scene pins is not an array"))?,
    };
    let mut out = Vec::new();
    for pin in pins {
        let object = pin
            .as_object()
            .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "a pin is not an object"))?;
        let text = |obj: &serde_json::Map<String, Value>, field: &str| -> SceneResult<String> {
            obj.get(field)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| {
                    SceneError::new(
                        "TG-SCENE-PIN",
                        format!("a pin is missing string field {field}"),
                    )
                })
        };
        let reaching = object
            .get("reaching")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                SceneError::new("TG-SCENE-PIN", "a pin is missing its reaching block")
            })?;
        let host = object
            .get("host")
            .and_then(Value::as_object)
            .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "a pin is missing its host block"))?;
        let chain = reaching
            .get("chain")
            .and_then(Value::as_array)
            .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "a pin is missing its chain array"))?
            .iter()
            .map(|bone| {
                bone.as_str().map(str::to_string).ok_or_else(|| {
                    SceneError::new("TG-SCENE-PIN", "a pin chain carries a non-string bone")
                })
            })
            .collect::<SceneResult<Vec<String>>>()?;
        let offset = object
            .get("bind_offset_m")
            .and_then(Value::as_array)
            .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "a pin is missing bind_offset_m"))?;
        if offset.len() != 3 {
            return err("TG-SCENE-PIN", "a pin bind_offset_m is not a 3-vector");
        }
        let mut bind_offset_m = [0.0f64; 3];
        for (i, component) in offset.iter().enumerate() {
            bind_offset_m[i] = component.as_f64().ok_or_else(|| {
                SceneError::new("TG-SCENE-PIN", "a pin bind_offset_m carries a non-number")
            })?;
        }
        out.push(PinDecl {
            name: text(object, "name")?,
            reach_instance: text(reaching, "instance")?,
            chain,
            endpoint: text(reaching, "endpoint")?,
            host_instance: text(host, "instance")?,
            host_bone: text(host, "bone")?,
            bind_frame: object
                .get("bind_frame")
                .and_then(Value::as_i64)
                .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "a pin is missing bind_frame"))?,
            bind_offset_m,
        });
    }
    Ok(out)
}

// ---------- quaternions (x, y, z, w) ----------

fn q_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    q_norm([
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ])
}

fn q_conj(q: [f64; 4]) -> [f64; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

fn q_norm(q: [f64; 4]) -> [f64; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n > 0.0 {
        [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

fn q_rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    // v' = q * (v, 0) * conj(q), expanded.
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let tx = 2.0 * (y * v[2] - z * v[1]);
    let ty = 2.0 * (z * v[0] - x * v[2]);
    let tz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * tx + (y * tz - z * ty),
        v[1] + w * ty + (z * tx - x * tz),
        v[2] + w * tz + (x * ty - y * tx),
    ]
}

fn v_add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn v_sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn v_len(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

// ---------- rig (GLB node hierarchy + rest TRS) ----------

struct RigNode {
    name: Option<String>,
    parent: Option<usize>,
    children: Vec<usize>,
    rest_t: [f64; 3],
    rest_q: [f64; 4],
    rest_s: [f64; 3],
}

/// A rig artefact's skeleton: node hierarchy and rest TRS,
/// read from the GLB's JSON chunk (the binary chunk carries
/// geometry this gate never touches).
pub struct Rig {
    nodes: Vec<RigNode>,
    name_to_idx: HashMap<String, usize>,
}

fn json_vec(value: Option<&Value>, len: usize, default: [f64; 4]) -> [f64; 4] {
    let mut out = default;
    if let Some(items) = value.and_then(Value::as_array) {
        for (i, item) in items.iter().take(len).enumerate() {
            out[i] = item.as_f64().unwrap_or(out[i]);
        }
    }
    out
}

fn mat_to_quat(m: &[[f64; 3]; 3]) -> [f64; 4] {
    // m is row-major rotation (columns already normalised).
    let tr = m[0][0] + m[1][1] + m[2][2];
    let q = if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
            0.25 * s,
        ]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
        [
            0.25 * s,
            (m[0][1] + m[1][0]) / s,
            (m[0][2] + m[2][0]) / s,
            (m[2][1] - m[1][2]) / s,
        ]
    } else if m[1][1] > m[2][2] {
        let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
        [
            (m[0][1] + m[1][0]) / s,
            0.25 * s,
            (m[1][2] + m[2][1]) / s,
            (m[0][2] - m[2][0]) / s,
        ]
    } else {
        let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
        [
            (m[0][2] + m[2][0]) / s,
            (m[1][2] + m[2][1]) / s,
            0.25 * s,
            (m[1][0] - m[0][1]) / s,
        ]
    };
    q_norm(q)
}

impl Rig {
    /// Loads a rig from GLB bytes (JSON chunk only).
    pub fn from_glb(bytes: &[u8]) -> SceneResult<Rig> {
        if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
            return err("TG-SCENE-PIN-RIG", "artefact is not a GLB (bad magic)");
        }
        let chunk_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        if &bytes[16..20] != b"JSON" || 20 + chunk_len > bytes.len() {
            return err("TG-SCENE-PIN-RIG", "artefact GLB has no leading JSON chunk");
        }
        let gltf: Value = serde_json::from_slice(&bytes[20..20 + chunk_len]).map_err(|e| {
            SceneError::new(
                "TG-SCENE-PIN-RIG",
                format!("artefact GLB JSON does not parse: {e}"),
            )
        })?;
        let node_values = gltf
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(|| SceneError::new("TG-SCENE-PIN-RIG", "artefact GLB carries no nodes"))?;
        let mut nodes: Vec<RigNode> = Vec::with_capacity(node_values.len());
        let mut name_to_idx: HashMap<String, usize> = HashMap::new();
        for (index, node) in node_values.iter().enumerate() {
            let name = node.get("name").and_then(Value::as_str).map(str::to_string);
            if let Some(name) = &name {
                name_to_idx.insert(name.clone(), index);
            }
            let (rest_t, rest_q, rest_s) =
                if let Some(matrix) = node.get("matrix").and_then(Value::as_array) {
                    // Column-major glTF matrix: translation in
                    // elements 12..15, basis columns 0..3, 4..7,
                    // 8..11 with per-column scale.
                    let m: Vec<f64> = matrix.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect();
                    if m.len() != 16 {
                        return err("TG-SCENE-PIN-RIG", "a node matrix is not 16 components");
                    }
                    let cols = [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]];
                    let scale = [
                        v_len(cols[0]).max(1e-12),
                        v_len(cols[1]).max(1e-12),
                        v_len(cols[2]).max(1e-12),
                    ];
                    let rot = [
                        [
                            cols[0][0] / scale[0],
                            cols[1][0] / scale[1],
                            cols[2][0] / scale[2],
                        ],
                        [
                            cols[0][1] / scale[0],
                            cols[1][1] / scale[1],
                            cols[2][1] / scale[2],
                        ],
                        [
                            cols[0][2] / scale[0],
                            cols[1][2] / scale[1],
                            cols[2][2] / scale[2],
                        ],
                    ];
                    ([m[12], m[13], m[14]], mat_to_quat(&rot), scale)
                } else {
                    let t4 = json_vec(node.get("translation"), 3, [0.0, 0.0, 0.0, 0.0]);
                    let q4 = json_vec(node.get("rotation"), 4, [0.0, 0.0, 0.0, 1.0]);
                    let s4 = json_vec(node.get("scale"), 3, [1.0, 1.0, 1.0, 0.0]);
                    ([t4[0], t4[1], t4[2]], q_norm(q4), [s4[0], s4[1], s4[2]])
                };
            nodes.push(RigNode {
                name,
                parent: None,
                children: Vec::new(),
                rest_t,
                rest_q,
                rest_s,
            });
        }
        for (index, node) in node_values.iter().enumerate() {
            if let Some(children) = node.get("children").and_then(Value::as_array) {
                for child in children {
                    if let Some(child_idx) = child.as_u64() {
                        let child_idx = child_idx as usize;
                        if child_idx < nodes.len() {
                            nodes[child_idx].parent = Some(index);
                            nodes[index].children.push(child_idx);
                        }
                    }
                }
            }
        }
        Ok(Rig { nodes, name_to_idx })
    }

    /// Node index for a joint name, when the rig carries it.
    pub fn joint_index(&self, name: &str) -> Option<usize> {
        self.name_to_idx.get(name).copied()
    }

    /// World (position, rotation) per node at one frame:
    /// rest TRS overridden by the clip's joint channels,
    /// under the instance placement.
    fn world_transforms(
        &self,
        clip: &Clip2,
        frame: i64,
        placement_t: [f64; 3],
        placement_q: [f64; 4],
    ) -> Vec<([f64; 3], [f64; 4])> {
        let mut pose: HashMap<(&str, &str), Vec<f64>> = HashMap::new();
        for channel in &clip.channels {
            if channel.target.kind == TargetKind::Joint {
                pose.insert(
                    (
                        channel.target.name.as_str(),
                        channel.target.property.as_str(),
                    ),
                    channel.sample(frame as f64),
                );
            }
        }
        let mut world: Vec<Option<WorldTrs>> = vec![None; self.nodes.len()];
        // Parents before children: walk from the roots.
        let mut order: Vec<usize> = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent.is_none())
            .map(|(i, _)| i)
            .collect();
        while let Some(i) = stack.pop() {
            order.push(i);
            for child in &self.nodes[i].children {
                stack.push(*child);
            }
        }
        for i in order {
            let node = &self.nodes[i];
            let (mut lt, mut lq, mut ls) = (node.rest_t, node.rest_q, node.rest_s);
            if let Some(name) = &node.name {
                if let Some(v) = pose.get(&(name.as_str(), "translation")) {
                    if v.len() == 3 {
                        lt = [v[0], v[1], v[2]];
                    }
                }
                if let Some(v) = pose.get(&(name.as_str(), "rotation")) {
                    if v.len() == 4 {
                        lq = q_norm([v[0], v[1], v[2], v[3]]);
                    }
                }
                if let Some(v) = pose.get(&(name.as_str(), "scale")) {
                    if v.len() == 3 {
                        ls = [v[0], v[1], v[2]];
                    }
                }
            }
            let (wt, wq, ws) = match node.parent {
                None => {
                    let t = v_add(placement_t, q_rotate(placement_q, lt));
                    (t, q_mul(placement_q, lq), ls)
                }
                Some(parent) => {
                    let (pt, pq, ps) = world[parent].expect("parent evaluated first");
                    let scaled = [lt[0] * ps[0], lt[1] * ps[1], lt[2] * ps[2]];
                    let t = v_add(pt, q_rotate(pq, scaled));
                    (
                        t,
                        q_mul(pq, lq),
                        [ps[0] * ls[0], ps[1] * ls[1], ps[2] * ls[2]],
                    )
                }
            };
            world[i] = Some((wt, wq, ws));
        }
        world
            .into_iter()
            .map(|entry| {
                let (t, q, _) = entry.expect("every node evaluated");
                (t, q)
            })
            .collect()
    }
}

/// One pin's measurement over the scene range.
#[derive(Debug, Clone, PartialEq)]
pub struct PinMeasurement {
    /// Pin name.
    pub name: String,
    /// Drift at the bind frame, in millimetres.
    pub bind_error_mm: f64,
    /// Maximum per-frame drift, in millimetres.
    pub max_drift_mm: f64,
    /// Mean per-frame drift, in millimetres.
    pub mean_drift_mm: f64,
    /// Per-frame drift series, scene range order.
    pub per_frame_mm: Vec<f64>,
}

/// The admission refusal for one measurement, when it
/// refuses: drift first on a frozen scene (the post-freeze
/// gate), then bind. On a working scene the caller checks
/// bind only — see `paired-scene-check --pin-gate`.
pub fn admission_refusal(measurement: &PinMeasurement) -> Option<SceneError> {
    if measurement.max_drift_mm > PIN_DRIFT_MAX_MM {
        return Some(SceneError::new(
            "TG-SCENE-PIN-DRIFT",
            format!(
                "pin {:?} max contact drift {:.4} mm exceeds the {PIN_DRIFT_MAX_MM} mm gate",
                measurement.name, measurement.max_drift_mm
            ),
        ));
    }
    bind_refusal(measurement)
}

/// The author-time bind refusal for one measurement.
pub fn bind_refusal(measurement: &PinMeasurement) -> Option<SceneError> {
    if measurement.bind_error_mm > PIN_BIND_TOLERANCE_MM {
        return Some(SceneError::new(
            "TG-SCENE-PIN-BIND",
            format!(
                "pin {:?} bind error {:.4} mm exceeds the {PIN_BIND_TOLERANCE_MM} mm bind tolerance",
                measurement.name, measurement.bind_error_mm
            ),
        ));
    }
    None
}

/// SHA-256 of artefact bytes, lowercase hex — the identity
/// a scene instance names as `artefact_sha256`.
pub fn artefact_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Measures every pin in the scene against the rigs named by
/// instance id. Bone existence is refused by name before any
/// measurement. Clips are read through the evaluator of
/// record; placements from the scene document.
pub fn measure_pins(doc: &Value, rigs: &HashMap<String, Rig>) -> SceneResult<Vec<PinMeasurement>> {
    let declarations = pin_declarations(doc)?;
    let root = doc
        .as_object()
        .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "the document root is not an object"))?;
    let range = root
        .get("range")
        .and_then(Value::as_object)
        .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "scene is missing its range"))?;
    let range_start = range.get("start").and_then(Value::as_i64).unwrap_or(0);
    let range_end = range
        .get("end")
        .and_then(Value::as_i64)
        .unwrap_or(range_start);

    // Per-instance placement + parsed clip.
    struct InstanceRig {
        placement_t: [f64; 3],
        placement_q: [f64; 4],
        clip: Clip2,
    }
    let mut instances: HashMap<String, InstanceRig> = HashMap::new();
    if let Some(list) = root.get("instances").and_then(Value::as_array) {
        for instance in list {
            let object = instance
                .as_object()
                .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "an instance is not an object"))?;
            let id = object
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "an instance has no id"))?
                .to_string();
            let placement = object
                .get("placement")
                .and_then(Value::as_object)
                .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "an instance has no placement"))?;
            let t4 = json_vec(placement.get("translation"), 3, [0.0, 0.0, 0.0, 0.0]);
            let q4 = json_vec(placement.get("rotation"), 4, [0.0, 0.0, 0.0, 1.0]);
            let clip_value = object
                .get("clip")
                .ok_or_else(|| SceneError::new("TG-SCENE-PIN", "an instance embeds no clip"))?;
            let clip_bytes = serde_json::to_vec(clip_value).map_err(|e| {
                SceneError::new(
                    "TG-SCENE-PIN",
                    format!("an embedded clip does not serialise: {e}"),
                )
            })?;
            let clip = parse_clip2(&clip_bytes).map_err(|e| {
                SceneError::new(
                    "TG-SCENE-PIN-CLIP",
                    format!(
                        "an embedded clip refuses evaluation: {}: {}",
                        e.code(),
                        e.message()
                    ),
                )
            })?;
            instances.insert(
                id,
                InstanceRig {
                    placement_t: [t4[0], t4[1], t4[2]],
                    placement_q: q_norm(q4),
                    clip,
                },
            );
        }
    }

    let mut measurements = Vec::new();
    for pin in &declarations {
        let reach_rig = rigs.get(&pin.reach_instance).ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-PIN-RIG",
                format!(
                    "pin {:?} reaching instance {:?} has no rig artefact",
                    pin.name, pin.reach_instance
                ),
            )
        })?;
        let host_rig = rigs.get(&pin.host_instance).ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-PIN-RIG",
                format!(
                    "pin {:?} host instance {:?} has no rig artefact",
                    pin.name, pin.host_instance
                ),
            )
        })?;
        // Existence, by name, before measurement.
        for bone in pin.chain.iter().chain(std::iter::once(&pin.endpoint)) {
            if reach_rig.joint_index(bone).is_none() {
                return err(
                    "TG-SCENE-PIN-BONE",
                    format!(
                        "pin {:?} reaching bone {bone:?} does not exist on rig {:?}",
                        pin.name, pin.reach_instance
                    ),
                );
            }
        }
        if host_rig.joint_index(&pin.host_bone).is_none() {
            return err(
                "TG-SCENE-PIN-BONE",
                format!(
                    "pin {:?} host bone {:?} does not exist on rig {:?}",
                    pin.name, pin.host_bone, pin.host_instance
                ),
            );
        }
        let reach = instances.get(&pin.reach_instance).ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-PIN",
                format!("pin {:?} reaching instance is not in the scene", pin.name),
            )
        })?;
        let host = instances.get(&pin.host_instance).ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-PIN",
                format!("pin {:?} host instance is not in the scene", pin.name),
            )
        })?;
        let endpoint_idx = reach_rig
            .joint_index(&pin.endpoint)
            .expect("existence checked");
        let host_idx = host_rig
            .joint_index(&pin.host_bone)
            .expect("existence checked");

        let host_bind = host_rig.world_transforms(
            &host.clip,
            pin.bind_frame,
            host.placement_t,
            host.placement_q,
        );
        let (host_bind_pos, host_bind_q) = host_bind[host_idx];
        let anchor_bind = v_add(host_bind_pos, pin.bind_offset_m);

        let mut per_frame_mm = Vec::new();
        let mut bind_error_mm = 0.0;
        for frame in range_start..=range_end {
            let reach_world = reach_rig.world_transforms(
                &reach.clip,
                frame,
                reach.placement_t,
                reach.placement_q,
            );
            let host_world =
                host_rig.world_transforms(&host.clip, frame, host.placement_t, host.placement_q);
            let endpoint_pos = reach_world[endpoint_idx].0;
            let (host_pos, host_q) = host_world[host_idx];
            let delta_q = q_mul(host_q, q_conj(host_bind_q));
            let anchor = v_add(host_pos, q_rotate(delta_q, pin.bind_offset_m));
            let drift_mm = v_len(v_sub(endpoint_pos, anchor)) * 1000.0;
            if frame == pin.bind_frame {
                bind_error_mm = v_len(v_sub(endpoint_pos, anchor_bind)) * 1000.0;
            }
            per_frame_mm.push(drift_mm);
        }
        let max_drift_mm = per_frame_mm.iter().copied().fold(0.0f64, f64::max);
        let mean_drift_mm = if per_frame_mm.is_empty() {
            0.0
        } else {
            per_frame_mm.iter().sum::<f64>() / per_frame_mm.len() as f64
        };
        measurements.push(PinMeasurement {
            name: pin.name.clone(),
            bind_error_mm,
            max_drift_mm,
            mean_drift_mm,
            per_frame_mm,
        });
    }
    Ok(measurements)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glb_bytes(nodes: &Value) -> Vec<u8> {
        let gltf = serde_json::json!({"asset": {"version": "2.0"}, "nodes": nodes});
        let mut json = serde_json::to_vec(&gltf).unwrap();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let total = 12 + 8 + json.len();
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&json);
        out
    }

    fn rig_a_bytes() -> Vec<u8> {
        glb_bytes(&serde_json::json!([
            {"name": "RootA", "translation": [0.0, 0.0, 0.0], "children": [1]},
            {"name": "Hand", "translation": [0.3, 0.0, 0.0]}
        ]))
    }

    fn rig_b_bytes() -> Vec<u8> {
        glb_bytes(&serde_json::json!([
            {"name": "RootB", "translation": [0.0, 0.0, 0.0], "children": [1]},
            {"name": "Chest", "translation": [0.1, 0.0, 0.0]}
        ]))
    }

    fn minimal_clip(rig: &str, name: &str, channels: Value) -> Value {
        serde_json::json!({
            "format": "torogao-motion-clip/2",
            "name": name,
            "rig": rig,
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 24},
            "loop": null,
            "channels": channels,
            "op_log": [{"seq": 0, "actor": "agent", "session": "lane-f1-tests", "op": "author test clip"}]
        })
    }

    fn test_scene(host_bone: &str, offset: [f64; 3], clip_b: Value) -> Value {
        let rig_a = "a".repeat(64);
        let rig_b = "b".repeat(64);
        serde_json::json!({
            "format": "torogao-paired-scene/1",
            "name": "pin-test",
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 24},
            "instances": [
                {"id": "a", "rig": rig_a, "artefact_sha256": "c".repeat(64),
                 "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                 "clip": minimal_clip(&"a".repeat(64), "a-clip", serde_json::json!([]))},
                {"id": "b", "rig": rig_b, "artefact_sha256": "d".repeat(64),
                 "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                 "clip": clip_b}
            ],
            "pins": [{
                "name": "hand-on-chest",
                "reaching": {"instance": "a", "chain": ["Hand"], "endpoint": "Hand"},
                "host": {"instance": "b", "bone": host_bone},
                "bind_frame": 0,
                "bind_offset_m": offset
            }]
        })
    }

    fn rigs() -> HashMap<String, Rig> {
        let mut rigs = HashMap::new();
        rigs.insert("a".to_string(), Rig::from_glb(&rig_a_bytes()).unwrap());
        rigs.insert("b".to_string(), Rig::from_glb(&rig_b_bytes()).unwrap());
        rigs
    }

    #[test]
    fn static_pin_measures_zero_drift() {
        let clip_b = minimal_clip(&"b".repeat(64), "b-clip", serde_json::json!([]));
        let scene = test_scene("Chest", [0.2, 0.0, 0.0], clip_b);
        let measurements = measure_pins(&scene, &rigs()).expect("measures");
        assert_eq!(measurements.len(), 1);
        assert!(
            measurements[0].bind_error_mm < 1e-9,
            "bind {}",
            measurements[0].bind_error_mm
        );
        assert!(
            measurements[0].max_drift_mm < 1e-9,
            "drift {}",
            measurements[0].max_drift_mm
        );
        assert!(admission_refusal(&measurements[0]).is_none());
    }

    #[test]
    fn host_motion_without_endpoint_motion_drifts() {
        // B's root rotates 90 degrees about Z by frame 24: the
        // anchor swings away from A's static hand.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let clip_b = minimal_clip(
            &"b".repeat(64),
            "b-clip",
            serde_json::json!([{
                "target": {"kind": "joint", "name": "RootB", "property": "rotation"},
                "keys": [
                    {"frame": 0, "interp": "linear", "key_type": "keyframe", "value": [0.0, 0.0, 0.0, 1.0]},
                    {"frame": 24, "interp": "linear", "key_type": "keyframe", "value": [0.0, 0.0, half, half]}
                ]
            }]),
        );
        let scene = test_scene("Chest", [0.2, 0.0, 0.0], clip_b);
        let measurements = measure_pins(&scene, &rigs()).expect("measures");
        assert!(measurements[0].bind_error_mm < 1e-9);
        assert!(measurements[0].max_drift_mm > PIN_DRIFT_MAX_MM);
        let refusal = admission_refusal(&measurements[0]).expect("refuses");
        assert_eq!(refusal.code(), "TG-SCENE-PIN-DRIFT");
        assert!(
            refusal.message().contains("hand-on-chest"),
            "refusal names the pin: {refusal}"
        );
    }

    #[test]
    fn wrong_bind_offset_is_a_bind_error() {
        // The offset was declared from the wrong place: the
        // endpoint sits 100 mm from the declared anchor at
        // bind, in a static scene (drift == bind error).
        let clip_b = minimal_clip(&"b".repeat(64), "b-clip", serde_json::json!([]));
        let scene = test_scene("Chest", [0.3, 0.0, 0.0], clip_b);
        let measurements = measure_pins(&scene, &rigs()).expect("measures");
        assert!((measurements[0].bind_error_mm - 100.0).abs() < 1e-6);
        let refusal = bind_refusal(&measurements[0]).expect("refuses");
        assert_eq!(refusal.code(), "TG-SCENE-PIN-BIND");
        assert!(refusal.message().contains("hand-on-chest"));
    }

    #[test]
    fn nonexistent_host_bone_refuses_by_name() {
        let clip_b = minimal_clip(&"b".repeat(64), "b-clip", serde_json::json!([]));
        let scene = test_scene("NoSuchBone", [0.2, 0.0, 0.0], clip_b);
        let refused = measure_pins(&scene, &rigs()).expect_err("refuses");
        assert_eq!(refused.code(), "TG-SCENE-PIN-BONE");
        assert!(
            refused.message().contains("hand-on-chest"),
            "names the pin: {refused}"
        );
        assert!(
            refused.message().contains("NoSuchBone"),
            "names the bone: {refused}"
        );
    }
}
