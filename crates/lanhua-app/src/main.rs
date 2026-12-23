//! lanhua-play — the playable shell binary.
//!
//! Interactive: keyboard play (arrows/WASD move, Enter/Z confirm,
//! Esc/X back, F5 save, F9 load, F10 debug overlay).
//!
//! Scripted (`--script FILE`): deterministic headless sessions —
//! the script drives the same `Shell::press` surface a player
//! uses, ticks are logical (nothing reads the wall clock), shots
//! and frames are captured as PNG, and the route log is written
//! at exit. This is the leg-3 proof route; it runs under an
//! isolated Xvfb, never the Owner's session.
//!
//! The winit driving follows the torogao house pattern (the Maji
//! shell): an `ApplicationHandler` whose `about_to_wait` advances
//! the world one logical tick per call under `ControlFlow::Poll`.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use lanhua_app::script::{Step, parse as parse_script};
use lanhua_app::shell::{Key, Shell, ShellConfig, VIEW_H, VIEW_W};
use lanhua_present::Framebuffer;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

struct Args {
    bundle: PathBuf,
    assets: PathBuf,
    save: PathBuf,
    script: Option<PathBuf>,
    log: Option<PathBuf>,
    shots: Option<PathBuf>,
    frames: Option<PathBuf>,
    debug: bool,
    max_ticks: u64,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        bundle: PathBuf::new(),
        assets: PathBuf::new(),
        save: PathBuf::from("lanhua-save.lhsv"),
        script: None,
        log: None,
        shots: None,
        frames: None,
        debug: false,
        max_ticks: 200_000,
    };
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < raw.len() {
        let take = |i: &mut usize| -> Result<PathBuf, String> {
            *i += 1;
            raw.get(*i)
                .map(PathBuf::from)
                .ok_or_else(|| "missing value".to_string())
        };
        match raw[i].as_str() {
            "--bundle" => args.bundle = take(&mut i)?,
            "--assets" => args.assets = take(&mut i)?,
            "--save" => args.save = take(&mut i)?,
            "--script" => args.script = Some(take(&mut i)?),
            "--log" => args.log = Some(take(&mut i)?),
            "--shots" => args.shots = Some(take(&mut i)?),
            "--frames" => args.frames = Some(take(&mut i)?),
            "--debug" => args.debug = true,
            "--max-ticks" => {
                i += 1;
                args.max_ticks = raw
                    .get(i)
                    .and_then(|s| s.parse().ok())
                    .ok_or("--max-ticks needs a number")?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
        i += 1;
    }
    if args.bundle.as_os_str().is_empty() || args.assets.as_os_str().is_empty() {
        return Err("--bundle and --assets are required".to_string());
    }
    Ok(args)
}

fn map_key(code: KeyCode) -> Option<Key> {
    Some(match code {
        KeyCode::ArrowUp | KeyCode::KeyW => Key::Up,
        KeyCode::ArrowDown | KeyCode::KeyS => Key::Down,
        KeyCode::ArrowLeft | KeyCode::KeyA => Key::Left,
        KeyCode::ArrowRight | KeyCode::KeyD => Key::Right,
        KeyCode::Enter | KeyCode::KeyZ => Key::Confirm,
        KeyCode::Escape | KeyCode::KeyX => Key::Cancel,
        KeyCode::F5 => Key::Save,
        KeyCode::F9 => Key::Load,
        KeyCode::F10 => Key::Debug,
        _ => return None,
    })
}

fn save_png(fb: &Framebuffer, path: &std::path::Path) -> std::io::Result<()> {
    let img = image::ImageBuffer::from_fn(fb.width, fb.height, |x, y| {
        let v = fb.as_slice()[(y * fb.width + x) as usize];
        image::Rgba([
            ((v >> 16) & 0xff) as u8,
            ((v >> 8) & 0xff) as u8,
            (v & 0xff) as u8,
            255,
        ])
    });
    img.save(path).map_err(std::io::Error::other)
}

struct App {
    shell: Shell,
    log_path: Option<PathBuf>,
    shots: Option<PathBuf>,
    frames: Option<PathBuf>,
    max_ticks: u64,
    steps: Option<Vec<Step>>,
    step_idx: usize,
    wait_left: u64,
    script_done: bool,
    pending_shot: Option<String>,
    keys: Vec<Key>,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fb: Framebuffer,
}

impl App {
    /// One logical tick: advance the script (or drain live keys),
    /// render, present, capture. Nothing here reads the wall clock.
    fn tick(&mut self) {
        self.shell.tick += 1;
        if let Some(steps) = &self.steps {
            if self.wait_left > 0 {
                self.wait_left -= 1;
            } else {
                loop {
                    match steps.get(self.step_idx) {
                        None => {
                            self.script_done = true;
                            break;
                        }
                        Some(Step::Wait(n)) => {
                            self.step_idx += 1;
                            self.wait_left = *n;
                            break;
                        }
                        Some(Step::Shot(name)) => {
                            // A shot ends the tick: the frame must
                            // render (and be captured) before any
                            // further step mutates state.
                            self.step_idx += 1;
                            self.pending_shot = Some(name.clone());
                            break;
                        }
                        Some(step) => {
                            self.step_idx += 1;
                            match step {
                                Step::Key(k) => self.shell.press(*k),
                                Step::Warp(m, x, y) => self.shell.warp(*m, *x, *y),
                                Step::Choose(idx) => self.shell.queue_answer(*idx),
                                Step::Save => self.shell.save_game(),
                                Step::Load => self.shell.load_game(),
                                Step::Quit => self.shell.quit = true,
                                Step::Wait(_) | Step::Shot(_) => unreachable!(),
                            }
                        }
                    }
                }
            }
        } else {
            for k in std::mem::take(&mut self.keys) {
                self.shell.press(k);
            }
        }

        self.shell.render(&mut self.fb);
        if let Some(surface) = &mut self.surface {
            if let Ok(mut buffer) = surface.buffer_mut() {
                buffer.copy_from_slice(self.fb.as_slice());
                let _ = buffer.present();
            }
        }
        if let (Some(name), Some(dir)) = (&self.pending_shot, &self.shots) {
            let path = dir.join(format!("{name}.png"));
            if let Err(e) = save_png(&self.fb, &path) {
                eprintln!("shot {name}: {e}");
            }
            self.pending_shot = None;
        }
        if let Some(dir) = &self.frames {
            if self.shell.tick % 5 == 0 {
                let path = dir.join(format!("f{:05}.png", self.shell.tick));
                let _ = save_png(&self.fb, &path);
            }
        }
    }

    fn finished(&self) -> bool {
        self.shell.quit || self.script_done || self.shell.tick >= self.max_ticks
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let window = Rc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_title("藍華絢濫 — lanhua clean-room shell")
                            .with_inner_size(LogicalSize::new(VIEW_W, VIEW_H)),
                    )
                    .expect("create window"),
            );
            let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
            let mut surface =
                softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
            let _ = surface.resize(
                NonZeroU32::new(VIEW_W).unwrap(),
                NonZeroU32::new(VIEW_H).unwrap(),
            );
            self.window = Some(window);
            self.surface = Some(surface);
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => {
                if let Some(k) = map_key(code) {
                    self.keys.push(k);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Pace presentation only; logical ticks are unaffected.
        std::thread::sleep(Duration::from_millis(2));
        self.tick();
        if self.finished() {
            event_loop.exit();
        }
    }
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("lanhua-play: {e}");
            std::process::exit(2);
        }
    };
    let steps: Option<Vec<Step>> = match &args.script {
        Some(path) => {
            let text = std::fs::read_to_string(path).expect("read script");
            Some(parse_script(&text).expect("parse script"))
        }
        None => None,
    };
    if let Some(dir) = &args.shots {
        std::fs::create_dir_all(dir).expect("shots dir");
    }
    if let Some(dir) = &args.frames {
        std::fs::create_dir_all(dir).expect("frames dir");
    }
    let shell = Shell::new(ShellConfig {
        bundle: args.bundle.clone(),
        assets: args.assets.clone(),
        save_path: args.save.clone(),
        debug: args.debug,
    })
    .unwrap_or_else(|e| {
        eprintln!("lanhua-play: {e}");
        std::process::exit(2);
    });

    let mut app = App {
        shell,
        log_path: args.log.clone(),
        shots: args.shots.clone(),
        frames: args.frames.clone(),
        max_ticks: args.max_ticks,
        steps,
        step_idx: 0,
        wait_left: 0,
        script_done: false,
        pending_shot: None,
        keys: Vec::new(),
        window: None,
        surface: None,
        fb: Framebuffer::new(VIEW_W, VIEW_H),
    };
    let event_loop = EventLoop::new().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut app).expect("run app");

    if let Some(path) = &app.log_path {
        let _ = std::fs::write(path, app.shell.log_text());
    }
    println!(
        "{}",
        serde_json::json!({
            "title": app.shell.title_text(),
            "ticks": app.shell.tick,
            "final_state_hash": app.shell.state_hash(),
            "log_lines": app.shell.log_text().lines().count(),
            "quit": app.shell.quit,
            "script_done": app.script_done,
        })
    );
}
