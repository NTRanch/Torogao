//! Hypnosis progression — the CM system (S2).
//!
//! Arithmetic of record: the G3 annex (hot-update decompile). The
//! recovered semantics govern wherever the pre-G3 battery spec
//! authored values; every divergence is named in the S2 stage
//! record. In short:
//!
//! * CMDu/QiMiDu adds are dialogue-node parameters, clamped flat
//!   at **100 for everyone**. `ConfNPC.MaxCMDu` is the UI progress
//!   denominator, NOT a state cap.
//! * CM success is deterministic: `CMDu >= threshold`, the
//!   threshold being the graph node's own parameter (default 100).
//!   No RNG, no decay anywhere in the CM/YD/HGDu paths.
//! * Completion thresholds are hard-coded: BossGirl 30,
//!   RenQiGirl 50, NvFangDongGirl 60 (== their MaxCMDu values).
//! * HGDu += Data, clamped at 100 upper-only.
//! * YD is level+exp over ConfYDExp, `Exp(Lv) = 50·(Lv+1)`; one
//!   level per add, overflow exp discarded.
//! * The sleep-SX gate is YD **level >= 5** in code; ConfSXNeedYD
//!   is dead config (zero consumers in the decompile).

use std::collections::BTreeMap;
use std::fmt;

/// Flat state clamp for CMDu and QiMiDu (recovered).
pub const METER_CLAMP: i64 = 100;
/// Flat upper clamp for HGDu (recovered; no lower clamp exists).
pub const HGDU_CLAMP: i64 = 100;
/// YD level required by the sleep-SX gate (recovered, code-side).
pub const SLEEP_SX_YD_LEVEL: i64 = 5;
/// The campaign end graph (ConfGameDefaultData.BigEndChat).
pub const END_GRAPH: &str = "BigEndTalk";

/// One ConfNPC row, reduced to the fields the CM machine consumes.
/// `max_cmdu`/`max_hgdu` are UI denominators (recovered role),
/// never state caps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcRow {
    pub id: String,
    pub max_cmdu: i64,
    pub max_hgdu: i64,
    pub ini_cm_skill: Option<String>,
}

/// The DESIGN §2 Mary row: she has no ConfNPC row; her denominators
/// are the template row's values (80 / 10) per the S3 character
/// data of record (`s3-character-data.json`, mary_proposed_row).
pub fn mary_row() -> NpcRow {
    NpcRow {
        id: "TeacherMary".to_string(),
        max_cmdu: 80,
        max_hgdu: 10,
        ini_cm_skill: None,
    }
}

/// One ConfSkillCost row: the CM skill-tree price ladder. The
/// ladders are per-row irregular (NvFangDong breaks the +4 QiMiDu
/// pattern at row 4; RenQi starts at 400/4) — assert per-row,
/// never a formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillCostRow {
    pub id: String,
    pub price: i64,
    pub qimidu: i64,
}

/// One ConfBtnSkillLV row (button-skill upgrade economy).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BtnSkillRow {
    pub id: String,
    pub can_up: bool,
    pub upgrade_need_money: i64,
    /// Level at which `get_new_skill` is granted.
    pub uplevel_get_skill: i64,
    pub get_new_skill: Option<String>,
}

/// One ConfShopItem row, reduced to the economy fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShopItemRow {
    pub id: String,
    pub price: i64,
    pub add_girl_yd_increase_speed: i64,
}

/// ConfGameDefaultData's single row: every priced action in the
/// 30-day loop is data from this table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defaults {
    pub start_get_money: i64,
    pub game_end_day: i64,
    pub work1_get_money: i64,
    pub wash_wc_get_money: i64,
    pub sexy_use_tili: i64,
    pub power_train_cost_tili: i64,
    pub skill_train_cost_tili: i64,
    pub massage_cost_tili: i64,
    pub clime_rope_cost_tili: i64,
    pub base_msg_add_yd: i64,
    pub ps_time_job: i64,
    pub ps_time_biao_jie: i64,
    pub ps_time_wake_biao_jie_up: i64,
    pub big_end_chat: String,
    pub start_game_chat: String,
    pub main_hero: String,
}

/// The frozen Conf tables the S2 machine consumes, parsed from the
/// title's data of record (`crates/torogao-hypnosis/data/conf/`).
#[derive(Clone, Debug, PartialEq)]
pub struct Tables {
    pub npc: Vec<NpcRow>,
    /// ConfYDExp Exp column, indexed by level (78 rows of record).
    pub yd_exp: Vec<i64>,
    /// ConfNPCEXP (30/60/100, Evt1–Evt3): a distinct NPC-event
    /// ladder, loaded so the non-conflation guard can assert it
    /// never touches YD levels or CM tiers.
    pub npc_exp: Vec<i64>,
    pub skill_cost: Vec<SkillCostRow>,
    pub btn_skill: Vec<BtnSkillRow>,
    pub shop_item: Vec<ShopItemRow>,
    /// ConfSXNeedYD raw rows. Dead config (recovered): loaded for
    /// the census record, consumed by no gate.
    pub sx_need_yd: Vec<(String, i64)>,
    pub defaults: Defaults,
}

#[derive(Debug)]
pub struct TableError(pub String);

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "table load: {}", self.0)
    }
}
impl std::error::Error for TableError {}

fn parse_rows(text: &str) -> Result<Vec<serde_json::Value>, TableError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| TableError(e.to_string()))?;
    v.as_array()
        .cloned()
        .ok_or_else(|| TableError("top level is not a JSON array".into()))
}

fn get_i(row: &serde_json::Value, key: &str) -> i64 {
    row.get(key).and_then(|v| v.as_i64()).unwrap_or(0)
}
fn get_s(row: &serde_json::Value, key: &str) -> String {
    row.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}
fn get_b(row: &serde_json::Value, key: &str) -> bool {
    row.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}
fn opt_s(row: &serde_json::Value, key: &str) -> Option<String> {
    let s = get_s(row, key);
    if s.is_empty() || s == "None" {
        None
    } else {
        Some(s)
    }
}

impl Tables {
    /// Parse all S2 tables from their frozen JSON texts, keyed by
    /// file stem (`ConfNPC`, `ConfYDExp`, …).
    pub fn from_texts(texts: &BTreeMap<String, String>) -> Result<Tables, TableError> {
        let need = |k: &str| {
            texts
                .get(k)
                .ok_or_else(|| TableError(format!("missing table {k}")))
        };
        let npc = parse_rows(need("ConfNPC")?)?
            .iter()
            .map(|r| NpcRow {
                id: get_s(r, "ID"),
                max_cmdu: get_i(r, "MaxCMDu"),
                max_hgdu: get_i(r, "MaxHGDu"),
                ini_cm_skill: opt_s(r, "IniCMSKill"),
            })
            .collect();
        let yd_exp = parse_rows(need("ConfYDExp")?)?
            .iter()
            .map(|r| get_i(r, "Exp"))
            .collect();
        let npc_exp = parse_rows(need("ConfNPCEXP")?)?
            .iter()
            .map(|r| get_i(r, "Exp"))
            .collect();
        let skill_cost = parse_rows(need("ConfSkillCost")?)?
            .iter()
            .map(|r| SkillCostRow {
                id: get_s(r, "ID"),
                price: get_i(r, "Price"),
                qimidu: get_i(r, "QiMiDu"),
            })
            .collect();
        let btn_skill = parse_rows(need("ConfBtnSkillLV")?)?
            .iter()
            .map(|r| BtnSkillRow {
                id: get_s(r, "ID"),
                can_up: get_b(r, "CanUp"),
                upgrade_need_money: get_i(r, "UpgradeNeedMoney"),
                uplevel_get_skill: get_i(r, "UplevelGetSKill"),
                get_new_skill: opt_s(r, "GetNewSkill"),
            })
            .collect();
        let shop_item = parse_rows(need("ConfShopItem")?)?
            .iter()
            .map(|r| ShopItemRow {
                id: get_s(r, "ID"),
                price: get_i(r, "Price"),
                add_girl_yd_increase_speed: get_i(r, "AddGirlYDIncreaseSpeed"),
            })
            .collect();
        let sx_need_yd = parse_rows(need("ConfSXNeedYD")?)?
            .iter()
            .map(|r| (get_s(r, "ID"), get_i(r, "YD")))
            .collect();
        let drows = parse_rows(need("ConfGameDefaultData")?)?;
        let d = drows
            .first()
            .ok_or_else(|| TableError("ConfGameDefaultData is empty".into()))?;
        let defaults = Defaults {
            start_get_money: get_i(d, "StartGetMoney"),
            game_end_day: get_i(d, "GameEndDay"),
            work1_get_money: get_i(d, "Work1GetMoney"),
            wash_wc_get_money: get_i(d, "WashWCGetMoney"),
            sexy_use_tili: get_i(d, "SexyUseTiLi"),
            power_train_cost_tili: get_i(d, "PowerTrainCostTiLi"),
            skill_train_cost_tili: get_i(d, "SkillTrainCostTiLi"),
            massage_cost_tili: get_i(d, "MassageCostTili"),
            clime_rope_cost_tili: get_i(d, "ClimeRopeCostTiLi"),
            base_msg_add_yd: get_i(d, "BaseMSGAddYD"),
            ps_time_job: get_i(d, "PsTimeJob"),
            ps_time_biao_jie: get_i(d, "PsTimeBiaoJie"),
            ps_time_wake_biao_jie_up: get_i(d, "PsTimeWakeBiaoJieUp"),
            big_end_chat: get_s(d, "BigEndChat"),
            start_game_chat: get_s(d, "StartGameChat"),
            main_hero: get_s(d, "MainHero"),
        };
        Ok(Tables {
            npc,
            yd_exp,
            npc_exp,
            skill_cost,
            btn_skill,
            shop_item,
            sx_need_yd,
            defaults,
        })
    }

    pub fn npc_row(&self, id: &str) -> Option<&NpcRow> {
        self.npc.iter().find(|r| r.id == id)
    }
    pub fn skill_cost_row(&self, id: &str) -> Option<&SkillCostRow> {
        self.skill_cost.iter().find(|r| r.id == id)
    }
    pub fn btn_skill_row(&self, id: &str) -> Option<&BtnSkillRow> {
        self.btn_skill.iter().find(|r| r.id == id)
    }
    pub fn shop_item_row(&self, id: &str) -> Option<&ShopItemRow> {
        self.shop_item.iter().find(|r| r.id == id)
    }

    /// Exp required to leave `level`. The table of record covers
    /// Lv 0–77; past the table the recovered closed form
    /// `50·(Lv+1)` (verified over all 78 rows) extends it, so the
    /// build never indexes a nonexistent row (battery S2-LV-04's
    /// constraint, satisfied by construction).
    pub fn yd_exp_required(&self, level: i64) -> i64 {
        if level >= 0 && (level as usize) < self.yd_exp.len() {
            self.yd_exp[level as usize]
        } else {
            50 * (level + 1)
        }
    }

    /// ConfSXNeedYD consumer lookup. Recovered verdict: the table
    /// is **dead config** — zero consumers in the decompile — so
    /// this returns `None` for every ID, by design. The real YD
    /// gate is the code-side sleep gate (`SLEEP_SX_YD_LEVEL`).
    pub fn sx_yd_requirement(&self, _id: &str) -> Option<i64> {
        None
    }
}

/// Per-NPC state (DESIGN §4): the recovered pair of records —
/// `DicCharChuiMianData` ([CMDu, QiMiDu]) and `DicCharData`
/// ([YD level, YD exp, HGDu]) — plus the estate fields (CM skills,
/// talked-today, met).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharState {
    pub cmdu: i64,
    pub qimidu: i64,
    pub hgdu: i64,
    pub yd_level: i64,
    pub yd_exp: i64,
    /// A CM record exists (`FunIsCharCM` passes). Set by the first
    /// CMDu add, which creates the record as `[delta, 0]`.
    pub has_cm_record: bool,
    /// A DicCharData record exists. Set by the first YD/HGDu add.
    pub has_char_data: bool,
    pub cm_skills: Vec<String>,
    pub talked_today: bool,
    pub met: bool,
}

impl CharState {
    /// Recovered `AddCharChuiMiandJinDu`: an existing record adds
    /// only while CMDu < 100, then clamps to 100; a missing record
    /// is created as `[delta, 0]` (unclamped at creation, exactly
    /// as recovered — graph deltas are small positive values).
    pub fn add_cmdu(&mut self, delta: i64) {
        if self.has_cm_record {
            if self.cmdu < METER_CLAMP {
                self.cmdu = (self.cmdu + delta).min(METER_CLAMP);
            }
        } else {
            self.cmdu = delta;
            self.qimidu = 0;
            self.has_cm_record = true;
        }
        self.met = true;
    }

    /// Recovered `AddCharQinMiDu`: same add-and-clamp-100 on
    /// QiMiDu alone.
    pub fn add_qimidu(&mut self, delta: i64) {
        if self.has_cm_record {
            if self.qimidu < METER_CLAMP {
                self.qimidu = (self.qimidu + delta).min(METER_CLAMP);
            }
        } else {
            self.cmdu = 0;
            self.qimidu = delta;
            self.has_cm_record = true;
        }
        self.met = true;
    }

    /// Recovered `AddCharChuiMianDataAndQinMiduByID`: both adds,
    /// each independently gated on its own value being < 100.
    pub fn add_cmdu_and_qimidu(&mut self, cm_delta: i64, qi_delta: i64) {
        if self.has_cm_record {
            if self.cmdu < METER_CLAMP {
                self.cmdu = (self.cmdu + cm_delta).min(METER_CLAMP);
            }
            if self.qimidu < METER_CLAMP {
                self.qimidu = (self.qimidu + qi_delta).min(METER_CLAMP);
            }
        } else {
            self.cmdu = cm_delta;
            self.qimidu = qi_delta;
            self.has_cm_record = true;
        }
        self.met = true;
    }

    /// Recovered `AddCharHaoGanDu`: `HGDu += Data`, upper clamp
    /// 100 only, no lower clamp. (The state-level no-op for an
    /// unknown character is the caller's discipline.)
    pub fn add_hgdu(&mut self, data: i64) {
        self.hgdu = (self.hgdu + data).min(HGDU_CLAMP);
        self.has_char_data = true;
        self.met = true;
    }

    /// Recovered `AddCharYinDangData`: exp += Data; if exp reaches
    /// the current level's ConfYDExp requirement, level += 1 and
    /// exp resets to 0 (**overflow discarded, one level per
    /// add**). A first add for a char with no DicCharData record
    /// creates it at level 0 with exp = Data (no level check on
    /// creation, as recovered).
    pub fn add_yd(&mut self, data: i64, tables: &Tables) {
        if !self.has_char_data {
            self.yd_level = 0;
            self.yd_exp = data;
            self.has_char_data = true;
            self.met = true;
            return;
        }
        let exp = self.yd_exp + data;
        if exp >= tables.yd_exp_required(self.yd_level) {
            self.yd_level += 1;
            self.yd_exp = 0;
        } else {
            self.yd_exp = exp;
        }
        self.met = true;
    }

    /// CM tier 1–3. **Authored** (battery S2-LV-05, unchanged by
    /// G3 — no Conf table defines tier cut-points): thirds of the
    /// character's own MaxCMDu denominator.
    pub fn cm_tier(&self, max_cmdu: i64) -> i64 {
        if max_cmdu <= 0 {
            return 1;
        }
        let third = (max_cmdu + 2) / 3; // ceil(cap/3)
        if self.cmdu < third {
            1
        } else if self.cmdu < 2 * third {
            2
        } else {
            3
        }
    }
}

/// Recovered `FunIsCMDuEnoughChar`: pass iff a CM record exists
/// and CMDu >= threshold. The threshold is the graph node's own
/// parameter; `None` applies the recovered default of 100.
pub fn cm_gate(ch: &CharState, threshold: Option<i64>) -> bool {
    ch.has_cm_record && ch.cmdu >= threshold.unwrap_or(100)
}

/// Recovered `FunIsCharCM`: pass iff a CM record exists (any CMDu).
pub fn is_char_cm(ch: &CharState) -> bool {
    ch.has_cm_record
}

/// Recovered completion thresholds, hard-coded in the original
/// code (`FunGetCharCMD`): the code pairing governs — it
/// supersedes the census's ConfNPC pairing for RenQiGirl/BossGirl
/// (G3 evaluation, hero-review rule 13).
pub fn completion_threshold(char_id: &str) -> Option<i64> {
    match char_id {
        "BossGirl" => Some(30),
        "RenQiGirl" => Some(50),
        "NvFangDongGirl" => Some(60),
        _ => None,
    }
}

/// Recovered `FunGetCharCMD` port: how many of the three CM
/// characters are at their completion threshold (0–3).
pub fn completion_count(chars: &BTreeMap<String, CharState>) -> i64 {
    ["BossGirl", "RenQiGirl", "NvFangDongGirl"]
        .iter()
        .filter(|id| {
            let t = completion_threshold(id).unwrap_or(0);
            chars.get(**id).map(|c| c.cmdu >= t).unwrap_or(false)
        })
        .count() as i64
}

/// The code-side sleep-SX gate (recovered): YD level >= 5.
pub fn sleep_sx_allowed(ch: &CharState) -> bool {
    ch.has_char_data && ch.yd_level >= SLEEP_SX_YD_LEVEL
}
