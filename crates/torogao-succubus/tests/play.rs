//! Player sim tests: validation (the scripted playthrough
//! completes the full campaign) + adversarial (save-before-load
//! refusal at the game level, tampered slot file refusal).
//!
//! Parity rewrite (2026-12-24): the pre-cure tests pinned the
//! prologue slice (21 extracts, dialogue group [1], Done by
//! extract-all). The cured build's completion is the full
//! campaign — prologue + four chapters, 31 dialogue groups in
//! story order, STORY_FINAL_CLEAR — and the tests below pin
//! that, plus the C1/C6/C8/C10 mechanics the cures added.

use torogao_succubus::autoplay::{Autoplay, Beat, campaign_input, choose_weapon};
use torogao_succubus::fallback_texts;
use torogao_succubus::game::{
    Cue, ENEMY_SEPARATION, Enemy, EnemyMode, EnemyState, Game, Input, PROLOGUE_DIALOGUE_GROUP,
    Screen, Weapon, group_for_title,
};
use torogao_succubus_core::CoreError;
use torogao_succubus_core::EnemyClass;
use torogao_succubus_core::UpgradeTrack;

#[test]
fn scripted_playthrough_completes_all_beats() {
    let mut game = Game::new();
    let mut auto = Autoplay::new();
    while auto.beat != Beat::Done && auto.beat != Beat::Failed {
        auto.step(&mut game, &fallback_texts);
    }
    assert_eq!(auto.beat, Beat::Done, "log: {:?}", auto.log);
    assert!(game.state.prologue_cleared);
    assert_eq!(game.state.chapter_cleared, 4);
    assert!(
        game.state
            .achievements
            .contains(&"StoryFinalClear".to_string()),
        "achievements: {:?}",
        game.state.achievements
    );
    let dialogues = auto
        .log
        .iter()
        .filter(|l| l.starts_with("BEAT dialogue"))
        .count();
    assert_eq!(dialogues, 31, "log: {:?}", auto.log);
    assert!(game.state.total_extracts >= 21);
    assert_eq!(game.screen, Screen::Done);
}

#[test]
fn movement_walk_jump_dash_are_real() {
    let mut game = Game::new();
    game.start_run();
    // Movement isolation: the cured build's enemies fight
    // back (C1/C2) and a blind walk into a Soldier now ends
    // in knockback — that behaviour has its own test below.
    game.enemies.clear();
    let x0 = game.player_x;
    for _ in 0..30 {
        game.step(Input {
            right: true,
            ..Default::default()
        });
    }
    assert!(
        game.player_x > x0 + 100.0,
        "walk moved {} px",
        game.player_x - x0
    );
    game.step(Input {
        jump: true,
        ..Default::default()
    });
    let mut rose = false;
    for _ in 0..120 {
        game.step(Input::default());
        if game.player_y < torogao_succubus::game::GROUND_Y {
            rose = true;
        }
    }
    assert!(rose);
    assert_eq!(game.player_y, torogao_succubus::game::GROUND_Y);
    let mut g2 = Game::new();
    g2.start_run();
    g2.enemies.clear();
    for _ in 0..30 {
        g2.step(Input {
            right: true,
            dash: true,
            ..Default::default()
        });
    }
    assert!(g2.player_x > game.player_x);
}

#[test]
fn dialogue_group_one_plays_fifteen_wired_lines() {
    let mut game = Game::new();
    game.start_run();
    game.open_dialogue(1, fallback_texts(1));
    let mut advances = 0;
    while !game.advance_dialogue() {
        advances += 1;
        assert!(advances < 100);
    }
    assert_eq!(advances, 14);
    assert_eq!(game.screen, Screen::Stage);
}

// ---------- parity cure mechanics ----------

#[test]
fn player_takes_damage_dies_and_revives() {
    let mut game = Game::new();
    game.start_run();
    // Stand on top of a live enemy: contact + strikes land.
    let ex = game.enemies[0].x;
    game.player_x = ex;
    let max = game.max_hp();
    for _ in 0..400 {
        game.step(Input::default());
    }
    assert!(game.hp < max, "no damage taken: hp {} of {}", game.hp, max);
    // Bleed out: death is a knock-out, revive is the
    // stage-entry full heal — never a game-over screen.
    game.hp = 1;
    let mut saw_zero = false;
    let mut revived = false;
    for _ in 0..6000 {
        game.step(Input::default());
        if game.hp == 0 {
            saw_zero = true;
        }
        if saw_zero && game.hp == game.max_hp() {
            revived = true;
            break;
        }
    }
    assert!(saw_zero, "player never reached 0 HP");
    assert!(revived, "player never revived at full HP");
    assert_eq!(game.screen, Screen::Stage);
}

#[test]
fn overskill_needs_full_cp_and_consumes_it() {
    let mut game = Game::new();
    game.start_run();
    // CP isolation: the extracted population puts a Soldier
    // on the spawn point, and taking a hit gains CP (C1) —
    // that coupling has its own test; this one gates the
    // skill on CP alone.
    game.enemies.clear();
    game.weapon = Weapon::Sword;
    game.cp = 0.5;
    game.step(Input {
        skill: true,
        ..Default::default()
    });
    assert_eq!(game.cp, 0.5, "skill fired below CP 1.0");
    game.cp = 1.0;
    game.step(Input {
        skill: true,
        ..Default::default()
    });
    assert_eq!(game.cp, 0.0, "skill did not consume the gauge");
}

#[test]
fn extract_scene_lands_the_extract_with_snapshots() {
    let mut game = Game::new();
    game.start_run();
    game.enemies[0].state = EnemyState::Charmed;
    game.player_x = game.enemies[0].x;
    game.step(Input {
        extract: true,
        ..Default::default()
    });
    assert!(game.extract_scene.is_some(), "scene did not start");
    assert!(
        game.cues.contains(&Cue::Snapshot("GameSex")),
        "no GameSex snapshot cue: {:?}",
        game.cues
    );
    for _ in 0..200 {
        game.step(Input::default());
    }
    assert_eq!(game.state.total_extracts, 1);
    assert!(game.cues.contains(&Cue::Snapshot("Base")));
    assert_eq!(game.enemies[0].state, EnemyState::Extracted);
    assert_eq!(game.state.soul_marks, 1);
}

#[test]
fn witch_shop_buys_a_heart_crystal_for_exp() {
    let mut game = Game::new();
    game.start_run();
    game.state.exp = 1000;
    game.player_x = torogao_succubus::world_data::witch_x();
    game.step(Input {
        extract: true,
        ..Default::default()
    });
    assert!(game.shop_open, "shop did not open at the Witch point");
    let before = game.max_hp();
    assert!(game.buy_upgrade(UpgradeTrack::Heart));
    assert_eq!(game.max_hp(), before + 20);
    assert_eq!(game.state.exp, 700);
    game.state.exp = 100;
    assert!(
        !game.buy_upgrade(UpgradeTrack::Boost),
        "boost bought without the EXP"
    );
}

#[test]
fn photo_spot_rest_heals_refills_and_autosaves() {
    let dir = std::env::temp_dir().join("succubus-test-photospot");
    let _ = std::fs::create_dir_all(&dir);
    let mut game = Game::new();
    game.save_dir = Some(dir.clone());
    game.start_run();
    game.hp = 5;
    game.mp = 0;
    game.player_x = torogao_succubus::world_data::photo_spot_x(0);
    game.step(Input {
        extract: true,
        ..Default::default()
    });
    assert_eq!(game.hp, game.max_hp());
    assert_eq!(game.mp, game.max_mp());
    assert!(
        dir.join("autosave.txt").exists(),
        "autosave file not written"
    );
}

#[test]
fn settings_round_trip() {
    let s = torogao_succubus_core::Settings {
        difficulty: 2,
        volumes: [80, 90, 100, 50],
        r18: true,
        ..Default::default()
    };
    let back = torogao_succubus_core::Settings::parse(&s.canonical()).unwrap();
    assert_eq!(back, s);
    assert_eq!(back.difficulty_attack_scale(), 1.4);
}

// ---------- adversarial ----------

#[test]
fn adversarial_save_before_start_is_refused() {
    let mut game = Game::new();
    assert_eq!(game.save(0), Err(CoreError::SaveBeforeLoad));
    assert_eq!(game.last_save_error, Some(CoreError::SaveBeforeLoad));
}

#[test]
fn adversarial_tampered_slot_file_is_refused() {
    let dir = std::env::temp_dir().join("succubus-test-tamper");
    let _ = std::fs::create_dir_all(&dir);
    let mut game = Game::new();
    game.save_dir = Some(dir.clone());
    game.start_run();
    game.save(0).expect("save after start");
    let path = dir.join("save_slot_0.txt");
    let mut raw = std::fs::read_to_string(&path).expect("slot file");
    raw.push_str("total=999\n");
    std::fs::write(&path, raw).expect("tamper");
    assert!(game.load(0).is_err());
}

/// The presented build is playable end to end WITHOUT the
/// autoplay driver — the exact call pattern the windowed
/// front-end makes (start_run; service dialogue_request;
/// step under play inputs; advance_dialogue) reaches the
/// Done screen with the full campaign cleared: every story
/// dialogue group in title order, prologue + four chapters.
#[test]
fn interactive_path_reaches_the_ending() {
    let mut game = Game::new();
    game.start_run();
    assert_eq!(game.screen, Screen::Stage);
    let mut ticks = 0u32;
    let mut dialogue_titles: Vec<i32> = Vec::new();
    while game.screen != Screen::Done {
        if let Some(g) = game.dialogue_request.take() {
            dialogue_titles.push(torogao_succubus_core::values::DIALOG_WIRING[g].title_type);
            game.open_dialogue(g, fallback_texts(g));
        }
        if game.screen == Screen::Dialogue {
            let mut guard = 0;
            while !game.advance_dialogue() {
                guard += 1;
                assert!(guard < 1000, "dialogue group did not finish");
            }
            continue;
        }
        // Scripted hands: the campaign driver is the input
        // pattern; weapon choice rides the same public field
        // the front-end's key sets.
        choose_weapon(&mut game);
        let input = campaign_input(&game);
        game.step(input);
        ticks += 1;
        assert!(ticks < 60 * 1800, "interactive path never reached Done");
    }
    println!(
        "DONE: ticks={ticks} extracts={} chapters={}",
        game.state.total_extracts, game.state.chapter_cleared
    );
    assert_eq!(
        dialogue_titles,
        vec![
            1, 2, 3, 27, // prologue
            4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 28, 14, // chapter 1 + boss
            15, 16, 29, 17, // chapter 2 + boss
            18, 19, 20, 37, // chapter 3 + boss
            21, 22, 26, 23, 24, 25, 55, // chapter 4 + boss + ending
        ]
    );
    assert!(game.state.prologue_cleared);
    assert_eq!(game.state.chapter_cleared, 4);
    assert!(
        game.state
            .achievements
            .contains(&"StoryFinalClear".to_string())
    );
    // The prologue group constant still resolves to title 1.
    assert_eq!(
        group_for_title(1),
        Some(PROLOGUE_DIALOGUE_GROUP),
        "group_for_title(1)"
    );
}

// ---- Play-discovered cures (2026-12-24) -------------------
// From the Seahawk full-campaign playthrough of the cured
// build (parity record SS9): (a) extract targeted the first
// in-range enemy in vector order, not the nearest; (b) no
// enemy separation, so chase stacks burst contact strikes
// together; (c) knockback decayed x0.8/tick (~12 px) instead
// of the original's sustained MoveDamage velocity, which
// chain-locked knockdowns against heavy bosses.

fn test_enemy(class: EnemyClass, x: f32, state: EnemyState) -> Enemy {
    Enemy {
        class,
        x,
        hp: 100,
        spawn_hp: 100,
        atk: 4,
        speed: 1.0,
        atk_move_speed: 2.0,
        exp: 10,
        charm: 100,
        state,
        home_x: x,
        dir: -1.0,
        mode: EnemyMode::Patrol,
        contact_cd: 0,
        is_boss: false,
        impacted_dash: 0,
    }
}

#[test]
fn extract_prefers_nearest_over_vector_order() {
    let mut game = Game::new();
    game.start_run();
    game.enemies.clear();
    game.player_x = 2_000.0;
    // The far target sits first in the vector (bosses are
    // appended last in the real population — the same trap);
    // the near target must win.
    game.enemies.push(test_enemy(
        EnemyClass::Soldier,
        2_060.0,
        EnemyState::Charmed,
    ));
    game.enemies.push(test_enemy(
        EnemyClass::Soldier,
        2_020.0,
        EnemyState::Charmed,
    ));
    game.step(Input {
        extract: true,
        ..Default::default()
    });
    for _ in 0..250 {
        game.step(Input::default());
    }
    assert_eq!(
        game.enemies[1].state,
        EnemyState::Extracted,
        "the nearest charmed enemy was not extracted"
    );
    assert_eq!(
        game.enemies[0].state,
        EnemyState::Charmed,
        "the far enemy was extracted instead of the nearest"
    );
}

#[test]
fn knockback_is_sustained_at_the_recovered_velocity() {
    let mut game = Game::new();
    game.start_run();
    game.enemies.clear();
    game.player_x = 2_000.0;
    // Contact strike from a live enemy at the player's x.
    game.enemies
        .push(test_enemy(EnemyClass::Soldier, 2_000.0, EnemyState::Active));
    let x0 = game.player_x;
    for _ in 0..40 {
        game.step(Input::default());
    }
    let moved = game.player_x - x0;
    // Recovered: MoveDamage 4.8 u/s held through the 0.48 s
    // stun = ~230 px. The decayed impulse moved ~12 px.
    assert!(
        (150.0..280.0).contains(&moved),
        "knockback displacement {moved} px, expected ~230"
    );
}

#[test]
fn knockdown_uses_the_recovered_side_multiplier() {
    let mut game = Game::new();
    game.start_run();
    game.enemies.clear();
    game.player_x = 2_000.0;
    // Heavy strike (Orc) with the attacker to the right:
    // HitDown x2.4 branch, player thrown left.
    let mut orc = test_enemy(EnemyClass::Orc, 2_040.0, EnemyState::Active);
    orc.mode = EnemyMode::Windup(1);
    game.enemies.push(orc);
    let x0 = game.player_x;
    for _ in 0..25 {
        game.step(Input::default());
    }
    let moved = x0 - game.player_x;
    // 4.8 x 2.4 u/s held 0.3 s = ~346 px.
    assert!(
        moved > 250.0,
        "knockdown displacement {moved} px, expected ~346"
    );
}

#[test]
fn knockdown_at_zero_offset_uses_the_smaller_multiplier() {
    let mut game = Game::new();
    game.start_run();
    game.enemies.clear();
    game.player_x = 2_000.0;
    // Attacker at exactly the player's x: AtZero x1.8 branch.
    let mut orc = test_enemy(EnemyClass::Orc, 2_000.0, EnemyState::Active);
    orc.mode = EnemyMode::Windup(1);
    game.enemies.push(orc);
    let x0 = game.player_x;
    for _ in 0..25 {
        game.step(Input::default());
    }
    let moved = game.player_x - x0;
    // 4.8 x 1.8 u/s held 0.3 s = ~259 px — more than a normal
    // hit's ~230, less than the side branch's ~346.
    assert!(
        (180.0..320.0).contains(&moved),
        "zero-offset knockdown displacement {moved} px, expected ~259"
    );
}

#[test]
fn enemy_separation_breaks_up_stacks_and_spares_bosses() {
    let mut game = Game::new();
    game.start_run();
    game.enemies.clear();
    game.player_x = 6_000.0;
    for _ in 0..3 {
        game.enemies
            .push(test_enemy(EnemyClass::Soldier, 2_000.0, EnemyState::Active));
    }
    for _ in 0..10 {
        game.step(Input::default());
    }
    for i in 0..game.enemies.len() {
        for j in (i + 1)..game.enemies.len() {
            let d = (game.enemies[j].x - game.enemies[i].x).abs();
            assert!(
                d >= ENEMY_SEPARATION - 1.0,
                "stacked enemies {i}/{j} only {d} px apart"
            );
        }
    }
    // A boss is not pushed by a regular: the regular takes
    // the full push and the boss holds its x.
    let mut game = Game::new();
    game.start_run();
    game.enemies.clear();
    game.player_x = 6_000.0;
    let mut boss = test_enemy(EnemyClass::Elite, 2_000.0, EnemyState::Active);
    boss.is_boss = true;
    // Zero speeds isolate the separation pass: patrol drift
    // would otherwise move the boss on its own.
    boss.speed = 0.0;
    boss.atk_move_speed = 0.0;
    game.enemies.push(boss);
    let mut regular = test_enemy(EnemyClass::Soldier, 2_000.0, EnemyState::Active);
    regular.speed = 0.0;
    regular.atk_move_speed = 0.0;
    game.enemies.push(regular);
    game.step(Input::default());
    assert_eq!(game.enemies[0].x, 2_000.0, "boss was pushed");
    assert!(
        (game.enemies[1].x - 2_000.0).abs() >= ENEMY_SEPARATION - 1.0,
        "regular was not pushed clear of the boss"
    );
}
