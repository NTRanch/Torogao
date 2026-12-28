//! Port of `tools/foundry/gate.py`: the factory-route gate.
//! Control build (canonical reference spec) + both reference
//! templates through convert -> build -> measure, 27 landmarks per
//! reference in two classes, conversion determinism asserted by
//! converting twice and comparing bytes.

use crate::foundry_build::{self, load_json_pub, save_json};
use crate::measure::{self, Stations};
use crate::pyjson::*;
use crate::template_to_spec;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const ABS_TOL: f64 = 0.015;
pub const LEN_TOL: f64 = 0.03;
pub const GIRTH_TOL: f64 = 0.05;
pub const FIXED_EPS_FRAC: f64 = 0.004;
pub const FIXED_EPS_M: f64 = 0.006;

/// landmark -> (class, kind), in Python `sorted(TABLE.items())`
/// order (alphabetical by landmark).
pub const TABLE: [(&str, &str, &str); 27] = [
    ("ankle_girth", "derived", "girth"),
    ("ankle_height", "fixed", "fixed"),
    ("bust_girth", "derived", "girth"),
    ("bust_y", "derived", "abs"),
    ("calf_girth", "derived", "girth"),
    ("crotch_y", "fixed", "fixed"),
    ("foot_height", "fixed", "fixed"),
    ("foot_len", "fixed", "fixed_m"),
    ("forearm_girth", "derived", "girth"),
    ("forearm_len", "derived", "len"),
    ("hand_len", "derived", "len"),
    ("head_height", "fixed", "fixed"),
    ("hip_breadth", "fixed", "fixed"),
    ("hip_girth", "derived", "girth"),
    ("hip_height", "fixed", "fixed"),
    ("hip_y", "derived", "abs"),
    ("knee_height", "fixed", "fixed"),
    ("neck_girth", "derived", "girth"),
    ("shank_len", "fixed", "fixed"),
    ("shoulder_breadth", "derived", "abs"),
    ("shoulder_height", "derived", "abs"),
    ("thigh_girth", "derived", "girth"),
    ("thigh_len", "fixed", "fixed"),
    ("upper_arm_girth", "derived", "girth"),
    ("upper_arm_len", "derived", "len"),
    ("waist_girth", "derived", "girth"),
    ("waist_y", "derived", "abs"),
];

const REFERENCES: [(&str, &str); 2] = [
    (
        "proportion-template-female.json",
        "deltas/template-female-165.json",
    ),
    (
        "proportion-template-male.json",
        "deltas/template-male-178.json",
    ),
];

pub fn expectations(template: &Value) -> BTreeMap<String, f64> {
    let r = &template["ratios"];
    let j = &template["joints"];
    let g = |k: &str| r[k].as_f64().unwrap();
    let mut e = BTreeMap::new();
    e.insert("head_height".into(), g("head_height"));
    e.insert("neck_girth".into(), g("neck_girth"));
    e.insert("shoulder_height".into(), g("shoulder_height"));
    e.insert(
        "shoulder_breadth".into(),
        2.0 * j["shoulder_L"][0].as_f64().unwrap().abs(),
    );
    e.insert("bust_y".into(), g("bust_station"));
    e.insert("bust_girth".into(), g("bust_girth"));
    e.insert("waist_y".into(), g("waist_station"));
    e.insert("waist_girth".into(), g("waist_girth"));
    e.insert("hip_y".into(), g("hip_station"));
    e.insert("hip_girth".into(), g("hip_girth"));
    e.insert("crotch_y".into(), g("crotch"));
    e.insert("hip_height".into(), g("hip_height"));
    e.insert(
        "hip_breadth".into(),
        2.0 * j["hip_L"][0].as_f64().unwrap().abs(),
    );
    e.insert("knee_height".into(), g("knee_height"));
    e.insert("ankle_height".into(), g("ankle_height"));
    e.insert("upper_arm_len".into(), g("upper_arm_len"));
    e.insert("forearm_len".into(), g("forearm_len"));
    e.insert("hand_len".into(), g("hand_len"));
    e.insert("upper_arm_girth".into(), g("upper_arm_girth"));
    e.insert("forearm_girth".into(), g("forearm_girth"));
    e.insert("thigh_len".into(), g("thigh_len"));
    e.insert("shank_len".into(), g("shank_len"));
    e.insert("thigh_girth".into(), g("thigh_girth"));
    e.insert("calf_girth".into(), g("calf_girth"));
    e.insert("ankle_girth".into(), g("ankle_girth"));
    e.insert(
        "foot_len".into(),
        template["foot"]["length"].as_f64().unwrap(),
    );
    e.insert(
        "foot_height".into(),
        template["foot"]["height"].as_f64().unwrap(),
    );
    e
}

pub fn stations_of(template: &Value) -> Stations {
    let r = &template["ratios"];
    let j = &template["joints"];
    Stations {
        bust: r["bust_station"].as_f64().unwrap(),
        waist: r["waist_station"].as_f64().unwrap(),
        hip: r["hip_station"].as_f64().unwrap(),
        neck: template["neck_band"]["z"].as_f64().unwrap(),
        hip_j: j["hip_L"][2].as_f64().unwrap(),
        knee_j: j["knee_L"][2].as_f64().unwrap(),
        ankle_j: j["ankle_L"][2].as_f64().unwrap(),
    }
}

pub fn check_row(kind: &str, measured: f64, expected: f64) -> (bool, f64) {
    match kind {
        "abs" => {
            let d = (measured - expected).abs();
            (d <= ABS_TOL, d)
        }
        "len" | "girth" => {
            let tol = if kind == "len" { LEN_TOL } else { GIRTH_TOL };
            let rel = if expected != 0.0 {
                (measured - expected).abs() / expected
            } else {
                9.9
            };
            (rel <= tol, rel)
        }
        "fixed" => {
            let d = (measured - expected).abs();
            (d <= FIXED_EPS_FRAC, d)
        }
        "fixed_m" => {
            let d = (measured - expected).abs();
            (d <= FIXED_EPS_M, d)
        }
        _ => unreachable!(),
    }
}

fn measured_value(m: &BTreeMap<String, f64>) -> Value {
    let pairs: Vec<(&str, Value)> = m.iter().map(|(k, v)| (k.as_str(), fnum(*v))).collect();
    obj(pairs)
}

pub fn run(outdir: &Path, blender: Option<&str>, foundry_dir: &Path) -> Result<i32, String> {
    std::fs::create_dir_all(outdir).map_err(|e| e.to_string())?;
    // ---- control
    let cdir = outdir.join("control");
    let rec = foundry_build::build(
        &foundry_dir.join("reference/prima_spec.json"),
        &cdir,
        blender,
        foundry_dir,
    )?;
    if rec["bones"].as_i64() != Some(54) {
        eprintln!("AssertionError: control bones != 54");
        return Ok(1);
    }
    let control_glb = cdir.join("prima.glb");
    let fem = load_json_pub(&foundry_dir.join(REFERENCES[0].0))?;
    let control_m = measure::measure(control_glb.to_str().unwrap(), 1.65, &stations_of(&fem))?;
    let mut references = serde_json::Map::new();
    let mut all_pass = true;
    for (tname, dname) in REFERENCES {
        let template = load_json_pub(&foundry_dir.join(tname))?;
        let delta = load_json_pub(&foundry_dir.join(dname))?;
        let char_name = delta["character"].as_str().unwrap().to_string();
        let lower = char_name.to_lowercase();
        let rdir: PathBuf = outdir.join(&lower);
        // determinism: convert twice, byte-compare
        let spec = template_to_spec::convert(&template, &delta);
        let blob = format!("{}\n", dumps(&spec));
        let spec2 = template_to_spec::convert(&template, &delta);
        let blob2 = format!("{}\n", dumps(&spec2));
        if blob != blob2 {
            eprintln!("AssertionError: converter not deterministic");
            return Ok(1);
        }
        std::fs::create_dir_all(&rdir).map_err(|e| e.to_string())?;
        let spec_path = rdir.join(format!("{}_spec.json", lower));
        std::fs::write(&spec_path, &blob).map_err(|e| e.to_string())?;
        let rec = foundry_build::build(&spec_path, &rdir, blender, foundry_dir)?;
        let glb = rdir.join(format!("{}.glb", lower));
        let m = measure::measure(
            glb.to_str().unwrap(),
            delta["stature_m"].as_f64().unwrap(),
            &stations_of(&template),
        )?;
        let exp = expectations(&template);
        let control_spec = load_json_pub(&foundry_dir.join("reference/prima_spec.json"))?;
        let rs_ratio = spec["radial_scale"].as_f64().unwrap()
            / control_spec
                .get("radial_scale")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0);
        let mut rows: Vec<Value> = Vec::new();
        for (name, cls, kind) in TABLE {
            let (expected, got) = if cls == "derived" {
                (exp[name], m[name])
            } else if kind == "fixed_m" {
                (control_m["foot_len_m"] * rs_ratio, m["foot_len_m"])
            } else {
                (control_m[name], m[name])
            };
            let (ok, dev) = check_row(kind, got, expected);
            all_pass = all_pass && ok;
            rows.push(obj(vec![
                ("landmark", strv(name)),
                ("class", strv(cls)),
                ("kind", strv(kind)),
                ("measured", fnum(round5(got))),
                ("expected", fnum(round5(expected))),
                ("deviation", fnum(round5(dev))),
                ("template_value", fnum(round5(exp[name]))),
                ("pass", Value::Bool(ok)),
            ]));
        }
        let ref_pass = rows.iter().all(|r| r["pass"].as_bool().unwrap_or(false));
        references.insert(
            char_name.clone(),
            obj(vec![
                ("build_record", rec),
                ("measured", measured_value(&m)),
                ("rows", arr(rows.clone())),
                ("pass", Value::Bool(ref_pass)),
            ]),
        );
        println!(
            "\n== {} (stature {:.2}) ==",
            char_name,
            delta["stature_m"].as_f64().unwrap()
        );
        for r in &rows {
            println!(
                "  {:<16} {:<8} meas {:.5}  exp {:.5}  dev {:.5}  {}",
                r["landmark"].as_str().unwrap(),
                r["class"].as_str().unwrap(),
                r["measured"].as_f64().unwrap(),
                r["expected"].as_f64().unwrap(),
                r["deviation"].as_f64().unwrap(),
                if r["pass"].as_bool().unwrap() {
                    "PASS"
                } else {
                    "FAIL"
                }
            );
        }
    }
    let verdict = if all_pass { "PASS" } else { "FAIL" };
    let result = obj(vec![
        (
            "control",
            obj(vec![
                ("build_record", rec),
                ("measured", measured_value(&control_m)),
            ]),
        ),
        ("references", Value::Object(references)),
        ("verdict", strv(verdict)),
    ]);
    save_json(&outdir.join("gate_result.json"), &result, false)?;
    println!("\nGATE: {}", verdict);
    Ok(if all_pass { 0 } else { 1 })
}
