//! Scripted playthrough driver (estate test/play instrument):
//! title → the full five-chapter campaign (story beats, boss
//! encounters, combat with kiting and pod heals, Photo Spot
//! rests) → save + reload with equality check. Deterministic:
//! fixed step, no wall clock, no RNG. Used by the headless
//! `succubus-playthrough` binary (twin-run gate) and by the
//! windowed player's `--autoplay` mode.
//!
//! Rewritten for the parity build (2026-12-24): the pre-cure
//! driver played the prologue slice (extract 12 Elites → one
//! dialogue → save/reload → Done by fiat). The campaign driver
//! plays the game the front-end presents: it services the
//! sim's dialogue requests, walks the chapter spans to the
//! beat triggers, fights the bosses the beats spawn, and ends
//! when the sim itself reaches the Done screen at the story's
//! end.

use crate::game::{EnemyState, Game, Input, Screen, Weapon};
use torogao_succubus_core::values::DIALOG_WIRING;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Beat {
    Title,
    Campaign,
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
    last_chapter: usize,
    dialogues_played: u32,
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
            last_chapter: 0,
            dialogues_played: 0,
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
        if self.tick > 60 * 1800 {
            self.go(Beat::Failed, "FAILED: playthrough timed out".into());
            return;
        }
        match self.beat {
            Beat::Title => {
                if self.tick >= 30 {
                    game.start_run();
                    self.go(
                        Beat::Campaign,
                        "BEAT title->stage (campaign started)".into(),
                    );
                }
            }
            Beat::Campaign => {
                if game.chapter != self.last_chapter {
                    self.last_chapter = game.chapter;
                    self.log.push(format!(
                        "BEAT chapter: entered {} ({} extracts, {} achievements)",
                        crate::game::CHAPTERS[game.chapter].name,
                        game.state.total_extracts,
                        game.state.achievements.len()
                    ));
                }
                // Service the sim's dialogue requests exactly
                // as the windowed front-end does.
                if game.screen == Screen::Stage {
                    if let Some(g) = game.dialogue_request.take() {
                        self.dialogues_played += 1;
                        self.log.push(format!(
                            "BEAT dialogue: group {} ({} lines, title {}) opens",
                            g,
                            DIALOG_WIRING[g].lines.len(),
                            DIALOG_WIRING[g].title_type
                        ));
                        game.open_dialogue(g, texts_for(g));
                        self.dialogue_tick = 0;
                        return;
                    }
                }
                if game.screen == Screen::Dialogue {
                    self.dialogue_tick += 1;
                    if self.dialogue_tick % 25 == 0 {
                        game.advance_dialogue();
                    }
                    return;
                }
                if game.screen == Screen::Done {
                    self.go(
                        Beat::SaveReload,
                        format!(
                            "BEAT campaign-complete: story clear at {} extracts, {} dialogues, {} achievements",
                            game.state.total_extracts,
                            self.dialogues_played,
                            game.state.achievements.len()
                        ),
                    );
                    return;
                }
                choose_weapon(game);
                let input = campaign_input(game);
                game.step(input);
            }
            Beat::SaveReload => {
                if game.save(0).is_err() {
                    self.go(Beat::Failed, "FAILED: save refused after run start".into());
                    return;
                }
                self.saved_total = game.state.total_extracts;
                match game.load(0) {
                    Ok(()) if game.state.total_extracts == self.saved_total => {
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

/// The scripted player's weapon choice, made the way the
/// front-end's weapon key makes it (the sim's public field):
/// Fan when a burnable thicket is near, Shot otherwise — the
/// campaign is fought at shot range.
pub fn choose_weapon(game: &mut Game) {
    let near_burnable = game
        .burnables
        .iter()
        .any(|b| b.hp > 0 && (b.x - game.player_x).abs() < 260.0);
    game.weapon = if near_burnable {
        Weapon::Fan
    } else {
        Weapon::Shot
    };
}

/// One tick of campaign input: the scripted player's tactics.
/// Priority: survive (heal / rest), service the extract
/// scene, fight the boss, work the chapter span's enemies,
/// walk to the next story beat.
pub fn campaign_input(game: &Game) -> Input {
    let mut input = Input::default();
    if game.extract_scene.is_some() || game.screen != Screen::Stage {
        return input;
    }
    let max_hp = game.max_hp().max(1);
    // Pod heal when hurt and MP is available.
    if game.hp * 2 < max_hp && game.mp >= 1 {
        input.heal = true;
        return input;
    }
    // Rest at the current area's Photo Spot when badly hurt
    // and out of MP.
    if game.hp * 3 < max_hp && game.mp == 0 {
        let spot = crate::world_data::photo_spot_x(game.area_index());
        let dx = spot - game.player_x;
        if dx.abs() < 50.0 {
            input.extract = true;
        } else if dx > 0.0 {
            input.right = true;
        } else {
            input.left = true;
        }
        return input;
    }
    // Extractable first.
    if game.enemies.iter().any(|e| {
        matches!(e.state, EnemyState::Charmed | EnemyState::Downed)
            && (e.x - game.player_x).abs() < 70.0
    }) {
        input.extract = true;
        return input;
    }
    // A live burnable blocking the way gets burned down
    // (the Fan is equipped by the weapon chooser).
    if let Some(b) = game
        .burnables
        .iter()
        .find(|b| b.hp > 0 && (b.x - game.player_x).abs() < 90.0)
    {
        let dx = b.x - game.player_x;
        if dx.abs() > 50.0 {
            if dx > 0.0 {
                input.right = true;
            } else {
                input.left = true;
            }
        }
        input.attack = true;
        return input;
    }
    // Chapter 4 needs the Rainbow Gem for its gate: fetch it
    // first if it is still in the world.
    if game.chapter >= 4 && !game.state.has_item("RainbowGem") {
        if let Some(p) = game
            .pickups
            .iter()
            .find(|p| p.item == "RainbowGem" && !p.taken)
        {
            let dx = p.x - game.player_x;
            if dx.abs() > 20.0 {
                if dx > 0.0 {
                    input.right = true;
                } else {
                    input.left = true;
                }
            }
            return input;
        }
    }
    // Target: the boss, else the nearest live/extractable
    // enemy inside the current chapter span, else the next
    // beat trigger.
    let (span_start, span_end) = crate::game::CHAPTERS[game.chapter].span;
    let boss = game.boss_enemy();
    let target = boss.map(|b| (b.x, b.state)).or_else(|| {
        game.enemies
            .iter()
            .filter(|e| e.state != EnemyState::Extracted && e.x >= span_start && e.x < span_end)
            .min_by(|a, b| {
                (a.x - game.player_x)
                    .abs()
                    .total_cmp(&(b.x - game.player_x).abs())
            })
            .map(|e| (e.x, e.state))
    });
    let (tx, tstate) = match target {
        Some(t) => t,
        None => match game.beat_trigger_x() {
            Some(x) => (x, EnemyState::Extracted),
            None => return input,
        },
    };
    let dx = tx - game.player_x;
    if tstate == EnemyState::Extracted && target_is_beat(game, tx) {
        // Walking to a story beat: just travel.
        if dx.abs() > 20.0 {
            if dx > 0.0 {
                input.right = true;
            } else {
                input.left = true;
            }
            if dx.abs() > 400.0 && game.sp >= 60 {
                input.dash = true;
            }
        }
        return input;
    }
    // Combat: kite at shot range, close for the extract.
    match tstate {
        EnemyState::Charmed | EnemyState::Downed => {
            if dx.abs() > 46.0 {
                if dx > 0.0 {
                    input.right = true;
                } else {
                    input.left = true;
                }
            } else {
                input.extract = true;
            }
        }
        EnemyState::Active => {
            if dx.abs() < 100.0 {
                // Back away while firing.
                if dx > 0.0 {
                    input.left = true;
                } else {
                    input.right = true;
                }
                input.attack = true;
            } else if dx.abs() > 170.0 {
                if dx > 0.0 {
                    input.right = true;
                } else {
                    input.left = true;
                }
                input.attack = true;
                if dx.abs() > 400.0 && game.sp >= 60 {
                    input.dash = true;
                }
            } else {
                input.attack = true;
            }
            // OverSkill when the gauge is full and the target
            // is a boss or a heavy.
            if game.cp >= 1.0 && boss.is_some() {
                input.skill = true;
            }
        }
        EnemyState::Extracted => {}
    }
    input
}

fn target_is_beat(game: &Game, tx: f32) -> bool {
    // A target at the beat trigger with no live enemy there is
    // the beat walk; enemies standing on the trigger still
    // read as combat targets through their state.
    game.beat_trigger_x()
        .map(|b| (b - tx).abs() < 1.0)
        .unwrap_or(false)
        && !game
            .enemies
            .iter()
            .any(|e| e.state != EnemyState::Extracted && (e.x - tx).abs() < 30.0)
}

/// One tick of combat input (kept for the reachability tests):
/// move toward the nearest live or extractable enemy, attack
/// in range, extract when possible.
pub fn combat_input(game: &Game) -> Input {
    campaign_input(game)
}
