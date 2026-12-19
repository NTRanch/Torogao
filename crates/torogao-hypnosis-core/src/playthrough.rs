//! Scripted full playthrough (BUILD-PLAN §S4 gate, §S7 proof leg).
//!
//! One campaign per CM heroine: a fixed 30-day script driven
//! through the [`crate::economy::Engine`] command stack — the one
//! mutation path, shared with replay. Each day the heroine is
//! talked to (the talked-today discipline) and receives the CM
//! dialogue-node adds at the graph parameter of record
//! (`AddCMDu` amount 10, the frozen graphs' own value; CMDu adds
//! are dialogue-node parameters, recovered — see [`crate::cm`]),
//! the player works, and the day ends in sleep. The day-30 sleep
//! rollover ends the campaign on `BigEndTalk`
//! (ConfGameDefaultData.BigEndChat).
//!
//! A route passes iff the campaign ends on `BigEndTalk` at day 30
//! AND the heroine's CMDu reached her recovered completion
//! threshold ([`crate::cm::completion_threshold`]) through the CM
//! route. The script is fixed and the seed fixed, so the run is
//! deterministic: twin runs produce identical outcomes and state
//! checksums (D-1397).

use crate::cm::{self, Tables};
use crate::economy::{Command, Engine, GameState};
use crate::save::state_checksum;

/// The three S4 CM routes, in gate order.
pub const ROUTES: [&str; 3] = ["BossGirl", "NvFangDongGirl", "RenQiGirl"];

/// Fixed campaign seed (the S2 replay fixture's seed).
pub const PLAYTHROUGH_SEED: u64 = 20261219;

/// The CM dialogue-node add of record (frozen graphs' `AddCMDu`
/// amount; the battery fixture's combined-add QiMiDu value).
const CM_NODE_ADD: i64 = 10;
const QI_NODE_ADD: i64 = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct PlaythroughOutcome {
    pub route: String,
    pub days: i64,
    pub cmdu: i64,
    pub threshold: i64,
    pub end_graph: String,
    pub checksum: String,
    pub commands: usize,
}

/// The fixed per-route campaign script: 30 days of
/// talk / CM adds / work (+ a massage every fifth day), each day
/// closed by sleep. The final sleep is the day-30 rollover that
/// ends the campaign.
pub fn route_script(route: &str) -> Vec<Command> {
    let heroine = route.to_string();
    let mut script = Vec::new();
    for day in 1..=30 {
        script.push(Command::Talk {
            char: heroine.clone(),
        });
        script.push(Command::AddCmDuAndQiMiDu {
            char: heroine.clone(),
            cm_delta: CM_NODE_ADD,
            qi_delta: QI_NODE_ADD,
        });
        script.push(Command::Work);
        if day % 5 == 0 {
            script.push(Command::Massage {
                char: heroine.clone(),
            });
        }
        script.push(Command::Sleep);
    }
    script
}

/// Run one route's scripted campaign. `Err` names the first failed
/// expectation; a refused command is a failure (the script is
/// authored to be legal every day).
pub fn run_route(tables: &Tables, route: &str) -> Result<PlaythroughOutcome, String> {
    let threshold = cm::completion_threshold(route)
        .ok_or_else(|| format!("no CM completion threshold for route {route}"))?;
    if tables.npc_row(route).is_none() {
        return Err(format!("route {route} has no ConfNPC row"));
    }
    let mut engine = Engine::new(GameState::new_game(tables, PLAYTHROUGH_SEED));
    let script = route_script(route);
    for cmd in &script {
        engine
            .execute(cmd, tables)
            .map_err(|e| format!("route {route}: command {} refused: {e}", cmd.name()))?;
    }
    let state = &engine.state;
    if !state.campaign_ended {
        return Err(format!(
            "route {route}: campaign not ended after 30 days (day {})",
            state.day
        ));
    }
    let end_graph = state.end_graph.clone().unwrap_or_default();
    if end_graph != cm::END_GRAPH || end_graph != tables.defaults.big_end_chat {
        return Err(format!(
            "route {route}: ended on {end_graph:?}, expected {}",
            cm::END_GRAPH
        ));
    }
    let ch = state
        .char(route)
        .ok_or_else(|| format!("route {route}: no char state"))?;
    if ch.cmdu < threshold {
        return Err(format!(
            "route {route}: CMDu {} below completion threshold {threshold}",
            ch.cmdu
        ));
    }
    Ok(PlaythroughOutcome {
        route: route.to_string(),
        days: state.day,
        cmdu: ch.cmdu,
        threshold,
        end_graph,
        checksum: state_checksum(state),
        commands: engine.history().len(),
    })
}
