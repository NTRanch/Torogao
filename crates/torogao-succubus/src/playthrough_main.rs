//! succubus-playthrough: the headless scripted playthrough.
//! Runs the autoplay driver (title → combat → extract at the
//! measured ELITE threshold → dialogue → save/reload) against
//! the deterministic sim and prints the beat log. Twin runs
//! must be byte-identical (the estate determinism gate).

use torogao_succubus::autoplay::{Autoplay, Beat};
use torogao_succubus::fallback_texts;
use torogao_succubus::game::Game;

fn main() {
    let mut game = Game::new();
    if let Ok(dir) = std::env::var("SUCCUBUS_SAVE_DIR") {
        game.save_dir = Some(std::path::PathBuf::from(dir));
    }
    let mut auto = Autoplay::new();
    while auto.beat != Beat::Done && auto.beat != Beat::Failed {
        auto.step(&mut game, &fallback_texts);
    }
    for line in &auto.log {
        println!("{line}");
    }
    println!(
        "final: extracts={} achievements={} area={} screen={:?}",
        game.state.total_extracts,
        game.state.achievements.len(),
        game.area_name(),
        game.screen
    );
    if auto.beat != Beat::Done {
        std::process::exit(1);
    }
}
