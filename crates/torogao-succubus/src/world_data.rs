//! World population data (C3): the original's extracted
//! spawn population, landed from the C3 census
//! (record: hatch ~/workspace/delilah-parity-20261224/
//! RECORD.md; extraction on primo in the parity seat's
//! census-c3/: tile-assets.json, tilemap-layout.json,
//! scene-graph.json, spawns.json, triggers.json —
//! validated EXACT against the census of record:
//! 13,879/13,879 Tile assets, 521,820 placed cells in
//! 498 Tilemaps, 170 Bring points).
//!
//! The original does not place enemy GameObjects: each
//! spawn is an `Enemy_<Class>_<NN>Bring` trigger point.
//! All 163 enemy points are in `spawns()` below, in the
//! build's area layout: area from the point's own area
//! root (Castle_Object / Forest_Object / Canyon_Object /
//! Wilderness_Object — Village, Shop and Lobby carry no
//! combat spawns in the original either), x normalized
//! within the area's own spawn-x extent onto the build's
//! 1,600 px area width.
//!
//! Prefab-class -> SEX_EXTRACT_ENEMY_TYPE mapping is
//! NAME-BASED (the census section-6 residual: the enum
//! parameter inside the prefab FSMs is a follow-up
//! mining pass, not yet run): SwordBoy / FemaleSoldier /
//! HolySoldier / SSoldier -> Soldier (family sum 32 =
//! the achievement threshold exactly, census-validated),
//! ElfAssassin / ElfDark / ElfMage / ElfWitch -> Elf,
//! OrcGuard / OrcShaman -> Orc, AxeGirl / Priestess /
//! Alraune / Mandragora -> Rookie, Minotaur / Werewolf
//! -> Elite, DemonKiller -> Demon.
//!
//! Platforms remain the estate set: the placed-tile
//! layout is extracted and on disk, but deriving
//! gameplay collision segments from the 68
//! collider-bearing Tilemaps is build-lane work the
//! census leaves open (its section 6) — named residual,
//! not silently claimed. Photo Spot / Witch / gate /
//! burnable placements are estate placements serving
//! the recovered mechanics (C8).

use torogao_succubus_core::EnemyClass;

use crate::game::AREA_W;

/// A one-way platform: top surface at `y` (pixels, smaller is
/// higher), spanning [x, x + w].
#[derive(Clone, Copy, Debug)]
pub struct Platform {
    pub x: f32,
    pub y: f32,
    pub w: f32,
}

/// A Rainbow Gate: blocks passage at `x` until the Rainbow
/// Gem is held (recovered item text).
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub x: f32,
}

/// A burnable obstacle: blocks passage at `x` while `hp > 0`;
/// Fan fireballs burn it down (recovered item text).
#[derive(Clone, Copy, Debug)]
pub struct Burnable {
    pub x: f32,
    pub hp: i64,
}

/// The extracted spawn population (C3 census,
/// census-c3/spawns.json): all 163 enemy Bring points
/// of the original. (area_index, class, x_offset),
/// with the prefab name each point carried.
pub fn spawns() -> Vec<(usize, EnemyClass, f32)> {
    use EnemyClass::*;
    vec![
        (0, Rookie, 4e+02),  // Priestess
        (0, Rookie, 4e+02),  // Priestess
        (0, Rookie, 5e+02),  // Priestess
        (0, Rookie, 6e+02),  // Priestess
        (0, Rookie, 6e+02),  // Priestess
        (0, Rookie, 7e+02),  // Priestess
        (0, Rookie, 7e+02),  // Priestess
        (0, Rookie, 1e+03),  // Priestess
        (0, Soldier, 1e+02), // SSoldier
        (0, Soldier, 2e+02), // FemaleSoldier
        (0, Soldier, 2e+02), // HolySoldier
        (0, Soldier, 2e+02), // FemaleSoldier
        (0, Soldier, 2e+02), // FemaleSoldier
        (0, Soldier, 3e+02), // FemaleSoldier
        (0, Soldier, 3e+02), // SSoldier
        (0, Soldier, 4e+02), // FemaleSoldier
        (0, Soldier, 4e+02), // SSoldier
        (0, Soldier, 4e+02), // FemaleSoldier
        (0, Soldier, 4e+02), // SSoldier
        (0, Soldier, 4e+02), // SSoldier
        (0, Soldier, 5e+02), // FemaleSoldier
        (0, Soldier, 5e+02), // SSoldier
        (0, Soldier, 5e+02), // SSoldier
        (0, Soldier, 5e+02), // FemaleSoldier
        (0, Soldier, 5e+02), // FemaleSoldier
        (0, Soldier, 6e+02), // FemaleSoldier
        (0, Soldier, 6e+02), // FemaleSoldier
        (0, Soldier, 6e+02), // HolySoldier
        (0, Soldier, 6e+02), // FemaleSoldier
        (0, Soldier, 6e+02), // FemaleSoldier
        (0, Soldier, 9e+02), // HolySoldier
        (0, Soldier, 1e+03), // FemaleSoldier
        (0, Soldier, 1e+03), // HolySoldier
        (0, Soldier, 1e+03), // FemaleSoldier
        (0, Soldier, 1e+03), // SSoldier
        (0, Soldier, 1e+03), // HolySoldier
        (0, Soldier, 1e+03), // HolySoldier
        (0, Soldier, 1e+03), // HolySoldier
        (0, Soldier, 1e+03), // FemaleSoldier
        (0, Soldier, 2e+03), // HolySoldier
        (1, Elf, 1e+02),     // ElfMage
        (1, Elf, 4e+02),     // ElfMage
        (1, Elf, 5e+02),     // ElfMage
        (1, Elf, 5e+02),     // ElfMage
        (1, Elf, 6e+02),     // ElfMage
        (1, Elf, 6e+02),     // ElfMage
        (1, Elf, 7e+02),     // ElfAssassin
        (1, Elf, 7e+02),     // ElfWitch
        (1, Elf, 7e+02),     // ElfWitch
        (1, Elf, 8e+02),     // ElfMage
        (1, Elf, 8e+02),     // ElfMage
        (1, Elf, 8e+02),     // ElfWitch
        (1, Elf, 9e+02),     // ElfAssassin
        (1, Elf, 9e+02),     // ElfWitch
        (1, Elf, 9e+02),     // ElfAssassin
        (1, Elf, 9e+02),     // ElfWitch
        (1, Elf, 9e+02),     // ElfAssassin
        (1, Elf, 1e+03),     // ElfWitch
        (1, Elf, 1e+03),     // ElfWitch
        (1, Elf, 1e+03),     // ElfAssassin
        (1, Elf, 1e+03),     // ElfMage
        (1, Elf, 1e+03),     // ElfAssassin
        (1, Elf, 1e+03),     // ElfWitch
        (1, Elf, 1e+03),     // ElfAssassin
        (1, Elf, 1e+03),     // ElfWitch
        (1, Elf, 1e+03),     // ElfAssassin
        (1, Elf, 1e+03),     // ElfWitch
        (1, Elf, 1e+03),     // ElfAssassin
        (1, Elf, 2e+03),     // ElfAssassin
        (1, Rookie, 6e+02),  // Alraune
        (1, Rookie, 7e+02),  // Alraune
        (1, Rookie, 7e+02),  // Alraune
        (1, Rookie, 8e+02),  // Alraune
        (1, Rookie, 1e+03),  // Alraune
        (1, Rookie, 1e+03),  // Alraune
        (1, Rookie, 1e+03),  // Alraune
        (2, Demon, 5e+02),   // DemonKiller
        (2, Demon, 5e+02),   // DemonKiller
        (2, Demon, 6e+02),   // DemonKiller
        (2, Demon, 7e+02),   // DemonKiller
        (2, Demon, 7e+02),   // DemonKiller
        (2, Demon, 8e+02),   // DemonKiller
        (2, Demon, 9e+02),   // DemonKiller
        (2, Demon, 1e+03),   // DemonKiller
        (2, Elf, 2e+02),     // ElfDark
        (2, Elf, 2e+02),     // ElfDark
        (2, Elf, 3e+02),     // ElfDark
        (2, Elf, 3e+02),     // ElfDark
        (2, Elf, 6e+02),     // ElfDark
        (2, Elf, 6e+02),     // ElfDark
        (2, Elf, 7e+02),     // ElfDark
        (2, Elf, 7e+02),     // ElfDark
        (2, Elite, 2e+02),   // Werewolf
        (2, Elite, 5e+02),   // Werewolf
        (2, Elite, 6e+02),   // Minotaur
        (2, Elite, 6e+02),   // Werewolf
        (2, Elite, 6e+02),   // Werewolf
        (2, Elite, 6e+02),   // Minotaur
        (2, Elite, 7e+02),   // Werewolf
        (2, Elite, 7e+02),   // Minotaur
        (2, Elite, 7e+02),   // Minotaur
        (2, Elite, 8e+02),   // Werewolf
        (2, Elite, 8e+02),   // Minotaur
        (2, Elite, 1e+03),   // Minotaur
        (2, Elite, 1e+03),   // Minotaur
        (2, Elite, 1e+03),   // Werewolf
        (2, Elite, 1e+03),   // Werewolf
        (2, Elite, 2e+03),   // Minotaur
        (2, Rookie, 1e+02),  // Mandragora
        (2, Rookie, 1e+02),  // Mandragora
        (2, Rookie, 2e+02),  // Mandragora
        (2, Rookie, 2e+02),  // Mandragora
        (2, Rookie, 5e+02),  // Mandragora
        (2, Rookie, 5e+02),  // Mandragora
        (2, Rookie, 7e+02),  // Mandragora
        (2, Rookie, 7e+02),  // Mandragora
        (4, Orc, 6e+02),     // OrcGuard
        (4, Orc, 6e+02),     // OrcShaman
        (4, Orc, 7e+02),     // OrcShaman
        (4, Orc, 8e+02),     // OrcGuard
        (4, Orc, 9e+02),     // OrcGuard
        (4, Orc, 9e+02),     // OrcShaman
        (4, Orc, 1e+03),     // OrcGuard
        (4, Orc, 1e+03),     // OrcShaman
        (4, Orc, 1e+03),     // OrcGuard
        (4, Orc, 1e+03),     // OrcShaman
        (4, Orc, 1e+03),     // OrcGuard
        (4, Orc, 1e+03),     // OrcShaman
        (4, Orc, 1e+03),     // OrcGuard
        (4, Orc, 1e+03),     // OrcShaman
        (4, Orc, 1e+03),     // OrcGuard
        (4, Orc, 1e+03),     // OrcShaman
        (4, Orc, 1e+03),     // OrcGuard
        (4, Orc, 2e+03),     // OrcShaman
        (4, Rookie, 2e+02),  // AxeGirl
        (4, Rookie, 9e+02),  // AxeGirl
        (4, Rookie, 1e+03),  // AxeGirl
        (4, Rookie, 1e+03),  // AxeGirl
        (4, Rookie, 1e+03),  // AxeGirl
        (4, Rookie, 1e+03),  // AxeGirl
        (4, Rookie, 1e+03),  // AxeGirl
        (4, Rookie, 1e+03),  // AxeGirl
        (4, Rookie, 1e+03),  // AxeGirl
        (4, Soldier, 1e+02), // SwordBoy
        (4, Soldier, 1e+02), // SwordBoy
        (4, Soldier, 2e+02), // SwordBoy
        (4, Soldier, 6e+02), // SwordBoy
        (4, Soldier, 6e+02), // SwordBoy
        (4, Soldier, 7e+02), // SwordBoy
        (4, Soldier, 8e+02), // SwordBoy
        (4, Soldier, 8e+02), // SwordBoy
        (4, Soldier, 8e+02), // SwordBoy
        (4, Soldier, 8e+02), // SwordBoy
        (4, Soldier, 9e+02), // SwordBoy
        (4, Soldier, 9e+02), // SwordBoy
        (4, Soldier, 9e+02), // SwordBoy
        (4, Soldier, 1e+03), // SwordBoy
        (4, Soldier, 1e+03), // SwordBoy
        (4, Soldier, 1e+03), // SwordBoy
        (4, Soldier, 1e+03), // SwordBoy
        (4, Soldier, 1e+03), // SwordBoy
        (4, Soldier, 1e+03), // SwordBoy
        (4, Soldier, 1e+03), // SwordBoy
    ]
}

/// The original's 7 boss Bring points (C3 census):
/// (name, area_index, x_offset). Provenance for the
/// chapter boss encounters — David, OberonVII and
/// Shalumi match the recovered boss BGM family;
/// BraveJohn and EvilJohn are extra encounters the
/// chapter structure does not stage (named).
pub const EXTRACTED_BOSSES: &[(&str, usize, f32)] = &[
    ("BraveJohn", 0, 8e+02),
    ("David", 1, 1e+03),
    ("David", 4, 1e+03),
    ("David", 2, 1e+02),
    ("EvilJohn", 2, 3e+02),
    ("OberonVII", 1, 1e+02),
    ("Shalumi", 4, 1e+03),
];

/// ESTATE platforms: two per area, exercising the recovered
/// variable-jump / drop-through mechanics.
pub fn platforms() -> Vec<Platform> {
    let mut out = Vec::new();
    for area in 0..7 {
        let base = area as f32 * AREA_W;
        out.push(Platform {
            x: base + 350.0,
            y: 460.0,
            w: 220.0,
        });
        out.push(Platform {
            x: base + 950.0,
            y: 380.0,
            w: 200.0,
        });
    }
    out
}

/// ESTATE gates: one Rainbow Gate in the Lobby (the Rainbow
/// Gem waits in the Shop, one area earlier).
pub fn gates() -> Vec<Gate> {
    vec![Gate {
        x: 6.0 * AREA_W + 1200.0,
    }]
}

/// ESTATE burnables: one thicket in the Forest, past the
/// Hand Fan pickup.
pub fn burnables() -> Vec<Burnable> {
    vec![Burnable {
        x: AREA_W + 1300.0,
        hp: 60,
    }]
}

/// Photo Spot x for an area (estate placement: one per area,
/// near its entrance).
pub fn photo_spot_x(area: usize) -> f32 {
    area as f32 * AREA_W + 120.0
}

/// The Witch's point in the Shop area (estate placement).
pub fn witch_x() -> f32 {
    5.0 * AREA_W + 800.0
}
