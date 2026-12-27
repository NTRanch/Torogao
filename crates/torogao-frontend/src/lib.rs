//! torogao-frontend: the reusable front-end for AUTH-G games
//! hosted by `torogao-runtime`, and the converter that authors
//! a hosted project from an ardor project directory.
//!
//! Two halves, one crate:
//!
//! - [`convert`] reads an ardor project's documents
//!   (`project.json`, `cast.json`, `graph.json`,
//!   `systems.json`, the group-25 sprite registry) and emits a
//!   torogao-author project through the ordinary verb pipeline
//!   — the ardor→engine link exercised by the G-T11 chain
//!   proof. Every place ardor's grammar cannot express what
//!   AUTH-G requires is either a documented convention or a
//!   named refusal in the conversion report; nothing is
//!   silently dropped or invented.
//! - The front-end proper ([`FrontEnd`]) is a host-side state
//!   machine over a [`torogao_runtime::Session`]: title menu,
//!   settings, save/load picker, and gallery, driven by the
//!   runtime [`torogao_runtime::Command`] vocabulary and
//!   producing a [`FrontView`] view model a shell renders.
//!   Menu navigation never ticks the core; only in-game inputs
//!   reach the session, so the Tier-1 hash chain records play,
//!   never browsing. Settings and unlock state are host state:
//!   settings persist beside the saves, gallery unlocks ride
//!   the save envelope's globals partition.
//!
//! Gallery unlock evaluation lives here, read-only, because
//! the interpreter keeps no gallery state: condition unlocks
//! are evaluated with the author's own
//! `torogao_author::game::expr::eval_condition` against the
//! hosted core's public state.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod convert;
pub mod frontend;
pub mod saves;
pub mod settings;

pub use frontend::{FrontEnd, FrontItem, FrontView};
pub use saves::SaveSlots;
pub use settings::{Settings, TextSpeed};
