//! `import-seethrough` gate tests (grill
//! `grill-intake-20261229/see-through/GRILL.md` section 5.3):
//! an estate-authored synthetic proposer-output fixture
//! (Solenne-anchor-class shapes: hair mass, face disc, iris
//! pair, layered outfit) exercises the adapter — validation
//! split: draft correctness against hand-checked expectation,
//! twin-draft byte-identity, and the drafted spec compiled
//! against the synthetic source still under the existing
//! section-6 gates with the identity audit at zero;
//! adversarial split: unknown tag, missing depth entry,
//! empty-alpha tag, duplicate tag — each refused by name.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use torogao_layerdecomp::import::import_seethrough;
use torogao_layerdecomp::package::compile_package;
use torogao_layerdecomp::sha256_hex;
use torogao_layerdecomp::spec::DecompSpec;

const W: u32 = 96;
const H: u32 = 80;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "torogao-layerdecomp-seethrough-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct FixtureLayer {
    tag: &'static str,
    file: &'static str,
    depth: f64,
    color: [u8; 4],
    alpha_px: u64,
}

/// The fixture layers in proposer (unsorted) order, with the
/// alpha pixel counts the painter hand-checks as it paints.
fn fixture_layers() -> Vec<FixtureLayer> {
    vec![
        FixtureLayer {
            tag: "topwear",
            file: "topwear.png",
            depth: 0.50,
            color: [70, 90, 160, 255],
            alpha_px: 0,
        },
        FixtureLayer {
            tag: "irides",
            file: "irides.png",
            depth: 0.20,
            color: [30, 60, 200, 255],
            alpha_px: 0,
        },
        FixtureLayer {
            tag: "back hair",
            file: "back_hair.png",
            depth: 0.90,
            color: [90, 50, 120, 255],
            alpha_px: 0,
        },
        FixtureLayer {
            tag: "face",
            file: "face.png",
            depth: 0.40,
            color: [230, 190, 160, 255],
            alpha_px: 0,
        },
        FixtureLayer {
            tag: "bottomwear",
            file: "bottomwear.png",
            depth: 0.50,
            color: [50, 130, 90, 255],
            alpha_px: 0,
        },
        FixtureLayer {
            tag: "front hair",
            file: "front_hair.png",
            depth: 0.30,
            color: [110, 60, 140, 255],
            alpha_px: 0,
        },
    ]
}

fn in_region(tag: &str, x: u32, y: u32) -> bool {
    let (fx, fy) = (f64::from(x), f64::from(y));
    match tag {
        "back hair" => (28..68).contains(&x) && (2..36).contains(&y),
        "topwear" => (8..88).contains(&x) && (40..80).contains(&y),
        "bottomwear" => (20..76).contains(&x) && (56..80).contains(&y),
        "face" => {
            let dx = fx + 0.5 - 48.0;
            let dy = fy + 0.5 - 22.0;
            dx * dx + dy * dy <= 13.0 * 13.0
        }
        "front hair" => (26..70).contains(&x) && (2..20).contains(&y),
        "irides" => ((40..46).contains(&x) || (52..58).contains(&x)) && (20..26).contains(&y),
        _ => false,
    }
}

/// Write the fixture proposer directory; returns the per-tag
/// hand-checked alpha counts.
fn write_fixture(dir: &Path) -> BTreeMap<&'static str, u64> {
    let layers = fixture_layers();
    // Source still: alpha only inside the union of footprints,
    // painted back-to-front (depth descending) in source
    // colours distinct from every proposer colour.
    let mut order: Vec<&FixtureLayer> = layers.iter().collect();
    order.sort_by(|a, b| b.depth.partial_cmp(&a.depth).unwrap());
    let mut source = RgbaImage::new(W, H);
    for layer in &order {
        for y in 0..H {
            for x in 0..W {
                if in_region(layer.tag, x, y) {
                    let mut c = layer.color;
                    c[0] = c[0].wrapping_add(40);
                    source.put_pixel(x, y, Rgba(c));
                }
            }
        }
    }
    source.save(dir.join("still.png")).expect("save source");
    let source_sha = sha256_hex(&std::fs::read(dir.join("still.png")).expect("read source"));

    let mut counts = BTreeMap::new();
    let mut entries = Vec::new();
    let mut depth = serde_json::Map::new();
    for layer in &layers {
        let mut img = RgbaImage::new(W, H);
        let mut n: u64 = 0;
        for y in 0..H {
            for x in 0..W {
                if in_region(layer.tag, x, y) {
                    img.put_pixel(x, y, Rgba(layer.color));
                    n += 1;
                }
            }
        }
        img.save(dir.join(layer.file)).expect("save layer");
        let sha = sha256_hex(&std::fs::read(dir.join(layer.file)).expect("read layer"));
        counts.insert(layer.tag, n);
        entries.push(json!({"tag": layer.tag, "file": layer.file, "sha256": sha}));
        depth.insert(layer.tag.to_string(), json!(layer.depth));
    }
    let manifest = json!({
        "format": "seethrough-proposer/1",
        "source": {"file": "still.png", "sha256": source_sha, "width": W, "height": H},
        "layers": entries,
    });
    std::fs::write(dir.join("seethrough.json"), manifest.to_string()).expect("write manifest");
    std::fs::write(dir.join("depth.json"), Value::Object(depth).to_string()).expect("write depth");
    counts
}

#[test]
fn adapter_drafts_the_hand_checked_spec() {
    let dir = temp_dir("draft");
    let counts = write_fixture(&dir);
    let out = dir.join("decomp-spec.draft.json");
    let summary = import_seethrough(&dir, &out).expect("import must succeed");
    // Depth order, back to front, descending; the 0.50 tie
    // between bottomwear and topwear breaks by tag.
    let ids: Vec<&str> = summary["order"]
        .as_array()
        .expect("order")
        .iter()
        .map(|e| e["id"].as_str().expect("id"))
        .collect();
    assert_eq!(
        ids,
        [
            "back_hair",
            "bottomwear",
            "topwear",
            "face",
            "front_hair",
            "irides"
        ]
    );
    assert_eq!(
        summary["identity_layers"],
        json!(["back_hair", "face", "front_hair", "irides"])
    );
    for entry in summary["order"].as_array().expect("order") {
        let tag = entry["tag"].as_str().expect("tag");
        assert_eq!(
            entry["alpha_px"].as_u64(),
            counts.get(tag).copied(),
            "footprint coverage for {tag}"
        );
        let file_sha = sha256_hex(
            &std::fs::read(dir.join(format!("{}.png", entry["id"].as_str().unwrap())))
                .expect("read"),
        );
        assert_eq!(entry["file_sha256"].as_str(), Some(file_sha.as_str()));
    }
    // Cited-input hashes are the files' own hashes.
    assert_eq!(
        summary["proposer_manifest_sha256"].as_str(),
        Some(sha256_hex(&std::fs::read(dir.join("seethrough.json")).unwrap()).as_str())
    );
    assert_eq!(
        summary["depth_sha256"].as_str(),
        Some(sha256_hex(&std::fs::read(dir.join("depth.json")).unwrap()).as_str())
    );
    let draft = DecompSpec::load(&out).expect("draft parses");
    draft.validate().expect("draft validates");
    assert_eq!(draft.layers.len(), 6);
    assert_eq!(draft.identity_zones.len(), 4);
    for layer in &draft.layers {
        assert_eq!(
            layer.completion,
            torogao_layerdecomp::spec::CompletionPolicy::None
        );
    }
}

#[test]
fn twin_drafts_are_byte_identical() {
    let dir = temp_dir("twin");
    write_fixture(&dir);
    let a = dir.join("a.draft.json");
    let b = dir.join("sub").join("b.draft.json");
    let s1 = import_seethrough(&dir, &a).expect("first draft");
    let s2 = import_seethrough(&dir, &b).expect("second draft");
    assert_eq!(
        std::fs::read(&a).expect("read a"),
        std::fs::read(&b).expect("read b"),
        "twin drafts must be byte-identical"
    );
    assert_eq!(s1["order"], s2["order"]);
    assert_eq!(s1["depth_sha256"], s2["depth_sha256"]);
}

#[test]
fn drafted_spec_compiles_with_zero_proposer_pixels_in_identity() {
    let dir = temp_dir("compile");
    write_fixture(&dir);
    let spec = dir.join("decomp-spec.draft.json");
    import_seethrough(&dir, &spec).expect("import");
    let out = dir.join("pkg.layerset");
    let report = compile_package(&spec, &out).expect("compile must pass its gates");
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
    // Identity gate, mechanical: every identity layer's
    // provenance carries source pixels only — zero extension,
    // zero route (proposer) pixels.
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(out.join("layerset.json")).expect("manifest"))
            .expect("manifest parses");
    let mut identity_checked = 0;
    for layer in manifest["layers"].as_array().expect("layers") {
        if layer["class"].as_str() == Some("identity") {
            identity_checked += 1;
            assert_eq!(
                layer["provenance"]["extension"],
                json!(0),
                "layer {}",
                layer["id"]
            );
            assert_eq!(
                layer["provenance"]["route"],
                json!(0),
                "layer {}",
                layer["id"]
            );
            assert!(
                layer["provenance"]["source"].as_u64().unwrap_or(0) > 0,
                "identity layer {} must carry source pixels",
                layer["id"]
            );
        }
    }
    assert_eq!(identity_checked, 4);
}

fn rewrite_manifest(dir: &Path, edit: impl FnOnce(&mut Value)) {
    let path = dir.join("seethrough.json");
    let mut v: Value = serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("parse");
    edit(&mut v);
    std::fs::write(&path, v.to_string()).expect("write");
}

#[test]
fn adversarial_unknown_tag_is_refused_by_name() {
    let dir = temp_dir("unknown");
    write_fixture(&dir);
    // A real, non-empty PNG under an unknown tag.
    std::fs::copy(dir.join("face.png"), dir.join("halo.png")).expect("copy");
    let sha = sha256_hex(&std::fs::read(dir.join("halo.png")).expect("read"));
    rewrite_manifest(&dir, |v| {
        v["layers"]
            .as_array_mut()
            .expect("layers")
            .push(json!({"tag": "halo", "file": "halo.png", "sha256": sha}));
    });
    let mut depth: Value =
        serde_json::from_slice(&std::fs::read(dir.join("depth.json")).expect("read"))
            .expect("parse");
    depth["halo"] = json!(0.1);
    std::fs::write(dir.join("depth.json"), depth.to_string()).expect("write depth");
    let err = import_seethrough(&dir, &dir.join("x.json")).expect_err("must refuse");
    assert!(
        err.0.starts_with("SEETHROUGH_UNKNOWN_TAG"),
        "got: {}",
        err.0
    );
    assert!(err.0.contains("halo"), "refusal names the tag: {}", err.0);
}

#[test]
fn adversarial_missing_depth_entry_is_refused() {
    let dir = temp_dir("nodepth");
    write_fixture(&dir);
    let mut depth: Value =
        serde_json::from_slice(&std::fs::read(dir.join("depth.json")).expect("read"))
            .expect("parse");
    depth.as_object_mut().expect("obj").remove("face");
    std::fs::write(dir.join("depth.json"), depth.to_string()).expect("write depth");
    let err = import_seethrough(&dir, &dir.join("x.json")).expect_err("must refuse");
    assert!(
        err.0.starts_with("SEETHROUGH_DEPTH_MISSING"),
        "got: {}",
        err.0
    );
    assert!(err.0.contains("face"), "refusal names the tag: {}", err.0);
}

#[test]
fn adversarial_empty_alpha_tag_is_refused() {
    let dir = temp_dir("empty");
    write_fixture(&dir);
    let blank = RgbaImage::new(W, H);
    blank.save(dir.join("tail.png")).expect("save tail");
    let sha = sha256_hex(&std::fs::read(dir.join("tail.png")).expect("read"));
    rewrite_manifest(&dir, |v| {
        v["layers"]
            .as_array_mut()
            .expect("layers")
            .push(json!({"tag": "tail", "file": "tail.png", "sha256": sha}));
    });
    let mut depth: Value =
        serde_json::from_slice(&std::fs::read(dir.join("depth.json")).expect("read"))
            .expect("parse");
    depth["tail"] = json!(0.6);
    std::fs::write(dir.join("depth.json"), depth.to_string()).expect("write depth");
    let err = import_seethrough(&dir, &dir.join("x.json")).expect_err("must refuse");
    assert!(
        err.0.starts_with("SEETHROUGH_EMPTY_LAYER"),
        "got: {}",
        err.0
    );
}

#[test]
fn adversarial_duplicate_tag_is_refused() {
    let dir = temp_dir("dup");
    write_fixture(&dir);
    rewrite_manifest(&dir, |v| {
        let layers = v["layers"].as_array().expect("layers").clone();
        let face = layers
            .iter()
            .find(|e| e["tag"].as_str() == Some("face"))
            .expect("face entry")
            .clone();
        v["layers"].as_array_mut().expect("layers").push(face);
    });
    let err = import_seethrough(&dir, &dir.join("x.json")).expect_err("must refuse");
    assert!(
        err.0.starts_with("SEETHROUGH_DUPLICATE_TAG"),
        "got: {}",
        err.0
    );
}
