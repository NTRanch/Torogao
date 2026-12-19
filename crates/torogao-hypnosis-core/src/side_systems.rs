//! Achievement / task / keyword side-systems (S3, census A13).
//!
//! Three small data-driven systems, one state machine:
//!
//! * `ConfAchievement` (24): counter + reward. An event bumps a
//!   counter; at `MaxCount` the achievement completes once and
//!   grants (`RewardItem`, `RewardData`) through its `Func`.
//! * `ConfTask` (1) + `ConfCharLike` (4): the task counter ladder
//!   and the per-character like-tasks (`LikesGO` gifts,
//!   `CompleteTask` scene-graph lists).
//! * `ConfChatKeyWord` (16): keyword flags typed by `InfoType`
//!   (DayLifeInfo / BaseInfo / RelationShip / InvestInfo — the
//!   four censused types) feeding the phone/social layer; a flag,
//!   once set, stays set and gates chat content by type.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// One ConfAchievement row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Achievement {
    pub id: String,
    pub max_count: i64,
    pub reward_item: String,
    pub reward_data: i64,
    pub func: String,
}

/// One ConfCharLike row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharLike {
    pub id: String,
    pub likes_go: String,
    pub task_go: String,
    pub complete_task_graphs: Vec<String>,
}

/// One ConfChatKeyWord row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyWord {
    pub id: String,
    pub info_type: String,
}

/// The side-system tables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideTables {
    pub achievements: Vec<Achievement>,
    pub task_count: usize,
    pub char_likes: Vec<CharLike>,
    pub keywords: Vec<KeyWord>,
}

fn s(v: &Value, field: &str) -> String {
    v.get(field)
        .and_then(Value::as_str)
        .unwrap_or("None")
        .to_string()
}

fn parse_arr(text: &str) -> Result<Vec<Value>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    v.as_array().cloned().ok_or("table: not an array".into())
}

impl SideTables {
    /// Parse the four A13 tables from their Conf JSON texts.
    pub fn from_texts(
        achievement: &str,
        task: &str,
        char_like: &str,
        keyword: &str,
    ) -> Result<Self, String> {
        let achievements = parse_arr(achievement)?
            .iter()
            .map(|r| Achievement {
                id: s(r, "ID"),
                max_count: r.get("MaxCount").and_then(Value::as_i64).unwrap_or(0),
                reward_item: s(r, "RewardItem"),
                reward_data: r.get("RewardData").and_then(Value::as_i64).unwrap_or(0),
                func: s(r, "Func"),
            })
            .collect();
        let task_count = parse_arr(task)?.len();
        let char_likes = parse_arr(char_like)?
            .iter()
            .map(|r| CharLike {
                id: s(r, "ID"),
                likes_go: s(r, "LikesGO"),
                task_go: s(r, "TaskGO"),
                complete_task_graphs: s(r, "CompleteTask")
                    .split(':')
                    .filter(|g| !g.is_empty())
                    .map(str::to_string)
                    .collect(),
            })
            .collect();
        let keywords = parse_arr(keyword)?
            .iter()
            .map(|r| KeyWord {
                id: s(r, "ID"),
                info_type: s(r, "InfoType"),
            })
            .collect();
        Ok(Self {
            achievements,
            task_count,
            char_likes,
            keywords,
        })
    }

    pub fn keyword_types(&self) -> BTreeSet<String> {
        self.keywords.iter().map(|k| k.info_type.clone()).collect()
    }
}

/// Mutable side-system state. All mutations are named commands
/// (editor command-stack discipline); completion is once-only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideState {
    counters: BTreeMap<String, i64>,
    completed: BTreeSet<String>,
    /// Granted rewards, in grant order: (item, data, via Func).
    pub rewards: Vec<(String, i64, String)>,
    flags: BTreeSet<String>,
}

impl SideState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bump an achievement counter by `delta`. On reaching
    /// `MaxCount` the achievement completes and its reward is
    /// granted — once; later bumps change nothing.
    pub fn add_achievement_progress(
        &mut self,
        tables: &SideTables,
        id: &str,
        delta: i64,
    ) -> Result<bool, String> {
        let ach = tables
            .achievements
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| format!("unknown achievement {id}"))?;
        if self.completed.contains(id) {
            return Ok(false);
        }
        let count = self.counters.entry(id.to_string()).or_insert(0);
        *count += delta;
        if *count >= ach.max_count {
            self.completed.insert(id.to_string());
            self.rewards
                .push((ach.reward_item.clone(), ach.reward_data, ach.func.clone()));
            return Ok(true);
        }
        Ok(false)
    }

    pub fn counter(&self, id: &str) -> i64 {
        self.counters.get(id).copied().unwrap_or(0)
    }

    pub fn is_completed(&self, id: &str) -> bool {
        self.completed.contains(id)
    }

    /// Set a keyword flag. Unknown keywords and type mismatches
    /// are refused by name.
    pub fn set_keyword(
        &mut self,
        tables: &SideTables,
        id: &str,
        info_type: &str,
    ) -> Result<(), String> {
        let kw = tables
            .keywords
            .iter()
            .find(|k| k.id == id)
            .ok_or_else(|| format!("unknown keyword {id}"))?;
        if kw.info_type != info_type {
            return Err(format!(
                "keyword {id} is typed {}, not {info_type}",
                kw.info_type
            ));
        }
        self.flags.insert(id.to_string());
        Ok(())
    }

    pub fn has_keyword(&self, id: &str) -> bool {
        self.flags.contains(id)
    }

    /// Deterministic checksum over counters, completions and
    /// flags (FNV-1a over the canonical rendering).
    pub fn checksum(&self) -> u64 {
        let mut text = String::new();
        for (k, v) in &self.counters {
            text.push_str(&format!("{k}={v};"));
        }
        for c in &self.completed {
            text.push_str(&format!("done:{c};"));
        }
        for fl in &self.flags {
            text.push_str(&format!("flag:{fl};"));
        }
        let mut h: u64 = 0xcbf29ce484222325;
        for b in text.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables() -> SideTables {
        SideTables::from_texts(
            r#"[{"ID":"A1","MaxCount":3,"RewardItem":"Coin","RewardData":100,"Func":"AddAchievementReward"}]"#,
            r#"[{"ID":"T1"}]"#,
            r#"[{"ID":"BossGirl","LikesGO":"Rose:BookOfGym","TaskGO":"","CompleteTask":"S2:S3"}]"#,
            r#"[{"ID":"K1","InfoType":"BaseInfo"}]"#,
        )
        .unwrap()
    }

    #[test]
    fn achievement_completes_once_and_grants_once() {
        let t = tables();
        let mut st = SideState::new();
        assert!(!st.add_achievement_progress(&t, "A1", 2).unwrap());
        assert!(st.add_achievement_progress(&t, "A1", 1).unwrap());
        assert!(!st.add_achievement_progress(&t, "A1", 5).unwrap());
        assert_eq!(st.rewards.len(), 1);
        assert_eq!(
            st.rewards[0],
            ("Coin".into(), 100, "AddAchievementReward".into())
        );
    }

    #[test]
    fn keyword_type_mismatch_is_refused() {
        let t = tables();
        let mut st = SideState::new();
        assert!(st.set_keyword(&t, "K1", "DayLifeInfo").is_err());
        st.set_keyword(&t, "K1", "BaseInfo").unwrap();
        assert!(st.has_keyword("K1"));
    }
}
