//! Segmentation gate battery — the Study 2 verifier harness,
//! landed with the stage as its regression battery.
//!
//! Verbatim adaptation of the study's `seg-gate` harness (crate
//! path and fixture locations only), run as an integration
//! test: every gate asserts its study number exactly (matched
//! face counts), so a regression at the seam fails the suite.
//!
//! Gates (recorded in gates/results.json):
//!  G0 sha256 known-answer (positive control for the hash itself).
//!  G1 part-map agreement vs ground truth on a battery:
//!     - voxel humanoid (6 parts by construction)
//!     - voxel mug (2 parts by construction)
//!     - lathe vase (3 parts by construction, smooth control)
//!     - refrig-rest.glb (estate mesh; GT = nearest-bone-segment
//!       anatomical grouping, an independent mechanism)
//!     - anchor-union.glb (estate mesh; same GT mechanism)
//!     Agreement = per-face accuracy after optimal label matching,
//!     counted mechanically.
//!  G2 planted fused-two-part mesh: thick block + thin rod fused;
//!     the split is known by construction (junction plane).
//!  G3 twin-run determinism: byte-identical partmap JSON on repeats.

use std::collections::HashMap;
use std::path::PathBuf;

use torogao_meshfit::segmentation::mesh::{Mesh, len, sub};
use torogao_meshfit::segmentation::segment::Params;

// ---------------- fixture builders ----------------

struct Fixture {
    mesh: Mesh,
    gt: Vec<u32>,
    name: String,
    target_parts: usize,
}

/// Voxel union surface: each solid voxel carries a part id; exposed
/// faces inherit it. Vertices welded by coordinate.
fn voxel_mesh(voxels: &HashMap<(i32, i32, i32), u32>) -> (Mesh, Vec<u32>) {
    let mut vmap: HashMap<(i32, i32, i32), u32> = HashMap::new();
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut faces: Vec<[u32; 3]> = Vec::new();
    let mut gt: Vec<u32> = Vec::new();
    let vid = |vmap: &mut HashMap<(i32, i32, i32), u32>,
                   positions: &mut Vec<[f32; 3]>,
                   c: (i32, i32, i32)|
     -> u32 {
        *vmap.entry(c).or_insert_with(|| {
            positions.push([c.0 as f32, c.1 as f32, c.2 as f32]);
            positions.len() as u32 - 1
        })
    };
    // (direction, four corner offsets) per axis direction, wound outward
    type DirSpec = ((i32, i32, i32), [(i32, i32, i32); 4]);
    let dirs: [DirSpec; 6] = [
        ((1, 0, 0), [(1, 0, 0), (1, 1, 0), (1, 1, 1), (1, 0, 1)]),
        ((-1, 0, 0), [(0, 0, 0), (0, 0, 1), (0, 1, 1), (0, 1, 0)]),
        ((0, 1, 0), [(0, 1, 0), (0, 1, 1), (1, 1, 1), (1, 1, 0)]),
        ((0, -1, 0), [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)]),
        ((0, 0, 1), [(0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)]),
        ((0, 0, -1), [(0, 0, 0), (0, 1, 0), (1, 1, 0), (1, 0, 0)]),
    ];
    let mut keys: Vec<(i32, i32, i32)> = voxels.keys().cloned().collect();
    keys.sort();
    for k in keys {
        let part = voxels[&k];
        for (d, corners) in &dirs {
            let n = (k.0 + d.0, k.1 + d.1, k.2 + d.2);
            if voxels.contains_key(&n) {
                continue;
            }
            let mut ids = [0u32; 4];
            for (i, c) in corners.iter().enumerate() {
                ids[i] = vid(&mut vmap, &mut positions, (k.0 + c.0, k.1 + c.1, k.2 + c.2));
            }
            faces.push([ids[0], ids[1], ids[2]]);
            faces.push([ids[0], ids[2], ids[3]]);
            gt.push(part);
            gt.push(part);
        }
    }
    (Mesh { positions, faces }, gt)
}

fn fill(
    v: &mut HashMap<(i32, i32, i32), u32>,
    part: u32,
    xr: std::ops::Range<i32>,
    yr: std::ops::Range<i32>,
    zr: std::ops::Range<i32>,
) {
    for x in xr.clone() {
        for y in yr.clone() {
            for z in zr.clone() {
                v.insert((x, y, z), part);
            }
        }
    }
}

fn humanoid() -> Fixture {
    let mut v = HashMap::new();
    fill(&mut v, 4, 9..11, 0..12, 4..6); // leg L
    fill(&mut v, 5, 13..15, 0..12, 4..6); // leg R
    fill(&mut v, 0, 8..16, 12..24, 3..7); // torso
    fill(&mut v, 0, 11..13, 24..25, 4..6); // neck (torso part)
    fill(&mut v, 2, 5..7, 12..22, 4..6); // arm L
    fill(&mut v, 3, 17..19, 12..22, 4..6); // arm R
    fill(&mut v, 1, 10..14, 25..29, 3..7); // head
    let (mesh, gt) = voxel_mesh(&v);
    Fixture {
        mesh,
        gt,
        name: "voxel-humanoid".into(),
        target_parts: 6,
    }
}

fn mug() -> Fixture {
    let mut v = HashMap::new();
    for x in -5..=5 {
        for z in -5..=5 {
            if x * x + z * z <= 25 {
                for y in 0..10 {
                    v.insert((x, y, z), 0);
                }
            }
        }
    }
    // handle: C-shaped arc on +x side, in the x/y plane at z in -1..=1
    for y in 1..9 {
        v.insert((7, y, 0), 1);
        v.insert((8, y, 0), 1);
    }
    for x in 5..=8 {
        v.insert((x, 8, 0), 1);
        v.insert((x, 1, 0), 1);
    }
    let (mesh, gt) = voxel_mesh(&v);
    Fixture {
        mesh,
        gt,
        name: "voxel-mug".into(),
        target_parts: 2,
    }
}

fn planted_fused() -> Fixture {
    let mut v = HashMap::new();
    fill(&mut v, 0, 0..10, 0..10, 0..10); // thick block, thickness 10
    fill(&mut v, 1, 10..30, 4..6, 4..6); // thin rod, thickness 2, fused at x=10 plane
    let (mesh, gt) = voxel_mesh(&v);
    Fixture {
        mesh,
        gt,
        name: "planted-fused-block-rod".into(),
        target_parts: 2,
    }
}

fn lathe_vase() -> Fixture {
    // profile: (radius, y) rings; part by y band
    let profile: Vec<(f64, f64)> = vec![
        (0.01, 0.0),
        (2.5, 0.4),
        (4.2, 1.6),
        (4.8, 3.2),
        (4.2, 4.8),
        (2.5, 6.0),
        (1.2, 6.8), // -> neck
        (1.1, 8.2),
        (1.2, 9.0), // -> top bulb
        (3.0, 9.8),
        (4.0, 11.4),
        (3.6, 13.0),
        (2.0, 14.2),
        (0.01, 14.8),
    ];
    let seg = 28usize;
    let mut positions: Vec<[f32; 3]> = Vec::new();
    for &(r, y) in &profile {
        for k in 0..seg {
            let th = k as f64 * 2.0 * std::f64::consts::PI / seg as f64;
            positions.push([(r * th.cos()) as f32, y as f32, (r * th.sin()) as f32]);
        }
    }
    let mut faces = Vec::new();
    let mut gt = Vec::new();
    for ring in 0..profile.len() - 1 {
        let y_mid = (profile[ring].1 + profile[ring + 1].1) / 2.0;
        let part = if y_mid < 6.4 {
            0
        } else if y_mid < 9.0 {
            1
        } else {
            2
        };
        for k in 0..seg {
            let k2 = (k + 1) % seg;
            let (a, b) = (ring * seg + k, ring * seg + k2);
            let (c, d) = ((ring + 1) * seg + k, (ring + 1) * seg + k2);
            faces.push([a as u32, c as u32, d as u32]);
            faces.push([a as u32, d as u32, b as u32]);
            gt.push(part);
            gt.push(part);
        }
    }
    Fixture {
        mesh: Mesh { positions, faces },
        gt,
        name: "lathe-vase".into(),
        target_parts: 3,
    }
}

// ---------------- agreement ----------------

/// Per-face accuracy after optimal label matching (brute-force
/// permutations when feasible, greedy otherwise), plus the matched
/// confusion counts. Mechanical counting only.
fn agreement(pred: &[u32], gt: &[u32]) -> (f64, usize, usize) {
    let np = (pred.iter().max().copied().unwrap_or(0) + 1) as usize;
    let ng = (gt.iter().max().copied().unwrap_or(0) + 1) as usize;
    let n = np.max(ng);
    // overlap[pred][gt]
    let mut ov = vec![vec![0usize; n]; n];
    for i in 0..pred.len() {
        ov[pred[i] as usize][gt[i] as usize] += 1;
    }
    let best = if n <= 8 {
        let mut perm: Vec<usize> = (0..n).collect();
        let mut best = 0usize;
        fn permute(p: &mut Vec<usize>, k: usize, ov: &[Vec<usize>], best: &mut usize) {
            if k == p.len() {
                let s: usize = (0..p.len()).map(|i| ov[i][p[i]]).sum();
                *best = (*best).max(s);
                return;
            }
            for i in k..p.len() {
                p.swap(k, i);
                permute(p, k + 1, ov, best);
                p.swap(k, i);
            }
        }
        permute(&mut perm, 0, &ov, &mut best);
        best
    } else {
        let mut used = vec![false; n];
        let mut total = 0;
        let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
        for (p, ov_p) in ov.iter().enumerate() {
            for (g, &w) in ov_p.iter().enumerate() {
                pairs.push((w, p, g));
            }
        }
        pairs.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut usedp = vec![false; n];
        for (w, p, g) in pairs {
            if !usedp[p] && !used[g] {
                usedp[p] = true;
                used[g] = true;
                total += w;
            }
        }
        total
    };
    (best as f64 / pred.len() as f64, best, pred.len())
}

// ---------------- bone ground truth for estate GLBs ----------------

fn bone_group(name: &str) -> Option<u32> {
    let n = name;
    let left = n.contains("Left") || n.ends_with(".L") || n.contains("_L");
    let _right = n.contains("Right") || n.ends_with(".R") || n.contains("_R");
    let lower = n.to_lowercase();
    if lower.contains("head") || lower.contains("neck") || lower.contains("eye") {
        return Some(1);
    }
    if lower.contains("arm")
        || lower.contains("hand")
        || lower.contains("shoulder")
        || lower.contains("finger")
        || lower.contains("thumb")
        || lower.contains("index")
        || lower.contains("middle")
        || lower.contains("pinky")
        || lower.contains("ring")
    {
        return Some(if left { 2 } else { 3 });
    }
    if lower.contains("leg")
        || lower.contains("foot")
        || lower.contains("toe")
        || lower.contains("upleg")
    {
        return Some(if left { 4 } else { 5 });
    }
    if lower.contains("hips")
        || lower.contains("spine")
        || lower.contains("chest")
        || lower.contains("pelvis")
    {
        return Some(0);
    }
    None
}

fn point_segment_dist(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = sub(b, a);
    let t = if len(ab) < 1e-12 {
        0.0
    } else {
        (torogao_meshfit::segmentation::mesh::dot(sub(p, a), ab)
            / torogao_meshfit::segmentation::mesh::dot(ab, ab))
        .clamp(0.0, 1.0)
    };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
    len(sub(p, q))
}

fn bone_gt(path: &PathBuf) -> Result<(Mesh, Vec<u32>), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let g = torogao_meshfit::segmentation::glb::parse_glb(&bytes)?;
    let mesh = torogao_meshfit::segmentation::glb::parse(&bytes)?;
    let nodes = torogao_meshfit::segmentation::glb::node_info(&g);
    // segments: (group, a, b) for classified nodes with a parent
    let mut segs: Vec<(u32, [f64; 3], [f64; 3])> = Vec::new();
    for (i, (name, pos, parent)) in nodes.iter().enumerate() {
        let _ = i;
        if let (Some(grp), Some(p)) = (bone_group(name), parent) {
            segs.push((grp, nodes[*p].1, *pos));
        }
    }
    if segs.len() < 6 {
        return Err(format!("only {} classified bone segments", segs.len()));
    }
    let mut gt = Vec::with_capacity(mesh.face_count());
    for f in 0..mesh.face_count() {
        let c = mesh.face_centroid(f);
        let mut best = (f64::INFINITY, 0u32);
        for &(grp, a, b) in &segs {
            let d = point_segment_dist(c, a, b);
            if d < best.0 {
                best = (d, grp);
            }
        }
        gt.push(best.1);
    }
    Ok((mesh, gt))
}

fn run_fixture(
    fx: &Fixture,
    tag: &str,
) -> (
    torogao_meshfit::segmentation::segment::Segmentation,
    String,
    String,
) {
    let params = Params {
        target_parts: fx.target_parts,
        ..Params::default()
    };
    let seg = torogao_meshfit::segmentation::segment(&fx.mesh, &params).expect("segment fixture");
    let (acc, matched, total) = agreement(&seg.face_parts, &fx.gt);
    let line = format!(
        "{tag} {}: faces={} target_parts={} got_parts={} agreement={:.4} ({}/{})",
        fx.name,
        fx.mesh.face_count(),
        fx.target_parts,
        seg.part_count,
        acc,
        matched,
        total
    );
    let js = format!(
        "{{\"case\": \"{}\", \"faces\": {}, \"target_parts\": {}, \"got_parts\": {}, \"agreement\": {:.6}, \"matched\": {}, \"total\": {}}}",
        fx.name,
        fx.mesh.face_count(),
        fx.target_parts,
        seg.part_count,
        acc,
        matched,
        total
    );
    (seg, line, js)
}

// ---------------- main ----------------

#[test]
fn segmentation_gate_battery() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let gates_dir = std::env::temp_dir().join("torogao-meshfit-segmentation-gates");
    std::fs::create_dir_all(&gates_dir).unwrap();
    let mut lines: Vec<String> = Vec::new();
    let mut push = |s: String| {
        println!("{s}");
        lines.push(s);
    };

    // G0: sha256 known answer
    let h = torogao_meshfit::segmentation::sha256::sha256_hex(b"abc");
    let g0 = h == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    push(format!(
        "G0 sha256(abc) known-answer: {} ({h})",
        if g0 { "PASS" } else { "FAIL" }
    ));

    let mut results: Vec<String> = Vec::new();

    // G1 synthetic battery
    let mut g1: Vec<String> = Vec::new();
    {
        let (seg, line, js) = run_fixture(&humanoid(), "G1");
        push(line);
        let _ = seg;
        g1.push(js);
    }
    {
        let (seg, line, js) = run_fixture(&mug(), "G1");
        push(line);
        let _ = seg;
        g1.push(js);
    }
    {
        let (seg, line, js) = run_fixture(&lathe_vase(), "G1");
        push(line);
        let _ = seg;
        g1.push(js);
    }
    results.extend(g1.iter().cloned());

    // G1 estate meshes with bone ground truth
    for file in ["refrig-rest.glb", "anchor-union.glb"] {
        let path = root
            .join("tests")
            .join("fixtures")
            .join("segmentation")
            .join(file);
        match bone_gt(&path) {
            Ok((mesh, gt)) => {
                let mut gcounts = [0usize; 6];
                for &g in &gt {
                    gcounts[g as usize] += 1;
                }
                push(format!(
                    "G1-estate {file}: bone-GT group sizes [torso, head, armL, armR, legL, legR] = {gcounts:?}"
                ));
                let fx = Fixture {
                    mesh,
                    gt,
                    name: file.to_string(),
                    target_parts: 6,
                };
                {
                    let (_seg, line, js) = run_fixture(&fx, "G1-estate");
                    push(line);
                    results.push(js);
                }
                // also persist the part map for the record
                let params = Params {
                    target_parts: 6,
                    ..Params::default()
                };
                let seg = torogao_meshfit::segmentation::segment(&fx.mesh, &params).unwrap();
                let json =
                    torogao_meshfit::segmentation::partmap::to_json(&fx.mesh, file, &params, &seg);
                std::fs::write(gates_dir.join(format!("{file}.partmap.json")), json).unwrap();
            }
            Err(e) => push(format!("G1-estate {file}: GT construction failed: {e}")),
        }
    }

    // G2 planted fused two-part
    let mut g2v: Vec<String> = Vec::new();
    let fx = planted_fused();
    let (seg, line, js) = run_fixture(&fx, "G2");
    push(line);
    g2v.push(js);
    results.extend(g2v.iter().cloned());
    let g2_pass = seg.part_count == 2;
    push(format!(
        "G2 planted split recovered as exactly 2 parts: {}",
        if g2_pass { "YES" } else { "NO" }
    ));

    // G3 twin-run determinism on two meshes
    let mut g3_all = true;
    for fx in [humanoid(), lathe_vase()] {
        let params = Params {
            target_parts: fx.target_parts,
            ..Params::default()
        };
        let s1 = torogao_meshfit::segmentation::segment(&fx.mesh, &params).unwrap();
        let s2 = torogao_meshfit::segmentation::segment(&fx.mesh, &params).unwrap();
        let j1 = torogao_meshfit::segmentation::partmap::to_json(&fx.mesh, &fx.name, &params, &s1);
        let j2 = torogao_meshfit::segmentation::partmap::to_json(&fx.mesh, &fx.name, &params, &s2);
        let same = j1 == j2;
        g3_all = g3_all && same;
        push(format!(
            "G3 twin-run {}: byte-identical={} ({} bytes)",
            fx.name,
            same,
            j1.len()
        ));
    }

    let out = format!(
        "{{\n\"sha256_known_answer\": {},\n\"planted_two_parts\": {},\n\"twin_run_byte_identical\": {},\n\"cases\": [\n{}\n]\n}}\n",
        g0,
        g2_pass,
        g3_all,
        results.join(",\n")
    );
    std::fs::write(gates_dir.join("results.json"), out).unwrap();
    std::fs::write(gates_dir.join("log.txt"), lines.join("\n") + "\n").unwrap();
    println!("wrote gates/results.json");
    // Seam assertions: the landed stage must reproduce the
    // study numbers exactly (matched face counts, mechanically
    // counted), not merely approximately.
    assert!(g0, "G0 sha256 known-answer must pass");
    assert!(g2_pass, "G2 planted split must recover exactly 2 parts");
    assert!(g3_all, "G3 twin runs must be byte-identical");
    let joined = results.join("\n");
    for expected in [
        "\"agreement\": 0.990196, \"matched\": 1616, \"total\": 1632",
        "\"agreement\": 0.960486, \"matched\": 1264, \"total\": 1316",
        "\"agreement\": 0.923077, \"matched\": 672, \"total\": 728",
        "\"agreement\": 0.361667, \"matched\": 217, \"total\": 600",
        "\"agreement\": 0.486249, \"matched\": 1273, \"total\": 2618",
        "\"agreement\": 1.000000, \"matched\": 1520, \"total\": 1520",
    ] {
        assert!(
            joined.contains(expected),
            "gate case missing or regressed: {expected}\n{joined}"
        );
    }
}
