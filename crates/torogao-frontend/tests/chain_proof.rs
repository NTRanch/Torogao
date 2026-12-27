//! The G-T11 / G-T12 chain proof, hermetic form: the ardor
//! project documents under `tests/fixtures/chainlight` are
//! the exact files the live ardor MCP authoring run wrote.
//! This test converts them through the verb pipeline and
//! plays the result through the reusable front-end: title →
//! gallery (locked) → settings (persisted) → new game →
//! dialogue → choice (the lamp lights; a globals flag sets)
//! → save → title → gallery (unlocked, detail view) → a
//! fresh front-end loads the save (hash chain tip equal) →
//! the recorded op log replays exactly → a second run takes
//! the morning branch to the ending and its epilogue.

use std::path::{Path, PathBuf};

use torogao_frontend::FrontEnd;
use torogao_frontend::convert::convert;
use torogao_runtime::command::{Command, Key};
use torogao_runtime::host::author_game::InterpreterCore;
use torogao_runtime::session::Session;

fn tap(id: &str) -> Command {
    Command::PointerTap {
        target: id.to_string(),
    }
}

fn key(key: Key) -> Command {
    Command::KeyPress { key }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "torogao-frontend-proof-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

#[test]
fn ardor_slice_converts_and_plays_through_the_front_end() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/chainlight");
    let scratch = scratch("chain");
    let out = scratch.join("project");
    let report = convert(&fixture, &out).expect("the ardor slice converts");
    assert!(
        report.unmapped.iter().any(|u| u.contains("harbour_chain")),
        "the unlock chain is named unmapped: {:?}",
        report.unmapped
    );
    assert!(report.requests_applied >= 30, "{report:?}");

    let loaded = torogao_author::store::load(&out)
        .expect("load")
        .expect("a project was authored");
    assert_eq!(loaded.sha256, report.project_sha256);
    let game = loaded.project.game.as_ref().expect("game section");
    assert_eq!(game.id, "chainlight");
    assert_eq!(game.scenes.len(), 3);
    assert_eq!(game.gallery_entries.len(), 2);
    assert_eq!(game.endings.len(), 1);

    let home = scratch.join("front");
    let mut front = FrontEnd::new(loaded.project.clone(), loaded.sha256.clone(), &home, 7)
        .expect("front-end builds");

    // Title: Continue disabled while no slot is occupied.
    let view = front.view();
    assert_eq!(view.screen, "title");
    let continue_item = view.items.iter().find(|i| i.id == "continue").unwrap();
    assert!(!continue_item.enabled);

    // Gallery at genesis: everything locked.
    let view = front.handle(&tap("gallery"));
    assert_eq!(view.screen, "gallery");
    assert!(view.items.iter().all(|i| !i.enabled), "{:?}", view.items);
    front.handle(&key(Key::Cancel));

    // Settings: cycle text speed; it must persist.
    front.handle(&tap("settings"));
    let view = front.handle(&tap("text_speed"));
    assert!(
        view.items.iter().any(|i| i.label.contains("Fast")),
        "{:?}",
        view.items
    );
    front.handle(&key(Key::Cancel));

    // New game: the pier, its first line, the sprite backdrop.
    let view = front.handle(&tap("new_game"));
    assert_eq!(view.screen, "game");
    assert!(
        view.detail.iter().any(|d| d.contains("dark for a week")),
        "{:?}",
        view.detail
    );
    assert!(
        view.detail
            .iter()
            .any(|d| d.contains("Backdrop: keeper-poses")),
        "{:?}",
        view.detail
    );

    // Advance through the pier dialogue to its choice.
    front.handle(&Command::Advance);
    front.handle(&Command::Advance);
    let view = front.handle(&Command::Advance);
    assert_eq!(view.screen, "choice", "{view:?}");
    assert_eq!(view.items.len(), 3);
    assert!(view.items.iter().any(|i| i.label == "Light the lamp"));

    // Light the lamp: the option's effect set fires.
    let view = front.handle(&tap("o0"));
    assert_eq!(view.screen, "game");
    assert!(
        view.detail.iter().any(|d| d.contains("chain pulls")),
        "{:?}",
        view.detail
    );
    let state = front.session().unwrap().core().state();
    assert_eq!(state.flags_globals.get("lamp_lit"), Some(&true));

    // Finish the lamp dialogue: the scene rests.
    front.handle(&Command::Advance);
    let view = front.handle(&Command::Advance);
    assert!(view.items.iter().any(|i| i.id == "to_title"), "{view:?}");
    let saved_tip = front.session().unwrap().chain().last().unwrap().clone();

    // The recorded op log replays exactly against a fresh core.
    let replay_core = InterpreterCore::new(loaded.project.clone(), loaded.sha256.clone(), 7)
        .expect("replay core");
    let replay = Session::replay(replay_core, front.session().unwrap().log());
    assert!(
        replay.matches,
        "replay diverged at {:?}",
        replay.first_divergence
    );

    // Save through the system menu.
    front.handle(&key(Key::Menu));
    front.handle(&tap("save"));
    let view = front.handle(&tap("slot_1"));
    assert_eq!(view.screen, "system");
    assert!(
        view.notice.as_deref().unwrap_or_default().contains("Saved"),
        "{:?}",
        view.notice
    );

    // Title → gallery: the lamp entry is unlocked now, and its
    // detail view shows the replay line.
    front.handle(&tap("to_title"));
    let view = front.handle(&tap("gallery"));
    let first = view.items.iter().find(|i| i.id == "first_light").unwrap();
    assert!(first.enabled, "{:?}", view.items);
    let view = front.handle(&tap("first_light"));
    assert_eq!(view.screen, "gallery_detail");
    assert!(
        view.detail.iter().any(|d| d.contains("chain pulls")),
        "{:?}",
        view.detail
    );
    front.handle(&key(Key::Cancel));
    front.handle(&key(Key::Cancel));

    // A fresh front-end over the same home: settings persisted,
    // Continue loads the save onto the same chain tip, and the
    // gallery unlock survives through the save's globals.
    let mut front2 = FrontEnd::new(loaded.project.clone(), loaded.sha256.clone(), &home, 7)
        .expect("second front-end");
    assert_eq!(
        front2.settings().text_speed,
        torogao_frontend::TextSpeed::Fast
    );
    let view = front2.handle(&tap("continue"));
    assert_eq!(view.screen, "picker");
    let view = front2.handle(&tap("slot_1"));
    assert_eq!(view.screen, "game", "{view:?}");
    assert_eq!(front2.session().unwrap().chain().last(), Some(&saved_tip));
    front2.handle(&key(Key::Menu));
    front2.handle(&tap("to_title"));
    let view = front2.handle(&tap("gallery"));
    assert!(
        view.items
            .iter()
            .find(|i| i.id == "first_light")
            .unwrap()
            .enabled
    );

    // A second run takes the morning branch to the ending.
    let mut front3 =
        FrontEnd::new(loaded.project, loaded.sha256, &home, 7).expect("third front-end");
    front3.handle(&tap("new_game"));
    front3.handle(&Command::Advance);
    front3.handle(&Command::Advance);
    let view = front3.handle(&Command::Advance);
    assert_eq!(view.screen, "choice");
    let view = front3.handle(&tap("o2")); // Sleep until morning
    assert_eq!(view.screen, "game", "{view:?}");
    assert!(
        view.detail.iter().any(|d| d.contains("rounding the point")),
        "{:?}",
        view.detail
    );
    let view = front3.handle(&Command::Advance);
    assert_eq!(view.screen, "choice", "{view:?}");
    let view = front3.handle(&tap("o0")); // Wave to the boat
    assert_eq!(view.screen, "ended", "{view:?}");
    assert!(
        view.detail.iter().any(|d| d.contains("Safe water, then")),
        "{:?}",
        view.detail
    );

    let _ = std::fs::remove_dir_all(&scratch);
}
