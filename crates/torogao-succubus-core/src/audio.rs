//! Decoded-audio asset layer (residual R3 recovery, 2026-12-21).
//!
//! The title's two FMOD banks (PlayerBaseSound, StageBGM) were
//! carved byte-identical in Leg A and are now DECODED: fathom's
//! native `decode_fsb5` (fathom 0.9.15) reconstructed all 1,168
//! Vorbis subsounds to WAV through the pinned FMOD setup table
//! (161 entries, sha256 32aeaa6b…) — no vgmstream anywhere in
//! the route. The decode of record lives in the decode seat
//! (primo `~/.local/share/pax/delilah-fsb5-decode-20261221/`);
//! its per-bank totals reconcile exactly with the prior lane's
//! independent name/duration census (1,150 subsounds /
//! 4,662.526 s and 18 / 1,435.062 s).
//!
//! This module is the build's asset index over that decode:
//! every subsound's bank, position, stream shape, and the
//! SHA-256 of its decoded WAV/Ogg files, generated mechanically
//! into `audio_data.rs` by the decode seat's `gen_audio.py`.
//! No audio bytes are embedded (reference→freeze law): the
//! front-end loads the WAVs at runtime from `SUCCUBUS_AUDIO_DIR`.
//!
//! Cue resolution here is by the banks' own name geography:
//! area BGM is exact (each of the seven areas has its named
//! track; the Lobby track carries the bank's own misspelling
//! `BMG_Lobby`), weapon/UI/charm cues resolve to exact names or
//! exact subfamilies, and voice cues resolve by speaker family.
//! What remains unrecovered, named: the FMOD event-GUID-exact
//! pick for a dialogue line. The recovered wiring carries each
//! line's sound GUID, but the GUID→event-path table lives in
//! `PlayerBaseSound.strings.bank` in FMOD's radix-compressed
//! path-table form, which no estate tool yet decodes; the
//! per-line pick below is therefore an ESTATE pick inside the
//! speaker's recovered CV family, never the original's GUID
//! pick. The modelled event-id routing (SE/CV id space,
//! snapshots, the exclusive voice channel) is unchanged in
//! `crate::lib`'s audio-routing layer; this module is the
//! name-side resolution that routing was missing.
//!
//! SUPERSEDED in part (2026-12-24, Delilah build-acts Act 1):
//! the paragraph above is the R3 state of record. The FMOD
//! strings-bank decoder has since landed (fathom 0.13.0,
//! `decode_fmod_strings_bank`) and resolved all 436 voiced
//! lines' sound GUIDs to their event paths (436/436, table of
//! record sha256 3eeb661d…). [`voice_cue_exact`] over
//! `LINE_VOICE` (voice_data.rs) is now the dialogue playback
//! route of record; [`voice_cue`] remains as the family-level
//! pick for callers that hold only a speaker (its census/pick
//! contract is unchanged and still tested). Nine resolved
//! events name audio the shipped bank does not carry; they are
//! named in `LINE_VOICE_UNSHIPPED`, never defaulted.

#[path = "audio_data.rs"]
mod audio_data;

#[path = "voice_data.rs"]
mod voice_data;

pub use voice_data::{LINE_VOICE, LINE_VOICE_COUNT, LINE_VOICE_UNSHIPPED};

pub use audio_data::{
    AUDIO_ENTRIES, AUDIO_PLAYER_BASE_COUNT, AUDIO_PLAYER_BASE_SAMPLES, AUDIO_STAGE_BGM_COUNT,
    AUDIO_STAGE_BGM_SAMPLES, AudioEntry,
};

use crate::CHARACTERS;

/// Bank directory/file names by bank ordinal, as laid out in
/// the decode seat (and under `SUCCUBUS_AUDIO_DIR`).
pub const AUDIO_BANK_NAMES: [&str; 2] = ["PlayerBaseSound", "StageBGM"];

impl AudioEntry {
    /// Stream duration in seconds (samples / rate).
    pub fn duration_seconds(&self) -> f64 {
        self.num_samples as f64 / self.sample_rate as f64
    }
    /// Path of this subsound's decoded WAV under the audio
    /// root: `<Bank>/bank00_sub<index>.wav` (the decode's own
    /// file layout).
    pub fn wav_rel_path(&self) -> String {
        format!(
            "{}/bank00_sub{:03}.wav",
            AUDIO_BANK_NAMES[self.bank as usize], self.index
        )
    }
    /// Path of this subsound's reconstructed Ogg under the
    /// audio root (same layout as the WAV).
    pub fn ogg_rel_path(&self) -> String {
        format!(
            "{}/bank00_sub{:03}.ogg",
            AUDIO_BANK_NAMES[self.bank as usize], self.index
        )
    }
}

/// Exact name lookup over the whole index.
pub fn audio_entry(name: &str) -> Option<&'static AudioEntry> {
    AUDIO_ENTRIES.iter().find(|e| e.name == name)
}

/// One bank's entries, in subsound order.
pub fn bank_entries(bank: u8) -> &'static [AudioEntry] {
    match bank {
        0 => &AUDIO_ENTRIES[..AUDIO_PLAYER_BASE_COUNT],
        1 => &AUDIO_ENTRIES[AUDIO_PLAYER_BASE_COUNT..],
        _ => &[],
    }
}

/// All entries whose name starts with `prefix`, in table
/// order. Prefixes are name-family stems (e.g.
/// `SE_MainWeapon_BulletShot_`); the trailing underscore keeps
/// sibling families out.
pub fn family_entries(prefix: &str) -> Vec<&'static AudioEntry> {
    AUDIO_ENTRIES
        .iter()
        .filter(|e| e.name.starts_with(prefix))
        .collect()
}

/// Deterministic pick inside a name family: the family's
/// entries sorted by name, indexed by `pick`. An ESTATE pick —
/// the family's recovered membership is the original's, the
/// rotation inside it is this build's.
pub fn family_pick(prefix: &str, pick: usize) -> Option<&'static AudioEntry> {
    let mut fam = family_entries(prefix);
    fam.sort_by_key(|e| e.name);
    if fam.is_empty() {
        None
    } else {
        Some(fam[pick % fam.len()])
    }
}

/// The seven areas' BGM, by the banks' own name geography.
/// Every area has its named track in StageBGM; `Lobby` maps to
/// `BMG_Lobby` — the bank's own misspelled name-table entry,
/// carried verbatim.
pub fn area_bgm(area: &str) -> Option<&'static AudioEntry> {
    let name = match area {
        "Castle" => "BGM_Castle",
        "Forest" => "BGM_Forest",
        "Canyon" => "BGM_Canyon",
        "Village" => "BGM_Village",
        "Wilderness" => "BGM_Wilderness",
        "Shop" => "BGM_Shop",
        "Lobby" => "BMG_Lobby",
        _ => return None,
    };
    audio_entry(name)
}

/// The CV (character voice) family stem for a roster
/// character, where the bank carries one. Exact-name mapping
/// only: characters with no CV family of their own (Manelle,
/// John, the generic roles) return None — no generic-family
/// substitution is made on their behalf. `Shalumi` maps to
/// `CV_Sharumi`, the bank's own spelling.
pub fn voice_family_for_character(character: &str) -> Option<&'static str> {
    match character {
        "Delilah" | "Delilah_Normal" => Some("CV_Delilah_"),
        "Salome" | "Salome_ProjectorLook" => Some("CV_Salome_"),
        "Eliza" => Some("CV_Eliza_"),
        "Shalumi" => Some("CV_Sharumi_"),
        "Belladonna" => Some("CV_Belladonna_"),
        "OberonVII" => Some("CV_OberonVII_"),
        "Orc" => Some("CV_Orc_"),
        _ => None,
    }
}

/// The sounded voice cue for a dialogue line: the speaker's
/// CV family, picked deterministically by line index (an
/// ESTATE pick inside the recovered family — see the module
/// docs for the unrecovered GUID-exact pick). `speaker` is a
/// CHARACTER_TYPE ordinal into `CHARACTERS`, as the recovered
/// wiring carries it.
pub fn voice_cue(speaker: i32, line_index: usize) -> Option<&'static AudioEntry> {
    if speaker < 0 {
        return None;
    }
    let character = CHARACTERS.get(speaker as usize)?;
    let stem = voice_family_for_character(character)?;
    family_pick(stem, line_index)
}

/// The GUID-exact voice cue for one wired dialogue line
/// (Act 1 re-point, 2026-12-24): the line's recovered sound
/// GUID, resolved through the strings-bank path table
/// (`LINE_VOICE`), to the decoded-bank entry the event's leaf
/// names. `None` when the line carries no voice GUID, when
/// (group, line) is out of range, and for the nine events
/// named in `LINE_VOICE_UNSHIPPED` (resolved event, no shipped
/// audio — modelled-only, exactly as the original's bank
/// leaves them silent). No family fallback: an exact cue or
/// an honest none.
pub fn voice_cue_exact(group_index: usize, line_index: usize) -> Option<&'static AudioEntry> {
    let name = LINE_VOICE.get(group_index)?.get(line_index)?.as_ref()?;
    audio_entry(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_totals_reconcile_with_the_decode() {
        assert_eq!(AUDIO_ENTRIES.len(), 1168);
        assert_eq!(AUDIO_PLAYER_BASE_COUNT, 1150);
        assert_eq!(AUDIO_STAGE_BGM_COUNT, 18);
        let b0 = bank_entries(0);
        let b1 = bank_entries(1);
        assert_eq!(b0.len(), 1150);
        assert_eq!(b1.len(), 18);
        assert_eq!(
            b0.iter().map(|e| e.num_samples).sum::<u64>(),
            AUDIO_PLAYER_BASE_SAMPLES
        );
        assert_eq!(
            b1.iter().map(|e| e.num_samples).sum::<u64>(),
            AUDIO_STAGE_BGM_SAMPLES
        );
        // The decode's per-bank totals of record, in samples
        // at 48 kHz (4,662.526 s and 1,435.062 s).
        assert_eq!(AUDIO_PLAYER_BASE_SAMPLES, 223_800_366);
        assert_eq!(AUDIO_STAGE_BGM_SAMPLES, 68_882_993);
        // Ordered by (bank, index), names non-empty and unique
        // per bank, every stream 48 kHz.
        for (i, e) in AUDIO_ENTRIES.iter().enumerate() {
            assert!(!e.name.is_empty());
            assert_eq!(e.sample_rate, 48_000);
            if i > 0 {
                let p = &AUDIO_ENTRIES[i - 1];
                assert!((p.bank, p.index) < (e.bank, e.index));
                if p.bank == e.bank {
                    assert_ne!(p.name, e.name);
                }
            }
        }
    }

    #[test]
    fn area_bgm_is_exact_for_all_seven_areas() {
        let expect = [
            ("Castle", "BGM_Castle"),
            ("Forest", "BGM_Forest"),
            ("Canyon", "BGM_Canyon"),
            ("Village", "BGM_Village"),
            ("Wilderness", "BGM_Wilderness"),
            ("Shop", "BGM_Shop"),
            ("Lobby", "BMG_Lobby"),
        ];
        for (area, track) in expect {
            let e = area_bgm(area).unwrap_or_else(|| panic!("no BGM for {area}"));
            assert_eq!(e.name, track);
            assert_eq!(e.bank, 1, "BGM lives in StageBGM");
        }
        assert!(area_bgm("Nowhere").is_none());
    }

    #[test]
    fn spot_hashes_pin_the_decode_of_record() {
        // StageBGM subsound 0 (BGM_SalomeArrival) — the proof
        // bank's first decoded WAV, hash from the decode
        // manifest of record.
        let e = audio_entry("BGM_SalomeArrival").unwrap();
        assert_eq!((e.bank, e.index), (1, 0));
        assert_eq!(
            e.wav_sha256,
            "bf699ba27ce35f4b3c070126ac7c9436880af50ed5796d9bfb388175abc60ed4"
        );
        assert_eq!(e.wav_rel_path(), "StageBGM/bank00_sub000.wav");
        // Every entry's rel path follows the decode layout.
        let last = &AUDIO_ENTRIES[AUDIO_ENTRIES.len() - 1];
        assert_eq!((last.bank, last.index), (1, 17));
    }

    #[test]
    fn family_picks_are_deterministic_and_in_family() {
        let first = family_pick("SE_MainWeapon_BulletShot_", 0).unwrap();
        assert_eq!(first.name, "SE_MainWeapon_BulletShot_1");
        assert_eq!(family_pick("SE_MainWeapon_BulletShot_", 0), Some(first));
        let n = family_entries("SE_MainWeapon_BulletShot_").len();
        assert!(n >= 3);
        assert_eq!(family_pick("SE_MainWeapon_BulletShot_", n), Some(first));
        assert_eq!(family_entries("SE_IntoCharm").len(), 1);
        assert!(family_pick("SE_NoSuchFamily_", 0).is_none());
    }

    #[test]
    fn voice_cues_resolve_by_speaker_family_only() {
        // CHARACTERS ordinals: 1 Delilah, 3 Manelle, 6 Shalumi.
        let d = voice_cue(1, 0).unwrap();
        assert!(d.name.starts_with("CV_Delilah_"), "{}", d.name);
        assert_eq!(voice_cue(1, 5), voice_cue(1, 5));
        let s = voice_cue(6, 0).unwrap();
        assert!(s.name.starts_with("CV_Sharumi_"), "{}", s.name);
        // Manelle has no CV family of her own: no cue, and no
        // generic-family substitution.
        assert!(voice_cue(3, 0).is_none());
        assert!(voice_cue(-1, 0).is_none());
        assert!(voice_cue(99, 0).is_none());
    }
}
