//! The GT23 adoption gate: maji-iki's replay core behind
//! torogao-runtime's GameCore contract, proven by the
//! runtime's own conformance suite (`contract::check_core`)
//! over the core's canonical script (one Invoke per replay
//! input, one step per input — the same per-step sequence the
//! GT23 baseline harness drove through the bespoke path),
//! plus the adapter's verdict-level behaviour and the
//! identity proof: the hosted run's per-step state hashes and
//! final save bytes against the bespoke path's, step by step.

use torogao_maji_iki_core::host::{MajiCore, input_to_command};
use torogao_maji_iki_core::replay::{GameState, Input, canonical_script};
use torogao_maji_iki_core::time_loop::Edition;
use torogao_runtime::contract::check_core;
use torogao_runtime::{Command, GameCore, Hash, SaveBlob, Session, Verdict};

const SEED: u32 = 0xC0FFEE;

/// The Invoke command for one replay input (the adapter's
/// own grammar helper, so the gate drives the same mapping
/// the title's replay binary drives).
fn invoke(input: Input) -> Command {
    input_to_command(input)
}

fn corpus() -> Vec<Vec<Command>> {
    canonical_script()
        .iter()
        .map(|&input| vec![invoke(input)])
        .collect()
}

#[test]
fn maji_core_passes_the_runtime_conformance_suite() {
    let corpus = corpus();
    let report = check_core(&|| MajiCore::new(Edition::Paid, SEED), &corpus, 24);
    assert!(
        report.all_passed(),
        "conformance failures:\n{}",
        report.summary()
    );
}

#[test]
fn hosted_run_is_identical_to_the_bespoke_path() {
    // The bespoke path: GameState applied input by input (the
    // GT23 baseline harness's exact drive).
    let script = canonical_script();
    let mut bespoke = GameState::new(Edition::Paid, SEED);
    let mut bespoke_checksums = vec![bespoke.checksum_hex()];
    for &input in &script {
        bespoke.apply(input);
        bespoke_checksums.push(bespoke.checksum_hex());
    }
    // The hosted path: Session<MajiCore>, one Invoke per step.
    let mut session = Session::new(MajiCore::new(Edition::Paid, SEED));
    assert_eq!(
        session.genesis_hash(),
        &Hash::sha256(bespoke_checksums[0].as_bytes())
    );
    for (step, &input) in script.iter().enumerate() {
        let report = session.step(&[invoke(input)]);
        assert_eq!(report.verdicts, vec![Verdict::Applied], "step {}", step + 1);
        assert_eq!(
            session.chain().last(),
            Some(&Hash::sha256(bespoke_checksums[step + 1].as_bytes())),
            "step {}",
            step + 1
        );
    }
    // The final save bytes are the bespoke state's identity in
    // the adapter's blob form: same checksum line, same inputs.
    let core = session.core();
    let blob = core.save().unwrap();
    assert!(
        blob.as_str()
            .ends_with(&format!("checksum={}", bespoke.checksum_hex()))
    );
    // Twin run through the hosted path: identical chain.
    let mut twin = Session::new(MajiCore::new(Edition::Paid, SEED));
    for &input in &script {
        twin.step(&[invoke(input)]);
    }
    assert_eq!(twin.chain(), session.chain());
    assert_eq!(twin.core().save().unwrap(), blob);
}

#[test]
fn adapter_verdicts_are_named() {
    let mut core = MajiCore::new(Edition::Paid, SEED);
    let report = core.step(&[
        Command::Invoke {
            verb: "dance".to_string(),
            args: vec![],
        },
        Command::Invoke {
            verb: "set_phase".to_string(),
            args: vec![99],
        },
        Command::Invoke {
            verb: "advance_time".to_string(),
            args: vec![1, 2],
        },
        Command::Invoke {
            verb: "end_day".to_string(),
            args: vec![2],
        },
        Command::KeyPress {
            key: torogao_runtime::command::Key::Confirm,
        },
        Command::Advance,
    ]);
    assert!(matches!(report.verdicts[0], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[1], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[2], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[3], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[4], Verdict::Ignored { .. }));
    assert_eq!(report.verdicts[5], Verdict::Applied);
    assert_eq!(report.tick, 1);
    // Refusals changed nothing: the state is still genesis.
    assert_eq!(
        core.state_hash(),
        MajiCore::new(Edition::Paid, SEED).state_hash()
    );
    assert!(core.inputs().is_empty());
}

#[test]
fn blob_binds_edition_seed_and_load_is_transactional() {
    let mut core = MajiCore::new(Edition::Paid, SEED);
    core.step(&[invoke(Input::AdvanceTime(10))]);
    core.step(&[invoke(Input::EndDay {
        dream_scene_available: true,
    })]);
    let blob = core.save().unwrap();
    assert!(blob.as_str().starts_with("maji-host-save/1\ntick=2\n"));
    let hash_at_save = core.state_hash();
    core.step(&[invoke(Input::RngDraws(3))]);
    assert_ne!(core.state_hash(), hash_at_save);
    core.load(&blob).unwrap();
    assert_eq!(core.state_hash(), hash_at_save);
    assert_eq!(core.tick(), 2);
    // A blob from another seed is a conflict, and a corrupted
    // checksum is a divergence; neither mutates the core.
    let other = MajiCore::new(Edition::Paid, 7).save().unwrap();
    assert!(core.load(&other).is_err());
    let bad = SaveBlob(format!("{}x", blob.as_str()));
    assert!(core.load(&bad).is_err());
    assert_eq!(core.state_hash(), hash_at_save);
    assert_eq!(core.tick(), 2);
}
