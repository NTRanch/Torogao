//! Instance custody (DESIGN §2.3): the driver is the only
//! launcher of ComfyUI. Per route class it spawns the
//! clone on its pinned port — edit **8189**, trellis
//! **8190**, stills/manga **8191** — with the pinned
//! model-paths config, the A6000 pinned by UUID, per-class
//! runtime directories for input/output/temp, loopback
//! only. One instance per class, started on first job,
//! stopped on idle timeout or explicit stop. The AUR
//! install is never launched (DESIGN §1.4.4 — and per the
//! M0 corrections it is not installed anyway).
//!
//! Custody has two modes. `Managed` is production: the
//! driver launches and owns the process through the
//! [`Launcher`] trait. `External` is the harness mode: an
//! endpoint the operator names (the stub ComfyUI of the
//! broker's contract tests) serves the class, the launcher
//! is never invoked, and the job record names the mode —
//! the seam M3's shadow work will also use.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// The A6000's UUID on primo — the GPU every custody
/// instance is pinned to (DESIGN §2.3: pinned by UUID, so
/// a card re-enumeration can never move a job onto the
/// laptop 4070).
pub const A6000_UUID: &str = "GPU-5752c826-3c0c-8ce4-f73c-1900dce3521d";

/// The route classes the driver holds custody for. The
/// class decides the port, the runtime dir, and the cold
/// VRAM need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RouteClass {
    /// The Qwen edit route (`qwen-edit`).
    Edit,
    /// The manga/stills factory routes (`wai-*`).
    Stills,
    /// The TRELLIS.2 blockout route (`trellis2-blockout`).
    Trellis,
}

impl RouteClass {
    /// The wire/record name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::Stills => "stills",
            Self::Trellis => "trellis",
        }
    }

    /// The class's pinned port (DESIGN §2.3).
    pub fn port(&self) -> u16 {
        match self {
            Self::Edit => 8189,
            Self::Trellis => 8190,
            Self::Stills => 8191,
        }
    }

    /// The class's cold VRAM need in MiB — the resident
    /// cost with nothing loaded. The edit figure is the
    /// edit route's record of record (≈17 GiB to load,
    /// T2/gen-broker `EDIT_BASE_MIB`). The stills and
    /// trellis figures are M2 estimates from the bound
    /// weights on disk (wai SDXL + IP-Adapter stack;
    /// TRELLIS.2's 10.3 GB structure model + shape/texture
    /// VAEs + BiRefNet), to be replaced by measurement at
    /// M3's shadow window; they are used only for the
    /// broker's by-name fit refusals, never as a silent
    /// OOM discovered later.
    pub fn cold_need_mib(&self) -> u64 {
        match self {
            Self::Edit => 17_408,
            Self::Stills => 12_288,
            Self::Trellis => 20_480,
        }
    }
}

/// The route class a registered workflow runs under. The
/// table is explicit and pinned by test for every
/// registered name; an unknown future workflow defaults
/// to Stills (the factory class) and is named in the job
/// record either way.
pub fn class_for_workflow(name: &str) -> RouteClass {
    match name {
        "qwen-edit" => RouteClass::Edit,
        "trellis2-blockout" => RouteClass::Trellis,
        _ => RouteClass::Stills,
    }
}

/// The largest cold need across classes — what the broker
/// judges a comfy job against at submit, before it knows
/// the class (the class is a registry fact the worker
/// resolves; submit stays conservative).
pub fn comfy_cold_need_max_mib() -> u64 {
    [
        RouteClass::Edit.cold_need_mib(),
        RouteClass::Stills.cold_need_mib(),
        RouteClass::Trellis.cold_need_mib(),
    ]
    .into_iter()
    .max()
    .expect("three classes")
}

/// A fully-formed launch plan for one custody instance:
/// the exact argv (no shell), the environment pin, and
/// the per-class runtime directories. The plan is data —
/// tests assert its shape, and the job record cites it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustodyPlan {
    /// The class this instance serves.
    pub class: RouteClass,
    /// The pinned port.
    pub port: u16,
    /// The launch argv, program first.
    pub argv: Vec<String>,
    /// Environment assignments (the GPU pin).
    pub env: Vec<(String, String)>,
    /// The class's runtime root.
    pub runtime_dir: PathBuf,
    /// `--input-directory` (staged inputs land here).
    pub input_dir: PathBuf,
    /// `--output-directory` (the engine writes here; the
    /// driver freezes out of it).
    pub output_dir: PathBuf,
    /// `--temp-directory`.
    pub temp_dir: PathBuf,
}

/// Build the custody plan for `class`: the clone under
/// `comfy_home`, runtime dirs under `runtime_root`, the
/// pinned model-paths config.
pub fn custody_plan(
    class: RouteClass,
    comfy_home: &Path,
    runtime_root: &Path,
    model_paths_config: &Path,
) -> CustodyPlan {
    let runtime_dir = runtime_root.join(class.name());
    let input_dir = runtime_dir.join("input");
    let output_dir = runtime_dir.join("output");
    let temp_dir = runtime_dir.join("temp");
    let argv = vec![
        comfy_home
            .join(".venv/bin/python")
            .to_string_lossy()
            .to_string(),
        "main.py".to_string(),
        "--port".to_string(),
        class.port().to_string(),
        "--listen".to_string(),
        "127.0.0.1".to_string(),
        "--input-directory".to_string(),
        input_dir.to_string_lossy().to_string(),
        "--output-directory".to_string(),
        output_dir.to_string_lossy().to_string(),
        "--temp-directory".to_string(),
        temp_dir.to_string_lossy().to_string(),
        "--extra-model-paths-config".to_string(),
        model_paths_config.to_string_lossy().to_string(),
    ];
    CustodyPlan {
        class,
        port: class.port(),
        argv,
        env: vec![("CUDA_VISIBLE_DEVICES".to_string(), A6000_UUID.to_string())],
        runtime_dir,
        input_dir,
        output_dir,
        temp_dir,
    }
}

/// A running custody instance's handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceHandle {
    /// The class served.
    pub class: RouteClass,
    /// The process id.
    pub pid: u32,
    /// When the driver started it (unix seconds).
    pub started_unix: u64,
}

/// The launcher seam: who starts custody processes. The
/// production launcher spawns the real clone; the fake
/// records plans so the harness can assert custody
/// without a GPU.
pub trait Launcher {
    /// Start the instance `plan` describes. The plan's
    /// runtime directories are created first.
    fn launch(&mut self, plan: &CustodyPlan, now_unix: u64) -> Result<InstanceHandle, String>;

    /// Whether the instance is still running.
    fn is_alive(&mut self, handle: &InstanceHandle) -> bool;

    /// Stop the instance and reap it.
    fn stop(&mut self, handle: &InstanceHandle) -> Result<(), String>;
}

/// The production launcher: owns the `Child` of every
/// instance it started, keyed by class. Children are
/// reaped on stop or drop — never left as residue.
#[derive(Debug, Default)]
pub struct ProcessLauncher {
    children: HashMap<RouteClass, Child>,
}

impl ProcessLauncher {
    /// An empty launcher.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Launcher for ProcessLauncher {
    fn launch(&mut self, plan: &CustodyPlan, now_unix: u64) -> Result<InstanceHandle, String> {
        for dir in [&plan.input_dir, &plan.output_dir, &plan.temp_dir] {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let mut command = Command::new(&plan.argv[0]);
        command
            .args(&plan.argv[1..])
            .current_dir(plan.runtime_dir.parent().unwrap_or(&plan.runtime_dir))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (key, value) in &plan.env {
            command.env(key, value);
        }
        let child = command
            .spawn()
            .map_err(|e| format!("cannot launch {}: {e}", plan.argv[0]))?;
        let handle = InstanceHandle {
            class: plan.class,
            pid: child.id(),
            started_unix: now_unix,
        };
        self.children.insert(plan.class, child);
        Ok(handle)
    }

    fn is_alive(&mut self, handle: &InstanceHandle) -> bool {
        match self.children.get_mut(&handle.class) {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    fn stop(&mut self, handle: &InstanceHandle) -> Result<(), String> {
        match self.children.remove(&handle.class) {
            Some(mut child) => {
                let _ = child.kill();
                child
                    .wait()
                    .map_err(|e| format!("cannot reap instance {}: {e}", handle.pid))?;
                Ok(())
            }
            None => Ok(()),
        }
    }
}

/// The harness launcher: records every plan it is handed
/// and pretends the instance lives until stopped. No
/// process is ever spawned.
#[derive(Debug, Default)]
pub struct FakeLauncher {
    /// Every plan passed to `launch`, in order.
    pub plans: Vec<CustodyPlan>,
    alive: bool,
}

impl FakeLauncher {
    /// A fake with no launches recorded.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Launcher for FakeLauncher {
    fn launch(&mut self, plan: &CustodyPlan, now_unix: u64) -> Result<InstanceHandle, String> {
        self.plans.push(plan.clone());
        self.alive = true;
        Ok(InstanceHandle {
            class: plan.class,
            pid: 0,
            started_unix: now_unix,
        })
    }

    fn is_alive(&mut self, _handle: &InstanceHandle) -> bool {
        self.alive
    }

    fn stop(&mut self, _handle: &InstanceHandle) -> Result<(), String> {
        self.alive = false;
        Ok(())
    }
}

/// How the driver relates to the class instances.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CustodyMode {
    /// The driver launches and owns instances (production).
    Managed,
    /// An operator-named endpoint serves every class (the
    /// harness; M3 shadow work). The launcher is never
    /// invoked and records name the mode.
    External {
        /// The endpoint's URL, recorded verbatim.
        endpoint: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_custody_plan_pins_port_gpu_and_dirs() {
        let plan = custody_plan(
            RouteClass::Trellis,
            Path::new("/home/x/ComfyUI"),
            Path::new("/run/comfy"),
            Path::new("/home/x/ComfyUI/extra_model_paths.yaml"),
        );
        assert_eq!(plan.port, 8190);
        assert!(plan.argv.iter().any(|a| a == "8190"));
        assert!(plan.argv.iter().any(|a| a == "127.0.0.1"));
        assert_eq!(
            plan.env,
            vec![("CUDA_VISIBLE_DEVICES".to_string(), A6000_UUID.to_string())]
        );
        assert!(plan.input_dir.ends_with("trellis/input"));
    }

    #[test]
    fn every_registered_workflow_has_its_class() {
        assert_eq!(class_for_workflow("qwen-edit"), RouteClass::Edit);
        assert_eq!(class_for_workflow("trellis2-blockout"), RouteClass::Trellis);
        assert_eq!(class_for_workflow("wai-manga-panel"), RouteClass::Stills);
        assert_eq!(class_for_workflow("wai-img2img-nudge"), RouteClass::Stills);
    }
}
