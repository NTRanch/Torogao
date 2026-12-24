//! torogao-succubus-core — clean-room mechanism + recovered-value
//! core for "Succubus Successor: Delilah's Juicy Journey"
//! (Unity 2022.3.62f2 Mono, RamenCatStudio v1.0.021).
//!
//! The mechanism layer is a port of the prior lane's proven
//! `succubus-successor-core` (cleanroom archive of record,
//! RECORD #250: cargo test 24/24, demo twin-run byte-identical),
//! carried into torogao under the pixel-art full-RE programme
//! (Leg C, 2026-12-20). The recovered-value layer (`values`)
//! carries the REAL setting rows recovered by Leg A from
//! `sharedassets0.assets`: AchievementSetting (34 rows),
//! DialogDataSetting wiring (60 groups / 575 lines),
//! R18FilterSetting (6 locale buckets, full keyword lists,
//! mask U+25CF), WeaponSkinSetting (9 rows), and the recovered
//! PlayMaker FSM tuning census (1,301 of 17,433 FSMs; the
//! 12,841-FSM tail is residual R1 and is NOT represented here).
//! Numbers the recovery did not reach are estate design values
//! and are named `ESTATE_*` wherever they appear — an estate
//! value never masquerades as the original's.
//!
//! Measured systems modelled:
//! - SexExtract: 6 enemy classes with per-class achievement thresholds
//!   (SOLDIER 32, ROOKIE 16, ORC 16, ELF 16, ELITE 12, DEMON 16) and
//!   total-count milestones 20 / 50 / 100 (ACHIEVEMENT_TYPE of record).
//! - Achievements: 34 types; story chain prologue -> ch1..3 -> final;
//!   soul-mark counts 12 / all; five upgrade tracks; STAT_HP_600;
//!   gallery-all; ACHIEVEMENT_MASTER when every other type is earned.
//! - Weapon skins: 9 attack-pod skins (WEAPON_SKIN_ID), DLC registry
//!   gated by a licence-key verifier (key format DELUXE-WEAPON-<4 digits>).
//! - R18 content filter: when the R18 switch is on, dialogue text is
//!   passed through a per-locale replacement bucket; switch off or a
//!   missing bucket leaves text unchanged (fail-open, as measured).
//! - Save: slotted ES3-style save with a keyed checksum; saving before
//!   any slot was loaded is refused (fail-closed, as measured);
//!   tampered or malformed saves are refused.
//! - Dialogue: 60 dialog title types, a 20-entry character roster
//!   (CHARACTER_TYPE incl. Null), 13 character action/expression types
//!   (CHARACTER_ACTION_TYPE).
//! - Audio routing: FMOD-style event ids (SE range from 1, CV voice
//!   range 6000..), 3 mixer snapshots (Base / GameSex / UI), and one
//!   exclusive voice channel: a new voice line stops the previous.
//!   This layer models routing only, never sound; the decoded
//!   banks' asset index and name-side cue resolution live in
//!   `audio` (R3 recovered 2026-12-21: all 1,168 subsounds
//!   decoded by fathom's native decode_fsb5). Unrecovered,
//!   named: the FMOD event-GUID-exact per-line pick (the
//!   strings bank's compressed path table).
//! - Presentation: fixed 60 FPS target (GameData.FPS = 60).
//!
//! The shipped-text layer (`text`) carries the estate-authored
//! idiomatic-English set for the full recovered segment
//! inventory (1,087 segments across the DialogData, UI_Content
//! and Achievement tables; R5, 2026-12-21). The original's
//! verbatim text stays in the RE seat under the record fence;
//! only the estate's own translation ships.

pub mod audio;
pub mod text;
pub mod values;

use std::collections::BTreeMap;
use std::fmt;

// ---------- SexExtract ----------
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum EnemyClass {
    Soldier,
    Rookie,
    Orc,
    Elf,
    Elite,
    Demon,
}

impl EnemyClass {
    pub fn all() -> [EnemyClass; 6] {
        [
            EnemyClass::Soldier,
            EnemyClass::Rookie,
            EnemyClass::Orc,
            EnemyClass::Elf,
            EnemyClass::Elite,
            EnemyClass::Demon,
        ]
    }
    /// Measured per-class achievement threshold (ACHIEVEMENT_TYPE:
    /// SEX_EXTRACT_SOLDIER_32, _ROOKIE_16, _ORC_16, _ELF_16, _ELITE_12, _DEMON_16).
    pub fn achievement_threshold(self) -> u32 {
        match self {
            EnemyClass::Soldier => 32,
            EnemyClass::Rookie => 16,
            EnemyClass::Orc => 16,
            EnemyClass::Elf => 16,
            EnemyClass::Elite => 12,
            EnemyClass::Demon => 16,
        }
    }
}

/// Measured total-count milestones: SEX_EXTRACT_COUNT_20 / _50 / _100.
pub const EXTRACT_TOTAL_MILESTONES: [u32; 3] = [20, 50, 100];
/// Measured stat achievement threshold: STAT_HP_600.
pub const HP_ACHIEVEMENT_THRESHOLD: u32 = 600;
/// Measured soul-mark achievement count: SOUL_MARK_12.
pub const SOUL_MARK_ACHIEVEMENT: u32 = 12;

// ---------- Achievements ----------
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Achievement {
    StoryPrologueStart,
    StoryPrologueClear,
    StoryChapter1Clear,
    StoryChapter2Clear,
    StoryChapter3Clear,
    StoryFinalClear,
    SoulMark12,
    SoulMarkAll,
    SoulMarkSideB12,
    SoulMarkSideBAll,
    EquipWindAmulet,
    EquipFoldingFan,
    EquipLeatherBoots,
    EquipCourageNecklace,
    MapExplore100,
    UpgradeAllHeart,
    UpgradeAllPower,
    UpgradeAllHealing,
    UpgradeAllBoost,
    UpgradeAllMana,
    CollectAllItems,
    SexExtractFirst,
    SexExtractSoldier,
    SexExtractRookie,
    SexExtractOrc,
    SexExtractElf,
    SexExtractElite,
    SexExtractDemon,
    StatHp600,
    SexExtractCount20,
    SexExtractCount50,
    SexExtractCount100,
    GalleryAllUnlock,
    AchievementMaster,
}

impl Achievement {
    /// The measured ACHIEVEMENT_TYPE table has exactly 34 entries.
    pub fn count() -> usize {
        34
    }
    pub fn all() -> [Achievement; 34] {
        use Achievement::*;
        [
            StoryPrologueStart,
            StoryPrologueClear,
            StoryChapter1Clear,
            StoryChapter2Clear,
            StoryChapter3Clear,
            StoryFinalClear,
            SoulMark12,
            SoulMarkAll,
            SoulMarkSideB12,
            SoulMarkSideBAll,
            EquipWindAmulet,
            EquipFoldingFan,
            EquipLeatherBoots,
            EquipCourageNecklace,
            MapExplore100,
            UpgradeAllHeart,
            UpgradeAllPower,
            UpgradeAllHealing,
            UpgradeAllBoost,
            UpgradeAllMana,
            CollectAllItems,
            SexExtractFirst,
            SexExtractSoldier,
            SexExtractRookie,
            SexExtractOrc,
            SexExtractElf,
            SexExtractElite,
            SexExtractDemon,
            StatHp600,
            SexExtractCount20,
            SexExtractCount50,
            SexExtractCount100,
            GalleryAllUnlock,
            AchievementMaster,
        ]
    }
}

// ---------- Weapon skins / DLC ----------
/// Measured WEAPON_SKIN_ID table: 9 attack-pod skins.
pub const WEAPON_SKINS: [&str; 9] = [
    "Player_AttackPod_Salome",
    "Player_AttackPod_Delilah",
    "Player_AttackPod_Wing_B",
    "Player_AttackPod_John",
    "Player_AttackPod_David",
    "Player_AttackPod_EvilGod",
    "Player_AttackPod_SexSecrets",
    "Player_AttackPod_Dark",
    "Player_AttackPod_Light",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreError {
    SaveBeforeLoad,
    TamperedSave,
    MalformedSave,
    UnknownSkin,
    InvalidDlcKey,
    UnknownDialogTitle,
    UnknownCharacter,
    InvalidAction,
}
impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self)
    }
}
impl std::error::Error for CoreError {}

/// DLC licence-key verifier, modelled on the holding's key artefact:
/// the shipped .dlc file carries one ASCII key of the form
/// DELUXE-WEAPON-<4 digits>. The verifier checks the form and that the
/// key is the one registered for the package.
pub struct DlcRegistry {
    packages: BTreeMap<String, (String, Vec<String>)>,
}
impl Default for DlcRegistry {
    fn default() -> Self {
        DlcRegistry::new()
    }
}
impl DlcRegistry {
    pub fn new() -> Self {
        DlcRegistry {
            packages: BTreeMap::new(),
        }
    }
    pub fn register(&mut self, package: &str, key: &str, skins: &[&str]) {
        self.packages.insert(
            package.to_string(),
            (
                key.to_string(),
                skins.iter().map(|s| s.to_string()).collect(),
            ),
        );
    }
    pub fn key_form_valid(key: &str) -> bool {
        let rest = match key.strip_prefix("DELUXE-WEAPON-") {
            Some(r) => r,
            None => return false,
        };
        rest.len() == 4 && rest.bytes().all(|b| b.is_ascii_digit())
    }
    pub fn verify(&self, package: &str, key: &str) -> Result<Vec<String>, CoreError> {
        if !Self::key_form_valid(key) {
            return Err(CoreError::InvalidDlcKey);
        }
        match self.packages.get(package) {
            Some((registered, skins)) if registered == key => Ok(skins.clone()),
            _ => Err(CoreError::InvalidDlcKey),
        }
    }
}

// ---------- R18 filter ----------
/// Per-locale replacement bucket (R18FilterSetting shape). When the
/// R18 switch is ON, text passes through the bucket for the current
/// locale; switch OFF or missing bucket returns the text unchanged.
pub struct R18Filter {
    pub switch_on: bool,
    buckets: BTreeMap<String, Vec<(String, String)>>,
}
impl R18Filter {
    pub fn new(switch_on: bool) -> Self {
        R18Filter {
            switch_on,
            buckets: BTreeMap::new(),
        }
    }
    pub fn add_bucket(&mut self, locale: &str, pairs: Vec<(String, String)>) {
        self.buckets.insert(locale.to_string(), pairs);
    }
    pub fn apply(&self, text: &str, locale: &str) -> String {
        if !self.switch_on {
            return text.to_string();
        }
        match self.buckets.get(locale) {
            None => text.to_string(),
            Some(pairs) => {
                let mut out = text.to_string();
                for (from, to) in pairs {
                    out = out.replace(from.as_str(), to.as_str());
                }
                out
            }
        }
    }
}

// ---------- Dialogue ----------
/// Measured CHARACTER_TYPE roster: 21 entries incl. Null = -1
/// (20 named entries: 10 principals/variants + 10 generic roles).
pub const CHARACTERS: [&str; 21] = [
    "Null",
    "Delilah",
    "Salome",
    "Manelle",
    "John",
    "Eliza",
    "Shalumi",
    "OberonVII",
    "Belladonna",
    "Greatdick",
    "ElfWitch",
    "Villager",
    "Delilah_Normal",
    "John_Hentai",
    "Salome_ProjectorLook",
    "Orc",
    "LandmineStyleB",
    "Otakukun",
    "Adventurer",
    "ApprenticeNun",
    "Soldier",
];
/// Measured CHARACTER_ACTION_TYPE: 13 entries incl. Null.
pub const CHARACTER_ACTIONS: [&str; 13] = [
    "Null",
    "Normal",
    "Smile",
    "Bewitch",
    "Injured",
    "Angry",
    "Shy",
    "Surprise",
    "Sad",
    "Mask",
    "Mouthball",
    "MaskAndMouthball",
    "Awake",
];
/// Measured DIALOG_TITLE_TYPE count: 60 entries incl. Null
/// (59 named dialog groups).
pub const DIALOG_TITLE_COUNT: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogLine {
    pub character: String,
    pub action: String,
    pub text_key: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogGroup {
    pub title: String,
    pub lines: Vec<DialogLine>,
}
pub struct DialogBook {
    groups: BTreeMap<String, DialogGroup>,
}
impl Default for DialogBook {
    fn default() -> Self {
        DialogBook::new()
    }
}
impl DialogBook {
    pub fn new() -> Self {
        DialogBook {
            groups: BTreeMap::new(),
        }
    }
    pub fn add(&mut self, group: DialogGroup) -> Result<(), CoreError> {
        for line in &group.lines {
            if !CHARACTERS.contains(&line.character.as_str()) {
                return Err(CoreError::UnknownCharacter);
            }
            if !CHARACTER_ACTIONS.contains(&line.action.as_str()) {
                return Err(CoreError::InvalidAction);
            }
        }
        self.groups.insert(group.title.clone(), group);
        Ok(())
    }
    pub fn get(&self, title: &str) -> Result<&DialogGroup, CoreError> {
        self.groups.get(title).ok_or(CoreError::UnknownDialogTitle)
    }
    pub fn len(&self) -> usize {
        self.groups.len()
    }
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

// ---------- Audio routing ----------
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Snapshot {
    Base,
    GameSex,
    Ui,
}
/// FMOD-style event id space: SE events from 1; CV (character voice)
/// events live in the 6000 block (measured max 6014).
pub fn is_voice_event(id: u32) -> bool {
    (6000..7000).contains(&id)
}
pub fn is_se_event(id: u32) -> bool {
    (1..6000).contains(&id)
}

/// One exclusive voice channel (VOICE_CHANNEL::FuckModeVoice is the
/// measured set's single entry): starting a line stops the current one.
pub struct VoiceChannel {
    pub current: Option<u32>,
    pub stopped: Vec<u32>,
}
impl Default for VoiceChannel {
    fn default() -> Self {
        VoiceChannel::new()
    }
}
impl VoiceChannel {
    pub fn new() -> Self {
        VoiceChannel {
            current: None,
            stopped: Vec::new(),
        }
    }
    pub fn play(&mut self, event_id: u32) {
        if let Some(prev) = self.current.replace(event_id) {
            self.stopped.push(prev);
        }
    }
    pub fn stop(&mut self) {
        if let Some(prev) = self.current.take() {
            self.stopped.push(prev);
        }
    }
}

// ---------- Game state + save ----------
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameState {
    pub extract_counts: BTreeMap<String, u32>,
    pub total_extracts: u32,
    pub hp: u32,
    pub soul_marks: u32,
    pub soul_marks_side_b: u32,
    pub unlocked_skins: Vec<String>,
    pub achievements: Vec<String>,
    pub chapter_cleared: u32,
    pub prologue_started: bool,
    pub prologue_cleared: bool,
}
impl Default for GameState {
    fn default() -> Self {
        GameState::new()
    }
}
impl GameState {
    pub fn new() -> Self {
        GameState {
            extract_counts: BTreeMap::new(),
            total_extracts: 0,
            hp: 0,
            soul_marks: 0,
            soul_marks_side_b: 0,
            unlocked_skins: Vec::new(),
            achievements: Vec::new(),
            chapter_cleared: 0,
            prologue_started: false,
            prologue_cleared: false,
        }
    }
    fn grant(&mut self, a: Achievement) {
        let name = format!("{:?}", a);
        if !self.achievements.contains(&name) {
            self.achievements.push(name);
        }
    }
    fn class_achievement(c: EnemyClass) -> Achievement {
        match c {
            EnemyClass::Soldier => Achievement::SexExtractSoldier,
            EnemyClass::Rookie => Achievement::SexExtractRookie,
            EnemyClass::Orc => Achievement::SexExtractOrc,
            EnemyClass::Elf => Achievement::SexExtractElf,
            EnemyClass::Elite => Achievement::SexExtractElite,
            EnemyClass::Demon => Achievement::SexExtractDemon,
        }
    }
    /// One sex-extract event against a class of enemy. Grants the
    /// first-extract, per-class threshold, and total milestones.
    pub fn record_extract(&mut self, class: EnemyClass) {
        let key = format!("{:?}", class);
        let n = {
            let e = self.extract_counts.entry(key).or_insert(0);
            *e += 1;
            *e
        };
        self.total_extracts += 1;
        if self.total_extracts == 1 {
            self.grant(Achievement::SexExtractFirst);
        }
        if n >= class.achievement_threshold() {
            self.grant(Self::class_achievement(class));
        }
        for (i, m) in EXTRACT_TOTAL_MILESTONES.iter().enumerate() {
            if self.total_extracts >= *m {
                self.grant(
                    [
                        Achievement::SexExtractCount20,
                        Achievement::SexExtractCount50,
                        Achievement::SexExtractCount100,
                    ][i],
                );
            }
        }
        self.check_master();
    }
    /// The presented build's prologue completion (Delilah
    /// build-acts Act 2, 2026-12-24): the run's ending state —
    /// sets the story flag and grants the recovered story
    /// achievement. Before this act no caller set
    /// `prologue_cleared` or granted `StoryPrologueClear`; the
    /// game crate's ending trigger is the first.
    pub fn complete_prologue(&mut self) {
        self.prologue_cleared = true;
        self.grant(Achievement::StoryPrologueClear);
        self.check_master();
    }
    pub fn set_hp(&mut self, hp: u32) {
        self.hp = hp;
        if hp >= HP_ACHIEVEMENT_THRESHOLD {
            self.grant(Achievement::StatHp600);
        }
        self.check_master();
    }
    pub fn add_soul_marks(&mut self, n: u32, total_available: u32, side_b: bool) {
        if side_b {
            self.soul_marks_side_b += n;
            if self.soul_marks_side_b >= SOUL_MARK_ACHIEVEMENT {
                self.grant(Achievement::SoulMarkSideB12);
            }
            if total_available > 0 && self.soul_marks_side_b >= total_available {
                self.grant(Achievement::SoulMarkSideBAll);
            }
        } else {
            self.soul_marks += n;
            if self.soul_marks >= SOUL_MARK_ACHIEVEMENT {
                self.grant(Achievement::SoulMark12);
            }
            if total_available > 0 && self.soul_marks >= total_available {
                self.grant(Achievement::SoulMarkAll);
            }
        }
        self.check_master();
    }
    fn check_master(&mut self) {
        let others = Achievement::all()
            .iter()
            .filter(|a| **a != Achievement::AchievementMaster)
            .all(|a| self.achievements.contains(&format!("{:?}", a)));
        if others {
            self.grant(Achievement::AchievementMaster);
        }
    }
    /// Canonical serialisation (estate-side analogue of the ES3 slot
    /// payload): sorted, deterministic.
    pub fn canonical(&self) -> String {
        let mut s = String::new();
        s.push_str("SS1\n");
        for (k, v) in &self.extract_counts {
            s.push_str(&format!("extract:{}={}\n", k, v));
        }
        s.push_str(&format!("total={}\n", self.total_extracts));
        s.push_str(&format!("hp={}\n", self.hp));
        s.push_str(&format!("marks={}\n", self.soul_marks));
        s.push_str(&format!("marks_b={}\n", self.soul_marks_side_b));
        let mut skins = self.unlocked_skins.clone();
        skins.sort();
        s.push_str(&format!("skins={}\n", skins.join(",")));
        let mut ach = self.achievements.clone();
        ach.sort();
        s.push_str(&format!("achievements={}\n", ach.join(",")));
        s.push_str(&format!("chapter={}\n", self.chapter_cleared));
        s.push_str(&format!(
            "prologue={}/{}\n",
            self.prologue_started as u8, self.prologue_cleared as u8
        ));
        s
    }
}

fn keyed_checksum(key: &str, payload: &str) -> u64 {
    // FNV-1a 64 keyed by the save key string (estate analogue of the
    // measured ES3 encrypted slot; not the original scheme).
    let mut h: u64 = 0xcbf29ce484222325;
    for b in key.bytes().chain(payload.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Slotted save store. Saving before any load is refused, as measured
/// (SaveManager refuses to save a slot that was never loaded).
pub struct SaveStore {
    key: String,
    loaded: bool,
    slots: BTreeMap<u32, String>,
}
impl SaveStore {
    pub fn new(key: &str) -> Self {
        SaveStore {
            key: key.to_string(),
            loaded: false,
            slots: BTreeMap::new(),
        }
    }
    pub fn mark_loaded(&mut self) {
        self.loaded = true;
    }
    pub fn save(&mut self, slot: u32, state: &GameState) -> Result<(), CoreError> {
        if !self.loaded {
            return Err(CoreError::SaveBeforeLoad);
        }
        let payload = state.canonical();
        let sum = keyed_checksum(&self.key, &payload);
        self.slots
            .insert(slot, format!("{:016x}\n{}", sum, payload));
        Ok(())
    }
    pub fn raw_slot(&self, slot: u32) -> Option<&str> {
        self.slots.get(&slot).map(|s| s.as_str())
    }
    pub fn load_raw(&self, raw: &str) -> Result<GameState, CoreError> {
        let (head, payload) = raw.split_once('\n').ok_or(CoreError::MalformedSave)?;
        let expect = format!("{:016x}", keyed_checksum(&self.key, payload));
        if head != expect {
            return Err(CoreError::TamperedSave);
        }
        parse_canonical(payload)
    }
    pub fn load(&self, slot: u32) -> Result<GameState, CoreError> {
        let raw = self
            .slots
            .get(&slot)
            .ok_or(CoreError::MalformedSave)?
            .clone();
        self.load_raw(&raw)
    }
}

fn parse_canonical(payload: &str) -> Result<GameState, CoreError> {
    let mut st = GameState::new();
    let mut lines = payload.lines();
    if lines.next() != Some("SS1") {
        return Err(CoreError::MalformedSave);
    }
    for line in lines {
        let (k, v) = line.split_once('=').ok_or(CoreError::MalformedSave)?;
        match k {
            _ if k.starts_with("extract:") => {
                let n: u32 = v.parse().map_err(|_| CoreError::MalformedSave)?;
                st.extract_counts
                    .insert(k["extract:".len()..].to_string(), n);
            }
            "total" => st.total_extracts = v.parse().map_err(|_| CoreError::MalformedSave)?,
            "hp" => st.hp = v.parse().map_err(|_| CoreError::MalformedSave)?,
            "marks" => st.soul_marks = v.parse().map_err(|_| CoreError::MalformedSave)?,
            "marks_b" => st.soul_marks_side_b = v.parse().map_err(|_| CoreError::MalformedSave)?,
            "skins" => {
                if !v.is_empty() {
                    st.unlocked_skins = v.split(',').map(|s| s.to_string()).collect();
                }
            }
            "achievements" => {
                if !v.is_empty() {
                    st.achievements = v.split(',').map(|s| s.to_string()).collect();
                }
            }
            "chapter" => st.chapter_cleared = v.parse().map_err(|_| CoreError::MalformedSave)?,
            "prologue" => {
                let (a, b) = v.split_once('/').ok_or(CoreError::MalformedSave)?;
                st.prologue_started = a == "1";
                st.prologue_cleared = b == "1";
            }
            _ => return Err(CoreError::MalformedSave),
        }
    }
    Ok(st)
}

/// Measured presentation constants.
pub const TARGET_FPS: u32 = 60;

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- validation ----------
    #[test]
    fn per_class_thresholds_measured() {
        assert_eq!(EnemyClass::Soldier.achievement_threshold(), 32);
        assert_eq!(EnemyClass::Rookie.achievement_threshold(), 16);
        assert_eq!(EnemyClass::Orc.achievement_threshold(), 16);
        assert_eq!(EnemyClass::Elf.achievement_threshold(), 16);
        assert_eq!(EnemyClass::Elite.achievement_threshold(), 12);
        assert_eq!(EnemyClass::Demon.achievement_threshold(), 16);
    }
    #[test]
    fn achievement_table_has_34_entries() {
        assert_eq!(Achievement::count(), 34);
        assert_eq!(Achievement::all().len(), 34);
    }
    #[test]
    fn first_extract_grants_first_achievement() {
        let mut st = GameState::new();
        st.record_extract(EnemyClass::Orc);
        assert!(st.achievements.contains(&"SexExtractFirst".to_string()));
        assert_eq!(st.total_extracts, 1);
    }
    #[test]
    fn soldier_threshold_at_32_not_before() {
        let mut st = GameState::new();
        for _ in 0..31 {
            st.record_extract(EnemyClass::Soldier);
        }
        assert!(!st.achievements.contains(&"SexExtractSoldier".to_string()));
        st.record_extract(EnemyClass::Soldier);
        assert!(st.achievements.contains(&"SexExtractSoldier".to_string()));
    }
    #[test]
    fn total_milestones_20_50_100() {
        let mut st = GameState::new();
        for _ in 0..100 {
            st.record_extract(EnemyClass::Elite);
        }
        for m in [
            "SexExtractCount20",
            "SexExtractCount50",
            "SexExtractCount100",
        ] {
            assert!(st.achievements.contains(&m.to_string()), "missing {}", m);
        }
    }
    #[test]
    fn hp_600_grants_stat_achievement() {
        let mut st = GameState::new();
        st.set_hp(599);
        assert!(!st.achievements.contains(&"StatHp600".to_string()));
        st.set_hp(600);
        assert!(st.achievements.contains(&"StatHp600".to_string()));
    }
    #[test]
    fn soul_marks_12_and_all() {
        let mut st = GameState::new();
        st.add_soul_marks(12, 20, false);
        assert!(st.achievements.contains(&"SoulMark12".to_string()));
        assert!(!st.achievements.contains(&"SoulMarkAll".to_string()));
        st.add_soul_marks(8, 20, false);
        assert!(st.achievements.contains(&"SoulMarkAll".to_string()));
    }
    #[test]
    fn weapon_skin_table_has_9() {
        assert_eq!(WEAPON_SKINS.len(), 9);
        assert!(WEAPON_SKINS.contains(&"Player_AttackPod_Salome"));
    }
    #[test]
    fn dlc_key_verify_registered() {
        let mut reg = DlcRegistry::new();
        reg.register(
            "DeluxeWeaponAppearancePack",
            "DELUXE-WEAPON-2026",
            &["Player_AttackPod_Dark"],
        );
        let skins = reg
            .verify("DeluxeWeaponAppearancePack", "DELUXE-WEAPON-2026")
            .unwrap();
        assert_eq!(skins, vec!["Player_AttackPod_Dark".to_string()]);
    }
    #[test]
    fn r18_filter_applies_when_on() {
        let mut f = R18Filter::new(true);
        f.add_bucket("en", vec![("WORD".to_string(), "****".to_string())]);
        assert_eq!(f.apply("a WORD here", "en"), "a **** here");
    }
    #[test]
    fn r18_filter_off_leaves_text() {
        let mut f = R18Filter::new(false);
        f.add_bucket("en", vec![("WORD".to_string(), "****".to_string())]);
        assert_eq!(f.apply("a WORD here", "en"), "a WORD here");
    }
    #[test]
    fn dialog_book_round_trip() {
        let mut book = DialogBook::new();
        book.add(DialogGroup {
            title: "Prologue_Opening".to_string(),
            lines: vec![DialogLine {
                character: "Delilah".to_string(),
                action: "Smile".to_string(),
                text_key: "dlg_0001".to_string(),
            }],
        })
        .unwrap();
        assert_eq!(book.len(), 1);
        assert_eq!(book.get("Prologue_Opening").unwrap().lines.len(), 1);
    }
    #[test]
    fn voice_channel_is_exclusive() {
        let mut vc = VoiceChannel::new();
        vc.play(6001);
        vc.play(6002);
        assert_eq!(vc.current, Some(6002));
        assert_eq!(vc.stopped, vec![6001]);
    }
    #[test]
    fn event_id_ranges() {
        assert!(is_se_event(1));
        assert!(is_se_event(5999));
        assert!(is_voice_event(6014));
        assert!(!is_voice_event(42));
    }
    #[test]
    fn save_round_trip_after_load() {
        let mut store = SaveStore::new("estate-analogue-key");
        store.mark_loaded();
        let mut st = GameState::new();
        st.record_extract(EnemyClass::Demon);
        st.set_hp(640);
        store.save(0, &st).unwrap();
        let back = store.load(0).unwrap();
        assert_eq!(back.canonical(), st.canonical());
    }
    #[test]
    fn fps_target_is_60() {
        assert_eq!(TARGET_FPS, 60);
    }

    // ---------- adversarial ----------
    #[test]
    fn save_before_load_refused() {
        let mut store = SaveStore::new("k");
        let st = GameState::new();
        assert_eq!(store.save(0, &st), Err(CoreError::SaveBeforeLoad));
    }
    #[test]
    fn tampered_save_refused() {
        let mut store = SaveStore::new("k");
        store.mark_loaded();
        let st = GameState::new();
        store.save(1, &st).unwrap();
        let raw = store.raw_slot(1).unwrap().replace("hp=0", "hp=9999");
        assert_eq!(store.load_raw(&raw), Err(CoreError::TamperedSave));
    }
    #[test]
    fn malformed_save_refused() {
        let store = SaveStore::new("k");
        assert_eq!(store.load_raw("not a save"), Err(CoreError::MalformedSave));
        assert_eq!(store.load_raw(""), Err(CoreError::MalformedSave));
    }
    #[test]
    fn wrong_checksum_refused() {
        let store = SaveStore::new("k");
        let forged = "0000000000000000\nSS1\ntotal=0\nhp=0\nmarks=0\nmarks_b=0\nskins=\nachievements=\nchapter=0\nprologue=0/0\n";
        assert_eq!(store.load_raw(forged), Err(CoreError::TamperedSave));
    }
    #[test]
    fn dlc_bad_keys_refused() {
        let mut reg = DlcRegistry::new();
        reg.register(
            "DeluxeWeaponAppearancePack",
            "DELUXE-WEAPON-2026",
            &["Player_AttackPod_Dark"],
        );
        assert_eq!(
            reg.verify("DeluxeWeaponAppearancePack", "DELUXE-WEAPON-2027"),
            Err(CoreError::InvalidDlcKey)
        );
        assert_eq!(
            reg.verify("DeluxeWeaponAppearancePack", "deluxe-weapon-2026"),
            Err(CoreError::InvalidDlcKey)
        );
        assert_eq!(
            reg.verify("DeluxeWeaponAppearancePack", "DELUXE-WEAPON-202"),
            Err(CoreError::InvalidDlcKey)
        );
        assert_eq!(
            reg.verify("OtherPack", "DELUXE-WEAPON-2026"),
            Err(CoreError::InvalidDlcKey)
        );
    }
    #[test]
    fn dialog_unknown_character_and_action_refused() {
        let mut book = DialogBook::new();
        let bad_char = DialogGroup {
            title: "X".to_string(),
            lines: vec![DialogLine {
                character: "Nobody".to_string(),
                action: "Smile".to_string(),
                text_key: "k".to_string(),
            }],
        };
        assert_eq!(book.add(bad_char), Err(CoreError::UnknownCharacter));
        let bad_action = DialogGroup {
            title: "X".to_string(),
            lines: vec![DialogLine {
                character: "Delilah".to_string(),
                action: "Dance".to_string(),
                text_key: "k".to_string(),
            }],
        };
        assert_eq!(book.add(bad_action), Err(CoreError::InvalidAction));
        assert_eq!(book.get("Missing"), Err(CoreError::UnknownDialogTitle));
    }
    #[test]
    fn r18_missing_locale_bucket_fails_open_as_measured() {
        let mut f = R18Filter::new(true);
        f.add_bucket("en", vec![("WORD".to_string(), "****".to_string())]);
        // No bucket for "ja": the original returns the text unchanged
        // when no setting applies; the model must do the same.
        assert_eq!(f.apply("a WORD here", "ja"), "a WORD here");
    }
    #[test]
    fn planted_error_uniform_threshold_misreading_fails() {
        // Planted-error control: a misreading that all classes share a
        // uniform threshold of 16 would grant Soldier at 16 extracts.
        // The measured table has Soldier at 32 — the control asserts
        // the misreading does NOT hold.
        let mut st = GameState::new();
        for _ in 0..16 {
            st.record_extract(EnemyClass::Soldier);
        }
        assert!(
            !st.achievements.contains(&"SexExtractSoldier".to_string()),
            "uniform-16 misreading would have granted Soldier here"
        );
        // And Elite (measured 12) must already hold at 12:
        let mut st2 = GameState::new();
        for _ in 0..12 {
            st2.record_extract(EnemyClass::Elite);
        }
        assert!(st2.achievements.contains(&"SexExtractElite".to_string()));
    }
}
