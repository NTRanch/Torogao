//! The S1 gate programmes, transcribed from the corpus `pred.py`
//! sources (primo `~/.local/share/pax/gf1-rescope-20261228/corpus-fresh/`,
//! manifest-verified 50/50 by the census) onto the word layer. The
//! transcription keeps each programme's float64 arithmetic in its
//! source order; the word layer casts to float32 at the node boundary,
//! as Blender's node inputs do.
//!
//! These are the four examples the census (§4.5) marks reachable at
//! stage S1 (beehive, bookcase, truss-bridge, drone) plus candlestick,
//! the S2b sweep example.

use crate::gnir::{Graph, NodeId};
use crate::words::{self, At, V3};

const Z: V3 = [0.0, 0.0, 0.0];
const O: V3 = [1.0, 1.0, 1.0];

fn bx(g: &mut Graph, size: V3, at: V3) -> NodeId {
    words::box_word(g, size, At::One(at), Z, O).expect("box")
}

/// beehive: 18 boxes (144 verts / 108 polys in the banked dump).
pub fn beehive(g: &mut Graph) -> NodeId {
    let (length, w) = (1.105f64, 0.6715f64);
    let s = length;
    let h = s * 0.85;
    let count = 3.0f64;
    let mut parts = Vec::new();
    parts.push(bx(g, [w * 1.18, w * 1.2, w * 0.1], [0.0, 0.0, w * 0.08]));
    for i in 0..3 {
        let z = w * 0.13 + (h - w * 0.13) * (i as f64 + 0.5) / count;
        parts.push(bx(g, [w, w, (h - w * 0.13) / count * 0.96], [0.0, 0.0, z]));
        parts.push(bx(g, [w * 0.45, w * 0.08, w * 0.04], [0.0, -w * 0.53, z]));
    }
    parts.push(bx(g, [w * 0.65, w * 0.2, w * 0.04], [0.0, -w * 0.55, w * 0.12]));
    for i in 0..(3 + 3) {
        parts.push(bx(
            g,
            [w * 1.15, w * 0.85 / (count + 3.0), w * 0.09],
            [0.0, -w * 0.43 + w * 0.86 * i as f64 / (count + 2.0), h + w * 0.055],
        ));
    }
    for x in [-w * 0.38, w * 0.38] {
        for y in [-w * 0.38, w * 0.38] {
            parts.push(bx(g, [w * 0.09, w * 0.09, w * 0.2], [x, y, -w * 0.02]));
        }
    }
    words::assembly(g, parts).expect("assembly")
}

/// Python `round(x, 3)`: round-half-even at the third decimal.
fn round3(x: f64) -> f64 {
    (x * 1000.0).round_ties_even() / 1000.0
}

/// bookcase: two side boxes from an at-list, a top box, and a linear
/// array of three shelves (48 verts / 36 polys in the banked dump).
pub fn bookcase(g: &mut Graph) -> NodeId {
    let (d, h) = (0.2754f64, 0.9672f64);
    let (shelf_t, side_t, w, overlap) = (0.0204f64, 0.0204f64, 0.9996f64, 0.0054f64);
    let n_shelves = 3u32;
    let sides = words::box_word(
        g,
        [round3(side_t), round3(d), round3(h)],
        At::Many(vec![
            [round3(-(w / 2.0 - side_t / 2.0)), 0.0, round3(h / 2.0)],
            [round3(w / 2.0 - side_t / 2.0), 0.0, round3(h / 2.0)],
        ]),
        Z,
        O,
    )
    .expect("sides");
    let top = bx(
        g,
        [round3(w), round3(d), round3(shelf_t)],
        [0.0, 0.0, round3(h - shelf_t / 2.0)],
    );
    let span = w - 2.0 * side_t + 2.0 * overlap;
    let shelf = bx(g, [round3(span), round3(d), round3(shelf_t)], Z);
    let step = (h - 0.068) / n_shelves as f64;
    let placed_shelf = words::place(
        g,
        shelf,
        [0.0, 0.0, round3(shelf_t / 2.0 + 0.0136)],
        Z,
        O,
    );
    let shelves = words::array(g, placed_shelf, n_shelves, [0.0, 0.0, round3(step)]);
    words::assembly(g, vec![sides, top, shelves]).expect("assembly")
}

/// truss-bridge: a deck box and, per side, posts, two long tubes, five
/// vertical tubes and four diagonal tubes (568 verts / 338 polys).
pub fn truss_bridge(g: &mut Graph) -> NodeId {
    let (w, length, h) = (0.5445f64, 0.99f64, 0.363f64);
    let (t, z, radius) = (w * 0.045, w * 0.18, w * 0.018);
    let panels = 4.0f64;
    let mut parts = vec![bx(g, [w, length, t], [0.0, 0.0, z])];
    for sx in [-1.0f64, 1.0] {
        let x = sx * w / 2.0;
        for sy in [-1.0f64, 1.0] {
            parts.push(bx(
                g,
                [t * 2.0, t * 3.0, z],
                [x, sy * (length / 2.0 - t * 2.0), z / 2.0],
            ));
        }
        parts.push(words::cylinder_along(
            g,
            radius,
            [x, -length / 2.0, z],
            [x, length / 2.0, z],
            Some(12),
        ));
        parts.push(words::cylinder_along(
            g,
            radius,
            [x, -length / 2.0, z + h],
            [x, length / 2.0, z + h],
            Some(12),
        ));
        for i in 0..=(panels as u32) {
            let y = -length / 2.0 + i as f64 * length / panels;
            parts.push(words::cylinder_along(
                g,
                radius,
                [x, y, z],
                [x, y, z + h],
                Some(12),
            ));
        }
        for i in 0..(panels as u32) {
            let y0 = -length / 2.0 + i as f64 * length / panels;
            let y1 = -length / 2.0 + (i + 1) as f64 * length / panels;
            parts.push(words::cylinder_along(
                g,
                radius * 0.8,
                [x, y0, z + h * (i % 2) as f64],
                [x, y1, z + h * (1 - i % 2) as f64],
                Some(12),
            ));
        }
    }
    words::assembly(g, parts).expect("assembly")
}

/// drone: a body box, tube arms/legs/crossbars, Mesh Cylinder hubs and
/// caps (48 segments), and eight scaled UV Sphere blades (48x24), four
/// of them placed by an exact half turn (9864 verts / 9762 polys).
pub fn drone(g: &mut Graph) -> NodeId {
    let (span, h) = (0.999f64, 0.54f64);
    let radius = span * 0.14;
    let blades = 2u32;
    let mut parts = vec![bx(g, [span * 0.27, span * 0.21, span * 0.09], [0.0, 0.0, h])];
    for sy in [-1.0f64, 1.0] {
        parts.push(words::cylinder_along(
            g,
            span * 0.02,
            [-span * 0.24, sy * span * 0.19, span * 0.02],
            [span * 0.24, sy * span * 0.19, span * 0.02],
            Some(12),
        ));
        for sx in [-1.0f64, 1.0] {
            parts.push(words::cylinder_along(
                g,
                span * 0.015,
                [sx * span * 0.1, sy * span * 0.08, h - span * 0.04],
                [sx * span * 0.18, sy * span * 0.19, span * 0.03],
                Some(12),
            ));
        }
    }
    for sx in [-1.0f64, 1.0] {
        for sy in [-1.0f64, 1.0] {
            let (x, y) = (sx * span * 0.36, sy * span * 0.36);
            parts.push(words::cylinder_along(
                g,
                span * 0.026,
                [sx * span * 0.08, sy * span * 0.06, h],
                [x, y, h + span * 0.015],
                Some(12),
            ));
            parts.push(
                words::cylinder(
                    g,
                    span * 0.05,
                    span * 0.1,
                    At::One([x, y, h + span * 0.05]),
                    Z,
                    O,
                    Some(48),
                )
                .expect("hub"),
            );
            let levels = [h + span * 0.11];
            for (j, &z) in levels.iter().enumerate() {
                parts.push(
                    words::cylinder(
                        g,
                        span * 0.035,
                        span * 0.04,
                        At::One([x, y, z]),
                        Z,
                        O,
                        Some(48),
                    )
                    .expect("cap"),
                );
                for i in 0..blades {
                    let blade = words::sphere(
                        g,
                        1.0,
                        At::One([radius * 0.4, 0.0, 0.0]),
                        Z,
                        [radius * 0.55, radius * 0.12, span * 0.009],
                        Some(48),
                        Some(24),
                    )
                    .expect("blade");
                    let rot = (i as f64 + j as f64 * 0.5) * 2.0 * std::f64::consts::PI
                        / blades as f64;
                    parts.push(words::place(g, blade, [x, y, z], [0.0, 0.0, rot], O));
                }
            }
        }
    }
    words::assembly(g, parts).expect("assembly")
}

/// candlestick's `_candle_at(x, y, z, candle_r, candle_h)`: a pan
/// cylinder (24 segments) and the candle on it (20 segments).
fn candle_at(g: &mut Graph, x: f64, y: f64, z: f64, candle_r: f64, candle_h: f64) -> Vec<NodeId> {
    let overlap = 0.0312f64;
    let pan = words::cylinder(
        g,
        round3(candle_r + 0.0546),
        0.0312,
        At::One([round3(x), round3(y), round3(z + 0.0156)]),
        Z,
        O,
        Some(24),
    )
    .expect("pan");
    let candle = words::cylinder(
        g,
        round3(candle_r),
        round3(candle_h),
        At::One([
            round3(x),
            round3(y),
            round3(z + 0.0312 + candle_h / 2.0 - overlap),
        ]),
        Z,
        O,
        Some(20),
    )
    .expect("candle");
    vec![pan, candle]
}

/// candlestick: a cone base (32), a stem cylinder (20), three
/// pan+candle pairs (24/20), and two swept arms — quadratic Bezier
/// paths (resolution 12) with a 12-segment circle profile, caps on
/// (680 verts / 492 polys / 2304 loops in the banked dump).
pub fn candlestick(g: &mut Graph) -> NodeId {
    let (arm_reach, base_r, candle_h, candle_r) = (0.2652f64, 0.2496f64, 0.3588f64, 0.039f64);
    let (stem_h, stem_r, overlap) = (0.6552f64, 0.0351f64, 0.0312f64);
    let diag = 0.5f64.sqrt();
    let base_h = 0.0546f64;
    let base = words::cone(
        g,
        words::ConeDims {
            radius_bottom: round3(base_r),
            radius_top: round3(base_r * 0.55),
            depth: round3(base_h),
        },
        At::One(Z),
        Z,
        O,
        Some(32),
    )
    .expect("base");
    let stem = words::cylinder(
        g,
        round3(stem_r),
        round3(stem_h),
        At::One([0.0, 0.0, round3(base_h + stem_h / 2.0 - overlap)]),
        Z,
        O,
        Some(20),
    )
    .expect("stem");
    let z_top = base_h + stem_h - overlap;
    let (cr, ch) = (candle_r, candle_h);
    let mut parts = vec![base, stem];
    parts.extend(candle_at(g, 0.0, 0.0, z_top, cr, ch));
    let z_arm = z_top - 0.1365;
    let diag_pt = |a: f64, z: f64| -> V3 { [a * diag, a * diag, z] };
    let r3pt = |p: V3| -> V3 { [round3(p[0]), round3(p[1]), round3(p[2])] };
    for s in [1.0f64, -1.0] {
        let path = words::qbezier(
            g,
            r3pt(diag_pt(s * 0.0156, z_arm - 0.1755)),
            r3pt(diag_pt(s * arm_reach * 0.85, z_arm - 0.1365)),
            r3pt(diag_pt(s * arm_reach, z_arm - 0.0234)),
            None,
        );
        let profile = words::circle_curve(g, 0.023, Some(12));
        parts.push(words::sweep(g, path, profile, true));
        parts.extend(candle_at(
            g,
            s * arm_reach * diag,
            s * arm_reach * diag,
            z_arm,
            cr,
            ch * 0.85,
        ));
    }
    words::assembly(g, parts).expect("assembly")
}

/// gear: one solid over the 113-point wavy polygon (226 verts / 115
/// polys / 678 loops in the banked dump).
pub fn gear(g: &mut Graph) -> NodeId {
    let (radius, height, wave, amp) = (0.4484f64, 0.6562f64, 17.0f64, 0.0532f64);
    let sections = 113usize;
    let pts: Vec<words::P2> = (0..sections)
        .map(|i| {
            let theta = 2.0 * std::f64::consts::PI * i as f64 / sections as f64;
            let r = radius + amp * (wave * theta).sin();
            [r * theta.cos(), r * theta.sin()]
        })
        .collect();
    let lines = words::polygon(g, &pts);
    words::solid(g, lines, height, 0.0, Z, Z)
}

fn join_all(g: &mut Graph, parts: Vec<NodeId>) -> NodeId {
    match parts.len() {
        1 => parts[0],
        _ => g.add(crate::gnir::Node::JoinGeometry { inputs: parts }),
    }
}

/// penguin: a lathe body (13-point profile, radius 0.2275), a closed
/// -spline fin solid, a cone beak, sphere eyes and feet (sphere +
/// polygon toe solid), three mirror(keep=False) copies (3,874 verts
/// / 3,446 polys / 14,600 loops in the banked dump).
pub fn penguin(g: &mut Graph) -> NodeId {
    let (w, d, h) = (0.455f64, 0.44f64, 0.99f64);
    let outline: Vec<words::P2> = vec![
        [0.0, h],
        [0.055, 0.975],
        [0.105, 0.92],
        [0.13, 0.84],
        [0.13, 0.73],
        [0.15, 0.64],
        [0.19, 0.51],
        [0.22, 0.38],
        [w / 2.0, 0.25],
        [0.21, 0.13],
        [0.15, 0.05],
        [0.08, 0.0],
        [0.0, 0.0],
    ];
    let body = words::lathe_pieces(g, &outline, 0.2275, 64);
    let body = words::place(g, body, Z, Z, [1.0, d / w, 1.0]);
    let body = words::place(g, body, [0.005, 0.01, 0.01], Z, O);

    let (fw, fd, fh) = (0.025f64, 0.11f64, 0.43f64);
    let fin_pts: Vec<words::P2> = vec![
        [-fd / 2.0, fh * 0.9],
        [-fd * 0.4, fh],
        [fd * 0.15, fh * 0.98],
        [fd * 0.4, fh * 0.85],
        [fd / 2.0, fh * 0.1],
        [fd * 0.3, 0.0],
        [0.0, fh * 0.05],
        [-fd * 0.3, fh * 0.2],
    ];
    let fin_spline = words::spline(g, &fin_pts, true);
    let fin = words::solid(g, vec![fin_spline], fw, -(fw / 2.0), Z, Z);
    let fin = words::place(
        g,
        fin,
        Z,
        [std::f64::consts::FRAC_PI_2, 0.0, std::f64::consts::FRAC_PI_2],
        O,
    );
    let fin = words::place(g, fin, [0.235, 0.03, 0.25], Z, O);
    let fin_m = words::mirror(g, fin, words::Plane::X, false);
    let fin_m = words::place(g, fin_m, [0.01, 0.0, 0.0], Z, O);

    let (bw, bd, bh) = (0.065f64, 0.11f64, 0.07f64);
    let beak = words::cone(
        g,
        words::ConeDims {
            radius_bottom: bw / 2.0,
            radius_top: 0.01,
            depth: bd,
        },
        At::One(Z),
        Z,
        O,
        None,
    )
    .expect("beak");
    let beak = words::place(
        g,
        beak,
        [0.0, bd / 2.0, bh / 2.0],
        [std::f64::consts::FRAC_PI_2, 0.0, 0.0],
        O,
    );
    let beak = words::place(g, beak, [0.005, -0.16, 0.81], Z, O);

    let (ew, ed, eh) = (0.025f64, 0.02f64, 0.025f64);
    let eye = words::sphere(
        g,
        ew / 2.0,
        At::One([0.0, -ed / 2.0, eh - ew / 2.0 + ew / 2.0]),
        Z,
        O,
        None,
        None,
    )
    .expect("eye");
    let eye = words::place(g, eye, [0.075, -0.09, 0.85], Z, O);
    let eye_m = words::mirror(g, eye, words::Plane::X, false);
    let eye_m = words::place(g, eye_m, [0.01, 0.0, 0.0], Z, O);

    let (tw, td, th) = (0.07f64, 0.11f64, 0.08f64);
    let foot_ball = words::sphere(g, tw / 2.0, At::One([0.0, 0.0, tw / 2.0]), Z, O, None, None)
        .expect("foot sphere");
    let foot_ball = words::place(g, foot_ball, Z, Z, [1.0, 1.1, th / tw]);
    let toe_pts: Vec<words::P2> = vec![
        [-tw / 3.0, -td / 2.0],
        [tw / 3.0, -td / 2.0],
        [tw / 2.0, 0.0],
        [0.0, td / 2.0],
        [-tw / 2.0, 0.0],
    ];
    let toe_lines = words::polygon(g, &toe_pts);
    let toe = words::solid(g, toe_lines, th / 5.0, 0.0, Z, Z);
    let toe = words::place(g, toe, [0.0, -td / 5.0, th / 5.0], Z, O);
    let foot = words::assembly(g, vec![foot_ball, toe]).expect("foot");
    let foot = words::place(g, foot, [0.07, -0.08, 0.01], Z, O);
    let foot_m = words::mirror(g, foot, words::Plane::X, false);
    let foot_m = words::place(g, foot_m, [0.01, 0.0, 0.0], Z, O);

    words::assembly(g, vec![body, fin, fin_m, beak, eye, eye_m, foot, foot_m]).expect("assembly")
}

/// whale: a smooth loft of nine placed superellipse sections
/// (exponent 2, 48 corners), three spline-outline solids and one
/// mirror(keep=False) copy (18,126 verts / 33,985 polys / 104,202
/// loops in the banked dump).
pub fn whale(g: &mut Graph) -> NodeId {
    let section = |g: &mut Graph, w: f64, h: f64, z: f64| {
        let lines = words::superellipse(g, w, h, 2.0, 48);
        let joined = join_all(g, lines);
        words::place(g, joined, [0.0, -0.066, z], Z, O)
    };
    let sections = vec![
        section(g, 0.0099, 0.0132, -0.4851),
        section(g, 0.0495, 0.0495, -0.4455),
        section(g, 0.0825, 0.0957, -0.3894),
        section(g, 0.1089, 0.1221, -0.297),
        section(g, 0.1155, 0.1353, -0.165),
        section(g, 0.1023, 0.1254, -0.033),
        section(g, 0.0693, 0.0924, 0.132),
        section(g, 0.0396, 0.0561, 0.3135),
        section(g, 0.0231, 0.033, 0.4158),
    ];
    let body = words::loft(g, sections, true);
    let body = words::place(
        g,
        body,
        Z,
        [-std::f64::consts::FRAC_PI_2, 0.0, 0.0],
        O,
    );
    let body = words::place(g, body, [0.0, 0.0, -0.066], Z, O);

    let (dw, dd, dh) = (0.0066f64, 0.1122f64, 0.0594f64);
    let dorsal = {
        let s1 = words::spline(
            g,
            &[
                [-dd / 2.0, 0.0],
                [-dd / 3.0, dh / 2.0],
                [dd / 3.0, dh],
                [dd / 2.0, dh * 0.9],
            ],
            false,
        );
        let s2 = words::spline(
            g,
            &[[dd / 2.0, dh * 0.9], [dd / 3.0, dh / 3.0], [dd / 4.0, 0.0]],
            false,
        );
        let l = words::line2(g, [dd / 4.0, 0.0], [-dd / 2.0, 0.0]);
        words::solid(
            g,
            vec![s1, s2, l],
            dw,
            -(dw / 2.0),
            Z,
            [std::f64::consts::FRAC_PI_2, 0.0, std::f64::consts::FRAC_PI_2],
        )
    };
    let dorsal = words::place(g, dorsal, [0.0, 0.0165, 0.0462], Z, O);

    let (sw, sd, sh) = (0.0858f64, 0.0726f64, 0.0099f64);
    let side = {
        let s1 = words::spline(
            g,
            &[
                [-sw / 2.0, -sd / 2.0],
                [0.0, -sd / 3.0],
                [sw / 2.0, sd / 5.0],
            ],
            false,
        );
        let s2 = words::spline(
            g,
            &[
                [sw / 2.0, sd / 5.0],
                [sw / 2.0, sd / 3.0],
                [-sw / 2.0, sd / 2.0],
            ],
            false,
        );
        let l = words::line2(g, [-sw / 2.0, sd / 2.0], [-sw / 2.0, -sd / 2.0]);
        words::solid(g, vec![s1, s2, l], sh, 0.0, Z, Z)
    };
    let side = words::place(g, side, [0.0627, -0.2508, -0.0594], Z, O);
    let side_m = words::mirror(g, side, words::Plane::X, false);
    let side_m = words::place(g, side_m, [0.0033, 0.0, 0.0], Z, O);

    let (tw, td, th) = (0.1782f64, 0.1122f64, 0.0066f64);
    let tail = {
        let s1 = words::spline(
            g,
            &[
                [-tw / 2.0, td / 2.0],
                [-tw / 3.0, td / 5.0],
                [-tw / 5.0, -td / 3.0],
                [0.0, -td / 2.0],
                [tw / 5.0, -td / 3.0],
                [tw / 3.0, td / 5.0],
                [tw / 2.0, td / 2.0],
            ],
            false,
        );
        let s2 = words::spline(
            g,
            &[[tw / 2.0, td / 2.0], [0.0, td / 4.0], [-tw / 2.0, td / 2.0]],
            false,
        );
        words::solid(g, vec![s1, s2], th, 0.0, Z, Z)
    };
    let tail = words::place(g, tail, [0.0, 0.4422, -0.0033], Z, O);

    words::assembly(g, vec![body, dorsal, side, side_m, tail]).expect("assembly")
}

/// Build the named programme's graph and root node (S1's four plus
/// candlestick at S2b, and the solid-chain three at S2c).
pub fn programme(name: &str) -> Option<(Graph, NodeId)> {
    let mut g = Graph::new();
    let root = match name {
        "beehive" => beehive(&mut g),
        "bookcase" => bookcase(&mut g),
        "truss-bridge" => truss_bridge(&mut g),
        "drone" => drone(&mut g),
        "candlestick" => candlestick(&mut g),
        "gear" => gear(&mut g),
        "penguin" => penguin(&mut g),
        "whale" => whale(&mut g),
        _ => return None,
    };
    Some((g, root))
}

/// The result object's name for every corpus programme (the executor's
/// single result object is `mesh_single_vertex`).
pub const OBJECT_NAME: &str = "mesh_single_vertex";

/// The mesh data-block name rule, as derived for S1: the data block
/// takes the object's name, uniquified by Blender (`.001`, `.002`, …)
/// only when an earlier same-named data block was created in the same
/// evaluation session. The executor creates exactly one result object
/// per programme and the S1 programmes create no intermediate realised
/// objects, so the S1 names carry no suffix — confirmed by the banked
/// ground-truth GLBs (all four name the mesh `mesh_single_vertex`).
/// Programmes whose evaluation creates intermediate objects first
/// (mushroom's banked data name is `mesh_single_vertex.010`) belong to
/// later stages, where the count must be modelled per construction
/// history.
pub fn mesh_name(_name: &str) -> String {
    OBJECT_NAME.to_string()
}
