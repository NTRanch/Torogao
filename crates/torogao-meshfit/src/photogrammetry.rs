//! Video route 2 — photogrammetry capture for RIGID subjects.
//!
//! Meshroom/AliceVision turns overlapping frames of a static
//! scene into a textured mesh. The route is fenced to rigid
//! subjects (props, sets, environments) by construction: SfM
//! assumes a static scene, and a character who moves between
//! frames violates that assumption — characters take route 1
//! (frame selection → image route). The subject type below is
//! the fence: this module has no way to name a character.
//!
//! Meshroom is MPL-2.0. Its on-primo installation is sequenced
//! last in the build (design §10: CUDA build variance is the
//! usual failure); [`probe`] reports the machine's actual state
//! and [`run_capture`] refuses cleanly when it is absent.

use serde::Serialize;

use crate::error::{MeshfitError, Result};
use crate::proc::{StageOutput, run_bounded};

/// Meshroom's licence, recorded wherever the route is used.
pub const MESHROOM_LICENCE: &str = "MPL-2.0";

/// Environment override for the Meshroom binary path.
pub const MESHROOM_BIN_ENV: &str = "MESHFIT_MESHROOM_BIN";

/// A rigid capture subject. The only constructor is
/// [`RigidSubject::declare`], whose name states the fence.
#[derive(Debug, Clone, Serialize)]
pub struct RigidSubject {
    /// Subject label for the record (a prop, a set, a room).
    pub name: String,
    /// The fence, stated in every record: "rigid".
    pub kind: &'static str,
}

impl RigidSubject {
    /// Declare a rigid subject (prop/set/environment). There is
    /// deliberately no character constructor: moving subjects
    /// break SfM's static-scene assumption (design §4).
    pub fn declare(name: &str) -> RigidSubject {
        RigidSubject {
            name: name.to_string(),
            kind: "rigid",
        }
    }
}

/// The machine's Meshroom state.
#[derive(Debug, Clone, Serialize)]
pub struct MeshroomStatus {
    /// True when a binary was located.
    pub installed: bool,
    /// The located binary path, when installed.
    pub binary_path: Option<String>,
    /// Meshroom's licence.
    pub licence: &'static str,
    /// How the state was determined / what to do about it.
    pub note: String,
}

/// Locate Meshroom: the env override first, then PATH for
/// `meshroom_batch` (the headless CLI) or `Meshroom`.
pub fn probe() -> MeshroomStatus {
    if let Ok(path) = std::env::var(MESHROOM_BIN_ENV) {
        if std::path::Path::new(&path).exists() {
            return MeshroomStatus {
                installed: true,
                binary_path: Some(path),
                licence: MESHROOM_LICENCE,
                note: format!("located via {MESHROOM_BIN_ENV}"),
            };
        }
    }
    for candidate in ["meshroom_batch", "Meshroom"] {
        for directory in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
            let path = directory.join(candidate);
            if path.exists() {
                return MeshroomStatus {
                    installed: true,
                    binary_path: Some(path.to_string_lossy().into_owned()),
                    licence: MESHROOM_LICENCE,
                    note: "located on PATH".to_string(),
                };
            }
        }
    }
    MeshroomStatus {
        installed: false,
        binary_path: None,
        licence: MESHROOM_LICENCE,
        note: "Meshroom is not installed on this machine; installation is the \
               route's named first step (package authorization 2026-11-27), \
               and the route records NOT RUN until it lands"
            .to_string(),
    }
}

/// Build the meshroom_batch invocation for one capture:
/// frames in `frames_dir` reconstruct into `output_dir`.
pub fn build_invocation(binary: &str, frames_dir: &str, output_dir: &str) -> Vec<String> {
    vec![
        binary.to_string(),
        "--input".to_string(),
        frames_dir.to_string(),
        "--output".to_string(),
        output_dir.to_string(),
    ]
}

/// Run one rigid-subject capture. Refuses when Meshroom is not
/// installed — the refusal is the route's honest state, never
/// a silent skip.
pub fn run_capture(
    subject: &RigidSubject,
    frames_dir: &str,
    output_dir: &str,
) -> Result<StageOutput> {
    let status = probe();
    let binary = status.binary_path.ok_or_else(|| MeshfitError::Subprocess {
        tool: "meshroom",
        detail: format!("not installed (subject {}): {}", subject.name, status.note),
    })?;
    let argv = build_invocation(&binary, frames_dir, output_dir);
    run_bounded("meshroom", &argv, crate::proc::STAGE_DEADLINE_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invocation_shape_is_stable() {
        let argv = build_invocation("meshroom_batch", "/frames", "/out");
        assert_eq!(
            argv,
            vec!["meshroom_batch", "--input", "/frames", "--output", "/out"]
        );
    }

    #[test]
    fn rigid_subject_declares_its_kind() {
        let subject = RigidSubject::declare("harbour set");
        assert_eq!(subject.kind, "rigid");
    }
}
