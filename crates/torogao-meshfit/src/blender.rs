//! Blender stage invocation.
//!
//! The stages that genuinely need Blender's modifier stack
//! (S1 conform, the A10.1 battery driver) live as versioned
//! scripts inside this crate under `tools/blender/` and are
//! invoked by the crate through [`crate::proc::run_bounded`] —
//! never as free-floating tools. The official Blender build is
//! the estate's IK-safe one (the Arch build segfaults on IK
//! pose constraints; TOOLS.md, 2026-11-24).

use std::path::PathBuf;

/// Environment override for the Blender binary.
pub const BLENDER_BIN_ENV: &str = "MESHFIT_BLENDER";

/// The crate's tools directory, resolved from the source tree
/// (stages ship with the crate, so the manifest dir is the
/// honest anchor in a checkout).
pub fn tools_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools")
}

/// Path of one Blender stage script by file name.
pub fn stage_script(file_name: &str) -> PathBuf {
    tools_dir().join("blender").join(file_name)
}

/// The Blender binary to invoke: the env override, else
/// `blender` on PATH (the caller records which build ran —
/// the official build is required for IK-carrying work).
pub fn blender_binary() -> String {
    std::env::var(BLENDER_BIN_ENV).unwrap_or_else(|_| "blender".to_string())
}

/// Build the argv for one headless stage run:
/// `blender --background --factory-startup --python <script>
/// -- <stage args>`. Factory startup keeps user preferences
/// out of the run (determinism); script auto-execution is the
/// explicit `--python` file, nothing ambient.
pub fn stage_argv(script_file: &str, stage_args: &[String]) -> Vec<String> {
    let mut argv = vec![
        blender_binary(),
        "--background".to_string(),
        "--factory-startup".to_string(),
        "--python".to_string(),
        stage_script(script_file).to_string_lossy().into_owned(),
        "--".to_string(),
    ];
    argv.extend(stage_args.iter().cloned());
    argv
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_shape_is_headless_and_explicit() {
        let argv = stage_argv("conform.py", &["--donor".into(), "d.glb".into()]);
        assert!(argv.contains(&"--background".to_string()));
        assert!(argv.contains(&"--factory-startup".to_string()));
        assert!(argv.iter().any(|arg| arg.ends_with("conform.py")));
        assert_eq!(argv.last().map(String::as_str), Some("d.glb"));
    }
}
