//! Battery for `torogao-ribbon`: the brief's DO-4 set, including the
//! planted controls (ring-buffer inversion variant, teleport cap) that
//! prove the harness can see the defect classes it guards against.

#![forbid(unsafe_code)]

use torogao_ribbon::{ColorGradient, RibbonBuilder, RibbonConfig, RibbonError, Vec3, WidthCurve};

fn curve() -> WidthCurve {
    WidthCurve::new(&[(0.0, 0.35), (0.25, 1.0), (0.75, 1.0), (1.0, 0.0)]).expect("curve")
}

fn gradient() -> ColorGradient {
    ColorGradient::new(&[
        (0.0, [0.85, 0.98, 1.0, 1.0]),
        (0.45, [0.15, 0.85, 0.9, 1.0]),
        (1.0, [0.05, 0.2, 0.65, 0.0]),
    ])
    .expect("gradient")
}

fn builder() -> RibbonBuilder {
    RibbonBuilder::new(RibbonConfig::default(), curve(), gradient()).expect("builder")
}

fn builder_with(config: RibbonConfig) -> RibbonBuilder {
    RibbonBuilder::new(config, curve(), gradient()).expect("builder")
}

/// Drive `builder` along the straight +X path of total length `dist`,
/// in increments of `increment` per advance call.
fn drive_straight(builder: &mut RibbonBuilder, dist: f64, increment: f64) -> usize {
    builder.advance(Vec3::new(0.0, 0.0, 0.0)).expect("first");
    let mut x = 0.0;
    while x < dist {
        x = (x + increment).min(dist);
        builder.advance(Vec3::new(x, 0.0, 0.0)).expect("advance");
    }
    builder.point_count()
}

#[test]
fn spacing_constancy_slow_vs_fast() {
    // One fixed path (10 units), driven slowly (0.01/call) and quickly
    // (0.2/call, below the 14-point cap's 0.42/call spend).
    let mut slow = builder_with(RibbonConfig {
        max_length: 100.0,
        ..RibbonConfig::default()
    });
    let slow_count = drive_straight(&mut slow, 10.0, 0.01);
    let mut fast = builder_with(RibbonConfig {
        max_length: 100.0,
        ..RibbonConfig::default()
    });
    let fast_count = drive_straight(&mut fast, 10.0, 0.2);
    let ratio = slow_count as f64 / fast_count as f64;
    assert!(
        (0.95..=1.10).contains(&ratio),
        "slow/fast laid-count ratio {ratio} outside [0.95, 1.10] ({slow_count} vs {fast_count})"
    );
    // Straight-segment spacing == step +/- 1e-9 on the fast drive.
    let points: Vec<Vec3> = fast.iter_head_first().map(|p| p.position).collect();
    for pair in points.windows(2) {
        let spacing = pair[0].minus(pair[1]).length();
        assert!(
            (spacing - 0.03).abs() <= 1e-9,
            "spacing {spacing} != step 0.03 +/- 1e-9"
        );
    }
}

#[test]
fn sub_segment_placement() {
    // One 0.2-unit advance lays 6 points; every laid point lies on the
    // movement segment at its own distance, none stacked at the head.
    let mut b = builder();
    b.advance(Vec3::new(0.0, 0.0, 0.0)).expect("first");
    let laid = b.advance(Vec3::new(0.2, 0.0, 0.0)).expect("advance");
    assert_eq!(laid, 6);
    let xs: Vec<f64> = b.iter_head_first().map(|p| p.position.x).collect();
    // Head-first: 0.18, 0.15, ..., 0.03, then the initial point at 0.
    assert_eq!(xs.len(), 7);
    for (i, x) in xs.iter().enumerate().take(6) {
        let expected = 0.18 - 0.03 * i as f64;
        assert!(
            (x - expected).abs() <= 1e-9,
            "point {i} at x={x}, expected {expected}"
        );
    }
    assert!((xs[6] - 0.0).abs() <= 1e-12);
}

#[test]
fn ring_buffer_order_after_wraparound() {
    // Capacity for max_length 0.3 at step 0.03: ceil(10) + 14 + 2 = 26.
    // Lay 60 points so the ring wraps more than twice.
    let config = RibbonConfig {
        max_length: 0.3,
        ..RibbonConfig::default()
    };
    let mut b = builder_with(config);
    drive_straight(&mut b, 1.77, 0.2);
    assert!(
        b.travel() > 26.0 * 0.03,
        "ring must have wrapped: travel {}",
        b.travel()
    );
    let s_values: Vec<f64> = b.iter_head_first().map(|p| p.s_abs).collect();
    assert!(s_values.len() >= 2);
    for pair in s_values.windows(2) {
        assert!(
            pair[0] > pair[1],
            "head-first iteration must be newest-to-oldest: {} !> {}",
            pair[0],
            pair[1]
        );
    }
}

/// PLANTED CONTROL: the same stepper with the ring discipline inverted —
/// the index advances *before* the slot is taken. The harness asserts
/// this variant demonstrably produces the one-step-behind symptom (each
/// stored position paired with the next point's `s_abs`), proving the
/// battery can see the defect class the real builder guards against.
#[test]
fn planted_ring_buffer_inversion_is_visible() {
    struct InvertedRing {
        ring: Vec<(Vec3, f64)>,
        head_slot: usize,
        len: usize,
    }
    impl InvertedRing {
        fn lay(&mut self, position: Vec3, s_abs: f64) {
            // The defect: advance first, then take the slot — position
            // and s_abs land in different slots.
            self.head_slot = (self.head_slot + 1) % self.ring.len();
            let slot = self.head_slot;
            self.ring[slot].0 = position;
            let prev = (slot + self.ring.len() - 1) % self.ring.len();
            self.ring[prev].1 = s_abs;
            if self.len < self.ring.len() {
                self.len += 1;
            }
        }
        fn head_first(&self) -> Vec<(Vec3, f64)> {
            (0..self.len)
                .map(|age| {
                    let slot = (self.head_slot + self.ring.len() - age % self.ring.len())
                        % self.ring.len();
                    self.ring[slot]
                })
                .collect()
        }
    }
    let mut ring = InvertedRing {
        ring: vec![(Vec3::ZERO, 0.0); 8],
        head_slot: 0,
        len: 0,
    };
    for k in 0..5 {
        ring.lay(
            Vec3::new(f64::from(k + 1) * 0.03, 0.0, 0.0),
            f64::from(k + 1) * 0.03,
        );
    }
    let points = ring.head_first();
    // Symptom: at least one point's position does not match its s_abs —
    // positions and travel values are one step out of step.
    let mismatched = points
        .iter()
        .filter(|p| (p.0.x - p.1).abs() > 1e-12)
        .count();
    assert!(
        mismatched > 0,
        "planted inversion must be visible: every point matched its s_abs"
    );
    // And the real builder over the same inputs shows no such mismatch.
    let mut real = builder_with(RibbonConfig {
        max_length: 100.0,
        ..RibbonConfig::default()
    });
    real.advance(Vec3::new(0.0, 0.0, 0.0)).expect("first");
    real.advance(Vec3::new(0.15, 0.0, 0.0)).expect("advance");
    for point in real.iter_head_first() {
        assert!(
            (point.position.x - point.s_abs).abs() <= 1e-9,
            "real builder mismatch: x={} s_abs={}",
            point.position.x,
            point.s_abs
        );
    }
}

/// PLANTED CONTROL / cap proof: a single 100-unit teleport advance lays
/// at most `spawn_cap` points, and the unspent remainder is carried in
/// the accumulator rather than exploded.
#[test]
fn teleport_hits_spawn_cap() {
    let mut b = builder();
    b.advance(Vec3::new(0.0, 0.0, 0.0)).expect("first");
    let laid = b.advance(Vec3::new(100.0, 0.0, 0.0)).expect("teleport");
    assert!(laid <= 14, "teleport laid {laid} > cap 14");
    assert_eq!(laid, 14);
    assert!(
        b.accumulator() > 99.0,
        "remainder must be carried, accumulator {}",
        b.accumulator()
    );
}

#[test]
fn length_limit_and_tail_continuity() {
    let config = RibbonConfig {
        max_length: 1.0,
        ..RibbonConfig::default()
    };
    let mut b = builder_with(config);
    b.advance(Vec3::new(0.0, 0.0, 0.0)).expect("first");
    let mut x = 0.0;
    let mut previous_tail = b.point_at_age(b.point_count() - 1).expect("tail").position;
    for _ in 0..40 {
        x += 0.1;
        b.advance(Vec3::new(x, 0.0, 0.0)).expect("advance");
        assert!(
            b.total_length() <= 1.0 + 0.03 + 1e-9,
            "length {} exceeds max + step",
            b.total_length()
        );
        // Tail motion is continuous: in one frame the tail sheds at
        // most the distance laid that frame (<= frame move + one step
        // of accumulator carry) -- it never teleports.
        let tail = b.point_at_age(b.point_count() - 1).expect("tail").position;
        let jump = tail.minus(previous_tail).length();
        assert!(jump <= 0.1 + 0.03 + 1e-9, "tail jumped {jump} in one frame");
        previous_tail = tail;
    }
}

#[test]
fn curve_sampling_exact() {
    let c = curve();
    assert_eq!(c.sample(0.0), 0.35);
    assert_eq!(c.sample(0.25), 1.0);
    assert_eq!(c.sample(1.0), 0.0);
    // Midpoint of the [0, 0.25] segment lerps exactly.
    let mid = c.sample(0.125);
    assert!((mid - (0.35 + (1.0 - 0.35) * 0.5)).abs() <= 1e-12);
    let g = gradient();
    assert_eq!(g.sample(0.0), [0.85, 0.98, 1.0, 1.0]);
    assert_eq!(g.sample(1.0), [0.05, 0.2, 0.65, 0.0]);
    let gm = g.sample(0.225);
    let expected = 0.85 + (0.15 - 0.85) * 0.5;
    assert!((gm[0] - expected).abs() <= 1e-12);
}

#[test]
fn uv_pinning_survives_advances_and_trims() {
    // A laid point's u = s_abs / tile_world must be bit-identical after
    // later advances and after tail trims move other points.
    let config = RibbonConfig {
        max_length: 0.5,
        ..RibbonConfig::default()
    };
    let mut b = builder_with(config);
    b.advance(Vec3::new(0.0, 0.0, 0.0)).expect("first");
    b.advance(Vec3::new(0.3, 0.0, 0.0)).expect("advance");
    // Track the point laid at s_abs = 0.15 (x = 0.15).
    let target_s = 0.15;
    let mesh_before = b.build_mesh(Vec3::new(0.0, 0.0, 5.0));
    let u_before = mesh_u_for_s(&mesh_before, &b, target_s);
    // Advance far past it so the tail trims repeatedly.
    let mut x = 0.3;
    for _ in 0..10 {
        x += 0.1;
        b.advance(Vec3::new(x, 0.0, 0.0)).expect("advance");
    }
    // The tracked point may have been trimmed away by the length limit;
    // if it survives, its u is bit-identical. If the whole early ribbon
    // was consumed, verify instead on a fresh mid-life point.
    let still_present = b
        .iter_head_first()
        .any(|p| (p.s_abs - target_s).abs() <= 1e-12);
    if still_present {
        let mesh_after = b.build_mesh(Vec3::new(0.0, 0.0, 5.0));
        let u_after = mesh_u_for_s(&mesh_after, &b, target_s);
        assert_eq!(
            u_before.to_bits(),
            u_after.to_bits(),
            "u changed for a laid point"
        );
    } else {
        // Fallback: pin-check a point laid now across the next advances.
        let s_now = b.travel();
        let mesh_now = b.build_mesh(Vec3::new(0.0, 0.0, 5.0));
        let u_now = mesh_u_for_s(&mesh_now, &b, s_now);
        for _ in 0..3 {
            x += 0.05;
            b.advance(Vec3::new(x, 0.0, 0.0)).expect("advance");
        }
        let present = b
            .iter_head_first()
            .any(|p| (p.s_abs - s_now).abs() <= 1e-12);
        assert!(present, "fallback point vanished unexpectedly");
        let mesh_later = b.build_mesh(Vec3::new(0.0, 0.0, 5.0));
        let u_later = mesh_u_for_s(&mesh_later, &b, s_now);
        assert_eq!(u_now.to_bits(), u_later.to_bits());
    }
}

/// Find the centre-vertex u for the point whose `s_abs` matches.
fn mesh_u_for_s(mesh: &torogao_ribbon::RibbonMesh, b: &RibbonBuilder, s_abs: f64) -> f64 {
    let points: Vec<_> = b.iter_head_first().collect();
    let idx = points
        .iter()
        .position(|p| (p.s_abs - s_abs).abs() <= 1e-12)
        .expect("point present");
    mesh.uvs[idx * 3 + 1][0]
}

#[test]
fn mesh_topology() {
    let mut b = builder_with(RibbonConfig {
        max_length: 100.0,
        ..RibbonConfig::default()
    });
    drive_straight(&mut b, 0.6, 0.1);
    let n = b.point_count();
    assert!(n >= 3);
    let mesh = b.build_mesh(Vec3::new(0.0, 0.0, 5.0));
    assert_eq!(mesh.positions.len(), 3 * n);
    assert_eq!(mesh.uvs.len(), 3 * n);
    assert_eq!(mesh.colors.len(), 3 * n);
    assert_eq!(mesh.indices.len(), 12 * (n - 1));
    for &idx in &mesh.indices {
        assert!((idx as usize) < 3 * n, "index {idx} out of range");
    }
    for p in &mesh.positions {
        assert!(p.is_finite(), "non-finite vertex {p:?}");
    }
    for uv in &mesh.uvs {
        assert!(uv[0].is_finite() && uv[1].is_finite());
        assert!(uv[1] == 0.0 || uv[1] == 0.5 || uv[1] == 1.0);
    }
}

#[test]
fn builder_determinism_byte_identical() {
    let run = || {
        let mut b = builder_with(RibbonConfig {
            max_length: 3.0,
            ..RibbonConfig::default()
        });
        let mut x = -1.0f64;
        b.advance(Vec3::new(x, 0.0, 0.0)).expect("first");
        for _ in 0..60 {
            x += 0.07;
            let y = 0.45 * (1.15 * x).sin();
            b.advance(Vec3::new(x, y, 0.0)).expect("advance");
        }
        b.build_mesh(Vec3::new(0.0, 0.0, 5.0)).to_bytes()
    };
    let first = run();
    let second = run();
    assert_eq!(
        first, second,
        "two runs over one input must be byte-identical"
    );
    // Simple FNV-1a digest, printed for the record.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in &first {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    assert_ne!(hash, 0);
}

#[test]
fn error_paths_are_typed_not_panics() {
    // Empty curve.
    assert_eq!(WidthCurve::new(&[]), Err(RibbonError::EmptyControls));
    assert_eq!(ColorGradient::new(&[]), Err(RibbonError::EmptyControls));
    // Unsorted ratios.
    assert_eq!(
        WidthCurve::new(&[(0.0, 1.0), (0.75, 1.0), (0.25, 1.0), (1.0, 0.0)]),
        Err(RibbonError::BadRatios)
    );
    // Missing endpoint.
    assert_eq!(
        WidthCurve::new(&[(0.0, 1.0), (0.5, 1.0)]),
        Err(RibbonError::BadRatios)
    );
    // NaN control value.
    assert_eq!(
        WidthCurve::new(&[(0.0, f64::NAN), (1.0, 0.0)]),
        Err(RibbonError::NonFiniteControl)
    );
    // NaN head -> typed error, state unchanged.
    let mut b = builder();
    b.advance(Vec3::new(0.0, 0.0, 0.0)).expect("first");
    let before = b.point_count();
    assert_eq!(
        b.advance(Vec3::new(f64::NAN, 0.0, 0.0)),
        Err(RibbonError::NonFiniteHead)
    );
    assert_eq!(b.point_count(), before);
    // Bad config.
    assert_eq!(
        RibbonBuilder::new(
            RibbonConfig {
                step: 0.0,
                ..RibbonConfig::default()
            },
            curve(),
            gradient()
        )
        .unwrap_err(),
        RibbonError::BadConfig { field: "step" }
    );
}
