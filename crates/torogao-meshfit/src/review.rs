//! Fitting review — the hand surface over the S1/S2 inputs.
//!
//! Until now the pipeline's two human-authored inputs — the S2
//! anchor set and the S1 disposition plan — were plain JSON
//! documents, and any hand adjustment to a fit happened in
//! Blender, outside every record: the hash-bound documents the
//! code path consumes carried no trace of the hand that moved
//! an anchor. This module is the fitting review surface that
//! closes that gap.
//!
//! A **fitting record** (`fitting-record/1`) wraps the anchor
//! set and the disposition plan in an envelope carrying an
//! append-only adjustment log and a SHA-256 hash chain in the
//! pipeline's own style (the W-5 binding discipline of
//! [`crate::hash`]): the record's hash covers the format, the
//! anchor set, the plan, and every adjustment's data, and each
//! adjustment additionally carries the record hash as it stood
//! immediately after that adjustment was applied. Verification
//! replays the chain from the genesis state — reconstructed by
//! inverting the log — and recomputes every step hash, so a
//! hand edit made outside this surface (an anchor nudged in a
//! text editor, a log entry dropped) is caught by name as a
//! [`MeshfitError::FittingRecordMismatch`].
//!
//! All mutation flows through named commands with data
//! payloads (the estate editor command-stack standard): a
//! [`ReviewSession`] executes [`ReviewCommand`]s onto a stack,
//! each command capturing the prior state it replaced so undo
//! is always possible, and the committed stack *is* the
//! record's adjustment log — inspectable, serialisable, and
//! the only write path. The pipeline consumes the record's
//! anchor set and plan exactly as it consumes the code-authored
//! documents: [`FittingRecord::anchor_set`] and
//! [`FittingRecord::plan`] return the very structs
//! [`crate::pipeline::run_pipeline`] takes, and a hand
//! adjustment that lands an anchor exactly where the code path
//! put it leaves those documents byte-identical to the code
//! path's own — the surface leaves no fingerprint in the data
//! it serves.

use serde::{Deserialize, Serialize};

use crate::disposition::{DispositionAction, DispositionPlan, PartDisposition};
use crate::error::{MeshfitError, Result};
use crate::hash::sha256_hex;
use crate::skeleton::{Anchor, AnchorSet, CANONICAL_JOINTS, FitResult, fit_skeleton};

/// The fitting record envelope format, version 1.
pub const FITTING_RECORD_FORMAT: &str = "fitting-record/1";

/// Which surface an adjustment came through. `Hand` is a human
/// driving the review surface; `Code` is a programmatic driver
/// issuing the same commands (an agent, a script, the gate
/// battery). The distinction is provenance, never privilege:
/// both surfaces execute the identical command vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AdjustmentSurface {
    /// A human reviewer at the review surface.
    Hand,
    /// A programmatic driver over the same commands.
    Code,
}

/// One named edit, as data (editor command-stack standard §2:
/// a command carries the data its execute/undo/redo need, never
/// a closure). Serialised with its kebab-case tag, e.g.
/// `{"command":"set-anchor","joint":"LeftHand","position":[…]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum ReviewCommand {
    /// Pin a joint to a landmark position, replacing the
    /// existing anchor for that joint or adding a new one.
    SetAnchor {
        /// Canonical joint name.
        joint: String,
        /// Landmark position in donor model space.
        position: [f32; 3],
    },
    /// Remove a joint's anchor.
    RemoveAnchor {
        /// Canonical joint name.
        joint: String,
    },
    /// Set one part's disposition row, replacing the existing
    /// row for that part or adding a new one.
    SetDisposition {
        /// Part name, matching the S0 census exactly.
        part: String,
        /// The disposition.
        action: DispositionAction,
        /// Face budget (required for repair-and-keep; the
        /// plan's own validation judges it in context).
        budget_faces: Option<usize>,
        /// Why — recorded, never empty.
        note: String,
    },
    /// Remove one part's disposition row.
    RemoveDisposition {
        /// Part name, matching the S0 census exactly.
        part: String,
    },
    /// Rename the anchor set (authoring provenance).
    SetAnchorSetName {
        /// The new set name.
        name: String,
    },
    /// Record the reviewer's acceptance of the fit as it
    /// stands. Changes no anchor and no disposition; the
    /// acceptance itself is the data.
    RecordAcceptance {
        /// The acceptance note.
        note: String,
    },
}

/// The state a command replaced, captured at execute time so
/// the command can be inverted exactly — including the row's
/// position in its vector, so an undo restores the document
/// byte for byte, not merely value for value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PriorState {
    /// An anchor's prior position and vector index; both
    /// `None`-position means the anchor did not exist.
    Anchor {
        /// Index in the anchor vector, when it existed.
        index: Option<usize>,
        /// Prior position, when it existed.
        position: Option<[f32; 3]>,
    },
    /// A disposition row's prior value and vector index.
    Disposition {
        /// Index in the plan's part vector, when it existed.
        index: Option<usize>,
        /// Prior row, when it existed.
        row: Option<PartDisposition>,
    },
    /// The anchor set's prior name.
    AnchorSetName {
        /// Prior name.
        previous: String,
    },
    /// The command replaced nothing (an acceptance).
    Nothing,
}

/// One committed stack entry: a command plus its provenance
/// and the record hash that resulted from applying it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Adjustment {
    /// 1-based position in the log; the chain order.
    pub seq: u64,
    /// The surface the command came through.
    pub surface: AdjustmentSurface,
    /// Who issued it (a reviewer name, a lane id — the
    /// surface's own word for its operator).
    pub actor: String,
    /// When, as an ISO-8601 string supplied by the surface;
    /// `None` when the surface carries no clock. The hash
    /// chain covers whatever is recorded — an absent time is
    /// honest, a rewritten one is a mismatch.
    pub at: Option<String>,
    /// The command, as data.
    pub command: ReviewCommand,
    /// The state the command replaced (its undo payload).
    pub prior: PriorState,
    /// The record hash immediately after this adjustment was
    /// applied — the chain link verification replays to.
    pub result_hash: String,
}

/// The hash-bound fitting record: the S1 plan and S2 anchor
/// set the pipeline consumes, plus the adjustment log that is
/// their complete provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FittingRecord {
    /// Envelope format identifier ([`FITTING_RECORD_FORMAT`]).
    pub format: String,
    /// The S2 anchor set, as the pipeline consumes it.
    pub anchor_set: AnchorSet,
    /// The S1 disposition plan, as the pipeline consumes it.
    pub plan: DispositionPlan,
    /// Every adjustment ever applied through the surface, in
    /// chain order. Empty for a code-authored record that no
    /// review has touched.
    pub adjustments: Vec<Adjustment>,
    /// SHA-256 over the record's content (format, anchor set,
    /// plan, adjustment log minus the hash fields themselves).
    pub record_hash: String,
}

/// The digest projection the hash chain covers: everything in
/// the record except the hash fields (`record_hash` and each
/// adjustment's `result_hash`), serialised in declaration
/// order — deterministic across runs and machines.
#[derive(Serialize)]
struct RecordDigest<'a> {
    format: &'a str,
    anchor_set: &'a AnchorSet,
    plan: &'a DispositionPlan,
    adjustments: Vec<AdjustmentDigest<'a>>,
}

/// One adjustment as the hash sees it (no `result_hash`).
#[derive(Serialize)]
struct AdjustmentDigest<'a> {
    seq: u64,
    surface: &'a AdjustmentSurface,
    actor: &'a str,
    at: &'a Option<String>,
    command: &'a ReviewCommand,
    prior: &'a PriorState,
}

fn compute_hash(
    format: &str,
    anchor_set: &AnchorSet,
    plan: &DispositionPlan,
    adjustments: &[Adjustment],
) -> String {
    let digest = RecordDigest {
        format,
        anchor_set,
        plan,
        adjustments: adjustments
            .iter()
            .map(|adjustment| AdjustmentDigest {
                seq: adjustment.seq,
                surface: &adjustment.surface,
                actor: &adjustment.actor,
                at: &adjustment.at,
                command: &adjustment.command,
                prior: &adjustment.prior,
            })
            .collect(),
    };
    let bytes = serde_json::to_vec(&digest).expect("record digest always serializes");
    format!("sha256:{}", sha256_hex(&bytes))
}

fn anchor_index(anchor_set: &AnchorSet, joint: &str) -> Option<usize> {
    anchor_set
        .anchors
        .iter()
        .position(|anchor| anchor.joint == joint)
}

/// Apply one command to a working (anchor set, plan) pair,
/// returning the prior state it replaced. This is the single
/// mutation path: the session executes through it, and
/// verification's replay does too, so a command means the same
/// thing in both directions of the chain.
fn apply_command(
    anchor_set: &mut AnchorSet,
    plan: &mut DispositionPlan,
    command: &ReviewCommand,
) -> Result<PriorState> {
    match command {
        ReviewCommand::SetAnchor { joint, position } => {
            if !CANONICAL_JOINTS.iter().any(|(name, _)| name == joint) {
                return Err(MeshfitError::InvalidAnchorSet {
                    detail: format!("anchor names non-canonical joint {joint}"),
                });
            }
            if !position.iter().all(|component| component.is_finite()) {
                return Err(MeshfitError::InvalidAnchorSet {
                    detail: format!("anchor {joint} has a non-finite position"),
                });
            }
            match anchor_index(anchor_set, joint) {
                Some(index) => {
                    let previous = anchor_set.anchors[index].position;
                    anchor_set.anchors[index].position = *position;
                    Ok(PriorState::Anchor {
                        index: Some(index),
                        position: Some(previous),
                    })
                }
                None => {
                    anchor_set.anchors.push(Anchor {
                        joint: joint.clone(),
                        position: *position,
                    });
                    Ok(PriorState::Anchor {
                        index: None,
                        position: None,
                    })
                }
            }
        }
        ReviewCommand::RemoveAnchor { joint } => {
            let index =
                anchor_index(anchor_set, joint).ok_or_else(|| MeshfitError::InvalidAnchorSet {
                    detail: format!("no anchor for joint {joint} to remove"),
                })?;
            let removed = anchor_set.anchors.remove(index);
            Ok(PriorState::Anchor {
                index: Some(index),
                position: Some(removed.position),
            })
        }
        ReviewCommand::SetDisposition {
            part,
            action,
            budget_faces,
            note,
        } => {
            if note.trim().is_empty() {
                return Err(MeshfitError::InvalidDisposition {
                    detail: format!("part {part} has an empty note"),
                });
            }
            let row = PartDisposition {
                part: part.clone(),
                action: *action,
                budget_faces: *budget_faces,
                note: note.clone(),
            };
            match plan.parts.iter().position(|row| row.part == *part) {
                Some(index) => {
                    let previous = plan.parts[index].clone();
                    plan.parts[index] = row;
                    Ok(PriorState::Disposition {
                        index: Some(index),
                        row: Some(previous),
                    })
                }
                None => {
                    plan.parts.push(row);
                    Ok(PriorState::Disposition {
                        index: None,
                        row: None,
                    })
                }
            }
        }
        ReviewCommand::RemoveDisposition { part } => {
            let index = plan
                .parts
                .iter()
                .position(|row| row.part == *part)
                .ok_or_else(|| MeshfitError::InvalidDisposition {
                    detail: format!("no disposition for part {part} to remove"),
                })?;
            let removed = plan.parts.remove(index);
            Ok(PriorState::Disposition {
                index: Some(index),
                row: Some(removed),
            })
        }
        ReviewCommand::SetAnchorSetName { name } => {
            let previous = std::mem::replace(&mut anchor_set.name, name.clone());
            Ok(PriorState::AnchorSetName { previous })
        }
        ReviewCommand::RecordAcceptance { .. } => Ok(PriorState::Nothing),
    }
}

/// Invert one command using its captured prior state,
/// restoring the (anchor set, plan) pair byte for byte.
fn apply_inverse(
    anchor_set: &mut AnchorSet,
    plan: &mut DispositionPlan,
    command: &ReviewCommand,
    prior: &PriorState,
) -> Result<()> {
    match (command, prior) {
        (
            ReviewCommand::SetAnchor { joint, .. } | ReviewCommand::RemoveAnchor { joint },
            PriorState::Anchor { index, position },
        ) => {
            // Drop whatever the command left at this joint,
            // then restore the prior anchor at its prior index.
            if let Some(current) = anchor_index(anchor_set, joint) {
                anchor_set.anchors.remove(current);
            }
            if let (Some(index), Some(position)) = (index, position) {
                let at = (*index).min(anchor_set.anchors.len());
                anchor_set.anchors.insert(
                    at,
                    Anchor {
                        joint: joint.clone(),
                        position: *position,
                    },
                );
            }
            Ok(())
        }
        (
            ReviewCommand::SetDisposition { part, .. } | ReviewCommand::RemoveDisposition { part },
            PriorState::Disposition { index, row },
        ) => {
            if let Some(current) = plan.parts.iter().position(|row| row.part == *part) {
                plan.parts.remove(current);
            }
            if let (Some(index), Some(row)) = (index, row) {
                let at = (*index).min(plan.parts.len());
                plan.parts.insert(at, row.clone());
            }
            Ok(())
        }
        (ReviewCommand::SetAnchorSetName { .. }, PriorState::AnchorSetName { previous }) => {
            anchor_set.name = previous.clone();
            Ok(())
        }
        (ReviewCommand::RecordAcceptance { .. }, PriorState::Nothing) => Ok(()),
        _ => Err(MeshfitError::InvalidReview {
            detail: "adjustment's prior state does not match its command; \
                     the record's chain is inconsistent"
                .to_string(),
        }),
    }
}

impl FittingRecord {
    /// Wrap a code-authored anchor set and plan in a fitting
    /// record. The log starts empty and the hash is computed
    /// over the genesis state — this is the record the code
    /// path produces, before any hand has touched it.
    pub fn new(anchor_set: AnchorSet, plan: DispositionPlan) -> FittingRecord {
        let record_hash = compute_hash(FITTING_RECORD_FORMAT, &anchor_set, &plan, &[]);
        FittingRecord {
            format: FITTING_RECORD_FORMAT.to_string(),
            anchor_set,
            plan,
            adjustments: Vec::new(),
            record_hash,
        }
    }

    /// The record hash over the record's current content.
    pub fn compute_record_hash(&self) -> String {
        compute_hash(
            &self.format,
            &self.anchor_set,
            &self.plan,
            &self.adjustments,
        )
    }

    /// The anchor set the pipeline consumes (S2's input,
    /// unchanged in shape from the code-authored document).
    pub fn anchor_set(&self) -> &AnchorSet {
        &self.anchor_set
    }

    /// The disposition plan the pipeline consumes (S1's
    /// input, unchanged in shape).
    pub fn plan(&self) -> &DispositionPlan {
        &self.plan
    }

    /// Reconstruct the genesis (anchor set, plan) — the state
    /// before any adjustment — by inverting the log in
    /// reverse order.
    fn genesis_state(&self) -> Result<(AnchorSet, DispositionPlan)> {
        let mut anchor_set = self.anchor_set.clone();
        let mut plan = self.plan.clone();
        for adjustment in self.adjustments.iter().rev() {
            apply_inverse(
                &mut anchor_set,
                &mut plan,
                &adjustment.command,
                &adjustment.prior,
            )?;
        }
        Ok((anchor_set, plan))
    }

    /// Verify the hash chain end to end: the stored record
    /// hash must equal the recomputed content hash, and
    /// replaying the log from the genesis state must
    /// reproduce every adjustment's recorded step hash.
    /// Any edit made outside the surface — to an anchor, a
    /// disposition, or the log itself — fails here, by name.
    pub fn verify(&self) -> Result<()> {
        if self.format != FITTING_RECORD_FORMAT {
            return Err(MeshfitError::InvalidReview {
                detail: format!(
                    "record format {} is not {FITTING_RECORD_FORMAT}",
                    self.format
                ),
            });
        }
        let recomputed = self.compute_record_hash();
        if recomputed != self.record_hash {
            return Err(MeshfitError::FittingRecordMismatch {
                expected: self.record_hash.clone(),
                actual: recomputed,
            });
        }
        let (mut anchor_set, mut plan) = self.genesis_state()?;
        for (index, adjustment) in self.adjustments.iter().enumerate() {
            if adjustment.seq != index as u64 + 1 {
                return Err(MeshfitError::InvalidReview {
                    detail: format!(
                        "adjustment chain broken: entry {} carries seq {}",
                        index + 1,
                        adjustment.seq
                    ),
                });
            }
            apply_command(&mut anchor_set, &mut plan, &adjustment.command)?;
            let step = compute_hash(
                &self.format,
                &anchor_set,
                &plan,
                &self.adjustments[..=index],
            );
            if step != adjustment.result_hash {
                return Err(MeshfitError::FittingRecordMismatch {
                    expected: adjustment.result_hash.clone(),
                    actual: step,
                });
            }
        }
        Ok(())
    }
}

/// A review session: the command stack over one fitting
/// record. The session is the surface's only write path —
/// open a record (its chain is verified at the door), execute
/// named commands, undo/redo them, and take the record back
/// out with its log extended and its chain re-sealed.
#[derive(Debug)]
pub struct ReviewSession {
    record: FittingRecord,
    undone: Vec<Adjustment>,
}

impl ReviewSession {
    /// Open a session over a record, verifying its hash
    /// chain first. A record that does not verify does not
    /// open — the surface never edits evidence it cannot
    /// account for.
    pub fn open(record: FittingRecord) -> Result<ReviewSession> {
        record.verify()?;
        Ok(ReviewSession {
            record,
            undone: Vec::new(),
        })
    }

    /// Wrap a code-authored anchor set and plan and open a
    /// session over the fresh record.
    pub fn new(anchor_set: AnchorSet, plan: DispositionPlan) -> ReviewSession {
        ReviewSession {
            record: FittingRecord::new(anchor_set, plan),
            undone: Vec::new(),
        }
    }

    /// The record as it currently stands.
    pub fn record(&self) -> &FittingRecord {
        &self.record
    }

    /// The committed command stack — the record's adjustment
    /// log, inspectable exactly as it will be serialised.
    pub fn stack(&self) -> &[Adjustment] {
        &self.record.adjustments
    }

    /// Execute one named command: apply it, capture its prior
    /// state, extend the log, and re-seal the chain. A new
    /// command clears the redo stack, as every command stack
    /// does.
    pub fn execute(
        &mut self,
        surface: AdjustmentSurface,
        actor: &str,
        at: Option<String>,
        command: ReviewCommand,
    ) -> Result<&Adjustment> {
        let prior = apply_command(&mut self.record.anchor_set, &mut self.record.plan, &command)?;
        let seq = self.record.adjustments.len() as u64 + 1;
        self.record.adjustments.push(Adjustment {
            seq,
            surface,
            actor: actor.to_string(),
            at,
            command,
            prior,
            result_hash: String::new(),
        });
        let hash = self.record.compute_record_hash();
        let last = self
            .record
            .adjustments
            .last_mut()
            .expect("the adjustment just pushed");
        last.result_hash = hash.clone();
        self.record.record_hash = hash;
        self.undone.clear();
        Ok(self
            .record
            .adjustments
            .last()
            .expect("the adjustment just pushed"))
    }

    /// Undo the most recent command, restoring the exact
    /// state it replaced. The undone adjustment is returned
    /// and held for [`ReviewSession::redo`].
    pub fn undo(&mut self) -> Result<Adjustment> {
        let adjustment =
            self.record
                .adjustments
                .pop()
                .ok_or_else(|| MeshfitError::InvalidReview {
                    detail: "nothing to undo: the command stack is empty".to_string(),
                })?;
        apply_inverse(
            &mut self.record.anchor_set,
            &mut self.record.plan,
            &adjustment.command,
            &adjustment.prior,
        )?;
        self.record.record_hash = self.record.compute_record_hash();
        self.undone.push(adjustment.clone());
        Ok(adjustment)
    }

    /// Redo the most recently undone command. The command is
    /// re-applied through the same path `execute` uses, and
    /// its captured prior state and step hash must reproduce
    /// exactly — a redo that lands anywhere else is a defect,
    /// refused here rather than written.
    pub fn redo(&mut self) -> Result<&Adjustment> {
        let adjustment = self
            .undone
            .pop()
            .ok_or_else(|| MeshfitError::InvalidReview {
                detail: "nothing to redo: no command has been undone".to_string(),
            })?;
        let prior = apply_command(
            &mut self.record.anchor_set,
            &mut self.record.plan,
            &adjustment.command,
        )?;
        if prior != adjustment.prior {
            return Err(MeshfitError::InvalidReview {
                detail: "redo diverged: the command's prior state does not match \
                         the state it was first executed against"
                    .to_string(),
            });
        }
        self.record.adjustments.push(adjustment);
        let hash = self.record.compute_record_hash();
        let last = self
            .record
            .adjustments
            .last()
            .expect("the adjustment just re-applied");
        if hash != last.result_hash {
            return Err(MeshfitError::InvalidReview {
                detail: "redo diverged: the re-applied command does not reproduce \
                         its recorded step hash"
                    .to_string(),
            });
        }
        self.record.record_hash = hash;
        Ok(self
            .record
            .adjustments
            .last()
            .expect("the adjustment just re-applied"))
    }

    /// Present the fit in progress: the current anchors, the
    /// current dispositions, the committed stack, and — when
    /// a character height is supplied — the S2 fit recomputed
    /// against the anchors as they now stand, residuals
    /// included. The fit is the pipeline's own
    /// [`fit_skeleton`], so what the reviewer sees is what a
    /// run would consume; a record whose anchors no longer
    /// fit (a required anchor removed, a hash that no longer
    /// binds) refuses here by the fit's own names.
    pub fn view(&self, character_height: Option<f32>) -> Result<ReviewView> {
        let fit = match character_height {
            Some(height) => Some(fit_skeleton(
                &self.record.anchor_set,
                &self.record.anchor_set.geometry_hash,
                height,
            )?),
            None => None,
        };
        Ok(ReviewView {
            format: "fitting-review/1",
            record_hash: self.record.record_hash.clone(),
            anchor_set: self.record.anchor_set.clone(),
            dispositions: self.record.plan.parts.clone(),
            adjustments: self.record.adjustments.clone(),
            fit,
        })
    }

    /// Take the record back out of the session, chain sealed.
    pub fn into_record(self) -> FittingRecord {
        self.record
    }
}

/// The review surface's presentation of a fit in progress:
/// everything a reviewer judges, in one serialisable view.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewView {
    /// View format identifier.
    pub format: &'static str,
    /// The record's current chain hash.
    pub record_hash: String,
    /// The anchor set as it now stands (name, W-5 geometry
    /// hash, anchors).
    pub anchor_set: AnchorSet,
    /// The disposition rows as they now stand.
    pub dispositions: Vec<PartDisposition>,
    /// The committed command stack (the adjustment log).
    pub adjustments: Vec<Adjustment>,
    /// The S2 fit recomputed against the current anchors,
    /// when a height was supplied.
    pub fit: Option<FitResult>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::census::intake;
    use crate::disposition::DispositionAction;
    use crate::hash::geometry_hash;
    use crate::pipeline::{PipelineInputs, run_pipeline};
    use crate::skeleton::REQUIRED_ANCHORS;
    use crate::test_fixtures::{
        canonical_joint_positions, synthetic_base_glb, synthetic_donor_glb,
    };

    /// A code-authored anchor set over the synthetic donor's
    /// body, at canonical proportions for its 1.76 height.
    fn code_anchor_set(geometry_hash: &str) -> AnchorSet {
        let positions = canonical_joint_positions(1.76);
        let anchors = REQUIRED_ANCHORS
            .iter()
            .map(|joint| {
                let index = CANONICAL_JOINTS
                    .iter()
                    .position(|(name, _)| name == joint)
                    .expect("required anchors are canonical");
                Anchor {
                    joint: joint.to_string(),
                    position: positions[index],
                }
            })
            .collect();
        AnchorSet {
            name: "synthetic-code".to_string(),
            geometry_hash: geometry_hash.to_string(),
            anchors,
        }
    }

    fn code_plan() -> DispositionPlan {
        DispositionPlan {
            parts: vec![
                PartDisposition {
                    part: "body#0".to_string(),
                    action: DispositionAction::ConformToBase,
                    budget_faces: None,
                    note: "body conforms to the canonical base".to_string(),
                },
                PartDisposition {
                    part: "hair#0".to_string(),
                    action: DispositionAction::RepairAndKeep,
                    budget_faces: Some(6),
                    note: "hair shell kept under budget".to_string(),
                },
            ],
        }
    }

    fn code_record() -> FittingRecord {
        let hash = geometry_hash(&[[0.0, 0.0, 0.0]], &[0]);
        FittingRecord::new(code_anchor_set(&hash), code_plan())
    }

    fn move_left_hand() -> ReviewCommand {
        ReviewCommand::SetAnchor {
            joint: "LeftHand".to_string(),
            position: [0.55, 1.45, 0.10],
        }
    }

    #[test]
    fn genesis_record_verifies_and_round_trips() {
        let record = code_record();
        record.verify().expect("genesis record verifies");
        let bytes = serde_json::to_vec(&record).expect("serializes");
        let back: FittingRecord = serde_json::from_slice(&bytes).expect("parses back");
        assert_eq!(back, record);
        back.verify().expect("round-tripped record verifies");
        assert!(back.adjustments.is_empty());
    }

    #[test]
    fn hand_adjustment_is_logged_and_reseals_the_chain() {
        let mut session = ReviewSession::new(code_anchor_set("sha256:test"), code_plan());
        let original = session
            .record()
            .anchor_set
            .anchors
            .iter()
            .find(|anchor| anchor.joint == "LeftHand")
            .expect("LeftHand anchored")
            .position;
        session
            .execute(
                AdjustmentSurface::Hand,
                "reviewer",
                Some("2026-12-01T13:12:00Z".to_string()),
                move_left_hand(),
            )
            .expect("adjustment executes");
        assert_eq!(session.stack().len(), 1);
        let entry = &session.stack()[0];
        assert_eq!(entry.seq, 1);
        assert_eq!(entry.surface, AdjustmentSurface::Hand);
        assert_eq!(entry.result_hash, session.record().record_hash);
        let moved = session
            .record()
            .anchor_set
            .anchors
            .iter()
            .find(|anchor| anchor.joint == "LeftHand")
            .expect("LeftHand still anchored")
            .position;
        assert_eq!(moved, [0.55, 1.45, 0.10]);
        assert_ne!(moved, original);
        let record = session.into_record();
        record.verify().expect("adjusted record verifies");
        // The view recomputes the fit against the adjusted
        // anchors: the moved joint is where the hand put it.
        let session = ReviewSession::open(record).expect("record reopens");
        let view = session.view(Some(1.76)).expect("view fits");
        let fit = view.fit.expect("fit present");
        let hand = fit
            .joints
            .iter()
            .find(|joint| joint.name == "LeftHand")
            .expect("LeftHand fitted");
        assert_eq!(hand.position, [0.55, 1.45, 0.10]);
        assert!(hand.anchored);
    }

    #[test]
    fn undo_restores_the_genesis_bytes_and_redo_replays() {
        let genesis = code_record();
        let genesis_bytes = serde_json::to_vec(&genesis).expect("serializes");
        let mut session = ReviewSession::open(genesis).expect("opens");
        session
            .execute(AdjustmentSurface::Hand, "reviewer", None, move_left_hand())
            .expect("move executes");
        session
            .execute(
                AdjustmentSurface::Hand,
                "reviewer",
                None,
                ReviewCommand::SetDisposition {
                    part: "hair#0".to_string(),
                    action: DispositionAction::RepairAndKeep,
                    budget_faces: Some(4),
                    note: "tighter budget after review".to_string(),
                },
            )
            .expect("disposition executes");
        session.undo().expect("undo disposition");
        session.undo().expect("undo move");
        let restored = session.record().clone();
        assert_eq!(
            serde_json::to_vec(&restored).expect("serializes"),
            genesis_bytes,
            "two undos restore the genesis record byte for byte"
        );
        session.redo().expect("redo move");
        session.redo().expect("redo disposition");
        session
            .record()
            .verify()
            .expect("redone record verifies against its own chain");
        assert_eq!(session.stack().len(), 2);
    }

    #[test]
    fn planted_out_of_record_edit_is_caught_by_name() {
        let mut session = ReviewSession::new(code_anchor_set("sha256:test"), code_plan());
        session
            .execute(AdjustmentSurface::Hand, "reviewer", None, move_left_hand())
            .expect("adjustment executes");
        let mut record = session.into_record();
        record.verify().expect("honest record verifies");
        // The Blender-era move: nudge an anchor directly in
        // the document, leaving the log and hashes untouched.
        record.anchor_set.anchors[0].position[0] += 0.01;
        assert!(
            matches!(
                record.verify(),
                Err(MeshfitError::FittingRecordMismatch { .. })
            ),
            "a hand edit outside the surface must fail verification by name"
        );
        assert!(ReviewSession::open(record).is_err());
    }

    #[test]
    fn planted_log_edit_is_caught_by_the_chain() {
        let mut session = ReviewSession::new(code_anchor_set("sha256:test"), code_plan());
        session
            .execute(AdjustmentSurface::Hand, "reviewer", None, move_left_hand())
            .expect("adjustment executes");
        let mut record = session.into_record();
        // Rewrite history: change who made the adjustment and
        // re-seal the top-level hash to match — the per-step
        // chain still convicts it.
        record.adjustments[0].actor = "someone-else".to_string();
        record.record_hash = record.compute_record_hash();
        assert!(
            matches!(
                record.verify(),
                Err(MeshfitError::FittingRecordMismatch { .. })
            ),
            "a rewritten log entry must fail the step-hash replay"
        );
    }

    #[test]
    fn hand_adjustment_to_the_code_position_leaves_no_fingerprint() {
        let hash = geometry_hash(&[[0.0, 0.0, 0.0]], &[0]);
        let code_set = code_anchor_set(&hash);
        let code_plan = code_plan();
        let code_anchors_json = serde_json::to_string_pretty(&code_set).expect("serializes");
        let code_plan_json = serde_json::to_string_pretty(&code_plan).expect("serializes");
        // A reviewer moves LeftHand away, then thinks better
        // of it and sets it back to exactly the code position
        // through the surface.
        let code_position = code_set
            .anchors
            .iter()
            .find(|anchor| anchor.joint == "LeftHand")
            .expect("anchored")
            .position;
        let mut session = ReviewSession::new(code_set, code_plan);
        session
            .execute(AdjustmentSurface::Hand, "reviewer", None, move_left_hand())
            .expect("move away executes");
        session
            .execute(
                AdjustmentSurface::Hand,
                "reviewer",
                None,
                ReviewCommand::SetAnchor {
                    joint: "LeftHand".to_string(),
                    position: code_position,
                },
            )
            .expect("move back executes");
        let record = session.into_record();
        assert_eq!(
            serde_json::to_string_pretty(record.anchor_set()).expect("serializes"),
            code_anchors_json,
            "the anchor document the pipeline consumes is the code path's own"
        );
        assert_eq!(
            serde_json::to_string_pretty(record.plan()).expect("serializes"),
            code_plan_json,
        );
    }

    #[test]
    fn acceptance_and_rename_are_commands_on_the_stack() {
        let mut session = ReviewSession::new(code_anchor_set("sha256:test"), code_plan());
        session
            .execute(
                AdjustmentSurface::Hand,
                "reviewer",
                None,
                ReviewCommand::RecordAcceptance {
                    note: "fit accepted at review".to_string(),
                },
            )
            .expect("acceptance executes");
        session
            .execute(
                AdjustmentSurface::Code,
                "gate-driver",
                None,
                ReviewCommand::SetAnchorSetName {
                    name: "synthetic-reviewed".to_string(),
                },
            )
            .expect("rename executes");
        assert_eq!(session.record().anchor_set.name, "synthetic-reviewed");
        session.undo().expect("undo rename");
        assert_eq!(session.record().anchor_set.name, "synthetic-code");
        session
            .into_record()
            .verify()
            .expect("record verifies after acceptance + undone rename");
    }

    #[test]
    fn non_canonical_anchor_and_empty_note_refuse_by_name() {
        let mut session = ReviewSession::new(code_anchor_set("sha256:test"), code_plan());
        assert!(matches!(
            session.execute(
                AdjustmentSurface::Hand,
                "reviewer",
                None,
                ReviewCommand::SetAnchor {
                    joint: "LeftEar".to_string(),
                    position: [0.0, 0.0, 0.0],
                },
            ),
            Err(MeshfitError::InvalidAnchorSet { .. })
        ));
        assert!(matches!(
            session.execute(
                AdjustmentSurface::Hand,
                "reviewer",
                None,
                ReviewCommand::SetDisposition {
                    part: "hair#0".to_string(),
                    action: DispositionAction::ConformToBase,
                    budget_faces: None,
                    note: "  ".to_string(),
                },
            ),
            Err(MeshfitError::InvalidDisposition { .. })
        ));
        assert!(session.stack().is_empty(), "refused commands never land");
    }

    #[test]
    fn adjusted_record_reenters_the_pipeline_and_completes() {
        // The full round trip: code fit → hand adjustment
        // through the surface → the pipeline consumes the
        // adjusted record's own documents and runs S2–S6,
        // its manifest carrying the fit the hand produced.
        let donor = intake(&synthetic_donor_glb(), "donor", "test").expect("donor intakes");
        let base = intake(&synthetic_base_glb(), "base", "test").expect("base intakes");
        let body_hash = donor
            .record
            .census
            .parts
            .iter()
            .find(|part| part.name == "body#0")
            .expect("donor body part")
            .geometry_hash
            .clone();
        let mut session = ReviewSession::new(code_anchor_set(&body_hash), code_plan());
        // Baseline run on the unadjusted documents.
        let baseline = run_pipeline(&PipelineInputs {
            donor: intake(&synthetic_donor_glb(), "donor", "test").expect("donor intakes"),
            base: intake(&synthetic_base_glb(), "base", "test").expect("base intakes"),
            plan: session.record().plan().clone(),
            anchors: session.record().anchor_set().clone(),
            conformed: None,
            m2_reference: None,
            ceiling: None,
            units_per_metre: 1.0,
            correspondence: crate::gates::CorrespondenceProvenance::not_named(),
            refine: None,
        })
        .expect("baseline pipeline run completes");
        // The hand moves LeftHand 5 cm in +x and accepts.
        let code_position = session
            .record()
            .anchor_set
            .anchors
            .iter()
            .find(|anchor| anchor.joint == "LeftHand")
            .expect("anchored")
            .position;
        let adjusted_position = [code_position[0] + 0.05, code_position[1], code_position[2]];
        session
            .execute(
                AdjustmentSurface::Hand,
                "reviewer",
                Some("2026-12-01T13:12:00Z".to_string()),
                ReviewCommand::SetAnchor {
                    joint: "LeftHand".to_string(),
                    position: adjusted_position,
                },
            )
            .expect("hand adjustment executes");
        session
            .execute(
                AdjustmentSurface::Hand,
                "reviewer",
                None,
                ReviewCommand::RecordAcceptance {
                    note: "adjusted fit accepted for the run".to_string(),
                },
            )
            .expect("acceptance executes");
        let record = session.into_record();
        record.verify().expect("adjusted record verifies");
        let adjusted = run_pipeline(&PipelineInputs {
            donor,
            base,
            plan: record.plan().clone(),
            anchors: record.anchor_set().clone(),
            conformed: None,
            m2_reference: None,
            ceiling: None,
            units_per_metre: 1.0,
            correspondence: crate::gates::CorrespondenceProvenance::not_named(),
            refine: None,
        })
        .expect("adjusted pipeline run completes S2-S6");
        // The manifest's fit is the adjusted fit: LeftHand
        // sits where the hand put it, and the forearm
        // residual moved against the baseline's.
        let hand = adjusted
            .manifest
            .fit
            .joints
            .iter()
            .find(|joint| joint.name == "LeftHand")
            .expect("LeftHand in the adjusted fit");
        assert_eq!(hand.position, adjusted_position);
        assert!(hand.anchored);
        let residual = |output: &crate::pipeline::RunOutput| {
            output
                .manifest
                .fit
                .residuals
                .iter()
                .find(|row| row.joint == "LeftHand")
                .map(|row| row.residual_frac)
        };
        assert_ne!(
            residual(&adjusted),
            residual(&baseline),
            "the forearm residual is recomputed against the adjusted anchor"
        );
        assert_ne!(
            adjusted.manifest.export_sha256, baseline.manifest.export_sha256,
            "the adjusted fit exports a different figure than the code fit"
        );
    }
}
