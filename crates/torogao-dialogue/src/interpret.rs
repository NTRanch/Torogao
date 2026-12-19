//! The deterministic dialogue interpreter.
//!
//! Walks a frozen graph from its start node and emits an ordered
//! trace of the nodes it visits and the effects/gates it fires.
//! Given the same document, the same gate oracle, and the same
//! option choices, the trace is identical on every run and every
//! target (D-1397): no clock, no RNG, no I/O. The walk is bounded
//! (`MAX_STEPS`) so a cyclic graph terminates with a `Truncated`
//! trace event instead of looping forever.

use serde::Serialize;

use crate::document::{DialogueDocument, NodeKind};
use crate::vocabulary::GateCondition;

/// Hard bound on interpreter steps per traversal.
pub const MAX_STEPS: usize = 10_000;

/// Answers gate conditions during a traversal. A title supplies
/// its own oracle over its game state; the interpreter itself is
/// state-free.
pub trait GateOracle {
    fn evaluate(&self, condition: &GateCondition) -> bool;
}

/// An oracle that answers every gate `false` (the -1 port).
pub struct DenyAll;
impl GateOracle for DenyAll {
    fn evaluate(&self, _condition: &GateCondition) -> bool {
        false
    }
}

/// An oracle that answers every gate `true` (the 0 port).
pub struct AllowAll;
impl GateOracle for AllowAll {
    fn evaluate(&self, _condition: &GateCondition) -> bool {
        true
    }
}

/// One event of an interpreter trace, in walk order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event")]
pub enum TraceEvent {
    Say {
        node: String,
        speaker: String,
        text_key: String,
    },
    Option {
        node: String,
        labels: Vec<String>,
        chosen: usize,
    },
    Gate {
        node: String,
        condition: String,
        result: bool,
    },
    Effect {
        node: String,
        effect: String,
    },
    Jump {
        node: String,
        target_graph: String,
    },
    Flow {
        node: String,
        flow: String,
    },
    /// The walk reached a node with no outgoing edge for the
    /// branch it took.
    End {
        node: String,
    },
    /// The walk hit `MAX_STEPS` (a cycle in the frozen graph).
    Truncated {
        node: String,
    },
}

/// Walk `doc` deterministically. `choices` supplies option indices
/// in the order options are met; when it runs out, index 0 is used.
pub fn traverse(
    doc: &DialogueDocument,
    oracle: &dyn GateOracle,
    choices: &[usize],
) -> Vec<TraceEvent> {
    let mut trace = Vec::new();
    let mut choices = choices.iter();
    let mut current: &str = &doc.start;
    for _ in 0..MAX_STEPS {
        let Some(node) = doc.node(current) else {
            trace.push(TraceEvent::End {
                node: current.to_string(),
            });
            return trace;
        };
        let next: Option<&str> = match &node.kind {
            NodeKind::Say {
                speaker, text_key, ..
            } => {
                trace.push(TraceEvent::Say {
                    node: node.id.clone(),
                    speaker: speaker.clone(),
                    text_key: text_key.clone(),
                });
                doc.first_edge_target(&node.id)
            }
            NodeKind::Option { options } => {
                let chosen = choices
                    .next()
                    .copied()
                    .unwrap_or(0)
                    .min(options.len().saturating_sub(1));
                trace.push(TraceEvent::Option {
                    node: node.id.clone(),
                    labels: options.iter().map(|o| o.label_key.clone()).collect(),
                    chosen,
                });
                doc.edge_target(&node.id, chosen as i32)
                    .or_else(|| doc.first_edge_target(&node.id))
            }
            NodeKind::Gate { condition } => {
                let result = oracle.evaluate(condition);
                trace.push(TraceEvent::Gate {
                    node: node.id.clone(),
                    condition: format!("{condition:?}"),
                    result,
                });
                let wanted = if result { 0 } else { -1 };
                doc.edge_target(&node.id, wanted)
            }
            NodeKind::Effect { effect } => {
                trace.push(TraceEvent::Effect {
                    node: node.id.clone(),
                    effect: format!("{effect:?}"),
                });
                doc.first_edge_target(&node.id)
            }
            NodeKind::Jump { target_graph } => {
                trace.push(TraceEvent::Jump {
                    node: node.id.clone(),
                    target_graph: target_graph.clone(),
                });
                // A jump leaves this graph; the walk ends here.
                None
            }
            NodeKind::Flow { flow, .. } => {
                trace.push(TraceEvent::Flow {
                    node: node.id.clone(),
                    flow: flow.clone(),
                });
                doc.first_edge_target(&node.id)
            }
        };
        match next {
            Some(target) => current = target,
            None => {
                trace.push(TraceEvent::End {
                    node: node.id.clone(),
                });
                return trace;
            }
        }
    }
    trace.push(TraceEvent::Truncated {
        node: current.to_string(),
    });
    trace
}

/// Canonical JSON of a trace, for hashing and comparison.
pub fn trace_canonical_json(trace: &[TraceEvent]) -> String {
    serde_json::to_string(trace).expect("trace serializes")
}
