//! torogao-maji-iki-core: the framework-free core of the
//! clean-room Maji_Iki build.
//!
//! Clean-room provenance: behaviour is specified by the estate's
//! own extraction and adaptation records for Maji_Iki (programme
//! home: maji-iki-build-20261219); no studied-game assets, text,
//! or code appear in this crate. One framework-free core holds
//! the game logic; each target surface stays thin (estate
//! cross-target discipline).

#![forbid(unsafe_code)]

pub mod audio;
pub mod battle;
pub mod campaign;
pub mod campaign_host;
pub mod characters;
pub mod config0551;
pub mod data;
pub mod delta0551;
pub mod formats0551;
pub mod harness0551;
pub mod host;
pub mod mesh_catalog;
pub mod mesh_parts;
pub mod nrbf0551;
pub mod part_rig;
pub mod phase;
pub mod presentation;
#[cfg(feature = "prove")]
pub mod prove;
pub mod replay;
pub mod rng;
pub mod save;
pub mod save0551;
pub mod scene_graph;
pub mod share0551;
pub mod sprite_records;
pub mod stills;
pub mod time_loop;
pub mod version;
pub mod walk0551;

/// The fixed shell line the S0 smoke binary prints. Deterministic
/// by construction: a constant, with no clock, RNG, or I/O input.
pub const SHELL_LINE: &str = "maji-iki-smoke: shell=true stage=S0 core=torogao-maji-iki-core";

#[cfg(test)]
mod tests {
    use super::SHELL_LINE;

    #[test]
    fn shell_line_is_the_fixed_s0_line() {
        assert_eq!(
            SHELL_LINE,
            "maji-iki-smoke: shell=true stage=S0 core=torogao-maji-iki-core"
        );
    }
}
