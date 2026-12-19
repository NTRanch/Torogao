//! Deterministic replay (S2): a recorded input sequence replays
//! to identical state checksums (BUILD-PLAN §S2 gate, D-1397).
//!
//! A script is a line-based command list (`seed` first). Replay
//! runs every line through the [`crate::economy::Engine`] command
//! stack — replay and live play share the one mutation path — and
//! records the state checksum after every step. The CM paths are
//! deterministic by recovered arithmetic (no RNG); the seeded
//! RNG state travels in the state vector, so a mid-sequence
//! save/load is transparent to the final checksum (S2-DET-03).

use std::fmt;

use crate::cm::Tables;
use crate::economy::{Command, Engine, GameState};
use crate::save::state_checksum;

/// The battery's replay fixture: a scripted command list authored
/// for the S2 gate, exercising talks, CM adds, jobs, purchases,
/// massages, pass-time and sleeps across §§1–5 of the battery.
/// QiMiDu is raised by graph adds before the skill purchases, as
/// in play (the ConfSkillCost prerequisites are data).
pub const BATTERY_SCRIPT: &str = "\
seed 20261219
talk BossGirl
add_cmdu BossGirl 10
add_cmdu_and_qimidu BossGirl 10 6
work
washwc
buy_cm_skill BossGirl AddBossYuWang2
massage RenQiGirl
add_cmdu RenQiGirl 25
add_qimidu RenQiGirl 4
buy_cm_skill RenQiGirl SXRenQi1
passtime 3
biaojie
sleep
talk NvFangDongGirl
add_cmdu NvFangDongGirl 30
add_cmdu_and_qimidu NvFangDongGirl 30 6
buy_cm_skill NvFangDongGirl PosZiWei
massage NvFangDongGirl
powertrain
climbrope
battle_roll 100
sleep
work
talk TeacherMary
add_cmdu TeacherMary 15
";

#[derive(Debug)]
pub struct ReplayError(pub String);

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "replay: {}", self.0)
    }
}
impl std::error::Error for ReplayError {}

fn parse_command(line: &str) -> Result<Option<Command>, ReplayError> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.is_empty() || parts[0].starts_with('#') {
        return Ok(None);
    }
    let err = |m: &str| ReplayError(format!("{m}: {line}"));
    let arg = |i: usize| {
        parts
            .get(i)
            .map(|s| s.to_string())
            .ok_or_else(|| err("missing argument"))
    };
    let num = |i: usize| {
        parts
            .get(i)
            .and_then(|s| s.parse::<i64>().ok())
            .ok_or_else(|| err("bad number"))
    };
    let cmd = match parts[0] {
        "add_cmdu" => Command::AddCmDu {
            char: arg(1)?,
            delta: num(2)?,
        },
        "add_qimidu" => Command::AddQiMiDu {
            char: arg(1)?,
            delta: num(2)?,
        },
        "add_cmdu_and_qimidu" => Command::AddCmDuAndQiMiDu {
            char: arg(1)?,
            cm_delta: num(2)?,
            qi_delta: num(3)?,
        },
        "add_hgdu" => Command::AddHgDu {
            char: arg(1)?,
            data: num(2)?,
        },
        "add_yd" => Command::AddYd {
            char: arg(1)?,
            data: num(2)?,
        },
        "talk" => Command::Talk { char: arg(1)? },
        "work" => Command::Work,
        "washwc" => Command::WashWc,
        "sex" => Command::Sex,
        "powertrain" => Command::PowerTrain,
        "skilltrain" => Command::SkillTrain,
        "massage" => Command::Massage { char: arg(1)? },
        "climbrope" => Command::ClimbRope,
        "biaojie" => Command::BiaoJie,
        "wakebiaojie" => Command::WakeBiaoJie,
        "passtime" => Command::PassTime { hours: num(1)? },
        "sleep" => Command::Sleep,
        "buy_cm_skill" => Command::BuyCmSkill {
            char: arg(1)?,
            skill: arg(2)?,
        },
        "upgrade_btn_skill" => Command::UpgradeBtnSkill { skill: arg(1)? },
        "buy_shop_item" => Command::BuyShopItem { item: arg(1)? },
        "set_room" => Command::SetRoom { room: arg(1)? },
        "battle_roll" => Command::BattleRoll {
            bound: parts
                .get(1)
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or_else(|| err("bad bound"))?,
        },
        other => return Err(ReplayError(format!("unknown replay verb {other}: {line}"))),
    };
    Ok(Some(cmd))
}

/// The outcome of a replay: the checksum after every executed
/// step, and the final state.
pub struct ReplayOutcome {
    pub step_checksums: Vec<String>,
    pub final_state: GameState,
}

impl ReplayOutcome {
    pub fn final_checksum(&self) -> String {
        state_checksum(&self.final_state)
    }
}

fn run(
    engine: &mut Engine,
    tables: &Tables,
    commands: &[Command],
) -> Result<Vec<String>, ReplayError> {
    let mut step_checksums = Vec::new();
    for cmd in commands {
        engine
            .execute(cmd, tables)
            .map_err(|e| ReplayError(format!("{} failed: {e}", cmd.name())))?;
        step_checksums.push(state_checksum(&engine.state));
    }
    Ok(step_checksums)
}

fn parse_script(script: &str) -> Result<(u64, Vec<Command>), ReplayError> {
    let mut seed: u64 = 0;
    let mut commands: Vec<Command> = Vec::new();
    for line in script.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("seed ") {
            seed = rest
                .trim()
                .parse::<u64>()
                .map_err(|_| ReplayError(format!("bad seed line: {line}")))?;
            continue;
        }
        if let Some(cmd) = parse_command(line)? {
            commands.push(cmd);
        }
    }
    Ok((seed, commands))
}

/// Replay `script` from a fresh campaign. The script's first
/// non-comment line may be `seed N` (default seed 0).
pub fn replay(tables: &Tables, script: &str) -> Result<ReplayOutcome, ReplayError> {
    let (seed, commands) = parse_script(script)?;
    let mut engine = Engine::new(GameState::new_game(tables, seed));
    let step_checksums = run(&mut engine, tables, &commands)?;
    Ok(ReplayOutcome {
        step_checksums,
        final_state: engine.state,
    })
}

/// Continue a replay from an existing state (e.g. one restored by
/// a save/load mid-sequence, S2-DET-03). A `seed` line in `script`,
/// if present, is ignored — the state already carries its RNG.
pub fn continue_replay(
    state: GameState,
    tables: &Tables,
    script: &str,
) -> Result<ReplayOutcome, ReplayError> {
    let (_, commands) = parse_script(script)?;
    let mut engine = Engine::new(state);
    let step_checksums = run(&mut engine, tables, &commands)?;
    Ok(ReplayOutcome {
        step_checksums,
        final_state: engine.state,
    })
}
