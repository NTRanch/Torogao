//! uecheck — command line for the Unreal-bound
//! export-conventions checker ([`torogao_meshfit::uecheck`]).
//!
//! Usage: `uecheck <file> [<file> …]`
//!
//! Each file is checked and its canonical report printed to
//! stdout. Exit code 0 when every file passes, 1 when any file
//! fails or cannot be read, 2 on usage errors. The same checks
//! are available to code through
//! `torogao_meshfit::uecheck::check_bytes` — the two surfaces
//! are one implementation, per the estate's dual-usability
//! doctrine.

use std::io::Read as _;
use std::process::ExitCode;

use torogao_meshfit::uecheck::{FILE_BYTES_MAX, Report, check_bytes};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: uecheck <file> [<file> …]");
        return ExitCode::from(2);
    }
    let mut all_passed = true;
    for path in &args {
        let report = check_path(path);
        print!("{}", report.render());
        if !report.passed() {
            all_passed = false;
        }
    }
    if all_passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Read one file (bounded to the checker's budget plus one byte,
/// so an oversize file is reported, not loaded whole) and check
/// it. The report's file name is the path's basename.
fn check_path(path: &str) -> Report {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) => {
            return Report::read_error(base, format!("cannot open: {error}"));
        }
    };
    let mut bytes = Vec::new();
    let read = file
        .take((FILE_BYTES_MAX + 1) as u64)
        .read_to_end(&mut bytes);
    match read {
        Ok(_) => check_bytes(base, &bytes),
        Err(error) => Report::read_error(base, format!("cannot read: {error}")),
    }
}
