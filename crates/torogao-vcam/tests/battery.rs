//! The torogao-vcam gate battery: half validation (the mechanism
//! semantics of DESIGN.md, checked numerically from pose traces),
//! half adversarial (refusals, sentinels, storms, interruption).
//! No rendered frames anywhere: every verdict is arithmetic.

use torogao_vcam::format::fmt_f64;
use torogao_vcam::*;

const EPS: f64 = 1e-9;

fn tp(x: f64, y: f64, z: f64) -> TargetPose {
    TargetPose::new(Vec3::new(x, y, z), Quat::IDENTITY)
}

fn tp_rot(x: f64, y: f64, z: f64, rotation: Quat) -> TargetPose {
    TargetPose::new(Vec3::new(x, y, z), rotation)
}

/// A frame input with every shot active+visible and zero trauma.
fn fi(delta: f64, targets: Vec<TargetPose>, shot_count: usize) -> FrameInput {
    FrameInput {
        delta_seconds: delta,
        targets,
        active: vec![true; shot_count],
        visible: vec![true; shot_count],
        trauma: vec![0.0; shot_count],
    }
}

fn scene(shots: Vec<ShotSpec>, target_count: usize) -> SceneSpec {
    SceneSpec {
        shots,
        target_count,
        host_layers: 1,
        bounds: None,
    }
}

/// A static shot (follow/look-at NONE) with an instant tween, so
/// follow/look-at tests observe the raw mechanism, not transitions.
fn static_shot(name: &str, position: Vec3) -> ShotSpec {
    let mut shot = ShotSpec::new(name);
    shot.authored_position = position;
    shot.tween.duration_seconds = 0.0;
    shot
}

/// Host::new refusal extraction (Host is not Debug, so expect_err
/// is unavailable; this helper keeps the refusal tests terse).
fn spec_error(sc: SceneSpec) -> SpecError {
    match Host::new(sc) {
        Ok(_) => panic!("scene must be refused"),
        Err(e) => e,
    }
}

fn assert_vec3(actual: Vec3, expected: Vec3, eps: f64, context: &str) {
    assert!(
        (actual.x - expected.x).abs() < eps
            && (actual.y - expected.y).abs() < eps
            && (actual.z - expected.z).abs() < eps,
        "{context}: expected {expected:?}, got {actual:?}"
    );
}

fn forward_of(output: &FrameOutput) -> Vec3 {
    output.pose.rotation.rotate(Vec3::FORWARD)
}

// ------------------------------------------------------------------
// Validation: arbitration
// ------------------------------------------------------------------

#[test]
fn arbitration_highest_priority_wins() {
    let mut low = static_shot("low", Vec3::new(1.0, 0.0, 0.0));
    low.priority = 1;
    let mut high = static_shot("high", Vec3::new(2.0, 0.0, 0.0));
    high.priority = 9;
    let mut host = Host::new(scene(vec![low, high], 0)).expect("valid scene");
    let out = host.evaluate(&fi(0.016, vec![], 2)).expect("frame");
    assert_eq!(out.active_shot, Some(1));
    assert_vec3(
        out.pose.position,
        Vec3::new(2.0, 0.0, 0.0),
        EPS,
        "winner pose",
    );
}

#[test]
fn arbitration_tie_last_declared_wins() {
    // SENTINEL (validation half of the pair): two eligible shots at
    // the same priority — the studied rule makes the LAST declared
    // one the winner.
    let mut a = static_shot("a", Vec3::new(1.0, 0.0, 0.0));
    a.priority = 5;
    let mut b = static_shot("b", Vec3::new(2.0, 0.0, 0.0));
    b.priority = 5;
    let mut host = Host::new(scene(vec![a, b], 0)).expect("valid scene");
    let out = host.evaluate(&fi(0.016, vec![], 2)).expect("frame");
    assert_eq!(out.active_shot, Some(1), "last declared must win the tie");
    assert_vec3(
        out.pose.position,
        Vec3::new(2.0, 0.0, 0.0),
        EPS,
        "tie winner pose",
    );
}

#[test]
fn arbitration_layers_filter_excludes_ineligible() {
    let mut high = static_shot("high", Vec3::new(9.0, 0.0, 0.0));
    high.priority = 100;
    high.host_layers = 0b10; // host mask is 0b01: not eligible
    let mut low = static_shot("low", Vec3::new(3.0, 0.0, 0.0));
    low.priority = 1;
    let mut host = Host::new(scene(vec![high, low], 0)).expect("valid scene");
    let out = host.evaluate(&fi(0.016, vec![], 2)).expect("frame");
    assert_eq!(out.active_shot, Some(1));
    // Invisible shots are likewise ineligible.
    let mut input = fi(0.016, vec![], 2);
    input.visible[1] = false;
    let out = host.evaluate(&input).expect("frame");
    assert_eq!(out.active_shot, None);
    assert_eq!(out.mode, HostMode::NoActiveShot);
}

// ------------------------------------------------------------------
// Validation: transitions
// ------------------------------------------------------------------

#[test]
fn transition_linear_midpoint_is_spec_exact() {
    let a = static_shot("a", Vec3::ZERO);
    let mut b = static_shot("b", Vec3::new(10.0, 0.0, 0.0));
    b.tween = TweenSpec {
        duration_seconds: 1.0,
        transition: Transition::Linear,
        ease: Ease::InOut,
    };
    b.fov_degrees = 105.0;
    let mut host = Host::new(scene(vec![a, b], 0)).expect("valid scene");
    // Frame 1: only A eligible; no previous output, so no tween.
    let mut input = fi(0.5, vec![], 2);
    input.active[1] = false;
    let out = host.evaluate(&input).expect("frame 1");
    assert_vec3(out.pose.position, Vec3::ZERO, EPS, "frame 1");
    assert_eq!(out.mode, HostMode::Steady);
    // Frame 2: switch to B; halfway through a 1 s LINEAR tween the
    // pose is the exact midpoint, fov the exact midpoint.
    let out = host.evaluate(&fi(0.5, vec![], 2)).expect("frame 2");
    assert_eq!(
        out.transition,
        Some(TransitionEvent::Started {
            from: Some(0),
            to: 1
        })
    );
    assert_eq!(out.mode, HostMode::Transitioning);
    assert_vec3(out.pose.position, Vec3::new(5.0, 0.0, 0.0), EPS, "midpoint");
    assert!(
        (out.fov_degrees - 90.0).abs() < EPS,
        "fov {}",
        out.fov_degrees
    );
    // Frame 3: the tween completes exactly on the destination.
    let out = host.evaluate(&fi(0.5, vec![], 2)).expect("frame 3");
    assert_eq!(out.transition, Some(TransitionEvent::Completed { shot: 1 }));
    assert_eq!(out.mode, HostMode::Steady);
    assert_vec3(
        out.pose.position,
        Vec3::new(10.0, 0.0, 0.0),
        EPS,
        "destination",
    );
    assert!((out.fov_degrees - 105.0).abs() < EPS);
}

#[test]
fn transition_uses_destination_shot_tween() {
    // A carries a long tween; B's is instant. Switching A -> B must
    // use B's spec (the studied destination rule): no tween at all.
    let mut a = static_shot("a", Vec3::ZERO);
    a.tween.duration_seconds = 10.0;
    let b = static_shot("b", Vec3::new(7.0, 0.0, 0.0)); // duration 0
    let mut host = Host::new(scene(vec![a, b], 0)).expect("valid scene");
    let mut input = fi(0.016, vec![], 2);
    input.active[1] = false;
    host.evaluate(&input).expect("frame 1");
    let out = host.evaluate(&fi(0.016, vec![], 2)).expect("frame 2");
    assert_eq!(out.mode, HostMode::Steady);
    assert_eq!(out.transition, None);
    assert_vec3(
        out.pose.position,
        Vec3::new(7.0, 0.0, 0.0),
        EPS,
        "instant switch",
    );
}

// ------------------------------------------------------------------
// Validation: follow modes
// ------------------------------------------------------------------

#[test]
fn follow_glued_is_exact() {
    let mut shot = static_shot("glued", Vec3::ZERO);
    shot.follow = FollowSpec::Glued {
        target: 0,
        damping: None,
    };
    let mut host = Host::new(scene(vec![shot], 1)).expect("valid scene");
    let out = host
        .evaluate(&fi(0.016, vec![tp(3.0, -2.0, 5.5)], 1))
        .expect("frame");
    assert_vec3(out.pose.position, Vec3::new(3.0, -2.0, 5.5), EPS, "glued");
}

#[test]
fn follow_simple_adds_offset() {
    let mut shot = static_shot("simple", Vec3::ZERO);
    shot.follow = FollowSpec::Simple {
        target: 0,
        offset: Vec3::new(0.0, 2.0, 6.0),
        damping: None,
    };
    let mut host = Host::new(scene(vec![shot], 1)).expect("valid scene");
    let out = host
        .evaluate(&fi(0.016, vec![tp(1.0, 1.0, 1.0)], 1))
        .expect("frame");
    assert_vec3(out.pose.position, Vec3::new(1.0, 3.0, 7.0), EPS, "simple");
}

#[test]
fn follow_group_two_targets_fixed_distance() {
    let mut shot = static_shot("group", Vec3::ZERO);
    shot.follow = FollowSpec::Group {
        targets: vec![0, 1],
        offset: Vec3::ZERO,
        distance: GroupDistance::Fixed(3.0),
        damping: None,
    };
    let mut host = Host::new(scene(vec![shot], 2)).expect("valid scene");
    let out = host
        .evaluate(&fi(0.016, vec![tp(0.0, 0.0, 0.0), tp(4.0, 0.0, 0.0)], 1))
        .expect("frame");
    // Centre (2,0,0) + identity back axis (0,0,1) * 3.
    assert_vec3(
        out.pose.position,
        Vec3::new(2.0, 0.0, 3.0),
        EPS,
        "group fixed",
    );
}

#[test]
fn follow_group_four_targets_auto_distance() {
    let mut shot = static_shot("groupauto", Vec3::ZERO);
    shot.follow = FollowSpec::Group {
        targets: vec![0, 1, 2, 3],
        offset: Vec3::ZERO,
        distance: GroupDistance::Auto {
            min: 2.0,
            max: 12.0,
            divisor: 20.0,
        },
        damping: None,
    };
    let mut host = Host::new(scene(vec![shot], 4)).expect("valid scene");
    let targets = vec![
        tp(0.0, 0.0, 0.0),
        tp(10.0, 0.0, 0.0),
        tp(0.0, 2.0, 2.0),
        tp(10.0, 2.0, 2.0),
    ];
    let out = host.evaluate(&fi(0.016, targets, 1)).expect("frame");
    // Longest axis 10 -> lerp(2, 12, 10/20) = 7; centre (5,1,1).
    assert_vec3(
        out.pose.position,
        Vec3::new(5.0, 1.0, 8.0),
        EPS,
        "group auto",
    );
}

#[test]
fn follow_group_single_target_degenerates_to_target() {
    let mut shot = static_shot("groupone", Vec3::ZERO);
    shot.follow = FollowSpec::Group {
        targets: vec![0],
        offset: Vec3::ZERO,
        distance: GroupDistance::Fixed(2.0),
        damping: None,
    };
    let mut host = Host::new(scene(vec![shot], 1)).expect("valid scene");
    let out = host
        .evaluate(&fi(0.016, vec![tp(1.0, 2.0, 3.0)], 1))
        .expect("frame");
    assert_vec3(
        out.pose.position,
        Vec3::new(1.0, 2.0, 5.0),
        EPS,
        "group single",
    );
}

#[test]
fn follow_path_closest_point_and_endpoint_clamp() {
    let mut shot = static_shot("path", Vec3::ZERO);
    shot.follow = FollowSpec::Path {
        target: 0,
        offset: Vec3::ZERO,
        points: vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0)],
        damping: None,
    };
    let mut host = Host::new(scene(vec![shot.clone()], 1)).expect("valid scene");
    let out = host
        .evaluate(&fi(0.016, vec![tp(3.0, 5.0, 0.0)], 1))
        .expect("frame");
    assert_vec3(
        out.pose.position,
        Vec3::new(3.0, 0.0, 0.0),
        EPS,
        "path closest",
    );
    let out = host
        .evaluate(&fi(0.016, vec![tp(15.0, 2.0, 0.0)], 1))
        .expect("frame");
    assert_vec3(
        out.pose.position,
        Vec3::new(10.0, 0.0, 0.0),
        EPS,
        "path clamp",
    );
}

fn framed_shot() -> ShotSpec {
    let mut shot = static_shot("framed", Vec3::new(0.0, 0.0, 5.0));
    shot.follow = FollowSpec::Framed {
        target: 0,
        offset: Vec3::ZERO,
        distance: 5.0,
        dead_zone_width: (0.1, 0.1),
        dead_zone_height: (0.1, 0.1),
        dead_zone_depth: (0.0, 0.0),
        aspect: 16.0 / 9.0,
        center_on_active: true,
        damping: None,
    };
    shot
}

#[test]
fn framed_centres_on_active_then_holds_inside_dead_zone() {
    let mut host = Host::new(scene(vec![framed_shot()], 1)).expect("valid scene");
    // Frame 1: centred on the target at the follow distance.
    let out = host
        .evaluate(&fi(0.016, vec![tp(0.0, 0.0, 0.0)], 1))
        .expect("frame 1");
    assert_vec3(out.pose.position, Vec3::new(0.0, 0.0, 5.0), EPS, "centred");
    // Frame 2: a small move stays inside the dead zone (limits are
    // ~0.68 in x and ~0.38 in y at distance 5, fov 75, aspect 16/9):
    // the camera must not move at all.
    let out = host
        .evaluate(&fi(0.016, vec![tp(0.3, 0.2, 0.0)], 1))
        .expect("frame 2");
    assert_vec3(
        out.pose.position,
        Vec3::new(0.0, 0.0, 5.0),
        EPS,
        "inside zone",
    );
}

#[test]
fn framed_moves_by_exact_overshoot() {
    let mut host = Host::new(scene(vec![framed_shot()], 1)).expect("valid scene");
    host.evaluate(&fi(0.016, vec![tp(0.0, 0.0, 0.0)], 1))
        .expect("frame 1");
    let out = host
        .evaluate(&fi(0.016, vec![tp(2.0, 0.0, 0.0)], 1))
        .expect("frame 2");
    let half_height = 5.0 * (75.0f64 / 2.0).to_radians().tan();
    let half_width = half_height * (16.0 / 9.0);
    let expected_x = 2.0 - 0.1 * half_width;
    assert_vec3(
        out.pose.position,
        Vec3::new(expected_x, 0.0, 5.0),
        1e-9,
        "overshoot",
    );
}

// ------------------------------------------------------------------
// Validation: look-at modes
// ------------------------------------------------------------------

#[test]
fn look_at_simple_geometry() {
    let mut shot = static_shot("look", Vec3::new(5.0, 0.0, 0.0));
    shot.look_at = LookAtSpec::Simple {
        target: 0,
        offset: Vec3::ZERO,
        damping_seconds: None,
    };
    let mut host = Host::new(scene(vec![shot], 1)).expect("valid scene");
    let out = host
        .evaluate(&fi(0.016, vec![tp(0.0, 0.0, 0.0)], 1))
        .expect("frame");
    assert_vec3(
        forward_of(&out),
        Vec3::new(-1.0, 0.0, 0.0),
        1e-12,
        "look -x",
    );
}

#[test]
fn look_at_group_aims_at_aabb_centre() {
    let mut shot = static_shot("lookgroup", Vec3::new(0.0, 0.0, 10.0));
    shot.look_at = LookAtSpec::Group {
        targets: vec![0, 1],
        offset: Vec3::ZERO,
        damping_seconds: None,
    };
    let mut host = Host::new(scene(vec![shot], 2)).expect("valid scene");
    let out = host
        .evaluate(&fi(0.016, vec![tp(2.0, 0.0, 0.0), tp(-2.0, 0.0, 0.0)], 1))
        .expect("frame");
    assert_vec3(
        forward_of(&out),
        Vec3::new(0.0, 0.0, -1.0),
        1e-12,
        "look centre",
    );
}

#[test]
fn look_at_mimic_copies_target_heading() {
    let yaw90 = Quat::from_axis_angle(Vec3::UP, std::f64::consts::FRAC_PI_2);
    let mut shot = static_shot("mimic", Vec3::new(1.0, 2.0, 3.0));
    shot.look_at = LookAtSpec::Mimic {
        target: 0,
        offset: Vec3::ZERO,
        damping_seconds: None,
    };
    let mut host = Host::new(scene(vec![shot], 1)).expect("valid scene");
    let target = tp_rot(9.0, 9.0, 9.0, yaw90);
    let out = host.evaluate(&fi(0.016, vec![target], 1)).expect("frame");
    let target_forward = yaw90.rotate(Vec3::FORWARD);
    assert_vec3(forward_of(&out), target_forward, 1e-12, "mimic heading");
}

// ------------------------------------------------------------------
// Validation: damping, noise, bounds, format
// ------------------------------------------------------------------

#[test]
fn follow_damping_lags_then_converges() {
    let mut shot = static_shot("damped", Vec3::ZERO);
    shot.follow = FollowSpec::Glued {
        target: 0,
        damping: Some(Vec3::new(0.1, 0.1, 0.1)),
    };
    let mut host = Host::new(scene(vec![shot], 1)).expect("valid scene");
    let target = vec![tp(3.0, 0.0, 0.0)];
    let first = host
        .evaluate(&fi(1.0 / 60.0, target.clone(), 1))
        .expect("f1");
    assert!(
        first.pose.position.x > 0.0 && first.pose.position.x < 3.0,
        "first damped frame must lag: {:?}",
        first.pose.position
    );
    let mut out = first;
    for _ in 0..240 {
        out = host
            .evaluate(&fi(1.0 / 60.0, target.clone(), 1))
            .expect("f");
    }
    assert_vec3(
        out.pose.position,
        Vec3::new(3.0, 0.0, 0.0),
        1e-6,
        "converged",
    );
}

fn noise_shot(positional: bool, rotational: bool) -> ShotSpec {
    let mut shot = static_shot("noisy", Vec3::ZERO);
    shot.follow = FollowSpec::Glued {
        target: 0,
        damping: None,
    };
    shot.noise = Some(NoiseSpec {
        seed: 42,
        amplitude: 10.0,
        frequency: 0.2,
        rotational,
        positional,
        rotational_multiplier: Vec3::new(1.0, 1.0, 1.0),
        positional_multiplier: Vec3::new(1.0, 1.0, 1.0),
    });
    shot
}

#[test]
fn noise_positional_offsets_stay_within_amplitude_bound() {
    // Bound of record: |offset_axis| <= multiplier/10 * trauma^2 *
    // amplitude = 1.0 at trauma 1, amplitude 10.
    let mut host = Host::new(scene(vec![noise_shot(true, false)], 1)).expect("scene");
    let mut moved = false;
    for frame in 0..240 {
        let mut input = fi(1.0 / 60.0, vec![tp(0.0, 0.0, 0.0)], 1);
        input.trauma[0] = 1.0;
        let out = host.evaluate(&input).expect("frame");
        let p = out.pose.position;
        assert!(
            p.x.abs() <= 1.0 + EPS && p.y.abs() <= 1.0 + EPS && p.z.abs() <= 1.0 + EPS,
            "frame {frame}: offset {p:?} exceeds the amplitude bound"
        );
        if p.length() > 0.05 {
            moved = true;
        }
    }
    assert!(moved, "noise never moved the camera in 240 frames");
}

#[test]
fn noise_trauma_zero_is_silent() {
    let mut host = Host::new(scene(vec![noise_shot(true, true)], 1)).expect("scene");
    for _ in 0..30 {
        let out = host
            .evaluate(&fi(1.0 / 60.0, vec![tp(1.0, 2.0, 3.0)], 1))
            .expect("frame");
        assert_vec3(
            out.pose.position,
            Vec3::new(1.0, 2.0, 3.0),
            EPS,
            "silent pos",
        );
        assert_eq!(out.pose.rotation, Quat::IDENTITY, "silent rotation");
    }
}

#[test]
fn noise_is_deterministic_for_a_fixed_seed() {
    let run = || {
        let mut host = Host::new(scene(vec![noise_shot(true, true)], 1)).expect("scene");
        let mut outputs = Vec::new();
        for _ in 0..120 {
            let mut input = fi(1.0 / 60.0, vec![tp(0.0, 0.0, 0.0)], 1);
            input.trauma[0] = 0.8;
            outputs.push(host.evaluate(&input).expect("frame"));
        }
        outputs
    };
    assert_eq!(run(), run(), "identical seed + inputs must be identical");
}

#[test]
fn bounds_do_not_clamp_inside_the_box() {
    let mut shot = static_shot("inside", Vec3::new(1.0, 1.0, 1.0));
    shot.tween.duration_seconds = 0.0;
    let mut sc = scene(vec![shot], 0);
    sc.bounds = Some(CameraBounds {
        min: Vec3::new(-5.0, -5.0, -5.0),
        max: Vec3::new(5.0, 5.0, 5.0),
    });
    let mut host = Host::new(sc).expect("valid scene");
    let out = host.evaluate(&fi(0.016, vec![], 1)).expect("frame");
    assert!(!out.bounds_clamped);
    assert_vec3(out.pose.position, Vec3::new(1.0, 1.0, 1.0), EPS, "inside");
}

#[test]
fn format_round_trip_is_byte_stable() {
    // One scene exercising every follow/look-at mode, a lock, noise,
    // and bounds; serialize -> parse -> equal value -> serialize ->
    // identical bytes.
    let mut s1 = ShotSpec::new("chase");
    s1.priority = 10;
    s1.follow = FollowSpec::Simple {
        target: 0,
        offset: Vec3::new(0.0, 2.0, 6.0),
        damping: Some(Vec3::new(0.2, 0.2, 0.2)),
    };
    s1.look_at = LookAtSpec::Simple {
        target: 0,
        offset: Vec3::ZERO,
        damping_seconds: Some(0.3),
    };
    s1.tween = TweenSpec {
        duration_seconds: 0.5,
        transition: Transition::Sine,
        ease: Ease::InOut,
    };
    s1.noise = Some(NoiseSpec {
        seed: -7,
        amplitude: 6.5,
        frequency: 0.35,
        rotational: true,
        positional: true,
        rotational_multiplier: Vec3::new(1.0, 0.5, 1.0),
        positional_multiplier: Vec3::new(0.25, 0.25, 0.25),
    });
    let mut s2 = ShotSpec::new("wide");
    s2.priority = 10;
    s2.follow = FollowSpec::Group {
        targets: vec![0, 1],
        offset: Vec3::ZERO,
        distance: GroupDistance::Auto {
            min: 4.0,
            max: 20.0,
            divisor: 8.0,
        },
        damping: None,
    };
    s2.look_at = LookAtSpec::Group {
        targets: vec![0, 1],
        offset: Vec3::new(0.0, 1.0, 0.0),
        damping_seconds: None,
    };
    let mut s3 = ShotSpec::new("rail");
    s3.follow = FollowSpec::Path {
        target: 1,
        offset: Vec3::new(0.0, 1.0, 0.0),
        points: vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(5.0, 0.0, -2.0),
            Vec3::new(9.0, 1.0, -2.0),
        ],
        damping: Some(Vec3::new(0.15, 0.15, 0.15)),
    };
    s3.axis_lock = Some(AxisLock {
        lock_x: false,
        lock_y: true,
        lock_z: false,
        values: Vec3::new(0.0, 2.5, 0.0),
    });
    let mut s4 = ShotSpec::new("framed-cam");
    s4.follow = FollowSpec::Framed {
        target: 0,
        offset: Vec3::ZERO,
        distance: 6.0,
        dead_zone_width: (0.15, 0.2),
        dead_zone_height: (0.1, 0.25),
        dead_zone_depth: (0.5, 1.5),
        aspect: 1.7777777777777777,
        center_on_active: false,
        damping: Some(Vec3::new(0.12, 0.12, 0.12)),
    };
    s4.look_at = LookAtSpec::Mimic {
        target: 1,
        offset: Vec3::new(0.0, 0.5, 0.0),
        damping_seconds: Some(0.4),
    };
    let mut s5 = ShotSpec::new("glued-cam");
    s5.follow = FollowSpec::Glued {
        target: 1,
        damping: None,
    };
    let mut sc = scene(vec![s1, s2, s3, s4, s5], 2);
    sc.host_layers = 3;
    sc.bounds = Some(CameraBounds {
        min: Vec3::new(-50.0, -10.0, -50.0),
        max: Vec3::new(50.0, 30.0, 50.0),
    });
    let text = serialize(&sc);
    let parsed = parse(&text).expect("canonical text must parse");
    assert_eq!(parsed, sc, "parse(serialize(scene)) must be the identity");
    let text2 = serialize(&parsed);
    assert_eq!(text2, text, "serialization must be byte-stable");
}

// ------------------------------------------------------------------
// Adversarial
// ------------------------------------------------------------------

#[test]
fn bounds_clamp_sentinel_outside_position_is_clamped() {
    // SENTINEL (adversarial half of the pair): a camera far outside
    // the bounds MUST come back clamped, with the flag set. If the
    // clamp were missing this test fails — that is its job.
    let shot = static_shot("far", Vec3::new(100.0, -100.0, 0.0));
    let mut sc = scene(vec![shot], 0);
    sc.bounds = Some(CameraBounds {
        min: Vec3::new(-5.0, -5.0, -5.0),
        max: Vec3::new(5.0, 5.0, 5.0),
    });
    let mut host = Host::new(sc).expect("valid scene");
    let out = host.evaluate(&fi(0.016, vec![], 1)).expect("frame");
    assert!(out.bounds_clamped, "clamp must be reported");
    assert_vec3(out.pose.position, Vec3::new(5.0, -5.0, 0.0), EPS, "clamped");
}

#[test]
fn empty_group_and_empty_path_are_refused() {
    let mut shot = static_shot("g", Vec3::ZERO);
    shot.follow = FollowSpec::Group {
        targets: vec![],
        offset: Vec3::ZERO,
        distance: GroupDistance::Fixed(3.0),
        damping: None,
    };
    let err = spec_error(scene(vec![shot], 0));
    assert!(matches!(err, SpecError::EmptyGroup { .. }), "{err}");

    let mut shot = static_shot("p", Vec3::ZERO);
    shot.follow = FollowSpec::Path {
        target: 0,
        offset: Vec3::ZERO,
        points: vec![],
        damping: None,
    };
    let err = spec_error(scene(vec![shot], 1));
    assert!(matches!(err, SpecError::EmptyPath { .. }), "{err}");
}

#[test]
fn target_out_of_range_is_refused() {
    let mut shot = static_shot("oor", Vec3::ZERO);
    shot.follow = FollowSpec::Glued {
        target: 7,
        damping: None,
    };
    let err = spec_error(scene(vec![shot], 2));
    assert!(
        matches!(err, SpecError::TargetOutOfRange { target: 7, .. }),
        "{err}"
    );
}

#[test]
fn degenerate_bounds_are_refused() {
    let shot = static_shot("b", Vec3::ZERO);
    let mut sc = scene(vec![shot], 0);
    sc.bounds = Some(CameraBounds {
        min: Vec3::new(5.0, 0.0, 0.0),
        max: Vec3::new(-5.0, 10.0, 10.0),
    });
    let err = spec_error(sc);
    assert!(
        matches!(err, SpecError::DegenerateBounds { axis: 0 }),
        "{err}"
    );
}

#[test]
fn negative_tween_duration_is_refused() {
    let mut shot = static_shot("neg", Vec3::ZERO);
    shot.tween.duration_seconds = -0.5;
    let err = spec_error(scene(vec![shot], 0));
    assert!(matches!(err, SpecError::OutOfRange { .. }), "{err}");
}

#[test]
fn malformed_format_is_refused_with_named_errors() {
    // Wrong version.
    let err = parse("torogao-vcam 99\ntargets 0\n").expect_err("version");
    assert!(format!("{err}").contains("version"), "{err}");
    // Non-finite token smuggled as a float.
    let err =
        parse("torogao-vcam 1\ntargets 0\nshot a\nposition NaN 0 0\nend\n").expect_err("NaN token");
    assert!(format!("{err}").contains("NaN"), "{err}");
    // Unknown follow mode.
    let err = parse("torogao-vcam 1\ntargets 0\nshot a\nfollow teleport 0\nend\n")
        .expect_err("unknown mode");
    assert!(format!("{err}").contains("teleport"), "{err}");
    // Missing targets statement.
    let err = parse("torogao-vcam 1\nshot a\nend\n").expect_err("missing targets");
    assert!(format!("{err}").contains("targets"), "{err}");
    // Missing header.
    let err = parse("targets 0\n").expect_err("missing header");
    assert!(format!("{err}").contains("header"), "{err}");
}

#[test]
fn frame_target_count_mismatch_is_refused_and_state_unchanged() {
    let mut shot = static_shot("glued", Vec3::ZERO);
    shot.follow = FollowSpec::Glued {
        target: 0,
        damping: None,
    };
    let sc = scene(vec![shot], 1);
    let mut host = Host::new(sc.clone()).expect("scene");
    let mut witness = Host::new(sc).expect("scene");
    let bad = fi(0.016, vec![], 1); // zero targets, scene declares 1
    let err = host.evaluate(&bad).expect_err("mismatch must refuse");
    assert!(
        matches!(err, FrameError::TargetCountMismatch { .. }),
        "{err}"
    );
    // The refused frame changed nothing: the next valid frame agrees
    // with a host that never saw the bad frame.
    let good = fi(0.016, vec![tp(4.0, 5.0, 6.0)], 1);
    assert_eq!(
        host.evaluate(&good).expect("frame"),
        witness.evaluate(&good).expect("frame")
    );
}

#[test]
fn negative_and_nonfinite_deltas_are_refused() {
    let shot = static_shot("s", Vec3::ZERO);
    let mut host = Host::new(scene(vec![shot], 0)).expect("scene");
    let err = host.evaluate(&fi(-0.016, vec![], 1)).expect_err("negative");
    assert!(matches!(err, FrameError::NegativeDelta), "{err}");
    let err = host.evaluate(&fi(f64::NAN, vec![], 1)).expect_err("nan");
    assert!(matches!(err, FrameError::NonFiniteDelta), "{err}");
}

#[test]
fn no_active_shot_holds_the_last_pose() {
    let shot = static_shot("only", Vec3::new(8.0, 0.0, 0.0));
    let mut host = Host::new(scene(vec![shot], 0)).expect("scene");
    let live = host.evaluate(&fi(0.016, vec![], 1)).expect("live frame");
    let mut input = fi(0.016, vec![], 1);
    input.active[0] = false;
    let held = host.evaluate(&input).expect("held frame");
    assert_eq!(held.mode, HostMode::NoActiveShot);
    assert_eq!(held.active_shot, None);
    assert_eq!(held.pose, live.pose, "pose must hold");
}

#[test]
fn mid_tween_interruption_is_a_named_state() {
    let a = static_shot("a", Vec3::ZERO);
    let mut b = static_shot("b", Vec3::new(20.0, 0.0, 0.0));
    b.tween.duration_seconds = 1.0;
    let mut c = static_shot("c", Vec3::new(40.0, 0.0, 0.0));
    c.tween.duration_seconds = 1.0;
    let mut host = Host::new(scene(vec![a, b, c], 0)).expect("scene");
    let only = |index: usize| {
        let mut input = fi(0.25, vec![], 3);
        for (i, flag) in input.active.iter_mut().enumerate() {
            *flag = i == index;
        }
        input
    };
    host.evaluate(&only(0)).expect("frame A");
    let out = host.evaluate(&only(1)).expect("frame B");
    assert_eq!(out.mode, HostMode::Transitioning);
    assert_vec3(
        out.pose.position,
        Vec3::new(5.0, 0.0, 0.0),
        EPS,
        "quarter to B",
    );
    // Interrupt: switch to C mid-tween. The event names it, and the
    // new tween starts from the interrupted pose (5,0,0).
    let out = host.evaluate(&only(2)).expect("frame C");
    assert_eq!(
        out.transition,
        Some(TransitionEvent::Interrupted { from: 1, to: 2 })
    );
    assert_eq!(out.mode, HostMode::Transitioning);
    assert_vec3(
        out.pose.position,
        Vec3::new(5.0 + 35.0 * 0.25, 0.0, 0.0),
        EPS,
        "interrupted tween starts from the current pose",
    );
}

#[test]
fn zero_duration_tween_switch_is_instant() {
    let a = static_shot("a", Vec3::ZERO);
    let b = static_shot("b", Vec3::new(-4.0, 0.0, 0.0)); // duration 0
    let mut host = Host::new(scene(vec![a, b], 0)).expect("scene");
    let mut input = fi(0.016, vec![], 2);
    input.active[1] = false;
    host.evaluate(&input).expect("frame A");
    let out = host.evaluate(&fi(0.016, vec![], 2)).expect("frame B");
    assert_eq!(out.mode, HostMode::Steady);
    assert_vec3(out.pose.position, Vec3::new(-4.0, 0.0, 0.0), EPS, "instant");
}

#[test]
fn priority_storm_stays_bounded_and_correct() {
    // 600 frames of churning eligibility/priority outcomes: every
    // output must be finite, and the winner must always be the
    // reference arbitration result.
    let mut shots = Vec::new();
    for i in 0..4 {
        let mut shot = static_shot(&format!("s{i}"), Vec3::new(i as f64 * 3.0, 0.0, 0.0));
        shot.priority = [3, 7, 7, 1][i];
        shot.tween.duration_seconds = 0.3;
        shots.push(shot);
    }
    let priorities = [3, 7, 7, 1];
    let mut host = Host::new(scene(shots, 0)).expect("scene");
    for frame in 0..600usize {
        let mut input = fi(1.0 / 60.0, vec![], 4);
        for i in 0..4 {
            input.active[i] = (frame + i) % 3 != 0;
            input.visible[i] = (frame / 2 + i) % 5 != 0;
        }
        // Reference arbitration.
        let mut expected: Option<usize> = None;
        let mut best = i32::MIN;
        for i in 0..4 {
            if input.active[i] && input.visible[i] && priorities[i] >= best {
                best = priorities[i];
                expected = Some(i);
            }
        }
        let out = host.evaluate(&input).expect("storm frame");
        assert_eq!(out.active_shot, expected, "frame {frame}");
        assert!(
            out.pose.position.is_finite() && out.pose.rotation.is_finite(),
            "frame {frame}: non-finite output"
        );
    }
}

// ------------------------------------------------------------------
// Twin-trace determinism
// ------------------------------------------------------------------

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn scenario_trace_hash(noise_seed: i64) -> u64 {
    let mut chase = ShotSpec::new("chase");
    chase.priority = 10;
    chase.follow = FollowSpec::Simple {
        target: 0,
        offset: Vec3::new(0.0, 2.0, 6.0),
        damping: Some(Vec3::new(0.2, 0.2, 0.2)),
    };
    chase.look_at = LookAtSpec::Simple {
        target: 0,
        offset: Vec3::ZERO,
        damping_seconds: Some(0.3),
    };
    chase.tween = TweenSpec {
        duration_seconds: 0.5,
        transition: Transition::Sine,
        ease: Ease::InOut,
    };
    chase.noise = Some(NoiseSpec {
        seed: noise_seed,
        amplitude: 6.0,
        frequency: 0.3,
        rotational: true,
        positional: true,
        rotational_multiplier: Vec3::new(1.0, 1.0, 1.0),
        positional_multiplier: Vec3::new(1.0, 1.0, 1.0),
    });
    let mut wide = ShotSpec::new("wide");
    wide.priority = 10;
    wide.follow = FollowSpec::Group {
        targets: vec![0, 1],
        offset: Vec3::ZERO,
        distance: GroupDistance::Auto {
            min: 4.0,
            max: 20.0,
            divisor: 8.0,
        },
        damping: None,
    };
    wide.look_at = LookAtSpec::Group {
        targets: vec![0, 1],
        offset: Vec3::ZERO,
        damping_seconds: None,
    };
    wide.tween = TweenSpec {
        duration_seconds: 1.0,
        transition: Transition::Quad,
        ease: Ease::Out,
    };
    let mut still = static_shot("still", Vec3::new(0.0, 3.0, 12.0));
    still.priority = 5;
    still.look_at = LookAtSpec::Simple {
        target: 1,
        offset: Vec3::ZERO,
        damping_seconds: None,
    };
    still.tween.duration_seconds = 0.25;
    let mut host = Host::new(scene(vec![chase, wide, still], 2)).expect("scene");
    let mut trace = String::new();
    for frame in 0..240usize {
        let t = frame as f64 / 60.0;
        let target0 = tp(
            5.0 * (t * 0.7).cos(),
            (t * 1.3).sin(),
            5.0 * (t * 0.7).sin(),
        );
        let target1 = tp(-3.0, 0.0, 2.0 * (t * 0.5).cos());
        let mut input = fi(1.0 / 60.0, vec![target0, target1], 3);
        input.active = vec![frame < 160, (80..200).contains(&frame), frame >= 160];
        let trauma = (frame as f64 / 240.0).min(1.0);
        input.trauma = vec![trauma, trauma, trauma];
        let out = host.evaluate(&input).expect("scenario frame");
        let p = out.pose.position;
        let r = out.pose.rotation;
        trace.push_str(&format!(
            "{}|{} {} {}|{} {} {} {}|{}|{:?}|{}\n",
            out.active_shot.map_or(-1, |i| i as i64),
            fmt_f64(p.x),
            fmt_f64(p.y),
            fmt_f64(p.z),
            fmt_f64(r.x),
            fmt_f64(r.y),
            fmt_f64(r.z),
            fmt_f64(r.w),
            fmt_f64(out.fov_degrees),
            out.mode,
            out.bounds_clamped,
        ));
    }
    fnv1a(trace.as_bytes())
}

#[test]
fn twin_trace_hashes_are_identical_and_seed_sensitive() {
    let first = scenario_trace_hash(42);
    let second = scenario_trace_hash(42);
    assert_eq!(first, second, "twin runs must be byte-identical");
    let perturbed = scenario_trace_hash(43);
    assert_ne!(
        first, perturbed,
        "a different noise seed must change the trace (hash sensitivity)"
    );
}
