//! B4 consolidated-translation attachment.
//!
//! The consolidated B4 table (`translations_full.jsonl`, one row
//! per distinct corpus text) is produced by the translation lane,
//! outside convert. `--translations` folds it into the string
//! table at convert time: every string entry whose text carries
//! a `translated` disposition gains the row's English text as its
//! `en`; `passthrough` rows (asset identifiers, rule-disposed)
//! attach nothing.
//!
//! The fold is strict. The table was built from the string
//! table's distinct texts, so every row's text must exist in the
//! extracted entries; a row that matches nothing means the two
//! artefacts disagree, and convert fails rather than shipping a
//! silently partial fold. Duplicate row texts are likewise an
//! error (the table is keyed by distinct text).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use lanhua_data::model::StringEntry;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Counts from one translation fold, recorded in the manifest.
pub struct TranslationFold {
    pub file_name: String,
    pub file_sha256: String,
    pub rows: u64,
    pub translated_rows: u64,
    pub passthrough_rows: u64,
    pub entries_attached: u64,
}

/// Load the consolidated table at `path` and attach its English
/// translations to `strings` in place.
pub fn attach(strings: &mut [StringEntry], path: &Path) -> Result<TranslationFold, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let file_sha256 = sha256_hex(&bytes);
    let text = String::from_utf8(bytes)
        .map_err(|e| format!("{}: not valid UTF-8: {e}", path.display()))?;

    let mut en_by_text: BTreeMap<String, String> = BTreeMap::new();
    let mut row_texts: Vec<String> = Vec::new();
    let mut fold = TranslationFold {
        file_name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        file_sha256,
        rows: 0,
        translated_rows: 0,
        passthrough_rows: 0,
        entries_attached: 0,
    };
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let at = format!("{} line {}", path.display(), i + 1);
        let row: Value = serde_json::from_str(line).map_err(|e| format!("{at}: {e}"))?;
        let src = row["text"]
            .as_str()
            .ok_or_else(|| format!("{at}: row has no string `text`"))?;
        let disposition = row["disposition"]
            .as_str()
            .ok_or_else(|| format!("{at}: row has no string `disposition`"))?;
        fold.rows += 1;
        row_texts.push(src.to_string());
        match disposition {
            "translated" => {
                let en = row["en"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("{at}: translated row has no non-empty `en`"))?;
                if en_by_text.insert(src.to_string(), en.to_string()).is_some() {
                    return Err(format!("{at}: duplicate translated text row"));
                }
                fold.translated_rows += 1;
            }
            "passthrough" => {
                fold.passthrough_rows += 1;
            }
            other => {
                return Err(format!("{at}: unknown disposition {other:?}"));
            }
        }
    }

    // Strict reconciliation: every row text must be a string-table
    // text, or the table and the corpus have drifted apart.
    let known: HashSet<&str> = strings.iter().map(|e| e.text.as_str()).collect();
    for src in &row_texts {
        if !known.contains(src.as_str()) {
            return Err(format!(
                "{}: translation row text not present in the string table: {src:?}",
                path.display()
            ));
        }
    }

    for e in strings.iter_mut() {
        if let Some(en) = en_by_text.get(&e.text) {
            e.en = Some(en.clone());
            fold.entries_attached += 1;
        }
    }
    Ok(fold)
}
