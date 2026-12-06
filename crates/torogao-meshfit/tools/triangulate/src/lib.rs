//! meshfit-triangulate — constrained Delaunay quality triangulation
//! with the semantics of Shewchuk's Triangle as OptCuts invokes it
//! through `igl::triangle::triangulate` with flags `"qYQ"`:
//!
//! - constrained Delaunay triangulation of a planar straight-line
//!   graph (points + segments),
//! - regions containing a hole point, and everything outside the
//!   segment-bounded region, are left untriangulated,
//! - quality refinement toward a 20-degree minimum angle (bare `-q`)
//!   by interior Steiner points only; segments are never split (`-Y`),
//! - quiet.
//!
//! The engine is [spade] (MIT OR Apache-2.0; the estate elects MIT).
//! No Triangle code is used, linked, or shipped — this crate is the
//! resolution of the Triangle licence blocker recorded in
//! `tools/optcuts/PATCHES.md` (patch 3) and the Study 1 landing
//! record. Output contract (what OptCuts' `Scaffold` relies on):
//! every input point appears first in the output, in input order
//! (duplicates included at their input positions), Steiner points
//! follow; faces are counter-clockwise with positive area.

use spade::{
    AngleLimit, ConstrainedDelaunayTriangulation, Point2, RefinementParameters, Triangulation,
};
use std::collections::{HashMap, HashSet};

/// Minimum angle pursued by refinement, degrees — Triangle's bare
/// `-q` default (triangle.c: `b->minangle = 20.0` when no number
/// follows the switch).
const MIN_ANGLE_DEG: f64 = 20.0;

struct Outcome {
    /// All output points: input points first (input order, duplicates
    /// included), then Steiner points.
    points: Vec<[f64; 2]>,
    /// Counter-clockwise faces over `points`.
    faces: Vec<[u32; 3]>,
    /// Skipped conflicting segments + unlocatable hole points +
    /// incomplete refinement (0 or 1) + dropped zero-length segments.
    anomalies: usize,
}

fn triangulate_impl(v: &[[f64; 2]], e: &[[usize; 2]], h: &[[f64; 2]]) -> Result<Outcome, String> {
    if v.is_empty() {
        return Err("no input points".into());
    }
    if v.iter()
        .chain(h.iter())
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        return Err("non-finite coordinate".into());
    }
    let mut anomalies = 0usize;

    // Deduplicate points (first occurrence wins), remapping segment
    // endpoints. Doing it here (rather than relying on spade's bulk
    // loader dedup) lets the output re-expand to the full input point
    // list, preserving the caller's index correspondence exactly.
    // Keys canonicalize -0.0 to 0.0 so key equality matches the
    // float == spade itself applies.
    let mut index_of: HashMap<(u64, u64), usize> = HashMap::with_capacity(v.len());
    let mut remap: Vec<usize> = Vec::with_capacity(v.len());
    let mut unique: Vec<Point2<f64>> = Vec::with_capacity(v.len());
    for p in v {
        let key = ((p[0] + 0.0).to_bits(), (p[1] + 0.0).to_bits());
        match index_of.get(&key) {
            Some(&i) => remap.push(i),
            None => {
                index_of.insert(key, unique.len());
                remap.push(unique.len());
                unique.push(Point2::new(p[0], p[1]));
            }
        }
    }
    let n_unique_in = unique.len();
    // first input index for each unique point (for output mapping)
    let mut first_occurrence: Vec<usize> = vec![usize::MAX; n_unique_in];
    for (input_idx, &u) in remap.iter().enumerate() {
        if first_occurrence[u] == usize::MAX {
            first_occurrence[u] = input_idx;
        }
    }

    let mut edges: Vec<[usize; 2]> = Vec::with_capacity(e.len());
    for seg in e {
        let (a, b) = (remap[seg[0]], remap[seg[1]]);
        if a == b {
            anomalies += 1; // zero-length after dedup: dropped
            continue;
        }
        edges.push([a, b]);
    }

    let has_edges = !edges.is_empty();
    let mut conflicts: Vec<[usize; 2]> = Vec::new();
    let mut cdt =
        ConstrainedDelaunayTriangulation::<Point2<f64>>::try_bulk_load_cdt(unique, edges, |c| {
            conflicts.push(c)
        })
        .map_err(|err| format!("bulk load: {err}"))?;
    anomalies += conflicts.len();

    let cap = (100 * v.len()).max(1_000_000);
    let result = cdt.refine(
        RefinementParameters::<f64>::new()
            .with_angle_limit(AngleLimit::from_deg(MIN_ANGLE_DEG))
            .keep_constraint_edges()
            // With no constraint edges there is no region to
            // restrict to; spade's layer peeling would otherwise
            // classify the whole hull as "outer".
            .exclude_outer_faces(has_edges)
            .with_max_additional_vertices(cap),
    );
    if !result.refinement_complete {
        anomalies += 1;
    }
    let excluded: HashSet<usize> = result.excluded_faces.iter().map(|f| f.index()).collect();

    // Output points: the input list verbatim (order and duplicates
    // preserved), then Steiner points in triangulation order.
    // Triangulation indices 0..n_unique_in are the unique inputs in
    // order (bulk load preserves order; refinement only appends).
    let tri_points: Vec<[f64; 2]> = cdt
        .vertices()
        .map(|vtx| {
            let p = vtx.position();
            [p.x, p.y]
        })
        .collect();
    let mut out_points: Vec<[f64; 2]> = Vec::with_capacity(v.len() + tri_points.len());
    out_points.extend_from_slice(v);
    let mut tri_to_out: Vec<usize> = Vec::with_capacity(tri_points.len());
    for i in 0..tri_points.len() {
        if i < n_unique_in {
            tri_to_out.push(first_occurrence[i]);
        } else {
            tri_to_out.push(out_points.len());
            out_points.push(tri_points[i]);
        }
    }

    let mut out_faces: Vec<[u32; 3]> = Vec::new();
    for face in cdt.inner_faces() {
        if excluded.contains(&face.fix().index()) {
            continue;
        }
        let vs = face.vertices();
        let f = [
            tri_to_out[vs[0].fix().index()] as u32,
            tri_to_out[vs[1].fix().index()] as u32,
            tri_to_out[vs[2].fix().index()] as u32,
        ];
        let (a, b, c) = (
            out_points[f[0] as usize],
            out_points[f[1] as usize],
            out_points[f[2] as usize],
        );
        let area2 = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if !area2.is_finite() || area2 <= 0.0 {
            return Err(format!("emitted face with non-positive area: {f:?}"));
        }
        out_faces.push(f);
    }

    // Production invariant: no hole point may land inside an emitted
    // face. Failing loudly beats silently corrupting the caller's
    // optimization.
    for hole in h {
        match cdt.locate(Point2::new(hole[0], hole[1])) {
            spade::PositionInTriangulation::OnFace(f) if !excluded.contains(&f.index()) => {
                return Err("hole point inside an emitted face".into());
            }
            spade::PositionInTriangulation::OutsideOfConvexHull(_) => {
                anomalies += 1;
            }
            _ => {}
        }
    }

    Ok(Outcome {
        points: out_points,
        faces: out_faces,
        anomalies,
    })
}

// ---------------------------------------------------------------------
// C ABI
// ---------------------------------------------------------------------

/// See include/meshfit_triangulate.h for the contract.
///
/// # Safety
/// `v`/`e`/`h` must each point to `2*nv`/`2*ne`/`2*nh` readable
/// elements (or be null only when the corresponding count is 0,
/// except `v`, which must be valid whenever `nv > 0` — and `nv`
/// must be positive). The four out-pointers must be valid for
/// writes. On a non-negative return, `*out_v`/`*out_f` own heap
/// buffers the caller must release with
/// [`meshfit_triangulate_free`].
#[no_mangle]
pub unsafe extern "C" fn meshfit_triangulate(
    v: *const f64,
    nv: usize,
    e: *const i32,
    ne: usize,
    h: *const f64,
    nh: usize,
    out_v: *mut *mut f64,
    out_nv: *mut usize,
    out_f: *mut *mut i32,
    out_nf: *mut usize,
    out_anomalies: *mut usize,
) -> i32 {
    if out_v.is_null() || out_nv.is_null() || out_f.is_null() || out_nf.is_null() {
        return -1;
    }
    if nv == 0 || v.is_null() || (ne > 0 && e.is_null()) || (nh > 0 && h.is_null()) {
        return -1;
    }
    let raw_v = unsafe { std::slice::from_raw_parts(v, nv * 2) };
    let mut points: Vec<[f64; 2]> = Vec::with_capacity(nv);
    for i in 0..nv {
        points.push([raw_v[2 * i], raw_v[2 * i + 1]]);
    }
    let mut edges: Vec<[usize; 2]> = Vec::with_capacity(ne);
    if ne > 0 {
        let raw = unsafe { std::slice::from_raw_parts(e, ne * 2) };
        for i in 0..ne {
            let (a, b) = (raw[2 * i], raw[2 * i + 1]);
            if a < 0 || b < 0 || a as usize >= nv || b as usize >= nv {
                return -1;
            }
            edges.push([a as usize, b as usize]);
        }
    }
    let mut holes: Vec<[f64; 2]> = Vec::with_capacity(nh);
    if nh > 0 {
        let raw_h = unsafe { std::slice::from_raw_parts(h, nh * 2) };
        for i in 0..nh {
            holes.push([raw_h[2 * i], raw_h[2 * i + 1]]);
        }
    }

    let outcome = match std::panic::catch_unwind(|| triangulate_impl(&points, &edges, &holes)) {
        Ok(Ok(o)) => o,
        Ok(Err(_)) => return -3,
        Err(_) => return -2,
    };

    let mut flat_v: Vec<f64> = Vec::with_capacity(outcome.points.len() * 2);
    for p in &outcome.points {
        flat_v.push(p[0]);
        flat_v.push(p[1]);
    }
    let mut flat_f: Vec<i32> = Vec::with_capacity(outcome.faces.len() * 3);
    for f in &outcome.faces {
        flat_f.push(f[0] as i32);
        flat_f.push(f[1] as i32);
        flat_f.push(f[2] as i32);
    }
    let (nv_out, nf_out) = (outcome.points.len(), outcome.faces.len());
    let mut boxed_v = flat_v.into_boxed_slice();
    let mut boxed_f = flat_f.into_boxed_slice();
    unsafe {
        *out_v = boxed_v.as_mut_ptr();
        std::mem::forget(boxed_v);
        *out_f = boxed_f.as_mut_ptr();
        std::mem::forget(boxed_f);
        *out_nv = nv_out;
        *out_nf = nf_out;
        if !out_anomalies.is_null() {
            *out_anomalies = outcome.anomalies;
        }
    }
    if outcome.anomalies > 0 {
        1
    } else {
        0
    }
}

/// Releases buffers produced by `meshfit_triangulate`. `nv` and `nf`
/// are the vertex/face counts returned through `out_nv`/`out_nf`.
///
/// # Safety
/// `v` and `f` must be exactly the pointers returned by a
/// `meshfit_triangulate` call that returned non-negative, with the
/// counts from that same call, and must not have been freed
/// already. Null pointers are accepted (and ignored) only with a
/// zero count.
#[no_mangle]
pub unsafe extern "C" fn meshfit_triangulate_free(v: *mut f64, nv: usize, f: *mut i32, nf: usize) {
    unsafe {
        if !v.is_null() && nv > 0 {
            let _ = Box::from_raw(std::ptr::slice_from_raw_parts_mut(v, nv * 2));
        }
        if !f.is_null() && nf > 0 {
            let _ = Box::from_raw(std::ptr::slice_from_raw_parts_mut(f, nf * 3));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Pslg = (Vec<[f64; 2]>, Vec<[usize; 2]>, Vec<[f64; 2]>);

    /// The Scaffold-shaped PSLG: an outer subdivided frame, an inner
    /// closed loop (the "mesh"), one hole point inside the loop.
    pub(crate) fn scaffold_pslg() -> Pslg {
        let mut v: Vec<[f64; 2]> = Vec::new();
        let mut e: Vec<[usize; 2]> = Vec::new();
        // inner loop: octagon of radius 1
        let n = 8;
        let start = v.len();
        for i in 0..n {
            let a = std::f64::consts::TAU * (i as f64) / (n as f64);
            v.push([a.cos(), a.sin()]);
        }
        for i in 0..n {
            e.push([start + i, start + (i + 1) % n]);
        }
        // frame: square [-3,3]^2, 4 points per side
        let fstart = v.len();
        let per = 4;
        for i in 0..per {
            v.push([-3.0 + 6.0 * (i as f64) / (per as f64), -3.0]);
        }
        for i in 0..per {
            v.push([3.0, -3.0 + 6.0 * (i as f64) / (per as f64)]);
        }
        for i in 0..per {
            v.push([3.0 - 6.0 * (i as f64) / (per as f64), 3.0]);
        }
        for i in 0..per {
            v.push([-3.0, 3.0 - 6.0 * (i as f64) / (per as f64)]);
        }
        let total = 4 * per;
        for i in 0..total {
            e.push([fstart + i, fstart + (i + 1) % total]);
        }
        (v, e, vec![[0.0, 0.0]])
    }

    fn centroid(out: &Outcome, f: &[u32; 3]) -> [f64; 2] {
        let (a, b, c) = (
            out.points[f[0] as usize],
            out.points[f[1] as usize],
            out.points[f[2] as usize],
        );
        [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0]
    }

    fn min_angle_deg(out: &Outcome) -> f64 {
        let mut min = f64::INFINITY;
        for f in &out.faces {
            let p = [
                out.points[f[0] as usize],
                out.points[f[1] as usize],
                out.points[f[2] as usize],
            ];
            for i in 0..3 {
                let (a, b, c) = (p[i], p[(i + 1) % 3], p[(i + 2) % 3]);
                let u = [b[0] - a[0], b[1] - a[1]];
                let w = [c[0] - a[0], c[1] - a[1]];
                let ang = (u[0] * w[1] - u[1] * w[0])
                    .abs()
                    .atan2(u[0] * w[0] + u[1] * w[1])
                    .to_degrees();
                min = min.min(ang);
            }
        }
        min
    }

    #[test]
    fn scaffold_shape_hole_excluded_and_quality() {
        let (v, e, h) = scaffold_pslg();
        let out = triangulate_impl(&v, &e, &h).expect("triangulate");
        assert_eq!(out.anomalies, 0);
        // input points preserved as the output prefix, in order
        assert_eq!(&out.points[..v.len()], &v[..]);
        for f in &out.faces {
            let c = centroid(&out, f);
            // strictly inside the octagon means radius < cos(pi/8)
            assert!(
                (c[0] * c[0] + c[1] * c[1]).sqrt() > 0.90,
                "face centroid inside hole: {c:?}"
            );
            assert!(c[0].abs() <= 3.0 && c[1].abs() <= 3.0);
        }
        // refinement pursued the 20-degree target (the octagon's
        // corners are obtuse, so the floor should be high)
        let min_ang = min_angle_deg(&out);
        assert!(min_ang > 15.0, "min angle {min_ang}");
        // determinism: identical output on a second run
        let out2 = triangulate_impl(&v, &e, &h).expect("triangulate 2");
        assert_eq!(out.points, out2.points);
        assert_eq!(out.faces, out2.faces);
    }

    #[test]
    fn stencil_shape_no_frame() {
        // a single closed triangle loop, no holes: only its interior
        let v = vec![[0.0, 0.0], [4.0, 0.0], [0.0, 3.0]];
        let e = vec![[0, 1], [1, 2], [2, 0]];
        let out = triangulate_impl(&v, &e, &[]).expect("triangulate");
        assert!(!out.faces.is_empty());
        for f in &out.faces {
            let c = centroid(&out, f);
            assert!(c[0] >= 0.0 && c[1] >= 0.0 && c[0] / 4.0 + c[1] / 3.0 <= 1.0);
        }
    }

    #[test]
    fn duplicates_do_not_panic_and_indices_hold() {
        let (mut v, e, h) = scaffold_pslg();
        v.push(v[3]); // duplicate of an inner-loop point, unused
        let mut e2 = e.clone();
        e2.push(e[0]); // a duplicated segment
        let out = triangulate_impl(&v, &e2, &h).expect("triangulate");
        assert_eq!(&out.points[..v.len()], &v[..]);
        assert!(!out.faces.is_empty());
    }

    #[test]
    fn no_segments_triangulates_hull() {
        let v = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.5, 0.5]];
        let out = triangulate_impl(&v, &[], &[]).expect("triangulate");
        assert_eq!(out.faces.len(), 4); // square hull + centre point
    }
}
