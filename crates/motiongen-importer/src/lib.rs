#![forbid(unsafe_code)]
//! MotionGen action-JSON importer: `avl.motion.v1` action files
//! to torogao-motion-clip/2 joint clips.
//!
//! Written against the censused contract only
//! (`COSPLAY-CENSUS-20261209.md` is the source of record); the
//! MotionGen product stays reference-only and its cloud service
//! is never contacted — no uploads, no account, no network. The
//! importer is zero-dependency and deterministic: the same input
//! bytes and clip name always produce a byte-identical frozen
//! clip.
//!
//! The one contract trap worth knowing before anything else: the
//! track named `world` carries LOCAL (parent-relative) rotations,
//! not world rotations. See `motion` for the full account.

pub mod djson;
pub mod emit;
pub mod fk;
pub mod motion;
pub mod sha256;
