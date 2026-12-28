//! torogao-albedo — Rust port of the former `tools/albedo-author`
//! Python suite (palette census, albedo author, albedo gate, bundle
//! attach, Solenne bundle author, LBS pose baker).
//!
//! Behaviour is a faithful port of the Python originals, gated by a
//! differential against ground truth captured from those originals
//! on a synthetic rig (see `tests/differential.rs`). Where the
//! Python originals fail (for example `albedo_author` on a mesh whose
//! class is `solid` outside the FaceKit set), this port fails too,
//! with a typed error instead of a traceback.
//!
//! One serialisation difference is deliberate and documented: PNG
//! payloads are encoded with the `image` crate, whose DEFLATE stream
//! does not byte-match Pillow's. Decoded pixels are identical; every
//! non-PNG payload is byte-identical to the Python output.
//!
//! Bounds (Tiger Style): GLB inputs are size-capped, accessor element
//! counts are capped, and all indexing is checked before use.

#![forbid(unsafe_code)]

pub mod author;
pub mod bundle;
pub mod glb;
pub mod lbs;
pub mod palette;
pub mod pyjson;

use std::fmt;

/// Largest GLB input accepted, in bytes.
pub const MAX_GLB_BYTES: usize = 512 * 1024 * 1024;
/// Largest element count (count x components) in one accessor read.
pub const MAX_ACCESSOR_ELEMENTS: usize = 1 << 28;
/// Largest image dimension accepted on decode.
pub const MAX_IMAGE_DIM: usize = 16384;

/// Errors returned by the albedo stages. Expected failures are typed
/// errors, never panics (Tiger Style).
#[derive(Debug)]
pub enum AlbedoError {
    /// Input failed validation; message is bounded context.
    Invalid(String),
    /// An I/O failure on a named file.
    Io { path: String, message: String },
}

impl fmt::Display for AlbedoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AlbedoError::Invalid(m) => write!(f, "invalid input: {m}"),
            AlbedoError::Io { path, message } => write!(f, "io {path}: {message}"),
        }
    }
}

impl std::error::Error for AlbedoError {}

/// Convenience alias for stage results.
pub type Result<T> = std::result::Result<T, AlbedoError>;

pub(crate) fn invalid<T>(msg: impl Into<String>) -> Result<T> {
    Err(AlbedoError::Invalid(msg.into()))
}

pub(crate) fn io(path: &std::path::Path, e: &std::io::Error) -> AlbedoError {
    AlbedoError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    }
}

/// Python `round()` on a float: round-half-even, returned as f64.
pub fn py_round(x: f64) -> f64 {
    x.round_ties_even()
}

/// Python `round(x)` converted to int (round-half-even).
pub fn py_round_i64(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Parse a `#RRGGBB` hex colour (the Python `hex2rgb`).
pub fn hex2rgb(h: &str) -> Result<(u8, u8, u8)> {
    let h = h.strip_prefix('#').unwrap_or(h);
    if h.len() != 6 {
        return invalid(format!("bad hex colour {h}"));
    }
    let v = |i: usize| -> Result<u8> {
        u8::from_str_radix(&h[i..i + 2], 16)
            .map_err(|e| AlbedoError::Invalid(format!("bad hex colour {h}: {e}")))
    };
    Ok((v(0)?, v(2)?, v(4)?))
}

/// CPython `colorsys.rgb_to_hls`.
pub fn rgb_to_hls(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let maxc = r.max(g).max(b);
    let minc = r.min(g).min(b);
    let l = (minc + maxc) / 2.0;
    if minc == maxc {
        return (0.0, l, 0.0);
    }
    let s = if l <= 0.5 {
        (maxc - minc) / (maxc + minc)
    } else {
        (maxc - minc) / (2.0 - maxc - minc)
    };
    let rc = (maxc - r) / (maxc - minc);
    let gc = (maxc - g) / (maxc - minc);
    let bc = (maxc - b) / (maxc - minc);
    let mut h = if r == maxc {
        bc - gc
    } else if g == maxc {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    h = (h / 6.0) % 1.0;
    if h < 0.0 {
        h += 1.0;
    }
    (h, l, s)
}

fn hls_v(m1: f64, m2: f64, mut hue: f64) -> f64 {
    hue %= 1.0;
    if hue < 0.0 {
        hue += 1.0;
    }
    if hue < 1.0 / 6.0 {
        return m1 + (m2 - m1) * hue * 6.0;
    }
    if hue < 0.5 {
        return m2;
    }
    if hue < 2.0 / 3.0 {
        return m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0;
    }
    m1
}

/// CPython `colorsys.hls_to_rgb`.
pub fn hls_to_rgb(h: f64, l: f64, s: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (l, l, l);
    }
    let m2 = if l <= 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let m1 = 2.0 * l - m2;
    (
        hls_v(m1, m2, h + 1.0 / 3.0),
        hls_v(m1, m2, h),
        hls_v(m1, m2, h - 1.0 / 3.0),
    )
}

/// The Python `shift_hue` from albedo_author (colorsys HLS rotation).
pub fn shift_hue(rgb: (u8, u8, u8), deg: f64) -> (u8, u8, u8) {
    let (r, g, b) = (
        f64::from(rgb.0) / 255.0,
        f64::from(rgb.1) / 255.0,
        f64::from(rgb.2) / 255.0,
    );
    let (h, l, s) = rgb_to_hls(r, g, b);
    let mut hue = (h + deg / 360.0) % 1.0;
    if hue < 0.0 {
        hue += 1.0;
    }
    let (r, g, b) = hls_to_rgb(hue, l, s);
    (
        py_round_i64(r * 255.0) as u8,
        py_round_i64(g * 255.0) as u8,
        py_round_i64(b * 255.0) as u8,
    )
}

/// The Python `lin2srgb` (gamma 2.2 approximation, clamped).
pub fn lin2srgb(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    py_round_i64(255.0 * v.powf(1.0 / 2.2)) as u8
}

/// numpy `median` over f64 values (sorts a copy).
pub fn np_median(vals: &[f64]) -> f64 {
    assert!(!vals.is_empty(), "median of empty slice");
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// numpy `percentile` with the default linear interpolation.
pub fn np_percentile(vals: &[f64], q: f64) -> f64 {
    assert!(!vals.is_empty(), "percentile of empty slice");
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n == 1 {
        return v[0];
    }
    let rank = q / 100.0 * (n - 1) as f64;
    let lo = rank.floor() as usize;
    let frac = rank - lo as f64;
    if lo + 1 >= n {
        v[n - 1]
    } else {
        v[lo] + frac * (v[lo + 1] - v[lo])
    }
}

/// numpy mean (plain f64 accumulation in index order; the ground-truth
/// differential compares with the KC8 1e-9 numeric tolerance, which
/// absorbs numpy's pairwise-summation last-bit differences).
pub fn np_mean(vals: &[f64]) -> f64 {
    vals.iter().sum::<f64>() / vals.len() as f64
}

/// Format an f64 the way CPython `repr`/`json` does: shortest
/// round-trip digits, integral values
/// keep a trailing `.0`, exponents are padded to two digits with an
/// explicit sign, matching Python (`1e-05`, `1.5e+21`, `100.0`).
pub fn py_float(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    let (neg, digits, exp) = py_float_digits(v);
    let sign = if neg { "-" } else { "" };
    // CPython repr: decimal notation for -4 <= exp < 16, else scientific
    // with a bare mantissa and a signed, at-least-two-digit exponent.
    if (-4..16).contains(&exp) {
        let d = &digits;
        let body = if exp >= 0 {
            let e = exp as usize;
            if d.len() > e + 1 {
                format!("{}.{}", &d[..e + 1], &d[e + 1..])
            } else {
                format!("{}{}.0", d, "0".repeat(e + 1 - d.len()))
            }
        } else {
            format!("0.{}{}", "0".repeat((-exp - 1) as usize), d)
        };
        format!("{sign}{body}")
    } else {
        let mant = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits.clone()
        };
        format!(
            "{sign}{mant}e{}{:02}",
            if exp < 0 { "-" } else { "+" },
            exp.abs()
        )
    }
}

/// (negative, shortest digits, decimal exponent) for a finite nonzero
/// f64: the value is digits[0].digits[1..] * 10^exp. The digits are
/// found by precision probing: the smallest precision whose
/// correctly-rounded decimal parses back to the exact same f64. That
/// is exactly CPython repr's digit sequence (shortest round-trip,
/// closest at that length). Library shortest-formatters (ryu via
/// serde_json) occasionally emit a 16-digit form for a value whose
/// round-trip needs 17 digits (e.g. the f32-exact 1.6899000406265259),
/// so the digits are derived here, not taken from a library.
fn py_float_digits(v: f64) -> (bool, String, i32) {
    let a = v.abs();
    let mut out = String::new();
    for p in 0..=17usize {
        let s = format!("{:.*e}", p, a);
        if s.parse::<f64>() == Ok(a) {
            out = s;
            break;
        }
    }
    if out.is_empty() {
        out = format!("{:.17e}", a);
    }
    let (mant, exp) = out.split_once('e').expect("LowerExp always has e");
    let exp: i32 = exp.parse().expect("exponent parses");
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    (v.is_sign_negative(), digits, exp)
}

/// numpy `str()` of a 1-D float64 array, as the Python gate prints
/// `mean.round(1)` and anchor arrays: each element in Python float
/// style (integral values end with `.`), left-padded to the widest
/// element, space-separated, bracketed.
pub fn np_str_f64(vals: &[f64]) -> String {
    let parts: Vec<String> = vals
        .iter()
        .map(|&v| {
            if v == v.trunc() && v.abs() < 1e16 {
                format!("{v:.0}.")
            } else {
                let s = py_float(v);
                s.strip_suffix(".0").map(|m| format!("{m}.")).unwrap_or(s)
            }
        })
        .collect();
    let w = parts.iter().map(|p| p.len()).max().unwrap_or(0);
    let padded: Vec<String> = parts.iter().map(|p| format!("{p:>w$}")).collect();
    format!("[{}]", padded.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_half_even() {
        assert_eq!(py_round_i64(2.5), 2);
        assert_eq!(py_round_i64(3.5), 4);
        assert_eq!(py_round_i64(-2.5), -2);
        assert_eq!(py_round_i64(23.5), 24);
    }

    #[test]
    fn py_float_forms() {
        assert_eq!(py_float(1.0), "1.0");
        assert_eq!(py_float(0.6000000000000001), "0.6000000000000001");
        assert_eq!(py_float(1e-5), "1e-05");
        assert_eq!(py_float(235.0), "235.0");
        assert_eq!(py_float(28.642857142857142), "28.642857142857142");
    }

    #[test]
    fn median_and_percentile() {
        assert_eq!(np_median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(np_median(&[1.0, 2.0, 3.0, 4.0]), 2.5);
        assert_eq!(np_percentile(&[0.0, 10.0], 75.0), 7.5);
        assert_eq!(np_percentile(&[24.0, 24.0, 24.0], 75.0), 24.0);
    }

    #[test]
    fn hls_roundtrip() {
        let (h, l, s) = rgb_to_hls(168.0 / 255.0, 140.0 / 255.0, 180.0 / 255.0);
        let (r, g, b) = hls_to_rgb(h, l, s);
        assert!((r * 255.0 - 168.0).abs() < 1e-9);
        assert!((g * 255.0 - 140.0).abs() < 1e-9);
        assert!((b * 255.0 - 180.0).abs() < 1e-9);
    }

    #[test]
    fn np_str_matches_numpy_style() {
        assert_eq!(np_str_f64(&[168.0, 140.0, 180.0]), "[168. 140. 180.]");
        assert_eq!(np_str_f64(&[92.0, 41.0, 51.0]), "[92. 41. 51.]");
    }
}
