//! Text data layer (S5): the Localization table and the
//! dialogue text tables, with their loaders.
//!
//! Data of record lives in the title crate:
//! `crates/torogao-hypnosis/data/text/localization.tsv` (the
//! Localization table ingested whole, estate-normalised UTF-8,
//! plus three build-added Evt rows) and
//! `crates/torogao-hypnosis/data/dialogue/dialogue.tsv` (the
//! 731-cell dialogue population keyed by (graph, node file)).
//! Both files are tab-separated with backslash escaping
//! (`\\`, `\t`, `\r`, `\n`) so every cell is one physical field.
//!
//! Encoding note: the extraction seat's `.txt` export of the
//! Localization TextAsset is corrupt (every byte >= 0x80 was
//! replaced by `?` in the export chain). The tables here were
//! built from the bundle's raw TextAsset bytes (UTF-16LE with
//! BOM), which decode cleanly; sampled rows were verified
//! semantically against the EN column (e.g. `ShenMiShangDIan`:
//! CN 神秘商店 / JP 謎の店 / KR 신비한 상점 = "Mystery shop").
//!
//! `ChatDes` is editor-side node description (ruled not
//! player-facing in the S5 translation record) and is excluded
//! from these tables by name: no loader surface reads it.

/// One of the five shipped languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// Simplified Chinese (source language of record).
    Cn,
    /// English.
    En,
    /// Japanese.
    Jp,
    /// Traditional Chinese (Hong Kong).
    Hk,
    /// Korean.
    Kr,
}

/// A five-language text cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextCell {
    pub cn: String,
    pub en: String,
    pub jp: String,
    pub hk: String,
    pub kr: String,
}

impl TextCell {
    /// The text in `language`.
    pub fn get(&self, language: Language) -> &str {
        match language {
            Language::Cn => &self.cn,
            Language::En => &self.en,
            Language::Jp => &self.jp,
            Language::Hk => &self.hk,
            Language::Kr => &self.kr,
        }
    }

    /// True when every language is empty (structurally empty).
    pub fn is_empty_all(&self) -> bool {
        [&self.cn, &self.en, &self.jp, &self.hk, &self.kr]
            .iter()
            .all(|s| s.trim().is_empty())
    }
}

/// One Localization row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizationRow {
    pub id: String,
    pub text: TextCell,
    /// True for rows the build added (the Evt1/Evt2/Evt3 rows the
    /// source table lacks); false for rows shipped in the source.
    pub build_added: bool,
}

/// The Localization table: UI/system text keyed by ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizationTable {
    rows: Vec<LocalizationRow>,
}

/// Where a dialogue cell's EN text came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnOrigin {
    /// EN as shipped in the source.
    Shipped,
    /// EN produced by the S5 translation pass (class (b)).
    Translated,
    /// Shipped EN replaced by the S5 review pass.
    ReviewReplacement,
    /// No EN: the cell is structurally empty (class (c)).
    None,
}

/// One dialogue text cell, keyed by (graph, node identity).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogueCell {
    pub graph: String,
    pub node_file: String,
    pub node_pathid: i64,
    pub node_name: String,
    pub speaker: String,
    pub char_id: String,
    /// Census class: `a` CN+EN present, `b` CN present EN empty
    /// (translation workload), `c` empty in all languages,
    /// `d` CN empty with other languages present.
    pub class: char,
    pub en_origin: EnOrigin,
    pub text: TextCell,
}

/// The dialogue text table for the whole population.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogueTable {
    cells: Vec<DialogueCell>,
}

fn unescape(field: &str) -> Result<String, String> {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            other => return Err(format!("bad escape in field {field:?}: \\{other:?}")),
        }
    }
    Ok(out)
}

fn parse_rows(text: &str, header: &[&str]) -> Result<Vec<Vec<String>>, String> {
    let mut lines = text.lines();
    let first = lines.next().ok_or("empty table")?;
    let got: Vec<&str> = first.split('\t').collect();
    if got != header {
        return Err(format!("header mismatch: got {got:?}, want {header:?}"));
    }
    let mut rows = Vec::new();
    for (i, line) in lines.enumerate() {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != header.len() {
            return Err(format!(
                "row {} has {} fields, want {}",
                i + 2,
                fields.len(),
                header.len()
            ));
        }
        rows.push(
            fields
                .iter()
                .map(|f| unescape(f))
                .collect::<Result<_, _>>()?,
        );
    }
    Ok(rows)
}

impl LocalizationTable {
    /// Parse the estate-normalised TSV form.
    pub fn from_tsv(text: &str) -> Result<Self, String> {
        let raw = parse_rows(text, &["id", "cn", "en", "jp", "hk", "kr", "origin"])?;
        let mut rows = Vec::with_capacity(raw.len());
        for mut f in raw {
            let origin = f.pop().unwrap();
            let build_added = match origin.as_str() {
                "shipped" => false,
                "build-added" => true,
                other => return Err(format!("unknown origin {other:?}")),
            };
            let kr = f.pop().unwrap();
            let hk = f.pop().unwrap();
            let jp = f.pop().unwrap();
            let en = f.pop().unwrap();
            let cn = f.pop().unwrap();
            let id = f.pop().unwrap();
            rows.push(LocalizationRow {
                id,
                text: TextCell { cn, en, jp, hk, kr },
                build_added,
            });
        }
        Ok(Self { rows })
    }

    pub fn rows(&self) -> &[LocalizationRow] {
        &self.rows
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Look up a row by its Localization ID.
    pub fn row(&self, id: &str) -> Option<&LocalizationRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// Look up one string by ID and language.
    pub fn get(&self, id: &str, language: Language) -> Option<&str> {
        self.row(id).map(|r| r.text.get(language))
    }
}

impl DialogueTable {
    /// Parse the estate-normalised TSV form.
    pub fn from_tsv(text: &str) -> Result<Self, String> {
        let raw = parse_rows(
            text,
            &[
                "graph",
                "node_file",
                "node_pathid",
                "node_name",
                "speaker",
                "char_id",
                "class",
                "en_origin",
                "cn",
                "en",
                "jp",
                "hk",
                "kr",
            ],
        )?;
        let mut cells = Vec::with_capacity(raw.len());
        for f in raw {
            let class = match f[6].as_str() {
                "a" => 'a',
                "b" => 'b',
                "c" => 'c',
                "d" => 'd',
                other => return Err(format!("unknown class {other:?}")),
            };
            let en_origin = match f[7].as_str() {
                "shipped" => EnOrigin::Shipped,
                "translated" => EnOrigin::Translated,
                "review-replacement" => EnOrigin::ReviewReplacement,
                "none" => EnOrigin::None,
                other => return Err(format!("unknown en_origin {other:?}")),
            };
            cells.push(DialogueCell {
                graph: f[0].clone(),
                node_file: f[1].clone(),
                node_pathid: f[2]
                    .parse::<i64>()
                    .map_err(|e| format!("bad node_pathid {:?}: {e}", f[2]))?,
                node_name: f[3].clone(),
                speaker: f[4].clone(),
                char_id: f[5].clone(),
                class,
                en_origin,
                text: TextCell {
                    cn: f[8].clone(),
                    en: f[9].clone(),
                    jp: f[10].clone(),
                    hk: f[11].clone(),
                    kr: f[12].clone(),
                },
            });
        }
        Ok(Self { cells })
    }

    pub fn cells(&self) -> &[DialogueCell] {
        &self.cells
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Look up a cell by its (graph, node file) identity — the
    /// same identity the S1 importer keys frozen graphs by.
    pub fn get(&self, graph: &str, node_file: &str) -> Option<&DialogueCell> {
        self.cells
            .iter()
            .find(|c| c.graph == graph && c.node_file == node_file)
    }

    /// Cells whose CN source is present (the S5 gate population).
    pub fn source_present_count(&self) -> usize {
        self.cells
            .iter()
            .filter(|c| !c.text.cn.trim().is_empty())
            .count()
    }

    /// Source-present cells carrying EN (the S5 gate numerator).
    pub fn en_filled_source_present_count(&self) -> usize {
        self.cells
            .iter()
            .filter(|c| !c.text.cn.trim().is_empty() && !c.text.en.trim().is_empty())
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescape_round_trips_control_characters() {
        assert_eq!(unescape("a\\tb\\r\\nc\\\\d").unwrap(), "a\tb\r\nc\\d");
        assert!(unescape("bad\\x").is_err());
    }

    #[test]
    fn localization_parses_and_looks_up() {
        let tsv =
            "id\tcn\ten\tjp\thk\tkr\torigin\nEvt1\t事件1\tEvent 1\t事件1\t事件1\t\tbuild-added\n";
        let table = LocalizationTable::from_tsv(tsv).unwrap();
        assert_eq!(table.len(), 1);
        assert_eq!(table.get("Evt1", Language::En), Some("Event 1"));
        assert!(table.row("Evt1").unwrap().build_added);
    }

    #[test]
    fn dialogue_parses_and_counts() {
        let tsv = "graph\tnode_file\tnode_pathid\tnode_name\tspeaker\tchar_id\tclass\ten_origin\tcn\ten\tjp\thk\tkr\nG\tf.json\t-3\tChat\tS\tS\tb\ttranslated\t你好\tHello\t\t\t\n";
        let table = DialogueTable::from_tsv(tsv).unwrap();
        assert_eq!(table.len(), 1);
        assert_eq!(table.source_present_count(), 1);
        assert_eq!(table.en_filled_source_present_count(), 1);
        assert_eq!(table.get("G", "f.json").unwrap().node_pathid, -3);
    }
}
