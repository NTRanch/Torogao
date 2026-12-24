//! R3 cue wiring: a full scripted playthrough emits a
//! resolved, deterministic cue timeline — the build is no
//! longer silent at the simulation layer. Sounding itself is
//! the front-end's (rodio) and the audio proof bin's business;
//! here every cue must resolve in the core decoded index.

use torogao_succubus::autoplay::{Autoplay, Beat};
use torogao_succubus::fallback_texts;
use torogao_succubus::game::{Cue, Game};
use torogao_succubus_core::audio;

fn run_playthrough_cues() -> Vec<Cue> {
    let mut game = Game::new();
    let mut auto = Autoplay::new();
    let texts = |g: usize| fallback_texts(g);
    let mut cues = Vec::new();
    let mut guard = 0u32;
    loop {
        auto.step(&mut game, &texts);
        cues.append(&mut game.cues);
        guard += 1;
        if auto.beat == Beat::Done || auto.beat == Beat::Failed {
            break;
        }
        assert!(guard < 60 * 60 * 30, "playthrough did not finish");
    }
    assert_eq!(auto.beat, Beat::Done);
    cues
}

#[test]
fn playthrough_cue_timeline_is_resolved_and_deterministic() {
    let cues = run_playthrough_cues();
    // Run start: Castle BGM first, then the title-start cue.
    assert_eq!(cues.first(), Some(&Cue::Bgm(Some("BGM_Castle"))));
    assert!(cues.contains(&Cue::Se("SE_UI_TitleStart")));
    // Combat sounded: weapon-family fire and hit cues exist.
    assert!(
        cues.iter()
            .any(|c| matches!(c, Cue::Se(n) if n.starts_with("SE_MainWeapon_"))),
        "no weapon cue in {cues:?}"
    );
    // Dialogue sounded: at least one voice cue, in a CV family.
    let voices: Vec<&Cue> = cues.iter().filter(|c| matches!(c, Cue::Voice(_))).collect();
    assert!(!voices.is_empty(), "no voice cue in the playthrough");
    // Every cue resolves in the decoded index of record.
    for c in &cues {
        match c {
            Cue::Bgm(Some(n)) | Cue::Se(n) | Cue::Voice(n) => {
                assert!(audio::audio_entry(n).is_some(), "unresolved cue {n}");
            }
            Cue::Bgm(None) => {}
            Cue::Snapshot(_) => {}
        }
    }
    // The whole timeline is a deterministic function of play.
    assert_eq!(cues, run_playthrough_cues());
}
