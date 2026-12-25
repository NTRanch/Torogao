//! maji-iki-autoplay: the estate AutoPlay driver — a
//! file-driven deterministic test bot, **not** a player
//! feature (cure programme Lane E, work-e.md §3).
//!
//! The original's `AutoPlayInput` is the game's synthetic
//! hand, active only in a dev build or when
//! `.autoplay/autoplay_unlock.txt` exists beside the game;
//! this driver mirrors that activation exactly for a shipped
//! build (the dev-version branch has no estate counterpart):
//! without the unlock file it refuses by name and does
//! nothing. Active, it consumes `.autoplay/input.txt` lines
//! in the evidenced subset that maps onto the estate state —
//! the replay body-line grammar
//! ([`torogao_maji_iki::body_lines`]) plus the AutoPlay
//! stream's `WAIT <ticks>` frame-advance line — driving one
//! [`GameState`] deterministically, appending
//! `DET_CHECKSUM`-form lines (core `save0551` §2f) to
//! `.autoplay/event.log` every 10 applied inputs and once at
//! stream exhaustion, and printing the final state checksum
//! at the end. It terminates when the input stream is
//! exhausted.
//!
//! The `.autoplay/config.json` cheat surface (battle skips,
//! invincibility, speed multiplier, debug forcing) is
//! **named-exempt under the X5 dev-stack rejection** S4
//! already recorded: it is dev/QA configuration with no
//! play-layer semantics, and this driver does not read it.
//! Pointer ops, taps, screenshots, and language switches from
//! the original's stream vocabulary have no estate-state
//! mapping and are refused by name, never silently skipped.
//!
//! Usage: `maji-iki-autoplay <game-data-path>` — the
//! `.autoplay/` directory is that path's sibling, per core
//! `save0551::autoplay_dir`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_maji_iki::body_lines::parse_input_line;
use torogao_maji_iki_core::replay::{GameState, Input};
use torogao_maji_iki_core::save0551::{DetChecksumSample, autoplay_dir};
use torogao_maji_iki_core::time_loop::Edition;

/// The driver seed (the deterministic harness seed; the
/// AutoPlay stream carries no seed of its own).
const AUTOPLAY_SEED: u32 = 0xC0FFEE;
/// A `DET_CHECKSUM` sample is appended every this many
/// applied inputs (the original's 10-logic-frame cadence).
const SAMPLE_EVERY: usize = 10;

/// Whether AutoPlay is active for a `.autoplay/` directory:
/// the unlock file's presence, the original's `IsActive`
/// condition for a shipped build.
#[must_use]
pub fn autoplay_active(dir: &Path) -> bool {
    dir.join("autoplay_unlock.txt").is_file()
}

/// Parse an AutoPlay input stream: blank lines are skipped;
/// `WAIT <ticks>` is the stream's frame-advance line and maps
/// onto the estate battle tick; every other line is a replay
/// body line. Anything else is refused by name and line
/// number — the stream is a test instrument, so a line the
/// driver cannot map must fail the run, not be skipped.
pub fn parse_autoplay_stream(text: &str) -> Result<Vec<Input>, String> {
    let mut inputs = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let input = if let Some(rest) = line.strip_prefix("WAIT ") {
            let ticks = rest
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("line {}: WAIT ticks {rest:?} does not parse", index + 1))?;
            Input::BattleTicks(ticks)
        } else {
            parse_input_line(line).map_err(|e| format!("line {}: {e}", index + 1))?
        };
        inputs.push(input);
    }
    Ok(inputs)
}

/// One `DET_CHECKSUM` sample over the current state. The
/// fields the estate substrate carries are real (active
/// enemies, enemy HP sum, attack-wait sum, RNG state, loop
/// counter, acme count). Two fields have no substrate
/// counterpart and are carried at their neutral values, by
/// name: `player_pos` (the estate battle is positionless)
/// and `break_counter` (no break mechanic is modelled). The
/// enemy position hash runs the original's x31/+7 fold over
/// enemy HP in slot order — the substrate carries no
/// positions to fold.
#[must_use]
pub fn det_checksum_sample(state: &GameState) -> DetChecksumSample {
    let battle = state.battle();
    let mut active_enemies: i64 = 0;
    let mut sum_hp: i64 = 0;
    let mut sum_attack_wait: i64 = 0;
    let mut enemy_pos_hash: i64 = 0;
    for enemy in battle.enemies() {
        if enemy.active {
            active_enemies += 1;
        }
        sum_hp += enemy.hp;
        sum_attack_wait += i64::from(enemy.attack_wait);
        enemy_pos_hash = enemy_pos_hash * 31 + enemy.hp + 7;
    }
    DetChecksumSample {
        player_pos: (0.0, 0.0),
        active_enemies,
        enemy_pos_hash,
        sum_hp,
        sum_attack_wait,
        rng_state_raw: u64::from(state.rng_state_raw()),
        field_loop_counter: f64::from(state.time_loop().loop_counter),
        acme_exp: state.time_loop().career.acme_count_total,
        break_counter: 0,
    }
}

fn run(data_path: &str) -> Result<(usize, String, PathBuf), String> {
    let dir = autoplay_dir(Path::new(data_path));
    if !autoplay_active(&dir) {
        return Err(format!(
            "{} is absent; AutoPlay is inactive (the original's IsActive gate)",
            dir.join("autoplay_unlock.txt").display()
        ));
    }
    let input_path = dir.join("input.txt");
    let text = std::fs::read_to_string(&input_path)
        .map_err(|e| format!("read {}: {e}", input_path.display()))?;
    let inputs = parse_autoplay_stream(&text)?;
    let mut state = GameState::new(Edition::Paid, AUTOPLAY_SEED);
    let mut log = String::new();
    for (index, &input) in inputs.iter().enumerate() {
        state.apply(input);
        if (index + 1) % SAMPLE_EVERY == 0 {
            log.push_str(&det_checksum_sample(&state).to_line());
            log.push('\n');
        }
    }
    if inputs.len() % SAMPLE_EVERY != 0 || inputs.is_empty() {
        log.push_str(&det_checksum_sample(&state).to_line());
        log.push('\n');
    }
    let log_path = dir.join("event.log");
    let mut existing = if log_path.is_file() {
        std::fs::read_to_string(&log_path)
            .map_err(|e| format!("read {}: {e}", log_path.display()))?
    } else {
        String::new()
    };
    existing.push_str(&log);
    std::fs::write(&log_path, existing)
        .map_err(|e| format!("write {}: {e}", log_path.display()))?;
    Ok((inputs.len(), state.checksum_hex(), log_path))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 1 {
        eprintln!("usage: maji-iki-autoplay <game-data-path>");
        return ExitCode::from(2);
    }
    match run(&args[0]) {
        Ok((inputs, checksum, log_path)) => {
            println!(
                "maji-iki-autoplay: inputs={inputs} checksum={checksum} event_log={}",
                log_path.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("maji-iki-autoplay: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use torogao_maji_iki_core::replay::run_replay;

    #[test]
    fn the_stream_grammar_maps_wait_and_body_lines() {
        let inputs =
            parse_autoplay_stream("PHASE Home\nWAIT 25\n\nTICKS 5\nRNG 3\n").expect("parses");
        assert_eq!(
            inputs,
            vec![
                Input::SetPhase(torogao_maji_iki_core::phase::Phase::Home),
                Input::BattleTicks(25),
                Input::BattleTicks(5),
                Input::RngDraws(3),
            ]
        );
    }

    #[test]
    fn unmappable_lines_are_refused_by_name() {
        assert!(parse_autoplay_stream("TAP_FIELD 3\n").is_err());
        assert!(parse_autoplay_stream("WAIT soon\n").is_err());
        assert!(parse_autoplay_stream("PTR_ 10,20\n").is_err());
    }

    #[test]
    fn the_sample_is_deterministic_over_a_run() {
        let script = torogao_maji_iki_core::replay::canonical_script();
        let a = run_replay(Edition::Paid, AUTOPLAY_SEED, &script);
        let b = run_replay(Edition::Paid, AUTOPLAY_SEED, &script);
        assert_eq!(
            det_checksum_sample(&a).to_line(),
            det_checksum_sample(&b).to_line()
        );
        assert!(
            det_checksum_sample(&a)
                .to_line()
                .starts_with("DET_CHECKSUM ")
        );
    }

    #[test]
    fn activation_needs_the_unlock_file() {
        let base =
            std::env::temp_dir().join(format!("maji-iki-autoplay-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("mkdir");
        assert!(!autoplay_active(&base));
        std::fs::write(base.join("autoplay_unlock.txt"), "").expect("unlock");
        assert!(autoplay_active(&base));
        let _ = std::fs::remove_dir_all(&base);
    }
}
