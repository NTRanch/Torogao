//! The headless corpus walk (DESIGN.md §8, gate 4 in miniature).
//!
//! The walk runs every common event in corpus order, then a
//! representative map-event set (Map000 in full — it carries the
//! game's init events — plus every `map_stride`-th map), each as
//! a top-level instance against one shared, evolving game state.
//! It is a *coverage instrument*: it measures how far the proven
//! command tiers carry the real corpus, per code, with every stub
//! and state error named. It is not a playthrough — page
//! activation conditions are not evaluated, waits pass instantly,
//! choices take the first option, and there is no presentation.
//!
//! Determinism: iteration order is fully determined by the
//! corpus (BTreeMap indices, corpus order), state is sparse-map
//! based with canonical serialisation, and the walk's final state
//! hash must be identical across runs.

use std::collections::BTreeMap;

use lanhua_data::GameData;
use serde::Serialize;

use crate::error::RuntimeResult;
use crate::interp::Machine;

/// Walk parameters.
#[derive(Debug, Clone)]
pub struct WalkConfig {
    /// Per-instance step fuel.
    pub per_event_steps: u64,
    /// Stop starting new top-level runs once the walk's total
    /// step count passes this budget (0 = no budget).
    pub total_step_budget: u64,
    /// Maximum common-event call depth.
    pub max_call_depth: usize,
    /// Map sampling stride for phase B (1 = every map).
    pub map_stride: usize,
}

impl Default for WalkConfig {
    fn default() -> Self {
        WalkConfig {
            per_event_steps: 250_000,
            total_step_budget: 0,
            max_call_depth: 48,
            map_stride: 25,
        }
    }
}

/// Per-code coverage row in the walk report.
#[derive(Debug, Clone, Serialize)]
pub struct CodeCoverage {
    pub code: i64,
    pub name_en: String,
    pub confidence: String,
    /// Instances of this code in the whole corpus.
    pub corpus_instances: u64,
    /// Steps executed (dynamic; loops count per pass).
    pub executed_steps: u64,
    /// Stub hits (dynamic).
    pub stubbed_steps: u64,
    /// Distinct instances executed at least once.
    pub reached_instances: u64,
    /// Distinct instances that stubbed at least once.
    pub stubbed_instances: u64,
}

/// The walk report: the leg's gate artefact.
#[derive(Debug, Clone, Serialize)]
pub struct WalkReport {
    pub config: WalkConfigJson,
    /// Top-level runs by phase and outcome.
    pub ce_runs: u64,
    pub ce_outcomes: BTreeMap<String, u64>,
    pub map_runs: u64,
    pub map_outcomes: BTreeMap<String, u64>,
    pub maps_sampled: Vec<usize>,
    /// Lists that failed structural compilation (the grammar
    /// residual), as list keys.
    pub structural_failures: Vec<u64>,
    pub total_steps: u64,
    pub stub_total: u64,
    pub state_error_total: u64,
    pub calls: u64,
    pub choices_taken: u64,
    pub texts_shown: u64,
    pub returns_delivered: u64,
    /// Corpus totals (all command lists, both phases' sources).
    pub corpus_commands: u64,
    pub corpus_lists: u64,
    /// Distinct instances reached / stubbed across the walk.
    pub reached_instances: u64,
    pub stubbed_instances: u64,
    pub per_code: Vec<CodeCoverage>,
    pub stub_reasons: Vec<StubReasonRow>,
    pub route_applied: BTreeMap<String, u64>,
    pub route_deferred: BTreeMap<String, u64>,
    pub stub_log: Vec<crate::interp::StubEntry>,
    pub state_errors: Vec<crate::interp::StateErrorEntry>,
    pub state_error_kinds: BTreeMap<String, u64>,
    /// SHA-256 of the final state's canonical payload.
    pub final_state_hash: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WalkConfigJson {
    pub per_event_steps: u64,
    pub total_step_budget: u64,
    pub max_call_depth: usize,
    pub map_stride: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct StubReasonRow {
    pub code: i64,
    pub reason: String,
    pub hits: u64,
}

/// The walk's product: the report plus the machine that produced
/// it (the caller may save its state).
pub struct WalkOutcome {
    pub report: WalkReport,
    pub machine: Machine,
}

/// Run the corpus walk over a decoded bundle.
pub fn walk(data: GameData, config: &WalkConfig) -> RuntimeResult<WalkOutcome> {
    // Corpus census first (static, from the data itself): per
    // code instance counts and per-list instance key ranges, so
    // dynamic reach can be reported against the whole corpus.
    let mut corpus_by_code: BTreeMap<i64, u64> = BTreeMap::new();
    let mut corpus_lists = 0u64;
    let mut corpus_commands = 0u64;
    // (list_key, command index) -> code, for reach accounting.
    let mut instance_code: std::collections::HashMap<(u64, u32), i64> =
        std::collections::HashMap::new();
    for (i, ev) in data.common_events.events.iter().enumerate() {
        corpus_lists += 1;
        for (j, cmd) in ev.commands.iter().enumerate() {
            corpus_commands += 1;
            *corpus_by_code.entry(cmd.code).or_insert(0) += 1;
            instance_code.insert((i as u64, j as u32), cmd.code);
        }
    }
    for (mi, m) in data.maps.iter().enumerate() {
        for (ei, ev) in m.events.iter().enumerate() {
            for (pi, pg) in ev.pages.iter().enumerate() {
                corpus_lists += 1;
                let key =
                    100_000_000u64 + (mi as u64) * 1_000_000 + (ei as u64) * 1_000 + pi as u64;
                for (j, cmd) in pg.commands.iter().enumerate() {
                    corpus_commands += 1;
                    *corpus_by_code.entry(cmd.code).or_insert(0) += 1;
                    instance_code.insert((key, j as u32), cmd.code);
                }
            }
        }
    }

    let mut machine = Machine::new(data)?;
    machine.per_event_steps = config.per_event_steps;
    machine.max_call_depth = config.max_call_depth;

    let mut ce_outcomes: BTreeMap<String, u64> = BTreeMap::new();
    let mut ce_runs = 0u64;
    let n_ce = machine.data.common_events.events.len();
    for i in 0..n_ce {
        if config.total_step_budget > 0 && machine.coverage.steps_total > config.total_step_budget {
            break;
        }
        let out = machine.run_common_event(i);
        ce_runs += 1;
        *ce_outcomes
            .entry(out.reason.name().to_string())
            .or_insert(0) += 1;
    }

    // Phase B: Map000 in full, then every stride-th map.
    let n_maps = machine.data.maps.len();
    let mut sampled: Vec<usize> = if n_maps > 0 { vec![0] } else { vec![] };
    let mut mi = config.map_stride.max(1);
    while mi < n_maps {
        sampled.push(mi);
        mi += config.map_stride.max(1);
    }
    let mut map_outcomes: BTreeMap<String, u64> = BTreeMap::new();
    let mut map_runs = 0u64;
    'phase_b: for &mi in &sampled {
        let (n_events, page_counts): (usize, Vec<usize>) = {
            let m = &machine.data.maps[mi];
            (
                m.events.len(),
                m.events.iter().map(|e| e.pages.len()).collect(),
            )
        };
        for (ei, &n_pages) in page_counts.iter().enumerate().take(n_events) {
            for pi in 0..n_pages {
                if config.total_step_budget > 0
                    && machine.coverage.steps_total > config.total_step_budget
                {
                    break 'phase_b;
                }
                let out = machine.run_map_page(mi, ei, pi);
                map_runs += 1;
                *map_outcomes
                    .entry(out.reason.name().to_string())
                    .or_insert(0) += 1;
            }
        }
    }

    // Reach accounting per code.
    let mut reached_by_code: BTreeMap<i64, u64> = BTreeMap::new();
    for key in &machine.coverage.reached_instances {
        if let Some(code) = instance_code.get(key) {
            *reached_by_code.entry(*code).or_insert(0) += 1;
        }
    }
    let mut stubbed_by_code_inst: BTreeMap<i64, u64> = BTreeMap::new();
    for key in &machine.coverage.stubbed_instances {
        if let Some(code) = instance_code.get(key) {
            *stubbed_by_code_inst.entry(*code).or_insert(0) += 1;
        }
    }

    let mut per_code = Vec::new();
    for (code, corpus) in &corpus_by_code {
        let entry = machine.dict.code(*code);
        per_code.push(CodeCoverage {
            code: *code,
            name_en: entry.map(|e| e.name_en.clone()).unwrap_or_default(),
            confidence: entry.map(|e| e.confidence.clone()).unwrap_or_default(),
            corpus_instances: *corpus,
            executed_steps: machine
                .coverage
                .executed_by_code
                .get(code)
                .copied()
                .unwrap_or(0),
            stubbed_steps: machine
                .coverage
                .stubbed_by_code
                .get(code)
                .copied()
                .unwrap_or(0),
            reached_instances: reached_by_code.get(code).copied().unwrap_or(0),
            stubbed_instances: stubbed_by_code_inst.get(code).copied().unwrap_or(0),
        });
    }

    let mut structural_failures: Vec<u64> = (0..n_ce as u64)
        .filter(|k| machine.compile_failure(*k).is_some())
        .collect();
    for &mi in &sampled {
        let m = &machine.data.maps[mi];
        for (ei, ev) in m.events.iter().enumerate() {
            for pi in 0..ev.pages.len() {
                let key =
                    100_000_000u64 + (mi as u64) * 1_000_000 + (ei as u64) * 1_000 + pi as u64;
                if machine.compile_failure(key).is_some() {
                    structural_failures.push(key);
                }
            }
        }
    }

    let final_state_hash = machine.state.state_hash()?;
    let report = WalkReport {
        config: WalkConfigJson {
            per_event_steps: config.per_event_steps,
            total_step_budget: config.total_step_budget,
            max_call_depth: config.max_call_depth,
            map_stride: config.map_stride,
        },
        ce_runs,
        ce_outcomes,
        map_runs,
        map_outcomes,
        maps_sampled: sampled,
        structural_failures,
        total_steps: machine.coverage.steps_total,
        stub_total: machine.coverage.stub_total,
        state_error_total: machine.coverage.state_error_total,
        calls: machine.coverage.calls,
        choices_taken: machine.coverage.choices_taken,
        texts_shown: machine.coverage.texts_shown,
        returns_delivered: machine.coverage.returns_delivered,
        corpus_commands,
        corpus_lists,
        reached_instances: machine.coverage.reached_instances.len() as u64,
        stubbed_instances: machine.coverage.stubbed_instances.len() as u64,
        per_code,
        stub_reasons: machine
            .coverage
            .stub_reasons
            .iter()
            .map(|((code, reason), hits)| StubReasonRow {
                code: *code,
                reason: reason.clone(),
                hits: *hits,
            })
            .collect(),
        route_applied: machine
            .coverage
            .route_applied
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect(),
        route_deferred: machine
            .coverage
            .route_deferred
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect(),
        stub_log: machine.coverage.stub_log.clone(),
        state_errors: machine.coverage.state_errors.clone(),
        state_error_kinds: machine.coverage.state_error_kinds.clone(),
        final_state_hash,
    };
    Ok(WalkOutcome { report, machine })
}

impl WalkReport {
    /// A compact human summary (the driver's stdout form).
    pub fn summary(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "corpus: {} commands in {} lists\n",
            self.corpus_commands, self.corpus_lists
        ));
        out.push_str(&format!(
            "CE runs: {} -> {:?}\n",
            self.ce_runs, self.ce_outcomes
        ));
        out.push_str(&format!(
            "map page runs: {} (maps {:?}) -> {:?}\n",
            self.map_runs, self.maps_sampled, self.map_outcomes
        ));
        out.push_str(&format!(
            "steps: {}  stubs: {}  state errors: {}  calls: {}  choices: {}  texts: {}\n",
            self.total_steps,
            self.stub_total,
            self.state_error_total,
            self.calls,
            self.choices_taken,
            self.texts_shown
        ));
        out.push_str(&format!(
            "instances reached: {} / {} ({:.2}%)  stubbed instances: {}\n",
            self.reached_instances,
            self.corpus_commands,
            (self.reached_instances as f64) * 100.0 / (self.corpus_commands.max(1) as f64),
            self.stubbed_instances
        ));
        out.push_str(&format!(
            "structural failures: {}\n",
            self.structural_failures.len()
        ));
        out.push_str(&format!("final state hash: {}\n", self.final_state_hash));
        out
    }
}
