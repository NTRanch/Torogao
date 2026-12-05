//! gaze_emit — the solver bridge for the Blender probes
//! and the verdict-pack bake. Reads one JSON job on stdin,
//! writes one JSON result on stdout. Three modes:
//!
//! * `grid`: solve one pose per eye for each named target
//!   point (the 9-target accuracy grid). Geometry is taken
//!   as given — the caller supplies the in-place or the
//!   re-seated pivot, which is what makes the two arms
//!   comparable: same solver, different pivot.
//! * `script`: solve a whole performance (fixations +
//!   blink block) into dense 60 Hz keys for the bake.
//! * `face_script` (Stage 4): compile a whole face script
//!   (gaze + blink + AU-resolved expression beats + tongue
//!   beats + material intent, against a named panel census)
//!   into a validated torogao-motion-clip/1 document plus
//!   the CONTRACT.md section 8 channel census.
//!
//! Quaternions on the wire are `[x, y, z, w]`, positions
//! head-local metres, exactly the solver's own frame.

use serde_json::{Value, json};
use torogao_motion_clip::facescript::{ExpressionBeat, FaceScriptInput, compile_face_script};
use torogao_motion_clip::facesolve::{
    BlinkSolveInput, EyeGeometry, Fixation, GazeSolveInput, TongueBeat, generate_blink_track,
    solve_eye_pose, solve_gaze_track,
};
use torogao_motion_clip::facetrack::{BlinkBlock, SaccadeProfile};

fn vec3(value: &Value) -> [f64; 3] {
    let a = value.as_array().expect("vec3 array");
    [
        a[0].as_f64().expect("x"),
        a[1].as_f64().expect("y"),
        a[2].as_f64().expect("z"),
    ]
}

fn quat(value: &Value) -> [f64; 4] {
    let a = value.as_array().expect("quat array");
    [
        a[0].as_f64().expect("x"),
        a[1].as_f64().expect("y"),
        a[2].as_f64().expect("z"),
        a[3].as_f64().expect("w"),
    ]
}

fn eye(value: &Value) -> EyeGeometry {
    EyeGeometry {
        pivot: vec3(&value["pivot"]),
        centre: vec3(&value["centre"]),
        forward: vec3(&value["forward"]),
        rest_quat: quat(&value["rest_quat"]),
    }
}

fn frame_range(value: &Value) -> [u32; 2] {
    [
        value[0].as_u64().expect("range start") as u32,
        value[1].as_u64().expect("range end") as u32,
    ]
}

fn gaze_input(job: &Value, eyes: [EyeGeometry; 2]) -> GazeSolveInput {
    let fixations: Vec<Fixation> = job["fixations"]
        .as_array()
        .expect("fixations")
        .iter()
        .map(|f| Fixation {
            frame: f["frame"].as_u64().expect("frame") as u32,
            target: vec3(&f["target"]),
        })
        .collect();
    let profile: SaccadeProfile =
        serde_json::from_value(job["saccade"].clone()).expect("saccade profile");
    let lock_windows: Vec<[u32; 2]> = job["lock_windows"]
        .as_array()
        .expect("lock windows")
        .iter()
        .map(frame_range)
        .collect();
    GazeSolveInput {
        frames: job["frames"].as_u64().expect("frames") as u32,
        fixations,
        profile,
        convergence: job["convergence"].as_f64().expect("convergence") as f32,
        lead_s: job["lead_s"].as_f64().map(|v| v as f32),
        lock_windows,
        seed: job["seed"].as_u64().expect("seed"),
        head_centre: vec3(&job["head_centre"]),
        eyes,
    }
}

fn main() {
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).expect("stdin reads");
    let job: Value = serde_json::from_str(&text).expect("job parses");
    let mode = job["mode"].as_str().expect("mode");
    let eyes = [eye(&job["eyes"]["L"]), eye(&job["eyes"]["R"])];
    let out = match mode {
        "grid" => {
            let mut results = Vec::new();
            for target in job["targets"].as_array().expect("targets") {
                let point = vec3(&target["point"]);
                let left = solve_eye_pose(&eyes[0], point, 0.0).expect("left solves");
                let right = solve_eye_pose(&eyes[1], point, 0.0).expect("right solves");
                results.push(json!({
                    "name": target["name"],
                    "point": point,
                    "L": left,
                    "R": right,
                }));
            }
            json!({ "results": results })
        }
        "script" => {
            let frames = job["frames"].as_u64().expect("frames") as u32;
            let seed = job["seed"].as_u64().expect("seed");
            let gaze = solve_gaze_track(&gaze_input(&job, eyes)).expect("gaze solves");
            let blink_block: BlinkBlock =
                serde_json::from_value(job["blink"].clone()).expect("blink block");
            let blink = generate_blink_track(&BlinkSolveInput {
                block: blink_block,
                frames,
                seed,
                saccades: gaze.saccades.clone(),
            })
            .expect("blink generates");
            let quat_keys = |keys: &[torogao_motion_clip::QuatKey]| -> Vec<Value> {
                keys.iter()
                    .map(|k| json!([k.frame, k.value[0], k.value[1], k.value[2], k.value[3]]))
                    .collect()
            };
            json!({
                "left_eye": quat_keys(&gaze.left),
                "right_eye": quat_keys(&gaze.right),
                "blink_close": blink
                    .iter()
                    .map(|k| json!([k.frame, k.value]))
                    .collect::<Vec<_>>(),
                "saccades": gaze
                    .saccades
                    .iter()
                    .map(|s| json!([s.frame, s.amplitude_deg]))
                    .collect::<Vec<_>>(),
            })
        }
        "face_script" => {
            let gaze = if job["fixations"].is_null() {
                None
            } else {
                Some(gaze_input(&job, eyes))
            };
            let blink: Option<BlinkBlock> = if job["blink"].is_null() {
                None
            } else {
                Some(serde_json::from_value(job["blink"].clone()).expect("blink block"))
            };
            let expressions: Vec<ExpressionBeat> = job["expressions"]
                .as_array()
                .expect("expressions")
                .iter()
                .map(|beat| ExpressionBeat {
                    frames: frame_range(&beat["frames"]),
                    weights: beat["weights"]
                        .as_object()
                        .expect("weights object")
                        .iter()
                        .map(|(channel, weight)| {
                            (channel.clone(), weight.as_f64().expect("weight"))
                        })
                        .collect(),
                })
                .collect();
            let tongue: Vec<TongueBeat> = job["tongue"]
                .as_array()
                .expect("tongue")
                .iter()
                .map(|beat| TongueBeat {
                    frames: frame_range(&beat["frames"]),
                    protrusion: beat["protrusion"].as_f64().expect("protrusion"),
                    curl: beat["curl"].as_f64().expect("curl"),
                    lateral: beat["lateral"].as_f64().expect("lateral"),
                })
                .collect();
            let material: Vec<(String, f64)> = match job["material"].as_object() {
                Some(map) => map
                    .iter()
                    .map(|(channel, value)| {
                        (channel.clone(), value.as_f64().expect("material value"))
                    })
                    .collect(),
                None => Vec::new(),
            };
            let panel: Vec<String> = job["panel"]
                .as_array()
                .expect("panel")
                .iter()
                .map(|c| c.as_str().expect("panel channel").to_string())
                .collect();
            // Stage 5: the job may declare the target base's
            // material receivers as a {channel: property}
            // object; absent means the base receives none and
            // material channels census as named drops.
            let material_receivers = match job["material_receivers"].as_object() {
                Some(map) => torogao_motion_clip::MaterialReceiverSet::build(map.iter().map(
                    |(channel, property)| {
                        (
                            channel.clone(),
                            property.as_str().expect("receiver property").to_string(),
                        )
                    },
                ))
                .expect("material receivers build"),
                None => torogao_motion_clip::MaterialReceiverSet::default(),
            };
            let compiled = compile_face_script(&FaceScriptInput {
                clip_id: job["clip_id"].as_str().expect("clip id").to_string(),
                skeleton_def: job["skeleton"]["def"]
                    .as_str()
                    .expect("skeleton def")
                    .to_string(),
                skeleton_sha256: job["skeleton"]["sha256"]
                    .as_str()
                    .expect("skeleton sha")
                    .to_string(),
                frames: job["frames"].as_u64().expect("frames") as u32,
                seed: job["seed"].as_u64().expect("seed"),
                gaze,
                blink,
                expressions,
                tongue,
                material,
                material_receivers,
                panel,
            })
            .expect("face script compiles");
            json!({
                "clip": compiled.clip_json,
                "material_clip2": compiled.material_clip2_json,
                "census": compiled.census.iter().map(|entry| json!({
                    "channel": entry.channel,
                    "emitted": entry.emitted,
                    "reason": entry.reason,
                })).collect::<Vec<_>>(),
                "bones_emitted": compiled.bones_emitted,
            })
        }
        other => panic!("unknown mode {other}"),
    };
    println!("{}", serde_json::to_string(&out).expect("serializes"));
}
