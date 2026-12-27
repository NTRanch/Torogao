//! Typed, named failures. Nothing in this crate panics on
//! document or runtime input: every refusal carries the
//! document kind and the offending name (Tiger Style —
//! explicit contracts, no hidden behaviour).

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Game3dError {
    /// JSON did not parse.
    Json { doc: String, msg: String },
    /// A required field is absent.
    MissingField { doc: String, field: String },
    /// A field outside the document's closed field set.
    UnknownField { doc: String, field: String },
    /// A field holds the wrong JSON shape.
    BadType {
        doc: String,
        field: String,
        want: String,
    },
    /// Wrong format token or kind.
    BadToken {
        doc: String,
        field: String,
        found: String,
    },
    /// A parse-time bound was exceeded (spec §1); the whole
    /// document is refused, never truncated.
    OverBound {
        doc: String,
        what: String,
        limit: usize,
        found: usize,
    },
    /// A string id over the 128-byte bound.
    IdTooLong { doc: String, id: String },
    /// The same id twice in one document scope.
    DuplicateId { doc: String, id: String },
    /// Unknown component type (closed set, spec §2).
    UnknownComponent { doc: String, found: String },
    /// Unknown staging verb (closed set, spec §5).
    UnknownVerb { doc: String, found: String },
    /// Unknown transition condition (closed sets, spec §3/§4).
    UnknownCondition { doc: String, found: String },
    /// A reference to an id that does not exist.
    MissingRef {
        doc: String,
        kind: String,
        id: String,
    },
    /// A clip document carrying an event track — the
    /// zero-events law (spec §3), refused at clip load.
    ClipEventsForbidden { source: String },
    /// A motion-clip parse/bind/eval failure, named through.
    Clip { source: String, msg: String },
    /// A savestate whose hash does not verify, or whose
    /// scene/entity ids do not match the loaded scene (§7).
    SaveRefused { msg: String },
    /// Render-bridge failure, named through.
    Render { msg: String },
}

impl fmt::Display for Game3dError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Game3dError::Json { doc, msg } => write!(f, "{doc}: JSON parse failed: {msg}"),
            Game3dError::MissingField { doc, field } => {
                write!(f, "{doc}: missing required field `{field}`")
            }
            Game3dError::UnknownField { doc, field } => {
                write!(f, "{doc}: unknown field `{field}` (field-strict document)")
            }
            Game3dError::BadType { doc, field, want } => {
                write!(f, "{doc}: field `{field}` must be {want}")
            }
            Game3dError::BadToken { doc, field, found } => {
                write!(f, "{doc}: field `{field}` has wrong token `{found}`")
            }
            Game3dError::OverBound {
                doc,
                what,
                limit,
                found,
            } => {
                write!(
                    f,
                    "{doc}: {what} count {found} exceeds bound {limit}; document refused whole"
                )
            }
            Game3dError::IdTooLong { doc, id } => {
                write!(f, "{doc}: id `{id}` exceeds the 128-byte id bound")
            }
            Game3dError::DuplicateId { doc, id } => write!(f, "{doc}: duplicate id `{id}`"),
            Game3dError::UnknownComponent { doc, found } => {
                write!(f, "{doc}: unknown component type `{found}` (closed set)")
            }
            Game3dError::UnknownVerb { doc, found } => {
                write!(f, "{doc}: unknown staging verb `{found}` (closed set)")
            }
            Game3dError::UnknownCondition { doc, found } => {
                write!(
                    f,
                    "{doc}: unknown transition condition `{found}` (closed set)"
                )
            }
            Game3dError::MissingRef { doc, kind, id } => {
                write!(f, "{doc}: {kind} reference `{id}` does not exist")
            }
            Game3dError::ClipEventsForbidden { source } => {
                write!(
                    f,
                    "clip `{source}` carries an event track; game3d/1 clips carry no events (hit timing lives in staging)"
                )
            }
            Game3dError::Clip { source, msg } => write!(f, "clip `{source}`: {msg}"),
            Game3dError::SaveRefused { msg } => write!(f, "savestate refused: {msg}"),
            Game3dError::Render { msg } => write!(f, "render bridge: {msg}"),
        }
    }
}

impl std::error::Error for Game3dError {}

pub type Result<T> = std::result::Result<T, Game3dError>;
