//! succubus-play: the windowed player for the Succubus
//! Successor clean-room build.
//!
//! Renderer route (the estate's proven 2D route, per the
//! Maji_Iki player): winit 0.30 + softbuffer CPU framebuffer +
//! ab_glyph text. No GPU: identical behaviour on a desktop and
//! under the isolated Xvfb display the play gate captures.
//! Art is estate-authored pixel drawing driven by the game
//! state (the extracted Sprite/AnimationClip data is census-
//! level in the seat; frames are not copied into the build —
//! the reference→freeze law of record). Audio is modelled,
//! never sounded (residual R3).
//!
//! Input: ←/→ or A/D move · ↑/W/Space jump · Shift dash ·
//! J attack · K cycle weapon family · E extract / interact ·
//! Enter start / advance dialogue · F cycle unlocked skin ·
//! R toggle the R18 filter · S save · L load · Esc quit.
//!
//! Env: SUCCUBUS_AUTOPLAY=1 (scripted playthrough driver),
//! SUCCUBUS_BEAT_FILE (current beat written here on change),
//! SUCCUBUS_SETTINGS_JSON (the seat's recovered
//! setting-values.json; when set, dialogue shows the recovered
//! text from the seat at runtime — no verbatim text is carried
//! in the build), SUCCUBUS_SAVE_DIR, SUCCUBUS_LOCALE,
//! SUCCUBUS_R18=1, SUCCUBUS_DLC_KEY (verified against the DLC
//! registry; unlocks the Deluxe pack skins).

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ab_glyph::{Font, FontRef, Glyph, PxScale, point};
use torogao_succubus::autoplay::{Autoplay, Beat};
use torogao_succubus::fallback_texts;
use torogao_succubus::game::{Game, Input, Screen};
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
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

struct Text {
    font: Option<FontRef<'static>>,
}

impl Text {
    fn load() -> Text {
        let candidates = [
            "/usr/share/fonts/TTF/IBMPlexSansJP-Regular.ttf",
            "/usr/share/fonts/TTF/IBMPlexSansJP-Medium.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ];
        for p in candidates {
            if let Ok(bytes) = std::fs::read(p) {
                let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                if let Ok(f) = FontRef::try_from_slice(leaked) {
                    return Text { font: Some(f) };
                }
            }
        }
        Text { font: None }
    }
    fn draw(&self, fb: &mut Fb, x: i32, y: i32, size: f32, color: u32, s: &str) {
        let Some(font) = &self.font else { return };
        let scale = PxScale::from(size);
        let mut cx = x as f32;
        for ch in s.chars() {
            if ch == '\n' {
                break;
            }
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
        let Some(font) = &self.font else {
            return s.chars().count() as i32 * (size as i32 / 2);
        };
        s.chars()
            .map(|ch| {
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
    seat: Option<SeatTexts>,
    r18_on: bool,
    locale: String,
    beat_file: Option<PathBuf>,
    last_beat: Beat,
    done_ticks: u32,
    last_tick: Instant,
    frame: u64,
    dlc_unlocked: Vec<String>,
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
                let hint = "ENTER: start   ·   silent build (audio residual R3)";
                let hw = text.width(24.0, hint);
                text.draw(fb, (W as i32 - hw) / 2, 430, 24.0, rgb(170, 160, 200), hint);
            }
            Screen::Done => {
                let g = &self.game;
                fb.clear(rgb(16, 32, 24));
                let t = "PLAYTHROUGH COMPLETE";
                let tw = text.width(52.0, t);
                text.draw(fb, (W as i32 - tw) / 2, 240, 52.0, rgb(190, 255, 210), t);
                let s = format!(
                    "extracts {} · achievements {} · save/reload verified",
                    g.state.total_extracts,
                    g.state.achievements.len()
                );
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
    }

    fn render_stage(&mut self) {
        let g = &self.game;
        // Take an owned snapshot of the few fields the HUD
        // needs so the text draws can borrow self freely.
        let (area_name, area_idx, total, nach, weapon, skin_id, hp) = (
            g.area_name(),
            g.area_index(),
            g.state.total_extracts,
            g.state.achievements.len(),
            g.weapon,
            g.skin_id,
            g.hp,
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
        // Enemies.
        for e in &g.enemies {
            let sx = (e.x - cam) as i32;
            if sx < -60 || sx > W as i32 + 60 {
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
            if e.state == torogao_succubus::game::EnemyState::Extracted {
                continue;
            }
            draw_figure(
                fb,
                sx,
                600,
                col,
                e.state != torogao_succubus::game::EnemyState::Active,
            );
            if e.state == torogao_succubus::game::EnemyState::Charmed {
                text.draw(fb, sx - 6, 492, 26.0, rgb(255, 120, 180), "♥");
            }
            // HP bar.
            let wpx = ((e.hp.max(0) as f32 / 24.0) * 44.0).min(44.0) as i32;
            fb.rect(sx - 22, 516, 44, 5, rgb(60, 20, 20));
            fb.rect(sx - 22, 516, wpx, 5, rgb(230, 80, 80));
        }
        // Projectiles.
        for p in &g.projectiles {
            let sx = (p.0 - cam) as i32;
            fb.rect(sx - 4, p.1 as i32 - 4, 8, 8, rgb(255, 230, 140));
        }
        // Player (estate pixel figure: violet dress, horns,
        // walk-cycle leg offset).
        let px = (g.player_x - cam) as i32;
        let py = g.player_y as i32;
        let leg = if g.vx != 0.0 {
            ((self.frame / 8) % 2) as i32 * 4 - 2
        } else {
            0
        };
        draw_player(fb, px, py, leg);
        // HUD.
        fb.rect(0, 0, W as i32, 54, rgb(12, 10, 20));
        let hud = format!(
            "{} · HP {} · {} · skin {} · extracts {} · achievements {} · R18 {}",
            area_name,
            hp,
            weapon.name(),
            WEAPON_SKINS[skin_id as usize].replace("Player_AttackPod_", ""),
            total,
            nach,
            if self.r18_on { "ON" } else { "off" }
        );
        text.draw(fb, 18, 38, 26.0, rgb(240, 235, 255), &hud);
        let _ = area_name;
    }

    fn render_dialogue(&mut self) {
        let seat_names = self.seat.as_ref().map(|s| &s.names);
        let r18_on = self.r18_on;
        let locale = self.locale.clone();
        let text = &self.text;
        let Some(d) = &self.game.dialogue else {
            return;
        };
        let wire = d.wire();
        let (speaker_label, emote_label) = match wire {
            Some(w) => {
                let sp = w.speakers[0];
                let name = seat_names
                    .and_then(|n| n.get(&sp).cloned())
                    .unwrap_or_else(|| format!("CHAR#{sp}"));
                let emote = torogao_succubus_core::CHARACTER_ACTIONS
                    .get(w.emote0 as usize)
                    .copied()
                    .unwrap_or("Null");
                (name, emote.to_string())
            }
            None => ("".to_string(), "".to_string()),
        };
        let raw = d.text().to_string();
        let shown = if r18_on {
            recovered_r18_filter(true).apply(&raw, &locale)
        } else {
            raw
        };
        let fb = &mut self.fb;
        fb.rect(40, 500, W as i32 - 80, 180, rgb(14, 12, 24));
        fb.rect(40, 500, W as i32 - 80, 3, rgb(200, 160, 220));
        let head = format!("{speaker_label} · {emote_label}");
        text.draw(fb, 64, 540, 26.0, rgb(255, 200, 230), &head);
        let lines = wrap(text, &shown, 30.0, W as i32 - 140, 3);
        for (i, line) in lines.iter().enumerate() {
            text.draw(fb, 64, 586 + i as i32 * 38, 30.0, rgb(245, 242, 255), line);
        }
        text.draw(fb, W as i32 - 220, 664, 20.0, rgb(160, 150, 190), "ENTER ▸");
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
                    match code {
                        KeyCode::ArrowLeft | KeyCode::KeyA => self.keys.left = pressed,
                        KeyCode::ArrowRight | KeyCode::KeyD => self.keys.right = pressed,
                        KeyCode::ArrowUp | KeyCode::KeyW | KeyCode::Space => {
                            self.keys.jump = pressed
                        }
                        KeyCode::ShiftLeft | KeyCode::ShiftRight => self.keys.dash = pressed,
                        KeyCode::KeyJ => self.keys.attack = pressed,
                        KeyCode::KeyE => self.keys.extract = pressed,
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
                        }
                        KeyCode::KeyF if pressed => {
                            self.cycle_skin();
                        }
                        KeyCode::KeyR if pressed => {
                            self.r18_on = !self.r18_on;
                        }
                        KeyCode::KeyS if pressed => {
                            let _ = self.game.save(0);
                        }
                        KeyCode::KeyL if pressed => {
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
            } else if self.game.screen == Screen::Stage {
                let input = self.keys;
                self.game.step(input);
            }
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + TICK));
    }
}

fn main() {
    let seat = std::env::var("SUCCUBUS_SETTINGS_JSON")
        .ok()
        .and_then(|p| load_seat_texts(&p));
    let locale = std::env::var("SUCCUBUS_LOCALE").unwrap_or_else(|_| {
        if seat.is_some() {
            "zh-TW".to_string()
        } else {
            "en".to_string()
        }
    });
    let mut game = Game::new();
    if let Ok(dir) = std::env::var("SUCCUBUS_SAVE_DIR") {
        game.save_dir = Some(PathBuf::from(dir));
    }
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
    let app = App {
        window: None,
        surface: None,
        fb: Fb::new(),
        text: Text::load(),
        game,
        keys: Input::default(),
        autoplay,
        seat,
        r18_on: std::env::var("SUCCUBUS_R18").is_ok(),
        locale,
        beat_file: std::env::var("SUCCUBUS_BEAT_FILE").ok().map(PathBuf::from),
        last_beat: Beat::Title,
        done_ticks: 0,
        last_tick: Instant::now(),
        frame: 0,
        dlc_unlocked,
    };
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = app;
    event_loop.run_app(&mut app).expect("run");
}
