//! The Part accumulator and the loft/tube/bridge construction
//! kit — a faithful port of build_character.py's geometry core.
//! Construction order, float operation order and tie behaviour
//! mirror the Python so the emitted topology is identical.

use crate::geom::V3;
use std::f64::consts::PI;

/// Per-vertex skin weights: (bone name, weight) in insertion
/// order, mirroring the Python dict's ordering.
pub type Weights = Vec<(String, f64)>;

/// The loft/tube per-vertex zone callback (section index, ring
/// vertex, parameter, position) -> palette zone name.
pub type ZoneFn<'a> = dyn Fn(usize, u32, f64, &V3) -> String + 'a;
/// The loft/tube per-vertex weight callback, same arguments.
pub type WeightFn<'a> = dyn Fn(usize, u32, f64, &V3) -> Weights + 'a;

#[derive(Clone)]
pub struct Part {
    pub name: String,
    pub verts: Vec<V3>,
    /// (vertex indices, material name)
    pub faces: Vec<(Vec<u32>, String)>,
    pub zones: Vec<String>,
    pub weights: Vec<Weights>,
    pub uvs: Vec<(f64, f64)>,
}

impl Part {
    pub fn new(name: &str) -> Self {
        Part {
            name: name.to_string(),
            verts: Vec::new(),
            faces: Vec::new(),
            zones: Vec::new(),
            weights: Vec::new(),
            uvs: Vec::new(),
        }
    }

    pub fn add_vert(&mut self, co: V3, zone: &str, weights: &Weights, uv: (f64, f64)) -> u32 {
        self.verts.push(co);
        self.zones.push(zone.to_string());
        self.weights.push(weights.clone());
        self.uvs.push(uv);
        (self.verts.len() - 1) as u32
    }

    pub fn add_face(&mut self, idxs: &[u32], mat: &str) {
        self.faces.push((idxs.to_vec(), mat.to_string()));
    }

    pub fn merge(&mut self, other: &Part) -> u32 {
        let off = self.verts.len() as u32;
        self.verts.extend(other.verts.iter().copied());
        self.zones.extend(other.zones.iter().cloned());
        self.weights.extend(other.weights.iter().cloned());
        self.uvs.extend(other.uvs.iter().copied());
        for (idxs, mat) in &other.faces {
            self.faces
                .push((idxs.iter().map(|i| i + off).collect(), mat.clone()));
        }
        off
    }

    pub fn signed_volume(&self) -> f64 {
        let mut v = 0.0;
        for (idxs, _) in &self.faces {
            let a = self.verts[idxs[0] as usize];
            for k in 1..idxs.len() - 1 {
                let b = self.verts[idxs[k] as usize];
                let c = self.verts[idxs[k + 1] as usize];
                v += a.dot(&b.cross(&c)) / 6.0;
            }
        }
        v
    }

    pub fn flip_all(&mut self) {
        for (idxs, _) in &mut self.faces {
            idxs.reverse();
        }
    }
}

/// A loft section: (z, rx, ry, cy, n). Four-field spec rows take
/// n = 24, as in the Python (`tuple(s) + (24,)`).
pub type Section = (f64, f64, f64, f64, u32);

pub fn section4(z: f64, rx: f64, ry: f64, cy: f64) -> Section {
    (z, rx, ry, cy, 24)
}

/// `loft()` from the builder: rings of sections connected by the
/// angle-walk zipper; optional single-vertex-per-step caps.
#[allow(clippy::too_many_arguments)]
pub fn loft(
    part: &mut Part,
    sections: &[Section],
    mat_fn: &dyn Fn(usize, u32, bool) -> String,
    zone_fn: Option<&ZoneFn<'_>>,
    weight_fn: Option<&WeightFn<'_>>,
    cap_bottom: bool,
    cap_top: bool,
    phase: f64,
) -> Vec<Vec<u32>> {
    let mut rings: Vec<Vec<u32>> = Vec::new();
    let mut vpar = 0.0f64;
    for (si, &(z, rx, ry, cy, n)) in sections.iter().enumerate() {
        let mut ring = Vec::new();
        for k in 0..n {
            let th = phase + 2.0 * PI * (k as f64) / (n as f64);
            let x = rx * th.cos();
            let y = cy + ry * th.sin();
            let co = V3::new(x, y, z);
            let zone = zone_fn
                .map(|f| f(si, k, th, &co))
                .unwrap_or_else(|| "SKIN".to_string());
            let w = weight_fn.map(|f| f(si, k, th, &co)).unwrap_or_default();
            ring.push(part.add_vert(co, &zone, &w, ((k as f64) / (n as f64), vpar)));
        }
        rings.push(ring);
        vpar += 0.1;
    }
    for si in 0..sections.len() - 1 {
        let (ra, rb) = (rings[si].clone(), rings[si + 1].clone());
        let (za, zb) = (sections[si].0, sections[si + 1].0);
        connect_rings(part, &ra, za, &rb, zb, &|k, upper| mat_fn(si, k, upper));
    }
    if cap_bottom {
        let (z, _rx, _ry, cy, n) = sections[0];
        for k in 0..n {
            let w = weight_fn
                .map(|f| f(0, 0, 0.0, &V3::new(0.0, cy, z)))
                .unwrap_or_default();
            let c = part.add_vert(V3::new(0.0, cy, z - 0.008), "SKIN", &w, (0.5, 0.0));
            part.add_face(
                &[c, rings[0][((k + 1) % n) as usize], rings[0][k as usize]],
                &mat_fn(0, k, false),
            );
        }
    }
    if cap_top {
        let li = sections.len() - 1;
        let (z, _rx, _ry, cy, n) = sections[li];
        for k in 0..n {
            let w = weight_fn
                .map(|f| f(li, 0, 0.0, &V3::new(0.0, cy, z)))
                .unwrap_or_default();
            let c = part.add_vert(V3::new(0.0, cy, z + 0.010), "SKIN", &w, (0.5, 1.0));
            part.add_face(
                &[c, rings[li][k as usize], rings[li][((k + 1) % n) as usize]],
                &mat_fn(li, k, true),
            );
        }
    }
    rings
}

fn ring_angles(part: &Part, ring: &[u32]) -> Vec<f64> {
    ring.iter()
        .map(|&i| {
            let v = part.verts[i as usize];
            v.y().atan2(v.x())
        })
        .collect()
}

fn unwrap(a: &[f64]) -> Vec<f64> {
    let mut out = vec![a[0]];
    for &x in &a[1..] {
        let mut y = x;
        while y < out[out.len() - 1] - 1e-9 {
            y += 2.0 * PI;
        }
        out.push(y);
    }
    out
}

/// `connect_rings()` — the angle-walk zipper between two polar
/// rings. Emits triangles; `mat_fn(k, upper)`.
pub fn connect_rings(
    part: &mut Part,
    ra: &[u32],
    za: f64,
    rb: &[u32],
    zb: f64,
    mat_fn: &dyn Fn(u32, bool) -> String,
) {
    let (na, nb) = (ra.len(), rb.len());
    let ua = unwrap(&ring_angles(part, ra));
    let ub = unwrap(&ring_angles(part, rb));
    let mut pts_a = ua.clone();
    pts_a.push(ua[0] + 2.0 * PI);
    let mut pts_b = ub.clone();
    pts_b.push(ub[0] + 2.0 * PI);
    // walk: at each step advance the ring whose next angle is smaller
    let mut seq: Vec<(u8, usize, usize)> = Vec::new(); // (kind, cur, next)
    let (mut ia, mut ib) = (0usize, 0usize);
    while ia < na || ib < nb {
        if ib >= nb || (ia < na && pts_a[ia + 1] <= pts_b[ib + 1]) {
            seq.push((b'a', ia % na, (ia + 1) % na));
            ia += 1;
        } else {
            seq.push((b'b', ib % nb, (ib + 1) % nb));
            ib += 1;
        }
    }
    let (mut ai, mut bi) = (0usize, 0usize);
    for (kind, _cur, nxt) in seq {
        if kind == b'a' {
            let m = mat_fn(ai as u32, zb > za);
            part.add_face(&[ra[ai], ra[nxt], rb[bi]], &m);
            ai = nxt;
        } else {
            let m = mat_fn(bi as u32, zb > za);
            part.add_face(&[ra[ai], rb[nxt], rb[bi]], &m);
            bi = nxt;
        }
    }
}

/// One tube frame: (centre, N, B, radius, n, axis, flare).
pub struct TubeFrame {
    pub centre: V3,
    pub n: V3,
    pub b: V3,
    pub r: f64,
    pub segs: u32,
    pub axis: V3,
    pub flare: f64,
}

/// `tube()` — rings along frames, quad strips, optional caps.
pub fn tube(
    part: &mut Part,
    frames: &[TubeFrame],
    mat_fn: &dyn Fn(usize, u32) -> String,
    zone_fn: Option<&ZoneFn<'_>>,
    weight_fn: Option<&WeightFn<'_>>,
    cap_start: bool,
    cap_end: bool,
) -> Vec<Vec<u32>> {
    let n = frames[0].segs;
    let mut rings: Vec<Vec<u32>> = Vec::new();
    for (fi, fr) in frames.iter().enumerate() {
        let mut ring = Vec::new();
        for k in 0..n {
            let a = 2.0 * PI * (k as f64) / (n as f64);
            let mut off = fr.n * (a.cos() * fr.r) + fr.b * (a.sin() * fr.r);
            let fl = fr.flare;
            if fl != 0.0 {
                let s = a.sin() * (if fl > 0.0 { 1.0 } else { -1.0 });
                if s < 0.0 {
                    off = off + off.normalized() * (fl.abs() * fr.r * -s);
                }
            }
            let co = fr.centre + off;
            let zone = zone_fn
                .map(|f| f(fi, k, a, &co))
                .unwrap_or_else(|| "SKIN".to_string());
            let w = weight_fn.map(|f| f(fi, k, a, &co)).unwrap_or_default();
            ring.push(part.add_vert(co, &zone, &w, ((k as f64) / (n as f64), (fi as f64) * 0.1)));
        }
        rings.push(ring);
    }
    for fi in 0..frames.len() - 1 {
        let (ra, rb) = (&rings[fi], &rings[fi + 1]);
        for k in 0..n {
            let k1 = (k + 1) % n;
            let m = mat_fn(fi, k);
            part.add_face(
                &[
                    ra[k as usize],
                    ra[k1 as usize],
                    rb[k1 as usize],
                    rb[k as usize],
                ],
                &m,
            );
        }
    }
    if cap_start {
        let fr = &frames[0];
        let c = fr.centre - fr.axis * 0.004;
        let w = weight_fn.map(|f| f(0, 0, 0.0, &c)).unwrap_or_default();
        let ci = part.add_vert(c, "SKIN", &w, (0.5, 0.0));
        for k in 0..n {
            let m = mat_fn(0, k);
            part.add_face(
                &[ci, rings[0][((k + 1) % n) as usize], rings[0][k as usize]],
                &m,
            );
        }
    }
    if cap_end {
        let li = frames.len() - 1;
        let fr = &frames[li];
        let c = fr.centre + fr.axis * 0.004;
        let w = weight_fn.map(|f| f(li, 0, 0.0, &c)).unwrap_or_default();
        let ci = part.add_vert(c, "SKIN", &w, (0.5, 1.0));
        for k in 0..n {
            let m = mat_fn(li, k);
            part.add_face(
                &[ci, rings[li][k as usize], rings[li][((k + 1) % n) as usize]],
                &m,
            );
        }
    }
    rings
}

/// `frame_at(centre, tangent)` — the (N, B) frame of a tangent.
pub fn frame_at(tangent: &V3) -> (V3, V3) {
    let t = tangent.normalized();
    let mut refv = V3::new(0.0, 0.0, 1.0);
    if t.dot(&refv).abs() > 0.93 {
        refv = V3::new(1.0, 0.0, 0.0);
    }
    let n = (refv - t * refv.dot(&t)).normalized();
    let b = t.cross(&n);
    (n, b)
}

/// `bridge()` — triangulated band between two polar-ordered rings
/// matched by angle around `centre`. Returns the triangle count.
pub fn bridge(part: &mut Part, ra: &[u32], rb: &[u32], centre: &V3, mat: &str) -> usize {
    let ang = |i: u32| {
        let v = part.verts[i as usize] - *centre;
        v.y().atan2(v.x())
    };
    let ua: Vec<f64> = ra.iter().map(|&i| ang(i)).collect();
    let ub: Vec<f64> = rb.iter().map(|&i| ang(i)).collect();
    let mut pa = unwrap(&ua);
    let mut pb = unwrap(&ub);
    pa.push(pa[0] + 2.0 * PI);
    pb.push(pb[0] + 2.0 * PI);
    let (na, nb) = (ra.len(), rb.len());
    let (mut ia, mut ib) = (0usize, 0usize);
    let mut tris = 0usize;
    while ia < na || ib < nb {
        let nxt_a = if ia < na { pa[ia + 1] } else { f64::INFINITY };
        let nxt_b = if ib < nb { pb[ib + 1] } else { f64::INFINITY };
        if nxt_a <= nxt_b {
            part.add_face(&[ra[ia % na], ra[(ia + 1) % na], rb[ib % nb]], mat);
            ia += 1;
        } else {
            part.add_face(&[ra[ia % na], rb[(ib + 1) % nb], rb[ib % nb]], mat);
            ib += 1;
        }
        tris += 1;
    }
    tris
}
