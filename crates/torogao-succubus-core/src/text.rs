//! Shipped-text layer (R5, 2026-12-21).
//!
//! The estate-authored idiomatic-English set for the full
//! recovered segment inventory of the original's three keyed
//! localization tables: DialogData (595 segments), UI_Content
//! (424), Achievement (68) — 1,087 segments total.
//!
//! Provenance and fence: the canonical source is the Japanese
//! locale, recovered keyed (KeyId + key name) from the
//! Addressables bundles by the R5 extraction (RE seat
//! `text/r5/keyed-tables.json`). The verbatim Japanese set stays
//! in the RE seat under the record fence and is never embedded
//! here. What ships in `text_data.rs` is the estate's own
//! translation work product: segments whose shipped English was
//! already faithful were kept; drifted, collapsed, or
//! embellished segments were rewritten against the Japanese.
//! The shipped English of record had systematically renamed the
//! orc tribe, collapsed multi-line segments, broken control-code
//! parity in both directions, and in places inverted or invented
//! content; the R5 pass is the cure, not a re-skin.
//!
//! Parity contract: every shipped segment carries exactly the
//! Japanese source's control-code inventory — identical counts
//! of U+2665 (the game's only inline code in dialogue), U+25CF
//! (the R18 mask pair), and newlines, and identical emptiness
//! (the four `UI_GalleryUnlockTip_29..=32` keys are empty in the
//! source and ship empty). `gen_text.py` verifies this against
//! the Japanese at generation time and refuses to emit on any
//! defect; the tests below pin the verified totals so a later
//! hand edit cannot silently break parity.

#[path = "text_data.rs"]
mod text_data;
pub use text_data::{
    ACHIEVEMENT_TEXT, DIALOG_TEXT, TEXT_CIRCLES, TEXT_HEARTS, TEXT_NEWLINES, UI_TEXT,
};

/// One of the three recovered localization tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTable {
    /// Dialogue lines and speaker names (DialogData).
    Dialog,
    /// Interface strings (UI_Content).
    Ui,
    /// Achievement titles and descriptions (Achievement).
    Achievement,
}

fn lookup(table: &'static [(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table
        .binary_search_by(|(k, _)| (*k).cmp(key))
        .ok()
        .map(|i| table[i].1)
}

/// The shipped English for `key` in one named table, or `None`
/// if the table carries no such key. Empty source segments
/// return `Some("")` — emptiness is data, not absence.
pub fn localized_in(table: TextTable, key: &str) -> Option<&'static str> {
    match table {
        TextTable::Dialog => lookup(DIALOG_TEXT, key),
        TextTable::Ui => lookup(UI_TEXT, key),
        TextTable::Achievement => lookup(ACHIEVEMENT_TEXT, key),
    }
}

/// The shipped English for `key` in any table, searched in
/// Dialog → UI → Achievement order. The three key namespaces
/// are disjoint in the recovered inventory (verified at
/// generation time), so the order never decides a collision.
pub fn localized(key: &str) -> Option<&'static str> {
    lookup(DIALOG_TEXT, key)
        .or_else(|| lookup(UI_TEXT, key))
        .or_else(|| lookup(ACHIEVEMENT_TEXT, key))
}

/// Total shipped segments across the three tables.
pub fn segment_count() -> usize {
    DIALOG_TEXT.len() + UI_TEXT.len() + ACHIEVEMENT_TEXT.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_counts_match_the_recovered_inventory() {
        assert_eq!(DIALOG_TEXT.len(), 595);
        assert_eq!(UI_TEXT.len(), 424);
        assert_eq!(ACHIEVEMENT_TEXT.len(), 68);
        assert_eq!(segment_count(), 1087);
    }

    #[test]
    fn tables_are_sorted_and_key_unique() {
        for table in [DIALOG_TEXT, UI_TEXT, ACHIEVEMENT_TEXT] {
            for w in table.windows(2) {
                assert!(w[0].0 < w[1].0, "keys must strictly increase: {}", w[0].0);
            }
        }
    }

    #[test]
    fn control_code_totals_match_the_japanese_source() {
        let mut hearts = 0usize;
        let mut circles = 0usize;
        let mut newlines = 0usize;
        for table in [DIALOG_TEXT, UI_TEXT, ACHIEVEMENT_TEXT] {
            for (_, v) in table {
                hearts += v.matches('\u{2665}').count();
                circles += v.matches('\u{25cf}').count();
                newlines += v.matches('\n').count();
            }
        }
        assert_eq!(hearts, TEXT_HEARTS);
        assert_eq!(circles, TEXT_CIRCLES);
        assert_eq!(newlines, TEXT_NEWLINES);
        assert_eq!(hearts, 451);
        assert_eq!(circles, 2);
        assert_eq!(newlines, 596);
    }

    #[test]
    fn source_empty_ui_keys_ship_empty() {
        for n in 29..=32 {
            let key = format!("UI_GalleryUnlockTip_{n:02}");
            assert_eq!(localized_in(TextTable::Ui, &key), Some(""), "{key}");
        }
    }

    #[test]
    fn no_kana_anywhere_in_the_shipped_set() {
        for table in [DIALOG_TEXT, UI_TEXT, ACHIEVEMENT_TEXT] {
            for (k, v) in table {
                assert!(
                    !v.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)),
                    "kana leaked into shipped text at {k}"
                );
            }
        }
    }

    #[test]
    fn lookups_hit_each_table_and_miss_cleanly() {
        assert_eq!(
            localized_in(TextTable::Dialog, "Delilah_Name"),
            Some("Delilah")
        );
        assert_eq!(localized_in(TextTable::Dialog, "Orc_Name"), Some("Orc"));
        assert_eq!(
            localized_in(TextTable::Ui, "UI_TitleMenu_NewGame"),
            Some("New Game")
        );
        assert_eq!(
            localized_in(
                TextTable::Achievement,
                "Achievement_ACHIEVEMENT_MASTER_Title"
            ),
            Some("Succubus Unstoppable!")
        );
        assert_eq!(
            localized("UI_PauseMenu_Extract_R18"),
            Some("\u{25cf}\u{25cf} Encounters")
        );
        assert_eq!(localized("No_Such_Key"), None);
        assert_eq!(localized_in(TextTable::Ui, "Delilah_Name"), None);
    }
}
