//! Torogao's reader and binder for `garment-template/1`,
//! `hair-template/1`, and `body-parameters/1`.
//!
//! The formats are the shared contract (see the programme
//! FORMAT.md): parametric pattern data relative to a body,
//! field-strict documents, a closed body-quantity
//! vocabulary, bounded parameters, and a pure deterministic
//! binding to resolved measurements. This module is
//! torogao's own implementation of that contract — the
//! document is the agreement, and equivalence with the
//! shared-core implementation is proven by
//! cross-implementation checks over the seed catalogue,
//! not by shared code.
//!
//! Refusals are typed with the contract's `GTM-*` codes.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value};

use crate::canonical::{sha256_hex, to_canonical_json};

/// Document size bound shared with the format contract.
pub const MAX_DOC_BYTES: usize = 4 * 1024 * 1024;

const QUANTITIES: &[&str] = &[
    "height",
    "circumference:neck",
    "circumference:bust",
    "circumference:underbust",
    "circumference:waist",
    "circumference:hip",
    "circumference:thigh",
    "circumference:calf",
    "circumference:ankle",
    "circumference:upper_arm",
    "circumference:forearm",
    "circumference:wrist",
    "length:torso",
    "length:leg",
    "length:upper_leg",
    "length:lower_leg",
    "length:arm",
    "length:upper_arm",
    "length:lower_arm",
    "width:shoulder",
    "width:hip",
    "head:circumference",
    "head:height",
];

const STATIONS: &[&str] = &[
    "circumference:neck",
    "circumference:bust",
    "circumference:underbust",
    "circumference:waist",
    "circumference:hip",
    "circumference:thigh",
    "circumference:calf",
    "circumference:ankle",
    "circumference:upper_arm",
    "circumference:forearm",
    "circumference:wrist",
    "head:circumference",
];

/// A typed refusal: stable `GTM-*` code + a message naming
/// the offending field, id, or quantity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GarmentError {
    pub code: &'static str,
    pub message: String,
}

impl GarmentError {
    pub(crate) fn new(code: &'static str, message: String) -> Self {
        GarmentError { code, message }
    }
}

impl fmt::Display for GarmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for GarmentError {}

pub type GarmentResult<T> = Result<T, GarmentError>;

fn refusal(code: &'static str, msg: impl Into<String>) -> GarmentError {
    GarmentError::new(code, msg.into())
}

// --- strict document access ----------------------------------------------

struct Doc<'a> {
    map: &'a Map<String, Value>,
    ctx: String,
}

impl<'a> Doc<'a> {
    fn new(value: &'a Value, ctx: &str, allowed: &[&str]) -> GarmentResult<Doc<'a>> {
        let map = value
            .as_object()
            .ok_or_else(|| refusal("GTM-PARSE", format!("{ctx}: expected an object")))?;
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort();
        for key in keys {
            if !allowed.contains(&key.as_str()) {
                return Err(refusal(
                    "GTM-FIELD",
                    format!("{ctx}: unknown field `{key}`"),
                ));
            }
        }
        Ok(Doc {
            map,
            ctx: ctx.to_string(),
        })
    }

    fn sub(&self, field: &str, allowed: &[&str]) -> GarmentResult<Doc<'a>> {
        let raw = self.need(field)?;
        Doc::new(raw, &format!("{}.{}", self.ctx, field), allowed)
    }

    fn need(&self, field: &str) -> GarmentResult<&'a Value> {
        self.map.get(field).ok_or_else(|| {
            refusal(
                "GTM-PARSE",
                format!("{}: missing required field `{field}`", self.ctx),
            )
        })
    }

    fn get(&self, field: &str) -> Option<&'a Value> {
        self.map.get(field)
    }

    fn string(&self, field: &str) -> GarmentResult<String> {
        self.need(field)?
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| {
                refusal(
                    "GTM-PARSE",
                    format!("{}: field `{field}` must be a string", self.ctx),
                )
            })
    }

    fn string_opt(&self, field: &str) -> GarmentResult<Option<String>> {
        match self.map.get(field) {
            None => Ok(None),
            Some(v) => v.as_str().map(|s| Some(s.to_string())).ok_or_else(|| {
                refusal(
                    "GTM-PARSE",
                    format!("{}: field `{field}` must be a string", self.ctx),
                )
            }),
        }
    }

    fn number(&self, field: &str) -> GarmentResult<f64> {
        let v = self.need(field)?.as_f64().ok_or_else(|| {
            refusal(
                "GTM-PARSE",
                format!("{}: field `{field}` must be a number", self.ctx),
            )
        })?;
        if !v.is_finite() {
            return Err(refusal(
                "GTM-BOUND",
                format!("{}: field `{field}` must be finite", self.ctx),
            ));
        }
        Ok(v)
    }

    fn number_opt(&self, field: &str) -> GarmentResult<Option<f64>> {
        match self.map.get(field) {
            None => Ok(None),
            Some(raw) => {
                let v = raw.as_f64().ok_or_else(|| {
                    refusal(
                        "GTM-PARSE",
                        format!("{}: field `{field}` must be a number", self.ctx),
                    )
                })?;
                if !v.is_finite() {
                    return Err(refusal(
                        "GTM-BOUND",
                        format!("{}: field `{field}` must be finite", self.ctx),
                    ));
                }
                Ok(Some(v))
            }
        }
    }
}

fn valid_id(id: &str, ctx: &str) -> GarmentResult<()> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .next()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false)
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if !ok {
        return Err(refusal(
            "GTM-ID",
            format!("{ctx}: id `{id}` is malformed or over 64 bytes"),
        ));
    }
    Ok(())
}

fn valid_param_name(name: &str, ctx: &str) -> GarmentResult<()> {
    let mut chars = name.chars();
    let ok = matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !ok {
        return Err(refusal(
            "GTM-ID",
            format!("{ctx}: name `{name}` must match [a-z][a-z0-9_]*"),
        ));
    }
    Ok(())
}

fn parse_json(text: &str) -> GarmentResult<Value> {
    if text.len() > MAX_DOC_BYTES {
        return Err(refusal(
            "GTM-PARSE",
            format!("document over the {MAX_DOC_BYTES} byte bound"),
        ));
    }
    serde_json::from_str(text).map_err(|e| refusal("GTM-PARSE", format!("malformed JSON: {e}")))
}

// --- provenance ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Provenance {
    pub class: String,
    pub source: String,
    pub note: Option<String>,
}

fn read_provenance(doc: &Doc<'_>) -> GarmentResult<Provenance> {
    let sub = doc.sub("provenance", &["class", "source", "note"])?;
    let class = sub.string("class")?;
    if class != "authored" && class != "derived-from-canon" {
        return Err(refusal(
            "GTM-BOUND",
            format!("provenance: class `{class}` is not authored | derived-from-canon"),
        ));
    }
    let source = sub.string("source")?;
    if source.is_empty() {
        return Err(refusal(
            "GTM-BOUND",
            "provenance: source must name the drafting basis or canon artefact",
        ));
    }
    Ok(Provenance {
        class,
        source,
        note: sub.string_opt("note")?,
    })
}

// --- parameters --------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub name: String,
    pub default: f64,
    pub min: f64,
    pub max: f64,
}

fn read_parameters(doc: &Doc<'_>) -> GarmentResult<Vec<Parameter>> {
    let raw = doc.need("parameters")?;
    let items = raw
        .as_array()
        .ok_or_else(|| refusal("GTM-PARSE", "parameters: must be an array"))?;
    if items.len() > 64 {
        return Err(refusal(
            "GTM-BOUND",
            format!("parameters: {} over the 64 bound", items.len()),
        ));
    }
    let mut out: Vec<Parameter> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let ictx = format!("parameters[{i}]");
        let d = Doc::new(item, &ictx, &["name", "default", "min", "max"])?;
        let name = d.string("name")?;
        valid_param_name(&name, &ictx)?;
        if out.iter().any(|p: &Parameter| p.name == name) {
            return Err(refusal(
                "GTM-ID",
                format!("{ictx}: duplicate parameter `{name}`"),
            ));
        }
        let (default, min, max) = (d.number("default")?, d.number("min")?, d.number("max")?);
        for (label, v) in [("default", default), ("min", min), ("max", max)] {
            if !(0.0..=1.0).contains(&v) {
                return Err(refusal(
                    "GTM-BOUND",
                    format!("{ictx}: `{name}` {label} {v} outside [0, 1]"),
                ));
            }
        }
        if !(min <= default && default <= max) {
            return Err(refusal(
                "GTM-BOUND",
                format!("{ictx}: `{name}` must satisfy min <= default <= max"),
            ));
        }
        out.push(Parameter {
            name,
            default,
            min,
            max,
        });
    }
    Ok(out)
}

fn effective(
    params: &[Parameter],
    assignment: &Map<String, Value>,
) -> GarmentResult<BTreeMap<String, f64>> {
    let mut values: BTreeMap<String, f64> =
        params.iter().map(|p| (p.name.clone(), p.default)).collect();
    let mut names: Vec<&String> = assignment.keys().collect();
    names.sort();
    for name in names {
        let declared = params.iter().find(|p| &p.name == name).ok_or_else(|| {
            refusal(
                "GTM-PARAM-UNKNOWN",
                format!("assignment names undeclared parameter `{name}`"),
            )
        })?;
        let v = assignment[name]
            .as_f64()
            .ok_or_else(|| refusal("GTM-PARSE", format!("assignment `{name}` must be a number")))?;
        if !v.is_finite() || v < declared.min || v > declared.max {
            return Err(refusal(
                "GTM-PARAM-RANGE",
                format!(
                    "assignment `{name}` = {v} outside [{}, {}]",
                    declared.min, declared.max
                ),
            ));
        }
        values.insert(name.clone(), v);
    }
    Ok(values)
}

// --- measurements ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Measurement {
    Const(f64),
    Body {
        quantity: String,
        scale: Scale,
        offset_m: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Scale {
    Literal(f64),
    Param(String),
}

fn read_measurement(raw: &Value, params: &[Parameter], ctx: &str) -> GarmentResult<Measurement> {
    let d = Doc::new(
        raw,
        ctx,
        &["body", "const_m", "scale", "scale_param", "offset_m"],
    )?;
    match (d.get("body"), d.get("const_m")) {
        (Some(_), None) => {
            let quantity = d.string("body")?;
            if !QUANTITIES.contains(&quantity.as_str()) {
                return Err(refusal(
                    "GTM-BODY-UNKNOWN",
                    format!("{ctx}: body quantity `{quantity}` is outside the vocabulary"),
                ));
            }
            let scale = match (d.get("scale"), d.get("scale_param")) {
                (Some(_), None) => {
                    let v = d.number("scale")?;
                    if !(0.0..=4.0).contains(&v) {
                        return Err(refusal(
                            "GTM-BOUND",
                            format!("{ctx}: scale {v} outside [0, 4]"),
                        ));
                    }
                    Scale::Literal(v)
                }
                (None, Some(_)) => {
                    let name = d.string("scale_param")?;
                    if !params.iter().any(|p| p.name == name) {
                        return Err(refusal(
                            "GTM-PARAM-UNKNOWN",
                            format!("{ctx}: scale_param names undeclared parameter `{name}`"),
                        ));
                    }
                    Scale::Param(name)
                }
                _ => {
                    return Err(refusal(
                        "GTM-PARSE",
                        format!("{ctx}: exactly one of `scale` / `scale_param`"),
                    ));
                }
            };
            let offset_m = d.number_opt("offset_m")?.unwrap_or(0.0);
            if !(-1.0..=1.0).contains(&offset_m) {
                return Err(refusal(
                    "GTM-BOUND",
                    format!("{ctx}: offset_m {offset_m} outside [-1, 1]"),
                ));
            }
            Ok(Measurement::Body {
                quantity,
                scale,
                offset_m,
            })
        }
        (None, Some(_)) => {
            if d.get("scale").is_some()
                || d.get("scale_param").is_some()
                || d.get("offset_m").is_some()
            {
                return Err(refusal(
                    "GTM-FIELD",
                    format!("{ctx}: a const measurement carries no scale/offset fields"),
                ));
            }
            let v = d.number("const_m")?;
            if !(0.0 < v && v <= 4.0) {
                return Err(refusal(
                    "GTM-BOUND",
                    format!("{ctx}: const_m {v} outside (0, 4]"),
                ));
            }
            Ok(Measurement::Const(v))
        }
        _ => Err(refusal(
            "GTM-PARSE",
            format!("{ctx}: exactly one of `body` / `const_m`"),
        )),
    }
}

fn measure(
    m: &Measurement,
    body: &Body,
    values: &BTreeMap<String, f64>,
    ctx: &str,
) -> GarmentResult<f64> {
    let v = match m {
        Measurement::Const(c) => *c,
        Measurement::Body {
            quantity,
            scale,
            offset_m,
        } => {
            let base = body.quantities.get(quantity).ok_or_else(|| {
                refusal(
                    "GTM-BODY-MISSING",
                    format!(
                        "{ctx}: body `{}` does not carry quantity `{quantity}`",
                        body.id
                    ),
                )
            })?;
            let s = match scale {
                Scale::Literal(v) => *v,
                Scale::Param(name) => values[name],
            };
            base * s + offset_m
        }
    };
    if v <= 0.0 || !v.is_finite() {
        return Err(refusal(
            "GTM-RESOLVE-NONPOS",
            format!("{ctx}: measurement resolves to {v} m, not a positive length"),
        ));
    }
    Ok(v)
}

// --- body --------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub id: String,
    pub quantities: BTreeMap<String, f64>,
    pub station_z: BTreeMap<String, f64>,
    pub provenance: Option<Provenance>,
    document: Value,
}

impl Body {
    pub fn parse(text: &str) -> GarmentResult<Body> {
        let value = parse_json(text)?;
        Body::from_value(&value)
    }

    pub fn from_value(value: &Value) -> GarmentResult<Body> {
        let d = Doc::new(
            value,
            "body-parameters",
            &["format", "id", "quantities", "station_z", "provenance"],
        )?;
        if d.string("format")? != "body-parameters/1" {
            return Err(refusal(
                "GTM-FORMAT",
                "body: format is not body-parameters/1",
            ));
        }
        let id = d.string("id")?;
        valid_id(&id, "body")?;
        let qraw = d.need("quantities")?;
        let qmap = qraw
            .as_object()
            .ok_or_else(|| refusal("GTM-PARSE", "body.quantities: expected an object"))?;
        if qmap.is_empty() {
            return Err(refusal(
                "GTM-BOUND",
                "body.quantities: a body carries at least one quantity",
            ));
        }
        let mut quantities = BTreeMap::new();
        for (name, raw) in qmap.iter() {
            if !QUANTITIES.contains(&name.as_str()) {
                return Err(refusal(
                    "GTM-BODY-UNKNOWN",
                    format!("body.quantities: quantity `{name}` is outside the vocabulary"),
                ));
            }
            let v = raw.as_f64().ok_or_else(|| {
                refusal(
                    "GTM-PARSE",
                    format!("body.quantities.{name}: must be a number"),
                )
            })?;
            if !v.is_finite() || !(0.0 < v && v <= 4.0) {
                return Err(refusal(
                    "GTM-BOUND",
                    format!("body.quantities.{name}: {v} outside (0, 4] metres"),
                ));
            }
            quantities.insert(name.clone(), v);
        }
        let mut station_z = BTreeMap::new();
        if let Some(zraw) = d.get("station_z") {
            let zmap = zraw
                .as_object()
                .ok_or_else(|| refusal("GTM-PARSE", "body.station_z: expected an object"))?;
            for (name, raw) in zmap.iter() {
                if !STATIONS.contains(&name.as_str()) {
                    return Err(refusal(
                        "GTM-BODY-UNKNOWN",
                        format!("body.station_z: `{name}` is not a circumference station"),
                    ));
                }
                let v = raw.as_f64().ok_or_else(|| {
                    refusal(
                        "GTM-PARSE",
                        format!("body.station_z.{name}: must be a number"),
                    )
                })?;
                if !v.is_finite() || !(0.0..=4.0).contains(&v) {
                    return Err(refusal(
                        "GTM-BOUND",
                        format!("body.station_z.{name}: {v} outside [0, 4] metres"),
                    ));
                }
                station_z.insert(name.clone(), v);
            }
        }
        let provenance = if d.get("provenance").is_some() {
            Some(read_provenance(&d)?)
        } else {
            None
        };
        Ok(Body {
            id,
            quantities,
            station_z,
            provenance,
            document: value.clone(),
        })
    }

    pub fn freeze_sha256(&self) -> String {
        sha256_hex(to_canonical_json(&self.document).as_bytes())
    }
}

// --- templates -----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub name: String,
    pub anchor_station: String,
    pub anchor_offset_m: f64,
    pub width: Option<Measurement>,
    pub circumference: Option<Measurement>,
    pub height: Measurement,
    pub material: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GarmentTemplate {
    pub id: String,
    pub version: u64,
    pub kind: String,
    pub provenance: Provenance,
    pub parameters: Vec<Parameter>,
    pub panels: Vec<Panel>,
    pub materials: Vec<(String, String)>,
    pub coverage: BTreeMap<String, f64>,
    document: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PullResponse {
    pub displacement: Option<Measurement>,
    pub settle_s: Option<f64>,
    pub overshoot: Option<bool>,
    pub residual_disorder: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HairTemplate {
    pub id: String,
    pub version: u64,
    pub provenance: Provenance,
    pub parameters: Vec<Parameter>,
    pub hem: Measurement,
    pub volume_scale: f64,
    pub parting: String,
    pub colour_main: String,
    pub colour_accent: Option<String>,
    pub pull: Option<PullResponse>,
    document: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Template {
    Garment(GarmentTemplate),
    Hair(HairTemplate),
}

fn read_header(d: &Doc<'_>) -> GarmentResult<(String, u64)> {
    let id = d.string("id")?;
    valid_id(&id, "template")?;
    let version = d
        .need("version")?
        .as_u64()
        .ok_or_else(|| refusal("GTM-PARSE", "template: version must be an unsigned integer"))?;
    if version < 1 {
        return Err(refusal("GTM-BOUND", "template: version must be >= 1"));
    }
    Ok((id, version))
}

fn read_garment(value: &Value) -> GarmentResult<GarmentTemplate> {
    let ctx = "garment-template";
    let d = Doc::new(
        value,
        ctx,
        &[
            "format",
            "id",
            "version",
            "kind",
            "provenance",
            "parameters",
            "panels",
            "materials",
            "coverage",
        ],
    )?;
    let (id, version) = read_header(&d)?;
    let kind = d.string("kind")?;
    if !["garment", "undergarment", "outfit"].contains(&kind.as_str()) {
        return Err(refusal(
            "GTM-BOUND",
            format!("{ctx}: kind `{kind}` is not garment | undergarment | outfit"),
        ));
    }
    let provenance = read_provenance(&d)?;
    let parameters = read_parameters(&d)?;

    let materials_raw = d.need("materials")?;
    let materials_items = materials_raw
        .as_array()
        .ok_or_else(|| refusal("GTM-PARSE", "materials: must be an array"))?;
    if materials_items.is_empty() || materials_items.len() > 64 {
        return Err(refusal(
            "GTM-BOUND",
            format!("materials: count {} outside [1, 64]", materials_items.len()),
        ));
    }
    let mut materials: Vec<(String, String)> = Vec::new();
    for (i, item) in materials_items.iter().enumerate() {
        let md = Doc::new(item, &format!("materials[{i}]"), &["slot", "style"])?;
        let slot = md.string("slot")?;
        valid_param_name(&slot, "materials")?;
        if materials.iter().any(|(s, _)| *s == slot) {
            return Err(refusal(
                "GTM-ID",
                format!("materials: duplicate slot `{slot}`"),
            ));
        }
        let style = md.string("style")?;
        valid_id(&style, "materials")?;
        materials.push((slot, style));
    }

    let panels_raw = d.need("panels")?;
    let panel_items = panels_raw
        .as_array()
        .ok_or_else(|| refusal("GTM-PARSE", "panels: must be an array"))?;
    if panel_items.is_empty() || panel_items.len() > 256 {
        return Err(refusal(
            "GTM-BOUND",
            format!("panels: count {} outside [1, 256]", panel_items.len()),
        ));
    }
    let mut panels = Vec::new();
    for (i, item) in panel_items.iter().enumerate() {
        let pctx = format!("panels[{i}]");
        let pd = Doc::new(
            item,
            &pctx,
            &[
                "name",
                "anchor_station",
                "anchor_offset_m",
                "width",
                "circumference",
                "height",
                "material",
            ],
        )?;
        let name = pd.string("name")?;
        valid_param_name(&name, &pctx)?;
        if panels.iter().any(|p: &Panel| p.name == name) {
            return Err(refusal(
                "GTM-ID",
                format!("{pctx}: duplicate panel `{name}`"),
            ));
        }
        let anchor_station = pd.string("anchor_station")?;
        if !STATIONS.contains(&anchor_station.as_str()) {
            return Err(refusal(
                "GTM-BODY-UNKNOWN",
                format!("{pctx}: anchor_station `{anchor_station}` is not a circumference station"),
            ));
        }
        let anchor_offset_m = pd.number_opt("anchor_offset_m")?.unwrap_or(0.0);
        if !(-0.5..=0.5).contains(&anchor_offset_m) {
            return Err(refusal(
                "GTM-BOUND",
                format!("{pctx}: anchor_offset_m {anchor_offset_m} outside [-0.5, 0.5]"),
            ));
        }
        let (width, circumference) = match (pd.get("width"), pd.get("circumference")) {
            (Some(raw), None) => (
                Some(read_measurement(
                    raw,
                    &parameters,
                    &format!("{pctx}.width"),
                )?),
                None,
            ),
            (None, Some(raw)) => (
                None,
                Some(read_measurement(
                    raw,
                    &parameters,
                    &format!("{pctx}.circumference"),
                )?),
            ),
            _ => {
                return Err(refusal(
                    "GTM-PARSE",
                    format!("{pctx}: exactly one of `width` / `circumference`"),
                ));
            }
        };
        // Station-binding law for skirt panels (E2E-4 cure,
        // 2026-12-01): a skirt is anchored at its top station
        // and the builder's anchor-ring law drafts the anchor
        // ring to the panel's circumference, so a skirt
        // circumference bound to a different station's
        // quantity is drafted at that quantity's ratio
        // against the anchor loop. Prima's F3 skirt bound
        // hip x1.02 at the waist anchor and was refused
        // GWB-FIT (clearance min 0.0544 m at ease 1.758;
        // GARMENTS-RECORD §5). A skirt's circumference must
        // derive from the quantity at its anchor station;
        // the flare to the hip is the loft's, as the loft
        // follows the body rings. Other panel kinds keep the
        // general binding: waistbands, fractional front/back
        // panels, trousers and arm-sized sleeves legitimately
        // size from another station (corpus census, E2E-4).
        if name.to_lowercase().contains("skirt") {
            if let Some(Measurement::Body { quantity, .. }) = &circumference {
                if quantity != &anchor_station {
                    return Err(refusal(
                        "GTM-STATION-BIND",
                        format!(
                            "{pctx}: skirt panel `{name}` binds its circumference to \
                             `{quantity}` but is anchored at `{anchor_station}`; a \
                             skirt's circumference must derive from its anchor \
                             station's quantity (the loft supplies the flare)"
                        ),
                    ));
                }
            }
        }
        let height = read_measurement(pd.need("height")?, &parameters, &format!("{pctx}.height"))?;
        let material = pd.string("material")?;
        if !materials.iter().any(|(s, _)| *s == material) {
            return Err(refusal(
                "GTM-MATERIAL-UNKNOWN",
                format!("{pctx}: material slot `{material}` is not declared"),
            ));
        }
        panels.push(Panel {
            name,
            anchor_station,
            anchor_offset_m,
            width,
            circumference,
            height,
            material,
        });
    }

    let cdoc = d.sub("coverage", &["torso", "hip", "upper_leg", "leg", "arm"])?;
    let mut coverage = BTreeMap::new();
    for (region, raw) in cdoc.map.iter() {
        let v = raw
            .as_f64()
            .ok_or_else(|| refusal("GTM-PARSE", format!("coverage.{region}: must be a number")))?;
        if !v.is_finite() || !(0.0..=1.0).contains(&v) {
            return Err(refusal(
                "GTM-BOUND",
                format!("coverage.{region}: {v} outside [0, 1]"),
            ));
        }
        coverage.insert(region.clone(), v);
    }

    Ok(GarmentTemplate {
        id,
        version,
        kind,
        provenance,
        parameters,
        panels,
        materials,
        coverage,
        document: value.clone(),
    })
}

fn read_hair(value: &Value) -> GarmentResult<HairTemplate> {
    let ctx = "hair-template";
    let d = Doc::new(
        value,
        ctx,
        &[
            "format",
            "id",
            "version",
            "provenance",
            "parameters",
            "hem",
            "volume_scale",
            "parting",
            "colour",
            "physics",
        ],
    )?;
    let (id, version) = read_header(&d)?;
    let provenance = read_provenance(&d)?;
    let parameters = read_parameters(&d)?;
    let hem = read_measurement(d.need("hem")?, &parameters, "hair.hem")?;
    let volume_scale = d.number("volume_scale")?;
    if !(0.25..=3.0).contains(&volume_scale) {
        return Err(refusal(
            "GTM-BOUND",
            format!("{ctx}: volume_scale {volume_scale} outside [0.25, 3]"),
        ));
    }
    let parting = d.string("parting")?;
    if !["left", "right", "centre", "none"].contains(&parting.as_str()) {
        return Err(refusal(
            "GTM-BOUND",
            format!("{ctx}: parting `{parting}` is not left | right | centre | none"),
        ));
    }
    let colour = d.sub("colour", &["main", "accent"])?;
    let colour_main = colour.string("main")?;
    valid_id(&colour_main, "hair.colour")?;
    let colour_accent = colour.string_opt("accent")?;
    if let Some(accent) = &colour_accent {
        valid_id(accent, "hair.colour")?;
    }
    let mut pull = None;
    if d.get("physics").is_some() {
        let physics = d.sub("physics", &["pull"])?;
        if physics.get("pull").is_some() {
            let p = physics.sub(
                "pull",
                &["displacement", "settle_s", "overshoot", "residual_disorder"],
            )?;
            let displacement = match p.get("displacement") {
                None => None,
                Some(raw) => Some(read_measurement(
                    raw,
                    &parameters,
                    "hair.physics.pull.displacement",
                )?),
            };
            let settle_s = p.number_opt("settle_s")?;
            if let Some(s) = settle_s
                && !(0.0..=10.0).contains(&s)
            {
                return Err(refusal(
                    "GTM-BOUND",
                    format!("hair.physics.pull: settle_s {s} outside [0, 10]"),
                ));
            }
            let overshoot = match p.get("overshoot") {
                None => None,
                Some(v) => Some(v.as_bool().ok_or_else(|| {
                    refusal(
                        "GTM-PARSE",
                        "hair.physics.pull: overshoot must be a boolean",
                    )
                })?),
            };
            let residual_disorder = p.number_opt("residual_disorder")?;
            if let Some(r) = residual_disorder
                && !(0.0..=1.0).contains(&r)
            {
                return Err(refusal(
                    "GTM-BOUND",
                    format!("hair.physics.pull: residual_disorder {r} outside [0, 1]"),
                ));
            }
            pull = Some(PullResponse {
                displacement,
                settle_s,
                overshoot,
                residual_disorder,
            });
        }
    }
    Ok(HairTemplate {
        id,
        version,
        provenance,
        parameters,
        hem,
        volume_scale,
        parting,
        colour_main,
        colour_accent,
        pull,
        document: value.clone(),
    })
}

impl Template {
    pub fn parse(text: &str) -> GarmentResult<Template> {
        let value = parse_json(text)?;
        Template::from_value(&value)
    }

    pub fn from_value(value: &Value) -> GarmentResult<Template> {
        // Probe only the format field here; the per-kind
        // readers then check the full field set strictly.
        let obj = value
            .as_object()
            .ok_or_else(|| refusal("GTM-PARSE", "template: expected an object"))?;
        let format = obj
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| refusal("GTM-PARSE", "template: missing string field `format`"))?;
        match format {
            "garment-template/1" => Ok(Template::Garment(read_garment(value)?)),
            "hair-template/1" => Ok(Template::Hair(read_hair(value)?)),
            other => Err(refusal(
                "GTM-FORMAT",
                format!("format `{other}` is not garment-template/1 | hair-template/1"),
            )),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Template::Garment(g) => &g.id,
            Template::Hair(h) => &h.id,
        }
    }

    pub fn version(&self) -> u64 {
        match self {
            Template::Garment(g) => g.version,
            Template::Hair(h) => h.version,
        }
    }

    pub fn format(&self) -> &'static str {
        match self {
            Template::Garment(_) => "garment-template/1",
            Template::Hair(_) => "hair-template/1",
        }
    }

    pub fn parameters(&self) -> &[Parameter] {
        match self {
            Template::Garment(g) => &g.parameters,
            Template::Hair(h) => &h.parameters,
        }
    }

    pub fn style_ids(&self) -> Vec<String> {
        match self {
            Template::Garment(g) => g.materials.iter().map(|(_, s)| s.clone()).collect(),
            Template::Hair(h) => {
                let mut ids = vec![h.colour_main.clone()];
                if let Some(accent) = &h.colour_accent {
                    ids.push(accent.clone());
                }
                ids
            }
        }
    }

    pub fn freeze_sha256(&self) -> String {
        let document = match self {
            Template::Garment(g) => &g.document,
            Template::Hair(h) => &h.document,
        };
        sha256_hex(to_canonical_json(document).as_bytes())
    }

    pub fn to_value(&self) -> Value {
        match self {
            Template::Garment(g) => g.document.clone(),
            Template::Hair(h) => h.document.clone(),
        }
    }
}

// --- binding -------------------------------------------------------------------

/// Binds a template to a body under an optional parameter
/// assignment. Pure: same inputs give byte-identical
/// canonical output.
pub fn resolve(
    template: &Template,
    body: &Body,
    assignment: &Map<String, Value>,
) -> GarmentResult<Value> {
    let values = effective(template.parameters(), assignment)?;
    let params_value = Value::Object(
        values
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::json!(v)))
            .collect(),
    );
    let template_ref = serde_json::json!({
        "format": template.format(),
        "id": template.id(),
        "version": template.version(),
        "sha256": template.freeze_sha256(),
    });
    let body_ref = serde_json::json!({
        "id": body.id,
        "sha256": body.freeze_sha256(),
    });
    match template {
        Template::Garment(g) => {
            let mut panels = Vec::new();
            for panel in &g.panels {
                let pctx = format!("resolve.panel `{}`", panel.name);
                let mut po = Map::new();
                po.insert("name".into(), Value::String(panel.name.clone()));
                po.insert(
                    "anchor_station".into(),
                    Value::String(panel.anchor_station.clone()),
                );
                po.insert(
                    "anchor_offset_m".into(),
                    serde_json::json!(panel.anchor_offset_m),
                );
                if let Some(z) = body.station_z.get(&panel.anchor_station) {
                    po.insert(
                        "anchor_z_m".into(),
                        serde_json::json!(z + panel.anchor_offset_m),
                    );
                }
                if let Some(m) = &panel.width {
                    po.insert(
                        "width_m".into(),
                        serde_json::json!(measure(m, body, &values, &format!("{pctx}.width"))?),
                    );
                }
                if let Some(m) = &panel.circumference {
                    po.insert(
                        "circumference_m".into(),
                        serde_json::json!(measure(
                            m,
                            body,
                            &values,
                            &format!("{pctx}.circumference")
                        )?),
                    );
                }
                po.insert(
                    "height_m".into(),
                    serde_json::json!(measure(
                        &panel.height,
                        body,
                        &values,
                        &format!("{pctx}.height")
                    )?),
                );
                po.insert("material".into(), Value::String(panel.material.clone()));
                panels.push(Value::Object(po));
            }
            Ok(serde_json::json!({
                "format": "resolved-garment/1",
                "template": template_ref,
                "body": body_ref,
                "kind": g.kind,
                "parameters": params_value,
                "panels": panels,
                "materials": g.materials.iter()
                    .map(|(slot, style)| serde_json::json!({ "slot": slot, "style": style }))
                    .collect::<Vec<_>>(),
                "coverage": Value::Object(
                    g.coverage
                        .iter()
                        .map(|(k, v)| (k.clone(), serde_json::json!(v)))
                        .collect(),
                ),
            }))
        }
        Template::Hair(h) => {
            let mut out = serde_json::json!({
                "format": "resolved-hair/1",
                "template": template_ref,
                "body": body_ref,
                "parameters": params_value,
                "hem_m": measure(&h.hem, body, &values, "resolve.hem")?,
                "volume_scale": h.volume_scale,
                "parting": h.parting,
            });
            let out_obj = out.as_object_mut().expect("object just built");
            let mut colour = Map::new();
            colour.insert("main".into(), Value::String(h.colour_main.clone()));
            if let Some(accent) = &h.colour_accent {
                colour.insert("accent".into(), Value::String(accent.clone()));
            }
            out_obj.insert("colour".into(), Value::Object(colour));
            if let Some(pull) = &h.pull {
                let mut po = Map::new();
                if let Some(d) = &pull.displacement {
                    po.insert(
                        "displacement_m".into(),
                        serde_json::json!(measure(
                            d,
                            body,
                            &values,
                            "resolve.physics.pull.displacement"
                        )?),
                    );
                }
                if let Some(s) = pull.settle_s {
                    po.insert("settle_s".into(), serde_json::json!(s));
                }
                if let Some(o) = pull.overshoot {
                    po.insert("overshoot".into(), Value::Bool(o));
                }
                if let Some(r) = pull.residual_disorder {
                    po.insert("residual_disorder".into(), serde_json::json!(r));
                }
                let mut physics = Map::new();
                physics.insert("pull".into(), Value::Object(po));
                out_obj.insert("physics".into(), Value::Object(physics));
            }
            Ok(out)
        }
    }
}
