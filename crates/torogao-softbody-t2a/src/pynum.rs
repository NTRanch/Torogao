//! CPython numeric semantics the Python tools rely on.
//!
//! `sum()` over floats is Neumaier compensated summation
//! (CPython ≥ 3.12; verified against CPython 3.14.10 on primo:
//! `sum([1e16, 1.0, -1e16]) == 1.0`, `sum([0.1] * 10) == 1.0`,
//! where naive left-to-right addition gives 0.0 and
//! 0.9999999999999999).
//!
//! `math.dist` is, on the value ranges these tools process, the
//! correctly rounded square root of the exact sum of squared
//! differences: verified bit-for-bit against an exact
//! Fraction/Decimal computation on 60,000 rig-like point pairs
//! (0 mismatches; CPython deviates from correct rounding only
//! on extreme-exponent inputs outside this tools' data, 81 of
//! 100,000 adversarial pairs at exponents near ±300).
//! [`py_dist`] therefore computes the sum of squares in
//! double-double precision (exact products via FMA) and returns
//! the correctly rounded root via a Markstein correction step.

/// Accumulator for CPython `sum()` over floats (Neumaier).
#[derive(Debug, Clone, Copy, Default)]
pub struct PySum {
    s: f64,
    comp: f64,
}

impl PySum {
    pub fn new() -> PySum {
        PySum { s: 0.0, comp: 0.0 }
    }

    pub fn push(&mut self, x: f64) {
        let t = self.s + x;
        if self.s.abs() >= x.abs() {
            self.comp += (self.s - t) + x;
        } else {
            self.comp += (x - t) + self.s;
        }
        self.s = t;
    }

    pub fn total(self) -> f64 {
        self.s + self.comp
    }
}

/// CPython `sum(terms)` over a float slice, left to right.
pub fn py_sum(terms: &[f64]) -> f64 {
    let mut acc = PySum::new();
    for &x in terms {
        acc.push(x);
    }
    acc.total()
}

/// CPython `smoothstep` as authored in build_carrier.py:
/// `t = max(0, min(1, (x - a) / (b - a))); t * t * (3 - 2 * t)`.
pub fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = (0.0f64).max((1.0f64).min((x - a) / (b - a)));
    t * t * (3.0 - 2.0 * t)
}

/// Exact product split: `(hi, lo)` with `hi = a * b` and
/// `hi + lo == a * b` exactly (FMA error term).
fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    (p, a.mul_add(b, -p))
}

/// Exact sum split (Knuth TwoSum): `s = a + b`, `s + e` is the
/// exact sum.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    (s, (a - (s - bb)) + (b - bb))
}

/// Sloppy double-double addition: `(h, l)` represents `h + l`
/// with `|l|` at most a few ulp of `h`.
fn dd_add(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let (s, e) = two_sum(a.0, b.0);
    let l = (a.1 + b.1) + e;
    let h = s + l;
    (h, (s - h) + l)
}

/// Correctly rounded square root of a non-negative
/// double-double value `s` (Markstein: one Newton correction
/// from `sqrt(s.hi)`, using the exact residual `s - y*y`).
fn dd_sqrt(s: (f64, f64)) -> f64 {
    if s.0 == 0.0 {
        return 0.0;
    }
    let y = s.0.sqrt();
    let (p, e) = two_prod(y, y);
    let r = dd_add(s, (-p, -e));
    let corr = (r.0 + r.1) / (2.0 * y);
    y + corr
}

/// Sum of three squares in double-double precision.
fn sum_sq_dd(d: [f64; 3]) -> (f64, f64) {
    let mut acc = (0.0, 0.0);
    for v in d {
        acc = dd_add(acc, two_prod(v, v));
    }
    acc
}

/// `2^k` for any `k` in [-1074, 1023], built from bits so no
/// libm rounding is involved (subnormal powers of two are
/// exact single-bit mantissas).
fn pow2(k: i32) -> f64 {
    debug_assert!((-1074..=1023).contains(&k));
    if k >= -1022 {
        f64::from_bits(((k + 1023) as u64) << 52)
    } else {
        f64::from_bits(1u64 << (k + 1074))
    }
}

/// CPython `math.dist(p, q)` for 3D points: the correctly
/// rounded Euclidean distance (see the module note). Inputs
/// whose squares would over/underflow the double-double path
/// are first scaled by an exact power of two (the scaling is
/// exact, so correct rounding is preserved).
pub fn py_dist(p: [f64; 3], q: [f64; 3]) -> f64 {
    let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let m = d[0].abs().max(d[1].abs()).max(d[2].abs());
    if m == 0.0 {
        return 0.0;
    }
    if m.is_infinite() {
        return m;
    }
    if (1e-150..=1e150).contains(&m) {
        return dd_sqrt(sum_sq_dd(d));
    }
    // Exact power-of-two scaling: bring the largest component
    // into [1, 2). Its exponent field gives the scale directly.
    let e = ((m.to_bits() >> 52) & 0x7ff) as i32 - 1023;
    let down = pow2(-e);
    let scaled = [d[0] * down, d[1] * down, d[2] * down];
    dd_sqrt(sum_sq_dd(scaled)) * pow2(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(x: f64) -> u64 {
        x.to_bits()
    }

    #[test]
    fn sum_is_neumaier_not_naive() {
        assert_eq!(py_sum(&[1e16, 1.0, -1e16]), 1.0);
        assert_eq!(py_sum(&[1.0, 1e100, 1.0, -1e100]), 2.0);
        assert_eq!(py_sum(&[0.1; 10]), 1.0);
        assert_eq!(py_sum(&[1e16, 1.0, 1.0, -1e16]), 2.0);
        assert_eq!(py_sum(&[]), 0.0);
    }

    #[test]
    fn dist_axis_cases() {
        assert_eq!(py_dist([0.0, 0.0, 0.0], [3.0, 4.0, 0.0]), 5.0);
        assert_eq!(py_dist([1.0, 1.0, 1.0], [1.0, 1.0, 1.0]), 0.0);
        assert_eq!(py_dist([0.0, 0.0, 0.0], [0.0, 0.0, -2.5]), 2.5);
    }

    /// Build an f64 from sign / exponent field / mantissa bits
    /// (for transcribing hex-float probe values).
    fn from_parts(sign: u64, exp_field: u64, mantissa: u64) -> f64 {
        f64::from_bits((sign << 63) | (exp_field << 52) | mantissa)
    }

    #[test]
    fn dist_is_correctly_rounded_where_naive_is_not() {
        // Probe case (CPython 3.14.10, primo): the differences
        // below give dist == 0x1.7c216db28287dp-4 exactly, while
        // sqrt of the naive left-to-right sum of squares lands
        // one ulp low (0x1.7c216db28287cp-4).
        let d = [
            from_parts(1, 0x3fa, 0x0004_ce9e_bdf4_2008),
            from_parts(1, 0x3fb, 0x0000_d9b0_8b38_7ef8),
            from_parts(1, 0x3fa, 0x000a_4051_a23f_75e0),
        ];
        let want = from_parts(0, 0x3fb, 0x0007_c216_db28_287d);
        let got = py_dist(d, [0.0, 0.0, 0.0]);
        assert_eq!(bits(got), bits(want), "got {got:e}, want {want:e}");
        let naive = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        assert_ne!(bits(naive), bits(want));
    }

    #[test]
    fn smoothstep_endpoints_and_midpoint() {
        assert_eq!(smoothstep(0.0, 1.0, -1.0), 0.0);
        assert_eq!(smoothstep(0.0, 1.0, 2.0), 1.0);
        assert_eq!(smoothstep(0.0, 1.0, 0.5), 0.5);
        assert_eq!(smoothstep(0.012, 0.045, 0.012), 0.0);
        assert_eq!(smoothstep(0.012, 0.045, 0.045), 1.0);
    }
}
