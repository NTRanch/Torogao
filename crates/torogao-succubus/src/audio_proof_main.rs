//! succubus-audio-proof: the construction-class playback
//! proof for the R3 audio wiring (2026-12-21).
//!
//! Drives the same scripted playthrough the play gate uses
//! (autoplay, estate fallback texts), collects the sim's cue
//! timeline, and renders the first SUCCUBUS_AUDIO_PROOF_SECONDS
//! (default 24) of sounded audio to a 48 kHz stereo WAV:
//! BGM loops from its cue until the next BGM cue, SE cues are
//! one-shots, and a voice cue truncates the voice sounding
//! before it (the exclusive voice channel). Every cue must
//! resolve in the core audio index, and every distinct source
//! file's SHA-256 must match the index (the decode of record)
//! or the proof fails. The render is a pure function of the
//! timeline and the decoded files: two runs are byte-identical.
//!
//! This is a construction-class proof: it proves the cue path
//! and the sounded mix, in isolation. Device playback is the
//! player's own path (cpal) and is exercised by the play
//! gate; no session of the Owner's is touched either way.
//!
//! Env: SUCCUBUS_AUDIO_DIR (required: the decoded bank set),
//! SUCCUBUS_AUDIO_PROOF_OUT (default succubus-audio-proof.wav),
//! SUCCUBUS_AUDIO_PROOF_SECONDS (default 24).

use std::collections::HashMap;
use std::path::PathBuf;

use sha2::{Digest, Sha256};
use torogao_succubus::autoplay::{Autoplay, Beat};
use torogao_succubus::fallback_texts;
use torogao_succubus::game::{Cue, Game};
use torogao_succubus_core::audio::{self, AudioEntry};

const RATE: u64 = 48_000;
const FPS: u64 = 60;

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Minimal WAV reader for the decode's own files: RIFF PCM,
/// 16-bit, mono or stereo. Returns (channels, rate, samples
/// interleaved as f32 in [-1, 1)).
fn read_wav(path: &std::path::Path) -> Result<(u16, u32, Vec<f32>), String> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(format!("{}: not a RIFF/WAVE file", path.display()));
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut pcm: Option<&[u8]> = None;
    let mut off = 12usize;
    while off + 8 <= data.len() {
        let id = &data[off..off + 4];
        let size = u32::from_le_bytes(data[off + 4..off + 8].try_into().unwrap()) as usize;
        let body = &data[off + 8..(off + 8 + size).min(data.len())];
        match id {
            b"fmt " => {
                let format = u16::from_le_bytes(body[0..2].try_into().unwrap());
                let channels = u16::from_le_bytes(body[2..4].try_into().unwrap());
                let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                let bits = u16::from_le_bytes(body[14..16].try_into().unwrap());
                fmt = Some((format, channels, rate, bits));
            }
            b"data" => pcm = Some(body),
            _ => {}
        }
        off += 8 + size + (size % 2);
    }
    let (format, channels, rate, bits) = fmt.ok_or("no fmt chunk")?;
    if format != 1 || bits != 16 || !(1..=2).contains(&channels) {
        return Err(format!(
            "unsupported WAV shape: format {format}, {bits} bits, {channels} channels"
        ));
    }
    let pcm = pcm.ok_or("no data chunk")?;
    let samples = pcm
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32_768.0)
        .collect();
    Ok((channels, rate, samples))
}

fn write_wav(path: &std::path::Path, frames: &[[f32; 2]]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(44 + frames.len() * 4);
    let data_len = (frames.len() * 4) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&(RATE as u32).to_le_bytes());
    out.extend_from_slice(&(RATE as u32 * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for [l, r] in frames {
        for v in [l, r] {
            let c = v.clamp(-1.0, 1.0);
            out.extend_from_slice(&((c * 32_767.0) as i16).to_le_bytes());
        }
    }
    std::fs::write(path, &out).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(out)
}

struct Seg {
    start: usize,
    entry: &'static AudioEntry,
    end: usize,
    looped: bool,
}

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let root = match std::env::var("SUCCUBUS_AUDIO_DIR") {
        Ok(r) => PathBuf::from(r),
        Err(_) => {
            eprintln!("AUDIO-PROOF FAIL: SUCCUBUS_AUDIO_DIR unset");
            return 2;
        }
    };
    let out_path = std::env::var("SUCCUBUS_AUDIO_PROOF_OUT")
        .unwrap_or_else(|_| "succubus-audio-proof.wav".to_string());
    let seconds: f64 = std::env::var("SUCCUBUS_AUDIO_PROOF_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(24.0);

    // The scripted playthrough, cue timeline collected.
    let mut game = Game::new();
    let mut auto = Autoplay::new();
    let texts = |g: usize| fallback_texts(g);
    let mut timeline: Vec<(u64, Cue)> = Vec::new();
    let mut tick: u64 = 0;
    loop {
        auto.step(&mut game, &texts);
        for cue in game.cues.drain(..) {
            timeline.push((tick, cue));
        }
        tick += 1;
        if auto.beat == Beat::Done || auto.beat == Beat::Failed {
            break;
        }
        if tick > FPS * 60 * 30 {
            eprintln!("AUDIO-PROOF FAIL: playthrough did not finish");
            return 1;
        }
    }
    if auto.beat != Beat::Done {
        eprintln!("AUDIO-PROOF FAIL: playthrough beat {:?}", auto.beat);
        return 1;
    }
    println!(
        "AUDIO-PROOF playthrough beat=Done ticks={tick} cues_total={}",
        timeline.len()
    );

    // Window + segments.
    let win_ticks = (seconds * FPS as f64) as u64;
    let win_frames = (seconds * RATE as f64) as usize;
    let tick_sample = |t: u64| (t * RATE / FPS) as usize;
    let mut bgm_segs: Vec<Seg> = Vec::new();
    let mut voice_segs: Vec<Seg> = Vec::new();
    let mut se_segs: Vec<Seg> = Vec::new();
    let (mut n_bgm, mut n_se, mut n_voice) = (0usize, 0usize, 0usize);
    let mut used: Vec<&'static AudioEntry> = Vec::new();
    for (t, cue) in &timeline {
        if *t >= win_ticks {
            continue;
        }
        let start = tick_sample(*t);
        match cue {
            Cue::Snapshot(name) => {
                // Snapshot cues steer the mixer, not a segment:
                // logged, not rendered (parity cure C6).
                println!("AUDIO-PROOF cue tick={t} kind=snapshot name={name}");
            }
            Cue::Bgm(name) => {
                n_bgm += 1;
                if let Some(prev) = bgm_segs.last_mut() {
                    prev.end = start;
                }
                println!(
                    "AUDIO-PROOF cue tick={t} kind=bgm name={}",
                    name.unwrap_or("<stop>")
                );
                if let Some(name) = name {
                    let entry = match audio::audio_entry(name) {
                        Some(e) => e,
                        None => {
                            eprintln!("AUDIO-PROOF FAIL: unresolved bgm cue {name}");
                            return 1;
                        }
                    };
                    used.push(entry);
                    bgm_segs.push(Seg {
                        start,
                        entry,
                        end: win_frames,
                        looped: true,
                    });
                }
            }
            Cue::Se(name) => {
                n_se += 1;
                println!("AUDIO-PROOF cue tick={t} kind=se name={name}");
                let entry = match audio::audio_entry(name) {
                    Some(e) => e,
                    None => {
                        eprintln!("AUDIO-PROOF FAIL: unresolved se cue {name}");
                        return 1;
                    }
                };
                used.push(entry);
                se_segs.push(Seg {
                    start,
                    entry,
                    end: (start + entry.num_samples as usize).min(win_frames),
                    looped: false,
                });
            }
            Cue::Voice(name) => {
                n_voice += 1;
                println!("AUDIO-PROOF cue tick={t} kind=voice name={name}");
                let entry = match audio::audio_entry(name) {
                    Some(e) => e,
                    None => {
                        eprintln!("AUDIO-PROOF FAIL: unresolved voice cue {name}");
                        return 1;
                    }
                };
                used.push(entry);
                // Exclusivity: the new line cuts the one before.
                if let Some(prev) = voice_segs.last_mut() {
                    prev.end = prev.end.min(start);
                }
                voice_segs.push(Seg {
                    start,
                    entry,
                    end: (start + entry.num_samples as usize).min(win_frames),
                    looped: false,
                });
            }
        }
    }
    println!(
        "AUDIO-PROOF window seconds={seconds} cues={} bgm={n_bgm} se={n_se} voice={n_voice}",
        n_bgm + n_se + n_voice
    );

    // Verify every distinct source file against the index.
    let mut distinct: HashMap<&'static str, &'static AudioEntry> = HashMap::new();
    for e in &used {
        distinct.insert(e.name, e);
    }
    let mut cache: HashMap<&'static str, (u16, Vec<f32>)> = HashMap::new();
    for (name, entry) in &distinct {
        let path = root.join(entry.wav_rel_path());
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("AUDIO-PROOF FAIL: cannot read {} ({e})", path.display());
                return 1;
            }
        };
        let digest = sha256_hex(&bytes);
        if digest != entry.wav_sha256 {
            eprintln!(
                "AUDIO-PROOF FAIL: hash mismatch for {name}: file {digest} != index {}",
                entry.wav_sha256
            );
            return 1;
        }
        match read_wav(&path) {
            Ok((channels, rate, samples)) => {
                if rate != RATE as u32
                    || samples.len() as u64 != entry.num_samples * channels as u64
                {
                    eprintln!(
                        "AUDIO-PROOF FAIL: shape mismatch for {name}: {rate} Hz, {} samples",
                        samples.len()
                    );
                    return 1;
                }
                cache.insert(name, (channels, samples));
            }
            Err(e) => {
                eprintln!("AUDIO-PROOF FAIL: {e}");
                return 1;
            }
        }
    }
    println!(
        "AUDIO-PROOF sources distinct={} hash_verified={}",
        distinct.len(),
        distinct.len()
    );

    // Render.
    let mut buf = vec![[0.0f32; 2]; win_frames];
    let mix = |buf: &mut Vec<[f32; 2]>, seg: &Seg| {
        let (channels, samples) = &cache[seg.entry.name];
        let src_frames = samples.len() / *channels as usize;
        if src_frames == 0 || seg.end <= seg.start {
            return;
        }
        let span = seg.end - seg.start;
        for i in 0..span {
            let sf = if seg.looped { i % src_frames } else { i };
            if sf >= src_frames {
                break;
            }
            let (l, r) = if *channels == 1 {
                let v = samples[sf];
                (v, v)
            } else {
                (samples[sf * 2], samples[sf * 2 + 1])
            };
            buf[seg.start + i][0] += l;
            buf[seg.start + i][1] += r;
        }
    };
    for seg in bgm_segs
        .iter()
        .chain(se_segs.iter())
        .chain(voice_segs.iter())
    {
        mix(&mut buf, seg);
    }
    let mut peak = 0.0f32;
    let mut sumsq = 0.0f64;
    let mut clipped = 0usize;
    for [l, r] in &buf {
        for v in [l, r] {
            if v.abs() > peak {
                peak = v.abs();
            }
            if v.abs() > 1.0 {
                clipped += 1;
            }
            sumsq += (v * v) as f64;
        }
    }
    let rms = (sumsq / (win_frames as f64 * 2.0)).sqrt();
    if peak == 0.0 {
        eprintln!("AUDIO-PROOF FAIL: rendered window is silent");
        return 1;
    }
    match write_wav(&PathBuf::from(&out_path), &buf) {
        Ok(bytes) => {
            println!(
                "AUDIO-PROOF render frames={win_frames} peak={peak:.4} rms={rms:.6} clipped={clipped}"
            );
            println!("AUDIO-PROOF out={out_path} sha256={}", sha256_hex(&bytes));
            0
        }
        Err(e) => {
            eprintln!("AUDIO-PROOF FAIL: {e}");
            1
        }
    }
}
