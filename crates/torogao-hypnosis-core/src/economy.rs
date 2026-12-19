//! Time / money / stamina economy loop (S2) and the game state.
//!
//! All prices are ConfGameDefaultData data (loaded into
//! [`crate::cm::Tables`]); the loop itself is the 30-day campaign:
//! day 1–30, an hour counter within the day, money, stamina.
//!
//! Every state mutation flows through a named [`Command`] with a
//! data payload, executed by the [`Engine`]'s command stack
//! (execute / undo / redo, inspectable history) — the estate
//! editor command-stack standard. No other path mutates state.
//!
//! Authored values (named in the stage record, satisfying the
//! battery's stated constraints): stamina maximum/start **100**
//! (S2-EC-15: >= the largest censused cost 40, start == max);
//! the day advances only via the sleep command (S2-EC-16);
//! the rollover that would create day 31 instead ends the
//! campaign on `BigEndTalk` (S2-DAY-04).

use std::collections::BTreeMap;
use std::fmt;

use crate::cm::{self, CharState, Tables};
use crate::rng::GameRng;

/// Authored stamina maximum / starting value (S2-EC-15).
pub const STAMINA_MAX: i64 = 100;
/// Authored start-of-day hour (no censused day length exists;
/// the hour is a plain counter within the day, S2-EC-16).
pub const DAY_START_HOUR: i64 = 0;

/// The full S2 state vector (DESIGN §4 + battery §7).
#[derive(Clone, Debug, PartialEq)]
pub struct GameState {
    pub day: i64,
    pub hour: i64,
    pub money: i64,
    pub stamina: i64,
    pub campaign_ended: bool,
    /// The end graph entered at campaign end (`BigEndTalk`).
    pub end_graph: Option<String>,
    pub room: String,
    pub rng: GameRng,
    /// Per-NPC state, keyed by ConfNPC row **ID** — never AllID
    /// (battery §9.3 / I-3: AllID groups collide and lose rows).
    pub chars: BTreeMap<String, CharState>,
    /// Bag: shop item ID -> count. Massage YD sums
    /// `AddGirlYDIncreaseSpeed` over owned items (recovered).
    pub inventory: BTreeMap<String, i64>,
    /// Button-skill levels by skill ID (ConfBtnSkillLV economy).
    pub btn_levels: BTreeMap<String, i64>,
    /// Button skills granted by the upgrade chain, in grant order.
    pub btn_owned: Vec<String>,
    pub achievements: BTreeMap<String, i64>,
    pub tasks: BTreeMap<String, i64>,
    pub keywords: Vec<String>,
    /// Temporary room events cleared by PassTime (census-named).
    pub temp_events_cleared: i64,
}

impl GameState {
    /// A new campaign: money/day from ConfGameDefaultData, stamina
    /// at the authored maximum, one CharState per ConfNPC row plus
    /// the DESIGN §2 Mary row, and each CM character's censused
    /// initial CM skill (ConfNPC.IniCMSKill, battery S2-AR-05)
    /// granted at creation.
    pub fn new_game(tables: &Tables, seed: u64) -> GameState {
        let mut chars: BTreeMap<String, CharState> = BTreeMap::new();
        for row in &tables.npc {
            let mut ch = CharState::default();
            if let Some(skill) = &row.ini_cm_skill {
                ch.cm_skills.push(skill.clone());
            }
            chars.insert(row.id.clone(), ch);
        }
        let mary = cm::mary_row();
        chars.entry(mary.id.clone()).or_insert_with(|| {
            let mut ch = CharState::default();
            if let Some(skill) = &mary.ini_cm_skill {
                ch.cm_skills.push(skill.clone());
            }
            ch
        });
        GameState {
            day: 1,
            hour: DAY_START_HOUR,
            money: tables.defaults.start_get_money,
            stamina: STAMINA_MAX,
            campaign_ended: false,
            end_graph: None,
            room: "RoomHome".to_string(),
            rng: GameRng::new(seed),
            chars,
            inventory: BTreeMap::new(),
            btn_levels: BTreeMap::new(),
            btn_owned: vec!["SkillClick1".to_string()],
            achievements: BTreeMap::new(),
            tasks: BTreeMap::new(),
            keywords: Vec::new(),
            temp_events_cleared: 0,
        }
    }

    pub fn char(&self, id: &str) -> Option<&CharState> {
        self.chars.get(id)
    }

    /// Σ over owned bag items of ConfShopItem.AddGirlYDIncreaseSpeed
    /// (recovered `GameData.GetAddYD`): each distinct owned item
    /// contributes once.
    pub fn extra_girl_yd(&self, tables: &Tables) -> i64 {
        self.inventory
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(id, _)| {
                tables
                    .shop_item_row(id)
                    .map(|r| r.add_girl_yd_increase_speed)
                    .unwrap_or(0)
            })
            .sum()
    }
}

/// Why a command was refused. A refused command changes no state
/// at all (battery S2-EC-12/13: refusal is whole).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CmdError {
    InsufficientStamina { need: i64, have: i64 },
    InsufficientMoney { need: i64, have: i64 },
    InsufficientQiMiDu { need: i64, have: i64 },
    AlreadyTalkedToday(String),
    UnknownChar(String),
    UnknownSkill(String),
    UnknownItem(String),
    NotUpgradeable(String),
    CampaignEnded,
}

impl fmt::Display for CmdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CmdError::InsufficientStamina { need, have } => {
                write!(f, "insufficient stamina: need {need}, have {have}")
            }
            CmdError::InsufficientMoney { need, have } => {
                write!(f, "insufficient money: need {need}, have {have}")
            }
            CmdError::InsufficientQiMiDu { need, have } => {
                write!(f, "insufficient QiMiDu: need {need}, have {have}")
            }
            CmdError::AlreadyTalkedToday(id) => write!(f, "already talked today: {id}"),
            CmdError::UnknownChar(id) => write!(f, "unknown char: {id}"),
            CmdError::UnknownSkill(id) => write!(f, "unknown skill: {id}"),
            CmdError::UnknownItem(id) => write!(f, "unknown item: {id}"),
            CmdError::NotUpgradeable(id) => write!(f, "skill not upgradeable: {id}"),
            CmdError::CampaignEnded => write!(f, "campaign has ended"),
        }
    }
}
impl std::error::Error for CmdError {}

/// A named state mutation with a data payload. This is the ONLY
/// way state changes (editor command-stack standard).
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Dialogue-node CMDu add; `delta` is the node's own parameter
    /// (recovered — there is no fixed per-action table).
    AddCmDu {
        char: String,
        delta: i64,
    },
    AddQiMiDu {
        char: String,
        delta: i64,
    },
    AddCmDuAndQiMiDu {
        char: String,
        cm_delta: i64,
        qi_delta: i64,
    },
    /// HGDu add (recovered clamp-100). Unknown char = no-op.
    AddHgDu {
        char: String,
        data: i64,
    },
    /// YD add through the recovered level/exp writer.
    AddYd {
        char: String,
        data: i64,
    },
    /// The talked-today setter (`FunAddTalkedToday`); the
    /// predicate is `CharState.talked_today` (`FunIsTalkToday`).
    Talk {
        char: String,
    },
    Work,
    WashWc,
    Sex,
    PowerTrain,
    SkillTrain,
    Massage {
        char: String,
    },
    ClimbRope,
    BiaoJie,
    WakeBiaoJie,
    /// `FunPassTime`: clears temporary room events; never rolls
    /// the day over and never resets talked-today (S2-DAY-05).
    PassTime {
        hours: i64,
    },
    /// `FunSleepOneDay`: day +1, talked-today reset, stamina
    /// restored; on day 30 it ends the campaign instead.
    Sleep,
    /// Buy a CM skill (ConfSkillCost): price debit + the row's
    /// QiMiDu prerequisite. Already-owned = no-op, debit 0
    /// (S2-AR-06).
    BuyCmSkill {
        char: String,
        skill: String,
    },
    UpgradeBtnSkill {
        skill: String,
    },
    BuyShopItem {
        item: String,
    },
    SetRoom {
        room: String,
    },
    /// Battle-only RNG draw (S4's consumer; the CM paths never
    /// draw). Exists so replay/save carry RNG determinism.
    BattleRoll {
        bound: u64,
    },
}

impl Command {
    /// The command's name, for the inspectable stack history.
    pub fn name(&self) -> &'static str {
        match self {
            Command::AddCmDu { .. } => "AddCmDu",
            Command::AddQiMiDu { .. } => "AddQiMiDu",
            Command::AddCmDuAndQiMiDu { .. } => "AddCmDuAndQiMiDu",
            Command::AddHgDu { .. } => "AddHgDu",
            Command::AddYd { .. } => "AddYd",
            Command::Talk { .. } => "Talk",
            Command::Work => "Work",
            Command::WashWc => "WashWc",
            Command::Sex => "Sex",
            Command::PowerTrain => "PowerTrain",
            Command::SkillTrain => "SkillTrain",
            Command::Massage { .. } => "Massage",
            Command::ClimbRope => "ClimbRope",
            Command::BiaoJie => "BiaoJie",
            Command::WakeBiaoJie => "WakeBiaoJie",
            Command::PassTime { .. } => "PassTime",
            Command::Sleep => "Sleep",
            Command::BuyCmSkill { .. } => "BuyCmSkill",
            Command::UpgradeBtnSkill { .. } => "UpgradeBtnSkill",
            Command::BuyShopItem { .. } => "BuyShopItem",
            Command::SetRoom { .. } => "SetRoom",
            Command::BattleRoll { .. } => "BattleRoll",
        }
    }

    fn spend_stamina(&self, state: &mut GameState, cost: i64) -> Result<(), CmdError> {
        if state.stamina < cost {
            return Err(CmdError::InsufficientStamina {
                need: cost,
                have: state.stamina,
            });
        }
        state.stamina -= cost;
        Ok(())
    }

    /// Apply the command. On `Err` the state is untouched.
    pub fn apply(&self, state: &mut GameState, tables: &Tables) -> Result<(), CmdError> {
        let d = &tables.defaults;
        match self {
            Command::AddCmDu { char, delta } => {
                let ch = state
                    .chars
                    .get_mut(char)
                    .ok_or_else(|| CmdError::UnknownChar(char.clone()))?;
                ch.add_cmdu(*delta);
                Ok(())
            }
            Command::AddQiMiDu { char, delta } => {
                let ch = state
                    .chars
                    .get_mut(char)
                    .ok_or_else(|| CmdError::UnknownChar(char.clone()))?;
                ch.add_qimidu(*delta);
                Ok(())
            }
            Command::AddCmDuAndQiMiDu {
                char,
                cm_delta,
                qi_delta,
            } => {
                let ch = state
                    .chars
                    .get_mut(char)
                    .ok_or_else(|| CmdError::UnknownChar(char.clone()))?;
                ch.add_cmdu_and_qimidu(*cm_delta, *qi_delta);
                Ok(())
            }
            Command::AddHgDu { char, data } => {
                // Recovered: no-op for an unknown char.
                if let Some(ch) = state.chars.get_mut(char) {
                    ch.add_hgdu(*data);
                }
                Ok(())
            }
            Command::AddYd { char, data } => {
                let ch = state
                    .chars
                    .get_mut(char)
                    .ok_or_else(|| CmdError::UnknownChar(char.clone()))?;
                ch.add_yd(*data, tables);
                Ok(())
            }
            Command::Talk { char } => {
                let ch = state
                    .chars
                    .get_mut(char)
                    .ok_or_else(|| CmdError::UnknownChar(char.clone()))?;
                if ch.talked_today {
                    return Err(CmdError::AlreadyTalkedToday(char.clone()));
                }
                ch.talked_today = true;
                ch.met = true;
                Ok(())
            }
            Command::Work => {
                state.money += d.work1_get_money;
                state.hour += d.ps_time_job;
                Ok(())
            }
            Command::WashWc => {
                // No time cost exists in the artefact (I-4); none
                // is invented here.
                state.money += d.wash_wc_get_money;
                Ok(())
            }
            Command::Sex => self.spend_stamina(state, d.sexy_use_tili),
            Command::PowerTrain => self.spend_stamina(state, d.power_train_cost_tili),
            Command::SkillTrain => self.spend_stamina(state, d.skill_train_cost_tili),
            Command::ClimbRope => self.spend_stamina(state, d.clime_rope_cost_tili),
            Command::Massage { char } => {
                if !state.chars.contains_key(char) {
                    return Err(CmdError::UnknownChar(char.clone()));
                }
                self.spend_stamina(state, d.massage_cost_tili)?;
                // Recovered MGMassage: YD = BaseMSGAddYD +
                // Σ owned items' AddGirlYDIncreaseSpeed; HGDu +1.
                let yd = d.base_msg_add_yd + state.extra_girl_yd(tables);
                let ch = state.chars.get_mut(char).expect("checked above");
                ch.add_yd(yd, tables);
                ch.add_hgdu(1);
                Ok(())
            }
            Command::BiaoJie => {
                state.hour += d.ps_time_biao_jie;
                Ok(())
            }
            Command::WakeBiaoJie => {
                state.hour += d.ps_time_wake_biao_jie_up;
                Ok(())
            }
            Command::PassTime { hours } => {
                state.hour += hours;
                state.temp_events_cleared += 1;
                Ok(())
            }
            Command::Sleep => {
                if state.campaign_ended {
                    return Err(CmdError::CampaignEnded);
                }
                if state.day >= d.game_end_day {
                    // Authored trigger (S2-DAY-04): the rollover
                    // that would create day 31 ends the campaign
                    // on the censused end graph instead.
                    state.campaign_ended = true;
                    state.end_graph = Some(d.big_end_chat.clone());
                    return Ok(());
                }
                state.day += 1;
                state.hour = DAY_START_HOUR;
                state.stamina = STAMINA_MAX;
                for ch in state.chars.values_mut() {
                    ch.talked_today = false;
                }
                Ok(())
            }
            Command::BuyCmSkill { char, skill } => {
                let row = tables
                    .skill_cost_row(skill)
                    .ok_or_else(|| CmdError::UnknownSkill(skill.clone()))?
                    .clone();
                let ch = state
                    .chars
                    .get(char)
                    .ok_or_else(|| CmdError::UnknownChar(char.clone()))?;
                if ch.cm_skills.iter().any(|s| s == skill) {
                    return Ok(()); // already owned: debit 0, no change
                }
                if ch.qimidu < row.qimidu {
                    return Err(CmdError::InsufficientQiMiDu {
                        need: row.qimidu,
                        have: ch.qimidu,
                    });
                }
                if state.money < row.price {
                    return Err(CmdError::InsufficientMoney {
                        need: row.price,
                        have: state.money,
                    });
                }
                state.money -= row.price;
                state
                    .chars
                    .get_mut(char)
                    .expect("checked above")
                    .cm_skills
                    .push(skill.clone());
                Ok(())
            }
            Command::UpgradeBtnSkill { skill } => {
                let row = tables
                    .btn_skill_row(skill)
                    .ok_or_else(|| CmdError::UnknownSkill(skill.clone()))?
                    .clone();
                if !row.can_up {
                    return Err(CmdError::NotUpgradeable(skill.clone()));
                }
                if state.money < row.upgrade_need_money {
                    return Err(CmdError::InsufficientMoney {
                        need: row.upgrade_need_money,
                        have: state.money,
                    });
                }
                state.money -= row.upgrade_need_money;
                let level = {
                    let e = state.btn_levels.entry(skill.clone()).or_insert(0);
                    *e += 1;
                    *e
                };
                if level >= row.uplevel_get_skill {
                    if let Some(new_skill) = &row.get_new_skill {
                        if !state.btn_owned.iter().any(|s| s == new_skill) {
                            state.btn_owned.push(new_skill.clone());
                            state.btn_levels.entry(new_skill.clone()).or_insert(0);
                        }
                    }
                }
                Ok(())
            }
            Command::BuyShopItem { item } => {
                let row = tables
                    .shop_item_row(item)
                    .ok_or_else(|| CmdError::UnknownItem(item.clone()))?
                    .clone();
                if state.money < row.price {
                    return Err(CmdError::InsufficientMoney {
                        need: row.price,
                        have: state.money,
                    });
                }
                state.money -= row.price;
                *state.inventory.entry(item.clone()).or_insert(0) += 1;
                Ok(())
            }
            Command::SetRoom { room } => {
                state.room = room.clone();
                Ok(())
            }
            Command::BattleRoll { bound } => {
                state.rng.next_below(*bound);
                Ok(())
            }
        }
    }
}

/// The command stack: execute / undo / redo over named commands,
/// with an inspectable history of command names. Undo restores
/// the exact prior state (snapshot inverse — the stack's payload
/// discipline keeps every mutation reversible by construction).
pub struct Engine {
    pub state: GameState,
    undo_stack: Vec<GameState>,
    redo_stack: Vec<GameState>,
    history: Vec<String>,
}

impl Engine {
    pub fn new(state: GameState) -> Engine {
        Engine {
            state,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            history: Vec::new(),
        }
    }

    pub fn execute(&mut self, cmd: &Command, tables: &Tables) -> Result<(), CmdError> {
        let prior = self.state.clone();
        cmd.apply(&mut self.state, tables)?;
        self.undo_stack.push(prior);
        self.redo_stack.clear();
        self.history.push(cmd.name().to_string());
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        match self.undo_stack.pop() {
            Some(prior) => {
                let cur = std::mem::replace(&mut self.state, prior);
                self.redo_stack.push(cur);
                self.history.push("Undo".to_string());
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo_stack.pop() {
            Some(next) => {
                let cur = std::mem::replace(&mut self.state, next);
                self.undo_stack.push(cur);
                self.history.push("Redo".to_string());
                true
            }
            None => false,
        }
    }

    /// Names of everything executed on this stack, in order.
    pub fn history(&self) -> &[String] {
        &self.history
    }
}
