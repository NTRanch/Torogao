//! Typed views over the bundle's embedded command dictionary.
//!
//! The interpreter classifies every command code against the
//! adaptation leg's dictionary (carried verbatim in the bundle's
//! DICT section): the entry's name, confidence, corpus count, and
//! argument layout are what a stub report attaches, so a stub is
//! never just a number — it names what is unimplemented and how
//! much of the corpus it carries.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::error::RuntimeResult;

/// One command code's dictionary entry.
#[derive(Debug, Clone, PartialEq)]
pub struct CodeEntry {
    pub code: i64,
    pub name_en: String,
    pub confidence: String,
    pub corpus_count: u64,
    pub arg_layout: String,
}

/// One route command id's dictionary entry.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteEntry {
    pub id: i64,
    pub corpus_count: u64,
}

#[derive(Debug, Deserialize)]
struct CmdDict {
    codes: BTreeMap<String, CodeJson>,
    route_commands: BTreeMap<String, RouteJson>,
}

#[derive(Debug, Deserialize)]
struct CodeJson {
    count: u64,
    name_en: String,
    confidence: String,
    arg_layout: String,
}

#[derive(Debug, Deserialize)]
struct RouteJson {
    count: u64,
}

/// The command dictionary, indexed by code / route id.
#[derive(Debug, Clone, Default)]
pub struct Dictionary {
    pub codes: BTreeMap<i64, CodeEntry>,
    pub routes: BTreeMap<i64, RouteEntry>,
}

impl Dictionary {
    /// Parse the bundle's embedded command dictionary document.
    pub fn from_bundle_json(value: &serde_json::Value) -> RuntimeResult<Dictionary> {
        let parsed: CmdDict = serde_json::from_value(value.clone())?;
        let mut codes = BTreeMap::new();
        for (k, v) in parsed.codes {
            let code: i64 = k.parse().map_err(|_| crate::error::RuntimeError::Io {
                message: format!("command dictionary: non-numeric code key {k}"),
            })?;
            codes.insert(
                code,
                CodeEntry {
                    code,
                    name_en: v.name_en,
                    confidence: v.confidence,
                    corpus_count: v.count,
                    arg_layout: v.arg_layout,
                },
            );
        }
        let mut routes = BTreeMap::new();
        for (k, v) in parsed.route_commands {
            let id: i64 = k.parse().map_err(|_| crate::error::RuntimeError::Io {
                message: format!("command dictionary: non-numeric route id key {k}"),
            })?;
            routes.insert(
                id,
                RouteEntry {
                    id,
                    corpus_count: v.count,
                },
            );
        }
        Ok(Dictionary { codes, routes })
    }

    /// The entry for a command code, if the dictionary knows it.
    pub fn code(&self, code: i64) -> Option<&CodeEntry> {
        self.codes.get(&code)
    }
}
