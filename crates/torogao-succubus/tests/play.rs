//! Player sim tests: validation (the scripted playthrough
//! completes every beat) + adversarial (save-before-load
//! refusal at the game level, tampered slot file refusal).

use torogao_succubus::autoplay::{Autoplay, Beat};
use torogao_succubus::fallback_texts;
use torogao_succubus::game::{Game, Input, Screen};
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
