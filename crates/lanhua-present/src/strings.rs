//! The leg-1 string table (B4): every located string in the
//! corpus with its source-language classification. Text binds by
//! entry id here. Entries converted with the consolidated B4
//! table (`lanhua-convert --translations`) carry the QA-clean
//! English translation in `en`; display prefers it
//! ([`StringTable::display_text`]) and falls back to the source
//! text where no translation exists. The debug overlay names the
//! language of the text actually on screen.

use std::collections::HashMap;

use lanhua_data::lang::LangClass;
use lanhua_data::model::StringEntry;

#[derive(Debug, Default)]
pub struct StringTable {
    by_id: HashMap<String, (String, LangClass)>,
    by_text: HashMap<String, LangClass>,
    en_by_text: HashMap<String, String>,
}

impl StringTable {
    pub fn from_entries(entries: &[StringEntry]) -> StringTable {
        let mut table = StringTable::default();
        for e in entries {
            table.by_id.insert(e.id.clone(), (e.text.clone(), e.lang));
            table.by_text.entry(e.text.clone()).or_insert(e.lang);
            if let Some(en) = &e.en {
                table
                    .en_by_text
                    .entry(e.text.clone())
                    .or_insert_with(|| en.clone());
            }
        }
        table
    }

    /// Look up a string by its stable location id.
    pub fn lookup(&self, id: &str) -> Option<(&str, LangClass)> {
        self.by_id.get(id).map(|(t, l)| (t.as_str(), *l))
    }

    /// The classified source language of an exact text, when the
    /// text is a located corpus string.
    pub fn lang_of_text(&self, text: &str) -> Option<LangClass> {
        self.by_text.get(text).copied()
    }

    /// The text to display for a corpus string: its QA-clean
    /// English translation when the bundle carries one, the
    /// source text otherwise.
    pub fn display_text<'a>(&'a self, source: &'a str) -> &'a str {
        self.en_by_text
            .get(source)
            .map(String::as_str)
            .unwrap_or(source)
    }

    /// Whether [`StringTable::display_text`] would substitute an
    /// English translation for this source text.
    pub fn is_translated(&self, source: &str) -> bool {
        self.en_by_text.contains_key(source)
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// Short stable label for a language class (debug overlay).
pub fn lang_label(lang: LangClass) -> &'static str {
    match lang {
        LangClass::Jp => "jp",
        LangClass::CnSimplified => "cn_simplified",
        LangClass::HanUndetermined => "han_undetermined",
        LangClass::Mixed => "mixed",
        LangClass::Kr => "kr",
        LangClass::NonCjk => "non_cjk",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, text: &str, lang: LangClass) -> StringEntry {
        StringEntry {
            id: id.to_string(),
            source: "db".to_string(),
            text: text.to_string(),
            lang,
            evidence: 0,
            en: None,
        }
    }

    #[test]
    fn lookup_by_id_and_text() {
        let t = StringTable::from_entries(&[entry("ce:1:cmd:0:s0", "開く", LangClass::Jp)]);
        assert_eq!(t.lookup("ce:1:cmd:0:s0"), Some(("開く", LangClass::Jp)));
        assert_eq!(t.lang_of_text("開く"), Some(LangClass::Jp));
        assert_eq!(t.lookup("nope"), None);
        assert_eq!(lang_label(LangClass::HanUndetermined), "han_undetermined");
    }

    #[test]
    fn display_prefers_translation_and_falls_back() {
        let mut translated = entry("ce:1:cmd:0:s0", "あああ", LangClass::Jp);
        translated.en = Some("Aah...".to_string());
        let plain = entry("ce:1:cmd:1:s0", "開く", LangClass::Jp);
        let t = StringTable::from_entries(&[translated, plain]);
        assert_eq!(t.display_text("あああ"), "Aah...");
        assert!(t.is_translated("あああ"));
        assert_eq!(t.display_text("開く"), "開く");
        assert!(!t.is_translated("開く"));
        assert_eq!(t.display_text("not in the table"), "not in the table");
    }
}
