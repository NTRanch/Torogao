//! The leg-1 string table (B4): every located string in the
//! corpus with its source-language classification. Text binds by
//! entry id here, so when the B4 English translation lands it
//! slots into this table without code changes; until then the
//! renderer shows the best available language (the corpus ships a
//! competent English localization for its text files — see the
//! translation record) and the debug overlay names the source
//! language of the text on screen.

use std::collections::HashMap;

use lanhua_data::lang::LangClass;
use lanhua_data::model::StringEntry;

#[derive(Debug, Default)]
pub struct StringTable {
    by_id: HashMap<String, (String, LangClass)>,
    by_text: HashMap<String, LangClass>,
}

impl StringTable {
    pub fn from_entries(entries: &[StringEntry]) -> StringTable {
        let mut table = StringTable::default();
        for e in entries {
            table.by_id.insert(e.id.clone(), (e.text.clone(), e.lang));
            table.by_text.entry(e.text.clone()).or_insert(e.lang);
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
}
