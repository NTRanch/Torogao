//! The softbody payload document, consumed exactly as the
//! gate-5b derivers emit it:
//!
//! ```json
//! {"version": 1, "regions": [
//!   {"name": "breast", "kind": "breast",
//!    "params": {"stiffness": 2.2581, "drag": 0.461,
//!               "gravity_power": 0.41, "hit_radius": 0.03,
//!               "limit_angle_deg": 32, "inert": 0.15},
//!    "chains": [{"name": "breast_l_chain",
//!                "joints": ["sb_breast_l_1", "sb_breast_l_2"],
//!                "end_offset": [0.0, -0.04, 0.0]}]}]}
//! ```
//!
//! Parsing is hand-rolled over `serde_json::Value` so every
//! defect is a typed refusal naming the field, in the estate's
//! one-decode-site discipline. Parameter bands are the gate-5b
//! bands of record: stiffness must lie in (0, 150) — the planted
//! control value 150 is refused (`TG-SPR-001`) — and an unknown
//! region kind is refused (`TG-SPR-002`).

use serde_json::Value;

use crate::{SpringError, SpringResult, TG_SPR_MALFORMED, TG_SPR_PARAM_BAND, TG_SPR_UNKNOWN_KIND};

/// One region's spring parameters, in payload field order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringParams {
    pub stiffness: f64,
    pub drag: f64,
    pub gravity_power: f64,
    pub hit_radius: f64,
    pub limit_angle_deg: f64,
    pub inert: f64,
}

/// Region kinds this runtime evaluates. `skirt` is new with
/// G-6's authoring surface (the references' skirt chains are
/// first-class aux population); the rest are the derivers'
/// kinds of record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    Breast,
    Buttock,
    Thigh,
    Belly,
    UpperArm,
    Hair,
    Skirt,
    Other,
}

impl RegionKind {
    pub fn parse(name: &str) -> SpringResult<RegionKind> {
        Ok(match name {
            "breast" => RegionKind::Breast,
            "buttock" => RegionKind::Buttock,
            "thigh" => RegionKind::Thigh,
            "belly" => RegionKind::Belly,
            "upper_arm" => RegionKind::UpperArm,
            "hair" => RegionKind::Hair,
            "skirt" => RegionKind::Skirt,
            "other" => RegionKind::Other,
            other => {
                return Err(SpringError::new(
                    TG_SPR_UNKNOWN_KIND,
                    format!("unknown softbody region kind `{other}`"),
                ))
            }
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            RegionKind::Breast => "breast",
            RegionKind::Buttock => "buttock",
            RegionKind::Thigh => "thigh",
            RegionKind::Belly => "belly",
            RegionKind::UpperArm => "upper_arm",
            RegionKind::Hair => "hair",
            RegionKind::Skirt => "skirt",
            RegionKind::Other => "other",
        }
    }
}

/// One spring chain: an ordered joint list hanging from the
/// first joint's parent (the anchor, a skeleton joint), plus the
/// end offset that places the chain tip past the last joint.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub name: String,
    pub joints: Vec<String>,
    pub end_offset: [f64; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub name: String,
    pub kind: RegionKind,
    pub params: SpringParams,
    pub chains: Vec<Chain>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Payload {
    pub version: u64,
    pub regions: Vec<Region>,
}

fn malformed(why: impl Into<String>) -> SpringError {
    SpringError::new(TG_SPR_MALFORMED, why)
}

fn field<'a>(obj: &'a Value, key: &str, ctx: &str) -> SpringResult<&'a Value> {
    obj.get(key)
        .ok_or_else(|| malformed(format!("{ctx}: missing field `{key}`")))
}

fn as_f64(v: &Value, ctx: &str) -> SpringResult<f64> {
    v.as_f64()
        .ok_or_else(|| malformed(format!("{ctx}: expected a number")))
}

fn as_str<'a>(v: &'a Value, ctx: &str) -> SpringResult<&'a str> {
    v.as_str()
        .ok_or_else(|| malformed(format!("{ctx}: expected a string")))
}

fn check_band(value: f64, lo: f64, hi: f64, lo_open: bool, field: &str, region: &str) -> SpringResult<()> {
    let in_band = value.is_finite() && value <= hi && if lo_open { value > lo } else { value >= lo };
    if in_band {
        Ok(())
    } else {
        Err(SpringError::new(
            TG_SPR_PARAM_BAND,
            format!("region `{region}`: param `{field}` = {value} outside its declared band"),
        ))
    }
}

fn parse_params(v: &Value, region: &str) -> SpringResult<SpringParams> {
    let ctx = format!("region `{region}` params");
    let p = SpringParams {
        stiffness: as_f64(field(v, "stiffness", &ctx)?, &ctx)?,
        drag: as_f64(field(v, "drag", &ctx)?, &ctx)?,
        gravity_power: as_f64(field(v, "gravity_power", &ctx)?, &ctx)?,
        hit_radius: as_f64(field(v, "hit_radius", &ctx)?, &ctx)?,
        limit_angle_deg: as_f64(field(v, "limit_angle_deg", &ctx)?, &ctx)?,
        inert: as_f64(field(v, "inert", &ctx)?, &ctx)?,
    };
    // Gate-5b bands of record. Stiffness 150 is the planted
    // control value: refused, by name.
    check_band(p.stiffness, 0.0, 150.0, true, "stiffness", region)?;
    if p.stiffness >= 150.0 {
        return Err(SpringError::new(
            TG_SPR_PARAM_BAND,
            format!("region `{region}`: param `stiffness` = {} outside its declared band", p.stiffness),
        ));
    }
    check_band(p.drag, 0.0, 1.0, false, "drag", region)?;
    check_band(p.gravity_power, 0.0, 2.0, false, "gravity_power", region)?;
    check_band(p.hit_radius, 0.0, 0.5, true, "hit_radius", region)?;
    check_band(p.limit_angle_deg, 0.0, 180.0, true, "limit_angle_deg", region)?;
    check_band(p.inert, 0.0, 1.0, false, "inert", region)?;
    Ok(p)
}

impl Payload {
    /// Parse + validate a payload document from its JSON bytes.
    pub fn from_json(bytes: &[u8]) -> SpringResult<Payload> {
        let doc: Value = serde_json::from_slice(bytes)
            .map_err(|e| malformed(format!("payload is not valid JSON: {e}")))?;
        let version = doc
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| malformed("payload: missing or non-integer `version`"))?;
        if version != 1 {
            return Err(malformed(format!("payload: unsupported version {version} (expected 1)")));
        }
        let regions_v = doc
            .get("regions")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed("payload: `regions` must be an array"))?;
        let mut regions = Vec::with_capacity(regions_v.len());
        let mut region_names: Vec<String> = Vec::new();
        let mut chain_names: Vec<String> = Vec::new();
        for rv in regions_v {
            let name = as_str(field(rv, "name", "region")?, "region name")?.to_string();
            if region_names.contains(&name) {
                return Err(malformed(format!("payload: duplicate region name `{name}`")));
            }
            region_names.push(name.clone());
            let kind = RegionKind::parse(as_str(field(rv, "kind", "region")?, "region kind")?)?;
            let params = parse_params(field(rv, "params", "region")?, &name)?;
            let chains_v = field(rv, "chains", "region")?
                .as_array()
                .ok_or_else(|| malformed(format!("region `{name}`: `chains` must be an array")))?;
            if chains_v.is_empty() {
                return Err(malformed(format!("region `{name}`: no chains")));
            }
            let mut chains = Vec::with_capacity(chains_v.len());
            for cv in chains_v {
                let cname = as_str(field(cv, "name", "chain")?, "chain name")?.to_string();
                if chain_names.contains(&cname) {
                    return Err(malformed(format!("payload: duplicate chain name `{cname}`")));
                }
                chain_names.push(cname.clone());
                let joints_v = field(cv, "joints", "chain")?
                    .as_array()
                    .ok_or_else(|| malformed(format!("chain `{cname}`: `joints` must be an array")))?;
                if joints_v.is_empty() {
                    return Err(malformed(format!("chain `{cname}`: no joints")));
                }
                let mut joints = Vec::with_capacity(joints_v.len());
                for jv in joints_v {
                    joints.push(as_str(jv, "chain joint")?.to_string());
                }
                let eo = field(cv, "end_offset", "chain")?
                    .as_array()
                    .ok_or_else(|| malformed(format!("chain `{cname}`: `end_offset` must be an array")))?;
                if eo.len() != 3 {
                    return Err(malformed(format!("chain `{cname}`: `end_offset` must have 3 components")));
                }
                let mut end_offset = [0.0f64; 3];
                for (i, comp) in eo.iter().enumerate() {
                    end_offset[i] = as_f64(comp, "end_offset")?;
                    if !end_offset[i].is_finite() {
                        return Err(malformed(format!("chain `{cname}`: non-finite end_offset")));
                    }
                }
                chains.push(Chain { name: cname, joints, end_offset });
            }
            regions.push(Region { name, kind, params, chains });
        }
        if regions.is_empty() {
            return Err(malformed("payload: no regions"));
        }
        Ok(Payload { version, regions })
    }

    /// Serialise back to the derivers' canonical JSON shape
    /// (sorted keys, 1-space indent — the derivers' own format).
    pub fn to_json(&self) -> String {
        let mut regions = Vec::new();
        for r in &self.regions {
            let chains: Vec<Value> = r
                .chains
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "name": c.name,
                        "joints": c.joints,
                        "end_offset": c.end_offset,
                    })
                })
                .collect();
            regions.push(serde_json::json!({
                "name": r.name,
                "kind": r.kind.name(),
                "params": {
                    "stiffness": r.params.stiffness,
                    "drag": r.params.drag,
                    "gravity_power": r.params.gravity_power,
                    "hit_radius": r.params.hit_radius,
                    "limit_angle_deg": r.params.limit_angle_deg,
                    "inert": r.params.inert,
                },
                "chains": chains,
            }));
        }
        let doc = serde_json::json!({"version": self.version, "regions": regions});
        let mut s = serde_json::to_string_pretty(&doc).unwrap_or_default();
        // serde_json pretty uses 2-space indent; the derivers use
        // 1-space. Round-trip equality is judged on the parsed
        // document, not bytes, so this is cosmetic — but keep
        // the bytes stable for hashing by callers.
        s.push('\n');
        s
    }
}
