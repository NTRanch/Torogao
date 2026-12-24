//! Act 1 (2026-12-24): the GUID-exact voice table is complete
//! against the recovered wiring — every has-voice line carries
//! its strings-bank-resolved event leaf, every leaf but the
//! nine named unshipped events resolves in the decoded-bank
//! index, and no unvoiced line carries a cue.

use torogao_succubus_core::audio;
use torogao_succubus_core::values::DIALOG_WIRING;

#[test]
fn line_voice_table_matches_the_recovered_wiring() {
    assert_eq!(audio::LINE_VOICE.len(), DIALOG_WIRING.len());
    let mut voiced = 0usize;
    let mut sounded = 0usize;
    for (g, group) in DIALOG_WIRING.iter().enumerate() {
        assert_eq!(
            audio::LINE_VOICE[g].len(),
            group.lines.len(),
            "group {g} line count"
        );
        for (l, w) in group.lines.iter().enumerate() {
            let exact = audio::LINE_VOICE[g][l];
            assert_eq!(
                w.has_voice,
                exact.is_some(),
                "group {g} line {l}: has_voice disagrees with LINE_VOICE"
            );
            if w.has_voice {
                voiced += 1;
                let unshipped = audio::LINE_VOICE_UNSHIPPED
                    .iter()
                    .any(|&(ug, ul, _)| ug == g && ul == l);
                match audio::voice_cue_exact(g, l) {
                    Some(e) => {
                        assert!(
                            !unshipped,
                            "group {g} line {l} named unshipped but resolves"
                        );
                        assert_eq!(e.name, exact.unwrap());
                        sounded += 1;
                    }
                    None => assert!(
                        unshipped,
                        "group {g} line {l} resolves to no subsound and is not named unshipped"
                    ),
                }
            }
        }
    }
    assert_eq!(voiced, 436);
    assert_eq!(voiced, audio::LINE_VOICE_COUNT);
    assert_eq!(sounded, 427);
    assert_eq!(audio::LINE_VOICE_UNSHIPPED.len(), 9);
}

#[test]
fn line_voice_spot_pins() {
    // Group 1, line 1: recovered GUID (675730611, 1225411706,
    // -214755137, -1214621723) -> event:/Voice/Sarome/
    // Prologue_Opening_1 in the strings-bank table of record.
    assert_eq!(
        audio::voice_cue_exact(1, 1).map(|e| e.name),
        Some("Prologue_Opening_1")
    );
    // An unvoiced line (group 1, line 0) and out-of-range reads
    // resolve to nothing — never to a family neighbour.
    assert_eq!(audio::voice_cue_exact(1, 0), None);
    assert_eq!(audio::voice_cue_exact(999, 0), None);
    assert_eq!(audio::voice_cue_exact(0, 999), None);
    // The nine unshipped events are Orc lines of group 13, and
    // each is modelled-only by exact resolution.
    for &(g, l, path) in audio::LINE_VOICE_UNSHIPPED {
        assert_eq!(g, 13);
        assert!(path.starts_with("event:/Voice/Orc/Chapter1_DefeatBossCG_"));
        assert_eq!(audio::voice_cue_exact(g, l), None);
        assert!(audio::LINE_VOICE[g][l].is_some());
    }
}
