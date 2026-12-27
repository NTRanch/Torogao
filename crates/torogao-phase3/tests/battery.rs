//! The surface-parity battery (DESIGN §3.2, SPEC §8(d)
//! at Step 1 scope): one scripted sculpt task executed
//! through the code face, the CLI, the TUI, the GUI and
//! the MCP face produces byte-identical outcome lines
//! on every face; the MCP tool census equals the
//! command census; and op-log continuity holds across
//! real processes (process 1 writes, process 2 resumes
//! and undoes, process 3 redoes).

use std::io::Write;
use std::process::{Command as Proc, Stdio};

use torogao_phase3::bench::sphere_doc;
use torogao_phase3::core::{CAPABILITIES, Command, MeshStack};
use torogao_phase3::script::run_script;
use torogao_phase3::stroke::{Falloff, Sample, Stroke, Symmetry, Tool};

fn task_script() -> String {
    let doc = sphere_doc(300, "battery");
    let doc_json = serde_json::to_string(&doc).unwrap();
    let mk = |tool: Tool, pos: [f32; 3], target: f32| {
        let s = Stroke {
            tool,
            samples: vec![
                Sample {
                    pos,
                    radius: 0.9,
                    strength: 0.5,
                },
                Sample {
                    pos: [pos[0] + 0.1, pos[1], pos[2]],
                    radius: 0.9,
                    strength: 0.5,
                },
            ],
            radius_curve: Vec::new(),
            strength_curve: Vec::new(),
            falloff: Falloff::Smooth,
            seed: 9,
            symmetry: Symmetry::None,
            level: 0,
            direction: 1,
            mask_target: target,
        };
        format!(
            "{} {}",
            tool.command_name(),
            serde_json::to_string(&s).unwrap()
        )
    };
    let mk_level = |tool: Tool, pos: [f32; 3], level: u8| {
        let mut s = Stroke {
            tool,
            samples: vec![Sample {
                pos,
                radius: 0.9,
                strength: 0.5,
            }],
            radius_curve: Vec::new(),
            strength_curve: Vec::new(),
            falloff: Falloff::Smooth,
            seed: 11,
            symmetry: Symmetry::None,
            level,
            direction: 1,
            mask_target: 1.0,
        };
        s.samples.push(Sample {
            pos: [pos[0] + 0.1, pos[1], pos[2]],
            radius: 0.9,
            strength: 0.5,
        });
        format!(
            "{} {}",
            tool.command_name(),
            serde_json::to_string(&s).unwrap()
        )
    };
    // Step 3: repair, a retopo session on the small
    // patch (explicit commit budgets — an 8x5 patch is
    // pole-dominated, quad ratio 0.60), and the UV
    // chain on the committed patch (34 verts; poles 0
    // and 33; ring(j, i) = 1 + (j-1)*8 + i).
    let ring = |j: u32, i: u32| 1 + (j - 1) * 8 + (i % 8);
    let mut seam_edges: Vec<[u32; 2]> = Vec::new();
    for col in [0u32, 4] {
        seam_edges.push([0, ring(1, col)]);
        for j in 1..4 {
            seam_edges.push([ring(j, col), ring(j + 1, col)]);
        }
        seam_edges.push([ring(4, col), 33]);
    }
    for i in 0..8 {
        seam_edges.push([ring(2, i), ring(2, i + 1)]);
    }
    let seam_json = serde_json::to_string(&seam_edges).unwrap();
    [
        "capabilities".to_string(),
        format!("mesh.new {doc_json}"),
        mk(Tool::Mask, [0.0, 1.0, 0.0], 1.0),
        mk(Tool::Draw, [0.0, 1.0, 0.0], 1.0),
        mk(Tool::Smooth, [0.5, 0.5, 0.5], 1.0),
        mk(Tool::Grab, [0.0, 0.0, 1.0], 1.0),
        // Step 2: build level 1, stroke there, switch back.
        "mesh.sculpt.set_level {\"level\":1}".to_string(),
        mk_level(Tool::Draw, [0.0, 1.0, 0.0], 1),
        "mesh.sculpt.set_level {\"level\":0}".to_string(),
        // Step 3 lines (see above).
        "mesh.repair.merge_duplicates {}".to_string(),
        "mesh.retopo.begin {\"source_level\":0}".to_string(),
        "mesh.retopo.quad_patch {\"cols\":8,\"rows\":5}".to_string(),
        "mesh.retopo.project {}".to_string(),
        "mesh.retopo.relax {\"iterations\":1,\"strength\":1.0}".to_string(),
        "mesh.retopo.commit {\"max_verts\":8000,\"min_quad_ratio\":0.5}".to_string(),
        format!("mesh.uv.seam_mark {{\"edges\":{seam_json}}}"),
        "mesh.uv.unwrap {}".to_string(),
        "mesh.uv.pack {}".to_string(),
        "mesh.uv.repair {\"fixes\":[]}".to_string(),
        "mesh.undo".to_string(),
        "mesh.redo".to_string(),
        "mesh.export".to_string(),
        "mesh.viewport.describe".to_string(),
        "oplog".to_string(),
    ]
    .join("\n")
}

fn run_bin(bin: &str, args: &[&str], stdin_text: Option<&str>) -> String {
    let mut child = Proc::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {bin}: {e}"));
    if let Some(text) = stdin_text {
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{bin} failed");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn battery_byte_identical_across_all_faces() {
    let script = task_script();

    // Code face.
    let mut stack = MeshStack::new();
    let code_lines: Vec<String> = run_script(&mut stack, &script)
        .into_iter()
        .map(|r| r.unwrap())
        .collect();

    let dir = std::env::temp_dir().join(format!("torogao-phase3-battery-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script_path = dir.join("task.txt");
    std::fs::write(&script_path, &script).unwrap();
    let script_arg = script_path.to_str().unwrap().to_string();

    let cli = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-cli"),
        &["run-script", &script_arg],
        None,
    );
    let tui = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-tui"),
        &["--scripted", &script_arg],
        None,
    );
    let gui = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-gui"),
        &["--scripted", &script_arg],
        None,
    );

    let expected = code_lines.join("\n") + "\n";
    assert_eq!(cli, expected, "CLI face diverged");
    assert_eq!(tui, expected, "TUI face diverged");
    assert_eq!(gui, expected, "GUI face diverged");

    // The census line is the first line on every face.
    assert_eq!(code_lines[0], CAPABILITIES.join(","));
}

#[test]
fn mcp_census_equals_command_census_and_calls_match() {
    let script = task_script();
    let mut stack = MeshStack::new();
    let code_lines: Vec<String> = run_script(&mut stack, &script)
        .into_iter()
        .map(|r| r.unwrap())
        .collect();

    // Drive the MCP face as a real process: list tools,
    // then call every scripted command in order.
    let mut requests = String::new();
    requests.push_str("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n");
    let mut id = 2;
    let mut expected_texts: Vec<String> = Vec::new();
    for (line_idx, line) in script.lines().enumerate() {
        if line_idx == 0 {
            continue; // the capabilities line is the census itself
        }
        if line == "oplog" {
            continue; // op-log text is a script-language verb, not a tool
        }
        let (head, payload) = match line.split_once(char::is_whitespace) {
            Some((h, p)) => (h, p.trim().to_string()),
            None => (line, String::new()),
        };
        let args = if payload.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::json!({"payload": payload})
        };
        requests.push_str(&format!(
            "{}\n",
            serde_json::json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": head, "arguments": args}
            })
        ));
        id += 1;
        expected_texts.push(code_lines[line_idx].clone());
    }
    let stdout = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-mcp"),
        &[],
        Some(&requests),
    );
    let responses: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let tools = responses[0]["result"]["tools"].as_array().unwrap();
    let tool_names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        tool_names,
        CAPABILITIES.to_vec(),
        "MCP census != command census"
    );
    for (i, expected) in expected_texts.iter().enumerate() {
        let resp = &responses[i + 1];
        assert_eq!(resp["result"]["isError"], false, "MCP call {} errored", i);
        assert_eq!(
            resp["result"]["content"][0]["text"].as_str().unwrap(),
            expected,
            "MCP outcome {} diverged from the code face",
            i
        );
    }
}

#[test]
fn cross_process_oplog_continuity() {
    // Process 1 (CLI) runs the first half and writes
    // the op-log; process 2 resumes, undoes, and its
    // export must equal the pre-sculpt hash; process 3
    // resumes process 2's log and redoes.
    let dir =
        std::env::temp_dir().join(format!("torogao-phase3-continuity-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let oplog_path = dir.join("session.jsonl");
    let oplog_arg = oplog_path.to_str().unwrap().to_string();

    let doc = sphere_doc(300, "continuity");
    let doc_json = serde_json::to_string(&doc).unwrap();
    let draw = {
        let s = Stroke {
            tool: Tool::Draw,
            samples: vec![Sample {
                pos: [0.0, 1.0, 0.0],
                radius: 0.9,
                strength: 0.5,
            }],
            radius_curve: Vec::new(),
            strength_curve: Vec::new(),
            falloff: Falloff::Smooth,
            seed: 3,
            symmetry: Symmetry::None,
            level: 0,
            direction: 1,
            mask_target: 1.0,
        };
        format!("mesh.draw {}", serde_json::to_string(&s).unwrap())
    };

    let part1_path = dir.join("part1.txt");
    std::fs::write(&part1_path, format!("mesh.new {doc_json}\n{draw}\n")).unwrap();
    let out1 = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-cli"),
        &[
            "run-script",
            part1_path.to_str().unwrap(),
            "--oplog",
            &oplog_arg,
        ],
        None,
    );
    let sculpted_hash = out1.lines().last().unwrap().to_string();

    // The expected pre-sculpt hash, from the code face.
    let mut fresh = MeshStack::new();
    fresh.execute(&Command::MeshNew(doc)).unwrap();
    let base_line = format!("mesh.new {}", fresh.doc_hash());

    let part2_path = dir.join("part2.txt");
    std::fs::write(&part2_path, "mesh.undo\nmesh.export\n").unwrap();
    let out2 = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-cli"),
        &[
            "run-script",
            part2_path.to_str().unwrap(),
            "--oplog",
            &oplog_arg,
        ],
        None,
    );
    assert_eq!(
        out2.lines().last().unwrap(),
        format!("mesh.export {}", fresh.doc_hash()),
        "process 2's undo did not restore the base document"
    );
    assert!(base_line.starts_with("mesh.new "));

    let part3_path = dir.join("part3.txt");
    std::fs::write(&part3_path, "mesh.redo\nmesh.export\n").unwrap();
    let out3 = run_bin(
        env!("CARGO_BIN_EXE_torogao-phase3-cli"),
        &[
            "run-script",
            part3_path.to_str().unwrap(),
            "--oplog",
            &oplog_arg,
        ],
        None,
    );
    assert_eq!(
        out3.lines().last().unwrap(),
        sculpted_hash.replace("mesh.draw", "mesh.export"),
        "process 3's redo did not reproduce the sculpt"
    );
}

// ---- A10.1 full-body articulation leg — re-derived
// source-relative (Owner ruling 2026-12-26, from the
// full-body battery's residual item 2) ----
//
// SPEC §5's A10.1 form — joint articulation within
// ±2° of target — at full-body scale in the
// dominant-child centroid measure (the operative form
// on blended weights): the full-body battery of
// 2026-12-26 (record: hatch
// ~/workspace/engine-programme-phase3-20261225/
// fullbody-a10-battery-20261226.md) measured output
// 24/27 leg-targets passing, and the SOURCE fixture's
// own weights failing the same spine leg the same way
// (9.665–17.157° against the output's 10.292–12.669°):
// the fixture's Spine1 verts carry about half their
// weight on the parent Spine bone, outside the
// rotated subtree, so under linear-blend skinning the
// segment under-rotates by construction. Part of the
// absolute bar in this form measures a property the
// source rig does not have.
//
// THE RE-DERIVED LEG (this test). Per joint j and
// target t: excess(j,t) = err_out(j,t) − err_src(j,t),
// both by the dominant-centroid measure, and the leg
// passes iff excess(j,t) ≤ margin(j), where the margin
// is derived per joint from the measure's own
// set-composition behaviour:
//
//   instrument noise = 0 — the measure is a
//     deterministic function of the document; the
//     exact-copy control below (the source document
//     read through the output side of the comparison)
//     reads excess exactly 0.0 at every leg-target.
//   set-composition amplitude A(j) = the largest
//     change in either document's reading at joint j
//     when its dominant set is replaced by a
//     deterministic half of itself (even-ranked /
//     odd-ranked members in polar-angle order about
//     the leg's axis, so each half covers the set's
//     full angular extent), over both
//     documents and all three targets. The output and
//     source dominant sets are different populations
//     (the projection resamples the surface), so a
//     reading's sensitivity to set composition is the
//     one noise source the leg must price. This
//     fixture's spine is the extreme case: its
//     dominant set is a ring band around the rotation
//     axis, and its cross-target excess pattern is
//     sign-inconsistent (+2.844 at −15°, −2.180 at
//     +20°, −4.488 at +30°). The amplitude control
//     prices the composition part of that pattern at
//     A(spine) = 0.690 — so the +20°/+30° readings
//     (output better than source) sit inside the
//     composition band, and the −15° excess does
//     not: at 2.844 it is 4.1x the amplitude, a
//     genuine small degradation of the backward
//     spine target by the projection transfer,
//     pinned below as this leg's one failure. (A
//     degrading transfer signs consistently and
//     grows with |target| — compare lumen's knees
//     in that tree's battery: +2.902 / +3.885 /
//     +5.896, monotone; the spine's forward targets
//     improve, so the failure is the backward
//     target alone.)
//   margin(j) = max(1.0°, 2 × A(j)).
//
// Measured on this fixture (this battery, landed
// tree): A is at most 0.015 for every limb joint
// (this fixture's sets are large and its field
// smooth) and 0.690 for the spine, so every margin
// sits at the 1.0° floor except the spine's 1.379.
// Verdicts: 26 of 27 leg-targets pass; the spine
// at −15° fails (excess +2.844 against margin
// 1.379, 2.06x), and the spine's forward targets
// pass with the output better than the source.
// Every limb leg-target's excess is negative —
// the transfer improves slightly on the source
// everywhere else.
// The absolute ±2° readings stay reported (the
// eprintln table in this test and the battery
// record); the original absolute leg for the
// full-body dominant form stands struck in SPEC §5
// by the dated amendment of 2026-12-26, not edited
// silently.
//
// Instrument note, carried forward from the battery
// record: the SOURCE's pure-centroid spine reading
// is degenerate (75–160°) — the source's pure
// Spine1 verts form a symmetric ring whose centroid
// sits on the rotation axis, so its direction is
// undefined. That is a property of the measure on
// ring-symmetric sets, recorded there, not a leg
// result; this leg is stated on the dominant-centroid
// measure only, and the output's pure set (wrap-
// copied, not ring-symmetric) reads clean in the
// battery of record.
//
// Teeth, all in this test: (a) a planted degrading
// transfer (three quarters of every non-root
// bone's weight smeared onto the root bone — the
// one bone outside every measured subtree; a
// parent-smear is absorbed by this fixture's
// subtree chains) fails the leg at the planted
// joints — here by collapsing every planted joint's
// dominant set to zero members; (b) the exact-copy
// transfer passes at excess exactly 0.0
// everywhere; (c) the spine's −15° failure is
// pinned as measured — the derived margin was not
// fitted to pass it.

mod fb {
    use torogao_phase3::core::{Command, MeshStack};
    use torogao_phase3::doc::{MESH_FORMAT, MeshDoc, SkinWeight};
    use torogao_phase3::retopo::{Begin, Commit, QuadPatch, Relax};

    pub type V3 = [f32; 3];

    pub const HIPS: u32 = 0;
    pub const SPINE: u32 = 1;
    pub const SPINE1: u32 = 2;
    pub const SPINE2: u32 = 3;
    pub const NECK: u32 = 4;
    pub const HEAD: u32 = 5;
    pub const L_SHOULDER: u32 = 6;
    pub const L_ARM: u32 = 7;
    pub const L_FOREARM: u32 = 8;
    pub const L_HAND: u32 = 9;
    pub const R_SHOULDER: u32 = 10;
    pub const R_ARM: u32 = 11;
    pub const R_FOREARM: u32 = 12;
    pub const R_HAND: u32 = 13;
    pub const L_UPLEG: u32 = 14;
    pub const L_LEG: u32 = 15;
    pub const L_FOOT: u32 = 16;
    pub const R_UPLEG: u32 = 17;
    pub const R_LEG: u32 = 18;
    pub const R_FOOT: u32 = 19;

    /// (name, parent, bind position) for the 20 bones
    /// — the full-body driver's table of record.
    pub const JOINTS: [(&str, i32, V3); 20] = [
        ("Hips", -1, [0.0, 1.02, 0.0]),
        ("Spine", 0, [0.0, 1.14, 0.0]),
        ("Spine1", 1, [0.0, 1.26, 0.0]),
        ("Spine2", 2, [0.0, 1.38, 0.0]),
        ("Neck", 3, [0.0, 1.50, 0.0]),
        ("Head", 4, [0.0, 1.58, 0.0]),
        ("LeftShoulder", 3, [0.10, 1.455, 0.0]),
        ("LeftArm", 6, [0.21, 1.45, 0.0]),
        ("LeftForeArm", 7, [0.47, 1.44, 0.01]),
        ("LeftHand", 8, [0.71, 1.435, 0.02]),
        ("RightShoulder", 3, [-0.10, 1.455, 0.0]),
        ("RightArm", 10, [-0.21, 1.45, 0.0]),
        ("RightForeArm", 11, [-0.47, 1.44, 0.01]),
        ("RightHand", 12, [-0.71, 1.435, 0.02]),
        ("LeftUpLeg", 0, [0.10, 0.98, 0.0]),
        ("LeftLeg", 14, [0.105, 0.52, 0.005]),
        ("LeftFoot", 15, [0.11, 0.09, 0.01]),
        ("RightUpLeg", 0, [-0.10, 0.98, 0.0]),
        ("RightLeg", 17, [-0.105, 0.52, 0.005]),
        ("RightFoot", 18, [-0.11, 0.09, 0.01]),
    ];

    pub fn subtree(root: usize) -> [bool; 20] {
        let mut out = [false; 20];
        out[root] = true;
        loop {
            let mut changed = false;
            for (i, (_, parent, _)) in JOINTS.iter().enumerate() {
                if *parent >= 0 && out[*parent as usize] && !out[i] {
                    out[i] = true;
                    changed = true;
                }
            }
            if !changed {
                return out;
            }
        }
    }

    pub fn sub(a: V3, b: V3) -> V3 {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    pub fn dot(a: V3, b: V3) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    pub fn cross(a: V3, b: V3) -> V3 {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    pub fn rot(p: V3, pivot: V3, axis: V3, ang: f32) -> V3 {
        let d = sub(p, pivot);
        let (s, c) = (ang.sin(), ang.cos());
        let cr = cross(axis, d);
        let dt = dot(axis, d);
        [
            pivot[0] + d[0] * c + cr[0] * s + axis[0] * dt * (1.0 - c),
            pivot[1] + d[1] * c + cr[1] * s + axis[1] * dt * (1.0 - c),
            pivot[2] + d[2] * c + cr[2] * s + axis[2] * dt * (1.0 - c),
        ]
    }
    pub fn signed_angle_deg(d0: V3, d1: V3, axis: V3) -> f32 {
        let p0 = sub(d0, axis.map(|a| a * dot(axis, d0)));
        let p1 = sub(d1, axis.map(|a| a * dot(axis, d1)));
        dot(cross(p0, p1), axis).atan2(dot(p0, p1)).to_degrees()
    }

    pub fn w1(bone: u32) -> Vec<SkinWeight> {
        vec![SkinWeight { bone, weight: 1.0 }]
    }
    pub fn w2(b1: u32, w1_: f32, b2: u32) -> Vec<SkinWeight> {
        vec![
            SkinWeight {
                bone: b1,
                weight: w1_,
            },
            SkinWeight {
                bone: b2,
                weight: 1.0 - w1_,
            },
        ]
    }
    pub fn band_rule(x: f32, stops: &[(f32, u32)]) -> Vec<SkinWeight> {
        for i in 0..stops.len() - 1 {
            let (x0, b0) = stops[i];
            let (x1, b1) = stops[i + 1];
            if x <= x1 {
                if x1 - x0 < 1e-6 || b0 == b1 {
                    return w1(b0);
                }
                let t = (x - x0) / (x1 - x0);
                if t <= 0.0 {
                    return w1(b0);
                }
                if t >= 1.0 {
                    return w1(b1);
                }
                return w2(b0, 1.0 - t, b1);
            }
        }
        w1(stops[stops.len() - 1].1)
    }
    pub fn spine_w(y: f32) -> Vec<SkinWeight> {
        band_rule(
            y,
            &[
                (1.045, HIPS),
                (1.115, SPINE),
                (1.165, SPINE),
                (1.235, SPINE1),
                (1.285, SPINE1),
                (1.355, SPINE2),
                (1.405, SPINE2),
                (1.475, NECK),
                (1.50, NECK),
                (1.56, HEAD),
            ],
        )
    }
    pub fn arm_w(u: f32) -> Vec<SkinWeight> {
        band_rule(
            u,
            &[
                (0.115, L_SHOULDER),
                (0.165, L_ARM),
                (0.425, L_ARM),
                (0.515, L_FOREARM),
                (0.665, L_FOREARM),
                (0.755, L_HAND),
            ],
        )
    }
    pub fn leg_w(y: f32) -> Vec<SkinWeight> {
        band_rule(
            y,
            &[
                (0.05, L_FOOT),
                (0.13, L_LEG),
                (0.465, L_LEG),
                (0.575, L_UPLEG),
                (0.96, L_UPLEG),
                (1.02, HIPS),
            ],
        )
    }

    pub struct Builder {
        pub positions: Vec<V3>,
        pub faces: Vec<Vec<u32>>,
        pub weights: Vec<Vec<SkinWeight>>,
    }
    impl Builder {
        pub fn new() -> Self {
            Builder {
                positions: Vec::new(),
                faces: Vec::new(),
                weights: Vec::new(),
            }
        }
        pub fn vert(&mut self, p: V3, w: Vec<SkinWeight>) -> u32 {
            self.positions.push(p);
            self.weights.push(w);
            (self.positions.len() - 1) as u32
        }
        pub fn ring(
            &mut self,
            centre: V3,
            e1: V3,
            e2: V3,
            r: f32,
            n: usize,
            w: &[SkinWeight],
        ) -> Vec<u32> {
            let mut idx = Vec::with_capacity(n);
            for i in 0..n {
                let t = (i as f32) / (n as f32) * std::f32::consts::TAU;
                let (c, s) = (t.cos(), t.sin());
                idx.push(self.vert(
                    [
                        centre[0] + r * (c * e1[0] + s * e2[0]),
                        centre[1] + r * (c * e1[1] + s * e2[1]),
                        centre[2] + r * (c * e1[2] + s * e2[2]),
                    ],
                    w.to_vec(),
                ));
            }
            idx
        }
        pub fn strip(&mut self, a: &[u32], b: &[u32]) {
            let n = a.len();
            for i in 0..n {
                let j = (i + 1) % n;
                self.faces.push(vec![a[i], b[i], b[j], a[j]]);
            }
        }
        pub fn cap(&mut self, ring: &[u32], centre: V3, w: &[SkinWeight], flip: bool) {
            let c = self.vert(centre, w.to_vec());
            let n = ring.len();
            for i in 0..n {
                let j = (i + 1) % n;
                if flip {
                    self.faces.push(vec![c, ring[j], ring[i]]);
                } else {
                    self.faces.push(vec![c, ring[i], ring[j]]);
                }
            }
        }
    }

    /// The parametric full-body cage (level 0) — the
    /// full-body driver's fixture of record, verbatim.
    pub fn body_cage() -> MeshDoc {
        let mut b = Builder::new();
        let spine_profile: [(f32, f32); 8] = [
            (0.92, 0.150),
            (1.02, 0.158),
            (1.14, 0.138),
            (1.26, 0.132),
            (1.38, 0.142),
            (1.47, 0.120),
            (1.52, 0.055),
            (1.56, 0.052),
        ];
        let mut prev: Option<Vec<u32>> = None;
        for (y, r) in spine_profile {
            let ring = b.ring(
                [0.0, y, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                r,
                16,
                &spine_w(y),
            );
            if let Some(p) = &prev {
                b.strip(p, &ring);
            } else {
                b.cap(&ring, [0.0, 0.90, 0.0], &w1(HIPS), true);
            }
            prev = Some(ring);
        }
        let top = prev.unwrap();
        b.cap(&top, [0.0, 1.575, 0.0], &w1(HEAD), false);
        let mut prev: Option<Vec<u32>> = None;
        for k in 1..12 {
            let phi = (k as f32) / 12.0 * std::f32::consts::PI;
            let y = 1.66 + 0.105 * phi.cos();
            let r = 0.105 * phi.sin();
            let ring = b.ring(
                [0.0, y, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                r,
                16,
                &spine_w(y),
            );
            if let Some(p) = &prev {
                b.strip(p, &ring);
            } else {
                b.cap(&ring, [0.0, 1.765, 0.0], &w1(HEAD), false);
            }
            prev = Some(ring);
        }
        let last = prev.unwrap();
        b.cap(&last, [0.0, 1.555, 0.0], &spine_w(1.555), true);
        let arm_stations: [(f32, f32); 16] = [
            (0.04, 0.045),
            (0.09, 0.047),
            (0.115, 0.048),
            (0.14, 0.050),
            (0.165, 0.052),
            (0.22, 0.053),
            (0.30, 0.052),
            (0.40, 0.050),
            (0.425, 0.048),
            (0.47, 0.046),
            (0.515, 0.044),
            (0.58, 0.042),
            (0.665, 0.038),
            (0.71, 0.034),
            (0.755, 0.030),
            (0.84, 0.028),
        ];
        let arm_y = |u: f32| -> f32 {
            let anchors = [
                (0.04f32, 1.455f32),
                (0.47, 1.44),
                (0.71, 1.435),
                (0.84, 1.43),
            ];
            for i in 0..anchors.len() - 1 {
                let (x0, y0) = anchors[i];
                let (x1, y1) = anchors[i + 1];
                if u <= x1 {
                    return y0 + (y1 - y0) * (u - x0) / (x1 - x0);
                }
            }
            1.43
        };
        let arm_z = |u: f32| -> f32 {
            if u < 0.47 {
                0.01 * (u / 0.47)
            } else if u < 0.71 {
                0.01 + 0.01 * (u - 0.47) / 0.24
            } else {
                0.02
            }
        };
        let mut prev: Option<Vec<u32>> = None;
        for (u, r) in arm_stations {
            let ring = b.ring(
                [u, arm_y(u), arm_z(u)],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                r,
                12,
                &arm_w(u),
            );
            if let Some(p) = &prev {
                b.strip(p, &ring);
            } else {
                b.cap(
                    &ring,
                    [0.02, arm_y(0.04), arm_z(0.04)],
                    &w1(L_SHOULDER),
                    true,
                );
            }
            prev = Some(ring);
        }
        let last = prev.unwrap();
        b.cap(&last, [0.86, arm_y(0.84), arm_z(0.84)], &w1(L_HAND), false);
        let leg_stations: [(f32, f32); 13] = [
            (1.00, 0.088),
            (0.96, 0.087),
            (0.90, 0.085),
            (0.80, 0.082),
            (0.70, 0.078),
            (0.575, 0.070),
            (0.52, 0.064),
            (0.465, 0.060),
            (0.40, 0.058),
            (0.30, 0.055),
            (0.20, 0.050),
            (0.13, 0.044),
            (0.09, 0.040),
        ];
        let mut prev: Option<Vec<u32>> = None;
        for (y, r) in leg_stations {
            let ring = b.ring(
                [0.105, y, 0.005],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                r,
                12,
                &leg_w(y),
            );
            if let Some(p) = &prev {
                b.strip(p, &ring);
            } else {
                b.cap(&ring, [0.105, 1.02, 0.005], &leg_w(1.00), false);
            }
            prev = Some(ring);
        }
        let last = prev.unwrap();
        b.cap(&last, [0.105, 0.07, 0.005], &leg_w(0.09), true);
        let foot_stations: [(f32, f32); 4] =
            [(0.0, 0.040), (0.05, 0.042), (0.10, 0.040), (0.17, 0.034)];
        let mut prev: Option<Vec<u32>> = None;
        for (z, r) in foot_stations {
            let ring = b.ring(
                [0.11, 0.05, z],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                r,
                10,
                &w1(L_FOOT),
            );
            if let Some(p) = &prev {
                b.strip(p, &ring);
            } else {
                b.cap(&ring, [0.11, 0.05, -0.02], &w1(L_FOOT), true);
            }
            prev = Some(ring);
        }
        let last = prev.unwrap();
        b.cap(&last, [0.11, 0.05, 0.19], &w1(L_FOOT), false);

        let remap = |bone: u32| -> u32 {
            match bone {
                L_SHOULDER => R_SHOULDER,
                L_ARM => R_ARM,
                L_FOREARM => R_FOREARM,
                L_HAND => R_HAND,
                L_UPLEG => R_UPLEG,
                L_LEG => R_LEG,
                L_FOOT => R_FOOT,
                other => other,
            }
        };
        let axial_end = 308usize;
        let n0 = b.positions.len();
        let mut mirror_index = vec![0u32; n0];
        for i in axial_end..n0 {
            let p = b.positions[i];
            let w: Vec<SkinWeight> = b.weights[i]
                .iter()
                .map(|sw| SkinWeight {
                    bone: remap(sw.bone),
                    weight: sw.weight,
                })
                .collect();
            mirror_index[i] = b.vert([-p[0], p[1], p[2]], w);
        }
        let faces0: Vec<Vec<u32>> = b
            .faces
            .iter()
            .filter(|f| f.iter().all(|&v| (v as usize) >= axial_end))
            .cloned()
            .collect();
        for f in faces0 {
            let mut mf: Vec<u32> = f.iter().map(|&v| mirror_index[v as usize]).collect();
            mf.reverse();
            b.faces.push(mf);
        }

        let n = b.positions.len();
        MeshDoc {
            format: MESH_FORMAT.to_string(),
            name: "fullbody-a10-cage".to_string(),
            level: 0,
            positions: b.positions,
            faces: b.faces,
            uv: vec![[0.0, 0.0]; n],
            uv_atlas: Vec::new(),
            mask: vec![0.0; n],
            weights: b.weights,
            seams: Vec::new(),
            donors: Vec::new(),
        }
    }

    /// Cage -> level 2 source via the tree's own stack.
    pub fn build_source() -> MeshDoc {
        let mut stack = MeshStack::new();
        stack
            .execute(&Command::MeshNew(body_cage()))
            .expect("mesh new");
        stack.execute(&Command::SetLevel(1)).expect("level 1");
        stack.execute(&Command::SetLevel(2)).expect("level 2");
        stack.level_document(2).expect("level 2 source").clone()
    }

    /// The battery's chain, body payload: Begin{2} ->
    /// QuadPatch 160x128 closed -> Relax{2, 1.0} ->
    /// Commit{max_verts: 34,000}. Returns the measured
    /// document (the session target when commit
    /// refuses, as it does on degenerate faces at body
    /// scale — the commit-blocker residual of the
    /// battery record, not this leg's subject).
    pub fn run_chain() -> MeshDoc {
        let mut stack = MeshStack::new();
        stack
            .execute(&Command::MeshNew(body_cage()))
            .expect("mesh new");
        stack.execute(&Command::SetLevel(1)).expect("level 1");
        stack.execute(&Command::SetLevel(2)).expect("level 2");
        stack
            .execute(&Command::RetopoBegin(Begin {
                source_level: Some(2),
                name: None,
            }))
            .expect("retopo begin");
        stack
            .execute(&Command::RetopoQuadPatch(QuadPatch {
                cols: 160,
                rows: 128,
                open: false,
            }))
            .expect("quad patch");
        stack
            .execute(&Command::RetopoRelax(Relax {
                iterations: 2,
                strength: 1.0,
            }))
            .expect("relax");
        match stack.execute(&Command::RetopoCommit(Commit {
            max_verts: Some(34_000),
            min_quad_ratio: None,
        })) {
            Ok(_) => stack.document().expect("committed document").clone(),
            Err(_) => stack.retopo_target().expect("session target").clone(),
        }
    }

    /// Deterministic halves of a dominant set for the
    /// set-composition amplitude control: members are
    /// ranked by polar angle about the leg's own axis
    /// (around the joint pivot), ties by doc index,
    /// and split even/odd by rank — so each half
    /// covers the set's full angular extent.
    /// (Doc-order halves would hand a ring-shaped
    /// set's halves to opposite arcs and measure the
    /// centroid's near-axis instability instead of
    /// set composition — the ring degeneracy the
    /// battery record notes for this fixture's spine.)
    pub fn angular_halves(doc: &MeshDoc, leg: &LegDef, set: &[usize]) -> [Vec<usize>; 2] {
        let pivot = JOINTS[leg.joint].2;
        let axis = leg.axis;
        let a: V3 = if axis[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let c = cross(axis, a);
        let cl = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        let e1 = [c[0] / cl, c[1] / cl, c[2] / cl];
        let e2 = cross(axis, e1);
        let mut ranked: Vec<(f32, usize)> = set
            .iter()
            .map(|&i| {
                let rel = sub(doc.positions[i], pivot);
                (dot(rel, e2).atan2(dot(rel, e1)), i)
            })
            .collect();
        ranked.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap().then(x.1.cmp(&y.1)));
        let mut halves = [Vec::new(), Vec::new()];
        for (r, (_, i)) in ranked.into_iter().enumerate() {
            halves[r % 2].push(i);
        }
        halves
    }

    pub struct LegDef {
        pub name: &'static str,
        pub joint: usize,
        pub axis: V3,
    }
    pub const LEGS: [LegDef; 9] = [
        LegDef {
            name: "elbow_left",
            joint: 8,
            axis: [0.0, 1.0, 0.0],
        },
        LegDef {
            name: "elbow_right",
            joint: 12,
            axis: [0.0, -1.0, 0.0],
        },
        LegDef {
            name: "knee_left",
            joint: 15,
            axis: [1.0, 0.0, 0.0],
        },
        LegDef {
            name: "knee_right",
            joint: 18,
            axis: [1.0, 0.0, 0.0],
        },
        LegDef {
            name: "hip_left",
            joint: 14,
            axis: [-1.0, 0.0, 0.0],
        },
        LegDef {
            name: "hip_right",
            joint: 17,
            axis: [-1.0, 0.0, 0.0],
        },
        LegDef {
            name: "shoulder_left",
            joint: 7,
            axis: [0.0, 1.0, 0.0],
        },
        LegDef {
            name: "shoulder_right",
            joint: 11,
            axis: [0.0, -1.0, 0.0],
        },
        LegDef {
            name: "spine",
            joint: 2,
            axis: [1.0, 0.0, 0.0],
        },
    ];
    pub const TARGETS: [f32; 3] = [20.0, -15.0, 30.0];

    /// Dominant-child set for `leg` (largest influence
    /// is the child bone; the driver's max_by form),
    /// doc order.
    pub fn dominant_set(doc: &MeshDoc, leg: &LegDef) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, ws) in doc.weights.iter().enumerate() {
            if let Some(top) = ws
                .iter()
                .max_by(|a, b| a.weight.partial_cmp(&b.weight).unwrap())
            {
                if top.bone as usize == leg.joint {
                    out.push(i);
                }
            }
        }
        out
    }

    /// Dominant-centroid articulation error (degrees),
    /// the full-body battery's measure verbatim in
    /// form, over the set given by `members`.
    pub fn dominant_error(
        doc: &MeshDoc,
        leg: &LegDef,
        target_deg: f32,
        members: &[usize],
    ) -> Option<f32> {
        if members.is_empty() {
            return None;
        }
        let pivot = JOINTS[leg.joint].2;
        let axis = leg.axis;
        let insub = subtree(leg.joint);
        let ang = target_deg.to_radians();
        let (mut s0, mut s1) = ([0.0f32; 3], [0.0f32; 3]);
        for &i in members {
            let p = doc.positions[i];
            let ws = &doc.weights[i];
            let mut acc = [0.0f32; 3];
            for w in ws {
                let q = if insub[w.bone as usize] {
                    rot(p, pivot, axis, ang)
                } else {
                    p
                };
                acc = [
                    acc[0] + w.weight * q[0],
                    acc[1] + w.weight * q[1],
                    acc[2] + w.weight * q[2],
                ];
            }
            s0 = [s0[0] + p[0], s0[1] + p[1], s0[2] + p[2]];
            s1 = [s1[0] + acc[0], s1[1] + acc[1], s1[2] + acc[2]];
        }
        let inv = 1.0 / members.len() as f32;
        let cen0 = s0.map(|x| x * inv);
        let cen1 = s1.map(|x| x * inv);
        let achieved = signed_angle_deg(sub(cen0, pivot), sub(cen1, pivot), axis);
        let mut e = (achieved - target_deg).abs();
        if e > 180.0 {
            e = 360.0 - e;
        }
        Some(e)
    }
}

#[test]
fn a10_fullbody_articulation_source_relative_leg() {
    use fb::*;
    use torogao_phase3::doc::SkinWeight;
    let source = build_source();
    let out = run_chain();

    // (b) Exact-copy control: the source document read
    // through the output side of the comparison — a
    // transfer that reproduces the source exactly —
    // reads excess exactly 0.0 at every leg-target.
    let copied = source.clone();

    let mut failures: Vec<(&str, f32, f32, f32)> = Vec::new();
    let mut margins: Vec<(&str, f32, f32)> = Vec::new();
    for leg in &LEGS {
        let src_set = dominant_set(&source, leg);
        let out_set = dominant_set(&out, leg);
        let mut amplitude = 0.0f32;
        for (doc, set) in [(&source, &src_set), (&out, &out_set)] {
            for &t in &TARGETS {
                let full = dominant_error(doc, leg, t, set).expect("dominant set non-empty");
                for half in angular_halves(doc, leg, set) {
                    if let Some(h) = dominant_error(doc, leg, t, &half) {
                        amplitude = amplitude.max((h - full).abs());
                    }
                }
            }
        }
        let margin = (2.0 * amplitude).max(1.0);
        margins.push((leg.name, amplitude, margin));
        for &t in &TARGETS {
            let src_err = dominant_error(&source, leg, t, &src_set).expect("source reading");
            let out_err = dominant_error(&out, leg, t, &out_set).expect("output reading");
            let copy_err = dominant_error(&copied, leg, t, &src_set).expect("copy reading");
            assert_eq!(
                copy_err, src_err,
                "exact-copy excess must be exactly 0 ({} @ {t})",
                leg.name
            );
            let excess = out_err - src_err;
            eprintln!(
                "artic {:15} t={:+.0} src={:8.3} out={:8.3} excess={:+8.3} A={:.3} margin={:.3} abs_out_pass={}",
                leg.name,
                t,
                src_err,
                out_err,
                excess,
                amplitude,
                margin,
                out_err <= 2.0
            );
            if excess > margin {
                failures.push((leg.name, t, excess, margin));
            }
        }
    }
    eprintln!("artic failures under the re-derived leg: {failures:?}; margins: {margins:?}");

    // (a) Planted degrading transfer: three quarters
    // of every non-root bone's weight smeared onto
    // the ROOT bone (Hips) — the one bone outside
    // every measured joint's subtree. (A parent-smear
    // plant is absorbed by this fixture's own subtree
    // chains — Foot->Leg refills the knee's dominant
    // set faster than the smear drains it; measured:
    // a 0.75 parent-smear moves the knee's reading
    // only 0.073 -> 0.406. The root smear cannot be
    // refilled: weight that lands on Hips rotates
    // with no measured joint.) The leg must fail at
    // the planted joints, by excess or by the
    // dominant set collapsing outright.
    let mut smeared = out.clone();
    for ws in smeared.weights.iter_mut() {
        let mut acc: Vec<(u32, f32)> = Vec::new();
        for w in ws.iter() {
            if w.bone == HIPS {
                if let Some(e) = acc.iter_mut().find(|e| e.0 == HIPS) {
                    e.1 += w.weight;
                } else {
                    acc.push((HIPS, w.weight));
                }
            } else {
                for (b, part) in [(w.bone, w.weight * 0.25), (HIPS, w.weight * 0.75)] {
                    if let Some(e) = acc.iter_mut().find(|e| e.0 == b) {
                        e.1 += part;
                    } else {
                        acc.push((b, part));
                    }
                }
            }
        }
        *ws = acc
            .into_iter()
            .filter(|(_, w)| *w > 0.0)
            .map(|(bone, weight)| SkinWeight { bone, weight })
            .collect();
    }
    for (leg_name, t) in [
        ("elbow_left", 30.0f32),
        ("knee_left", 30.0f32),
        ("spine", 30.0f32),
    ] {
        let leg = LEGS.iter().find(|l| l.name == leg_name).unwrap();
        let src_set = dominant_set(&source, leg);
        let out_set = dominant_set(&out, leg);
        let sm_set = dominant_set(&smeared, leg);
        let src_err = dominant_error(&source, leg, t, &src_set).unwrap();
        let margin = margins.iter().find(|(n, _, _)| *n == leg_name).unwrap().2;
        match dominant_error(&smeared, leg, t, &sm_set) {
            Some(sm_err) => {
                let excess = sm_err - src_err;
                eprintln!(
                    "artic plant {leg_name} t={t:+.0} smeared={sm_err:.3} excess={excess:+.3} margin={margin:.3}"
                );
                assert!(
                    excess > margin,
                    "planted smear must fail the source-relative leg at {leg_name} @ {t}: excess {excess} vs margin {margin}"
                );
            }
            None => {
                eprintln!(
                    "artic plant {leg_name} t={t:+.0} dominant set collapsed {} -> {}",
                    out_set.len(),
                    sm_set.len()
                );
                assert!(
                    sm_set.len() * 4 < out_set.len(),
                    "planted smear at {leg_name}: dominant set neither readable nor collapsed"
                );
            }
        }
    }

    // (c) The honest verdict is pinned as measured:
    // PINNED_FAILURES -- none. The one genuine failure
    // this block originally pinned (spine @ -15,
    // excess +2.844 against margin 1.379, charged by
    // the 2026-12-26 re-derivation) was cured the same
    // day: relax now carries weights and donors
    // instead of re-deriving them from drifted
    // positions at every iteration (see relax_target),
    // and the spine reads excess -3.373 at -15 with
    // every leg-target inside its margin. The teeth
    // are the planted controls above and the
    // exact-copy control, which stand as designed.
    assert_eq!(
        failures.len(),
        0,
        "expected no leg-target to fail the source-relative leg; failures: {failures:?}; margins: {margins:?}"
    );
}
