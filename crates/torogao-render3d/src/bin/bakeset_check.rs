//! Standalone C-3 conformance check: validates the
//! estate-authored fixture character material set
//! against the bake-set spec (`torogao_render3d::bakeset`)
//! and proves the check itself with two planted faults
//! in the same run — a dropped slot, which the report
//! must name, and a swapped control-channel assignment,
//! which the report must flag by channel letter. A clean
//! result without its controls is unverified, so the
//! runner exits nonzero unless all three expectations
//! hold:
//!
//!   1. the fixture set conforms, complete;
//!   2. the dropped-slot control is named (and the set
//!      still conforms — slots are optional-with-default);
//!   3. the swapped-channel control is flagged on both
//!      letters.
//!
//! Usage: render3d-bakeset-check

use std::process::ExitCode;

use torogao_render3d::bakeset::{
    BakeSlot, ColourSet, ConformanceProblem, check_character_set, fixture_character_set,
};

fn slot_names(slots: &[BakeSlot]) -> Vec<&'static str> {
    slots.iter().map(|s| s.name()).collect()
}

fn run() -> Result<(), String> {
    let (set, assignment, rows) = fixture_character_set();

    // 1. The fixture set itself: conforming, complete.
    let report = check_character_set(&set, &assignment, ColourSet::Color1, Some(&rows), true);
    println!(
        "fixture: conforming={} missing={:?} substituted={:?} problems={:?}",
        report.conforming(),
        slot_names(&report.missing),
        slot_names(&report.substituted),
        report.problems,
    );
    if !report.conforming() || !report.missing.is_empty() {
        return Err("fixture set does not conform complete".to_string());
    }

    // 2. Planted control: drop the gloss mask. The
    // report must name the slot in both lists, and the
    // set must still conform.
    let (mut dropped, assignment, rows) = fixture_character_set();
    dropped.gloss_mask = None;
    let report = check_character_set(&dropped, &assignment, ColourSet::Color1, Some(&rows), true);
    println!(
        "control drop gloss_mask: missing={:?} substituted={:?} conforming={}",
        slot_names(&report.missing),
        slot_names(&report.substituted),
        report.conforming(),
    );
    if report.missing != vec![BakeSlot::GlossMask]
        || report.substituted != vec![BakeSlot::GlossMask]
        || !report.conforming()
    {
        return Err("dropped-slot control was not named as expected".to_string());
    }

    // 3. Planted control: swap the R and G channel
    // functions. Both letters must be flagged.
    let (set, mut swapped, rows) = fixture_character_set();
    swapped.channels.swap(0, 1);
    let report = check_character_set(&set, &swapped, ColourSet::Color1, Some(&rows), true);
    let flagged: Vec<&str> = report
        .problems
        .iter()
        .filter_map(|p| match p {
            ConformanceProblem::ChannelMisassigned { channel, .. } => Some(*channel),
            _ => None,
        })
        .collect();
    println!("control swap R/G: flagged={flagged:?}");
    if flagged != vec!["R", "G"] {
        return Err("swapped-channel control was not flagged as expected".to_string());
    }

    println!("bakeset-check: PASS (fixture conforms; both planted controls caught)");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bakeset-check: FAIL: {e}");
            ExitCode::FAILURE
        }
    }
}
