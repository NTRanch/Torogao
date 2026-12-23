//! The text-code resolver.
//!
//! Message strings, branch comparisons, and label names embed
//! WOLF text codes. This resolver expands the *value* codes —
//! `\v[addr]` (variable), `\cself[n]` (the running event's self
//! variable), and `\udb[type:record:field]` (a database cell,
//! including a nested `\v[]` inside the reference) — and strips
//! the pure presentation codes (`\c[]`, `\f[]`, `\font[]`,
//! `\sp[]`, `\E`, …), keeping any text they wrap. That is exactly
//! the split the runtime needs: comparisons and label lookups
//! operate on resolved text; rendering belongs to the present
//! leg, which will re-resolve against the same state.
//!
//! Stored strings are never rewritten by resolution: code 122
//! stores its template verbatim, and resolution happens at the
//! point of use (message display, 112 comparison, 212 jump),
//! matching the original engine's behaviour.

use lanhua_data::GameData;
use lanhua_data::model::DB_ORDER;

use crate::interp::FrameView;

/// Maximum `\udb` nesting depth honoured before the reference is
/// left verbatim (a bound, per Tiger style — no unbounded
/// recursion on corpus text).
const MAX_DEPTH: usize = 8;

/// Resolve a text template against the current state and frame.
/// Unresolvable or malformed codes are left verbatim — resolution
/// is total and never panics.
pub fn resolve(template: &str, data: &GameData, frame: &dyn FrameView) -> String {
    resolve_depth(template, data, frame, 0)
}

fn resolve_depth(template: &str, data: &GameData, frame: &dyn FrameView, depth: usize) -> String {
    if depth > MAX_DEPTH || !template.contains('\\') {
        return template.to_string();
    }
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::with_capacity(template.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] != '\\' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // Escape sequence: read the code name (letters) after '\'.
        let mut j = i + 1;
        let mut name = String::new();
        while j < chars.len() && chars[j].is_ascii_alphabetic() {
            name.push(chars[j]);
            j += 1;
        }
        if name.is_empty() {
            // `\` followed by punctuation (\E handled below via
            // name "E"; things like `\.` or `\|`): drop the
            // backslash, keep the character.
            if j < chars.len() {
                out.push(chars[j]);
                i = j + 1;
            } else {
                i = j;
            }
            continue;
        }
        // Optional bracketed argument.
        let (arg, after) = if j < chars.len() && chars[j] == '[' {
            match find_close(&chars, j) {
                Some(close) => (
                    Some(chars[j + 1..close].iter().collect::<String>()),
                    close + 1,
                ),
                None => (None, j),
            }
        } else {
            (None, j)
        };
        match name.as_str() {
            "v" => {
                if let Some(a) = &arg {
                    if let Ok(n) = a.trim().parse::<i64>() {
                        out.push_str(&frame.read_int(n).to_string());
                    } else {
                        out.push_str(&verbatim(&chars, i, after));
                    }
                }
                i = after;
            }
            "cself" => {
                if let Some(a) = &arg {
                    if let Ok(n) = a.trim().parse::<i64>() {
                        out.push_str(&frame.read_self(n));
                    } else {
                        out.push_str(&verbatim(&chars, i, after));
                    }
                }
                i = after;
            }
            "udb" => {
                match arg {
                    Some(a) => {
                        let inner = resolve_depth(&a, data, frame, depth + 1);
                        match db_lookup(data, &inner) {
                            Some(v) => out.push_str(&v),
                            None => out.push_str(&verbatim(&chars, i, after)),
                        }
                    }
                    None => out.push_str(&verbatim(&chars, i, after)),
                }
                i = after;
            }
            "sp" => {
                // \sp[text]: a display variant; the wrapped text is
                // the value for comparison purposes.
                if let Some(a) = &arg {
                    out.push_str(&resolve_depth(a, data, frame, depth + 1));
                }
                i = after;
            }
            // Presentation-only codes: strip the code, keep
            // nothing (their argument is a parameter, not text).
            "c" | "f" | "font" | "E" | "e" | "size" | "color" => {
                i = after;
            }
            _ => {
                out.push_str(&verbatim(&chars, i, after));
                i = after;
            }
        }
    }
    out
}

fn verbatim(chars: &[char], from: usize, to: usize) -> String {
    chars[from..to.min(chars.len())].iter().collect()
}

/// Find the `]` matching the `[` at `open`, honouring nesting
/// (a `\udb[...]` reference can contain `\v[...]`).
fn find_close(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, c) in chars.iter().enumerate().skip(open) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// `\udb[type:record:field]` against `DataBase` (the database the
/// corpus's string tables live in: types 15 and 98 are DataBase
/// types). The field index maps through the project table's
/// `field_info` codes (1000+k = int storage k, 2000+k = string
/// storage k), the same mapping the data layer validates.
fn db_lookup(data: &GameData, inner: &str) -> Option<String> {
    let parts: Vec<&str> = inner.split(':').collect();
    if parts.len() == 2 {
        // The two-part form `\udb[T:R]` resolves to the record's
        // own data name (leg 4): DataBase type 98
        // (日本語文字列引数用単語) carries no fields at all — its
        // records are identified by name (rec11 = ドア, rec14 =
        // 門, ...), and the corpus's door/SE switches compare
        // against exactly those names.
        let type_id: usize = parts[0].trim().parse().ok()?;
        let record_id: usize = parts[1].trim().parse().ok()?;
        let db_index = DB_ORDER.iter().position(|n| *n == "DataBase")?;
        let project = data.projects.get(db_index)?;
        return project
            .types
            .get(type_id)?
            .data_names
            .get(record_id)
            .cloned();
    }
    if parts.len() != 3 {
        return None;
    }
    let type_id: usize = parts[0].trim().parse().ok()?;
    let record_id: usize = parts[1].trim().parse().ok()?;
    let field_id: usize = parts[2].trim().parse().ok()?;
    let db_index = DB_ORDER.iter().position(|n| *n == "DataBase")?;
    let db = data.databases.get(db_index)?;
    let project = data.projects.get(db_index)?;
    // The type must exist in the project table as well as the
    // database — the two are validated against each other by the
    // data layer, and a mismatch means no resolution.
    project.types.get(type_id)?;
    let dtype = db.types.get(type_id)?;
    let record = dtype.records.get(record_id)?;
    let info = dtype.field_info.get(field_id).copied()?;
    if (1000..2000).contains(&info) {
        let ordinal = usize::try_from(info - 1000).ok()?;
        record.ints.get(ordinal).map(|v| v.to_string())
    } else if (2000..3000).contains(&info) {
        let ordinal = usize::try_from(info - 2000).ok()?;
        record.strings.get(ordinal).cloned()
    } else {
        None
    }
}
