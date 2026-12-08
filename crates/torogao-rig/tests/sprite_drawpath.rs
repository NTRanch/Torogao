//! Gates for the sprite draw-path wiring (follow-on to the
//! sprite runtime consumer, consumer-coverage class 5): the
//! evaluator's cell selections are consumed by torogao-rig's CPU
//! rasterizer — atlas textures registered in `SpriteAtlases`
//! are sampled for a bound node through the frame's selected
//! cell (`render_frame_with_sprites`).
//!
//! Fixture: a synthetic 2x2 atlas whose four cells are solid,
//! mutually distinct colours, and a one-part puppet whose quad
//! carries the binding. Every drawn-cell claim is checked at
//! pixel level against the fixture cell the evaluator selected
//! (via `cell_rect`), never merely "frames differ".
//!
//! Split per estate law: validation, planted controls (binding
//! removal, cell-count widening, non-finite parameter),
//! determinism (twin-run byte-identity), adversarial (torn
//! atlas refusal).
//!
//! SENTINEL INJECTION POINT: a verifier-owned sentinel pair
//! (one must-pass check, one must-fail check, chosen by the
//! verifier and unknown to this lane in advance) enters this
//! harness by appending entries to `verifier_sentinels()` in
//! this file and re-running the suite: `sentinel_pair_slot`
//! asserts every injected must-pass entry holds and every
//! injected must-fail entry does not. The lane ships the slot
//! empty; supplying the pair is the verifier's act.

use torogao_rig::math::Vec2;
use torogao_rig::model::{
    Drawable, Mesh, Node, NodeKind, Param, Part, Puppet, SpriteBinding, TransformOffset,
};
use torogao_rig::render::{SpriteAtlases, render_frame_with_sprites};
use torogao_rig::sprite::cell_rect;
use torogao_rig::texture::Texture;
use torogao_rig::{Canvas, Evaluator, render_frame};

// ----------------------------------------------------------------
// Fixture construction (synthetic, estate-generated only)
// ----------------------------------------------------------------

/// Cell colours of the 2x2 fixture atlas, row-major from the
/// top-left: cell 0 red, 1 green, 2 blue, 3 yellow.
const CELL_COLORS: [[u8; 4]; 4] = [
    [255, 0, 0, 255],
    [0, 255, 0, 255],
    [0, 0, 255, 255],
    [255, 255, 0, 255],
];
/// The bound part's embedded albedo colour (magenta): what the
/// node draws when no sheet is sampled for it.
const FALLBACK: [u8; 4] = [255, 0, 255, 255];
const CELL_PX: u32 = 8;

/// Atlas of `columns` x `rows` cells, each CELL_PX square, cell
/// n filled with CELL_COLORS[n % 4] (the 8-cell widening
/// fixture cycles the palette; cells 4..8 reuse colours but the
/// widening gate only needs cell 5 vs the clamped cell 3,
/// whose colours differ).
fn atlas_texture(columns: u32, rows: u32) -> Texture {
    let width = columns * CELL_PX;
    let height = rows * CELL_PX;
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for cell in 0..(columns * rows) {
        let color = CELL_COLORS[(cell % 4) as usize];
        let cx = (cell % columns) * CELL_PX;
        let cy = (cell / columns) * CELL_PX;
        for y in cy..cy + CELL_PX {
            for x in cx..cx + CELL_PX {
                let base = ((y * width + x) * 4) as usize;
                rgba[base..base + 4].copy_from_slice(&color);
            }
        }
    }
    Texture {
        width,
        height,
        rgba,
    }
}

fn node(uuid: u32, name: &str, parent: Option<usize>, kind: NodeKind) -> Node {
    Node {
        uuid,
        name: name.to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset::default(),
        lock_to_root: false,
        parent,
        children: Vec::new(),
        kind,
    }
}

fn quad_mesh() -> Mesh {
    Mesh {
        verts: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ],
        uvs: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        origin: Vec2::ZERO,
    }
}

/// Root + one part child "sheet" (embedded magenta albedo),
/// ParamCell, and the given sprite bindings over node 1.
fn puppet(bindings: Vec<SpriteBinding>) -> Puppet {
    let mut root = node(1, "root", None, NodeKind::Group);
    root.children = vec![1];
    let part = node(
        2,
        "sheet",
        Some(0),
        NodeKind::Part(Part {
            mesh: quad_mesh(),
            drawable: Drawable::default(),
            texture_slots: [Some(0), None, None],
        }),
    );
    let fallback = Texture {
        width: 4,
        height: 4,
        rgba: FALLBACK.repeat(16),
    };
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes: vec![root, part],
        params: vec![Param {
            uuid: 10,
            name: "ParamCell".to_owned(),
            is_vec2: false,
            min: Vec2::new(0.0, 0.0),
            max: Vec2::new(64.0, 0.0),
            defaults: Vec2::ZERO,
            axis_points: [vec![0.0, 1.0], vec![0.0]],
            bindings: Vec::new(),
        }],
        textures: vec![fallback],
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

fn registry(atlas: Texture) -> SpriteAtlases {
    let mut atlases = SpriteAtlases::new();
    atlases.register("atlas/sheet.png", atlas);
    atlases
}

/// Drive one frame at ParamCell = `value`, render it through
/// the sprite draw path, and return the canvas plus the cell
/// the evaluator selected.
fn drawn_frame(ev: &mut Evaluator, atlases: &SpriteAtlases, value: f32) -> (Canvas, u32) {
    ev.begin_frame();
    ev.set_param("ParamCell", Vec2::new(value, 0.0))
        .expect("fixture param exists");
    ev.end_frame(0.0);
    let cell = ev.sprite_selections()[0].cell;
    let canvas = render_frame_with_sprites(ev, 40, 40, 1.0, atlases).expect("frame renders");
    (canvas, cell)
}

/// The pixel at the centre of the drawn quad (screen 25,25 for
/// a 40x40 canvas at scale 1: the quad covers 20..30).
fn centre(canvas: &Canvas) -> [u8; 4] {
    canvas.pixel(25, 25)
}

/// Expected drawn colour for `cell`: read back from the atlas
/// fixture itself at the centre of the rect `cell_rect`
/// resolves — the drawn pixel must equal the selected cell's
/// own content, not a hard-coded guess.
fn expected_color(atlas: &Texture, binding: &SpriteBinding, cell: u32) -> [u8; 4] {
    let rect = cell_rect(
        binding.columns,
        binding.cells,
        cell,
        atlas.width,
        atlas.height,
    )
    .expect("fixture grid divides");
    let x = rect.x + rect.width / 2;
    let y = rect.y + rect.height / 2;
    let base = ((y * atlas.width + x) * 4) as usize;
    atlas.rgba[base..base + 4].try_into().unwrap()
}

// ----------------------------------------------------------------
// Validation: the drawn cell is the selected cell
// ----------------------------------------------------------------

#[test]
fn drawn_cell_matches_evaluator_selection_for_each_cell() {
    let atlas = atlas_texture(2, 2);
    let atlases = registry(atlas.clone());
    let b = binding(4, 2);
    let mut ev = Evaluator::new(puppet(vec![b.clone()]));
    for value in [0.0, 1.0, 2.0, 3.0] {
        let (canvas, cell) = drawn_frame(&mut ev, &atlases, value);
        assert_eq!(cell, value as u32);
        assert_eq!(
            centre(&canvas),
            expected_color(&atlas, &b, cell),
            "value {value}: drawn centre pixel must be cell {cell}'s content"
        );
        assert_eq!(centre(&canvas), CELL_COLORS[cell as usize]);
    }
}

#[test]
fn parameter_change_provably_changes_the_drawn_cell() {
    let atlases = registry(atlas_texture(2, 2));
    let mut ev = Evaluator::new(puppet(vec![binding(4, 2)]));
    let (frame_a, cell_a) = drawn_frame(&mut ev, &atlases, 0.0);
    let (frame_b, cell_b) = drawn_frame(&mut ev, &atlases, 2.0);
    assert_ne!(cell_a, cell_b);
    assert_ne!(frame_a.pixels, frame_b.pixels, "drawn frames must differ");
    assert_eq!(centre(&frame_a), CELL_COLORS[0]);
    assert_eq!(centre(&frame_b), CELL_COLORS[2]);
}

// ----------------------------------------------------------------
// Planted controls
// ----------------------------------------------------------------

#[test]
fn binding_removal_draws_without_the_sheet() {
    let atlases = registry(atlas_texture(2, 2));
    // No binding: the part draws its embedded albedo even with
    // an atlas registered.
    let mut ev = Evaluator::new(puppet(Vec::new()));
    ev.begin_frame();
    ev.set_param("ParamCell", Vec2::new(2.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    let canvas = render_frame_with_sprites(&ev, 40, 40, 1.0, &atlases).unwrap();
    assert_eq!(centre(&canvas), FALLBACK);
    // Binding present but atlas never registered: same fallback,
    // and identical to the plain render path.
    let mut ev = Evaluator::new(puppet(vec![binding(4, 2)]));
    ev.begin_frame();
    ev.set_param("ParamCell", Vec2::new(2.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    let empty = SpriteAtlases::new();
    let via_sprites = render_frame_with_sprites(&ev, 40, 40, 1.0, &empty).unwrap();
    assert_eq!(centre(&via_sprites), FALLBACK);
    assert_eq!(via_sprites, render_frame(&ev, 40, 40, 1.0));
}

#[test]
fn cell_count_widening_moves_the_drawn_clamp() {
    // cells=4: value 5 clamps to cell 3 (yellow).
    let atlases4 = registry(atlas_texture(2, 2));
    let mut ev = Evaluator::new(puppet(vec![binding(4, 2)]));
    let (canvas, cell) = drawn_frame(&mut ev, &atlases4, 5.0);
    assert_eq!(cell, 3);
    assert_eq!(centre(&canvas), CELL_COLORS[3]);
    // cells=8 over a 4x2 atlas: value 5 selects cell 5, whose
    // palette colour (index 5 % 4 = 1, green) differs from the
    // clamped cell 3 — the widening moved the drawn cell.
    let atlas8 = atlas_texture(4, 2);
    let atlases8 = registry(atlas8.clone());
    let b8 = binding(8, 4);
    let mut ev = Evaluator::new(puppet(vec![b8.clone()]));
    let (canvas, cell) = drawn_frame(&mut ev, &atlases8, 5.0);
    assert_eq!(cell, 5);
    assert_eq!(centre(&canvas), expected_color(&atlas8, &b8, 5));
    assert_eq!(centre(&canvas), CELL_COLORS[1]);
}

#[test]
fn nonfinite_parameter_draws_cell_zero() {
    let atlases = registry(atlas_texture(2, 2));
    let mut ev = Evaluator::new(puppet(vec![binding(4, 2)]));
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -3.0] {
        let (canvas, cell) = drawn_frame(&mut ev, &atlases, value);
        assert_eq!(cell, 0, "value {value} selects cell 0");
        assert_eq!(centre(&canvas), CELL_COLORS[0]);
    }
}

// ----------------------------------------------------------------
// Determinism
// ----------------------------------------------------------------

#[test]
fn rendered_sequence_is_twin_run_byte_identical() {
    let values = [0.0, 1.0, 2.0, 3.0, 2.0, 0.0];
    let run = || {
        let atlases = registry(atlas_texture(2, 2));
        let mut ev = Evaluator::new(puppet(vec![binding(4, 2)]));
        values
            .iter()
            .map(|&v| drawn_frame(&mut ev, &atlases, v).0.pixels)
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run(), "same inputs, byte-identical frames");
}

// ----------------------------------------------------------------
// Adversarial
// ----------------------------------------------------------------

#[test]
fn torn_atlas_refuses_instead_of_sampling() {
    // 15x16 atlas does not divide into the 2x2 grid.
    let torn = Texture {
        width: 15,
        height: 16,
        rgba: vec![255u8; 15 * 16 * 4],
    };
    let atlases = registry(torn);
    let mut ev = Evaluator::new(puppet(vec![binding(4, 2)]));
    ev.begin_frame();
    ev.set_param("ParamCell", Vec2::new(1.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    let err =
        render_frame_with_sprites(&ev, 40, 40, 1.0, &atlases).expect_err("torn grid must refuse");
    assert_eq!(err.code, "TRG-SPR-001");
}

// ----------------------------------------------------------------
// Sentinel slot (verifier-owned; see the module header)
// ----------------------------------------------------------------

/// One verifier-injected sentinel check: `(name, must_pass,
/// check)`.
type Sentinel = (&'static str, bool, fn() -> bool);

/// Verifier-injected sentinel checks. Empty as shipped by the
/// lane — the verifier appends its own pair here. Never
/// populate this from lane code.
fn verifier_sentinels() -> Vec<Sentinel> {
    Vec::new()
}

#[test]
fn sentinel_pair_slot() {
    for (name, must_pass, check) in verifier_sentinels() {
        assert_eq!(check(), must_pass, "sentinel {name}");
    }
}
