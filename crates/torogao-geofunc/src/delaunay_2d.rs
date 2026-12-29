//! Faithful native port of Blender 5.0.1's constrained Delaunay
//! triangulation (`delaunay_2d_calc`, blenlib `delaunay_2d.cc`), as
//! invoked by the Fill Curve geometry node (`node_geo_curve_fill.cc`).
//!
//! The port mirrors the C++ construction history exactly — Guibas–Stolfi
//! divide-and-conquer initial triangulation, incremental constraint
//! insertion with crossing walks, and the output-extraction order of
//! `get_cdt_output` — because the Fill Curve mesh's edge array and face
//! ring start emerge from that history, not from the abstract CDT.
//! Arithmetic is `f64` throughout, as in the source; the geometric
//! predicates (`orient2d`, `incircle`) are exact, as in the source
//! (Blender uses Shewchuk's robust predicates for the `double`
//! instantiation; here the same exact signs are produced with exact
//! expansion arithmetic).
//!
//! Input preparation follows Fill Curve: the input is one or more
//! polygon rings (the curve's splines, in order); each ring becomes one
//! CDT input face with vertex ids in ring order. The Fill Curve modes
//! map to CDT output types: Triangles -> `InsideWithHoles`,
//! N-gons -> `ConstraintsValidBmeshWithHoles`.

use std::collections::BTreeSet;

/* ------------------------------------------------------------------ */
/* Exact geometric predicates (exact signs via expansion arithmetic).  */
/* ------------------------------------------------------------------ */

const SPLITTER: f64 = 134217729.0; /* 2^27 + 1. */

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bvirt = s - a;
    let avirt = s - bvirt;
    let bround = b - bvirt;
    let around = a - avirt;
    (s, around + bround)
}

fn two_diff(a: f64, b: f64) -> (f64, f64) {
    let s = a - b;
    let bvirt = a - s;
    let avirt = s + bvirt;
    let bround = bvirt - b;
    let around = a - avirt;
    (s, around + bround)
}

fn split(a: f64) -> (f64, f64) {
    let c = SPLITTER * a;
    let abig = c - a;
    let ahi = c - abig;
    (ahi, a - ahi)
}

fn two_product(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let (ahi, alo) = split(a);
    let (bhi, blo) = split(b);
    let err1 = p - ahi * bhi;
    let err2 = err1 - alo * bhi;
    let err3 = err2 - ahi * blo;
    (p, alo * blo - err3)
}

/// An expansion: non-overlapping `f64` components, sorted by increasing
/// absolute value, no zero components (except the zero expansion `[0.0]`).
type Expansion = Vec<f64>;

fn expansion_from_pair(hi: f64, lo: f64) -> Expansion {
    if lo == 0.0 {
        if hi == 0.0 {
            return vec![0.0];
        }
        return vec![hi];
    }
    if hi == 0.0 {
        return vec![lo];
    }
    if lo.abs() < hi.abs() {
        vec![lo, hi]
    } else {
        vec![hi, lo]
    }
}

fn diff_expansion(a: f64, b: f64) -> Expansion {
    let (s, e) = two_diff(a, b);
    expansion_from_pair(s, e)
}

/// Add a single value to an expansion, eliminating zero components
/// (Shewchuk's `grow_expansion_zeroelim`).
fn expansion_grow(e: &[f64], b: f64) -> Expansion {
    let mut h: Expansion = Vec::with_capacity(e.len() + 1);
    let mut q = b;
    for &ei in e {
        let (qnew, hh) = two_sum(ei, q);
        q = qnew;
        if hh != 0.0 {
            h.push(hh);
        }
    }
    if q != 0.0 || h.is_empty() {
        h.push(q);
    }
    h
}

/// Exact sum of two expansions.
fn expansion_sum(e: &[f64], f: &[f64]) -> Expansion {
    let mut acc: Expansion = e.to_vec();
    for &x in f {
        acc = expansion_grow(&acc, x);
    }
    acc
}

/// Exact product of an expansion by a single `f64`.
fn expansion_scale(e: &[f64], b: f64) -> Expansion {
    let mut acc: Expansion = vec![0.0];
    for &ei in e {
        let (p, err) = two_product(ei, b);
        acc = expansion_sum(&acc, &expansion_from_pair(p, err));
    }
    acc
}

fn expansion_neg(e: &[f64]) -> Expansion {
    e.iter().map(|v| -v).collect()
}

fn expansion_product(e: &[f64], f: &[f64]) -> Expansion {
    let mut acc = expansion_scale(e, f[0]);
    for &fi in &f[1..] {
        let term = expansion_scale(e, fi);
        acc = expansion_sum(&acc, &term);
    }
    acc
}

fn expansion_sign(e: &[f64]) -> i32 {
    /* The largest-magnitude component of a non-overlapping expansion
     * carries the sign of the whole sum. */
    let mut best = 0.0f64;
    for &v in e {
        if v.abs() > best.abs() {
            best = v;
        }
    }
    if best > 0.0 {
        1
    } else if best < 0.0 {
        -1
    } else {
        0
    }
}

/// Exact `orient2d` sign: +1 if a, b, c are CCW, -1 if CW, 0 if collinear.
/// Mirrors `blender::orient2d(const double2&, ...)` (robust predicates).
fn orient2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> i32 {
    let dx1 = diff_expansion(a[0], c[0]);
    let dy1 = diff_expansion(b[1], c[1]);
    let dx2 = diff_expansion(a[1], c[1]);
    let dy2 = diff_expansion(b[0], c[0]);
    let p1 = expansion_product(&dx1, &dy1);
    let p2 = expansion_product(&dx2, &dy2);
    let det = expansion_sum(&p1, &expansion_neg(&p2));
    expansion_sign(&det)
}

/// Exact `incircle` sign: +1 if d is inside the oriented circle through
/// a, b, c; -1 if outside; 0 if on it. Mirrors `blender::incircle`.
fn incircle(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> i32 {
    let adx = diff_expansion(a[0], d[0]);
    let bdx = diff_expansion(b[0], d[0]);
    let cdx = diff_expansion(c[0], d[0]);
    let ady = diff_expansion(a[1], d[1]);
    let bdy = diff_expansion(b[1], d[1]);
    let cdy = diff_expansion(c[1], d[1]);
    let bdxcdy = expansion_product(&bdx, &cdy);
    let cdxbdy = expansion_product(&cdx, &bdy);
    let alift = expansion_sum(
        &expansion_product(&adx, &adx),
        &expansion_product(&ady, &ady),
    );
    let cdxady = expansion_product(&cdx, &ady);
    let adxcdy = expansion_product(&adx, &cdy);
    let blift = expansion_sum(
        &expansion_product(&bdx, &bdx),
        &expansion_product(&bdy, &bdy),
    );
    let adxbdy = expansion_product(&adx, &bdy);
    let bdxady = expansion_product(&bdx, &ady);
    let clift = expansion_sum(
        &expansion_product(&cdx, &cdx),
        &expansion_product(&cdy, &cdy),
    );
    let t1 = expansion_product(
        &alift,
        &expansion_sum(&bdxcdy, &expansion_neg(&cdxbdy)),
    );
    let t2 = expansion_product(
        &blift,
        &expansion_sum(&cdxady, &expansion_neg(&adxcdy)),
    );
    let t3 = expansion_product(
        &clift,
        &expansion_sum(&adxbdy, &expansion_neg(&bdxady)),
    );
    let det = expansion_sum(&expansion_sum(&t1, &t2), &t3);
    expansion_sign(&det)
}

/* ------------------------------------------------------------------ */
/* Small geometric helpers (BLI math, double instantiation).           */
/* ------------------------------------------------------------------ */

fn sub2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot2(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn distance_squared(a: [f64; 2], b: [f64; 2]) -> f64 {
    let d = sub2(a, b);
    dot2(d, d)
}

fn interpolate(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] * (1.0 - t) + b[0] * t, a[1] * (1.0 - t) + b[1] * t]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IsectKind {
    Colinear = -1,
    None = 0,
    Exact = 1,
    Cross = 2,
}

struct IsectResult {
    kind: IsectKind,
    lambda: f64,
}

/// `isect_seg_seg` for `double2` (math_vec.cc explicit instantiation).
fn isect_seg_seg(v1: [f64; 2], v2: [f64; 2], v3: [f64; 2], v4: [f64; 2]) -> IsectResult {
    let div = (v2[0] - v1[0]) * (v4[1] - v3[1]) - (v2[1] - v1[1]) * (v4[0] - v3[0]);
    if div == 0.0 {
        return IsectResult {
            kind: IsectKind::Colinear,
            lambda: 0.0,
        };
    }
    let lambda = ((v1[1] - v3[1]) * (v4[0] - v3[0]) - (v1[0] - v3[0]) * (v4[1] - v3[1])) / div;
    let mu = ((v1[1] - v3[1]) * (v2[0] - v1[0]) - (v1[0] - v3[0]) * (v2[1] - v1[1])) / div;
    let kind = if (0.0..=1.0).contains(&lambda) && (0.0..=1.0).contains(&mu) {
        if lambda == 0.0 || lambda == 1.0 || mu == 0.0 || mu == 1.0 {
            IsectKind::Exact
        } else {
            IsectKind::Cross
        }
    } else {
        IsectKind::None
    };
    IsectResult { kind, lambda }
}

/// `in_line<double>`: is b between a and c, given collinearity and that
/// the order is either abc or bac?
fn in_line(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let ab = sub2(b, a);
    let ac = sub2(c, a);
    if dot2(ab, ac) < 0.0 {
        return false;
    }
    let bc = sub2(c, b);
    dot2(bc, ac) >= 0.0
}

/* ------------------------------------------------------------------ */
/* The CDT arrangement (SymEdge DCEL), mirroring delaunay_2d.cc.       */
/* SymEdges live in one pool; a SymEdge id is its pool index.          */
/* CDTEdge i owns pool entries 2i and 2i+1.                            */
/* ------------------------------------------------------------------ */

type Se = usize;

#[derive(Clone, Copy, Default)]
struct SymEdge {
    next: Option<Se>,
    rot: Option<Se>,
    vert: usize,
    edge: usize,
    face: usize,
}

#[derive(Clone)]
struct Vert {
    co: [f64; 2],
    symedge: Option<Se>,
    input_ids: BTreeSet<i32>,
    index: i32,
    merge_to_index: i32,
    visit_index: i32,
}

#[derive(Clone, Default)]
struct Edge {
    input_ids: BTreeSet<i32>,
    symedges: [Se; 2],
}

#[derive(Clone, Default)]
struct Face {
    symedge: Option<Se>,
    input_ids: BTreeSet<i32>,
    visit_index: i32,
    deleted: bool,
    hole: bool,
}

#[derive(Default)]
struct Arrangement {
    verts: Vec<Vert>,
    edges: Vec<Edge>,
    faces: Vec<Face>,
    pool: Vec<SymEdge>,
    outer_face: usize,
}

impl Arrangement {
    fn sym(&self, se: Se) -> Se {
        let n = self.pool[se].next.expect("sym of dangling symedge");
        self.pool[n].rot.expect("sym of dangling symedge")
    }

    fn prev(&self, se: Se) -> Se {
        let r = self.pool[se].rot.expect("prev of dangling symedge");
        let n = self.pool[r].next.expect("prev of dangling symedge");
        self.pool[n].rot.expect("prev of dangling symedge")
    }

    fn add_vert(&mut self, pt: [f64; 2]) -> usize {
        let index = self.verts.len();
        self.verts.push(Vert {
            co: pt,
            symedge: None,
            input_ids: BTreeSet::new(),
            index: index as i32,
            merge_to_index: -1,
            visit_index: 0,
        });
        index
    }

    fn add_edge(&mut self, v1: usize, v2: usize, fleft: usize, fright: usize) -> usize {
        let ei = self.edges.len();
        let se0 = self.pool.len();
        self.pool.push(SymEdge {
            vert: v1,
            edge: ei,
            face: fleft,
            ..Default::default()
        });
        let se1 = self.pool.len();
        self.pool.push(SymEdge {
            vert: v2,
            edge: ei,
            face: fright,
            ..Default::default()
        });
        self.edges.push(Edge {
            input_ids: BTreeSet::new(),
            symedges: [se0, se1],
        });
        if self.verts[v1].symedge.is_none() {
            self.verts[v1].symedge = Some(se0);
        }
        if self.verts[v2].symedge.is_none() {
            self.verts[v2].symedge = Some(se1);
        }
        ei
    }

    fn add_face(&mut self) -> usize {
        self.faces.push(Face::default());
        self.faces.len() - 1
    }

    fn add_diagonal(&mut self, s1: Se, s2: Se) -> usize {
        let fold = self.pool[s1].face;
        let fnew = self.add_face();
        let s1prev = self.prev(s1);
        let s1prevsym = self.sym(s1prev);
        let s2prev = self.prev(s2);
        let s2prevsym = self.sym(s2prev);
        let v1 = self.pool[s1].vert;
        let v2 = self.pool[s2].vert;
        let ediag = self.add_edge(v1, v2, fnew, fold);
        let sdiag = self.edges[ediag].symedges[0];
        let sdiagsym = self.edges[ediag].symedges[1];
        self.pool[sdiag].next = Some(s2);
        self.pool[sdiagsym].next = Some(s1);
        self.pool[s2prev].next = Some(sdiagsym);
        self.pool[s1prev].next = Some(sdiag);
        self.pool[s1].rot = Some(sdiag);
        self.pool[sdiag].rot = Some(s1prevsym);
        self.pool[s2].rot = Some(sdiagsym);
        self.pool[sdiagsym].rot = Some(s2prevsym);
        let mut se = s2;
        loop {
            self.pool[se].face = fnew;
            se = self.pool[se].next.expect("add_diagonal walk");
            if se == sdiag {
                break;
            }
        }
        let ids: Vec<i32> = self.faces[fold].input_ids.iter().copied().collect();
        for id in ids {
            self.faces[fnew].input_ids.insert(id);
        }
        ediag
    }

    fn add_vert_to_symedge_edge(&mut self, v: usize, se: Se) -> usize {
        let se_rot = self.pool[se].rot.expect("add_vert_to_symedge_edge rot");
        let se_rotsym = self.sym(se_rot);
        let target = self.pool[se].vert;
        let face = self.pool[se].face;
        let e = self.add_edge(v, target, face, face);
        let new_se = self.edges[e].symedges[0];
        let new_se_sym = self.edges[e].symedges[1];
        self.pool[new_se].next = Some(se);
        self.pool[new_se_sym].next = Some(new_se);
        self.pool[new_se].rot = Some(new_se);
        self.pool[new_se_sym].rot = Some(se_rot);
        self.pool[se].rot = Some(new_se_sym);
        self.pool[se_rotsym].next = Some(new_se_sym);
        e
    }

    fn connect_separate_parts(&mut self, se1: Se, se2: Se) -> usize {
        let se1_rot = self.pool[se1].rot.expect("connect rot");
        let se1_rotsym = self.sym(se1_rot);
        let se2_rot = self.pool[se2].rot.expect("connect rot");
        let se2_rotsym = self.sym(se2_rot);
        let v1 = self.pool[se1].vert;
        let v2 = self.pool[se2].vert;
        let outer = self.outer_face;
        let e = self.add_edge(v1, v2, outer, outer);
        let new_se = self.edges[e].symedges[0];
        let new_se_sym = self.edges[e].symedges[1];
        self.pool[new_se].next = Some(se2);
        self.pool[new_se_sym].next = Some(se1);
        self.pool[new_se].rot = Some(se1_rot);
        self.pool[new_se_sym].rot = Some(se2_rot);
        self.pool[se1].rot = Some(new_se);
        self.pool[se2].rot = Some(new_se_sym);
        self.pool[se1_rotsym].next = Some(new_se);
        self.pool[se2_rotsym].next = Some(new_se_sym);
        e
    }

    fn split_edge(&mut self, se: Se, lambda: f64) -> usize {
        let a = self.pool[se].vert;
        let b = self.pool[self.pool[se].next.expect("split_edge next")].vert;
        let aco = self.verts[a].co;
        let bco = self.verts[b].co;
        let sesym = self.sym(se);
        let sesymprev = self.prev(sesym);
        let sesymprevsym = self.sym(sesymprev);
        let senext = self.pool[se].next.expect("split_edge next");
        let v = self.add_vert(interpolate(aco, bco, lambda));
        let se_face = self.pool[se].face;
        let sesym_face = self.pool[sesym].face;
        let bvert = self.pool[senext].vert;
        let e = self.add_edge(v, bvert, se_face, sesym_face);
        self.pool[sesym].vert = v;
        let newse = self.edges[e].symedges[0];
        let newsesym = self.edges[e].symedges[1];
        self.pool[se].next = Some(newse);
        self.pool[newsesym].next = Some(sesym);
        self.pool[newse].next = Some(senext);
        self.pool[newse].rot = Some(sesym);
        self.pool[sesym].rot = Some(newse);
        self.pool[senext].rot = Some(newsesym);
        self.pool[newsesym].rot = Some(sesymprevsym);
        self.pool[sesymprev].next = Some(newsesym);
        let nv = self.pool[newsesym].vert;
        if self.verts[nv].symedge == Some(sesym) {
            self.verts[nv].symedge = Some(newsesym);
        }
        let ids: Vec<i32> = {
            let ei = self.pool[se].edge;
            self.edges[ei].input_ids.iter().copied().collect()
        };
        for id in ids {
            self.edges[e].input_ids.insert(id);
        }
        e
    }

    fn delete_edge(&mut self, se: Se) {
        let sesym = self.sym(se);
        let v1 = self.pool[se].vert;
        let v2 = self.pool[sesym].vert;
        let aface = self.pool[se].face;
        let bface = self.pool[sesym].face;
        let f = self.pool[se].next.expect("delete_edge next");
        let h = self.prev(se);
        let i = self.pool[sesym].next.expect("delete_edge sym next");
        let j = self.prev(sesym);
        let jsym = self.sym(j);
        let hsym = self.sym(h);
        let v1_isolated = i == se;
        let v2_isolated = f == sesym;

        if !v1_isolated {
            self.pool[h].next = Some(i);
            self.pool[i].rot = Some(hsym);
        }
        if !v2_isolated {
            self.pool[j].next = Some(f);
            self.pool[f].rot = Some(jsym);
        }
        if !v1_isolated && !v2_isolated && aface != bface {
            let mut k = i;
            while k != f {
                self.pool[k].face = aface;
                k = self.pool[k].next.expect("delete_edge face walk");
            }
        }
        if v1_isolated {
            self.verts[v1].symedge = None;
        } else if self.verts[v1].symedge == Some(se) {
            self.verts[v1].symedge = Some(i);
        }
        if v2_isolated {
            self.verts[v2].symedge = None;
        } else if self.verts[v2].symedge == Some(sesym) {
            self.verts[v2].symedge = Some(f);
        }
        self.pool[se].next = None;
        self.pool[se].rot = None;
        self.pool[sesym].next = None;
        self.pool[sesym].rot = None;
        if !v1_isolated && !v2_isolated && aface != bface {
            self.faces[bface].deleted = true;
            if self.outer_face == bface {
                self.outer_face = aface;
            }
        }
    }

    fn get_vert_resolve_merge(&self, i: usize) -> usize {
        let v = &self.verts[i];
        if v.merge_to_index != -1 {
            return v.merge_to_index as usize;
        }
        i
    }
}

fn is_constrained_edge(arr: &Arrangement, e: usize) -> bool {
    !arr.edges[e].input_ids.is_empty()
}

fn is_deleted_edge(arr: &Arrangement, e: usize) -> bool {
    arr.pool[arr.edges[e].symedges[0]].next.is_none()
}

fn find_symedge_between_verts(arr: &Arrangement, v1: usize, v2: usize) -> Option<Se> {
    let tstart = arr.verts[v1].symedge?;
    let mut t = tstart;
    loop {
        if arr.pool[arr.pool[t].next?].vert == v2 {
            return Some(t);
        }
        t = arr.pool[t].rot?;
        if t == tstart {
            return None;
        }
    }
}

fn find_symedge_with_face(arr: &Arrangement, v: usize, f: usize) -> Option<Se> {
    let tstart = arr.verts[v].symedge?;
    let mut t = tstart;
    loop {
        if arr.pool[t].face == f {
            return Some(t);
        }
        t = arr.pool[t].rot?;
        if t == tstart {
            return None;
        }
    }
}

fn exists_edge(arr: &Arrangement, v1: usize, v2: usize) -> bool {
    find_symedge_between_verts(arr, v1, v2).is_some()
}

fn vert_touches_face(arr: &Arrangement, v: usize, f: usize) -> bool {
    let start = match arr.verts[v].symedge {
        Some(s) => s,
        None => return false,
    };
    let mut se = start;
    loop {
        if arr.pool[se].face == f {
            return true;
        }
        match arr.pool[se].rot {
            Some(r) => se = r,
            None => return false,
        }
        if se == start {
            return false;
        }
    }
}

fn vert_left_of_symedge(arr: &Arrangement, v: usize, se: Se) -> bool {
    let a = arr.pool[se].vert;
    let b = arr.pool[arr.pool[se].next.expect("left_of next")].vert;
    orient2d(arr.verts[v].co, arr.verts[a].co, arr.verts[b].co) > 0
}

fn vert_right_of_symedge(arr: &Arrangement, v: usize, se: Se) -> bool {
    let a = arr.pool[se].vert;
    let b = arr.pool[arr.pool[se].next.expect("right_of next")].vert;
    orient2d(arr.verts[v].co, arr.verts[b].co, arr.verts[a].co) > 0
}

/* ------------------------------------------------------------------ */
/* Divide-and-conquer initial triangulation (Guibas–Stolfi).           */
/* ------------------------------------------------------------------ */

struct State {
    arr: Arrangement,
    input_vert_num: usize,
    visit_count: i32,
    face_edge_offset: i32,
    epsilon: f64,
    need_ids: bool,
}

#[derive(Clone, Copy)]
struct SiteInfo {
    v: usize,
    orig_index: usize,
}

fn dc_tri_valid(arr: &Arrangement, se: Se, basel: Se, basel_sym: Se) -> bool {
    let a = arr.pool[arr.pool[se].next.expect("dc_tri_valid next")].vert;
    let b = arr.pool[basel_sym].vert;
    let c = arr.pool[basel].vert;
    orient2d(arr.verts[a].co, arr.verts[b].co, arr.verts[c].co) > 0
}

#[allow(clippy::too_many_arguments)]
fn dc_tri(
    arr: &mut Arrangement,
    sites: &[SiteInfo],
    start: usize,
    end: usize,
) -> (Option<Se>, Option<Se>) {
    let n = end - start;
    if n <= 1 {
        return (None, None);
    }
    if n <= 3 {
        let v1 = sites[start].v;
        let v2 = sites[start + 1].v;
        let outer = arr.outer_face;
        let ea = arr.add_edge(v1, v2, outer, outer);
        let ea0 = arr.edges[ea].symedges[0];
        let ea1 = arr.edges[ea].symedges[1];
        arr.pool[ea0].next = Some(ea1);
        arr.pool[ea1].next = Some(ea0);
        arr.pool[ea0].rot = Some(ea0);
        arr.pool[ea1].rot = Some(ea1);
        if n == 2 {
            return (Some(ea0), Some(ea1));
        }
        let v3 = sites[start + 2].v;
        let eb = arr.add_vert_to_symedge_edge(v3, ea1);
        let eb0 = arr.edges[eb].symedges[0];
        let orient = orient2d(arr.verts[v1].co, arr.verts[v2].co, arr.verts[v3].co);
        if orient > 0 {
            arr.add_diagonal(eb0, ea0);
            return (Some(ea0), Some(eb0));
        } else if orient < 0 {
            arr.add_diagonal(ea0, eb0);
            let le = arr.pool[ea0].rot.expect("dc_tri le");
            let re = arr.pool[eb0].rot.expect("dc_tri re");
            return (Some(le), Some(re));
        } else {
            return (Some(ea0), Some(eb0));
        }
    }
    let n2 = n / 2;
    let (ldo0, ldi0) = dc_tri(arr, sites, start, start + n2);
    let (rdi0, rdo0) = dc_tri(arr, sites, start + n2, end);
    let mut ldo = ldo0.expect("dc_tri ldo");
    let mut ldi = ldi0.expect("dc_tri ldi");
    let mut rdi = rdi0.expect("dc_tri rdi");
    let mut rdo = rdo0.expect("dc_tri rdo");

    /* Find lower common tangent of L and R. */
    loop {
        if vert_left_of_symedge(arr, arr.pool[rdi].vert, ldi) {
            ldi = arr.pool[ldi].next.expect("tangent next");
        } else if vert_right_of_symedge(arr, arr.pool[ldi].vert, rdi) {
            rdi = arr.pool[arr.sym(rdi)].rot.expect("tangent rot");
        } else {
            break;
        }
    }

    let arg = arr.pool[arr.sym(rdi)].next.expect("basel arg");
    let ebasel = arr.connect_separate_parts(arg, ldi);
    let mut basel = arr.edges[ebasel].symedges[0];
    let mut basel_sym = arr.edges[ebasel].symedges[1];
    if arr.pool[ldi].vert == arr.pool[ldo].vert {
        ldo = basel_sym;
    }
    if arr.pool[rdi].vert == arr.pool[rdo].vert {
        rdo = basel;
    }

    /* Merge loop. */
    loop {
        let mut lcand = arr.pool[basel_sym].rot.expect("lcand");
        let mut rcand = arr.pool[basel_sym].next.expect("rcand");
        if dc_tri_valid(arr, lcand, basel, basel_sym) {
            loop {
                let a = arr.pool[basel_sym].vert;
                let b = arr.pool[basel].vert;
                let c = arr.pool[arr.pool[lcand].next.expect("lc next")].vert;
                let d = arr.pool[arr.pool[arr.pool[lcand]
                    .rot
                    .expect("lc rot")]
                .next
                .expect("lc rot next")]
                .vert;
                if incircle(arr.verts[a].co, arr.verts[b].co, arr.verts[c].co, arr.verts[d].co) <= 0
                {
                    break;
                }
                let t = arr.pool[lcand].rot.expect("lc t");
                let todel = arr.sym(lcand);
                arr.delete_edge(todel);
                lcand = t;
            }
        }
        if dc_tri_valid(arr, rcand, basel, basel_sym) {
            loop {
                let a = arr.pool[basel_sym].vert;
                let b = arr.pool[basel].vert;
                let c = arr.pool[arr.pool[rcand].next.expect("rc next")].vert;
                let dse = arr.sym(rcand);
                let d = arr.pool[arr.pool[arr.pool[dse].next.expect("rc sym next")]
                    .next
                    .expect("rc sym next next")]
                .vert;
                if incircle(arr.verts[a].co, arr.verts[b].co, arr.verts[c].co, arr.verts[d].co) <= 0
                {
                    break;
                }
                let t = arr.pool[arr.sym(rcand)].next.expect("rc t");
                arr.delete_edge(rcand);
                rcand = t;
            }
        }
        let valid_lcand = dc_tri_valid(arr, lcand, basel, basel_sym);
        let valid_rcand = dc_tri_valid(arr, rcand, basel, basel_sym);
        if !valid_lcand && !valid_rcand {
            break;
        }
        let choose_r = if !valid_lcand {
            true
        } else if valid_rcand {
            let a = arr.pool[arr.pool[lcand].next.expect("ch next")].vert;
            let b = arr.pool[lcand].vert;
            let c = arr.pool[rcand].vert;
            let d = arr.pool[arr.pool[rcand].next.expect("ch rc next")].vert;
            incircle(arr.verts[a].co, arr.verts[b].co, arr.verts[c].co, arr.verts[d].co) > 0
        } else {
            false
        };
        let ebasel = if choose_r {
            let s2 = arr.pool[rcand].next.expect("connect rcand next");
            arr.add_diagonal(s2, basel_sym)
        } else {
            let s1 = arr.sym(lcand);
            let s2 = arr.pool[basel_sym].next.expect("connect basel next");
            arr.add_diagonal(s2, s1)
        };
        basel = arr.edges[ebasel].symedges[0];
        basel_sym = arr.edges[ebasel].symedges[1];
    }
    (Some(ldo), Some(rdo))
}

fn dc_triangulate(arr: &mut Arrangement, sites_in: &[SiteInfo]) {
    let mut sites: Vec<SiteInfo> = sites_in.to_vec();
    let mut i = 0usize;
    let mut j = 0usize;
    let nsites = sites.len();
    while j < nsites {
        sites[i] = sites[j];
        j += 1;
        if sites[i].v_merge_to(arr) < 0 {
            i += 1;
        }
    }
    let n = i;
    if n == 0 {
        return;
    }
    let _ = dc_tri(arr, &sites, 0, n);
}

impl SiteInfo {
    fn v_merge_to(&self, arr: &Arrangement) -> i32 {
        arr.verts[self.v].merge_to_index
    }
}

fn initial_triangulation(arr: &mut Arrangement) {
    let n = arr.verts.len();
    if n <= 1 {
        return;
    }
    let mut sites: Vec<SiteInfo> = (0..n)
        .map(|i| SiteInfo { v: i, orig_index: i })
        .collect();
    sites.sort_by(|a, b| {
        let ca = arr.verts[a.v].co;
        let cb = arr.verts[b.v].co;
        if ca[0] < cb[0] {
            return std::cmp::Ordering::Less;
        }
        if ca[0] > cb[0] {
            return std::cmp::Ordering::Greater;
        }
        if ca[1] < cb[1] {
            return std::cmp::Ordering::Less;
        }
        if ca[1] > cb[1] {
            return std::cmp::Ordering::Greater;
        }
        a.orig_index.cmp(&b.orig_index)
    });
    /* find_site_merges */
    {
        let ns = sites.len();
        let mut i = 0usize;
        while i + 1 < ns {
            let mut j = i + 1;
            while j < ns && arr.verts[sites[j].v].co == arr.verts[sites[i].v].co {
                let target = sites[i].orig_index;
                let vj = sites[j].v;
                arr.verts[vj].merge_to_index = target as i32;
                j += 1;
            }
            if j - i > 1 {
                i = j - 1;
            }
            i += 1;
        }
    }
    dc_triangulate(arr, &sites);
}

fn tri_orient(arr: &Arrangement, t: Se) -> i32 {
    let a = arr.pool[t].vert;
    let b = arr.pool[arr.pool[t].next.expect("tri_orient n1")].vert;
    let c = arr.pool[arr.pool[arr.pool[t].next.expect("tri_orient n1")]
        .next
        .expect("tri_orient n2")]
    .vert;
    orient2d(arr.verts[a].co, arr.verts[b].co, arr.verts[c].co)
}

fn re_delaunay_triangulate(arr: &mut Arrangement, se: Se) {
    if arr.pool[se].face == arr.outer_face || arr.pool[arr.sym(se)].face == arr.outer_face {
        return;
    }
    let mut count = 1usize;
    let mut ss = arr.pool[se].next.expect("redel next");
    while ss != se {
        count += 1;
        ss = arr.pool[ss].next.expect("redel next");
    }
    if count <= 3 {
        return;
    }
    let first = arr.pool[arr.pool[se].next.expect("redel n")].next.expect("redel nn");
    let a = arr.pool[se].vert;
    let b = arr.pool[arr.pool[se].next.expect("redel n")].vert;
    let mut c = arr.pool[first].vert;
    let mut cse = first;
    let mut ss = arr.pool[first].next.expect("redel walk");
    while ss != se {
        let v = arr.pool[ss].vert;
        if incircle(arr.verts[a].co, arr.verts[b].co, arr.verts[c].co, arr.verts[v].co) > 0 {
            c = v;
            cse = ss;
        }
        ss = arr.pool[ss].next.expect("redel walk");
    }
    let mut ebc = None;
    let mut eca = None;
    if !exists_edge(arr, b, c) {
        let s1 = arr.pool[se].next.expect("redel diag1");
        ebc = Some(arr.add_diagonal(s1, cse));
    }
    if !exists_edge(arr, c, a) {
        eca = Some(arr.add_diagonal(cse, se));
    }
    if let Some(e) = ebc {
        let s = arr.edges[e].symedges[1];
        re_delaunay_triangulate(arr, s);
    }
    if let Some(e) = eca {
        let s = arr.edges[e].symedges[1];
        re_delaunay_triangulate(arr, s);
    }
}

/* ------------------------------------------------------------------ */
/* Constraint insertion.                                               */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy, Default)]
struct CrossData {
    lambda: f64,
    vert: Option<usize>,
    inn: Option<Se>,
    out: Option<Se>,
}

fn fill_crossdata_for_through_vert(
    arr: &Arrangement,
    v: usize,
    cd_out: Option<Se>,
    crossings: &mut [CrossData],
    cur: usize,
    next: usize,
) {
    crossings[next].lambda = 0.0;
    crossings[next].vert = Some(v);
    crossings[next].inn = None;
    crossings[next].out = None;
    if crossings[cur].lambda == 0.0 {
        crossings[cur].out = cd_out;
    } else {
        let mut se = arr.sym(crossings[cur].inn.expect("through_vert in"));
        if arr.pool[se].vert != v {
            se = arr.pool[se].next.expect("through_vert n1");
            if arr.pool[se].vert != v {
                se = arr.pool[se].next.expect("through_vert n2");
            }
        }
        debug_assert_eq!(arr.pool[se].vert, v);
        crossings[next].inn = Some(se);
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_crossdata_for_intersect(
    arr: &Arrangement,
    curco: [f64; 2],
    v2: usize,
    t: Se,
    crossings: &mut [CrossData],
    cur: usize,
    next: usize,
    epsilon: f64,
) {
    let va = arr.pool[t].vert;
    let vb = arr.pool[arr.pool[t].next.expect("isect n1")].vert;
    let se_vcvb = arr.sym(arr.pool[t].next.expect("isect n1"));
    let se_vcva = arr.pool[arr.pool[t].next.expect("isect n1")]
        .next
        .expect("isect n2");
    let isect = isect_seg_seg(
        arr.verts[va].co,
        arr.verts[vb].co,
        curco,
        arr.verts[v2].co,
    );
    let lambda = isect.lambda;
    match isect.kind {
        IsectKind::Cross => {
            let len_ab = distance(arr.verts[va].co, arr.verts[vb].co);
            if lambda * len_ab <= epsilon {
                fill_crossdata_for_through_vert(arr, va, Some(se_vcva), crossings, cur, next);
            } else if (1.0 - lambda) * len_ab <= epsilon {
                fill_crossdata_for_through_vert(arr, vb, Some(se_vcvb), crossings, cur, next);
            } else {
                crossings[next] = CrossData {
                    lambda,
                    vert: None,
                    inn: Some(t),
                    out: None,
                };
                if crossings[cur].lambda == 0.0 {
                    crossings[cur].out = Some(se_vcva);
                }
            }
        }
        IsectKind::Exact => {
            if lambda == 0.0 {
                fill_crossdata_for_through_vert(arr, va, Some(se_vcva), crossings, cur, next);
            } else if lambda == 1.0 {
                fill_crossdata_for_through_vert(arr, vb, Some(se_vcvb), crossings, cur, next);
            } else {
                crossings[next] = CrossData {
                    lambda,
                    vert: None,
                    inn: Some(t),
                    out: None,
                };
                if crossings[cur].lambda == 0.0 {
                    crossings[cur].out = Some(se_vcva);
                }
            }
        }
        IsectKind::None => {
            if lambda <= 0.5 {
                fill_crossdata_for_through_vert(arr, va, Some(se_vcva), crossings, cur, next);
            } else {
                fill_crossdata_for_through_vert(arr, vb, Some(se_vcvb), crossings, cur, next);
            }
        }
        IsectKind::Colinear => {
            if distance_squared(arr.verts[va].co, arr.verts[v2].co)
                <= distance_squared(arr.verts[vb].co, arr.verts[v2].co)
            {
                fill_crossdata_for_through_vert(arr, va, Some(se_vcva), crossings, cur, next);
            } else {
                fill_crossdata_for_through_vert(arr, vb, Some(se_vcvb), crossings, cur, next);
            }
        }
    }
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    distance_squared(a, b).sqrt()
}

fn get_next_crossing_from_vert(
    st: &State,
    crossings: &mut [CrossData],
    cur: usize,
    next: usize,
    v2: usize,
) -> bool {
    let arr = &st.arr;
    let vcur = crossings[cur].vert.expect("from_vert vert");
    let tstart = arr.verts[vcur].symedge.expect("from_vert symedge");
    let mut t = tstart;
    loop {
        debug_assert!(
            !(arr.pool[t].face != arr.outer_face && tri_orient(arr, t) < 0),
            "negative triangle in crossing walk"
        );
        let va = arr.pool[arr.pool[t].next.expect("fv n1")].vert;
        let vb = arr.pool[arr.pool[arr.pool[t].next.expect("fv n1")]
            .next
            .expect("fv n2")]
        .vert;
        let orient1 = orient2d(arr.verts[t_v(arr, t)].co, arr.verts[va].co, arr.verts[v2].co);
        if orient1 == 0 && in_line(arr.verts[vcur].co, arr.verts[va].co, arr.verts[v2].co) {
            fill_crossdata_for_through_vert(arr, va, Some(t), crossings, cur, next);
            return true;
        }
        if arr.pool[t].face != arr.outer_face {
            let orient2 = orient2d(arr.verts[vcur].co, arr.verts[vb].co, arr.verts[v2].co);
            if orient1 > 0 && orient2 < 0 {
                let tt = arr.pool[t].next.expect("fv isect");
                fill_crossdata_for_intersect(
                    arr,
                    arr.verts[vcur].co,
                    v2,
                    tt,
                    crossings,
                    cur,
                    next,
                    st.epsilon,
                );
                return true;
            }
        }
        t = arr.pool[t].rot.expect("fv rot");
        if t == tstart {
            return false;
        }
    }
}

fn t_v(arr: &Arrangement, t: Se) -> usize {
    arr.pool[t].vert
}

fn get_next_crossing_from_edge(
    arr: &Arrangement,
    crossings: &mut [CrossData],
    cur: usize,
    next: usize,
    v2: usize,
    epsilon: f64,
) {
    let cd_in = crossings[cur].inn.expect("from_edge in");
    let va = arr.pool[cd_in].vert;
    let vb = arr.pool[arr.pool[cd_in].next.expect("fe n1")].vert;
    let curco = interpolate(arr.verts[va].co, arr.verts[vb].co, crossings[cur].lambda);
    let se_ac = arr.pool[arr.sym(cd_in)].next.expect("fe sym next");
    let vc = arr.pool[arr.pool[se_ac].next.expect("fe ac next")].vert;
    let orient = orient2d(curco, arr.verts[v2].co, arr.verts[vc].co);
    if orient < 0 {
        let t = arr.pool[se_ac].next.expect("fe t1");
        fill_crossdata_for_intersect(arr, curco, v2, t, crossings, cur, next, epsilon);
    } else if orient > 0 {
        fill_crossdata_for_intersect(arr, curco, v2, se_ac, crossings, cur, next, epsilon);
    } else {
        crossings[next] = CrossData {
            lambda: 0.0,
            vert: Some(vc),
            inn: Some(arr.pool[se_ac].next.expect("fe inn")),
            out: None,
        };
    }
}

/// Add a constrained edge between v1 and v2. If `want_edges`, returns the
/// CDT edges generated or found along the path, in order.
fn add_edge_constraint(
    st: &mut State,
    v1: usize,
    v2: usize,
    input_id: i32,
    want_edges: bool,
) -> Option<Vec<usize>> {
    let mut edge_list: Vec<usize> = Vec::new();
    if v1 == v2 {
        return None;
    }
    if let Some(t) = find_symedge_between_verts(&st.arr, v1, v2) {
        let e = st.arr.pool[t].edge;
        st.arr.edges[e].input_ids.insert(input_id);
        if want_edges {
            edge_list.push(e);
            return Some(edge_list);
        }
        return None;
    }

    st.visit_count += 1;
    let visit = st.visit_count;
    let mut crossings: Vec<CrossData> = vec![CrossData {
        lambda: 0.0,
        vert: Some(v1),
        inn: None,
        out: None,
    }];
    loop {
        let n = crossings.len();
        if n > 0 && crossings[n - 1].vert == Some(v2) {
            break;
        }
        crossings.push(CrossData::default());
        let cur = n - 1;
        let next = n;
        let ok = if crossings[cur].lambda == 0.0 {
            get_next_crossing_from_vert(st, &mut crossings, cur, next, v2)
        } else {
            get_next_crossing_from_edge(&st.arr, &mut crossings, cur, next, v2, st.epsilon);
            true
        };
        const UNREASONABLY_LARGE: usize = 100000;
        if !ok || crossings.len() == UNREASONABLY_LARGE {
            debug_assert!(false, "crossing walk failed");
            return None;
        }
        if crossings[next].lambda == 0.0 {
            let v = crossings[next].vert.expect("crossing vert");
            if st.arr.verts[v].visit_index == visit {
                debug_assert!(false, "crossing walk revisited a vertex");
                return None;
            }
            st.arr.verts[v].visit_index = visit;
        }
    }

    /* Post-process crossings: mark some as deleted (lambda = -1). */
    let ncrossings = crossings.len();
    for i in 2..ncrossings {
        if crossings[i].lambda == 0.0 {
            let v = crossings[i].vert.expect("pp vert");
            let mut j = i - 1;
            while j > 0 {
                let cd_prev = crossings[j];
                let stop = (cd_prev.lambda == 0.0 && cd_prev.vert != Some(v))
                    || (cd_prev.lambda != 0.0
                        && st.arr.pool[cd_prev.inn.expect("pp in")].vert != v
                        && st.arr.pool[st.arr.pool[cd_prev.inn.expect("pp in")]
                            .next
                            .expect("pp in next")]
                        .vert
                            != v);
                if stop {
                    break;
                }
                crossings[j].lambda = -1.0;
                j -= 1;
            }
            if j < i - 1 {
                if crossings[j].lambda == 0.0 {
                    let pv = crossings[j].vert.expect("pp prev vert");
                    let se = find_symedge_between_verts(&st.arr, pv, v)?;
                    crossings[j].out = Some(se);
                    crossings[i].inn = None;
                } else {
                    let f = st.arr.pool[st.arr.sym(crossings[j].inn.expect("pp prev in"))].face;
                    let se = find_symedge_with_face(&st.arr, v, f)?;
                    crossings[i].inn = Some(se);
                }
            }
        }
    }

    /* Insert intersection points on constrained edges. */
    for cd in crossings.iter_mut() {
        if cd.lambda != 0.0 && cd.lambda != -1.0 {
            let ein = st.arr.pool[cd.inn.expect("split in")].edge;
            if is_constrained_edge(&st.arr, ein) {
                let e = st.arr.split_edge(cd.inn.expect("split in"), cd.lambda);
                cd.vert = Some(st.arr.pool[st.arr.edges[e].symedges[0]].vert);
            }
        }
    }

    /* Remove crossed, non-intersected edges. */
    for cd in &crossings {
        if cd.lambda != 0.0 && cd.lambda != -1.0 {
            let ein = st.arr.pool[cd.inn.expect("remove in")].edge;
            if !is_constrained_edge(&st.arr, ein) {
                let inn = cd.inn.expect("remove in");
                st.arr.delete_edge(inn);
            }
        }
    }

    /* Insert segments for v1 -> v2. */
    let mut tstart = crossings[0].out;
    for i in 1..ncrossings {
        let cd = crossings[i];
        if cd.lambda == -1.0 {
            continue;
        }
        let mut t: Option<Se> = None;
        let mut tnext: Option<Se> = None;
        let mut edge: Option<usize> = None;
        if cd.lambda != 0.0 {
            let ein = st.arr.pool[cd.inn.expect("ins in")].edge;
            if is_constrained_edge(&st.arr, ein) {
                let tv = cd.vert.expect("ins vert").to_owned();
                let tsym = st.arr.verts[tv].symedge.expect("ins symedge");
                t = Some(tsym);
                tnext = Some(st.arr.pool[st.arr.sym(tsym)].next.expect("ins tnext"));
            }
        } else {
            t = cd.inn;
            tnext = cd.out;
            if t.is_none() {
                let mut j = i - 1;
                loop {
                    if crossings[j].lambda != -1.0 || j == 0 {
                        break;
                    }
                    j -= 1;
                }
                let cd_prev = crossings[j];
                debug_assert_eq!(cd_prev.lambda, 0.0);
                let out = cd_prev.out.expect("ins prev out");
                debug_assert_eq!(
                    st.arr.pool[st.arr.pool[out].next.expect("ins out next")].vert,
                    cd.vert.expect("ins vert")
                );
                let e = st.arr.pool[out].edge;
                st.arr.edges[e].input_ids.insert(input_id);
                if want_edges {
                    edge_list.push(e);
                }
                edge = Some(e);
            }
        }
        if let Some(tt) = t {
            let ts = tstart.expect("ins tstart");
            let e = if st.arr.pool[st.arr.pool[ts].next.expect("ins ts next")].vert
                == st.arr.pool[tt].vert
            {
                st.arr.pool[ts].edge
            } else {
                st.arr.add_diagonal(ts, tt)
            };
            st.arr.edges[e].input_ids.insert(input_id);
            if want_edges {
                edge_list.push(e);
            }
            let s0 = st.arr.edges[e].symedges[0];
            let s1 = st.arr.edges[e].symedges[1];
            re_delaunay_triangulate(&mut st.arr, s0);
            re_delaunay_triangulate(&mut st.arr, s1);
            edge = Some(e);
        }
        let _ = edge;
        if i < ncrossings - 1 && tnext.is_some() {
            tstart = tnext;
        }
    }

    if want_edges && !edge_list.is_empty() {
        Some(edge_list)
    } else {
        None
    }
}

fn add_edge_constraints(st: &mut State, edges: &[(u32, u32)], nv: usize) {
    for (i, &(iv1, iv2)) in edges.iter().enumerate() {
        if iv1 as usize >= nv || iv2 as usize >= nv {
            continue;
        }
        let v1 = st.arr.get_vert_resolve_merge(iv1 as usize);
        let v2 = st.arr.get_vert_resolve_merge(iv2 as usize);
        let id = if st.need_ids { i as i32 } else { 0 };
        add_edge_constraint(st, v1, v2, id, false);
    }
    st.face_edge_offset = edges.len() as i32;
}

fn id_range_in_list(id_list: &BTreeSet<i32>, range_start: i32, range_end: i32) -> bool {
    id_list
        .iter()
        .any(|&id| id >= range_start && id <= range_end)
}

fn add_face_ids(
    st: &mut State,
    face_symedge: Se,
    face_id: i32,
    fedge_start: i32,
    fedge_end: i32,
) {
    st.visit_count += 1;
    let visit = st.visit_count;
    let mut stack: Vec<Se> = vec![face_symedge];
    while let Some(se) = stack.pop() {
        let face = st.arr.pool[se].face;
        if st.arr.faces[face].visit_index == visit {
            continue;
        }
        st.arr.faces[face].visit_index = visit;
        st.arr.faces[face].input_ids.insert(face_id);
        let se_start = se;
        let mut cur = st.arr.pool[se_start].next.expect("face_ids next");
        while cur != se_start {
            let e = st.arr.pool[cur].edge;
            if !id_range_in_list(&st.arr.edges[e].input_ids, fedge_start, fedge_end) {
                let se_sym = st.arr.sym(cur);
                let face_other = st.arr.pool[se_sym].face;
                if st.arr.faces[face_other].visit_index != visit {
                    stack.push(se_sym);
                }
            }
            cur = st.arr.pool[cur].next.expect("face_ids next");
        }
    }
}

fn power_of_10_greater_equal_to(x: i32) -> i32 {
    if x <= 0 {
        return 1;
    }
    let mut ans = 1i32;
    while ans < x {
        ans *= 10;
    }
    ans
}

/// Returns the number of face edges added (the C++ `faces_added` count,
/// incremented per face edge).
fn add_face_constraints(
    st: &mut State,
    faces: &[Vec<u32>],
    nv: usize,
    output_type: CdtOutputType,
) -> i32 {
    let maxflen = faces.iter().map(|f| f.len()).max().unwrap_or(0) as i32;
    st.face_edge_offset =
        power_of_10_greater_equal_to(std::cmp::max(maxflen, st.face_edge_offset));
    let mut faces_added = 0i32;
    let mut face_symedge0: Option<Se> = None;
    for (f, face) in faces.iter().enumerate() {
        if face.len() <= 2 {
            continue;
        }
        let fedge_start = (f as i32 + 1) * st.face_edge_offset;
        for (i, &iv1_raw) in face.iter().enumerate() {
            let face_edge_id = fedge_start + i as i32;
            let iv1 = iv1_raw as usize;
            let iv2 = face[(i + 1) % face.len()] as usize;
            if iv1 >= nv || iv2 >= nv {
                continue;
            }
            faces_added += 1;
            let v1 = st.arr.get_vert_resolve_merge(iv1);
            let v2 = st.arr.get_vert_resolve_merge(iv2);
            let id = if st.need_ids { face_edge_id } else { 0 };
            let edge_list = add_edge_constraint(st, v1, v2, id, true);
            if let Some(list) = edge_list {
                let face_edge = list[0];
                let mut fse = st.arr.edges[face_edge].symedges[0];
                if st.arr.pool[fse].vert != v1 {
                    fse = st.arr.edges[face_edge].symedges[1];
                    debug_assert_eq!(st.arr.pool[fse].vert, v1);
                }
                face_symedge0 = Some(fse);
            }
        }
        let fedge_end = fedge_start + face.len() as i32 - 1;
        if let Some(fse) = face_symedge0 {
            let id = if st.need_ids { f as i32 } else { 0 };
            add_face_ids(st, fse, id, fedge_start, fedge_end);
            if st.need_ids
                || matches!(
                    output_type,
                    CdtOutputType::ConstraintsValidBmesh
                        | CdtOutputType::ConstraintsValidBmeshWithHoles
                )
            {
                add_face_ids(st, fse, f as i32, fedge_start, fedge_end);
            }
        }
    }
    faces_added
}

/* ------------------------------------------------------------------ */
/* Output preparation.                                                 */
/* ------------------------------------------------------------------ */

fn dissolve_symedge(st: &mut State, se_in: Se) {
    let mut se = se_in;
    let mut symse = st.arr.sym(se);
    if st.arr.pool[symse].face == st.arr.outer_face {
        se = symse;
        symse = st.arr.sym(se);
    }
    let outer = st.arr.outer_face;
    if st.arr.faces[outer].symedge == Some(se) || st.arr.faces[outer].symedge == Some(symse) {
        let nn = st.arr.pool[st.arr.pool[se].next.expect("dissolve nn1")]
            .next
            .expect("dissolve nn2");
        if nn == se {
            st.arr.faces[outer].symedge = None;
        } else {
            st.arr.faces[outer].symedge = Some(nn);
        }
    } else {
        let f1 = st.arr.pool[se].face;
        if st.arr.faces[f1].symedge == Some(se) {
            let n = st.arr.pool[se].next.expect("dissolve n1");
            st.arr.faces[f1].symedge = Some(n);
        }
        let f2 = st.arr.pool[symse].face;
        if st.arr.faces[f2].symedge == Some(symse) {
            let n = st.arr.pool[symse].next.expect("dissolve n2");
            st.arr.faces[f2].symedge = Some(n);
        }
    }
    st.arr.delete_edge(se);
}

fn remove_non_constraint_edges(st: &mut State) {
    for e in 0..st.arr.edges.len() {
        if !is_deleted_edge(&st.arr, e) && !is_constrained_edge(&st.arr, e) {
            let se = st.arr.edges[e].symedges[0];
            dissolve_symedge(st, se);
        }
    }
}

fn remove_non_constraint_edges_leave_valid_bmesh(st: &mut State) {
    if st.arr.edges.is_empty() {
        return;
    }
    let mut dissolvable: Vec<(f64, usize)> = Vec::new();
    for e in 0..st.arr.edges.len() {
        if !is_deleted_edge(&st.arr, e) && !is_constrained_edge(&st.arr, e) {
            let co1 = st.arr.verts[st.arr.pool[st.arr.edges[e].symedges[0]].vert].co;
            let co2 = st.arr.verts[st.arr.pool[st.arr.edges[e].symedges[1]].vert].co;
            dissolvable.push((distance_squared(co1, co2), e));
        }
    }
    /* The C++ sorts ascending by length squared with std::sort. */
    dissolvable.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for &(_, e) in &dissolvable {
        let se = st.arr.edges[e].symedges[0];
        let mut dissolve = true;
        let fleft = st.arr.pool[se].face;
        let fright = st.arr.pool[st.arr.sym(se)].face;
        if fleft != st.arr.outer_face
            && fright != st.arr.outer_face
            && (!st.arr.faces[fleft].input_ids.is_empty()
                || !st.arr.faces[fright].input_ids.is_empty())
        {
            let mut se2 = st.arr.pool[se].next.expect("bmesh next");
            while dissolve && se2 != se {
                let cond1 = st.arr.pool[st.arr.sym(se2)].face == fright;
                let v2 = st.arr.pool[se2].vert;
                let nextv = st.arr.pool[se].next.expect("bmesh se next");
                let cond2 = v2 != st.arr.pool[nextv].vert && vert_touches_face(&st.arr, v2, fright);
                if cond1 || cond2 {
                    dissolve = false;
                }
                se2 = st.arr.pool[se2].next.expect("bmesh next");
            }
        }
        if dissolve {
            dissolve_symedge(st, se);
        }
    }
}

fn remove_outer_edges_until_constraints(st: &mut State) {
    st.visit_count += 1;
    let visit = st.visit_count;
    let outer = st.arr.outer_face;
    st.arr.faces[outer].visit_index = visit;
    let mut fstack: Vec<usize> = Vec::new();
    let se_start = st.arr.faces[outer].symedge.expect("outer symedge");
    let mut se = se_start;
    loop {
        if !is_constrained_edge(&st.arr, st.arr.pool[se].edge) {
            let fsym = st.arr.pool[st.arr.sym(se)].face;
            if st.arr.faces[fsym].visit_index != visit {
                fstack.push(fsym);
            }
        }
        se = st.arr.pool[se].next.expect("outer walk");
        if se == se_start {
            break;
        }
    }
    while let Some(f) = fstack.pop() {
        if st.arr.faces[f].visit_index == visit {
            continue;
        }
        debug_assert_ne!(f, st.arr.outer_face);
        st.arr.faces[f].visit_index = visit;
        let mut to_dissolve: Vec<Se> = Vec::new();
        let fse_start = st.arr.faces[f].symedge.expect("face symedge");
        let mut cur = fse_start;
        loop {
            if !is_constrained_edge(&st.arr, st.arr.pool[cur].edge) {
                let fsym = st.arr.pool[st.arr.sym(cur)].face;
                if st.arr.faces[fsym].visit_index != visit {
                    fstack.push(fsym);
                } else {
                    to_dissolve.insert(0, cur); /* BLI_linklist_prepend. */
                }
            }
            cur = st.arr.pool[cur].next.expect("face walk");
            if cur == fse_start {
                break;
            }
        }
        for s in to_dissolve {
            if st.arr.pool[s].next.is_some() {
                dissolve_symedge(st, s);
            }
        }
    }
}

fn remove_faces_in_holes(st: &mut State) {
    for i in 0..st.arr.faces.len() {
        if !st.arr.faces[i].deleted && st.arr.faces[i].hole {
            st.arr.faces[i].deleted = true;
            let se0 = st.arr.faces[i].symedge.expect("hole symedge");
            let mut se = se0;
            loop {
                let se_next = st.arr.pool[se].next;
                let e = st.arr.pool[se].edge;
                if !is_constrained_edge(&st.arr, e) {
                    st.arr.pool[se].next = None;
                }
                match se_next {
                    Some(n) => se = n,
                    None => break,
                }
                if se == se0 {
                    break;
                }
            }
        }
    }
}

fn detect_holes(st: &mut State) {
    let nfaces = st.arr.faces.len();
    for f in st.arr.faces.iter_mut() {
        f.visit_index = -1;
    }
    let outer = st.arr.outer_face;
    st.arr.faces[outer].visit_index = -2;
    let mut region_rep_face: Vec<usize> = Vec::new();
    let mut cur_region: i32 = -1;
    for i in 0..nfaces {
        if !st.arr.faces[i].deleted
            && st.arr.faces[i].symedge.is_some()
            && st.arr.faces[i].visit_index == -1
        {
            let mut fstack: Vec<usize> = vec![i];
            cur_region += 1;
            region_rep_face.push(i);
            while let Some(f) = fstack.pop() {
                if st.arr.faces[f].visit_index != -1 {
                    continue;
                }
                st.arr.faces[f].visit_index = cur_region;
                let se_start = st.arr.faces[f].symedge.expect("region symedge");
                let mut se = se_start;
                loop {
                    let e = st.arr.pool[se].edge;
                    if !is_constrained_edge(&st.arr, e) {
                        let fsym = st.arr.pool[st.arr.sym(se)].face;
                        if !st.arr.faces[fsym].deleted && st.arr.faces[fsym].visit_index == -1 {
                            fstack.push(fsym);
                        }
                    }
                    se = st.arr.pool[se].next.expect("region walk");
                    if se == se_start {
                        break;
                    }
                }
            }
        }
    }
    st.visit_count = cur_region + 1;

    let ray_end = [123456.0f64, 654321.0];
    for &f in &region_rep_face.clone() {
        let se = st.arr.faces[f].symedge.expect("hole rep symedge");
        let p0 = st.arr.verts[st.arr.pool[se].vert].co;
        let p1 = st.arr.verts[st.arr.pool[st.arr.pool[se].next.expect("h n1")].vert].co;
        let p2 = st.arr.verts[st.arr.pool[st.arr.pool[st.arr.pool[se].next.expect("h n1")]
            .next
            .expect("h n2")]
        .vert]
        .co;
        let mid = [
            (p0[0] + p1[0] + p2[0]) / 3.0,
            (p0[1] + p1[1] + p2[1]) / 3.0,
        ];
        let mut hits = 0i64;
        for e in 0..st.arr.edges.len() {
            if !is_deleted_edge(&st.arr, e) && is_constrained_edge(&st.arr, e) {
                let f0 = st.arr.pool[st.arr.edges[e].symedges[0]].face;
                let f1 = st.arr.pool[st.arr.edges[e].symedges[1]].face;
                if st.arr.faces[f0].visit_index == st.arr.faces[f1].visit_index {
                    continue;
                }
                let a = st.arr.verts[st.arr.pool[st.arr.edges[e].symedges[0]].vert].co;
                let b = st.arr.verts[st.arr.pool[st.arr.edges[e].symedges[1]].vert].co;
                let isect = isect_seg_seg(ray_end, mid, a, b);
                if isect.kind == IsectKind::Cross {
                    hits += 1;
                }
            }
        }
        st.arr.faces[f].hole = hits % 2 == 0;
    }
    for i in 0..nfaces {
        let region = st.arr.faces[i].visit_index;
        if region < 0 {
            continue;
        }
        let rep = region_rep_face[region as usize];
        let h = st.arr.faces[rep].hole;
        st.arr.faces[i].hole = h;
    }
}

fn prepare_cdt_for_output(st: &mut State, output_type: CdtOutputType) {
    if st.arr.edges.is_empty() {
        return;
    }
    for e in 0..st.arr.edges.len() {
        if !is_deleted_edge(&st.arr, e) {
            for k in 0..2 {
                let se = st.arr.edges[e].symedges[k];
                let f = st.arr.pool[se].face;
                if st.arr.faces[f].symedge.is_none() {
                    st.arr.faces[f].symedge = Some(se);
                }
            }
        }
    }
    let need_holes = matches!(
        output_type,
        CdtOutputType::InsideWithHoles | CdtOutputType::ConstraintsValidBmeshWithHoles
    );
    if need_holes {
        detect_holes(st);
    }
    match output_type {
        CdtOutputType::Full => {}
        CdtOutputType::Constraints => remove_non_constraint_edges(st),
        CdtOutputType::ConstraintsValidBmesh => {
            remove_non_constraint_edges_leave_valid_bmesh(st)
        }
        CdtOutputType::Inside => remove_outer_edges_until_constraints(st),
        CdtOutputType::InsideWithHoles => {
            remove_outer_edges_until_constraints(st);
            remove_faces_in_holes(st);
        }
        CdtOutputType::ConstraintsValidBmeshWithHoles => {
            remove_outer_edges_until_constraints(st);
            remove_non_constraint_edges_leave_valid_bmesh(st);
            remove_faces_in_holes(st);
        }
    }
}

/* ------------------------------------------------------------------ */
/* Public interface.                                                   */
/* ------------------------------------------------------------------ */

/// CDT output type, mirroring `CDT_output_type` in `BLI_delaunay_2d.hh`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CdtOutputType {
    Full,
    Inside,
    InsideWithHoles,
    Constraints,
    ConstraintsValidBmesh,
    ConstraintsValidBmeshWithHoles,
}

/// The CDT result: vertex positions, edges (pairs, in CDT array order)
/// and faces (rings, in CDT array order).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CdtResult {
    pub verts: Vec<[f64; 2]>,
    pub edges: Vec<[u32; 2]>,
    pub faces: Vec<Vec<u32>>,
}

fn get_cdt_output(st: &mut State, output_type: CdtOutputType) -> CdtResult {
    prepare_cdt_for_output(st, output_type);
    let mut result = CdtResult::default();
    let verts_size = st.arr.verts.len();
    let mut vert_to_output_map = vec![0i32; verts_size];
    let mut nv = 0i32;
    for v in &st.arr.verts {
        if v.merge_to_index == -1 {
            vert_to_output_map[v.index as usize] = nv;
            nv += 1;
        }
    }
    if nv <= 0 {
        return result;
    }
    if nv < verts_size as i32 {
        for i in 0..verts_size {
            let m = st.arr.verts[i].merge_to_index;
            if m != -1 {
                if st.need_ids && i < st.input_vert_num {
                    st.arr.verts[m as usize].input_ids.insert(i as i32);
                }
                vert_to_output_map[i] = vert_to_output_map[m as usize];
            }
        }
    }
    for v in &st.arr.verts {
        if v.merge_to_index == -1 {
            result.verts.push(v.co);
        }
    }
    for e in 0..st.arr.edges.len() {
        if !is_deleted_edge(&st.arr, e) {
            let vo1 = vert_to_output_map[st.arr.pool[st.arr.edges[e].symedges[0]].vert] as u32;
            let vo2 = vert_to_output_map[st.arr.pool[st.arr.edges[e].symedges[1]].vert] as u32;
            result.edges.push([vo1, vo2]);
        }
    }
    for f in 0..st.arr.faces.len() {
        if !st.arr.faces[f].deleted && f != st.arr.outer_face {
            let se0 = st.arr.faces[f].symedge.expect("output face symedge");
            let mut ring = Vec::new();
            let mut se = se0;
            loop {
                ring.push(vert_to_output_map[st.arr.pool[se].vert] as u32);
                se = st.arr.pool[se].next.expect("output face walk");
                if se == se0 {
                    break;
                }
            }
            result.faces.push(ring);
        }
    }
    result
}

/// Port of `delaunay_2d_calc` for the `double` instantiation with
/// `need_ids = false` and `epsilon = 0`, exactly as Fill Curve sets it
/// up. `points` are the input vertices; `edges` and `faces` are the
/// input constraints (Fill Curve passes one face per curve spline and
/// no explicit edges).
pub fn delaunay_2d_calc(
    points: &[[f64; 2]],
    edges: &[(u32, u32)],
    faces: &[Vec<u32>],
    output_type: CdtOutputType,
) -> CdtResult {
    let nv = points.len();
    let mut arr = Arrangement::default();
    arr.outer_face = arr.add_face();
    let mut st = State {
        arr,
        input_vert_num: nv,
        visit_count: 0,
        face_edge_offset: 0,
        epsilon: 0.0,
        need_ids: false,
    };
    for &p in points {
        st.arr.add_vert(p);
    }
    initial_triangulation(&mut st.arr);
    add_edge_constraints(&mut st, edges, nv);
    let mut output_type = output_type;
    let actual_nf = add_face_constraints(&mut st, faces, nv, output_type);
    if actual_nf == 0
        && !matches!(
            output_type,
            CdtOutputType::Full | CdtOutputType::Inside | CdtOutputType::Constraints
        )
    {
        output_type = CdtOutputType::Inside;
    }
    get_cdt_output(&mut st, output_type)
}


/// The CDT input ring for the Fill Curve stage of the solid chain.
///
/// The points arrive in weld (programme) order, but the curve that
/// Mesh to Curve hands to Fill Curve starts at the weld's last point:
/// on every captured fixture (n = 3..113, both windings, convex and
/// concave) Blender's fill vertex 0 is the weld's last point, with the
/// remaining points following in weld order. This rotation is part of
/// the measured input preparation, so it is applied here, before the
/// CDT runs — the CDT itself preserves input vertex order.
fn fill_curve_input(points: &[[f32; 2]]) -> Vec<[f64; 2]> {
    let n = points.len();
    (0..n)
        .map(|i| {
            let p = points[(i + n - 1) % n];
            [p[0] as f64, p[1] as f64]
        })
        .collect()
}

/// The Fill Curve (N-gons mode) kernel: fill one simple polygon ring
/// whose points are given in ring order, returning the mesh arrays
/// exactly as Blender's Fill Curve emits them (before the node's
/// `mesh_calc_edges` pass, which adds nothing for this input class:
/// every face edge is already in the CDT edge array).
///
/// `points` are the curve's evaluated positions after the solid
/// chain's weld, as `f32` pairs (the chain works in `f32` until Fill
/// Curve converts to `double`).
pub fn fill_curve_ngons(points: &[[f32; 2]]) -> CdtResult {
    let pts: Vec<[f64; 2]> = fill_curve_input(points);
    let face: Vec<u32> = (0..points.len() as u32).collect();
    delaunay_2d_calc(
        &pts,
        &[],
        &[face],
        CdtOutputType::ConstraintsValidBmeshWithHoles,
    )
}

/// The Fill Curve (Triangles mode) kernel, same input class.
pub fn fill_curve_triangles(points: &[[f32; 2]]) -> CdtResult {
    let pts: Vec<[f64; 2]> = fill_curve_input(points);
    let face: Vec<u32> = (0..points.len() as u32).collect();
    delaunay_2d_calc(&pts, &[], &[face], CdtOutputType::InsideWithHoles)
}
