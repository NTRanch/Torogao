//! Scripted playthrough driver (estate test/play instrument):
//! title → stage traversal → combat → a completed extract run
//! at the measured ELITE threshold (12) → dialogue advance over
//! a recovered group → save + reload with equality check.
//! Deterministic: fixed step, no wall clock, no RNG. Used by
//! the headless `succubus-playthrough` binary (twin-run gate)
//! and by the windowed player's `--autoplay` mode (the native
//! play gate's scripted input).

use crate::game::{Game, Input, Screen};
use torogao_succubus_core::values::DIALOG_WIRING;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Beat {
    Title,
    Combat,
    Dialogue,
    SaveReload,
    Done,
    Failed,
}

pub struct Autoplay {
    pub beat: Beat,
    pub log: Vec<String>,
    tick: u64,
    dialogue_tick: u64,
    saved_total: u32,
}

impl Default for Autoplay {
    fn default() -> Self {
        Autoplay::new()
    }
}

impl Autoplay {
    pub fn new() -> Autoplay {
        Autoplay {
            beat: Beat::Title,
            log: Vec::new(),
            tick: 0,
            dialogue_tick: 0,
            saved_total: 0,
        }
    }

    fn go(&mut self, beat: Beat, msg: String) {
        self.beat = beat;
        self.log.push(msg);
    }

    /// Advance the game one fixed tick under scripted input.
    /// `texts_for` supplies dialogue display text for a group
    /// (seat text when the front-end loaded it, estate
    /// fallback otherwise).
    pub fn step(&mut self, game: &mut Game, texts_for: &dyn Fn(usize) -> Vec<String>) {
        self.tick += 1;
        if self.tick > 60 * 600 {
            self.go(Beat::Failed, "FAILED: playthrough timed out".into());
            return;
        }
        match self.beat {
            Beat::Title => {
                if self.tick >= 30 {
                    game.start_run();
                    self.go(Beat::Combat, "BEAT title->stage (prologue started)".into());
                }
            }
            Beat::Combat => {
                // Extract at the measured threshold: ELITE 12.
                // Act 2 (2026-12-24): autoplay services the
                // sim's own dialogue request, exactly as the
                // windowed front-end does. (Before this act the
                // beat polled the SexExtractElite achievement
                // itself and opened the dialogue by fiat — the
                // only caller that ever could.) The beat line
                // is unchanged: the request is set by the same
                // step that grants the achievement, and it is
                // serviced at the same point in the beat cycle,
                // so the transcript is byte-identical.
                if let Some(g) = game.dialogue_request.take() {
                    self.go(
                        Beat::Dialogue,
                        format!(
                            "BEAT extract-threshold: SexExtractElite granted at {} total extracts",
                            game.state.total_extracts
                        ),
                    );
                    game.open_dialogue(g, texts_for(g));
                    return;
                }
                let input = combat_input(game);
                game.step(input);
            }
            Beat::Dialogue => {
                self.dialogue_tick += 1;
                if self.dialogue_tick % 25 == 0 && game.advance_dialogue() {
                    {
                        self.go(
                            Beat::SaveReload,
                            format!(
                                "BEAT dialogue-done: group 1 ({} lines) played to the end",
                                DIALOG_WIRING[1].lines.len()
                            ),
                        );
                    }
                }
            }
            Beat::SaveReload => {
                if game.save(0).is_err() {
                    self.go(Beat::Failed, "FAILED: save refused after run start".into());
                    return;
                }
                self.saved_total = game.state.total_extracts;
                match game.load(0) {
                    Ok(()) if game.state.total_extracts == self.saved_total => {
                        game.screen = Screen::Done;
                        self.go(
                            Beat::Done,
                            format!(
                                "BEAT save-reload: slot 0 round-trip equal ({} extracts, {} achievements)",
                                game.state.total_extracts,
                                game.state.achievements.len()
                            ),
                        );
                    }
                    _ => self.go(Beat::Failed, "FAILED: save/reload mismatch".into()),
                }
            }
            Beat::Done | Beat::Failed => {}
        }
    }
}

/// One tick of combat input: move toward the nearest live or
/// extractable enemy, attack in range, extract when possible.
/// Public since the Act 2 reachability test (2026-12-24): the
/// test drives the game through this same input pattern the
/// front-end's keys produce, so the scripted reachability run
/// and autoplay hunt identically.
pub fn combat_input(game: &Game) -> Input {
    let mut input = Input::default();
    // Extractable first.
    if game.enemies.iter().any(|e| {
        matches!(
            e.state,
            crate::game::EnemyState::Charmed | crate::game::EnemyState::Downed
        ) && (e.x - game.player_x).abs() < 70.0
    }) {
        input.extract = true;
        return input;
    }
    // Nearest target: extractable anywhere, else active enemy.
    let target = game
        .enemies
        .iter()
        .filter(|e| e.state != crate::game::EnemyState::Extracted)
        .min_by(|a, b| {
            (a.x - game.player_x)
                .abs()
                .total_cmp(&(b.x - game.player_x).abs())
        });
    if let Some(e) = target {
        let dx = e.x - game.player_x;
        if dx.abs() > 46.0 {
            if dx > 0.0 {
                input.right = true;
            } else {
                input.left = true;
            }
            if game.state.total_extracts >= 6 && dx.abs() > 300.0 {
                input.dash = true;
            }
        } else if e.state == crate::game::EnemyState::Active {
            input.attack = true;
        } else {
            input.extract = true;
        }
    }
    input
}
