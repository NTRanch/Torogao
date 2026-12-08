//! Gates for the sprite runtime consumer (consumer-coverage
//! census class 5, 2026-12-08): sprite bindings declared by the
//! estate `EXT_SECT` extension `ai.qompass.torogao.sprites`,
//! resolved to atlas cell selections by the evaluator.
//!
//! Semantics mirror the lumen extract: the binding's cell
//! parameter's x value rounds to the nearest cell, clamped into
//! the binding's cell count; non-finite or non-positive values
//! select cell 0; cell rectangles follow the atlas grid
//! (`columns` columns over `cells` cells, row-major from the
//! top-left).
//!
//! Split per estate law: validation (resolution does what the
//! rule says, at rest and across frames), planted controls (a
//! changed input MUST change the selection; a removed binding
//! MUST remove it), determinism (twin runs byte-identical), and
//! adversarial load refusals.

use torogao_rig::math::Vec2;
use torogao_rig::model::{Node, NodeKind, Param, Puppet, SpriteBinding, TransformOffset};
use torogao_rig::sprite::{cell_rect, select_cell};
use torogao_rig::{Evaluator, load_inp};

// ----------------------------------------------------------------
// Fixture construction (in-code puppets)
// ----------------------------------------------------------------

fn node(uuid: u32, name: &str, parent: Option<usize>) -> Node {
    Node {
        uuid,
        name: name.to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset::default(),
        lock_to_root: false,
        parent,
        children: Vec::new(),
        kind: NodeKind::Group,
    }
}

fn cell_param(default: f32) -> Param {
    Param {
        uuid: 10,
        name: "ParamCell".to_owned(),
        is_vec2: false,
        min: Vec2::new(0.0, 0.0),
        max: Vec2::new(64.0, 0.0),
        defaults: Vec2::new(default, 0.0),
        axis_points: [vec![0.0, 1.0], vec![0.0]],
        bindings: Vec::new(),
    }
}

/// Root + one group child "sheet", one scalar param ParamCell,
/// and the given sprite bindings over node 1 / param 0.
fn puppet(bindings: Vec<SpriteBinding>, default: f32) -> Puppet {
    let mut root = node(1, "root", None);
    root.children = vec![1];
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes: vec![root, node(2, "sheet", Some(0))],
        params: vec![cell_param(default)],
        textures: Vec::new(),
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints: Vec::new(),
        softbody: None,
        skin: None,
        part_sets: Vec::new(),
        sprites: bindings,
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

fn binding(cells: u32, columns: u32) -> SpriteBinding {
    SpriteBinding {
        node: 1,
        atlas: "atlas/sheet.png".to_owned(),
        cell_parameter: 0,
        cells,
        columns,
    }
}

/// Drive one frame with ParamCell = `value` and return the
/// single binding's selected cell.
fn cell_at(ev: &mut Evaluator, value: f32) -> u32 {
    ev.begin_frame();
    ev.set_param("ParamCell", Vec2::new(value, 0.0))
        .expect("fixture param exists");
    ev.end_frame(0.0);
    let selections = ev.sprite_selections();
    assert_eq!(selections.len(), 1, "one binding, one selection");
    selections[0].cell
}

// ----------------------------------------------------------------
// Validation: the selection rule
// ----------------------------------------------------------------

#[test]
fn selection_rule_rounds_and_clamps() {
    let mut ev = Evaluator::new(puppet(vec![binding(24, 6)], 0.0));
    assert_eq!(cell_at(&mut ev, 0.0), 0);
    assert_eq!(cell_at(&mut ev, 2.4), 2);
    assert_eq!(cell_at(&mut ev, 2.5), 3, "round half up (away from zero)");
    assert_eq!(cell_at(&mut ev, 7.0), 7);
    assert_eq!(cell_at(&mut ev, 23.4), 23);
    assert_eq!(
        cell_at(&mut ev, 23.6),
        23,
        "rounds to 24, clamps to last cell"
    );
    assert_eq!(
        cell_at(&mut ev, 64.0),
        23,
        "top of range clamps to last cell"
    );
    assert_eq!(cell_at(&mut ev, -3.0), 0, "non-positive selects cell 0");
    assert_eq!(cell_at(&mut ev, f32::NAN), 0, "NaN selects cell 0");
    assert_eq!(
        cell_at(&mut ev, f32::INFINITY),
        0,
        "non-finite selects cell 0"
    );
    assert_eq!(cell_at(&mut ev, f32::NEG_INFINITY), 0);
}

#[test]
fn select_cell_unit_rule() {
    assert_eq!(select_cell(0.49, 24), 0);
    assert_eq!(select_cell(0.5, 24), 1);
    assert_eq!(
        select_cell(1.0e30, 24),
        23,
        "huge finite saturates then clamps"
    );
    assert_eq!(
        select_cell(3.0, 1),
        0,
        "a one-cell atlas always selects cell 0"
    );
}

#[test]
fn rest_pose_selection_uses_param_defaults() {
    // No frame driven: the construction (rest) evaluation must
    // already carry the selection the defaults imply.
    let ev = Evaluator::new(puppet(vec![binding(24, 6)], 5.0));
    let selections = ev.sprite_selections();
    assert_eq!(selections.len(), 1);
    assert_eq!(selections[0].node, 1);
    assert_eq!(selections[0].atlas, "atlas/sheet.png");
    assert_eq!(selections[0].cell, 5);
}

#[test]
fn selection_rides_node_and_atlas_identity() {
    let mut ev = Evaluator::new(puppet(vec![binding(24, 6)], 0.0));
    ev.begin_frame();
    ev.set_param("ParamCell", Vec2::new(11.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    let selection = &ev.sprite_selections()[0];
    assert_eq!(ev.model().nodes[selection.node].name, "sheet");
    assert_eq!(selection.atlas, "atlas/sheet.png");
    assert_eq!(selection.cell, 11);
}

#[test]
fn cell_rect_grid_math() {
    // 6 columns over 24 cells = 4 rows; a 600x400 atlas divides
    // into 100x100 cells.
    let rect = cell_rect(6, 24, 0, 600, 400).expect("cell 0 resolves");
    assert_eq!((rect.x, rect.y, rect.width, rect.height), (0, 0, 100, 100));
    let rect = cell_rect(6, 24, 7, 600, 400).expect("cell 7 resolves");
    assert_eq!((rect.x, rect.y), (100, 100), "cell 7 = column 1, row 1");
    let rect = cell_rect(6, 24, 23, 600, 400).expect("cell 23 resolves");
    assert_eq!((rect.x, rect.y), (500, 300), "cell 23 = column 5, row 3");
    // Refusals: torn grids and out-of-range cells never resolve.
    assert_eq!(
        cell_rect(6, 24, 7, 601, 400).unwrap_err().code,
        "TRG-SPR-001",
        "atlas width not divisible by the grid"
    );
    assert_eq!(
        cell_rect(6, 24, 24, 600, 400).unwrap_err().code,
        "TRG-SPR-001"
    );
    assert_eq!(
        cell_rect(5, 24, 0, 600, 400).unwrap_err().code,
        "TRG-SPR-001"
    );
    assert_eq!(
        cell_rect(0, 24, 0, 600, 400).unwrap_err().code,
        "TRG-SPR-001"
    );
}

// ----------------------------------------------------------------
// Planted controls: input changes MUST change the output
// ----------------------------------------------------------------

#[test]
fn planted_control_value_change_changes_cell() {
    let mut ev = Evaluator::new(puppet(vec![binding(24, 6)], 0.0));
    let before = cell_at(&mut ev, 3.0);
    let after = cell_at(&mut ev, 4.0);
    assert_eq!(before, 3);
    assert_eq!(after, 4);
    assert_ne!(before, after, "the channel input drives the selection");
}

#[test]
fn planted_control_binding_removed_removes_selection() {
    let with = Evaluator::new(puppet(vec![binding(24, 6)], 5.0));
    let without = Evaluator::new(puppet(Vec::new(), 5.0));
    assert_eq!(with.sprite_selections().len(), 1);
    assert!(
        without.sprite_selections().is_empty(),
        "removing the binding must change the output (no selections)"
    );
}

#[test]
fn planted_control_cell_count_changes_clamp() {
    let mut small = Evaluator::new(puppet(vec![binding(24, 6)], 0.0));
    let mut large = Evaluator::new(puppet(vec![binding(48, 8)], 0.0));
    assert_eq!(cell_at(&mut small, 30.0), 23, "24 cells clamp at 23");
    assert_eq!(cell_at(&mut large, 30.0), 30, "48 cells reach cell 30");
}

// ----------------------------------------------------------------
// Determinism: twin runs
// ----------------------------------------------------------------

#[test]
fn twin_run_selections_identical_and_serialize_byte_identical() {
    let drive = || {
        let mut ev = Evaluator::new(puppet(vec![binding(24, 6), binding(12, 4)], 1.0));
        let mut frames = Vec::new();
        for value in [0.0, 3.5, 9.0, 23.6, -1.0, 12.25] {
            ev.begin_frame();
            ev.set_param("ParamCell", Vec2::new(value, 0.0)).unwrap();
            ev.end_frame(0.0);
            frames.push(
                ev.sprite_selections()
                    .iter()
                    .map(|s| s.cell)
                    .collect::<Vec<u32>>(),
            );
        }
        (frames, ev.sprite_selections().to_vec())
    };
    let (frames_a, selections_a) = drive();
    let (frames_b, selections_b) = drive();
    assert_eq!(frames_a, frames_b);
    assert_eq!(selections_a, selections_b);
    let serialize = |selections: &[torogao_rig::sprite::SpriteSelection]| {
        serde_json::to_string(
            &selections
                .iter()
                .map(|s| serde_json::json!({"node": s.node, "atlas": s.atlas, "cell": s.cell}))
                .collect::<Vec<_>>(),
        )
        .expect("serialize")
    };
    assert_eq!(
        serialize(&selections_a),
        serialize(&selections_b),
        "serialized selections are byte-identical"
    );
}

// ----------------------------------------------------------------
// INP byte fixtures (load-level gates)
// ----------------------------------------------------------------

fn be32(v: usize) -> [u8; 4] {
    (v as u32).to_be_bytes()
}

/// Minimal INP container: root with one part child "sheet", one
/// scalar param ParamCell [0, 64], the given EXT_SECT entries.
fn inp_bytes(extensions: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let payload = concat!(
        "{\"nodes\":{\"uuid\":1,\"name\":\"root\",\"type\":\"Node\",\"children\":[",
        "{\"uuid\":2,\"name\":\"sheet\",\"type\":\"Part\",",
        "\"mesh\":{\"verts\":[0,0,10,0,10,10,0,10],\"uvs\":[0,0,1,0,1,1,0,1],\"indices\":[0,1,2,0,2,3]},\"textures\":[]}]},",
        "\"param\":[{\"uuid\":10,\"name\":\"ParamCell\",\"is_vec2\":false,",
        "\"min\":[0,0],\"max\":[64,0],\"defaults\":[0,0],",
        "\"axis_points\":[[0,1],[0]],\"bindings\":[]}]}"
    );
    let mut out = Vec::new();
    out.extend_from_slice(b"TRNSRTS\0");
    out.extend_from_slice(&be32(payload.len()));
    out.extend_from_slice(payload.as_bytes());
    out.extend_from_slice(b"TEX_SECT");
    out.extend_from_slice(&be32(0));
    if !extensions.is_empty() {
        out.extend_from_slice(b"EXT_SECT");
        out.extend_from_slice(&be32(extensions.len()));
        for (name, payload) in extensions {
            out.extend_from_slice(&be32(name.len()));
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&be32(payload.len()));
            out.extend_from_slice(payload);
        }
    }
    out
}

const SPRITES_EXT: &str = "ai.qompass.torogao.sprites";

fn sprites_payload(bindings_json: &str) -> Vec<u8> {
    format!("{{\"version\":1,\"sprites\":[{bindings_json}]}}").into_bytes()
}

fn load_err(payload: Vec<u8>) -> torogao_rig::RigError {
    let bytes = inp_bytes(&[(SPRITES_EXT, payload)]);
    load_inp(&bytes).expect_err("load must refuse")
}

#[test]
fn load_resolves_bindings_to_arena_indices() {
    let payload = sprites_payload(
        "{\"node\":\"sheet\",\"atlas\":\"atlas/sheet.png\",\"cell_parameter\":\"ParamCell\",\"cells\":24,\"columns\":6}",
    );
    let bytes = inp_bytes(&[
        (SPRITES_EXT, payload),
        ("com.example.other", b"junk".to_vec()),
    ]);
    let model = load_inp(&bytes).expect("valid estate section loads");
    assert_eq!(model.sprites.len(), 1);
    let sprite = &model.sprites[0];
    assert_eq!(sprite.node, 1);
    assert_eq!(sprite.atlas, "atlas/sheet.png");
    assert_eq!(sprite.cell_parameter, 0);
    assert_eq!(sprite.cells, 24);
    assert_eq!(sprite.columns, 6);

    // And it evaluates through the loaded document.
    let mut ev = Evaluator::new(model);
    assert_eq!(cell_at(&mut ev, 13.0), 13);
}

#[test]
fn load_defaults_cells_and_columns() {
    // cells omitted -> 24 (the lumen default); columns omitted
    // -> cells (a single row).
    let payload = sprites_payload(
        "{\"node\":\"sheet\",\"atlas\":\"a.png\",\"cell_parameter\":\"ParamCell\"}",
    );
    let model = load_inp(&inp_bytes(&[(SPRITES_EXT, payload)])).expect("loads");
    assert_eq!(model.sprites[0].cells, 24);
    assert_eq!(model.sprites[0].columns, 24);
}

#[test]
fn no_section_no_bindings_no_selections() {
    let bytes = inp_bytes(&[("com.example.other", b"junk".to_vec())]);
    let model = load_inp(&bytes).expect("foreign sections load as before");
    assert!(model.sprites.is_empty());
    let ev = Evaluator::new(model);
    assert!(ev.sprite_selections().is_empty());
}

// ----------------------------------------------------------------
// Adversarial: load refusals
// ----------------------------------------------------------------

#[test]
fn bogus_node_refuses_at_load() {
    let payload =
        sprites_payload("{\"node\":\"nope\",\"atlas\":\"a.png\",\"cell_parameter\":\"ParamCell\"}");
    assert_eq!(load_err(payload).code, "TRG-EXT-002");
}

#[test]
fn bogus_cell_parameter_refuses_at_load() {
    let payload = sprites_payload(
        "{\"node\":\"sheet\",\"atlas\":\"a.png\",\"cell_parameter\":\"ParamNope\"}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-002");
}

#[test]
fn zero_cells_refuses_at_load() {
    let payload = sprites_payload(
        "{\"node\":\"sheet\",\"atlas\":\"a.png\",\"cell_parameter\":\"ParamCell\",\"cells\":0}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
}

#[test]
fn non_dividing_columns_refuse_at_load() {
    // 5 columns cannot divide 24 cells: the grid would be torn,
    // so import refuses semantically (TRG-EXT-003) instead of
    // letting evaluation resolve a partial row.
    let payload = sprites_payload(
        "{\"node\":\"sheet\",\"atlas\":\"a.png\",\"cell_parameter\":\"ParamCell\",\"cells\":24,\"columns\":5}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-003");
}

#[test]
fn duplicate_section_refuses_at_load() {
    let payload = sprites_payload("");
    let bytes = inp_bytes(&[(SPRITES_EXT, payload.clone()), (SPRITES_EXT, payload)]);
    let err = load_inp(&bytes).expect_err("duplicate section must refuse");
    assert_eq!(err.code, "TRG-EXT-001");
}

#[test]
fn wrong_version_refuses_at_load() {
    let payload = b"{\"version\":2,\"sprites\":[]}".to_vec();
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
}

#[test]
fn binding_count_over_cap_refuses_at_load() {
    let one = "{\"node\":\"sheet\",\"atlas\":\"a.png\",\"cell_parameter\":\"ParamCell\"}";
    let many = vec![one; 65].join(",");
    assert_eq!(load_err(sprites_payload(&many)).code, "TRG-EXT-001");
}

#[test]
fn empty_atlas_refuses_at_load() {
    let payload =
        sprites_payload("{\"node\":\"sheet\",\"atlas\":\"\",\"cell_parameter\":\"ParamCell\"}");
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
}
