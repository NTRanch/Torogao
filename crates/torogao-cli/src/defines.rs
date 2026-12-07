//! The interaction-layer define faces (Lane F, Extraction→
//! Adaptation programme, 2026-12-07): eight definition /
//! validation tools for torogao's interaction and state
//! layer, in the shape of the registry's existing validate
//! faces — a definition document arrives as a JSON object,
//! is checked against the format's typed rules, and a clean
//! definition is returned canonicalised with its summary.
//! Every refusal is a named `TG-<FAMILY>-*` code. The tools
//! are read-only: they define and validate; they write
//! nothing and mutate no project.
//!
//! The eight formats, one per tool:
//! - `restraint-state-define` — `torogao-restraint-state/1`:
//!   a multi-stage restraint state; each stage names the
//!   mash count that escapes it.
//! - `durability-define` — `torogao-durability/1`: per-part
//!   equipment durability with a break threshold per part.
//! - `escape-gauge-define` — `torogao-escape-gauge/1`: an
//!   alternating-input escape gauge; alternating presses
//!   gain, idle ticks decay, escape at the threshold.
//! - `gauge-define` — `torogao-dual-gauge/1`: two gauges
//!   advancing / regressing per fixed tick, clamped [0, 1].
//! - `score-table-define` — `torogao-score-table/1`: an
//!   event-priced score award table whose escape value peaks
//!   then decays per tick toward a floor.
//! - `awareness-meter-define` — `torogao-awareness-meter/1`:
//!   a leveled suspicion meter (cap, per-level threshold and
//!   duration) plus per-source cooldowns split by player
//!   state.
//! - `stat-counter-define` — `torogao-stat-counters/1`: stat
//!   counters carried on a character record, each with a
//!   range and an initial value inside it.
//! - `puzzle-derive-define` — `torogao-puzzle-derive/1`: a
//!   serial-derived puzzle rule set. The expected state is a
//!   pure function of a unit's serial code: prefix band,
//!   digit parity, and digit-sum band, all carried as data
//!   in the rule set. Given a `serial`, the tool also
//!   returns the derived state.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::registry::ToolResult;

/// A named refusal.
fn refuse(code: &str, message: &str) -> ToolResult {
    ToolResult::fail(code, message)
}

/// The definition document, or a typed refusal.
fn definition<'a>(args: &'a Value, code: &str) -> Result<&'a Value, ToolResult> {
    match args.get("definition") {
        Some(def) if def.is_object() => Ok(def),
        _ => Err(refuse(code, "argument 'definition' (object) is required")),
    }
}

/// A required non-empty string field of an object.
fn req_string(obj: &Value, key: &str, code: &str) -> Result<String, ToolResult> {
    match obj.get(key) {
        Some(Value::String(text)) if !text.is_empty() => Ok(text.clone()),
        _ => Err(refuse(
            code,
            &format!("field '{key}' (non-empty string) is required"),
        )),
    }
}

/// A required array field of an object.
fn req_array<'a>(obj: &'a Value, key: &str, code: &str) -> Result<&'a Vec<Value>, ToolResult> {
    match obj.get(key) {
        Some(Value::Array(items)) => Ok(items),
        _ => Err(refuse(code, &format!("field '{key}' (array) is required"))),
    }
}

/// A required finite number field of an object.
fn req_number(obj: &Value, key: &str, code: &str) -> Result<f64, ToolResult> {
    match obj.get(key).and_then(Value::as_f64) {
        Some(n) if n.is_finite() => Ok(n),
        _ => Err(refuse(code, &format!("field '{key}' (number) is required"))),
    }
}

/// A required integer field of an object.
fn req_integer(obj: &Value, key: &str, code: &str) -> Result<i64, ToolResult> {
    match obj.get(key).and_then(Value::as_i64) {
        Some(n) => Ok(n),
        _ => Err(refuse(
            code,
            &format!("field '{key}' (integer) is required"),
        )),
    }
}

/// The shared acceptance payload: the definition echoed in
/// canonical (sorted-key) JSON form, readable back by the
/// caller, plus the tool's summary fields.
fn accept(format: &str, def: &Value, summary: Value) -> ToolResult {
    let mut payload = json!({
        "definition": def,
        "format": format,
        "valid": true,
    });
    if let (Some(dst), Some(src)) = (payload.as_object_mut(), summary.as_object()) {
        for (key, value) in src {
            dst.insert(key.clone(), value.clone());
        }
    }
    ToolResult::ok(payload)
}

/// `restraint-state-define`: a multi-stage restraint state
/// with a mash-count escape threshold per stage.
pub fn tool_restraint_state_define(args: &Value) -> ToolResult {
    let def = match definition(args, "TG-RESTRAINT-DEFINITION") {
        Ok(def) => def,
        Err(err) => return err,
    };
    let name = match req_string(def, "name", "TG-RESTRAINT-NAME") {
        Ok(name) => name,
        Err(err) => return err,
    };
    let stages = match req_array(def, "stages", "TG-RESTRAINT-STAGES") {
        Ok(stages) => stages,
        Err(err) => return err,
    };
    if stages.is_empty() {
        return refuse(
            "TG-RESTRAINT-EMPTY-STAGES",
            "a restraint state declares at least one stage",
        );
    }
    let mut seen = BTreeSet::new();
    let mut total_presses: i64 = 0;
    for stage in stages {
        let stage_name = match req_string(stage, "name", "TG-RESTRAINT-STAGE-NAME") {
            Ok(name) => name,
            Err(err) => return err,
        };
        if !seen.insert(stage_name.clone()) {
            return refuse(
                "TG-RESTRAINT-DUPLICATE-STAGE",
                &format!("stage name '{stage_name}' is declared twice"),
            );
        }
        let presses = match req_integer(stage, "escape_presses", "TG-RESTRAINT-ESCAPE-PRESSES") {
            Ok(presses) => presses,
            Err(err) => return err,
        };
        if presses <= 0 {
            return refuse(
                "TG-RESTRAINT-NONPOSITIVE-ESCAPE",
                &format!("stage '{stage_name}' escape_presses must be positive, got {presses}"),
            );
        }
        total_presses += presses;
    }
    accept(
        "torogao-restraint-state/1",
        def,
        json!({"name": name, "stage_count": stages.len(), "total_escape_presses": total_presses}),
    )
}

/// `durability-define`: per-part durability values with a
/// break threshold per part.
pub fn tool_durability_define(args: &Value) -> ToolResult {
    let def = match definition(args, "TG-DURABILITY-DEFINITION") {
        Ok(def) => def,
        Err(err) => return err,
    };
    let name = match req_string(def, "name", "TG-DURABILITY-NAME") {
        Ok(name) => name,
        Err(err) => return err,
    };
    let parts = match req_array(def, "parts", "TG-DURABILITY-PARTS") {
        Ok(parts) => parts,
        Err(err) => return err,
    };
    if parts.is_empty() {
        return refuse(
            "TG-DURABILITY-EMPTY-PARTS",
            "a durability definition declares at least one part",
        );
    }
    let mut seen = BTreeSet::new();
    for part in parts {
        let part_name = match req_string(part, "name", "TG-DURABILITY-PART-NAME") {
            Ok(name) => name,
            Err(err) => return err,
        };
        if !seen.insert(part_name.clone()) {
            return refuse(
                "TG-DURABILITY-DUPLICATE-PART",
                &format!("part name '{part_name}' is declared twice"),
            );
        }
        let durability = match req_number(part, "durability", "TG-DURABILITY-VALUE") {
            Ok(value) => value,
            Err(err) => return err,
        };
        if durability <= 0.0 {
            return refuse(
                "TG-DURABILITY-NONPOSITIVE",
                &format!("part '{part_name}' durability must be positive, got {durability}"),
            );
        }
        let threshold = match req_number(part, "break_threshold", "TG-DURABILITY-THRESHOLD") {
            Ok(value) => value,
            Err(err) => return err,
        };
        if threshold <= 0.0 || threshold > durability {
            return refuse(
                "TG-DURABILITY-THRESHOLD-RANGE",
                &format!(
                    "part '{part_name}' break_threshold must lie in (0, durability], got {threshold} against durability {durability}"
                ),
            );
        }
    }
    accept(
        "torogao-durability/1",
        def,
        json!({"name": name, "part_count": parts.len()}),
    )
}

/// `escape-gauge-define`: an alternating-input escape gauge.
/// Alternating left/right presses gain; each idle tick
/// decays; the gauge escapes at its threshold in (0, 1].
pub fn tool_escape_gauge_define(args: &Value) -> ToolResult {
    let def = match definition(args, "TG-ESCAPE-DEFINITION") {
        Ok(def) => def,
        Err(err) => return err,
    };
    let name = match req_string(def, "name", "TG-ESCAPE-NAME") {
        Ok(name) => name,
        Err(err) => return err,
    };
    let gain = match req_number(def, "gain_per_press", "TG-ESCAPE-GAIN") {
        Ok(value) => value,
        Err(err) => return err,
    };
    if gain <= 0.0 {
        return refuse(
            "TG-ESCAPE-NONPOSITIVE-GAIN",
            &format!("gain_per_press must be positive, got {gain}"),
        );
    }
    let decay = match req_number(def, "decay_per_tick", "TG-ESCAPE-DECAY") {
        Ok(value) => value,
        Err(err) => return err,
    };
    if decay < 0.0 {
        return refuse(
            "TG-ESCAPE-NEGATIVE-DECAY",
            &format!("decay_per_tick must not be negative, got {decay}"),
        );
    }
    let threshold = match req_number(def, "threshold", "TG-ESCAPE-THRESHOLD") {
        Ok(value) => value,
        Err(err) => return err,
    };
    if threshold <= 0.0 || threshold > 1.0 {
        return refuse(
            "TG-ESCAPE-THRESHOLD-RANGE",
            &format!("threshold must lie in (0, 1], got {threshold}"),
        );
    }
    if let Some(start) = def.get("start") {
        let Some(start) = start.as_f64() else {
            return refuse("TG-ESCAPE-START", "field 'start' (number) is required");
        };
        if !(0.0..threshold).contains(&start) {
            return refuse(
                "TG-ESCAPE-START-RANGE",
                &format!("start must lie in [0, threshold), got {start}"),
            );
        }
    }
    accept(
        "torogao-escape-gauge/1",
        def,
        json!({"name": name, "inputs": ["left", "right"]}),
    )
}

/// `gauge-define`: the dual-gauge tick model. Exactly two
/// gauges, each advancing and regressing per fixed tick,
/// clamped to [0, 1]; caller-supplied clamps must be
/// exactly that range.
pub fn tool_gauge_define(args: &Value) -> ToolResult {
    let def = match definition(args, "TG-GAUGE-DEFINITION") {
        Ok(def) => def,
        Err(err) => return err,
    };
    let name = match req_string(def, "name", "TG-GAUGE-NAME") {
        Ok(name) => name,
        Err(err) => return err,
    };
    for key in ["clamp_min", "clamp_max"] {
        if let Some(given) = def.get(key) {
            let want = if key == "clamp_min" { 0.0 } else { 1.0 };
            if given.as_f64() != Some(want) {
                return refuse(
                    "TG-GAUGE-CLAMP-RANGE",
                    &format!("the dual-gauge model clamps to [0, 1]; {key} must be {want}"),
                );
            }
        }
    }
    let gauges = match req_array(def, "gauges", "TG-GAUGE-GAUGES") {
        Ok(gauges) => gauges,
        Err(err) => return err,
    };
    if gauges.len() != 2 {
        return refuse(
            "TG-GAUGE-GAUGE-COUNT",
            &format!(
                "the dual-gauge model declares exactly two gauges, got {}",
                gauges.len()
            ),
        );
    }
    let mut seen = BTreeSet::new();
    for gauge in gauges {
        let gauge_name = match req_string(gauge, "name", "TG-GAUGE-GAUGE-NAME") {
            Ok(name) => name,
            Err(err) => return err,
        };
        if !seen.insert(gauge_name.clone()) {
            return refuse(
                "TG-GAUGE-DUPLICATE-GAUGE",
                &format!("gauge name '{gauge_name}' is declared twice"),
            );
        }
        for key in ["advance_per_tick", "regress_per_tick"] {
            let rate = match req_number(gauge, key, "TG-GAUGE-RATE") {
                Ok(value) => value,
                Err(err) => return err,
            };
            if rate < 0.0 {
                return refuse(
                    "TG-GAUGE-NEGATIVE-RATE",
                    &format!("gauge '{gauge_name}' {key} must not be negative, got {rate}"),
                );
            }
        }
        if let Some(start) = gauge.get("start") {
            let Some(start) = start.as_f64() else {
                return refuse("TG-GAUGE-START", "field 'start' (number) is required");
            };
            if !(0.0..=1.0).contains(&start) {
                return refuse(
                    "TG-GAUGE-START-RANGE",
                    &format!("gauge '{gauge_name}' start must lie in [0, 1], got {start}"),
                );
            }
        }
    }
    accept(
        "torogao-dual-gauge/1",
        def,
        json!({"name": name, "gauge_count": 2, "clamp": [0.0, 1.0]}),
    )
}

/// `score-table-define`: an event-priced score award table
/// with peak-then-decay escape resolution.
pub fn tool_score_table_define(args: &Value) -> ToolResult {
    let def = match definition(args, "TG-SCORE-DEFINITION") {
        Ok(def) => def,
        Err(err) => return err,
    };
    let name = match req_string(def, "name", "TG-SCORE-NAME") {
        Ok(name) => name,
        Err(err) => return err,
    };
    let events = match req_array(def, "events", "TG-SCORE-EVENTS") {
        Ok(events) => events,
        Err(err) => return err,
    };
    if events.is_empty() {
        return refuse(
            "TG-SCORE-EMPTY-TABLE",
            "a score table prices at least one event",
        );
    }
    let mut seen = BTreeSet::new();
    for event in events {
        let event_name = match req_string(event, "event", "TG-SCORE-EVENT-NAME") {
            Ok(name) => name,
            Err(err) => return err,
        };
        if !seen.insert(event_name.clone()) {
            return refuse(
                "TG-SCORE-DUPLICATE-EVENT",
                &format!("event '{event_name}' is priced twice"),
            );
        }
        let points = match req_integer(event, "points", "TG-SCORE-POINTS") {
            Ok(points) => points,
            Err(err) => return err,
        };
        if points < 0 {
            return refuse(
                "TG-SCORE-NEGATIVE-POINTS",
                &format!("event '{event_name}' points must not be negative, got {points}"),
            );
        }
    }
    let escape = match def.get("escape") {
        Some(escape) if escape.is_object() => escape,
        _ => return refuse("TG-SCORE-ESCAPE", "field 'escape' (object) is required"),
    };
    let peak = match req_number(escape, "peak", "TG-SCORE-PEAK") {
        Ok(value) => value,
        Err(err) => return err,
    };
    if peak <= 0.0 {
        return refuse(
            "TG-SCORE-NONPOSITIVE-PEAK",
            &format!("escape peak must be positive, got {peak}"),
        );
    }
    let decay = match req_number(escape, "decay_per_tick", "TG-SCORE-DECAY") {
        Ok(value) => value,
        Err(err) => return err,
    };
    if decay <= 0.0 || decay > peak {
        return refuse(
            "TG-SCORE-DECAY-RANGE",
            &format!(
                "escape decay_per_tick must lie in (0, peak], got {decay} against peak {peak}"
            ),
        );
    }
    let floor = match req_number(escape, "floor", "TG-SCORE-FLOOR") {
        Ok(value) => value,
        Err(err) => return err,
    };
    if floor < 0.0 || floor >= peak {
        return refuse(
            "TG-SCORE-FLOOR-RANGE",
            &format!("escape floor must lie in [0, peak), got {floor} against peak {peak}"),
        );
    }
    accept(
        "torogao-score-table/1",
        def,
        json!({"name": name, "event_count": events.len()}),
    )
}

/// `awareness-meter-define`: a leveled suspicion meter —
/// cap plus a threshold and duration per level — with
/// per-source cooldowns split by player state.
pub fn tool_awareness_meter_define(args: &Value) -> ToolResult {
    let def = match definition(args, "TG-AWARE-DEFINITION") {
        Ok(def) => def,
        Err(err) => return err,
    };
    let name = match req_string(def, "name", "TG-AWARE-NAME") {
        Ok(name) => name,
        Err(err) => return err,
    };
    let cap = match req_number(def, "cap", "TG-AWARE-CAP") {
        Ok(value) => value,
        Err(err) => return err,
    };
    if cap <= 0.0 {
        return refuse(
            "TG-AWARE-NONPOSITIVE-CAP",
            &format!("cap must be positive, got {cap}"),
        );
    }
    let levels = match req_array(def, "levels", "TG-AWARE-LEVELS") {
        Ok(levels) => levels,
        Err(err) => return err,
    };
    if levels.is_empty() {
        return refuse(
            "TG-AWARE-EMPTY-LEVELS",
            "an awareness meter declares at least one level",
        );
    }
    let mut previous_threshold = 0.0_f64;
    for (index, level) in levels.iter().enumerate() {
        let declared = match req_integer(level, "level", "TG-AWARE-LEVEL") {
            Ok(value) => value,
            Err(err) => return err,
        };
        if declared != index as i64 {
            return refuse(
                "TG-AWARE-LEVEL-SEQUENCE",
                &format!(
                    "levels are consecutive from 0; position {index} declares level {declared}"
                ),
            );
        }
        let threshold = match req_number(level, "threshold", "TG-AWARE-THRESHOLD") {
            Ok(value) => value,
            Err(err) => return err,
        };
        if threshold <= previous_threshold || threshold > cap {
            return refuse(
                "TG-AWARE-THRESHOLD-ORDER",
                &format!(
                    "level {declared} threshold must exceed the previous threshold and not exceed the cap, got {threshold}"
                ),
            );
        }
        previous_threshold = threshold;
        let duration = match req_number(level, "duration", "TG-AWARE-DURATION") {
            Ok(value) => value,
            Err(err) => return err,
        };
        if duration <= 0.0 {
            return refuse(
                "TG-AWARE-NONPOSITIVE-DURATION",
                &format!("level {declared} duration must be positive, got {duration}"),
            );
        }
    }
    let mut cooldown_keys = BTreeSet::new();
    if let Some(cooldowns) = def.get("cooldowns") {
        let Some(cooldowns) = cooldowns.as_array() else {
            return refuse(
                "TG-AWARE-COOLDOWNS",
                "field 'cooldowns' (array) is required",
            );
        };
        for cooldown in cooldowns {
            let source = match req_string(cooldown, "source", "TG-AWARE-COOLDOWN-SOURCE") {
                Ok(value) => value,
                Err(err) => return err,
            };
            let state = match req_string(cooldown, "state", "TG-AWARE-COOLDOWN-STATE") {
                Ok(value) => value,
                Err(err) => return err,
            };
            if !cooldown_keys.insert((source.clone(), state.clone())) {
                return refuse(
                    "TG-AWARE-DUPLICATE-COOLDOWN",
                    &format!("cooldown for source '{source}' in state '{state}' is declared twice"),
                );
            }
            let seconds = match req_number(cooldown, "seconds", "TG-AWARE-COOLDOWN-SECONDS") {
                Ok(value) => value,
                Err(err) => return err,
            };
            if seconds < 0.0 {
                return refuse(
                    "TG-AWARE-NEGATIVE-COOLDOWN",
                    &format!(
                        "cooldown for source '{source}' in state '{state}' must not be negative, got {seconds}"
                    ),
                );
            }
        }
    }
    accept(
        "torogao-awareness-meter/1",
        def,
        json!({"name": name, "level_count": levels.len(), "cooldown_count": cooldown_keys.len()}),
    )
}

/// `stat-counter-define`: stat counters carried on a
/// character record, each with a range and an initial value
/// inside it.
pub fn tool_stat_counter_define(args: &Value) -> ToolResult {
    let def = match definition(args, "TG-STAT-DEFINITION") {
        Ok(def) => def,
        Err(err) => return err,
    };
    let name = match req_string(def, "name", "TG-STAT-NAME") {
        Ok(name) => name,
        Err(err) => return err,
    };
    let counters = match req_array(def, "counters", "TG-STAT-COUNTERS") {
        Ok(counters) => counters,
        Err(err) => return err,
    };
    if counters.is_empty() {
        return refuse(
            "TG-STAT-EMPTY-COUNTERS",
            "a stat-counter definition declares at least one counter",
        );
    }
    let mut seen = BTreeSet::new();
    for counter in counters {
        let counter_name = match req_string(counter, "name", "TG-STAT-COUNTER-NAME") {
            Ok(name) => name,
            Err(err) => return err,
        };
        if !seen.insert(counter_name.clone()) {
            return refuse(
                "TG-STAT-DUPLICATE-COUNTER",
                &format!("counter '{counter_name}' is declared twice"),
            );
        }
        let min = match req_integer(counter, "min", "TG-STAT-MIN") {
            Ok(value) => value,
            Err(err) => return err,
        };
        let max = match req_integer(counter, "max", "TG-STAT-MAX") {
            Ok(value) => value,
            Err(err) => return err,
        };
        if min > max {
            return refuse(
                "TG-STAT-RANGE-INVERTED",
                &format!("counter '{counter_name}' min {min} exceeds max {max}"),
            );
        }
        let initial = match req_integer(counter, "initial", "TG-STAT-INITIAL") {
            Ok(value) => value,
            Err(err) => return err,
        };
        if initial < min || initial > max {
            return refuse(
                "TG-STAT-INITIAL-RANGE",
                &format!("counter '{counter_name}' initial {initial} lies outside [{min}, {max}]"),
            );
        }
    }
    accept(
        "torogao-stat-counters/1",
        def,
        json!({"name": name, "counter_count": counters.len()}),
    )
}

/// Derives the expected state from a serial under a
/// validated rule set. A pure function of (rules, serial):
/// no state, no clock, no randomness — the same pair always
/// derives the same state.
fn derive(rules: &Value, serial: &str) -> Value {
    let digits: Vec<u32> = serial.chars().filter_map(|c| c.to_digit(10)).collect();
    let digit_sum: u32 = digits.iter().sum();
    let parity = if digit_sum % 2 == 0 { "even" } else { "odd" };
    let parity_value = rules["parity"][parity].as_str().unwrap_or_default();
    let threshold = rules["digit_sum_threshold"].as_i64().unwrap_or(0);
    let sum_band = if i64::from(digit_sum) >= threshold {
        rules["digit_sum_high"].as_str().unwrap_or_default()
    } else {
        rules["digit_sum_low"].as_str().unwrap_or_default()
    };
    let mut band = rules["default_band"].as_str().unwrap_or_default();
    let mut best = 0_usize;
    if let Some(bands) = rules["bands"].as_array() {
        for entry in bands {
            let (Some(prefix), Some(value)) = (entry["prefix"].as_str(), entry["value"].as_str())
            else {
                continue;
            };
            if prefix.len() >= best && serial.starts_with(prefix) {
                band = value;
                best = prefix.len();
            }
        }
    }
    json!({
        "band": band,
        "digit_sum": digit_sum,
        "parity": parity,
        "parity_value": parity_value,
        "sum_band": sum_band,
    })
}

/// `puzzle-derive-define`: defines and validates a
/// serial-derived puzzle rule set; with a `serial`, also
/// returns the state the rule set derives from it.
pub fn tool_puzzle_derive_define(args: &Value) -> ToolResult {
    let def = match definition(args, "TG-PUZZLE-DEFINITION") {
        Ok(def) => def,
        Err(err) => return err,
    };
    let name = match req_string(def, "name", "TG-PUZZLE-NAME") {
        Ok(name) => name,
        Err(err) => return err,
    };
    let rules = match def.get("rules") {
        Some(rules) if rules.is_object() => rules,
        _ => return refuse("TG-PUZZLE-RULES", "field 'rules' (object) is required"),
    };
    let bands = match req_array(rules, "bands", "TG-PUZZLE-BANDS") {
        Ok(bands) => bands,
        Err(err) => return err,
    };
    if bands.is_empty() {
        return refuse(
            "TG-PUZZLE-EMPTY-BANDS",
            "a derivation rule set declares at least one prefix band",
        );
    }
    let mut prefixes = BTreeSet::new();
    for band in bands {
        let prefix = match req_string(band, "prefix", "TG-PUZZLE-BAND-PREFIX") {
            Ok(value) => value,
            Err(err) => return err,
        };
        if !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
            return refuse(
                "TG-PUZZLE-PREFIX-FORM",
                &format!("band prefix '{prefix}' must be ASCII alphanumeric"),
            );
        }
        if !prefixes.insert(prefix.clone()) {
            return refuse(
                "TG-PUZZLE-DUPLICATE-PREFIX",
                &format!("band prefix '{prefix}' is declared twice"),
            );
        }
        if let Err(err) = req_string(band, "value", "TG-PUZZLE-BAND-VALUE") {
            return err;
        }
    }
    if let Err(err) = req_string(rules, "default_band", "TG-PUZZLE-DEFAULT-BAND") {
        return err;
    }
    let parity = match rules.get("parity") {
        Some(parity) if parity.is_object() => parity,
        _ => {
            return refuse(
                "TG-PUZZLE-PARITY",
                "field 'rules.parity' (object) is required",
            );
        }
    };
    for key in ["even", "odd"] {
        if let Err(err) = req_string(parity, key, "TG-PUZZLE-PARITY-VALUE") {
            return err;
        }
    }
    let threshold = match req_integer(rules, "digit_sum_threshold", "TG-PUZZLE-THRESHOLD") {
        Ok(value) => value,
        Err(err) => return err,
    };
    if threshold <= 0 {
        return refuse(
            "TG-PUZZLE-NONPOSITIVE-THRESHOLD",
            &format!("digit_sum_threshold must be positive, got {threshold}"),
        );
    }
    for key in ["digit_sum_high", "digit_sum_low"] {
        if let Err(err) = req_string(rules, key, "TG-PUZZLE-SUM-BAND") {
            return err;
        }
    }
    let mut summary = json!({"name": name, "band_count": bands.len()});
    if let Some(serial) = args.get("serial") {
        let Some(serial) = serial.as_str().filter(|s| !s.is_empty()) else {
            return refuse(
                "TG-PUZZLE-SERIAL",
                "argument 'serial' (non-empty string) is required",
            );
        };
        if !serial.chars().all(|c| c.is_ascii_alphanumeric()) {
            return refuse(
                "TG-PUZZLE-SERIAL-FORM",
                &format!("serial '{serial}' must be ASCII alphanumeric"),
            );
        }
        summary["derived"] = derive(rules, serial);
        summary["serial"] = json!(serial);
    }
    accept("torogao-puzzle-derive/1", def, summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::call_tool;

    fn restraint() -> Value {
        json!({"name": "synthetic-restraint", "stages": [
            {"name": "stage-alpha", "escape_presses": 12},
            {"name": "stage-beta", "escape_presses": 30},
        ]})
    }

    fn puzzle() -> Value {
        json!({"name": "synthetic-puzzle", "rules": {
            "bands": [
                {"prefix": "AX", "value": "band-north"},
                {"prefix": "AX7", "value": "band-north-deep"},
                {"prefix": "Q", "value": "band-south"},
            ],
            "default_band": "band-unassigned",
            "parity": {"even": "state-even", "odd": "state-odd"},
            "digit_sum_threshold": 10,
            "digit_sum_high": "sum-high",
            "digit_sum_low": "sum-low",
        }})
    }

    #[test]
    fn restraint_clean_accepted_and_read_back() {
        let out = call_tool(
            "restraint-state-define",
            &json!({"definition": restraint()}),
        );
        assert!(!out.is_error, "{}", out.error_message);
        assert_eq!(out.payload["valid"], json!(true));
        assert_eq!(out.payload["definition"], restraint());
        assert_eq!(out.payload["total_escape_presses"], json!(42));
    }

    #[test]
    fn restraint_planted_invalid_refused_named() {
        let mut bad = restraint();
        bad["stages"][1]["escape_presses"] = json!(0);
        let out = call_tool("restraint-state-define", &json!({"definition": bad}));
        assert!(out.is_error);
        assert_eq!(out.error_code, "TG-RESTRAINT-NONPOSITIVE-ESCAPE");
        let mut dup = restraint();
        dup["stages"][1]["name"] = json!("stage-alpha");
        let out = call_tool("restraint-state-define", &json!({"definition": dup}));
        assert_eq!(out.error_code, "TG-RESTRAINT-DUPLICATE-STAGE");
    }

    #[test]
    fn durability_clean_and_planted() {
        let good = json!({"name": "synthetic-kit", "parts": [
            {"name": "part-a", "durability": 100.0, "break_threshold": 25.0},
        ]});
        let out = call_tool("durability-define", &json!({"definition": good.clone()}));
        assert!(!out.is_error);
        assert_eq!(out.payload["definition"], good);
        let mut bad = good;
        bad["parts"][0]["break_threshold"] = json!(150.0);
        let out = call_tool("durability-define", &json!({"definition": bad}));
        assert_eq!(out.error_code, "TG-DURABILITY-THRESHOLD-RANGE");
    }

    #[test]
    fn escape_gauge_clean_and_planted() {
        let good = json!({"name": "synthetic-gauge", "gain_per_press": 0.05,
            "decay_per_tick": 0.01, "threshold": 1.0});
        let out = call_tool("escape-gauge-define", &json!({"definition": good.clone()}));
        assert!(!out.is_error);
        assert_eq!(out.payload["definition"], good);
        let mut bad = good;
        bad["threshold"] = json!(1.5);
        let out = call_tool("escape-gauge-define", &json!({"definition": bad}));
        assert_eq!(out.error_code, "TG-ESCAPE-THRESHOLD-RANGE");
    }

    #[test]
    fn gauge_clean_and_planted() {
        let good = json!({"name": "synthetic-dual", "gauges": [
            {"name": "gauge-a", "advance_per_tick": 0.02, "regress_per_tick": 0.01},
            {"name": "gauge-b", "advance_per_tick": 0.03, "regress_per_tick": 0.0},
        ]});
        let out = call_tool("gauge-define", &json!({"definition": good.clone()}));
        assert!(!out.is_error);
        assert_eq!(out.payload["definition"], good);
        let mut bad = good;
        bad["clamp_max"] = json!(0.9);
        let out = call_tool("gauge-define", &json!({"definition": bad}));
        assert_eq!(out.error_code, "TG-GAUGE-CLAMP-RANGE");
        let mut one = json!({"name": "synthetic-dual", "gauges": [
            {"name": "gauge-a", "advance_per_tick": 0.02, "regress_per_tick": 0.01},
        ]});
        one["gauges"].as_array_mut().unwrap().truncate(1);
        let out = call_tool("gauge-define", &json!({"definition": one}));
        assert_eq!(out.error_code, "TG-GAUGE-GAUGE-COUNT");
    }

    #[test]
    fn score_table_clean_and_planted() {
        let good = json!({"name": "synthetic-score", "events": [
            {"event": "event-a", "points": 40},
            {"event": "event-b", "points": 15},
        ], "escape": {"peak": 100.0, "decay_per_tick": 5.0, "floor": 10.0}});
        let out = call_tool("score-table-define", &json!({"definition": good.clone()}));
        assert!(!out.is_error);
        assert_eq!(out.payload["definition"], good);
        let mut bad = good;
        bad["escape"]["floor"] = json!(100.0);
        let out = call_tool("score-table-define", &json!({"definition": bad}));
        assert_eq!(out.error_code, "TG-SCORE-FLOOR-RANGE");
    }

    #[test]
    fn awareness_clean_and_planted() {
        let good = json!({"name": "synthetic-meter", "cap": 100.0, "levels": [
            {"level": 0, "threshold": 25.0, "duration": 4.0},
            {"level": 1, "threshold": 60.0, "duration": 8.0},
        ], "cooldowns": [
            {"source": "source-a", "state": "state-x", "seconds": 3.0},
            {"source": "source-a", "state": "state-y", "seconds": 9.0},
        ]});
        let out = call_tool(
            "awareness-meter-define",
            &json!({"definition": good.clone()}),
        );
        assert!(!out.is_error);
        assert_eq!(out.payload["definition"], good);
        let mut bad = good;
        bad["levels"][1]["threshold"] = json!(20.0);
        let out = call_tool("awareness-meter-define", &json!({"definition": bad}));
        assert_eq!(out.error_code, "TG-AWARE-THRESHOLD-ORDER");
        let mut dup = json!({"name": "synthetic-meter", "cap": 100.0, "levels": [
            {"level": 0, "threshold": 25.0, "duration": 4.0},
        ], "cooldowns": [
            {"source": "source-a", "state": "state-x", "seconds": 3.0},
            {"source": "source-a", "state": "state-x", "seconds": 5.0},
        ]});
        dup["name"] = json!("synthetic-meter");
        let out = call_tool("awareness-meter-define", &json!({"definition": dup}));
        assert_eq!(out.error_code, "TG-AWARE-DUPLICATE-COOLDOWN");
    }

    #[test]
    fn stat_counter_clean_and_planted() {
        let good = json!({"name": "synthetic-counters", "counters": [
            {"name": "counter-a", "min": 0, "max": 50, "initial": 10},
        ]});
        let out = call_tool("stat-counter-define", &json!({"definition": good.clone()}));
        assert!(!out.is_error);
        assert_eq!(out.payload["definition"], good);
        let mut bad = good;
        bad["counters"][0]["initial"] = json!(99);
        let out = call_tool("stat-counter-define", &json!({"definition": bad}));
        assert_eq!(out.error_code, "TG-STAT-INITIAL-RANGE");
    }

    #[test]
    fn puzzle_clean_planted_and_purity() {
        let out = call_tool("puzzle-derive-define", &json!({"definition": puzzle()}));
        assert!(!out.is_error);
        assert_eq!(out.payload["definition"], puzzle());
        // Purity conformance: the same serial derives the
        // same state twice, byte-identical.
        let first = call_tool(
            "puzzle-derive-define",
            &json!({"definition": puzzle(), "serial": "AX72049"}),
        );
        let second = call_tool(
            "puzzle-derive-define",
            &json!({"definition": puzzle(), "serial": "AX72049"}),
        );
        assert!(!first.is_error);
        assert_eq!(first.payload, second.payload);
        let derived = &first.payload["derived"];
        // Longest prefix band wins; digits 7+2+0+4+9 = 22
        // (even, >= threshold 10).
        assert_eq!(derived["band"], json!("band-north-deep"));
        assert_eq!(derived["digit_sum"], json!(22));
        assert_eq!(derived["parity"], json!("even"));
        assert_eq!(derived["parity_value"], json!("state-even"));
        assert_eq!(derived["sum_band"], json!("sum-high"));
        // A different serial walks different branches.
        let other = call_tool(
            "puzzle-derive-define",
            &json!({"definition": puzzle(), "serial": "Q3"}),
        );
        let derived = &other.payload["derived"];
        assert_eq!(derived["band"], json!("band-south"));
        assert_eq!(derived["digit_sum"], json!(3));
        assert_eq!(derived["parity"], json!("odd"));
        assert_eq!(derived["sum_band"], json!("sum-low"));
        // Planted invalid: a non-positive threshold refuses.
        let mut bad = puzzle();
        bad["rules"]["digit_sum_threshold"] = json!(0);
        let out = call_tool("puzzle-derive-define", &json!({"definition": bad}));
        assert_eq!(out.error_code, "TG-PUZZLE-NONPOSITIVE-THRESHOLD");
    }
}
