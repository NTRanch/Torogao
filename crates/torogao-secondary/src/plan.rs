//! The authoring plan: `torogao-secondary-plan/1`. The plan states
//! region rules and host law; every number that ends up in the
//! candidate (bone positions, connection distances, spring
//! parameters, collider radii) is *derived from the source
//! geometry by the route*, never carried in the plan.

use serde::Deserialize;

use crate::error::{Result, SecondaryError};

pub const PLAN_FORMAT: &str = "torogao-secondary-plan/1";
/// Gate-6 proximity law: a chain's first bone position (derived
/// from the region geometry) must lie within this distance of its
/// declared parent joint's world position. A chain parented to a
/// wrong joint (e.g. a foot) fails this by metres, not millimetres.
pub const PARENT_PROXIMITY_MAX_MM: f64 = 300.0;

#[derive(Debug, Clone, Deserialize)]
pub struct Plan {
    pub format: String,
    pub name: String,
    pub source_sha256: String,
    /// Cap on the fraction of a vertex's host weight a secondary
    /// bone may take (at the chain tip). Segment s of S takes
    /// alpha_cap * (s+1)/S of the host slot's weight.
    pub alpha_cap: f64,
    pub chains: Vec<ChainSpec>,
    #[serde(default)]
    pub colliders: Vec<ColliderSpec>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChainSpec {
    pub name: String,
    /// Sidecar component kind: spring | cloth | chain.
    pub kind: String,
    /// Region rule: "hair_lock" | "skirt_sector".
    pub region: String,
    /// Mesh indices the region selects vertices from.
    pub meshes: Vec<usize>,
    /// Declared parent joint (an existing joint name).
    pub parent: String,
    /// The closed set of joints this region may parent to. A plan
    /// naming a parent outside this set is refused by name.
    pub allowed_parents: Vec<String>,
    /// Region ceiling: vertices below this world Y are in the region.
    pub y_top: f64,
    /// For skirt_sector: the sector index and count (sectors are
    /// 360/count degrees wide, centred on index*width, angle from
    /// +Z/front, atan2(x, z)).
    #[serde(default)]
    pub sector_index: Option<usize>,
    #[serde(default)]
    pub sector_count: Option<usize>,
    /// Number of secondary bones in the chain (>= 1).
    pub segments: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ColliderSpec {
    pub name: String,
    /// Existing joint the collider rides.
    pub bone: String,
    /// Mesh whose vertices dominated by `bone` measure the radius.
    pub measure_mesh: usize,
    /// Child joint naming the bone axis: the radius is the largest
    /// perpendicular distance from the bone->axis_to line among the
    /// measured vertices (the part's thickness around its bone).
    pub axis_to: String,
}

pub fn parse_plan(bytes: &[u8]) -> Result<Plan> {
    let plan: Plan = serde_json::from_slice(bytes).map_err(|e| SecondaryError::Plan {
        code: "TG-SEC-PLAN-PARSE",
        detail: e.to_string(),
    })?;
    if plan.format != PLAN_FORMAT {
        return Err(SecondaryError::Plan {
            code: "TG-SEC-PLAN-FORMAT",
            detail: format!("format {:?} is not {PLAN_FORMAT}", plan.format),
        });
    }
    if !(plan.alpha_cap > 0.0 && plan.alpha_cap <= 1.0) {
        return Err(SecondaryError::Plan {
            code: "TG-SEC-PLAN-ALPHA",
            detail: format!("alpha_cap {} is outside (0, 1]", plan.alpha_cap),
        });
    }
    let mut names: Vec<&str> = Vec::new();
    for chain in &plan.chains {
        if names.contains(&chain.name.as_str()) {
            return Err(SecondaryError::Plan {
                code: "TG-SEC-PLAN-DUP-CHAIN",
                detail: format!("chain {:?} declared twice", chain.name),
            });
        }
        names.push(chain.name.as_str());
        if chain.segments == 0 || chain.segments > 8 {
            return Err(SecondaryError::Plan {
                code: "TG-SEC-PLAN-SEGMENTS",
                detail: format!(
                    "chain {:?} declares {} segments (1..=8)",
                    chain.name, chain.segments
                ),
            });
        }
        if !["spring", "cloth", "chain"].contains(&chain.kind.as_str()) {
            return Err(SecondaryError::Plan {
                code: "TG-SEC-PLAN-KIND",
                detail: format!(
                    "chain {:?} kind {:?} is not spring|cloth|chain",
                    chain.name, chain.kind
                ),
            });
        }
        // Parent law, first half: the declared parent must be in
        // the region's own allowed set, checked by name.
        if !chain.allowed_parents.iter().any(|p| p == &chain.parent) {
            return Err(SecondaryError::Plan {
                code: "TG-SEC-PARENT-NOT-ALLOWED",
                detail: format!(
                    "chain {:?} declares parent {:?}, which is not in its allowed set {:?}; a secondary chain parents only to its region's host joint",
                    chain.name, chain.parent, chain.allowed_parents
                ),
            });
        }
        match chain.region.as_str() {
            "hair_lock" => {}
            "skirt_sector" => {
                if chain.sector_index.is_none() || chain.sector_count.is_none() {
                    return Err(SecondaryError::Plan {
                        code: "TG-SEC-PLAN-SECTOR",
                        detail: format!(
                            "chain {:?} is skirt_sector without sector_index/sector_count",
                            chain.name
                        ),
                    });
                }
            }
            other => {
                return Err(SecondaryError::Plan {
                    code: "TG-SEC-PLAN-REGION",
                    detail: format!(
                        "chain {:?} region {other:?} is not a known region rule",
                        chain.name
                    ),
                });
            }
        }
    }
    Ok(plan)
}
