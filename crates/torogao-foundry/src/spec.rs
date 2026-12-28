//! serde_json::Value access helpers mirroring the Python
//! builders' loose dict access. Missing keys panic with the key
//! name — a malformed spec is a hard error in both builders.

use serde_json::Value;

pub fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key)
        .unwrap_or_else(|| panic!("spec key missing: {key}"))
}

pub fn f(v: &Value) -> f64 {
    v.as_f64()
        .unwrap_or_else(|| panic!("spec number expected, got {v}"))
}

pub fn fv(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap_or_else(|| panic!("spec array expected, got {v}"))
        .iter()
        .map(f)
        .collect()
}

pub fn s(v: &Value) -> String {
    v.as_str()
        .unwrap_or_else(|| panic!("spec string expected, got {v}"))
        .to_string()
}

pub fn arr(v: &Value) -> &Vec<Value> {
    v.as_array()
        .unwrap_or_else(|| panic!("spec array expected, got {v}"))
}
