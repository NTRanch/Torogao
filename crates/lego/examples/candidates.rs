//! Candidate dump (measurement tool): for every grid candidate
//! centre of a conversion, write a TSV row
//! `x y z inside surface_distance in_blender`
//! so occupancy rules can be evaluated against Blender's verdicts
//! offline. Usage:
//!   cargo run --release --example candidates -- MESH.obj POSITIONS.json OUT.tsv

use lego::{Params, parse_obj};

fn key(p: [f64; 3]) -> (i64, i64, i64) {
    (
        (p[0] * 1e5).round() as i64,
        (p[1] * 1e5).round() as i64,
        (p[2] * 1e5).round() as i64,
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let text = std::fs::read_to_string(&args[0]).expect("read mesh");
    let mesh = parse_obj(&text).expect("parse mesh");
    mesh.validate().expect("mesh validates");

    let positions_text = std::fs::read_to_string(&args[1]).expect("read positions");
    let mut blender: std::collections::HashSet<(i64, i64, i64)> = Default::default();
    {
        let mut nums: Vec<f64> = Vec::new();
        let mut cur = String::new();
        for ch in positions_text.chars().chain(std::iter::once(' ')) {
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
        for triple in nums.as_chunks::<3>().0 {
            blender.insert(key([triple[0], triple[1], triple[2]]));
        }
    }

    let params = Params::default();
    let pitch = params.pitch();
    let (min, max) = mesh.bounds();
    let mut lo = [0i64; 3];
    let mut hi = [0i64; 3];
    for axis in 0..3 {
        lo[axis] = (min[axis] / pitch[axis]).floor() as i64;
        hi[axis] = (max[axis] / pitch[axis]).floor() as i64;
    }
    // Inside verdicts come from a full conversion (waived closedness:
    // the fixture mesh has 35 open edges after welding).
    let conv = lego::convert(
        &mesh,
        &Params {
            require_closed: false,
            ..Default::default()
        },
    )
    .expect("conversion succeeds");
    let inside_set: std::collections::HashSet<(i64, i64, i64)> =
        conv.placements.iter().map(|p| key(p.position)).collect();

    let mut out = String::new();
    for k in lo[2]..=hi[2] {
        for j in lo[1]..=hi[1] {
            for i in lo[0]..=hi[0] {
                let centre = [
                    i as f64 * pitch[0],
                    j as f64 * pitch[1],
                    k as f64 * pitch[2],
                ];
                let inside = inside_set.contains(&key(centre));
                let in_blender = blender.contains(&key(centre));
                let d = surface_distance(&mesh, centre);
                out.push_str(&format!(
                    "{:.6} {:.6} {:.6} {} {:.6} {}\n",
                    centre[0], centre[1], centre[2], inside as u8, d, in_blender as u8
                ));
            }
        }
    }
    std::fs::write(&args[2], out).expect("write tsv");
    println!("wrote {}", args[2]);
}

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
