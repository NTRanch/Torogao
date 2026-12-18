//! MCP Tasks policy for the CLI surface (`io.modelcontextprotocol/tasks`,
//! SEP-2663) — UC-4 of the MCP Tasks landing programme (2026-12-15).
//!
//! The §1 fit test, applied to this surface's registry: only the
//! named heavy classes are task-eligible — gate batteries, verdict
//! renders, and clip export, with their bake/compile siblings of the
//! same weight. Everything else (registry reads, format checks,
//! validators — the fast tools) stays synchronous even for a client
//! that declares the extension; a task handle there is pure
//! overhead. The wiring is additive: a declaring client calling an
//! eligible tool gets a `CreateTaskResult`; every other call —
//! undeclared client, or ineligible tool — returns exactly the
//! synchronous bytes it returned before this module existed.
//!
//! The lifecycle itself is rmcp 3.8.0's native `TaskManager`
//! (UUID task ids — unguessable by construction; TTL sweep;
//! `TaskContext::request_input`; cooperative cancel). No second
//! store is kept here: this module is the policy, the SDK is the
//! mechanism.

/// Tools eligible for the task-augmented path, by registry name.
///
/// The classes, per UC-4: clip export (`video-export`,
/// `video-build`), verdict renders (`audio-render` — the render
/// that produces a file; read-only previews stay synchronous),
/// gate batteries and their heavy siblings — the export-posture
/// bakes and compiles that run whole-project work (`audio-bake`,
/// `tracking-bake`, `viseme-bake`, `lipsync-analyze`,
/// `effects-compile`, `fluid-sim`, `export-rig`, `session-build`,
/// `create-character`).
pub const TASK_ELIGIBLE_TOOLS: &[&str] = &[
    "video-export",
    "video-build",
    "audio-render",
    "audio-bake",
    "tracking-bake",
    "viseme-bake",
    "lipsync-analyze",
    "effects-compile",
    "fluid-sim",
    "export-rig",
    "session-build",
    "create-character",
];

/// Retention for a spawned task (15 minutes, the template's TTL).
pub const TTL_MS: u64 = 900_000;
/// Suggested polling interval for a spawned task.
pub const POLL_MS: u64 = 250;

/// The task policy: is this registry tool task-eligible?
pub fn is_task_eligible(name: &str) -> bool {
    TASK_ELIGIBLE_TOOLS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    // validation half
    #[test]
    fn named_heavy_tools_are_eligible() {
        for name in [
            "video-export",
            "video-build",
            "audio-render",
            "session-build",
        ] {
            assert!(is_task_eligible(name), "{name} is a named heavy tool");
        }
    }

    #[test]
    fn fast_tools_stay_synchronous() {
        // Registry reads and format checks: the §1 fit test keeps
        // these off the task path even for declaring clients.
        for name in [
            "project-info",
            "inspect",
            "validate",
            "list-templates",
            "pack-info",
        ] {
            assert!(!is_task_eligible(name), "{name} is a fast tool");
        }
    }

    // adversarial half
    #[test]
    fn unknown_and_disabled_tools_are_not_eligible() {
        assert!(!is_task_eligible("no-such-tool"));
        assert!(!is_task_eligible("apply-fixes")); // disabled posture
        assert!(!is_task_eligible(""));
    }

    #[test]
    fn every_eligible_tool_is_a_real_registry_tool() {
        for name in TASK_ELIGIBLE_TOOLS {
            assert!(
                crate::registry::list_tools()
                    .iter()
                    .any(|t| t.name == *name),
                "eligible tool '{name}' exists in the registry"
            );
        }
    }
}
