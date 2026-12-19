//! The frozen dialogue document format (DESIGN §2, G1 surface).
//!
//! A dialogue document is the frozen form of one source graph:
//! nodes with stable IDs, typed kinds, and ports as explicit edges.
//! Node text is never carried inline: a `Say` node carries a
//! Localization key, and the language tables carry the strings (the
//! S5 discipline — keys are `dlg/<graph>/<node path id>`, preserving
//! the source graph name + node PathID identity the S5 manifests
//! key by).
//!
//! Serialization is canonical: nodes and edges are stored sorted by
//! ID / (from, port, to), so two imports of the same source produce
//! byte-identical documents (D-1397).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::vocabulary::{Effect, GateCondition};

/// Schema tag carried by every frozen document.
pub const SCHEMA: &str = "torogao-dialogue/1";

/// One frozen dialogue graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogueDocument {
    pub schema: String,
    /// Stable graph identity: the source graph name, disambiguated
    /// with `#<bundle prefix>` when the source carries the same
    /// graph name in more than one bundle.
    pub graph_id: String,
    /// The source graph name, exactly as censused.
    pub name: String,
    /// Node ID of the graph's start node.
    pub start: String,
    /// Nodes, sorted by `id`.
    pub nodes: Vec<Node>,
    /// Explicit port edges, sorted by (from, port, to).
    pub edges: Vec<Edge>,
}

/// One node of a frozen graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Stable node ID: `<graph_id>:<source PathID>`.
    pub id: String,
    /// The source node name (`m_Name`), preserved for review.
    pub name: String,
    pub kind: NodeKind,
}

/// The typed node kinds. `Say`/`Option`/`Gate`/`Effect`/`Jump` are
/// the DESIGN §2 kinds; `Flow` carries structural source nodes
/// (start markers, delays, character spawns, backgrounds, plain
/// pass-through nodes) with their source shape named in `flow` and
/// their salient source fields preserved in `params` — nothing in
/// the source population is silently dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum NodeKind {
    Say {
        /// Speaker character ID (may be empty for narration).
        speaker: String,
        /// Localization key for the node's text.
        text_key: String,
        /// Face set ID named by the source node, when any.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        face: String,
        /// Animation ID named by the source node, when any.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        ani: String,
    },
    Option {
        /// The player's choices, in source port order.
        options: Vec<OptionChoice>,
    },
    Gate {
        condition: GateCondition,
    },
    Effect {
        effect: Effect,
    },
    /// A jump to another graph, by graph name.
    Jump {
        target_graph: String,
    },
    Flow {
        /// The source node shape, named (e.g. `Delay`, `CreateChar`,
        /// `CheckData`, or `Refused:<HotCall>` for a named refusal).
        flow: String,
        /// Salient source fields, stringified, keys sorted.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        params: BTreeMap<String, String>,
    },
}

/// One player choice on an `Option` node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionChoice {
    /// Localization key naming the choice label.
    pub label_key: String,
    /// The fallback description text carried by the source node
    /// (`ListOptionTempDes`); used when the label key has no entry
    /// (the ChatHouseWife Evt1/Evt2/Evt3 disposition of record).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub temp_des: String,
}

/// One explicit port edge: leaving `from` through `port` arrives
/// at `to`. Port numbering follows the source convention recovered
/// from the hot-update decompile: a gate's condition-true exit is
/// port 0 and its condition-false exit is port -1 (the CCall
/// `NextPortID` values); every other node's ports are the source
/// Exit-connection indices 0, 1, 2, …
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub port: i32,
    pub to: String,
}

impl DialogueDocument {
    /// Canonical JSON bytes for this document.
    pub fn to_canonical_json(&self) -> String {
        serde_json::to_string(self).expect("dialogue document serializes")
    }

    /// Parse a frozen document from its canonical JSON.
    pub fn from_canonical_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// The node with the given ID, if present.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The target of the edge leaving `from` through `port`.
    pub fn edge_target(&self, from: &str, port: i32) -> Option<&str> {
        self.edges
            .iter()
            .find(|e| e.from == from && e.port == port)
            .map(|e| e.to.as_str())
    }

    /// The first edge (lowest port) leaving `from`, if any.
    pub fn first_edge_target(&self, from: &str) -> Option<&str> {
        self.edges
            .iter()
            .filter(|e| e.from == from)
            .min_by_key(|e| e.port)
            .map(|e| e.to.as_str())
    }
}

/// FNV-1a 64-bit hash of a byte string, as 16 lowercase hex digits.
/// Used for twin-run comparisons; not a cryptographic hash.
pub fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}
