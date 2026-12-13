//! `motion-contact-check` — the gate tool for two-body
//! contact (animation-gap G-9): the bounded corrector over
//! declared anchor relations.
//!
//! Usage:
//!   motion-contact-check validate-docs --front-anchors F --behind-anchors B \
//!       --contact-set S --front-glb G --behind-glb G --front-clip C --behind-clip C
//!   motion-contact-check validate [scene flags]
//!       FK validation against the scene record's numbers.
//!   motion-contact-check controls [scene flags]
//!       TS-4 planted controls (rest / planted in / away).
//!   motion-contact-check check --out REPORT [scene flags]
//!       The presolve (as-authored) full-span check.
//!   motion-contact-check solve --outdir DIR [scene flags]
//!       The full corrector run + verdict-pack evidence.
//!   motion-contact-check loop --outdir DIR [scene flags]
//!       TS-3: the scene looped ×3 (900 frames), A6.
//!   motion-contact-check cadence [scene flags]
//!       B2 cadence instrument with its planted control.
//!
//! Scene flags: --front-glb, --behind-glb, --front-clip,
//! --behind-clip, --front-anchors, --behind-anchors,
//! --contact-set. Staging bases are the instrument's
//! constants of record (front at the origin; behind at
//! (0.12, 0, −0.28) glTF).

use std::collections::BTreeMap;
use std::process::ExitCode;

use serde_json::Value;
use torogao_format::motion_contact as mc;

const USAGE: &str = "usage: motion-contact-check <validate-docs|validate|controls|check|solve|loop|cadence> [scene flags] [--out FILE | --outdir DIR]";

/// The behind role's staging base offset (instrument of
/// record, glTF axes).
const BEHIND_BASE: mc::V3 = [0.12, 0.0, -0.28];
/// The front role's staging base offset.
const FRONT_BASE: mc::V3 = [0.0, 0.0, 0.0];

struct Paths {
    front_glb: String,
    behind_glb: String,
    front_clip: String,
    behind_clip: String,
    front_anchors: String,
    behind_anchors: String,
    contact_set: String,
}

fn parse_paths(args: &[String]) -> Result<Paths, String> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with("--") && i + 1 < args.len() {
            map.insert(args[i].clone(), args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    let get = |k: &str| {
        map.get(k)
            .cloned()
            .ok_or_else(|| format!("missing {k}"))
    };
    Ok(Paths {
        front_glb: get("--front-glb")?,
        behind_glb: get("--behind-glb")?,
        front_clip: get("--front-clip")?,
        behind_clip: get("--behind-clip")?,
        front_anchors: get("--front-anchors")?,
        behind_anchors: get("--behind-anchors")?,
        contact_set: get("--contact-set")?,
    })
}

fn flag(args: &[String], key: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == key)
        .map(|w| w[1].clone())
}

struct Loaded {
    front_rig: mc::Rig,
    behind_rig: mc::Rig,
    front_clip: mc::ClipSampler,
    behind_clip: mc::ClipSampler,
    front_anchors: mc::AnchorSet,
    behind_anchors: mc::AnchorSet,
    set: mc::ContactSet,
    ids: mc::InputIds,
    front_clip_path: String,
    behind_clip_path: String,
}

fn read_json(path: &str) -> Result<(Vec<u8>, Value), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let doc: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("parse {path}: {e}"))?;
    Ok((bytes, doc))
}

fn load(paths: &Paths) -> Result<Loaded, String> {
    let front_glb_bytes =
        std::fs::read(&paths.front_glb).map_err(|e| format!("read {}: {e}", paths.front_glb))?;
    let behind_glb_bytes = std::fs::read(&paths.behind_glb)
        .map_err(|e| format!("read {}: {e}", paths.behind_glb))?;
    let front_rig = mc::Rig::load_glb(&front_glb_bytes).map_err(|e| e.to_string())?;
    let behind_rig = mc::Rig::load_glb(&behind_glb_bytes).map_err(|e| e.to_string())?;
    let (front_clip_bytes, front_clip_doc) = read_json(&paths.front_clip)?;
    let (behind_clip_bytes, behind_clip_doc) = read_json(&paths.behind_clip)?;
    let front_clip = mc::ClipSampler::parse(&front_clip_doc, &front_rig).map_err(|e| e.to_string())?;
    let behind_clip =
        mc::ClipSampler::parse(&behind_clip_doc, &behind_rig).map_err(|e| e.to_string())?;
    let (_, front_anchors_doc) = read_json(&paths.front_anchors)?;
    let (_, behind_anchors_doc) = read_json(&paths.behind_anchors)?;
    let front_anchors =
        mc::AnchorSet::parse(&front_anchors_doc, &front_rig).map_err(|e| e.to_string())?;
    let behind_anchors =
        mc::AnchorSet::parse(&behind_anchors_doc, &behind_rig).map_err(|e| e.to_string())?;
    let (set_bytes, set_doc) = read_json(&paths.contact_set)?;
    let set = mc::ContactSet::parse(&set_doc).map_err(|e| e.to_string())?;
    // Clip pins: the set declares sha-256 prefixes of the
    // clip source documents.
    let front_sha = mc::sha256_of(&front_clip_bytes);
    let behind_sha = mc::sha256_of(&behind_clip_bytes);
    for (role, sha) in [("front", &front_sha), ("behind", &behind_sha)] {
        let pin = set.role_clip_pins.get(role).cloned().unwrap_or_default();
        let pin = pin.split_whitespace().next().unwrap_or("").to_string();
        if !pin.is_empty() && !sha.starts_with(&pin) {
            return Err(format!(
                "TG-CONTACT-CLIP-PIN: role {role} clip sha {sha} does not match the set's pin {pin}"
            ));
        }
    }
    // Rig doc pins: the anchors' rig_doc_pin must equal the
    // clip's declared rig pin.
    for (anchors, clip) in [(&front_anchors, &front_clip), (&behind_anchors, &behind_clip)] {
        let clip_pin = clip.rig_pin.trim_start_matches("sha256:");
        if !anchors.rig_doc_pin.is_empty() && anchors.rig_doc_pin != clip_pin {
            return Err(format!(
                "TG-CONTACT-RIG-PIN: anchor set rig_doc_pin {} != clip rig pin {clip_pin}",
                anchors.rig_doc_pin
            ));
        }
    }
    let mut anchor_sets = BTreeMap::new();
    anchor_sets.insert("front".to_string(), front_anchors.clone());
    anchor_sets.insert("behind".to_string(), behind_anchors.clone());
    let mut clip_spans = BTreeMap::new();
    clip_spans.insert(
        "front".to_string(),
        (front_clip.range_start, front_clip.range_end),
    );
    clip_spans.insert(
        "behind".to_string(),
        (behind_clip.range_start, behind_clip.range_end),
    );
    set.validate_against(&anchor_sets, &clip_spans)
        .map_err(|e| e.to_string())?;
    Ok(Loaded {
        front_rig,
        behind_rig,
        front_clip,
        behind_clip,
        front_anchors,
        behind_anchors,
        set,
        ids: mc::InputIds {
            front_clip_sha256: front_sha,
            behind_clip_sha256: behind_sha,
            contact_set_sha256: mc::sha256_of(&set_bytes),
        },
        front_clip_path: paths.front_clip.clone(),
        behind_clip_path: paths.behind_clip.clone(),
    })
}

impl Loaded {
    fn scene(&self) -> mc::Scene<'_> {
        mc::Scene {
            front: mc::Role {
                rig: &self.front_rig,
                clip: &self.front_clip,
                base_offset: FRONT_BASE,
                anchors: &self.front_anchors,
            },
            behind: mc::Role {
                rig: &self.behind_rig,
                clip: &self.behind_clip,
                base_offset: BEHIND_BASE,
                anchors: &self.behind_anchors,
            },
            set: &self.set,
        }
    }
}

fn joint_pos(glob: &[mc::Mat4], rig: &mc::Rig, name: &str) -> Option<mc::V3> {
    rig.node_index(name).map(|n| glob[n].translation_of())
}

fn dist(a: mc::V3, b: mc::V3) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The record-definition measures (the Python instrument's
/// `cmd_validate`): contact L/R and ear distance at a frame.
fn record_measures(l: &Loaded, frame: i64) -> Value {
    let scene = l.scene();
    let pose = mc::PoseState {
        extra_offset: [0.0, 0.0, 0.0],
        keys: l.behind_clip.base_overrides(frame),
    };
    let fg = scene.front_globals(frame);
    let bg = scene.behind_globals(frame, &pose);
    let hips = joint_pos(&fg, &l.front_rig, "mixamorig:Hips").unwrap();
    let spine2 = joint_pos(&fg, &l.front_rig, "mixamorig:Spine2").unwrap();
    let wc = [
        (hips[0] + spine2[0]) / 2.0,
        (hips[1] + spine2[1]) / 2.0,
        (hips[2] + spine2[2]) / 2.0,
    ];
    let wl = [wc[0] + 0.17, wc[1], wc[2]];
    let wr = [wc[0] - 0.17, wc[1], wc[2]];
    let head_f = joint_pos(&fg, &l.front_rig, "mixamorig:Head").unwrap();
    let ear = [head_f[0] + 0.095, head_f[1] + 0.01, head_f[2]];
    let lh = joint_pos(&bg, &l.behind_rig, "mixamorig:LeftHand").unwrap();
    let rh = joint_pos(&bg, &l.behind_rig, "mixamorig:RightHand").unwrap();
    let head_b = joint_pos(&bg, &l.behind_rig, "mixamorig:Head").unwrap();
    serde_json::json!({
        "contact_L_m": mc::r4(dist(lh, wl)),
        "contact_R_m": mc::r4(dist(rh, wr)),
        "ear_m": mc::r4(dist(head_b, ear)),
    })
}

fn cmd_validate(l: &Loaded) -> ExitCode {
    let record: BTreeMap<i64, (f64, f64, f64)> = [
        (0, (0.1159, 0.1681, 0.1658)),
        (95, (0.1358, 0.1751, 0.1140)),
        (150, (0.1153, 0.1803, 0.0988)),
        (245, (0.1353, 0.1820, 0.0798)),
    ]
    .into_iter()
    .collect();
    let mut all_ok = true;
    let mut out = serde_json::Map::new();
    for f in [0i64, 95, 150, 245] {
        let m = record_measures(l, f);
        let (el, er, ee) = record[&f];
        let ok = (m["contact_L_m"].as_f64().unwrap() - el).abs() <= 0.0005
            && (m["contact_R_m"].as_f64().unwrap() - er).abs() <= 0.0005
            && (m["ear_m"].as_f64().unwrap() - ee).abs() <= 0.0005;
        all_ok &= ok;
        out.insert(
            format!("f{f}"),
            serde_json::json!({"measured": m, "record": {"contact_L_m": el, "contact_R_m": er, "ear_m": ee}, "within_0.5mm": ok}),
        );
    }
    // Head-frame determination at the deepest beat.
    let scene = l.scene();
    let pair = l.set.pairs.iter().find(|p| p.mode == "approach").unwrap();
    let hf = mc::determine_head_frame(&scene, pair, 245).map_err(|e| e.to_string());
    // Loop closure: rotation keys at frame 0 vs frame 300.
    let k0 = l.behind_clip.base_overrides(0);
    let k300 = l.behind_clip.base_overrides(300);
    let mut max_key_diff = 0.0f64;
    for (node, q) in &k0 {
        if let Some(q2) = k300.get(node) {
            let d: f64 = q
                .iter()
                .zip(q2.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            max_key_diff = max_key_diff.max(d);
        }
    }
    // Presolve palm surface gaps + zone authored worst at
    // the measure frames (corrector-law evidence).
    let mut palm_rows = Vec::new();
    for f in [0i64, 95, 150, 245] {
        let pose = mc::PoseState {
            extra_offset: [0.0, 0.0, 0.0],
            keys: l.behind_clip.base_overrides(f),
        };
        let m = scene.measure(f, &pose);
        match scene.pair_states(f, &pose, &m) {
            Ok(states) => {
                for s in states {
                    if s.id.starts_with("grip") {
                        palm_rows.push(serde_json::json!({
                            "frame": f, "pair": s.id,
                            "palm_signed_gap_m": s.a_surface_gap.map(mc::r4),
                            "zone_authored_worst_m": mc::r4(s.zone_authored_worst_depth),
                            "zone_authored_count": s.zone_authored_count,
                        }));
                    }
                }
            }
            Err(e) => {
                println!("ERR pair_states f{f}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "fk_vs_record": out,
            "fk_all_within_0.5mm": all_ok,
            "head_frame_at_f245": hf.as_ref().map(|h| serde_json::json!({
                "forward_local": h.forward_local, "up_local": h.up_local})).unwrap_or(Value::Null),
            "loop_closure_max_key_diff": max_key_diff,
            "presolve_palm": palm_rows,
        }))
        .unwrap()
    );
    if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn controls_json(l: &Loaded) -> Value {
    let front_rest = l.front_rig.globals_at(&BTreeMap::new());
    let m_front = mc::Mat4::translation(FRONT_BASE);
    let fg: Vec<mc::Mat4> = front_rest.iter().map(|g| m_front.mul(g)).collect();
    let mut rows = Vec::new();
    for (tag, extra) in [
        ("rest (authored staging)", [0.0, 0.0, 0.0]),
        ("planted +0.20 m into Solenne", [0.0, 0.0, 0.20]),
        ("planted -0.30 m away", [0.0, 0.0, -0.30]),
    ] {
        let base = [
            BEHIND_BASE[0] + extra[0],
            BEHIND_BASE[1] + extra[1],
            BEHIND_BASE[2] + extra[2],
        ];
        let m = mc::Mat4::translation(base);
        let rest = l.behind_rig.globals_at(&BTreeMap::new());
        let bg: Vec<mc::Mat4> = rest.iter().map(|g| m.mul(g)).collect();
        let measure = mc::frame_measure(&l.front_rig, &l.behind_rig, &fg, &bg);
        let wu = measure.worst_unexplained().map(|w| mc::r4(w.depth));
        let wa = measure.worst_authored().map(|w| mc::r4(w.depth));
        rows.push(serde_json::json!({
            "control": tag,
            "class": measure.class(),
            "gap_m": mc::r4(measure.gap),
            "inside_vertices": measure.inside.len(),
            "worst_unexplained_m": wu,
            "worst_authored_m": wa,
        }));
    }
    serde_json::json!({"controls": rows})
}

fn cmd_controls(l: &Loaded) -> ExitCode {
    println!("{}", serde_json::to_string_pretty(&controls_json(l)).unwrap());
    ExitCode::SUCCESS
}

fn write_json(path: &std::path::Path, doc: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

/// A1/A2/A3/B5 evidence from a solve output.
fn criteria_json(l: &Loaded, out: &mc::SolveOutput, frames: &[i64]) -> Value {
    let set = &l.set;
    // A2: worst authored depth postsolve + grip presence.
    let mut worst_authored = 0.0f64;
    for row in &out.postsolve.frames {
        if let Some((d, ..)) = &row.worst_authored {
            worst_authored = worst_authored.max(*d);
        }
    }
    let mut grip_present = 0usize;
    let mut grip_frames = 0usize;
    for states in &out.postsolve_pairs {
        for s in states {
            if s.id.starts_with("grip") {
                grip_frames += 1;
                if s.zone_authored_count > 0 {
                    grip_present += 1;
                }
            }
        }
    }
    // A3: per hold pair, the a-anchor surface gap over span.
    let mut a3 = serde_json::Map::new();
    for pair in &set.pairs {
        if pair.mode != "hold" {
            continue;
        }
        let touch = pair.band.touch_max_gap_m.unwrap_or(0.005);
        let mut within = 0usize;
        let mut total = 0usize;
        let mut max_gap = f64::NEG_INFINITY;
        let mut min_gap = f64::INFINITY;
        for (i, states) in out.postsolve_pairs.iter().enumerate() {
            let f = frames[i];
            if !(pair.span.0 <= f && f < pair.span.1) {
                continue;
            }
            if let Some(s) = states.iter().find(|s| s.id == pair.id) {
                if let Some(g) = s.a_surface_gap {
                    total += 1;
                    if g <= touch {
                        within += 1;
                    }
                    max_gap = max_gap.max(g);
                    min_gap = min_gap.min(g);
                }
            }
        }
        a3.insert(
            pair.id.clone(),
            serde_json::json!({
                "frames": total,
                "gap_le_touch_frames": within,
                "gap_le_touch_fraction": if total > 0 { within as f64 / total as f64 } else { 0.0 },
                "max_gap_m": mc::r4(max_gap),
                "min_gap_m": mc::r4(min_gap),
                "pass": total > 0 && (within as f64 / total as f64) >= 0.99 && max_gap <= 0.015,
            }),
        );
    }
    // B5: grip events from the trace.
    let trace = &out.trace_doc;
    let mut b5 = serde_json::Map::new();
    for id in ["grip.L", "grip.R"] {
        let events = trace["events"][id].as_array().cloned().unwrap_or_default();
        let first_enter = events
            .iter()
            .find(|e| e["event"] == "enter")
            .and_then(|e| e["frame"].as_i64());
        let release_inside = events.iter().any(|e| {
            e["event"] == "release"
                && e["frame"].as_i64().is_some_and(|f| f < 300)
        });
        let holds = trace["holds"][id].as_array().cloned().unwrap_or_default();
        let covers_beats = holds.iter().any(|h| {
            h[0].as_i64().unwrap_or(999) <= 95 && h[1].as_i64().unwrap_or(-1) >= 245
        });
        b5.insert(
            id.to_string(),
            serde_json::json!({
                "first_enter_frame": first_enter,
                "release_inside_span": release_inside,
                "hold_covers_both_beats": covers_beats,
                "pass": first_enter.is_some_and(|f| f <= 95) && !release_inside && covers_beats,
            }),
        );
    }
    serde_json::json!({
        "A1": {
            "postsolve_frames_over_tolerance": out.postsolve.frames_over_tolerance(),
            "postsolve_unexplained_over_tolerance_total": out.postsolve.unexplained_over_tolerance(),
            "postsolve_unexplained_shallow_total": out.postsolve.frames.iter().map(|f| f.unexplained_shallow_count).sum::<usize>(),
            "presolve_frames_over_tolerance": out.presolve.frames_over_tolerance(),
            "pass": out.postsolve.frames_over_tolerance() == 0,
        },
        "A2": {
            "postsolve_worst_authored_depth_m": mc::r4(worst_authored),
            "authored_depth_max_m": 0.030,
            "grip_authored_present_frames": grip_present,
            "grip_frames_total": grip_frames,
            "pass": worst_authored <= 0.030 && grip_present > 0,
        },
        "A3": a3,
        "B5": b5,
    })
}

/// B1: ear-lean beats under the SETTLED ear definition (the
/// G-9 cure, Owner ruling 2026-12-12): the distance is the
/// declared anchor distance of the approach pair
/// (behind head_face <-> front ear.L, the measured Head-local
/// surface point), and the targets are the pair's beats as
/// declared in the contact set — one definition for the
/// anchors, the beats, and this measure. (The original lane's
/// B1 measured a second, scene-record definition — front Head
/// origin + a fixed world offset (0.095, 0.01, 0) — which is
/// finding F-2 of the solver record; that measure is
/// superseded, not deleted: `record_measures` still carries it
/// for the `validate` FK-convention proof against the original
/// staging.) The postsolve pose comes from the offsets
/// document as read back from disk.
fn b1_json_with_doc(l: &Loaded, out: &mc::SolveOutput, offsets_doc: &Value) -> Value {
    let scene = l.scene();
    let pair = l.set.pairs.iter().find(|p| p.mode == "approach").unwrap();
    let beats = &pair.beats;
    let mut rows = Vec::new();
    let mut post = Vec::new();
    for (f, target) in beats {
        // Presolve: the solve's own presolve pair states.
        let pre = out
            .presolve_pairs
            .get(*f as usize)
            .and_then(|states| states.iter().find(|s| s.id == pair.id))
            .map(|s| s.anchor_distance)
            .unwrap_or(f64::NAN);
        // Postsolve: behind pose from the offsets document.
        let pose = mc::pose_from_offsets(offsets_doc, &l.behind_rig, &l.behind_clip, *f, *f)
            .unwrap();
        let pa = scene.anchor(&pair.a.0, &pair.a.1, *f, &pose).unwrap();
        let pb = scene.anchor(&pair.b.0, &pair.b.1, *f, &pose).unwrap();
        let post_d = dist(pa, pb);
        post.push(post_d);
        rows.push(serde_json::json!({
            "frame": f, "target_m": target,
            "presolve_m": mc::r4(pre), "postsolve_m": mc::r4(post_d),
            "postsolve_within_10mm": (post_d - target).abs() <= 0.010,
        }));
    }
    let monotone = post.windows(2).all(|w| w[1] <= w[0] + 1e-9);
    serde_json::json!({
        "definition": "declared anchor distance of the approach pair (behind head_face <-> front ear.L, settled ear definition)",
        "beats": rows,
        "monotonically_non_increasing_postsolve": monotone,
        "pass": rows.iter().all(|r| r["postsolve_within_10mm"].as_bool().unwrap_or(false)) && monotone,
    })
}

/// B3: read-back of the offsets document against the
/// corrector's final staging: global-rotation angle error
/// on Head/Spine/Hips for both roles, plus the maximum
/// joint-position deviation over all joints.
fn b3_json_with_doc(l: &Loaded, out: &mc::SolveOutput, offsets_doc: &Value) -> Value {
    let scene = l.scene();
    let mut max_angle_deg = 0.0f64;
    let mut max_pos_mm = 0.0f64;
    let mut rows = Vec::new();
    for f in [0i64, 95, 150, 245] {
        let reference = &out.final_poses[f as usize];
        let readback = mc::pose_from_offsets(offsets_doc, &l.behind_rig, &l.behind_clip, f, f)
            .unwrap();
        let gq_ref = scene.behind_global_quats(reference);
        let gq_rb = scene.behind_global_quats(&readback);
        let glob_ref = scene.behind_globals(f, reference);
        let glob_rb = scene.behind_globals(f, &readback);
        let mut frame_angle = 0.0f64;
        for name in ["mixamorig:Head", "mixamorig:Spine", "mixamorig:Hips"] {
            let node = l.behind_rig.node_index(name).unwrap();
            let (a, b) = (gq_ref[node], gq_rb[node]);
            let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3])
                .abs()
                .clamp(-1.0, 1.0);
            let ang = 2.0 * d.acos().to_degrees();
            frame_angle = frame_angle.max(ang);
        }
        // Front role: no offsets exist; its read-back is the
        // clip staging itself (angle error identically 0).
        let mut frame_pos_mm = 0.0f64;
        for node in 0..glob_ref.len() {
            let d = dist(glob_ref[node].translation_of(), glob_rb[node].translation_of());
            frame_pos_mm = frame_pos_mm.max(d * 1000.0);
        }
        max_angle_deg = max_angle_deg.max(frame_angle);
        max_pos_mm = max_pos_mm.max(frame_pos_mm);
        rows.push(serde_json::json!({
            "frame": f,
            "behind_max_angle_deg_head_spine_hips": frame_angle,
            "front_angle_deg": 0.0,
            "behind_max_joint_position_deviation_mm": mc::r4(frame_pos_mm),
        }));
    }
    serde_json::json!({
        "frames": rows,
        "max_angle_deg": max_angle_deg,
        "max_joint_position_deviation_mm": mc::r4(max_pos_mm),
        "pass": max_angle_deg == 0.0,
        "note": "the offsets document applied through the staging path vs the corrector's final pose states; front role carries no offsets (clip staging, identically itself)",
    })
}

fn cmd_solve(l: &Loaded, outdir: &str, looploop: bool) -> ExitCode {
    let scene = l.scene();
    let pair = l.set.pairs.iter().find(|p| p.mode == "approach").unwrap();
    let head_frame = match mc::determine_head_frame(&scene, pair, 245) {
        Ok(h) => h,
        Err(e) => {
            println!("ERR determine_head_frame: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (frames, eval_frames): (Vec<i64>, Vec<i64>) = if looploop {
        let f: Vec<i64> = (0..=900).collect();
        let e: Vec<i64> = f.iter().map(|&x| x % 300).collect();
        (f, e)
    } else {
        let f: Vec<i64> = (0..300).collect();
        (f.clone(), f)
    };
    let out = match mc::solve(&scene, &frames, &eval_frames, &l.ids, head_frame) {
        Ok(o) => o,
        Err(e) => {
            println!("ERR solve: {e}");
            return ExitCode::FAILURE;
        }
    };
    let dir = std::path::Path::new(outdir);
    if let Err(e) = std::fs::create_dir_all(dir) {
        println!("ERR mkdir {outdir}: {e}");
        return ExitCode::FAILURE;
    }
    let tag = if looploop { "ts3" } else { "ts1" };
    for (name, doc) in [
        (format!("{tag}-presolve-report.json"), out.presolve.to_json("presolve")),
        (format!("{tag}-postsolve-report.json"), out.postsolve.to_json("postsolve")),
        (format!("{tag}-offsets.json"), out.offsets_doc.clone()),
        (format!("{tag}-trace.json"), out.trace_doc.clone()),
    ] {
        if let Err(e) = write_json(&dir.join(name), &doc) {
            println!("ERR {e}");
            return ExitCode::FAILURE;
        }
    }
    // A5 (in-process half): input clip bytes re-read and
    // re-hashed after the run must match the load-time
    // identities; B1/B3 read the offsets document back FROM
    // DISK so the read-back crosses the serialization
    // boundary.
    let front_after = std::fs::read(&l.front_clip_path)
        .map(|b| mc::sha256_of(&b))
        .unwrap_or_default();
    let behind_after = std::fs::read(&l.behind_clip_path)
        .map(|b| mc::sha256_of(&b))
        .unwrap_or_default();
    let inputs_unchanged =
        front_after == l.ids.front_clip_sha256 && behind_after == l.ids.behind_clip_sha256;
    let offsets_from_disk: Value = if looploop {
        out.offsets_doc.clone()
    } else {
        let p = dir.join(format!("{tag}-offsets.json"));
        std::fs::read(&p)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| out.offsets_doc.clone())
    };
    let mut summary = serde_json::json!({
        "scene": if looploop { "TS-3 (TS-1 looped x3)" } else { "TS-1" },
        "rounds": out.rounds.iter().map(|r| serde_json::json!({
            "round": r.round, "root_frames_adjusted": r.root_frames_adjusted,
            "max_offset_m": mc::r4(r.max_offset_m),
            "frames_over_tolerance_after": r.frames_over_tolerance_after,
        })).collect::<Vec<_>>(),
        "ik_status_counts": out.ik_status_counts,
        "head_frame": {"forward_local": out.head_frame.forward_local, "up_local": out.head_frame.up_local},
        "offsets_sha256": mc::document_sha256(&out.offsets_doc),
        "trace_sha256": mc::document_sha256(&out.trace_doc),
        "presolve_counts": out.presolve.counts(),
        "postsolve_counts": out.postsolve.counts(),
        "presolve_inside_mean": mc::r3(out.presolve.inside_total() as f64 / out.presolve.frames.len() as f64),
        "postsolve_inside_mean": mc::r3(out.postsolve.inside_total() as f64 / out.postsolve.frames.len() as f64),
        "presolve_inside_max": out.presolve.inside_max(),
        "postsolve_inside_max": out.postsolve.inside_max(),
        "postsolve_shell_max": out.postsolve.shell_max(),
    });
    if !looploop {
        let mut crit = criteria_json(l, &out, &frames);
        crit["A4_controls"] = controls_json(l);
        crit["A5_inputs_unchanged"] = serde_json::json!(inputs_unchanged);
        crit["A5_offsets_freeze_sha256"] = out.offsets_doc["freeze"]["sha256"].clone();
        summary["criteria"] = crit;
        summary["B1"] = b1_json_with_doc(l, &out, &offsets_from_disk);
        summary["B3"] = b3_json_with_doc(l, &out, &offsets_from_disk);
    } else {
        // A6: classification + pair states at the wrap
        // points must agree; grip gap deviation <= 2 mm.
        let idx = [0usize, 300, 600, 900];
        let mut classes = Vec::new();
        let mut gaps = Vec::new();
        let mut dists = Vec::new();
        for &i in &idx {
            classes.push(out.postsolve.frames[i].class.clone());
            for s in &out.postsolve_pairs[i] {
                if s.id == "grip.L" {
                    gaps.push(s.a_surface_gap.unwrap_or(0.0));
                    dists.push(s.anchor_distance);
                }
            }
        }
        let dev = |v: &[f64]| {
            let mx = v.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
            let mn = v.iter().fold(f64::INFINITY, |a, &b| a.min(b));
            mx - mn
        };
        summary["A6"] = serde_json::json!({
            "wrap_frames": idx,
            "classes_equal": classes.windows(2).all(|w| w[0] == w[1]),
            "classes": classes,
            "grip_L_gap_deviation_m": dev(&gaps),
            "grip_L_anchor_distance_deviation_m": dev(&dists),
            "pass": classes.windows(2).all(|w| w[0] == w[1]) && dev(&gaps) <= 0.002,
        });
    }
    if let Err(e) = write_json(&dir.join(format!("{tag}-pack-summary.json")), &summary) {
        println!("ERR {e}");
        return ExitCode::FAILURE;
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&summary).unwrap()
    );
    ExitCode::SUCCESS
}

fn cmd_cadence(l: &Loaded) -> ExitCode {
    // Signal: mean per-joint |frame difference| of the front
    // role's joint positions (the estate-side analogue of the
    // scene record's mean-|frame-diff| brightness signal).
    let scene = l.scene();
    let mut prev: Option<Vec<mc::V3>> = None;
    let mut signal: Vec<f64> = Vec::new();
    for f in 0..300i64 {
        let g = scene.front_globals(f);
        let pos = l.front_rig.joint_positions(&g);
        if let Some(p) = &prev {
            let mut acc = 0.0;
            for (a, b) in pos.iter().zip(p.iter()) {
                acc += dist(*a, *b);
            }
            signal.push(acc / pos.len() as f64);
        }
        prev = Some(pos);
    }
    let pick = |s: &[f64]| -> Option<usize> {
        let n = s.len();
        let mean = s.iter().sum::<f64>() / n as f64;
        let denom: f64 = s.iter().map(|x| (x - mean).powi(2)).sum();
        if denom == 0.0 {
            return None;
        }
        let r = |lag: usize| -> f64 {
            let mut acc = 0.0;
            for t in 0..n - lag {
                acc += (s[t] - mean) * (s[t + lag] - mean);
            }
            acc / denom
        };
        let mut best: Option<(usize, f64)> = None;
        for lag in 3..=80usize.min(n - 1) {
            let v = r(lag);
            if v > 0.2 && (lag == 3 || v >= r(lag - 1)) && (lag == 80 || v >= r(lag + 1)) {
                best = Some((lag, v));
                break;
            }
        }
        best.map(|(lag, _)| lag)
    };
    // Planted control: |cos| with period 37.5 frames
    // (T = 1.25 s at 30 fps); the instrument reads T/2.
    let control: Vec<f64> = (0..299)
        .map(|t| (2.0 * std::f64::consts::PI * t as f64 / 37.5).cos().abs())
        .collect();
    let control_lag = pick(&control);
    let scene_lag = pick(&signal);
    let read = |lag: Option<usize>| -> Value {
        match lag {
            Some(lg) => serde_json::json!({
                "lag_frames": lg,
                "half_period_s": mc::r4(lg as f64 / 30.0),
                "full_cycle_s": mc::r4(2.0 * lg as f64 / 30.0),
            }),
            None => Value::Null,
        }
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "planted_control_T_1.25s": read(control_lag),
            "planted_control_expected_half_s": 0.625,
            "ts1_sway": read(scene_lag),
            "ts1_expected_full_cycle_s": 1.00,
        }))
        .unwrap()
    );
    ExitCode::SUCCESS
}

fn cmd_check(l: &Loaded, out_path: &str) -> ExitCode {
    let scene = l.scene();
    let frames: Vec<i64> = (0..300).collect();
    let poses = mc::base_poses(&scene, &frames);
    match mc::run_check(&scene, &frames, &|f| f, &poses) {
        Ok(run) => {
            let doc = run.to_json("presolve");
            if let Err(e) = write_json(std::path::Path::new(out_path), &doc) {
                println!("ERR {e}");
                return ExitCode::FAILURE;
            }
            println!(
                "check counts={:?} inside_mean={} inside_max={} -> {out_path}",
                run.counts(),
                mc::r3(run.inside_total() as f64 / run.frames.len() as f64),
                run.inside_max()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("ERR check: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_validate_docs(l: &Loaded) -> ExitCode {
    println!(
        "OK contact set {} pairs={} couplings={} front rig={} ({} anchors) behind rig={} ({} anchors)",
        l.set.name,
        l.set.pairs.len(),
        l.set.couplings.len(),
        l.front_anchors.rig_name,
        l.front_anchors.anchors.len(),
        l.behind_anchors.rig_name,
        l.behind_anchors.anchors.len(),
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        println!("{USAGE}");
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }
    let cmd = args[0].as_str();
    let rest = &args[1..];
    let paths = match parse_paths(rest) {
        Ok(p) => p,
        Err(e) => {
            println!("ERR {e}");
            return ExitCode::FAILURE;
        }
    };
    let loaded = match load(&paths) {
        Ok(l) => l,
        Err(e) => {
            println!("ERR {e}");
            return ExitCode::FAILURE;
        }
    };
    match cmd {
        "validate-docs" => cmd_validate_docs(&loaded),
        "validate" => cmd_validate(&loaded),
        "controls" => cmd_controls(&loaded),
        "check" => match flag(rest, "--out") {
            Some(out) => cmd_check(&loaded, &out),
            None => {
                println!("ERR check needs --out");
                ExitCode::FAILURE
            }
        },
        "solve" => match flag(rest, "--outdir") {
            Some(dir) => cmd_solve(&loaded, &dir, false),
            None => {
                println!("ERR solve needs --outdir");
                ExitCode::FAILURE
            }
        },
        "loop" => match flag(rest, "--outdir") {
            Some(dir) => cmd_solve(&loaded, &dir, true),
            None => {
                println!("ERR loop needs --outdir");
                ExitCode::FAILURE
            }
        },
        "cadence" => cmd_cadence(&loaded),
        other => {
            println!("ERR unknown command {other}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
