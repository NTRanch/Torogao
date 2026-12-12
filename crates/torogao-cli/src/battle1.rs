//! The battle/1 shared-core spec (Extraction→Adaptation
//! programme, Lane B1 spec of record), bundled by torogao:
//! a self-contained Rust port of the spec's reference
//! implementation (`reference/battle.py`), line-for-line in
//! check order and refusal codes. Torogao bundles the SPEC
//! (`specs/battle/1.0/`); it does not depend on any other
//! engine's implementation, and no other engine depends on
//! this one (independence ruling, 2026-12-01).
//!
//! Canonical serialisation: JSON, keys sorted at every depth,
//! separators (",", ":"), UTF-8, exactly one trailing newline.
//! All quantities are integers (milli-units where a multiplier
//! is needed: 1000 == x1.0); division is floor division
//! throughout; a float anywhere is refused (`E_NON_INTEGER`
//! at the field check, as in the reference).
//!
//! Registry faces (T7 `combat` namespace, snake_case per the
//! T7 convention — see the Lane A census note):
//! `battle_table_validate` and `battle_evaluate`.

use serde_json::{Map, Value, json};

use crate::registry::ToolResult;

/// The format name every battle/1 table carries.
pub const FORMAT: &str = "battle/1";

/// A named refusal, carrying the spec's code.
#[derive(Debug, Clone)]
pub struct Refusal {
    /// The spec refusal code (e.g. `E_FIX_PRODUCT_MISMATCH`).
    pub code: &'static str,
    /// Human-readable detail, shaped as the reference's.
    pub detail: String,
}

impl Refusal {
    fn new(code: &'static str, detail: impl Into<String>) -> Refusal {
        Refusal {
            code,
            detail: detail.into(),
        }
    }
}

/// A fallible battle/1 operation.
pub type BResult<T> = Result<T, Refusal>;

const RESOURCES: [&str; 3] = ["hp", "sp", "discipline"];
const COST_TYPES: [&str; 3] = ["sp", "hp", "none"];
const TIMEPOINTS: [&str; 6] = [
    "on_apply",
    "begin_turn",
    "end_turn",
    "on_hit",
    "on_suffer",
    "never",
];
const PHASE_ORDER: [&str; 5] = ["begin_turn", "pre_handle", "handle", "judge", "end_turn"];

// ------------------------------------------------------------ canonical form

/// Serialise a value to the canonical byte form. Floats are
/// refused (`E_NON_INTEGER`): a battle/1 artefact holds
/// integers only.
pub fn canonical_bytes(value: &Value) -> BResult<Vec<u8>> {
    let mut out = String::new();
    write_canonical(value, &mut out)?;
    out.push('\n');
    Ok(out.into_bytes())
}

fn write_canonical(value: &Value, out: &mut String) -> BResult<()> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else {
                return Err(Refusal::new("E_NON_INTEGER", "float in artefact"));
            }
        }
        Value::String(s) => write_json_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            // Canonical form sorts keys at every depth, so sort
            // explicitly here: the Map backend's iteration order
            // is a property of the build graph, not of this
            // writer. serde_json's Map is a BTreeMap only while
            // its `preserve_order` feature is off, and feature
            // unification turns that feature on for every crate
            // in a build that includes one requesting it
            // (torogao-canon-gap does), after which iteration is
            // insertion order and an unsorted writer emits the
            // evaluator's insertion order instead of the
            // reference's sorted order. `str` ordering is
            // bytewise, which for UTF-8 is code-point order —
            // the reference's `sort_keys` order.
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_string(k, out);
                out.push(':');
                write_canonical(v, out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

fn write_json_string(s: &str, out: &mut String) {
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
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Parse bytes -> value, refusing non-canonical input so
/// round-trip byte-identity is a property of the parser.
pub fn parse(data: &[u8]) -> BResult<Value> {
    let text = std::str::from_utf8(data)
        .map_err(|_| Refusal::new("E_NON_CANONICAL", "input is not valid UTF-8"))?;
    let obj: Value = serde_json::from_str(text)
        .map_err(|e| Refusal::new("E_NON_CANONICAL", format!("invalid JSON: {e}")))?;
    if canonical_bytes(&obj)? != data {
        return Err(Refusal::new(
            "E_NON_CANONICAL",
            "input is not in canonical form",
        ));
    }
    Ok(obj)
}

// ------------------------------------------------------------ helpers

fn int_field(v: Option<&Value>, code: &'static str, field: &str) -> BResult<i128> {
    match v {
        Some(Value::Number(n)) if n.as_i64().is_some() || n.as_u64().is_some() => Ok(n
            .as_i64()
            .map(i128::from)
            .unwrap_or_else(|| n.as_u64().unwrap() as i128)),
        _ => Err(Refusal::new(code, format!("{field} must be an integer"))),
    }
}

fn get<'a>(obj: &'a Value, key: &str) -> Option<&'a Value> {
    obj.as_object().and_then(|m| m.get(key))
}

fn rows_of(t: &Value) -> BResult<&Vec<Value>> {
    match get(t, "rows") {
        Some(Value::Array(rows)) => Ok(rows),
        _ => Err(Refusal::new("E_SHAPE", "rows must be a list")),
    }
}

fn check_header(t: &Value, kind: &str) -> BResult<()> {
    if !t.is_object() || get(t, "format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(Refusal::new("E_FORMAT", "missing or wrong format name"));
    }
    if get(t, "kind").and_then(Value::as_str) != Some(kind) {
        return Err(Refusal::new("E_KIND", format!("expected kind {kind}")));
    }
    if !matches!(get(t, "rows"), Some(Value::Array(_))) {
        return Err(Refusal::new("E_SHAPE", "rows must be a list"));
    }
    Ok(())
}

fn ids(rows: &[Value]) -> BResult<Vec<String>> {
    let mut seen: Vec<String> = Vec::new();
    for r in rows {
        let id = get(r, "id").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() {
            return Err(Refusal::new("E_SHAPE", "row id must be a non-empty string"));
        }
        if seen.iter().any(|s| s == id) {
            return Err(Refusal::new("E_DUPLICATE_ID", id));
        }
        seen.push(id.to_string());
    }
    Ok(seen)
}

fn obj_map(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

fn int_value(v: i128) -> Value {
    if let Ok(i) = i64::try_from(v) {
        json!(i)
    } else {
        json!(v as u64)
    }
}

fn res_map(v: &Value) -> [i128; 3] {
    RESOURCES.map(|r| {
        get(v, r)
            .and_then(|x| x.as_i64())
            .map(i128::from)
            .unwrap_or(0)
    })
}

fn res_obj(vals: [i128; 3]) -> Value {
    obj_map(vec![
        ("hp", int_value(vals[0])),
        ("sp", int_value(vals[1])),
        ("discipline", int_value(vals[2])),
    ])
}

// ------------------------------------------------------------ difficulty

/// Validate a `difficulty` table (M-05), including the
/// product rule: `combined_milli` must multiply out.
pub fn validate_difficulty(t: &Value) -> BResult<()> {
    check_header(t, "difficulty")?;
    let rows = rows_of(t)?;
    ids(rows)?;
    for r in rows {
        let id = get(r, "id").and_then(Value::as_str).unwrap_or("");
        let f = get(r, "fixes");
        if !matches!(f, Some(Value::Object(_))) {
            return Err(Refusal::new("E_SHAPE", "fixes must be an object"));
        }
        let mut prod: i128 = 1;
        for k in ["hp_milli", "damage_milli", "attack_rate_milli"] {
            let v = int_field(f.and_then(|f| get(f, k)), "E_NON_INTEGER", k)?;
            if v <= 0 {
                return Err(Refusal::new("E_FIX_NONPOSITIVE", format!("{id}.{k}")));
            }
            prod *= v;
        }
        let product = prod.div_euclid(1_000_000);
        let declared = int_field(get(r, "combined_milli"), "E_NON_INTEGER", "combined_milli")?;
        if declared != product {
            return Err(Refusal::new(
                "E_FIX_PRODUCT_MISMATCH",
                format!("{id} declares {declared}, fixes multiply out to {product}"),
            ));
        }
    }
    Ok(())
}

/// Apply one difficulty row over base stats, floored per stat.
pub fn apply_difficulty(base: &Value, row: &Value) -> Value {
    let f = get(row, "fixes").cloned().unwrap_or(Value::Null);
    let one = |stat: &str, fix: &str| {
        let b = get(base, stat).and_then(Value::as_i64).unwrap_or(0) as i128;
        let m = get(&f, fix).and_then(Value::as_i64).unwrap_or(0) as i128;
        int_value((b * m).div_euclid(1000))
    };
    obj_map(vec![
        ("hp", one("hp", "hp_milli")),
        ("damage", one("damage", "damage_milli")),
        ("attack_rate", one("attack_rate", "attack_rate_milli")),
    ])
}

// ------------------------------------------------------------ skills

/// Validate a `skill` table (M-06).
pub fn validate_skills(t: &Value) -> BResult<()> {
    check_header(t, "skill")?;
    let rows = rows_of(t)?;
    ids(rows)?;
    for r in rows {
        let id = get(r, "id").and_then(Value::as_str).unwrap_or("");
        let cost_type = get(r, "cost_type").and_then(Value::as_str).unwrap_or("");
        if !COST_TYPES.contains(&cost_type) {
            return Err(Refusal::new("E_SKILL_COST_TYPE", id));
        }
        for k in [
            "cost_amount",
            "cast_time_ticks",
            "need_time_ticks",
            "cooldown_ticks",
            "range",
        ] {
            let v = int_field(get(r, k), "E_NON_INTEGER", k)?;
            if v < 0 {
                return Err(Refusal::new("E_SKILL_NEGATIVE_FIELD", format!("{id}.{k}")));
            }
        }
        if cost_type == "none"
            && int_field(get(r, "cost_amount"), "E_NON_INTEGER", "cost_amount")? != 0
        {
            return Err(Refusal::new(
                "E_SKILL_COST_TYPE",
                format!("{id}: none cost with amount"),
            ));
        }
    }
    Ok(())
}

// ------------------------------------------------------------ combos

/// Validate a `combo` table (M-07) against the bundle's
/// skill ids.
pub fn validate_combos(t: &Value, skill_ids: &[String]) -> BResult<()> {
    check_header(t, "combo")?;
    let rows = rows_of(t)?;
    ids(rows)?;
    for r in rows {
        let id = get(r, "id").and_then(Value::as_str).unwrap_or("");
        let steps = match get(r, "steps") {
            Some(Value::Array(s)) if !s.is_empty() => s,
            _ => return Err(Refusal::new("E_COMBO_EMPTY", id)),
        };
        let mut prev_end: i128 = -1;
        for s in steps {
            let sid = get(s, "skill_id").and_then(Value::as_str).unwrap_or("");
            if !skill_ids.iter().any(|x| x == sid) {
                return Err(Refusal::new("E_COMBO_UNKNOWN_SKILL", sid));
            }
            let a = int_field(
                get(s, "window_start_tick"),
                "E_NON_INTEGER",
                "window_start_tick",
            )?;
            let b = int_field(
                get(s, "window_end_tick"),
                "E_NON_INTEGER",
                "window_end_tick",
            )?;
            if a < 0 || b <= a {
                return Err(Refusal::new("E_COMBO_WINDOW", id));
            }
            if a <= prev_end {
                return Err(Refusal::new("E_COMBO_WINDOW_ORDER", id));
            }
            prev_end = b;
        }
    }
    Ok(())
}

// ------------------------------------------------------------ buffs (M-28)

/// Validate a `buff` table (M-28).
pub fn validate_buffs(t: &Value) -> BResult<()> {
    check_header(t, "buff")?;
    let rows = rows_of(t)?;
    let all_ids = ids(rows)?;
    let mut series_max: Vec<(String, i128)> = Vec::new();
    for r in rows {
        let id = get(r, "id").and_then(Value::as_str).unwrap_or("");
        let ms = int_field(get(r, "max_stack"), "E_NON_INTEGER", "max_stack")?;
        if ms < 1 {
            return Err(Refusal::new("E_BUFF_MAX_STACK", id));
        }
        let sid = get(r, "series_id").and_then(Value::as_str).unwrap_or("");
        if sid.is_empty() {
            return Err(Refusal::new("E_SHAPE", "series_id required"));
        }
        if let Some((_, prev)) = series_max.iter().find(|(s, _)| s == sid) {
            if *prev != ms {
                return Err(Refusal::new("E_BUFF_SERIES_MAX_CONFLICT", sid));
            }
        } else {
            series_max.push((sid.to_string(), ms));
        }
        for k in ["trigger_timepoint", "tick_timepoint"] {
            let tp = get(r, k).and_then(Value::as_str).unwrap_or("");
            if !TIMEPOINTS.contains(&tp) {
                return Err(Refusal::new("E_BUFF_TIMEPOINT", format!("{id}.{k}")));
            }
        }
        for k in ["required_buff_id", "blocked_buff_id"] {
            if let Some(v) = get(r, k) {
                if !v.is_null() {
                    let vs = v.as_str().unwrap_or("");
                    if !all_ids.iter().any(|x| x == vs) {
                        return Err(Refusal::new("E_BUFF_GATE_UNKNOWN", format!("{id}.{k}")));
                    }
                }
            }
        }
        let req = get(r, "required_buff_id");
        if matches!(req, Some(v) if !v.is_null()) && req == get(r, "blocked_buff_id") {
            return Err(Refusal::new("E_BUFF_GATE_CONTRADICTION", id));
        }
        let per = get(r, "per_stack");
        if !matches!(per, Some(Value::Object(_))) {
            return Err(Refusal::new("E_SHAPE", "per_stack required"));
        }
        if let Some(Value::Object(per_map)) = per {
            for (k, v) in per_map {
                int_field(Some(v), "E_NON_INTEGER", &format!("per_stack.{k}"))?;
            }
        }
        if let Some(ab) = get(r, "absorb") {
            if !ab.is_null() {
                if !ab.is_object() {
                    return Err(Refusal::new("E_SHAPE", "absorb must be an object"));
                }
                for (_, d) in ab.as_object().unwrap() {
                    if !d.is_object() {
                        return Err(Refusal::new("E_SHAPE", "absorb entry must be an object"));
                    }
                    for (res, pct) in d.as_object().unwrap() {
                        if !RESOURCES.contains(&res.as_str()) {
                            return Err(Refusal::new("E_BUFF_ABSORB_RESOURCE", res.clone()));
                        }
                        let p = int_field(Some(pct), "E_NON_INTEGER", "absorb percent")?;
                        if !(0..=100).contains(&p) {
                            return Err(Refusal::new("E_BUFF_ABSORB_RANGE", res.clone()));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// BuffSum x stack: per-stack fields and absorb percents
/// multiplied by the stack; a stack above the series max is
/// refused.
pub fn buff_sum(buff_row: &Value, stack: i128) -> BResult<Value> {
    if stack < 0 {
        return Err(Refusal::new("E_BUFF_STACK_RANGE", "stack"));
    }
    let max = int_field(get(buff_row, "max_stack"), "E_NON_INTEGER", "max_stack")?;
    if stack > max {
        let id = get(buff_row, "id").and_then(Value::as_str).unwrap_or("");
        return Err(Refusal::new(
            "E_BUFF_STACK_EXCEEDS_SERIES_MAX",
            format!("{id} stack {stack} > max_stack {max}"),
        ));
    }
    let mut per_out = Map::new();
    if let Some(Value::Object(per)) = get(buff_row, "per_stack") {
        for (k, v) in per {
            let n = v.as_i64().unwrap_or(0) as i128;
            per_out.insert(k.clone(), int_value(n * stack));
        }
    }
    let mut absorb_out = Map::new();
    if let Some(Value::Object(ab)) = get(buff_row, "absorb") {
        for (user, d) in ab {
            let mut entry = Map::new();
            if let Value::Object(dm) = d {
                for (res, pct) in dm {
                    let n = pct.as_i64().unwrap_or(0) as i128;
                    entry.insert(res.clone(), int_value(n * stack));
                }
            }
            absorb_out.insert(user.clone(), Value::Object(entry));
        }
    }
    Ok(obj_map(vec![
        ("per_stack_total", Value::Object(per_out)),
        ("absorb", Value::Object(absorb_out)),
    ]))
}

/// The required/blocked application gate for one buff row.
pub fn buff_gate(buff_row: &Value, active: &[String]) -> BResult<bool> {
    if let Some(req) = get(buff_row, "required_buff_id") {
        if !req.is_null() {
            let rs = req.as_str().unwrap_or("");
            if !active.iter().any(|x| x == rs) {
                return Err(Refusal::new("E_BUFF_GATE_REQUIRED_MISSING", rs));
            }
        }
    }
    if let Some(blk) = get(buff_row, "blocked_buff_id") {
        if !blk.is_null() {
            let bs = blk.as_str().unwrap_or("");
            if active.iter().any(|x| x == bs) {
                return Err(Refusal::new("E_BUFF_GATE_BLOCKED_PRESENT", bs));
            }
        }
    }
    Ok(true)
}

// ------------------------------------------------------------ elite effects

/// Validate an `elite_effect` table (M-10) against the
/// bundle's buff ids.
pub fn validate_elite_effects(t: &Value, buff_ids: &[String]) -> BResult<()> {
    check_header(t, "elite_effect")?;
    let rows = rows_of(t)?;
    ids(rows)?;
    for r in rows {
        let id = get(r, "id").and_then(Value::as_str).unwrap_or("");
        let bid = get(r, "buff_id").and_then(Value::as_str).unwrap_or("");
        if !buff_ids.iter().any(|x| x == bid) {
            return Err(Refusal::new("E_ELITE_UNKNOWN_BUFF", bid));
        }
        let st = int_field(get(r, "stack"), "E_NON_INTEGER", "stack")?;
        if st < 1 {
            return Err(Refusal::new("E_ELITE_STACK", id));
        }
    }
    Ok(())
}

// ------------------------------------------------------------ stat block (M-27)

/// Total = Upgraded + Buffed, per resource.
pub fn total_percent(upgraded: &Value, buffed: &Value) -> Value {
    let u = res_map(upgraded);
    let b = res_map(buffed);
    res_obj([u[0] + b[0], u[1] + b[1], u[2] + b[2]])
}

/// actual max = floor(base_max * (100 + Total%) / 100).
pub fn actual_max(base_max: &Value, total_pct: &Value) -> Value {
    let b = res_map(base_max);
    let t = res_map(total_pct);
    res_obj([
        (b[0] * (100 + t[0])).div_euclid(100),
        (b[1] * (100 + t[1])).div_euclid(100),
        (b[2] * (100 + t[2])).div_euclid(100),
    ])
}

fn actual_max_arr(base_max: &Value, total_pct: &Value) -> [i128; 3] {
    res_map(&actual_max(base_max, total_pct))
}

/// RULE-RESCALE-ASYMMETRY: on a total-percent increase, HP
/// and SP currents scale by new/old actual max (floored);
/// the discipline current does NOT scale. On decrease or
/// equality nothing scales. Currents clamp to [0, actual_max].
pub fn apply_total_change(state: &Value, new_total_pct: &Value) -> Value {
    let base_max = get(state, "base_max").cloned().unwrap_or(Value::Null);
    let old_total = get(state, "total_percent").cloned().unwrap_or(Value::Null);
    let old_am = actual_max_arr(&base_max, &old_total);
    let new_am = actual_max_arr(&base_max, new_total_pct);
    let mut cur = res_map(get(state, "current").unwrap_or(&Value::Null));
    let old_t = res_map(&old_total);
    let new_t = res_map(new_total_pct);
    for i in 0..2 {
        // hp, sp only — discipline deliberately absent.
        if new_t[i] > old_t[i] {
            cur[i] = if old_am[i] != 0 {
                (cur[i] * new_am[i]).div_euclid(old_am[i])
            } else {
                cur[i]
            };
        }
    }
    for i in 0..3 {
        cur[i] = cur[i].clamp(0, new_am[i]);
    }
    obj_map(vec![
        ("base_max", base_max),
        ("current", res_obj(cur)),
        ("total_percent", new_total_pct.clone()),
        ("actual_max", res_obj(new_am)),
    ])
}

/// Check one statblock transition case against the algebra.
pub fn check_transition(case: &Value) -> BResult<Value> {
    let before = get(case, "before").cloned().unwrap_or(Value::Null);
    let after_total = get(case, "after_total_percent")
        .cloned()
        .unwrap_or(Value::Null);
    let got = apply_total_change(&before, &after_total);
    let exp = get(case, "expected_current")
        .cloned()
        .unwrap_or(Value::Null);
    let got_cur = res_map(get(&got, "current").unwrap_or(&Value::Null));
    let exp_cur = res_map(&exp);
    for i in 0..3 {
        if got_cur[i] != exp_cur[i] {
            let before_total = get(&before, "total_percent")
                .cloned()
                .unwrap_or(Value::Null);
            if RESOURCES[i] == "discipline" && res_map(&after_total)[2] > res_map(&before_total)[2]
            {
                return Err(Refusal::new(
                    "E_RESCALE_DISCIPLINE_SCALED",
                    "discipline current scaled on total increase",
                ));
            }
            return Err(Refusal::new("E_STAT_TRANSITION_MISMATCH", RESOURCES[i]));
        }
    }
    Ok(got)
}

/// BeginTurn recovery: HP += Total.HPRecovery; SP += own +
/// Total.SPRecovery; discipline unchanged; clamped.
pub fn begin_turn_recovery(state: &Value, own_sp_recovery: i128, total_recovery: &Value) -> Value {
    let base_max = get(state, "base_max").cloned().unwrap_or(Value::Null);
    let total_pct = get(state, "total_percent").cloned().unwrap_or(Value::Null);
    let am = actual_max_arr(&base_max, &total_pct);
    let mut cur = res_map(get(state, "current").unwrap_or(&Value::Null));
    let tr = res_map(total_recovery);
    cur[0] = (cur[0] + tr[0]).clamp(0, am[0]);
    cur[1] = (cur[1] + own_sp_recovery + tr[1]).clamp(0, am[1]);
    let mut out = state.as_object().cloned().unwrap_or_default();
    out.insert("current".to_string(), res_obj(cur));
    out.insert("actual_max".to_string(), res_obj(am));
    Value::Object(out)
}

// ------------------------------------------------------------ phase FSM + judge

/// Validate the `phase_fsm` table (M-27 section 8 of the spec).
pub fn validate_phases(t: &Value) -> BResult<()> {
    check_header(t, "phase_fsm")?;
    let rows = rows_of(t)?;
    if rows.len() != 1 {
        return Err(Refusal::new("E_SHAPE", "phase_fsm carries exactly one row"));
    }
    let r = &rows[0];
    let order: Vec<&str> = match get(r, "order") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    if order != PHASE_ORDER {
        return Err(Refusal::new(
            "E_PHASE_ORDER",
            format!("phase order must be {}", PHASE_ORDER.join(",")),
        ));
    }
    if get(r, "judge_removal_before_verdict") != Some(&Value::Bool(true)) {
        return Err(Refusal::new(
            "E_JUDGE_ORDER",
            "judge phase must remove the dead before the verdict",
        ));
    }
    Ok(())
}

/// Judge-after-removal: remove hp <= 0 first, then verdict
/// over the survivors.
pub fn judge(participants: &[Value]) -> Value {
    let mut removed: Vec<Value> = Vec::new();
    let mut sides: Vec<&str> = Vec::new();
    for p in participants {
        let hp = get(p, "hp").and_then(Value::as_i64).unwrap_or(0);
        if hp <= 0 {
            removed.push(json!(get(p, "id").and_then(Value::as_str).unwrap_or("")));
        } else {
            sides.push(get(p, "side").and_then(Value::as_str).unwrap_or(""));
        }
    }
    let verdict = if !sides.contains(&"player") {
        "defeated"
    } else if !sides.contains(&"enemy") {
        "win"
    } else {
        "in_battle"
    };
    obj_map(vec![
        ("removed", Value::Array(removed)),
        ("verdict", json!(verdict)),
    ])
}

// ------------------------------------------------------------ frame rows + sim

/// Validate a `frame_row` table (M-39).
pub fn validate_frame_rows(t: &Value) -> BResult<()> {
    check_header(t, "frame_row")?;
    let rows = rows_of(t)?;
    ids(rows)?;
    for r in rows {
        let id = get(r, "id").and_then(Value::as_str).unwrap_or("");
        for k in [
            "damage",
            "hit_stun_frames",
            "invincibility_frames",
            "knockback_milli",
        ] {
            let v = int_field(get(r, k), "E_NON_INTEGER", k)?;
            if v < 0 {
                let code = if k.ends_with("_frames") {
                    "E_NEGATIVE_FRAMES"
                } else {
                    "E_FRAME_ROW_NEGATIVE"
                };
                return Err(Refusal::new(code, format!("{id}.{k}")));
            }
        }
    }
    Ok(())
}

/// The deterministic frame sim: hits in ascending order; a
/// hit inside the invincibility window is a no-op.
pub fn frame_sim(row: &Value, target_hp: i128, hits: &[i128]) -> BResult<Value> {
    let damage = get(row, "damage").and_then(Value::as_i64).unwrap_or(0) as i128;
    let stun = get(row, "hit_stun_frames")
        .and_then(Value::as_i64)
        .unwrap_or(0) as i128;
    let inv = get(row, "invincibility_frames")
        .and_then(Value::as_i64)
        .unwrap_or(0) as i128;
    let kb = get(row, "knockback_milli")
        .and_then(Value::as_i64)
        .unwrap_or(0) as i128;
    let mut sorted: Vec<i128> = hits.to_vec();
    sorted.sort_unstable();
    let mut hp = target_hp;
    let mut stun_until: i128 = -1;
    let mut invincible_until: i128 = -1;
    let mut knockback_total: i128 = 0;
    let mut landed: i128 = 0;
    for frame in sorted {
        if frame < 0 {
            return Err(Refusal::new("E_NEGATIVE_FRAMES", "hit frame"));
        }
        if frame < invincible_until {
            continue;
        }
        hp = (hp - damage).max(0);
        landed += 1;
        stun_until = frame + stun;
        invincible_until = frame + inv;
        knockback_total += kb;
    }
    Ok(obj_map(vec![
        ("hp", int_value(hp)),
        ("landed_hits", int_value(landed)),
        ("stun_until", int_value(stun_until)),
        ("invincible_until", int_value(invincible_until)),
        ("knockback_total_milli", int_value(knockback_total)),
    ]))
}

// ------------------------------------------------------------ subsystem seam

/// Validate the `subsystem` seam table (M-14).
pub fn validate_subsystem(t: &Value) -> BResult<()> {
    check_header(t, "subsystem")?;
    let rows = rows_of(t)?;
    if rows.len() != 1 {
        return Err(Refusal::new("E_SHAPE", "subsystem carries exactly one row"));
    }
    let r = &rows[0];
    for k in ["cast_ref", "economy_ref"] {
        let v = get(r, k).and_then(Value::as_str).unwrap_or("");
        if v.is_empty() {
            return Err(Refusal::new(
                "E_SUBSYSTEM_SEAM",
                format!("{k} must name the shared boundary"),
            ));
        }
    }
    for k in ["reward_currency", "entry_currency"] {
        let v = get(r, k).and_then(Value::as_str).unwrap_or("");
        if v.is_empty() {
            return Err(Refusal::new("E_SUBSYSTEM_SEAM", format!("{k} required")));
        }
    }
    if get(r, "shares_cast") != Some(&Value::Bool(true))
        || get(r, "shares_economy") != Some(&Value::Bool(true))
    {
        return Err(Refusal::new(
            "E_SUBSYSTEM_SEAM",
            "battle is a subsystem: cast and economy are shared, not copied",
        ));
    }
    Ok(())
}

// ------------------------------------------------------------ dispatch

/// Standalone validation for the kinds that need no
/// cross-table input (the reference's `VALIDATORS` table).
pub fn validate_table(t: &Value) -> BResult<()> {
    let kind = if t.is_object() {
        get(t, "kind").and_then(Value::as_str).unwrap_or("")
    } else {
        ""
    };
    match kind {
        "difficulty" => validate_difficulty(t),
        "skill" => validate_skills(t),
        "phase_fsm" => validate_phases(t),
        "subsystem" => validate_subsystem(t),
        "frame_row" => validate_frame_rows(t),
        "buff" => validate_buffs(t),
        _ => Err(Refusal::new(
            "E_KIND",
            format!("standalone validation not defined for {kind}"),
        )),
    }
}

/// Validate one parsed table, running the cross-table
/// validators when companion tables are supplied (combos
/// against skills, elite effects against buffs; case tables
/// reproduce their expectations through the evaluators).
pub fn validate_any(
    t: &Value,
    skills: Option<&Value>,
    buffs: Option<&Value>,
    frame_rows: Option<&Value>,
) -> BResult<()> {
    let kind = get(t, "kind").and_then(Value::as_str).unwrap_or("");
    match kind {
        "combo" => {
            let s = skills
                .ok_or_else(|| Refusal::new("E_KIND", "combo validation needs the skill table"))?;
            validate_skills(s)?;
            let sids = ids(rows_of(s)?)?;
            validate_combos(t, &sids)
        }
        "elite_effect" => {
            let b = buffs.ok_or_else(|| {
                Refusal::new("E_KIND", "elite_effect validation needs the buff table")
            })?;
            validate_buffs(b)?;
            let bids = ids(rows_of(b)?)?;
            validate_elite_effects(t, &bids)
        }
        "statblock_cases" => {
            check_header(t, "statblock_cases")?;
            for c in rows_of(t)? {
                check_transition(c)?;
            }
            Ok(())
        }
        "recovery_cases" => {
            check_header(t, "recovery_cases")?;
            for c in rows_of(t)? {
                let got = begin_turn_recovery(
                    get(c, "state").unwrap_or(&Value::Null),
                    get(c, "own_sp_recovery")
                        .and_then(Value::as_i64)
                        .unwrap_or(0) as i128,
                    get(c, "total_recovery").unwrap_or(&Value::Null),
                );
                let got_cur = get(&got, "current").cloned().unwrap_or(Value::Null);
                if got_cur != get(c, "expected_current").cloned().unwrap_or(Value::Null) {
                    return Err(Refusal::new("E_STAT_TRANSITION_MISMATCH", "recovery case"));
                }
            }
            Ok(())
        }
        "judge_cases" => {
            check_header(t, "judge_cases")?;
            for c in rows_of(t)? {
                let parts = match get(c, "participants") {
                    Some(Value::Array(p)) => p.clone(),
                    _ => vec![],
                };
                let got = judge(&parts);
                let expect = obj_map(vec![
                    (
                        "removed",
                        get(c, "expected_removed").cloned().unwrap_or(Value::Null),
                    ),
                    (
                        "verdict",
                        get(c, "expected_verdict").cloned().unwrap_or(Value::Null),
                    ),
                ]);
                if got != expect {
                    return Err(Refusal::new("E_STAT_TRANSITION_MISMATCH", "judge case"));
                }
            }
            Ok(())
        }
        "frame_sim_cases" => {
            check_header(t, "frame_sim_cases")?;
            let fr = frame_rows.ok_or_else(|| {
                Refusal::new("E_KIND", "frame_sim_cases need the frame_row table")
            })?;
            validate_frame_rows(fr)?;
            for c in rows_of(t)? {
                let row_id = get(c, "row_id").and_then(Value::as_str).unwrap_or("");
                let row = rows_of(fr)?
                    .iter()
                    .find(|r| get(r, "id").and_then(Value::as_str) == Some(row_id))
                    .cloned()
                    .unwrap_or(Value::Null);
                let hits: Vec<i128> = match get(c, "hits") {
                    Some(Value::Array(h)) => {
                        h.iter().map(|x| x.as_i64().unwrap_or(0) as i128).collect()
                    }
                    _ => vec![],
                };
                let got = frame_sim(
                    &row,
                    get(c, "target_hp").and_then(Value::as_i64).unwrap_or(0) as i128,
                    &hits,
                )?;
                if got != get(c, "expected").cloned().unwrap_or(Value::Null) {
                    return Err(Refusal::new("E_STAT_TRANSITION_MISMATCH", "frame sim case"));
                }
            }
            Ok(())
        }
        "buff_application" => {
            let buff = get(t, "buff").cloned().unwrap_or(Value::Null);
            let stack = int_field(get(t, "stack"), "E_NON_INTEGER", "stack")?;
            buff_sum(&buff, stack)?;
            Ok(())
        }
        _ => validate_table(t),
    }
}

/// Run every evaluator over a full fixture set, mirroring
/// the reference gate runner's `evaluate_all()`: returns the
/// canonical bytes of all outputs. `tables` maps fixture
/// file stems to parsed tables.
pub fn evaluate_all(tables: &std::collections::BTreeMap<String, Value>) -> BResult<Vec<u8>> {
    let t = |name: &str| tables.get(name).cloned().unwrap_or(Value::Null);
    let skills = t("skills");
    let buffs = t("buffs");
    let frames = t("frame_rows");
    let mut out = Map::new();

    let diff = t("difficulty");
    let applied: Vec<Value> = rows_of(&diff)?
        .iter()
        .map(|r| apply_difficulty(&json!({"hp": 500, "damage": 40, "attack_rate": 90}), r))
        .collect();
    out.insert("difficulty_apply".to_string(), Value::Array(applied));

    let cases = t("statblock_cases");
    let mut statblock = Vec::new();
    for c in rows_of(&cases)? {
        statblock.push(check_transition(c)?);
    }
    out.insert("statblock".to_string(), Value::Array(statblock));

    let rec = t("recovery_cases");
    let mut recovery = Vec::new();
    for c in rows_of(&rec)? {
        let got = begin_turn_recovery(
            get(c, "state").unwrap_or(&Value::Null),
            get(c, "own_sp_recovery")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i128,
            get(c, "total_recovery").unwrap_or(&Value::Null),
        );
        if get(&got, "current").cloned().unwrap_or(Value::Null)
            != get(c, "expected_current").cloned().unwrap_or(Value::Null)
        {
            return Err(Refusal::new("E_STAT_TRANSITION_MISMATCH", "recovery case"));
        }
        recovery.push(got);
    }
    out.insert("recovery".to_string(), Value::Array(recovery));

    let jc = t("judge_cases");
    let mut judged = Vec::new();
    for c in rows_of(&jc)? {
        let parts = match get(c, "participants") {
            Some(Value::Array(p)) => p.clone(),
            _ => vec![],
        };
        let got = judge(&parts);
        let expect = obj_map(vec![
            (
                "removed",
                get(c, "expected_removed").cloned().unwrap_or(Value::Null),
            ),
            (
                "verdict",
                get(c, "expected_verdict").cloned().unwrap_or(Value::Null),
            ),
        ]);
        if got != expect {
            return Err(Refusal::new("E_STAT_TRANSITION_MISMATCH", "judge case"));
        }
        judged.push(got);
    }
    out.insert("judge".to_string(), Value::Array(judged));

    let buff_by_id = |bid: &str| {
        rows_of(&buffs)
            .map(|rows| {
                rows.iter()
                    .find(|r| get(r, "id").and_then(Value::as_str) == Some(bid))
                    .cloned()
                    .unwrap_or(Value::Null)
            })
            .unwrap_or(Value::Null)
    };
    out.insert(
        "buff_sum".to_string(),
        Value::Array(vec![
            buff_sum(&buff_by_id("buff_alpha"), 3)?,
            buff_sum(&buff_by_id("buff_beta"), 2)?,
        ]),
    );

    let sc = t("frame_sim_cases");
    let mut sims = Vec::new();
    for c in rows_of(&sc)? {
        let row_id = get(c, "row_id").and_then(Value::as_str).unwrap_or("");
        let row = rows_of(&frames)?
            .iter()
            .find(|r| get(r, "id").and_then(Value::as_str) == Some(row_id))
            .cloned()
            .unwrap_or(Value::Null);
        let hits: Vec<i128> = match get(c, "hits") {
            Some(Value::Array(h)) => h.iter().map(|x| x.as_i64().unwrap_or(0) as i128).collect(),
            _ => vec![],
        };
        let got = frame_sim(
            &row,
            get(c, "target_hp").and_then(Value::as_i64).unwrap_or(0) as i128,
            &hits,
        )?;
        if got != get(c, "expected").cloned().unwrap_or(Value::Null) {
            return Err(Refusal::new("E_STAT_TRANSITION_MISMATCH", "frame sim case"));
        }
        sims.push(got);
    }
    out.insert("frame_sim".to_string(), Value::Array(sims));

    let skill_ids = ids(rows_of(&skills)?)?;
    validate_combos(&t("combos"), &skill_ids)?;
    let buff_ids = ids(rows_of(&buffs)?)?;
    validate_elite_effects(&t("elite_effects"), &buff_ids)?;
    canonical_bytes(&Value::Object(out))
}

// ------------------------------------------------------------ registry faces

/// Bounded inputs: a battle/1 table is a small authoring
/// record (the T7 seat bound, as in `waves`).
const MAX_DOCUMENT_BYTES: usize = 262_144;

fn document_arg(args: &Value, key: &str) -> Result<String, ToolResult> {
    crate::registry::string_arg(args, key)
}

fn parse_document(document: &str) -> Result<Value, ToolResult> {
    if document.len() > MAX_DOCUMENT_BYTES {
        return Err(ToolResult::fail(
            "BATTLE-TOO-LARGE",
            &format!(
                "document too large: {} bytes (bound is {} bytes)",
                document.len(),
                MAX_DOCUMENT_BYTES
            ),
        ));
    }
    parse(document.as_bytes())
        .map_err(|r| ToolResult::fail(r.code, &format!("{}: {}", r.code, r.detail)))
}

fn opt_document(args: &Value, key: &str) -> Result<Option<Value>, ToolResult> {
    match args.get(key) {
        Some(Value::String(text)) if !text.is_empty() => Ok(Some(parse_document(text)?)),
        _ => Ok(None),
    }
}

/// `battle_table_validate`: parse + validate one battle/1
/// table; companion tables (`skills`, `buffs`, `frame_rows`)
/// enable the cross-table validators and case evaluators.
pub fn tool_battle_table_validate(args: &Value) -> ToolResult {
    let document = match document_arg(args, "document") {
        Ok(d) => d,
        Err(e) => return e,
    };
    let table = match parse_document(&document) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let skills = match opt_document(args, "skills") {
        Ok(v) => v,
        Err(e) => return e,
    };
    let buffs = match opt_document(args, "buffs") {
        Ok(v) => v,
        Err(e) => return e,
    };
    let frame_rows = match opt_document(args, "frame_rows") {
        Ok(v) => v,
        Err(e) => return e,
    };
    match validate_any(&table, skills.as_ref(), buffs.as_ref(), frame_rows.as_ref()) {
        Ok(()) => ToolResult::ok(json!({
            "valid": true,
            "kind": get(&table, "kind").cloned().unwrap_or(Value::Null),
        })),
        Err(r) => ToolResult::fail(r.code, &format!("{}: {}", r.code, r.detail)),
    }
}

/// `battle_evaluate`: run the algebra evaluators over one
/// case table (statblock / recovery / judge / frame-sim
/// cases) and return the canonical result text with its
/// sha256. Frame-sim cases take the `frame_rows` companion.
pub fn tool_battle_evaluate(args: &Value) -> ToolResult {
    let document = match document_arg(args, "document") {
        Ok(d) => d,
        Err(e) => return e,
    };
    let table = match parse_document(&document) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let frame_rows = match opt_document(args, "frame_rows") {
        Ok(v) => v,
        Err(e) => return e,
    };
    let kind = get(&table, "kind").and_then(Value::as_str).unwrap_or("");
    let results: BResult<Vec<Value>> = (|| {
        let mut out = Vec::new();
        match kind {
            "statblock_cases" => {
                check_header(&table, "statblock_cases")?;
                for c in rows_of(&table)? {
                    out.push(check_transition(c)?);
                }
            }
            "recovery_cases" => {
                check_header(&table, "recovery_cases")?;
                for c in rows_of(&table)? {
                    out.push(begin_turn_recovery(
                        get(c, "state").unwrap_or(&Value::Null),
                        get(c, "own_sp_recovery")
                            .and_then(Value::as_i64)
                            .unwrap_or(0) as i128,
                        get(c, "total_recovery").unwrap_or(&Value::Null),
                    ));
                }
            }
            "judge_cases" => {
                check_header(&table, "judge_cases")?;
                for c in rows_of(&table)? {
                    let parts = match get(c, "participants") {
                        Some(Value::Array(p)) => p.clone(),
                        _ => vec![],
                    };
                    out.push(judge(&parts));
                }
            }
            "frame_sim_cases" => {
                check_header(&table, "frame_sim_cases")?;
                let fr = frame_rows.as_ref().ok_or_else(|| {
                    Refusal::new("E_KIND", "frame_sim_cases need the frame_row table")
                })?;
                validate_frame_rows(fr)?;
                for c in rows_of(&table)? {
                    let row_id = get(c, "row_id").and_then(Value::as_str).unwrap_or("");
                    let row = rows_of(fr)?
                        .iter()
                        .find(|r| get(r, "id").and_then(Value::as_str) == Some(row_id))
                        .cloned()
                        .unwrap_or(Value::Null);
                    let hits: Vec<i128> = match get(c, "hits") {
                        Some(Value::Array(h)) => {
                            h.iter().map(|x| x.as_i64().unwrap_or(0) as i128).collect()
                        }
                        _ => vec![],
                    };
                    out.push(frame_sim(
                        &row,
                        get(c, "target_hp").and_then(Value::as_i64).unwrap_or(0) as i128,
                        &hits,
                    )?);
                }
            }
            _ => {
                return Err(Refusal::new(
                    "E_KIND",
                    format!("evaluation not defined for kind {kind}"),
                ));
            }
        }
        Ok(out)
    })();
    match results {
        Ok(results) => {
            let bytes = canonical_bytes(&Value::Array(results)).unwrap_or_default();
            let digest = {
                use sha2::{Digest, Sha256};
                Sha256::digest(&bytes)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            };
            ToolResult::ok(json!({
                "kind": kind,
                "evaluated": String::from_utf8_lossy(&bytes).into_owned(),
                "sha256": digest,
            }))
        }
        Err(r) => ToolResult::fail(r.code, &format!("{}: {}", r.code, r.detail)),
    }
}
