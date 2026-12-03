//! Mojo/PTX gate harness (Mojo K3 census lane, 2026-12-03):
//! drives the Mojo GPU kernels in `crates/torogao-garment-build/
//! mojo/` (`census_classify.mojo`, `census_chamfer.mojo`) over
//! synthetic fixtures with known ground truth, and gates them
//! against the CPU instruments of record:
//!
//! - Classification: the per-shell census of record
//!   (`build::densified_census`, torogao 0e1adb42; bar G4,
//!   AUTHORING-SPEC §2, ledger L-221). The harness carries a
//!   brute-force transcription of `per_shell_clearance` /
//!   `signed_from` / `shell_winding` / `point_triangle_closest`
//!   (the CPU SoupGrid is acceleration only; its own fallback
//!   for unreachable shells is the direct search transcribed
//!   here, under the same (distance, triangle-index) win
//!   rule). The transcription is itself bound to the census
//!   of record per fixture: the crate's `densified_census`
//!   vertex census over the same points must reproduce the
//!   transcription's inside count, worst clearance, and worst
//!   shell name. A fixture whose binding fails is reported,
//!   and its kernel comparison is not evidence.
//! - Chamfer: directional nearest distances from meshfit's
//!   own `spatial::PointGrid` (the exact-nearest instrument
//!   `measure::measure_chamfer` reads), reduced by
//!   transcriptions of measure.rs's `mean` / `percentile95`.
//!   Fixture C1 additionally carries analytic ground truth.
//!
//! Divergence control: one fixture runs a body with a single
//! triangle's winding flipped. The CPU reference must change
//! the affected classifications (vs the unflipped ground
//! truth), the kernel must track the flipped CPU reference,
//! and the flipped kernel output must mismatch the
//! unflipped ground truth — the gate catches the mismatch
//! or the control has not tripped.
//!
//! Usage:
//!   census-mojo-bench --classify-bin PATH --chamfer-bin PATH
//!                     --work DIR --device-id N [--reps N]
//!                     [--scale-points N]
//!
//! Prints one fact per line; exits non-zero when any gate
//! fails. Fixture geometry is synthetic throughout (boxes,
//! cups, spheres) — no character data.

use std::io::Write;
use std::process::Command;
use std::time::Instant;

use torogao_garment_build::body::BodySurface;
use torogao_garment_build::build::densified_census;
use torogao_meshfit::spatial::PointGrid;

// ---------- small f64 vector helpers (body.rs idioms) ----------

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

// ---------- CPU transcription of the census of record ----------

fn tri_pts(body: &BodySurface, ti: u32) -> [[f64; 3]; 3] {
    let mut t = [[0.0; 3]; 3];
    for k in 0..3 {
        let v = body.positions[body.indices[(3 * ti) as usize + k] as usize];
        t[k] = [v[0] as f64, v[1] as f64, v[2] as f64];
    }
    t
}

/// point_triangle_closest, transcribed from build.rs.
fn point_triangle_closest(p: [f64; 3], t: [[f64; 3]; 3]) -> ([f64; 3], f64) {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let dist = |q: [f64; 3]| dot(sub(p, q), sub(p, q)).sqrt();
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, dist(a));
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, dist(b));
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [
            a[0] + ab[0] * v,
            a[1] + ab[1] * v,
            a[2] + ab[2] * v,
        ];
        return (q, dist(q));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, dist(c));
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [
            a[0] + ac[0] * w,
            a[1] + ac[1] * w,
            a[2] + ac[2] * w,
        ];
        return (q, dist(q));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let q = [
            b[0] + (c[0] - b[0]) * w,
            b[1] + (c[1] - b[1]) * w,
            b[2] + (c[2] - b[2]) * w,
        ];
        return (q, dist(q));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    (q, dist(q))
}

/// signed_from, transcribed from build.rs.
fn signed_from(body: &BodySurface, p: [f64; 3], hit: (f64, u32, [f64; 3])) -> f64 {
    let (d, ti, q) = hit;
    let t = tri_pts(body, ti);
    let u = sub(t[1], t[0]);
    let w = sub(t[2], t[0]);
    let n = cross(u, w);
    let len = dot(n, n).sqrt();
    if len == 0.0 {
        return d;
    }
    let n = [n[0] / len, n[1] / len, n[2] / len];
    let side = dot(sub(p, q), n);
    if side < 0.0 {
        -d
    } else {
        d
    }
}

/// shell_winding, transcribed from build.rs (Van Oosterom &
/// Strackee, absolute value, triangle index order).
fn shell_winding(body: &BodySurface, range: (usize, usize), p: [f64; 3]) -> f64 {
    let (start, count) = range;
    let mut sum = 0.0f64;
    for ti in (start / 3)..((start + count) / 3) {
        let t = tri_pts(body, ti as u32);
        let a = sub(t[0], p);
        let b = sub(t[1], p);
        let c = sub(t[2], p);
        let la = dot(a, a).sqrt();
        let lb = dot(b, b).sqrt();
        let lc = dot(c, c).sqrt();
        let num = dot(a, cross(b, c));
        let den = la * lb * lc + dot(a, b) * lc + dot(b, c) * la + dot(c, a) * lb;
        sum += 2.0 * num.atan2(den);
    }
    (sum / (4.0 * std::f64::consts::PI)).abs()
}

struct ShellInfo {
    ranges: Vec<(usize, usize)>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
}

/// shell_set, transcribed from build.rs.
fn shell_set(body: &BodySurface) -> ShellInfo {
    let ranges: Vec<(usize, usize)> = if body.part_index_ranges.is_empty() {
        vec![(0, body.indices.len())]
    } else {
        body.part_index_ranges.clone()
    };
    let mut lo = Vec::with_capacity(ranges.len());
    let mut hi = Vec::with_capacity(ranges.len());
    for &(start, count) in &ranges {
        let mut l = [f64::MAX; 3];
        let mut h = [f64::MIN; 3];
        for &vi in &body.indices[start..start + count] {
            let p = body.positions[vi as usize];
            for a in 0..3 {
                l[a] = l[a].min(p[a] as f64);
                h[a] = h[a].max(p[a] as f64);
            }
        }
        lo.push(l);
        hi.push(h);
    }
    ShellInfo { ranges, lo, hi }
}

/// One point's per-shell clearance, brute force (the grid's
/// direct-search semantics), transcribed from
/// per_shell_clearance. Returns (clearance, named shell when
/// negative, minimum-value shell, that shell's winding or
/// -1 when the CPU never evaluates it).
fn per_shell_brute(
    body: &BodySurface,
    shells: &ShellInfo,
    p: [f64; 3],
) -> (f64, Option<usize>, Option<usize>, f64) {
    let n_tris = body.indices.len() / 3;
    let mut global: Option<(f64, u32, [f64; 3])> = None;
    for ti in 0..n_tris {
        let (q, d) = point_triangle_closest(p, tri_pts(body, ti as u32));
        if global.map_or(true, |(bd, bti, _)| (d, ti as u32) < (bd, bti)) {
            global = Some((d, ti as u32, q));
        }
    }
    let global_d = global.map_or(f64::MAX, |(d, _, _)| d);
    let cand: Vec<usize> = (0..shells.ranges.len())
        .filter(|&s| (0..3).all(|a| shells.lo[s][a] <= p[a] && p[a] <= shells.hi[s][a]))
        .collect();
    if cand.is_empty() {
        return (global_d, None, None, -1.0);
    }
    let mut worst: Option<(f64, usize, f64)> = None;
    for &s in &cand {
        let (start, count) = shells.ranges[s];
        let mut best: Option<(f64, u32, [f64; 3])> = None;
        for t in (start / 3)..((start + count) / 3) {
            let ti = t as u32;
            let (q, d) = point_triangle_closest(p, tri_pts(body, ti));
            if best.map_or(true, |(bd, bti, _)| (d, ti) < (bd, bti)) {
                best = Some((d, ti, q));
            }
        }
        let hit = best.expect("a shell with a range has triangles");
        let signed = signed_from(body, p, hit);
        let mut w = -1.0;
        let v = if signed < 0.0 {
            w = shell_winding(body, shells.ranges[s], p);
            if w > 0.5 {
                signed
            } else {
                hit.0
            }
        } else {
            hit.0
        };
        if worst.map_or(true, |(wv, _, _)| v < wv) {
            worst = Some((v, s, w));
        }
    }
    let (v, s, w) = worst.expect("candidate list is non-empty");
    if v < 0.0 {
        (v, Some(s), Some(s), w)
    } else {
        (global_d, None, Some(s), w)
    }
}

// ---------- synthetic bodies (landed-test geometry) ----------

fn push_box(
    positions: &mut Vec<[f32; 3]>,
    indices: &mut Vec<u32>,
    lo: [f32; 3],
    hi: [f32; 3],
    open_bottom: bool,
) {
    // The landed tests' outward-normal cube template.
    let base = positions.len() as u32;
    let (x0, y0, z0) = (lo[0], lo[1], lo[2]);
    let (x1, y1, z1) = (hi[0], hi[1], hi[2]);
    positions.extend_from_slice(&[
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ]);
    let mut faces: Vec<[u32; 3]> = vec![
        [3, 6, 2],
        [3, 7, 6], // top (+y)
        [0, 2, 1],
        [0, 3, 2], // front (-z)
        [4, 5, 6],
        [4, 6, 7], // back (+z)
        [0, 7, 3],
        [0, 4, 7], // left (-x)
        [1, 2, 6],
        [1, 6, 5], // right (+x)
    ];
    if !open_bottom {
        faces.push([0, 1, 5]);
        faces.push([0, 5, 4]); // bottom (-y)
    }
    for f in faces {
        indices.extend_from_slice(&[base + f[0], base + f[1], base + f[2]]);
    }
}

fn make_body(
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
    names: Vec<&str>,
    ranges: Vec<(usize, usize)>,
) -> BodySurface {
    let vc = positions.len();
    BodySurface {
        positions,
        indices,
        joints: Vec::new(),
        weights: Vec::new(),
        class_mass: Vec::new(),
        joint_names: Vec::new(),
        joint_positions: Vec::new(),
        inverse_bind_matrices: Vec::new(),
        skeleton_root: None,
        glb_json: serde_json::Value::Null,
        file_sha256: String::new(),
        part_names: names.iter().map(|s| s.to_string()).collect(),
        part_index_ranges: ranges,
        vertex_count_total: vc,
    }
}

/// The landed unit-control body: closed Torso box + open
/// Arm_R cup (build.rs two_shell_body).
fn two_shell_body() -> BodySurface {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    push_box(
        &mut positions,
        &mut indices,
        [-0.15, 0.85, -0.15],
        [0.15, 1.15, 0.15],
        false,
    );
    let torso_count = indices.len();
    push_box(
        &mut positions,
        &mut indices,
        [-0.02, 1.30, -0.02],
        [0.02, 1.50, 0.02],
        true,
    );
    let total = indices.len();
    make_body(
        positions,
        indices,
        vec!["Ctl_Body_Torso", "Ctl_Body_Arm_R"],
        vec![(0, torso_count), (torso_count, total - torso_count)],
    )
}

/// The landed flare control body (build.rs flare_body).
fn flare_body() -> BodySurface {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    push_box(
        &mut positions,
        &mut indices,
        [0.30, 0.90, -0.03],
        [0.36, 0.96, 0.03],
        false,
    );
    let quad_base = positions.len() as u32;
    positions.extend_from_slice(&[
        [-0.1f32, 1.0, -0.1],
        [0.1, 1.0, -0.1],
        [0.1, 1.0, 0.1],
        [-0.1, 1.0, 0.1],
    ]);
    indices.extend_from_slice(&[
        quad_base,
        quad_base + 2,
        quad_base + 1,
        quad_base,
        quad_base + 3,
        quad_base + 2,
    ]);
    let total = indices.len();
    make_body(positions, indices, vec!["Ctl_Body_Flare"], vec![(0, total)])
}

fn box_body(lo: [f32; 3], hi: [f32; 3], name: &str) -> BodySurface {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    push_box(&mut positions, &mut indices, lo, hi, false);
    let total = indices.len();
    make_body(positions, indices, vec![name], vec![(0, total)])
}

fn nested_body() -> BodySurface {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    push_box(
        &mut positions,
        &mut indices,
        [-0.3, -0.3, -0.3],
        [0.3, 0.3, 0.3],
        false,
    );
    let outer = indices.len();
    push_box(
        &mut positions,
        &mut indices,
        [-0.1, -0.1, -0.1],
        [0.1, 0.1, 0.1],
        false,
    );
    let total = indices.len();
    make_body(
        positions,
        indices,
        vec!["Outer", "Inner"],
        vec![(0, outer), (outer, total - outer)],
    )
}

fn open_box_body() -> BodySurface {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    push_box(
        &mut positions,
        &mut indices,
        [-0.2, 0.0, -0.2],
        [0.2, 0.4, 0.2],
        true,
    );
    let total = indices.len();
    make_body(positions, indices, vec!["OpenBox"], vec![(0, total)])
}

/// UV sphere shell, outward winding (verified in-lane by the
/// centre point's classification, fixture F0). Single pole
/// vertices with fans: a duplicated-pole grid's zero-area
/// pole triangles make the census of record's closest-point
/// face branch produce NaN clearances (its vertex fold
/// unwraps partial_cmp), so the fixture carries no
/// degenerate triangles.
fn push_sphere(
    positions: &mut Vec<[f32; 3]>,
    indices: &mut Vec<u32>,
    centre: [f32; 3],
    r: f32,
    lat: usize,
    lon: usize,
) {
    let base = positions.len() as u32;
    let top = base;
    positions.push([centre[0], centre[1] + r, centre[2]]);
    // Rings i = 1..lat (ring i at phi = pi*i/lat).
    let ring = |i: usize, j: usize| base + 1 + ((i - 1) * lon + (j % lon)) as u32;
    for i in 1..lat {
        let phi = std::f32::consts::PI * (i as f32) / (lat as f32);
        for j in 0..lon {
            let theta = 2.0 * std::f32::consts::PI * (j as f32) / (lon as f32);
            positions.push([
                centre[0] + r * phi.sin() * theta.cos(),
                centre[1] + r * phi.cos(),
                centre[2] + r * phi.sin() * theta.sin(),
            ]);
        }
    }
    let bottom = positions.len() as u32;
    positions.push([centre[0], centre[1] - r, centre[2]]);
    // Top fan: (pole, next, current) — the surviving half of
    // the grid template's pole quads.
    for j in 0..lon {
        indices.extend_from_slice(&[top, ring(1, j + 1), ring(1, j)]);
    }
    // Middle quads: (a, b, c) and (b, d, c) with phi from
    // the +y pole down and theta around +y.
    for i in 1..lat - 1 {
        for j in 0..lon {
            let a = ring(i, j);
            let b = ring(i, j + 1);
            let c = ring(i + 1, j);
            let d = ring(i + 1, j + 1);
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    // Bottom fan: (current, next, pole).
    for j in 0..lon {
        indices.extend_from_slice(&[ring(lat - 1, j), ring(lat - 1, j + 1), bottom]);
    }
}

fn spheres_body() -> BodySurface {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    push_sphere(&mut positions, &mut indices, [0.0, 0.0, 0.0], 0.5, 24, 48);
    let a_count = indices.len();
    push_sphere(&mut positions, &mut indices, [0.9, 0.0, 0.0], 0.3, 16, 32);
    let total = indices.len();
    make_body(
        positions,
        indices,
        vec!["SphereA", "SphereB"],
        vec![(0, a_count), (a_count, total - a_count)],
    )
}

/// Deterministic LCG points in a box (fixture generation
/// only; the same points feed CPU and GPU).
fn lcg_points(n: usize, lo: [f32; 3], hi: [f32; 3], seed: u64) -> Vec<[f32; 3]> {
    let mut state = seed;
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) as f32) / ((1u64 << 31) as f32)
    };
    (0..n)
        .map(|_| {
            [
                lo[0] + (hi[0] - lo[0]) * next(),
                lo[1] + (hi[1] - lo[1]) * next(),
                lo[2] + (hi[2] - lo[2]) * next(),
            ]
        })
        .collect()
}

// ---------- fixtures ----------

struct Fixture {
    name: &'static str,
    body: BodySurface,
    points: Vec<[f32; 3]>,
    /// Planted ground-truth inside flags, where geometry
    /// makes them certain. None = CPU is the only truth.
    planted: Option<Vec<bool>>,
}

fn fixtures(scale_points: usize) -> Vec<Fixture> {
    let mut out: Vec<Fixture> = Vec::new();

    // F1: one closed box.
    let pts: Vec<[f32; 3]> = vec![
        [0.0, 0.0, 0.0],       // centre: inside
        [0.10, 0.0, 0.0],      // inside, 50 mm from the +x face
        [-0.14, -0.14, -0.14], // inside, near the corner
        [0.30, 0.0, 0.0],      // outside
        [2.0, 2.0, 2.0],       // far outside
        [0.15, 0.0, 0.0],      // on the +x face: not inside
        [0.16, 0.05, 0.05],    // outside, near the face
        [0.0, 0.5, 0.0],       // above, outside the AABB
        [-0.5, 0.1, 0.1],      // beside, outside the AABB
    ];
    let planted = vec![true, true, true, false, false, false, false, false, false];
    out.push(Fixture {
        name: "F1-closed-box",
        body: box_body([-0.15, -0.15, -0.15], [0.15, 0.15, 0.15], "Box"),
        points: pts,
        planted: Some(planted),
    });

    // F2: the landed two-shell control body.
    let pts: Vec<[f32; 3]> = vec![
        [0.0, 1.0, 0.0],   // inside Torso (control A site)
        [0.0, 1.29, 0.0],  // hollow under the cup: outside
        [0.0, 1.40, 0.0],  // inside the open cup
        [0.0, 1.25, 0.0],  // below the cup rim, above Torso
        [0.10, 1.40, 0.0], // beside the cup (outside its AABB)
        [0.0, 0.90, 0.0],  // inside Torso, low
        [0.0, 1.60, 0.0],  // above everything
    ];
    let planted = vec![true, false, true, false, false, true, false];
    out.push(Fixture {
        name: "F2-two-shell-control",
        body: two_shell_body(),
        points: pts,
        planted: Some(planted),
    });

    // F3: nested shells.
    let pts: Vec<[f32; 3]> = vec![
        [0.0, 0.0, 0.0],   // inside both
        [0.2, 0.0, 0.0],   // annulus: inside Outer only
        [0.05, 0.05, 0.0], // inside both
        [0.5, 0.0, 0.0],   // outside both
        [0.0, -0.2, 0.1],  // annulus
    ];
    let planted = vec![true, true, true, false, true];
    out.push(Fixture {
        name: "F3-nested-shells",
        body: nested_body(),
        points: pts,
        planted: Some(planted),
    });

    // F4: the landed flare control body.
    let pts: Vec<[f32; 3]> = vec![
        [0.0, 0.95, 0.0],   // under the flare quad: sign -50mm,
        // winding ~0.3: outside (the L-221 plane-test class)
        [0.33, 0.93, 0.0],  // inside the small box
        [0.0, 1.05, 0.0],   // above the quad
        [-0.5, 0.95, 0.0],  // beside, outside the AABB slab region
    ];
    let planted = vec![false, true, false, false];
    out.push(Fixture {
        name: "F4-flare-control",
        body: flare_body(),
        points: pts,
        planted: Some(planted),
    });

    // F5: near-threshold sweep through an open box's rim
    // plane — the adversarial winding-threshold class.
    let mut pts: Vec<[f32; 3]> = Vec::new();
    let mut y = -0.06f32;
    while y <= 0.301 {
        pts.push([0.0, y, 0.0]);
        y += 0.002;
    }
    let mut x = -0.19f32;
    while x <= 0.191 {
        pts.push([x, 0.0, 0.0]);
        x += 0.01;
    }
    for &gx in &[-0.15f32, -0.05, 0.05, 0.15] {
        for &gz in &[-0.15f32, -0.05, 0.05, 0.15] {
            pts.push([gx, 0.0, gz]);
        }
    }
    out.push(Fixture {
        name: "F5-open-box-threshold-sweep",
        body: open_box_body(),
        points: pts,
        planted: None,
    });

    // F0: sphere orientation — centres planted inside,
    // the gap point planted outside.
    out.push(Fixture {
        name: "F0-sphere-orientation",
        body: spheres_body(),
        points: vec![
            [0.0, 0.0, 0.0],
            [0.9, 0.0, 0.0],
            [0.55, 0.0, 0.0],
            [0.0, 0.49, 0.0],
            [0.0, 0.51, 0.0],
        ],
        planted: Some(vec![true, true, false, true, false]),
    });

    // F6: scale — two sphere shells, batched points.
    let mut pts = lcg_points(
        scale_points,
        [-0.9, -0.9, -0.9],
        [1.5, 0.9, 0.9],
        0x5EED_2026_1203,
    );
    pts.push([0.0, 0.0, 0.0]); // centre of A: inside
    pts.push([0.9, 0.0, 0.0]); // centre of B: inside
    pts.push([0.55, 0.0, 0.0]); // between the spheres: outside
    out.push(Fixture {
        name: "F6-two-spheres-scale",
        body: spheres_body(),
        points: pts,
        planted: None,
    });

    out
}

// ---------- kernel IO ----------

fn write_classify_input(path: &std::path::Path, body: &BodySurface, points: &[[f32; 3]]) {
    let shells = shell_set(body);
    let mut buf: Vec<u8> = Vec::new();
    let u64w = |buf: &mut Vec<u8>, v: u64| buf.extend_from_slice(&v.to_le_bytes());
    u64w(&mut buf, points.len() as u64);
    u64w(&mut buf, body.positions.len() as u64);
    u64w(&mut buf, (body.indices.len() / 3) as u64);
    u64w(&mut buf, shells.ranges.len() as u64);
    for &(s, c) in &shells.ranges {
        u64w(&mut buf, s as u64);
        u64w(&mut buf, c as u64);
    }
    for s in 0..shells.ranges.len() {
        for a in 0..3 {
            buf.extend_from_slice(&shells.lo[s][a].to_le_bytes());
        }
        for a in 0..3 {
            buf.extend_from_slice(&shells.hi[s][a].to_le_bytes());
        }
    }
    for v in &body.positions {
        for a in 0..3 {
            buf.extend_from_slice(&v[a].to_le_bytes());
        }
    }
    for &i in &body.indices {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    for p in points {
        for a in 0..3 {
            buf.extend_from_slice(&p[a].to_le_bytes());
        }
    }
    std::fs::write(path, buf).expect("write classify input");
}

struct GpuRecord {
    clearance: f64,
    winding: f64,
    shell: i64,
    worst_shell: i64,
}

fn run_classify(
    bin: &str,
    work: &std::path::Path,
    tag: &str,
    body: &BodySurface,
    points: &[[f32; 3]],
    reps: usize,
    device_id: usize,
) -> (Vec<GpuRecord>, String) {
    let in_path = work.join(format!("{tag}-classify-in.bin"));
    let out_path = work.join(format!("{tag}-classify-out.bin"));
    write_classify_input(&in_path, body, points);
    let output = Command::new(bin)
        .arg(&in_path)
        .arg(&out_path)
        .arg(reps.to_string())
        .arg(device_id.to_string())
        .output()
        .expect("run census_classify");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    if !output.status.success() {
        panic!(
            "census_classify failed for {tag}: {stdout} {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let bytes = std::fs::read(&out_path).expect("read classify output");
    assert_eq!(bytes.len(), points.len() * 32, "classify output length");
    let recs = (0..points.len())
        .map(|i| {
            let o = i * 32;
            GpuRecord {
                clearance: f64::from_le_bytes(bytes[o..o + 8].try_into().unwrap()),
                winding: f64::from_le_bytes(bytes[o + 8..o + 16].try_into().unwrap()),
                shell: i64::from_le_bytes(bytes[o + 16..o + 24].try_into().unwrap()),
                worst_shell: i64::from_le_bytes(bytes[o + 24..o + 32].try_into().unwrap()),
            }
        })
        .collect();
    (recs, stdout)
}

fn kernel_median_ms(stdout: &str) -> f64 {
    for line in stdout.lines() {
        if let Some(v) = line.strip_prefix("KERNEL_MEDIAN_MS ") {
            return v.trim().parse().unwrap_or(-1.0);
        }
    }
    -1.0
}

// ---------- chamfer (measure.rs transcriptions + PointGrid) ----------

fn mean(values: &[f32]) -> f32 {
    values.iter().sum::<f32>() / values.len() as f32
}

fn percentile95(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let index = ((sorted.len() as f32 * 0.95).ceil() as usize).min(sorted.len()) - 1;
    sorted[index]
}

fn write_chamfer_input(path: &std::path::Path, a: &[[f32; 3]], b: &[[f32; 3]]) {
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(&(a.len() as u64).to_le_bytes());
    buf.extend_from_slice(&(b.len() as u64).to_le_bytes());
    for p in a.iter().chain(b.iter()) {
        for k in 0..3 {
            buf.extend_from_slice(&p[k].to_le_bytes());
        }
    }
    std::fs::write(path, buf).expect("write chamfer input");
}

fn fibonacci_sphere(n: usize, r: f32, centre: [f32; 3]) -> Vec<[f32; 3]> {
    let golden = std::f32::consts::PI * (3.0 - (5.0f32).sqrt());
    (0..n)
        .map(|i| {
            let y = 1.0 - (i as f32 / (n - 1) as f32) * 2.0;
            let rad = (1.0 - y * y).max(0.0).sqrt();
            let theta = golden * i as f32;
            [
                centre[0] + r * rad * theta.cos(),
                centre[1] + r * y,
                centre[2] + r * rad * theta.sin(),
            ]
        })
        .collect()
}

// ---------- main ----------

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let classify_bin = arg_value(&args, "--classify-bin").expect("--classify-bin");
    let chamfer_bin = arg_value(&args, "--chamfer-bin").expect("--chamfer-bin");
    let work = std::path::PathBuf::from(arg_value(&args, "--work").expect("--work"));
    let device_id: usize = arg_value(&args, "--device-id")
        .map(|v| v.parse().expect("device id"))
        .unwrap_or(0);
    let reps: usize = arg_value(&args, "--reps")
        .map(|v| v.parse().expect("reps"))
        .unwrap_or(5);
    let scale_points: usize = arg_value(&args, "--scale-points")
        .map(|v| v.parse().expect("scale points"))
        .unwrap_or(20000);
    std::fs::create_dir_all(&work).expect("create work dir");

    let mut failures: Vec<String> = Vec::new();
    let note = |failures: &mut Vec<String>, ok: bool, label: String| {
        println!("{} {label}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            failures.push(label);
        }
    };

    // ===== classification fixtures =====
    for fx in fixtures(scale_points) {
        let body = &fx.body;
        let shells = shell_set(body);
        let t0 = Instant::now();
        let cpu: Vec<(f64, Option<usize>, Option<usize>, f64)> = fx
            .points
            .iter()
            .map(|p| {
                per_shell_brute(body, &shells, [p[0] as f64, p[1] as f64, p[2] as f64])
            })
            .collect();
        let cpu_ms = t0.elapsed().as_secs_f64() * 1.0e3;
        let cpu_inside: Vec<bool> = cpu.iter().map(|c| c.0 < 0.0).collect();

        // Binding: the crate's own census over the same points.
        let t_census = Instant::now();
        let census = densified_census(&fx.points, &[], body);
        let census_ms = t_census.elapsed().as_secs_f64() * 1.0e3;
        println!("CENSUS-MS {} crate_densified_census_ms={:.1}", fx.name, census_ms);
        let cpu_inside_count = cpu_inside.iter().filter(|b| **b).count();
        let cpu_worst = cpu.iter().map(|c| c.0).fold(f64::MAX, f64::min);
        let bind_count = census.vertex_negative == cpu_inside_count;
        // Worst-value agreement to 1e-9 m: at a sphere centre
        // many triangles are near-equidistant, and the crate's
        // grid walk and this brute force may settle on
        // different near-tie closest triangles whose distances
        // differ below 1e-9. Counts and shell names — the
        // classification facts — must match exactly.
        let bind_worst = (census.vertex_worst_m - cpu_worst).abs() <= 1e-9;
        let bind_shell = if cpu_worst < 0.0 {
            let wi = cpu
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.0.partial_cmp(&b.0).unwrap())
                .map(|(i, _)| i)
                .unwrap();
            let expect = cpu[wi].1.map(|s| body.part_names[s].clone());
            census.vertex_worst_shell == expect
        } else {
            census.vertex_worst_shell.is_none()
        };
        println!(
            "BINDING {} crate-census vertex_negative={} cpu={} worst crate={:.12} cpu={:.12} worst_delta={:.3e} shell_match={}",
            fx.name,
            census.vertex_negative,
            cpu_inside_count,
            census.vertex_worst_m,
            cpu_worst,
            (census.vertex_worst_m - cpu_worst).abs(),
            bind_shell
        );
        note(
            &mut failures,
            bind_count && bind_worst && bind_shell,
            format!("binding-{}", fx.name),
        );

        // Planted ground truth vs CPU transcription.
        if let Some(planted) = &fx.planted {
            let agree = planted.iter().zip(&cpu_inside).filter(|(a, b)| a == b).count();
            println!(
                "PLANTED {} cpu-vs-planted agree {}/{}",
                fx.name,
                agree,
                planted.len()
            );
            note(
                &mut failures,
                agree == planted.len(),
                format!("planted-{}", fx.name),
            );
        }

        // Kernel.
        let (gpu, stdout) = run_classify(
            &classify_bin,
            &work,
            fx.name,
            body,
            &fx.points,
            reps,
            device_id,
        );
        if fx.name.starts_with("F1") {
            for line in stdout.lines() {
                if line.starts_with("device:") {
                    println!("DEVICE {line}");
                }
            }
        }
        let (mut tp, mut fp, mut tn, mut fn_) = (0usize, 0usize, 0usize, 0usize);
        let mut flips = 0usize;
        let mut unexplained = 0usize;
        let mut threshold_points = 0usize;
        let mut threshold_flips = 0usize;
        let mut shell_mismatch = 0usize;
        let mut max_clear_delta = 0.0f64;
        let mut max_wind_delta = 0.0f64;
        for (i, (c, g)) in cpu.iter().zip(gpu.iter()).enumerate() {
            let _ = i;
            let ci = c.0 < 0.0;
            let gi = g.clearance < 0.0;
            match (ci, gi) {
                (true, true) => tp += 1,
                (false, true) => fp += 1,
                (false, false) => tn += 1,
                (true, false) => fn_ += 1,
            }
            if c.3 >= 0.0 && (c.3 - 0.5).abs() <= 0.01 {
                threshold_points += 1;
            }
            if ci != gi {
                flips += 1;
                if c.3 >= 0.0 && (c.3 - 0.5).abs() <= 0.01 {
                    threshold_flips += 1;
                }
                // Explained only when the measured winding
                // delta covers the CPU distance to threshold.
                let explained = c.3 >= 0.0
                    && g.winding >= 0.0
                    && (c.3 - 0.5).abs() <= (g.winding - c.3).abs();
                if !explained {
                    unexplained += 1;
                    if unexplained <= 5 {
                        println!(
                            "UNEXPLAINED-FLIP {} point {} cpu_clear={:.9} cpu_w={:.9} gpu_clear={:.9} gpu_w={:.9}",
                            fx.name, i, c.0, c.3, g.clearance, g.winding
                        );
                    }
                }
            } else {
                max_clear_delta = max_clear_delta.max((g.clearance - c.0).abs());
                if ci {
                    let cpu_shell = c.1.map(|s| s as i64).unwrap_or(-1);
                    if g.shell != cpu_shell {
                        shell_mismatch += 1;
                    }
                }
                let cpu_worst = c.2.map(|s| s as i64).unwrap_or(-1);
                if g.worst_shell != cpu_worst {
                    shell_mismatch += 1;
                }
            }
            if c.3 >= 0.0 && g.winding >= 0.0 {
                max_wind_delta = max_wind_delta.max((g.winding - c.3).abs());
            }
        }
        println!(
            "CONFUSION {} tp={} fp={} tn={} fn={} flips={} threshold_points={} threshold_flips={} unexplained={} shell_mismatch={} max_clear_delta={:.3e} max_wind_delta={:.3e} cpu_ms={:.1} kernel_median_ms={:.3}",
            fx.name,
            tp,
            fp,
            tn,
            fn_,
            flips,
            threshold_points,
            threshold_flips,
            unexplained,
            shell_mismatch,
            max_clear_delta,
            max_wind_delta,
            cpu_ms,
            kernel_median_ms(&stdout)
        );
        note(
            &mut failures,
            unexplained == 0 && shell_mismatch == 0,
            format!("kernel-agreement-{}", fx.name),
        );
        note(
            &mut failures,
            max_clear_delta <= 1e-9,
            format!("kernel-clearance-delta-{}", fx.name),
        );
    }

    // ===== divergence control: one flipped triangle =====
    {
        let orig = two_shell_body();
        let mut flipped = two_shell_body();
        // Triangle 0 of the Torso (indices 0,1,2): swap two
        // indices to flip its winding.
        flipped.indices.swap(1, 2);
        let mut pts: Vec<[f32; 3]> = Vec::new();
        for &gx in &[-0.10f32, -0.05, 0.0, 0.05, 0.10] {
            for &gz in &[-0.10f32, -0.05, 0.0, 0.05, 0.10] {
                for &gy in &[0.95f32, 1.05, 1.14] {
                    pts.push([gx, gy, gz]);
                }
            }
        }
        let sh_o = shell_set(&orig);
        let sh_f = shell_set(&flipped);
        let cpu_o: Vec<bool> = pts
            .iter()
            .map(|p| {
                per_shell_brute(&orig, &sh_o, [p[0] as f64, p[1] as f64, p[2] as f64]).0 < 0.0
            })
            .collect();
        let cpu_f: Vec<bool> = pts
            .iter()
            .map(|p| {
                per_shell_brute(&flipped, &sh_f, [p[0] as f64, p[1] as f64, p[2] as f64]).0
                    < 0.0
            })
            .collect();
        let cpu_diff = cpu_o.iter().zip(&cpu_f).filter(|(a, b)| a != b).count();
        println!("DIVERGENCE cpu flipped-vs-original classification diffs={cpu_diff}");
        let (gpu_f, _) = run_classify(
            &classify_bin,
            &work,
            "divergence-flipped",
            &flipped,
            &pts,
            reps,
            device_id,
        );
        let gpu_vs_cpuflip = gpu_f
            .iter()
            .zip(&cpu_f)
            .filter(|(g, c)| (g.clearance < 0.0) != **c)
            .count();
        let gpu_vs_orig = gpu_f
            .iter()
            .zip(&cpu_o)
            .filter(|(g, c)| (g.clearance < 0.0) != **c)
            .count();
        println!(
            "DIVERGENCE kernel-flipped vs cpu-flipped mismatches={} ; kernel-flipped vs original ground truth mismatches={}",
            gpu_vs_cpuflip, gpu_vs_orig
        );
        note(
            &mut failures,
            cpu_diff >= 1 && gpu_vs_cpuflip == 0 && gpu_vs_orig >= 1,
            "divergence-control-tripped".to_string(),
        );
    }

    // ===== chamfer fixtures =====
    let chamfer_cases: Vec<(&str, Vec<[f32; 3]>, Vec<[f32; 3]>, Option<f32>)> = {
        // C1: regular grid vs its translate — analytic truth.
        let mut a: Vec<[f32; 3]> = Vec::new();
        for i in 0..8 {
            for j in 0..8 {
                for k in 0..8 {
                    a.push([
                        0.02 + 0.125 * i as f32,
                        0.03 + 0.125 * j as f32,
                        0.04 + 0.125 * k as f32,
                    ]);
                }
            }
        }
        let t = [0.03f32, -0.02, 0.01];
        let b: Vec<[f32; 3]> = a
            .iter()
            .map(|p| [p[0] + t[0], p[1] + t[1], p[2] + t[2]])
            .collect();
        let truth = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        // C2: fibonacci sphere vs scaled+shifted copy.
        let a2 = fibonacci_sphere(2048, 0.5, [0.0, 0.0, 0.0]);
        let b2: Vec<[f32; 3]> = a2
            .iter()
            .map(|p| [p[0] * 1.05 + 0.01, p[1] * 1.05, p[2] * 1.05])
            .collect();
        // C3: asymmetric counts at the M2 sample scale.
        let a3 = fibonacci_sphere(8192, 0.5, [0.0, 0.0, 0.0]);
        let b3 = fibonacci_sphere(4097, 0.45, [0.2, 0.1, 0.0]);
        vec![
            ("C1-grid-translate", a, b, Some(truth)),
            ("C2-sphere-scaled", a2, b2, None),
            ("C3-asymmetric-scale", a3, b3, None),
        ]
    };
    for (name, a, b, truth) in &chamfer_cases {
        let t0 = Instant::now();
        let grid_b = PointGrid::new(b);
        let grid_a = PointGrid::new(a);
        let fwd_cpu: Vec<f32> = a.iter().map(|p| grid_b.nearest(*p).1).collect();
        let rev_cpu: Vec<f32> = b.iter().map(|p| grid_a.nearest(*p).1).collect();
        let cpu_ms = t0.elapsed().as_secs_f64() * 1.0e3;
        let cpu_mean = (mean(&fwd_cpu) + mean(&rev_cpu)) / 2.0;
        let cpu_p95 = percentile95(&fwd_cpu).max(percentile95(&rev_cpu));

        let in_path = work.join(format!("{name}-chamfer-in.bin"));
        let out_path = work.join(format!("{name}-chamfer-out.bin"));
        write_chamfer_input(&in_path, a, b);
        let output = Command::new(&chamfer_bin)
            .arg(&in_path)
            .arg(&out_path)
            .arg(reps.to_string())
            .arg(device_id.to_string())
            .output()
            .expect("run census_chamfer");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        if !output.status.success() {
            panic!("census_chamfer failed for {name}: {stdout}");
        }
        let bytes = std::fs::read(&out_path).expect("read chamfer output");
        assert_eq!(bytes.len(), (a.len() + b.len()) * 4);
        let gpu: Vec<f32> = (0..a.len() + b.len())
            .map(|i| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()))
            .collect();
        let (gf, gr) = gpu.split_at(a.len());
        let mut max_delta = 0.0f32;
        for (g, c) in gf.iter().zip(&fwd_cpu).chain(gr.iter().zip(&rev_cpu)) {
            max_delta = max_delta.max((g - c).abs());
        }
        let gpu_mean = (mean(gf) + mean(gr)) / 2.0;
        let gpu_p95 = percentile95(gf).max(percentile95(gr));
        println!(
            "CHAMFER {} max_point_delta={:.3e} cpu_mean={:.7} gpu_mean={:.7} cpu_p95={:.7} gpu_p95={:.7} cpu_ms={:.1} kernel_median_ms={:.3}",
            name,
            max_delta,
            cpu_mean,
            gpu_mean,
            cpu_p95,
            gpu_p95,
            cpu_ms,
            kernel_median_ms(&stdout)
        );
        // The CPU instrument's own test tolerance is 1e-5
        // (spatial.rs nearest_finds_the_planted_point).
        note(
            &mut failures,
            max_delta <= 1e-5 && (gpu_mean - cpu_mean).abs() <= 1e-5 && (gpu_p95 - cpu_p95).abs() <= 1e-5,
            format!("chamfer-agreement-{name}"),
        );
        if let Some(truth) = truth {
            println!(
                "CHAMFER-TRUTH {} analytic={:.7} cpu_mean_delta={:.3e} gpu_mean_delta={:.3e}",
                name,
                truth,
                (cpu_mean - truth).abs(),
                (gpu_mean - truth).abs()
            );
            note(
                &mut failures,
                (gpu_mean - truth).abs() <= 1e-5 && (gpu_p95 - truth).abs() <= 1e-5,
                format!("chamfer-truth-{name}"),
            );
        }
    }

    if failures.is_empty() {
        println!("K3 GATE: PASS");
    } else {
        println!("K3 GATE: FAIL ({} failed gates)", failures.len());
        for f in &failures {
            println!("FAILED-GATE {f}");
        }
        std::process::exit(1);
    }
    let _ = std::io::stdout().flush();
}
