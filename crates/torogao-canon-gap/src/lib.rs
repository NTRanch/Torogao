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
//! - measurements: fills are REFUSED by name, always.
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
