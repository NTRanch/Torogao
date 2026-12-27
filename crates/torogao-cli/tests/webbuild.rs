//! The `torogao web build` drive-through (G-T10): the real
//! binary against a stub packager. The stub stands in for the
//! in-tree packager (web/kit/package-game.mjs) — what is under
//! test here is torogao's hook: in-tree validation, the drive,
//! the manifest relay, and the exit-code contract. The
//! packager itself is gated by web/kit/verify/game-proof.mjs
//! against a real bundle.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// A minimal GLB the tree's own census accepts: header + one
/// JSON chunk, no meshes.
fn minimal_glb() -> Vec<u8> {
    let json = br#"{"asset":{"version":"2.0"},"nodes":[],"meshes":[],"materials":[]}"#;
    let pad = (4 - (json.len() % 4)) % 4;
    let total = 12 + 8 + json.len() + pad;
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(b"glTF");
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&(total as u32).to_le_bytes());
    bytes.extend_from_slice(&((json.len() + pad) as u32).to_le_bytes());
    bytes.extend_from_slice(b"JSON");
    bytes.extend_from_slice(json);
    bytes.extend(std::iter::repeat_n(b' ', pad));
    bytes
}

struct Fixture {
    root: PathBuf,
    glb: PathBuf,
    game: PathBuf,
    kit: PathBuf,
    out: PathBuf,
}

fn fixture(name: &str, packager_body: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("torogao-webbuild-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let game = root.join("game");
    let kit = root.join("kit");
    fs::create_dir_all(&game).expect("game dir");
    fs::create_dir_all(&kit).expect("kit dir");
    fs::write(game.join("game.js"), "// stub game\n").expect("game.js");
    fs::write(game.join("level.json"), "{}\n").expect("level.json");
    fs::write(kit.join("package-game.mjs"), packager_body).expect("stub packager");
    let glb = root.join("hero.glb");
    fs::write(&glb, minimal_glb()).expect("hero glb");
    Fixture {
        out: root.join("bundle"),
        root,
        glb,
        game,
        kit,
    }
}

fn run_web(fx: &Fixture, extra: &[&str]) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_torogao"));
    cmd.arg("web").arg("build");
    cmd.arg("--glb").arg(&fx.glb);
    cmd.arg("--game").arg(&fx.game);
    cmd.arg("--kit").arg(&fx.kit);
    cmd.arg("--out").arg(&fx.out);
    cmd.args(extra);
    let output = cmd.output().expect("binary runs");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn drives_packager_and_relays_manifest() {
    let fx = fixture(
        "drive",
        "import { writeFileSync } from 'node:fs';\n\
         const out = process.argv[process.argv.indexOf('--out') + 1];\n\
         writeFileSync(out + '.marker', 'packaged');\n\
         console.log('{\"format\":\"estate-web-bundle/1\",\"stub\":true}');\n",
    );
    let (code, stdout, _stderr) = run_web(&fx, &[]);
    assert_eq!(code, 0, "successful package exits 0");
    assert!(
        stdout.contains("\"stub\":true"),
        "the packager's manifest is relayed on stdout: {stdout}"
    );
    assert!(
        fx.root.join("bundle.marker").exists(),
        "the packager ran with the plan's --out"
    );
    let _ = fs::remove_dir_all(&fx.root);
}

#[test]
fn packager_failure_is_exit_2() {
    let fx = fixture(
        "fail",
        "console.error('package-game: morph-target-attrs: stub refusal');\nprocess.exit(2);\n",
    );
    let (code, _stdout, stderr) = run_web(&fx, &[]);
    assert_eq!(code, 2);
    assert!(
        stderr.contains("morph-target-attrs"),
        "child stderr relayed: {stderr}"
    );
    assert!(
        stderr.contains("TG-WEB-PACKAGE-FAILED"),
        "named wrapper: {stderr}"
    );
    let _ = fs::remove_dir_all(&fx.root);
}

#[test]
fn missing_kit_is_a_named_refusal() {
    let fx = fixture("nokit", "// never runs\n");
    fs::remove_file(fx.kit.join("package-game.mjs")).expect("remove stub");
    let (code, _stdout, stderr) = run_web(&fx, &[]);
    assert_eq!(code, 2);
    assert!(stderr.contains("TG-WEB-KIT-MISSING"), "{stderr}");
    let _ = fs::remove_dir_all(&fx.root);
}

#[test]
fn malformed_glb_is_refused_by_the_tree_census() {
    let fx = fixture("badglb", "// never runs\n");
    fs::write(&fx.glb, b"not a glb at all").expect("overwrite glb");
    let (code, _stdout, stderr) = run_web(&fx, &[]);
    assert_eq!(code, 2);
    assert!(stderr.contains("TG-GLB-MALFORMED"), "{stderr}");
    let _ = fs::remove_dir_all(&fx.root);
}

#[test]
fn usage_errors_are_exit_3() {
    for args in [&["web"][..], &["web", "frobnicate"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_torogao"))
            .args(args)
            .output()
            .expect("binary runs");
        assert_eq!(output.status.code(), Some(3), "args {args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("usage: torogao web build"),
            "usage line printed"
        );
    }
}
