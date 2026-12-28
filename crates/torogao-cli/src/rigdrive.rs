//! `estate-rigmap/1` — the pose/hand rig contract: drives rig
//! targets from `estate-faceparams/1` group channels (grill
//! item 3 follow-on; item 3 landed the reader, this module is
//! the consumer its account named as a rig-contract build).
//!
//! The mapping is data, not code: the canonical map document
//! (`data/estate-rigmap-1.json`, spec in
//! `data/estate-rigmap-1.md`) declares the rig space, the
//! landmark→rig rotation, the root point, the named bone set
//! (endpoints over group landmarks), and the rest pose. This
//! module interprets that document: per frame, each bone's
//! direction (`to − from`, carried into rig space) is rotated
//! from its rest direction by the shortest-arc quaternion.
//!
//! Validation runs against the group spec AS AMENDED
//! 2026-12-28 (the range cure): pose X −1..3, Y −1..6,
//! Z −5..5, V 0..1 — pose landmarks are the model's
//! extrapolated body estimate, so the envelope is a sanity
//! bound, not a frame clamp; hand ranges are unchanged
//! (X/Y 0..1, Z −2..2). The executable spec of record is
//! `facetrack/groups.py` GROUP_SPEC as amended, mirrored by
//! param-inject-1.md §4. NOTE: the GROUP_SPEC table inside
//! faceparams.rs still carries the pre-amendment pose ranges
//! at the time of writing — the lockstep amendment of that
//! table is the spec lane's act, not this module's; this
//! module's table is generated from the amended spec and the
//! divergence is named here rather than silently shared.
//!
//! Refusals are named findings (TG-RD-*) in the criteria
//! idiom, and per-frame refusals are aggregated in the drive
//! report — a frame whose pose group is absent is refused
//! whole (never held, never rest-filled), a bone that cannot
//! be driven in a frame is named with the reason, and every
//! channel with no rig target is listed in the report's
//! `undriven` census. Nothing is dropped silently.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::criteria::Finding;
use crate::packs::pack_str;
use crate::util::jget;

pub const RIGMAP_FORMAT: &str = "estate-rigmap/1";
pub const RIGDRIVE_FORMAT: &str = "torogao-rigdrive/1";
pub const RIGDRIVE_REPORT_FORMAT: &str = "torogao-rigdrive-report/1";
pub const TG_RD_FORMAT: &str = "TG-RD-FORMAT";
pub const TG_RD_TYPE: &str = "TG-RD-TYPE";
pub const TG_RD_MAP: &str = "TG-RD-MAP";
pub const TG_RD_UNKNOWN_GROUP: &str = "TG-RD-UNKNOWN-GROUP";
pub const TG_RD_UNKNOWN_CHANNEL: &str = "TG-RD-UNKNOWN-CHANNEL";
pub const TG_RD_RANGE: &str = "TG-RD-RANGE";
pub const TG_RD_NO_GROUPS: &str = "TG-RD-NO-GROUPS";
pub const TG_RD_HEADER: &str = "TG-RD-HEADER";

/// The groups this contract consumes, in spec order.
pub const RIG_GROUPS: &[&str] = &["pose", "hand_left", "hand_right"];

/// MediaPipe pose topology, PascalCased channel prefixes, in
/// topology order (groups.py POSE_LANDMARKS).
pub const POSE_LANDMARKS: &[&str] = &[
    "Nose",
    "LeftEyeInner",
    "LeftEye",
    "LeftEyeOuter",
    "RightEyeInner",
    "RightEye",
    "RightEyeOuter",
    "LeftEar",
    "RightEar",
    "MouthLeft",
    "MouthRight",
    "LeftShoulder",
    "RightShoulder",
    "LeftElbow",
    "RightElbow",
    "LeftWrist",
    "RightWrist",
    "LeftPinky",
    "RightPinky",
    "LeftIndex",
    "RightIndex",
    "LeftThumb",
    "RightThumb",
    "LeftHip",
    "RightHip",
    "LeftKnee",
    "RightKnee",
    "LeftAnkle",
    "RightAnkle",
    "LeftHeel",
    "RightHeel",
    "LeftFootIndex",
    "RightFootIndex",
];

/// MediaPipe hand topology, PascalCased channel prefixes
/// (groups.py HAND_LANDMARKS).
pub const HAND_LANDMARKS: &[&str] = &[
    "Wrist",
    "ThumbCmc",
    "ThumbMcp",
    "ThumbIp",
    "ThumbTip",
    "IndexFingerMcp",
    "IndexFingerPip",
    "IndexFingerDip",
    "IndexFingerTip",
    "MiddleFingerMcp",
    "MiddleFingerPip",
    "MiddleFingerDip",
    "MiddleFingerTip",
    "RingFingerMcp",
    "RingFingerPip",
    "RingFingerDip",
    "RingFingerTip",
    "PinkyMcp",
    "PinkyPip",
    "PinkyDip",
    "PinkyTip",
];

/// The landmark name prefixes of one group, or `None` for a
/// group this contract does not carry.
pub fn group_landmarks(group: &str) -> Option<&'static [&'static str]> {
    match group {
        "pose" => Some(POSE_LANDMARKS),
        "hand_left" | "hand_right" => Some(HAND_LANDMARKS),
        _ => None,
    }
}

/// One channel's declared range under the current spec.
fn axis_range(group: &str, axis: &str) -> (f64, f64) {
    if group == "pose" {
        // Amended 2026-12-28: the sanity envelope.
        match axis {
            "X" => (-1.0, 3.0),
            "Y" => (-1.0, 6.0),
            "Z" => (-5.0, 5.0),
            _ => (0.0, 1.0), // V
        }
    } else {
        match axis {
            "Z" => (-2.0, 2.0),
            _ => (0.0, 1.0), // X, Y
        }
    }
}

/// The canonical channel table of one group under the current
/// spec: `(channel id, min, max)` in topology order, axes in
/// X/Y/Z(/V) order. Empty for an unknown group.
pub fn group_channels(group: &str) -> Vec<(String, f64, f64)> {
    let Some(landmarks) = group_landmarks(group) else {
        return Vec::new();
    };
    let axes: &[&str] = if group == "pose" {
        &["X", "Y", "Z", "V"]
    } else {
        &["X", "Y", "Z"]
    };
    let mut out = Vec::new();
    for name in landmarks {
        for axis in axes {
            let (min, max) = axis_range(group, axis);
            out.push((format!("{name}_{axis}"), min, max));
        }
    }
    out
}

fn err(code: &'static str, subject: String, message: String) -> Finding {
    Finding::new(code, "error", subject, message)
}

fn warn(code: &'static str, subject: String, message: String) -> Finding {
    Finding::new(code, "warning", subject, message)
}

fn num_str(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

// ----------------------------------------------------------------
// The map document.

/// One bone endpoint: a landmark, or the midpoint of two.
#[derive(Debug, Clone)]
pub enum Endpoint {
    Landmark(String),
    Midpoint(String, String),
}

impl Endpoint {
    fn landmarks(&self) -> Vec<&str> {
        match self {
            Endpoint::Landmark(a) => vec![a],
            Endpoint::Midpoint(a, b) => vec![a, b],
        }
    }

    /// Evaluates the endpoint in a frame's group block; `None`
    /// names the first absent channel in `missing`.
    fn eval(
        &self,
        block: &serde_json::Map<String, Value>,
        missing: &mut Option<String>,
    ) -> Option<[f64; 3]> {
        let point = |name: &str, missing: &mut Option<String>| -> Option<[f64; 3]> {
            let mut out = [0.0; 3];
            for (k, axis) in ["X", "Y", "Z"].iter().enumerate() {
                let cid = format!("{name}_{axis}");
                match block.get(&cid).and_then(Value::as_f64) {
                    Some(v) => out[k] = v,
                    None => {
                        if missing.is_none() {
                            *missing = Some(cid);
                        }
                        return None;
                    }
                }
            }
            Some(out)
        };
        match self {
            Endpoint::Landmark(a) => point(a, missing),
            Endpoint::Midpoint(a, b) => {
                let pa = point(a, missing)?;
                let pb = point(b, missing)?;
                Some([
                    (pa[0] + pb[0]) / 2.0,
                    (pa[1] + pb[1]) / 2.0,
                    (pa[2] + pb[2]) / 2.0,
                ])
            }
        }
    }

    /// Evaluates the endpoint against rest landmark positions.
    fn eval_rest(&self, rest: &BTreeMap<String, [f64; 3]>) -> Option<[f64; 3]> {
        match self {
            Endpoint::Landmark(a) => rest.get(a).copied(),
            Endpoint::Midpoint(a, b) => {
                let pa = rest.get(a)?;
                let pb = rest.get(b)?;
                Some([
                    (pa[0] + pb[0]) / 2.0,
                    (pa[1] + pb[1]) / 2.0,
                    (pa[2] + pb[2]) / 2.0,
                ])
            }
        }
    }
}

/// One named rig target.
#[derive(Debug, Clone)]
pub struct RigBone {
    pub id: String,
    pub group: String,
    pub from: Endpoint,
    pub to: Endpoint,
}

/// A parsed, validated `estate-rigmap/1` document, with rest
/// directions precomputed per bone.
#[derive(Debug, Clone)]
pub struct RigMap {
    pub root_id: String,
    pub root_group: String,
    pub root_point: Endpoint,
    pub root_scale: f64,
    pub bones: Vec<RigBone>,
    rest_dirs: Vec<[f64; 3]>,
    to_rig: [[f64; 3]; 3],
    rest: BTreeMap<String, BTreeMap<String, [f64; 3]>>,
}

impl RigMap {
    /// The target ids, in map order.
    pub fn target_ids(&self) -> Vec<String> {
        self.bones.iter().map(|b| b.id.clone()).collect()
    }

    /// The rest position of one landmark of one group.
    pub fn rest_landmark(&self, group: &str, name: &str) -> Option<[f64; 3]> {
        self.rest.get(group)?.get(name).copied()
    }
}

fn parse_endpoint(
    v: &Value,
    group: &str,
    at: &str,
    findings: &mut Vec<Finding>,
) -> Option<Endpoint> {
    let known = |name: &str, findings: &mut Vec<Finding>| -> bool {
        let ok = group_landmarks(group)
            .map(|list| list.contains(&name))
            .unwrap_or(false);
        if !ok {
            findings.push(err(
                TG_RD_MAP,
                at.into(),
                format!("rigmap endpoint landmark '{name}' is not a landmark of group '{group}'"),
            ));
        }
        ok
    };
    if let Some(name) = v.as_str() {
        return known(name, findings).then(|| Endpoint::Landmark(name.to_string()));
    }
    if let Some(pair) = jget(v, "midpoint").as_array() {
        if pair.len() == 2 {
            let a = pair[0].as_str().unwrap_or("");
            let b = pair[1].as_str().unwrap_or("");
            let ok = known(a, findings) & known(b, findings);
            return ok.then(|| Endpoint::Midpoint(a.to_string(), b.to_string()));
        }
    }
    findings.push(err(
        TG_RD_MAP,
        at.into(),
        "rigmap endpoint is neither a landmark name nor a {midpoint: [a, b]} pair".into(),
    ));
    None
}

/// Reads and validates one `estate-rigmap/1` document.
/// Returns the map only when there are no error findings.
pub fn load_rigmap(text: &str) -> (Option<RigMap>, Vec<Finding>) {
    let mut findings = Vec::new();
    let doc: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            return (
                None,
                vec![err(
                    TG_RD_MAP,
                    "rigmap".into(),
                    format!("rigmap document is not JSON: {e}"),
                )],
            );
        }
    };
    if pack_str(&doc, "format") != RIGMAP_FORMAT {
        findings.push(err(
            TG_RD_MAP,
            "rigmap.format".into(),
            format!("format is not '{RIGMAP_FORMAT}'"),
        ));
        return (None, findings);
    }
    // to_rig_matrix: 3x3 finite numbers.
    let mut to_rig = [[0.0f64; 3]; 3];
    match jget(&doc, "to_rig_matrix").as_array() {
        Some(rows) if rows.len() == 3 => {
            for (r, row) in rows.iter().enumerate() {
                match row.as_array() {
                    Some(cols) if cols.len() == 3 => {
                        for (c, cell) in cols.iter().enumerate() {
                            match cell.as_f64() {
                                Some(v) if v.is_finite() => to_rig[r][c] = v,
                                _ => findings.push(err(
                                    TG_RD_MAP,
                                    "rigmap.to_rig_matrix".into(),
                                    format!("to_rig_matrix[{r}][{c}] is not a finite number"),
                                )),
                            }
                        }
                    }
                    _ => findings.push(err(
                        TG_RD_MAP,
                        "rigmap.to_rig_matrix".into(),
                        format!("to_rig_matrix row {r} is not a 3-array"),
                    )),
                }
            }
        }
        _ => findings.push(err(
            TG_RD_MAP,
            "rigmap.to_rig_matrix".into(),
            "to_rig_matrix is not a 3x3 array".into(),
        )),
    }
    // Rest landmarks: every landmark of every used group must
    // be present — the rest pose is a whole pose.
    let mut rest: BTreeMap<String, BTreeMap<String, [f64; 3]>> = BTreeMap::new();
    if let Some(groups) = jget(&doc, "rest_landmarks").as_object() {
        for (gid, table) in groups {
            let mut out = BTreeMap::new();
            if let Some(table) = table.as_object() {
                for (name, pos) in table {
                    match pos.as_array() {
                        Some(p) if p.len() == 3 => {
                            let mut arr = [0.0; 3];
                            let mut ok = true;
                            for (k, cell) in p.iter().enumerate() {
                                match cell.as_f64() {
                                    Some(v) if v.is_finite() => arr[k] = v,
                                    _ => ok = false,
                                }
                            }
                            if ok {
                                out.insert(name.clone(), arr);
                            } else {
                                findings.push(err(
                                    TG_RD_MAP,
                                    format!("rigmap.rest_landmarks.{gid}.{name}"),
                                    "rest position is not three finite numbers".into(),
                                ));
                            }
                        }
                        _ => findings.push(err(
                            TG_RD_MAP,
                            format!("rigmap.rest_landmarks.{gid}.{name}"),
                            "rest position is not a 3-array".into(),
                        )),
                    }
                }
            }
            rest.insert(gid.clone(), out);
        }
    }
    // Root.
    let root_doc = jget(&doc, "root");
    let root_id = pack_str(&root_doc, "id");
    let root_group = pack_str(&root_doc, "group");
    let root_scale = jget(&root_doc, "scale").as_f64().unwrap_or(1.0);
    let root_point = parse_endpoint(
        &jget(&root_doc, "point"),
        &root_group,
        "rigmap.root.point",
        &mut findings,
    );
    // Bones.
    let mut bones: Vec<RigBone> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    if let Some(list) = jget(&doc, "bones").as_array() {
        for (i, b) in list.iter().enumerate() {
            let at = format!("rigmap.bones[{i}]");
            let id = pack_str(b, "id");
            let group = pack_str(b, "group");
            if group_landmarks(&group).is_none() {
                findings.push(err(
                    TG_RD_MAP,
                    at.clone(),
                    format!("bone group '{group}' is not a group of this contract"),
                ));
                continue;
            }
            if seen.contains(&id) {
                findings.push(err(
                    TG_RD_MAP,
                    at.clone(),
                    format!("duplicate bone id '{id}'"),
                ));
                continue;
            }
            let from = parse_endpoint(&jget(b, "from"), &group, &at, &mut findings);
            let to = parse_endpoint(&jget(b, "to"), &group, &at, &mut findings);
            if let (Some(from), Some(to)) = (from, to) {
                seen.push(id.clone());
                bones.push(RigBone {
                    id,
                    group,
                    from,
                    to,
                });
            }
        }
    } else {
        findings.push(err(
            TG_RD_MAP,
            "rigmap.bones".into(),
            "rigmap carries no bones array".into(),
        ));
    }
    if bones.is_empty() && !findings.iter().any(|f| f.severity == "error") {
        findings.push(err(
            TG_RD_MAP,
            "rigmap.bones".into(),
            "rigmap carries no bones".into(),
        ));
    }
    if findings.iter().any(|f| f.severity == "error") {
        return (None, findings);
    }
    let root_point = root_point.expect("validated above");
    // Rest completeness + rest directions.
    let mut used_groups: Vec<&str> = bones.iter().map(|b| b.group.as_str()).collect();
    used_groups.push(root_group.as_str());
    used_groups.sort_unstable();
    used_groups.dedup();
    for gid in &used_groups {
        let Some(landmarks) = group_landmarks(gid) else {
            findings.push(err(
                TG_RD_MAP,
                "rigmap.root".into(),
                format!("group '{gid}' is not a group of this contract"),
            ));
            continue;
        };
        let table = rest.get(*gid);
        for name in landmarks {
            if table.and_then(|t| t.get(*name)).is_none() {
                findings.push(err(
                    TG_RD_MAP,
                    format!("rigmap.rest_landmarks.{gid}"),
                    format!("rest pose carries no position for '{gid}/{name}'"),
                ));
            }
        }
    }
    if findings.iter().any(|f| f.severity == "error") {
        return (None, findings);
    }
    let apply = |v: [f64; 3]| -> [f64; 3] {
        [
            to_rig[0][0] * v[0] + to_rig[0][1] * v[1] + to_rig[0][2] * v[2],
            to_rig[1][0] * v[0] + to_rig[1][1] * v[1] + to_rig[1][2] * v[2],
            to_rig[2][0] * v[0] + to_rig[2][1] * v[1] + to_rig[2][2] * v[2],
        ]
    };
    let mut rest_dirs = Vec::new();
    for b in &bones {
        let table = &rest[&b.group];
        let f = b.from.eval_rest(table).expect("rest complete");
        let t = b.to.eval_rest(table).expect("rest complete");
        let d = apply([t[0] - f[0], t[1] - f[1], t[2] - f[2]]);
        match norm(d) {
            Some(u) => rest_dirs.push(u),
            None => findings.push(err(
                TG_RD_MAP,
                format!("rigmap.bones.{}", b.id),
                format!("bone '{}' has a degenerate rest direction", b.id),
            )),
        }
    }
    if findings.iter().any(|f| f.severity == "error") {
        return (None, findings);
    }
    (
        Some(RigMap {
            root_id,
            root_group,
            root_point,
            root_scale,
            bones,
            rest_dirs,
            to_rig,
            rest,
        }),
        findings,
    )
}

/// The canonical map shipped in the tree
/// (`data/estate-rigmap-1.json`).
pub fn default_rigmap() -> (Option<RigMap>, Vec<Finding>) {
    load_rigmap(include_str!("../data/estate-rigmap-1.json"))
}

// ----------------------------------------------------------------
// Vector math (fixed rules; the format document states them).

fn norm(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if !len.is_finite() || len < 1e-12 {
        None
    } else {
        Some([v[0] / len, v[1] / len, v[2] / len])
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The shortest-arc quaternion `[w, x, y, z]` carrying unit
/// vector `a` onto unit vector `b`, sign-canonicalised.
fn shortest_arc(a: [f64; 3], b: [f64; 3]) -> [f64; 4] {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    let mut q: [f64; 4];
    if d < -1.0 + 1e-12 {
        // Antiparallel: axis = a x e, e the rig axis least
        // aligned with a (first of x, y, z on ties).
        let mut e = [1.0, 0.0, 0.0];
        let mut best = a[0].abs();
        if a[1].abs() < best {
            e = [0.0, 1.0, 0.0];
            best = a[1].abs();
        }
        if a[2].abs() < best {
            e = [0.0, 0.0, 1.0];
        }
        let axis = norm(cross(a, e)).unwrap_or([0.0, 1.0, 0.0]);
        q = [0.0, axis[0], axis[1], axis[2]];
    } else {
        let c = cross(a, b);
        q = [1.0 + d, c[0], c[1], c[2]];
        let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        for x in q.iter_mut() {
            *x /= len;
        }
    }
    // Canonical sign: w > 0, else first nonzero of x, y, z > 0.
    let flip = q[0] < 0.0
        || (q[0] == 0.0
            && (q[1] < 0.0 || (q[1] == 0.0 && (q[2] < 0.0 || (q[2] == 0.0 && q[3] < 0.0)))));
    if flip {
        for x in q.iter_mut() {
            *x = -*x;
        }
    }
    q
}

// ----------------------------------------------------------------
// The drive.

/// One drive outcome: the output stream (when the drive
/// stands), the report document, and the findings.
pub struct RigDrive {
    pub output: Option<String>,
    pub report: Value,
    pub findings: Vec<Finding>,
}

/// An aggregated per-frame refusal set for the report.
#[derive(Default)]
struct Refusals {
    /// (code, subject) -> frame indices, in encounter order.
    by_key: BTreeMap<(String, String), Vec<i64>>,
}

impl Refusals {
    fn push(&mut self, code: &str, subject: &str, frame: i64) {
        self.by_key
            .entry((code.to_string(), subject.to_string()))
            .or_default()
            .push(frame);
    }

    fn to_json(&self) -> Value {
        let rows: Vec<Value> = self
            .by_key
            .iter()
            .map(|((code, subject), frames)| {
                json!({"code": code, "subject": subject, "frames": frames})
            })
            .collect();
        Value::Array(rows)
    }
}

/// Drives one take through one rigmap. The take is validated
/// against the current (amended) spec first; any validation
/// error refuses the whole drive by name.
pub fn drive_take(text: &str, map: &RigMap) -> RigDrive {
    let mut findings: Vec<Finding> = Vec::new();
    // Parse (read_face_take's shape: header line + frame lines).
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(first) = lines.next() else {
        findings.push(err(
            TG_RD_TYPE,
            "take".into(),
            "take carries no header line".into(),
        ));
        return RigDrive {
            output: None,
            report: drive_report(map, 0, 0, &Refusals::default(), &[], &findings),
            findings,
        };
    };
    let header: Value = match serde_json::from_str(first) {
        Ok(v) => v,
        Err(e) => {
            findings.push(err(
                TG_RD_TYPE,
                "header".into(),
                format!("header line is not JSON: {e}"),
            ));
            return RigDrive {
                output: None,
                report: drive_report(map, 0, 0, &Refusals::default(), &[], &findings),
                findings,
            };
        }
    };
    let mut frames: Vec<Value> = Vec::new();
    for (i, line) in lines.enumerate() {
        match serde_json::from_str::<Value>(line) {
            Ok(v) => frames.push(v),
            Err(e) => findings.push(err(
                TG_RD_TYPE,
                format!("frames[{i}]"),
                format!("frame line is not JSON: {e}"),
            )),
        }
    }
    if pack_str(&header, "format") != crate::faceparams::FACEPARAMS_FORMAT {
        findings.push(err(
            TG_RD_FORMAT,
            "header.format".into(),
            format!("format is not '{}'", crate::faceparams::FACEPARAMS_FORMAT),
        ));
    }
    // Declared groups vs the spec of record.
    let mut declared: BTreeMap<String, BTreeMap<String, (f64, f64)>> = BTreeMap::new();
    if let Some(groups) = jget(&header, "groups").as_array() {
        for g in groups {
            let gid = pack_str(g, "id");
            let canonical = group_channels(&gid);
            if canonical.is_empty() {
                findings.push(err(
                    TG_RD_UNKNOWN_GROUP,
                    "header.groups".into(),
                    format!("unknown_group_id: {gid}"),
                ));
                continue;
            }
            let spec: BTreeMap<String, (f64, f64)> = canonical
                .into_iter()
                .map(|(id, lo, hi)| (id, (lo, hi)))
                .collect();
            let mut chans = BTreeMap::new();
            if let Some(list) = jget(g, "channels").as_array() {
                for c in list {
                    let cid = pack_str(c, "id");
                    match spec.get(&cid) {
                        None => findings.push(err(
                            TG_RD_UNKNOWN_CHANNEL,
                            format!("header.groups.{gid}"),
                            format!("unknown_group_channel: {gid}/{cid}"),
                        )),
                        Some(&(lo, hi)) => {
                            chans.insert(
                                cid,
                                (
                                    jget(c, "min").as_f64().unwrap_or(lo),
                                    jget(c, "max").as_f64().unwrap_or(hi),
                                ),
                            );
                        }
                    }
                }
            }
            declared.insert(gid, chans);
        }
    }
    if declared.is_empty() && findings.is_empty() {
        findings.push(err(
            TG_RD_NO_GROUPS,
            "header.groups".into(),
            "take declares no parameter groups; there is nothing to drive".into(),
        ));
    }
    // Header ranges superseded by the amendment: named per
    // group, never silently re-ranged.
    let mut header_notes: Vec<Value> = Vec::new();
    for (gid, chans) in &declared {
        let spec: BTreeMap<String, (f64, f64)> = group_channels(gid)
            .into_iter()
            .map(|(id, lo, hi)| (id, (lo, hi)))
            .collect();
        let superseded = chans
            .iter()
            .filter(|(cid, range)| spec.get(*cid) != Some(range))
            .count();
        if superseded > 0 {
            header_notes.push(json!({
                "code": "header_declared_ranges_superseded",
                "group": gid,
                "channels": superseded,
            }));
            findings.push(warn(
                TG_RD_HEADER,
                format!("header.groups.{gid}"),
                format!(
                    "header_declared_ranges_superseded: {gid} declares pre-amendment ranges for {superseded} channels; values are validated against estate-faceparams/1 as amended 2026-12-28"
                ),
            ));
        }
    }
    // Frame values against the CURRENT spec (not the header's
    // declared ranges — those may predate the amendment).
    if findings.iter().all(|f| f.severity != "error") {
        for (i, frame) in frames.iter().enumerate() {
            let at = format!("frames[{i}]");
            if let Some(g) = jget(frame, "g").as_object() {
                for (gid, block) in g {
                    if !declared.contains_key(gid) {
                        findings.push(err(
                            TG_RD_UNKNOWN_GROUP,
                            format!("{at}.g.{gid}"),
                            format!("unknown_group_id: {gid}"),
                        ));
                        continue;
                    }
                    let spec: BTreeMap<String, (f64, f64)> = group_channels(gid)
                        .into_iter()
                        .map(|(id, lo, hi)| (id, (lo, hi)))
                        .collect();
                    let Some(block) = block.as_object() else {
                        findings.push(err(
                            TG_RD_TYPE,
                            format!("{at}.g.{gid}"),
                            format!("group block '{gid}' is not a JSON object"),
                        ));
                        continue;
                    };
                    for (cid, v) in block {
                        match spec.get(cid) {
                            None => findings.push(err(
                                TG_RD_UNKNOWN_CHANNEL,
                                format!("{at}.g.{gid}.{cid}"),
                                format!("unknown_group_channel: {gid}/{cid}"),
                            )),
                            Some(&(lo, hi)) => match v.as_f64() {
                                Some(value) if value.is_finite() && value >= lo && value <= hi => {}
                                Some(value) => findings.push(err(
                                    TG_RD_RANGE,
                                    format!("{at}.g.{gid}.{cid}"),
                                    format!(
                                        "group_channel_out_of_range: {gid}/{cid}={} is outside the amended spec range [{}, {}]",
                                        num_str(value),
                                        num_str(lo),
                                        num_str(hi)
                                    ),
                                )),
                                None => findings.push(err(
                                    TG_RD_TYPE,
                                    format!("{at}.g.{gid}.{cid}"),
                                    "value is not a number".into(),
                                )),
                            },
                        }
                    }
                }
            }
        }
    }
    let frames_in = frames.len();
    if findings.iter().any(|f| f.severity == "error") {
        return RigDrive {
            output: None,
            report: drive_report(
                map,
                frames_in,
                0,
                &Refusals::default(),
                &header_notes,
                &findings,
            ),
            findings,
        };
    }
    // Drive.
    let apply = |v: [f64; 3]| -> [f64; 3] {
        [
            map.to_rig[0][0] * v[0] + map.to_rig[0][1] * v[1] + map.to_rig[0][2] * v[2],
            map.to_rig[1][0] * v[0] + map.to_rig[1][1] * v[1] + map.to_rig[1][2] * v[2],
            map.to_rig[2][0] * v[0] + map.to_rig[2][1] * v[1] + map.to_rig[2][2] * v[2],
        ]
    };
    let mut refusals = Refusals::default();
    let mut out_lines: Vec<String> = Vec::new();
    let mut target_ids = map.target_ids();
    target_ids.sort();
    out_lines.push(
        json!({
            "format": RIGDRIVE_FORMAT,
            "rigmap": RIGMAP_FORMAT,
            "root": map.root_id,
            "targets": target_ids,
        })
        .to_string(),
    );
    let mut frames_driven = 0usize;
    for (fi, frame) in frames.iter().enumerate() {
        let i = jget(frame, "i").as_i64().unwrap_or(fi as i64);
        let g = jget(frame, "g");
        let pose_block = g.get("pose").and_then(Value::as_object);
        let Some(pose_block) = pose_block else {
            refusals.push("pose_group_absent", "pose", i);
            continue;
        };
        // Root.
        let mut missing: Option<String> = None;
        let Some(root_lm) = map.root_point.eval(pose_block, &mut missing) else {
            refusals.push(
                "channel_absent",
                &format!("{} ({})", map.root_id, missing.as_deref().unwrap_or("?")),
                i,
            );
            continue;
        };
        let root_rig = apply(root_lm);
        let root = [
            root_rig[0] * map.root_scale,
            root_rig[1] * map.root_scale,
            root_rig[2] * map.root_scale,
        ];
        let mut bones_out: BTreeMap<String, Value> = BTreeMap::new();
        for (bi, bone) in map.bones.iter().enumerate() {
            let block = if bone.group == "pose" {
                Some(pose_block)
            } else {
                g.get(&bone.group).and_then(Value::as_object)
            };
            let Some(block) = block else {
                refusals.push("group_absent", &bone.id, i);
                continue;
            };
            let mut missing: Option<String> = None;
            let f = bone.from.eval(block, &mut missing);
            let t = match f {
                Some(_) => bone.to.eval(block, &mut missing),
                None => None,
            };
            let (Some(f), Some(t)) = (f, t) else {
                refusals.push(
                    "channel_absent",
                    &format!("{} ({})", bone.id, missing.as_deref().unwrap_or("?")),
                    i,
                );
                continue;
            };
            let d = apply([t[0] - f[0], t[1] - f[1], t[2] - f[2]]);
            match norm(d) {
                Some(u) => {
                    let q = shortest_arc(map.rest_dirs[bi], u);
                    bones_out.insert(bone.id.clone(), json!(q));
                }
                None => refusals.push("degenerate_bone_direction", &bone.id, i),
            }
        }
        frames_driven += 1;
        out_lines.push(
            json!({
                "i": i,
                "t": jget(frame, "t"),
                "root": root,
                "bones": bones_out,
            })
            .to_string(),
        );
    }
    if frames_driven == 0 {
        findings.push(err(
            TG_RD_NO_GROUPS,
            "take".into(),
            "no frame carried the pose group; there is nothing to drive".into(),
        ));
        return RigDrive {
            output: None,
            report: drive_report(map, frames_in, 0, &refusals, &header_notes, &findings),
            findings,
        };
    }
    let output = out_lines.join("\n") + "\n";
    RigDrive {
        report: drive_report(
            map,
            frames_in,
            frames_driven,
            &refusals,
            &header_notes,
            &findings,
        ),
        output: Some(output),
        findings,
    }
}

/// The channels of the contract's groups that no bone or root
/// endpoint consumes — each named, with the reason.
fn undriven_census(map: &RigMap) -> Vec<Value> {
    let mut consumed: Vec<(String, String)> = Vec::new(); // (group, landmark)
    let mut note = |group: &str, ep: &Endpoint| {
        for name in ep.landmarks() {
            consumed.push((group.to_string(), name.to_string()));
        }
    };
    note(&map.root_group, &map.root_point);
    for b in &map.bones {
        note(&b.group, &b.from);
        note(&b.group, &b.to);
    }
    let mut out = Vec::new();
    for group in RIG_GROUPS {
        for (cid, _, _) in group_channels(group) {
            let landmark = cid.rsplit_once('_').map(|(n, _)| n).unwrap_or("");
            let axis = cid.rsplit('_').next().unwrap_or("");
            let used = axis != "V" && consumed.iter().any(|(g, n)| g == group && n == landmark);
            if !used {
                out.push(json!({
                    "channel": format!("{group}/{cid}"),
                    "reason": "no_rig_target",
                }));
            }
        }
    }
    out
}

fn drive_report(
    map: &RigMap,
    frames_in: usize,
    frames_driven: usize,
    refusals: &Refusals,
    header_notes: &[Value],
    findings: &[Finding],
) -> Value {
    let mut target_ids = map.target_ids();
    target_ids.sort();
    json!({
        "format": RIGDRIVE_REPORT_FORMAT,
        "rigmap": RIGMAP_FORMAT,
        "root": map.root_id,
        "targets": target_ids,
        "frames_in": frames_in,
        "frames_driven": frames_driven,
        "refusals": refusals.to_json(),
        "undriven": undriven_census(map),
        "header_notes": header_notes,
        "findings": findings
            .iter()
            .map(|f| json!({
                "code": f.code,
                "severity": f.severity,
                "subject": f.subject,
                "message": f.message,
            }))
            .collect::<Vec<_>>(),
    })
}
