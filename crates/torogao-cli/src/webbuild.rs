//! The web build route (G-T10): `torogao web build` packages
//! a title's GLB export and game module into an
//! estate-web-bundle/1 for the estate WebGPU runtime.
//!
//! The packager itself (package-game.mjs) and the runtime
//! closure it bundles live in this tree at `web/kit/` — the
//! estate WebGPU kit folded into the tree (Owner ruling
//! 2026-12-27); each engine tree carries its own copy. The
//! binding is the GLB export form, which is tree-agnostic
//! (measured — lumen's factory export is the same form,
//! bounds and root name included), so the packaging logic is
//! the same in each tree's copy and this verb is torogao's
//! hook into its own. `--kit` overrides the in-tree default
//! for development against another kit copy. The verb
//! validates in-tree, drives the packager, and relays its
//! manifest as the result document. The bundle it produces
//! is self-contained: no node, no kit, and no torogao needed
//! to play it.
//!
//! Exit codes follow the CLI convention (see app.rs): 0
//! success, 2 the build could not be carried out (a named
//! TG-WEB-* / TG-GLB-* refusal), 3 usage error.

use std::io::Write;
use std::path::Path;
use std::process::Command;

pub const TG_WEB_KIT_MISSING: &str = "TG-WEB-KIT-MISSING";
pub const TG_WEB_NODE_MISSING: &str = "TG-WEB-NODE-MISSING";
pub const TG_WEB_GAME_INCOMPLETE: &str = "TG-WEB-GAME-INCOMPLETE";
pub const TG_WEB_PACKAGE_FAILED: &str = "TG-WEB-PACKAGE-FAILED";

const USAGE: &str = "usage: torogao web build --glb <path> --game <dir> [--kit <dir>] \
                     --out <dir> [--title <t>] [--force]";

/// One validated `web build` invocation.
#[derive(Debug, PartialEq)]
struct Plan {
    glb: String,
    game_dir: String,
    kit_dir: String,
    out: String,
    title: Option<String>,
    force: bool,
}

/// Parses the arguments after `web build`. Every field is
/// bounded-checked here so the drive below never discovers a
/// bad invocation halfway through.
fn parse_args(args: &[String]) -> Result<Plan, String> {
    let mut plan = Plan {
        glb: String::new(),
        game_dir: String::new(),
        kit_dir: String::new(),
        out: String::new(),
        title: None,
        force: false,
    };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let mut value = |plan_field: &str| -> Result<String, String> {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("{USAGE}\n{flag} needs a value for {plan_field}"))
        };
        match flag {
            "--glb" => plan.glb = value("glb")?,
            "--game" => plan.game_dir = value("game")?,
            "--kit" => plan.kit_dir = value("kit")?,
            "--out" => plan.out = value("out")?,
            "--title" => plan.title = Some(value("title")?),
            "--force" => plan.force = true,
            other => return Err(format!("{USAGE}\nunknown argument {other}")),
        }
        i += 1;
    }
    for (name, v) in [
        ("--glb", &plan.glb),
        ("--game", &plan.game_dir),
        ("--out", &plan.out),
    ] {
        if v.is_empty() {
            return Err(format!("{USAGE}\n{name} is required"));
        }
    }
    if plan.kit_dir.is_empty() {
        plan.kit_dir = default_kit_dir();
    }
    Ok(plan)
}

/// The in-tree kit directory: `web/kit` at the tree root,
/// resolved from this crate's manifest directory
/// (crates/torogao-cli — the root is two levels up). The verb
/// is built from the tree it serves, so the build tree is the
/// anchor; `--kit` overrides it.
fn default_kit_dir() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/kit")
        .to_string_lossy()
        .into_owned()
}

/// The packager invocation for a plan, as an argv vector (the
/// packager's own contract — see the kit's package-game.mjs).
fn packager_args(plan: &Plan) -> Vec<String> {
    let game = Path::new(&plan.game_dir);
    let mut argv: Vec<String> = vec![
        Path::new(&plan.kit_dir)
            .join("package-game.mjs")
            .to_string_lossy()
            .into_owned(),
        "--glb".into(),
        plan.glb.clone(),
        "--game".into(),
        game.join("game.js").to_string_lossy().into_owned(),
        "--level".into(),
        game.join("level.json").to_string_lossy().into_owned(),
        "--out".into(),
        plan.out.clone(),
    ];
    if let Some(title) = &plan.title {
        argv.push("--title".into());
        argv.push(title.clone());
    }
    if plan.force {
        argv.push("--force".into());
    }
    argv
}

/// Runs the `web` verb family. `args` are the arguments after
/// `web` itself.
pub fn run_web(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if args.first().map(String::as_str) != Some("build") {
        let _ = writeln!(err, "{USAGE}");
        return 3;
    }
    let plan = match parse_args(&args[1..]) {
        Ok(plan) => plan,
        Err(message) => {
            let _ = writeln!(err, "{message}");
            return 3;
        }
    };
    // In-tree validation, in contract order: the GLB loads
    // under the tree's own census; the game directory is
    // complete; the kit is where it was said to be; node can
    // drive it. Each failure is a named refusal, exit 2.
    if let Err(message) = crate::glb::load_glb(&plan.glb) {
        let _ = writeln!(err, "{message}");
        return 2;
    }
    let game = Path::new(&plan.game_dir);
    for file in ["game.js", "level.json"] {
        if !game.join(file).is_file() {
            let _ = writeln!(
                err,
                "{TG_WEB_GAME_INCOMPLETE}: game directory '{}' has no {file}",
                plan.game_dir
            );
            return 2;
        }
    }
    let packager = Path::new(&plan.kit_dir).join("package-game.mjs");
    if !packager.is_file() {
        let _ = writeln!(
            err,
            "{TG_WEB_KIT_MISSING}: no package-game.mjs in kit directory '{}'",
            plan.kit_dir
        );
        return 2;
    }
    let node_ok = Command::new("node")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !node_ok {
        let _ = writeln!(
            err,
            "{TG_WEB_NODE_MISSING}: `node --version` failed; the kit packager needs node on PATH"
        );
        return 2;
    }
    let output = match Command::new("node").args(packager_args(&plan)).output() {
        Ok(output) => output,
        Err(e) => {
            let _ = writeln!(err, "{TG_WEB_NODE_MISSING}: cannot spawn node: {e}");
            return 2;
        }
    };
    let _ = out.write_all(&output.stdout);
    let _ = err.write_all(&output.stderr);
    if output.status.success() {
        0
    } else {
        let _ = writeln!(
            err,
            "{TG_WEB_PACKAGE_FAILED}: package-game.mjs exited {}",
            output.status
        );
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn parse_full_invocation() {
        let plan = parse_args(&argv(&[
            "--glb",
            "hero.glb",
            "--game",
            "game",
            "--kit",
            "kit",
            "--out",
            "bundle",
            "--title",
            "Stage Collect",
            "--force",
        ]))
        .expect("full invocation parses");
        assert_eq!(plan.glb, "hero.glb");
        assert_eq!(plan.game_dir, "game");
        assert_eq!(plan.kit_dir, "kit");
        assert_eq!(plan.out, "bundle");
        assert_eq!(plan.title.as_deref(), Some("Stage Collect"));
        assert!(plan.force);
    }

    #[test]
    fn parse_refuses_missing_and_unknown() {
        assert!(parse_args(&argv(&["--glb", "hero.glb"])).is_err());
        assert!(
            parse_args(&argv(&[
                "--glb", "h", "--game", "g", "--kit", "k", "--out", "o", "--bogus"
            ]))
            .is_err()
        );
        assert!(parse_args(&argv(&["--glb"])).is_err());
    }

    #[test]
    fn parse_defaults_to_in_tree_kit() {
        let plan = parse_args(&argv(&[
            "--glb", "hero.glb", "--game", "game", "--out", "bundle",
        ]))
        .expect("invocation without --kit parses");
        assert!(
            plan.kit_dir.ends_with("web/kit"),
            "default kit is the in-tree web/kit, got {}",
            plan.kit_dir
        );
        let argv = packager_args(&plan);
        assert!(argv[0].ends_with("web/kit/package-game.mjs"));
    }

    #[test]
    fn packager_argv_shape() {
        let plan = parse_args(&argv(&[
            "--glb", "hero.glb", "--game", "game", "--kit", "kit", "--out", "bundle",
        ]))
        .expect("minimal invocation parses");
        let argv = packager_args(&plan);
        assert!(argv[0].ends_with("package-game.mjs"));
        assert_eq!(
            argv[1..],
            [
                "--glb",
                "hero.glb",
                "--game",
                "game/game.js",
                "--level",
                "game/level.json",
                "--out",
                "bundle"
            ]
        );
    }
}
