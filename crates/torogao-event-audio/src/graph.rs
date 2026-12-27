//! The event graph: banks resolved into events, instruments,
//! playlists, mixer strips and subsounds, with a census that
//! reconciles every count the format implies.
//!
//! Resolution chain (all joins by GUID, all references
//! checked): an `EVTB` event names its timeline; instruments
//! whose `INST` chunk names that timeline belong to it; a
//! `WAIB` names one `WAV ` chunk, whose ordinal names one
//! FSB5 subsound; a `MUIB` names a playlist of `WAIB`s with
//! weights. Mixer strips form parent chains to the master
//! strip. Anything that fails to resolve is named in the
//! census, never silently dropped.

use std::collections::BTreeMap;

use crate::bank::BankFile;
use crate::fsb5::Subsound;
use crate::guid::Guid;
use crate::strings::StringsBank;
use crate::{Result, f32_at, u32_at};

/// Which strip bean heads a mixer strip object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripKind {
    /// `IBSB` — an event's input strip.
    Input,
    /// `MBSB` — a master strip (the root `bus:/` is one).
    Master,
    /// `GBSB` — a group bus strip.
    Group,
}

/// One mixer strip.
#[derive(Clone, Debug)]
pub struct Strip {
    /// The strip object's GUID.
    pub guid: Guid,
    /// Which bean heads it.
    pub kind: StripKind,
    /// Parent strip GUID (bean byte 18); `None` at the
    /// master root.
    pub parent: Option<Guid>,
    /// The registered bus path, when the strings bank names
    /// this strip (only the project's buses are registered;
    /// per-event strips are not).
    pub path: Option<String>,
    /// Strip gain in dB (`BUS ` chunk `f32` at byte 14,
    /// 44-byte chunks); `None` for the 68-byte variant whose
    /// fields are not interpreted.
    pub gain_db: Option<f32>,
}

/// A resolved reference to one FSB5 subsound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavRef {
    /// The `WAV ` chunk's GUID.
    pub guid: Guid,
    /// The FSB5 subsound ordinal.
    pub subsound: usize,
    /// The `WAV ` chunk's flags word, verbatim.
    pub flags: u32,
}

/// One playlist entry of a multi instrument.
#[derive(Clone, Debug)]
pub struct PlaylistEntry {
    /// The member `WAIB`'s GUID.
    pub instrument: Guid,
    /// The entry's playlist weight.
    pub weight: f32,
    /// The member's sound; `None` for an empty slot (the
    /// member's WAV GUID is zero — a pick landing here is
    /// silence, as authored).
    pub wav: Option<WavRef>,
}

/// One resolved instrument of an event.
#[derive(Clone, Debug)]
pub enum Instrument {
    /// A single-instrument (`WAIB`) on the event's timeline.
    Single {
        /// The instrument object's GUID.
        guid: Guid,
        /// Its sound; `None` when the WAV GUID is zero.
        wav: Option<WavRef>,
        /// Output strip GUID (`INST` byte 86), when it
        /// resolves to a strip object.
        output_strip: Option<Guid>,
        /// Semitone pitch (`INST` `f32` at byte 16).
        pitch_semitones: f32,
        /// Instrument volume (`INST` `f32` at byte 72).
        volume: f32,
    },
    /// A multi-instrument (`MUIB`) with a weighted playlist.
    Multi {
        /// The instrument object's GUID.
        guid: Guid,
        /// Its playlist, in bank order.
        entries: Vec<PlaylistEntry>,
        /// Output strip GUID (`INST` byte 86), when it
        /// resolves to a strip object.
        output_strip: Option<Guid>,
        /// Semitone pitch (`INST` `f32` at byte 16).
        pitch_semitones: f32,
        /// Instrument volume (`INST` `f32` at byte 72).
        volume: f32,
    },
}

/// One resolved event (or snapshot: snapshots are
/// `EVTB`-headed objects whose path class is `snapshot:`).
#[derive(Clone, Debug)]
pub struct Event {
    /// The event object's GUID.
    pub guid: Guid,
    /// The registered path, when the strings bank names it.
    pub path: Option<String>,
    /// True when the path class is `snapshot:`.
    pub is_snapshot: bool,
    /// Timeline GUID (`EVTB` byte 32).
    pub timeline: Guid,
    /// The event's three strips (`EVTB` bytes 48/64, and
    /// 119 in the 147-byte variant):
    /// input, master, group.
    pub strips: [Guid; 3],
    /// Event volume (`EVTB` `f32` at byte len-8; 1.0 in the
    /// specimen).
    pub volume: f32,
    /// The `f32` at `EVTB` byte len-4 (20.0 in the specimen;
    /// carried, not interpreted).
    pub tail_value: f32,
    /// Resolved instruments, in bank order.
    pub instruments: Vec<Instrument>,
}

/// The census of one bank's graph: every reconciliation
/// the format implies, stated as counts.
#[derive(Clone, Debug, Default)]
pub struct BankCensus {
    /// Objects in the store.
    pub objects: usize,
    /// Bean-tag histogram over all objects.
    pub bean_census: BTreeMap<String, usize>,
    /// Chunk-tag histogram over the model region.
    pub chunk_census: BTreeMap<String, usize>,
    /// GUID-bearing beans that repeated a GUID.
    pub duplicate_guids: usize,
    /// `WAV ` chunks with a non-30-byte payload.
    pub wav_bad_size: usize,
    /// `WAV ` chunks in the bank.
    pub wav_count: usize,
    /// FSB5 subsounds in the bank.
    pub subsound_count: usize,
    /// True when the WAV ordinals are exactly `0..count`
    /// in file order and the counts agree.
    pub wav_ordinals_exact: bool,
    /// Events resolved (snapshots excluded).
    pub events: usize,
    /// Snapshots resolved.
    pub snapshots: usize,
    /// Events carrying at least one instrument.
    pub events_with_instruments: usize,
    /// Single-instrument outcomes across all events.
    pub single_outcomes: usize,
    /// Playlist entries across all multi instruments
    /// placed on event timelines.
    pub playlist_entries: usize,
    /// Playlist entries whose member is an empty slot.
    pub playlist_empty_entries: usize,
    /// `WAIB`s in the bank.
    pub waib_total: usize,
    /// `WAIB`s accounted for exactly once (timeline single
    /// or playlist entry).
    pub waib_accounted: usize,
    /// References that failed to resolve, named.
    pub unresolved_refs: Vec<String>,
    /// Distinct instrument-volume values seen.
    pub inst_volume_values: Vec<f32>,
    /// Distinct non-zero instrument pitch values seen.
    pub inst_pitch_values: Vec<f32>,
    /// Distinct event-volume values seen.
    pub evtb_volume_values: Vec<f32>,
    /// Distinct values of the `PLST` u32-at-0 field (not
    /// the entry count; uninterpreted).
    pub plst_field0_values: Vec<u32>,
}

/// One snapshot's definition: the `SNAB` bean its event
/// references (at `EVTB` byte 16), carrying one gain
/// override per affected bus.
#[derive(Clone, Debug)]
pub struct SnapshotDef {
    /// The `SNAB` object's GUID.
    pub snab: Guid,
    /// (bus strip GUID, gain in dB) per affected bus, in
    /// bank order.
    pub gains: Vec<(Guid, f32)>,
}

/// One bank's resolved graph.
pub struct BankGraph {
    /// Caller-supplied label (the bank file's stem).
    pub label: String,
    /// Events and snapshots, in bank order.
    pub events: Vec<Event>,
    /// This bank's mixer strips by GUID.
    pub strips: BTreeMap<Guid, Strip>,
    /// Snapshot definitions by snapshot event GUID.
    pub snapshot_defs: BTreeMap<Guid, SnapshotDef>,
    /// The bank's FSB5 subsound table.
    pub subsounds: Vec<Subsound>,
    /// The bank's census.
    pub census: BankCensus,
}

/// The whole project's graph: strings directory plus every
/// content bank.
pub struct Graph {
    /// GUID → path, from the strings bank.
    pub paths: BTreeMap<Guid, String>,
    /// Registered parameters (`parameter:` paths).
    pub parameters: Vec<(Guid, String)>,
    /// Every mixer strip in the project, across all banks:
    /// strip parent chains cross bank boundaries (a stage
    /// bank's event strips parent onto the main bank's
    /// registered buses), so chains resolve globally.
    pub strips: BTreeMap<Guid, Strip>,
    /// Per-bank graphs, in caller order.
    pub banks: Vec<BankGraph>,
}

impl Graph {
    /// Build the graph from a decoded strings bank and a
    /// set of (label, bank bytes) content banks.
    pub fn build(strings: &StringsBank, banks: Vec<(String, Vec<u8>)>) -> Result<Graph> {
        let paths: BTreeMap<Guid, String> = strings
            .entries
            .iter()
            .map(|e| (e.guid, e.path.clone()))
            .collect();
        let parameters = strings
            .entries
            .iter()
            .filter(|e| e.path.starts_with("parameter:"))
            .map(|e| (e.guid, e.path.clone()))
            .collect();
        let mut files = Vec::with_capacity(banks.len());
        for (label, bytes) in banks {
            files.push((label, BankFile::parse(bytes)?));
        }
        // Strips are project-global: collect them across
        // all banks before resolving anything.
        let mut global_strips: BTreeMap<Guid, Strip> = BTreeMap::new();
        for (_, file) in &files {
            collect_strips(file, &paths, &mut global_strips);
        }
        let mut out = Vec::with_capacity(files.len());
        for (label, file) in files {
            out.push(build_bank(label, file, &paths, &global_strips)?);
        }
        Ok(Graph {
            paths,
            parameters,
            strips: global_strips,
            banks: out,
        })
    }

    /// The gain overrides of the snapshot at `path`, as
    /// (bus strip GUID, dB) pairs.
    pub fn snapshot_gains(&self, path: &str) -> Option<Vec<(Guid, f32)>> {
        let (_, ev) = self.snapshot_by_path(path)?;
        for bank in &self.banks {
            if let Some(def) = bank.snapshot_defs.get(&ev.guid) {
                return Some(def.gains.clone());
            }
        }
        None
    }

    /// Find an event by exact path across all banks.
    /// Returns (bank index, event).
    pub fn event_by_path(&self, path: &str) -> Option<(usize, &Event)> {
        for (i, bank) in self.banks.iter().enumerate() {
            for ev in &bank.events {
                if ev.path.as_deref() == Some(path) {
                    return Some((i, ev));
                }
            }
        }
        None
    }

    /// Find a snapshot by exact path across all banks.
    /// Returns (bank index, event).
    pub fn snapshot_by_path(&self, path: &str) -> Option<(usize, &Event)> {
        for (i, bank) in self.banks.iter().enumerate() {
            for ev in &bank.events {
                if ev.is_snapshot && ev.path.as_deref() == Some(path) {
                    return Some((i, ev));
                }
            }
        }
        None
    }
}

/// Per-instrument parse, before playlist WAVs are filled.
struct InstParse {
    timeline: Guid,
    output_strip: Option<Guid>,
    pitch: f32,
    volume: f32,
    kind: InstKind,
}

enum InstKind {
    Single(Option<WavRef>),
    /// Playlist as (member GUID, weight) pairs.
    Multi(Vec<(Guid, f32)>),
}

/// Collect one bank file's mixer strips into `out`.
fn collect_strips(
    bank: &BankFile,
    paths: &BTreeMap<Guid, String>,
    out: &mut BTreeMap<Guid, Strip>,
) {
    for obj in &bank.objects {
        let kind = match obj.bean_tag {
            Some(t) if t == *b"IBSB" => StripKind::Input,
            Some(t) if t == *b"MBSB" => StripKind::Master,
            Some(t) if t == *b"GBSB" => StripKind::Group,
            _ => continue,
        };
        let bean = bank.bean(obj);
        let Some(guid) = Guid::from_slice(bean) else {
            continue;
        };
        let parent = bean
            .get(18..34)
            .and_then(Guid::from_slice)
            .filter(|g| !g.is_zero());
        let gain_db = match bank.child(obj, b"BUS ") {
            Some(child) if child.size == 44 => f32_at(bank.payload(child), 14, "bus_gain").ok(),
            _ => None,
        };
        out.insert(
            guid,
            Strip {
                guid,
                kind,
                parent,
                path: paths.get(&guid).cloned(),
                gain_db,
            },
        );
    }
}

fn build_bank(
    label: String,
    bank: BankFile,
    paths: &BTreeMap<Guid, String>,
    global_strips: &BTreeMap<Guid, Strip>,
) -> Result<BankGraph> {
    let fsb5 = crate::fsb5::parse(&bank.bytes()[bank.fsb5_offset..])?;
    let mut census = BankCensus {
        objects: bank.objects.len(),
        bean_census: bank.bean_census.clone(),
        chunk_census: bank.chunk_census.clone(),
        duplicate_guids: bank.duplicate_guids,
        wav_bad_size: bank.wav_bad_size,
        wav_count: bank.wavs.len(),
        subsound_count: fsb5.subsounds.len(),
        ..BankCensus::default()
    };
    census.wav_ordinals_exact = bank.wavs.len() == fsb5.subsounds.len()
        && bank
            .wavs
            .iter()
            .enumerate()
            .all(|(i, w)| usize::from(w.subsound) == i);
    let wav_by_guid: BTreeMap<Guid, WavRef> = bank
        .wavs
        .iter()
        .map(|w| {
            (
                w.guid,
                WavRef {
                    guid: w.guid,
                    subsound: usize::from(w.subsound),
                    flags: w.flags,
                },
            )
        })
        .collect();

    // This bank's own strips (the global set is used for
    // reference resolution; chains may cross banks).
    let mut strips: BTreeMap<Guid, Strip> = BTreeMap::new();
    collect_strips(&bank, paths, &mut strips);

    // Snapshot definitions: SNAB beans carry one
    // 28-byte entry per affected bus starting at byte 24
    // (u32 id, bus GUID, u32 zero, f32 gain dB), after a
    // 24-byte header, before a 9-byte tail.
    let mut snab_defs: BTreeMap<Guid, Vec<(Guid, f32)>> = BTreeMap::new();
    for obj in &bank.objects {
        if obj.bean_tag != Some(*b"SNAB") {
            continue;
        }
        let bean = bank.bean(obj);
        let Some(guid) = Guid::from_slice(bean) else {
            continue;
        };
        if bean.len() < 24 + 28 + 9 || (bean.len() - 33) % 28 != 0 {
            census
                .unresolved_refs
                .push(format!("snab_size:{guid}:{}", bean.len()));
            continue;
        }
        let count = (bean.len() - 33) / 28;
        let mut gains = Vec::with_capacity(count);
        for i in 0..count {
            let at = 24 + i * 28;
            let bus = Guid::from_slice(&bean[at + 4..at + 20]).unwrap_or(Guid::ZERO);
            let gain = f32_at(bean, at + 24, "snab_gain")?;
            gains.push((bus, gain));
        }
        snab_defs.insert(guid, gains);
    }

    // Instruments, first pass: parse INST + WAIB/PLST.
    let mut parsed: BTreeMap<Guid, InstParse> = BTreeMap::new();
    let mut volume_values: Vec<f32> = Vec::new();
    let mut pitch_values: Vec<f32> = Vec::new();
    let mut plst_field0: Vec<u32> = Vec::new();
    for obj in &bank.objects {
        let is_waib = obj.bean_tag == Some(*b"WAIB");
        let is_muib = obj.bean_tag == Some(*b"MUIB");
        if !is_waib && !is_muib {
            continue;
        }
        let bean = bank.bean(obj);
        let Some(guid) = Guid::from_slice(bean) else {
            continue;
        };
        let Some(inst_child) = bank.child(obj, b"INST") else {
            census
                .unresolved_refs
                .push(format!("instrument_without_inst:{guid}"));
            continue;
        };
        let inst = bank.payload(inst_child);
        if inst.len() != 130 {
            census
                .unresolved_refs
                .push(format!("inst_size:{guid}:{}", inst.len()));
            continue;
        }
        let timeline = Guid::from_slice(&inst[0..16]).unwrap_or(Guid::ZERO);
        let pitch = f32_at(inst, 16, "inst_pitch")?;
        let volume = f32_at(inst, 72, "inst_volume")?;
        if !volume_values.contains(&volume) {
            volume_values.push(volume);
        }
        if pitch != 0.0 && !pitch_values.contains(&pitch) {
            pitch_values.push(pitch);
        }
        let output_strip =
            Guid::from_slice(&inst[86..102]).filter(|g| global_strips.contains_key(g));
        let kind = if is_waib {
            let wav_guid = Guid::from_slice(&bean[16..32]).unwrap_or(Guid::ZERO);
            let wav = if wav_guid.is_zero() {
                None
            } else {
                match wav_by_guid.get(&wav_guid) {
                    Some(w) => Some(*w),
                    None => {
                        census
                            .unresolved_refs
                            .push(format!("waib_wav_missing:{guid}:{wav_guid}"));
                        None
                    }
                }
            };
            InstKind::Single(wav)
        } else {
            let mut raw: Vec<(Guid, f32)> = Vec::new();
            match bank.child(obj, b"PLST") {
                Some(plst_child) => {
                    let plst = bank.payload(plst_child);
                    if plst.len() < 12 || (plst.len() - 12) % 20 != 0 {
                        census
                            .unresolved_refs
                            .push(format!("plst_size:{guid}:{}", plst.len()));
                    } else {
                        plst_field0.push(u32_at(plst, 0, "plst_field0")?);
                        for i in 0..(plst.len() - 12) / 20 {
                            let at = 12 + i * 20;
                            let member =
                                Guid::from_slice(&plst[at..at + 16]).unwrap_or(Guid::ZERO);
                            let weight = f32_at(plst, at + 16, "plst_weight")?;
                            raw.push((member, weight));
                        }
                    }
                }
                None => {
                    census
                        .unresolved_refs
                        .push(format!("muib_without_plst:{guid}"));
                }
            }
            InstKind::Multi(raw)
        };
        parsed.insert(
            guid,
            InstParse {
                timeline,
                output_strip,
                pitch,
                volume,
                kind,
            },
        );
    }

    // Second pass: resolve instruments fully (playlist
    // members' WAVs come from the WAIB table).
    let waib_wav: BTreeMap<Guid, Option<WavRef>> = parsed
        .iter()
        .filter_map(|(g, p)| match &p.kind {
            InstKind::Single(w) => Some((*g, *w)),
            InstKind::Multi(_) => None,
        })
        .collect();
    let mut resolved: BTreeMap<Guid, Instrument> = BTreeMap::new();
    for (guid, p) in &parsed {
        let instrument = match &p.kind {
            InstKind::Single(wav) => Instrument::Single {
                guid: *guid,
                wav: *wav,
                output_strip: p.output_strip,
                pitch_semitones: p.pitch,
                volume: p.volume,
            },
            InstKind::Multi(raw) => {
                let entries = raw
                    .iter()
                    .map(|(member, weight)| {
                        let wav = match waib_wav.get(member) {
                            Some(w) => *w,
                            None => {
                                census.unresolved_refs.push(format!(
                                    "plst_member_missing:{guid}:{member}"
                                ));
                                None
                            }
                        };
                        PlaylistEntry {
                            instrument: *member,
                            weight: *weight,
                            wav,
                        }
                    })
                    .collect();
                Instrument::Multi {
                    guid: *guid,
                    entries,
                    output_strip: p.output_strip,
                    pitch_semitones: p.pitch,
                    volume: p.volume,
                }
            }
        };
        resolved.insert(*guid, instrument);
    }

    // Events: EVTB objects; instruments join by timeline.
    let mut by_timeline: BTreeMap<Guid, Vec<Guid>> = BTreeMap::new();
    for (guid, p) in &parsed {
        if !p.timeline.is_zero() {
            by_timeline.entry(p.timeline).or_default().push(*guid);
        }
    }
    let mut accounted: BTreeMap<Guid, usize> = BTreeMap::new();
    let mut evtb_volumes: Vec<f32> = Vec::new();
    let mut snapshot_defs: BTreeMap<Guid, SnapshotDef> = BTreeMap::new();
    let mut events = Vec::new();
    for obj in &bank.objects {
        if obj.bean_tag != Some(*b"EVTB") {
            continue;
        }
        let bean = bank.bean(obj);
        let Some(guid) = Guid::from_slice(bean) else {
            continue;
        };
        // Two bean sizes occur: 129 (base) and 147 (an
        // extended block carrying a group-strip reference
        // at byte 119). Volume and the tail value sit at
        // len-8 and len-4 in both.
        if bean.len() != 129 && bean.len() != 147 {
            census
                .unresolved_refs
                .push(format!("evtb_size:{guid}:{}", bean.len()));
            continue;
        }
        let path = paths.get(&guid).cloned();
        let is_snapshot = path
            .as_deref()
            .map(|p| p.starts_with("snapshot:"))
            .unwrap_or(false);
        let timeline = Guid::from_slice(&bean[32..48]).unwrap_or(Guid::ZERO);
        let group_ref = if bean.len() == 147 {
            Guid::from_slice(&bean[119..135]).unwrap_or(Guid::ZERO)
        } else {
            Guid::ZERO
        };
        let strips_ref = [
            Guid::from_slice(&bean[48..64]).unwrap_or(Guid::ZERO),
            Guid::from_slice(&bean[64..80]).unwrap_or(Guid::ZERO),
            group_ref,
        ];
        let volume = f32_at(bean, bean.len() - 8, "evtb_volume")?;
        let tail_value = f32_at(bean, bean.len() - 4, "evtb_tail")?;
        if !evtb_volumes.contains(&volume) {
            evtb_volumes.push(volume);
        }
        let mut ev_instruments = Vec::new();
        if let Some(members) = by_timeline.get(&timeline) {
            for member_guid in members {
                let instrument = &resolved[member_guid];
                *accounted.entry(*member_guid).or_insert(0) += 1;
                match instrument {
                    Instrument::Single { .. } => census.single_outcomes += 1,
                    Instrument::Multi { entries, .. } => {
                        census.playlist_entries += entries.len();
                        census.playlist_empty_entries +=
                            entries.iter().filter(|e| e.wav.is_none()).count();
                        for e in entries {
                            *accounted.entry(e.instrument).or_insert(0) += 1;
                        }
                    }
                }
                ev_instruments.push(instrument.clone());
            }
        }
        if is_snapshot {
            census.snapshots += 1;
            // A snapshot's EVTB carries its SNAB GUID at
            // byte 16.
            let snab_guid = Guid::from_slice(&bean[16..32]).unwrap_or(Guid::ZERO);
            match snab_defs.get(&snab_guid) {
                Some(gains) => {
                    snapshot_defs.insert(
                        guid,
                        SnapshotDef {
                            snab: snab_guid,
                            gains: gains.clone(),
                        },
                    );
                }
                None => census
                    .unresolved_refs
                    .push(format!("snapshot_without_snab:{guid}:{snab_guid}")),
            }
        } else {
            census.events += 1;
            if !ev_instruments.is_empty() {
                census.events_with_instruments += 1;
            }
        }
        events.push(Event {
            guid,
            path,
            is_snapshot,
            timeline,
            strips: strips_ref,
            volume,
            tail_value,
            instruments: ev_instruments,
        });
    }

    // WAIB accounting: every WAIB exactly once.
    census.waib_total = parsed
        .values()
        .filter(|p| matches!(p.kind, InstKind::Single(_)))
        .count();
    census.waib_accounted = parsed
        .iter()
        .filter(|(_, p)| matches!(p.kind, InstKind::Single(_)))
        .filter(|(g, _)| accounted.get(g).copied().unwrap_or(0) == 1)
        .count();
    census.inst_volume_values = volume_values;
    census.inst_pitch_values = pitch_values;
    census.evtb_volume_values = evtb_volumes;
    plst_field0.sort_unstable();
    plst_field0.dedup();
    census.plst_field0_values = plst_field0;

    Ok(BankGraph {
        label,
        events,
        strips,
        snapshot_defs,
        subsounds: fsb5.subsounds,
        census,
    })
}
