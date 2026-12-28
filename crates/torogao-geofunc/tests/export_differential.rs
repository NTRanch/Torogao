//! Differential for the native export stage (G-DET-1R): pre-export dumps
//! captured from the deployed executor must reproduce the ground-truth
//! GLBs byte for byte.
//!
//! Always-on: the committed gear fixture. Extended: set GF1_DUMPS_DIR
//! (a directory of `<slug>.mesh.json` probe dumps) and GF1_EXPECTED_DIR
//! (a directory of `<slug>.glb` ground truths) to run the whole captured
//! corpus — the gf-1 seat gate uses this mode.

use std::path::{Path, PathBuf};

use torogao_geofunc::export::{export_glb, ExportMesh};

fn mesh_from_dump(path: &Path) -> (ExportMesh, String, String) {
    let text = std::fs::read_to_string(path).expect("read dump");
    let v: serde_json::Value = serde_json::from_str(&text).expect("parse dump");
    let obj = &v["objects"][0];
    let name = obj["name"].as_str().expect("object name").to_string();
    // Mesh data name: recorded by later dumps; in earlier dumps it equals
    // the object name (verified against the ground-truth GLBs).
    let data_name = obj["data_name"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| name.clone());
    let f3 = |a: &serde_json::Value| -> [f32; 3] {
        [
            a[0].as_f64().expect("x") as f32,
            a[1].as_f64().expect("y") as f32,
            a[2].as_f64().expect("z") as f32,
        ]
    };
    let mesh = ExportMesh {
        verts: obj["verts"].as_array().expect("verts").iter().map(&f3).collect(),
        polys: obj["polys"]
            .as_array()
            .expect("polys")
            .iter()
            .map(|p| {
                (
                    p["loop_start"].as_u64().expect("loop_start") as u32,
                    p["loop_total"].as_u64().expect("loop_total") as u32,
                )
            })
            .collect(),
        loops: obj["loops"]
            .as_array()
            .expect("loops")
            .iter()
            .map(|x| x.as_u64().expect("loop") as u32)
            .collect(),
        corner_normals: obj["corner_normals"]
            .as_array()
            .expect("corner_normals")
            .iter()
            .map(&f3)
            .collect(),
        uvs: obj["uvs"].as_array().map(|a| {
            a.iter()
                .map(|p| {
                    [
                        p[0].as_f64().expect("u") as f32,
                        p[1].as_f64().expect("v") as f32,
                    ]
                })
                .collect()
        }),
    };
    (mesh, name, data_name)
}

fn check(dump: &Path, expected_glb: &Path) {
    let (mesh, name, data_name) = mesh_from_dump(dump);
    let got = export_glb(&mesh, &name, &data_name).expect("export");
    if let Ok(dir) = std::env::var("GF1_WRITE_GOT") {
        let slug = dump.file_stem().expect("stem").to_string_lossy().into_owned();
        std::fs::write(PathBuf::from(dir).join(format!("{slug}.got.glb")), &got).expect("write got");
    }
    let want = std::fs::read(expected_glb).expect("read expected glb");
    assert_eq!(
        got.len(),
        want.len(),
        "length mismatch for {}",
        dump.display()
    );
    assert!(
        got == want,
        "GLB byte mismatch for {}",
        dump.display()
    );
}

#[test]
fn gear_fixture_byte_exact() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/export");
    check(&dir.join("gear.mesh.json"), &dir.join("gear.glb"));
}

#[test]
fn corpus_differential() {
    let (Ok(dumps), Ok(expected)) = (
        std::env::var("GF1_DUMPS_DIR"),
        std::env::var("GF1_EXPECTED_DIR"),
    ) else {
        eprintln!("GF1_DUMPS_DIR/GF1_EXPECTED_DIR unset: corpus differential skipped");
        return;
    };
    let dumps = PathBuf::from(dumps);
    let expected = PathBuf::from(expected);
    let mut slugs: Vec<String> = std::fs::read_dir(&dumps)
        .expect("read dumps dir")
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".mesh.json").map(str::to_string)
        })
        .collect();
    slugs.sort();
    assert!(!slugs.is_empty(), "no dumps found");
    let mut checked = 0;
    for slug in &slugs {
        let want = expected.join(format!("{slug}.glb"));
        if !want.exists() {
            eprintln!("no ground truth for {slug}: skipped");
            continue;
        }
        check(&dumps.join(format!("{slug}.mesh.json")), &want);
        checked += 1;
    }
    eprintln!("corpus differential: {checked} examples byte-exact");
}
