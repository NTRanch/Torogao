//! Typed failures for scene validation and transfer.
//!
//! Invalid scene data (dangling references, broken parent/child
//! links, counts past a named limit) is an expected failure and is
//! returned as a [`TransferError`]; it is never an assertion. Only a
//! violated internal invariant of this crate itself may panic.

use std::fmt;

/// A validation or transfer failure with bounded context.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TransferError {
    /// A node index used somewhere does not exist in the scene.
    NodeIndexOutOfRange {
        /// The offending node index.
        node: usize,
        /// The scene's node count at validation time.
        node_count: usize,
    },
    /// A mesh index does not exist in the asset library.
    MeshIndexOutOfRange {
        /// The offending mesh index.
        mesh: usize,
        /// The library's mesh count at validation time.
        mesh_count: usize,
    },
    /// A controller index does not exist in the asset library.
    ControllerIndexOutOfRange {
        /// The offending controller index.
        controller: usize,
        /// The library's controller count at validation time.
        controller_count: usize,
    },
    /// A clip index does not exist in the asset library.
    ClipIndexOutOfRange {
        /// The offending clip index.
        clip: usize,
        /// The library's clip count at validation time.
        clip_count: usize,
    },
    /// A node's parent does not precede it in the arena. The arena
    /// invariant (parents before children) is what keeps every
    /// traversal in this crate iterative and bounded.
    ParentNotBeforeChild {
        /// The child node.
        node: usize,
        /// Its recorded parent.
        parent: usize,
    },
    /// A parent/child link pair disagrees: the parent does not list
    /// the child, or a listed child's parent points elsewhere.
    ChildParentMismatch {
        /// The parent node.
        parent: usize,
        /// The child node.
        child: usize,
    },
    /// Node 0 is not the root (it has a parent, or another node also
    /// claims to be parentless).
    RootShapeInvalid {
        /// The node whose shape is wrong.
        node: usize,
    },
    /// A count exceeded one of the named limits in [`crate::model`].
    LimitExceeded {
        /// The limit's name (a `*_MAX` constant in `model`).
        limit: &'static str,
        /// The observed value.
        value: usize,
        /// The limit's bound.
        max: usize,
    },
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransferError::NodeIndexOutOfRange { node, node_count } => {
                write!(
                    f,
                    "node index {node} out of range (scene has {node_count} nodes)"
                )
            }
            TransferError::MeshIndexOutOfRange { mesh, mesh_count } => {
                write!(
                    f,
                    "mesh index {mesh} out of range (library has {mesh_count} meshes)"
                )
            }
            TransferError::ControllerIndexOutOfRange {
                controller,
                controller_count,
            } => {
                write!(
                    f,
                    "controller index {controller} out of range (library has {controller_count})"
                )
            }
            TransferError::ClipIndexOutOfRange { clip, clip_count } => {
                write!(
                    f,
                    "clip index {clip} out of range (library has {clip_count} clips)"
                )
            }
            TransferError::ParentNotBeforeChild { node, parent } => {
                write!(
                    f,
                    "node {node} has parent {parent} that does not precede it"
                )
            }
            TransferError::ChildParentMismatch { parent, child } => {
                write!(
                    f,
                    "parent/child link mismatch between node {parent} and node {child}"
                )
            }
            TransferError::RootShapeInvalid { node } => {
                write!(
                    f,
                    "node {node} breaks the single-root shape (node 0 is the root)"
                )
            }
            TransferError::LimitExceeded { limit, value, max } => {
                write!(f, "limit {limit} exceeded: {value} > {max}")
            }
        }
    }
}

impl std::error::Error for TransferError {}
