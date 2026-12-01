//! S1 — topology disposition.
//!
//! Every part of the frozen donor gets exactly one disposition,
//! recorded in the run manifest: conform the canonical base to
//! the donor's shape (the default for bodies and faces),
//! repair-and-keep the donor topology under a stated face budget
//! (hair/outfit shells, props), or reject the donor region and
//! fall back to base/locked-design authoring. A silent whole-mesh
//! keep is not an available outcome: this module refuses plans
//! that attempt one, directly or by budgets that keep everything.

use serde::{Deserialize, Serialize};

use crate::census::IntakeCensus;
use crate::error::{MeshfitError, Result};

/// What happens to one part's topology.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DispositionAction {
    /// The shipped topology is the canonical base's; the base is
    /// conformed to this part's shape under the Wrap contract.
    ConformToBase,
    /// The donor topology is decimated/repaired to the part's
    /// stated face budget and re-UV'd; the part keeps its own
    /// topology (shells and props).
    RepairAndKeep,
    /// The donor region is too corrupt to use; the part falls
    /// back to base geometry / locked-design authoring.
    RejectFallbackToBase,
}

/// One part's disposition row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartDisposition {
    /// Part name, matching the S0 census exactly.
    pub part: String,
    /// The disposition.
    pub action: DispositionAction,
    /// Face budget: required for `RepairAndKeep`, ignored
    /// otherwise. A budget at or above the part's actual face
    /// count is a keep, not a repair, and is refused in context
    /// by [`DispositionPlan::validate`].
    pub budget_faces: Option<usize>,
    /// Why this disposition — recorded, never empty.
    pub note: String,
}

/// The S1 plan: one row per donor part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DispositionPlan {
    /// Rows in any order; validation matches them to the census
    /// by part name.
    pub parts: Vec<PartDisposition>,
}

impl DispositionPlan {
    /// Validate the plan against the S0 census of the donor it
    /// will run on. Refuses: missing or duplicate parts, unknown
    /// parts, empty notes, `RepairAndKeep` without a real budget,
    /// and any plan whose effect is a whole-mesh keep.
    pub fn validate(&self, census: &IntakeCensus) -> Result<()> {
        let mut seen: Vec<&str> = Vec::new();
        for row in &self.parts {
            if row.note.trim().is_empty() {
                return Err(MeshfitError::InvalidDisposition {
                    detail: format!("part {} has an empty note", row.part),
                });
            }
            if seen.contains(&row.part.as_str()) {
                return Err(MeshfitError::InvalidDisposition {
                    detail: format!("part {} appears twice", row.part),
                });
            }
            seen.push(row.part.as_str());
            let census_part = census
                .parts
                .iter()
                .find(|part| part.name == row.part)
                .ok_or_else(|| MeshfitError::InvalidDisposition {
                    detail: format!("part {} is not in the donor census", row.part),
                })?;
            if row.action == DispositionAction::RepairAndKeep {
                match row.budget_faces {
                    None => {
                        return Err(MeshfitError::InvalidDisposition {
                            detail: format!(
                                "part {} is repair-and-keep without a face budget",
                                row.part
                            ),
                        });
                    }
                    Some(budget) if budget == 0 || budget >= census_part.face_count => {
                        return Err(MeshfitError::InvalidDisposition {
                            detail: format!(
                                "part {} budget {budget} does not reduce its {} faces; \
                                 a keep is not a repair",
                                row.part, census_part.face_count
                            ),
                        });
                    }
                    _ => {}
                }
            }
        }
        for census_part in &census.parts {
            if !seen.contains(&census_part.name.as_str()) {
                return Err(MeshfitError::InvalidDisposition {
                    detail: format!("part {} has no disposition", census_part.name),
                });
            }
        }
        let any_conform_or_reject = self
            .parts
            .iter()
            .any(|row| row.action != DispositionAction::RepairAndKeep);
        if !any_conform_or_reject {
            return Err(MeshfitError::InvalidDisposition {
                detail: "plan keeps every part's donor topology; a silent whole-mesh \
                         keep is not an available outcome"
                    .to_string(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::census::{IntakeCensus, PartCensus};

    fn census() -> IntakeCensus {
        let part = |name: &str, faces: usize| PartCensus {
            name: name.to_string(),
            vertex_count: faces * 2,
            face_count: faces,
            boundary_edges: 0,
            nonmanifold_edges: 0,
            degenerate_faces: 0,
            geometry_hash: "sha256:test".to_string(),
        };
        IntakeCensus {
            parts: vec![part("body#0", 1000), part("hair#0", 4000)],
            vertex_count: 10_000,
            face_count: 5000,
            boundary_edges: 0,
            nonmanifold_edges: 0,
            degenerate_faces: 0,
            watertight: true,
            skinned: false,
            joint_count: 0,
            morph_target_count: 0,
        }
    }

    fn row(part: &str, action: DispositionAction, budget: Option<usize>) -> PartDisposition {
        PartDisposition {
            part: part.to_string(),
            action,
            budget_faces: budget,
            note: "n".into(),
        }
    }

    #[test]
    fn conform_plus_budgeted_repair_validates() {
        let plan = DispositionPlan {
            parts: vec![
                row("body#0", DispositionAction::ConformToBase, None),
                row("hair#0", DispositionAction::RepairAndKeep, Some(1500)),
            ],
        };
        assert!(plan.validate(&census()).is_ok());
    }

    #[test]
    fn whole_mesh_keep_is_refused() {
        let plan = DispositionPlan {
            parts: vec![
                row("body#0", DispositionAction::RepairAndKeep, Some(500)),
                row("hair#0", DispositionAction::RepairAndKeep, Some(1500)),
            ],
        };
        assert!(matches!(
            plan.validate(&census()),
            Err(MeshfitError::InvalidDisposition { .. })
        ));
    }

    #[test]
    fn budget_that_keeps_everything_is_refused() {
        let plan = DispositionPlan {
            parts: vec![
                row("body#0", DispositionAction::ConformToBase, None),
                row("hair#0", DispositionAction::RepairAndKeep, Some(4000)),
            ],
        };
        assert!(plan.validate(&census()).is_err());
    }

    #[test]
    fn missing_part_is_refused() {
        let plan = DispositionPlan {
            parts: vec![row("body#0", DispositionAction::ConformToBase, None)],
        };
        assert!(plan.validate(&census()).is_err());
    }
}
