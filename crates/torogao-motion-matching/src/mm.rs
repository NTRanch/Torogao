//! mm.py — the motion-matching mechanism: quaternions, clip
//! resampling, canonical162 FK, trajectory+pose features, the
//! pose-search database, and the FD-K kinematic census. A direct
//! port of the Python original; numpy semantics (population std,
//! linear percentile, axis choices — including the census's
//! contact-slide axis quirk) are reproduced exactly.

use std::collections::BTreeMap;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::pyjson::{JVal, percentile, py_round};
use crate::{MmError, Result};

pub const ROOT: &str = "mixamorig:Hips";
pub const FEET: [&str; 2] = ["mixamorig:LeftFoot", "mixamorig:RightFoot"];
pub const HORIZONS: [usize; 3] = [10, 20, 30];
pub const CADENCE: usize = 10;
pub const BLEND: usize = 6;
/// Trajectory block width (rest of the feature row is pose).
pub const TRAJ_DIM: usize = 2 * HORIZONS.len() + 2;

pub type V3 = [f64; 3];
pub type Quat = [f64; 4];

const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

// ---------------------------------------------------------------- quaternions

pub fn qnorm(q: Quat) -> Quat {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
}

pub fn qmul(a: Quat, b: Quat) -> Quat {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn qinv(q: Quat) -> Quat {
    let s = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    [-q[0] / s, -q[1] / s, -q[2] / s, q[3] / s]
}

pub fn qrot(q: Quat, v: V3) -> V3 {
    let qv: Quat = [v[0], v[1], v[2], 0.0];
    let r = qmul(qmul(q, qv), qinv(q));
    [r[0], r[1], r[2]]
}

pub fn slerp(a: Quat, b: Quat, t: f64) -> Quat {
    let a = qnorm(a);
    let mut b = qnorm(b);
    let mut d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if d < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
    }
    d = d.abs();
    let th = d.clamp(-1.0, 1.0).acos();
    let s = th.sin();
    let (w0, w1) = if s < 1e-6 {
        (1.0 - t, t)
    } else {
        (
            ((1.0 - t) * th).sin() / s.max(1e-9),
            (t * th).sin() / s.max(1e-9),
        )
    };
    qnorm([
        a[0] * w0 + b[0] * w1,
        a[1] * w0 + b[1] * w1,
        a[2] * w0 + b[2] * w1,
        a[3] * w0 + b[3] * w1,
    ])
}

pub fn yaw_of(q: Quat) -> f64 {
    let fwd = qrot(q, [0.0, 0.0, 1.0]);
    fwd[0].atan2(fwd[2])
}

// ---------------------------------------------------------------- clip i/o

fn json_f64(v: &serde_json::Value) -> Result<f64> {
    v.as_f64()
        .ok_or_else(|| MmError::Invalid("non-numeric value in clip document".to_string()))
}

fn json_vec(v: &serde_json::Value) -> Result<Vec<f64>> {
    let a = v
        .as_array()
        .ok_or_else(|| MmError::Invalid("expected an array value in clip document".to_string()))?;
    if a.len() > 4096 {
        return Err(MmError::Invalid("channel value too wide".to_string()));
    }
    a.iter().map(json_f64).collect()
}

pub fn load_json_file(path: &Path) -> Result<serde_json::Value> {
    let text = std::fs::read_to_string(path).map_err(|e| MmError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    serde_json::from_str(&text).map_err(|e| MmError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })
}

/// Resample one channel to n dense frames (slerp for quats, lerp
/// otherwise). Mirrors mm.dense_track.
fn dense_track(keys: &[(i64, Vec<f64>)], n: usize, rotation: bool) -> Vec<Vec<f64>> {
    assert!(!keys.is_empty(), "dense_track needs at least one key");
    let width = keys[0].1.len();
    let vals: Vec<Vec<f64>> = if rotation {
        keys.iter()
            .map(|(_, v)| {
                let q: Quat = [v[0], v[1], v[2], v[3]];
                qnorm(q).to_vec()
            })
            .collect()
    } else {
        keys.iter().map(|(_, v)| v.clone()).collect()
    };
    if keys.len() == 1 {
        return (0..n).map(|_| vals[0].clone()).collect();
    }
    let fr: Vec<i64> = keys.iter().map(|(f, _)| *f).collect();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        // searchsorted(fr, i, side="right") - 1, clipped to [0, len-2]
        let mut cnt = 0usize;
        for f in &fr {
            if *f <= i as i64 {
                cnt += 1;
            }
        }
        let idx = (cnt as i64 - 1).clamp(0, (fr.len() - 2) as i64) as usize;
        let nxt = (idx + 1).min(fr.len() - 1);
        let (f0, f1) = (fr[idx], fr[nxt]);
        let t = if f1 > f0 {
            (i as f64 - f0 as f64) / ((f1 - f0) as f64).max(1.0)
        } else {
            0.0
        };
        if rotation {
            let a: Quat = [vals[idx][0], vals[idx][1], vals[idx][2], vals[idx][3]];
            let b: Quat = [vals[nxt][0], vals[nxt][1], vals[nxt][2], vals[nxt][3]];
            out.push(slerp(a, b, t).to_vec());
        } else {
            let mut row = vec![0.0; width];
            for (k, cell) in row.iter_mut().enumerate() {
                *cell = vals[idx][k] * (1.0 - t) + vals[nxt][k] * t;
            }
            out.push(row);
        }
    }
    out
}

/// A torogao-motion-clip/2 document with dense per-joint rotation
/// tracks and the root translation track. Mirrors mm.Clip.
#[derive(Debug, Clone)]
pub struct Clip {
    pub name: String,
    pub rate: f64,
    pub n: usize,
    pub rot: BTreeMap<String, Vec<Quat>>,
    pub trans: Vec<V3>,
    /// Joint names with rotation channels, sorted (Python `sorted`).
    pub joints: Vec<String>,
}

impl Clip {
    pub fn from_doc(doc: &serde_json::Value) -> Result<Clip> {
        let name = doc
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| MmError::Invalid("clip.name missing".to_string()))?
            .to_string();
        let rate_num = json_f64(
            doc.pointer("/rate/num")
                .ok_or_else(|| MmError::Invalid("clip.rate missing".to_string()))?,
        )?;
        let rate_den = json_f64(
            doc.pointer("/rate/den")
                .ok_or_else(|| MmError::Invalid("clip.rate missing".to_string()))?,
        )?;
        let start = doc
            .pointer("/range/start")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| MmError::Invalid("clip.range missing".to_string()))?;
        let end = doc
            .pointer("/range/end")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| MmError::Invalid("clip.range missing".to_string()))?;
        if end < start || (end - start) > 10_000_000 {
            return Err(MmError::Invalid("clip range out of bounds".to_string()));
        }
        let n = (end - start + 1) as usize;
        let channels = doc
            .get("channels")
            .and_then(|v| v.as_array())
            .ok_or_else(|| MmError::Invalid("clip.channels missing".to_string()))?;
        let mut rot: BTreeMap<String, Vec<Quat>> = BTreeMap::new();
        let mut trans: Option<Vec<V3>> = None;
        for c in channels {
            let target = c.get("target").cloned().unwrap_or(serde_json::Value::Null);
            if target.get("kind").and_then(|v| v.as_str()) != Some("joint") {
                continue;
            }
            let jname = target
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let prop = target
                .get("property")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let keys_json = c
                .get("keys")
                .and_then(|v| v.as_array())
                .ok_or_else(|| MmError::Invalid("channel keys missing".to_string()))?;
            if keys_json.is_empty() || keys_json.len() > 10_000_000 {
                return Err(MmError::Invalid(
                    "channel key count out of bounds".to_string(),
                ));
            }
            let mut keys: Vec<(i64, Vec<f64>)> = Vec::with_capacity(keys_json.len());
            for k in keys_json {
                let frame = k
                    .get("frame")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| MmError::Invalid("key frame missing".to_string()))?;
                let value = json_vec(
                    k.get("value")
                        .ok_or_else(|| MmError::Invalid("key value missing".to_string()))?,
                )?;
                keys.push((frame, value));
            }
            if prop == "rotation" {
                let dense = dense_track(&keys, n, true);
                let track: Vec<Quat> = dense.iter().map(|v| [v[0], v[1], v[2], v[3]]).collect();
                rot.insert(jname, track);
            } else if prop == "translation" && jname == ROOT {
                let dense = dense_track(&keys, n, false);
                trans = Some(dense.iter().map(|v| [v[0], v[1], v[2]]).collect());
            }
        }
        let trans = trans.unwrap_or_else(|| vec![[0.0; 3]; n]);
        let joints: Vec<String> = rot.keys().cloned().collect();
        Ok(Clip {
            name,
            rate: rate_num / rate_den,
            n,
            rot,
            trans,
            joints,
        })
    }

    pub fn from_path(path: &Path) -> Result<Clip> {
        Clip::from_doc(&load_json_file(path)?)
    }
}

/// FK result: (positions, quaternions), each per joint in rig order.
pub type FkResult = (Vec<(String, Vec<V3>)>, Vec<(String, Vec<Quat>)>);

/// features_for result: (feature rows, root path, FK positions).
pub type FeaturesResult = (Vec<Vec<f64>>, Vec<V3>, Vec<(String, Vec<V3>)>);

// ---------------------------------------------------------------- FK

/// canonical162 rig: hierarchy + rest pose. Mirrors mm.Rig.
#[derive(Debug, Clone)]
pub struct Rig {
    /// Parent per joint, in hierarchy document order.
    pub parent: Vec<(String, Option<String>)>,
    pub rest_pos: BTreeMap<String, V3>,
    pub rest_quat: BTreeMap<String, Quat>,
    /// FK evaluation order (parents before children).
    pub order: Vec<String>,
    pub local_off: BTreeMap<String, V3>,
}

impl Rig {
    pub fn from_doc(doc: &serde_json::Value) -> Result<Rig> {
        let hierarchy = doc
            .get("hierarchy")
            .and_then(|v| v.as_array())
            .ok_or_else(|| MmError::Invalid("rig.hierarchy missing".to_string()))?;
        if hierarchy.len() > 4096 {
            return Err(MmError::Invalid(
                "rig hierarchy exceeds 4096 joints".to_string(),
            ));
        }
        let mut parent: Vec<(String, Option<String>)> = Vec::with_capacity(hierarchy.len());
        for h in hierarchy {
            let name = h
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| MmError::Invalid("hierarchy name missing".to_string()))?
                .to_string();
            let p = match h.get("parent") {
                Some(serde_json::Value::Null) | None => None,
                Some(serde_json::Value::String(s)) => Some(s.clone()),
                _ => return Err(MmError::Invalid("hierarchy parent type".to_string())),
            };
            parent.push((name, p));
        }
        let rest = doc
            .get("rest")
            .and_then(|v| v.as_object())
            .ok_or_else(|| MmError::Invalid("rig.rest missing".to_string()))?;
        let mut rest_pos = BTreeMap::new();
        let mut rest_quat = BTreeMap::new();
        for (name, d) in rest {
            let pos = json_vec(
                d.get("pos")
                    .ok_or_else(|| MmError::Invalid("rest pos missing".to_string()))?,
            )?;
            let quat = json_vec(
                d.get("quat_xyzw")
                    .ok_or_else(|| MmError::Invalid("rest quat missing".to_string()))?,
            )?;
            rest_pos.insert(name.clone(), [pos[0], pos[1], pos[2]]);
            rest_quat.insert(name.clone(), qnorm([quat[0], quat[1], quat[2], quat[3]]));
        }
        // DFS visit order, mirroring the Python recursion.
        let parent_map: BTreeMap<String, Option<String>> = parent.iter().cloned().collect();
        let mut order: Vec<String> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        fn visit(
            j: &str,
            parent_map: &BTreeMap<String, Option<String>>,
            seen: &mut Vec<String>,
            order: &mut Vec<String>,
        ) {
            if seen.iter().any(|s| s == j) {
                return;
            }
            if let Some(Some(p)) = parent_map.get(j) {
                let p = p.clone();
                visit(&p, parent_map, seen, order);
            }
            seen.push(j.to_string());
            order.push(j.to_string());
        }
        for (j, _) in &parent {
            visit(j, &parent_map, &mut seen, &mut order);
        }
        let mut local_off = BTreeMap::new();
        for (j, p) in &parent {
            let off = match p {
                None => rest_pos[j],
                Some(pname) => {
                    let d = [
                        rest_pos[j][0] - rest_pos[pname][0],
                        rest_pos[j][1] - rest_pos[pname][1],
                        rest_pos[j][2] - rest_pos[pname][2],
                    ];
                    qrot(qinv(rest_quat[pname]), d)
                }
            };
            local_off.insert(j.clone(), off);
        }
        Ok(Rig {
            parent,
            rest_pos,
            rest_quat,
            order,
            local_off,
        })
    }

    pub fn from_path(path: &Path) -> Result<Rig> {
        Rig::from_doc(&load_json_file(path)?)
    }

    pub fn parent_of(&self, name: &str) -> Option<Option<&str>> {
        self.parent
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p.as_deref())
    }

    /// World positions + quaternions for all joints at `frames`.
    /// mode "raw": world = parent_world * key; mode "bind":
    /// world = parent_world * rest_local * key.
    pub fn fk(&self, clip: &Clip, frames: &[usize], mode: &str) -> FkResult {
        assert!(mode == "raw" || mode == "bind", "fk mode");
        let mut pos: Vec<(String, Vec<V3>)> = Vec::with_capacity(self.order.len());
        let mut quat: Vec<(String, Vec<Quat>)> = Vec::with_capacity(self.order.len());
        for j in &self.order {
            let p = self.parent_of(j).unwrap_or(None);
            let key: Vec<Quat> = match clip.rot.get(j) {
                Some(track) => frames.iter().map(|f| track[*f]).collect(),
                None => vec![IDENTITY; frames.len()],
            };
            match p {
                None => {
                    let q: Vec<Quat> = if mode == "raw" {
                        key
                    } else {
                        key.iter().map(|k| qmul(self.rest_quat[j], *k)).collect()
                    };
                    let positions: Vec<V3> = if j == ROOT {
                        frames.iter().map(|f| clip.trans[*f]).collect()
                    } else {
                        vec![self.local_off[j]; frames.len()]
                    };
                    quat.push((j.clone(), q));
                    pos.push((j.clone(), positions));
                }
                Some(pname) => {
                    let pq = &quat
                        .iter()
                        .find(|(n, _)| n == pname)
                        .expect("parent evaluated before child")
                        .1;
                    let pp = &pos
                        .iter()
                        .find(|(n, _)| n == pname)
                        .expect("parent evaluated before child")
                        .1;
                    let key: Vec<Quat> = if mode == "bind" {
                        let rest_local = qmul(qinv(self.rest_quat[pname]), self.rest_quat[j]);
                        key.iter().map(|k| qmul(rest_local, *k)).collect()
                    } else {
                        key
                    };
                    let q: Vec<Quat> = key
                        .iter()
                        .zip(pq.iter())
                        .map(|(k, parent_q)| qmul(*parent_q, *k))
                        .collect();
                    let off = self.local_off[j];
                    let positions: Vec<V3> = pp
                        .iter()
                        .zip(pq.iter())
                        .map(|(base, parent_q)| {
                            let r = qrot(*parent_q, off);
                            [base[0] + r[0], base[1] + r[1], base[2] + r[2]]
                        })
                        .collect();
                    quat.push((j.clone(), q));
                    pos.push((j.clone(), positions));
                }
            }
        }
        (pos, quat)
    }
}

pub fn fk_pos<'a>(pos: &'a [(String, Vec<V3>)], name: &str) -> &'a [V3] {
    &pos.iter()
        .find(|(n, _)| n == name)
        .expect("joint present in fk output")
        .1
}

// ---------------------------------------------------------------- features

/// Feature matrix [n][21] + the root path + FK positions.
/// Mirrors mm.features_for.
pub fn features_for(clip: &Clip, rig: &Rig, fk_mode: &str) -> FeaturesResult {
    let n = clip.n;
    let frames: Vec<usize> = (0..n).collect();
    let (pos, _) = rig.fk(clip, &frames, fk_mode);
    let root = clip.trans.clone();
    let feet: Vec<[V3; 2]> = (0..n)
        .map(|i| [fk_pos(&pos, FEET[0])[i], fk_pos(&pos, FEET[1])[i]])
        .collect();
    let rootq = &clip.rot[ROOT];
    let mut feats = Vec::with_capacity(n);
    for i in 0..n {
        let yaw = yaw_of(rootq[i]);
        let (c, s) = ((-yaw).cos(), (-yaw).sin());
        let loc = |v: V3| [c * v[0] - s * v[2], s * v[0] + c * v[2]];
        let mut row: Vec<f64> = Vec::with_capacity(21);
        for h in HORIZONS {
            let j = (i + h).min(n - 1);
            let d = [
                root[j][0] - root[i][0],
                root[j][1] - root[i][1],
                root[j][2] - root[i][2],
            ];
            row.extend_from_slice(&loc(d));
        }
        let hi = (i + 1).min(n - 1) as i64;
        let lo = (i as i64 - 1).max(0);
        let denom = if hi - lo == 0 { 1 } else { hi - lo } as f64;
        let scale = clip.rate / denom;
        let v = [
            (root[hi as usize][0] - root[lo as usize][0]) * scale,
            (root[hi as usize][1] - root[lo as usize][1]) * scale,
            (root[hi as usize][2] - root[lo as usize][2]) * scale,
        ];
        row.extend_from_slice(&loc(v));
        for fi in 0..2 {
            let d = [
                feet[i][fi][0] - root[i][0],
                feet[i][fi][1] - root[i][1],
                feet[i][fi][2] - root[i][2],
            ];
            row.extend_from_slice(&loc(d));
            row.push(feet[i][fi][1]);
            let j = (i + 1).min(n - 1);
            for k in 0..3 {
                row.push((feet[j][fi][k] - feet[i][fi][k]) * clip.rate);
            }
        }
        row.push(root[i][1]);
        feats.push(row);
    }
    (feats, root, pos)
}

// ---------------------------------------------------------------- database

/// The pose-search database. Mirrors mm.DB.
pub struct Db {
    pub entries: Vec<(usize, usize)>,
    /// (admitted, usable) per clip name, in clip order.
    pub admission: Vec<(String, (usize, usize))>,
    pub f: Vec<Vec<f64>>,
    pub mu: Vec<f64>,
    pub sd: Vec<f64>,
    pub z: Vec<Vec<f64>>,
}

impl Db {
    pub fn new(clips: &[Clip], rig: &Rig, fk_mode: &str) -> Db {
        let mut entries: Vec<(usize, usize)> = Vec::new();
        let mut blocks: Vec<Vec<f64>> = Vec::new();
        let mut admission: Vec<(String, (usize, usize))> = Vec::new();
        let max_h = *HORIZONS.iter().max().unwrap_or(&0);
        for (ci, clip) in clips.iter().enumerate() {
            let (feat, root, pos) = features_for(clip, rig, fk_mode);
            let usable = (clip.n as i64 - max_h as i64).max(0) as usize;
            let foot0 = fk_pos(&pos, FEET[0]);
            let foot1 = fk_pos(&pos, FEET[1]);
            let hip_y: Vec<f64> = root.iter().map(|r| r[1]).collect();
            let mut ok = vec![true; clip.n];
            for i in 0..clip.n {
                let w_end = (i + max_h).min(clip.n);
                let mut hip_min = f64::INFINITY;
                let mut hip_max = f64::NEG_INFINITY;
                let mut feet_min = f64::INFINITY;
                for w in i..w_end {
                    hip_min = hip_min.min(hip_y[w]);
                    hip_max = hip_max.max(hip_y[w]);
                    feet_min = feet_min.min(foot0[w][1]).min(foot1[w][1]);
                }
                if w_end == i {
                    hip_min = hip_y[i];
                    hip_max = hip_y[i];
                    feet_min = foot0[i][1].min(foot1[i][1]);
                }
                ok[i] = hip_min >= 0.55 && hip_max <= 1.15 && feet_min >= -0.06;
            }
            let admitted = ok[..usable].iter().filter(|v| **v).count();
            admission.push((clip.name.clone(), (admitted, usable)));
            for i in 0..usable {
                if !ok[i] {
                    continue;
                }
                entries.push((ci, i));
                blocks.push(feat[i].clone());
            }
        }
        let dim = blocks.first().map(|r| r.len()).unwrap_or(21);
        let count = blocks.len().max(1) as f64;
        let mut mu = vec![0.0; dim];
        for row in &blocks {
            for (k, v) in row.iter().enumerate() {
                mu[k] += *v;
            }
        }
        for v in mu.iter_mut() {
            *v /= count;
        }
        let mut sd = vec![0.0; dim];
        for row in &blocks {
            for (k, v) in row.iter().enumerate() {
                sd[k] += (v - mu[k]) * (v - mu[k]);
            }
        }
        for v in sd.iter_mut() {
            *v = (*v / count).sqrt() + 1e-9;
        }
        let z: Vec<Vec<f64>> = blocks
            .iter()
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(k, v)| (v - mu[k]) / sd[k])
                    .collect()
            })
            .collect();
        Db {
            entries,
            admission,
            f: blocks,
            mu,
            sd,
            z,
        }
    }

    /// Nearest entry under the weighted z-space cost. Mirrors
    /// mm.DB.query with the default weights.
    pub fn query(&self, qfeat: &[f64]) -> (usize, f64) {
        let z: Vec<f64> = qfeat
            .iter()
            .enumerate()
            .map(|(k, v)| (v - self.mu[k]) / self.sd[k])
            .collect();
        let mut best = 0usize;
        let mut best_cost = f64::INFINITY;
        for (idx, row) in self.z.iter().enumerate() {
            let mut cost = 0.0;
            for k in 0..TRAJ_DIM {
                let d = row[k] - z[k];
                cost += d * d;
            }
            for k in TRAJ_DIM..row.len() {
                let d = row[k] - z[k];
                cost += d * d;
            }
            if cost < best_cost {
                best_cost = cost;
                best = idx;
            }
        }
        (best, best_cost)
    }
}

// ---------------------------------------------------------------- census

/// FD-K kinematic census of one clip. Mirrors mm.kinematic_census,
/// including its contact-slide construction (the diff runs over
/// the foot axis, so "speed" is the inter-foot xz distance rate).
pub fn kinematic_census(clip: &Clip, rig: &Rig, fk_mode: &str) -> JVal {
    let n = clip.n;
    let frames: Vec<usize> = (0..n).collect();
    let (pos, _) = rig.fk(clip, &frames, fk_mode);
    let names: Vec<String> = pos
        .iter()
        .map(|(name, _)| name.clone())
        .filter(|name| clip.rot.contains_key(name))
        .collect();
    // step[j][i]: norm of P[j][i+1] - P[j][i] in mm
    let mut step_max = 0.0f64;
    let mut step_argmax_joint = 0usize;
    for (j, name) in names.iter().enumerate() {
        let p = fk_pos(&pos, name);
        for i in 0..n.saturating_sub(1) {
            let d = [
                p[i + 1][0] - p[i][0],
                p[i + 1][1] - p[i][1],
                p[i + 1][2] - p[i][2],
            ];
            let v = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() * 1000.0;
            if v > step_max {
                step_max = v;
                step_argmax_joint = j;
            }
        }
    }
    let foot0 = fk_pos(&pos, FEET[0]);
    let foot1 = fk_pos(&pos, FEET[1]);
    let feet_y: Vec<f64> = (0..n)
        .map(|i| foot0[i][1])
        .chain((0..n).map(|i| foot1[i][1]))
        .collect();
    let ground = percentile(&feet_y, 2.0);
    let lift: [Vec<f64>; 2] = [
        foot0.iter().map(|p| p[1] - ground).collect(),
        foot1.iter().map(|p| p[1] - ground).collect(),
    ];
    // Python: `for s in range(2): L = lift[:, s]` — lift is
    // [foot][frame], so L is the 2-vector of both feet at frame s,
    // and L[1:-1] is empty: the peak count is 0 for every clip.
    // Reproduced literally (the instrument's axis quirk is part of
    // the ground truth of record).
    let mut peaks = 0i64;
    for s in 0..2 {
        let l = [lift[0][s], lift[1][s]];
        for i in 1..l.len().saturating_sub(1) {
            if l[i] > l[i - 1] && l[i] >= l[i + 1] && l[i] > 0.03 {
                peaks += 1;
            }
        }
    }
    // contact slide, Python axis semantics: spd[i] is the xz
    // distance between the two feet at frame i, times rate; the
    // contact mask is the LEFT foot's lift over all frames.
    let mut slide: Vec<f64> = Vec::new();
    for i in 0..n {
        if lift[0][i] < 0.02 {
            let dx = foot1[i][0] - foot0[i][0];
            let dz = foot1[i][2] - foot0[i][2];
            slide.push((dx * dx + dz * dz).sqrt() * clip.rate * 1000.0);
        }
    }
    if slide.is_empty() {
        slide.push(0.0);
    }
    let lift_all: Vec<f64> = lift[0].iter().chain(lift[1].iter()).copied().collect();
    let mut travel = 0.0;
    for i in 0..n.saturating_sub(1) {
        let dx = clip.trans[i + 1][0] - clip.trans[i][0];
        let dz = clip.trans[i + 1][2] - clip.trans[i][2];
        travel += (dx * dx + dz * dz).sqrt();
    }
    let hip_mean = clip.trans.iter().map(|t| t[1]).sum::<f64>() / n as f64;
    JVal::obj(vec![
        ("frames", JVal::Int(n as i64)),
        ("rate", JVal::Float(clip.rate)),
        ("joints_fk", JVal::Int(names.len() as i64)),
        ("max_joint_step_mm", JVal::Float(py_round(step_max, 1))),
        (
            "max_joint_step_joint",
            JVal::Str(names[step_argmax_joint].clone()),
        ),
        ("step_peaks_feet", JVal::Int(peaks)),
        (
            "ankle_lift_p95_norm",
            JVal::Float(py_round(percentile(&lift_all, 95.0), 3)),
        ),
        (
            "contact_slide_p90_mm_s",
            JVal::Float(py_round(percentile(&slide, 90.0), 1)),
        ),
        ("root_travel_xz_m", JVal::Float(py_round(travel, 3))),
        ("hip_height_mean_m", JVal::Float(py_round(hip_mean, 3))),
    ])
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|e| MmError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    let mut h = Sha256::new();
    h.update(&bytes);
    Ok(format!("{:x}", h.finalize()))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}
