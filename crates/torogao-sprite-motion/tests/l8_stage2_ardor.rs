//! `OpenSprite` L8 keeper stress test (ADAPTATION-DESIGN §9) — torogao run.
//!
//! Stage 0: rig inference probe — clean art defines the intended
//! joints; the distorted twin's inference is measured against them;
//! the two planted block distortions mis-estimate exactly two joints
//! (identified causally from the plants, see the probe); hand
//! correction replaces exactly those two with the intended values. Control: hero A's clean inference must reproduce the
//! L2 spec-derived EXPECTED joints within 1.0 px (the L2 test's own
//! tolerance), or the run is invalid (the harness refuses to
//! proceed on a broken control).
//! Stage 1: the §9 pipeline on the corrected rig — landmark-fixture
//! tracking (calibration is the solver's bind agreement), a
//! `curves-1` guide pass, the edit verbs (delete 2 frames, duplicate
//! 2, smooth a 3-frame range, trim, loop blend), freeze, lumen
//! admission, retarget onto a second rig, in-workspace playback
//! sampling, and the §9.5 measurements that live in-process.
//! Stage 2 (ardor variant, 2026-12-21 re-run): the DESIGN §7
//! ardor rebuild — register through the real ardor binary (the
//! NSFW lane's §7 registry, landed ardor 910d6a7), read back,
//! rebuild the sheet from the retrieved manifest +
//! content-addressed pool artefacts only, and compare the sheet
//! hash against the direct export. The meister variant of this
//! stage is `l8_stress.rs::l8_stage2_meister`; this file is that
//! harness with the registry half re-pointed at ardor, run
//! against the landed surfaces for the two torogao checks that
//! failed in the original run for the registry's absence.

use std::path::PathBuf;

use sprite_motion_core::commands::{Command, Editor};
use sprite_motion_core::export::{self, ExportType, Layout, Settings};
use sprite_motion_core::frozen::{
    freeze_clip, freeze_document, frozen_hash, parse_frozen, reanchor_feet, thaw_to_candidate,
};
use sprite_motion_core::geom::{Point, distance};
use sprite_motion_core::guide::{guided, parse_guide};
use sprite_motion_core::image::{Image, decode_png, encode_png};
use sprite_motion_core::json::{self, Value};
use sprite_motion_core::pose::{self, Clip, PARENTS};
use sprite_motion_core::registration::hash_hex;
use sprite_motion_core::rig::{LayerImage, RigData, infer};
use sprite_motion_core::sha256;
use sprite_motion_core::tracking::{Landmark, track_frames};
use torogao_sprite_motion::TorogaoCharacter;

const MAX_PIXELS: usize = 64_000_000;

/// L2's spec-derived expected joints for the hero-A geometry,
/// copied verbatim from `rig_tests.rs` EXPECTED (canvas 480x320;
/// SPEC-RE §1.3 formulas: neck row 0.13, tee 0.29, split 0.61,
/// hip 0.553, shoulder row 0.27) — the run's control.
const EXPECTED_A: [[f64; 2]; 19] = [
    [239.5, 175.0], // Pelvis
    [239.5, 49.0],  // Neck
    [239.5, 29.0],  // Head
    [215.0, 91.0],  // Left shoulder
    [126.3, 88.5],  // Left elbow
    [62.44, 86.7],  // Left wrist
    [37.6, 86.0],   // Left hand
    [264.0, 91.0],  // Right shoulder
    [352.7, 88.5],  // Right elbow
    [416.56, 86.7], // Right wrist
    [441.4, 86.0],  // Right hand
    [226.5, 175.0], // Left hip
    [227.5, 241.0], // Left knee
    [227.5, 284.0], // Left ankle
    [216.9, 300.0], // Left foot
    [252.5, 175.0], // Right hip
    [251.5, 241.0], // Right knee
    [251.5, 284.0], // Right ankle
    [262.1, 300.0], // Right foot
];

fn seat() -> PathBuf {
    PathBuf::from(std::env::var("L8_DIR").expect("L8_DIR set by the driver"))
}
fn hero() -> String {
    std::env::var("L8_HERO").unwrap_or_else(|_| "B".into())
}
fn engine() -> String {
    std::env::var("L8_ENGINE").unwrap_or_else(|_| "torogao".into())
}
fn character() -> String {
    std::env::var("L8_CHAR").unwrap_or_else(|_| "keeper-b".into())
}
fn rig2_name() -> String {
    std::env::var("L8_RIG2").unwrap_or_else(|_| "rigB2.png".into())
}

fn read_png(path: &std::path::Path) -> Image {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    decode_png(&bytes, MAX_PIXELS).expect("decode png")
}
fn read_text(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}
fn read_json(path: &std::path::Path) -> Value {
    json::parse(&read_text(path)).expect("parse json")
}
fn write_text(path: &std::path::Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(path, text).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}
fn write_json(path: &std::path::Path, value: &Value) {
    write_text(path, &json::write_pretty(value));
}
fn pt(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn points_value(points: &[Point]) -> Value {
    Value::Arr(
        points
            .iter()
            .map(|p| Value::Arr(vec![Value::Num(p.x), Value::Num(p.y)]))
            .collect(),
    )
}
fn value_points(value: &Value) -> Vec<Point> {
    value
        .as_arr()
        .expect("points array")
        .iter()
        .map(|pair| {
            let pair = pair.as_arr().expect("point pair");
            pt(pair[0].as_f64().expect("x"), pair[1].as_f64().expect("y"))
        })
        .collect()
}
fn obj(fields: Vec<(&str, Value)>) -> Value {
    Value::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}
fn num(x: f64) -> Value {
    Value::Num(x)
}
fn layer(image: &Image) -> Vec<LayerImage> {
    vec![LayerImage {
        part: 0,
        image: image.clone(),
    }]
}
fn rig_from(art: &Image, joints: Vec<Point>) -> RigData {
    RigData::from_art(art, &layer(art), joints, None, &[]).expect("rig from art")
}
fn l8_settings() -> Settings {
    Settings {
        w: 128,
        h: 128,
        padding: 0,
        pixel: false,
        columns: 8,
        layout: Layout::Rows,
        export_type: ExportType::All,
    }
}

mod ardor {
    //! Minimal ardor stdio client for the torogao tree: the
    //! `ardor_client` of torogao-sprite-motion-cli carried into
    //! the harness (server/discover first, `_meta` on every
    //! request, newline-delimited JSON-RPC). Ardor has no
    //! profile or envelope: the store root is the server home
    //! (`--home`), and the gate stamps the lane itself.
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    use sprite_motion_core::json::{self, Value};
    use sprite_motion_core::registration::Registration;

    use super::obj;

    /// Bound on one response wait. An ardor call that cannot
    /// answer in this window is a failed call, never a hang.
    const RESPONSE_WAIT: Duration = Duration::from_secs(60);

    /// One live ardor session over stdio.
    pub struct ArdorClient {
        child: Child,
        stdin: ChildStdin,
        lines: mpsc::Receiver<String>,
        next_id: i64,
    }

    fn meta() -> Value {
        obj(vec![
            (
                "io.modelcontextprotocol/protocolVersion",
                Value::Str("2026-07-28".into()),
            ),
            (
                "io.modelcontextprotocol/clientInfo",
                obj(vec![
                    ("name", Value::Str("torogao-sprite-motion-l8".into())),
                    ("version", Value::Str("0".into())),
                ]),
            ),
            ("io.modelcontextprotocol/clientCapabilities", obj(vec![])),
        ])
    }

    impl ArdorClient {
        /// Spawn `bin` as an ardor server, rooted at `home` when
        /// given (the server's own home resolution otherwise), and
        /// open the session with `server/discover`.
        ///
        /// # Errors
        ///
        /// The spawn failed, the child's stdio was unavailable, or
        /// the discovery request went unanswered.
        pub fn spawn(bin: &str, home: Option<&str>) -> Result<Self, String> {
            let mut command = Command::new(bin);
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            if let Some(dir) = home {
                command.arg("--home").arg(dir);
            }
            let mut child = command
                .spawn()
                .map_err(|e| format!("spawn ardor {bin}: {e}"))?;
            let stdin = child.stdin.take().ok_or("ardor stdin unavailable")?;
            let stdout = child.stdout.take().ok_or("ardor stdout unavailable")?;
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    match line {
                        Ok(line) => {
                            if tx.send(line).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
            let mut client = ArdorClient {
                child,
                stdin,
                lines: rx,
                next_id: 0,
            };
            client.request("server/discover", obj(vec![]))?;
            Ok(client)
        }

        /// One JSON-RPC request; returns the `result` value.
        // Request ids are small sequential integers, exactly
        // representable in f64; the casts below are lossless by
        // construction.
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        fn request(&mut self, method: &str, mut params: Value) -> Result<Value, String> {
            self.next_id += 1;
            let id = self.next_id;
            if let Value::Obj(fields) = &mut params {
                fields.push(("_meta".to_string(), meta()));
            }
            let text = json::write_compact(&obj(vec![
                ("jsonrpc", Value::Str("2.0".into())),
                ("id", Value::Num(id as f64)),
                ("method", Value::Str(method.into())),
                ("params", params),
            ]));
            writeln!(self.stdin, "{text}").map_err(|e| format!("write to ardor: {e}"))?;
            self.stdin
                .flush()
                .map_err(|e| format!("flush to ardor: {e}"))?;
            loop {
                let line = self.lines.recv_timeout(RESPONSE_WAIT).map_err(|_| {
                    format!("ardor did not answer {method} within {RESPONSE_WAIT:?}")
                })?;
                let response = json::parse(&line).map_err(|e| format!("ardor response: {e}"))?;
                if response.get("id").and_then(|v| match v {
                    Value::Num(n) => Some(*n as i64),
                    _ => None,
                }) != Some(id)
                {
                    continue;
                }
                if let Some(error) = response.get("error") {
                    return Err(format!(
                        "ardor {method} failed: {}",
                        json::write_compact(error)
                    ));
                }
                return Ok(response.get("result").cloned().unwrap_or(Value::Null));
            }
        }

        /// Call one tool; the tool's JSON body (its first text
        /// content, parsed). A tool-level refusal is an `Err`
        /// carrying the server's own error text, so callers can
        /// match its typed code (`lane_mismatch`, `conflict`, ...).
        ///
        /// # Errors
        ///
        /// The request failed, the response carried no text
        /// content, or the tool itself refused (the `Err` is the
        /// server's refusal text).
        pub fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
            let result = self.request(
                "tools/call",
                obj(vec![("name", Value::Str(name.into())), ("arguments", args)]),
            )?;
            let text = result
                .get("content")
                .and_then(Value::as_arr)
                .and_then(|items| items.first())
                .and_then(|item| item.get("text"))
                .and_then(Value::as_str)
                .ok_or_else(|| format!("ardor {name}: response carries no text content"))?
                .to_string();
            let body = json::parse(&text).map_err(|e| format!("ardor {name} body: {e}"))?;
            if result.get("isError").and_then(Value::as_bool) == Some(true) {
                return Err(text);
            }
            Ok(body)
        }

        /// `sprite_register`: persist `registration` on the spine
        /// of `project`. Ardor's gate carries the lane stamp
        /// itself (the record is born `candidate` under the
        /// `ntranch` origin), so no envelope is supplied.
        ///
        /// # Errors
        ///
        /// The store refused the registration; the `Err` carries
        /// its typed code (`lane_mismatch`, `unknown_character`,
        /// `conflict`, `invalid_record`, ...).
        pub fn register(
            &mut self,
            project: &str,
            registration: &Registration,
        ) -> Result<Value, String> {
            self.call_tool(
                "sprite_register",
                obj(vec![
                    ("project", Value::Str(project.into())),
                    ("manifest", registration.to_value()),
                ]),
            )
        }

        /// `sprite_get`: read one character's registration back
        /// from the spine and validate it into the manifest
        /// type — the store's own read path, not the emitter's copy.
        ///
        /// # Errors
        ///
        /// No registration is stored for the character, or the
        /// stored manifest fails the manifest type's validation.
        pub fn get(&mut self, project: &str, character_id: &str) -> Result<Registration, String> {
            let body = self.call_tool(
                "sprite_get",
                obj(vec![
                    ("project", Value::Str(project.into())),
                    ("character_id", Value::Str(character_id.into())),
                ]),
            )?;
            let manifest = body
                .get("manifest")
                .ok_or("sprite_get: body carries no manifest")?;
            Registration::from_value(manifest).map_err(|e| format!("stored manifest: {e}"))
        }
    }

    impl Drop for ArdorClient {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

use ardor::ArdorClient;

// ---------------------------------------------------------------- stage 0

#[test]
// Joint indices cast to f64 for the JSON record are < 19 and
// exactly representable.
#[allow(clippy::cast_precision_loss)]
fn l8_stage0_rigprobe() {
    let seat = seat();
    let mut summary = Vec::new();
    for (h, expected, planted, invariant) in [
        ("A", Some(EXPECTED_A), [6usize, 18], [13usize, 14, 17]),
        ("B", None, [10usize, 14], [13usize, 17, 18]),
    ] {
        let clean = read_png(&seat.join(format!("art/hero{h}_clean.png")));
        let distorted = read_png(&seat.join(format!("art/hero{h}.png")));
        let intended = infer(&clean, &[]).expect("infer clean");
        let inferred = infer(&distorted, &[]).expect("infer distorted");
        let mut control = Value::Null;
        if let Some(expected) = expected {
            let worst = intended
                .iter()
                .zip(expected.iter())
                .map(|(p, e)| distance(*p, pt(e[0], e[1])))
                .fold(0.0_f64, f64::max);
            assert!(
                worst <= 1.0,
                "CONTROL FAILURE: hero A clean inference deviates {worst:.3} px from the \
                 L2 spec-derived joints (bound 1.0, the L2 test's own tolerance) — the run is invalid"
            );
            control = num(worst);
        }
        let deviations: Vec<f64> = inferred
            .iter()
            .zip(intended.iter())
            .map(|(a, b)| distance(*a, *b))
            .collect();
        // The planted joints are identified causally from the
        // fixture's two block distortions (gen_art.py): the shifted
        // foot block mis-estimates the foot joint it draws; the
        // extended T-bar end mis-estimates the hand read from that
        // end. DESIGN S9 step 1 prescribes hand correction of
        // exactly those two joints — not of the estimator's whole
        // deviation fallout. The fallout is real but expected: this
        // estimator's centre and split are global statistics over
        // the alpha bounds, so the T-bar plant (which moves a
        // bounds edge) shifts every centre/split/bounds-anchored
        // joint by a formula-exact amount (attributed in the seat
        // record, TAKEOVER-RECORD.md). It is printed and recorded
        // for attribution, never gated as a correction set.
        let spectrum: Vec<String> = pose::JOINTS
            .iter()
            .zip(deviations.iter())
            .map(|(name, d)| format!("{name}={d:.2}"))
            .collect();
        println!("hero {h} deviation spectrum: {}", spectrum.join(" "));
        for &i in &planted {
            assert!(
                deviations[i] >= 9.0,
                "hero {h}: planted joint {} ({}) deviation {:.3} px implausibly \
                 small — the plant did not mis-estimate it: {deviations:?}",
                i,
                pose::JOINTS[i],
                deviations[i]
            );
        }
        // Mechanism invariant: joints read from local runs at fixed
        // height fractions that neither plant touches (the ankles,
        // and the foot on the un-shifted side) must stay exactly
        // put. If a future estimator change leaks global statistics
        // into those local reads, this fires.
        for &i in &invariant {
            assert!(
                deviations[i] <= 1e-9,
                "hero {h}: locally-read joint {} ({}) moved {:.6} px — the \
                 estimator's local reads leaked: {deviations:?}",
                i,
                pose::JOINTS[i],
                deviations[i]
            );
        }
        let fallout: Vec<usize> = (0..deviations.len())
            .filter(|&i| deviations[i] > 3.0 && !planted.contains(&i))
            .collect();
        println!("hero {h}: attributed estimator fallout (recorded, not corrected): {fallout:?}");
        let mut corrected = inferred.clone();
        for &i in &planted {
            corrected[i] = intended[i];
        }
        write_json(
            &seat.join(format!("fixtures/intended-{h}.json")),
            &obj(vec![("joints", points_value(&intended))]),
        );
        write_json(
            &seat.join(format!("fixtures/corrected-{h}.json")),
            &obj(vec![
                ("joints", points_value(&corrected)),
                ("intended", points_value(&intended)),
                ("inferred", points_value(&inferred)),
                (
                    "deviations",
                    Value::Arr(deviations.iter().map(|d| num(*d)).collect()),
                ),
                (
                    "planted",
                    Value::Arr(planted.iter().map(|i| num(*i as f64)).collect()),
                ),
                (
                    "fallout_unrepaired",
                    Value::Arr(fallout.iter().map(|i| num(*i as f64)).collect()),
                ),
                ("control_max_deviation", control),
            ]),
        );
        summary.push(format!(
            "hero {h}: corrected joints {planted:?} ({} joints), max deviation {:.2} px",
            planted.len(),
            deviations.iter().fold(0.0_f64, |a, &b| a.max(b))
        ));
    }
    for line in summary {
        println!("{line}");
    }
}

// ---------------------------------------------------------------- stage 1

fn bone_lengths(joints: &[Point]) -> Vec<f64> {
    (1..joints.len())
        .map(|c| distance(joints[c], joints[PARENTS[c]]))
        .collect()
}

fn max_bone_error(clip: &Clip, rig: &RigData) -> f64 {
    let bind = bone_lengths(&rig.joints);
    let mut worst = 0.0_f64;
    for frame in &clip.frames[clip.start..=clip.end] {
        let solved = pose::solve(&rig.joints, frame, rig.height);
        for (k, c) in (1..solved.len()).enumerate() {
            let err = (distance(solved[c], solved[PARENTS[c]]) - bind[k]).abs();
            worst = worst.max(err);
        }
    }
    worst
}

fn wrap_diff(a: f64, b: f64) -> f64 {
    let mut d = (a - b) % (2.0 * std::f64::consts::PI);
    if d > std::f64::consts::PI {
        d -= 2.0 * std::f64::consts::PI;
    }
    if d < -std::f64::consts::PI {
        d += 2.0 * std::f64::consts::PI;
    }
    d.abs()
}

// Frame indices arrive as JSON numbers from the fixture's own
// stance table: non-negative and in range by construction (the
// indexing below would panic otherwise).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn stance_drift(clip: &Clip, rig: &RigData, stance: &Value, joint: usize, side: &str) -> f64 {
    let frames: Vec<usize> = stance
        .get("stance_frames")
        .and_then(|v| v.get(side))
        .and_then(Value::as_arr)
        .expect("stance frames")
        .iter()
        .map(|v| v.as_f64().expect("frame idx") as usize)
        .collect();
    let targets = stance
        .get("ankle_targets")
        .and_then(|v| v.get(side))
        .expect("ankle targets");
    let targets = value_points(targets);
    let mut worst = 0.0_f64;
    for f in frames {
        let solved = pose::solve(&rig.joints, &clip.frames[f], rig.height);
        let drift = distance(solved[joint], targets[f]) / rig.height * 100.0;
        worst = worst.max(drift);
    }
    worst
}

#[test]
// The §9 stage is one sequential measurement script; its length
// is the run's order of record. Frame indices, frame counts and
// grid positions cast below are small, bounded by the fixture
// clips, and exactly representable; sampled positions are
// non-negative by construction.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]
fn l8_stage1_pipeline() {
    let seat = seat();
    let h = hero();
    let eng = engine();
    let ch = character();
    let out = seat.join("out").join(&eng);
    std::fs::create_dir_all(&out).expect("mkdir out");

    let art_path = seat.join(format!("art/hero{h}.png"));
    let art_bytes = std::fs::read(&art_path).expect("read art");
    let art = read_png(&art_path);
    let corrected_doc = read_json(&seat.join(format!("fixtures/corrected-{h}.json")));
    let corrected = value_points(corrected_doc.get("joints").expect("corrected joints"));
    let rig = rig_from(&art, corrected.clone());

    // rig document (the content-addressed rig artefact of §7)
    let rigdoc = obj(vec![
        ("points", points_value(&corrected)),
        ("height", num(rig.height)),
    ]);
    let rigdoc_text = json::write_compact(&rigdoc);
    write_text(
        &seat.join(format!("fixtures/rigdoc-{h}.json")),
        &rigdoc_text,
    );
    let rig_hash = hash_hex(rigdoc_text.as_bytes());
    let art_hash = hash_hex(&art_bytes);

    // tracking from the recorded landmark fixture
    let lm_value = read_json(&seat.join(format!("fixtures/landmarks-{h}.json")));
    let frames: Vec<Vec<Landmark>> = lm_value
        .as_arr()
        .expect("landmark frames")
        .iter()
        .map(|frame| {
            frame
                .as_arr()
                .expect("frame")
                .iter()
                .map(|lm| {
                    let lm = lm.as_arr().expect("landmark");
                    Landmark {
                        x: lm[0].as_f64().expect("x"),
                        y: lm[1].as_f64().expect("y"),
                        visibility: Some(lm[2].as_f64().expect("v")),
                    }
                })
                .collect()
        })
        .collect();
    let tracked = track_frames(&rig, &frames, 24.0, "walk", 1.5, 0.55, 0.5).expect("track");

    // curves-1 guide pass (the Ruby guide of record)
    let guide_text = read_text(&seat.join("fixtures/Ruby.guide.json"));
    let guide = parse_guide(&guide_text).expect("parse guide");
    let mut guided_clip = tracked.clone();
    guided_clip.name = "walk-guided".into();
    guided_clip.frames = tracked
        .frames
        .iter()
        .enumerate()
        .map(|(i, frame)| guided(frame, Some(&guide), i as f64 / 24.0, &rig))
        .collect();

    // the edit verbs of §9 step 3
    let mut editor = Editor::new(vec![guided_clip.clone()]);
    editor
        .execute(&Command::DeleteFrames {
            clip: 0,
            index: 14,
            anchor: 15,
        })
        .expect("delete 2 frames");
    editor
        .execute(&Command::DuplicateFrames {
            clip: 0,
            index: 4,
            anchor: 5,
        })
        .expect("duplicate 2 frames");
    editor
        .execute(&Command::SmoothFrames {
            clip: 0,
            index: 8,
            anchor: 10,
        })
        .expect("smooth 3-frame range");
    editor
        .execute(&Command::SetLoopBlend { clip: 0, blend: 3 })
        .expect("loop blend");
    let edited = editor.clips()[0].clone();
    editor
        .execute(&Command::SetTrim {
            clip: 0,
            start: 0,
            end: edited.frames.len() - 1,
        })
        .expect("trim to window");
    let edited = editor.clips()[0].clone();

    // freeze + engine admission
    let frozen = freeze_clip(&edited).expect("freeze");
    let frozen_doc = freeze_document(&frozen);
    write_text(&out.join("frozen-edited.json"), &frozen_doc);
    let clip_hash = frozen_hash(&frozen);
    let mut character_adapter = TorogaoCharacter::new();
    let admitted = character_adapter
        .attach_clip(&frozen)
        .expect("torogao admission");
    assert_eq!(admitted, clip_hash, "admission hash == frozen hash");

    // retarget onto the second rig (different proportions)
    let rig2_art = read_png(&seat.join(format!("art/{}", rig2_name())));
    let rig2 = rig_from(&rig2_art, Vec::new());
    let mut frozen2 = frozen.clone();
    let report = reanchor_feet(&mut frozen2, &rig2).expect("reanchor");
    write_text(
        &out.join("frozen-retargeted.json"),
        &freeze_document(&frozen2),
    );
    let retargeted = thaw_to_candidate(&frozen2);
    // The candidate-form clips document for the CLI stage: the CLI's
    // thaw/thaw-spec verbs print summaries only (their documented
    // contract), so the run's retargeted clip is serialised here in
    // the candidate form load_clips_file parses (freeze::freeze_clips).
    write_text(
        &out.join("retargeted-clips.json"),
        &sprite_motion_core::freeze::freeze_clips(std::slice::from_ref(&retargeted)),
    );

    // freeze fidelity: thaw(freeze(edited)) vs edited, channel-wise
    let thawed = thaw_to_candidate(&frozen);
    let mut freeze_dev = 0.0_f64;
    for (a, b) in edited.frames.iter().zip(thawed.frames.iter()) {
        for (x, y) in a.iter().zip(b.iter()) {
            // Angle channels live on the circle: a channel that crosses
            // the +/-pi seam under freeze/thaw normalisation differs by
            // ~2pi raw and by the true quantum deviation wrap-aware
            // (the seam computation below uses wrap_diff for the same
            // reason). Non-angle channels never reach the wrap regime.
            freeze_dev = freeze_dev.max(wrap_diff(*x, *y));
        }
    }

    // stance drift (L3 bound, normalized units)
    let stance = read_json(&seat.join(format!("fixtures/stance-{h}.json")));
    let drift_tracked = stance_drift(&tracked, &rig, &stance, 13, "L")
        .max(stance_drift(&tracked, &rig, &stance, 17, "R"));
    let drift_guided = stance_drift(&guided_clip, &rig, &stance, 13, "L").max(stance_drift(
        &guided_clip,
        &rig,
        &stance,
        17,
        "R",
    ));

    // loop seam on the final (retargeted) clip, channel space
    let first = pose::frame(&retargeted, retargeted.start as i64);
    let last = pose::frame(&retargeted, retargeted.end as i64);
    let mut seam_step = 0.0_f64;
    for ch_i in 0..first.len() {
        let d = if ch_i <= 1 {
            (first[ch_i] - last[ch_i]).abs()
        } else {
            wrap_diff(first[ch_i], last[ch_i])
        };
        seam_step = seam_step.max(d);
    }

    // playback sampling through the engine-hosted sampler (fractional grid
    // swept across the whole loop, wrapping at the seam)
    let window = (retargeted.end - retargeted.start + 1) as f64;
    let mut samples: Vec<f64> = Vec::new();
    for k in 0..48 {
        let pos = f64::from(k) / 48.0 * window;
        let base = pos.floor() as usize;
        let pose_at = pose::between(
            &retargeted,
            retargeted.start + base,
            pos - base as f64,
            true,
        );
        samples.extend_from_slice(&pose_at);
    }
    let mut sample_bytes = Vec::new();
    for v in &samples {
        sample_bytes.extend_from_slice(&v.to_le_bytes());
    }
    let sample_hash = sha256::hex(&sha256::sha256(&sample_bytes));

    // exports (the playback frames + sheets) through the export path
    let settings = l8_settings();
    // The edited export of record renders the FROZEN clip (thawed):
    // the frozen spec is the artefact that ships and registers, and
    // S7's rebuild compares its sheet against this export. Packing
    // the pre-freeze candidate here made the S7 hash comparison
    // fail by exactly the freeze quantisation (see
    // TAKEOVER-RECORD.md, sixth adjudication).
    let exp_edited = export::pack(
        &rig,
        std::slice::from_ref(&thawed),
        std::slice::from_ref(&thawed),
        "opensprite-l8",
        &ch,
        &settings,
    )
    .expect("pack edited");
    let exp_retarget = export::pack(
        &rig2,
        std::slice::from_ref(&retargeted),
        std::slice::from_ref(&retargeted),
        "opensprite-l8",
        &ch,
        &settings,
    )
    .expect("pack retargeted");
    let mut sheet_hashes = Vec::new();
    for (name, exp) in [("edited", &exp_edited), ("retargeted", &exp_retarget)] {
        let dir = out.join(format!("export-{name}"));
        std::fs::create_dir_all(&dir).expect("mkdir export");
        for file in &exp.files {
            let path = dir.join(&file.0);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("mkdir export file parent");
            }
            std::fs::write(&path, &file.1).expect("write export file");
        }
        let sheet = exp.sheet.as_ref().expect("sheet");
        let sheet_png = encode_png(sheet);
        std::fs::write(dir.join("spritesheet.png"), &sheet_png).expect("write sheet");
        sheet_hashes.push((name, sha256::hex(&sha256::sha256(&sheet_png))));
    }

    let measurements = obj(vec![
        ("engine", Value::Str(eng.clone())),
        ("hero", Value::Str(h.clone())),
        ("character", Value::Str(ch.clone())),
        ("rig_height", num(rig.height)),
        ("rig2_height", num(rig2.height)),
        ("rig_hash", Value::Str(rig_hash)),
        ("art_hash", Value::Str(art_hash)),
        ("clip_hash", Value::Str(clip_hash)),
        ("frames_tracked", num(tracked.frames.len() as f64)),
        ("frames_edited", num(edited.frames.len() as f64)),
        ("bone_error_tracked", num(max_bone_error(&tracked, &rig))),
        ("bone_error_guided", num(max_bone_error(&guided_clip, &rig))),
        ("bone_error_edited", num(max_bone_error(&edited, &rig))),
        (
            "bone_error_retargeted",
            num(max_bone_error(&retargeted, &rig2)),
        ),
        ("freeze_thaw_max_channel_deviation", num(freeze_dev)),
        ("stance_drift_tracked", num(drift_tracked)),
        ("stance_drift_guided", num(drift_guided)),
        ("reanchor_max_drift_after", num(report.max_drift_after)),
        (
            "reanchor_frames_adjusted",
            num(report.frames_adjusted as f64),
        ),
        ("reanchor_max_offset_before", num(report.max_offset_before)),
        ("seam_max_channel_step", num(seam_step)),
        ("playback_sample_grid_sha256", Value::Str(sample_hash)),
        ("sheet_sha256_edited", Value::Str(sheet_hashes[0].1.clone())),
        (
            "sheet_sha256_retargeted",
            Value::Str(sheet_hashes[1].1.clone()),
        ),
    ]);
    write_json(&out.join("measurements.json"), &measurements);
    println!("{}", json::write_pretty(&measurements));
}

// ---------------------------------------------------------------- stage 2

#[test]
// One sequential §7 rebuild script; its length is the run's
// order of record, as with stage 1.
#[allow(clippy::too_many_lines)]
fn l8_stage2_ardor() {
    let seat = seat();
    let h = hero();
    let eng = engine();
    let ch = character();
    let out = seat.join("out").join(&eng);
    let bin = std::env::var("ARDOR_BIN").expect("ARDOR_BIN set by the driver");
    let project = "opensprite-l8-torogao".to_string();
    let home = seat.join("store").join("torogao-ardor");
    let _ = std::fs::remove_dir_all(&home);
    let pool = seat.join("pool").join(&eng);
    std::fs::create_dir_all(&pool).expect("mkdir pool");

    // artefact pool, content-addressed (the §7 shape)
    let rigdoc_text = read_text(&seat.join(format!("fixtures/rigdoc-{h}.json")));
    let rig_hash = hash_hex(rigdoc_text.as_bytes());
    std::fs::write(pool.join(&rig_hash), &rigdoc_text).expect("pool rig");
    let art_bytes = std::fs::read(seat.join(format!("art/hero{h}.png"))).expect("read art");
    let art_hash = hash_hex(&art_bytes);
    std::fs::write(pool.join(&art_hash), &art_bytes).expect("pool art");
    let frozen_text = read_text(&out.join("frozen-edited.json"));
    let frozen = parse_frozen(&frozen_text).expect("parse frozen");
    let clip_hash = frozen_hash(&frozen);
    std::fs::write(pool.join(&clip_hash), &frozen_text).expect("pool clip");

    let mut character_adapter = TorogaoCharacter::new();
    character_adapter
        .attach_clip(&frozen)
        .expect("admission for registration");
    let registration = character_adapter
        .registration(
            &ch,
            &rig_hash,
            vec![art_hash.clone()],
            "OpenSprite L8 keeper stress test (ADAPTATION-DESIGN §9), torogao run, 2026-12-20",
        )
        .expect("registration");

    // project + cast, then register + read back, over one
    // ardor session (ardor serves the full surface always).
    let mut client = ArdorClient::spawn(&bin, home.to_str()).expect("ardor");
    client
        .call_tool(
            "create_project",
            obj(vec![
                ("name", Value::Str("OpenSprite L8".into())),
                ("slug", Value::Str(project.clone())),
                ("rating", Value::Str("adult".into())),
                ("age_gate", Value::Str("18+".into())),
            ]),
        )
        .expect("create_project");
    client
        .call_tool(
            "upsert_character",
            obj(vec![
                ("project", Value::Str(project.clone())),
                (
                    "character",
                    obj(vec![
                        ("id", Value::Str(ch.clone())),
                        ("name", Value::Str("Keeper B".into())),
                    ]),
                ),
            ]),
        )
        .expect("upsert_character");
    client.register(&project, &registration).expect("register");
    let retrieved = client.get(&project, &ch).expect("get registration");
    assert_eq!(retrieved, registration, "round trip must be lossless");
    drop(client);

    // rebuild from the retrieved manifest + pool artefacts only
    let rigdoc_bytes = std::fs::read(pool.join(&retrieved.rig_hash)).expect("pool rig read");
    assert_eq!(hash_hex(&rigdoc_bytes), retrieved.rig_hash);
    let rigdoc = json::parse(std::str::from_utf8(&rigdoc_bytes).expect("rigdoc utf8"))
        .expect("rigdoc parse");
    let corrected = value_points(rigdoc.get("points").expect("rigdoc points"));
    let art_hash0 = retrieved.art_hashes[0].clone();
    let art_pool_bytes = std::fs::read(pool.join(&art_hash0)).expect("pool art read");
    assert_eq!(hash_hex(&art_pool_bytes), art_hash0);
    let art_img = decode_png(&art_pool_bytes, MAX_PIXELS).expect("pool art decode");
    let rig = rig_from(&art_img, corrected);
    let clip_hash0 = retrieved.frozen_clip_hashes[0].clone();
    let frozen_bytes = std::fs::read(pool.join(&clip_hash0)).expect("pool clip read");
    let frozen2 = parse_frozen(std::str::from_utf8(&frozen_bytes).expect("frozen utf8"))
        .expect("pool frozen parse");
    assert_eq!(frozen_hash(&frozen2), clip_hash0);
    let clip = thaw_to_candidate(&frozen2);
    let settings = l8_settings();
    let exp = export::pack(
        &rig,
        std::slice::from_ref(&clip),
        std::slice::from_ref(&clip),
        &project,
        &ch,
        &settings,
    )
    .expect("rebuild pack");
    let rebuild_sheet = sha256::hex(&sha256::sha256(&encode_png(
        exp.sheet.as_ref().expect("rebuild sheet"),
    )));
    let measurements = read_json(&out.join("measurements.json"));
    let direct_sheet = measurements
        .get("sheet_sha256_edited")
        .and_then(Value::as_str)
        .expect("direct sheet hash")
        .to_string();
    assert_eq!(
        rebuild_sheet, direct_sheet,
        "§7 rebuild sheet hash must equal the direct export's"
    );
    let record = obj(vec![
        ("project_id", Value::Str(project)),
        ("registered", Value::Bool(true)),
        ("retrieved_equal", Value::Bool(true)),
        ("rebuild_sheet_sha256", Value::Str(rebuild_sheet)),
        ("direct_sheet_sha256", Value::Str(direct_sheet)),
        ("sheet_match", Value::Bool(true)),
    ]);
    write_json(&out.join("meister.json"), &record);
    println!("{}", json::write_pretty(&record));
}
