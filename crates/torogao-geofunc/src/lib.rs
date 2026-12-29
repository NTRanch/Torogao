//! The GeoFunc programme host (DESIGN.md, `~/workspace/geofunc-adoption-20261208/`).
//!
//! The estate hosts the GeoFunc dialect (gf4, profile gf-1) the way it
//! hosts every adopted format: the vocabulary is a pinned data artefact
//! ([`registry`]), the static surface is owned in Rust ([`validate`],
//! [`params`], [`canon`]), and execution shells out to the publisher's own
//! pinned runtime (Blender 5.0.1 + geofunc 1.0.1) through the sandboxed
//! bridge ([`bridge`]). The geometry kernel is not ported; programmes stay
//! Python text. The crate is a bundled shared core: byte-identical copies
//! live in the torogao and lumen trees, and neither engine is a runtime
//! dependency of the other.

pub mod asset;
pub mod bridge;
pub mod canon;
pub mod corpus;
pub mod delaunay_2d;
pub mod examples;
pub mod export;
pub mod gnir;
pub mod merge_by_distance;
pub mod ledger;
pub mod loft;
pub mod mesh;
pub mod normals;
pub mod params;
pub mod partglb;
pub mod partcensus;
pub mod program;
pub mod registry;
pub mod spline;
pub mod validate;
pub mod words;
