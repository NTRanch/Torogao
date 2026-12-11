//! Estate L-system engine — grammar-driven generation,
//! adapted from the L-Systems v2 artefact (RUN2-14).
//!
//! The artefact of record is `lsystem_v2_basic.blend`
//! (Blender 5.0.2, by sagado; no licence recorded — the
//! estate's NO-LICENCE STANDARD applies): a Geometry Nodes
//! system whose 24 node trees implement an L-system — a
//! "Custom Rule" group that parallely rewrites a string from
//! an axiom under per-symbol rules, a "Clean String" group
//! that strips the rewriting-only symbols, and a 149-node
//! "LSystem Renderer" group that interprets the result with
//! an Euler turtle and emits a polyline. This module is an
//! original Rust re-implementation of that behaviour; the
//! .blend was read as the behavioural specification through
//! the estate census tooling and the artefact's own evaluated
//! output (the parity battery in `tests.rs`). No third-party
//! code was executed or copied.
//!
//! Home, and why: torogao-meshfit is the estate's mesh-op
//! layer — the run-2 adaptations land here as capability
//! modules (Bone Edit Snapper's operators, FillMesh's
//! `repair/`, Recursive Subdivision's generator). An L-system
//! engine is the same class of thing: a deterministic mesh
//! *generator* whose output is ordinary polyline/mesh data
//! for the pipeline. (torogao-gen is the image-generation
//! broker — model conditioning, not data-driven geometry —
//! and is not this module's home.)
//!
//! Feature scope is evidence-bound to what the censused
//! trees actually use:
//!
//! - Grammar: axiom + rules keyed by a single character,
//!   in the artefact's `X=replacement` textual form or as
//!   data. Parallel rewriting with the artefact's
//!   Max Str Length guard. (Context-sensitive or parametric
//!   productions appear nowhere in the artefact and are
//!   excluded.)
//! - Turtle alphabet: `F + - & ^ / \` `[` `]` `"` `_` `~`
//!   (see `turtle.rs`). The artefact's renderer matches no
//!   other symbol; in particular there is no `f` move or `|`
//!   turn in the censused trees, so both are no-ops here.
//! - Stochastic element: only the `~` random-angle operator,
//!   under the named seed contract in `rng.rs`. The
//!   artefact's grammar rewriting itself is deterministic;
//!   no censused preset uses `~`.
//! - The artefact's Show Text surface (the string rendered
//!   as text curves) is a display feature, not generation,
//!   and is excluded.

pub mod expand;
pub mod grammar;
pub mod turtle;

mod rng;

#[cfg(test)]
mod tests;

use std::fmt;

pub use expand::{ExpandLimits, Expansion, MAX_ITERATIONS, clean, expand};
pub use grammar::Grammar;
pub use turtle::{Polyline, TurtleParams, interpret};

/// Everything one generation produces: the expansion (all
/// intermediate strings), the cleaned final string the
/// turtle consumed, and the drawn polyline.
#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    /// The full expansion record.
    pub expansion: Expansion,
    /// The final string after `clean` — the turtle's input.
    pub cleaned: String,
    /// The drawn polyline.
    pub polyline: Polyline,
}

/// Run the whole pipeline: expand the grammar, clean the
/// final string, interpret it with the turtle.
///
/// `params.iterations` must equal `iterations` for the
/// Scale Length by Iter chain to mean what it means in the
/// artefact; `generate` sets it from `iterations` itself so
/// the two can never disagree.
pub fn generate(
    grammar: &Grammar,
    iterations: u32,
    limits: ExpandLimits,
    mut params: TurtleParams,
) -> Result<Generated, LSystemError> {
    params.iterations = iterations;
    let expansion = expand(grammar, iterations, limits)?;
    let cleaned = clean(expansion.final_string());
    let polyline = interpret(&cleaned, &params)?;
    Ok(Generated {
        expansion,
        cleaned,
        polyline,
    })
}

/// One of the artefact's four censused preset grammars, by
/// the name its preset bundle carries. The grammars and
/// angle vectors are transcribed from the preset bundles in
/// the artefact (Combine Bundle node defaults, read through
/// the estate census tooling) — data, not code.
pub fn preset(name: &str) -> Option<(Grammar, TurtleParams)> {
    let mut params = TurtleParams::artefact_default();
    let (axiom, rules, angle_add): (&str, &[(char, &str)], [f32; 3]) = match name {
        "Dragon Curve" => ("FX", &[('X', "X+YF+"), ('Y', "-FX-Y")], [0.0, 90.0, 0.0]),
        "Sierpinski Gasket" => (
            "FY",
            &[('X', "FYF+FXF+FYF"), ('Y', "FXF-FYF-FXF")],
            [0.0, 120.0, 0.0],
        ),
        "2D Plant 01" => (
            "X",
            &[('X', "F+[[X]-X]-F[-FX]+X"), ('F', "FF")],
            [0.0, 33.0, 0.0],
        ),
        "Bush" => (
            "FFFA",
            &[('A', "\"[&FFFA]////[&FFFA]///[&FFFA]")],
            [14.9, 13.5, 26.1],
        ),
        _ => return None,
    };
    params.angle_add_deg = angle_add;
    Grammar::new(axiom, rules)
        .ok()
        .map(|grammar| (grammar, params))
}

/// Failures of the L-system engine. Every variant is an
/// input or bound refusal; the engine has no I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LSystemError {
    /// The axiom exceeded the grammar size bound.
    AxiomTooLong {
        /// Axiom length in bytes.
        bytes: usize,
    },
    /// More rules than the grammar bound allows.
    TooManyRules {
        /// Rule count given.
        count: usize,
    },
    /// A replacement string exceeded the per-rule bound.
    ReplacementTooLong {
        /// The rule's predecessor character.
        predecessor: char,
        /// Replacement length in bytes.
        bytes: usize,
    },
    /// Two rules for the same predecessor character.
    DuplicateRule {
        /// The duplicated predecessor character.
        predecessor: char,
    },
    /// A textual rule with no `=` separator.
    RuleMissingEquals {
        /// Index of the offending rule string.
        index: usize,
    },
    /// A textual rule whose predecessor is not exactly one
    /// character.
    RulePredecessorNotSingleChar {
        /// Index of the offending rule string.
        index: usize,
    },
    /// More expansion iterations than the engine's ceiling.
    TooManyIterations {
        /// Iterations requested.
        requested: u32,
    },
    /// A `]` with no matching `[` on the stack.
    UnbalancedPop,
    /// Bracket nesting beyond the stack bound.
    StackTooDeep {
        /// The stack depth bound.
        limit: usize,
    },
    /// Drawn segments beyond the output bound.
    TooManySegments {
        /// The segment bound.
        limit: usize,
    },
}

impl fmt::Display for LSystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AxiomTooLong { bytes } => {
                write!(f, "axiom too long: {bytes} bytes")
            }
            Self::TooManyRules { count } => {
                write!(f, "too many rules: {count}")
            }
            Self::ReplacementTooLong { predecessor, bytes } => {
                write!(f, "replacement for {predecessor:?} too long: {bytes} bytes")
            }
            Self::DuplicateRule { predecessor } => {
                write!(f, "duplicate rule for {predecessor:?}")
            }
            Self::RuleMissingEquals { index } => {
                write!(f, "rule {index} has no '=' separator")
            }
            Self::RulePredecessorNotSingleChar { index } => {
                write!(f, "rule {index} predecessor is not a single character")
            }
            Self::TooManyIterations { requested } => {
                write!(f, "too many iterations requested: {requested}")
            }
            Self::UnbalancedPop => {
                write!(f, "']' with an empty turtle stack")
            }
            Self::StackTooDeep { limit } => {
                write!(f, "turtle stack deeper than {limit}")
            }
            Self::TooManySegments { limit } => {
                write!(f, "more than {limit} drawn segments")
            }
        }
    }
}

impl std::error::Error for LSystemError {}
