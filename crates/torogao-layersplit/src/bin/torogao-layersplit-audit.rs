//! Run the exposure audit on a layersplit/1 set directory and
//! record the result block into its manifest. Reloads from disk
//! always.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: torogao-layersplit-audit <set-dir>");
        return ExitCode::from(2);
    }
    let dir = std::path::Path::new(&args[1]);
    let set = match torogao_layersplit::load_set(dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot load set: {e}");
            return ExitCode::from(2);
        }
    };
    let report = torogao_layersplit::audit(&set);
    for part in &report.parts {
        println!(
            "part {} rated {}px max_exposed {} {}",
            part.part,
            part.rated_px,
            part.max_exposed,
            if part.pass { "PASS" } else { "FAIL" }
        );
        for r in &part.results {
            println!(
                "  d=({:+},{:+}) exposed {} exposed_static {}",
                r.dx, r.dy, r.exposed, r.exposed_static
            );
        }
    }
    if let Err(e) = torogao_layersplit::record_audit(dir, &report) {
        eprintln!("cannot record audit into manifest: {e}");
        return ExitCode::from(2);
    }
    println!("AUDIT: {}", if report.pass { "PASS" } else { "FAIL" });
    if report.pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
