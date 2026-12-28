//! Port of `tools/foundry/physics_gate.py`: verifies the spring
//! derivation against fixtures hand-computed from the Physics
//! Atelier mechanism census (geometry, motion across every preset
//! x profile, collision planning, helper-bone repaint, refusals,
//! resolution + determinism). Writes physics_gate_result.json into
//! --out and prints the table; exit 0 iff every row passes.

use crate::gate_tables::{GEOM_KEYS, MOTION_KEYS, geom_expected, motion_expected};
use crate::pyjson::*;
use crate::spring;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

const TOL: f64 = 1e-9;
const H: f64 = 16.0;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOL * 1.0f64.max(b.abs())
}

fn vec_close(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| close(*x, *y))
}

fn bone(name: &str, parent: Option<&str>, pos: [f64; 3], tail: [f64; 3]) -> Value {
    let mut pairs = vec![
        ("name", strv(name)),
        ("pos", farr(&pos)),
        ("tail", farr(&tail)),
    ];
    match parent {
        Some(p) => pairs.push(("parent", strv(p))),
        None => pairs.push(("parent", Value::Null)),
    }
    obj(pairs)
}

fn section(bones: Vec<Value>, parts: Option<Vec<Value>>, extra: Vec<(&str, Value)>) -> Value {
    let mut pairs = vec![
        ("format", strv("foundry-physics/1")),
        ("height", fnum(H)),
        ("bones", arr(bones)),
    ];
    if let Some(p) = parts {
        pairs.push(("parts", arr(p)));
    }
    pairs.extend(extra);
    obj(pairs)
}

fn two_bones(tail: [f64; 3]) -> Vec<Value> {
    vec![
        bone("親", None, [0.0, 11.0, 0.0], [0.0, 10.0, 0.0]),
        bone("テスト", Some("親"), [0.0, 10.0, 0.0], tail),
    ]
}

fn geom_bones(pos: [f64; 3], tail: [f64; 3]) -> Vec<Value> {
    vec![
        bone("親", None, [pos[0], pos[1] + 1.0, pos[2]], pos),
        bone("テスト", Some("親"), pos, tail),
    ]
}

fn part(bone_name: &str, preset: Option<&str>, profile: Option<Value>) -> Value {
    let mut pairs = vec![("bone", strv(bone_name))];
    if let Some(p) = preset {
        pairs.push(("preset", strv(p)));
    }
    if let Some(p) = profile {
        pairs.push(("profile", p));
    }
    obj(pairs)
}

struct Rows(Vec<Value>);
impl Rows {
    fn add(&mut self, name: &str, ok: bool, detail: &str) {
        self.0.push(obj(vec![
            ("name", strv(name)),
            ("pass", Value::Bool(ok)),
            ("detail", strv(detail)),
        ]));
    }
}

fn derive(s: &Value, profiles: &Value) -> Value {
    spring::derive_physics(s, profiles).expect("derivation succeeds")
}

fn check_geometry(rows: &mut Rows, profiles: &Value) {
    for gid in GEOM_KEYS {
        let g = geom_expected(gid).unwrap();
        let rec = derive(
            &section(
                geom_bones(g.pos, g.tail),
                Some(vec![part("テスト", Some("arm"), Some(strv("soft")))]),
                vec![],
            ),
            profiles,
        );
        let anchor = &rec["rigids"][0];
        let dynr = &rec["rigids"][1];
        let joint = &rec["joints"][0];
        let ok = vec_close(&vec_f64(&dynr["size"]), &g.size)
            && vec_close(&vec_f64(&dynr["pos"]), &g.cpos)
            && vec_close(&vec_f64(&dynr["rot"]), &g.rot)
            && vec_close(&vec_f64(&anchor["size"]), &g.anchor_size)
            && anchor["group"].as_i64() == Some(15)
            && dynr["group"].as_i64() == Some(14)
            && anchor["mask"].as_i64() == Some(65535)
            && dynr["mask"].as_i64() == Some(16384)
            && anchor["mode"].as_i64() == Some(0)
            && dynr["mode"].as_i64() == Some(2)
            && anchor["shape"].as_i64() == Some(0)
            && dynr["shape"].as_i64() == Some(2)
            && joint["a"] == anchor["index"]
            && joint["b"] == dynr["index"]
            && joint["type"].as_i64() == Some(0);
        rows.add(
            &format!("geometry/{}", gid),
            ok,
            &format!(
                "size={} pos={}",
                py_str(&dynr["size"]),
                py_str(&dynr["pos"])
            ),
        );
    }
}

fn check_motion(rows: &mut Rows, profiles: &Value) {
    for key in MOTION_KEYS {
        let exp = motion_expected(key).unwrap();
        let (preset, prof) = key.split_once('/').unwrap();
        let rec = derive(
            &section(
                two_bones([0.0, 9.0, 0.0]),
                Some(vec![part(
                    "テスト",
                    Some(preset),
                    Some(Value::from(prof.parse::<i64>().unwrap())),
                )]),
                vec![],
            ),
            profiles,
        );
        let dynr = &rec["rigids"][1];
        let joint = &rec["joints"][0];
        let neg = |xs: &[f64]| xs.iter().map(|v| -v).collect::<Vec<f64>>();
        let ok = close(as_f64(&dynr["mass"]), exp.mass)
            && close(as_f64(&dynr["damp"]), exp.damp)
            && close(as_f64(&dynr["adamp"]), exp.adamp)
            && vec_close(&vec_f64(&joint["hi"]), &exp.hi)
            && vec_close(&vec_f64(&joint["lo"]), &neg(&exp.hi))
            && vec_close(&vec_f64(&joint["ahi"]), &exp.ahi)
            && vec_close(&vec_f64(&joint["alo"]), &neg(&exp.ahi))
            && vec_close(&vec_f64(&joint["spring"]), &exp.spring)
            && vec_close(&vec_f64(&joint["aspring"]), &exp.aspring);
        rows.add(
            &format!("motion/{}", key),
            ok,
            &format!(
                "mass={} damp={} adamp={}",
                py_str(&dynr["mass"]),
                py_str(&dynr["damp"]),
                py_str(&dynr["adamp"])
            ),
        );
    }
}

fn existing(group: i64, mode: i64, mask: i64, en: &str, name: &str) -> Value {
    obj(vec![
        ("name", strv(name)),
        ("en", strv(en)),
        ("bone", strv("親")),
        ("group", Value::from(group)),
        ("mask", Value::from(mask)),
        ("shape", Value::from(0)),
        ("size", farr(&[0.1, 0.1, 0.1])),
        ("pos", farr(&[0.0, 11.0, 0.0])),
        ("rot", farr(&[0.0, 0.0, 0.0])),
        ("mass", fnum(0.0)),
        ("damp", fnum(0.5)),
        ("adamp", fnum(0.5)),
        ("bounce", fnum(0.0)),
        ("friction", fnum(0.5)),
        ("mode", Value::from(mode)),
    ])
}

fn check_collision(rows: &mut Rows, profiles: &Value) {
    let rec = derive(
        &section(
            two_bones([0.0, 9.0, 0.0]),
            Some(vec![part("テスト", Some("arm"), Some(strv("soft")))]),
            vec![(
                "existing_rigids",
                arr(vec![existing(14, 0, 0, "Existing", "既存")]),
            )],
        ),
        profiles,
    );
    let dynr = &rec["rigids"][1];
    rows.add(
        "collision/occupied-group",
        dynr["group"].as_i64() == Some(13)
            && dynr["mask"].as_i64() == Some(24576)
            && rec["rigids"][0]["group"].as_i64() == Some(15),
        &format!(
            "group={} mask={}",
            py_str(&dynr["group"]),
            py_str(&dynr["mask"])
        ),
    );
    let rec = derive(
        &section(
            two_bones([0.0, 9.0, 0.0]),
            Some(vec![part("テスト", Some("arm"), Some(strv("soft")))]),
            vec![(
                "existing_rigids",
                arr(vec![existing(14, 2, 16384, "PP Dynamic", "PP7")]),
            )],
        ),
        profiles,
    );
    let dynr = &rec["rigids"][1];
    rows.add(
        "collision/recycled-group",
        dynr["group"].as_i64() == Some(14) && dynr["mask"].as_i64() == Some(16384),
        &format!(
            "group={} mask={}",
            py_str(&dynr["group"]),
            py_str(&dynr["mask"])
        ),
    );
}

fn helper_bones() -> Vec<Value> {
    vec![
        {
            let mut b = bone("下半身", None, [0.0, 10.0, 0.0], [0.0, 9.0, 0.0]);
            b.as_object_mut()
                .unwrap()
                .insert("layer".into(), Value::from(0));
            b
        },
        bone("other", Some("下半身"), [0.0, 9.0, 0.0], [0.0, 8.0, 0.0]),
        bone("a", Some("下半身"), [1.0, 9.0, 0.0], [1.0, 8.0, 0.0]),
        bone("b", Some("下半身"), [-1.0, 9.0, 0.0], [-1.0, 8.0, 0.0]),
        bone("c", Some("下半身"), [0.0, 9.0, 1.0], [0.0, 8.0, 1.0]),
    ]
}

fn vtx(pos: [f64; 3], weights: Vec<(&str, f64)>, deform: &str, excluded: bool) -> Value {
    obj(vec![
        ("pos", farr(&pos)),
        (
            "weights",
            arr(weights
                .iter()
                .map(|(n, w)| arr(vec![strv(n), fnum(*w)]))
                .collect()),
        ),
        ("deform", strv(deform)),
        ("excluded", Value::Bool(excluded)),
    ])
}

/// vertex -> bone -> {weight-name: w}
fn patches_by_vertex(rec: &Value) -> BTreeMap<i64, BTreeMap<String, BTreeMap<String, f64>>> {
    let mut out: BTreeMap<i64, BTreeMap<String, BTreeMap<String, f64>>> = BTreeMap::new();
    for p in rec["weight_patches"].as_array().unwrap() {
        let v = p["vertex"].as_i64().unwrap();
        let bone_name = p["bone"].as_str().unwrap().to_string();
        let mut wmap = BTreeMap::new();
        for pair in p["weights"].as_array().unwrap() {
            wmap.insert(
                pair[0].as_str().unwrap().to_string(),
                pair[1].as_f64().unwrap(),
            );
        }
        out.entry(v).or_default().insert(bone_name, wmap);
    }
    out
}

fn check_helper(rows: &mut Rows, profiles: &Value) {
    let aux = "補助_テスト_5";
    let verts = vec![
        vtx(
            [0.0, 10.0, 0.0],
            vec![("下半身", 0.8), ("other", 0.2)],
            "BDEF",
            false,
        ),
        vtx([1.0, 10.0, 0.0], vec![("下半身", 1.0)], "BDEF", false),
        vtx([0.0, 10.0, 0.0], vec![("下半身", 1.0)], "SDEF", false),
        vtx([0.0, 10.0, 0.0], vec![("other", 1.0)], "BDEF", false),
        vtx([3.0, 10.0, 0.0], vec![("下半身", 1.0)], "BDEF", false),
        vtx(
            [0.5, 10.0, 0.0],
            vec![("下半身", 0.5), ("a", 0.2), ("b", 0.2), ("c", 0.1)],
            "BDEF",
            false,
        ),
        vtx([-1.0, 10.0, 0.0], vec![("下半身", 1.0)], "BDEF", false),
        vtx([0.0, 10.0, 0.0], vec![("下半身", 1.0)], "BDEF", true),
        vtx([0.0, 11.0, 0.0], vec![("下半身", 1.0)], "BDEF", false),
    ];
    let rec = derive(
        &section(
            helper_bones(),
            Some(vec![]),
            vec![
                ("vertices", arr(verts)),
                (
                    "helper_bones",
                    arr(vec![obj(vec![
                        ("parent_bone", strv("下半身")),
                        ("label", strv("テスト")),
                        ("center", farr(&[0.0, 10.0, 0.0])),
                        ("radius", fnum(2.0)),
                        ("strength", fnum(0.55)),
                    ])]),
                ),
            ],
        ),
        profiles,
    );
    let bone0 = &rec["bones_added"][0];
    let pbv = patches_by_vertex(&rec);
    let keys: Vec<i64> = pbv.keys().cloned().collect();
    let exp0: BTreeMap<&str, f64> = [("下半身", 0.36), ("other", 0.2), (aux, 0.44)]
        .into_iter()
        .collect();
    let exp1: BTreeMap<&str, f64> = [("下半身", 0.690625), (aux, 0.309375)]
        .into_iter()
        .collect();
    let mut ok = bone0["name"].as_str() == Some(aux)
        && bone0["parent"].as_i64() == Some(0)
        && vec_f64(&bone0["tail_off"]) == vec![0.0, -0.86, 0.0]
        && bone0["flags"].as_i64() == Some(30)
        && keys == vec![0, 1, 6, 8];
    for (v, exp) in [(0i64, &exp0), (1, &exp1), (6, &exp1), (8, &exp1)] {
        let w = &pbv[&v][aux];
        ok = ok && close(w[aux], exp[aux]) && close(w["下半身"], exp["下半身"]);
    }
    ok = ok && close(pbv[&0][aux]["other"], 0.2);
    rows.add(
        "helper/repaint+protections",
        ok,
        &format!(
            "patched={}",
            py_str(&arr(keys.iter().map(|k| Value::from(*k)).collect()))
        ),
    );

    // full transfer
    let bones2: Vec<Value> = helper_bones()[..2].to_vec();
    let aux2 = "補助_フル_2";
    let verts2: Vec<Value> = (0..4)
        .map(|_| {
            vtx(
                [0.0, 10.0, 0.0],
                vec![("下半身", 0.5), ("other", 0.5)],
                "BDEF",
                false,
            )
        })
        .collect();
    let rec = derive(
        &section(
            bones2.clone(),
            Some(vec![]),
            vec![
                ("vertices", arr(verts2)),
                (
                    "helper_bones",
                    arr(vec![obj(vec![
                        ("parent_bone", strv("下半身")),
                        ("label", strv("フル")),
                        ("center", farr(&[0.0, 10.0, 0.0])),
                        ("radius", fnum(2.0)),
                        ("strength", fnum(1.0)),
                    ])]),
                ),
            ],
        ),
        profiles,
    );
    let pbv = patches_by_vertex(&rec);
    let expect_map: BTreeMap<String, f64> = [("other".to_string(), 0.5), (aux2.to_string(), 0.5)]
        .into_iter()
        .collect();
    let ok = pbv.len() == 4 && pbv.values().all(|m| m[aux2] == expect_map);
    rows.add(
        "helper/full-transfer",
        ok,
        &format!("patches={}", pbv.len()),
    );

    // mirror
    let aux_o = "補助_ミラー_2";
    let aux_m = "補助_ミラー_3";
    let mk = |x: f64, y: f64| vtx([x, y, 0.0], vec![("下半身", 1.0)], "BDEF", false);
    let verts3 = vec![
        mk(1.0, 10.0),
        mk(0.5, 10.0),
        mk(1.0, 11.0),
        mk(1.0, 9.0),
        mk(-1.0, 10.0),
        mk(-0.5, 10.0),
        mk(-1.0, 11.0),
        mk(-1.0, 9.0),
    ];
    let rec = derive(
        &section(
            bones2,
            Some(vec![]),
            vec![
                ("vertices", arr(verts3)),
                (
                    "helper_bones",
                    arr(vec![obj(vec![
                        ("parent_bone", strv("下半身")),
                        ("label", strv("ミラー")),
                        ("center", farr(&[1.0, 10.0, 0.0])),
                        ("radius", fnum(2.0)),
                        ("strength", fnum(0.55)),
                        ("mirror", obj(vec![("seam_x", Value::from(0))])),
                    ])]),
                ),
            ],
        ),
        profiles,
    );
    let names: Vec<&str> = rec["bones_added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect();
    let pbv = patches_by_vertex(&rec);
    let ok = names == vec![aux_o, aux_m]
        && vec_f64(&rec["bones_added"][1]["pos"]) == vec![-1.0, 10.0, 0.0]
        && close(pbv[&0][aux_o][aux_o], 0.55)
        && close(pbv[&4][aux_m][aux_m], 0.55)
        && !pbv[&0].contains_key(aux_m)
        && !pbv[&4].contains_key(aux_o)
        && close(pbv[&5][aux_o][aux_o], 0.1052734375)
        && close(pbv[&5][aux_m][aux_m], 0.4833984375);
    rows.add(
        "helper/mirror",
        ok,
        &format!(
            "bones={}",
            py_str(&arr(names.iter().map(|n| strv(n)).collect()))
        ),
    );
}

fn expect_refusal(rows: &mut Rows, profiles: &Value, name: &str, s: &Value) {
    match spring::derive_physics(s, profiles) {
        Err(_) => rows.add(&format!("refusal/{}", name), true, ""),
        Ok(_) => rows.add(&format!("refusal/{}", name), false, "no ValueError raised"),
    }
}

fn check_refusals(rows: &mut Rows, profiles: &Value) {
    expect_refusal(
        rows,
        profiles,
        "parentless-part",
        &section(
            two_bones([0.0, 9.0, 0.0]),
            Some(vec![part("親", Some("arm"), None)]),
            vec![],
        ),
    );
    expect_refusal(
        rows,
        profiles,
        "duplicate-dynamic",
        &section(
            two_bones([0.0, 9.0, 0.0]),
            Some(vec![
                part("テスト", Some("arm"), None),
                part("テスト", Some("arm"), None),
            ]),
            vec![],
        ),
    );
    expect_refusal(
        rows,
        profiles,
        "unknown-profile",
        &section(
            two_bones([0.0, 9.0, 0.0]),
            Some(vec![part("テスト", Some("arm"), Some(strv("loud")))]),
            vec![],
        ),
    );
    expect_refusal(
        rows,
        profiles,
        "unknown-preset",
        &section(
            two_bones([0.0, 9.0, 0.0]),
            Some(vec![part("テスト", Some("tail"), None)]),
            vec![],
        ),
    );
    expect_refusal(
        rows,
        profiles,
        "unmatched-bone",
        &section(
            two_bones([0.0, 9.0, 0.0]),
            Some(vec![part("テスト", None, None)]),
            vec![],
        ),
    );
    let bones2: Vec<Value> = helper_bones()[..2].to_vec();
    let verts: Vec<Value> = (0..4)
        .map(|_| vtx([0.0, 10.0, 0.0], vec![("下半身", 1.0)], "BDEF", false))
        .collect();
    let helper_section = |radius: f64, strength: f64, verts: Vec<Value>| {
        section(
            bones2.clone(),
            Some(vec![]),
            vec![
                ("vertices", arr(verts)),
                (
                    "helper_bones",
                    arr(vec![obj(vec![
                        ("parent_bone", strv("下半身")),
                        ("label", strv("x")),
                        ("center", farr(&[0.0, 10.0, 0.0])),
                        ("radius", fnum(radius)),
                        ("strength", fnum(strength)),
                    ])]),
                ),
            ],
        )
    };
    expect_refusal(
        rows,
        profiles,
        "helper-radius",
        &helper_section(0.1, 0.55, verts.clone()),
    );
    expect_refusal(
        rows,
        profiles,
        "helper-strength",
        &helper_section(2.0, 0.02, verts.clone()),
    );
    expect_refusal(
        rows,
        profiles,
        "helper-too-few",
        &helper_section(2.0, 0.55, verts[..3].to_vec()),
    );
}

fn check_resolution_determinism(rows: &mut Rows, profiles: &Value) {
    let ok = spring::match_preset(profiles, "左腕").as_deref() == Some("arm")
        && spring::match_preset(profiles, "左太もも").as_deref() == Some("thigh")
        && spring::match_preset(profiles, "お腹").as_deref() == Some("belly")
        && spring::match_preset(profiles, "左尻").as_deref() == Some("hip_left")
        && spring::match_preset(profiles, "右尻").as_deref() == Some("hip_right")
        && spring::match_preset(profiles, "下半身").as_deref() == Some("hip")
        && spring::resolve_profile(profiles, None).unwrap()["id"].as_str() == Some("standard");
    rows.add("resolution/preset-matching", ok, "");
    let bones = vec![
        bone("下半身", None, [0.0, 10.0, 0.0], [0.0, 9.0, 0.0]),
        bone("左尻", Some("下半身"), [0.5, 10.0, 0.0], [0.5, 9.0, 0.0]),
    ];
    let rec = derive(
        &section(bones, Some(vec![part("左尻", None, None)]), vec![]),
        profiles,
    );
    let dynr = &rec["rigids"][1];
    rows.add(
        "resolution/hip-side-variant",
        dynr["name"].as_str() == Some("左尻 / 左尻")
            && close(
                as_f64(&dynr["mass"]),
                motion_expected("hip/2").unwrap().mass,
            ),
        &format!(
            "name={} mass={}",
            py_str(&dynr["name"]),
            py_str(&dynr["mass"])
        ),
    );
    // determinism over a combined section
    let combo = section(
        helper_bones(),
        Some(vec![
            part("a", Some("arm"), Some(strv("standard"))),
            part("b", Some("thigh"), Some(strv("very_soft"))),
        ]),
        vec![
            (
                "vertices",
                arr(vec![
                    vtx(
                        [0.0, 10.0, 0.0],
                        vec![("下半身", 0.8), ("other", 0.2)],
                        "BDEF",
                        false,
                    ),
                    vtx([1.0, 10.0, 0.0], vec![("下半身", 1.0)], "BDEF", false),
                    vtx([-1.0, 10.0, 0.0], vec![("下半身", 1.0)], "BDEF", false),
                    vtx([0.0, 11.0, 0.0], vec![("下半身", 1.0)], "BDEF", false),
                ]),
            ),
            (
                "helper_bones",
                arr(vec![obj(vec![
                    ("parent_bone", strv("下半身")),
                    ("label", strv("テスト")),
                    ("center", farr(&[0.0, 10.0, 0.0])),
                    ("radius", fnum(2.0)),
                    ("strength", fnum(0.55)),
                ])]),
            ),
        ],
    );
    let r1 = derive(&combo, profiles);
    let r2 = derive(&combo, profiles);
    let (b1, b2) = (dumps(&r1), dumps(&r2));
    rows.add(
        "determinism/byte-identical",
        b1 == b2,
        &format!(
            "{} rigids, {} joints, {} patches",
            r1["rigids"].as_array().unwrap().len(),
            r1["joints"].as_array().unwrap().len(),
            r1["weight_patches"].as_array().unwrap().len()
        ),
    );
}

/// Run every check and return the gate's rows (also the crate's
/// regression test surface).
pub fn collect_rows() -> Vec<Value> {
    let profiles = spring::load_profiles();
    let mut rows = Rows(Vec::new());
    check_geometry(&mut rows, &profiles);
    check_motion(&mut rows, &profiles);
    check_collision(&mut rows, &profiles);
    check_helper(&mut rows, &profiles);
    check_refusals(&mut rows, &profiles);
    check_resolution_determinism(&mut rows, &profiles);
    rows.0
}

pub fn run(outdir: &Path) -> Result<i32, String> {
    let rows = Rows(collect_rows());
    std::fs::create_dir_all(outdir).map_err(|e| e.to_string())?;
    let total = rows.0.len();
    let passed = rows
        .0
        .iter()
        .filter(|r| r["pass"].as_bool().unwrap_or(false))
        .count();
    let result = obj(vec![
        ("format", strv("foundry-physics-gate/1")),
        ("pass", Value::Bool(passed == total)),
        ("passed", Value::from(passed as i64)),
        ("total", Value::from(total as i64)),
        ("rows", arr(rows.0.clone())),
    ]);
    crate::foundry_build::save_json(&outdir.join("physics_gate_result.json"), &result, true)?;
    for r in &rows.0 {
        println!(
            "{} {:<34} {}",
            if r["pass"].as_bool().unwrap() {
                "PASS"
            } else {
                "FAIL"
            },
            r["name"].as_str().unwrap(),
            r["detail"].as_str().unwrap()
        );
    }
    println!("physics_gate: {}/{}", passed, total);
    Ok(if passed == total { 0 } else { 1 })
}
