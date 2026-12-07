//! Garment scaffold checker (GAP-11, clothing S2/S4/S7).
//!
//! A garment scaffold (`torogao-garment-scaffold/1`) declares,
//! per region: geometry's deformation method from a closed
//! vocabulary, a cloth census where cloth simulation is claimed
//! (the GAP-05 `torogao-secondary-motion/1` sidecar shape), a
//! per-region clearance census, and — for skinned regions riding
//! a host surface — a weight-channel differential census.
//!
//! Pipeline order is a property of this checker, not a
//! convention: the weight-channel differential gate (S7, the
//! Areola lesson — posed penetration tracked the Spine1<->Spine2
//! differential rotation, corr 0.698, and the cure reweighted
//! channels with POSITION byte-identical) runs BEFORE the
//! geometry clearance gate. No geometry offset is authorised
//! for a region whose differential gate has not passed, because
//! an offset prices a margin while a live differential keeps
//! moving the surface underneath it. A caller-supplied stage
//! order that puts geometry clearance first is refused by name
//! (`TG-SCAFFOLD-ORDER`).

use serde_json::Value;

use crate::error::{GwbError, GwbResult};

pub const SCAFFOLD_FORMAT: &str = "torogao-garment-scaffold/1";
pub const SECONDARY_FORMAT: &str = "torogao-secondary-motion/1";

/// The closed deformation-method vocabulary (S2). Anything
/// outside it is refused by name.
pub const METHODS: [&str; 4] = ["skinned", "own-bones", "cloth-sim", "morph"];

/// Checker stages, in the order `check_scaffold` runs them.
pub const PIPELINE: [&str; 4] = [
    "declaration",
    "cloth-census",
    "weight-differential",
    "geometry-clearance",
];

/// Per-region outcome of a passing check.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionReport {
    pub name: String,
    pub method: String,
    /// Minimum measured share of the region's reference weight
    /// channel, when a differential census was declared.
    pub min_reference_share: Option<f64>,
    pub clearance_mm: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScaffoldReport {
    pub name: String,
    pub regions: Vec<RegionReport>,
    /// Stage names in the order they actually ran.
    pub stages_run: Vec<String>,
}

fn field_err(detail: String) -> GwbError {
    GwbError::new("TG-SCAFFOLD-FIELD", detail)
}

fn str_field<'a>(v: &'a Value, key: &str, ctx: &str) -> GwbResult<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| field_err(format!("{ctx}: missing string field `{key}`")))
}

fn f64_field(v: &Value, key: &str, ctx: &str) -> GwbResult<f64> {
    v.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| field_err(format!("{ctx}: missing numeric field `{key}`")))
}

/// Refuse a caller-supplied stage order that would authorise
/// geometry clearance before the weight-channel differential
/// gate has run. The default `PIPELINE` order passes.
pub fn validate_pipeline_order(order: &[&str]) -> GwbResult<()> {
    let pos = |stage: &str| order.iter().position(|s| *s == stage);
    let (diff, geo) = (pos("weight-differential"), pos("geometry-clearance"));
    match (diff, geo) {
        (Some(d), Some(g)) if d < g => Ok(()),
        _ => Err(GwbError::new(
            "TG-SCAFFOLD-ORDER",
            format!(
                "pipeline order {order:?} does not run weight-differential \
                 before geometry-clearance; geometry offsets are never \
                 authorised ahead of the differential gate (S7)"
            ),
        )),
    }
}

fn check_cloth_census(region: &Value, region_name: &str) -> GwbResult<()> {
    let census = region.get("cloth_census").filter(|c| !c.is_null());
    let Some(census) = census else {
        return Err(GwbError::new(
            "TG-SCAFFOLD-CLOTH-CENSUS",
            format!(
                "region `{region_name}` declares method `cloth-sim` but \
                 carries no cloth census (GAP-05 sidecar shape required)"
            ),
        ));
    };
    let ctx = format!("region `{region_name}` cloth census");
    if str_field(census, "format", &ctx)? != SECONDARY_FORMAT {
        return Err(GwbError::new(
            "TG-SCAFFOLD-CLOTH-CENSUS",
            format!("{ctx}: format is not {SECONDARY_FORMAT}"),
        ));
    }
    if census.get("sim_claimed").and_then(Value::as_bool) != Some(true) {
        return Err(GwbError::new(
            "TG-SCAFFOLD-CLOTH-CENSUS",
            format!("{ctx}: `sim_claimed` is not true"),
        ));
    }
    let components = census
        .get("components")
        .and_then(Value::as_array)
        .ok_or_else(|| field_err(format!("{ctx}: missing `components`")))?;
    let colliders = census
        .get("colliders")
        .and_then(Value::as_array)
        .ok_or_else(|| field_err(format!("{ctx}: missing `colliders`")))?;
    if components.is_empty() || colliders.is_empty() {
        return Err(GwbError::new(
            "TG-SCAFFOLD-CLOTH-CENSUS",
            format!(
                "region `{region_name}` claims cloth-sim with {} components \
                 and {} colliders; a sim claim needs both (GAP-05)",
                components.len(),
                colliders.len()
            ),
        ));
    }
    for comp in components {
        let cname = str_field(comp, "name", &ctx)?;
        let chain = comp
            .get("bone_chain")
            .and_then(Value::as_array)
            .ok_or_else(|| field_err(format!("{ctx} component `{cname}`: missing `bone_chain`")))?;
        let dists = comp
            .get("connection_distances_mm")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                field_err(format!(
                    "{ctx} component `{cname}`: missing `connection_distances_mm`"
                ))
            })?;
        if chain.len() < 2 || dists.len() + 1 != chain.len() {
            return Err(GwbError::new(
                "TG-SCAFFOLD-CLOTH-CENSUS",
                format!(
                    "{ctx} component `{cname}`: {} connection distances for a \
                     {}-bone chain (GAP-05 shape wants chain len - 1)",
                    dists.len(),
                    chain.len()
                ),
            ));
        }
    }
    Ok(())
}

/// Check a scaffold document under an explicit stage order.
pub fn check_scaffold_with_order(doc: &Value, order: &[&str]) -> GwbResult<ScaffoldReport> {
    validate_pipeline_order(order)?;
    check_scaffold(doc)
}

/// Check a scaffold document under the canonical pipeline
/// order: declaration -> cloth census -> weight-channel
/// differential -> geometry clearance.
pub fn check_scaffold(doc: &Value) -> GwbResult<ScaffoldReport> {
    if str_field(doc, "format", "garment scaffold")? != SCAFFOLD_FORMAT {
        return Err(field_err(format!(
            "garment scaffold: format is not {SCAFFOLD_FORMAT}"
        )));
    }
    let name = str_field(doc, "name", "garment scaffold")?.to_string();
    let regions = doc
        .get("regions")
        .and_then(Value::as_array)
        .ok_or_else(|| field_err("garment scaffold: missing `regions`".into()))?;
    if regions.is_empty() {
        return Err(field_err("garment scaffold: `regions` is empty".into()));
    }

    // Stage 1 — declaration: closed method vocabulary.
    let mut methods: Vec<(String, String)> = Vec::new();
    for region in regions {
        let rname = str_field(region, "name", "scaffold region")?.to_string();
        let method = str_field(region, "method", &format!("region `{rname}`"))?;
        if !METHODS.contains(&method) {
            return Err(GwbError::new(
                "TG-SCAFFOLD-METHOD",
                format!(
                    "region `{rname}` declares deformation method `{method}`, \
                     outside the closed vocabulary {METHODS:?}"
                ),
            ));
        }
        methods.push((rname, method.to_string()));
    }

    // Stage 2 — cloth census presence for cloth-sim claims.
    for (region, (rname, method)) in regions.iter().zip(&methods) {
        if method == "cloth-sim" {
            check_cloth_census(region, rname)?;
        }
    }

    // Stage 3 — weight-channel differential, BEFORE any
    // geometry clearance is read (S7 ordering).
    let mut shares: Vec<Option<f64>> = Vec::new();
    for (region, (rname, _)) in regions.iter().zip(&methods) {
        let ctx = format!("region `{rname}` weight_differential");
        match region.get("weight_differential").filter(|d| !d.is_null()) {
            None => shares.push(None),
            Some(diff) => {
                let channel_a = str_field(diff, "channel_a", &ctx)?;
                let channel_b = str_field(diff, "channel_b", &ctx)?;
                let reference = str_field(diff, "reference_channel", &ctx)?;
                let share = f64_field(diff, "min_reference_share", &ctx)?;
                let gate = f64_field(diff, "min_reference_share_gate", &ctx)?;
                if share < gate {
                    return Err(GwbError::new(
                        "TG-SCAFFOLD-WEIGHT-DIFFERENTIAL",
                        format!(
                            "region `{rname}`: min share of reference channel \
                             `{reference}` is {share:.4}, under the gate \
                             {gate:.4} — the region rides a split \
                             {channel_a}<->{channel_b} weight blend against \
                             its host surface, so posed clearance cannot be \
                             certified and no geometry offset is authorised \
                             (S7: reweight the channels first)"
                        ),
                    ));
                }
                shares.push(Some(share));
            }
        }
    }

    // Stage 4 — geometry clearance census (posed-state minima).
    let mut report_regions = Vec::new();
    for ((region, (rname, method)), share) in regions.iter().zip(&methods).zip(shares) {
        let ctx = format!("region `{rname}` clearance census");
        let measured = f64_field(region, "clearance_mm", &ctx)?;
        let required = f64_field(region, "required_clearance_mm", &ctx)?;
        if measured < required {
            return Err(GwbError::new(
                "TG-SCAFFOLD-CLEARANCE",
                format!(
                    "region `{rname}`: posed clearance {measured:.3} mm is \
                     under the required {required:.3} mm"
                ),
            ));
        }
        report_regions.push(RegionReport {
            name: rname.clone(),
            method: method.clone(),
            min_reference_share: share,
            clearance_mm: measured,
        });
    }

    Ok(ScaffoldReport {
        name,
        regions: report_regions,
        stages_run: PIPELINE.iter().map(|s| s.to_string()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base_doc() -> Value {
        json!({
            "format": SCAFFOLD_FORMAT,
            "name": "unit-scaffold",
            "regions": [{
                "name": "bodice",
                "method": "skinned",
                "clearance_mm": 4.0,
                "required_clearance_mm": 2.0,
                "weight_differential": {
                    "channel_a": "Spine1",
                    "channel_b": "Spine2",
                    "reference_channel": "Spine2",
                    "min_reference_share": 1.0,
                    "min_reference_share_gate": 0.99
                }
            }]
        })
    }

    #[test]
    fn valid_scaffold_passes_in_pipeline_order() {
        let report = check_scaffold(&base_doc()).unwrap();
        assert_eq!(report.stages_run, PIPELINE);
        assert_eq!(report.regions[0].min_reference_share, Some(1.0));
    }

    #[test]
    fn geometry_first_order_is_refused() {
        let bad = [
            "declaration",
            "cloth-census",
            "geometry-clearance",
            "weight-differential",
        ];
        let err = check_scaffold_with_order(&base_doc(), &bad).unwrap_err();
        assert_eq!(err.code, "TG-SCAFFOLD-ORDER");
    }

    #[test]
    fn split_blend_is_refused_at_differential_stage() {
        let mut doc = base_doc();
        doc["regions"][0]["weight_differential"]["min_reference_share"] = json!(0.4941);
        let err = check_scaffold(&doc).unwrap_err();
        assert_eq!(err.code, "TG-SCAFFOLD-WEIGHT-DIFFERENTIAL");
    }
}
