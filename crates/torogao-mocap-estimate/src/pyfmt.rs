//! CPython-compatible JSON writing for the stage meta document:
//! `json.dump(meta, indent=1, sort_keys=True)` byte-for-byte —
//! one-space indent, `": "` separators, CPython `repr` float
//! formatting, `ensure_ascii` string escaping. The meta key set is
//! the estimator's fixed contract, so the writer is a small
//! purpose-built formatter, not a general JSON library.

use crate::{ESTIMATOR_NAME, RUNNING_MODE, StageData, WORLD_FRAME};

/// CPython `repr(float)`: shortest round-trip digit sequence
/// (Rust's `{:e}` yields the same unique shortest digits),
/// rendered fixed when the decimal point position p satisfies
/// -4 < p <= 16, scientific (`e±XX`, at least two exponent digits)
/// otherwise; integral values keep a trailing `.0`.
pub fn py_float_repr(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    if !v.is_finite() {
        // json.dump would emit NaN/Infinity (invalid JSON); the
        // estimator's meta never carries them.
        return v.to_string();
    }
    let sci = format!("{:e}", v.abs());
    let (mant, exp_s) = sci.split_once('e').expect("LowerExp always has e");
    let exp: i32 = exp_s.parse().expect("exponent parses");
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    // value = digits[0].digits[1..] * 10^exp; the decimal point
    // sits after `point` digits in plain notation.
    let point = exp + 1;
    let sign = if v < 0.0 { "-" } else { "" };
    if (-4) < point && point <= 16 {
        let mut s = String::from(sign);
        if point <= 0 {
            s.push_str("0.");
            for _ in 0..-point {
                s.push('0');
            }
            s.push_str(&digits);
        } else if (point as usize) >= digits.len() {
            s.push_str(&digits);
            for _ in 0..(point as usize - digits.len()) {
                s.push('0');
            }
            s.push_str(".0");
        } else {
            s.push_str(&digits[..point as usize]);
            s.push('.');
            s.push_str(&digits[point as usize..]);
        }
        s
    } else {
        let mut s = String::from(sign);
        s.push_str(&digits[..1]);
        if digits.len() > 1 {
            s.push('.');
            s.push_str(&digits[1..]);
        }
        let e = point - 1;
        s.push('e');
        s.push_str(if e < 0 { "-" } else { "+" });
        s.push_str(&format!("{:02}", e.abs()));
        s
    }
}

/// CPython `json.dumps(s)` with ensure_ascii: quote, escape the
/// JSON specials, `\uXXXX` for non-ASCII (surrogate pairs above
/// the BMP, as CPython emits).
pub fn py_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if (c as u32) < 0x7f => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
        }
    }
    out.push('"');
    out
}

/// The meta document bytes: `json.dump(meta, f, indent=1,
/// sort_keys=True)`, no trailing newline.
pub fn meta_json(data: &StageData) -> String {
    let fields: [(&str, String); 10] = [
        ("estimator", py_json_string(ESTIMATOR_NAME)),
        ("frames", data.frames().to_string()),
        ("height", data.height.to_string()),
        ("model_file", py_json_string(&data.model_file)),
        ("model_sha256", py_json_string(&data.model_sha256)),
        ("running_mode", py_json_string(RUNNING_MODE)),
        ("src_fps", py_float_repr(data.src_fps)),
        ("src_frames", data.src_frames.to_string()),
        ("width", data.width.to_string()),
        ("world_frame", py_json_string(WORLD_FRAME)),
    ];
    // Keys are listed in sorted order already (the dict the Python
    // built, dumped with sort_keys=True).
    let mut out = String::from("{\n");
    for (i, (k, v)) in fields.iter().enumerate() {
        out.push_str(&format!(" \"{k}\": {v}"));
        if i + 1 < fields.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push('}');
    out
}
