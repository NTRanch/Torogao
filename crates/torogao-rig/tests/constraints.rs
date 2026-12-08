//! Gates for G1: the stateless constraint pass — model-declared
//! copy/ride and analytic two-bone IK (estate `EXT_SECT`
//! extension `ai.qompass.torogao.constraints`; PLAN.md §3 in
//! `~/workspace/torogao-gap-build-20261129/`).
//!
//! Split per estate law: validation (the machinery does what
//! the spec says, against hand-computed expectations) and
//! adversarial (hostile or boundary inputs refuse loudly at
//! load, or take the specified defined behaviour at evaluation
//! — never panic, never NaN).
//!
//! Spec under test, as documented in torogao-rig's eval module:
//! constraints run after every transform update in declaration
//! order and are a pure function of the frame's inputs; a
//! constraint whose subject is not effectively visible is a
//! no-op; a full-copy ride adopts the source's matrix bitwise;
//! IK clamps reach to [|L1−L2|, L1+L2], bends to the authored
//! pole side, and leaves the chain untouched on degenerate
//! inputs (zero evaluated bone length, non-finite target,
//! target at the root).

use std::f32::consts::{FRAC_PI_2, FRAC_PI_6, PI};
use std::ops::Mul;

use torogao_rig::math::{Mat4, Vec2, Vec3};
use torogao_rig::model::{
    Binding, BindingKind, BindingValues, Constraint, IkTarget, InterpolateMode, Node, NodeKind,
    Param, PhysicsMapMode, PhysicsNode, Puppet, SwapGroup, TransformOffset,
};
use torogao_rig::{Evaluator, RigError, load_inp};

// ----------------------------------------------------------------
// Fixture construction (in-code puppets)
// ----------------------------------------------------------------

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
    n.offset.translation = Vec3::new(tx, ty, 0.0);
    n
}

fn scalar_param(uuid: u32, name: &str, max: f32, bindings: Vec<Binding>) -> Param {
    Param {
        uuid,
        name: name.to_owned(),
        is_vec2: false,
        min: Vec2::new(0.0, 0.0),
        max: Vec2::new(max, 0.0),
        defaults: Vec2::ZERO,
        axis_points: [vec![0.0, 1.0], vec![0.0]],
        bindings,
    }
}

fn vec2_param(uuid: u32, name: &str, min: f32, max: f32) -> Param {
    Param {
        uuid,
        name: name.to_owned(),
        is_vec2: true,
        min: Vec2::new(min, min),
        max: Vec2::new(max, max),
        defaults: Vec2::ZERO,
        axis_points: [vec![0.0, 1.0], vec![0.0, 1.0]],
        bindings: Vec::new(),
    }
}

/// A RotateZ binding sweeping 0 -> `end` across the param's
/// [0, 1] axis.
fn rotz_binding(node: usize, end: f32) -> Binding {
    Binding {
        node,
        kind: BindingKind::RotateZ,
        interpolate: InterpolateMode::Linear,
        values: BindingValues::Scalars(vec![vec![0.0], vec![end]]),
        is_set: Vec::new(),
    }
}

fn base_puppet(nodes: Vec<Node>, params: Vec<Param>, constraints: Vec<Constraint>) -> Puppet {
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes,
        params,
        textures: Vec::new(),
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints,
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

fn ride(name: &str, node: usize, source: usize, t: f32, r: f32, s: f32) -> Constraint {
    Constraint::Ride(torogao_rig::model::RideConstraint {
        name: name.to_owned(),
        node,
        source,
        translate: t,
        rotate: r,
        scale: s,
    })
}

fn ik_param(
    name: &str,
    root: usize,
    mid: usize,
    end: usize,
    param: usize,
    pole: Vec2,
) -> Constraint {
    Constraint::Ik(torogao_rig::model::IkConstraint {
        name: name.to_owned(),
        root,
        mid,
        end,
        target: IkTarget::Param(param),
        pole,
    })
}

/// The ride fixture: root(0); head(1), a group at (100, 50)
/// whose Z rotation is driven by ParamSway; mouth(2), a group
/// under root (NOT under head — the non-ancestor case); lip(3),
/// a child of mouth at (5, 5). With `with_ride`, mouth rides
/// head at full copy.
fn ride_fixture(with_ride: bool) -> Puppet {
    let nodes = vec![
        node(1, "root", None, NodeKind::Group),
        joint(2, "head", Some(0), 100.0, 50.0),
        node(3, "mouth", Some(0), NodeKind::Group),
        joint(4, "lip", Some(2), 5.0, 5.0),
    ];
    let params = vec![scalar_param(
        10,
        "ParamSway",
        1.0,
        vec![rotz_binding(1, 2.0 * PI)],
    )];
    let constraints = if with_ride {
        vec![ride("mouth-ride", 2, 1, 1.0, 1.0, 1.0)]
    } else {
        Vec::new()
    };
    base_puppet(nodes, params, constraints)
}

/// The IK fixture: root(0); upper(1) at the origin; fore(2)
/// child of upper at (100, 0); hand(3) child of fore at
/// (100, 0) — two 100-unit bones along +x at rest. ParamTarget
/// is the vec2 IK target. With `with_ik`, the chain solves
/// toward it, bending to `pole`.
fn ik_fixture(with_ik: bool, pole: Vec2) -> Puppet {
    let nodes = vec![
        node(1, "root", None, NodeKind::Group),
        joint(2, "upper", Some(0), 0.0, 0.0),
        joint(3, "fore", Some(1), 100.0, 0.0),
        joint(4, "hand", Some(2), 100.0, 0.0),
    ];
    let params = vec![vec2_param(10, "ParamTarget", -1000.0, 1000.0)];
    let constraints = if with_ik {
        vec![ik_param("arm", 1, 2, 3, 0, pole)]
    } else {
        Vec::new()
    };
    base_puppet(nodes, params, constraints)
}

fn origin(ev: &Evaluator, node: usize) -> Vec2 {
    ev.absolute_matrix(node).translation2()
}

fn assert_close(actual: Vec2, expected: Vec2, tol: f32, what: &str) {
    let d = actual.distance(expected);
    assert!(
        d <= tol,
        "{what}: got {actual:?}, expected {expected:?} (distance {d} > {tol})"
    );
}

fn assert_finite(ev: &Evaluator, nodes: usize) {
    for i in 0..nodes {
        for col in ev.absolute_matrix(i).cols {
            for v in col {
                assert!(v.is_finite(), "node {i} matrix has non-finite component");
            }
        }
    }
}

// ----------------------------------------------------------------
// Validation — ride
// ----------------------------------------------------------------

#[test]
fn ride_full_copy_tracks_source_across_swept_rotation() {
    // The plan's positive control, as a census: the source
    // rotates through a full turn in 16 steps; at every step
    // the rider's absolute matrix must equal the source's
    // bitwise (tracking error exactly 0), and the rider's
    // child must be re-derived from the ridden transform.
    let mut ev = Evaluator::new(ride_fixture(true));
    let lip_rel = Mat4::from_translation(Vec3::new(5.0, 5.0, 0.0));
    for step in 0..=16 {
        ev.begin_frame();
        ev.set_param("ParamSway", Vec2::new(step as f32 / 16.0, 0.0))
            .unwrap();
        ev.end_frame(0.0);
        assert_eq!(
            ev.absolute_matrix(2),
            ev.absolute_matrix(1),
            "step {step}: rider must adopt the source matrix bitwise"
        );
        assert_eq!(
            ev.absolute_matrix(3),
            ev.absolute_matrix(1).mul_mat(lip_rel),
            "step {step}: rider's child re-derived from the ridden transform"
        );
    }
}

#[test]
fn ride_partial_mix_is_exact_for_planar_content() {
    // Head at (100, 50), rotated 30 degrees by the param.
    // Rider at the origin, scale (2, 1), unrotated. Mix
    // (translate 0.5, rotate 0.5, scale 0): the rider must
    // land at (50, 25), rotated 15 degrees, keeping its own
    // scale — the hand-composed planar T*R*S.
    let mut puppet = ride_fixture(false);
    puppet.nodes[2].offset.scale = Vec2::new(2.0, 1.0);
    puppet.params[0].bindings = vec![rotz_binding(1, FRAC_PI_6)];
    puppet.constraints = vec![ride("mouth-ride", 2, 1, 0.5, 0.5, 0.0)];
    let mut ev = Evaluator::new(puppet);
    ev.begin_frame();
    ev.set_param("ParamSway", Vec2::new(1.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    let expected = Mat4::from_translation(Vec3::new(50.0, 25.0, 0.0))
        .mul_mat(Mat4::from_euler_xyz(Vec3::new(0.0, 0.0, FRAC_PI_6 / 2.0)))
        .mul_mat(Mat4::from_scale_xy(Vec2::new(2.0, 1.0)));
    let actual = ev.absolute_matrix(2);
    for c in 0..4 {
        for r in 0..4 {
            assert!(
                (actual.cols[c][r] - expected.cols[c][r]).abs() <= 1e-5,
                "matrix component [{c}][{r}]: got {}, expected {}",
                actual.cols[c][r],
                expected.cols[c][r]
            );
        }
    }
}

// ----------------------------------------------------------------
// Validation — two-bone IK
// ----------------------------------------------------------------

#[test]
fn ik_reaches_hand_computed_pose_on_both_pole_sides() {
    // Hand computation (L1 = L2 = 100, target (100, 100)):
    // dist = 141.421; a = (100^2 - 100^2 + dist^2) / (2 dist)
    // = 70.711; h = sqrt(100^2 - a^2) = 70.711;
    // dir = (0.7071, 0.7071). Pole +y: the counterclockwise
    // perpendicular (-0.7071, 0.7071) has positive dot with
    // the pole, so mid = a*dir + h*perp = (0, 100). Pole -y
    // flips the perpendicular: mid = (100, 0). The effector
    // lands on the target either way.
    for (pole, expected_mid) in [
        (Vec2::new(0.0, 1.0), Vec2::new(0.0, 100.0)),
        (Vec2::new(0.0, -1.0), Vec2::new(100.0, 0.0)),
    ] {
        let mut ev = Evaluator::new(ik_fixture(true, pole));
        ev.begin_frame();
        ev.set_param("ParamTarget", Vec2::new(100.0, 100.0))
            .unwrap();
        ev.end_frame(0.0);
        assert_close(origin(&ev, 3), Vec2::new(100.0, 100.0), 1e-3, "effector");
        assert_close(origin(&ev, 2), expected_mid, 1e-3, "mid joint (pole side)");
        assert_finite(&ev, 4);
    }
}

#[test]
fn ik_tracks_target_param_across_swept_circle() {
    // Census: the target walks a full circle of radius 140
    // (inside the 200 reach) in 24 steps. At every step the
    // effector residual must be under 1e-3 and the mid joint
    // must sit on the pole's side of the root->target line.
    let mut ev = Evaluator::new(ik_fixture(true, Vec2::new(0.0, 1.0)));
    for step in 0..24 {
        let angle = (step as f32) * (2.0 * PI / 24.0);
        let target = Vec2::new(140.0 * angle.cos(), 140.0 * angle.sin());
        ev.begin_frame();
        ev.set_param("ParamTarget", target).unwrap();
        ev.end_frame(0.0);
        assert_close(origin(&ev, 3), target, 1e-3, "swept effector");
        // Pole side: the mid's offset from the root->target
        // line, dotted with the pole-facing perpendicular,
        // is the (non-negative) h of the solution.
        let dir = target.mul(1.0 / target.length());
        let mut perp = Vec2::new(-dir.y, dir.x);
        if perp.x * 0.0 + perp.y * 1.0 < 0.0 {
            perp = perp.mul(-1.0);
        }
        let mid = origin(&ev, 2);
        let side = mid.x * perp.x + mid.y * perp.y;
        assert!(side >= -1e-3, "step {step}: mid on the wrong side ({side})");
    }
}

#[test]
fn ik_node_target_uses_the_nodes_evaluated_position() {
    // A static target node at (30, 120): the chain must reach
    // its evaluated origin, not a parameter value.
    let mut puppet = ik_fixture(false, Vec2::new(0.0, 1.0));
    puppet.nodes.push(joint(5, "target3", Some(0), 30.0, 120.0));
    puppet.constraints = vec![Constraint::Ik(torogao_rig::model::IkConstraint {
        name: "arm".to_owned(),
        root: 1,
        mid: 2,
        end: 3,
        target: IkTarget::Node(4),
        pole: Vec2::new(0.0, 1.0),
    })];
    let mut ev = Evaluator::new(puppet);
    ev.begin_frame();
    ev.end_frame(0.0);
    assert_close(
        origin(&ev, 3),
        Vec2::new(30.0, 120.0),
        1e-3,
        "node-target effector",
    );
}

// ----------------------------------------------------------------
// Validation — determinism and composition
// ----------------------------------------------------------------

#[test]
fn seek_reproduces_streamed_frame_bitwise() {
    // The seek-safety control physics deliberately does not
    // offer: a fresh evaluator handed only frame 30's inputs
    // must reproduce the streamed frame 30 exactly — every
    // node's matrix and the draw lists — on a fixture with a
    // ride, an IK chain, and a plain driven part together.
    let build = || {
        let mut puppet = ride_fixture(true);
        // Extend with the IK chain under the same root.
        puppet.nodes.push(joint(5, "upper", Some(0), 0.0, 0.0));
        puppet.nodes.push(joint(6, "fore", Some(4), 100.0, 0.0));
        puppet.nodes.push(joint(7, "hand", Some(5), 100.0, 0.0));
        puppet
            .params
            .push(vec2_param(11, "ParamTarget", -1000.0, 1000.0));
        puppet
            .constraints
            .push(ik_param("arm", 4, 5, 6, 1, Vec2::new(0.0, 1.0)));
        puppet
    };
    let inputs = |frame: usize| {
        let t = frame as f32 / 30.0;
        (
            Vec2::new(t, 0.0),
            Vec2::new(140.0 * (t * PI).cos(), 140.0 * (t * PI).sin()),
        )
    };
    let mut streamed = Evaluator::new(build());
    for frame in 0..=30 {
        let (sway, target) = inputs(frame);
        streamed.begin_frame();
        streamed.set_param("ParamSway", sway).unwrap();
        streamed.set_param("ParamTarget", target).unwrap();
        streamed.end_frame(0.0);
    }
    let mut sought = Evaluator::new(build());
    let (sway, target) = inputs(30);
    sought.begin_frame();
    sought.set_param("ParamSway", sway).unwrap();
    sought.set_param("ParamTarget", target).unwrap();
    sought.end_frame(0.0);
    for i in 0..7 {
        assert_eq!(
            streamed.absolute_matrix(i),
            sought.absolute_matrix(i),
            "node {i}: seek must reproduce the streamed matrix bitwise"
        );
    }
    assert_eq!(streamed.draw_root(), sought.draw_root());
}

#[test]
fn physics_ordering_ride_holds_after_the_second_pass() {
    // The ratified ordering fixture (PLAN.md section 3a): a
    // physics pendulum parented under a ridden carrier. Two
    // fresh evaluators driven with identical input streams
    // must agree bitwise on every frame (physics is
    // deterministic given the stream), and the full-copy ride
    // must hold exactly after every frame — proof the
    // constraint pass runs again after the physics write-back
    // and has the frame's final word.
    let build = || {
        let nodes = vec![
            node(1, "root", None, NodeKind::Group),
            joint(2, "sway", Some(0), 0.0, 100.0),
            node(3, "carrier", Some(0), NodeKind::Group),
            Node {
                kind: NodeKind::Physics(PhysicsNode {
                    param: 1,
                    spring: false,
                    map_mode: PhysicsMapMode::AngleLength,
                    gravity: 1.0,
                    length: 50.0,
                    frequency: 1.0,
                    angle_damping: 0.1,
                    length_damping: 0.0,
                    output_scale: Vec2::new(1.0, 1.0),
                    local_only: false,
                }),
                ..node(4, "pendulum", Some(2), NodeKind::Group)
            },
            joint(5, "arm", Some(2), 0.0, -50.0),
        ];
        let mut pend = vec2_param(11, "ParamPend", -1.0, 1.0);
        // The binding grid must span the param's declared axes
        // (2 x-points x 2 y-points, as the INP loader enforces):
        // rotation sweeps 0 -> PI along x, constant along y.
        pend.bindings = vec![Binding {
            node: 4,
            kind: BindingKind::RotateZ,
            interpolate: InterpolateMode::Linear,
            values: BindingValues::Scalars(vec![vec![0.0, 0.0], vec![PI, PI]]),
            is_set: Vec::new(),
        }];
        let params = vec![
            scalar_param(10, "ParamSway", 1.0, vec![rotz_binding(1, FRAC_PI_2)]),
            pend,
        ];
        base_puppet(
            nodes,
            params,
            vec![ride("carrier-ride", 2, 1, 1.0, 1.0, 1.0)],
        )
    };
    let mut a = Evaluator::new(build());
    let mut b = Evaluator::new(build());
    for frame in 0..20 {
        let sway = Vec2::new(frame as f32 / 20.0, 0.0);
        for ev in [&mut a, &mut b] {
            ev.begin_frame();
            ev.set_param("ParamSway", sway).unwrap();
            ev.end_frame(1.0 / 60.0);
        }
        assert_eq!(
            a.absolute_matrix(2),
            a.absolute_matrix(1),
            "frame {frame}: ride must hold after the physics second pass"
        );
        for i in 0..5 {
            assert_eq!(
                a.absolute_matrix(i),
                b.absolute_matrix(i),
                "frame {frame} node {i}: identical streams must agree bitwise"
            );
        }
        let v = a.param_value(1);
        assert!(v.x.is_finite() && v.y.is_finite(), "physics output finite");
    }
}

// ----------------------------------------------------------------
// Validation — visibility interaction (specified no-op)
// ----------------------------------------------------------------

#[test]
fn constraint_on_a_driver_masked_node_is_a_noop() {
    // Mask the rider: its matrix must equal the unconstrained
    // control's at the same inputs, exactly.
    let mut masked = Evaluator::new(ride_fixture(true));
    masked.set_node_visible(2, false);
    masked.begin_frame();
    masked.set_param("ParamSway", Vec2::new(1.0, 0.0)).unwrap();
    masked.end_frame(0.0);
    let mut control = Evaluator::new(ride_fixture(false));
    control.begin_frame();
    control.set_param("ParamSway", Vec2::new(1.0, 0.0)).unwrap();
    control.end_frame(0.0);
    assert_eq!(masked.absolute_matrix(2), control.absolute_matrix(2));
    // Unmask and the ride applies again.
    masked.set_node_visible(2, true);
    masked.begin_frame();
    masked.set_param("ParamSway", Vec2::new(1.0, 0.0)).unwrap();
    masked.end_frame(0.0);
    assert_eq!(masked.absolute_matrix(2), masked.absolute_matrix(1));
}

#[test]
fn constraint_on_an_unselected_swap_member_is_a_noop() {
    // The rider is member 0 of a swap group; the selector
    // choosing member 1 hides it, and the ride must not fire.
    // Selecting member 0 again re-arms the ride.
    let mut puppet = ride_fixture(true);
    puppet
        .nodes
        .push(node(5, "variant", Some(0), NodeKind::Group));
    puppet
        .params
        .push(scalar_param(11, "ParamFace", 1.0, Vec::new()));
    puppet.swap_groups = vec![SwapGroup {
        name: "mouths".to_owned(),
        selector: 1,
        members: vec![Some(2), Some(4)],
    }];
    let mut ev = Evaluator::new(puppet);
    ev.begin_frame();
    ev.set_param("ParamSway", Vec2::new(1.0, 0.0)).unwrap();
    ev.set_param("ParamFace", Vec2::new(1.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    // Member 1 selected: rider hidden, ride skipped — the
    // rider keeps its own evaluated transform (identity under
    // the root), not the source's.
    assert_eq!(ev.absolute_matrix(2), Mat4::IDENTITY);
    ev.begin_frame();
    ev.set_param("ParamSway", Vec2::new(1.0, 0.0)).unwrap();
    ev.set_param("ParamFace", Vec2::new(0.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    assert_eq!(ev.absolute_matrix(2), ev.absolute_matrix(1));
}

#[test]
fn ik_on_a_masked_chain_is_a_noop() {
    let mut masked = Evaluator::new(ik_fixture(true, Vec2::new(0.0, 1.0)));
    masked.set_node_visible(2, false);
    masked.begin_frame();
    masked
        .set_param("ParamTarget", Vec2::new(100.0, 100.0))
        .unwrap();
    masked.end_frame(0.0);
    let mut control = Evaluator::new(ik_fixture(false, Vec2::new(0.0, 1.0)));
    control.begin_frame();
    control
        .set_param("ParamTarget", Vec2::new(100.0, 100.0))
        .unwrap();
    control.end_frame(0.0);
    for i in 0..4 {
        assert_eq!(
            masked.absolute_matrix(i),
            control.absolute_matrix(i),
            "node {i}"
        );
    }
}

// ----------------------------------------------------------------
// Adversarial — evaluation
// ----------------------------------------------------------------

#[test]
fn ik_target_beyond_reach_clamps_to_full_extension() {
    let mut ev = Evaluator::new(ik_fixture(true, Vec2::new(0.0, 1.0)));
    ev.begin_frame();
    ev.set_param("ParamTarget", Vec2::new(300.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    assert_close(
        origin(&ev, 3),
        Vec2::new(200.0, 0.0),
        1e-3,
        "clamped effector",
    );
    assert_close(origin(&ev, 2), Vec2::new(100.0, 0.0), 1e-3, "extended mid");
    assert_finite(&ev, 4);
}

#[test]
fn ik_target_at_the_root_leaves_the_chain_unchanged() {
    let mut ev = Evaluator::new(ik_fixture(true, Vec2::new(0.0, 1.0)));
    ev.begin_frame();
    ev.set_param("ParamTarget", Vec2::new(0.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    let control = Evaluator::new(ik_fixture(false, Vec2::new(0.0, 1.0)));
    for i in 0..4 {
        assert_eq!(
            ev.absolute_matrix(i),
            control.absolute_matrix(i),
            "node {i}"
        );
    }
    assert_finite(&ev, 4);
}

#[test]
fn ik_runtime_zero_length_bone_skips_the_solve() {
    // A Translate binding on the mid joint, driven to
    // (-100, 0), collapses the first bone at evaluation time
    // (the load-time rest check cannot see this). The solve
    // must skip: the chain keeps its evaluated pose, bitwise
    // equal to the unconstrained control carrying the same
    // binding, and nothing goes non-finite.
    let build = |with_ik: bool| {
        let mut puppet = ik_fixture(with_ik, Vec2::new(0.0, 1.0));
        let mut squash = vec2_param(11, "ParamSquash", 0.0, 1.0);
        squash.bindings = vec![Binding {
            node: 2,
            kind: BindingKind::Translate,
            interpolate: InterpolateMode::Linear,
            values: BindingValues::Vectors(vec![
                vec![Vec2::ZERO, Vec2::ZERO],
                vec![Vec2::ZERO, Vec2::new(-100.0, 0.0)],
            ]),
            is_set: Vec::new(),
        }];
        puppet.params.push(squash);
        puppet
    };
    let mut ev = Evaluator::new(build(true));
    ev.begin_frame();
    ev.set_param("ParamSquash", Vec2::new(1.0, 1.0)).unwrap();
    ev.set_param("ParamTarget", Vec2::new(100.0, 100.0))
        .unwrap();
    ev.end_frame(0.0);
    let mut control = Evaluator::new(build(false));
    control.begin_frame();
    control
        .set_param("ParamSquash", Vec2::new(1.0, 1.0))
        .unwrap();
    control
        .set_param("ParamTarget", Vec2::new(100.0, 100.0))
        .unwrap();
    control.end_frame(0.0);
    for i in 0..4 {
        assert_eq!(
            ev.absolute_matrix(i),
            control.absolute_matrix(i),
            "node {i}"
        );
    }
    assert_finite(&ev, 4);
}

#[test]
fn ik_nonfinite_target_skips_the_solve() {
    let mut ev = Evaluator::new(ik_fixture(true, Vec2::new(0.0, 1.0)));
    ev.begin_frame();
    ev.set_param("ParamTarget", Vec2::new(f32::NAN, 0.0))
        .unwrap();
    ev.end_frame(0.0);
    let control = Evaluator::new(ik_fixture(false, Vec2::new(0.0, 1.0)));
    for i in 0..4 {
        assert_eq!(
            ev.absolute_matrix(i),
            control.absolute_matrix(i),
            "node {i}"
        );
    }
    assert_finite(&ev, 4);
}

#[test]
fn ride_with_a_collapsed_source_keeps_its_own_angle() {
    // The source's X scale is 0 (a collapse binding at full
    // deflection): its planar angle is unresolvable. A
    // rotation-only partial ride must keep the rider's angle
    // and stay finite — the specified fallback, not a NaN.
    let mut puppet = ride_fixture(false);
    puppet.params[0].bindings = vec![Binding {
        node: 1,
        kind: BindingKind::ScaleX,
        interpolate: InterpolateMode::Linear,
        values: BindingValues::Scalars(vec![vec![1.0], vec![0.0]]),
        is_set: Vec::new(),
    }];
    puppet.constraints = vec![ride("mouth-ride", 2, 1, 0.0, 1.0, 0.0)];
    let mut ev = Evaluator::new(puppet);
    ev.begin_frame();
    ev.set_param("ParamSway", Vec2::new(1.0, 0.0)).unwrap();
    ev.end_frame(0.0);
    assert_eq!(ev.absolute_matrix(2), Mat4::IDENTITY);
    assert_finite(&ev, 4);
}

// ----------------------------------------------------------------
// INP byte fixtures (load-level gates)
// ----------------------------------------------------------------

fn be32(v: usize) -> [u8; 4] {
    (v as u32).to_be_bytes()
}

fn part_json(uuid: u32, name: &str, trans: [i32; 3], children: &str) -> String {
    format!(
        "{{\"uuid\":{uuid},\"name\":\"{name}\",\"type\":\"Part\",\
         \"transform\":{{\"trans\":[{},{},{}]}},\
         \"mesh\":{{\"verts\":[0,0,10,0,10,10,0,10],\"uvs\":[0,0,1,0,1,1,0,1],\
         \"indices\":[0,1,2,0,2,3]}},\"textures\":[],\"children\":[{children}]}}",
        trans[0], trans[1], trans[2]
    )
}

fn group_json(uuid: u32, name: &str, trans: [i32; 3], children: &str) -> String {
    format!(
        "{{\"uuid\":{uuid},\"name\":\"{name}\",\"type\":\"Node\",\
         \"transform\":{{\"trans\":[{},{},{}]}},\"children\":[{children}]}}",
        trans[0], trans[1], trans[2]
    )
}

/// A puppet payload with the constraint cast: root(1) holding
/// face_center(2), mouth(3, part), the arm chain upper(4) ->
/// fore(5) -> hand(6, part, at (100, 0) from fore), target3(7),
/// and target_in(8), a child of hand, for the in-subtree
/// target case. Params: ParamSway(10, scalar),
/// ParamTarget(11, vec2), ParamFace(12, scalar).
/// `fore_trans` varies for the zero-length-bone case.
fn payload_json(fore_trans: [i32; 3]) -> String {
    let target_in = group_json(8, "target_in", [0, 0, 0], "");
    let hand = part_json(6, "hand", [100, 0, 0], &target_in);
    let fore = group_json(5, "fore", fore_trans, &hand);
    let upper = group_json(4, "upper", [0, 0, 0], &fore);
    let root_children = format!(
        "{},{},{},{}",
        group_json(2, "face_center", [10, 20, 0], ""),
        part_json(3, "mouth", [0, 0, 0], ""),
        upper,
        group_json(7, "target3", [30, 120, 0], "")
    );
    let root = group_json(1, "root", [0, 0, 0], &root_children);
    format!(
        "{{\"nodes\":{root},\"param\":[\
         {{\"uuid\":10,\"name\":\"ParamSway\",\"is_vec2\":false,\"min\":[0,0],\"max\":[1,0],\
         \"defaults\":[0,0],\"axis_points\":[[0,1],[0]],\"bindings\":[]}},\
         {{\"uuid\":11,\"name\":\"ParamTarget\",\"is_vec2\":true,\"min\":[-1000,-1000],\
         \"max\":[1000,1000],\"defaults\":[0,0],\"axis_points\":[[0,1],[0,1]],\"bindings\":[]}},\
         {{\"uuid\":12,\"name\":\"ParamFace\",\"is_vec2\":false,\"min\":[0,0],\"max\":[1,0],\
         \"defaults\":[0,0],\"axis_points\":[[0,1],[0]],\"bindings\":[]}}]}}"
    )
}

fn inp_bytes(payload: &str, extensions: &[(&str, Vec<u8>)]) -> Vec<u8> {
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

const ESTATE: &str = "ai.qompass.torogao.constraints";

fn estate_payload(constraints_json: &str) -> Vec<u8> {
    format!("{{\"version\":1,\"constraints\":[{constraints_json}]}}").into_bytes()
}

fn load_with(constraints_json: &str) -> Result<torogao_rig::Puppet, RigError> {
    let bytes = inp_bytes(
        &payload_json([100, 0, 0]),
        &[(ESTATE, estate_payload(constraints_json))],
    );
    load_inp(&bytes)
}

fn load_err(constraints_json: &str) -> RigError {
    load_with(constraints_json).expect_err("load must refuse")
}

fn ride_json(name: &str, node: &str, source: &str, extra: &str) -> String {
    format!(
        "{{\"kind\":\"ride\",\"name\":\"{name}\",\"node\":\"{node}\",\"source\":\"{source}\"{extra}}}"
    )
}

fn ik_json(name: &str, target_key: &str, target: &str, pole: &str) -> String {
    format!(
        "{{\"kind\":\"ik\",\"name\":\"{name}\",\"root\":\"upper\",\"mid\":\"fore\",\
         \"end\":\"hand\",\"{target_key}\":\"{target}\",\"pole\":{pole}}}"
    )
}

// ----------------------------------------------------------------
// Validation (load level)
// ----------------------------------------------------------------

#[test]
fn load_resolves_constraints_to_arena_indices() {
    let json = format!(
        "{},{},{}",
        ride_json("mouth-ride", "mouth", "face_center", ""),
        ride_json("tear-ride", "target_in", "target3", ",\"translate\":0.25"),
        ik_json("arm", "target_param", "ParamTarget", "[0,-1]"),
    );
    let bytes = inp_bytes(
        &payload_json([100, 0, 0]),
        &[
            (ESTATE, estate_payload(&json)),
            ("com.example.other", b"junk".to_vec()),
        ],
    );
    let model = load_inp(&bytes).expect("valid estate section loads");
    assert_eq!(model.constraints.len(), 3);
    match &model.constraints[0] {
        Constraint::Ride(r) => {
            assert_eq!(r.name, "mouth-ride");
            assert_eq!(model.nodes[r.node].name, "mouth");
            assert_eq!(model.nodes[r.source].name, "face_center");
            // Absent mix keys default to full copy.
            assert_eq!((r.translate, r.rotate, r.scale), (1.0, 1.0, 1.0));
        }
        other => panic!("expected a ride, got {other:?}"),
    }
    match &model.constraints[1] {
        Constraint::Ride(r) => {
            assert_eq!(model.nodes[r.node].name, "target_in");
            assert_eq!(r.translate, 0.25);
            assert_eq!((r.rotate, r.scale), (1.0, 1.0));
        }
        other => panic!("expected a ride, got {other:?}"),
    }
    match &model.constraints[2] {
        Constraint::Ik(k) => {
            assert_eq!(model.nodes[k.root].name, "upper");
            assert_eq!(model.nodes[k.mid].name, "fore");
            assert_eq!(model.nodes[k.end].name, "hand");
            assert_eq!(k.target, IkTarget::Param(1));
            assert_eq!(k.pole, Vec2::new(0.0, -1.0));
        }
        other => panic!("expected an ik, got {other:?}"),
    }
    // The node-target form resolves in its own load.
    let model = load_with(&ik_json("arm-node", "target_node", "target3", "[1,0]"))
        .expect("node-target ik loads");
    match &model.constraints[0] {
        Constraint::Ik(k) => {
            assert_eq!(
                k.target,
                IkTarget::Node(model.node_index("target3").unwrap())
            );
        }
        other => panic!("expected an ik, got {other:?}"),
    }
    // A foreign section alone declares nothing.
    let bytes = inp_bytes(
        &payload_json([100, 0, 0]),
        &[("com.example.other", b"junk".to_vec())],
    );
    let model = load_inp(&bytes).expect("foreign-only loads");
    assert!(model.constraints.is_empty());
}

#[test]
fn load_positive_control_bogus_names_refuse() {
    // The control that must trip: every reference class
    // refuses with TRG-EXT-002 when its name does not exist.
    for json in [
        ride_json("r", "mouth99", "face_center", ""),
        ride_json("r", "mouth", "face99", ""),
        ik_json("k", "target_param", "ParamNope", "[0,1]"),
        ik_json("k", "target_node", "node99", "[0,1]"),
    ] {
        assert_eq!(load_err(&json).code, "TRG-EXT-002", "json: {json}");
    }
    // And the unmodified cast loads.
    assert!(load_with(&ride_json("r", "mouth", "face_center", "")).is_ok());
}

// ----------------------------------------------------------------
// Adversarial (load level)
// ----------------------------------------------------------------

#[test]
fn load_refuses_malformed_payloads() {
    // Duplicate estate section.
    let bytes = inp_bytes(
        &payload_json([100, 0, 0]),
        &[(ESTATE, estate_payload("")), (ESTATE, estate_payload(""))],
    );
    assert_eq!(load_inp(&bytes).unwrap_err().code, "TRG-EXT-001");
    // Not JSON, wrong version, constraints not an array,
    // unknown kind, duplicate name, mix out of range, mix not
    // a number, both targets, no target.
    for payload in [
        b"junk".to_vec(),
        b"{\"version\":2,\"constraints\":[]}".to_vec(),
        b"{\"version\":1,\"constraints\":{}}".to_vec(),
    ] {
        let bytes = inp_bytes(&payload_json([100, 0, 0]), &[(ESTATE, payload)]);
        assert_eq!(load_inp(&bytes).unwrap_err().code, "TRG-EXT-001");
    }
    for json in [
        "{\"kind\":\"spin\",\"name\":\"x\",\"node\":\"mouth\",\"source\":\"face_center\"}"
            .to_owned(),
        format!(
            "{},{}",
            ride_json("dup", "mouth", "face_center", ""),
            ride_json("dup", "hand", "target3", "")
        ),
        ride_json("r", "mouth", "face_center", ",\"rotate\":1.5"),
        ride_json("r", "mouth", "face_center", ",\"rotate\":-0.5"),
        ride_json("r", "mouth", "face_center", ",\"rotate\":\"half\""),
        "{\"kind\":\"ik\",\"name\":\"k\",\"root\":\"upper\",\"mid\":\"fore\",\"end\":\"hand\",\
         \"target_param\":\"ParamTarget\",\"target_node\":\"target3\",\"pole\":[0,1]}"
            .to_owned(),
        "{\"kind\":\"ik\",\"name\":\"k\",\"root\":\"upper\",\"mid\":\"fore\",\"end\":\"hand\",\
         \"pole\":[0,1]}"
            .to_owned(),
    ] {
        assert_eq!(load_err(&json).code, "TRG-EXT-001", "json: {json}");
    }
}

#[test]
fn load_refuses_semantic_violations() {
    for json in [
        // Self-ride.
        ride_json("r", "mouth", "mouth", ""),
        // A node claimed by two constraints.
        format!(
            "{},{}",
            ride_json("r1", "mouth", "face_center", ""),
            ride_json("r2", "mouth", "target3", "")
        ),
        // Scalar IK target parameter.
        ik_json("k", "target_param", "ParamSway", "[0,1]"),
        // Zero pole vector.
        ik_json("k", "target_param", "ParamTarget", "[0,0]"),
        // Chain joints not in direct parent/child steps
        // (mouth is not upper's child).
        "{\"kind\":\"ik\",\"name\":\"k\",\"root\":\"upper\",\"mid\":\"mouth\",\"end\":\"hand\",\
         \"target_param\":\"ParamTarget\",\"pole\":[0,1]}"
            .to_owned(),
        // IK chain joints claimed by a ride as well.
        format!(
            "{},{}",
            ride_json("r", "fore", "face_center", ""),
            ik_json("k", "target_param", "ParamTarget", "[0,1]")
        ),
    ] {
        assert_eq!(load_err(&json).code, "TRG-EXT-003", "json: {json}");
    }
    // Zero-length bone at rest: fore sits on upper's origin.
    let bytes = inp_bytes(
        &payload_json([0, 0, 0]),
        &[(
            ESTATE,
            estate_payload(&ik_json("k", "target_param", "ParamTarget", "[0,1]")),
        )],
    );
    assert_eq!(load_inp(&bytes).unwrap_err().code, "TRG-EXT-003");
}

#[test]
fn load_refuses_dependency_cycles() {
    for json in [
        // Two rides chasing each other.
        format!(
            "{},{}",
            ride_json("r1", "mouth", "face_center", ""),
            ride_json("r2", "face_center", "mouth", "")
        ),
        // A transitive three-cycle through target3.
        format!(
            "{},{},{}",
            ride_json("r1", "mouth", "face_center", ""),
            ride_json("r2", "face_center", "target3", ""),
            ride_json("r3", "target3", "mouth", "")
        ),
        // A rider riding its own descendant (upper rides hand).
        ride_json("r", "upper", "hand", ""),
        // An IK chain targeting a node inside its own subtree
        // (target_in is hand's child).
        ik_json("k", "target_node", "target_in", "[0,1]"),
    ] {
        assert_eq!(load_err(&json).code, "TRG-EXT-003", "json: {json}");
    }
    // The acyclic version of the same shapes loads: a rider
    // riding its ancestor is the face-ride workload itself.
    assert!(load_with(&ride_json("r", "mouth", "face_center", "")).is_ok());
    assert!(load_with(&ik_json("k", "target_node", "target3", "[0,1]")).is_ok());
}
