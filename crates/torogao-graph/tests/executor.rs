//! The torogao-graph battery: canonicalisation ground
//! truth against the registered graph of record, the
//! registry's register/verify roundtrip with its
//! planted-corruption control, the lint refusal set
//! (adversarial half), and a weightless execution
//! roundtrip (LoadImage -> SaveImage) that exercises
//! demand-pull without a checkpoint.

use std::path::{Path, PathBuf};

use candle_core::Device;
use torogao_graph::graph::sha256_file;
use torogao_graph::registry::{Artefact, Registry, register};
use torogao_graph::{Executor, Graph};

const MANGA_PANEL_SHA256: &str = "cfc6b94cc2acea38c8de5e5c4a29a022e4cb668a7b57b7f1e1faa27a7cacbbe0";

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("torogao-graph-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn artefact_for(id: &str, role: &str, path: &Path) -> Artefact {
    Artefact {
        id: id.to_string(),
        family: "sdxl".to_string(),
        role: role.to_string(),
        path: path.display().to_string(),
        file_names: vec![
            path.file_name()
                .expect("file name")
                .to_string_lossy()
                .to_string(),
        ],
        sha256: sha256_file(path).expect("hash fixture"),
        bytes: std::fs::metadata(path).expect("stat fixture").len(),
        source: "test fixture".to_string(),
        licence: "test fixture".to_string(),
        gate: "test fixture".to_string(),
    }
}

fn tiny_png(dir: &Path) -> PathBuf {
    let path = dir.join("tiny.png");
    let img = image::RgbImage::from_pixel(8, 8, image::Rgb([200, 30, 30]));
    img.save(&path).expect("write png fixture");
    path
}

#[test]
fn canonical_hash_matches_the_registered_graph_of_record() {
    // Ground truth: the graph file the workflows
    // registry pins must hash to the registry's recorded
    // identity under this crate's canonicalisation. If
    // this fails, the canonicalisation is wrong, not the
    // registry.
    let text = include_str!("fixtures/wai-manga-panel.json");
    let graph = Graph::parse(text).expect("graph parses");
    assert_eq!(graph.sha256, MANGA_PANEL_SHA256);
    assert_eq!(graph.nodes.len(), 7);
}

#[test]
fn canonicalisation_is_key_order_insensitive() {
    let a = Graph::parse(r#"{"1":{"class_type":"EmptyLatentImage","inputs":{"width":64,"height":64,"batch_size":1}}}"#)
        .expect("a parses");
    let b = Graph::parse(r#"{"1":{"inputs":{"batch_size":1,"height":64,"width":64},"class_type":"EmptyLatentImage"}}"#)
        .expect("b parses");
    assert_eq!(a.sha256, b.sha256);
}

#[test]
fn registry_roundtrip_and_planted_corruption() {
    let dir = temp_dir("registry");
    let models = dir.join("models");
    let png = tiny_png(&dir);
    register(&models, &artefact_for("tiny-image", "input-image", &png)).expect("register");
    let registry = Registry::load(&models).expect("load registry");
    let lines = registry.verify();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].ok, "clean artefact verifies: {}", lines[0].detail);
    // Planted corruption: flip bytes in the registered
    // file; verification must fail, naming the artefact.
    let mut bytes = std::fs::read(&png).expect("read fixture");
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    std::fs::write(&png, &bytes).expect("corrupt fixture");
    let lines = registry.verify();
    assert_eq!(lines.len(), 1);
    assert!(!lines[0].ok, "corrupted artefact must not verify");
    assert_eq!(lines[0].id, "tiny-image");
}

#[test]
fn lint_refuses_unknown_class() {
    let dir = temp_dir("lint-class");
    let models = dir.join("models");
    std::fs::create_dir_all(&models).expect("models dir");
    std::fs::write(models.join("REGISTRY.toml"), "").expect("empty index");
    let registry = Registry::load(&models).expect("load registry");
    let graph = Graph::parse(
        r#"{"1":{"class_type":"FrobnicateNode","inputs":{}},"2":{"class_type":"SaveImage","inputs":{"images":["1",0],"filename_prefix":"x"}}}"#,
    )
    .expect("graph parses");
    let err =
        torogao_graph::exec::lint_graph(&graph, &registry).expect_err("unknown class must refuse");
    assert!(err.to_string().contains("not implemented"), "{err}");
}

#[test]
fn lint_refuses_dangling_link_and_bad_slot() {
    let dir = temp_dir("lint-link");
    let models = dir.join("models");
    std::fs::create_dir_all(&models).expect("models dir");
    std::fs::write(models.join("REGISTRY.toml"), "").expect("empty index");
    let registry = Registry::load(&models).expect("load registry");
    let dangling = Graph::parse(
        r#"{"2":{"class_type":"SaveImage","inputs":{"images":["99",0],"filename_prefix":"x"}}}"#,
    )
    .expect("graph parses");
    let err = torogao_graph::exec::lint_graph(&dangling, &registry)
        .expect_err("dangling link must refuse");
    assert!(err.to_string().contains("missing node"), "{err}");
    let bad_slot = Graph::parse(
        r#"{"1":{"class_type":"EmptyLatentImage","inputs":{"width":64,"height":64,"batch_size":1}},"2":{"class_type":"SaveImage","inputs":{"images":["1",5],"filename_prefix":"x"}}}"#,
    )
    .expect("graph parses");
    let err =
        torogao_graph::exec::lint_graph(&bad_slot, &registry).expect_err("bad slot must refuse");
    assert!(err.to_string().contains("slot 5"), "{err}");
}

#[test]
fn lint_refuses_unregistered_checkpoint_name() {
    let dir = temp_dir("lint-name");
    let models = dir.join("models");
    std::fs::create_dir_all(&models).expect("models dir");
    std::fs::write(models.join("REGISTRY.toml"), "").expect("empty index");
    let registry = Registry::load(&models).expect("load registry");
    let graph = Graph::parse(
        r#"{"1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"nope.safetensors"}}}"#,
    )
    .expect("graph parses");
    let err = torogao_graph::exec::lint_graph(&graph, &registry)
        .expect_err("unregistered name must refuse");
    assert!(err.to_string().contains("not registered"), "{err}");
}

#[test]
fn oversized_graph_is_refused() {
    let mut doc = String::from("{");
    for i in 0..(torogao_graph::graph::MAX_NODES + 1) {
        if i > 0 {
            doc.push(',');
        }
        doc.push_str(&format!(
            "\"{i}\":{{\"class_type\":\"EmptyLatentImage\",\"inputs\":{{}}}}"
        ));
    }
    doc.push('}');
    let err = Graph::parse(&doc).expect_err("oversized graph must refuse");
    assert!(err.to_string().contains("bound"), "{err}");
}

#[test]
fn load_image_save_image_roundtrip() {
    let dir = temp_dir("roundtrip");
    let models = dir.join("models");
    let png = tiny_png(&dir);
    register(&models, &artefact_for("tiny-image", "input-image", &png)).expect("register");
    let registry = Registry::load(&models).expect("load registry");
    let graph = Graph::parse(
        r#"{"6":{"class_type":"LoadImage","inputs":{"image":"tiny.png"}},"11":{"class_type":"SaveImage","inputs":{"images":["6",0],"filename_prefix":"roundtrip"}}}"#,
    )
    .expect("graph parses");
    let out_dir = dir.join("out");
    let mut executor = Executor::new(&registry, Device::Cpu);
    let report = executor.run(&graph, &out_dir).expect("run succeeds");
    assert_eq!(report.outputs.len(), 1);
    assert!(report.outputs[0].exists(), "output png written");
    assert_eq!(report.executed, vec!["6".to_string(), "11".to_string()]);
}

#[test]
fn cycle_is_refused_at_execution() {
    let dir = temp_dir("cycle");
    let models = dir.join("models");
    std::fs::create_dir_all(&models).expect("models dir");
    std::fs::write(models.join("REGISTRY.toml"), "").expect("empty index");
    let registry = Registry::load(&models).expect("load registry");
    // Two CLIPTextEncode nodes feeding each other's clip
    // input: lint-clean (classes and slots are legal),
    // cyclic in evaluation.
    let graph = Graph::parse(
        r#"{"1":{"class_type":"CLIPTextEncode","inputs":{"text":"a","clip":["2",0]}},"2":{"class_type":"CLIPTextEncode","inputs":{"text":"b","clip":["1",0]}},"3":{"class_type":"SaveImage","inputs":{"images":["1",0],"filename_prefix":"x"}}}"#,
    )
    .expect("graph parses");
    let mut executor = Executor::new(&registry, Device::Cpu);
    let err = executor
        .run(&graph, &dir.join("out"))
        .expect_err("cycle must refuse");
    assert!(err.to_string().contains("cycle"), "{err}");
}

#[test]
fn lint_refuses_unregistered_controlnet_name() {
    // Adversarial / the production blocker at lint
    // level: the estate's ControlNet weight of record is
    // absent from primo (mirrored to HF and deleted
    // locally, census 2026-12-13 section 12.45), so no
    // registry can register it and a graph naming it
    // refuses before any weight loads.
    let dir = temp_dir("lint-cn-name");
    let models = dir.join("models");
    std::fs::create_dir_all(&models).expect("models dir");
    std::fs::write(models.join("REGISTRY.toml"), "").expect("empty index");
    let registry = Registry::load(&models).expect("load registry");
    let graph = Graph::parse(
        r#"{"1":{"class_type":"ControlNetLoader","inputs":{"control_net_name":"controlnet-union-sdxl-promax.safetensors"}}}"#,
    )
    .expect("graph parses");
    let err = torogao_graph::exec::lint_graph(&graph, &registry)
        .expect_err("unregistered controlnet must refuse");
    assert!(err.to_string().contains("not registered"), "{err}");
}

#[test]
fn lint_accepts_a_controlnet_graph_with_registered_artefacts() {
    // Validation: the full conditioning-tier graph
    // shape — loader, apply on both CONDITIONING
    // values, sampler reading the pair's slots — lints
    // clean against a registry that holds the three
    // named artefacts (dummy bytes; lint resolves names,
    // it does not load weights).
    let dir = temp_dir("lint-cn-ok");
    let models = dir.join("models");
    std::fs::create_dir_all(&models).expect("models dir");
    let ckpt = dir.join("WAI.safetensors");
    std::fs::write(&ckpt, b"dummy checkpoint bytes").expect("ckpt fixture");
    let cn = dir.join("controlnet-union-sdxl-promax.safetensors");
    std::fs::write(&cn, b"dummy controlnet bytes").expect("controlnet fixture");
    let png = tiny_png(&dir);
    let png_named = dir.join("pose.png");
    std::fs::copy(&png, &png_named).expect("pose fixture");
    register(&models, &artefact_for("wai", "checkpoint", &ckpt)).expect("register ckpt");
    register(&models, &artefact_for("cn-promax", "controlnet", &cn)).expect("register cn");
    register(&models, &artefact_for("pose", "input-image", &png_named)).expect("register pose");
    let registry = Registry::load(&models).expect("load registry");
    let graph = Graph::parse(
        r#"{
        "1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"WAI.safetensors"}},
        "2":{"class_type":"CLIPTextEncode","inputs":{"clip":["1",1],"text":"a pose"}},
        "3":{"class_type":"CLIPTextEncode","inputs":{"clip":["1",1],"text":"blurry"}},
        "4":{"class_type":"EmptyLatentImage","inputs":{"width":1024,"height":1024,"batch_size":1}},
        "5":{"class_type":"LoadImage","inputs":{"image":"pose.png"}},
        "6":{"class_type":"ControlNetLoader","inputs":{"control_net_name":"controlnet-union-sdxl-promax.safetensors"}},
        "7":{"class_type":"ControlNetApplyAdvanced","inputs":{"positive":["2",0],"negative":["3",0],"control_net":["6",0],"image":["5",0],"strength":1.0,"start_percent":0.0,"end_percent":1.0,"cn_type":"openpose"}},
        "8":{"class_type":"KSampler","inputs":{"model":["1",0],"positive":["7",0],"negative":["7",1],"latent_image":["4",0],"seed":42,"steps":28,"cfg":6.0,"sampler_name":"dpmpp_2m_sde","scheduler":"karras","denoise":1.0}},
        "9":{"class_type":"VAEDecode","inputs":{"samples":["8",0],"vae":["1",2]}},
        "10":{"class_type":"SaveImage","inputs":{"images":["9",0],"filename_prefix":"cn"}}
        }"#,
    )
    .expect("graph parses");
    torogao_graph::exec::lint_graph(&graph, &registry).expect("conditioning graph lints clean");
}

#[test]
fn implemented_classes_cover_the_conditioning_tier() {
    // Validation: the class registry names both
    // conditioning-tier mechanisms' classes.
    assert!(torogao_graph::exec::IMPLEMENTED_CLASSES.contains(&"ControlNetLoader"));
    assert!(torogao_graph::exec::IMPLEMENTED_CLASSES.contains(&"ControlNetApplyAdvanced"));
    assert!(torogao_graph::exec::IMPLEMENTED_CLASSES.contains(&"IPAdapterAdvanced"));
    assert_eq!(torogao_graph::exec::IMPLEMENTED_CLASSES.len(), 13);
}

fn named_png(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let img = image::RgbImage::from_pixel(8, 8, image::Rgb([30, 30, 200]));
    img.save(&path).expect("write png fixture");
    path
}

/// A registry holding one (weightless) checkpoint and
/// one input image, plus the FaceDetail graph over
/// them. The checkpoint file is a PNG, not weights:
/// any test that gets far enough to load it has
/// already failed its purpose, because FaceDetail's
/// literal validation runs before any link is pulled.
fn face_detail_fixture(tag: &str, denoise: Option<f64>) -> (PathBuf, Registry, Graph) {
    let dir = temp_dir(tag);
    let models = dir.join("models");
    let ckpt = named_png(&dir, "ckpt.png");
    let input = named_png(&dir, "input.png");
    register(
        &models,
        &artefact_for("tiny-checkpoint", "checkpoint", &ckpt),
    )
    .expect("register ckpt");
    register(&models, &artefact_for("tiny-input", "input-image", &input)).expect("register input");
    let registry = Registry::load(&models).expect("load registry");
    let denoise_input = match denoise {
        Some(v) => format!(r#","denoise":{v}"#),
        None => String::new(),
    };
    let doc = format!(
        r#"{{"1":{{"class_type":"CheckpointLoaderSimple","inputs":{{"ckpt_name":"ckpt.png"}}}},
"2":{{"class_type":"CLIPTextEncode","inputs":{{"text":"a face","clip":["1",1]}}}},
"3":{{"class_type":"CLIPTextEncode","inputs":{{"text":"","clip":["1",1]}}}},
"4":{{"class_type":"LoadImage","inputs":{{"image":"input.png"}}}},
"5":{{"class_type":"FaceDetail","inputs":{{"image":["4",0],"model":["1",0],"positive":["2",0],"negative":["3",0]{denoise_input}}}}},
"6":{{"class_type":"SaveImage","inputs":{{"images":["5",0],"filename_prefix":"out"}}}}}}"#
    );
    let graph = Graph::parse(&doc).expect("graph parses");
    (dir, registry, graph)
}

#[test]
fn face_detail_class_is_implemented_and_lints_clean() {
    assert!(
        torogao_graph::exec::IMPLEMENTED_CLASSES.contains(&"FaceDetail"),
        "FaceDetail is in the implemented class list"
    );
    let (_dir, registry, graph) = face_detail_fixture("face-lint", None);
    torogao_graph::exec::lint_graph(&graph, &registry).expect("face detail graph lints clean");
}

#[test]
fn face_detail_bad_denoise_refuses_before_any_weight_loads() {
    let (dir, registry, graph) = face_detail_fixture("face-denoise", Some(2.0));
    let mut executor = Executor::new(&registry, Device::Cpu);
    let err = executor
        .run(&graph, &dir.join("out"))
        .expect_err("denoise 2.0 must refuse");
    assert!(err.to_string().contains("denoise"), "{err}");
}
