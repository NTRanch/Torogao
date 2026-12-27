//! Gate tests for torogao-layersplit: validation checks and the
//! exposure audit, including the planted controls — a synthetic
//! set with a deliberately uncompleted arm must FAIL the audit by
//! the planted pixel count, and its completed twin must PASS.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use torogao_layersplit::{InputEntry, LayerEntry, Manifest, TAXONOMY, audit, load_set, validate};

const W: u32 = 120;
const H: u32 = 120;

fn sha(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

type Rect = (u32, u32, u32, u32); // x0, y0, x1, y1 (exclusive)

fn in_rect(x: u32, y: u32, r: Rect) -> bool {
    x >= r.0 && x < r.2 && y >= r.1 && y < r.3
}

const SIL: Rect = (10, 10, 110, 110);
const ARM: Rect = (34, 40, 54, 90); // 20 x 50 = 1000 px
const CLOTHES: Rect = (54, 40, 90, 90);
const LEGS: Rect = (30, 90, 90, 110);

fn visible_owner(x: u32, y: u32) -> Option<&'static str> {
    if !in_rect(x, y, SIL) {
        return None;
    }
    if in_rect(x, y, ARM) {
        Some("arm_l")
    } else if in_rect(x, y, CLOTHES) {
        Some("clothes")
    } else if in_rect(x, y, LEGS) {
        Some("legs")
    } else {
        Some("hair_back")
    }
}

fn write_mask_png(path: &Path, w: u32, h: u32, mut f: impl FnMut(u32, u32) -> bool) {
    let mut img = image::RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let a = if f(x, y) { 255 } else { 0 };
            img.put_pixel(x, y, image::Rgba([200, 200, 200, a]));
        }
    }
    img.save(path).unwrap();
}

fn mask_stats(w: u32, h: u32, f: impl Fn(u32, u32) -> bool) -> (u64, Option<[u32; 4]>) {
    let mut n = 0u64;
    let mut bbox: Option<[u32; 4]> = None;
    for y in 0..h {
        for x in 0..w {
            if f(x, y) {
                n += 1;
                bbox = Some(match bbox {
                    None => [x, y, 1, 1],
                    Some([bx, by, bw, bh]) => {
                        let nx = bx.min(x);
                        let ny = by.min(y);
                        let mx = (bx + bw - 1).max(x);
                        let my = (by + bh - 1).max(y);
                        [nx, ny, mx - nx + 1, my - ny + 1]
                    }
                });
            }
        }
    }
    (n, bbox)
}

/// Build a synthetic set. `arm_completed` is the arm's completed
/// mask rectangle; pass `ARM` for the deliberately uncompleted
/// (planted) variant, or a dilated rectangle for the completed
/// twin.
fn build_set(name: &str, arm_completed: Rect) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("torogao-layersplit-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();

    // Input: alpha = silhouette.
    write_mask_png(&dir.join("input.png"), W, H, |x, y| in_rect(x, y, SIL));
    let input_sha = sha(&std::fs::read(dir.join("input.png")).unwrap());

    let completed_of: BTreeMap<&str, Rect> = BTreeMap::from([
        ("arm_l", arm_completed),
        ("clothes", CLOTHES),
        ("legs", LEGS),
    ]);

    let mut layers = Vec::new();
    for (z, lname) in TAXONOMY.iter().enumerate() {
        let vis_file = format!("{lname}.visible.png");
        let comp_file = format!("{lname}.png");
        write_mask_png(&dir.join(&vis_file), W, H, |x, y| {
            visible_owner(x, y) == Some(lname)
        });
        write_mask_png(&dir.join(&comp_file), W, H, |x, y| {
            if visible_owner(x, y) == Some(lname) {
                return true;
            }
            match completed_of.get(lname) {
                Some(r) => in_rect(x, y, *r),
                None => false,
            }
        });
        let (vpx, bbox) = mask_stats(W, H, |x, y| visible_owner(x, y) == Some(lname));
        let (cpx, _) = mask_stats(W, H, |x, y| {
            visible_owner(x, y) == Some(lname)
                || completed_of.get(lname).is_some_and(|r| in_rect(x, y, *r))
        });
        layers.push(LayerEntry {
            name: lname.to_string(),
            z: z as u32,
            file: comp_file.clone(),
            sha256: sha(&std::fs::read(dir.join(&comp_file)).unwrap()),
            visible_file: vis_file.clone(),
            visible_sha256: sha(&std::fs::read(dir.join(&vis_file)).unwrap()),
            visible_px: vpx,
            completed_px: cpx,
            bbox,
        });
    }
    let manifest = Manifest {
        format: "layersplit/1".to_string(),
        input: InputEntry {
            file: "input.png".to_string(),
            sha256: input_sha,
            width: W,
            height: H,
        },
        silhouette_source: "alpha".to_string(),
        silhouette_file: None,
        silhouette_sha256: None,
        face_source: "prior".to_string(),
        model: None,
        cascade: None,
        constants: None,
        layers,
        audit: None,
    };
    std::fs::write(
        dir.join("layersplit.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    dir
}

fn read_manifest(dir: &Path) -> Manifest {
    serde_json::from_str(&std::fs::read_to_string(dir.join("layersplit.json")).unwrap()).unwrap()
}

fn write_manifest(dir: &Path, m: &Manifest) {
    std::fs::write(
        dir.join("layersplit.json"),
        serde_json::to_string_pretty(m).unwrap(),
    )
    .unwrap();
}

const ARM_DILATED: Rect = (10, 16, 78, 114); // ARM dilated by 24 on every side

// ---------- validation: well-formed sets pass ----------

#[test]
fn uncompleted_set_still_validates() {
    // Validation is about the partition, not completion: the
    // planted set is a valid partition with an uncompleted arm.
    let dir = build_set("valid-uncompleted", ARM);
    let report = validate(&dir);
    assert!(report.pass(), "errors: {:?}", report.errors);
    assert_eq!(report.silhouette_px, 10_000);
    assert_eq!(report.visible_union_px, 10_000);
}

#[test]
fn completed_twin_validates() {
    let dir = build_set("valid-completed", ARM_DILATED);
    let report = validate(&dir);
    assert!(report.pass(), "errors: {:?}", report.errors);
}

// ---------- validation: adversarial ----------

#[test]
fn tampered_layer_hash_fails() {
    let dir = build_set("bad-hash", ARM_DILATED);
    let mut m = read_manifest(&dir);
    m.layers[2].sha256 = "0".repeat(64);
    write_manifest(&dir, &m);
    let report = validate(&dir);
    assert!(!report.pass());
    assert!(
        report.errors.iter().any(|e| e.contains("sha256")),
        "{:?}",
        report.errors
    );
}

#[test]
fn missing_taxonomy_layer_fails() {
    let dir = build_set("missing-layer", ARM_DILATED);
    let mut m = read_manifest(&dir);
    m.layers.pop();
    write_manifest(&dir, &m);
    let report = validate(&dir);
    assert!(!report.pass());
}

#[test]
fn swapped_z_order_fails() {
    let dir = build_set("z-swap", ARM_DILATED);
    let mut m = read_manifest(&dir);
    m.layers.swap(2, 3);
    write_manifest(&dir, &m);
    let report = validate(&dir);
    assert!(!report.pass());
    assert!(
        report.errors.iter().any(|e| e.contains("taxonomy")),
        "{:?}",
        report.errors
    );
}

#[test]
fn overlapping_visible_masks_fail() {
    let dir = build_set("overlap", ARM_DILATED);
    // Give arm_l one pixel that clothes owns visibly, then repair
    // the manifest bookkeeping so only the overlap can fire.
    write_mask_png(&dir.join("arm_l.visible.png"), W, H, |x, y| {
        visible_owner(x, y) == Some("arm_l") || (x == 70 && y == 50)
    });
    let mut m = read_manifest(&dir);
    let e = &mut m.layers[2];
    e.visible_sha256 = sha(&std::fs::read(dir.join("arm_l.visible.png")).unwrap());
    e.visible_px += 1;
    write_manifest(&dir, &m);
    let report = validate(&dir);
    assert!(!report.pass());
    assert!(
        report.errors.iter().any(|e| e.contains("disjoint")),
        "{:?}",
        report.errors
    );
}

#[test]
fn union_hole_fails() {
    let dir = build_set("hole", ARM_DILATED);
    write_mask_png(&dir.join("hair_back.visible.png"), W, H, |x, y| {
        visible_owner(x, y) == Some("hair_back") && !(x == 100 && y == 20)
    });
    let mut m = read_manifest(&dir);
    let e = &mut m.layers[0];
    e.visible_sha256 = sha(&std::fs::read(dir.join("hair_back.visible.png")).unwrap());
    e.visible_px -= 1;
    write_manifest(&dir, &m);
    let report = validate(&dir);
    assert!(!report.pass());
    assert!(
        report.errors.iter().any(|e| e.contains("silhouette")),
        "{:?}",
        report.errors
    );
}

#[test]
fn canvas_mismatch_fails() {
    let dir = build_set("canvas", ARM_DILATED);
    write_mask_png(&dir.join("legs.png"), 60, 60, |_, _| false);
    let mut m = read_manifest(&dir);
    let e = &mut m.layers[1];
    e.sha256 = sha(&std::fs::read(dir.join("legs.png")).unwrap());
    e.completed_px = 0;
    write_manifest(&dir, &m);
    let report = validate(&dir);
    assert!(!report.pass());
    assert!(
        report.errors.iter().any(|e| e.contains("canvas")),
        "{:?}",
        report.errors
    );
}

#[test]
fn visible_outside_completed_fails() {
    let dir = build_set("outside", ARM_DILATED);
    // Shrink the arm's completed mask so part of its visible mask
    // is no longer completed; repair counts and hash.
    write_mask_png(&dir.join("arm_l.png"), W, H, |x, y| {
        in_rect(x, y, (34, 40, 44, 90))
    });
    let mut m = read_manifest(&dir);
    let e = &mut m.layers[2];
    e.sha256 = sha(&std::fs::read(dir.join("arm_l.png")).unwrap());
    e.completed_px = 500;
    write_manifest(&dir, &m);
    let report = validate(&dir);
    assert!(!report.pass());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("outside its completed")),
        "{:?}",
        report.errors
    );
}

// ---------- audit: planted controls ----------

#[test]
fn planted_uncompleted_arm_fails_by_planted_count() {
    let dir = build_set("planted", ARM);
    let set = load_set(&dir).unwrap();
    let report = audit(&set);
    assert!(!report.pass, "planted set must fail the audit");
    let arm = report.parts.iter().find(|p| p.part == "arm_l").unwrap();
    assert!(!arm.pass);
    // Planted count: the whole 20x50 visible arm is exposed at
    // (+24, 0) — nothing else covers its footprint and its own
    // uncompleted mask shifted by 24 no longer overlaps it.
    let at = |dx: i32, dy: i32| {
        arm.results
            .iter()
            .find(|r| r.dx == dx && r.dy == dy)
            .unwrap()
            .exposed
    };
    assert_eq!(at(24, 0), 1000);
    assert_eq!(at(-24, 0), 1000);
    // At (+8, 0) only the leading 8px strip is exposed: 8 x 50.
    assert_eq!(at(8, 0), 400);
    // At (0, +24) the top 24 rows are exposed: 20 x 24.
    assert_eq!(at(0, 24), 480);
}

#[test]
fn completed_twin_passes_audit() {
    let dir = build_set("twin", ARM_DILATED);
    let set = load_set(&dir).unwrap();
    let report = audit(&set);
    assert!(report.pass, "parts: {:?}", report.parts);
    for part in &report.parts {
        assert_eq!(part.max_exposed, 0, "part {}", part.part);
    }
}

#[test]
fn short_completion_fails_audit() {
    // Arm completed by only 8px of dilation: the 24px rated move
    // must expose a strip.
    let dir = build_set("short", (26, 32, 62, 98));
    let set = load_set(&dir).unwrap();
    let report = audit(&set);
    assert!(!report.pass);
    let arm = report.parts.iter().find(|p| p.part == "arm_l").unwrap();
    assert!(!arm.pass);
    assert!(arm.max_exposed > 0);
}
