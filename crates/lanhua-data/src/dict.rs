//! Typed views over the embedded dictionary snapshot.
//!
//! The bundle carries the adaptation leg's two dictionaries
//! verbatim (canonicalised JSON). Validation reads them through
//! these minimal views — only the fields the checks consume are
//! modelled, and serde ignores the rest.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::error::{DataResult, validation};

#[derive(Debug, Deserialize)]
pub struct DbDict {
    pub databases: std::collections::BTreeMap<String, DbDictDb>,
}

#[derive(Debug, Deserialize)]
pub struct DbDictDb {
    pub types: Vec<DbDictType>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DbDictType {
    pub id: i64,
    pub record_count: u64,
    pub fields: Vec<DbDictField>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DbDictField {
    pub idx: i64,
    pub storage: String,
    /// Null exactly for the "unknown"-storage fields (the 35
    /// fields past the end of their type's `field_info`).
    pub storage_ordinal: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct CmdDict {
    corpus: CmdCorpus,
    codes: std::collections::BTreeMap<String, serde_json::Value>,
    route_commands: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct CmdCorpus {
    commands_total: u64,
    common_event_commands: u64,
    map_page_commands: u64,
}

/// The database dictionary's view of one database, by name.
pub fn db_types(dict: &serde_json::Value, db_name: &str) -> DataResult<Vec<DbDictType>> {
    let parsed: DbDict = serde_json::from_value(dict.clone())?;
    match parsed.databases.get(db_name) {
        Some(db) => Ok(db.types.clone()),
        None => Err(validation(format!(
            "database dictionary has no entry for {db_name}"
        ))),
    }
}

/// The command dictionary's censused command-code set.
pub fn command_codes(dict: &serde_json::Value) -> DataResult<BTreeSet<i64>> {
    let parsed: CmdDict = serde_json::from_value(dict.clone())?;
    parsed
        .codes
        .keys()
        .map(|k| {
            k.parse::<i64>()
                .map_err(|_| validation(format!("command dictionary: non-numeric code key {k}")))
        })
        .collect()
}

/// The command dictionary's censused route-command id set.
pub fn route_ids(dict: &serde_json::Value) -> DataResult<BTreeSet<i64>> {
    let parsed: CmdDict = serde_json::from_value(dict.clone())?;
    parsed
        .route_commands
        .keys()
        .map(|k| {
            k.parse::<i64>().map_err(|_| {
                validation(format!("command dictionary: non-numeric route id key {k}"))
            })
        })
        .collect()
}

/// The command dictionary's corpus totals:
/// (all commands, common-event commands, map-page commands).
pub fn corpus_totals(dict: &serde_json::Value) -> DataResult<(u64, u64, u64)> {
    let parsed: CmdDict = serde_json::from_value(dict.clone())?;
    Ok((
        parsed.corpus.commands_total,
        parsed.corpus.common_event_commands,
        parsed.corpus.map_page_commands,
    ))
}
