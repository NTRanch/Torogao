//! Shared classification rule: layer-name-census/1 (T3 / GAP-07).
//! The converter, the GLB measurer and the verifier all re-derive the
//! corrective classification by this exact rule.

use regex::Regex;
use std::sync::OnceLock;

fn angle_keyed() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.+_-?\d+(?:\.\d+)?_-?\d+(?:\.\d+)?_-?\d+(?:\.\d+)?$").unwrap())
}

pub fn is_corrective_bone(name: &str) -> bool {
    name.contains("補助") || name.to_lowercase().starts_with("corr")
}

pub fn is_corrective_shape(name: &str) -> bool {
    angle_keyed().is_match(name) || name.to_lowercase().contains("corr")
}

/// variation-carrier closed vocabulary (S-A2): carrier -> budget unit.
pub const VARIATION_UNITS: [(&str, &str); 4] = [
    ("panel", "channels"),
    ("kit", "parts"),
    ("redraw", "attachments"),
    ("deformer-set", "parameters"),
];

pub fn variation_unit(carrier: &str) -> Option<&'static str> {
    VARIATION_UNITS
        .iter()
        .find(|(c, _)| *c == carrier)
        .map(|(_, u)| *u)
}

/// Euclidean distance between two 3-vectors (math.dist).
pub fn dist3(a: &[f64], b: &[f64]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    let m = dx.abs().max(dy.abs()).max(dz.abs());
    if m == 0.0 {
        0.0
    } else {
        let (x, y, z) = (dx / m, dy / m, dz / m);
        m * (x * x + y * y + z * z).sqrt()
    }
}

pub fn pos3(v: &serde_json::Value) -> [f64; 3] {
    let a = v.as_array().cloned().unwrap_or_default();
    [
        a.first().map(crate::pyjson::as_f64).unwrap_or(0.0),
        a.get(1).map(crate::pyjson::as_f64).unwrap_or(0.0),
        a.get(2).map(crate::pyjson::as_f64).unwrap_or(0.0),
    ]
}
