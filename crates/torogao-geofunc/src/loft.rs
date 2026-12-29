//! The `gf.loft` resampling route: a port of the deployed runtime's
//! `words/cad_loft.py` (`loft_v1` -> `loft_core` -> `loft_mesh`), read
//! from the pristine deployed sources on the programme seat.
//!
//! Only the route the corpus exercises is ported: sections made of
//! straight line pieces (placed `gf.superellipse` polygons), matched
//! by OCC's ComputeOrigin (`compatible_wires` finds every junction
//! clearly not C1, so the polar method is never selected — a section
//! set that would select it panics, naming the gap), and the smooth
//! (CadQuery thru-sections) surface through 3+ sections. Refusals in
//! the source (ties at the sections' precision, size and twist caps)
//! are panics here, as elsewhere in the native evaluator.
//!
//! The port works in float64 throughout, like the source; the caller
//! casts the resulting vertex array to float32 (the island mesh is
//! built with `from_pydata`, which stores float32). Face order at
//! the island exit is the caller's concern (`query.canon_exit`).

use std::collections::HashMap;

const WELD: f64 = 2.0e-4;
const CONFUSION: f64 = 1e-7;
const ANGULAR: f64 = 1e-12;
const LOFT_TOL: f64 = 2.5e-5;
const MAX_DIV: i64 = 64;
const FLOAT_POS: f64 = 2e-6;
const PLANE_TOL: f64 = 1e-6;
const TIE_REL: f64 = 1e-9;
const PREC_REL: f64 = 4e-7;
const NA_AXIS: f64 = 1e-7;
const MAX_CELLS: i64 = 1 << 21;
const SMOOTH_EXACT_PREC: f64 = 3.0;
const SMOOTH_PRES3D: f64 = 1e-6;
const SMOOTH_CHOICE_REL: f64 = LOFT_TOL;
const SMOOTH_MAX_ROWS: i64 = 256;

type V3 = [f64; 3];

fn vadd(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn vsub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn vmul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn vdot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn vcross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn vnorm(a: V3) -> f64 {
    vdot(a, a).sqrt()
}

fn refuse(what: &str) -> ! {
    panic!("gf.loft refused ({what})")
}

// ------------------------------------------------------------- pieces

/// An OCC edge over a line curve: origin + unit direction, parameter
/// range [f, l], stored vertices (indices into the wire's vertex
/// list), orientation (+1 forward, -1 reversed).
#[derive(Clone, Debug)]
struct Piece {
    o: V3,
    d: V3,
    f: f64,
    l: f64,
    vf: usize,
    vl: usize,
    ori: i32,
}

impl Piece {
    fn first(&self) -> (usize, usize) {
        if self.ori > 0 {
            (self.vf, self.vl)
        } else {
            (self.vl, self.vf)
        }
    }
    fn reversed(&self) -> Piece {
        let mut p = self.clone();
        p.ori = -self.ori;
        p
    }
    fn param_at_fraction(&self, s: f64) -> f64 {
        if self.ori > 0 {
            self.f + s * (self.l - self.f)
        } else {
            self.l - s * (self.l - self.f)
        }
    }
    fn point(&self, s: f64) -> V3 {
        let t = self.param_at_fraction(s);
        vadd(self.o, vmul(self.d, t))
    }
    fn length(&self) -> f64 {
        self.l - self.f
    }
}

/// A closed wire: its vertices (in creation order) and its pieces.
#[derive(Clone, Debug)]
struct Wire {
    verts: Vec<V3>,
    pieces: Vec<Piece>,
}

/// `make_wire` over line piece descriptions `(a, b)` in order:
/// chain end to start (a piece may be listed reversed: it is
/// turned), then one vertex per junction.
fn make_wire(pieces: &[(V3, V3)]) -> Wire {
    let m = pieces.len();
    let ends: Vec<(V3, V3)> = pieces.to_vec();
    let mut order = vec![0usize];
    let mut flip = vec![false];
    let mut used = vec![false; m];
    used[0] = true;
    let mut cur = ends[0].1;
    for _ in 0..m - 1 {
        let mut found: Option<(usize, bool)> = None;
        for j in 0..m {
            if used[j] {
                continue;
            }
            if vnorm(vsub(ends[j].0, cur)) <= WELD {
                found = Some((j, false));
                break;
            }
            if vnorm(vsub(ends[j].1, cur)) <= WELD {
                found = Some((j, true));
                break;
            }
        }
        let (j, fl) = found.unwrap_or_else(|| refuse("open: section pieces do not chain"));
        order.push(j);
        flip.push(fl);
        used[j] = true;
        cur = if fl { ends[j].0 } else { ends[j].1 };
    }
    if vnorm(vsub(cur, ends[0].0)) > WELD {
        refuse("open: section loop is not closed");
    }
    let mut verts: Vec<V3> = Vec::with_capacity(m);
    for k in 0..m {
        let (j, fl) = (order[k], flip[k]);
        verts.push(if fl { ends[j].1 } else { ends[j].0 });
    }
    let mut out = Vec::with_capacity(m);
    for k in 0..m {
        let (va, vb) = (verts[k], verts[(k + 1) % m]);
        let len = vnorm(vsub(vb, va));
        if len <= CONFUSION {
            refuse("degenerate: a zero-length line piece");
        }
        out.push(Piece {
            o: va,
            d: vmul(vsub(vb, va), 1.0 / len),
            f: 0.0,
            l: len,
            vf: k,
            vl: (k + 1) % m,
            ori: 1,
        });
    }
    Wire { verts, pieces: out }
}

/// `wire_explore`: [(piece index, current vertex)] by connectivity
/// from the first piece's oriented first vertex.
fn wire_explore(w: &Wire) -> Vec<(usize, usize)> {
    let mut by_first: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, p) in w.pieces.iter().enumerate() {
        by_first.entry(p.first().0).or_default().push(i);
    }
    let mut out = Vec::new();
    let mut used = vec![false; w.pieces.len()];
    let mut cur = Some(0usize);
    while let Some(pi) = cur {
        if used[pi] {
            break;
        }
        used[pi] = true;
        let p = &w.pieces[pi];
        out.push((pi, p.first().0));
        let want = p.first().1;
        cur = by_first
            .get(&want)
            .and_then(|qs| qs.iter().copied().find(|&q| !used[q]));
    }
    out
}

/// `loop_points` (dense or not; line pieces contribute their start
/// point either way).
fn loop_points(w: &Wire) -> Vec<V3> {
    wire_explore(w)
        .iter()
        .map(|&(pi, _)| w.pieces[pi].point(0.0))
        .collect()
}

/// `newell_normal`: the unit Newell normal (fallback +Z).
fn newell_normal(pts: &[V3]) -> V3 {
    let n = pts.len();
    let mut acc = [0.0; 3];
    for i in 0..n {
        let (p, q) = (pts[i], pts[(i + 1) % n]);
        acc[0] += (p[1] - q[1]) * (p[2] + q[2]);
        acc[1] += (p[2] - q[2]) * (p[0] + q[0]);
        acc[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    let l = vnorm(acc);
    if l < 1e-300 {
        [0.0, 0.0, 1.0]
    } else {
        vmul(acc, 1.0 / l)
    }
}

/// `plane_of_wire`: (barycentre, unit normal); the barycentre is
/// the length-weighted centre of the pieces' midpoints.
fn plane_of_wire(w: &Wire) -> (V3, V3) {
    let (mut tot, mut acc) = (0.0, [0.0; 3]);
    for p in &w.pieces {
        let l = p.length();
        let cen = vmul(vadd(p.point(0.0), p.point(1.0)), 0.5);
        acc = vadd(acc, vmul(cen, l));
        tot += l;
    }
    let bary = vmul(acc, 1.0 / tot.max(1e-300));
    (bary, newell_normal(&loop_points(w)))
}

fn wire_bbox_diag(w: &Wire) -> f64 {
    let pts = loop_points(w);
    let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &pts {
        for a in 0..3 {
            mn[a] = mn[a].min(p[a]);
            mx[a] = mx[a].max(p[a]);
        }
    }
    vnorm(vsub(mx, mn))
}

// ------------------------------------------------------------- SecPrec

/// `SecPrec`: the precision the word knows each section to.
struct SecPrec {
    size: Vec<f64>,
    p_big: Vec<f64>,
    p: Vec<f64>,
    na: Vec<f64>,
}

impl SecPrec {
    fn new(wires: &[Wire]) -> SecPrec {
        let mut sp = SecPrec {
            size: Vec::new(),
            p_big: Vec::new(),
            p: Vec::new(),
            na: Vec::new(),
        };
        for w in wires {
            let size = wire_bbox_diag(w).max(1e-300);
            sp.size.push(size);
            let d = loop_points(w);
            let mut a = [0.0f64; 3];
            let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for p in &d {
                for k in 0..3 {
                    a[k] = a[k].max(p[k].abs());
                    mn[k] = mn[k].min(p[k]);
                    mx[k] = mx[k].max(p[k]);
                }
            }
            let ptp = [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]];
            let pi = PREC_REL * a.iter().copied().fold(1e-300f64, f64::max);
            let k = (0..3).min_by(|&x, &y| ptp[x].partial_cmp(&ptp[y]).unwrap()).unwrap();
            if ptp[k] <= pi {
                let keep_max = (0..3)
                    .filter(|&j| j != k)
                    .map(|j| a[j])
                    .fold(1e-300f64, f64::max);
                sp.p.push(PREC_REL * keep_max);
                sp.na.push(NA_AXIS + 2.0 * ptp[k] / size);
            } else {
                sp.p.push(pi);
                sp.na.push(2.0 * pi / size);
            }
            sp.p_big.push(pi);
        }
        sp
    }
}

// ------------------------------------------------------------- matching

/// `wire_continuity_c1` for line pieces at the section's precision:
/// Some(true) certainly C1, Some(false) certainly not, None in the
/// tie band.
fn wire_continuity_c1(w: &Wire, prec: f64) -> Option<bool> {
    let ex = wire_explore(w);
    if ex.len() == 1 {
        let p = &w.pieces[ex[0].0];
        if p.vf == p.vl {
            return Some(true);
        }
    }
    let mut amb = false;
    for j in 0..ex.len() {
        let p1 = &w.pieces[ex[j].0];
        let p2 = &w.pieces[ex[(j + 1) % ex.len()].0];
        let d1 = vmul(p1.d, p1.ori as f64);
        let d2 = vmul(p2.d, p2.ori as f64);
        let c = (vdot(d1, d2) / (vnorm(d1) * vnorm(d2))).clamp(-1.0, 1.0);
        let ang = c.acos();
        if prec <= 0.0 {
            if ang > ANGULAR.max(1e-9) {
                return Some(false);
            }
            continue;
        }
        let na = 2.0 * prec / p1.length().max(1e-300) + 2.0 * prec / p2.length().max(1e-300);
        let thr_a = ANGULAR.max(1e-9).max(2.0 * na);
        if ang > thr_a + na {
            return Some(false);
        }
        if ang > thr_a - na {
            amb = true;
        }
    }
    if amb {
        None
    } else {
        Some(true)
    }
}

/// `compute_origin`: re-order each section (start, direction) to
/// the previous one by the summed vertex distances, with the
/// source's tie refusal at the sections' precision.
fn compute_origin(wires: &[Wire], sp: &SecPrec) -> Vec<Vec<Piece>> {
    let n = wires.len();
    let base = wire_explore(&wires[0]);
    let mut prev_seq: Vec<V3> = base.iter().map(|&(_, v)| wires[0].verts[v]).collect();
    let mut prev_e: Vec<Piece> = base.iter().map(|&(pi, _)| wires[0].pieces[pi].clone()).collect();
    let length = prev_seq.len();
    let nbs: usize = if length <= 2 { 4 } else { 0 };
    let (pos0, nrm) = plane_of_wire(&wires[0]);
    let mut prev_bary = pos0;
    let mut out: Vec<Vec<Piece>> = vec![prev_e.clone()];
    for i in 1..n {
        let ex = wire_explore(&wires[i]);
        if ex.len() != length {
            refuse("compat: piece counts differ");
        }
        let (mut cur_bary, _) = plane_of_wire(&wires[i]);
        let avec = vsub(cur_bary, prev_bary);
        cur_bary = vsub(cur_bary, vmul(nrm, vdot(avec, nrm)));
        let offset = vsub(prev_bary, cur_bary);
        let sv: Vec<V3> = ex.iter().map(|&(_, v)| wires[i].verts[v]).collect();
        let se: Vec<Piece> = ex.iter().map(|&(pi, _)| wires[i].pieces[pi].clone()).collect();
        // samples(): interior-point terms, only for <= 2 pieces.
        let samples = |pe: &Piece, ce: &Piece, fwd: bool| -> f64 {
            if nbs == 0 {
                return 0.0;
            }
            let mut acc = 0.0;
            for k in 1..nbs {
                let frac = k as f64 / nbs as f64;
                let tp = if pe.ori > 0 {
                    pe.f + frac * (pe.l - pe.f)
                } else {
                    pe.f + (1.0 - frac) * (pe.l - pe.f)
                };
                let a = vadd(pe.o, vmul(pe.d, tp));
                let tc = if fwd {
                    if ce.ori > 0 {
                        ce.f + frac * (ce.l - ce.f)
                    } else {
                        ce.f + (1.0 - frac) * (ce.l - ce.f)
                    }
                } else {
                    if ce.ori > 0 {
                        ce.f + (1.0 - frac) * (ce.l - ce.f)
                    } else {
                        ce.f + frac * (ce.l - ce.f)
                    }
                };
                acc += vnorm(vsub(a, vadd(vadd(ce.o, vmul(ce.d, tc)), offset)));
            }
            acc
        };
        let mut best = (f64::INFINITY, 0usize, true);
        let mut sums: Vec<f64> = Vec::new();
        for j in 0..length {
            let mut s = 0.0;
            for m in 0..length {
                let k = (j + m) % length;
                s += vnorm(vsub(prev_seq[m], vadd(sv[k], offset)));
                s += samples(&prev_e[m], &se[k], true);
            }
            sums.push(s);
            if s < best.0 {
                best = (s, j, true);
            }
            let mut s = 0.0;
            for m in 0..length {
                let k = (j + length - m) % length;
                s += vnorm(vsub(prev_seq[m], vadd(sv[k], offset)));
                s += samples(&prev_e[m], &se[(k + length - 1) % length], false);
            }
            sums.push(s);
            if s < best.0 {
                best = (s, j, false);
            }
        }
        let (_, jmin, fwd) = best;
        if sums.len() > 1 {
            let mut sorted = sums.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let second = sorted[1];
            let nterms = (length * (1 + if nbs > 0 { nbs - 1 } else { 0 })) as f64;
            let margin = 2.0
                * nterms
                * (2.0 * (sp.p[i - 1] + sp.p[i]) + sp.p_big[i - 1] + sp.p_big[i]
                    + vnorm(avec) * sp.na[0]);
            if second - best.0 <= (TIE_REL * best.0.max(CONFUSION)).max(margin) {
                refuse("tie: ComputeOrigin start/direction choice");
            }
        }
        if fwd {
            let order: Vec<usize> = (0..length).map(|m| (jmin + m) % length).collect();
            let neww: Vec<Piece> = order.iter().map(|&k| se[k].clone()).collect();
            prev_seq = order.iter().map(|&k| sv[k]).collect();
            prev_e = neww.clone();
            out.push(neww);
        } else {
            let neww: Vec<Piece> = (0..length)
                .map(|m| se[(jmin + length - 1 - (m % length)) % length].reversed())
                .collect();
            prev_seq = (0..length).map(|m| sv[(jmin + length - (m % length)) % length]).collect();
            prev_e = neww.clone();
            out.push(neww);
        }
        prev_bary = cur_bary;
    }
    out
}

/// `compatible_wires`: equal piece counts everywhere -> C1 test ->
/// origin or polar. The polar method is not ported (no corpus
/// section set selects it); selecting it panics, naming the gap.
fn compatible_wires(wires: &[Wire], sp: &SecPrec) -> Vec<Vec<Piece>> {
    let counts: Vec<usize> = wires.iter().map(|w| w.pieces.len()).collect();
    if counts.iter().any(|&c| c != counts[0]) {
        panic!("gf.loft: polar wire matching is not ported (piece counts differ)");
    }
    let c1s: Vec<Option<bool>> = wires
        .iter()
        .enumerate()
        .map(|(i, w)| wire_continuity_c1(w, sp.p[i]))
        .collect();
    if c1s.contains(&Some(false)) {
        return compute_origin(wires, sp);
    }
    if c1s.iter().all(|c| *c == Some(true)) {
        panic!("gf.loft: polar wire matching is not ported (all sections C1)");
    }
    refuse("tie: wire continuity at the sections' precision");
}

/// `section_plane_check`.
fn section_plane_check(w: &Wire) {
    let p = loop_points(w);
    let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut mean = [0.0; 3];
    for q in &p {
        for a in 0..3 {
            mn[a] = mn[a].min(q[a]);
            mx[a] = mx[a].max(q[a]);
            mean[a] += q[a];
        }
    }
    let size = vnorm(vsub(mx, mn)).max(1e-12);
    mean = vmul(mean, 1.0 / p.len() as f64);
    let n = newell_normal(&p);
    let dev = p
        .iter()
        .map(|&q| vdot(vsub(q, mean), n).abs())
        .fold(0.0, f64::max);
    let absmax = p
        .iter()
        .flat_map(|q| q.iter().copied())
        .fold(0.0f64, |a, b| a.max(b.abs()));
    if dev > PLANE_TOL * size + FLOAT_POS * absmax {
        refuse("nonplanar section");
    }
}

/// `section_simple_check` (line pieces): no vertex lies on a piece
/// it does not bound.
fn section_simple_check(w: &Wire, prec: f64) {
    let n = w.pieces.len();
    if n < 2 {
        return;
    }
    if n == 2 {
        refuse("selfcross: a section loop of two line pieces");
    }
    let v: Vec<V3> = w.pieces.iter().map(|p| p.point(0.0)).collect();
    let d = loop_points(w);
    let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for q in &d {
        for a in 0..3 {
            mn[a] = mn[a].min(q[a]);
            mx[a] = mx[a].max(q[a]);
        }
    }
    let tol = CONFUSION
        .max(1e-7 * vnorm(vsub(mx, mn)))
        .max(6.0 * prec);
    for (k, piece) in w.pieces.iter().enumerate() {
        let (a, b) = (piece.point(0.0), piece.point(1.0));
        let ab = vsub(b, a);
        let denom = vdot(ab, ab);
        for (m, &q) in v.iter().enumerate() {
            if m == k || m == (k + 1) % n {
                continue;
            }
            let t = (vdot(vsub(q, a), ab) / denom).clamp(0.0, 1.0);
            if vnorm(vsub(q, vadd(a, vmul(ab, t)))) <= tol {
                refuse("selfcross: the section loop is not simple");
            }
        }
    }
}

/// `_segments_cross` over one projected ring.
fn segments_cross(ring: &[[f64; 2]]) -> bool {
    let n = ring.len();
    if n < 4 {
        return false;
    }
    for i in 0..n {
        let (p, q) = (ring[i], ring[(i + 1) % n]);
        let r = [q[0] - p[0], q[1] - p[1]];
        for j in 0..n {
            if j == i {
                continue;
            }
            let (a, b) = (ring[j], ring[(j + 1) % n]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let den = r[0] * d[1] - r[1] * d[0];
            if den == 0.0 {
                continue;
            }
            let w = [a[0] - p[0], a[1] - p[1]];
            let t = (w[0] * d[1] - w[1] * d[0]) / den;
            let u = (w[0] * r[1] - w[1] * r[0]) / den;
            if t > 1e-9 && t < 1.0 - 1e-9 && u > 1e-9 && u < 1.0 - 1e-9 {
                let adj = (j + n - i) % n == 1 || (i + n - j) % n == 1;
                if !adj {
                    return true;
                }
            }
        }
    }
    false
}

/// `_ring_self_crosses` for line pieces.
fn ring_self_crosses(sec: &[Piece]) -> bool {
    let p: Vec<V3> = sec.iter().map(|pc| pc.point(0.0)).collect();
    let nrm = newell_normal(&p);
    let refv = if nrm[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let mut u = vcross(nrm, refv);
    u = vmul(u, 1.0 / vnorm(u));
    let v = vcross(nrm, u);
    let q: Vec<[f64; 2]> = p.iter().map(|&x| [vdot(x, u), vdot(x, v)]).collect();
    let mut keep: Vec<[f64; 2]> = Vec::new();
    for (j, &x) in q.iter().enumerate() {
        if j == 0 || vnorm([x[0] - keep.last().unwrap()[0], x[1] - keep.last().unwrap()[1], 0.0]) > 1e-12 {
            keep.push(x);
        }
    }
    segments_cross(&keep)
}

// ------------------------------------------------------------- B-splines

/// `_bspline_basis`: all degree-p basis values at x (clamped knots).
fn bspline_basis(knots: &[f64], p: usize, x: f64) -> Vec<f64> {
    let nk = knots.len();
    let mut nvec = vec![0.0; nk - 1];
    if x >= knots[nk - 1] {
        let mut i = nk - p - 2;
        while knots[i] == knots[i + 1] {
            i -= 1;
        }
        nvec[i] = 1.0;
    } else {
        for i in 0..nk - 1 {
            if knots[i] <= x && x < knots[i + 1] {
                nvec[i] = 1.0;
                break;
            }
        }
    }
    for d in 1..=p {
        let mut m = Vec::with_capacity(nk - 1 - d);
        for i in 0..nk - 1 - d {
            let a = if knots[i + d] == knots[i] {
                0.0
            } else {
                (x - knots[i]) / (knots[i + d] - knots[i]) * nvec[i]
            };
            let b = if knots[i + d + 1] == knots[i + 1] {
                0.0
            } else {
                (knots[i + d + 1] - x) / (knots[i + d + 1] - knots[i + 1]) * nvec[i + 1]
            };
            m.push(a + b);
        }
        nvec = m;
    }
    nvec[..nk - p - 1].to_vec()
}

fn mat_inv(a: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let n = a.len();
    let mut m: Vec<Vec<f64>> = a
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let mut r = row.clone();
            r.extend((0..n).map(|j| if j == i { 1.0 } else { 0.0 }));
            r
        })
        .collect();
    for col in 0..n {
        let mut piv = col;
        for r in col + 1..n {
            if m[r][col].abs() > m[piv][col].abs() {
                piv = r;
            }
        }
        assert!(m[piv][col] != 0.0, "gf.loft: singular spline matrix");
        m.swap(col, piv);
        let d = m[col][col];
        for v in m[col].iter_mut() {
            *v /= d;
        }
        for r in 0..n {
            if r != col && m[r][col] != 0.0 {
                let f = m[r][col];
                for c in 0..2 * n {
                    let mc = m[col][c];
                    m[r][c] -= f * mc;
                }
            }
        }
    }
    m.iter().map(|row| row[n..].to_vec()).collect()
}

/// The v-weight map of a smooth loft: weights(v) -> (len(v), n).
enum Weights {
    /// Interpolating clamped B-spline: basis(v) @ Ainv.
    Interp { knots: Vec<f64>, p: usize, ainv: Vec<Vec<f64>> },
    /// End-constrained least-squares fit: basis(v) @ M.
    Fit { knots: Vec<f64>, p: usize, m: Vec<Vec<f64>> },
}

impl Weights {
    fn eval(&self, vs: &[f64]) -> Vec<Vec<f64>> {
        let (knots, p, map) = match self {
            Weights::Interp { knots, p, ainv } => (knots, *p, ainv),
            Weights::Fit { knots, p, m } => (knots, *p, m),
        };
        vs.iter()
            .map(|&x| {
                let b = bspline_basis(knots, p, x);
                (0..map[0].len())
                    .map(|j| (0..b.len()).map(|i| b[i] * map[i][j]).sum())
                    .collect()
            })
            .collect()
    }
}

/// `smooth_weights`: the interpolating clamped cubic B-spline
/// through n sections at uniform parameters.
fn smooth_weights(n: usize) -> Weights {
    let p = 3.min(n - 1);
    let spans = n - p;
    let mut knots = vec![0.0; p + 1];
    knots.extend((1..spans).map(|j| j as f64 / spans as f64));
    knots.extend(vec![1.0; p + 1]);
    let a: Vec<Vec<f64>> = (0..n)
        .map(|i| bspline_basis(&knots, p, i as f64 / (n - 1) as f64))
        .collect();
    Weights::Interp {
        ainv: mat_inv(&a),
        knots,
        p,
    }
}

/// `_end_lsq_operator`: (B (n, m), M (m, n)) of the end-constrained
/// least-squares fit on `knots`.
fn end_lsq_operator(knots: &[f64], p: usize, t: &[f64]) -> (Vec<Vec<f64>>, Vec<Vec<f64>>) {
    let b: Vec<Vec<f64>> = t.iter().map(|&x| bspline_basis(knots, p, x)).collect();
    let (n, m) = (b.len(), b[0].len());
    let mut mm = vec![vec![0.0; n]; m];
    mm[0][0] = 1.0;
    mm[m - 1][n - 1] = 1.0;
    if m > 2 {
        // pinv(Bf) = (Bf^T Bf)^-1 Bf^T, Bf = B[:, 1..m-1]
        let k = m - 2;
        let mut g = vec![vec![0.0; k]; k];
        for i in 0..k {
            for j in 0..k {
                g[i][j] = (0..n).map(|r| b[r][1 + i] * b[r][1 + j]).sum();
            }
        }
        let ginv = mat_inv(&g);
        // R = I - outer(B[:,0], e_0) - outer(B[:,m-1], e_{n-1})
        let mut r = vec![vec![0.0; n]; n];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = (if i == j { 1.0 } else { 0.0 })
                    - b[i][0] * (if j == 0 { 1.0 } else { 0.0 })
                    - b[i][m - 1] * (if j == n - 1 { 1.0 } else { 0.0 });
            }
        }
        // M[1..m-1] = pinv(Bf) @ R, with pinv(Bf)[i][s] =
        // sum_q ginv[i][q] * B[s][1 + q].
        for i in 0..k {
            for j in 0..n {
                let mut acc = 0.0;
                for s in 0..n {
                    let pinv_is: f64 = (0..k).map(|q| ginv[i][q] * b[s][1 + q]).sum();
                    acc += pinv_is * r[s][j];
                }
                mm[1 + i][j] = acc;
            }
        }
    }
    (b, mm)
}

/// `_weights_deviation`: the largest distance between two weight
/// maps' surfaces over the section samples.
fn weights_deviation(wa: &Weights, wb: &Weights, d: &[Vec<V3>], n: usize) -> f64 {
    let nv = 32 * (n - 1) + 1;
    let vv: Vec<f64> = (0..nv).map(|i| i as f64 / (nv - 1) as f64).collect();
    let (a, b) = (wa.eval(&vv), wb.eval(&vv));
    let mut dev = 0.0f64;
    for (row_a, row_b) in a.iter().zip(b.iter()) {
        let dw: Vec<f64> = row_a.iter().zip(row_b.iter()).map(|(x, y)| x - y).collect();
        let mut accs = vec![[0.0; 3]; d[0].len()];
        for (s, &w) in dw.iter().enumerate() {
            for (l, acc) in accs.iter_mut().enumerate() {
                *acc = vadd(*acc, vmul(d[s][l], w));
            }
        }
        for acc in &accs {
            dev = dev.max(vnorm(*acc));
        }
    }
    dev
}

/// `smooth_fit`: the v-weights of the smooth loft through the
/// sections whose u-samples are `r` (n, L, 3) -> (weights, t, poles).
fn smooth_fit(r: &[Vec<V3>], noise: f64, choice_tol: f64) -> (Weights, Vec<f64>, usize) {
    let n = r.len();
    let p = 3.min(n - 1);
    let t: Vec<f64> = (0..n).map(|i| i as f64 / (n - 1) as f64).collect();
    if n < p + 2 {
        return (smooth_weights(n), t, n);
    }
    let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for sec in r {
        for q in sec {
            for a in 0..3 {
                mn[a] = mn[a].min(q[a]);
                mx[a] = mx[a].max(q[a]);
            }
        }
    }
    let size = (0..3).map(|a| mx[a] - mn[a]).fold(0.0, f64::max);
    let mut near: Vec<(usize, f64, Weights)> = Vec::new();
    let mut built: Option<(Weights, Vec<f64>, usize)> = None;
    for m in p + 1..n {
        let mut knots = vec![0.0; p + 1];
        knots.extend((1..m - p).map(|j| j as f64 / (m - p) as f64));
        knots.extend(vec![1.0; p + 1]);
        let (b, mm) = end_lsq_operator(&knots, p, &t);
        // fit = B @ M @ D; residual = max |fit - D|
        let mut res = 0.0f64;
        for i in 0..n {
            for l in 0..r[0].len() {
                let mut acc = [0.0; 3];
                for s in 0..n {
                    let w: f64 = (0..m).map(|q| b[i][q] * mm[q][s]).sum();
                    acc = vadd(acc, vmul(r[s][l], w));
                }
                res = res.max(vnorm(vsub(acc, r[i][l])));
            }
        }
        if res <= noise || res + noise <= SMOOTH_PRES3D {
            built = Some((
                Weights::Fit {
                    knots,
                    p,
                    m: mm,
                },
                t.clone(),
                m,
            ));
            break;
        }
        if res <= SMOOTH_PRES3D + noise {
            near.push((
                m,
                res,
                Weights::Fit {
                    knots,
                    p,
                    m: mm,
                },
            ));
        }
    }
    let built = built.unwrap_or_else(|| (smooth_weights(n), t.clone(), n));
    for (m, _res, wm) in &near {
        let dev = weights_deviation(wm, &built.0, r, n);
        if dev > choice_tol {
            refuse("approx: the smooth fit's pole count is not decidable");
        }
        let _ = m;
    }
    let _ = size;
    built
}

/// `_twist_normal` for one cell: the largest |T . n(s, t)| over a
/// 9 x 9 grid of the bilinear cell's local unit normals.
fn twist_normal_cell(a0: V3, a1: V3, b0: V3, b1: V3) -> f64 {
    let t = vsub(vadd(a0, b1), vadd(a1, b0));
    let du = vsub(a1, a0);
    let dv = vsub(b0, a0);
    let mut best = 0.0f64;
    for gi in 0..9 {
        let a = gi as f64 / 8.0;
        for gj in 0..9 {
            let b = gj as f64 / 8.0;
            let n = vcross(vadd(du, vmul(t, b)), vadd(dv, vmul(t, a)));
            let nn = vnorm(n);
            if nn > 1e-300 {
                best = best.max((vdot(t, n)).abs() / nn);
            }
        }
    }
    best
}

/// `signed_volume`: fan-triangulated signed volume / 6 sum.
fn signed_volume(v: &[V3], f: &[Vec<u32>]) -> f64 {
    let mut acc = 0.0;
    for face in f {
        for j in 1..face.len() - 1 {
            let (a, b, c) = (
                v[face[0] as usize],
                v[face[j] as usize],
                v[face[j + 1] as usize],
            );
            acc += vdot(a, vcross(b, c));
        }
    }
    acc / 6.0
}

fn linspace(a: f64, b: f64, n: usize) -> Vec<f64> {
    if n == 1 {
        return vec![a];
    }
    (0..n).map(|i| a + (b - a) * (i as f64 / (n - 1) as f64)).collect()
}

/// surf(v, R) = Wf(v) @ R : (len(v), L, 3) from R (n, L, 3).
fn surf(wf: &Weights, vs: &[f64], r: &[Vec<V3>]) -> Vec<Vec<V3>> {
    let w = wf.eval(vs);
    let l = r[0].len();
    w.iter()
        .map(|row| {
            (0..l)
                .map(|j| {
                    let mut acc = [0.0; 3];
                    for (s, &x) in row.iter().enumerate() {
                        acc = vadd(acc, vmul(r[s][j], x));
                    }
                    acc
                })
                .collect()
        })
        .collect()
}

/// The loft result: vertices (float64) and faces (rings), in
/// `loft_mesh` emission order (the caller applies the island exit's
/// canonical face sort), plus the core's info counters.
pub struct LoftMesh {
    pub verts: Vec<[f64; 3]>,
    pub faces: Vec<Vec<u32>>,
    pub rows: Vec<usize>,
    pub cols: usize,
    pub fit_poles: usize,
    pub method_origin: bool,
}

/// `loft_core` + `loft_match` over line-piece sections:
/// `sections[i]` is section i's piece list as (start, end) point
/// pairs in the section's own frame. `min_rows` is the smooth
/// loft's samples floor (8 at the word's defaults).
pub fn loft(sections: &[Vec<(V3, V3)>], caps: bool, min_rows: usize) -> LoftMesh {
    if sections.len() < 2 {
        refuse("sections: at least two sections");
    }
    if sections.len() > 32 {
        refuse("sections: more than 32 sections");
    }
    let wires: Vec<Wire> = sections.iter().map(|s| make_wire(s)).collect();
    for w in &wires {
        section_plane_check(w);
    }
    let sp = SecPrec::new(&wires);
    for (i, w) in wires.iter().enumerate() {
        section_simple_check(w, sp.p[i]);
    }
    let secs = compatible_wires(&wires, &sp);
    for sec in &secs {
        if ring_self_crosses(sec) {
            refuse("selfcross: the matched section crosses itself");
        }
    }
    let smooth = wires.len() > 2;
    let noise = if smooth && wires.len() >= 5 {
        SMOOTH_EXACT_PREC * sp.p_big.iter().copied().fold(0.0, f64::max)
    } else {
        0.0
    };
    let mesh = loft_mesh(&secs, caps, smooth, min_rows, noise);
    LoftMesh {
        verts: mesh.0,
        faces: mesh.1,
        rows: mesh.2,
        cols: mesh.3,
        fit_poles: mesh.4,
        method_origin: true,
    }
}

/// `loft_mesh` over matched sections (line pieces only; the ruled
/// route is the source's piecewise-linear weight map).
fn loft_mesh(
    secs: &[Vec<Piece>],
    caps: bool,
    smooth: bool,
    min_rows: usize,
    smooth_noise: f64,
) -> (Vec<V3>, Vec<Vec<u32>>, Vec<usize>, usize, usize) {
    let n = secs.len();
    let k_pieces = secs[0].len();
    // fr[k] = [0, 1] for line pieces (no realised interior samples).
    let cols: Vec<(usize, f64, f64)> = (0..k_pieces).map(|k| (k, 0.0, 1.0)).collect();
    let l = cols.len();
    let rings0: Vec<Vec<V3>> = (0..n)
        .map(|i| cols.iter().map(|&(k, s0, _)| secs[i][k].point(s0)).collect())
        .collect();
    let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for sec in &rings0 {
        for q in sec {
            for a in 0..3 {
                mn[a] = mn[a].min(q[a]);
                mx[a] = mx[a].max(q[a]);
            }
        }
    }
    let diag = vnorm(vsub(mx, mn));
    let tol = (LOFT_TOL * diag.max(1e-12)).max(0.0);
    let (wf, tpar, fit_m) = if smooth {
        let (w, t, m) = smooth_fit(&rings0, smooth_noise, SMOOTH_CHOICE_REL * diag.max(1e-12));
        (w, t, m)
    } else {
        // The ruled weight map is applied through surf_ruled below.
        (smooth_weights(n), linspace(0.0, 1.0, n), n)
    };
    let surf_of = |vs: &[f64], r: &[Vec<V3>]| -> Vec<Vec<V3>> {
        if smooth {
            surf(&wf, vs, r)
        } else {
            // piecewise-linear in v (the source's ruled Wf)
            vs.iter()
                .map(|&x| {
                    let g = ((x * (n - 1) as f64) as i64).min(n as i64 - 2) as usize;
                    let f = x * (n - 1) as f64 - g as f64;
                    (0..l)
                        .map(|j| vadd(vmul(r[g][j], 1.0 - f), vmul(r[g + 1][j], f)))
                        .collect()
                })
                .collect()
        }
    };
    let budget = if smooth { 0.5 * tol } else { tol };
    let mut rows: Vec<usize> = Vec::new();
    let mut need_all: Vec<Vec<f64>> = Vec::new();
    for g in 0..n - 1 {
        let mut m: i64 = 1;
        if smooth {
            m = 4.max(min_rows as i64);
            let mut err = f64::INFINITY;
            for _ in 0..8 {
                let low = (rows.iter().sum::<usize>() as i64
                    + m
                    + (n as i64 - 2 - g as i64) * 4.max(min_rows as i64))
                    * l as i64;
                if low > MAX_CELLS {
                    refuse("size: the loft's mesh needs too many cells");
                }
                let vv = linspace(tpar[g], tpar[g + 1], m as usize + 1);
                let pe = surf_of(&vv, &rings0);
                let mids: Vec<f64> = (0..m as usize)
                    .map(|j| 0.5 * (vv[j] + vv[j + 1]))
                    .collect();
                let pm = surf_of(&mids, &rings0);
                err = (0..m as usize)
                    .map(|j| {
                        (0..l)
                            .map(|c| {
                                vnorm(vsub(
                                    pm[j][c],
                                    vmul(vadd(pe[j][c], pe[j + 1][c]), 0.5),
                                ))
                            })
                            .fold(0.0, f64::max)
                    })
                    .fold(0.0, f64::max);
                if err <= 0.5 * tol {
                    break;
                }
                m = SMOOTH_MAX_ROWS.min((m + 1).max(
                    (m as f64 * (err / (0.5 * tol)).sqrt() * 1.05).ceil() as i64,
                ));
            }
            if err > 0.5 * tol {
                refuse("rows: a smooth loft's paths need too many rows");
            }
        }
        let vv = linspace(tpar[g], tpar[g + 1], m as usize + 1);
        let pr = surf_of(&vv, &rings0);
        // twist need per column over this gap's rows
        let mut need = vec![0.0f64; l];
        for r in 0..m as usize {
            for c in 0..l {
                let c1 = (c + 1) % l;
                let tn = twist_normal_cell(pr[r][c], pr[r][c1], pr[r + 1][c], pr[r + 1][c1]);
                need[c] = need[c].max(tn / (4.0 * budget));
            }
        }
        if !smooth {
            let nmax = need.iter().copied().fold(1.0f64, f64::max);
            m = (min_rows as i64).max(MAX_DIV.min(1.max(nmax.sqrt().ceil() as i64)));
            for v in need.iter_mut() {
                *v /= m as f64;
            }
        }
        rows.push(m as usize);
        need_all.push(need);
    }
    let mut csub: Vec<i64> = (0..l)
        .map(|c| {
            let mx = need_all.iter().map(|row| row[c]).fold(f64::NEG_INFINITY, f64::max);
            (mx.ceil() as i64).clamp(1, MAX_DIV)
        })
        .collect();
    if need_all
        .iter()
        .flat_map(|row| row.iter().enumerate().map(|(c, &v)| v / csub[c] as f64))
        .fold(0.0f64, f64::max)
        > 1.0000001
    {
        refuse("twist: a twisted strip needs too many cells");
    }
    let budget_check = |rows: &[usize], csub: &[i64]| {
        let cells = rows.iter().sum::<usize>() as i64 * csub.iter().sum::<i64>();
        if cells > MAX_CELLS {
            refuse("size: the loft's mesh needs too many cells");
        }
    };
    budget_check(&rows, &csub);
    // columns(csub): per column c, subdivided start points.
    let columns = |csub: &[i64]| -> (Vec<usize>, Vec<usize>, Vec<Vec<V3>>) {
        let (mut uk, mut us, mut uc) = (Vec::new(), Vec::new(), Vec::new());
        for (c, &(k, s0, s1)) in cols.iter().enumerate() {
            let ns = csub[c];
            for q in 0..ns {
                uk.push(k);
                us.push(s0 + (s1 - s0) * q as f64 / ns as f64);
                uc.push(c);
            }
        }
        let u = uk.len();
        let mut r = vec![vec![[0.0; 3]; u]; n];
        for i in 0..n {
            for (k, sec) in secs[i].iter().enumerate() {
                for c in 0..u {
                    if uk[c] == k {
                        r[i][c] = sec.point(us[c]);
                    }
                }
            }
        }
        (uk, uc, r)
    };
    let (_uk0, mut ucol, mut rings) = columns(&csub);
    let mut bad_c = vec![false; l];
    for it in 0..6 {
        if it > 0 {
            let (_uk, uc, rr) = columns(&csub);
            ucol = uc;
            rings = rr;
        }
        bad_c = vec![false; l];
        let mut bad_g = vec![false; n - 1];
        for g in 0..n - 1 {
            let vv = linspace(tpar[g], tpar[g + 1], rows[g] + 1);
            let p = surf_of(&vv, &rings);
            let u = rings[0].len();
            for r in 0..rows[g] {
                for c in 0..u {
                    let c1 = (c + 1) % u;
                    let (a0, a1, b0, b1) = (p[r][c], p[r][c1], p[r + 1][c], p[r + 1][c1]);
                    let t = vsub(vadd(a0, b1), vadd(a1, b0));
                    let n1 = vcross(vsub(a1, a0), vsub(b1, a0));
                    let n2 = vcross(vsub(b1, a0), vsub(b0, a0));
                    let e1 = vdot(t, n1).abs() / vnorm(n1).max(1e-300);
                    let e2 = vdot(t, n2).abs() / vnorm(n2).max(1e-300);
                    if (e1.max(e2) / 4.0) > budget * 1.0000001 {
                        bad_g[g] = true;
                        bad_c[ucol[c]] = true;
                    }
                }
            }
        }
        if !bad_c.iter().any(|&x| x) {
            break;
        }
        let mut grew = false;
        for c in 0..l {
            if bad_c[c] && csub[c] < 2 * MAX_DIV {
                csub[c] = (2 * MAX_DIV).min(csub[c] * 2);
                grew = true;
            }
        }
        for g in 0..n - 1 {
            if bad_g[g] && (rows[g] as i64) < 2 * MAX_DIV {
                rows[g] = (2 * MAX_DIV as usize).min(rows[g] * 2);
                grew = true;
            }
        }
        if !grew {
            break;
        }
        budget_check(&rows, &csub);
    }
    if bad_c.iter().any(|&x| x) {
        refuse("twist: a twisted strip stays off tolerance after refinement");
    }
    let u = rings[0].len();
    let mut vs: Vec<V3> = Vec::new();
    let mut sec_idx: Vec<Vec<u32>> = Vec::new();
    for ring in &rings {
        let base = vs.len() as u32;
        vs.extend(ring.iter().copied());
        sec_idx.push((0..u as u32).map(|j| base + j).collect());
    }
    let mut grids: Vec<Vec<Vec<u32>>> = Vec::new();
    for g in 0..n - 1 {
        let mut grid = vec![sec_idx[g].clone()];
        if rows[g] > 1 {
            let vv = linspace(tpar[g], tpar[g + 1], rows[g] + 1);
            let p = surf_of(&vv[1..rows[g]], &rings);
            for row in &p {
                let base = vs.len() as u32;
                vs.extend(row.iter().copied());
                grid.push((0..u as u32).map(|j| base + j).collect());
            }
        }
        grid.push(sec_idx[g + 1].clone());
        grids.push(grid);
    }
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for g in 0..n - 1 {
        let grid = &grids[g];
        for r in 0..rows[g] {
            for j in 0..u {
                let j1 = (j + 1) % u;
                let (a0, a1, b0, b1) = (grid[r][j], grid[r][j1], grid[r + 1][j], grid[r + 1][j1]);
                let (pa, pb, pc, pd) = (
                    vs[a0 as usize],
                    vs[a1 as usize],
                    vs[b0 as usize],
                    vs[b1 as usize],
                );
                let tq = vsub(vadd(pa, pd), vadd(pb, pc));
                let nq = vcross(vsub(pd, pa), vsub(pb, pc));
                let nqn = vnorm(nq);
                let dev = vdot(tq, nq).abs() / nqn.max(1e-300);
                if nqn <= 1e-300 || dev <= 1e-9 * diag.max(1e-12) {
                    faces.push(vec![a0, a1, b1, b0]);
                } else {
                    faces.push(vec![a0, a1, b1]);
                    faces.push(vec![a0, b1, b0]);
                }
            }
        }
    }
    if caps {
        let start: Vec<u32> = sec_idx[0].iter().rev().copied().collect();
        faces.push(start);
        faces.push(sec_idx[n - 1].clone());
    }
    if caps && signed_volume(&vs, &faces) < 0.0 {
        for f in faces.iter_mut() {
            f.reverse();
        }
    }
    (vs, faces, rows, u, fit_m)
}
