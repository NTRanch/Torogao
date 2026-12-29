//! The `gf.spline` evaluated polyline: a port of the deployed
//! runtime's `words/cad_curve.py` spline pipeline (spline_v1, the
//! centripetal-parameter interpolating cubic spline), read from the
//! pristine deployed sources on the programme seat.
//!
//! The word lowers to one Bezier Segment node per spline piece at
//! that piece's own resolution, resampled to an evaluated polyline
//! (the runtime's own `spline_polyline` model: per piece, Bezier
//! evaluations at k/n for k = 0..n, joints deduplicated, a closed
//! spline's final point dropped). The runtime computes in float64
//! and notes Blender evaluates the segments in float32; the gate
//! tolerance absorbs that difference (measured on the penguin fin:
//! the piece resolutions sum to the banked profile point count).
//!
//! Only the route the corpus exercises is ported: centripetal
//! parameterisation, no end tangents (open splines take the natural
//! boundary condition, closed splines the periodic one).

/// Chord-error tolerance of every curve word, times the spline's own
/// radius (`CURVE_TOL` in cad_curve).
const CURVE_TOL: f64 = 9e-5;
/// Evaluated segments per Bezier piece, cap (`SPLINE_RES_MAX`).
const SPLINE_RES_MAX: i64 = 256;

type P = [f64; 2];

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: P, s: f64) -> P {
    [a[0] * s, a[1] * s]
}
fn norm(a: P) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}
fn dist(a: P, b: P) -> f64 {
    norm(sub(a, b))
}

/// `_radius`: the largest distance of the points from their centroid.
fn radius_of(p: &[P]) -> f64 {
    let n = p.len() as f64;
    let c = [
        p.iter().map(|q| q[0]).sum::<f64>() / n,
        p.iter().map(|q| q[1]).sum::<f64>() / n,
    ];
    p.iter().map(|&q| dist(q, c)).fold(0.0, f64::max)
}

/// `_thomas`: tridiagonal solve, vector right-hand side.
fn thomas(a: &[f64], b: &[f64], c: &[f64], r: &[P]) -> Vec<P> {
    let n = b.len();
    let mut cp = vec![0.0; n];
    let mut rp: Vec<P> = vec![[0.0; 2]; n];
    cp[0] = if n > 1 { c[0] / b[0] } else { 0.0 };
    rp[0] = mul(r[0], 1.0 / b[0]);
    for i in 1..n {
        let den = b[i] - a[i] * cp[i - 1];
        cp[i] = if i < n - 1 { c[i] / den } else { 0.0 };
        rp[i] = mul(sub(r[i], mul(rp[i - 1], a[i])), 1.0 / den);
    }
    let mut x: Vec<P> = vec![[0.0; 2]; n];
    x[n - 1] = rp[n - 1];
    for i in (0..n - 1).rev() {
        x[i] = sub(rp[i], mul(x[i + 1], cp[i]));
    }
    x
}

/// `_thomas` with a scalar right-hand side (the Sherman-Morrison
/// auxiliary solve in `_cyclic`).
fn thomas_scalar(a: &[f64], b: &[f64], c: &[f64], r: &[f64]) -> Vec<f64> {
    let n = b.len();
    let mut cp = vec![0.0; n];
    let mut rp = vec![0.0; n];
    cp[0] = if n > 1 { c[0] / b[0] } else { 0.0 };
    rp[0] = r[0] / b[0];
    for i in 1..n {
        let den = b[i] - a[i] * cp[i - 1];
        cp[i] = if i < n - 1 { c[i] / den } else { 0.0 };
        rp[i] = (r[i] - rp[i - 1] * a[i]) / den;
    }
    let mut x = vec![0.0; n];
    x[n - 1] = rp[n - 1];
    for i in (0..n - 1).rev() {
        x[i] = rp[i] - x[i + 1] * cp[i];
    }
    x
}

/// `_cyclic`: cyclic tridiagonal solve (Sherman-Morrison).
fn cyclic(a: &[f64], b: &[f64], c: &[f64], r: &[P]) -> Vec<P> {
    let n = b.len();
    if n == 1 {
        return vec![mul(r[0], 1.0 / (a[0] + b[0] + c[0]))];
    }
    if n == 2 {
        let (aa, bb, cc, dd) = (b[0], a[0] + c[0], a[1] + c[1], b[1]);
        let det = aa * dd - bb * cc;
        return vec![
            mul(sub(mul(r[0], dd), mul(r[1], bb)), 1.0 / det),
            mul(sub(mul(r[1], aa), mul(r[0], cc)), 1.0 / det),
        ];
    }
    let gamma = -b[0];
    let mut bb = b.to_vec();
    bb[0] = b[0] - gamma;
    bb[n - 1] = b[n - 1] - a[0] * c[n - 1] / gamma;
    let mut aa = a.to_vec();
    aa[0] = 0.0;
    let mut cc = c.to_vec();
    cc[n - 1] = 0.0;
    let x = thomas(&aa, &bb, &cc, r);
    let mut u = vec![0.0; n];
    u[0] = gamma;
    u[n - 1] = c[n - 1];
    let z = thomas_scalar(&aa, &bb, &cc, &u);
    let vx = add(x[0], mul(x[n - 1], a[0] / gamma));
    let vz = z[0] + a[0] / gamma * z[n - 1];
    let f = mul(vx, 1.0 / (1.0 + vz));
    (0..n).map(|i| sub(x[i], mul(f, z[i]))).collect()
}

/// `_c2_rows`: knot spans and secant slopes.
fn c2_rows(t: &[f64], q: &[P]) -> (Vec<f64>, Vec<P>) {
    let h: Vec<f64> = (0..t.len() - 1).map(|i| t[i + 1] - t[i]).collect();
    let s: Vec<P> = (0..h.len())
        .map(|i| mul(sub(q[i + 1], q[i]), 1.0 / h[i]))
        .collect();
    (h, s)
}

/// `_natural`: scipy's natural boundary condition (zero second
/// derivative at both ends).
fn natural(t: &[f64], q: &[P]) -> Vec<P> {
    let (h, s) = c2_rows(t, q);
    let n = h.len();
    let mut a = vec![0.0];
    let mut b = vec![2.0];
    let mut c = vec![1.0];
    let mut r = vec![mul(s[0], 3.0)];
    for i in 1..n {
        a.push(h[i]);
        b.push(2.0 * (h[i - 1] + h[i]));
        c.push(h[i - 1]);
        r.push(mul(add(mul(s[i - 1], h[i]), mul(s[i], h[i - 1])), 3.0));
    }
    a.push(1.0);
    b.push(2.0);
    c.push(0.0);
    r.push(mul(s[n - 1], 3.0));
    thomas(&a, &b, &c, &r)
}

/// `_periodic`: scipy's periodic boundary condition; the returned
/// derivative list closes with its first element.
fn periodic(t: &[f64], q: &[P]) -> Vec<P> {
    let (h, s) = c2_rows(t, q);
    let n = h.len();
    let (mut a, mut b, mut c, mut r) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for i in 0..n {
        let hp = h[(i + n - 1) % n];
        let sp = s[(i + n - 1) % n];
        a.push(h[i]);
        b.push(2.0 * (hp + h[i]));
        c.push(hp);
        r.push(mul(add(mul(sp, h[i]), mul(s[i], hp)), 3.0));
    }
    let mut m = cyclic(&a, &b, &c, &r);
    m.push(m[0]);
    m
}

/// `spline_knots` (centripetal) and the derivative solve of
/// `spline_hermite` for the no-tangent routes.
fn spline_hermite(points: &[P], closed: bool) -> (Vec<f64>, Vec<P>, Vec<P>) {
    let mut q: Vec<P> = points.to_vec();
    if closed {
        q.push(points[0]);
    }
    let d: Vec<f64> = (0..q.len() - 1)
        .map(|i| dist(q[i], q[i + 1]).sqrt())
        .collect();
    let s: f64 = d.iter().sum();
    let mut t = vec![0.0];
    let mut acc = 0.0;
    for v in &d {
        acc += v;
        t.push(acc / s);
    }
    let m = if closed {
        periodic(&t, &q)
    } else {
        natural(&t, &q)
    };
    (t, q, m)
}

/// `bezier_pieces`: the exact cubic Bezier pieces of the Hermite
/// spline.
fn bezier_pieces(t: &[f64], q: &[P], m: &[P]) -> Vec<[P; 4]> {
    (0..t.len() - 1)
        .map(|i| {
            let h = t[i + 1] - t[i];
            [
                q[i],
                add(q[i], mul(m[i], h / 3.0)),
                sub(q[i + 1], mul(m[i + 1], h / 3.0)),
                q[i + 1],
            ]
        })
        .collect()
}

/// `piece_resolution`: evaluated segments of one Bezier piece.
fn piece_resolution(piece: &[P; 4], tol: f64) -> usize {
    let [b0, b1, b2, b3] = *piece;
    let m = 6.0
        * norm(add(sub(b0, mul(b1, 2.0)), b2))
            .max(norm(add(sub(b1, mul(b2, 2.0)), b3)));
    if m <= 0.0 {
        return 1;
    }
    let n = ((m / (8.0 * tol)).sqrt() - 1e-9).ceil() as i64;
    n.clamp(1, SPLINE_RES_MAX) as usize
}

/// `bezier_eval`: Bernstein form at `u`.
fn bezier_eval(piece: &[P; 4], u: f64) -> P {
    let [b0, b1, b2, b3] = *piece;
    let v = 1.0 - u;
    [
        v * v * v * b0[0] + 3.0 * v * v * u * b1[0] + 3.0 * v * u * u * b2[0] + u * u * u * b3[0],
        v * v * v * b0[1] + 3.0 * v * v * u * b1[1] + 3.0 * v * u * u * b2[1] + u * u * u * b3[1],
    ]
}

/// The evaluated polyline of `gf.spline(points, closed=closed)`
/// (`spline_polyline` over `spline_bezier`'s pieces and resolutions).
pub fn spline_polyline(points: &[[f64; 2]], closed: bool) -> Vec<[f64; 2]> {
    assert!(points.len() >= 2, "gf.spline: at least 2 points");
    let r = radius_of(points);
    assert!(r > 0.0, "gf.spline: every point coincides");
    let (t, q, m) = spline_hermite(points, closed);
    let pieces = bezier_pieces(&t, &q, &m);
    let mut out: Vec<P> = Vec::new();
    for pc in &pieces {
        let n = piece_resolution(pc, CURVE_TOL * r);
        let pts: Vec<P> = (0..=n)
            .map(|k| bezier_eval(pc, k as f64 / n as f64))
            .collect();
        if out.is_empty() {
            out.extend(pts);
        } else {
            out.extend(&pts[1..]);
        }
    }
    if closed {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn penguin_fin_profile_point_count() {
        // The penguin side fin's closed spline: the banked profile
        // evaluates to 273 points (the S2c census decomposition).
        let (d, h) = (0.11f64, 0.43f64);
        let pts = [
            [-d / 2.0, h * 0.9],
            [-d * 0.4, h],
            [d * 0.15, h * 0.98],
            [d * 0.4, h * 0.85],
            [d / 2.0, h * 0.1],
            [d * 0.3, 0.0],
            [0.0, h * 0.05],
            [-d * 0.3, h * 0.2],
        ];
        let line = spline_polyline(&pts, true);
        assert_eq!(line.len(), 273);
        assert_eq!(line[0], pts[0]);
    }

    #[test]
    fn two_point_open_spline_is_the_line() {
        let line = spline_polyline(&[[0.0, 0.0], [3.0, 4.0]], false);
        assert_eq!(line[0], [0.0, 0.0]);
        assert_eq!(*line.last().unwrap(), [3.0, 4.0]);
        // A straight piece has zero second-difference bound: one segment.
        assert_eq!(line.len(), 2);
    }
}
