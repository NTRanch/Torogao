//! torogao-hypnosis: the Hypnosis Master title shell over
//! `torogao-hypnosis-core`.
//!
//! S0 skeleton: the title crate carries no behaviour of its own;
//! it re-exports the framework-free core so surfaces and tests
//! address one name.

#![forbid(unsafe_code)]

pub mod import;

pub use torogao_hypnosis_core as core;

pub use torogao_hypnosis_core::SHELL_LINE;
