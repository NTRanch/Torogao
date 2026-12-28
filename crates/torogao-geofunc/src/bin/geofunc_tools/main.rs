//! geofunc_tools: the Rust port of the torogao-geofunc gate harnesses
//! (KC8 Python-walk class 2). One subcommand per retired script:
//!
//!   extract-a <site-packages> <out.json>
//!   extract-b <site-packages> <out.json>
//!   corpus-manifest <gh> <space> <out.json>
//!   gval <gh> <space> <probe> <expectations.json> [--dump <dir>]
//!   gparam <gh> <space> <probe>
//!   gcanon <space> <probe>
//!   gdet1 <space> <probe> <expectations.json> [--bridge-flags "<flags>"]
//!   gdet2 <fixture> <probe> [--bridge-flags "<flags>"]
//!   gcure <probe> <workdir> [--bridge-flags "<flags>"]
//!   gparts <examples> <fixtures> <probe> <expectations.json>
//!          [--bridge-flags "<flags>"]
//!
//! Stdout text and exit codes mirror the Python originals; verdicts
//! come from the probe and the verifier-owned expectation files,
//! never from the harness itself.

mod extract;
mod gparts;
mod manifest;
mod py_a;
mod py_b;
mod pyutil;
mod rng;
mod runners;
mod value;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: geofunc_tools <subcommand> ...");
        return ExitCode::from(2);
    }
    let rest: Vec<String> = args[2..].to_vec();
    let code: i32 = match args[1].as_str() {
        "__seccomp_exec" => {
            // Install gcure's Landlock-blocking seccomp filter, then
            // replace this process with the real command (the filter
            // persists across execve, as with the Python preexec_fn).
            if let Err(e) = runners::install_landlock_block() {
                eprintln!("seccomp install failed: {e}");
                return ExitCode::from(127);
            }
            if rest.is_empty() {
                return ExitCode::from(127);
            }
            use std::os::unix::process::CommandExt;
            let err = std::process::Command::new(&rest[0]).args(&rest[1..]).exec();
            eprintln!("exec {} failed: {err}", rest[0]);
            return ExitCode::from(127);
        }
        "extract-a" => need(&rest, 2, "extract-a <site-packages> <out.json>")
            .map(|a| extract::extract_a_main(Path::new(&a[0]), Path::new(&a[1])))
            .unwrap_or(2),
        "extract-b" => need(&rest, 2, "extract-b <site-packages> <out.json>")
            .map(|a| extract::extract_b_main(Path::new(&a[0]), Path::new(&a[1])))
            .unwrap_or(2),
        "corpus-manifest" => need(&rest, 3, "corpus-manifest <gh> <space> <out.json>")
            .map(|a| {
                manifest::build_manifest_main(
                    Path::new(&a[0]),
                    Path::new(&a[1]),
                    Path::new(&a[2]),
                )
            })
            .unwrap_or(2),
        "gval" => need(&rest, 4, "gval <gh> <space> <probe> <expectations.json>")
            .map(|a| {
                runners::gval_main(
                    Path::new(&a[0]),
                    Path::new(&a[1]),
                    &a[2],
                    Path::new(&a[3]),
                    &a[4..],
                )
            })
            .unwrap_or(2),
        "gparam" => need(&rest, 3, "gparam <gh> <space> <probe>")
            .map(|a| runners::gparam_main(Path::new(&a[0]), Path::new(&a[1]), &a[2]))
            .unwrap_or(2),
        "gcanon" => need(&rest, 2, "gcanon <space> <probe>")
            .map(|a| runners::gcanon_main(Path::new(&a[0]), &a[1]))
            .unwrap_or(2),
        "gdet1" => need(&rest, 3, "gdet1 <space> <probe> <expectations.json>")
            .map(|a| {
                runners::gdet1_main(Path::new(&a[0]), &a[1], Path::new(&a[2]), &a[3..])
            })
            .unwrap_or(2),
        "gdet2" => need(&rest, 2, "gdet2 <fixture> <probe>")
            .map(|a| runners::gdet2_main(Path::new(&a[0]), &a[1], &a[2..]))
            .unwrap_or(2),
        "gcure" => need(&rest, 2, "gcure <probe> <workdir>")
            .map(|a| runners::gcure_main(&a[0], Path::new(&a[1]), &a[2..]))
            .unwrap_or(2),
        "gparts" => need(
            &rest,
            4,
            "gparts <examples> <fixtures> <probe> <expectations.json>",
        )
        .map(|a| {
            gparts::gparts_main(
                Path::new(&a[0]),
                Path::new(&a[1]),
                &a[2],
                Path::new(&a[3]),
                &a[4..],
            )
        })
        .unwrap_or(2),
        other => {
            eprintln!("unknown subcommand: {other}");
            2
        }
    };
    ExitCode::from(code as u8)
}

fn need(args: &[String], n: usize, usage: &str) -> Option<Vec<String>> {
    if args.len() < n {
        eprintln!("usage: geofunc_tools {usage}");
        None
    } else {
        Some(args.to_vec())
    }
}
