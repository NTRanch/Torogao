//! succubus-play: the windowed player for the Succubus
//! Successor clean-room build.
//!
//! Renderer route (the estate's proven 2D route, per the
//! Maji_Iki player): winit 0.30 + softbuffer CPU framebuffer +
//! ab_glyph text. No GPU: identical behaviour on a desktop and
//! under the isolated Xvfb display the play gate captures.
//! Characters are the recovered Spine skeletons, presented
//! through the landed compositor (parity cure C7): the
//! player (Delilah_Main), dialogue standing characters with
//! their recovered expression poses, CG scenes, and the
//! extract scene; enemy-class figures remain estate drawings
//! (their recovered form is AnimationClip/Sprite census data,
//! frames not copied into the build — the reference→freeze
//! law of record). Audio is sounded (residual R3, recovered
//! 2026-12-21): the sim emits named cues and the engine below
//! plays the decoded FMOD banks' WAVs from
//! SUCCUBUS_AUDIO_DIR; without that env the cues are logged,
//! not sounded (named on the title screen).
//!
//! Input: ←/→ or A/D move · ↑/W/Space jump (S/↓ crouch,
//! drop-through with jump) · Shift dash · J attack · K cycle
//! weapon family · H pod heal · L OverSkill · E extract /
//! interact / rest / shop · Enter start / advance dialogue /
//! buy in shop · F cycle unlocked skin · R toggle the R18
//! filter · T cycle locale · O settings · F5 save · F9 load ·
//! Esc close overlay / quit.
//!
//! Env: SUCCUBUS_AUTOPLAY=1 (scripted playthrough driver),
//! SUCCUBUS_BEAT_FILE (current beat written here on change),
//! SUCCUBUS_SETTINGS_JSON (the seat's recovered
//! setting-values.json; when set, dialogue shows the recovered
//! text from the seat at runtime — no verbatim text is carried
//! in the build), SUCCUBUS_TEXT_DIR (the seat's text dir; its
//! r5/keyed-tables.json carries every dialogue line and UI
//! string in all 13 recovered locales for in-game switching),
//! SUCCUBUS_SAVE_DIR (also holds the settings file),
//! SUCCUBUS_AUDIO_DIR
//! (root of the decoded bank set: <root>/PlayerBaseSound and
//! <root>/StageBGM holding the decoded WAVs),
//! SUCCUBUS_LOCALE,
//! SUCCUBUS_R18=1, SUCCUBUS_DLC_KEY (verified against the DLC
//! registry; unlocks the Deluxe pack skins).

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ab_glyph::{Font, FontRef, Glyph, PxScale, point};
use torogao_succubus::autoplay::{Autoplay, Beat};
use torogao_succubus::fallback_texts;
use torogao_succubus::game::{Cue, Game, Input, Screen};
use torogao_succubus::spine_render::{DrawCall, SpineCache};
use torogao_succubus::world_data;
use torogao_succubus_core::Settings;
use torogao_succubus_core::audio as core_audio;
use torogao_succubus_core::values::{recovered_r18_filter, skin_conditions_met};
use torogao_succubus_core::{DlcRegistry, WEAPON_SKINS};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowAttributes, WindowId};

const W: u32 = 1280;
const H: u32 = 720;
const TICK: Duration = Duration::from_micros(16_666); // 60 Hz, the measured FPS target

// ---------------------------------------------------------------------------
// Seat dialogue text (runtime-loaded; never embedded)
// ---------------------------------------------------------------------------

struct SeatTexts {
    groups: Vec<Vec<String>>,
    names: std::collections::HashMap<i32, String>,
}

fn load_seat_texts(path: &str) -> Option<SeatTexts> {
    let raw = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let dd = v.get("DialogDataSetting")?.as_object()?.values().next()?;
    let mut names = std::collections::HashMap::new();
    if let Some(nd) = dd.get("nameDatas").and_then(|x| x.as_array()) {
        for row in nd {
            if let (Some(t), Some(n)) = (
                row.get("characterType").and_then(|x| x.as_i64()),
                row.get("name").and_then(|x| x.as_str()),
            ) {
                names.entry(t as i32).or_insert_with(|| n.to_string());
            }
        }
    }
    let mut groups = Vec::new();
    for g in dd.get("dialogDatas")?.as_array()? {
        let mut lines = Vec::new();
        if let Some(ls) = g.get("dialogDatas").and_then(|x| x.as_array()) {
            for l in ls {
                lines.push(
                    l.get("originalString")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                );
            }
        }
        groups.push(lines);
    }
    Some(SeatTexts { groups, names })
}

// ---------------------------------------------------------------------------
// Keyed locale texts (C10): the seat's r5 keyed tables carry
// every dialogue line, name and UI string in all 13 recovered
// locales. Loaded at runtime from SUCCUBUS_TEXT_DIR (never
// embedded — the same fence as the seat texts). Dialogue
// lines join to keys by their recovered zh-TW text; a line
// with no key falls back to the seat text.
// ---------------------------------------------------------------------------

struct KeyedTexts {
    /// All locale ids the tables carry, sorted.
    locales: Vec<String>,
    /// zh-TW line text -> (locale -> text).
    lines: std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    /// zh-TW character name -> (locale -> text).
    names: std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    /// zh-TW character name -> its keyed-table key prefix
    /// (the "Delilah" of "Delilah_Name"), for the standing
    /// presentation's skeleton pick.
    name_prefix: std::collections::HashMap<String, String>,
}

fn load_keyed_texts(dir: &str) -> Option<KeyedTexts> {
    let raw = std::fs::read_to_string(format!("{dir}/r5/keyed-tables.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let dd = v.get("DialogData")?.as_object()?;
    let mut locales = std::collections::BTreeSet::new();
    let mut lines = std::collections::HashMap::new();
    let mut names = std::collections::HashMap::new();
    let mut name_prefix = std::collections::HashMap::new();
    for entry in dd.values() {
        let key = entry.get("key")?.as_str()?;
        let Some(loc) = entry.get("locales").and_then(|l| l.as_object()) else {
            continue;
        };
        let mut by_locale = std::collections::HashMap::new();
        for (l, t) in loc {
            locales.insert(l.clone());
            if let Some(t) = t.as_str() {
                by_locale.insert(l.clone(), t.to_string());
            }
        }
        // The seat's recovered text is the traditional-Chinese
        // original; its join key in the tables is zh-tw (with
        // zh as the simplified sibling).
        let original = by_locale
            .get("zh-tw")
            .or_else(|| by_locale.get("zh"))
            .cloned()?;
        if let Some(prefix) = key.strip_suffix("_Name") {
            name_prefix.insert(original.clone(), prefix.to_string());
            names.insert(original, by_locale);
        } else {
            lines.insert(original, by_locale);
        }
    }
    Some(KeyedTexts {
        locales: locales.into_iter().collect(),
        lines,
        names,
        name_prefix,
    })
}

impl KeyedTexts {
    fn line(&self, original: &str, locale: &str) -> String {
        self.lines
            .get(original)
            .and_then(|m| m.get(locale))
            .cloned()
            .unwrap_or_else(|| original.to_string())
    }
    fn name(&self, original: &str, locale: &str) -> String {
        self.names
            .get(original)
            .and_then(|m| m.get(locale))
            .cloned()
            .unwrap_or_else(|| original.to_string())
    }
}

/// Keyed-table name prefix -> recovered Spine skeleton for
/// the standing presentation (C7). The prefixes are the
/// keyed tables' own (`Delilah_Name`, `Salome_Name`, …,
/// read from the seat's r5 tables at load); a speaker whose
/// prefix has no skeleton presents text-only, as before.
fn speaker_skeleton(prefix: &str) -> Option<&'static str> {
    match prefix {
        "Delilah" => Some("Delilah"),
        "Salome" => Some("Salome"),
        "John" => Some("John"),
        "Manelle" => Some("Manelle"),
        "Shalumi" => Some("Shalumi"),
        "Eliza" => Some("Eliza"),
        "OberonVII" => Some("OberonVII"),
        "Belladonna" => Some("Belladonna"),
        _ => None,
    }
}

/// CG type -> recovered CG skeleton (C5).
fn cg_skeleton(cg_type: i32) -> Option<&'static str> {
    match cg_type {
        1 => Some("CG01"),
        2 => Some("CG02"),
        3 => Some("CG03"),
        4 => Some("CG_04"),
        5 => Some("CG_05"),
        6 => Some("CG_06"),
        7 => Some("CG_07"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Framebuffer drawing
// ---------------------------------------------------------------------------

struct Fb {
    buf: Vec<u32>,
}

impl Fb {
    fn new() -> Fb {
        Fb {
            buf: vec![0; (W * H) as usize],
        }
    }
    fn clear(&mut self, c: u32) {
        self.buf.fill(c);
    }
    fn px(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && (x as u32) < W && (y as u32) < H {
            self.buf[(y as u32 * W + x as u32) as usize] = c;
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.px(xx, yy, c);
            }
        }
    }
    /// BlitTarget read (C7 renderer): out-of-range reads
    /// return black; writes clip in write_px.
    fn read_px(&self, x: i32, y: i32) -> (u8, u8, u8) {
        if x < 0 || y < 0 || x >= W as i32 || y >= H as i32 {
            return (0, 0, 0);
        }
        let v = self.buf[y as usize * W as usize + x as usize];
        (
            ((v >> 16) & 0xff) as u8,
            ((v >> 8) & 0xff) as u8,
            (v & 0xff) as u8,
        )
    }
    fn write_px(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8) {
        self.px(x, y, ((r as u32) << 16) | ((g as u32) << 8) | b as u32);
    }
}

impl torogao_succubus::spine_render::BlitTarget for Fb {
    fn read_px(&self, x: i32, y: i32) -> (u8, u8, u8) {
        Fb::read_px(self, x, y)
    }
    fn write_px(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8) {
        Fb::write_px(self, x, y, r, g, b)
    }
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

struct Text {
    /// Ordered fallback chain (§9(e) cure): the first font
    /// that carries a character draws it. The primary face
    /// stays IBM Plex Sans JP (it carries the Japanese forms
    /// and the dialogue heart); IBM Plex Sans TC covers the
    /// Traditional-Chinese characters the JP face lacks
    /// (U+71D9 in the group-13 line, and 94 more in the
    /// recovered zh-TW tables); DejaVu Sans covers symbols
    /// neither Plex face carries (the U+25B8 advance prompt).
    fonts: Vec<FontRef<'static>>,
}

impl Text {
    fn load() -> Text {
        let candidates = [
            "/usr/share/fonts/TTF/IBMPlexSansJP-Regular.ttf",
            "/usr/share/fonts/TTF/IBMPlexSansTC-Regular.ttf",
            "/usr/share/fonts/TTF/IBMPlexSansJP-Medium.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ];
        // SUCCUBUS_FONT_DIR (the Android shell's port hook):
        // a directory holding files of the chain's names —
        // its copies are tried first, in chain order.
        let mut paths: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(dir) = std::env::var("SUCCUBUS_FONT_DIR") {
            for p in candidates {
                if let Some(name) = std::path::Path::new(p).file_name() {
                    paths.push(std::path::Path::new(&dir).join(name));
                }
            }
        }
        paths.extend(candidates.iter().map(std::path::PathBuf::from));
        let mut fonts = Vec::new();
        for p in paths {
            if let Ok(bytes) = std::fs::read(&p) {
                let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                if let Ok(f) = FontRef::try_from_slice(leaked) {
                    fonts.push(f);
                }
            }
        }
        Text { fonts }
    }

    /// The first font in the chain carrying `ch` (a
    /// non-.notdef glyph); the primary font when none does,
    /// so an uncovered character still draws its box.
    /// Callers guarantee the chain is non-empty.
    fn font_for(&self, ch: char) -> &FontRef<'static> {
        self.fonts
            .iter()
            .find(|f| f.glyph_id(ch).0 != 0)
            .unwrap_or(&self.fonts[0])
    }
    fn draw(&self, fb: &mut Fb, x: i32, y: i32, size: f32, color: u32, s: &str) {
        if self.fonts.is_empty() {
            return;
        }
        let scale = PxScale::from(size);
        let mut cx = x as f32;
        for ch in s.chars() {
            if ch == '\n' {
                break;
            }
            let font = self.font_for(ch);
            let glyph: Glyph = font
                .glyph_id(ch)
                .with_scale_and_position(scale, point(cx, y as f32));
            if let Some(out) = font.outline_glyph(glyph) {
                let bounds = out.px_bounds();
                out.draw(|gx, gy, cov| {
                    if cov > 0.25 {
                        fb.px(
                            bounds.min.x as i32 + gx as i32,
                            bounds.min.y as i32 + gy as i32,
                            color,
                        );
                    }
                });
            }
            cx += font.h_advance_unscaled(font.glyph_id(ch)) * (size / font.height_unscaled());
        }
    }
    fn width(&self, size: f32, s: &str) -> i32 {
        if self.fonts.is_empty() {
            return s.chars().count() as i32 * (size as i32 / 2);
        };
        s.chars()
            .map(|ch| {
                let font = self.font_for(ch);
                (font.h_advance_unscaled(font.glyph_id(ch)) * (size / font.height_unscaled()))
                    as i32
            })
            .sum()
    }
}

/// Wrap by characters to a pixel width (CJK-safe: no word
/// boundaries assumed).
fn wrap(text: &Text, s: &str, size: f32, max_w: i32, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if text.width(size, &format!("{cur}{ch}")) > max_w && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            if lines.len() >= max_lines {
                return lines;
            }
        }
        cur.push(ch);
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    lines
}

// ---------------------------------------------------------------------------
// Audio engine (R3): sounds the sim's cues from the decoded banks
// ---------------------------------------------------------------------------

/// One decoded subsound held as interleaved f32 samples.
struct SampleBuf {
    channels: u16,
    rate: u32,
    samples: Vec<f32>,
}

/// Playback commands handed to the output callback. The sim's
/// thread owns cue policy; the callback owns only mixing, on
/// the estate's frame-count discipline (D-1221): the schedule
/// arrives as data, the callback never decides tempo.
enum AudioCmd {
    Bgm(Option<std::sync::Arc<SampleBuf>>),
    Se(std::sync::Arc<SampleBuf>),
    Voice(std::sync::Arc<SampleBuf>),
    /// Mixer snapshot (C6): "GameSex" ducks the BGM under the
    /// extract scene; "Base" restores it.
    Snapshot(&'static str),
    /// Bus gains [bgm, se, voice] from the settings volumes.
    Gains([f32; 3]),
}

struct Mixer {
    bgm: Option<(std::sync::Arc<SampleBuf>, f64)>,
    voice: Option<(std::sync::Arc<SampleBuf>, f64)>,
    ses: Vec<(std::sync::Arc<SampleBuf>, f64)>,
    bgm_duck: f32,
    gains: [f32; 3],
}

impl Mixer {
    /// Pull one source frame at its phase, advancing by the
    /// source/device rate ratio. Mono duplicates to both
    /// ears. Returns false when the source is exhausted.
    fn pull(src: &SampleBuf, phase: &mut f64, ratio: f64, out: &mut [f32; 2]) -> bool {
        let frames = src.samples.len() / src.channels as usize;
        let idx = *phase as usize;
        if idx >= frames {
            return false;
        }
        if src.channels == 1 {
            let v = src.samples[idx];
            out[0] += v;
            out[1] += v;
        } else {
            out[0] += src.samples[idx * 2];
            out[1] += src.samples[idx * 2 + 1];
        }
        *phase += ratio;
        true
    }

    fn render(&mut self, cmds: &mut Vec<AudioCmd>, out: &mut [f32], channels: u16, rate: u32) {
        for cmd in cmds.drain(..) {
            match cmd {
                AudioCmd::Bgm(src) => {
                    self.bgm = src.map(|s| (s, 0.0));
                }
                AudioCmd::Se(src) => {
                    if self.ses.len() < 16 {
                        self.ses.push((src, 0.0));
                    }
                }
                AudioCmd::Voice(src) => {
                    // Exclusive voice channel: a new line
                    // replaces the one sounding.
                    self.voice = Some((src, 0.0));
                }
                AudioCmd::Snapshot(name) => {
                    self.bgm_duck = if name == "GameSex" { 0.25 } else { 1.0 };
                }
                AudioCmd::Gains(g) => {
                    self.gains = g;
                }
            }
        }
        let frames = out.len() / channels as usize;
        for i in 0..frames {
            let mut mix = [0.0f32; 2];
            if let Some((src, phase)) = &mut self.bgm {
                let ratio = src.rate as f64 / rate as f64;
                let mut b = [0.0f32; 2];
                if !Self::pull(src, phase, ratio, &mut b) {
                    *phase = 0.0;
                    Self::pull(src, phase, ratio, &mut b);
                }
                let g = self.gains[0] * self.bgm_duck;
                mix[0] += b[0] * g;
                mix[1] += b[1] * g;
            }
            let mut voice_done = false;
            if let Some((src, phase)) = &mut self.voice {
                let ratio = src.rate as f64 / rate as f64;
                let mut v = [0.0f32; 2];
                if !Self::pull(src, phase, ratio, &mut v) {
                    voice_done = true;
                } else {
                    mix[0] += v[0] * self.gains[2];
                    mix[1] += v[1] * self.gains[2];
                }
            }
            if voice_done {
                self.voice = None;
            }
            let se_gain = self.gains[1];
            self.ses.retain_mut(|(src, phase)| {
                let ratio = src.rate as f64 / rate as f64;
                let mut v = [0.0f32; 2];
                let alive = Self::pull(src, phase, ratio, &mut v);
                mix[0] += v[0] * se_gain;
                mix[1] += v[1] * se_gain;
                alive
            });
            for c in 0..channels as usize {
                let v = if channels == 1 {
                    (mix[0] + mix[1]) * 0.5
                } else {
                    mix[c.min(1)]
                };
                out[i * channels as usize + c] = v.clamp(-1.0, 1.0);
            }
        }
    }
}

/// Sounds the game's cue outbox from the decoded FMOD banks,
/// over the estate's landed playback substrate: cpal with the
/// native PipeWire host, the pin `torogao-audio` proved
/// (D-1203 / D-1221; FEATURE-GAPS §2.1). BGM loops (the bank
/// headers carry no loop points; looping is playback
/// behaviour), SE one-shots mix freely, and voice lines ride
/// one exclusive channel. Named reductions, never silent: no
/// SUCCUBUS_AUDIO_DIR means modelled-only (cues logged, not
/// sounded); no output device in the session means the same,
/// with the reason printed at startup; a missing or
/// undecodable file is logged once per message and play
/// continues. Verification stays silent per the standing
/// audio silence rule: the proof is the rendered file, and
/// primo's sink in these sessions is the null sink.
struct AudioEngine {
    root: Option<PathBuf>,
    cmds: std::sync::Arc<std::sync::Mutex<Vec<AudioCmd>>>,
    #[cfg(not(target_os = "android"))]
    _stream: Option<cpal::Stream>,
    #[cfg(target_os = "android")]
    _stream: Option<()>,
    device_ok: bool,
    bgm_name: Option<&'static str>,
    warned: std::collections::HashSet<String>,
}

impl AudioEngine {
    fn new(root: Option<PathBuf>) -> AudioEngine {
        #[cfg(not(target_os = "android"))]
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let cmds: std::sync::Arc<std::sync::Mutex<Vec<AudioCmd>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        #[cfg(not(target_os = "android"))]
        let mut stream: Option<cpal::Stream> = None;
        #[cfg(target_os = "android")]
        let stream: Option<()> = None;
        let mut device_ok = false;
        #[cfg(target_os = "android")]
        eprintln!(
            "AUDIO modelled only: the Android shell carries no cpal device backend; cues logged, not sounded"
        );
        #[cfg(not(target_os = "android"))]
        match cpal::default_host().default_output_device() {
            Some(device) => match device.default_output_config() {
                Ok(config) => {
                    let channels = config.channels();
                    let rate = config.sample_rate();
                    let format = config.sample_format();
                    let stream_config: cpal::StreamConfig = config.into();
                    let new_mixer = || {
                        std::sync::Arc::new(std::sync::Mutex::new(Mixer {
                            bgm: None,
                            voice: None,
                            ses: Vec::new(),
                            bgm_duck: 1.0,
                            gains: [1.0, 1.0, 1.0],
                        }))
                    };
                    let built = match format {
                        cpal::SampleFormat::F32 => {
                            let mixer = new_mixer();
                            let cmds_cb = cmds.clone();
                            device.build_output_stream(
                                stream_config,
                                move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                                    let mut pending = cmds_cb.lock().unwrap();
                                    let mut m = mixer.lock().unwrap();
                                    m.render(&mut pending, out, channels, rate);
                                },
                                |e| eprintln!("AUDIO stream error: {e}"),
                                None,
                            )
                        }
                        cpal::SampleFormat::I16 => {
                            let mixer = new_mixer();
                            let cmds_cb = cmds.clone();
                            let mut scratch: Vec<f32> = Vec::new();
                            device.build_output_stream(
                                stream_config,
                                move |out: &mut [i16], _: &cpal::OutputCallbackInfo| {
                                    scratch.clear();
                                    scratch.resize(out.len(), 0.0);
                                    let mut pending = cmds_cb.lock().unwrap();
                                    let mut m = mixer.lock().unwrap();
                                    m.render(&mut pending, &mut scratch, channels, rate);
                                    for (o, v) in out.iter_mut().zip(scratch.iter()) {
                                        *o = (v.clamp(-1.0, 1.0) * 32_767.0) as i16;
                                    }
                                },
                                |e| eprintln!("AUDIO stream error: {e}"),
                                None,
                            )
                        }
                        other => {
                            eprintln!(
                                "AUDIO unsupported device sample format {other:?}; cues logged, not sounded"
                            );
                            Err(cpal::Error::new(cpal::ErrorKind::UnsupportedConfig))
                        }
                    };
                    match built {
                        Ok(s) => match s.play() {
                            Ok(()) => {
                                device_ok = true;
                                stream = Some(s);
                            }
                            Err(e) => {
                                eprintln!(
                                    "AUDIO stream start failed ({e}); cues logged, not sounded"
                                );
                            }
                        },
                        Err(e) => {
                            if format == cpal::SampleFormat::F32
                                || format == cpal::SampleFormat::I16
                            {
                                eprintln!(
                                    "AUDIO output stream unavailable ({e}); cues logged, not sounded"
                                );
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("AUDIO no output config ({e}); cues logged, not sounded");
                }
            },
            None => {
                eprintln!("AUDIO no output device in this session; cues logged, not sounded");
            }
        }
        if root.is_none() {
            eprintln!("AUDIO modelled only: SUCCUBUS_AUDIO_DIR unset; cues logged, not sounded");
        }
        AudioEngine {
            root,
            cmds,
            _stream: stream,
            device_ok,
            bgm_name: None,
            warned: std::collections::HashSet::new(),
        }
    }

    fn hint(&self) -> &'static str {
        match (&self.root, self.device_ok) {
            (Some(_), true) => "ENTER: start   ·   audio: decoded FMOD banks (R3 recovered)",
            (Some(_), false) => "ENTER: start   ·   audio cued; no output device in this session",
            (None, _) => "ENTER: start   ·   audio modelled only (SUCCUBUS_AUDIO_DIR unset)",
        }
    }

    fn warn_once(&mut self, msg: String) {
        if self.warned.insert(msg.clone()) {
            eprintln!("{msg}");
        }
    }

    fn load(&mut self, name: &str) -> Option<std::sync::Arc<SampleBuf>> {
        let root = self.root.as_ref()?;
        let entry = core_audio::audio_entry(name)?;
        let path = root.join(entry.wav_rel_path());
        match read_wav(&path) {
            Ok((channels, rate, samples)) => Some(std::sync::Arc::new(SampleBuf {
                channels,
                rate,
                samples,
            })),
            Err(e) => {
                self.warn_once(format!("AUDIO load failed: {e}"));
                None
            }
        }
    }

    fn push(&self, cmd: AudioCmd) {
        self.cmds.lock().unwrap().push(cmd);
    }

    /// Drain the sim's cue outbox: log every cue (the play
    /// gate's session evidence) and sound it. Settings ride
    /// along: bus volumes become mixer gains, the dialogue
    /// voice mute suppresses Voice cues (the recovered
    /// DialogVoiceMute preference), snapshots steer the duck.
    fn drain(&mut self, cues: &mut Vec<Cue>, settings: &Settings) {
        self.push(AudioCmd::Gains([
            settings.volumes[0] as f32 / 100.0,
            settings.volumes[1] as f32 / 100.0,
            settings.volumes[2] as f32 / 100.0,
        ]));
        for cue in cues.drain(..) {
            match cue {
                Cue::Bgm(name) => {
                    println!("AUDIO bgm {}", name.unwrap_or("<stop>"));
                    if name != self.bgm_name {
                        self.bgm_name = name;
                        let src = name.and_then(|n| self.load(n));
                        self.push(AudioCmd::Bgm(src));
                    }
                }
                Cue::Se(name) => {
                    println!("AUDIO se {name}");
                    if let Some(src) = self.load(name) {
                        self.push(AudioCmd::Se(src));
                    }
                }
                Cue::Voice(name) => {
                    println!("AUDIO voice {name}");
                    if !settings.dialog_voice_mute {
                        if let Some(src) = self.load(name) {
                            self.push(AudioCmd::Voice(src));
                        }
                    }
                }
                Cue::Snapshot(name) => {
                    println!("AUDIO snapshot {name}");
                    self.push(AudioCmd::Snapshot(name));
                }
            }
        }
    }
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

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fb: Fb,
    text: Text,
    game: Game,
    keys: Input,
    autoplay: Option<Autoplay>,
    audio: AudioEngine,
    seat: Option<SeatTexts>,
    keyed: Option<KeyedTexts>,
    spine: SpineCache,
    r18_on: bool,
    locale: String,
    beat_file: Option<PathBuf>,
    last_beat: Beat,
    done_ticks: u32,
    last_tick: Instant,
    frame: u64,
    dlc_unlocked: Vec<String>,
    anim_t: f32,
    settings_open: bool,
    settings_sel: usize,
    shop_sel: usize,
    prev_attack: bool,
    settings_path: Option<PathBuf>,
    settings_dirty: bool,
}

impl App {
    /// Dialogue display texts for a group: seat texts when
    /// loaded (translated into the current locale through the
    /// keyed tables when those are loaded), estate fallback
    /// otherwise.
    fn texts_for(&self, g: usize) -> Vec<String> {
        let base = match self.seat.as_ref().and_then(|s| s.groups.get(g).cloned()) {
            Some(t) => t,
            None => fallback_texts(g),
        };
        match &self.keyed {
            Some(k) => base.iter().map(|l| k.line(l, &self.locale)).collect(),
            None => base,
        }
    }

    /// Persist the settings (estate text analogue) into the
    /// save dir, on change.
    fn persist_settings(&mut self) {
        if let Some(path) = &self.settings_path {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, self.game.settings.canonical());
        }
        self.settings_dirty = false;
    }
}

impl App {
    fn cycle_skin(&mut self) {
        // Unlocked = default row + condition-met rows + DLC pack.
        let granted: Vec<u32> = self
            .game
            .state
            .achievements
            .iter()
            .filter_map(|n| {
                torogao_succubus_core::Achievement::all()
                    .iter()
                    .find(|a| format!("{:?}", a) == *n)
                    .map(|a| torogao_succubus_core::values::achievement_ordinal(*a))
            })
            .collect();
        for step in 1..=9u32 {
            let id = (self.game.skin_id + step) % 9;
            let dlc = self
                .dlc_unlocked
                .iter()
                .any(|s| *s == WEAPON_SKINS[id as usize]);
            if skin_conditions_met(id, &granted, &[]) || dlc {
                self.game.skin_id = id;
                return;
            }
        }
    }

    fn render(&mut self) {
        let screen = self.game.screen;
        let text = &self.text;
        let fb = &mut self.fb;
        match screen {
            Screen::Title => {
                fb.clear(rgb(24, 16, 40));
                fb.rect(0, 560, W as i32, 160, rgb(40, 28, 66));
                let title = "SUCCUBUS SUCCESSOR";
                let tw = text.width(64.0, title);
                text.draw(
                    fb,
                    (W as i32 - tw) / 2,
                    220,
                    64.0,
                    rgb(255, 190, 220),
                    title,
                );
                let sub = "Delilah's Juicy Journey — clean-room build (Leg C)";
                let sw = text.width(28.0, sub);
                text.draw(fb, (W as i32 - sw) / 2, 320, 28.0, rgb(220, 200, 255), sub);
                let hint = self.audio.hint();
                let hw = text.width(24.0, hint);
                text.draw(fb, (W as i32 - hw) / 2, 430, 24.0, rgb(170, 160, 200), hint);
                // The presented build states its own goal and
                // controls — a player (or a Seahawk operator)
                // can read how the campaign is cleared from
                // the title screen alone.
                let goal = "Walk the story markers through all five chapters — charm or down enemies, E extracts them";
                let gw = text.width(24.0, goal);
                text.draw(fb, (W as i32 - gw) / 2, 470, 24.0, rgb(170, 160, 200), goal);
                let keys = "Arrows/WASD move · Space jump · J attack · H heal · L skill · E interact · O settings · Enter start";
                let kw = text.width(24.0, keys);
                text.draw(fb, (W as i32 - kw) / 2, 505, 24.0, rgb(170, 160, 200), keys);
            }
            Screen::Done => {
                let g = &self.game;
                fb.clear(rgb(16, 32, 24));
                // Act 2: the Done screen says how the run
                // ended. An interactive prologue clear (the
                // Act 2 ending trigger) reads as the story
                // ending it is; the autoplay route — Done by
                // fiat after its save/reload beat, prologue
                // flag unset — keeps its exact prior wording.
                let t = if g.state.chapter_cleared >= 4 {
                    "STORY CLEAR"
                } else if g.state.prologue_cleared {
                    "PROLOGUE CLEAR"
                } else {
                    "PLAYTHROUGH COMPLETE"
                };
                let tw = text.width(52.0, t);
                text.draw(fb, (W as i32 - tw) / 2, 240, 52.0, rgb(190, 255, 210), t);
                let s = if g.state.chapter_cleared >= 4 {
                    format!(
                        "extracts {} · achievements {} · chapters {} · soul marks {}+{}",
                        g.state.total_extracts,
                        g.state.achievements.len(),
                        g.state.chapter_cleared,
                        g.state.soul_marks,
                        g.state.soul_marks_side_b
                    )
                } else if g.state.prologue_cleared {
                    format!(
                        "extracts {} · achievements {} · prologue cleared",
                        g.state.total_extracts,
                        g.state.achievements.len()
                    )
                } else {
                    format!(
                        "extracts {} · achievements {} · save/reload verified",
                        g.state.total_extracts,
                        g.state.achievements.len()
                    )
                };
                let sw = text.width(28.0, &s);
                text.draw(fb, (W as i32 - sw) / 2, 340, 28.0, rgb(220, 255, 230), &s);
            }
            _ => {}
        }
        if matches!(screen, Screen::Stage | Screen::Dialogue) {
            self.render_stage();
        }
        if screen == Screen::Dialogue {
            self.render_dialogue();
        }
        if self.game.shop_open {
            self.render_shop();
        }
        if self.settings_open {
            self.render_settings();
        }
    }

    fn render_shop(&mut self) {
        let text = &self.text;
        let fb = &mut self.fb;
        fb.rect(340, 120, 600, 430, rgb(16, 12, 26));
        fb.rect(340, 120, 600, 3, rgb(200, 160, 220));
        text.draw(
            fb,
            370,
            165,
            30.0,
            rgb(255, 210, 240),
            "THE WITCH'S EXCHANGE",
        );
        text.draw(
            fb,
            370,
            200,
            20.0,
            rgb(190, 180, 210),
            &format!(
                "EXP {} \u{b7} \u{2191}/\u{2193} select \u{b7} ENTER buy \u{b7} ESC close",
                self.game.state.exp
            ),
        );
        let tracks = [
            torogao_succubus_core::UpgradeTrack::Heart,
            torogao_succubus_core::UpgradeTrack::Power,
            torogao_succubus_core::UpgradeTrack::Healing,
            torogao_succubus_core::UpgradeTrack::Boost,
        ];
        let names = [
            "Heart Crystal (+20 MaxHP)",
            "Power Crystal (+1 ATK)",
            "Heal Crystal (+1 Heal MP)",
            "Amplify Crystal (sigil aspect)",
        ];
        for (i, (track, name)) in tracks.iter().zip(names.iter()).enumerate() {
            let y = 250 + i as i32 * 52;
            let count = self.game.state.upgrade_count(*track);
            let max = track.max_count();
            let price = torogao_succubus::game::shop_price(*track);
            let sel = self.shop_sel == i;
            if sel {
                fb.rect(360, y - 26, 560, 40, rgb(46, 34, 66));
            }
            let line = format!("{name}  {count}/{max}  \u{b7}  {price} EXP");
            text.draw(
                fb,
                380,
                y,
                24.0,
                if sel {
                    rgb(255, 240, 200)
                } else {
                    rgb(220, 215, 235)
                },
                &line,
            );
        }
        let y = 250 + 4 * 52;
        let sel = self.shop_sel == 4;
        if sel {
            fb.rect(360, y - 26, 560, 40, rgb(46, 34, 66));
        }
        let line = format!(
            "Process Amplify \u{2192} Side-B soul mark  \u{b7}  {} EXP + 1 crystal \u{b7}  Side-B {}",
            torogao_succubus::game::AMPLIFY_PROCESS_EXP,
            self.game.state.soul_marks_side_b
        );
        text.draw(
            fb,
            380,
            y,
            24.0,
            if sel {
                rgb(255, 240, 200)
            } else {
                rgb(220, 215, 235)
            },
            &line,
        );
    }

    fn render_settings(&mut self) {
        let rows = settings_rows(&self.game.settings);
        let text = &self.text;
        let fb = &mut self.fb;
        fb.rect(340, 60, 600, 600, rgb(14, 12, 24));
        fb.rect(340, 60, 600, 3, rgb(200, 160, 220));
        text.draw(fb, 370, 105, 30.0, rgb(255, 210, 240), "SETTINGS");
        text.draw(
            fb,
            370,
            138,
            19.0,
            rgb(190, 180, 210),
            "\u{2191}/\u{2193} select \u{b7} \u{2190}/\u{2192} adjust \u{b7} ESC close",
        );
        for (i, (label, value)) in rows.iter().enumerate() {
            let y = 180 + i as i32 * 27;
            let sel = self.settings_sel == i;
            if sel {
                fb.rect(360, y - 20, 560, 25, rgb(46, 34, 66));
            }
            text.draw(
                fb,
                380,
                y,
                21.0,
                if sel {
                    rgb(255, 240, 200)
                } else {
                    rgb(220, 215, 235)
                },
                label,
            );
            let vw = text.width(21.0, value);
            text.draw(
                fb,
                920 - vw,
                y,
                21.0,
                if sel {
                    rgb(255, 240, 200)
                } else {
                    rgb(200, 195, 220)
                },
                value,
            );
        }
    }

    fn render_stage(&mut self) {
        let g = &self.game;
        let (area_name, area_idx, total, nach, weapon, skin_id) = (
            g.area_name(),
            g.area_index(),
            g.state.total_extracts,
            g.state.achievements.len(),
            g.weapon,
            g.skin_id,
        );
        let cam = (g.player_x - 400.0).clamp(0.0, Game::world_width() - W as f32);
        let text = &self.text;
        let fb = &mut self.fb;
        // Sky band per area (estate palette per named area).
        let skies = [
            rgb(58, 44, 92),
            rgb(34, 66, 44),
            rgb(96, 62, 34),
            rgb(52, 52, 78),
            rgb(74, 58, 30),
            rgb(88, 48, 64),
            rgb(44, 40, 60),
        ];
        fb.clear(skies[area_idx]);
        // Ground + estate tile pattern.
        fb.rect(0, 600, W as i32, 120, rgb(30, 26, 38));
        let tile_off = (cam as i32) % 64;
        for x in (-tile_off..W as i32).step_by(64) {
            fb.rect(x, 600, 2, 120, rgb(52, 46, 66));
        }
        fb.rect(0, 598, W as i32, 3, rgb(120, 104, 150));
        // Platforms (C3 world data).
        for p in &g.platforms {
            let sx = (p.x - cam) as i32;
            if sx + (p.w as i32) < 0 || sx > W as i32 {
                continue;
            }
            fb.rect(sx, p.y as i32, p.w as i32, 12, rgb(84, 70, 104));
            fb.rect(sx, p.y as i32, p.w as i32, 3, rgb(150, 130, 180));
        }
        // Photo Spot (save point) + Witch point markers.
        let spot = world_data::photo_spot_x(area_idx);
        let ssx = (spot - cam) as i32;
        if ssx > -40 && ssx < W as i32 + 40 {
            fb.rect(ssx - 14, 540, 28, 40, rgb(200, 190, 120));
            fb.rect(ssx - 8, 548, 16, 12, rgb(60, 60, 80));
            text.draw(fb, ssx - 22, 610, 16.0, rgb(230, 220, 160), "PHOTO");
        }
        if area_idx == 5 {
            let wx = (world_data::witch_x() - cam) as i32;
            if wx > -40 && wx < W as i32 + 40 {
                fb.rect(wx - 14, 536, 28, 44, rgb(120, 60, 160));
                text.draw(fb, wx - 20, 610, 16.0, rgb(230, 190, 255), "WITCH");
            }
        }
        // Rainbow Gate + burnable thicket.
        for gate in &g.gates {
            let sx = (gate.x - cam) as i32;
            if sx < -20 || sx > W as i32 + 20 {
                continue;
            }
            let stripes = [
                rgb(230, 80, 80),
                rgb(240, 160, 60),
                rgb(240, 230, 90),
                rgb(90, 200, 90),
                rgb(80, 140, 240),
                rgb(160, 90, 220),
            ];
            for (i, c) in stripes.iter().enumerate() {
                fb.rect(sx - 9 + i as i32 * 3, 380, 3, 220, *c);
            }
        }
        for b in &g.burnables {
            if b.hp <= 0 {
                continue;
            }
            let sx = (b.x - cam) as i32;
            if sx < -40 || sx > W as i32 + 40 {
                continue;
            }
            fb.rect(sx - 16, 500, 32, 100, rgb(70, 90, 40));
            fb.rect(sx - 10, 470, 20, 40, rgb(90, 120, 55));
        }
        // Item pickups.
        for pk in &g.pickups {
            if pk.taken {
                continue;
            }
            let sx = (pk.x - cam) as i32;
            if sx < -30 || sx > W as i32 + 30 {
                continue;
            }
            let bob = ((self.frame / 20) % 2) as i32 * 3;
            fb.rect(sx - 9, 556 + bob, 18, 18, rgb(250, 220, 120));
            fb.rect(sx - 9, 556 + bob, 18, 3, rgb(255, 250, 210));
            let initial = pk.item.chars().next().unwrap_or('?').to_string();
            text.draw(fb, sx - 5, 571 + bob, 15.0, rgb(90, 60, 10), &initial);
        }
        // Side dialogue points.
        for sp in &g.side_points {
            if sp.next >= sp.titles.len() {
                continue;
            }
            let sx = (sp.x - cam) as i32;
            if sx < -30 || sx > W as i32 + 30 {
                continue;
            }
            fb.rect(sx - 10, 548, 20, 32, rgb(150, 140, 170));
            text.draw(fb, sx - 6, 540, 20.0, rgb(255, 240, 200), "!");
        }
        // Enemies (estate class figures: the recovered enemy
        // form is AnimationClip/Sprite census data, not Spine —
        // C7's named boundary).
        for e in &g.enemies {
            let sx = (e.x - cam) as i32;
            if sx < -60 || sx > W as i32 + 60 {
                continue;
            }
            if e.state == torogao_succubus::game::EnemyState::Extracted {
                continue;
            }
            let col = match e.class {
                torogao_succubus_core::EnemyClass::Soldier => rgb(150, 160, 180),
                torogao_succubus_core::EnemyClass::Rookie => rgb(170, 200, 150),
                torogao_succubus_core::EnemyClass::Orc => rgb(90, 160, 80),
                torogao_succubus_core::EnemyClass::Elf => rgb(240, 220, 150),
                torogao_succubus_core::EnemyClass::Elite => rgb(220, 170, 60),
                torogao_succubus_core::EnemyClass::Demon => rgb(200, 70, 90),
            };
            draw_figure(
                fb,
                sx,
                600,
                col,
                e.state != torogao_succubus::game::EnemyState::Active,
            );
            if e.is_boss {
                text.draw(fb, sx - 8, 470, 24.0, rgb(255, 90, 90), "BOSS");
            }
            if e.state == torogao_succubus::game::EnemyState::Charmed {
                text.draw(fb, sx - 6, 492, 26.0, rgb(255, 120, 180), "\u{2665}");
            }
            // HP bar (fraction of spawn HP).
            let frac = (e.hp.max(0) as f32 / e.spawn_hp.max(1) as f32).clamp(0.0, 1.0);
            fb.rect(sx - 22, 516, 44, 5, rgb(60, 20, 20));
            fb.rect(sx - 22, 516, (44.0 * frac) as i32, 5, rgb(230, 80, 80));
        }
        // Projectiles.
        for p in &g.projectiles {
            let sx = (p.0 - cam) as i32;
            let big = p.4 > 0;
            let sz = if big { 14 } else { 8 };
            fb.rect(sx - sz / 2, p.1 as i32 - sz / 2, sz, sz, rgb(255, 230, 140));
        }
        // Player: the recovered Delilah_Main Spine figure
        // (C7). Its recovered animation set is idle-class
        // (Idle / wing states) — locomotion is positional, as
        // the sim drives it. Fallback: the estate figure.
        let px = (g.player_x - cam) as i32;
        let py = g.player_y as i32;
        let anim = if g.dash_ticks > 0 {
            "Wings_Show"
        } else if g.state.has_item("WindSpiritAmulet") {
            "Idel_Wings"
        } else {
            "Idle"
        };
        let blink = g.iframes > 0 && (self.frame / 3) % 2 == 0;
        let mut drawn = false;
        if !blink {
            drawn = self.spine.draw(
                fb,
                &DrawCall {
                    skeleton: "Delilah_Main",
                    anim,
                    t: self.anim_t,
                    center_x: px,
                    feet_y: py,
                    height_px: 118,
                    flip: g.facing < 0.0,
                },
            );
        }
        if !drawn && !blink {
            let leg = if g.vx != 0.0 {
                ((self.frame / 8) % 2) as i32 * 4 - 2
            } else {
                0
            };
            draw_player(fb, px, py, leg);
        }
        // Damage floaters (the recovered DamageNumbers
        // preference gates them).
        if g.settings.damage_numbers {
            for f in &g.floaters {
                let sx = (f.x - cam) as i32;
                let rise = 40 - f.ticks as i32;
                text.draw(
                    fb,
                    sx - 10,
                    f.y as i32 - rise,
                    22.0,
                    rgb(255, 240, 180),
                    &f.text,
                );
            }
        }
        // Extract scene overlay (C6): the recovered
        // John_Hentai figure centre stage while the scene runs.
        if g.extract_scene.is_some() {
            fb.rect(0, 54, W as i32, H as i32 - 54, rgb(10, 6, 16));
            self.spine.draw(
                fb,
                &DrawCall {
                    skeleton: "John_Hentai",
                    anim: "Idle",
                    t: self.anim_t,
                    center_x: W as i32 / 2,
                    feet_y: 560,
                    height_px: 380,
                    flip: false,
                },
            );
            text.draw(fb, 40, 110, 26.0, rgb(255, 180, 220), "EXTRACT");
        }
        // HUD.
        fb.rect(0, 0, W as i32, 54, rgb(12, 10, 20));
        let chapter = torogao_succubus::game::CHAPTERS[g.chapter].name;
        let hud = format!(
            "{} · {} · {} · skin {} · extracts {} · ach {} · EXP {} · marks {}/{} · R18 {}",
            area_name,
            chapter,
            weapon.name(),
            WEAPON_SKINS[skin_id as usize].replace("Player_AttackPod_", ""),
            total,
            nach,
            g.state.exp,
            g.state.soul_marks,
            g.state.soul_marks_side_b,
            if self.r18_on { "ON" } else { "off" }
        );
        text.draw(fb, 18, 36, 24.0, rgb(240, 235, 255), &hud);
        // Bars: HP / SP / CP + MP pips.
        let max_hp = g.max_hp().max(1) as f32;
        fb.rect(18, 60, 220, 12, rgb(50, 16, 16));
        fb.rect(
            18,
            60,
            (220.0 * g.hp as f32 / max_hp) as i32,
            12,
            rgb(230, 70, 90),
        );
        text.draw(
            fb,
            244,
            72,
            18.0,
            rgb(255, 220, 220),
            &format!("HP {}/{}", g.hp, g.max_hp()),
        );
        fb.rect(18, 78, 160, 9, rgb(16, 30, 50));
        fb.rect(
            18,
            78,
            (160.0 * g.sp as f32 / 100.0) as i32,
            9,
            rgb(90, 160, 250),
        );
        text.draw(
            fb,
            184,
            88,
            16.0,
            rgb(200, 225, 255),
            &format!("SP {}", g.sp),
        );
        fb.rect(18, 92, 160, 9, rgb(40, 30, 10));
        fb.rect(18, 92, (160.0 * g.cp) as i32, 9, rgb(250, 200, 80));
        text.draw(fb, 184, 102, 16.0, rgb(255, 235, 190), "CP");
        for i in 0..g.max_mp() {
            let filled = i < g.mp;
            fb.rect(
                300 + i as i32 * 16,
                60,
                12,
                12,
                if filled {
                    rgb(120, 230, 160)
                } else {
                    rgb(40, 60, 45)
                },
            );
        }
        text.draw(fb, 300, 88, 16.0, rgb(200, 255, 215), "MP (H: heal)");
        // Boss bar.
        if let Some(b) = g.boss_enemy() {
            let frac = (b.hp.max(0) as f32 / b.spawn_hp.max(1) as f32).clamp(0.0, 1.0);
            fb.rect(W as i32 - 418, 60, 400, 14, rgb(50, 10, 10));
            fb.rect(
                W as i32 - 418,
                60,
                (400.0 * frac) as i32,
                14,
                rgb(240, 60, 60),
            );
            text.draw(fb, W as i32 - 418, 92, 18.0, rgb(255, 200, 200), "BOSS");
        }
        let _ = area_name;
    }

    fn render_dialogue(&mut self) {
        // Extract owned display values first: the Spine work
        // below needs &mut self while the dialogue borrows
        // the game.
        let (
            speaker_label,
            emote_label,
            emote_name,
            cg_type,
            cg_action,
            cg_next,
            raw,
            speaker_prefix,
        ) = {
            let Some(d) = &self.game.dialogue else {
                return;
            };
            let wire = d.wire();
            let (mut label, mut emote) = (String::new(), "Null");
            let mut prefix = None;
            if let Some(w) = wire {
                let sp = w.speakers[0];
                let raw_name = self
                    .seat
                    .as_ref()
                    .and_then(|st| st.names.get(&sp).cloned())
                    .unwrap_or_else(|| format!("CHAR#{sp}"));
                label = match &self.keyed {
                    Some(k) => {
                        prefix = k.name_prefix.get(&raw_name).cloned();
                        k.name(&raw_name, &self.locale)
                    }
                    None => raw_name,
                };
                emote = torogao_succubus_core::CHARACTER_ACTIONS
                    .get(w.emote0 as usize)
                    .copied()
                    .unwrap_or("Null");
            }
            (
                label,
                emote.to_string(),
                emote,
                d.cg_type(),
                wire.map(|w| w.cg_action).unwrap_or(0),
                wire.map(|w| w.cg_next_action).unwrap_or(0),
                d.text().to_string(),
                prefix,
            )
        };
        let text = &self.text;
        if cg_type != 0 {
            // CG presentation (C5): the group's recovered CG
            // skeleton fills the stage, playing the line's
            // Action animation (CGDialogController semantics:
            // the action plays, then the queued next loops).
            if let Some(skel) = cg_skeleton(cg_type) {
                if self.game.settings.mask {
                    // The recovered Mask preference: the CG
                    // stage renders behind the mask block (the
                    // build's analogue of the mosaic mask).
                    self.fb.rect(240, 60, W as i32 - 480, 500, rgb(24, 20, 30));
                    text.draw(&mut self.fb, 560, 320, 28.0, rgb(160, 150, 180), "MASK");
                } else {
                    let anim = format!("Action_{cg_action:02}");
                    let t = self.anim_t;
                    let drawn = self.spine.draw(
                        &mut self.fb,
                        &DrawCall {
                            skeleton: skel,
                            anim: &anim,
                            t,
                            center_x: W as i32 / 2,
                            feet_y: 620,
                            height_px: 640,
                            flip: false,
                        },
                    );
                    if !drawn && cg_next != cg_action {
                        self.spine.draw(
                            &mut self.fb,
                            &DrawCall {
                                skeleton: skel,
                                anim: &format!("Action_{cg_next:02}"),
                                t,
                                center_x: W as i32 / 2,
                                feet_y: 620,
                                height_px: 640,
                                flip: false,
                            },
                        );
                    }
                }
            }
        } else if let Some(skel) = speaker_prefix.as_deref().and_then(speaker_skeleton) {
            // Standing character (C7): the current speaker's
            // recovered skeleton in the line's expression pose
            // (the CHARACTER_ACTION_TYPE animations are the
            // skeletons' own pose clips).
            let anim = if self.spine.has_anim(skel, emote_name) {
                emote_name
            } else if self.spine.has_anim(skel, "Normal") {
                "Normal"
            } else {
                "Idle"
            };
            self.spine.draw(
                &mut self.fb,
                &DrawCall {
                    skeleton: skel,
                    anim,
                    t: self.anim_t,
                    center_x: W as i32 - 190,
                    feet_y: 500,
                    height_px: 470,
                    flip: false,
                },
            );
        }
        let shown = if self.r18_on {
            recovered_r18_filter(true).apply(&raw, &self.locale)
        } else {
            raw
        };
        let fb = &mut self.fb;
        fb.rect(40, 500, W as i32 - 80, 180, rgb(14, 12, 24));
        fb.rect(40, 500, W as i32 - 80, 3, rgb(200, 160, 220));
        let head = format!("{speaker_label} \u{b7} {emote_label}");
        text.draw(fb, 64, 540, 26.0, rgb(255, 200, 230), &head);
        let lines = wrap(text, &shown, 30.0, W as i32 - 140, 3);
        for (i, line) in lines.iter().enumerate() {
            text.draw(fb, 64, 586 + i as i32 * 38, 30.0, rgb(245, 242, 255), line);
        }
        text.draw(
            fb,
            W as i32 - 220,
            664,
            20.0,
            rgb(160, 150, 190),
            "ENTER \u{25b8}",
        );
    }
}

fn draw_figure(fb: &mut Fb, x: i32, ground: i32, col: u32, subdued: bool) {
    let c = if subdued { rgb(120, 110, 130) } else { col };
    fb.rect(x - 11, ground - 62, 22, 34, c); // torso
    fb.rect(x - 8, ground - 84, 16, 20, rgb(238, 205, 170)); // head
    fb.rect(x - 11, ground - 28, 8, 28, rgb(50, 46, 60)); // legs
    fb.rect(x + 3, ground - 28, 8, 28, rgb(50, 46, 60));
}

fn draw_player(fb: &mut Fb, x: i32, ground: i32, leg: i32) {
    let dress = rgb(150, 60, 180);
    fb.rect(x - 13, ground - 58, 26, 36, dress); // dress
    fb.rect(x - 9, ground - 86, 18, 24, rgb(245, 210, 180)); // head
    fb.rect(x - 12, ground - 92, 5, 10, rgb(230, 120, 160)); // horn L
    fb.rect(x + 7, ground - 92, 5, 10, rgb(230, 120, 160)); // horn R
    fb.rect(x - 16, ground - 96, 28, 8, rgb(60, 30, 80)); // hair
    fb.rect(x - 10 + leg, ground - 22, 7, 22, rgb(70, 40, 90)); // leg A
    fb.rect(x + 3 - leg, ground - 22, 7, 22, rgb(70, 40, 90)); // leg B
}

/// The settings screen's rows (C10): label + current value,
/// in the order `adjust_setting` addresses them.
fn settings_rows(st: &Settings) -> Vec<(&'static str, String)> {
    let on = |b: bool| if b { "ON" } else { "off" }.to_string();
    let diff = ["Simple", "Normal", "Challenge"][st.difficulty.min(2) as usize];
    vec![
        ("Difficulty", diff.to_string()),
        ("FPS target", st.fps_target.to_string()),
        ("Volume: BGM", format!("{}%", st.volumes[0])),
        ("Volume: SE", format!("{}%", st.volumes[1])),
        ("Volume: Voice", format!("{}%", st.volumes[2])),
        ("Volume: UI", format!("{}%", st.volumes[3])),
        ("Anti-aliasing", on(st.anti_aliasing)),
        ("Fullscreen", on(st.fullscreen)),
        ("Borderless", on(st.borderless)),
        ("VSync", on(st.vsync)),
        ("Mask (CG)", on(st.mask)),
        ("Auto-shoot", on(st.auto_shoot)),
        ("Damage numbers", on(st.damage_numbers)),
        ("Background effects", on(st.background_effects)),
        ("Joystick vibration", on(st.joystick_vibration)),
        ("R18 filter default", on(st.r18)),
        ("Dialogue voice mute", on(st.dialog_voice_mute)),
    ]
}

/// Adjust one settings row by `dir` (-1 / +1).
fn adjust_setting(st: &mut Settings, row: usize, dir: i32) {
    let cyc = |v: u32, n: u32, dir: i32| -> u32 {
        if dir > 0 {
            (v + 1) % n
        } else {
            (v + n - 1) % n
        }
    };
    let vol = |v: &mut u32, dir: i32| {
        *v = (*v as i32 + dir * 10).clamp(0, 100) as u32;
    };
    match row {
        0 => st.difficulty = cyc(st.difficulty, 3, dir),
        1 => {
            let opts = [30, 60, 120];
            let i = opts.iter().position(|o| *o == st.fps_target).unwrap_or(1);
            st.fps_target = opts[cyc(i as u32, 3, dir) as usize];
        }
        2 => vol(&mut st.volumes[0], dir),
        3 => vol(&mut st.volumes[1], dir),
        4 => vol(&mut st.volumes[2], dir),
        5 => vol(&mut st.volumes[3], dir),
        6 => st.anti_aliasing = !st.anti_aliasing,
        7 => st.fullscreen = !st.fullscreen,
        8 => st.borderless = !st.borderless,
        9 => st.vsync = !st.vsync,
        10 => st.mask = !st.mask,
        11 => st.auto_shoot = !st.auto_shoot,
        12 => st.damage_numbers = !st.damage_numbers,
        13 => st.background_effects = !st.background_effects,
        14 => st.joystick_vibration = !st.joystick_vibration,
        15 => st.r18 = !st.r18,
        16 => st.dialog_voice_mute = !st.dialog_voice_mute,
        _ => {}
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let window = Rc::new(
            event_loop
                .create_window(
                    WindowAttributes::default()
                        .with_title("Succubus Successor — clean-room build")
                        .with_inner_size(winit::dpi::LogicalSize::new(W, H)),
                )
                .expect("window"),
        );
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("surface");
        self.surface = Some(surface);
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = event.physical_key {
                    // Overlay routing first: settings, then shop.
                    if self.settings_open {
                        if pressed {
                            match code {
                                KeyCode::Escape | KeyCode::KeyO => {
                                    self.settings_open = false;
                                    if self.settings_dirty {
                                        self.persist_settings();
                                    }
                                }
                                KeyCode::ArrowUp => {
                                    self.settings_sel = self.settings_sel.saturating_sub(1);
                                }
                                KeyCode::ArrowDown => {
                                    self.settings_sel = (self.settings_sel + 1)
                                        .min(settings_rows(&self.game.settings).len() - 1);
                                }
                                KeyCode::ArrowLeft => {
                                    adjust_setting(&mut self.game.settings, self.settings_sel, -1);
                                    self.settings_dirty = true;
                                    self.r18_on = self.game.settings.r18;
                                }
                                KeyCode::ArrowRight => {
                                    adjust_setting(&mut self.game.settings, self.settings_sel, 1);
                                    self.settings_dirty = true;
                                    self.r18_on = self.game.settings.r18;
                                }
                                _ => {}
                            }
                        }
                        return;
                    }
                    if self.game.shop_open {
                        if pressed {
                            match code {
                                KeyCode::Escape | KeyCode::KeyE => {
                                    self.game.shop_open = false;
                                }
                                KeyCode::ArrowUp => {
                                    self.shop_sel = self.shop_sel.saturating_sub(1);
                                }
                                KeyCode::ArrowDown => {
                                    self.shop_sel = (self.shop_sel + 1).min(4);
                                }
                                KeyCode::Enter => {
                                    let tracks = [
                                        torogao_succubus_core::UpgradeTrack::Heart,
                                        torogao_succubus_core::UpgradeTrack::Power,
                                        torogao_succubus_core::UpgradeTrack::Healing,
                                        torogao_succubus_core::UpgradeTrack::Boost,
                                    ];
                                    if self.shop_sel < 4 {
                                        self.game.buy_upgrade(tracks[self.shop_sel]);
                                    } else {
                                        self.game.process_amplify();
                                    }
                                }
                                _ => {}
                            }
                        }
                        return;
                    }
                    match code {
                        KeyCode::ArrowLeft | KeyCode::KeyA => self.keys.left = pressed,
                        KeyCode::ArrowRight | KeyCode::KeyD => self.keys.right = pressed,
                        KeyCode::ArrowDown | KeyCode::KeyS => self.keys.down = pressed,
                        KeyCode::ArrowUp | KeyCode::KeyW | KeyCode::Space => {
                            self.keys.jump = pressed
                        }
                        KeyCode::ShiftLeft | KeyCode::ShiftRight => self.keys.dash = pressed,
                        KeyCode::KeyJ => self.keys.attack = pressed,
                        KeyCode::KeyE => self.keys.extract = pressed,
                        KeyCode::KeyH => self.keys.heal = pressed,
                        KeyCode::KeyL => self.keys.skill = pressed,
                        KeyCode::Escape if pressed => {
                            event_loop.exit();
                        }
                        KeyCode::Enter => {
                            if pressed && self.autoplay.is_none() {
                                match self.game.screen {
                                    Screen::Title => self.game.start_run(),
                                    Screen::Dialogue => {
                                        self.game.advance_dialogue();
                                    }
                                    _ => {}
                                }
                            }
                        }
                        KeyCode::KeyK if pressed => {
                            self.game.weapon = self.game.weapon.next();
                            self.game.cues.push(Cue::Se("SE_AttackPod_Change"));
                        }
                        KeyCode::KeyF if pressed => {
                            self.cycle_skin();
                            self.game.cues.push(Cue::Se("SE_AttackPod_Bring"));
                        }
                        KeyCode::KeyR if pressed => {
                            self.r18_on = !self.r18_on;
                            self.game.settings.r18 = self.r18_on;
                            self.settings_dirty = true;
                        }
                        KeyCode::KeyT if pressed => {
                            // Cycle the recovered locales (C10):
                            // dialogue text, names, and the R18
                            // filter bucket follow the locale.
                            if let Some(k) = &self.keyed {
                                if !k.locales.is_empty() {
                                    let cur = k
                                        .locales
                                        .iter()
                                        .position(|l| *l == self.locale)
                                        .unwrap_or(0);
                                    self.locale = k.locales[(cur + 1) % k.locales.len()].clone();
                                    println!("LOCALE {}", self.locale);
                                }
                            }
                        }
                        KeyCode::KeyO if pressed => {
                            self.settings_open = true;
                        }
                        KeyCode::F5 if pressed => {
                            let _ = self.game.save(0);
                        }
                        KeyCode::F9 if pressed => {
                            let _ = self.game.load(0);
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.render();
                if let (Some(surface), Some(window)) = (&mut self.surface, &self.window) {
                    let _ =
                        surface.resize(NonZeroU32::new(W).unwrap(), NonZeroU32::new(H).unwrap());
                    if let Ok(mut buffer) = surface.buffer_mut() {
                        buffer.copy_from_slice(&self.fb.buf);
                        let _ = buffer.present();
                    }
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.last_tick.elapsed() >= TICK {
            self.last_tick = Instant::now();
            self.frame += 1;
            self.anim_t += torogao_succubus::game::DT;
            if let Some(mut auto) = self.autoplay.take() {
                let seat_groups = self.seat.as_ref().map(|s| s.groups.clone());
                let texts = move |g: usize| -> Vec<String> {
                    match seat_groups.as_ref().and_then(|gs| gs.get(g).cloned()) {
                        Some(t) => t,
                        None => fallback_texts(g),
                    }
                };
                auto.step(&mut self.game, &texts);
                if auto.beat != self.last_beat {
                    self.last_beat = auto.beat;
                    if let Some(p) = &self.beat_file {
                        let _ = std::fs::write(p, format!("{:?}\n", auto.beat));
                    }
                    for line in &auto.log {
                        println!("{line}");
                    }
                }
                if auto.beat == Beat::Done || auto.beat == Beat::Failed {
                    self.done_ticks += 1;
                    if self.done_ticks > 150 {
                        event_loop.exit();
                    }
                }
                self.autoplay = Some(auto);
            } else if !self.settings_open {
                // Service the sim's dialogue request exactly
                // as autoplay does (seat texts when loaded,
                // translated into the current locale through
                // the keyed tables, estate fallback otherwise).
                if let Some(g) = self.game.dialogue_request.take() {
                    let texts = self.texts_for(g);
                    self.game.open_dialogue(g, texts);
                }
                if self.game.screen == Screen::Stage {
                    let mut input = self.keys;
                    // Auto-shoot off: attack fires on the
                    // press edge only (recovered preference).
                    if !self.game.settings.auto_shoot && self.prev_attack {
                        input.attack = false;
                    }
                    self.prev_attack = self.keys.attack;
                    self.game.step(input);
                }
            }
            // Locale fix-up: a dialogue autoplay opened with
            // seat texts gets the locale translation applied.
            if self.keyed.is_some() && self.game.screen == Screen::Dialogue {
                let g = self.game.dialogue.as_ref().map(|d| d.group_index);
                if let Some(g) = g {
                    let translated = self.texts_for(g);
                    if let Some(d) = &mut self.game.dialogue {
                        if d.texts != translated {
                            d.texts = translated;
                        }
                    }
                }
            }
            let settings = self.game.settings.clone();
            self.audio.drain(&mut self.game.cues, &settings);
            if self.settings_dirty && !self.settings_open {
                self.persist_settings();
            }
            // FPS target pacing: the sim is fixed-step 60 Hz;
            // a 30 FPS target presents every other tick
            // (higher targets present at the sim's rate).
            let present = match settings.fps_target {
                0..=30 => self.frame % 2 == 0,
                _ => true,
            };
            if present {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + TICK));
    }
}

fn run() {
    let seat = std::env::var("SUCCUBUS_SETTINGS_JSON")
        .ok()
        .and_then(|p| load_seat_texts(&p));
    let locale = std::env::var("SUCCUBUS_LOCALE")
        .map(|l| {
            // The keyed tables' ids are lowercase BCP-47-ish.
            let l = l.to_lowercase();
            if l == "zh-tw" || l == "zh-hant" {
                "zh-tw".to_string()
            } else {
                l
            }
        })
        .unwrap_or_else(|_| {
            if seat.is_some() {
                "zh-tw".to_string()
            } else {
                "en".to_string()
            }
        });
    let mut game = Game::new();
    let mut settings_path = None;
    if let Ok(dir) = std::env::var("SUCCUBUS_SAVE_DIR") {
        let dir = PathBuf::from(dir);
        // Settings (C10): the estate text analogue persists
        // beside the saves and loads at startup.
        let sp = dir.join("settings.txt");
        if let Ok(raw) = std::fs::read_to_string(&sp) {
            if let Ok(st) = Settings::parse(&raw) {
                game.settings = st;
            }
        }
        settings_path = Some(sp);
        game.save_dir = Some(dir);
    }
    let keyed = std::env::var("SUCCUBUS_TEXT_DIR")
        .ok()
        .and_then(|d| load_keyed_texts(&d));
    // DLC registry: the estate demo registration. The shipped
    // key value stays in the seat (RECORD #250); the demo key
    // here is the form's shape with the holding's year digits,
    // exactly as the prior build's demo registered it.
    let mut dlc_unlocked = Vec::new();
    if let Ok(key) = std::env::var("SUCCUBUS_DLC_KEY") {
        let mut reg = DlcRegistry::new();
        reg.register(
            "DeluxeWeaponAppearancePack",
            "DELUXE-WEAPON-2026",
            &["Player_AttackPod_Dark", "Player_AttackPod_Light"],
        );
        if let Ok(skins) = reg.verify("DeluxeWeaponAppearancePack", &key) {
            dlc_unlocked = skins;
        }
    }
    let autoplay = if std::env::var("SUCCUBUS_AUTOPLAY").is_ok() {
        Some(Autoplay::new())
    } else {
        None
    };
    let audio = AudioEngine::new(std::env::var("SUCCUBUS_AUDIO_DIR").ok().map(PathBuf::from));
    let r18_on = std::env::var("SUCCUBUS_R18").is_ok() || game.settings.r18;
    let app = App {
        window: None,
        surface: None,
        fb: Fb::new(),
        text: Text::load(),
        game,
        keys: Input::default(),
        autoplay,
        audio,
        seat,
        keyed,
        spine: SpineCache::new(),
        r18_on,
        locale,
        beat_file: std::env::var("SUCCUBUS_BEAT_FILE").ok().map(PathBuf::from),
        last_beat: Beat::Title,
        done_ticks: 0,
        last_tick: Instant::now(),
        frame: 0,
        dlc_unlocked,
        anim_t: 0.0,
        settings_open: false,
        settings_sel: 0,
        shop_sel: 0,
        prev_attack: false,
        settings_path,
        settings_dirty: false,
    };
    let event_loop = build_event_loop();
    let mut app = app;
    event_loop.run_app(&mut app).expect("run");
}

/// Event-loop construction. Desktop is exactly the stock
/// `EventLoop::new()`. Android (the torogao-succubus-android
/// shell crate's port) must hand winit the `AndroidApp` the
/// android-activity runtime gave `android_main`; the shell
/// stashes it in `SUCCUBUS_ANDROID_APP` and enters through
/// `android_run`. Both Android items are cfg-gated out of
/// every desktop build.
#[cfg(not(target_os = "android"))]
fn build_event_loop() -> EventLoop<()> {
    EventLoop::new().expect("event loop")
}

#[cfg(target_os = "android")]
fn build_event_loop() -> EventLoop<()> {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let app = SUCCUBUS_ANDROID_APP
        .lock()
        .expect("android app slot poisoned")
        .take()
        .expect("android_main did not stash an AndroidApp");
    EventLoop::builder()
        .with_android_app(app)
        .build()
        .expect("event loop")
}

/// The AndroidApp slot the hosting shell crate fills before
/// calling `android_run` (see build_event_loop).
#[cfg(target_os = "android")]
pub static SUCCUBUS_ANDROID_APP: std::sync::Mutex<
    Option<winit::platform::android::activity::AndroidApp>,
> = std::sync::Mutex::new(None);

/// Entry for the Android shell crate: identical to `main`
/// minus the process exit (the activity owns the process).
#[cfg(target_os = "android")]
pub fn android_run() {
    run()
}

#[cfg(not(target_os = "android"))]
fn main() {
    run()
}

#[cfg(test)]
mod font_chain_tests {
    use super::*;

    /// The line whose U+71D9 rendered as a box in the \u{a7}9
    /// playthrough (group-13 defeat dialogue, frame
    /// cmd436-17): the seat texts' line of record, first
    /// visual line only (the draw path stops at the newline).
    const SEAT_LINE: &str = "\u{7378}\u{4eba}\u{5011}\u{56e0}\u{50ac}\u{6deb}\u{9b54}\u{529b}\u{5168}\u{8eab}\u{767c}\u{71d9}\u{ff0c}";

    #[test]
    fn font_chain_covers_the_seat_gap_glyphs() {
        let text = Text::load();
        if text.fonts.is_empty() {
            return; // no candidate font files on this machine
        }
        // zh-TW characters the primary JP face lacks (the
        // first is the \u{a7}9(e) glyph itself).
        for ch in "\u{71d9}\u{8aaa}\u{59b3}\u{55ce}\u{5167}\u{6b72}\u{8c93}\u{5e6b}\u{503c}\u{7d55}\u{8fa6}\u{69a8}\u{555f}"
            .chars()
        {
            assert!(
                text.font_for(ch).glyph_id(ch).0 != 0,
                "no font in the chain covers U+{:04X}",
                ch as u32
            );
        }
        // The dialogue advance prompt and the dialogue heart.
        for ch in ['\u{25b8}', '\u{2665}'] {
            assert!(
                text.font_for(ch).glyph_id(ch).0 != 0,
                "no font in the chain covers U+{:04X}",
                ch as u32
            );
        }
    }

    /// Renders SEAT_LINE twice through the real draw path:
    /// once with the primary font alone (the pre-cure seat
    /// behaviour) and once with the full chain. The two
    /// renders must differ exactly at the U+71D9 cell, where
    /// the single-font render carries the same .notdef box
    /// as a character no font covers. When
    /// SUCCUBUS_FONT_FRAME_OUT names a path, the pair is
    /// also written there as a PPM frame artefact.
    #[test]
    fn font_chain_renders_the_seat_line() {
        let text = Text::load();
        if text.fonts.is_empty() {
            return;
        }
        let single = Text {
            fonts: vec![text.fonts[0].clone()],
        };
        let bg = rgb(16, 16, 24);
        let ink = rgb(232, 232, 240);
        let size = 28.0f32;
        let prefix = "\u{7378}\u{4eba}\u{5011}\u{56e0}\u{50ac}\u{6deb}\u{9b54}\u{529b}\u{5168}\u{8eab}\u{767c}";
        let cell_x = 40 + text.width(size, prefix);
        let cell_w = text.width(size, "\u{71d9}");

        let render = |t: &Text, s: &str| {
            let mut fb = Fb::new();
            fb.clear(bg);
            t.draw(&mut fb, 40, 60, size, ink, s);
            fb
        };
        let before = render(&single, SEAT_LINE);
        let after = render(&text, SEAT_LINE);
        let boxed = render(&single, &SEAT_LINE.replace('\u{71d9}', "\u{10ffff}"));
        let cell = |fb: &Fb| -> Vec<u32> {
            let mut out = Vec::new();
            for y in 30..100 {
                for x in cell_x..cell_x + cell_w {
                    out.push(fb.buf[(y * W as i32 + x) as usize]);
                }
            }
            out
        };
        assert_eq!(
            cell(&before),
            cell(&boxed),
            "pre-cure render must show the bare .notdef box at the gap cell"
        );
        assert_ne!(
            cell(&after),
            cell(&before),
            "cured render must draw the glyph, not the box"
        );

        if let Ok(path) = std::env::var("SUCCUBUS_FONT_FRAME_OUT") {
            let mut pair = Fb::new();
            pair.clear(bg);
            single.draw(&mut pair, 40, 60, size, ink, SEAT_LINE);
            text.draw(&mut pair, 40, 130, size, ink, SEAT_LINE);
            let (cw, chh) = (760u32, 190u32);
            let mut ppm = format!("P6\n{cw} {chh}\n255\n").into_bytes();
            for y in 0..chh {
                for x in 0..cw {
                    let p = pair.buf[(y * W + x) as usize];
                    ppm.push((p >> 16) as u8);
                    ppm.push((p >> 8) as u8);
                    ppm.push(p as u8);
                }
            }
            std::fs::write(&path, ppm).expect("write frame artefact");
        }
    }
}
