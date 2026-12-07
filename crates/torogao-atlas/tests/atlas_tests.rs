//! Gates for torogao-atlas. Half validation (the packer doing
//! its job on well-formed input), half adversarial (refusals and
//! planted-error controls the verifier must catch).
//!
//! Planted controls of record:
//! - an overlapping region map is refused by validate_map;
//! - a one-pixel corruption in an atlas copy is caught by the
//!   pixel-identity check on exactly the affected part, with
//!   exactly one mismatching pixel;
//! - two parts with identical names are refused at the manifest.

use torogao_atlas::manifest::{PageManifest, PagePart};
use torogao_atlas::pack::{LoadedPage, pack, sample};
use torogao_atlas::regionmap::{build_map, parse_map, validate_map};
use torogao_atlas::verify::{Anchor, verify_anchors, verify_identity};
use torogao_atlas::{AtlasError, GUTTER_PX, Point, Rect};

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

fn part(name: &str, region: Rect, pivot: Point) -> PagePart {
    PagePart {
        name: name.to_string(),
        page: format!("tex_{name}.rgba"),
        page_width_px: 64,
        page_height_px: 64,
        region,
        pivot,
    }
}

fn two_part_manifest() -> PageManifest {
    PageManifest {
        format: "atlas-page-manifest/1".to_string(),
        parts: vec![
            part(
                "alpha",
                Rect {
                    x: 4,
                    y: 4,
                    w: 10,
                    h: 8,
                },
                Point { x: 6, y: 6 },
            ),
            part(
                "beta",
                Rect {
                    x: 30,
                    y: 20,
                    w: 6,
                    h: 12,
                },
                Point { x: 0, y: 0 },
            ),
        ],
    }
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

// ---------- validation ----------

#[test]
fn pack_then_verify_is_pixel_exact() {
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let map_doc = build_map(&manifest, "manifest-sha", &packed, &|_| {
        "page-sha".to_string()
    });
    let map = parse_map(torogao_atlas::canonical_json(&map_doc).as_bytes()).expect("parse map");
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
    assert!(report.atlas_sha_matches_map);
    assert_eq!(report.parts.len(), 2);
    let total: u64 = report.parts.iter().map(|p| p.pixels_compared).sum();
    assert_eq!(total, 10 * 8 + 6 * 12);
}

#[test]
fn twin_run_is_byte_identical() {
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let a = pack(&manifest, &loaded(&pages)).expect("pack a");
    let b = pack(&manifest, &loaded(&pages)).expect("pack b");
    assert_eq!(a.pixels, b.pixels);
    let map_a = build_map(&manifest, "m", &a, &|_| "p".to_string());
    let map_b = build_map(&manifest, "m", &b, &|_| "p".to_string());
    assert_eq!(
        torogao_atlas::canonical_json(&map_a),
        torogao_atlas::canonical_json(&map_b)
    );
}

#[test]
fn input_order_does_not_change_output() {
    let mut manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let a = pack(&manifest, &loaded(&pages)).expect("pack a");
    manifest.parts.reverse();
    let b = pack(&manifest, &loaded(&pages)).expect("pack b");
    assert_eq!(a.pixels, b.pixels);
}

#[test]
fn gutter_is_edge_extrusion_not_neighbour_or_black() {
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    for place in &packed.placements {
        let content = place.atlas_rect;
        // Pixel just left of the content rect, mid-height, must
        // equal the content's left-edge pixel at that row.
        let gutter_px = sample(
            &packed.pixels,
            packed.width,
            Point {
                x: content.x - 1,
                y: content.y,
            },
        );
        let edge_px = sample(
            &packed.pixels,
            packed.width,
            Point {
                x: content.x,
                y: content.y,
            },
        );
        assert_eq!(gutter_px, edge_px, "gutter for {}", place.name);
        assert_eq!(place.padded_rect.w, content.w + GUTTER_PX * 2);
    }
}

#[test]
fn pivot_may_live_outside_the_region() {
    // beta's pivot (0,0) is far outside its region — the lantern
    // case from Pell. The offset must survive into the map.
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let beta = packed
        .placements
        .iter()
        .find(|p| p.name == "beta")
        .expect("beta");
    assert_eq!(beta.pivot_atlas_x, beta.atlas_rect.x as i64 - 30);
    assert_eq!(beta.pivot_atlas_y, beta.atlas_rect.y as i64 - 20);
}

#[test]
fn anchors_through_atlas_are_exact() {
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let map_doc = build_map(&manifest, "m", &packed, &|_| "p".to_string());
    let map = parse_map(torogao_atlas::canonical_json(&map_doc).as_bytes()).expect("parse");
    // alpha region origin pixel: seed 10 at (4,4) → RGB (14,14,10).
    let anchors = vec![Anchor {
        part: "alpha".to_string(),
        at: Point { x: 4, y: 4 },
        want_hex: "#0E0E0A".to_string(),
    }];
    let outcomes = verify_anchors(&anchors, &packed.pixels, packed.width, &map).expect("anchors");
    assert_eq!(outcomes.len(), 1);
    assert!(outcomes[0].exact);
}

// ---------- adversarial ----------

#[test]
fn duplicate_part_names_are_refused() {
    let mut manifest = two_part_manifest();
    manifest.parts[1].name = "alpha".to_string();
    let pages = pages_for(&two_part_manifest());
    let mut pages = pages;
    pages[1].0 = "alpha".to_string();
    let err = pack(&manifest, &loaded(&pages)).expect_err("must refuse");
    assert_eq!(err, AtlasError::DuplicatePartName("alpha".to_string()));
}

#[test]
fn overlapping_region_map_is_refused() {
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let mut doc = build_map(&manifest, "m", &packed, &|_| "p".to_string());
    // Plant the overlap: move beta's rects onto alpha's, then
    // re-bind the hash so only the geometry is wrong.
    let alpha_rect = doc["parts"][0]["atlas_rect"].clone();
    let alpha_padded = doc["parts"][0]["padded_rect"].clone();
    doc["parts"][1]["atlas_rect"] = alpha_rect;
    doc["parts"][1]["padded_rect"] = alpha_padded;
    if let Some(obj) = doc.as_object_mut() {
        obj.remove("hash_binding");
    }
    let binding = torogao_atlas::sha256_hex(torogao_atlas::canonical_json(&doc).as_bytes());
    doc["hash_binding"] = serde_json::json!({"map_sha256": binding});
    let map = parse_map(torogao_atlas::canonical_json(&doc).as_bytes()).expect("parse");
    let err = validate_map(&map).expect_err("must refuse overlap");
    assert!(
        matches!(err, AtlasError::OverlappingRects { .. }),
        "got {err}"
    );
}

#[test]
fn one_pixel_corruption_names_exactly_one_part() {
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let map_doc = build_map(&manifest, "m", &packed, &|_| "p".to_string());
    let map = parse_map(torogao_atlas::canonical_json(&map_doc).as_bytes()).expect("parse");
    let mut corrupted = packed.pixels.clone();
    let beta = map.parts.iter().find(|p| p.name == "beta").expect("beta");
    let idx = ((beta.atlas_rect.y * packed.width + beta.atlas_rect.x) * 4) as usize;
    corrupted[idx] ^= 0xFF;
    let report = verify_identity(
        &manifest,
        &loaded(&pages),
        &corrupted,
        packed.width,
        packed.height,
        &map,
    )
    .expect("verify must report, not refuse");
    assert!(!report.all_exact);
    assert!(!report.atlas_sha_matches_map);
    let failing: Vec<&str> = report
        .parts
        .iter()
        .filter(|p| p.pixels_mismatched > 0)
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(failing, vec!["beta"]);
    let beta_report = report
        .parts
        .iter()
        .find(|p| p.name == "beta")
        .expect("beta report");
    assert_eq!(beta_report.pixels_mismatched, 1);
}

#[test]
fn region_escaping_page_is_refused() {
    let mut manifest = two_part_manifest();
    manifest.parts[0].region = Rect {
        x: 60,
        y: 4,
        w: 10,
        h: 8,
    };
    let err = manifest.validate().expect_err("must refuse");
    assert_eq!(err, AtlasError::RegionOutOfBounds("alpha".to_string()));
}

#[test]
fn short_page_is_refused() {
    let manifest = two_part_manifest();
    let mut pages = pages_for(&manifest);
    pages[0].1.truncate(100);
    let err = pack(&manifest, &loaded(&pages)).expect_err("must refuse");
    assert!(
        matches!(err, AtlasError::PageSizeMismatch { .. }),
        "got {err}"
    );
}

#[test]
fn tampered_map_fails_its_hash_binding() {
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let mut doc = build_map(&manifest, "m", &packed, &|_| "p".to_string());
    doc["parts"][0]["atlas_rect"]["x"] = serde_json::json!(999);
    let err = parse_map(torogao_atlas::canonical_json(&doc).as_bytes())
        .expect_err("must refuse tampered map");
    assert!(matches!(err, AtlasError::BadFormat(_)), "got {err}");
}

#[test]
fn anchor_outside_region_is_refused() {
    let manifest = two_part_manifest();
    let pages = pages_for(&manifest);
    let packed = pack(&manifest, &loaded(&pages)).expect("pack");
    let map_doc = build_map(&manifest, "m", &packed, &|_| "p".to_string());
    let map = parse_map(torogao_atlas::canonical_json(&map_doc).as_bytes()).expect("parse");
    let anchors = vec![Anchor {
        part: "alpha".to_string(),
        at: Point { x: 40, y: 40 },
        want_hex: "#000000".to_string(),
    }];
    let err =
        verify_anchors(&anchors, &packed.pixels, packed.width, &map).expect_err("must refuse");
    assert!(matches!(err, AtlasError::RegionOutOfBounds(_)), "got {err}");
}
