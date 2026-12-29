//! Proving-gate tests on synthetic specimens: the compile
//! gates, the twin-run byte-identity gate, and the
//! adversarial split (mutated source hash, completion on an
//! identity layer, routed region intersecting an identity
//! zone, unclaimed-pixel hole, mesh vertex cap, hosted packet
//! missing its consent record, ingest discarding outside-mask
//! changes). The anchor proving gate runs the same code
//! against the keeper portrait from the lane record.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use torogao_layerdecomp::completion::{Route, plan_completion};
use torogao_layerdecomp::export::export_package;
use torogao_layerdecomp::import::import_layersplit;
use torogao_layerdecomp::package::compile_package;
use torogao_layerdecomp::sha256_hex;
use torogao_layerdecomp::spec::DecompSpec;

const W: u32 = 96;
const H: u32 = 80;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "torogao-layerdecomp-gate-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// A synthetic still: distinct flat colours per region so
/// fidelity failures are visible in counts.
fn synthetic_source() -> RgbaImage {
    let mut img = RgbaImage::new(W, H);
    for y in 0..H {
        for x in 0..W {
            let px = if y < 30 {
                Rgba([40, 40, 90, 255]) // backdrop top
            } else if y < 62 {
                Rgba([120, 60, 40, 255]) // torso band
            } else {
                Rgba([30, 90, 50, 255]) // lower band
            };
            img.put_pixel(x, y, px);
        }
    }
    // Face disc.
    for y in 0..H {
        for x in 0..W {
            let dx = f64::from(x) - 48.0;
            let dy = f64::from(y) - 22.0;
            if dx * dx + dy * dy <= 13.0 * 13.0 {
                img.put_pixel(x, y, Rgba([230, 190, 160, 255]));
            }
        }
    }
    img
}

fn write_source(dir: &Path) -> (PathBuf, String) {
    let path = dir.join("still.png");
    synthetic_source().save(&path).expect("save source");
    let bytes = std::fs::read(&path).expect("read source");
    (path, sha256_hex(&bytes))
}

fn spec_json(sha: &str) -> String {
    json!({
        "format": "estate-layer-decomp/1",
        "source": {"path": "still.png", "sha256": sha, "width": W, "height": H},
        "identity_zones": [
            {"name": "face_zone", "shapes": [
                {"kind": "circle", "op": "add", "cx": 48.0, "cy": 22.0, "r": 16.0}
            ]}
        ],
        "ignore": [],
        "completion": {"max_travel_px": 24, "exclusion_dilation_px": 4},
        "layers": [
            {"id": "plate", "group": "background", "class": "plate",
             "footprint": [{"kind": "rect", "op": "add", "x": 0.0, "y": 0.0, "w": 96.0, "h": 80.0}],
             "completion": "none", "mesh": {"cell_px": 32, "pivot": [48.0, 40.0]}},
            {"id": "torso", "group": "body", "class": "standard",
             "footprint": [{"kind": "rect", "op": "add", "x": 8.0, "y": 40.0, "w": 80.0, "h": 40.0}],
             "completion": "extend", "margin_px": 6, "mesh": {"cell_px": 24, "pivot": [48.0, 60.0]}},
            {"id": "apron", "group": "outfit", "class": "standard",
             "footprint": [{"kind": "rect", "op": "add", "x": 30.0, "y": 44.0, "w": 36.0, "h": 28.0}],
             "completion": "none", "mesh": {"cell_px": 24, "pivot": [48.0, 58.0]}},
            {"id": "scarf", "group": "outfit", "class": "standard",
             "footprint": [{"kind": "rect", "op": "add", "x": 20.0, "y": 52.0, "w": 56.0, "h": 16.0}],
             "completion": "routed", "margin_px": 4,
             "prompt": "continue the woven scarf pattern, same weave and palette",
             "mesh": {"cell_px": 24, "pivot": [48.0, 60.0]}},
            {"id": "belt", "group": "outfit", "class": "standard",
             "footprint": [{"kind": "rect", "op": "add", "x": 16.0, "y": 48.0, "w": 64.0, "h": 8.0}],
             "completion": "extend", "margin_px": 3, "mesh": {"cell_px": 24, "pivot": [48.0, 52.0]}},
            {"id": "face", "group": "head", "class": "identity",
             "footprint": [{"kind": "circle", "op": "add", "cx": 48.0, "cy": 22.0, "r": 13.0}],
             "completion": "none", "mesh": {"cell_px": 12, "pivot": [48.0, 22.0]}},
            {"id": "hair", "group": "head", "class": "identity",
             "footprint": [{"kind": "polygon", "op": "add", "points": [[28.0, 2.0], [68.0, 2.0], [70.0, 20.0], [26.0, 20.0]]}],
             "completion": "none", "mesh": {"cell_px": 16, "pivot": [48.0, 10.0]}}
        ]
    })
    .to_string()
}

fn write_spec(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("spec.json");
    std::fs::write(&path, text).expect("write spec");
    path
}

fn hash_tree(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).expect("read dir") {
            let entry = entry.expect("entry");
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path
                    .strip_prefix(dir)
                    .expect("strip")
                    .to_string_lossy()
                    .into_owned();
                out.insert(rel, sha256_hex(&std::fs::read(&path).expect("read file")));
            }
        }
    }
    out
}

#[test]
fn compile_gates_pass_and_twin_run_is_byte_identical() {
    let dir = temp_dir("compile");
    let (_src, sha) = write_source(&dir);
    let spec = write_spec(&dir, &spec_json(&sha));
    let out1 = dir.join("one.layerset");
    let report = compile_package(&spec, &out1).expect("compile must pass its gates");
    assert_eq!(report["pass"], json!(true), "report: {report}");
    assert_eq!(report["gates"]["recomposite"]["unclaimed_px"], json!(0));
    assert_eq!(
        report["gates"]["source_fidelity"]["mismatched_px"],
        json!(0)
    );
    assert_eq!(
        report["gates"]["completion_confinement"]["identity_zone_completed_px"],
        json!(0)
    );
    let out2 = dir.join("two.layerset");
    compile_package(&spec, &out2).expect("second compile");
    assert_eq!(
        hash_tree(&out1),
        hash_tree(&out2),
        "twin runs must be byte-identical"
    );
}

#[test]
fn adversarial_mutated_source_hash_is_refused() {
    let dir = temp_dir("hash");
    let (_src, _sha) = write_source(&dir);
    let spec = write_spec(&dir, &spec_json(&"0".repeat(64)));
    let err = compile_package(&spec, &dir.join("x.layerset")).expect_err("must refuse");
    assert!(err.0.starts_with("SOURCE_HASH_MISMATCH"), "got: {}", err.0);
}

#[test]
fn adversarial_completion_on_identity_is_refused() {
    let dir = temp_dir("ident");
    let (_src, sha) = write_source(&dir);
    let mut value: Value = serde_json::from_str(&spec_json(&sha)).expect("parse");
    value["layers"][5]["completion"] = json!("routed");
    value["layers"][5]["prompt"] = json!("complete the face");
    let spec = write_spec(&dir, &value.to_string());
    let parsed = DecompSpec::load(&spec).expect("parse");
    let err = parsed.validate().expect_err("must refuse");
    assert!(
        err.0.starts_with("COMPLETION_ON_IDENTITY"),
        "got: {}",
        err.0
    );
}

#[test]
fn adversarial_routed_region_over_identity_zone_is_refused() {
    let dir = temp_dir("zone");
    let (_src, sha) = write_source(&dir);
    let mut value: Value = serde_json::from_str(&spec_json(&sha)).expect("parse");
    // Move the scarf up under the face: its completion region
    // now intersects the face zone / identity footprint.
    value["layers"][3]["footprint"] = json!([
        {"kind": "rect", "op": "add", "x": 30.0, "y": 18.0, "w": 36.0, "h": 14.0}
    ]);
    let spec = write_spec(&dir, &value.to_string());
    let err = compile_package(&spec, &dir.join("x.layerset")).expect_err("must refuse");
    assert!(
        err.0.starts_with("COMPLETION_INTERSECTS_IDENTITY_ZONE"),
        "got: {}",
        err.0
    );
}

#[test]
fn adversarial_unclaimed_hole_fails_with_census() {
    let dir = temp_dir("hole");
    let (_src, sha) = write_source(&dir);
    let mut value: Value = serde_json::from_str(&spec_json(&sha)).expect("parse");
    // Remove the plate: most of the canvas is now unclaimed.
    value["layers"].as_array_mut().expect("layers").remove(0);
    let spec = write_spec(&dir, &value.to_string());
    let err = compile_package(&spec, &dir.join("x.layerset")).expect_err("must refuse");
    assert!(err.0.starts_with("GATE_FAILED"), "got: {}", err.0);
    assert!(
        err.0.contains("unclaimed_px"),
        "census in refusal: {}",
        err.0
    );
}

#[test]
fn adversarial_mesh_vertex_cap_names_minimum_cell() {
    // A 400x400 layer at cell_px 1 makes 401x401 vertices,
    // over the 32,767 cap: build_mesh must refuse by name and
    // name the minimum cell that fits.
    let layer = torogao_layerdecomp::spec::LayerSpec {
        id: "huge".to_string(),
        group: "g".to_string(),
        class: torogao_layerdecomp::spec::LayerClass::Standard,
        footprint: vec![torogao_layerdecomp::spec::Shape::Rect {
            op: torogao_layerdecomp::spec::Op::Add,
            x: 0.0,
            y: 0.0,
            w: 400.0,
            h: 400.0,
        }],
        alpha: None,
        observed_override: None,
        completion: torogao_layerdecomp::spec::CompletionPolicy::None,
        margin_px: 0,
        swap_set: None,
        mesh: torogao_layerdecomp::spec::MeshSpec {
            cell_px: 1,
            pivot: [200.0, 200.0],
        },
        prompt: None,
    };
    let placement = torogao_layerdecomp::package::Placement {
        page: 0,
        x: 0,
        y: 0,
    };
    let err =
        torogao_layerdecomp::package::build_mesh(&layer, [0, 0, 400, 400], &placement, 512, 512)
            .expect_err("must refuse");
    assert!(err.0.starts_with("MESH_VERTEX_CAP"), "got: {}", err.0);
    assert!(err.0.contains("minimum cell_px is"), "got: {}", err.0);
    let min = torogao_layerdecomp::package::min_cell_for_cap([0, 0, 1024, 1024], 32_767);
    assert!(min > 1, "1024x1024 needs a coarser cell than 1, got {min}");
}

#[test]
fn hosted_packet_without_consent_is_refused() {
    let dir = temp_dir("hosted");
    let (src, sha) = write_source(&dir);
    let spec = write_spec(&dir, &spec_json(&sha));
    let out = dir.join("p.layerset");
    compile_package(&spec, &out).expect("compile");
    let err = plan_completion(&out, &src, Route::Hosted, None, None).expect_err("must refuse");
    assert!(
        err.0.starts_with("HOSTED_PACKET_INCOMPLETE"),
        "got: {}",
        err.0
    );
    let err = plan_completion(&out, &src, Route::Hosted, Some("local route down"), None)
        .expect_err("must refuse");
    assert!(
        err.0.starts_with("HOSTED_PACKET_INCOMPLETE"),
        "got: {}",
        err.0
    );
}

#[test]
fn local_route_unavailable_is_reported_not_fallen_back() {
    let dir = temp_dir("unavail");
    let (src, sha) = write_source(&dir);
    let spec = write_spec(&dir, &spec_json(&sha));
    let out = dir.join("p.layerset");
    compile_package(&spec, &out).expect("compile");
    // Point the probe at a path that does not exist: the
    // stage must report the route unavailable. (If the estate
    // driver happens to be provisioned on this machine the
    // env override still wins, per the adapter contract.)
    let bin = env!("CARGO_BIN_EXE_torogao-layerdecomp");
    let output = Command::new(bin)
        .args([
            "plan-completion",
            "--package",
            out.to_str().expect("utf8"),
            "--source",
            src.to_str().expect("utf8"),
        ])
        .env("LAYERDECOMP_QWEN_DRIVER", "/nonexistent/edit-local.py")
        .output()
        .expect("run bin");
    assert!(!output.status.success(), "plan must refuse");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("COMPLETION_ROUTE_UNAVAILABLE"),
        "stderr: {stderr}"
    );
}

#[test]
fn ingest_takes_only_mask_pixels_and_counts_the_discard() {
    let dir = temp_dir("ingest");
    let (src, sha) = write_source(&dir);
    let spec = write_spec(&dir, &spec_json(&sha));
    let out = dir.join("p.layerset");
    compile_package(&spec, &out).expect("compile");

    // Provision a dummy local driver so the plan stage runs.
    let driver = dir.join("edit-local.py");
    std::fs::write(&driver, "# dummy driver for the gate\n").expect("write driver");
    let bin = env!("CARGO_BIN_EXE_torogao-layerdecomp");
    let plan = Command::new(bin)
        .args([
            "plan-completion",
            "--package",
            out.to_str().expect("utf8"),
            "--source",
            src.to_str().expect("utf8"),
        ])
        .env("LAYERDECOMP_QWEN_DRIVER", &driver)
        .output()
        .expect("run plan");
    assert!(
        plan.status.success(),
        "plan failed: {}",
        String::from_utf8_lossy(&plan.stderr)
    );
    let plan_json: Value = serde_json::from_slice(&plan.stdout).expect("plan json");
    assert_eq!(plan_json["route_status"], json!("provisioned"));

    // Craft a return: the source with the scarf band painted
    // red and a corner block painted blue (outside any mask).
    let mut returned = synthetic_source();
    for y in 48..68 {
        for x in 16..80 {
            returned.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    for y in 0..10 {
        for x in 0..10 {
            returned.put_pixel(x, y, Rgba([0, 0, 255, 255]));
        }
    }
    let return_path = dir.join("return.png");
    returned.save(&return_path).expect("save return");

    let ingest = Command::new(bin)
        .args([
            "ingest-completion",
            "--package",
            out.to_str().expect("utf8"),
            "--source",
            src.to_str().expect("utf8"),
            "--layer",
            "scarf",
            "--return",
            return_path.to_str().expect("utf8"),
        ])
        .output()
        .expect("run ingest");
    assert!(
        ingest.status.success(),
        "ingest failed: {}",
        String::from_utf8_lossy(&ingest.stderr)
    );
    let receipt: Value = serde_json::from_slice(&ingest.stdout).expect("receipt json");
    assert!(
        receipt["taken_px"].as_u64().unwrap_or(0) > 0,
        "some mask pixels taken: {receipt}"
    );
    assert!(
        receipt["discarded_outside_mask_px"].as_u64().unwrap_or(0) > 0,
        "outside-mask changes counted as discarded: {receipt}"
    );
    // The corner block must NOT have entered any layer: the
    // composite still equals the source there.
    let composite = image::open(out.join("composite.png"))
        .expect("open composite")
        .to_rgba8();
    assert_eq!(composite.get_pixel(2, 2), &Rgba([40, 40, 90, 255]));
}

#[test]
fn export_emits_a_consumer_valid_spec() {
    let dir = temp_dir("export");
    let (_src, sha) = write_source(&dir);
    let spec = write_spec(&dir, &spec_json(&sha));
    let out = dir.join("p.layerset");
    compile_package(&spec, &out).expect("compile");
    let export_dir = dir.join("model");
    let summary = export_package(&out, &export_dir, "synthetic", 100.0).expect("export");
    assert_eq!(summary["drawables"], json!(7));
    let spec_text = std::fs::read_to_string(export_dir.join("synthetic.json")).expect("spec file");
    let value: Value = serde_json::from_str(&spec_text).expect("spec parses");
    assert!(value.get("deformers").is_none(), "deformers must be absent");
    let drawable = &value["drawables"][0];
    assert_eq!(
        drawable["keyforms"][0]["positions"]
            .as_array()
            .map(Vec::len),
        drawable["uvs"].as_array().map(Vec::len),
        "keyform positions length must equal uvs length"
    );
    // The plate's first vertex is source pixel (0, 0): model
    // position ((0 - 48) / 100, (40 - 0) / 100) = (-0.48, 0.4).
    let positions = drawable["keyforms"][0]["positions"]
        .as_array()
        .expect("positions");
    assert!((positions[0].as_f64().unwrap() - -0.48).abs() < 1e-6);
    assert!((positions[1].as_f64().unwrap() - 0.4).abs() < 1e-6);
    assert!(
        export_dir.join("atlas-0.png").is_file(),
        "atlas placed beside the spec"
    );
}

#[test]
fn import_layersplit_drafts_an_authorable_spec() {
    let dir = temp_dir("import");
    let (src, sha) = write_source(&dir);
    // Two layersplit layers: face (identity by name) and
    // skirt (standard), RGBA PNGs whose alpha is the mask.
    let mut face = RgbaImage::new(W, H);
    let mut skirt = RgbaImage::new(W, H);
    for y in 0..H {
        for x in 0..W {
            let dx = f64::from(x) - 48.0;
            let dy = f64::from(y) - 22.0;
            if dx * dx + dy * dy <= 13.0 * 13.0 {
                face.put_pixel(x, y, Rgba([230, 190, 160, 255]));
            }
            if y >= 52 {
                skirt.put_pixel(x, y, Rgba([90, 30, 60, 255]));
            }
        }
    }
    face.save(dir.join("face.png")).expect("save face");
    skirt.save(dir.join("skirt.png")).expect("save skirt");
    let face_sha = sha256_hex(&std::fs::read(dir.join("face.png")).expect("read"));
    let skirt_sha = sha256_hex(&std::fs::read(dir.join("skirt.png")).expect("read"));
    let manifest = json!({
        "format": "layersplit/1",
        "input": {"file": "still.png", "sha256": sha, "width": W, "height": H},
        "silhouette_source": "alpha",
        "face_source": "prior",
        "layers": [
            {"name": "face", "z": 10, "file": "face.png", "sha256": face_sha,
             "visible_file": "face.png", "visible_sha256": face_sha,
             "visible_px": 500, "completed_px": 530, "bbox": [35, 9, 26, 26]},
            {"name": "skirt", "z": 4, "file": "skirt.png", "sha256": skirt_sha,
             "visible_file": "skirt.png", "visible_sha256": skirt_sha,
             "visible_px": 2688, "completed_px": 2688, "bbox": [0, 52, 96, 28]}
        ]
    });
    std::fs::write(dir.join("layersplit.json"), manifest.to_string()).expect("write manifest");
    let _ = src;
    let out = dir.join("decomp-spec.draft.json");
    let summary = import_layersplit(&dir, &out).expect("import");
    assert_eq!(summary["layers"], json!(2));
    assert_eq!(summary["identity_layers"], json!(["face"]));
    let draft = DecompSpec::load(&out).expect("draft parses");
    draft.validate().expect("draft validates");
    assert_eq!(draft.identity_zones.len(), 1);
}
