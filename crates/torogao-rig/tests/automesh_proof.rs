//! Real-part proof for the alpha-grid auto-mesher: three real
//! in-tree part images, decoded from PNG, meshed by default
//! fill, with their vertex/index counts printed for the
//! commission record. The images are the character helper
//! portraits the torogao-mobile-slint UI ships (Lana, Prima,
//! Sirena idle strips, 1728x288 RGBA).

use std::path::PathBuf;

use torogao_rig::automesh::{MAX_AUTO_VERTICES, PartClass, auto_mesh};

fn alpha_of(path: &PathBuf) -> (Vec<u8>, u32, u32) {
    let img = image::open(path)
        .unwrap_or_else(|e| panic!("decode {}: {e}", path.display()))
        .to_rgba8();
    let (w, h) = img.dimensions();
    let alpha: Vec<u8> = img.pixels().map(|p| p[3]).collect();
    (alpha, w, h)
}

fn check(name: &str, path: &PathBuf, class: PartClass) {
    let (alpha, w, h) = alpha_of(path);
    let built = auto_mesh(&alpha, w, h, class)
        .unwrap_or_else(|| panic!("{name}: real part produced no mesh"));
    println!(
        "PROOF {name}: class={class:?} spacing={} bbox={:?} vertices={} indices={} triangles={}",
        built.spacing,
        built.bbox,
        built.mesh.verts.len(),
        built.mesh.indices.len(),
        built.mesh.indices.len() / 3
    );
    assert!(built.mesh.verts.len() <= MAX_AUTO_VERTICES);
    assert_eq!(built.mesh.indices.len() % 3, 0);
    assert!(!built.mesh.verts.is_empty());
}

#[test]
fn real_parts_auto_mesh() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let helpers = root.join("crates/torogao-mobile-slint/ui/assets/helpers");
    check(
        "lana idle strip",
        &helpers.join("lana-idle.png"),
        PartClass::Default,
    );
    check(
        "prima idle strip",
        &helpers.join("prima-idle.png"),
        PartClass::Default,
    );
    check(
        "sirena idle strip",
        &helpers.join("sirena-idle.png"),
        PartClass::Hair,
    );
}
