//! The graph crate's typed error: every refusal names
//! its class (io, parse, lint, registry, generation) so
//! a caller can tell a malformed graph from a missing
//! artefact from a failed run without string matching.

use std::fmt;

/// The crate result alias.
pub type Result<T> = std::result::Result<T, GraphError>;

/// One failure of a graph parse, lint, registry, or
/// execution operation.
#[derive(Debug)]
pub enum GraphError {
    /// A filesystem read or write failed.
    Io {
        /// What was being read or written.
        what: String,
        /// The underlying io error, rendered.
        detail: String,
    },
    /// A graph or manifest document did not parse, or
    /// parsed into the wrong shape.
    Parse {
        /// What was being parsed.
        what: String,
        /// The parse failure, rendered.
        detail: String,
    },
    /// A graph parsed but is refused: unknown class,
    /// dangling link, bad slot, unregistered name, or a
    /// value outside a named bound.
    Lint {
        /// The node id at fault, when one node is at
        /// fault (empty for whole-graph faults).
        node: String,
        /// The refusal, stated plainly.
        detail: String,
    },
    /// The registry refused: a manifest is malformed, an
    /// artefact is missing, or a hash does not verify.
    Registry {
        /// The artefact id at fault, when one is.
        artefact: String,
        /// The refusal, stated plainly.
        detail: String,
    },
    /// The generation core failed.
    Gen(torogao_gen::GenError),
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { what, detail } => write!(f, "graph io ({what}): {detail}"),
            Self::Parse { what, detail } => write!(f, "graph parse ({what}): {detail}"),
            Self::Lint { node, detail } => {
                if node.is_empty() {
                    write!(f, "graph lint: {detail}")
                } else {
                    write!(f, "graph lint (node {node}): {detail}")
                }
            }
            Self::Registry { artefact, detail } => {
                if artefact.is_empty() {
                    write!(f, "registry: {detail}")
                } else {
                    write!(f, "registry (artefact {artefact}): {detail}")
                }
            }
            Self::Gen(e) => write!(f, "generation: {e}"),
        }
    }
}

impl std::error::Error for GraphError {}

impl From<torogao_gen::GenError> for GraphError {
    fn from(e: torogao_gen::GenError) -> Self {
        Self::Gen(e)
    }
}

impl From<candle_core::Error> for GraphError {
    fn from(e: candle_core::Error) -> Self {
        Self::Gen(torogao_gen::GenError::from(e))
    }
}

/// Build an io error for a failed read or write of
/// `what`.
pub fn io_err(what: &str, e: &std::io::Error) -> GraphError {
    GraphError::Io {
        what: what.to_string(),
        detail: e.to_string(),
    }
}

/// Build a lint error at one node.
pub fn lint(node: &str, detail: impl Into<String>) -> GraphError {
    GraphError::Lint {
        node: node.to_string(),
        detail: detail.into(),
    }
}
