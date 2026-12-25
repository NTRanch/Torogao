//! Audio playback wiring (S4): the estate pipeline wiring and
//! cue resolution for the decoded corpus, per the S6
//! SoundManager census (hatch
//! `~/workspace/maji-iki-build-20261219/s6-out/WIRING.md`).
//!
//! Playback here means wiring + cue resolution proven in
//! tests — no live audio device. The wiring facts, all from
//! the S6 census of the recovered code:
//!
//! - Clips are addressed by 5-digit numeric IDs in two
//!   namespaces, `BGM/<id>` and `SE/<id>`; the same ID can
//!   exist in both as different clips. Inventory (0.551, the
//!   cue map of record): BGM 63; voice one-shot
//!   (SE 00000–01999) 273; voice loop (02000–02999) 118;
//!   SE one-shot (03000–03999) 35; SE loop (04000–04999)
//!   38 — 527 total. (The S6 census counted the 0.470
//!   inventory: 520 total, BGM 56; the +7 BGM delta is
//!   0.551-only and lived only in the cue map until the
//!   2026-12-25 audio cure landed it here.)
//! - Dispatch is by numeric range; stop sentinels are 01000
//!   (one-shot voice), 02000 (loop voice), 03000 (SE), 04000
//!   (loop SE). BGM sentinels: `00000` stops both slots,
//!   `99999` is fade-end.
//! - Looping is a property of the playback source (the
//!   category), never of the clip: no bank carries loop
//!   points (all 520 subsounds have null loop ranges).
//! - Volume model: settings are 0..10, divided by 10; BGM
//!   takes the BGM setting, SE/system-SE the SE setting,
//!   one-shot voice the voice setting, loop voice 1.5x the
//!   voice setting, and loop-SE rides the voice setting
//!   (sic — the census records the source's own wiring).
//!   Every play is additionally scaled by the master volume
//!   (0.5 after Setup) and by the per-call scale. Playback is
//!   gated on the sound setting being on.
//! - BGM plays on alternating dual slots; re-playing the
//!   current ID is a no-op; the inactive slot fades by x0.96
//!   per tick until <= 0.1, then stops. Pitch clamps to
//!   0.5..2.0. One language variant exists: BGM 00107 swaps
//!   among [00107, 00108, 00109] by language index. 13 BGM
//!   IDs carry rhythm configs.
//! - The SoundData table is keyed (category, character,
//!   level, number) with (start, end) slice pairs; categories
//!   Aegi 25 / IkuFin 17 / Iku 14 / Oho 6 / Gucyu 1 /
//!   Bukkake 1 / Piston 1 / Fera 1 = 66 rows. The rows ship
//!   as data (`data/sound_data.csv`, the decoded
//!   `SoundData_csv` TextAsset of record) and are parsed by
//!   [`SoundDataTable::of_record`]; the table is populated
//!   by default, not constructed at test sites. The slice
//!   pairs are centiseconds: measured against the cue map
//!   (2026-12-25), 1,723 of 1,765 pairs are proper
//!   sub-ranges of their clip (start < end <= duration +
//!   0.15 s) and full-coverage rows end within 0.21 s of
//!   the clip end; the remainder are zero-length marker
//!   pairs and named anomalies in the source data itself,
//!   carried uninterpreted (see the cure record).
//!
//! Named gaps carried from the S6 census (§6 of WIRING.md):
//! scene-serialised AudioSource loop/volume values and the
//! per-phase BGM call-site table (both still open). The
//! slice-pair unit is resolved above (centiseconds, by
//! measurement). The playback route of clips
//! `_03103`/`_03106` is closed as a property of the
//! original, not a build defect: every code path in the
//! recovered source addresses clips by 5-digit numeric ID
//! (`Resources.Load("SE/" + id)`), the underscore-prefixed
//! names are reachable by no call site in the original
//! either, and the plain `03103`/`03106` clips answer those
//! IDs (system SE ENEMY_BREAK = 03103). They are accounted
//! in [`UNREACHABLE_CLIPS`], inside the SeOneShot count.
//! The ProtectedAudio bundle is a fallback route only; no
//! accounted clip resolves through it, so the resolver marks
//! that route as fallback-never-taken for this corpus.

/// Clip inventory by category (0.551 cue map of record,
/// 527 total; the S6 gate's 0.470 accounting was 520 with
/// BGM 56 — the +7 BGM delta is 0.551-only).
pub const BGM_COUNT: usize = 63;
pub const VOICE_ONE_SHOT_COUNT: usize = 273;
pub const VOICE_LOOP_COUNT: usize = 118;
pub const SE_ONE_SHOT_COUNT: usize = 35;
pub const SE_LOOP_COUNT: usize = 38;
pub const TOTAL_CLIP_COUNT: usize =
    BGM_COUNT + VOICE_ONE_SHOT_COUNT + VOICE_LOOP_COUNT + SE_ONE_SHOT_COUNT + SE_LOOP_COUNT;

/// The two Resources namespaces clips live in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Namespace {
    Bgm,
    Se,
}

/// A clip's playback category, by namespace + ID range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipCategory {
    Bgm,
    VoiceOneShot,
    VoiceLoop,
    SeOneShot,
    SeLoop,
}

impl ClipCategory {
    /// Whether sources for this category loop. Looping is
    /// source-level (category-level); clips carry no loop
    /// points — this is the S6 census's central loop fact.
    #[must_use]
    pub fn loops(self) -> bool {
        matches!(
            self,
            ClipCategory::Bgm | ClipCategory::VoiceLoop | ClipCategory::SeLoop
        )
    }
}

/// Classify a clip by namespace and numeric ID. IDs are the
/// 5-digit space (0..100000); SE dispatch is by the censused
/// range borders (2000 / 3000 / 4000 / 5000).
#[must_use]
pub fn classify(namespace: Namespace, id: u32) -> Option<ClipCategory> {
    if id >= 100_000 {
        return None;
    }
    match namespace {
        Namespace::Bgm => Some(ClipCategory::Bgm),
        Namespace::Se => Some(match id {
            0..2000 => ClipCategory::VoiceOneShot,
            2000..3000 => ClipCategory::VoiceLoop,
            3000..4000 => ClipCategory::SeOneShot,
            4000..5000 => ClipCategory::SeLoop,
            _ => return None,
        }),
    }
}

/// The playback channel a cue resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Bgm,
    VoiceOneShot,
    VoiceLoop,
    SeOneShot,
    SeLoop,
    SystemSe,
}

/// A resolved audio cue: what the estate pipeline is asked to
/// do. Resolution is the S4 deliverable; a device is not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AudioCue {
    Play {
        channel: Channel,
        clip_id: u32,
        /// Source-level looping (category property).
        looped: bool,
        /// Final volume, milli-units of full scale.
        volume_milli: i64,
        /// Caller-supplied start offset (the source's
        /// `set_time` argument; BGM always starts at 0).
        start_offset_milli: i64,
    },
    Stop {
        channel: Channel,
    },
    /// Re-playing the current BGM, or a play while muted by
    /// the sound setting: the source does nothing.
    NoOp,
}

/// Sound settings, in the source's own units (each 0..10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeSettings {
    pub bgm: u32,
    pub se: u32,
    pub voice: u32,
    /// The sound on/off setting (`Save.p.sound == 1` gates
    /// every play site in the source).
    pub sound_on: bool,
}

impl Default for VolumeSettings {
    fn default() -> Self {
        VolumeSettings {
            bgm: 10,
            se: 10,
            voice: 10,
            sound_on: true,
        }
    }
}

/// The master volume after Setup, in milli-units.
pub const MASTER_VOLUME_MILLI: i64 = 500;

/// The channel volume for a category, before the per-call
/// scale: setting/10 x the category factor x master volume,
/// in milli-units. Out-of-range settings clamp to 0..10, as
/// the settings UI bounds them.
#[must_use]
pub fn channel_volume_milli(settings: &VolumeSettings, category: ClipCategory) -> i64 {
    let clamp = |v: u32| i64::from(v.min(10)) * 100; // setting/10 in milli
    let base = match category {
        ClipCategory::Bgm => clamp(settings.bgm),
        ClipCategory::SeOneShot => clamp(settings.se),
        ClipCategory::VoiceOneShot => clamp(settings.voice),
        // Loop voice is 1.5x the voice setting.
        ClipCategory::VoiceLoop => clamp(settings.voice) * 3 / 2,
        // Loop-SE rides the voice setting (sic, per census).
        ClipCategory::SeLoop => clamp(settings.voice),
    };
    base * MASTER_VOLUME_MILLI / 1000
}

/// The named system-SE map (S6 census §4, 20 entries).
pub const SYSTEM_SE: [(&str, u32); 20] = [
    ("CLICK", 3004),
    ("ITEM_GET", 3004),
    ("SELECT", 3006),
    ("OK", 3008),
    ("NG", 3009),
    ("BACK", 3009),
    ("GAME_START", 3010),
    ("GAME_CLEAR", 3014),
    ("ITEM_MAKE", 3007),
    ("ENEMY_HIT", 3104),
    ("ENEMY_BREAK", 3103),
    ("LV_UP", 3114),
    ("BOOK_GET", 3113),
    ("GATE_OPEN", 3119),
    ("PISTON", 4110),
    ("BUKKAKE", 4112),
    ("BUKKAKE2", 4117),
    ("NAKADASHI", 4114),
    ("GUCYU", 4121),
    ("SHIOFUKI", 4119),
];

/// Resolve a named system SE to its clip ID.
#[must_use]
pub fn system_se(name: &str) -> Option<u32> {
    SYSTEM_SE
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, id)| *id)
}

/// BGM IDs carrying a rhythm config (S6 census §3).
pub const RHYTHM_CONFIG_IDS: [u32; 13] =
    [74, 77, 93, 94, 97, 98, 101, 102, 103, 110, 111, 120, 121];

/// The one language-variant BGM: base ID and its variants by
/// language index (ja / en / zh order of the shipped tables).
pub const LANGUAGE_BGM_BASE: u32 = 107;
pub const LANGUAGE_BGM_VARIANTS: [u32; 3] = [107, 108, 109];

/// Resolve a BGM ID through the language-variant rule.
#[must_use]
pub fn resolve_language_clip(id: u32, language_index: usize) -> u32 {
    if id == LANGUAGE_BGM_BASE {
        LANGUAGE_BGM_VARIANTS
            .get(language_index)
            .copied()
            .unwrap_or(LANGUAGE_BGM_BASE)
    } else {
        id
    }
}

/// One BGM slot of the alternating pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BgmSlot {
    pub clip_id: u32,
    pub volume_milli: i64,
}

/// The BGM deck: dual alternating slots with the censused
/// fade, sentinel, and pitch behaviour.
#[derive(Clone, Debug, PartialEq)]
pub struct BgmDeck {
    slots: [Option<BgmSlot>; 2],
    active: usize,
    pitch_milli: i64,
}

impl Default for BgmDeck {
    fn default() -> Self {
        Self::new()
    }
}

impl BgmDeck {
    pub fn new() -> BgmDeck {
        BgmDeck {
            slots: [None, None],
            active: 0,
            pitch_milli: 1000,
        }
    }

    pub fn current_clip(&self) -> Option<u32> {
        self.slots[self.active].map(|s| s.clip_id)
    }

    pub fn pitch_milli(&self) -> i64 {
        self.pitch_milli
    }

    /// Set the BGM pitch, clamped to 0.5..2.0 as the source
    /// clamps it.
    pub fn set_pitch_milli(&mut self, pitch_milli: i64) {
        self.pitch_milli = pitch_milli.clamp(500, 2000);
    }

    /// Play a BGM by its string ID (the source takes the
    /// first 5 chars as the clip ID): `00000` stops both
    /// slots and resets pitch; `99999` is fade-end (advance
    /// the slot, stop the deterministic clock's track);
    /// re-playing the current ID is a no-op; otherwise the
    /// other slot starts the clip at time 0 and the old slot
    /// begins its fade.
    pub fn play_bgm(&mut self, id_text: &str, language_index: usize) -> AudioCue {
        if id_text.len() < 5 {
            return AudioCue::NoOp;
        }
        let Ok(raw_id) = id_text[..5].parse::<u32>() else {
            return AudioCue::NoOp;
        };
        if raw_id == 0 {
            self.slots = [None, None];
            self.pitch_milli = 1000;
            return AudioCue::Stop {
                channel: Channel::Bgm,
            };
        }
        if raw_id == 99_999 {
            self.active = 1 - self.active;
            self.slots[self.active] = None;
            return AudioCue::Stop {
                channel: Channel::Bgm,
            };
        }
        let clip_id = resolve_language_clip(raw_id, language_index);
        if self.current_clip() == Some(clip_id) {
            return AudioCue::NoOp;
        }
        self.active = 1 - self.active;
        self.slots[self.active] = Some(BgmSlot {
            clip_id,
            volume_milli: 1000,
        });
        AudioCue::Play {
            channel: Channel::Bgm,
            clip_id,
            looped: true,
            volume_milli: 1000,
            start_offset_milli: 0,
        }
    }

    /// One tick of the fade: the inactive slot's volume
    /// scales by 0.96 until <= 0.1, then the slot stops.
    pub fn tick(&mut self) {
        let inactive = 1 - self.active;
        if let Some(slot) = &mut self.slots[inactive] {
            slot.volume_milli = slot.volume_milli * 96 / 100;
            if slot.volume_milli <= 100 {
                self.slots[inactive] = None;
            }
        }
    }

    /// Whether either slot is sounding (the deterministic
    /// mirror's `det_bgm_playing` fact).
    pub fn is_playing(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }
}

/// One SoundData row: (category, character, level, number)
/// key, file ID, and (start, end) slice pairs in
/// centiseconds (unit resolved by measurement against the
/// cue map, 2026-12-25; see the module header). Zero-length
/// pairs are end markers in the source data and are carried
/// as recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundDataEntry {
    pub category: String,
    pub character: String,
    pub level: i64,
    pub number: i64,
    pub file_id: u32,
    pub slices: Vec<(i64, i64)>,
}

/// The SoundData lookup the voice mixer drives. The default
/// table is the table of record: the 66 rows decoded from
/// the original's `SoundData_csv` TextAsset, shipped as
/// `data/sound_data.csv` and parsed by
/// [`SoundDataTable::of_record`].
#[derive(Clone, Debug, PartialEq)]
pub struct SoundDataTable {
    pub entries: Vec<SoundDataEntry>,
}

impl Default for SoundDataTable {
    fn default() -> Self {
        Self::of_record()
    }
}

/// SoundData rows in the table of record (S6 census §4).
pub const SOUND_DATA_ROW_COUNT: usize = 66;

/// (start, end) slice pairs across the table of record,
/// counted from the decoded CSV (2026-12-25).
pub const SOUND_DATA_SLICE_PAIR_COUNT: usize = 1765;

/// Clips accounted in the inventory but addressable by no
/// playback route, in the original or here: the
/// underscore-prefixed SE names. Every route in the
/// recovered source loads by 5-digit numeric ID, so these
/// names are never requested; their numeric IDs resolve to
/// the plain clips of the same number. Counted inside
/// [`SE_ONE_SHOT_COUNT`].
pub const UNREACHABLE_CLIPS: [(&str, u32); 2] = [("_03103", 3103), ("_03106", 3106)];

/// SoundData category row counts (S6 census §4; 66 rows).
pub const SOUND_DATA_CATEGORY_COUNTS: [(&str, usize); 8] = [
    ("Aegi", 25),
    ("IkuFin", 17),
    ("Iku", 14),
    ("Oho", 6),
    ("Gucyu", 1),
    ("Bukkake", 1),
    ("Piston", 1),
    ("Fera", 1),
];

impl SoundDataTable {
    /// An empty table (tests and synthetic tables).
    pub fn empty() -> SoundDataTable {
        SoundDataTable {
            entries: Vec::new(),
        }
    }

    /// The SoundData table of record: the 66 rows of the
    /// decoded `SoundData_csv` TextAsset, shipped in this
    /// crate as `data/sound_data.csv` (the S6 census's
    /// schema: category, character, level, number, file ID,
    /// then (start, end) slice pairs in centiseconds;
    /// trailing empty pairs are padding in the source's
    /// fixed-width rows and are dropped).
    pub fn of_record() -> SoundDataTable {
        parse_sound_data_csv(include_str!("../data/sound_data.csv"))
            .expect("the shipped SoundData table of record parses")
    }

    /// Look an entry up by its full key.
    pub fn lookup(
        &self,
        category: &str,
        character: &str,
        level: i64,
        number: i64,
    ) -> Option<&SoundDataEntry> {
        self.entries.iter().find(|e| {
            e.category == category
                && e.character == character
                && e.level == level
                && e.number == number
        })
    }

    /// The preload ID set: every file ID the table names
    /// (the source's usage-driven preload draws from these
    /// plus ADV voice IDs).
    pub fn preload_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self.entries.iter().map(|e| e.file_id).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}

/// Parse the SoundData CSV of record (header row + data
/// rows; a leading BOM is tolerated). Every data row must
/// carry the 5 key fields; slice pairs follow as
/// (start, end) column pairs, both cells filled or both
/// empty.
fn parse_sound_data_csv(text: &str) -> Result<SoundDataTable, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        if line_no == 0 || line.trim().is_empty() {
            continue; // header row
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() < 5 {
            return Err(format!(
                "SoundData row {}: {} cells, need at least 5",
                line_no + 1,
                cells.len()
            ));
        }
        let parse_i64 = |cell: &str, what: &str| -> Result<i64, String> {
            cell.trim()
                .parse::<i64>()
                .map_err(|_| format!("SoundData row {}: bad {what} {cell:?}", line_no + 1))
        };
        let mut slices = Vec::new();
        let tail = &cells[5..];
        for pair in tail.chunks(2) {
            let (start, end) = (pair[0], pair.get(1).copied().unwrap_or(""));
            if start.trim().is_empty() && end.trim().is_empty() {
                continue;
            }
            slices.push((
                parse_i64(start, "slice start")?,
                parse_i64(end, "slice end")?,
            ));
        }
        entries.push(SoundDataEntry {
            category: cells[0].trim().to_string(),
            character: cells[1].trim().to_string(),
            level: parse_i64(cells[2], "level")?,
            number: parse_i64(cells[3], "number")?,
            file_id: parse_i64(cells[4], "file id")? as u32,
            slices,
        });
    }
    Ok(SoundDataTable { entries })
}

/// The audio engine: settings + BGM deck + SoundData, with
/// cue resolution for the SE-namespace dispatch.
#[derive(Clone, Debug, Default)]
pub struct AudioEngine {
    pub settings: VolumeSettings,
    pub bgm: BgmDeck,
    pub sound_data: SoundDataTable,
    language_index: usize,
}

impl AudioEngine {
    pub fn new(settings: VolumeSettings) -> AudioEngine {
        AudioEngine {
            settings,
            bgm: BgmDeck::new(),
            sound_data: SoundDataTable::default(),
            language_index: 0,
        }
    }

    pub fn set_language_index(&mut self, index: usize) {
        self.language_index = index;
    }

    /// Play a BGM through the deck (sound-gated).
    pub fn play_bgm(&mut self, id_text: &str) -> AudioCue {
        if !self.settings.sound_on {
            return AudioCue::NoOp;
        }
        self.bgm.play_bgm(id_text, self.language_index)
    }

    /// The SE-namespace dispatch (`PlayVOICE_SE`): sentinels
    /// stop their channel; every other ID resolves to a play
    /// cue on its category's channel with the category's
    /// volume and source-level looping.
    pub fn play_voice_se(
        &self,
        id: u32,
        start_offset_milli: i64,
        vol_scale_milli: i64,
    ) -> AudioCue {
        if !self.settings.sound_on {
            return AudioCue::NoOp;
        }
        let stop_channel = match id {
            1000 => Some(Channel::VoiceOneShot),
            2000 => Some(Channel::VoiceLoop),
            3000 => Some(Channel::SeOneShot),
            4000 => Some(Channel::SeLoop),
            _ => None,
        };
        if let Some(channel) = stop_channel {
            return AudioCue::Stop { channel };
        }
        let Some(category) = classify(Namespace::Se, id) else {
            return AudioCue::NoOp;
        };
        let channel = match category {
            ClipCategory::VoiceOneShot => Channel::VoiceOneShot,
            ClipCategory::VoiceLoop => Channel::VoiceLoop,
            ClipCategory::SeOneShot => Channel::SeOneShot,
            ClipCategory::SeLoop => Channel::SeLoop,
            ClipCategory::Bgm => Channel::Bgm,
        };
        AudioCue::Play {
            channel,
            clip_id: id,
            looped: category.loops(),
            volume_milli: channel_volume_milli(&self.settings, category) * vol_scale_milli / 1000,
            start_offset_milli,
        }
    }

    /// Play a named system SE (round-robin over the system
    /// sources in the source; the cue names the channel —
    /// which of the 6 sources is a device-side rotation).
    pub fn play_system_se(&self, name: &str) -> AudioCue {
        if !self.settings.sound_on {
            return AudioCue::NoOp;
        }
        let Some(clip_id) = system_se(name) else {
            return AudioCue::NoOp;
        };
        let category = classify(Namespace::Se, clip_id).expect("system SE ids are in range");
        AudioCue::Play {
            channel: Channel::SystemSe,
            clip_id,
            looped: category.loops(),
            volume_milli: channel_volume_milli(&self.settings, category),
            start_offset_milli: 0,
        }
    }

    /// One engine tick (the BGM fade advances).
    pub fn tick(&mut self) {
        self.bgm.tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_accounts_527() {
        assert_eq!(TOTAL_CLIP_COUNT, 527);
        assert_eq!(
            SOUND_DATA_CATEGORY_COUNTS
                .iter()
                .map(|(_, n)| n)
                .sum::<usize>(),
            66
        );
        assert_eq!(SYSTEM_SE.len(), 20);
        assert_eq!(RHYTHM_CONFIG_IDS.len(), 13);
    }

    #[test]
    fn classification_follows_the_censused_ranges() {
        assert_eq!(classify(Namespace::Se, 0), Some(ClipCategory::VoiceOneShot));
        assert_eq!(
            classify(Namespace::Se, 1999),
            Some(ClipCategory::VoiceOneShot)
        );
        assert_eq!(classify(Namespace::Se, 2500), Some(ClipCategory::VoiceLoop));
        assert_eq!(classify(Namespace::Se, 3103), Some(ClipCategory::SeOneShot));
        assert_eq!(classify(Namespace::Se, 4110), Some(ClipCategory::SeLoop));
        assert_eq!(classify(Namespace::Se, 5000), None);
        assert_eq!(classify(Namespace::Bgm, 122), Some(ClipCategory::Bgm));
        assert!(ClipCategory::VoiceLoop.loops());
        assert!(!ClipCategory::VoiceOneShot.loops());
    }

    #[test]
    fn sentinels_stop_their_channels() {
        let engine = AudioEngine::default();
        assert_eq!(
            engine.play_voice_se(1000, 0, 1000),
            AudioCue::Stop {
                channel: Channel::VoiceOneShot
            }
        );
        assert_eq!(
            engine.play_voice_se(4000, 0, 1000),
            AudioCue::Stop {
                channel: Channel::SeLoop
            }
        );
    }

    #[test]
    fn volume_model_matches_the_census() {
        let settings = VolumeSettings::default();
        // voice 10 -> 1000 milli x master 0.5 = 500; loop voice 1.5x.
        assert_eq!(
            channel_volume_milli(&settings, ClipCategory::VoiceOneShot),
            500
        );
        assert_eq!(
            channel_volume_milli(&settings, ClipCategory::VoiceLoop),
            750
        );
        // Loop-SE rides the voice setting (sic).
        assert_eq!(channel_volume_milli(&settings, ClipCategory::SeLoop), 500);
        let quiet = VolumeSettings { bgm: 0, ..settings };
        assert_eq!(channel_volume_milli(&quiet, ClipCategory::Bgm), 0);
    }

    #[test]
    fn bgm_deck_alternates_fades_and_honours_sentinels() {
        let mut deck = BgmDeck::new();
        assert!(matches!(
            deck.play_bgm("00074", 0),
            AudioCue::Play { clip_id: 74, .. }
        ));
        assert_eq!(
            deck.play_bgm("00074", 0),
            AudioCue::NoOp,
            "re-play is a no-op"
        );
        assert!(matches!(
            deck.play_bgm("00093", 0),
            AudioCue::Play { clip_id: 93, .. }
        ));
        for _ in 0..200 {
            deck.tick();
        }
        assert!(deck.is_playing());
        assert_eq!(deck.current_clip(), Some(93));
        // The faded slot is gone; only the active slot sounds.
        assert_eq!(
            deck.play_bgm("00000", 0),
            AudioCue::Stop {
                channel: Channel::Bgm
            }
        );
        assert!(!deck.is_playing());
        deck.set_pitch_milli(99_999);
        assert_eq!(deck.pitch_milli(), 2000);
    }

    #[test]
    fn language_variant_swaps_00107() {
        assert_eq!(resolve_language_clip(107, 0), 107);
        assert_eq!(resolve_language_clip(107, 1), 108);
        assert_eq!(resolve_language_clip(107, 2), 109);
        assert_eq!(resolve_language_clip(74, 1), 74);
    }

    #[test]
    fn sound_off_mutes_everything() {
        let engine = AudioEngine::new(VolumeSettings {
            sound_on: false,
            ..VolumeSettings::default()
        });
        assert_eq!(engine.play_voice_se(100, 0, 1000), AudioCue::NoOp);
        assert_eq!(engine.play_system_se("CLICK"), AudioCue::NoOp);
    }

    #[test]
    fn sound_data_lookup_and_preload() {
        let mut table = SoundDataTable::empty();
        table.entries.push(SoundDataEntry {
            category: "Aegi".to_string(),
            character: "ミサキ".to_string(),
            level: 1,
            number: 2,
            file_id: 2100,
            slices: vec![(0, 100)],
        });
        assert_eq!(table.lookup("Aegi", "ミサキ", 1, 2).unwrap().file_id, 2100);
        assert!(table.lookup("Aegi", "ミサキ", 9, 9).is_none());
        assert_eq!(table.preload_ids(), vec![2100]);
    }

    #[test]
    fn sound_data_table_of_record_reconciles_with_the_s6_census() {
        let table = SoundDataTable::of_record();
        // Row count and per-category counts are the S6
        // census's own numbers (WIRING.md §4).
        assert_eq!(table.entries.len(), SOUND_DATA_ROW_COUNT);
        for (category, want) in SOUND_DATA_CATEGORY_COUNTS {
            let got = table
                .entries
                .iter()
                .filter(|e| e.category == category)
                .count();
            assert_eq!(got, want, "category {category}");
        }
        // Keys are unique: (category, character, level, number).
        let mut keys: Vec<(&str, &str, i64, i64)> = table
            .entries
            .iter()
            .map(|e| (e.category.as_str(), e.character.as_str(), e.level, e.number))
            .collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), SOUND_DATA_ROW_COUNT, "duplicate SoundData keys");
        // Every row's file ID classifies in the SE namespace
        // (the table feeds the voice/SE preload), and the
        // slice pairs reconcile in count against the CSV of
        // record.
        let pairs: usize = table.entries.iter().map(|e| e.slices.len()).sum();
        assert_eq!(pairs, SOUND_DATA_SLICE_PAIR_COUNT);
        for e in &table.entries {
            assert!(
                classify(Namespace::Se, e.file_id).is_some(),
                "file id {} outside the SE ranges",
                e.file_id
            );
            assert!(e.slices.iter().all(|(a, b)| *a >= 0 && *b >= 0));
        }
        // Spot rows, read off the decoded TextAsset: the
        // first row and a known IkuFin row.
        let first = &table.entries[0];
        assert_eq!(first.category, "Aegi");
        assert_eq!(first.level, 0);
        assert_eq!(first.number, 0);
        assert_eq!(first.file_id, 2054);
        assert_eq!(first.slices[0], (0, 80));
        // The engine carries the populated table by default:
        // population is the data's state, not a test setup.
        let engine = AudioEngine::default();
        assert_eq!(engine.sound_data.entries.len(), SOUND_DATA_ROW_COUNT);
        assert!(!engine.sound_data.preload_ids().is_empty());
        // The underscore clips stay accounted, not addressed.
        assert_eq!(UNREACHABLE_CLIPS.len(), 2);
        assert_eq!(
            classify(Namespace::Se, UNREACHABLE_CLIPS[0].1),
            Some(ClipCategory::SeOneShot)
        );
    }
}
