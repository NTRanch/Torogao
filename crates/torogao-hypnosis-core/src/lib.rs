//! torogao-hypnosis-core: the framework-free core of the
//! clean-room Hypnosis Master build.
//!
//! Clean-room provenance: behaviour is specified by the estate's
//! own extraction and adaptation records for Hypnosis Master
//! (programme home: hypnosis-master-build-20261219); no
//! studied-game assets, text, or code appear in this crate. One
//! framework-free core holds the game logic; each target surface
//! stays thin (estate cross-target discipline).

#![forbid(unsafe_code)]

pub mod audio;
pub mod battle;
mod battle_data;
pub mod census;
pub mod characters;
pub mod cm;
pub mod data;
pub mod dialogue;
pub mod economy;
pub mod navigation;
pub mod playthrough;
#[cfg(feature = "prove")]
pub mod prove;
pub mod replay;
pub mod rng;
pub mod save;
pub mod scenes;
mod scenes_data;
pub mod side_systems;

/// The fixed shell line the S0 smoke binary prints. Deterministic
/// by construction: a constant, with no clock, RNG, or I/O input.
pub const SHELL_LINE: &str = "hypnosis-smoke: shell=true stage=S0 core=torogao-hypnosis-core";

#[cfg(test)]
mod tests {
    use super::SHELL_LINE;

    #[test]
    fn shell_line_is_the_fixed_s0_line() {
        assert_eq!(
            SHELL_LINE,
            "hypnosis-smoke: shell=true stage=S0 core=torogao-hypnosis-core"
        );
    }
}
