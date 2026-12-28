//! T7 tranche-2 gates for the wave/1 CLI surface (B3 seat).
//! Rust port of conformance/gate_wave_surface.py; verdicts and
//! printed output are identical to the Python original on the
//! ground-truth run (seat gt/).
//!
//! Drives the real `wave1` binary (check | census | roundtrip)
//! over the golden fixtures and planted malformed waves. Every
//! B3 lane gate (tests/gates.rs, 11 tests) is re-run here
//! THROUGH the CLI surface, plus one surface-level planted
//! control of this pack's own (a garbled file refused at parse).
//! Expected census files in conformance/expected/ are frozen
//! regression anchors; the teeth are the B3 record's own
//! assertions (spawn counts, trace markers, refusals by name),
//! re-checked independently of those files.
//!
//! The seat is derived from this binary's location
//! (<seat>/target/release/gate-wave-surface), mirroring the
//! Python original's __file__-relative paths.

use std::path::PathBuf;
use std::process::{Command, ExitCode, Output};

fn fatal(msg: String) -> ! {
    eprintln!("gate-wave-surface: {msg}");
    std::process::exit(1);
}

struct Gate {
    bin: PathBuf,
    fix: PathBuf,
    conf: PathBuf,
    work: PathBuf,
    results: Vec<bool>,
}

impl Gate {
    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        self.results.push(ok);
        println!("{}  {}  {}", if ok { "PASS" } else { "FAIL" }, name, detail);
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(&self.bin)
            .args(args)
            .output()
            .unwrap_or_else(|e| fatal(format!("run wave1 {args:?}: {e}")))
    }

    fn census_text(&self, fixture: &str) -> String {
        let path = self.fix.join(fixture);
        let r = self.run(&["census", path.to_str().unwrap()]);
        if r.status.code() != Some(0) {
            fatal(format!(
                "census {fixture}: {}",
                String::from_utf8_lossy(&r.stderr)
            ));
        }
        String::from_utf8_lossy(&r.stdout).into_owned()
    }

    fn read(&self, path: &PathBuf) -> String {
        std::fs::read_to_string(path)
            .unwrap_or_else(|e| fatal(format!("read {}: {e}", path.display())))
    }

    fn planted(&self, name: &str, fixture: &str, old: &str, new: &str) -> PathBuf {
        let text = self.read(&self.fix.join(fixture));
        if !text.contains(old) {
            fatal(format!("plant anchor missing in {fixture}: {old:?}"));
        }
        let bad = self.work.join(name);
        std::fs::write(&bad, text.replace(old, new))
            .unwrap_or_else(|e| fatal(format!("write {}: {e}", bad.display())));
        bad
    }
}

fn wave_section_spawns(trace: &str, wave_no: u32) -> i64 {
    let lines: Vec<&str> = trace.split('\n').collect();
    let needle = format!("wave {wave_no}");
    let Some(start) = lines.iter().position(|l| *l == needle) else {
        return -1;
    };
    let mut n = 0;
    for line in &lines[start + 1..] {
        if line.starts_with("wave ") {
            break;
        }
        if line.starts_with("spawn ") {
            n += 1;
        }
    }
    n
}

fn trunc(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn stdout(r: &Output) -> String {
    String::from_utf8_lossy(&r.stdout).into_owned()
}
fn stderr(r: &Output) -> String {
    String::from_utf8_lossy(&r.stderr).into_owned()
}

fn main() -> ExitCode {
    let exe = std::env::current_exe().unwrap_or_else(|e| fatal(format!("current_exe: {e}")));
    // <seat>/target/release/<bin> -> seat is three parents up.
    let seat = exe
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .unwrap_or_else(|| fatal("cannot derive seat from exe path".into()))
        .to_path_buf();
    let conf = seat.join("conformance");
    let work = conf.join("work");
    std::fs::create_dir_all(&work)
        .unwrap_or_else(|e| fatal(format!("mkdir {}: {e}", work.display())));
    let mut g = Gate {
        bin: seat.join("target").join("release").join("wave1"),
        fix: seat.join("fixtures"),
        conf,
        work,
        results: Vec::new(),
    };
    let fixtures = [
        "waves.wave",
        "fielded.wave",
        "survival.wave",
        "boss-first.wave",
    ];

    // 1. golden_roundtrip_byte_identical (4 fixtures through roundtrip)
    let mut ok = true;
    for f in fixtures {
        let path = g.fix.join(f);
        let r = g.run(&["roundtrip", path.to_str().unwrap()]);
        ok = ok && r.status.code() == Some(0) && stdout(&r).trim() == "byte-identical";
    }
    g.check("golden roundtrip byte-identical x4 (CLI roundtrip)", ok, "");

    // 2. determinism_twin_run + frozen expected census anchors
    let mut ok = true;
    for f in fixtures {
        let (a, b) = (g.census_text(f), g.census_text(f));
        let expected_path = g
            .conf
            .join("expected")
            .join(f.replace(".wave", ".census.txt"));
        let expected = g.read(&expected_path);
        ok = ok && a == b && b == expected;
    }
    g.check("determinism twin-run x4 + frozen census anchors", ok, "");

    // 3. simulation_shape_waves (B3 record assertions)
    let t = g.census_text("waves.wave");
    let ok = t.contains("blockers close")
        && t.contains("wave 1 spawn 2")
        && t.contains("wave 2 spawn 2 boss=true")
        && t.contains("gates open after wave 2")
        && t.split('\n').filter(|l| l.starts_with("spawn ")).count() == 4;
    g.check("simulation shape (waves)", ok, "");

    // 4. fielded_enemies_are_first_wave
    let t = g.census_text("fielded.wave");
    let spawns = wave_section_spawns(&t, 1);
    let ok = spawns == 3 && t.contains("gates open after wave 1");
    g.check(
        "fielded enemies are the first wave",
        ok,
        &format!("wave-1 spawns={spawns}"),
    );

    // 5. survival_cycles_to_max_wave
    let t = g.census_text("survival.wave");
    let ok = t.contains("wave 4 spawn 2 boss=true")
        && t.contains("gates open after wave 4")
        && t.split('\n').filter(|l| l.starts_with("spawn ")).count() == 8;
    g.check("survival cycles to max-wave", ok, "");

    // 6. boss_first_wave_variant_accepted
    let path = g.fix.join("boss-first.wave");
    let r = g.run(&["check", path.to_str().unwrap()]);
    let t = g.census_text("boss-first.wave");
    let detail = stdout(&r).trim().to_string();
    let ok = r.status.code() == Some(0) && t.contains("wave 1 spawn 2 boss=true");
    g.check("boss-first variant accepted", ok, &detail);

    // 7-11. the B3 planted controls, refused by name through the CLI
    let cases: [(&str, &str, &str, &str, &[&str]); 5] = [
        (
            "planted-unknown-role.wave",
            "waves.wave",
            "comp sentry brute 1",
            "comp sentry wizard 1",
            &["wizard"],
        ),
        (
            "planted-boss-survival.wave",
            "survival.wave",
            "default-wave boss=false",
            "default-wave boss=true",
            &["boss", "survival"],
        ),
        (
            "planted-boss-plain.wave",
            "waves.wave",
            "default-wave boss=false",
            "default-wave boss=true",
            &["non-final"],
        ),
        (
            "planted-undefined-flag.wave",
            "waves.wave",
            "gate mission-flag arena-cleared set",
            "gate mission-flag never-declared set",
            &["never-declared"],
        ),
        (
            "planted-set-flag.wave",
            "waves.wave",
            "set-flag arena-cleared",
            "set-flag ghost-flag",
            &["ghost-flag"],
        ),
    ];
    for (name, fixture, old, new, needles) in cases {
        let bad = g.planted(name, fixture, old, new);
        if name == "planted-boss-survival.wave" || name == "planted-boss-plain.wave" {
            let text = g.read(&bad);
            std::fs::write(
                &bad,
                text.replace("wave boss=true first=false", "wave boss=false first=false"),
            )
            .unwrap_or_else(|e| fatal(format!("write {}: {e}", bad.display())));
        }
        let r = g.run(&["check", bad.to_str().unwrap()]);
        let err = stderr(&r);
        let ok = r.status.code() != Some(0) && needles.iter().all(|n| err.contains(n));
        let detail = trunc(err.trim(), 110);
        g.check(
            &format!("planted control refused by name ({name})"),
            ok,
            &detail,
        );
    }

    // 12. surface control: a garbled file is refused at parse, by the CLI
    let garbled = g.work.join("planted-garbled.wave");
    std::fs::write(&garbled, "name broken\nseed only \\\nwave boss=maybe\n")
        .unwrap_or_else(|e| fatal(format!("write {}: {e}", garbled.display())));
    let r = g.run(&["check", garbled.to_str().unwrap()]);
    let err = stderr(&r);
    let ok = r.status.code() != Some(0) && err.contains("parse:");
    let detail = trunc(err.trim(), 110);
    g.check("planted garbled wave refused at parse", ok, &detail);

    let failed = g.results.iter().filter(|ok| !**ok).count();
    println!(
        "\n{}/{} gates pass (B3's 11 lane gates re-run through the CLI + 1 surface control)",
        g.results.len() - failed,
        g.results.len()
    );
    ExitCode::from(if failed > 0 { 1 } else { 0 })
}
