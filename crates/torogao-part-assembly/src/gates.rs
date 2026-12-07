//! The dual-gate report: per-part rows and whole-assembly
//! rows, every one named, the verdict the conjunction of all
//! of them. A clean assembly in a run whose planted controls
//! did not trip is UNVERIFIED, not PASS — the controls live in
//! this crate's tests and in the lane record, by design.

use serde_json::{Value, json};

/// Whether a gate row judges one part or the whole assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateScope {
    /// One named part.
    Part,
    /// The assembled whole.
    Whole,
}

/// One gate row.
#[derive(Debug, Clone, PartialEq)]
pub struct GateRow {
    /// The gate's name (e.g. `PIVOT_RESOLVES`).
    pub gate: &'static str,
    /// Part or whole.
    pub scope: GateScope,
    /// The part judged, for part-scope rows.
    pub part: Option<String>,
    /// True when the gate held.
    pub passed: bool,
    /// The measured evidence, in plain words.
    pub detail: String,
}

impl GateRow {
    /// A part-scope row.
    pub fn part(gate: &'static str, part: &str, passed: bool, detail: impl Into<String>) -> Self {
        GateRow {
            gate,
            scope: GateScope::Part,
            part: Some(part.to_string()),
            passed,
            detail: detail.into(),
        }
    }

    /// A whole-assembly row.
    pub fn whole(gate: &'static str, passed: bool, detail: impl Into<String>) -> Self {
        GateRow {
            gate,
            scope: GateScope::Whole,
            part: None,
            passed,
            detail: detail.into(),
        }
    }
}

/// The gate report for one assembly.
#[derive(Debug, Clone, PartialEq)]
pub struct GateReport {
    /// Medium class of the assembly (`3d`, `live2d`, `2d-flat`,
    /// `pixel`, `2.5d`).
    pub medium: String,
    /// Subject name from the spec.
    pub subject: String,
    /// Every row, in deterministic order: part rows in stack
    /// order, then whole rows in gate order.
    pub rows: Vec<GateRow>,
}

impl GateReport {
    /// True when every row passed.
    pub fn passed(&self) -> bool {
        self.rows.iter().all(|row| row.passed)
    }

    /// The failing rows, in report order.
    pub fn failures(&self) -> Vec<&GateRow> {
        self.rows.iter().filter(|row| !row.passed).collect()
    }

    /// The report as its JSON document (`part-assembly-gates/1`).
    pub fn to_document(&self, assembly_hash: &str) -> Value {
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|row| {
                json!({
                    "gate": row.gate,
                    "scope": match row.scope {
                        GateScope::Part => "part",
                        GateScope::Whole => "whole",
                    },
                    "part": row.part,
                    "status": if row.passed { "pass" } else { "fail" },
                    "detail": row.detail,
                })
            })
            .collect();
        json!({
            "format": "part-assembly-gates/1",
            "spec_version": 1,
            "medium": self.medium,
            "subject": self.subject,
            "assembly_hash": assembly_hash,
            "verdict": if self.passed() { "pass" } else { "fail" },
            "rows": rows,
        })
    }
}
