//! Canon-gap tooling for torogao characters (Rust port of the
//! `canon-gap-tooling-20261201` Python tooling, same governance).
//!
//! Census a character's canonical surface (foundry spec and/or rig
//! `Fac_` set) against the expected surface
//! (`torogao-canon-expected-surface/1`, embedded from
//! `data/expected-surface.json`) and apply GOVERNED fills:
//!
//! - palette slots: DERIVED fills via the stated relations in the
//!   surface file (`areola_from_skin_hsv/1`,
//!   `nipple_from_areola_scale/1`) — never dressed as canon; or
//!   explicit values under a stated class with a stated source
//!   (`fill_palette_values`, e.g. a MEASURED read of the character's
//!   own rig materials);
//! - morph channels: only channels whose fill route is AUTHOR and
//!   whose authored artefact is supplied (the artefact is probed
//!   separately; this tool records the entry);
//! - spec blocks: only the mechanical routes (DEFAULTED_FILL,
//!   STRUCTURAL_FILL, CANON_ASSEMBLY). AUTHORED_FILL blocks (the
//!   performance block) are refused by name — never mechanical;
//! - measurements: an evidence-less fill is REFUSED by name,
//!   always. A measurement lands only as a complete evidence
//!   record (class, delta, residual, instrument, station
//!   definition, source artefact + sha256) produced by the cured
//!   routes of the instrument-failure determination, via
//!   `fill_measurement_evidence` (cups-evidence lane, 2026-12-01).
//!   A later, stronger measurement supersedes an earlier one only
//!   through the same verb carrying a `supersedes_measurement`
//!   claim verified against the recorded read; the superseded
//!   entries are annotated, never rewritten (cups-measured lane,
//!   2026-12-01).
//! - cup consumers: the bindings that consume a cup evidence
//!   record — the physics spring profile and the lactation flow
//!   rates — bind only through `fill_cup_bindings`, which checks
//!   the claimed evidence against the spec body fail-closed; and
//!   where a measured read diverges from the read a spec's
//!   bindings consume, the divergence is resolved in the open
//!   via `reconcile_cup` (the superseded read's bindings unbind
//!   in the same act, priors recorded verbatim) — never by
//!   silently rewriting the measurement (cups fold-in lane,
//!   2026-12-01).
//!
//! Fills land in the spec under their real keys plus a
//! `canon_gap_fills` block (provenance per fill + the pre-fill file
//! hash). `remove_fills` deletes exactly what the block records and
//! asserts the result is byte-identical to the pre-fill state.
//!
//! Spec files serialize as [`pyjson::dumps`] (CPython
//! `json.dumps(indent=1)`, no trailing newline) — the foundry spec
//! convention, verified against `lux_spec.json` at `505f43cc…`
//! pre-fill / `ccdca7e6…` post-fill (the acceptance trial).

pub mod pyjson;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

pub const FILL_BLOCK: &str = "canon_gap_fills";
pub const DEFAULT_LANE: &str = "canon-gap-tooling-20261201";
pub const DEFAULT_RECORD: &str = "canon-gap-tooling-20261201/RECORD.md";
pub const FILL_DATE: &str = "2026-12-01";

const SURFACE_JSON: &str = include_str!("../data/expected-surface.json");

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// The expected surface, embedded at build time.
pub fn surface() -> Value {
    serde_json::from_str(SURFACE_JSON).expect("embedded expected surface parses")
}

fn relation(surface: &Value, id: &str) -> Value {
    surface["relations"][id]["adopted"].clone()
}

// ---------------------------------------------------------------------
// CPython colorsys port (same operation order, f64 throughout).

fn floored_mod(x: f64, m: f64) -> f64 {
    // Python's float % takes the divisor's sign.
    ((x % m) + m) % m
}

fn rgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let maxc = r.max(g).max(b);
    let minc = r.min(g).min(b);
    let v = maxc;
    if minc == maxc {
        return (0.0, 0.0, v);
    }
    let s = (maxc - minc) / maxc;
    let rc = (maxc - r) / (maxc - minc);
    let gc = (maxc - g) / (maxc - minc);
    let bc = (maxc - b) / (maxc - minc);
    let h = if r == maxc {
        bc - gc
    } else if g == maxc {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    (floored_mod(h / 6.0, 1.0), s, v)
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (v, v, v);
    }
    let i = (h * 6.0) as i64; // CPython int() truncates; h*6 >= 0 here
    let f = h * 6.0 - i as f64;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// `areola_from_skin_hsv/1`: rest tint derived from the character's
/// own Skin slot by the adopted relation in the surface file.
pub fn areola_from_skin(surface: &Value, skin_rgb: &[f64]) -> Vec<Value> {
    let rel = relation(surface, "areola_from_skin_hsv/1");
    let shift = rel["hue_shift_deg"].as_f64().unwrap_or(0.0);
    let ratio = rel["value_ratio"].as_f64().unwrap_or(1.0);
    let (h, s, v) = rgb_to_hsv(skin_rgb[0], skin_rgb[1], skin_rgb[2]);
    let h2 = floored_mod(h * 360.0 + shift, 360.0) / 360.0;
    let (r, g, b) = hsv_to_rgb(h2, s, v * ratio);
    vec![
        json!(pyjson::py_round4(r)),
        json!(pyjson::py_round4(g)),
        json!(pyjson::py_round4(b)),
        json!(1),
    ]
}

/// `nipple_from_areola_scale/1`: uniform scale of the Areola value.
pub fn nipple_from_areola(surface: &Value, areola_rgb: &[f64]) -> Vec<Value> {
    let rel = relation(surface, "nipple_from_areola_scale/1");
    let scale = rel["scale"].as_f64().unwrap_or(1.0);
    vec![
        json!(pyjson::py_round4(areola_rgb[0] * scale)),
        json!(pyjson::py_round4(areola_rgb[1] * scale)),
        json!(pyjson::py_round4(areola_rgb[2] * scale)),
        json!(1),
    ]
}

fn rgb_of(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_f64())
                .collect::<Vec<f64>>()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------
// Census (a line-for-line port of the Python `census`).

fn defaulted_paths(obj: &Value, prefix: &str, out: &mut Vec<String>) {
    match obj {
        Value::Object(map) => {
            if let Some(cls) = map.get("class").and_then(|c| c.as_str()) {
                if cls.contains("DEFAULTED") {
                    out.push(prefix.strip_suffix('.').unwrap_or(prefix).to_string());
                }
            }
            for (k, v) in map {
                defaulted_paths(v, &format!("{prefix}{k}."), out);
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                defaulted_paths(v, &format!("{prefix}{i}."), out);
            }
        }
        _ => {}
    }
}

/// Census one character surface. `spec` is the foundry spec (if any);
/// `fac_set`, when given, REPLACES the spec's morph list — the caller
/// passes the character's richest censused morph surface.
pub fn census(spec: Option<&Value>, fac_set: Option<&Vec<String>>, surface: &Value) -> Value {
    let morphs: Option<Vec<String>> = match fac_set {
        Some(f) => Some(f.clone()),
        None => spec.and_then(|s| {
            s.get("morphs").map(|m| {
                m.as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default()
            })
        }),
    };
    let palette = spec.and_then(|s| s.get("palette"));
    let mut gaps = Vec::new();
    let mut present = 0usize;
    for e in surface["entries"].as_array().expect("entries") {
        let kind = e["kind"].as_str().unwrap_or("");
        let name = e["name"].as_str().unwrap_or("");
        let mut state: Option<&str> = None;
        match kind {
            "morph_channel" => match &morphs {
                None => state = Some("not_censused"),
                Some(m) => {
                    if m.iter().any(|x| x == name) {
                        state = Some("present");
                        present += 1;
                    } else {
                        state = Some("absent");
                    }
                }
            },
            "palette_slot" => match palette {
                None => state = Some("not_censused"),
                Some(p) => match p.get(name) {
                    None => state = Some("absent"),
                    Some(Value::Null) => state = Some("present_unfilled"),
                    Some(_) => {
                        state = Some("present");
                        present += 1;
                    }
                },
            },
            "spec_block" => match spec {
                None => state = Some("not_censused"),
                Some(s) => {
                    if s.get(name).is_some() {
                        state = Some("present");
                        present += 1;
                    } else {
                        state = Some("absent");
                    }
                }
            },
            "measurement" => {
                // A measurement is present only as a MEASURED-class
                // value; anything else leaves the gap open.
                state = Some("absent");
                if let Some(s) = spec {
                    if name == "canon_cup" || name == "bust_delta_measured" {
                        let cls = s
                            .get("bust_parametric")
                            .and_then(|b| b.get("cup"))
                            .and_then(|c| c.get("class"))
                            .and_then(|c| c.as_str())
                            .unwrap_or("");
                        if cls.contains("MEASURED") {
                            state = Some("present");
                            present += 1;
                        }
                    }
                }
            }
            _ => {}
        }
        if matches!(state, Some("absent") | Some("present_unfilled")) {
            let mut gap = Map::new();
            gap.insert("kind".into(), json!(kind));
            gap.insert("name".into(), json!(name));
            gap.insert("surface".into(), e["surface"].clone());
            gap.insert("state".into(), json!(state.unwrap()));
            gap.insert("fill_route".into(), e["fill_route"].clone());
            gap.insert("consumer".into(), e["consumer"].clone());
            gap.insert("provenance".into(), e["provenance"].clone());
            gaps.push(Value::Object(gap));
        }
    }
    let mut extras: Vec<String> = Vec::new();
    if let Some(m) = &morphs {
        let expected: Vec<&str> = surface["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .filter(|e| e["kind"].as_str() == Some("morph_channel"))
            .filter_map(|e| e["name"].as_str())
            .collect();
        extras = m
            .iter()
            .filter(|x| !expected.contains(&x.as_str()))
            .cloned()
            .collect();
        extras.sort();
    }
    let mut defaulted = Vec::new();
    if let Some(s) = spec {
        defaulted_paths(s, "", &mut defaulted);
    }
    json!({
        "gaps": gaps,
        "present_count": present,
        "defaulted_paths": defaulted,
        "per_girl_additions_not_in_expected_surface": extras,
    })
}

// ---------------------------------------------------------------------
// Fills.

fn ensure_fill_block<'a>(
    spec: &'a mut Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
) -> &'a mut Map<String, Value> {
    let obj = spec.as_object_mut().expect("spec is an object");
    if !obj.contains_key(FILL_BLOCK) {
        let mut block = Map::new();
        block.insert("format".into(), json!("torogao-canon-gap-fills/1"));
        block.insert("lane".into(), json!(lane));
        block.insert("record".into(), json!(record));
        block.insert("date".into(), json!(FILL_DATE));
        block.insert("pre_fill_spec_sha256".into(), json!(pre_fill_hash));
        block.insert("fills".into(), json!([]));
        obj.insert(FILL_BLOCK.into(), Value::Object(block));
    }
    spec[FILL_BLOCK].as_object_mut().expect("fill block")
}

fn push_fill(spec: &mut Value, entry: Value) {
    spec[FILL_BLOCK]["fills"]
        .as_array_mut()
        .expect("fills array")
        .push(entry);
}

/// DERIVED palette fills via the surface relations. Returns the slot
/// names filled, in fill order (Areola before Nipple — the chain).
pub fn fill_palette(
    spec: &mut Value,
    surface: &Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
) -> Result<Vec<String>, String> {
    ensure_fill_block(spec, pre_fill_hash, lane, record);
    let mut done = Vec::new();
    let has_areola = spec["palette"].get("Areola").is_some();
    if !has_areola {
        let skin = spec["palette"]["Skin"].clone();
        if rgb_of(&skin).len() < 3 {
            return Err(
                "REFUSED by name: palette fill derives Areola from the character's own                  Skin slot (areola_from_skin_hsv/1); this spec carries no Skin slot,                  so no DERIVED palette fill is possible"
                    .to_string(),
            );
        }
        let val = areola_from_skin(surface, &rgb_of(&skin));
        spec["palette"]["Areola"] = json!(val);
        let mut entry = Map::new();
        entry.insert("kind".into(), json!("palette_slot"));
        entry.insert("name".into(), json!("Areola"));
        entry.insert("class".into(), json!("DERIVED"));
        entry.insert("relation".into(), json!("areola_from_skin_hsv/1"));
        let mut inputs = Map::new();
        inputs.insert("Skin".into(), skin);
        entry.insert("inputs".into(), Value::Object(inputs));
        entry.insert("value".into(), json!(val));
        entry.insert(
            "note".into(),
            json!("rest tint derived, never found canon; Owner eye at first render"),
        );
        push_fill(spec, Value::Object(entry));
        done.push("Areola".to_string());
    }
    let has_nipple = spec["palette"].get("Nipple").is_some();
    if !has_nipple {
        let areola = spec["palette"].get("Areola").cloned();
        let areola = match areola {
            Some(a) => a,
            None => {
                return Err(
                    "REFUSED: Nipple fill chains on an Areola value; none present".to_string(),
                )
            }
        };
        if rgb_of(&areola).len() < 3 {
            return Err(
                "REFUSED by name: Nipple fill chains on an Areola value with at least                  three colour components (nipple_from_areola_scale/1); the Areola value                  present is not one"
                    .to_string(),
            );
        }
        let val = nipple_from_areola(surface, &rgb_of(&areola));
        spec["palette"]["Nipple"] = json!(val);
        let mut entry = Map::new();
        entry.insert("kind".into(), json!("palette_slot"));
        entry.insert("name".into(), json!("Nipple"));
        entry.insert("class".into(), json!("DERIVED"));
        entry.insert(
            "relation".into(),
            json!("nipple_from_areola_scale/1 chained on areola_from_skin_hsv/1"),
        );
        let mut inputs = Map::new();
        inputs.insert("Areola".into(), areola);
        entry.insert("inputs".into(), Value::Object(inputs));
        entry.insert("value".into(), json!(val));
        entry.insert(
            "note".into(),
            json!(
                "single-artefact relation (n=1, Prima pin) chained on a derived \
                 areola \u{2014} support weaker than the Areola fill; flagged as such"
            ),
        );
        push_fill(spec, Value::Object(entry));
        done.push("Nipple".to_string());
    }
    Ok(done)
}

/// Explicit palette values under a stated class and source (e.g. a
/// MEASURED read of the character's own rig materials). The caller
/// owns the reading; the tool records it under its real class.
#[allow(clippy::too_many_arguments)]
pub fn fill_palette_values(
    spec: &mut Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
    slot: &str,
    value: Value,
    class: &str,
    source: &str,
    note: &str,
) -> Result<Vec<String>, String> {
    if source.is_empty() {
        return Err("REFUSED: an explicit palette fill names its source".to_string());
    }
    if !matches!(class, "MEASURED" | "DERIVED" | "AUTHORED") {
        return Err(format!(
            "REFUSED: palette fill class {class} is not a governed class"
        ));
    }
    if spec["palette"].get(slot).is_some() {
        return Err(format!("REFUSED: palette slot {slot} already present"));
    }
    ensure_fill_block(spec, pre_fill_hash, lane, record);
    spec["palette"][slot] = value.clone();
    let mut entry = Map::new();
    entry.insert("kind".into(), json!("palette_slot"));
    entry.insert("name".into(), json!(slot));
    entry.insert("class".into(), json!(class));
    entry.insert("source".into(), json!(source));
    entry.insert("value".into(), value);
    entry.insert("note".into(), json!(note));
    push_fill(spec, Value::Object(entry));
    Ok(vec![slot.to_string()])
}

/// AUTHORED morph fill: record a channel whose geometric target was
/// authored on the character's own build mesh and rule-10 probed.
/// The artefact description is recorded verbatim.
pub fn fill_morph(
    spec: &mut Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
    name: &str,
    artefact: Value,
) -> Result<Vec<String>, String> {
    let morphs = spec["morphs"].as_array().expect("spec morphs array");
    if morphs.iter().any(|m| m.as_str() == Some(name)) {
        return Err(format!("REFUSED: {name} already in morph list"));
    }
    ensure_fill_block(spec, pre_fill_hash, lane, record);
    spec["morphs"]
        .as_array_mut()
        .expect("spec morphs array")
        .push(json!(name));
    let mut entry = Map::new();
    entry.insert("kind".into(), json!("morph_channel"));
    entry.insert("name".into(), json!(name));
    entry.insert("class".into(), json!("AUTHORED"));
    entry.insert(
        "route".into(),
        json!(
            "geometric target authored on the character's own build mesh; \
             rule-10 displacement probe + judged-size stills in the lane record"
        ),
    );
    entry.insert("artefact".into(), artefact);
    push_fill(spec, Value::Object(entry));
    Ok(vec![name.to_string()])
}

/// Governed spec-block fill. Only the mechanical routes land through
/// the tool: DEFAULTED_FILL (class DEFAULTED), STRUCTURAL_FILL
/// (STRUCTURAL), CANON_ASSEMBLY (ASSEMBLED). AUTHORED_FILL blocks are
/// refused by name — the tool never authors canon.
#[allow(clippy::too_many_arguments)]
pub fn fill_block(
    spec: &mut Value,
    surface: &Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
    name: &str,
    content: Value,
    note: &str,
) -> Result<Vec<String>, String> {
    let entry_def = surface["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|e| e["kind"].as_str() == Some("spec_block") && e["name"].as_str() == Some(name))
        .ok_or_else(|| format!("REFUSED: {name} is not an expected spec block"))?;
    let route = entry_def["fill_route"].as_str().unwrap_or("");
    let class = if route.starts_with("DEFAULTED_FILL") {
        "DEFAULTED"
    } else if route.starts_with("STRUCTURAL_FILL") {
        "STRUCTURAL"
    } else if route.starts_with("CANON_ASSEMBLY") {
        "ASSEMBLED"
    } else if route.starts_with("AUTHORED_FILL") {
        return Err(format!(
            "REFUSED by name: spec block {name} is AUTHORED_FILL \u{2014} authored canon, \
             never a mechanical fill; it lands through its own authoring lane"
        ));
    } else {
        return Err(format!(
            "REFUSED: spec block {name} has ungoverned route {route}"
        ));
    };
    if spec.get(name).is_some() {
        return Err(format!("REFUSED: spec block {name} already present"));
    }
    if !content.is_object() {
        return Err(format!(
            "REFUSED: spec block {name} content must be a JSON object"
        ));
    }
    ensure_fill_block(spec, pre_fill_hash, lane, record);
    spec.as_object_mut()
        .expect("spec object")
        .insert(name.to_string(), content);
    let mut entry = Map::new();
    entry.insert("kind".into(), json!("spec_block"));
    entry.insert("name".into(), json!(name));
    entry.insert("class".into(), json!(class));
    entry.insert("route".into(), json!(route));
    entry.insert("note".into(), json!(note));
    push_fill(spec, Value::Object(entry));
    Ok(vec![name.to_string()])
}

/// Measurement fills are refused by name, always.
pub fn fill_measurement(name: &str) -> Result<Vec<String>, String> {
    Err(format!(
        "REFUSED by name: measurement gap {name} is never filled by this \
         tooling; the instrument-failure determination owns the route"
    ))
}

/// Governed measurement-evidence fill (cups-evidence lane,
/// 2026-12-01). The two measurement gaps (`canon_cup`,
/// `bust_delta_measured`) are two census views of ONE evidence
/// record — the census reads both off `bust_parametric.cup.class`
/// — so one call lands both: it writes the evidence into
/// `bust_parametric.cup` and records one fill entry per gap name,
/// each carrying the prior cup object verbatim so `remove_fills`
/// restores the pre-fill state byte-identically (both entries
/// carry the same prior; restoring it twice is idempotent).
///
/// The evidence record is fail-closed. Required fields:
/// `class` (MEASURED or ESTIMATED — a DERIVED or DEFAULTED value
/// is not a measurement), `grade` (string, or null when the delta
/// falls below the ladder), `delta_cm` (number), `residual_cm`
/// (number), `instrument` (non-empty), `station` (non-empty),
/// `source_artefact` (non-empty), `source_sha256` (64 lowercase
/// hex). Optional: `note`, `governance`.
///
/// Supersession (cups-measured lane, 2026-12-01): a second
/// measurement fill is refused by name UNLESS the new evidence
/// carries a `supersedes_measurement` claim — `{grade, class,
/// delta_cm}` naming the measurement it replaces — that verifies
/// fail-closed against the cup the body currently carries
/// (`check_cup_evidence`). On a verified claim, the prior
/// measurement entries, and any binding or reconciliation entry
/// whose recorded `cup_evidence` is exactly the superseded
/// measurement, are annotated `superseded_by` (the ledger's
/// historical-entry marker: history, carried not checked), and
/// the new entries record the superseded cup verbatim as
/// `prior_cup` — the chain stays append-only and auditable. An
/// unbind entry is never annotated: its `cup_evidence` describes
/// a no-grade state, never a measurement.
pub fn fill_measurement_evidence(
    spec: &mut Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
    evidence: Value,
) -> Result<Vec<String>, String> {
    let ev = evidence
        .as_object()
        .ok_or_else(|| "REFUSED: measurement evidence must be a JSON object".to_string())?;
    let req_str = |k: &str| -> Result<String, String> {
        ev.get(k)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("REFUSED: measurement evidence lacks a non-empty {k}"))
    };
    let req_num = |k: &str| -> Result<f64, String> {
        ev.get(k)
            .and_then(|v| v.as_f64())
            .ok_or_else(|| format!("REFUSED: measurement evidence lacks a numeric {k}"))
    };
    let class = req_str("class")?;
    if !matches!(class.as_str(), "MEASURED" | "ESTIMATED") {
        return Err(format!(
            "REFUSED: measurement evidence class {class} is not a measurement \
             class (MEASURED or ESTIMATED)"
        ));
    }
    let grade = match ev.get("grade") {
        Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => {
            return Err(
                "REFUSED: measurement evidence lacks a grade (string or null)"
                    .to_string(),
            )
        }
    };
    let delta_cm = req_num("delta_cm")?;
    let residual_cm = req_num("residual_cm")?;
    let instrument = req_str("instrument")?;
    let station = req_str("station")?;
    let source_artefact = req_str("source_artefact")?;
    let source_sha256 = req_str("source_sha256")?;
    if source_sha256.len() != 64
        || !source_sha256
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    {
        return Err(
            "REFUSED: measurement evidence source_sha256 is not 64 lowercase hex"
                .to_string(),
        );
    }
    let already_measured = spec
        .get(FILL_BLOCK)
        .and_then(|b| b.get("fills"))
        .and_then(|f| f.as_array())
        .map(|fills| {
            fills
                .iter()
                .any(|f| f["kind"].as_str() == Some("measurement"))
        })
        .unwrap_or(false);
    let mut supersedes_claim: Option<Value> = None;
    if already_measured {
        match ev.get("supersedes_measurement") {
            Some(claim) => {
                // Fail-closed: the claim must name the cup the
                // body currently carries, exactly.
                check_cup_evidence(spec, claim)?;
                supersedes_claim = Some(claim.clone());
            }
            None => {
                return Err("REFUSED: a measurement evidence fill is already recorded \
                     in this spec"
                    .to_string());
            }
        }
    }
    let bust = spec
        .get_mut("bust_parametric")
        .and_then(|b| b.as_object_mut())
        .ok_or_else(|| "REFUSED: spec carries no bust_parametric block".to_string())?;
    let prior_cup = bust.get("cup").cloned().unwrap_or(Value::Null);
    let mut cup = Map::new();
    cup.insert("value".into(), json!(grade));
    cup.insert("class".into(), json!(class));
    cup.insert("delta_cm".into(), json!(delta_cm));
    cup.insert("residual_cm".into(), json!(residual_cm));
    cup.insert("instrument".into(), json!(instrument));
    cup.insert("station".into(), json!(station));
    let mut source = Map::new();
    source.insert("artefact".into(), json!(source_artefact));
    source.insert("sha256".into(), json!(source_sha256));
    cup.insert("source".into(), Value::Object(source));
    if let Some(note) = ev.get("note").and_then(|v| v.as_str()) {
        cup.insert("note".into(), json!(note));
    }
    if let Some(gov) = ev.get("governance").and_then(|v| v.as_str()) {
        cup.insert("governance".into(), json!(gov));
    }
    cup.insert(
        "supersedes".into(),
        json!(
            "the prior cup read, recorded verbatim as prior_cup in this \
             fill's canon_gap_fills entries"
        ),
    );
    bust.insert("cup".into(), Value::Object(cup));
    ensure_fill_block(spec, pre_fill_hash, lane, record);
    if let Some(claim) = &supersedes_claim {
        // Annotate the superseded history before appending the
        // new entries: the prior measurement entries, and any
        // binding / reconciliation entry that consumed exactly
        // the superseded measurement.
        let marker = json!({
            "lane": lane,
            "record": record,
            "class": class,
            "note": "superseded by a later measurement fill whose \
                     supersedes_measurement claim verified against \
                     the cup this entry recorded; this entry is \
                     history, carried not checked",
        });
        let claim_delta = claim.get("delta_cm").and_then(|v| v.as_f64());
        if let Some(fills) = spec
            .get_mut(FILL_BLOCK)
            .and_then(|b| b.get_mut("fills"))
            .and_then(|f| f.as_array_mut())
        {
            for f in fills.iter_mut() {
                let kind = f["kind"].as_str().unwrap_or("");
                let annotate = match kind {
                    "measurement" => true,
                    "binding" | "reconciliation" => f
                        .get("cup_evidence")
                        .map(|ce| {
                            let delta_match =
                                match (ce.get("delta_cm").and_then(|v| v.as_f64()), claim_delta) {
                                    (Some(a), Some(b)) => (a - b).abs() < 1e-9,
                                    _ => false,
                                };
                            ce.get("grade") == claim.get("grade")
                                && ce.get("class") == claim.get("class")
                                && delta_match
                        })
                        .unwrap_or(false),
                    _ => false,
                };
                if annotate {
                    if let Some(o) = f.as_object_mut() {
                        o.insert("superseded_by".into(), marker.clone());
                    }
                }
            }
        }
    }
    let mut names = Vec::new();
    for name in ["canon_cup", "bust_delta_measured"] {
        let mut entry = Map::new();
        entry.insert("kind".into(), json!("measurement"));
        entry.insert("name".into(), json!(name));
        entry.insert("class".into(), json!(class));
        entry.insert("evidence".into(), evidence.clone());
        entry.insert("prior_cup".into(), prior_cup.clone());
        push_fill(spec, Value::Object(entry));
        names.push(name.to_string());
    }
    Ok(names)
}

/// Shared evidence check for the cup-consuming fills (bindings,
/// reconciliation): the spec body's `bust_parametric.cup` must
/// carry exactly the claimed evidence — grade (string, or null
/// when ungraded) in `value`, `class`, `delta_cm`. A file that
/// disagrees with the body refuses by name: the planted-
/// contradiction discipline of the measurement fill, applied to
/// everything that consumes the measurement.
fn check_cup_evidence(
    spec: &Value,
    ev: &Value,
) -> Result<(Option<String>, String, f64), String> {
    let ev = ev
        .as_object()
        .ok_or_else(|| "REFUSED: cup_evidence must be a JSON object".to_string())?;
    let grade = match ev.get("grade") {
        Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => {
            return Err(
                "REFUSED: cup_evidence lacks a grade (string or null)".to_string(),
            )
        }
    };
    let class = ev
        .get("class")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "REFUSED: cup_evidence lacks a class".to_string())?
        .to_string();
    let delta_cm = ev
        .get("delta_cm")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "REFUSED: cup_evidence lacks a numeric delta_cm".to_string())?;
    let cup = spec
        .get("bust_parametric")
        .and_then(|b| b.get("cup"))
        .ok_or_else(|| "REFUSED: spec carries no bust_parametric.cup".to_string())?;
    let body_grade = match cup.get("value") {
        Some(Value::Null) | None => None,
        Some(Value::String(s)) => Some(s.clone()),
        _ => return Err("REFUSED: body cup value is neither string nor null".to_string()),
    };
    if body_grade != grade {
        return Err(format!(
            "REFUSED: cup evidence grade {grade:?} contradicts the spec body's \
             cup value {body_grade:?}"
        ));
    }
    let body_class = cup.get("class").and_then(|v| v.as_str()).unwrap_or("");
    if body_class != class {
        return Err(format!(
            "REFUSED: cup evidence class {class} contradicts the spec body's \
             cup class {body_class}"
        ));
    }
    let body_delta = cup.get("delta_cm").and_then(|v| v.as_f64());
    match body_delta {
        Some(d) if (d - delta_cm).abs() < 1e-9 => {}
        other => {
            return Err(format!(
                "REFUSED: cup evidence delta_cm {delta_cm} contradicts the spec \
                 body's cup delta {other:?}"
            ))
        }
    }
    Ok((grade, class, delta_cm))
}

fn fills_contain(spec: &Value, kind: &str) -> bool {
    spec.get(FILL_BLOCK)
        .and_then(|b| b.get("fills"))
        .and_then(|f| f.as_array())
        .map(|fills| fills.iter().any(|f| f["kind"].as_str() == Some(kind)))
        .unwrap_or(false)
}

/// Governed cup-bindings fill (cups fold-in lane, 2026-12-01).
/// Binds the two cup consumers that the cups-evidence lane left
/// open — the physics spring profile (`physics.spring_profile_ref`)
/// and the lactation flow rates (`state_axes.lactation.
/// flow_binding`) — to the cup evidence the body already carries.
///
/// Bindings file (`torogao-canon-gap-cup-bindings/1`):
/// `cup_evidence` (must agree with the body, fail-closed),
/// `spring_profile` — either `{"action": "bind", "key":
/// "at_cup_<grade>_softness_<s>_firmness_<f>", "profile": {...}}`
/// (the spec must currently stand PENDING with no at_cup_* key;
/// the profile must carry the four spring numbers and a source)
/// or `{"action": "pend", "pending": "<text>"}` (the spec must
/// currently stand PENDING; the reason text is replaced — the
/// ungraded case, where the landed evidence changes the reason
/// but no grade exists to bind) — and optionally
/// `lactation_flow_binding` (replacement text).
///
/// One fill entry (`binding` / `cup_bindings`) records the prior
/// and applied values of every touched field verbatim;
/// `remove_fills` restores the priors.
pub fn fill_cup_bindings(
    spec: &mut Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
    bindings: Value,
) -> Result<Vec<String>, String> {
    let b = bindings
        .as_object()
        .ok_or_else(|| "REFUSED: bindings file must be a JSON object".to_string())?;
    if !b
        .get("format")
        .and_then(|v| v.as_str())
        .map(|s| s.starts_with("torogao-canon-gap-cup-bindings/1"))
        .unwrap_or(false)
    {
        return Err(
            "REFUSED: bindings file does not name torogao-canon-gap-cup-bindings/1"
                .to_string(),
        );
    }
    let ev = b
        .get("cup_evidence")
        .cloned()
        .ok_or_else(|| "REFUSED: bindings file lacks cup_evidence".to_string())?;
    let (grade, class, _delta) = check_cup_evidence(spec, &ev)?;
    if fills_contain(spec, "binding") {
        return Err(
            "REFUSED: a cup-bindings fill is already recorded in this spec"
                .to_string(),
        );
    }
    let mut prior = Map::new();
    let mut applied = Map::new();

    // --- spring profile -----------------------------------------
    let sp = b
        .get("spring_profile")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "REFUSED: bindings file lacks a spring_profile object".to_string())?;
    let spr = spec
        .get("physics")
        .and_then(|p| p.get("spring_profile_ref"))
        .cloned()
        .ok_or_else(|| "REFUSED: spec carries no physics.spring_profile_ref".to_string())?;
    prior.insert("spring_profile_ref".into(), spr.clone());
    let mut new_spr = spr
        .as_object()
        .cloned()
        .ok_or_else(|| "REFUSED: physics.spring_profile_ref is not an object".to_string())?;
    match sp.get("action").and_then(|v| v.as_str()) {
        Some("bind") => {
            let g = grade.clone().ok_or_else(|| {
                "REFUSED: spring bind action needs a graded cup; the evidence \
                 is ungraded"
                    .to_string()
            })?;
            let key = sp
                .get("key")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "REFUSED: bind action lacks a key".to_string())?;
            if !key.starts_with(&format!("at_cup_{g}_")) {
                return Err(format!(
                    "REFUSED: bind key {key} does not name the evidenced grade {g}"
                ));
            }
            let profile = sp
                .get("profile")
                .and_then(|v| v.as_object())
                .ok_or_else(|| "REFUSED: bind action lacks a profile object".to_string())?;
            for f in [
                "bake_mass_factor",
                "runtime_stiffness_prime",
                "runtime_drag_prime",
                "runtime_gravity_prime",
            ] {
                if profile.get(f).and_then(|v| v.as_f64()).is_none() {
                    return Err(format!(
                        "REFUSED: spring profile lacks a numeric {f}"
                    ));
                }
            }
            if profile
                .get("source")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .is_none()
            {
                return Err(
                    "REFUSED: spring profile lacks a non-empty source".to_string()
                );
            }
            if !new_spr.contains_key("pending") {
                return Err(
                    "REFUSED: spring profile does not stand PENDING — nothing \
                     to bind (a bound profile is re-bound only by the \
                     reconciliation route)"
                        .to_string(),
                );
            }
            if new_spr.keys().any(|k| k.starts_with("at_cup_")) {
                return Err(
                    "REFUSED: spring profile already carries an at_cup_* \
                     binding alongside its PENDING marker"
                        .to_string(),
                );
            }
            new_spr.remove("pending");
            new_spr.insert(key.to_string(), Value::Object(profile.clone()));
        }
        Some("pend") => {
            let text = sp
                .get("pending")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "REFUSED: pend action lacks pending text".to_string())?;
            if !new_spr.contains_key("pending") {
                return Err(
                    "REFUSED: spring profile does not stand PENDING — the \
                     pend action only re-reasons a pending profile (unbinding \
                     a bound profile is the reconciliation route)"
                        .to_string(),
                );
            }
            if new_spr.keys().any(|k| k.starts_with("at_cup_")) {
                return Err(
                    "REFUSED: spring profile carries an at_cup_* binding \
                     alongside its PENDING marker"
                        .to_string(),
                );
            }
            new_spr.insert("pending".into(), json!(text));
        }
        other => {
            return Err(format!(
                "REFUSED: spring_profile action {other:?} is not bind|pend"
            ))
        }
    }
    spec["physics"]["spring_profile_ref"] = Value::Object(new_spr.clone());
    applied.insert("spring_profile_ref".into(), Value::Object(new_spr));

    // --- lactation flow binding (optional) ----------------------
    if let Some(text) = b.get("lactation_flow_binding") {
        let text = text
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                "REFUSED: lactation_flow_binding is not a non-empty string".to_string()
            })?;
        let cur = spec
            .get("state_axes")
            .and_then(|s| s.get("lactation"))
            .and_then(|l| l.get("flow_binding"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                "REFUSED: spec carries no state_axes.lactation.flow_binding"
                    .to_string()
            })?;
        prior.insert("lactation_flow_binding".into(), json!(cur));
        spec["state_axes"]["lactation"]["flow_binding"] = json!(text);
        applied.insert("lactation_flow_binding".into(), json!(text));
    }

    ensure_fill_block(spec, pre_fill_hash, lane, record);
    let mut entry = Map::new();
    entry.insert("kind".into(), json!("binding"));
    entry.insert("name".into(), json!("cup_bindings"));
    entry.insert("class".into(), json!(class));
    entry.insert("cup_evidence".into(), ev);
    entry.insert("prior".into(), Value::Object(prior));
    entry.insert("applied".into(), Value::Object(applied));
    if let Some(note) = b.get("note").and_then(|v| v.as_str()) {
        entry.insert("note".into(), json!(note));
    }
    push_fill(spec, Value::Object(entry));
    Ok(vec!["cup_bindings".to_string()])
}

/// Governed cup reconciliation (cups fold-in lane, 2026-12-01).
/// The Prima case: a spec whose cup carries a governed
/// measurement fill whose read DIVERGES from the read its
/// bindings consume. The reconciliation lands the divergence's
/// resolution in the open — the reconciled governance text and
/// the reconciliation object ride inside `bust_parametric.cup`
/// beside the measurement evidence (which is NOT rewritten),
/// and every binding that consumed the superseded read is
/// unbound in the same act, its prior value recorded verbatim
/// in the fill entry.
///
/// Reconciliation file (`torogao-canon-gap-cup-reconciliation/1`):
/// `cup_evidence` (must agree with the body; grade must be null
/// — a graded cup binds, it does not reconcile), `governance`,
/// `reconciliation` (object), `bust_class` (replacement header
/// for the bust block), `pb_bust_size` (replacement object; the
/// body must currently carry an at_cup_* conversion — the struck
/// binding), `spring_pending` (the spring profile must currently
/// carry an at_cup_* key; the keys are removed and this PENDING
/// text set), `lactation_flow_binding` (replacement text).
/// A measurement fill must already be recorded; reconciling
/// without one refuses by name.
pub fn reconcile_cup(
    spec: &mut Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
    rec: Value,
) -> Result<Vec<String>, String> {
    let r = rec
        .as_object()
        .ok_or_else(|| "REFUSED: reconciliation file must be a JSON object".to_string())?;
    if !r
        .get("format")
        .and_then(|v| v.as_str())
        .map(|s| s.starts_with("torogao-canon-gap-cup-reconciliation/1"))
        .unwrap_or(false)
    {
        return Err(
            "REFUSED: reconciliation file does not name \
             torogao-canon-gap-cup-reconciliation/1"
                .to_string(),
        );
    }
    if !fills_contain(spec, "measurement") {
        return Err(
            "REFUSED: no measurement evidence fill is recorded in this spec — \
             there is no measured read to reconcile against"
                .to_string(),
        );
    }
    if fills_contain(spec, "reconciliation") {
        return Err(
            "REFUSED: a cup reconciliation is already recorded in this spec"
                .to_string(),
        );
    }
    let ev = r
        .get("cup_evidence")
        .cloned()
        .ok_or_else(|| "REFUSED: reconciliation file lacks cup_evidence".to_string())?;
    let (grade, class, _delta) = check_cup_evidence(spec, &ev)?;
    if grade.is_some() {
        return Err(
            "REFUSED: reconciliation is the ungraded outcome; a graded cup \
             binds via fill-cup-bindings, it does not reconcile"
                .to_string(),
        );
    }
    let req_str = |k: &str| -> Result<String, String> {
        r.get(k)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("REFUSED: reconciliation file lacks a non-empty {k}"))
    };
    let governance = req_str("governance")?;
    let bust_class = req_str("bust_class")?;
    let spring_pending = req_str("spring_pending")?;
    let flow_text = req_str("lactation_flow_binding")?;
    let reconciliation = r
        .get("reconciliation")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "REFUSED: reconciliation file lacks a reconciliation object".to_string())?
        .clone();
    let new_pb = r
        .get("pb_bust_size")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "REFUSED: reconciliation file lacks a pb_bust_size object".to_string())?
        .clone();

    let bust = spec
        .get("bust_parametric")
        .and_then(|b| b.as_object())
        .ok_or_else(|| "REFUSED: spec carries no bust_parametric block".to_string())?;
    if bust
        .get("cup")
        .and_then(|c| c.get("reconciliation"))
        .is_some()
    {
        return Err(
            "REFUSED: bust_parametric.cup already carries a reconciliation"
                .to_string(),
        );
    }
    let pb = bust.get("pb_bust_size").and_then(|v| v.as_object()).ok_or_else(|| {
        "REFUSED: spec carries no bust_parametric.pb_bust_size object".to_string()
    })?;
    if !pb.keys().any(|k| k.starts_with("at_cup_")) {
        return Err(
            "REFUSED: pb_bust_size carries no at_cup_* conversion — no struck \
             binding to unbind"
                .to_string(),
        );
    }
    let spr = spec
        .get("physics")
        .and_then(|p| p.get("spring_profile_ref"))
        .and_then(|v| v.as_object())
        .ok_or_else(|| "REFUSED: spec carries no physics.spring_profile_ref".to_string())?;
    if !spr.keys().any(|k| k.starts_with("at_cup_")) {
        return Err(
            "REFUSED: spring profile carries no at_cup_* binding — no struck \
             binding to unbind"
                .to_string(),
        );
    }
    let cur_flow = spec
        .get("state_axes")
        .and_then(|s| s.get("lactation"))
        .and_then(|l| l.get("flow_binding"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            "REFUSED: spec carries no state_axes.lactation.flow_binding".to_string()
        })?
        .to_string();

    // Priors, verbatim.
    let mut prior = Map::new();
    prior.insert(
        "cup_governance".into(),
        bust["cup"].get("governance").cloned().unwrap_or(Value::Null),
    );
    prior.insert(
        "bust_class".into(),
        bust.get("class").cloned().unwrap_or(Value::Null),
    );
    prior.insert(
        "pb_bust_size".into(),
        bust.get("pb_bust_size").cloned().unwrap_or(Value::Null),
    );
    prior.insert(
        "spring_profile_ref".into(),
        spec["physics"]["spring_profile_ref"].clone(),
    );
    prior.insert("lactation_flow_binding".into(), json!(cur_flow));

    // Apply.
    let bust = spec
        .get_mut("bust_parametric")
        .and_then(|b| b.as_object_mut())
        .expect("bust_parametric object");
    bust.insert("class".into(), json!(bust_class));
    bust.insert("pb_bust_size".into(), Value::Object(new_pb));
    let cup = bust
        .get_mut("cup")
        .and_then(|c| c.as_object_mut())
        .expect("cup object");
    cup.insert("governance".into(), json!(governance));
    cup.insert(
        "reconciliation".into(),
        Value::Object(reconciliation.clone()),
    );
    let spr = spec["physics"]["spring_profile_ref"]
        .as_object_mut()
        .expect("spring_profile_ref object");
    let at_keys: Vec<String> = spr
        .keys()
        .filter(|k| k.starts_with("at_cup_"))
        .cloned()
        .collect();
    for k in at_keys {
        spr.remove(&k);
    }
    spr.insert("pending".into(), json!(spring_pending));
    spec["state_axes"]["lactation"]["flow_binding"] = json!(flow_text);

    let mut applied = Map::new();
    applied.insert("cup_governance".into(), json!(governance));
    applied.insert(
        "cup_reconciliation".into(),
        Value::Object(reconciliation),
    );
    applied.insert("bust_class".into(), json!(bust_class));
    applied.insert(
        "pb_bust_size".into(),
        spec["bust_parametric"]["pb_bust_size"].clone(),
    );
    applied.insert(
        "spring_profile_ref".into(),
        spec["physics"]["spring_profile_ref"].clone(),
    );
    applied.insert("lactation_flow_binding".into(), json!(flow_text));

    ensure_fill_block(spec, pre_fill_hash, lane, record);
    let mut entry = Map::new();
    entry.insert("kind".into(), json!("reconciliation"));
    entry.insert("name".into(), json!("cup_reconciliation"));
    entry.insert("class".into(), json!(class));
    entry.insert("cup_evidence".into(), ev);
    entry.insert("prior".into(), Value::Object(prior));
    entry.insert("applied".into(), Value::Object(applied));
    if let Some(note) = r.get("note").and_then(|v| v.as_str()) {
        entry.insert("note".into(), json!(note));
    }
    push_fill(spec, Value::Object(entry));
    Ok(vec!["cup_reconciliation".to_string()])
}

/// Governed cup unbind (alma-unbind lane, 2026-12-01). The case
/// the reconciliation route cannot take: a spec whose cup
/// carries a DERIVED grade its own block disclaims as canon,
/// whose canon evidence class is NO-EVIDENCE (no measurement
/// fill exists — there is no measured read to reconcile
/// against), and whose bindings stand bound at the disclaimed
/// grade. Under the Owner's strict NO-EVIDENCE ⇒ PENDING
/// ruling (2026-12-01) the grade is struck as the cup of
/// record and every binding that consumed it is unbound in
/// the same act, its prior value recorded verbatim in the
/// fill entry.
///
/// Unbind file (`torogao-canon-gap-cup-unbind/1`):
/// `cup_evidence` (must be exactly the NO-EVIDENCE outcome —
/// grade null, class "NO-EVIDENCE", delta_cm null; any other
/// outcome routes elsewhere and refuses), `struck_grade`
/// (must equal the body's current cup value), `governance`
/// and `pending` (the new cup object's texts), `unbind`
/// (object recorded into the cup; the verb adds `prior_cup`
/// — the body's entire prior cup object, verbatim — so the
/// struck derivation stands as history in-block),
/// `bust_class` (replacement header for the bust block),
/// `pb_bust_size` (replacement object; must carry no at_cup_*
/// key; the body must currently carry one — the struck
/// conversion), `spring_pending` (the spring profile must
/// currently carry an at_cup_* key; the keys are removed and
/// this PENDING text set), `lactation_flow_binding`
/// (replacement text). A measurement fill refuses by name —
/// where a measured read exists, the reconciliation route
/// governs.
pub fn unbind_cup(
    spec: &mut Value,
    pre_fill_hash: &str,
    lane: &str,
    record: &str,
    unb: Value,
) -> Result<Vec<String>, String> {
    let u = unb
        .as_object()
        .ok_or_else(|| "REFUSED: unbind file must be a JSON object".to_string())?;
    if !u
        .get("format")
        .and_then(|v| v.as_str())
        .map(|s| s.starts_with("torogao-canon-gap-cup-unbind/1"))
        .unwrap_or(false)
    {
        return Err(
            "REFUSED: unbind file does not name torogao-canon-gap-cup-unbind/1"
                .to_string(),
        );
    }
    if fills_contain(spec, "measurement") {
        return Err(
            "REFUSED: a measurement evidence fill is recorded in this spec — \
             a measured read reconciles via reconcile-cup; the unbind route \
             is only for the NO-EVIDENCE case"
                .to_string(),
        );
    }
    if fills_contain(spec, "reconciliation") {
        return Err(
            "REFUSED: a cup reconciliation is already recorded in this spec"
                .to_string(),
        );
    }
    if fills_contain(spec, "unbind") {
        return Err(
            "REFUSED: a cup unbind is already recorded in this spec".to_string(),
        );
    }
    let ev = u
        .get("cup_evidence")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "REFUSED: unbind file lacks a cup_evidence object".to_string())?;
    match ev.get("grade") {
        Some(Value::Null) => {}
        _ => {
            return Err(
                "REFUSED: unbind cup_evidence grade must be null — the \
                 unbind is the NO-EVIDENCE outcome; a graded cup binds \
                 via fill-cup-bindings"
                    .to_string(),
            )
        }
    }
    match ev.get("class").and_then(|v| v.as_str()) {
        Some("NO-EVIDENCE") => {}
        other => {
            return Err(format!(
                "REFUSED: unbind cup_evidence class {other:?} is not \
                 NO-EVIDENCE — the unbind route is only for the \
                 NO-EVIDENCE case"
            ))
        }
    }
    match ev.get("delta_cm") {
        Some(Value::Null) => {}
        _ => {
            return Err(
                "REFUSED: unbind cup_evidence delta_cm must be null — \
                 nothing has been measured"
                    .to_string(),
            )
        }
    }
    let ev = u.get("cup_evidence").cloned().unwrap_or(Value::Null);
    let struck_grade = u
        .get("struck_grade")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "REFUSED: unbind file lacks a struck_grade".to_string())?
        .to_string();
    let req_str = |k: &str| -> Result<String, String> {
        u.get(k)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("REFUSED: unbind file lacks a non-empty {k}"))
    };
    let governance = req_str("governance")?;
    let pending = req_str("pending")?;
    let bust_class = req_str("bust_class")?;
    let spring_pending = req_str("spring_pending")?;
    let flow_text = req_str("lactation_flow_binding")?;
    let mut unbind_obj = u
        .get("unbind")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "REFUSED: unbind file lacks an unbind object".to_string())?
        .clone();
    if unbind_obj.contains_key("prior_cup") {
        return Err(
            "REFUSED: the unbind object must not carry prior_cup — the \
             verb records the body's prior cup object verbatim itself"
                .to_string(),
        );
    }
    let new_pb = u
        .get("pb_bust_size")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "REFUSED: unbind file lacks a pb_bust_size object".to_string())?
        .clone();
    if new_pb.keys().any(|k| k.starts_with("at_cup_")) {
        return Err(
            "REFUSED: the replacement pb_bust_size carries an at_cup_* \
             conversion — an unbind binds nothing"
                .to_string(),
        );
    }

    let bust = spec
        .get("bust_parametric")
        .and_then(|b| b.as_object())
        .ok_or_else(|| "REFUSED: spec carries no bust_parametric block".to_string())?;
    let cup = bust
        .get("cup")
        .and_then(|c| c.as_object())
        .ok_or_else(|| "REFUSED: spec carries no bust_parametric.cup object".to_string())?;
    if cup.contains_key("unbind") {
        return Err(
            "REFUSED: bust_parametric.cup already carries an unbind".to_string(),
        );
    }
    let body_grade = match cup.get("value") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Null) | None => None,
        _ => {
            return Err(
                "REFUSED: body cup value is neither string nor null".to_string(),
            )
        }
    };
    if body_grade.as_deref() != Some(struck_grade.as_str()) {
        return Err(format!(
            "REFUSED: struck_grade {struck_grade} does not match the spec \
             body's cup value {body_grade:?} — nothing to strike"
        ));
    }
    let pb = bust.get("pb_bust_size").and_then(|v| v.as_object()).ok_or_else(|| {
        "REFUSED: spec carries no bust_parametric.pb_bust_size object".to_string()
    })?;
    if !pb.keys().any(|k| k.starts_with("at_cup_")) {
        return Err(
            "REFUSED: pb_bust_size carries no at_cup_* conversion — no struck \
             binding to unbind"
                .to_string(),
        );
    }
    let spr = spec
        .get("physics")
        .and_then(|p| p.get("spring_profile_ref"))
        .and_then(|v| v.as_object())
        .ok_or_else(|| "REFUSED: spec carries no physics.spring_profile_ref".to_string())?;
    if !spr.keys().any(|k| k.starts_with("at_cup_")) {
        return Err(
            "REFUSED: spring profile carries no at_cup_* binding — no struck \
             binding to unbind"
                .to_string(),
        );
    }
    let cur_flow = spec
        .get("state_axes")
        .and_then(|s| s.get("lactation"))
        .and_then(|l| l.get("flow_binding"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            "REFUSED: spec carries no state_axes.lactation.flow_binding".to_string()
        })?
        .to_string();

    // Priors, verbatim — the whole cup object included: the
    // unbind restructures it, so the struck derivation stands
    // as history in the ledger as well as in-block.
    let mut prior = Map::new();
    prior.insert("cup".into(), bust.get("cup").cloned().unwrap_or(Value::Null));
    prior.insert(
        "bust_class".into(),
        bust.get("class").cloned().unwrap_or(Value::Null),
    );
    prior.insert(
        "pb_bust_size".into(),
        bust.get("pb_bust_size").cloned().unwrap_or(Value::Null),
    );
    prior.insert(
        "spring_profile_ref".into(),
        spec["physics"]["spring_profile_ref"].clone(),
    );
    prior.insert("lactation_flow_binding".into(), json!(cur_flow));

    // Apply. The new cup object: no grade of record, the
    // NO-EVIDENCE class stated on the block, the PENDING
    // reason, the governance text, and the unbind record with
    // the prior cup preserved verbatim inside it.
    unbind_obj.insert(
        "prior_cup".into(),
        bust.get("cup").cloned().unwrap_or(Value::Null),
    );
    let mut new_cup = Map::new();
    new_cup.insert("value".into(), Value::Null);
    new_cup.insert("class".into(), json!("NO-EVIDENCE"));
    new_cup.insert("pending".into(), json!(pending));
    new_cup.insert("governance".into(), json!(governance));
    new_cup.insert("unbind".into(), Value::Object(unbind_obj.clone()));

    let bust = spec
        .get_mut("bust_parametric")
        .and_then(|b| b.as_object_mut())
        .expect("bust_parametric object");
    bust.insert("class".into(), json!(bust_class));
    bust.insert("pb_bust_size".into(), Value::Object(new_pb));
    bust.insert("cup".into(), Value::Object(new_cup.clone()));
    let spr = spec["physics"]["spring_profile_ref"]
        .as_object_mut()
        .expect("spring_profile_ref object");
    let at_keys: Vec<String> = spr
        .keys()
        .filter(|k| k.starts_with("at_cup_"))
        .cloned()
        .collect();
    for k in at_keys {
        spr.remove(&k);
    }
    spr.insert("pending".into(), json!(spring_pending));
    spec["state_axes"]["lactation"]["flow_binding"] = json!(flow_text);

    let mut applied = Map::new();
    applied.insert("cup".into(), Value::Object(new_cup));
    applied.insert("cup_governance".into(), json!(governance));
    applied.insert("cup_unbind".into(), Value::Object(unbind_obj));
    applied.insert("bust_class".into(), json!(bust_class));
    applied.insert(
        "pb_bust_size".into(),
        spec["bust_parametric"]["pb_bust_size"].clone(),
    );
    applied.insert(
        "spring_profile_ref".into(),
        spec["physics"]["spring_profile_ref"].clone(),
    );
    applied.insert("lactation_flow_binding".into(), json!(flow_text));

    ensure_fill_block(spec, pre_fill_hash, lane, record);
    let mut entry = Map::new();
    entry.insert("kind".into(), json!("unbind"));
    entry.insert("name".into(), json!("cup_unbind"));
    entry.insert("class".into(), json!("NO-EVIDENCE"));
    entry.insert("cup_evidence".into(), ev);
    entry.insert("prior".into(), Value::Object(prior));
    entry.insert("applied".into(), Value::Object(applied));
    if let Some(note) = u.get("note").and_then(|v| v.as_str()) {
        entry.insert("note".into(), json!(note));
    }
    push_fill(spec, Value::Object(entry));
    Ok(vec!["cup_unbind".to_string()])
}

/// Remove exactly what the fill block records. Returns the recorded
/// pre-fill hash.
pub fn remove_fills(spec: &mut Value) -> Result<String, String> {
    let block = spec
        .get(FILL_BLOCK)
        .cloned()
        .ok_or_else(|| "no canon_gap_fills block present".to_string())?;
    let pre = block["pre_fill_spec_sha256"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let fills = block["fills"].as_array().cloned().unwrap_or_default();
    let mut measurement_restored = false;
    for f in &fills {
        let name = f["name"].as_str().unwrap_or("");
        match f["kind"].as_str().unwrap_or("") {
            "palette_slot" => {
                if let Some(p) = spec.get_mut("palette").and_then(|p| p.as_object_mut()) {
                    p.remove(name);
                }
            }
            "morph_channel" => {
                if let Some(m) = spec.get_mut("morphs").and_then(|m| m.as_array_mut()) {
                    m.retain(|x| x.as_str() != Some(name));
                }
            }
            "spec_block" => {
                if let Some(o) = spec.as_object_mut() {
                    o.remove(name);
                }
            }
            "measurement" => {
                // Restore the cup object the evidence fill replaced.
                // Both measurement entries carry the same prior, so
                // restoring from either is idempotent. With a
                // supersession chain (cups-measured lane), later
                // entries' priors are the intermediate cups the
                // chain passed through: only the FIRST measurement
                // entry's prior is the pre-measurement cup, and
                // only it restores — the chain unwinds in one pass.
                if !measurement_restored {
                    measurement_restored = true;
                    if let Some(prior) = f.get("prior_cup") {
                        if let Some(bust) = spec
                            .get_mut("bust_parametric")
                            .and_then(|b| b.as_object_mut())
                        {
                            if prior.is_null() {
                                bust.remove("cup");
                            } else {
                                bust.insert("cup".into(), prior.clone());
                            }
                        }
                    }
                }
            }
            "binding" => {
                // Restore the cup consumers the bindings fill
                // rebound, from the priors it recorded verbatim.
                if let Some(prior) = f.get("prior") {
                    if let Some(spr) = prior.get("spring_profile_ref") {
                        if let Some(phys) =
                            spec.get_mut("physics").and_then(|p| p.as_object_mut())
                        {
                            phys.insert("spring_profile_ref".into(), spr.clone());
                        }
                    }
                    if let Some(flow) = prior.get("lactation_flow_binding") {
                        if let Some(lac) = spec
                            .get_mut("state_axes")
                            .and_then(|s| s.get_mut("lactation"))
                            .and_then(|l| l.as_object_mut())
                        {
                            lac.insert("flow_binding".into(), flow.clone());
                        }
                    }
                }
            }
            "reconciliation" => {
                // Restore every field the reconciliation rebound.
                // The cup part is guarded: if the measurement arm
                // already restored the pre-measurement cup wholesale
                // (it runs earlier in the ledger), the reconciliation
                // key is gone and there is nothing left to restore.
                if let Some(prior) = f.get("prior") {
                    if let Some(bust) = spec
                        .get_mut("bust_parametric")
                        .and_then(|b| b.as_object_mut())
                    {
                        if let Some(cup) =
                            bust.get_mut("cup").and_then(|c| c.as_object_mut())
                        {
                            if cup.contains_key("reconciliation") {
                                cup.remove("reconciliation");
                                match prior.get("cup_governance") {
                                    Some(Value::Null) | None => {
                                        cup.remove("governance");
                                    }
                                    Some(g) => {
                                        cup.insert("governance".into(), g.clone());
                                    }
                                }
                            }
                        }
                        if let Some(bc) = prior.get("bust_class") {
                            if bc.is_null() {
                                bust.remove("class");
                            } else {
                                bust.insert("class".into(), bc.clone());
                            }
                        }
                        if let Some(pb) = prior.get("pb_bust_size") {
                            if pb.is_null() {
                                bust.remove("pb_bust_size");
                            } else {
                                bust.insert("pb_bust_size".into(), pb.clone());
                            }
                        }
                    }
                    if let Some(spr) = prior.get("spring_profile_ref") {
                        if let Some(phys) =
                            spec.get_mut("physics").and_then(|p| p.as_object_mut())
                        {
                            phys.insert("spring_profile_ref".into(), spr.clone());
                        }
                    }
                    if let Some(flow) = prior.get("lactation_flow_binding") {
                        if let Some(lac) = spec
                            .get_mut("state_axes")
                            .and_then(|s| s.get_mut("lactation"))
                            .and_then(|l| l.as_object_mut())
                        {
                            lac.insert("flow_binding".into(), flow.clone());
                        }
                    }
                }
            }
            "unbind" => {
                // Restore every field the unbind rebound, from
                // the priors it recorded verbatim — the cup
                // object wholesale (the unbind restructured
                // it; no other fill kind that touches the cup
                // can coexist with an unbind, which refuses
                // where a measurement fill is recorded).
                if let Some(prior) = f.get("prior") {
                    if let Some(bust) = spec
                        .get_mut("bust_parametric")
                        .and_then(|b| b.as_object_mut())
                    {
                        if let Some(cup) = prior.get("cup") {
                            if cup.is_null() {
                                bust.remove("cup");
                            } else {
                                bust.insert("cup".into(), cup.clone());
                            }
                        }
                        if let Some(bc) = prior.get("bust_class") {
                            if bc.is_null() {
                                bust.remove("class");
                            } else {
                                bust.insert("class".into(), bc.clone());
                            }
                        }
                        if let Some(pb) = prior.get("pb_bust_size") {
                            if pb.is_null() {
                                bust.remove("pb_bust_size");
                            } else {
                                bust.insert("pb_bust_size".into(), pb.clone());
                            }
                        }
                    }
                    if let Some(spr) = prior.get("spring_profile_ref") {
                        if let Some(phys) =
                            spec.get_mut("physics").and_then(|p| p.as_object_mut())
                        {
                            phys.insert("spring_profile_ref".into(), spr.clone());
                        }
                    }
                    if let Some(flow) = prior.get("lactation_flow_binding") {
                        if let Some(lac) = spec
                            .get_mut("state_axes")
                            .and_then(|s| s.get_mut("lactation"))
                            .and_then(|l| l.as_object_mut())
                        {
                            lac.insert("flow_binding".into(), flow.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(o) = spec.as_object_mut() {
        o.remove(FILL_BLOCK);
    }
    Ok(pre)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lux_skin() -> Vec<f64> {
        vec![0.945, 0.825, 0.71]
    }

    #[test]
    fn relations_reproduce_the_lux_trial_values() {
        let s = surface();
        let areola = areola_from_skin(&s, &lux_skin());
        assert_eq!(areola, vec![json!(0.6039), json!(0.4859), json!(0.4537), json!(1)]);
        let nipple = nipple_from_areola(&s, &rgb_of(&json!(areola)));
        assert_eq!(nipple, vec![json!(0.5133), json!(0.413), json!(0.3856), json!(1)]);
    }

    #[test]
    fn relations_reproduce_fleet_vectors() {
        // CPython-computed vectors for the fleet-fill lane's girls.
        let s = surface();
        let cases: &[(&[f64], [f64; 3], [f64; 3])] = &[
            (
                &[0.953, 0.851, 0.776],
                [0.609, 0.5127, 0.4959],
                [0.5176, 0.4358, 0.4215],
            ),
            (
                &[0.93, 0.8, 0.68],
                [0.5943, 0.4673, 0.4345],
                [0.5052, 0.3972, 0.3693],
            ),
            (
                &[0.94, 0.83, 0.72],
                [0.6007, 0.4917, 0.4601],
                [0.5106, 0.4179, 0.3911],
            ),
        ];
        for (skin, want_a, want_n) in cases {
            let a = areola_from_skin(&s, skin);
            let got_a: Vec<f64> = a.iter().take(3).map(|v| v.as_f64().unwrap()).collect();
            assert_eq!(got_a, want_a.to_vec(), "areola for {skin:?}");
            let n = nipple_from_areola(&s, &rgb_of(&json!(a)));
            let got_n: Vec<f64> = n.iter().take(3).map(|v| v.as_f64().unwrap()).collect();
            assert_eq!(got_n, want_n.to_vec(), "nipple for {skin:?}");
        }
    }

    #[test]
    fn palette_fill_without_skin_is_refused_by_name_not_a_panic() {
        // Regression (foundry-spec-minting lane, 2026-12-01): a spec whose
        // palette carries no Skin slot (Maren/Solenne/Sable/Wrenna minted
        // specs) made fill_palette index an empty colour vector and panic.
        let s = surface();
        let mut spec = json!({"character": "T", "palette": {"Hair": [0.1, 0.2, 0.3, 1]}, "morphs": []});
        let err = fill_palette(&mut spec, &s, "00", DEFAULT_LANE, DEFAULT_RECORD).unwrap_err();
        assert!(err.starts_with("REFUSED by name: palette fill derives Areola"), "{err}");
    }

    #[test]
    fn measurement_fill_is_refused_by_name() {
        let err = fill_measurement("canon_cup").unwrap_err();
        assert!(err.starts_with("REFUSED by name: measurement gap canon_cup"));
    }

    fn evidence(class: &str) -> Value {
        json!({
            "class": class,
            "grade": "B",
            "delta_cm": 12.3,
            "residual_cm": 0.12,
            "instrument": "cure D (areola-anchored stations, tape reads)",
            "station": "bust = areola centroid height; underbust = bust - 7.16 cm x height scale",
            "source_artefact": "pin.glb",
            "source_sha256": "a".repeat(64),
        })
    }

    #[test]
    fn measurement_evidence_fill_lands_and_remove_restores() {
        // A spec with a NO-EVIDENCE cup and a pre-existing fill
        // block (an earlier lane's palette fill): the measurement
        // fill appends, and remove_fills restores the ORIGINAL
        // serialization byte-identically.
        let mut spec = json!({
            "character": "T",
            "palette": {"Skin": [0.9, 0.8, 0.7, 1]},
            "morphs": [],
            "bust_parametric": {"cup": {"value": null, "class": "NO-EVIDENCE"}},
        });
        let s = surface();
        let pristine = pyjson::dumps(&spec);
        fill_palette(&mut spec, &s, "00", DEFAULT_LANE, DEFAULT_RECORD).unwrap();
        let done = fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("ESTIMATED"),
        )
        .unwrap();
        assert_eq!(done, vec!["canon_cup", "bust_delta_measured"]);
        assert_eq!(spec["bust_parametric"]["cup"]["class"], json!("ESTIMATED"));
        assert_eq!(spec["bust_parametric"]["cup"]["value"], json!("B"));
        // ESTIMATED evidence does not close the census MEASURED bar.
        let c = census(Some(&spec), None, &s);
        assert!(c["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == json!("canon_cup")));
        remove_fills(&mut spec).unwrap();
        assert_eq!(pyjson::dumps(&spec), pristine);
    }

    #[test]
    fn measurement_evidence_measured_closes_census_gaps() {
        let mut spec = json!({
            "character": "T",
            "palette": {},
            "morphs": [],
            "bust_parametric": {"cup": {"value": null, "class": "NO-EVIDENCE"}},
        });
        fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("MEASURED"),
        )
        .unwrap();
        let s = surface();
        let c = census(Some(&spec), None, &s);
        assert!(!c["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["kind"] == json!("measurement")));
    }

    #[test]
    fn measurement_evidence_refuses_incomplete_or_ungoverned() {
        let base = || {
            json!({
                "character": "T",
                "palette": {},
                "morphs": [],
                "bust_parametric": {"cup": {"value": null, "class": "NO-EVIDENCE"}},
            })
        };
        // Missing source hash.
        let mut ev = evidence("ESTIMATED");
        ev.as_object_mut().unwrap().remove("source_sha256");
        let mut spec = base();
        let err = fill_measurement_evidence(
            &mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, ev,
        )
        .unwrap_err();
        assert!(err.contains("source_sha256"), "{err}");
        // DERIVED is not a measurement class.
        let mut spec = base();
        let err = fill_measurement_evidence(
            &mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, evidence("DERIVED"),
        )
        .unwrap_err();
        assert!(err.contains("not a measurement class"), "{err}");
        // Duplicate measurement fill refused.
        let mut spec = base();
        fill_measurement_evidence(
            &mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, evidence("ESTIMATED"),
        )
        .unwrap();
        let err = fill_measurement_evidence(
            &mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, evidence("ESTIMATED"),
        )
        .unwrap_err();
        assert!(err.contains("already recorded"), "{err}");
    }

    fn measured_evidence_superseding() -> Value {
        // The cure-A shape: a MEASURED evidence record whose
        // supersedes_measurement claim names the ESTIMATED read
        // the evidence() helper lands (grade B, delta 12.3).
        json!({
            "class": "MEASURED",
            "grade": "B",
            "delta_cm": 12.42,
            "residual_cm": 0.03,
            "instrument": "cure A (authored rings 24/18 on an L4 derivation)",
            "station": "ring 24 (apex) / ring 18 (underbust), authored stations",
            "source_artefact": "fill.blend",
            "source_sha256": "b".repeat(64),
            "supersedes_measurement": {
                "grade": "B", "class": "ESTIMATED", "delta_cm": 12.3,
            },
        })
    }

    #[test]
    fn measurement_supersession_lands_annotates_and_remove_restores() {
        let mut spec = minted_spec();
        let pristine = pyjson::dumps(&spec);
        fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("ESTIMATED"),
        )
        .unwrap();
        // Bind consumers at the ESTIMATED read, as the fold-in
        // lane bound the real cast.
        let bindings = json!({
            "format": "torogao-canon-gap-cup-bindings/1",
            "cup_evidence": {"grade": "B", "class": "ESTIMATED", "delta_cm": 12.3},
            "spring_profile": {
                "action": "bind",
                "key": "at_cup_B_softness_0.5_firmness_0.5",
                "profile": spring_profile_obj(),
            },
            "lactation_flow_binding": "bound at her cup (B): drip 0.0057 ml/s",
        });
        fill_cup_bindings(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, bindings).unwrap();
        // Supersede with the MEASURED read.
        let done = fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            measured_evidence_superseding(),
        )
        .unwrap();
        assert_eq!(done, vec!["canon_cup", "bust_delta_measured"]);
        assert_eq!(spec["bust_parametric"]["cup"]["class"], json!("MEASURED"));
        assert_eq!(spec["bust_parametric"]["cup"]["delta_cm"], json!(12.42));
        let fills = spec["canon_gap_fills"]["fills"].as_array().unwrap();
        // The two ESTIMATED entries and the binding entry that
        // consumed them are history now; the two new entries are
        // not, and their prior is the superseded cup verbatim.
        let meas: Vec<&Value> = fills
            .iter()
            .filter(|f| f["kind"] == json!("measurement"))
            .collect();
        assert_eq!(meas.len(), 4);
        assert!(meas[0].get("superseded_by").is_some());
        assert!(meas[1].get("superseded_by").is_some());
        assert!(meas[2].get("superseded_by").is_none());
        assert_eq!(meas[2]["prior_cup"]["class"], json!("ESTIMATED"));
        let bind = fills
            .iter()
            .find(|f| f["kind"] == json!("binding"))
            .unwrap();
        assert!(bind.get("superseded_by").is_some());
        // MEASURED closes the census gaps.
        let s = surface();
        let c = census(Some(&spec), None, &s);
        assert!(
            !c["gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|g| g["kind"] == json!("measurement"))
        );
        // The whole chain unwinds to the pre-fill bytes.
        remove_fills(&mut spec).unwrap();
        assert_eq!(pyjson::dumps(&spec), pristine);
    }

    #[test]
    fn measurement_supersession_refuses_unclaimed_or_misclaimed() {
        let mut spec = minted_spec();
        fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("ESTIMATED"),
        )
        .unwrap();
        // No claim: the standing refusal, verbatim behaviour.
        let err = fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("MEASURED"),
        )
        .unwrap_err();
        assert!(err.contains("already recorded"), "{err}");
        // A claim that misnames the recorded read refuses by name.
        let mut ev = measured_evidence_superseding();
        ev["supersedes_measurement"]["delta_cm"] = json!(99.9);
        let err = fill_measurement_evidence(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, ev)
            .unwrap_err();
        assert!(err.contains("contradicts"), "{err}");
        // Nothing landed from either refusal.
        assert_eq!(spec["bust_parametric"]["cup"]["class"], json!("ESTIMATED"));
    }

    fn minted_spec() -> Value {
        // The minted-spec shape the fold-in verbs consume: a
        // measured cup (filled below), a PENDING spring profile,
        // and an unbound lactation flow text.
        json!({
            "character": "T",
            "palette": {},
            "morphs": [],
            "bust_parametric": {
                "class": "DERIVED header",
                "cup": {"value": null, "class": "NO-EVIDENCE"},
                "pb_bust_size": {
                    "binding": "cup is a named command over pb_bust_size",
                    "at_cup_A": {"slider_s": 0.653, "projection_cm": 1.898},
                },
            },
            "physics": {
                "spring_profile_ref": {
                    "keys": ["cup_table[cup].springs_at_defaults", "region_springs"],
                    "table": "one-import-pipeline-20261201/defaults-table.json",
                    "pending": "no cup is evidenced at this revision",
                },
            },
            "state_axes": {
                "lactation": {
                    "default": "off",
                    "flow_binding": "bind at her cup; no cup is evidenced",
                },
            },
        })
    }

    fn spring_profile_obj() -> Value {
        json!({
            "bake_mass_factor": 0.76,
            "runtime_stiffness_prime": 2.2581,
            "runtime_drag_prime": 0.461,
            "runtime_gravity_prime": 0.41,
            "source": "defaults-table.json cup_table row B (springs_at_defaults)",
        })
    }

    #[test]
    fn cup_bindings_bind_lands_and_remove_restores() {
        let mut spec = minted_spec();
        let pristine = pyjson::dumps(&spec);
        fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("ESTIMATED"),
        )
        .unwrap();
        let bindings = json!({
            "format": "torogao-canon-gap-cup-bindings/1",
            "cup_evidence": {"grade": "B", "class": "ESTIMATED", "delta_cm": 12.3},
            "spring_profile": {
                "action": "bind",
                "key": "at_cup_B_softness_0.5_firmness_0.5",
                "profile": spring_profile_obj(),
            },
            "lactation_flow_binding": "bound at her cup (B): drip 0.0057 ml/s",
        });
        let done = fill_cup_bindings(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            bindings,
        )
        .unwrap();
        assert_eq!(done, vec!["cup_bindings"]);
        let spr = &spec["physics"]["spring_profile_ref"];
        assert!(spr.get("pending").is_none());
        assert_eq!(
            spr["at_cup_B_softness_0.5_firmness_0.5"]["bake_mass_factor"],
            json!(0.76)
        );
        assert_eq!(
            spec["state_axes"]["lactation"]["flow_binding"],
            json!("bound at her cup (B): drip 0.0057 ml/s")
        );
        remove_fills(&mut spec).unwrap();
        assert_eq!(pyjson::dumps(&spec), pristine);
    }

    #[test]
    fn cup_bindings_pend_rereasons_an_ungraded_spec() {
        let mut spec = minted_spec();
        let pristine = pyjson::dumps(&spec);
        let mut ev = evidence("ESTIMATED");
        ev["grade"] = Value::Null;
        fill_measurement_evidence(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, ev)
            .unwrap();
        let bindings = json!({
            "format": "torogao-canon-gap-cup-bindings/1",
            "cup_evidence": {"grade": null, "class": "ESTIMATED", "delta_cm": 12.3},
            "spring_profile": {
                "action": "pend",
                "pending": "sub-AA ESTIMATED read; no grade exists to bind",
            },
            "lactation_flow_binding": "ungraded; no numeric rates bound",
        });
        fill_cup_bindings(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, bindings)
            .unwrap();
        assert_eq!(
            spec["physics"]["spring_profile_ref"]["pending"],
            json!("sub-AA ESTIMATED read; no grade exists to bind")
        );
        remove_fills(&mut spec).unwrap();
        assert_eq!(pyjson::dumps(&spec), pristine);
    }

    #[test]
    fn cup_bindings_refuse_contradiction_and_misuse() {
        // Planted contradiction: the bindings claim grade A, the
        // body carries the measured B.
        let mut spec = minted_spec();
        fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("ESTIMATED"),
        )
        .unwrap();
        let bad = json!({
            "format": "torogao-canon-gap-cup-bindings/1",
            "cup_evidence": {"grade": "A", "class": "ESTIMATED", "delta_cm": 12.3},
            "spring_profile": {
                "action": "bind",
                "key": "at_cup_A_softness_0.5_firmness_0.5",
                "profile": spring_profile_obj(),
            },
        });
        let err = fill_cup_bindings(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, bad)
            .unwrap_err();
        assert!(err.contains("contradicts"), "{err}");
        // Bind key must name the evidenced grade.
        let bad = json!({
            "format": "torogao-canon-gap-cup-bindings/1",
            "cup_evidence": {"grade": "B", "class": "ESTIMATED", "delta_cm": 12.3},
            "spring_profile": {
                "action": "bind",
                "key": "at_cup_A_softness_0.5_firmness_0.5",
                "profile": spring_profile_obj(),
            },
        });
        let err = fill_cup_bindings(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, bad)
            .unwrap_err();
        assert!(err.contains("does not name the evidenced grade"), "{err}");
        // A second bindings fill refuses.
        let good = json!({
            "format": "torogao-canon-gap-cup-bindings/1",
            "cup_evidence": {"grade": "B", "class": "ESTIMATED", "delta_cm": 12.3},
            "spring_profile": {
                "action": "bind",
                "key": "at_cup_B_softness_0.5_firmness_0.5",
                "profile": spring_profile_obj(),
            },
        });
        fill_cup_bindings(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            good.clone(),
        )
        .unwrap();
        let err = fill_cup_bindings(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, good)
            .unwrap_err();
        assert!(err.contains("already recorded"), "{err}");
        // Pend on a bound profile refuses (unbinding is the
        // reconciliation route).
        let mut spec = minted_spec();
        spec["physics"]["spring_profile_ref"] = json!({
            "keys": ["cup_table[cup].springs_at_defaults"],
            "at_cup_B_softness_0.5_firmness_0.5": spring_profile_obj(),
        });
        fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("ESTIMATED"),
        )
        .unwrap();
        let pend = json!({
            "format": "torogao-canon-gap-cup-bindings/1",
            "cup_evidence": {"grade": "B", "class": "ESTIMATED", "delta_cm": 12.3},
            "spring_profile": {"action": "pend", "pending": "x"},
        });
        let err = fill_cup_bindings(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, pend)
            .unwrap_err();
        assert!(err.contains("does not stand PENDING"), "{err}");
    }

    #[test]
    fn reconcile_cup_lands_and_remove_restores() {
        // Prima's shape: the measurement fill lands an ungraded
        // ESTIMATED read while the spec's bindings still consume
        // a struck grade-A read.
        let mut spec = minted_spec();
        // The struck bindings the reconciliation must unbind.
        spec["physics"]["spring_profile_ref"] = json!({
            "keys": ["cup_table[cup].springs_at_defaults", "region_springs"],
            "table": "one-import-pipeline-20261201/defaults-table.json",
            "at_cup_A_softness_0.5_firmness_0.5": {
                "bake_mass_factor": 0.68,
                "source": "defaults-table.json cup_table row A",
            },
        });
        spec["state_axes"]["lactation"]["flow_binding"] =
            json!("bound at her cup (A): drip 0.0055 ml/s");
        let pristine = pyjson::dumps(&spec);
        let mut ev = evidence("ESTIMATED");
        ev["grade"] = Value::Null;
        fill_measurement_evidence(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, ev)
            .unwrap();
        let rec = json!({
            "format": "torogao-canon-gap-cup-reconciliation/1",
            "cup_evidence": {"grade": null, "class": "ESTIMATED", "delta_cm": 12.3},
            "governance": "RECONCILED: portrait governs; no grade of record",
            "reconciliation": {"reads": ["portrait", "derived", "pin"], "outcome": "no grade"},
            "bust_class": "RECONCILED header",
            "pb_bust_size": {"binding": "cup is a named command", "status": "UNBOUND"},
            "spring_pending": "no grade of record; binding resolves when a grade is evidenced",
            "lactation_flow_binding": "no grade of record; no numeric rates bound",
        });
        let done = reconcile_cup(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, rec)
            .unwrap();
        assert_eq!(done, vec!["cup_reconciliation"]);
        let cup = &spec["bust_parametric"]["cup"];
        assert_eq!(
            cup["governance"],
            json!("RECONCILED: portrait governs; no grade of record")
        );
        assert_eq!(cup["reconciliation"]["outcome"], json!("no grade"));
        // The measurement evidence itself is not rewritten.
        assert_eq!(cup["class"], json!("ESTIMATED"));
        assert_eq!(cup["delta_cm"], json!(12.3));
        assert!(spec["bust_parametric"]["pb_bust_size"]
            .get("at_cup_A")
            .is_none());
        let spr = &spec["physics"]["spring_profile_ref"];
        assert!(spr.get("at_cup_A_softness_0.5_firmness_0.5").is_none());
        assert!(spr.get("pending").is_some());
        remove_fills(&mut spec).unwrap();
        assert_eq!(pyjson::dumps(&spec), pristine);
    }

    #[test]
    fn reconcile_cup_refuses_without_measurement_or_with_grade() {
        let rec = json!({
            "format": "torogao-canon-gap-cup-reconciliation/1",
            "cup_evidence": {"grade": null, "class": "ESTIMATED", "delta_cm": 12.3},
            "governance": "g",
            "reconciliation": {"outcome": "no grade"},
            "bust_class": "h",
            "pb_bust_size": {"status": "UNBOUND"},
            "spring_pending": "p",
            "lactation_flow_binding": "f",
        });
        // No measurement fill recorded.
        let mut spec = minted_spec();
        let err = reconcile_cup(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            rec.clone(),
        )
        .unwrap_err();
        assert!(err.contains("no measurement evidence fill"), "{err}");
        // Graded evidence: binds, never reconciles.
        let mut spec = minted_spec();
        fill_measurement_evidence(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            evidence("ESTIMATED"),
        )
        .unwrap();
        let mut graded = rec.clone();
        graded["cup_evidence"] = json!({"grade": "B", "class": "ESTIMATED", "delta_cm": 12.3});
        let err = reconcile_cup(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, graded)
            .unwrap_err();
        assert!(err.contains("ungraded outcome"), "{err}");
    }

    /// Alma's shape: the fleet-fill cup object (method / reads /
    /// stations / value, no class or delta_cm on the block),
    /// with all three bindings standing at the DERIVED grade.
    fn alma_shaped_spec() -> Value {
        json!({
            "character": "AlmaTest",
            "palette": {"Skin": [0.94, 0.83, 0.72, 1]},
            "morphs": [],
            "bust_parametric": {
                "class": "DERIVED (derivation below); cup assignment \
                          PENDING supersede by the cure-A measurement",
                "cup": {
                    "method": "JP delta method on the spec's own \
                               torso section table",
                    "pending": "PENDING supersede: no admitted build \
                                to measure; this value is DERIVED, \
                                not canon, and canon_cup stays \
                                NO-EVIDENCE.",
                    "reads": {"loft_only_delta_cm": 8.79},
                    "stations": {
                        "bust": {"z": 1.235},
                        "underbust": {"z": 1.16},
                    },
                    "value": "A",
                },
                "pb_bust_size": {
                    "binding": "cup is a named command over \
                                pb_bust_size",
                    "conversion_source": "CUP-CONVERSION-MEASURED.md \
                                          sec 2",
                    "caveat": "the conversion is measured on another \
                               base",
                    "at_cup_A": {
                        "key_v": 0.4217,
                        "projection_cm": 1.898,
                        "residual_cm": 0.0,
                        "slider_s": 0.653,
                    },
                },
            },
            "physics": {
                "spring_profile_ref": {
                    "keys": ["cup_table[cup].springs_at_defaults",
                             "region_springs"],
                    "table": "one-import-pipeline-20261201/\
                              defaults-table.json",
                    "at_cup_A_softness_0.5_firmness_0.5": {
                        "bake_mass_factor": 0.68,
                        "source": "defaults-table.json cup_table row A",
                    },
                },
            },
            "state_axes": {
                "lactation": {
                    "flow_binding": "bound at her cup (A): drip \
                                     0.0055 ml/s",
                },
            },
        })
    }

    fn unbind_file() -> Value {
        json!({
            "format": "torogao-canon-gap-cup-unbind/1",
            "cup_evidence": {"grade": null, "class": "NO-EVIDENCE",
                             "delta_cm": null},
            "struck_grade": "A",
            "governance": "UNBOUND: canon_cup stays NO-EVIDENCE; \
                           the DERIVED A is struck",
            "pending": "PENDING: NO-EVIDENCE — nothing measured",
            "unbind": {"date": "2026-12-01", "outcome": "no grade"},
            "bust_class": "UNBOUND header",
            "pb_bust_size": {"binding": "cup is a named command",
                             "status": "UNBOUND"},
            "spring_pending": "no grade of record; resolves when a \
                               grade is evidenced",
            "lactation_flow_binding": "no grade of record; no \
                                       numeric rates bound",
        })
    }

    #[test]
    fn unbind_cup_lands_and_remove_restores() {
        let mut spec = alma_shaped_spec();
        let pristine = pyjson::dumps(&spec);
        let done = unbind_cup(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            unbind_file(),
        )
        .unwrap();
        assert_eq!(done, vec!["cup_unbind"]);
        let cup = &spec["bust_parametric"]["cup"];
        assert_eq!(cup["value"], Value::Null);
        assert_eq!(cup["class"], json!("NO-EVIDENCE"));
        assert_eq!(cup["pending"], json!("PENDING: NO-EVIDENCE — nothing measured"));
        // The struck derivation stands as history in-block,
        // verbatim.
        assert_eq!(cup["unbind"]["prior_cup"]["value"], json!("A"));
        assert_eq!(
            cup["unbind"]["prior_cup"]["reads"]["loft_only_delta_cm"],
            json!(8.79)
        );
        assert_eq!(cup["unbind"]["outcome"], json!("no grade"));
        // Every binding that consumed the grade is unbound.
        let pb = &spec["bust_parametric"]["pb_bust_size"];
        assert!(pb.get("at_cup_A").is_none());
        assert_eq!(pb["status"], json!("UNBOUND"));
        let spr = &spec["physics"]["spring_profile_ref"];
        assert!(spr.get("at_cup_A_softness_0.5_firmness_0.5").is_none());
        assert!(spr.get("pending").is_some());
        assert_eq!(
            spec["state_axes"]["lactation"]["flow_binding"],
            json!("no grade of record; no numeric rates bound")
        );
        assert_eq!(spec["bust_parametric"]["class"], json!("UNBOUND header"));
        remove_fills(&mut spec).unwrap();
        assert_eq!(pyjson::dumps(&spec), pristine);
    }

    #[test]
    fn unbind_cup_refuses_misuse() {
        // A measurement fill routes to reconcile-cup, by name.
        let mut spec = alma_shaped_spec();
        spec["canon_gap_fills"] = json!({
            "format": "torogao-canon-gap-fills/1",
            "fills": [{"kind": "measurement", "name": "cup_measurement",
                       "class": "ESTIMATED"}],
        });
        let err = unbind_cup(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            unbind_file(),
        )
        .unwrap_err();
        assert!(err.contains("reconcile-cup"), "{err}");
        // Graded evidence is not the NO-EVIDENCE outcome.
        let mut spec = alma_shaped_spec();
        let mut bad = unbind_file();
        bad["cup_evidence"] = json!({"grade": null, "class": "ESTIMATED",
                                     "delta_cm": null});
        let err = unbind_cup(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, bad)
            .unwrap_err();
        assert!(err.contains("NO-EVIDENCE"), "{err}");
        // The struck grade must be the body's grade.
        let mut spec = alma_shaped_spec();
        let mut bad = unbind_file();
        bad["struck_grade"] = json!("B");
        let err = unbind_cup(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, bad)
            .unwrap_err();
        assert!(err.contains("does not match"), "{err}");
        // The replacement pb_bust_size binds nothing.
        let mut spec = alma_shaped_spec();
        let mut bad = unbind_file();
        bad["pb_bust_size"] = json!({"at_cup_A": {"slider_s": 0.653}});
        let err = unbind_cup(&mut spec, "00", DEFAULT_LANE, DEFAULT_RECORD, bad)
            .unwrap_err();
        assert!(err.contains("binds nothing"), "{err}");
        // A second unbind refuses.
        let mut spec = alma_shaped_spec();
        unbind_cup(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            unbind_file(),
        )
        .unwrap();
        let err = unbind_cup(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            unbind_file(),
        )
        .unwrap_err();
        assert!(err.contains("already"), "{err}");
        // Nothing bound at the grade: nothing to strike.
        let mut spec = alma_shaped_spec();
        spec["bust_parametric"]["pb_bust_size"] = json!({"status": "UNBOUND"});
        let err = unbind_cup(
            &mut spec,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            unbind_file(),
        )
        .unwrap_err();
        assert!(err.contains("no at_cup_* conversion"), "{err}");
    }

    #[test]
    fn performance_block_fill_is_refused() {
        let s = surface();
        let mut spec = json!({"character": "T", "palette": {}, "morphs": []});
        let err = fill_block(
            &mut spec,
            &s,
            "00",
            DEFAULT_LANE,
            DEFAULT_RECORD,
            "performance",
            json!({"x": 1}),
            "n",
        )
        .unwrap_err();
        assert!(err.contains("AUTHORED_FILL"), "{err}");
    }
}
