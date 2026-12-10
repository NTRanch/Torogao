//! # lego — mesh-to-brick-grid conversion
//!
//! A clean-room estate adaptation of the tranche-2 #44 Lego
//! converter mechanism (goblenderrender), studied at name level in
//! `LEGO-CENSUS.md` and built under the rulings in `WALK-RULINGS.md`.
//! The mechanism, as censused and as implemented here:
//!
//! - **Occupancy grid.** Cell centres at integer multiples of the
//!   pitch `p = brick_size ⊙ resolution`, anchored at the source
//!   mesh's origin. A cell is occupied iff its centre is inside the
//!   mesh volume (even-odd ray rule). The fill is solid: the
//!   source's *Brick Layers* parameter, which drives the volume's
//!   interior band width in Blender, produces no hollowing at the
//!   shipped settings, so it is carried as a recorded parameter
//!   with no occupancy effect — occupancy as *observed*, not as
//!   named (the census's first caveat; see [`grid`]).
//! - **One brick.** Exactly one brick type — the 1×1 — instanced
//!   per occupied cell. No multi-brick fitting exists in the source
//!   and none is invented here. The brick geometry is a parameter
//!   of the mechanism; the estate's brick is authored parametrically
//!   from the censused dimensions ([`brick`]). The seller's brick
//!   mesh, demo castle, and texture are assets and do not carry over.
//! - **Colour.** Per-brick flat colour: the brick's UV is the
//!   source mesh's UV at the corner — of the surface triangle
//!   nearest the brick's centre — nearest that centre, and the
//!   source texture is sampled at that single UV for the whole
//!   brick. No palette quantisation. The census flagged the shipped
//!   scene's *active* colour branch as possibly broken (an unwired
//!   sample-position socket); this build measured the shipped scene
//!   directly and found both branches value-identical on all 11,498
//!   bricks — the unwired socket is fed by Blender's implicit
//!   position field, so the observed behaviour IS the per-centre
//!   rule above (the census's second caveat, resolved by measurement
//!   in LEGO.md).
//!
//! Dual surface: this crate is the code-precise surface (mesh +
//! parameters in, placement list out, byte-identical for identical
//! input); the by-hand surface is a Geometry Nodes group in the
//! estate's idiom that consumes the placement list (`consumer/`).
//!
//! Determinism: fixed-order `f64` arithmetic only, no hashing of
//! floats into results, no clocks, no randomness. Same mesh and
//! parameters → byte-identical placement list.

#![forbid(unsafe_code)]

pub mod brick;
pub mod colour;
pub mod format;
pub mod grid;
pub mod mesh;
pub mod obj;

pub use brick::{BrickDims, BrickError, brick_mesh};
pub use format::{FormatError, read_placements, write_placements};
pub use grid::{Conversion, ConversionReport, ConvertError, Params, Placement, convert};
pub use mesh::{ClosedAudit, Mesh, MeshError, MeshReport};
pub use obj::{ObjError, parse_obj};
