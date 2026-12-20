//! Build-vs-census reconciliation surface (S3 gate, item 3).
//!
//! The ADAPT list of record is CENSUS.md's A1-A13. Each entry
//! names the build surface that carries it; the S3 gate test
//! asserts every surface exists and every censused count the
//! stage owns reconciles against the tables of record.
//!
//! The one REJECT-by-name item the gate checks is not named in
//! this module: the dead event-binding table (CENSUS X5) is
//! absent from the build's source by name, and the gate test —
//! which names it, as a gate must — scans the source trees for
//! it. Absence is a property of the shipped surface, not of the
//! test that verifies it.

/// One ADAPT system and the build surface carrying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdaptSystem {
    pub census_id: &'static str,
    pub name: &'static str,
    /// Module path inside `torogao-hypnosis-core` (or the fleet
    /// crate that carries it).
    pub surface: &'static str,
}

/// The 13 ADAPT systems of CENSUS.md, each with its build surface.
pub const ADAPT_SYSTEMS: [AdaptSystem; 13] = [
    AdaptSystem {
        census_id: "A1",
        name: "Node-graph dialogue system",
        surface: "torogao-dialogue",
    },
    AdaptSystem {
        census_id: "A2",
        name: "Hypnosis progression (CM system)",
        surface: "cm",
    },
    AdaptSystem {
        census_id: "A3",
        name: "Part-assembled characters",
        surface: "characters",
    },
    AdaptSystem {
        census_id: "A4",
        name: "SX triggering, in-dialogue animation",
        surface: "scenes",
    },
    AdaptSystem {
        census_id: "A5",
        name: "Timeline-directed SX scenes",
        surface: "scenes",
    },
    AdaptSystem {
        census_id: "A6",
        name: "Room / place / city navigation",
        surface: "navigation",
    },
    AdaptSystem {
        census_id: "A7",
        name: "Time / money / stamina economy loop",
        surface: "economy",
    },
    AdaptSystem {
        census_id: "A8",
        name: "Battle system",
        surface: "battle",
    },
    AdaptSystem {
        census_id: "A9",
        name: "JSON config-table data layer",
        surface: "data",
    },
    AdaptSystem {
        census_id: "A10",
        name: "Localization table",
        surface: "data",
    },
    AdaptSystem {
        census_id: "A11",
        name: "Audio library",
        surface: "audio",
    },
    AdaptSystem {
        census_id: "A12",
        name: "Save behaviour (estate format)",
        surface: "save",
    },
    AdaptSystem {
        census_id: "A13",
        name: "Achievement / task / keyword side-systems",
        surface: "side_systems",
    },
];

/// The declared asset population of the title's data tree:
/// every file the shipped build carries, by path relative to
/// the data root — one per line in `data-files.txt` (kept out
/// of the Rust sources so the S3 dead-table name scan over
/// `src/` stays clean). The census of record for the schisma
/// `asset-census-agree` / `assets-complete` checks (title
/// embedding, 2026-12-19): the on-disk enumeration must equal
/// this list exactly — nothing missing, nothing extra.
pub const DATA_FILES_TEXT: &str = include_str!("../data-files.txt");

/// The declared data-tree population as relative paths.
pub fn data_files() -> Vec<&'static str> {
    DATA_FILES_TEXT.lines().filter(|l| !l.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapt_list_is_a1_through_a13() {
        assert_eq!(ADAPT_SYSTEMS.len(), 13);
        for (i, sys) in ADAPT_SYSTEMS.iter().enumerate() {
            assert_eq!(sys.census_id, format!("A{}", i + 1));
        }
    }
}
