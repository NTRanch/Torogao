//! Port of `tools/cliplib/author_clips.py` (T13): author Solenne
//! motion-clip/2 source documents (code-authored, D-1397).
//!
//! Rotation values are pose-delta quaternions composing onto the
//! node rest rotation (rest * delta), per the binder of record.
//! Hips translation is absolute glTF-local. Euler convention: XYZ
//! intrinsic, q = qx * qy * qz. Output bytes match the Python
//! original's `json.dump(..., indent=2)` + trailing newline.

use serde_json::{Map, Value, json};
use torogao_cliplib::pyjson::dumps_pretty;

const RIG_SHA: &str = "e4f2b4c5873de957a9fdb74ed272825761ff91a4e924664dd1a87a0323d0df60";
const HIPS_Y: f64 = 0.9410714507102966;

fn qmul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn euler_quat(xd: f64, yd: f64, zd: f64) -> [f64; 4] {
    let (x, y, z) = (xd.to_radians(), yd.to_radians(), zd.to_radians());
    let qx = [(x / 2.0).sin(), 0.0, 0.0, (x / 2.0).cos()];
    let qy = [0.0, (y / 2.0).sin(), 0.0, (y / 2.0).cos()];
    let qz = [0.0, 0.0, (z / 2.0).sin(), (z / 2.0).cos()];
    qmul(qmul(qx, qy), qz)
}

fn channel(name: &str, property: &str, keys: Vec<(i64, Value)>) -> Value {
    let n = keys.len();
    let ks: Vec<Value> = keys
        .into_iter()
        .enumerate()
        .map(|(i, (f, v))| {
            json!({"frame": f, "value": v,
                   "interp": if i == n - 1 { "step" } else { "linear" }})
        })
        .collect();
    json!({"target": {"kind": "joint", "name": name, "property": property}, "keys": ks})
}

fn rot_channel(name: &str, keys: &[(i64, (f64, f64, f64))]) -> Value {
    channel(
        name,
        "rotation",
        keys.iter()
            .map(|(f, e)| (*f, json!(euler_quat(e.0, e.1, e.2))))
            .collect(),
    )
}

fn trans_channel(name: &str, keys: &[(i64, Value)]) -> Value {
    channel(
        name,
        "translation",
        keys.iter().map(|(f, v)| (*f, v.clone())).collect(),
    )
}

fn clip(name: &str, end: i64, loop_: Value, channels: Vec<Value>) -> Value {
    json!({"format": "torogao-motion-clip/2", "name": name, "rig": RIG_SHA,
           "rate": {"num": 60, "den": 1}, "range": {"start": 0, "end": end},
           "loop": loop_, "channels": channels,
           "op_log": [{"seq": 0, "actor": "agent", "session": "t13-cliplib-20261207", "op": "author"}]})
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .expect("usage: author-clips <out-dir>");
    let hy = HIPS_Y;
    let idle = clip(
        "solenne_idle",
        120,
        json!({"start": 0, "end": 120}),
        vec![
            // The Python original's literals are [0, HIPS_Y, 0] —
            // int zeros, float Y; json.dump writes them as `0`
            // and the float repr respectively, so the port keeps
            // the same int/float split.
            trans_channel(
                "mixamorig:Hips",
                &[
                    (0, json!([0, hy, 0])),
                    (30, json!([0, hy + 0.004, 0])),
                    (60, json!([0, hy, 0])),
                    (90, json!([0, hy + 0.004, 0])),
                    (120, json!([0, hy, 0])),
                ],
            ),
            rot_channel(
                "mixamorig:Spine",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (30, (1.5, 0.0, 0.0)),
                    (60, (0.0, 0.0, 0.0)),
                    (90, (1.5, 0.0, 0.0)),
                    (120, (0.0, 0.0, 0.0)),
                ],
            ),
            rot_channel(
                "mixamorig:Head",
                &[
                    (0, (2.0, 0.0, 4.0)),
                    (30, (2.5, 0.0, 5.0)),
                    (60, (2.0, 0.0, 4.0)),
                    (90, (1.5, 0.0, 3.0)),
                    (120, (2.0, 0.0, 4.0)),
                ],
            ),
            rot_channel(
                "mixamorig:LeftArm",
                &[
                    (0, (0.0, 0.0, 4.0)),
                    (30, (0.0, 0.0, 5.0)),
                    (60, (0.0, 0.0, 4.0)),
                    (90, (0.0, 0.0, 3.0)),
                    (120, (0.0, 0.0, 4.0)),
                ],
            ),
            rot_channel(
                "mixamorig:RightArm",
                &[
                    (0, (0.0, 0.0, -4.0)),
                    (30, (0.0, 0.0, -5.0)),
                    (60, (0.0, 0.0, -4.0)),
                    (90, (0.0, 0.0, -3.0)),
                    (120, (0.0, 0.0, -4.0)),
                ],
            ),
            rot_channel(
                "mixamorig:LeftForeArm",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (30, (2.0, 0.0, 0.0)),
                    (60, (0.0, 0.0, 0.0)),
                    (90, (2.0, 0.0, 0.0)),
                    (120, (0.0, 0.0, 0.0)),
                ],
            ),
            rot_channel(
                "mixamorig:RightForeArm",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (30, (2.0, 0.0, 0.0)),
                    (60, (0.0, 0.0, 0.0)),
                    (90, (2.0, 0.0, 0.0)),
                    (120, (0.0, 0.0, 0.0)),
                ],
            ),
        ],
    );
    let wave = clip(
        "solenne_wave",
        90,
        Value::Null,
        vec![
            rot_channel(
                "mixamorig:RightArm",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (15, (0.0, 0.0, -120.0)),
                    (25, (0.0, 0.0, -155.0)),
                    (65, (0.0, 0.0, -155.0)),
                    (80, (0.0, 0.0, -60.0)),
                    (90, (0.0, 0.0, 0.0)),
                ],
            ),
            rot_channel(
                "mixamorig:RightForeArm",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (15, (0.0, 0.0, -15.0)),
                    (25, (0.0, 0.0, -25.0)),
                    (65, (0.0, 0.0, -25.0)),
                    (90, (0.0, 0.0, 0.0)),
                ],
            ),
            rot_channel(
                "mixamorig:RightHand",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (25, (0.0, 0.0, -15.0)),
                    (35, (0.0, 0.0, -35.0)),
                    (45, (0.0, 0.0, 5.0)),
                    (55, (0.0, 0.0, -35.0)),
                    (65, (0.0, 0.0, -15.0)),
                    (90, (0.0, 0.0, 0.0)),
                ],
            ),
            rot_channel(
                "mixamorig:Head",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (25, (-3.0, 0.0, -3.0)),
                    (65, (-3.0, 0.0, -3.0)),
                    (90, (0.0, 0.0, 0.0)),
                ],
            ),
            rot_channel(
                "mixamorig:Spine1",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (25, (0.0, 0.0, -2.0)),
                    (65, (0.0, 0.0, -2.0)),
                    (90, (0.0, 0.0, 0.0)),
                ],
            ),
            rot_channel(
                "mixamorig:LeftArm",
                &[
                    (0, (0.0, 0.0, 0.0)),
                    (25, (0.0, 0.0, 10.0)),
                    (65, (0.0, 0.0, 10.0)),
                    (90, (0.0, 0.0, 0.0)),
                ],
            ),
        ],
    );
    let mut manifest = Map::new();
    manifest.insert("format".into(), json!("torogao-segment-manifest/1"));
    manifest.insert("name".into(), json!("solenne-library-chain"));
    manifest.insert("clip".into(), json!("solenne_idle"));
    manifest.insert("entry".into(), json!("Idle"));
    manifest.insert(
        "segments".into(),
        json!([
            {"name": "Idle", "clip": "solenne_idle", "loop_mode": "loop"},
            {"name": "Wave", "clip": "solenne_wave", "loop_mode": "once", "jump_to": "Idle"},
        ]),
    );
    let manifest = Value::Object(manifest);

    std::fs::create_dir_all(&out_dir).unwrap();
    for (doc, fn_) in [
        (idle, "solenne_idle.clip.json"),
        (wave, "solenne_wave.clip.json"),
        (manifest, "solenne_library.manifest.json"),
    ] {
        let path = std::path::Path::new(&out_dir).join(fn_);
        std::fs::write(&path, format!("{}\n", dumps_pretty(&doc, 2))).unwrap();
        println!("authored {fn_}");
    }
}
