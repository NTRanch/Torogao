//! Player sim tests: validation (the scripted playthrough
//! completes every beat) + adversarial (save-before-load
//! refusal at the game level, tampered slot file refusal).

use torogao_succubus::autoplay::{Autoplay, Beat, combat_input};
use torogao_succubus::fallback_texts;
use torogao_succubus::game::{EnemyState, Game, Input, PROLOGUE_DIALOGUE_GROUP, Screen};
use torogao_succubus_core::CoreError;

#[test]
fn scripted_playthrough_completes_all_beats() {
    let mut game = Game::new();
    let mut auto = Autoplay::new();
    while auto.beat != Beat::Done && auto.beat != Beat::Failed {
        auto.step(&mut game, &fallback_texts);
    }
    assert_eq!(auto.beat, Beat::Done, "log: {:?}", auto.log);
    assert!(
        game.state
            .achievements
            .contains(&"SexExtractElite".to_string())
    );
    assert!(game.state.total_extracts >= 12);
    assert_eq!(game.screen, Screen::Done);
}

#[test]
fn movement_walk_jump_dash_are_real() {
    let mut game = Game::new();
    game.start_run();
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

/// Act 2 (2026-12-24): the presented build is playable end to
/// end WITHOUT the autoplay driver — the exact call pattern
/// the windowed front-end makes (start_run; service
/// dialogue_request; step under combat inputs; advance_dialogue)
/// reaches the Done screen with the prologue cleared. This is
/// the scripted reachability run of record for the
/// presentation gate; the Seahawk end-to-end playthrough is a
/// separate later act, not this test.
#[test]
fn interactive_path_reaches_the_ending() {
    let mut game = Game::new();
    game.start_run();
    assert_eq!(game.screen, Screen::Stage);
    let mut transcript = String::new();
    let mut ticks = 0u32;
    let mut dialogue_groups: Vec<usize> = Vec::new();
    while game.screen != Screen::Done {
        // Front-end pattern: service a pending dialogue
        // request before stepping.
        if let Some(g) = game.dialogue_request.take() {
            transcript.push_str(&format!(
                "t{ticks}: dialogue requested (group {g}) at {} extracts\n",
                game.state.total_extracts
            ));
            game.open_dialogue(g, fallback_texts(g));
            dialogue_groups.push(g);
        }
        if game.screen == Screen::Dialogue {
            let mut guard = 0;
            while !game.advance_dialogue() {
                guard += 1;
                assert!(guard < 1000, "dialogue group did not finish");
            }
            transcript.push_str(&format!(
                "t{ticks}: dialogue finished; screen {:?}\n",
                game.screen
            ));
            continue;
        }
        let input = combat_input(&game);
        game.step(input);
        ticks += 1;
        assert!(ticks < 60 * 60 * 20, "interactive path never reached Done");
    }
    transcript.push_str(&format!(
        "DONE: ticks={ticks} extracts={} prologue_cleared={} story_clear={}\n",
        game.state.total_extracts,
        game.state.prologue_cleared,
        game.state
            .achievements
            .contains(&"StoryPrologueClear".to_string())
    ));
    println!("{transcript}");
    assert_eq!(dialogue_groups, vec![PROLOGUE_DIALOGUE_GROUP]);
    assert!(game.state.prologue_cleared);
    assert!(
        game.state
            .achievements
            .contains(&"StoryPrologueClear".to_string())
    );
    assert_eq!(game.state.total_extracts, 21);
    assert!(
        game.enemies
            .iter()
            .all(|e| e.state == EnemyState::Extracted)
    );
}
