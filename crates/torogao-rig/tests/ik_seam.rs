//! Gates for GAP-09: the IK-pose seam gate (puppet-production
//! finding F5, on the F4 measurement method).
//!
//! Split per estate law: validation (the gate passes a sound
//! arm chain at IK-target extremes, with the F4 moving-frame
//! compensation and the 0.5 ratio floor of record) and
//! adversarial (a planted seam break fails BY NAME; hostile
//! gate inputs refuse with typed `TRG-SEAM-*` errors — never
//! panic, never a silent pass).
//!
//! Fixture: a two-bone arm in code — torso / upper / fore parts
//! as textured quads with 12 px overlaps at the shoulder and
//! elbow joints, a vec2 IK target parameter, analytic two-bone
//! IK with pole +y. Canvas 240x240 at scale 1 (model = px -
//! 120). Bone lengths 60 + 60; bind target (120, 0) is the
//! straight-arm rest pose.

use torogao_rig::Canvas;
use torogao_rig::ik_seam::{
    IK_SEAM_MIN_RATIO, IkSeamGateConfig, IkSeamWindow, IkTargetPose, ik_seam_gate, window_opaque,
};
use torogao_rig::math::Vec2;
use torogao_rig::model::{
    Constraint, Drawable, IkConstraint, IkTarget, Mesh, Node, NodeKind, Param, Part, Puppet,
    TransformOffset,
};
use torogao_rig::texture::Texture;

// ----------------------------------------------------------------
// Fixture construction (in-code puppets)
// ----------------------------------------------------------------

fn solid_texture() -> Texture {
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        rgba.extend_from_slice(&[200, 160, 90, 255]);
    }
    Texture {
        width: 4,
        height: 4,
        rgba,
    }
}

fn quad(x0: f32, y0: f32, x1: f32, y1: f32) -> Mesh {
    Mesh {
        verts: vec![
            Vec2::new(x0, y0),
            Vec2::new(x1, y0),
            Vec2::new(x1, y1),
            Vec2::new(x0, y1),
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

fn joint(uuid: u32, name: &str, parent: Option<usize>, tx: f32, ty: f32) -> Node {
    let mut n = node(uuid, name, parent, NodeKind::Group);
    n.offset.translation = torogao_rig::math::Vec3::new(tx, ty, 0.0);
    n
}

fn part(uuid: u32, name: &str, parent: Option<usize>, mesh: Mesh) -> Node {
    node(
        uuid,
        name,
        parent,
        NodeKind::Part(Part {
            mesh,
            drawable: Drawable::default(),
            texture_slots: [Some(0), None, None],
        }),
    )
}

/// How the forearm part is attached / cut in each fixture
/// variant.
#[derive(Clone, Copy, PartialEq)]
enum ForeVariant {
    /// Sound chain: fore part rides the elbow joint, overlapping
    /// both neighbours.
    Sound,
    /// Planted seam break: the fore part's mesh carries a
    /// +30 seam offset in local x — it starts 24 units past
    /// the elbow joint instead of overlapping it (the upper
    /// part ends at the joint line in this variant), so the
    /// elbow seam is a butt gap the peaks pull open.
    OffsetMesh,
    /// Planted seam break: the fore part is parented to the
    /// root instead of the elbow joint, so it does not follow
    /// the chain when the IK target moves.
    Detached,
}

fn arm_puppet(variant: ForeVariant) -> Puppet {
    let (fore_parent, fore_mesh, upper_mesh) = match variant {
        ForeVariant::Sound => (
            Some(2),
            quad(-6.0, -13.0, 66.0, 13.0),
            quad(-6.0, -13.0, 66.0, 13.0),
        ),
        ForeVariant::OffsetMesh => (
            Some(2),
            quad(24.0, -13.0, 96.0, 13.0),
            quad(-6.0, -13.0, 60.0, 13.0),
        ),
        ForeVariant::Detached => (
            Some(0),
            quad(54.0, -13.0, 126.0, 13.0),
            quad(-6.0, -13.0, 66.0, 13.0),
        ),
    };
    let nodes = vec![
        node(1, "root", None, NodeKind::Group),
        joint(2, "shoulder", Some(0), 0.0, 0.0),
        joint(3, "elbow", Some(1), 60.0, 0.0),
        joint(4, "wrist", Some(2), 60.0, 0.0),
        part(5, "torso", Some(0), quad(-70.0, -16.0, 6.0, 16.0)),
        part(6, "upper", Some(1), upper_mesh),
        part(7, "fore", fore_parent, fore_mesh),
    ];
    let target = Param {
        uuid: 10,
        name: "RaiseTarget".to_owned(),
        is_vec2: true,
        min: Vec2::new(-1000.0, -1000.0),
        max: Vec2::new(1000.0, 1000.0),
        defaults: Vec2::new(120.0, 0.0),
        axis_points: [vec![0.0, 1.0], vec![0.0, 1.0]],
        bindings: Vec::new(),
    };
    let sway = Param {
        uuid: 11,
        name: "Sway".to_owned(),
        is_vec2: false,
        min: Vec2::new(0.0, 0.0),
        max: Vec2::new(1.0, 0.0),
        defaults: Vec2::ZERO,
        axis_points: [vec![0.0, 1.0], vec![0.0]],
        bindings: Vec::new(),
    };
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes,
        params: vec![target, sway],
        textures: vec![solid_texture()],
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints: vec![Constraint::Ik(IkConstraint {
            name: "arm".to_owned(),
            root: 1,
            mid: 2,
            end: 3,
            target: IkTarget::Param(0),
            pole: Vec2::new(0.0, 1.0),
        })],
        softbody: None,
        skin: None,
        part_sets: Vec::new(),
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

fn poses() -> Vec<IkTargetPose> {
    [
        ("rest", 120.0, 0.0),
        ("peak_up", 60.0, -104.0),
        ("peak_down", 60.0, 104.0),
        ("beyond_reach", 240.0, 0.0),
        ("folded", 24.0, 0.0),
        ("mirrored", -60.0, -104.0),
    ]
    .iter()
    .map(|&(name, x, y)| IkTargetPose {
        name: name.to_owned(),
        target: Vec2::new(x, y),
    })
    .collect()
}

fn windows() -> Vec<IkSeamWindow> {
    vec![
        IkSeamWindow {
            name: "shoulder".to_owned(),
            partner_a: "torso".to_owned(),
            partner_b: "upper".to_owned(),
            rect: [106, 104, 134, 136],
        },
        IkSeamWindow {
            name: "elbow".to_owned(),
            partner_a: "upper".to_owned(),
            partner_b: "fore".to_owned(),
            rect: [166, 104, 194, 136],
        },
    ]
}

fn run(variant: ForeVariant) -> torogao_rig::ik_seam::IkSeamReport {
    ik_seam_gate(
        &arm_puppet(variant),
        "RaiseTarget",
        &poses(),
        &windows(),
        IkSeamGateConfig::new(240, 240, 1.0),
    )
    .expect("gate runs on the fixture")
}

// ----------------------------------------------------------------
// Validation
// ----------------------------------------------------------------

#[test]
fn sound_chain_passes_at_ik_extremes() {
    let report = run(ForeVariant::Sound);
    assert!(
        report.pass,
        "sound chain must pass; failures: {:?}",
        report.failures
    );
    assert_eq!(report.rows.len(), poses().len() * windows().len());
    assert_eq!(report.min_ratio, 0.5);
}

#[test]
fn rest_pose_ratio_is_exactly_one_with_zero_shift() {
    let report = run(ForeVariant::Sound);
    for row in report.rows.iter().filter(|r| r.pose == "rest") {
        assert_eq!(row.ratio_of_bind, 1.0, "rest row {row:?}");
        assert_eq!(row.window_shift, [0, 0], "rest row {row:?}");
    }
}

#[test]
fn gate_is_deterministic_twin_run() {
    assert_eq!(run(ForeVariant::Sound), run(ForeVariant::Sound));
}

#[test]
fn window_opaque_counts_alpha_and_clips_to_canvas() {
    let mut canvas = Canvas::new(4, 4);
    for i in 0..4 {
        canvas.pixels[(i * 4 + 3) as usize] = 255; // first row opaque
    }
    assert_eq!(window_opaque(&canvas, [0, 0, 4, 1]), 4);
    assert_eq!(window_opaque(&canvas, [0, 1, 4, 4]), 0);
    assert_eq!(window_opaque(&canvas, [-8, -8, 2, 1]), 2);
    assert_eq!(window_opaque(&canvas, [3, 0, 99, 99]), 1);
}

// ----------------------------------------------------------------
// Adversarial: planted seam breaks fail by name
// ----------------------------------------------------------------

#[test]
fn planted_seam_offset_fails_elbow_by_name() {
    let report = run(ForeVariant::OffsetMesh);
    assert!(!report.pass, "offset fore mesh must fail the gate");
    assert!(
        report.failures.iter().any(|f| f.starts_with("elbow @")),
        "a failure must name the elbow seam; got {:?}",
        report.failures
    );
}

#[test]
fn planted_detached_part_fails_elbow_by_name() {
    let report = run(ForeVariant::Detached);
    assert!(!report.pass, "detached fore part must fail the gate");
    assert!(
        report.failures.iter().any(|f| f.starts_with("elbow @")),
        "a failure must name the elbow seam; got {:?}",
        report.failures
    );
}

#[test]
fn stricter_threshold_is_reported_and_bites() {
    // The same sound chain judged at 1.0 (no loss tolerated at
    // all) must fail somewhere a bent pose opens any wedge —
    // proving the threshold in the report is the one applied.
    let report = ik_seam_gate(
        &arm_puppet(ForeVariant::Sound),
        "RaiseTarget",
        &poses(),
        &windows(),
        IkSeamGateConfig {
            min_ratio: 1.0,
            ..IkSeamGateConfig::new(240, 240, 1.0)
        },
    )
    .expect("gate runs");
    assert_eq!(report.min_ratio, 1.0);
    assert!(!report.pass, "a 1.0 floor must bite on bent poses");
}

// ----------------------------------------------------------------
// Adversarial: hostile inputs refuse by typed code
// ----------------------------------------------------------------

#[test]
fn refusals_are_typed_and_named() {
    let puppet = arm_puppet(ForeVariant::Sound);
    let err = ik_seam_gate(
        &puppet,
        "NoSuchParam",
        &poses(),
        &windows(),
        IkSeamGateConfig::new(240, 240, 1.0),
    )
    .expect_err("unknown param refuses");
    assert_eq!(err.code, "TRG-SEAM-001");

    let err = ik_seam_gate(&puppet, "Sway", &poses(), &windows(), IkSeamGateConfig::new(240, 240, 1.0))
        .expect_err("scalar param refuses");
    assert_eq!(err.code, "TRG-SEAM-002");

    let nan_pose = vec![IkTargetPose {
        name: "nan".to_owned(),
        target: Vec2::new(f32::NAN, 0.0),
    }];
    let err = ik_seam_gate(
        &puppet,
        "RaiseTarget",
        &nan_pose,
        &windows(),
        IkSeamGateConfig::new(240, 240, 1.0),
    )
    .expect_err("NaN target refuses");
    assert_eq!(err.code, "TRG-SEAM-003");

    let bad_partner = vec![IkSeamWindow {
        name: "elbow".to_owned(),
        partner_a: "upper".to_owned(),
        partner_b: "ghost".to_owned(),
        rect: [166, 104, 194, 136],
    }];
    let err = ik_seam_gate(
        &puppet,
        "RaiseTarget",
        &poses(),
        &bad_partner,
        IkSeamGateConfig::new(240, 240, 1.0),
    )
    .expect_err("unknown partner refuses");
    assert_eq!(err.code, "TRG-SEAM-004");

    let err = ik_seam_gate(&puppet, "RaiseTarget", &poses(), &[], IkSeamGateConfig::new(240, 240, 1.0))
        .expect_err("empty window list refuses");
    assert_eq!(err.code, "TRG-SEAM-005");

    let empty_window = vec![IkSeamWindow {
        name: "void".to_owned(),
        partner_a: "torso".to_owned(),
        partner_b: "upper".to_owned(),
        rect: [0, 0, 20, 20],
    }];
    let err = ik_seam_gate(
        &puppet,
        "RaiseTarget",
        &poses(),
        &empty_window,
        IkSeamGateConfig::new(240, 240, 1.0),
    )
    .expect_err("zero bind coverage refuses");
    assert_eq!(err.code, "TRG-SEAM-006");
}
