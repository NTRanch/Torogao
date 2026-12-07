//! Gates for the spec binding (tranche T4-binding): the packer
//! consuming a `part-spec/1` document's texture-page
//! assignments directly. Half validation (well-formed plain and
//! skinning-extended specs drive packing), half adversarial
//! (the planted controls of record):
//! - a page assignment tampered after hashing refuses as
//!   `SPEC_HASH_MISMATCH`;
//! - two parts assigned to one page with overlapping regions
//!   refuse as `SPEC_PAGE_REGION_COLLISION`, by name;
//! - an assignment naming an undeclared texture page refuses
//!   as `SPEC_UNKNOWN_TEXTURE_PAGE`, by name.

use serde_json::{Value, json};

use torogao_atlas::manifest::PageManifest;
use torogao_atlas::pack::{LoadedPage, pack};
use torogao_atlas::regionmap::{build_map_with_spec, parse_map};
use torogao_atlas::spec::{compute_spec_hash, manifest_from_spec, verify_map_spec_binding};
use torogao_atlas::verify::verify_identity;
use torogao_atlas::{AtlasError, Rect};

fn page_bytes(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let mut bytes = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            bytes[idx] = seed.wrapping_add(x as u8);
            bytes[idx + 1] = seed.wrapping_add(y as u8);
            bytes[idx + 2] = seed;
            bytes[idx + 3] = 255;
        }
    }
    bytes
}

/// A plain part entry: `rect` is corner form (x0, y0, x1, y1).
fn plain_part(name: &str, rect: (u32, u32, u32, u32), pivot: (u32, u32), page: &str) -> Value {
    json!({
        "part_id": name,
        "proportion": format!("rect ({}, {}, {}, {}) on 64x64 canvas", rect.0, rect.1, rect.2, rect.3),
        "pivot": {"x": pivot.0, "y": pivot.1},
        "source_locator": format!("gen.py layer:{name} -> {page}"),
    })
}

fn hashed(mut spec: Value) -> Vec<u8> {
    let hash = compute_spec_hash(&spec);
    spec["hash_binding"] = json!({
        "hash_method": "sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the instance minus hash_binding (W-5 style)",
        "spec_hash": hash,
    });
    serde_json::to_vec(&spec).expect("serialise spec")
}

fn plain_spec() -> Vec<u8> {
    hashed(json!({
        "format": "part-spec/1",
        "grid": {"canvas_px": [64, 64]},
        "subject": {"name": "Synthetic", "medium_class": "2d-flat"},
        "parts": [
            plain_part("alpha", (4, 4, 14, 12), (6, 6), "art/tex_alpha.rgba"),
            plain_part("beta", (30, 20, 36, 32), (0, 0), "art/tex_beta.rgba"),
        ],
    }))
}

fn skinning_spec() -> Vec<u8> {
    hashed(json!({
        "format": "part-spec/1",
        "grid": {"canvas_px": [64, 64]},
        "subject": {"name": "Synthetic", "medium_class": "2d-flat"},
        "parts": [
            plain_part("alpha", (4, 4, 14, 12), (6, 6), "art/tex_alpha.rgba"),
            plain_part("beta", (30, 20, 36, 32), (0, 0), "art/tex_beta.rgba"),
        ],
        "skinning": {
            "extension": "part-spec-skinning/1",
            "texture_pages": [
                {"index": 0, "locator": "art/tex_alpha.rgba"},
                {"index": 1, "locator": "art/tex_beta.rgba"},
            ],
            "parts": [
                {"part_id": "alpha", "rect_canvas": [4, 4, 14, 12], "texture_page": 0},
                {"part_id": "beta", "rect_canvas": [30, 20, 36, 32], "texture_page": 1},
            ],
        },
    }))
}

fn pages_for(manifest: &PageManifest) -> Vec<(String, Vec<u8>)> {
    manifest
        .parts
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), page_bytes(64, 64, 10 + i as u8 * 40)))
        .collect()
}

fn loaded(pages: &[(String, Vec<u8>)]) -> Vec<LoadedPage<'_>> {
    pages
        .iter()
        .map(|(n, b)| LoadedPage {
            name: n.as_str(),
            bytes: b.as_slice(),
        })
        .collect()
}

fn spec_error(bytes: &[u8]) -> AtlasError {
    manifest_from_spec(bytes).expect_err("must refuse")
}

fn refusal_text(err: &AtlasError) -> String {
    err.to_string()
}

// ---------- validation ----------

#[test]
fn plain_spec_drives_the_manifest() {
    let (manifest, binding) = manifest_from_spec(&plain_spec()).expect("plain spec");
    assert_eq!(manifest.parts.len(), 2);
    let alpha = manifest.part("alpha").expect("alpha");
    assert_eq!(alpha.page, "art/tex_alpha.rgba");
    assert_eq!(
        alpha.region,
        Rect {
            x: 4,
            y: 4,
            w: 10,
            h: 8
        }
    );
    assert_eq!(alpha.page_width_px, 64);
    assert_eq!(binding.parts[0].texture_page, None);
    assert_eq!(binding.texture_page_groups.len(), 2);
    assert!(binding.spec_hash.len() == 64);
}

#[test]
fn skinning_spec_assignment_determines_pages_and_grouping() {
    let (manifest, binding) = manifest_from_spec(&skinning_spec()).expect("skinning spec");
    assert_eq!(
        binding.skinning_extension.as_deref(),
        Some("part-spec-skinning/1")
    );
    let alpha = binding
        .parts
        .iter()
        .find(|p| p.name == "alpha")
        .expect("alpha");
    let beta = binding
        .parts
        .iter()
        .find(|p| p.name == "beta")
        .expect("beta");
    assert_eq!(alpha.texture_page, Some(0));
    assert_eq!(beta.texture_page, Some(1));
    assert_eq!(
        manifest.part("beta").expect("beta").page,
        "art/tex_beta.rgba"
    );
    // Grouping: one group per assigned page, parts named.
    assert_eq!(
        binding.texture_page_groups[0],
        ("art/tex_alpha.rgba".to_string(), vec!["alpha".to_string()])
    );
}

#[test]
fn spec_driven_pack_is_pixel_exact_and_map_is_bound() {
    let (manifest, binding) = manifest_from_spec(&skinning_spec()).expect("spec");
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let doc = build_map_with_spec(
        &manifest,
        "derived-manifest-sha",
        &packed,
        &|_| "page-sha".to_string(),
        &binding,
    );
    // The binding block is in the map, under its hash binding.
    assert_eq!(doc["spec_binding"]["spec_hash"], binding.spec_hash);
    assert_eq!(doc["spec_binding"]["parts"][1]["texture_page"], 1);
    let map = parse_map(torogao_atlas::canonical_json(&doc).as_bytes()).expect("parse map");
    verify_map_spec_binding(&map.raw, &binding).expect("binding verifies");
    let report = verify_identity(
        &manifest,
        &loaded(&pages),
        &packed.pixels,
        packed.width,
        packed.height,
        &map,
    )
    .expect("verify");
    assert!(report.all_exact);
}

#[test]
fn spec_driven_twin_run_is_byte_identical() {
    let (manifest, binding) = manifest_from_spec(&skinning_spec()).expect("spec");
    let pages = pages_for(&manifest);
    let a = pack(&manifest, &loaded(&pages)).expect("pack a");
    let b = pack(&manifest, &loaded(&pages)).expect("pack b");
    assert_eq!(a.pixels, b.pixels);
    let map_a = build_map_with_spec(&manifest, "m", &a, &|_| "p".to_string(), &binding);
    let map_b = build_map_with_spec(&manifest, "m", &b, &|_| "p".to_string(), &binding);
    assert_eq!(
        torogao_atlas::canonical_json(&map_a),
        torogao_atlas::canonical_json(&map_b)
    );
}

#[test]
fn plain_and_skinning_specs_pack_the_same_atlas() {
    // The skinning extension assigns the same pages the plain
    // spec's locators name, so both shapes pack identically.
    let (plain_manifest, _) = manifest_from_spec(&plain_spec()).expect("plain");
    let (skin_manifest, _) = manifest_from_spec(&skinning_spec()).expect("skinning");
    let plain_pages = pages_for(&plain_manifest);
    let skin_pages = pages_for(&skin_manifest);
    let a = pack(&plain_manifest, &loaded(&plain_pages)).expect("pack plain");
    let b = pack(&skin_manifest, &loaded(&skin_pages)).expect("pack skinning");
    assert_eq!(a.pixels, b.pixels);
}

#[test]
fn two_parts_may_share_a_page_when_regions_do_not_overlap() {
    let bytes = hashed(json!({
        "format": "part-spec/1",
        "grid": {"canvas_px": [64, 64]},
        "parts": [
            plain_part("alpha", (4, 4, 14, 12), (6, 6), "art/tex_shared.rgba"),
            plain_part("beta", (30, 20, 36, 32), (32, 22), "art/tex_shared.rgba"),
        ],
    }));
    let (manifest, binding) = manifest_from_spec(&bytes).expect("shared page, disjoint regions");
    assert_eq!(binding.texture_page_groups.len(), 1);
    assert_eq!(
        binding.texture_page_groups[0].1,
        vec!["alpha".to_string(), "beta".to_string()]
    );
    assert_eq!(manifest.parts.len(), 2);
}

// ---------- adversarial ----------

#[test]
fn tampered_page_assignment_after_hashing_is_refused() {
    // Planted control (a): reassign beta to alpha's page AFTER
    // the spec was hashed — the W-5 recomputation must fail.
    let mut spec: Value = serde_json::from_slice(&skinning_spec()).expect("spec json");
    spec["skinning"]["parts"][1]["texture_page"] = json!(0);
    let bytes = serde_json::to_vec(&spec).expect("serialise");
    let err = spec_error(&bytes);
    assert!(
        matches!(err, AtlasError::SpecHashMismatch { .. }),
        "got {err}"
    );
    assert!(refusal_text(&err).contains("SPEC_HASH_MISMATCH"));
}

#[test]
fn unknown_texture_page_is_refused_by_name() {
    // A well-hashed spec (the hash is recomputed after the
    // plant) assigning a page index the block never declares.
    let mut spec: Value = serde_json::from_slice(&skinning_spec()).expect("spec json");
    if let Some(obj) = spec.as_object_mut() {
        obj.remove("hash_binding");
    }
    spec["skinning"]["parts"][1]["texture_page"] = json!(7);
    let bytes = hashed(spec);
    let err = spec_error(&bytes);
    let text = refusal_text(&err);
    assert!(text.contains("SPEC_UNKNOWN_TEXTURE_PAGE"), "got {text}");
    assert!(text.contains("beta"), "refusal names the part: {text}");
    assert!(text.contains('7'), "refusal names the index: {text}");
}

#[test]
fn same_page_region_collision_is_refused_by_name() {
    // Planted control (b): two parts on ONE page, overlapping
    // regions — the packer must refuse, never silently overlap.
    let bytes = hashed(json!({
        "format": "part-spec/1",
        "grid": {"canvas_px": [64, 64]},
        "parts": [
            plain_part("alpha", (4, 4, 20, 20), (6, 6), "art/tex_shared.rgba"),
            plain_part("beta", (10, 10, 30, 30), (12, 12), "art/tex_shared.rgba"),
        ],
    }));
    let err = spec_error(&bytes);
    let text = refusal_text(&err);
    assert!(text.contains("SPEC_PAGE_REGION_COLLISION"), "got {text}");
    assert!(
        text.contains("alpha") && text.contains("beta"),
        "names both parts: {text}"
    );
}

#[test]
fn skinning_part_unknown_to_the_host_spec_is_refused() {
    let mut spec: Value = serde_json::from_slice(&skinning_spec()).expect("spec json");
    if let Some(obj) = spec.as_object_mut() {
        obj.remove("hash_binding");
    }
    spec["skinning"]["parts"][1]["part_id"] = json!("gamma");
    let bytes = hashed(spec);
    let err = spec_error(&bytes);
    let text = refusal_text(&err);
    assert!(text.contains("SPEC_UNKNOWN_PART"), "got {text}");
    assert!(text.contains("gamma"), "got {text}");
}

#[test]
fn rect_disagreement_between_skinning_and_plain_is_refused() {
    let mut spec: Value = serde_json::from_slice(&skinning_spec()).expect("spec json");
    if let Some(obj) = spec.as_object_mut() {
        obj.remove("hash_binding");
    }
    spec["skinning"]["parts"][0]["rect_canvas"] = json!([4, 4, 15, 12]);
    let bytes = hashed(spec);
    let err = spec_error(&bytes);
    let text = refusal_text(&err);
    assert!(text.contains("SPEC_RECT_MISMATCH"), "got {text}");
    assert!(text.contains("alpha"), "got {text}");
}

#[test]
fn map_bound_to_another_spec_is_refused() {
    let (manifest, binding) = manifest_from_spec(&skinning_spec()).expect("spec");
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let doc = build_map_with_spec(&manifest, "m", &packed, &|_| "p".to_string(), &binding);
    let map = parse_map(torogao_atlas::canonical_json(&doc).as_bytes()).expect("parse map");
    // Verify that same map against the PLAIN spec's binding:
    // different spec_hash, different assignment record.
    let (_, other_binding) = manifest_from_spec(&plain_spec()).expect("plain spec");
    let err = verify_map_spec_binding(&map.raw, &other_binding).expect_err("must refuse");
    let text = refusal_text(&err);
    assert!(text.contains("SPEC_BINDING_MISMATCH"), "got {text}");
}
