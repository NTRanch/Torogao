//! CSV content tables (S3): loaders for the 18 censused schemas.
//!
//! Schemas are exactly the per-file schemas of the text census
//! (text/CENSUS section 2): named fields x {ja,en,zh} triples per
//! file, NOT the intake's generic schema. The generic
//! `Category,Key,Index,Value_{ja,en,zh}` schema applies only to
//! LocalText. Every loader validates its header byte-for-byte
//! against the censused header, its row width, and its censused
//! data-row count, plus the gating-relevant fields of its schema
//! (A7: the tables drive rules/gating, so the loader is where the
//! gate-shaped fields are checked):
//!
//! - Fadv `利用` (usage class) must be one of the censused classes
//!   and `頁` (page) must be a non-negative integer or `-`.
//! - Sadv `行番号` (line number) must be a non-negative integer.
//! - LocalText `Index` must be a non-negative integer and the
//!   (Category, Key, Index) triple must be unique.
//! - Prof `キャラID` must carry a numeric character prefix 0..=8.
//! - KabeMes rows must carry the authored EN body text (the nine
//!   lines authored under the Owner ruling of 2026-12-19).
//! - Every row's key field must be non-empty.
//!
//! Row counts per file are the census counts; the corpus total is
//! 6,935 data rows, asserted by the S3 gate battery. The tables are
//! the adopted 0.551 text set (CG-5, 2026-12-25): the 0.470 set's
//! S5 EN completion was carried forward onto the 0.551 rows and
//! the ZH columns were completed by the identical S5 method, so
//! both the JA-present/EN-empty and the JA-present/ZH-empty cell
//! counts are zero. Provenance: `tests/fixtures/README.md`.
//!
//! The scene-embedded strings of level0 + sharedassets0.assets
//! (text outside these 18 CSVs) are censused as the hardcoded-text
//! table at the bottom of this module (CG-6, 2026-12-25).

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

/// The three shipped languages, in censused column order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ja,
    En,
    Zh,
}

/// One named field's text in the three languages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tri {
    pub ja: String,
    pub en: String,
    pub zh: String,
}

impl Tri {
    /// The text for one language.
    #[must_use]
    pub fn get(&self, lang: Lang) -> &str {
        match lang {
            Lang::Ja => &self.ja,
            Lang::En => &self.en,
            Lang::Zh => &self.zh,
        }
    }

    /// Count of (ja, target) pairs where JA is filled but the
    /// target language is empty: the S5 translation-gap shape.
    /// Zero on the completed tables for both EN and ZH.
    fn ja_present_gap(&self, lang: Lang) -> usize {
        usize::from(!self.ja.is_empty() && self.get(lang).is_empty())
    }
}

/// A loader failure: which file, which data row (0-based, `None`
/// for header/file-level failures), and what was wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataError {
    pub file: &'static str,
    pub row: Option<usize>,
    pub message: String,
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.row {
            Some(row) => write!(f, "{} row {}: {}", self.file, row, self.message),
            None => write!(f, "{}: {}", self.file, self.message),
        }
    }
}

impl std::error::Error for DataError {}

fn err(file: &'static str, row: Option<usize>, message: impl Into<String>) -> DataError {
    DataError {
        file,
        row,
        message: message.into(),
    }
}

/// The 18 censused table files, in census order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileId {
    Adv,
    Fadv,
    Handbook,
    KabeMes,
    LocalText,
    LvupSkillEichi,
    LvupSkillFetish,
    LvupSkillHands,
    LvupSkillKaiseki,
    LvupSkillKinshoko,
    LvupSkillMap,
    LvupSkillMenu,
    LvupSkillNyuyoku,
    LvupSkillSeiko,
    LvupSkillSuimin,
    Mes,
    Prof,
    Sadv,
}

impl FileId {
    /// All 18 files, in census order.
    pub const ALL: [FileId; 18] = [
        FileId::Adv,
        FileId::Fadv,
        FileId::Handbook,
        FileId::KabeMes,
        FileId::LocalText,
        FileId::LvupSkillEichi,
        FileId::LvupSkillFetish,
        FileId::LvupSkillHands,
        FileId::LvupSkillKaiseki,
        FileId::LvupSkillKinshoko,
        FileId::LvupSkillMap,
        FileId::LvupSkillMenu,
        FileId::LvupSkillNyuyoku,
        FileId::LvupSkillSeiko,
        FileId::LvupSkillSuimin,
        FileId::Mes,
        FileId::Prof,
        FileId::Sadv,
    ];

    /// The shipped file name.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            FileId::Adv => "Adv_Text_csv.csv",
            FileId::Fadv => "Fadv_Text_csv.csv",
            FileId::Handbook => "Handbook_Text_csv.csv",
            FileId::KabeMes => "KabeMes_Text_csv.csv",
            FileId::LocalText => "LocalText_csv.csv",
            FileId::LvupSkillEichi => "LvupSkill_Eichi_Text_csv.csv",
            FileId::LvupSkillFetish => "LvupSkill_Fetish_Text_csv.csv",
            FileId::LvupSkillHands => "LvupSkill_Hands_Text_csv.csv",
            FileId::LvupSkillKaiseki => "LvupSkill_Kaiseki_Text_csv.csv",
            FileId::LvupSkillKinshoko => "LvupSkill_Kinshoko_Text_csv.csv",
            FileId::LvupSkillMap => "LvupSkill_Map_Text_csv.csv",
            FileId::LvupSkillMenu => "LvupSkill_Menu_Text_csv.csv",
            FileId::LvupSkillNyuyoku => "LvupSkill_Nyuyoku_Text_csv.csv",
            FileId::LvupSkillSeiko => "LvupSkill_Seiko_Text_csv.csv",
            FileId::LvupSkillSuimin => "LvupSkill_Suimin_Text_csv.csv",
            FileId::Mes => "Mes_Text_csv.csv",
            FileId::Prof => "Prof_Text_csv.csv",
            FileId::Sadv => "Sadv_Text_csv.csv",
        }
    }

    /// The censused data-row count (header excluded), 0.551 set.
    #[must_use]
    pub const fn expected_rows(self) -> usize {
        match self {
            FileId::Adv => 921,
            FileId::Fadv => 772,
            FileId::Handbook => 308,
            FileId::KabeMes => 9,
            FileId::LocalText => 739,
            FileId::LvupSkillEichi => 11,
            FileId::LvupSkillFetish => 12,
            FileId::LvupSkillHands => 40,
            FileId::LvupSkillKaiseki => 15,
            FileId::LvupSkillKinshoko => 55,
            FileId::LvupSkillMap => 19,
            FileId::LvupSkillMenu => 378,
            FileId::LvupSkillNyuyoku => 7,
            FileId::LvupSkillSeiko => 10,
            FileId::LvupSkillSuimin => 14,
            FileId::Mes => 373,
            FileId::Prof => 270,
            FileId::Sadv => 2982,
        }
    }
}

/// The exact expected header line for a file, as owned strings
/// (Japanese field names do not const-concatenate in Rust).
#[must_use]
pub fn header_strings(id: FileId) -> Vec<String> {
    fn triples(out: &mut Vec<String>, fields: &[&str]) {
        for field in fields {
            for lang in ["ja", "en", "zh"] {
                out.push(format!("{field}_{lang}"));
            }
        }
    }
    let mut out: Vec<String> = Vec::new();
    match id {
        FileId::Adv => {
            out.push("ID".into());
            triples(&mut out, &["テキスト", "話者"]);
            out.push("_dirty".into());
        }
        FileId::Fadv => {
            out.push("ID".into());
            out.push("利用".into());
            out.push("頁".into());
            let mut fields: Vec<String> = Vec::new();
            for group in ["A", "B", "C"] {
                for n in 1..=4 {
                    fields.push(format!("セリフ{group}{n}"));
                }
            }
            let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
            triples(&mut out, &refs);
            out.push("_dirty".into());
        }
        FileId::Handbook => {
            out.push("ID".into());
            triples(&mut out, &["1行目", "2行目"]);
            out.push("_dirty".into());
        }
        FileId::KabeMes => {
            out.push("定義名前".into());
            triples(&mut out, &["本文"]);
            out.push("_dirty".into());
        }
        FileId::LocalText => {
            for c in [
                "Category", "Key", "Index", "Value_ja", "Value_en", "Value_zh",
            ] {
                out.push(c.into());
            }
        }
        FileId::LvupSkillEichi
        | FileId::LvupSkillFetish
        | FileId::LvupSkillHands
        | FileId::LvupSkillKaiseki
        | FileId::LvupSkillKinshoko
        | FileId::LvupSkillMap
        | FileId::LvupSkillMenu
        | FileId::LvupSkillNyuyoku
        | FileId::LvupSkillSeiko
        | FileId::LvupSkillSuimin => {
            out.push("定義名前".into());
            triples(&mut out, &["名前", "説明", "説明２", "説明３", "説明４"]);
            out.push("_dirty".into());
        }
        FileId::Mes => {
            out.push("ID".into());
            triples(&mut out, &["1行目", "2行目", "3行目"]);
            out.push("_dirty".into());
        }
        FileId::Prof => {
            out.push("キャラID".into());
            out.push("ID".into());
            let fields: Vec<String> = (0..5).map(|n| format!("データ{n}")).collect();
            let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
            triples(&mut out, &refs);
            out.push("_dirty".into());
        }
        FileId::Sadv => {
            out.push("ID".into());
            out.push("行番号".into());
            triples(&mut out, &["会話1", "会話2", "会話3"]);
            out.push("_dirty".into());
        }
    }
    out
}

/// Parse CSV text (UTF-8, optional BOM, comma-delimited, CRLF or
/// LF line endings, RFC-4180 double-quote quoting) into rows of
/// fields. A trailing empty line is ignored; embedded newlines
/// inside quoted fields are honoured.
pub fn parse_csv(file: &'static str, text: &str) -> Result<Vec<Vec<String>>, DataError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut field = String::new();
    let mut row: Vec<String> = Vec::new();
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    let mut field_started = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if !field_started => {
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                field_started = false;
                rows.push(std::mem::take(&mut row));
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
                rows.push(std::mem::take(&mut row));
            }
            _ => {
                field.push(c);
                field_started = true;
            }
        }
    }
    if in_quotes {
        return Err(err(file, None, "unterminated quoted field"));
    }
    if field_started || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    // Drop trailing fully-empty rows (final newline artefacts).
    while rows.last().is_some_and(|r| r.len() == 1 && r[0].is_empty()) {
        rows.pop();
    }
    Ok(rows)
}

/// One parsed file: the validated header plus raw data rows.
/// Typed accessors below interpret the rows per schema.
struct RawTable {
    rows: Vec<Vec<String>>,
}

impl RawTable {
    fn load(id: FileId, text: &str) -> Result<RawTable, DataError> {
        let file = id.file_name();
        let rows = parse_csv(file, text)?;
        let Some((header, data)) = rows.split_first() else {
            return Err(err(file, None, "empty file"));
        };
        let expected = header_strings(id);
        if header.len() != expected.len() || !header.iter().eq(expected.iter()) {
            return Err(err(
                file,
                None,
                format!(
                    "header mismatch: got {} columns, expected {} ({})",
                    header.len(),
                    expected.len(),
                    expected.join("|")
                ),
            ));
        }
        for (i, r) in data.iter().enumerate() {
            if r.len() != expected.len() {
                return Err(err(
                    file,
                    Some(i),
                    format!("row width {} != header width {}", r.len(), expected.len()),
                ));
            }
        }
        if data.len() != id.expected_rows() {
            return Err(err(
                file,
                None,
                format!(
                    "data row count {} != censused {}",
                    data.len(),
                    id.expected_rows()
                ),
            ));
        }
        Ok(RawTable {
            rows: data.to_vec(),
        })
    }

    fn tri(&self, row: usize, col: usize) -> Tri {
        let r = &self.rows[row];
        Tri {
            ja: r[col].clone(),
            en: r[col + 1].clone(),
            zh: r[col + 2].clone(),
        }
    }
}

fn require_key(file: &'static str, row: usize, key: &str) -> Result<(), DataError> {
    if key.trim().is_empty() {
        return Err(err(file, Some(row), "empty key field"));
    }
    Ok(())
}

fn parse_nonneg(file: &'static str, row: usize, field: &str, raw: &str) -> Result<i64, DataError> {
    match raw.trim().parse::<i64>() {
        Ok(v) if v >= 0 => Ok(v),
        _ => Err(err(
            file,
            Some(row),
            format!("{field} must be a non-negative integer, got {raw:?}"),
        )),
    }
}

/// Adv: `ID | テキスト x3 | 話者 x3 | _dirty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvRow {
    pub id: String,
    pub text: Tri,
    pub speaker: Tri,
}

/// Fadv page cell: a page number, or `-` for unpaged rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Numbered(i64),
    Unpaged,
}

/// Fadv: `ID | 利用 | 頁 | セリフ{A,B,C}{1..4} x3 | _dirty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FadvRow {
    pub id: String,
    /// Usage class （利用） — the gating class of the row.
    pub usage: String,
    pub page: Page,
    /// The 12 dialogue slots A1..A4, B1..B4, C1..C4.
    pub lines: [Tri; 12],
}

/// The censused Fadv usage classes. The 0.551 set added `ADV`
/// (42 rows) to the six classes of the 0.470 census.
pub const FADV_USAGES: [&str; 7] = ["呼", "呼2", "前", "後", "枠", "並", "ADV"];

/// Handbook: `ID | 1行目 x3 | 2行目 x3 | _dirty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandbookRow {
    pub id: String,
    pub lines: [Tri; 2],
}

/// KabeMes: `定義名前 | 本文 x3 | _dirty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KabeMesRow {
    pub name: String,
    pub body: Tri,
}

/// LocalText: `Category | Key | Index | Value x3` (no `_dirty`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTextRow {
    pub category: String,
    pub key: String,
    pub index: i64,
    pub value: Tri,
}

/// LvupSkill_*: `定義名前 | 名前 x3 | 説明{,２,３,４} x3 | _dirty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRow {
    pub name: String,
    pub title: Tri,
    pub desc: [Tri; 4],
}

/// One LvupSkill_* file, tagged with which skill family it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillTable {
    pub file: FileId,
    pub rows: Vec<SkillRow>,
}

/// Mes: `ID | 1行目 x3 | 2行目 x3 | 3行目 x3 | _dirty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MesRow {
    pub id: String,
    pub lines: [Tri; 3],
}

/// Prof: `キャラID | ID | データ{0..4} x3 | _dirty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfRow {
    pub chara_id: String,
    /// Numeric character index parsed from `キャラID` (`0_アリナ` -> 0).
    pub chara_index: u32,
    pub id: String,
    pub data: [Tri; 5],
}

/// Sadv: `ID | 行番号 | 会話{1,2,3} x3 | _dirty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SadvRow {
    pub id: String,
    pub line_no: i64,
    pub conv: [Tri; 3],
}

/// All 18 content tables, loaded and validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tables {
    pub adv: Vec<AdvRow>,
    pub fadv: Vec<FadvRow>,
    pub handbook: Vec<HandbookRow>,
    pub kabe_mes: Vec<KabeMesRow>,
    pub local_text: Vec<LocalTextRow>,
    pub skills: Vec<SkillTable>,
    pub mes: Vec<MesRow>,
    pub prof: Vec<ProfRow>,
    pub sadv: Vec<SadvRow>,
}

impl Tables {
    /// Data rows in one file, by census identity.
    #[must_use]
    pub fn row_count(&self, id: FileId) -> usize {
        match id {
            FileId::Adv => self.adv.len(),
            FileId::Fadv => self.fadv.len(),
            FileId::Handbook => self.handbook.len(),
            FileId::KabeMes => self.kabe_mes.len(),
            FileId::LocalText => self.local_text.len(),
            FileId::LvupSkillEichi
            | FileId::LvupSkillFetish
            | FileId::LvupSkillHands
            | FileId::LvupSkillKaiseki
            | FileId::LvupSkillKinshoko
            | FileId::LvupSkillMap
            | FileId::LvupSkillMenu
            | FileId::LvupSkillNyuyoku
            | FileId::LvupSkillSeiko
            | FileId::LvupSkillSuimin => self
                .skills
                .iter()
                .find(|t| t.file == id)
                .map_or(0, |t| t.rows.len()),
            FileId::Mes => self.mes.len(),
            FileId::Prof => self.prof.len(),
            FileId::Sadv => self.sadv.len(),
        }
    }

    /// Total data rows across all 18 files (gate: 6,935).
    #[must_use]
    pub fn total_rows(&self) -> usize {
        FileId::ALL.iter().map(|id| self.row_count(*id)).sum()
    }

    /// JA-filled-but-EN-empty language cells across every triple
    /// in every table: the S5 gap shape. Zero on completed tables.
    #[must_use]
    pub fn ja_present_en_empty_cells(&self) -> usize {
        self.gap_cells(Lang::En)
    }

    /// JA-filled-but-ZH-empty language cells across every triple
    /// in every table: the CG-5b gap shape. Zero on completed
    /// tables.
    #[must_use]
    pub fn ja_present_zh_empty_cells(&self) -> usize {
        self.gap_cells(Lang::Zh)
    }

    fn gap_cells(&self, lang: Lang) -> usize {
        let mut n = 0;
        let mut count = |t: &Tri| n += t.ja_present_gap(lang);
        for r in &self.adv {
            count(&r.text);
            count(&r.speaker);
        }
        for r in &self.fadv {
            for t in &r.lines {
                count(t);
            }
        }
        for r in &self.handbook {
            for t in &r.lines {
                count(t);
            }
        }
        for r in &self.kabe_mes {
            count(&r.body);
        }
        for r in &self.local_text {
            count(&r.value);
        }
        for t in &self.skills {
            for r in &t.rows {
                count(&r.title);
                for d in &r.desc {
                    count(d);
                }
            }
        }
        for r in &self.mes {
            for t in &r.lines {
                count(t);
            }
        }
        for r in &self.prof {
            for t in &r.data {
                count(t);
            }
        }
        for r in &self.sadv {
            for t in &r.conv {
                count(t);
            }
        }
        n
    }

    /// Look up a LocalText value by its (Category, Key, Index).
    #[must_use]
    pub fn local_text(&self, category: &str, key: &str, index: i64, lang: Lang) -> Option<&str> {
        self.local_text
            .iter()
            .find(|r| r.category == category && r.key == key && r.index == index)
            .map(|r| r.value.get(lang))
    }
}

fn load_skill_table(id: FileId, raw: &RawTable) -> Result<SkillTable, DataError> {
    let file = id.file_name();
    let mut rows = Vec::with_capacity(raw.rows.len());
    for (i, _) in raw.rows.iter().enumerate() {
        let name = raw.rows[i][0].clone();
        require_key(file, i, &name)?;
        rows.push(SkillRow {
            name,
            title: raw.tri(i, 1),
            desc: [raw.tri(i, 4), raw.tri(i, 7), raw.tri(i, 10), raw.tri(i, 13)],
        });
    }
    Ok(SkillTable { file: id, rows })
}

/// Load and validate one file's text into the typed tables.
/// `get` supplies the file contents by file name.
fn load_all(get: &dyn Fn(FileId) -> Result<String, DataError>) -> Result<Tables, DataError> {
    let raw = |id: FileId| -> Result<RawTable, DataError> {
        let text = get(id)?;
        RawTable::load(id, &text)
    };

    let adv_raw = raw(FileId::Adv)?;
    let mut adv = Vec::with_capacity(adv_raw.rows.len());
    for i in 0..adv_raw.rows.len() {
        let id = adv_raw.rows[i][0].clone();
        require_key(FileId::Adv.file_name(), i, &id)?;
        adv.push(AdvRow {
            id,
            text: adv_raw.tri(i, 1),
            speaker: adv_raw.tri(i, 4),
        });
    }

    let fadv_raw = raw(FileId::Fadv)?;
    let mut fadv = Vec::with_capacity(fadv_raw.rows.len());
    for i in 0..fadv_raw.rows.len() {
        let file = FileId::Fadv.file_name();
        let id = fadv_raw.rows[i][0].clone();
        require_key(file, i, &id)?;
        let usage = fadv_raw.rows[i][1].clone();
        if !FADV_USAGES.contains(&usage.as_str()) {
            return Err(err(
                file,
                Some(i),
                format!("利用 (usage) {usage:?} is not a censused usage class"),
            ));
        }
        let page_raw = fadv_raw.rows[i][2].trim();
        let page = if page_raw == "-" {
            Page::Unpaged
        } else {
            Page::Numbered(parse_nonneg(file, i, "頁", page_raw)?)
        };
        let mut lines: [Tri; 12] = Default::default();
        for (slot, tri) in lines.iter_mut().enumerate() {
            *tri = fadv_raw.tri(i, 3 + slot * 3);
        }
        fadv.push(FadvRow {
            id,
            usage,
            page,
            lines,
        });
    }

    let handbook_raw = raw(FileId::Handbook)?;
    let mut handbook = Vec::with_capacity(handbook_raw.rows.len());
    for i in 0..handbook_raw.rows.len() {
        let id = handbook_raw.rows[i][0].clone();
        require_key(FileId::Handbook.file_name(), i, &id)?;
        handbook.push(HandbookRow {
            id,
            lines: [handbook_raw.tri(i, 1), handbook_raw.tri(i, 4)],
        });
    }

    let kabe_raw = raw(FileId::KabeMes)?;
    let mut kabe_mes = Vec::with_capacity(kabe_raw.rows.len());
    for i in 0..kabe_raw.rows.len() {
        let file = FileId::KabeMes.file_name();
        let name = kabe_raw.rows[i][0].clone();
        require_key(file, i, &name)?;
        let body = kabe_raw.tri(i, 1);
        if body.en.trim().is_empty() {
            return Err(err(
                file,
                Some(i),
                "KabeMes row lacks its authored EN body text",
            ));
        }
        kabe_mes.push(KabeMesRow { name, body });
    }

    let local_raw = raw(FileId::LocalText)?;
    let mut local_text = Vec::with_capacity(local_raw.rows.len());
    let mut seen: BTreeSet<(String, String, i64)> = BTreeSet::new();
    for i in 0..local_raw.rows.len() {
        let file = FileId::LocalText.file_name();
        let category = local_raw.rows[i][0].clone();
        let key = local_raw.rows[i][1].clone();
        require_key(file, i, &category)?;
        require_key(file, i, &key)?;
        let index = parse_nonneg(file, i, "Index", &local_raw.rows[i][2])?;
        if !seen.insert((category.clone(), key.clone(), index)) {
            return Err(err(
                file,
                Some(i),
                format!("duplicate (Category, Key, Index) = ({category}, {key}, {index})"),
            ));
        }
        local_text.push(LocalTextRow {
            category,
            key,
            index,
            value: local_raw.tri(i, 3),
        });
    }

    let mut skills = Vec::with_capacity(10);
    for id in [
        FileId::LvupSkillEichi,
        FileId::LvupSkillFetish,
        FileId::LvupSkillHands,
        FileId::LvupSkillKaiseki,
        FileId::LvupSkillKinshoko,
        FileId::LvupSkillMap,
        FileId::LvupSkillMenu,
        FileId::LvupSkillNyuyoku,
        FileId::LvupSkillSeiko,
        FileId::LvupSkillSuimin,
    ] {
        skills.push(load_skill_table(id, &raw(id)?)?);
    }

    let mes_raw = raw(FileId::Mes)?;
    let mut mes = Vec::with_capacity(mes_raw.rows.len());
    for i in 0..mes_raw.rows.len() {
        let id = mes_raw.rows[i][0].clone();
        require_key(FileId::Mes.file_name(), i, &id)?;
        mes.push(MesRow {
            id,
            lines: [mes_raw.tri(i, 1), mes_raw.tri(i, 4), mes_raw.tri(i, 7)],
        });
    }

    let prof_raw = raw(FileId::Prof)?;
    let mut prof = Vec::with_capacity(prof_raw.rows.len());
    for i in 0..prof_raw.rows.len() {
        let file = FileId::Prof.file_name();
        let chara_id = prof_raw.rows[i][0].clone();
        require_key(file, i, &chara_id)?;
        let id = prof_raw.rows[i][1].clone();
        require_key(file, i, &id)?;
        let prefix = chara_id.split('_').next().unwrap_or("");
        let chara_index: u32 = match prefix.parse::<u32>() {
            Ok(v) if v <= 8 => v,
            _ => {
                return Err(err(
                    file,
                    Some(i),
                    format!("キャラID {chara_id:?} lacks a character prefix in 0..=8"),
                ));
            }
        };
        prof.push(ProfRow {
            chara_id,
            chara_index,
            id,
            data: [
                prof_raw.tri(i, 2),
                prof_raw.tri(i, 5),
                prof_raw.tri(i, 8),
                prof_raw.tri(i, 11),
                prof_raw.tri(i, 14),
            ],
        });
    }

    let sadv_raw = raw(FileId::Sadv)?;
    let mut sadv = Vec::with_capacity(sadv_raw.rows.len());
    for i in 0..sadv_raw.rows.len() {
        let file = FileId::Sadv.file_name();
        let id = sadv_raw.rows[i][0].clone();
        require_key(file, i, &id)?;
        let line_no = parse_nonneg(file, i, "行番号", &sadv_raw.rows[i][1])?;
        sadv.push(SadvRow {
            id,
            line_no,
            conv: [sadv_raw.tri(i, 2), sadv_raw.tri(i, 5), sadv_raw.tri(i, 8)],
        });
    }

    Ok(Tables {
        adv,
        fadv,
        handbook,
        kabe_mes,
        local_text,
        skills,
        mes,
        prof,
        sadv,
    })
}

/// Load all 18 tables from a directory holding the shipped CSVs.
pub fn load_tables(dir: &Path) -> Result<Tables, DataError> {
    load_all(&|id: FileId| {
        let path: PathBuf = dir.join(id.file_name());
        let bytes = std::fs::read(&path).map_err(|e| {
            err(
                id.file_name(),
                None,
                format!("read {}: {e}", path.display()),
            )
        })?;
        String::from_utf8(bytes).map_err(|e| err(id.file_name(), None, format!("not UTF-8: {e}")))
    })
}

/// Load all 18 tables from in-memory texts (tests, tools).
pub fn load_tables_from(get: &dyn Fn(FileId) -> Option<String>) -> Result<Tables, DataError> {
    load_all(&|id: FileId| get(id).ok_or_else(|| err(id.file_name(), None, "missing table text")))
}

/// The hardcoded-text table file (CG-6): scene-embedded strings
/// from `level0` and `sharedassets0.assets` of the 0.551 tree —
/// the text that ships outside the 18 CSVs above.
pub const HARDCODED_TEXT_FILE: &str = "HardcodedText_csv.csv";

/// The censused hardcoded-text row count (CG-6 census, 2026-12-25):
/// level0 3,061 (2,119 GameObject names, 554 TextMesh texts, 388
/// MonoBehaviour string leaves) + sharedassets0.assets 171
/// (146 GameObject names, 25 TextMesh texts, 0 MonoBehaviour
/// leaves).
pub const HARDCODED_TEXT_ROWS: usize = 3232;

/// One hardcoded string, reconciled to its serialized source:
/// the file it was extracted from, the object path ID inside that
/// file, the serialized class, and the field path of the string
/// inside the object (`m_Name`, `m_Text`, or the MonoBehaviour
/// value path such as `AegiMes[3]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardcodedRow {
    pub source_file: String,
    pub path_id: i64,
    pub class: String,
    pub field_path: String,
    pub text: String,
}

/// The hardcoded-text table, loaded and validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardcodedText {
    pub rows: Vec<HardcodedRow>,
}

impl HardcodedText {
    /// Total rows in the table.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table holds no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Rows from one source file in one serialized class.
    #[must_use]
    pub fn count(&self, source_file: &str, class: &str) -> usize {
        self.rows
            .iter()
            .filter(|r| r.source_file == source_file && r.class == class)
            .count()
    }

    /// Look up one string by its full source key.
    #[must_use]
    pub fn get(&self, source_file: &str, path_id: i64, field_path: &str) -> Option<&str> {
        self.rows
            .iter()
            .find(|r| {
                r.source_file == source_file && r.path_id == path_id && r.field_path == field_path
            })
            .map(|r| r.text.as_str())
    }
}

/// Parse and validate the hardcoded-text table text. The header
/// must be exactly `SourceFile,PathId,Class,FieldPath,Text`, the
/// (SourceFile, PathId, FieldPath) key must be unique, every key
/// field and every text must be non-empty, and the row count must
/// equal the CG-6 census count.
pub fn hardcoded_text_from(text: &str) -> Result<HardcodedText, DataError> {
    let file = HARDCODED_TEXT_FILE;
    let rows = parse_csv(file, text)?;
    let Some((header, data)) = rows.split_first() else {
        return Err(err(file, None, "empty file"));
    };
    let expected: Vec<String> = ["SourceFile", "PathId", "Class", "FieldPath", "Text"]
        .iter()
        .map(ToString::to_string)
        .collect();
    if header != &expected {
        return Err(err(
            file,
            None,
            format!("header mismatch: got {}", header.join("|")),
        ));
    }
    if data.len() != HARDCODED_TEXT_ROWS {
        return Err(err(
            file,
            None,
            format!(
                "data row count {} != censused {HARDCODED_TEXT_ROWS}",
                data.len()
            ),
        ));
    }
    let mut seen: BTreeSet<(String, i64, String)> = BTreeSet::new();
    let mut out = Vec::with_capacity(data.len());
    for (i, r) in data.iter().enumerate() {
        if r.len() != expected.len() {
            return Err(err(
                file,
                Some(i),
                format!("row width {} != header width {}", r.len(), expected.len()),
            ));
        }
        let path_id: i64 = r[1].trim().parse().map_err(|_| {
            err(
                file,
                Some(i),
                format!("PathId {:?} is not an integer", r[1]),
            )
        })?;
        for (name, v) in [
            ("SourceFile", &r[0]),
            ("Class", &r[2]),
            ("FieldPath", &r[3]),
        ] {
            if v.trim().is_empty() {
                return Err(err(file, Some(i), format!("empty {name} field")));
            }
        }
        // Text is checked untrimmed: a single-space string is a
        // real serialized value (layout spacer TextMesh slots).
        if r[4].is_empty() {
            return Err(err(file, Some(i), "empty Text field"));
        }
        if !seen.insert((r[0].clone(), path_id, r[3].clone())) {
            return Err(err(
                file,
                Some(i),
                format!(
                    "duplicate (SourceFile, PathId, FieldPath) = ({}, {path_id}, {})",
                    r[0], r[3]
                ),
            ));
        }
        out.push(HardcodedRow {
            source_file: r[0].clone(),
            path_id,
            class: r[2].clone(),
            field_path: r[3].clone(),
            text: r[4].clone(),
        });
    }
    Ok(HardcodedText { rows: out })
}

/// Load the hardcoded-text table from a directory holding it
/// (the gate fixtures keep it under `tests/fixtures/hardcoded/`,
/// outside the prove gate's declared 27-asset population of
/// `tests/fixtures/csv/` + `tests/fixtures/s1-in/`).
pub fn load_hardcoded_text(dir: &Path) -> Result<HardcodedText, DataError> {
    let path: PathBuf = dir.join(HARDCODED_TEXT_FILE);
    let bytes = std::fs::read(&path).map_err(|e| {
        err(
            HARDCODED_TEXT_FILE,
            None,
            format!("read {}: {e}", path.display()),
        )
    })?;
    let text = String::from_utf8(bytes)
        .map_err(|e| err(HARDCODED_TEXT_FILE, None, format!("not UTF-8: {e}")))?;
    hardcoded_text_from(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn census_counts_sum_to_gate_total() {
        let total: usize = FileId::ALL.iter().map(|id| id.expected_rows()).sum();
        assert_eq!(total, 6935);
        assert_eq!(FileId::ALL.len(), 18);
    }

    #[test]
    fn headers_have_censused_widths() {
        let widths: Vec<usize> = FileId::ALL
            .iter()
            .map(|id| header_strings(*id).len())
            .collect();
        assert_eq!(
            widths,
            vec![
                8, 40, 8, 5, 6, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 11, 18, 12
            ]
        );
    }

    #[test]
    fn csv_parser_handles_bom_crlf_and_quotes() {
        let rows = parse_csv("t", "\u{feff}a,b\r\n\"x,\"\"y\"\"\",z\r\n").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], vec!["a".to_string(), "b".to_string()]);
        assert_eq!(rows[1], vec!["x,\"y\"".to_string(), "z".to_string()]);
    }

    #[test]
    fn csv_parser_rejects_unterminated_quote() {
        assert!(parse_csv("t", "\"open").is_err());
    }

    /// Build a synthetic full corpus: correct headers and row
    /// counts, minimal valid gating fields. Proves the loaders
    /// accept a schema-clean corpus and account every row.
    fn synthetic(id: FileId) -> String {
        let header = header_strings(id).join(",");
        let mut out = String::from("\u{feff}");
        out.push_str(&header);
        out.push_str("\r\n");
        for n in 0..id.expected_rows() {
            let row: Vec<String> = match id {
                FileId::Fadv => {
                    let mut r = vec![format!("F{n}"), "呼".into(), "-".into()];
                    r.resize(40, String::new());
                    r
                }
                FileId::Sadv => {
                    let mut r = vec![format!("S{n}"), "0".into()];
                    r.resize(12, String::new());
                    r
                }
                FileId::LocalText => {
                    vec![
                        "UI".into(),
                        format!("K{n}"),
                        "0".into(),
                        String::new(),
                        String::new(),
                        String::new(),
                    ]
                }
                FileId::Prof => {
                    let mut r = vec!["0_テスト".into(), format!("P{n}")];
                    r.resize(18, String::new());
                    r
                }
                FileId::KabeMes => {
                    vec![
                        format!("壁穴_勝利_S1_{n:02}"),
                        String::new(),
                        "authored".into(),
                        String::new(),
                        String::new(),
                    ]
                }
                _ => {
                    let width = header_strings(id).len();
                    let mut r = vec![format!("K{n}")];
                    r.resize(width, String::new());
                    r
                }
            };
            out.push_str(&row.join(","));
            out.push_str("\r\n");
        }
        out
    }

    #[test]
    fn synthetic_corpus_loads_and_accounts_6935() {
        let tables = load_tables_from(&|id| Some(synthetic(id))).unwrap();
        assert_eq!(tables.total_rows(), 6935);
        for id in FileId::ALL {
            assert_eq!(
                tables.row_count(id),
                id.expected_rows(),
                "{}",
                id.file_name()
            );
        }
        assert_eq!(tables.ja_present_en_empty_cells(), 0);
        assert_eq!(tables.ja_present_zh_empty_cells(), 0);
    }

    #[test]
    fn loader_rejects_wrong_header() {
        let bad = synthetic(FileId::Mes).replacen("1行目_ja", "WRONG", 1);
        let res = load_tables_from(&|id| {
            if id == FileId::Mes {
                Some(bad.clone())
            } else {
                Some(synthetic(id))
            }
        });
        let e = res.unwrap_err();
        assert_eq!(e.file, FileId::Mes.file_name());
    }

    #[test]
    fn loader_rejects_bad_fadv_usage() {
        let bad = synthetic(FileId::Fadv).replacen(",呼,", ",謎,", 1);
        let res = load_tables_from(&|id| {
            if id == FileId::Fadv {
                Some(bad.clone())
            } else {
                Some(synthetic(id))
            }
        });
        assert!(res.unwrap_err().message.contains("usage"));
    }

    #[test]
    fn loader_rejects_wrong_row_count() {
        let mut bad = synthetic(FileId::Mes);
        bad.push_str("EXTRA,,,,,,,,,,\r\n");
        let res = load_tables_from(&|id| {
            if id == FileId::Mes {
                Some(bad.clone())
            } else {
                Some(synthetic(id))
            }
        });
        assert!(res.unwrap_err().message.contains("row count"));
    }
}
