//! Parity harness (measurement tool, not a shipped surface).
//!
//! Runs the crate's conversion over a measured source mesh and
//! compares it against Blender's own evaluated output of the
//! shipped scene: instance positions (the occupancy fingerprint)
//! and per-brick colour UVs from both colour branches.
//!
//! Usage:
//!   cargo run --release --example parity -- \
//!       CASTLE.obj INSTANCE_POSITIONS.json REALIZED_PAIRS.jsonl SHIPPED_PAIRS.jsonl
//!
//! The fixture files are measurements taken from the shipped
//! `.blend` with Blender headless (see LEGO.md); the demo mesh is
//! the seller's asset and is used here for measurement only — it is
//! not part of the crate.

use std::collections::BTreeMap;

use lego::{Params, convert, parse_obj};

fn key(p: [f64; 3]) -> (i64, i64, i64) {
    (
        (p[0] * 1e5).round() as i64,
        (p[1] * 1e5).round() as i64,
        (p[2] * 1e5).round() as i64,
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mesh_path, positions_path, realized_path, shipped_path) =
        (&args[0], &args[1], &args[2], &args[3]);

    let text = std::fs::read_to_string(mesh_path).expect("read mesh");
    let mesh = parse_obj(&text).expect("parse mesh");
    let report = mesh.validate().expect("mesh validates");
    let audit = mesh.audit_closed();
    println!(
        "mesh: {} verts, {} tris, {} degenerate, welded {} verts, {} open edges",
        mesh.positions.len(),
        mesh.triangles.len(),
        report.degenerate_triangles,
        audit.welded_vertices,
        audit.open_edges
    );

    let params = Params {
        require_closed: false,
        ..Default::default()
    };
    let conv = convert(&mesh, &params).expect("conversion succeeds");
    println!(
        "crate: {} placements, {} candidates tested",
        conv.placements.len(),
        conv.report.candidates_tested
    );

    // Blender instance positions (occupancy fingerprint).
    let positions_text = std::fs::read_to_string(positions_path).expect("read positions");
    let blender_positions: Vec<[f64; 3]> = serde_json_lite(&positions_text);
    println!("blender: {} instances", blender_positions.len());

    let crate_set: std::collections::HashSet<(i64, i64, i64)> =
        conv.placements.iter().map(|p| key(p.position)).collect();
    let blender_set: std::collections::HashSet<(i64, i64, i64)> =
        blender_positions.iter().map(|p| key(*p)).collect();
    let both = crate_set.intersection(&blender_set).count();
    println!(
        "positions: crate {} / blender {} / intersection {} / crate-only {} / blender-only {}",
        crate_set.len(),
        blender_set.len(),
        both,
        crate_set.len() - both,
        blender_set.len() - both
    );

    // Per-layer counts (z cell index).
    let mut crate_layers: BTreeMap<i32, usize> = BTreeMap::new();
    for p in &conv.placements {
        *crate_layers.entry(p.cell[2]).or_insert(0) += 1;
    }
    let mut blender_layers: BTreeMap<i32, usize> = BTreeMap::new();
    for p in &blender_positions {
        *blender_layers
            .entry((p[2] / 0.242).round() as i32)
            .or_insert(0) += 1;
    }
    let keys: std::collections::BTreeSet<i32> = crate_layers
        .keys()
        .chain(blender_layers.keys())
        .copied()
        .collect();
    let mut layer_mismatches = 0;
    for k in keys {
        let c = crate_layers.get(&k).copied().unwrap_or(0);
        let b = blender_layers.get(&k).copied().unwrap_or(0);
        if c != b {
            layer_mismatches += 1;
            println!(
                "  layer {k}: crate {c} vs blender {b} (delta {})",
                c as i64 - b as i64
            );
        }
    }
    println!("layers with mismatched counts: {layer_mismatches}");

    // Occupancy diagnosis: for each difference set, the distance
    // from the cell centre to the nearest mesh surface.
    let crate_only: Vec<[f64; 3]> = conv
        .placements
        .iter()
        .map(|p| p.position)
        .filter(|p| !blender_set.contains(&key(*p)))
        .collect();
    let blender_only: Vec<[f64; 3]> = blender_positions
        .iter()
        .copied()
        .filter(|p| !crate_set.contains(&key(*p)))
        .collect();
    for (label, cells) in [("crate-only", &crate_only), ("blender-only", &blender_only)] {
        if cells.is_empty() {
            println!("diagnosis [{label}]: none");
            continue;
        }
        let mut dists: Vec<f64> = cells.iter().map(|p| surface_distance(&mesh, *p)).collect();
        dists.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |f: f64| dists[((dists.len() - 1) as f64 * f) as usize];
        println!(
            "diagnosis [{label}]: n={} surface-distance min {:.4} p25 {:.4} median {:.4} p75 {:.4} max {:.4}",
            cells.len(),
            q(0.0),
            q(0.25),
            q(0.5),
            q(0.75),
            q(1.0)
        );
    }

    // Colour parity per branch.
    for (label, path) in [("realized", realized_path), ("shipped", shipped_path)] {
        let pairs_text = std::fs::read_to_string(path).expect("read pairs");
        let mut blender_uv: std::collections::HashMap<(i64, i64, i64), [f64; 2]> =
            std::collections::HashMap::new();
        for line in pairs_text.lines() {
            let (centre, uv) = parse_pair(line);
            blender_uv.insert(key(centre), uv);
        }
        let mut exact = 0usize;
        let mut within = 0usize;
        let mut max_diff = 0.0f64;
        let mut compared = 0usize;
        for p in &conv.placements {
            let Some(buv) = blender_uv.get(&key(p.position)) else {
                continue;
            };
            compared += 1;
            let d = (p.uv[0] - buv[0]).abs().max((p.uv[1] - buv[1]).abs());
            max_diff = max_diff.max(d);
            if d == 0.0 {
                exact += 1;
            }
            if d <= 1e-5 {
                within += 1;
            }
        }
        println!(
            "colour [{label}]: compared {compared}, exact {exact}, within 1e-5 {within}, max diff {max_diff:.6}"
        );
    }
}

/// Distance from `p` to the nearest point on the mesh surface
/// (brute force over triangles — a measurement tool, not a surface).
fn surface_distance(mesh: &lego::Mesh, p: [f64; 3]) -> f64 {
    let mut best = f64::INFINITY;
    for t in &mesh.triangles {
        let a = mesh.positions[t[0] as usize];
        let b = mesh.positions[t[1] as usize];
        let c = mesh.positions[t[2] as usize];
        best = best.min(point_triangle_distance(p, a, b, c));
    }
    best
}

/// Distance from `p` to the closest point on triangle `(a, b, c)`
/// (Ericson's closest-point-on-triangle, *Real-Time Collision
/// Detection* §5.1.5).
fn point_triangle_distance(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let sub = |u: [f64; 3], v: [f64; 3]| [u[0] - v[0], u[1] - v[1], u[2] - v[2]];
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return dot(ap, ap).sqrt();
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return dot(bp, bp).sqrt();
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]];
        return dot(sub(p, q), sub(p, q)).sqrt();
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return dot(cp, cp).sqrt();
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]];
        return dot(sub(p, q), sub(p, q)).sqrt();
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        let q = [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]];
        return dot(sub(p, q), sub(p, q)).sqrt();
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    dot(sub(p, q), sub(p, q)).sqrt()
}

/// Minimal JSON array-of-[x,y,z] reader (the positions file's exact
/// shape), avoiding a JSON dependency for a measurement tool.
fn serde_json_lite(text: &str) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    let mut nums = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() || matches!(ch, '-' | '.' | 'e' | 'E' | '+') {
            cur.push(ch);
        } else {
            if !cur.is_empty() {
                nums.push(cur.parse::<f64>().expect("number"));
                cur.clear();
            }
            if ch == ']' && nums.len() == 3 {
                out.push([nums[0], nums[1], nums[2]]);
                nums.clear();
            }
        }
    }
    out
}

/// Parse one `{"centre": [x, y, z], "uv": [u, v]}` line by scanning
/// for number-shaped runs (a run must contain a digit, so the `e`
/// in "centre" is not mistaken for a number).
fn parse_pair(line: &str) -> ([f64; 3], [f64; 2]) {
    let mut nums: Vec<f64> = Vec::new();
    let mut cur = String::new();
    for ch in line.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_digit() || matches!(ch, '-' | '.' | 'e' | 'E' | '+') {
            cur.push(ch);
        } else {
            if cur.chars().any(|c| c.is_ascii_digit())
                && let Ok(v) = cur.parse::<f64>()
            {
                nums.push(v);
            }
            cur.clear();
        }
    }
    // Pairs carry a 3-component vector (u, v, 0) from Blender's
    // FLOAT_VECTOR attribute dump; the UV is the first two.
    assert_eq!(nums.len(), 6, "pair line shape: {line}");
    ([nums[0], nums[1], nums[2]], [nums[3], nums[4]])
}
