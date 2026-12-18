//! Battery for the uecheck export-conventions checker.
//!
//! Three layers:
//! - synthetic GLB/FBX fixtures: every convention has a passing
//!   form and at least one seeded violation it must catch;
//! - determinism: identical input renders byte-identical
//!   reports (the M5 twin-run discipline);
//! - the GamePrep 3D demo corpus as the positive corpus, read
//!   when `UECHECK_GAMEPREP_DIR` names the extracted demo set
//!   (the brokered battery run sets it; the record states the
//!   outcome of that run).

use serde_json::{Value, json};

use torogao_meshfit::uecheck::{Finding, Report, check_bytes};

// ----------------------------------------------------------------
// GLB fixture builder (JSON chunk + empty BIN chunk)
// ----------------------------------------------------------------

fn glb_bytes(doc: &Value) -> Vec<u8> {
    let mut payload = serde_json::to_vec(doc).expect("fixture json serialises");
    while payload.len() % 4 != 0 {
        payload.push(b' ');
    }
    let total = 12 + 8 + payload.len() + 8;
    let mut out = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&payload);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out
}

fn accessor(min: [f64; 3], max: [f64; 3]) -> Value {
    json!({
        "bufferView": 0, "componentType": 5126, "count": 24, "type": "VEC3",
        "min": min, "max": max
    })
}

/// A convention-clean prop, shaped like the GamePrep exports:
/// root mesh at the origin, base flush on the ground plane,
/// one UCX hull and one socket parented to it, the hull
/// material-free, the render mesh material-bearing.
fn good_glb() -> Value {
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [2]}],
        "nodes": [
            {"name": "UCX_Crate_01", "mesh": 0},
            {"name": "SOCKET_Crate_01"},
            {"name": "Crate", "mesh": 1, "children": [0, 1]}
        ],
        "meshes": [
            {"name": "HullMesh", "primitives": [{"attributes": {"POSITION": 0}}]},
            {"name": "CrateMesh", "primitives": [{"attributes": {"POSITION": 1}, "material": 0}]}
        ],
        "accessors": [
            accessor([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]),
            accessor([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5])
        ],
        "materials": [{"name": "M_Crate"}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 576}],
        "buffers": [{"byteLength": 576}]
    })
}

fn findings_for<'r>(report: &'r Report, convention: &str) -> Vec<&'r Finding> {
    report
        .findings
        .iter()
        .filter(|f| f.convention == convention)
        .collect()
}

fn check_glb(name: &str, doc: &Value) -> Report {
    check_bytes(name, &glb_bytes(doc))
}

// ----------------------------------------------------------------
// GLB: the passing form and per-convention violations
// ----------------------------------------------------------------

#[test]
fn glb_good_prop_passes() {
    let report = check_glb("Crate.glb", &good_glb());
    assert!(report.passed(), "report:\n{}", report.render());
}

#[test]
fn glb_kdop_and_primitive_forms_pass() {
    let mut doc = good_glb();
    doc["nodes"][0]["name"] = json!("UCX_Crate_DOP14-01");
    let report = check_glb("Crate.glb", &doc);
    assert!(report.passed(), "report:\n{}", report.render());

    // Add a fitted box (no index) and a capsule (indexed).
    let mut doc = good_glb();
    doc["nodes"]
        .as_array_mut()
        .expect("nodes")
        .push(json!({"name": "UBX_Crate", "mesh": 0}));
    doc["nodes"]
        .as_array_mut()
        .expect("nodes")
        .push(json!({"name": "UCP_Crate_01", "mesh": 0}));
    doc["nodes"][2]["children"] = json!([0, 1, 3, 4]);
    let report = check_glb("Crate.glb", &doc);
    assert!(report.passed(), "report:\n{}", report.render());
}

#[test]
fn ue01_near_miss_and_non_mesh_collision() {
    let mut doc = good_glb();
    doc["nodes"][0]["name"] = json!("UCXCrate");
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-01").len(), 1);
    assert!(!report.passed());

    // A collision name on an empty (socket-shaped) node.
    let mut doc = good_glb();
    doc["nodes"][1]["name"] = json!("UCX_Crate_01");
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-01").len(), 1);
}

#[test]
fn ue02_bad_ucx_forms() {
    for bad in [
        "UCX_Crate_1",
        "UCX_Crate_001",
        "UCX_Crate_DOP99-01",
        "UCX__01",
    ] {
        let mut doc = good_glb();
        doc["nodes"][0]["name"] = json!(bad);
        let report = check_glb("Crate.glb", &doc);
        assert_eq!(
            findings_for(&report, "UE-02").len(),
            1,
            "{bad} should fail UE-02:\n{}",
            report.render()
        );
    }
}

#[test]
fn ue03_bad_primitive_forms() {
    for bad in ["USP_Crate", "UCP_Crate_1"] {
        let mut doc = good_glb();
        doc["nodes"][0]["name"] = json!(bad);
        let report = check_glb("Crate.glb", &doc);
        assert_eq!(
            findings_for(&report, "UE-03").len(),
            1,
            "{bad} should fail UE-03:\n{}",
            report.render()
        );
    }
}

#[test]
fn ue04_unbound_collision() {
    // Hull encodes a base that does not exist.
    let mut doc = good_glb();
    doc["nodes"][0]["name"] = json!("UCX_Ghost_01");
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-04").len(), 1);

    // Hull promoted to a scene root: no parent at all.
    let mut doc = good_glb();
    doc["scenes"][0]["nodes"] = json!([2, 0]);
    doc["nodes"][2]["children"] = json!([1]);
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-04").len(), 1);
}

#[test]
fn ue05_socket_forms() {
    // The generator's literal double-underscore form passes.
    let mut doc = good_glb();
    doc["nodes"][1]["name"] = json!("SOCKET__Crate_01");
    let report = check_glb("Crate.glb", &doc);
    assert!(report.passed(), "report:\n{}", report.render());

    // No index.
    let mut doc = good_glb();
    doc["nodes"][1]["name"] = json!("SOCKET_Crate");
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-05").len(), 1);

    // Socket name on a mesh node.
    let mut doc = good_glb();
    doc["nodes"][0]["name"] = json!("SOCKET_Crate_01");
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-05").len(), 1);
}

#[test]
fn ue06_root_translated() {
    let mut doc = good_glb();
    doc["nodes"][2]["translation"] = json!([0.5, 0.0, 0.0]);
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-06").len(), 1);

    // Same fact carried by a matrix.
    let mut doc = good_glb();
    doc["nodes"][2]
        .as_object_mut()
        .expect("node")
        .remove("translation");
    doc["nodes"][2]["matrix"] = json!([
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.25, 0.0, 0.0, 1.0
    ]);
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-06").len(), 1);
}

#[test]
fn ue07_ground_pivot() {
    // Base sunk below the ground plane.
    let mut doc = good_glb();
    doc["accessors"][1] = accessor([-0.5, -0.25, -0.5], [0.5, 1.0, 0.5]);
    let report = check_glb("Crate.glb", &doc);
    assert!(!findings_for(&report, "UE-07").is_empty());

    // Off-centre horizontally.
    let mut doc = good_glb();
    doc["accessors"][1] = accessor([-0.1, 0.0, -0.5], [0.9, 1.0, 0.5]);
    let report = check_glb("Crate.glb", &doc);
    assert!(!findings_for(&report, "UE-07").is_empty());
}

#[test]
fn ue10_collision_with_material() {
    let mut doc = good_glb();
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    let report = check_glb("Crate.glb", &doc);
    assert_eq!(findings_for(&report, "UE-10").len(), 1);
}

#[test]
fn ue11_file_name_binding() {
    let report = check_glb("Other.glb", &good_glb());
    assert_eq!(findings_for(&report, "UE-11").len(), 1);

    // Blender's clean_name form binds: root "My Crate" is
    // written to My_Crate.<format>.
    let mut doc = good_glb();
    doc["nodes"][2]["name"] = json!("My Crate");
    doc["nodes"][0]["name"] = json!("UCX_My Crate_01");
    doc["nodes"][1]["name"] = json!("SOCKET_My Crate_01");
    let report = check_glb("My_Crate.glb", &doc);
    assert!(report.passed(), "report:\n{}", report.render());
}

#[test]
fn unreadable_inputs_are_reports_not_errors() {
    let report = check_bytes("junk.glb", b"not an asset at all");
    assert!(report.read_error.is_some());
    assert!(!report.passed());

    let mut truncated = glb_bytes(&good_glb());
    truncated.truncate(20);
    let report = check_bytes("Crate.glb", &truncated);
    assert!(report.read_error.is_some());
}

#[test]
fn glb_determinism_twin_run() {
    let bytes = glb_bytes(&good_glb());
    let a = check_bytes("Crate.glb", &bytes).render();
    let b = check_bytes("Crate.glb", &bytes).render();
    assert_eq!(a, b);
}

// ----------------------------------------------------------------
// FBX fixture writer (32-bit records, version 7400)
// ----------------------------------------------------------------

enum WProp {
    I(i32),
    L(i64),
    D(f64),
    S(String),
    ArrD(Vec<f64>),
}

struct WNode {
    name: String,
    props: Vec<WProp>,
    children: Vec<WNode>,
}

fn w(name: &str, props: Vec<WProp>, children: Vec<WNode>) -> WNode {
    WNode {
        name: name.to_string(),
        props,
        children,
    }
}

fn prop_size(p: &WProp) -> usize {
    match p {
        WProp::I(_) => 5,
        WProp::L(_) | WProp::D(_) => 9,
        WProp::S(s) => 5 + s.len(),
        WProp::ArrD(v) => 13 + v.len() * 8,
    }
}

fn node_size(n: &WNode) -> usize {
    let mut size = 13 + n.name.len();
    size += n.props.iter().map(prop_size).sum::<usize>();
    size += n.children.iter().map(node_size).sum::<usize>();
    if !n.children.is_empty() {
        size += 13; // null record
    }
    size
}

fn write_prop(out: &mut Vec<u8>, p: &WProp) {
    match p {
        WProp::I(v) => {
            out.push(b'I');
            out.extend_from_slice(&v.to_le_bytes());
        }
        WProp::L(v) => {
            out.push(b'L');
            out.extend_from_slice(&v.to_le_bytes());
        }
        WProp::D(v) => {
            out.push(b'D');
            out.extend_from_slice(&v.to_le_bytes());
        }
        WProp::S(s) => {
            out.push(b'S');
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
        WProp::ArrD(v) => {
            out.push(b'd');
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // encoding 0
            out.extend_from_slice(&((v.len() * 8) as u32).to_le_bytes());
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
}

fn write_node(out: &mut Vec<u8>, n: &WNode) {
    let end = out.len() + node_size(n);
    out.extend_from_slice(&(end as u32).to_le_bytes());
    out.extend_from_slice(&(n.props.len() as u32).to_le_bytes());
    let prop_bytes: usize = n.props.iter().map(prop_size).sum();
    out.extend_from_slice(&(prop_bytes as u32).to_le_bytes());
    out.push(n.name.len() as u8);
    out.extend_from_slice(n.name.as_bytes());
    for p in &n.props {
        write_prop(out, p);
    }
    for child in &n.children {
        write_node(out, child);
    }
    if !n.children.is_empty() {
        out.extend_from_slice(&[0u8; 13]);
    }
}

fn fbx_bytes(top: Vec<WNode>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"Kaydara FBX Binary  ");
    out.extend_from_slice(&[0x00, 0x1A, 0x00]);
    out.extend_from_slice(&7400u32.to_le_bytes());
    for node in &top {
        write_node(&mut out, node);
    }
    out.extend_from_slice(&[0u8; 13]); // trailing null record
    out
}

fn p70(pairs: Vec<(&str, &str, WProp)>) -> WNode {
    let children = pairs
        .into_iter()
        .map(|(name, ty, value)| {
            w(
                "P",
                vec![
                    WProp::S(name.to_string()),
                    WProp::S(ty.to_string()),
                    WProp::S(String::new()),
                    WProp::S(String::new()),
                    value,
                ],
                vec![],
            )
        })
        .collect();
    w("Properties70", vec![], children)
}

fn box_verts() -> Vec<f64> {
    let mut v = Vec::new();
    for i in 0..8 {
        v.push(if i & 1 == 0 { -0.5 } else { 0.5 });
        v.push(if i & 2 == 0 { 0.0 } else { 1.0 });
        v.push(if i & 4 == 0 { -0.5 } else { 0.5 });
    }
    v
}

/// A convention-clean FBX, mirroring the GamePrep Unreal5
/// specimens: Y-up/Z-front frame, UnitScaleFactor 100, the prop
/// model at the root, its UCX hull parented to it.
fn good_fbx() -> Vec<WNode> {
    let globals = w(
        "GlobalSettings",
        vec![],
        vec![p70(vec![
            ("UpAxis", "int", WProp::I(1)),
            ("UpAxisSign", "int", WProp::I(1)),
            ("FrontAxis", "int", WProp::I(2)),
            ("FrontAxisSign", "int", WProp::I(1)),
            ("CoordAxis", "int", WProp::I(0)),
            ("CoordAxisSign", "int", WProp::I(1)),
            ("UnitScaleFactor", "double", WProp::D(100.0)),
        ])],
    );
    let model = |id: i64, name: &str| {
        w(
            "Model",
            vec![
                WProp::L(id),
                WProp::S(format!("{name}\u{0}\u{1}Mesh")),
                WProp::S("Mesh".to_string()),
            ],
            vec![],
        )
    };
    let geometry = |id: i64| {
        w(
            "Geometry",
            vec![
                WProp::L(id),
                WProp::S("Geometry\u{0}\u{1}Mesh".to_string()),
                WProp::S(String::new()),
            ],
            vec![w("Vertices", vec![WProp::ArrD(box_verts())], vec![])],
        )
    };
    let conn = |child: i64, parent: i64| {
        w(
            "C",
            vec![
                WProp::S("OO".to_string()),
                WProp::L(child),
                WProp::L(parent),
            ],
            vec![],
        )
    };
    vec![
        globals,
        w(
            "Objects",
            vec![],
            vec![
                model(100, "Crate"),
                model(101, "UCX_Crate_01"),
                geometry(200),
                geometry(201),
            ],
        ),
        w(
            "Connections",
            vec![],
            vec![conn(200, 100), conn(201, 101), conn(101, 100), conn(100, 0)],
        ),
    ]
}

fn check_fbx(name: &str, top: Vec<WNode>) -> Report {
    check_bytes(name, &fbx_bytes(top))
}

#[test]
fn fbx_good_prop_passes() {
    let report = check_fbx("Crate.fbx", good_fbx());
    assert!(report.passed(), "report:\n{}", report.render());
}

#[test]
fn ue08_ue09_fbx_globals() {
    // Z-up frame.
    let mut top = good_fbx();
    top[0].children[0].children[0].props[4] = WProp::I(2);
    let report = check_fbx("Crate.fbx", top);
    assert_eq!(findings_for(&report, "UE-08").len(), 1);

    // Metre-declared units.
    let mut top = good_fbx();
    top[0].children[0].children[6].props[4] = WProp::D(1.0);
    let report = check_fbx("Crate.fbx", top);
    assert_eq!(findings_for(&report, "UE-09").len(), 1);
}

#[test]
fn ue02_ue04_fbx_variants() {
    // Badly numbered hull.
    let mut top = good_fbx();
    top[1].children[1].props[1] = WProp::S("UCX_Crate_1\u{0}\u{1}Mesh".to_string());
    let report = check_fbx("Crate.fbx", top);
    assert_eq!(findings_for(&report, "UE-02").len(), 1);

    // Hull parented to the root instead of its prop.
    let mut top = good_fbx();
    top[2].children[2].props[2] = WProp::L(0);
    let report = check_fbx("Crate.fbx", top);
    assert_eq!(findings_for(&report, "UE-04").len(), 1);
}

#[test]
fn fbx_determinism_twin_run() {
    let bytes = fbx_bytes(good_fbx());
    let a = check_bytes("Crate.fbx", &bytes).render();
    let b = check_bytes("Crate.fbx", &bytes).render();
    assert_eq!(a, b);
}

// ----------------------------------------------------------------
// The GamePrep demo corpus (positive corpus)
// ----------------------------------------------------------------

#[test]
fn gameprep_corpus() {
    let Ok(dir) = std::env::var("UECHECK_GAMEPREP_DIR") else {
        eprintln!(
            "UECHECK_GAMEPREP_DIR unset: GamePrep corpus not run \
             (the brokered battery run sets it; see the build record)"
        );
        return;
    };
    let props = ["DungeonPillar", "RuinedWall", "TreasureCrate"];
    let mut checked = 0;
    for prop in props {
        for (sub, ext) in [("Godot4", "glb"), ("Unity", "glb"), ("Unreal5", "fbx")] {
            let path = format!("{dir}/{sub}/{prop}/{prop}.{ext}");
            let bytes = std::fs::read(&path).expect("corpus file readable");
            let report = check_bytes(&format!("{prop}.{ext}"), &bytes);
            assert!(
                report.passed(),
                "GamePrep specimen {path} must pass:\n{}",
                report.render()
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 9);
}
