//! Offline proof driver for `torogao-event-audio`.
//!
//! Modes:
//!
//! - `census <strings.bank> <bank.bank>...` — print the
//!   strings classification and each bank's graph census.
//! - `resolve <strings.bank> <bank.bank>... -- <event:/...>`
//!   — print one event's resolution: instruments, sounds,
//!   bus chain, gains.
//! - `render <strings.bank> <bank.bank>... -- <decoded-root>
//!   <event:/...> <seed> <param 0|1> <out.wav>` — plan the
//!   event through the runtime and mix the decoded WAV set
//!   into one WAV. Deterministic: twin runs are
//!   byte-identical.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_event_audio::graph::Graph;
use torogao_event_audio::runtime::Engine;
use torogao_event_audio::strings;
use torogao_event_audio::wav::{read_wav, write_wav};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("event-audio-proof: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let mode = args.first().map(|s| s.as_str()).unwrap_or("");
    let rest = &args[1.min(args.len())..];
    let sep = rest.iter().position(|a| a == "--");
    let (bank_args, tail): (&[String], &[String]) = match sep {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, &[]),
    };
    if bank_args.len() < 2 {
        return Err("usage: <mode> <strings.bank> <bank.bank>... [-- ...]".to_string());
    }
    let strings_bytes = std::fs::read(&bank_args[0]).map_err(|e| e.to_string())?;
    let strings_bank = strings::parse_bank(&strings_bytes).map_err(|e| e.to_string())?;
    let mut banks = Vec::new();
    for path in &bank_args[1..] {
        let label = Path::new(path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "bank".to_string());
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        banks.push((label, bytes));
    }
    let graph = Graph::build(&strings_bank, banks).map_err(|e| e.to_string())?;

    match mode {
        "census" => {
            let counts = strings_bank.class_counts();
            let total: usize = counts.values().sum();
            let mut line = format!("strings entries={total}");
            for (class, n) in &counts {
                line.push_str(&format!(" {class}={n}"));
            }
            println!("{line}");
            println!(
                "strings nodes={} fragments={} header_field={} trailing_word={:#x}",
                strings_bank.node_count,
                strings_bank.fragment_count,
                strings_bank.header_field,
                strings_bank.tree_trailing_word
            );
            for bank in &graph.banks {
                let c = &bank.census;
                let beans: Vec<String> = c
                    .bean_census
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                println!("bank {} objects={} beans {}", bank.label, c.objects, beans.join(" "));
                println!(
                    "bank {} wav={} subsounds={} ordinals_exact={} wav_bad_size={} duplicate_guids={}",
                    bank.label, c.wav_count, c.subsound_count, c.wav_ordinals_exact,
                    c.wav_bad_size, c.duplicate_guids
                );
                println!(
                    "bank {} events={} snapshots={} with_instruments={} singles={} playlist_entries={} playlist_empty={} waib={} waib_accounted={}",
                    bank.label, c.events, c.snapshots, c.events_with_instruments,
                    c.single_outcomes, c.playlist_entries, c.playlist_empty_entries,
                    c.waib_total, c.waib_accounted
                );
                println!(
                    "bank {} inst_volumes={:?} inst_pitches={:?} evtb_volumes={:?} plst_field0={:?}",
                    bank.label, c.inst_volume_values, c.inst_pitch_values,
                    c.evtb_volume_values, c.plst_field0_values
                );
                println!(
                    "bank {} unresolved={} {:?}",
                    bank.label,
                    c.unresolved_refs.len(),
                    c.unresolved_refs
                );
                // Snapshot definitions: the SNAB gain
                // table per snapshot.
                for ev in &bank.events {
                    if ev.is_snapshot {
                        match bank.snapshot_defs.get(&ev.guid) {
                            Some(def) => {
                                let gains: Vec<String> = def
                                    .gains
                                    .iter()
                                    .map(|(bus, db)| {
                                        let name = graph
                                            .paths
                                            .get(bus)
                                            .cloned()
                                            .unwrap_or_else(|| bus.hex());
                                        format!("{name}={db}")
                                    })
                                    .collect();
                                println!(
                                    "snapshot {} snab={} gains {}",
                                    ev.path.as_deref().unwrap_or("?"),
                                    def.snab,
                                    gains.join(" ")
                                );
                            }
                            None => println!(
                                "snapshot {} NO SNAB DEF",
                                ev.path.as_deref().unwrap_or("?")
                            ),
                        }
                    }
                }
            }
            Ok(())
        }
        "resolve" => {
            let path = tail.first().ok_or("resolve needs an event path")?;
            let engine = Engine::new(&graph);
            let outcome = engine.play(path, &[], 0).map_err(|e| e.to_string())?;
            print_outcome(&outcome);
            Ok(())
        }
        "render" => {
            // tail: decoded-root, event, seed, param, out
            if tail.len() != 5 {
                return Err(
                    "render needs: <decoded-root> <event> <seed> <param 0|1> <out.wav>"
                        .to_string(),
                );
            }
            let decoded_root = PathBuf::from(&tail[0]);
            let event_path = &tail[1];
            let seed: u64 = tail[2].parse().map_err(|_| "seed not a u64".to_string())?;
            let params: Vec<(&str, f32)> = match tail[3].as_str() {
                "1" => vec![("Sex scene", 1.0)],
                "0" => vec![],
                other => return Err(format!("param flag must be 0 or 1, got {other}")),
            };
            let engine = Engine::new(&graph);
            let outcome = engine
                .play(event_path, &params, seed)
                .map_err(|e| e.to_string())?;
            print_outcome(&outcome);
            // Mix.
            let mut mix: Vec<f32> = Vec::new();
            let mut mix_channels = 1u16;
            let mut mix_rate = 48_000u32;
            for cmd in &outcome.cmds {
                let bank_label = &graph.banks[cmd.bank].label;
                let file = decoded_root
                    .join(bank_label)
                    .join(format!("bank00_sub{:03}.wav", cmd.subsound));
                let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                let wav = read_wav(&bytes).map_err(|e| e.to_string())?;
                if wav.channels > mix_channels {
                    mix_channels = wav.channels;
                }
                mix_rate = wav.sample_rate;
                let frames = wav.samples.len() / usize::from(wav.channels);
                let need = frames * usize::from(mix_channels);
                if mix.len() < need {
                    mix.resize(need, 0.0);
                }
                for f in 0..frames {
                    for ch in 0..usize::from(mix_channels) {
                        let src_ch = ch.min(usize::from(wav.channels) - 1);
                        let s = wav.samples[f * usize::from(wav.channels) + src_ch];
                        mix[f * usize::from(mix_channels) + ch] +=
                            f32::from(s) / 32768.0 * cmd.gain_linear;
                    }
                }
            }
            let pcm: Vec<i16> = mix
                .iter()
                .map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16)
                .collect();
            let out = write_wav(mix_channels, mix_rate, &pcm);
            std::fs::write(&tail[4], out).map_err(|e| e.to_string())?;
            println!("render wrote {} cmds={}", tail[4], outcome.cmds.len());
            Ok(())
        }
        other => Err(format!("unknown mode: {other}")),
    }
}

fn print_outcome(outcome: &torogao_event_audio::runtime::PlayOutcome) {
    for cmd in &outcome.cmds {
        println!(
            "cmd bank={} sub={} name={} gain_linear={:.6} strip_db={:.3} unmodelled={} pitch={} looped={} via={} bus={}",
            cmd.bank,
            cmd.subsound,
            cmd.name,
            cmd.gain_linear,
            cmd.strip_gain_db,
            cmd.unmodelled_strips,
            cmd.pitch_semitones,
            cmd.looped,
            cmd.via,
            cmd.bus_path.join(" > ")
        );
    }
    println!(
        "outcome cmds={} silent_picks={} snapshots={:?} notes={:?}",
        outcome.cmds.len(),
        outcome.silent_picks,
        outcome.active_snapshots,
        outcome.notes
    );
}
