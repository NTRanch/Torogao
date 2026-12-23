//! lanhua-android — the leg-4 Android play-gate shell.
//!
//! Hosts the `lanhua-app` Shell under `android.app.NativeActivity`
//! (winit android-native-activity + softbuffer, the workspace's
//! torogao-coin-android route) and drives the SAME deterministic
//! scripted session as the Linux play gate (the session text is
//! embedded verbatim). Game data (lanhua.bundle + lanhua.assets)
//! is staged into the app's internal files dir by the run script
//! before launch (verification staging; the APK itself carries
//! only the native library). On completion the shell writes
//! route.jsonl, the session shots, the LHSV save, and a DONE
//! marker into the files dir, and logs phase markers to logcat
//! under the `lanhua_android` tag.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use lanhua_app::script::{Step, parse as parse_script};
use lanhua_app::shell::{Shell, ShellConfig, VIEW_H, VIEW_W};
use lanhua_present::Framebuffer;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// The leg-4 proof session, byte-identical to the Linux gate's
/// session script (primo leg-4 seat, session2/session.txt):
/// title -> New Game -> mob code-101 message -> REAL door via
/// Map000 ev74 -> Map263 -> REAL door via Map263 ev1 -> Map266
/// -> save -> load -> quit. No warp steps.
const SESSION: &str = "\
shot title\n\
wait 20\n\
key confirm\n\
wait 10\n\
shot start\n\
key right\nkey right\nkey right\nkey right\nkey right\nkey right\nkey right\nkey right\n\
key down\nkey down\nkey down\nkey down\nkey down\nkey down\nkey down\nkey down\n\
key confirm\n\
wait 10\n\
shot message\n\
key confirm\n\
key left\nkey left\n\
key down\nkey down\nkey down\n\
key confirm\n\
wait 10\n\
shot map263\n\
key up\nkey up\nkey up\nkey up\nkey up\nkey up\nkey up\nkey up\nkey up\nkey up\n\
key up\nkey up\nkey up\nkey up\nkey up\nkey up\nkey up\nkey up\nkey up\n\
key right\nkey right\nkey right\n\
key confirm\n\
wait 10\n\
shot map266\n\
save\n\
key left\n\
load\n\
wait 10\n\
shot loaded\n\
quit\n";

struct App {
    shell: Shell,
    data_dir: PathBuf,
    steps: Vec<Step>,
    step_idx: usize,
    wait_left: u64,
    script_done: bool,
    pending_shot: Option<String>,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fb: Framebuffer,
    finished_written: bool,
}

impl App {
    fn tick(&mut self) {
        self.shell.tick += 1;
        if self.wait_left > 0 {
            self.wait_left -= 1;
        } else {
            loop {
                match self.steps.get(self.step_idx) {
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
        self.shell.render(&mut self.fb);
        if let Some(surface) = &mut self.surface {
            if let Ok(mut buffer) = surface.buffer_mut() {
                buffer.copy_from_slice(self.fb.as_slice());
                let _ = buffer.present();
            }
        }
        if let Some(name) = self.pending_shot.take() {
            let dir = self.data_dir.join("shots");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(format!("{name}.png"));
            if let Err(e) = save_png(&self.fb, &path) {
                log::error!("LANHUA-GATE shot {name}: {e}");
            }
        }
    }

    fn finished(&self) -> bool {
        self.shell.quit || self.script_done
    }

    fn write_outputs(&mut self) {
        if self.finished_written {
            return;
        }
        self.finished_written = true;
        let route = self.data_dir.join("route.jsonl");
        let _ = std::fs::write(&route, self.shell.log_text());
        let _ = std::fs::write(self.data_dir.join("DONE"), "done\n");
        log::info!(
            "LANHUA-GATE session-done ticks={} route={}",
            self.shell.tick,
            route.display()
        );
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let window = Rc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_title("藍華絢濫 — lanhua verification build")
                            .with_inner_size(winit::dpi::LogicalSize::new(VIEW_W, VIEW_H)),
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

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let WindowEvent::CloseRequested = event {
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        std::thread::sleep(Duration::from_millis(2));
        self.tick();
        if self.finished() {
            self.write_outputs();
            event_loop.exit();
        }
    }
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

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(android_app: android_activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("lanhua_android"),
    );
    log::info!("LANHUA-GATE android_main entered");
    let data_dir = android_app
        .internal_data_path()
        .expect("internal data path");
    // winit's Android backend must be bound to this AndroidApp
    // before the event loop is built.
    let mut builder = winit::event_loop::EventLoop::builder();
    winit::platform::android::EventLoopBuilderExtAndroid::with_android_app(
        &mut builder,
        android_app,
    );
    let event_loop = builder.build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let bundle = data_dir.join("lanhua.bundle");
    let assets = data_dir.join("lanhua.assets");
    if !bundle.exists() || !assets.exists() {
        log::error!(
            "LANHUA-GATE data-missing bundle={} assets={}",
            bundle.exists(),
            assets.exists()
        );
        return;
    }
    log::info!("LANHUA-GATE data-ready dir={}", data_dir.display());
    let shell = match Shell::new(ShellConfig {
        bundle,
        assets,
        save_path: data_dir.join("save.lhsv"),
        debug: false,
    }) {
        Ok(s) => s,
        Err(e) => {
            log::error!("LANHUA-GATE shell-new-failed: {e}");
            return;
        }
    };
    let steps = parse_script(SESSION).expect("embedded session parses");
    let mut app = App {
        shell,
        data_dir,
        steps,
        step_idx: 0,
        wait_left: 0,
        script_done: false,
        pending_shot: None,
        window: None,
        surface: None,
        fb: Framebuffer::new(VIEW_W, VIEW_H),
        finished_written: false,
    };
    log::info!("LANHUA-GATE session-start");
    event_loop.run_app(&mut app).expect("run app");
    log::info!("LANHUA-GATE event-loop-exited");
}

/// Host-side anchor so the crate also builds as a cdylib on the
/// desktop (the workspace check stays green); the Android entry
/// is `android_main` above.
#[cfg(not(target_os = "android"))]
#[unsafe(no_mangle)]
pub extern "C" fn lanhua_android_host_anchor() {}
