//! torogao-maji-iki: the Maji_Iki title shell over
//! `torogao-maji-iki-core`.
//!
//! S0 skeleton: the title crate carries no behaviour of its own;
//! it re-exports the framework-free core so surfaces and tests
//! address one name. The one module of its own is
//! [`body_lines`], the replay body-line grammar the title's
//! replay and autoplay binaries share (cure programme Lane E).

#![forbid(unsafe_code)]

pub mod body_lines;

pub use torogao_maji_iki_core as core;

pub use torogao_maji_iki_core::SHELL_LINE;
