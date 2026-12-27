//! The playback planner: given an event, a parameter set
//! and a seed, emit the exact play commands the graph
//! implies.
//!
//! Semantics, as the specimen's data supports them:
//!
//! - A single instrument plays its sound. A multi
//!   instrument makes one weighted pick from its playlist
//!   (weights from the bank; the draw is a splitmix64
//!   stream seeded from the caller's seed, the event GUID
//!   and the instrument's position, so plans are
//!   reproducible byte-for-byte). A pick landing on an
//!   empty playlist slot is silence, as authored, and is
//!   counted in the outcome.
//! - Gain staging is linear: event volume × instrument
//!   volume × the product of strip gains along the
//!   instrument's full output chain — its `INST` output
//!   strip up to the event's master-track strip, then the
//!   event's input strip up through the registered buses
//!   to the master bus — each strip contributing its
//!   `BUS ` dB gain. Strips whose gain field is not
//!   interpreted (the 68-byte variant) contribute unity
//!   and are counted.
//! - A parameter set to a positive value engages the
//!   snapshot of the same leaf name (`parameter:/Sex
//!   scene` → `snapshot:/Sex scene`) when the project
//!   carries one. While engaged, the snapshot's `SNAB`
//!   gain overrides replace the base gains of the buses
//!   they name, in every chain that passes through them
//!   (in the specimen: engaging Sex scene ducks `bus:/BGM`
//!   by 14.5 dB; the UI scene snapshot drives
//!   `bus:/Effect/Other/Game` to −78 dB). Engaged
//!   snapshots are named in the outcome.
//! - Looping is per sound: the `WAV ` flags word's
//!   `0x20000` bit, or FSB5 loop points in the subsound
//!   header.
//! - No instrument in the specimen carries a varying
//!   timeline position, so commands carry no delay: an
//!   event's instruments start together.

use std::collections::BTreeMap;

use crate::graph::{Event, Graph, Instrument};
use crate::guid::Guid;
use crate::{Result, malformed};

/// splitmix64: a small deterministic PRNG stream. The
/// planner's only randomness source; identical seeds give
/// identical plans on every platform.
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Start a stream from a seed.
    pub fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }

    /// The next 64-bit draw.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// One planned sound: everything a player needs to voice
/// one subsound of one event.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayCmd {
    /// The event's registered path.
    pub event_path: String,
    /// Bank index within the graph.
    pub bank: usize,
    /// FSB5 subsound ordinal within the bank.
    pub subsound: usize,
    /// The subsound's name.
    pub name: String,
    /// Total linear gain (event × instrument × strips).
    pub gain_linear: f32,
    /// The strip chain's total gain in dB.
    pub strip_gain_db: f32,
    /// Strips in the chain whose gain field is not
    /// interpreted (unity applied).
    pub unmodelled_strips: usize,
    /// Instrument pitch in semitones.
    pub pitch_semitones: f32,
    /// Whether the sound loops.
    pub looped: bool,
    /// The output chain's bus labels, root first (registered
    /// path where the strings bank names the strip, else
    /// the strip kind).
    pub bus_path: Vec<String>,
    /// `"single"` or `"multi"` — how the graph produced
    /// this command.
    pub via: &'static str,
}

/// The result of planning one event.
#[derive(Clone, Debug, Default)]
pub struct PlayOutcome {
    /// The planned sounds, in instrument order.
    pub cmds: Vec<PlayCmd>,
    /// Snapshots engaged by the parameter set, by path.
    pub active_snapshots: Vec<String>,
    /// Playlist picks that landed on empty slots.
    pub silent_picks: usize,
    /// Named conditions the planner met (unmatched
    /// snapshots, missing strips), verbatim.
    pub notes: Vec<String>,
}

/// The planner over one built graph.
pub struct Engine<'g> {
    graph: &'g Graph,
}

impl<'g> Engine<'g> {
    /// Bind the planner to a graph.
    pub fn new(graph: &'g Graph) -> Self {
        Engine { graph }
    }

    /// Plan one event by registered path.
    ///
    /// `params` are (leaf name, value) pairs; every name
    /// must be a registered parameter's leaf, or the call
    /// refuses by name. `seed` drives playlist picks.
    pub fn play(
        &self,
        event_path: &str,
        params: &[(&str, f32)],
        seed: u64,
    ) -> Result<PlayOutcome> {
        let (bank_idx, event) = self
            .graph
            .event_by_path(event_path)
            .ok_or_else(|| malformed(format!("event_not_found:{event_path}")))?;
        if event.is_snapshot {
            return Err(malformed(format!(
                "event_is_snapshot:{event_path} (snapshots engage via parameters)"
            )));
        }
        // Parameters: validate, then engage snapshots.
        let mut outcome = PlayOutcome::default();
        let mut gain_override: BTreeMap<Guid, f32> = BTreeMap::new();
        for (name, value) in params {
            let known = self
                .graph
                .parameters
                .iter()
                .any(|(_, p)| p.rsplit('/').next() == Some(name));
            if !known {
                return Err(malformed(format!("unknown_parameter:{name}")));
            }
            if *value > 0.0 {
                let snap_path = format!("snapshot:/{name}");
                match self.graph.snapshot_gains(&snap_path) {
                    Some(gains) => {
                        outcome.active_snapshots.push(snap_path);
                        for (bus, db) in gains {
                            gain_override.insert(bus, db);
                        }
                    }
                    None => {
                        outcome
                            .notes
                            .push(format!("parameter_without_snapshot:{name}"));
                    }
                }
            }
        }

        let event_seed = seed ^ guid_word(&event.guid);
        for (index, instrument) in event.instruments.iter().enumerate() {
            match instrument {
                Instrument::Single {
                    wav,
                    output_strip,
                    pitch_semitones,
                    volume,
                    ..
                } => match wav {
                    Some(w) => outcome.cmds.push(self.cmd(
                        bank_idx,
                        event,
                        w,
                        *output_strip,
                        *pitch_semitones,
                        *volume,
                        &gain_override,
                        "single",
                    )),
                    None => outcome.silent_picks += 1,
                },
                Instrument::Multi {
                    entries,
                    output_strip,
                    pitch_semitones,
                    volume,
                    ..
                } => {
                    let total: f32 = entries.iter().map(|e| e.weight).sum();
                    if total <= 0.0 || entries.is_empty() {
                        outcome.silent_picks += 1;
                        continue;
                    }
                    let mut rng = SplitMix64::new(
                        event_seed ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15),
                    );
                    let draw = (rng.next_u64() % 1_000_000) as f32 / 1_000_000.0;
                    let mut acc = 0.0f32;
                    let mut picked = &entries[entries.len() - 1];
                    for e in entries {
                        acc += e.weight / total;
                        if draw <= acc {
                            picked = e;
                            break;
                        }
                    }
                    match picked.wav {
                        Some(w) => outcome.cmds.push(self.cmd(
                            bank_idx,
                            event,
                            &w,
                            *output_strip,
                            *pitch_semitones,
                            *volume,
                            &gain_override,
                            "multi",
                        )),
                        None => outcome.silent_picks += 1,
                    }
                }
            }
        }
        Ok(outcome)
    }

    #[allow(clippy::too_many_arguments)]
    fn cmd(
        &self,
        bank_idx: usize,
        event: &Event,
        wav: &crate::graph::WavRef,
        output_strip: Option<Guid>,
        pitch: f32,
        inst_volume: f32,
        gain_override: &BTreeMap<Guid, f32>,
        via: &'static str,
    ) -> PlayCmd {
        let bank = &self.graph.banks[bank_idx];
        let sub = &bank.subsounds[wav.subsound];
        // The full output chain has two legs, both proven
        // against the specimen: the instrument's own leg
        // (its `INST` output strip, walking parents to the
        // event's master-track strip), then the event's
        // mixer leg (its input strip, walking parents
        // through the registered buses to the master bus).
        let mut chain: Vec<&crate::graph::Strip> = Vec::new();
        for start in [output_strip.or(Some(event.strips[1])), Some(event.strips[0])] {
            let mut cursor = start;
            let mut guard = 0usize;
            while let Some(guid) = cursor {
                guard += 1;
                if guard > 32 {
                    break;
                }
                match self.graph.strips.get(&guid) {
                    Some(strip) => {
                        chain.push(strip);
                        cursor = strip.parent;
                    }
                    None => break,
                }
            }
        }
        let mut strip_db = 0.0f32;
        let mut unmodelled = 0usize;
        for strip in &chain {
            let gain = gain_override.get(&strip.guid).copied().or(strip.gain_db);
            match gain {
                Some(db) => strip_db += db,
                None => unmodelled += 1,
            }
        }
        let bus_path = chain
            .iter()
            .rev()
            .map(|s| {
                s.path.clone().unwrap_or_else(|| match s.kind {
                    crate::graph::StripKind::Input => "<input>".to_string(),
                    crate::graph::StripKind::Master => "<master>".to_string(),
                    crate::graph::StripKind::Group => "<group>".to_string(),
                })
            })
            .collect();
        PlayCmd {
            event_path: event.path.clone().unwrap_or_default(),
            bank: bank_idx,
            subsound: wav.subsound,
            name: sub.name.clone(),
            gain_linear: event.volume * inst_volume * db_to_linear(strip_db),
            strip_gain_db: strip_db,
            unmodelled_strips: unmodelled,
            pitch_semitones: pitch,
            looped: (wav.flags & 0x20000) != 0 || sub.loop_start.is_some(),
            bus_path,
            via,
        }
    }
}

fn guid_word(guid: &Guid) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&guid.0[..8]);
    u64::from_le_bytes(bytes)
}

/// Convert a dB gain to a linear multiplier.
pub fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix_is_deterministic() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        for _ in 0..8 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut c = SplitMix64::new(43);
        assert_ne!(SplitMix64::new(42).next_u64(), c.next_u64());
    }

    #[test]
    fn db_conversion() {
        assert!((db_to_linear(0.0) - 1.0).abs() < 1e-6);
        assert!((db_to_linear(-6.0206) - 0.5).abs() < 1e-3);
        assert!((db_to_linear(20.0) - 10.0).abs() < 1e-4);
    }
}
