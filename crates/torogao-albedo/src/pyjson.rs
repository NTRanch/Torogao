//! Serialisation of `serde_json::Value` in CPython `json.dumps`
//! style, so GLB JSON chunks and JSON sidecars byte-match the Python
//! originals: compact separators `(',', ':')`, or `indent=N` with
//! Python's newline layout, optional `sort_keys`, Python float
//! formatting, and `\uXXXX` escaping of non-ASCII (ensure_ascii).

use serde_json::Value;

use crate::py_float;

fn escape_into(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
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
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

fn write_value(v: &Value, indent: Option<usize>, sort_keys: bool, level: usize, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else {
                out.push_str(&py_float(n.as_f64().unwrap_or(0.0)));
            }
        }
        Value::String(s) => escape_into(s, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            match indent {
                None => {
                    out.push('[');
                    for (i, it) in items.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        write_value(it, indent, sort_keys, level, out);
                    }
                    out.push(']');
                }
                Some(ind) => {
                    let pad = " ".repeat(ind * (level + 1));
                    let close_pad = " ".repeat(ind * level);
                    out.push_str("[\n");
                    for (i, it) in items.iter().enumerate() {
                        if i > 0 {
                            out.push_str(",\n");
                        }
                        out.push_str(&pad);
                        write_value(it, indent, sort_keys, level + 1, out);
                    }
                    out.push('\n');
                    out.push_str(&close_pad);
                    out.push(']');
                }
            }
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            if sort_keys {
                entries.sort_by(|a, b| a.0.cmp(b.0));
            }
            match indent {
                None => {
                    out.push('{');
                    for (i, (k, val)) in entries.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        escape_into(k, out);
                        out.push(':');
                        write_value(val, indent, sort_keys, level, out);
                    }
                    out.push('}');
                }
                Some(ind) => {
                    let pad = " ".repeat(ind * (level + 1));
                    let close_pad = " ".repeat(ind * level);
                    out.push_str("{\n");
                    for (i, (k, val)) in entries.iter().enumerate() {
                        if i > 0 {
                            out.push_str(",\n");
                        }
                        out.push_str(&pad);
                        escape_into(k, out);
                        out.push_str(": ");
                        write_value(val, indent, sort_keys, level + 1, out);
                    }
                    out.push('\n');
                    out.push_str(&close_pad);
                    out.push('}');
                }
            }
        }
    }
}

/// CPython `json.dumps(v, separators=(',', ':'))`.
pub fn dumps_compact(v: &Value) -> String {
    let mut s = String::new();
    write_value(v, None, false, 0, &mut s);
    s
}

/// CPython `json.dumps(v, indent=ind, sort_keys=sort)`.
pub fn dumps_indent(v: &Value, ind: usize, sort_keys: bool) -> String {
    let mut s = String::new();
    write_value(v, Some(ind), sort_keys, 0, &mut s);
    s
}
