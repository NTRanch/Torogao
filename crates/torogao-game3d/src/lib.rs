//! torogao-game3d — the `game3d/1` game layer (G-T2).
//!
//! The layer between torogao-render3d and a 3D game: scene
//! documents with a closed component set, data behaviour
//! profiles, phase-segment skeletal animation over
//! torogao-motion-clip, staging timelines (hit timing lives
//! in staging data — clips carry no events, enforced at clip
//! load), kinematic collision, a game camera, and savestates
//! whose per-tick SHA-256 hash chain is the determinism
//! contract. The spec is the shared c6 schema `game3d-1.md`;
//! this crate is torogao's implementation of it, including
//! the §10 addendum's `hitstop` time control (freeze
//! windows over animation + staging advance, carried in
//! savestates).
//!
//! Simulation is a pure function of (scene, documents, input
//! log): f64 math, sorted-key iteration, a fixed seven-step
//! tick order (spec §6), no wall clock, no randomness.

#![forbid(unsafe_code)]

pub mod anim;
pub mod camera;
pub mod collision;
pub mod error;
pub mod grade;
pub mod render;
pub mod save;
pub mod spec;
pub mod staging;
pub mod world;

pub use error::Game3dError;
pub use grade::GradeSpec;
pub use spec::{
    AnimDoc, CameraSpec, Component, Entity, FlagVal, Geometry, Input, Material, MaterialToon,
    Piece, ProfileDoc, Savestate, Scene, Shape, StagingDoc, Transform,
};
pub use world::{Event, World};
