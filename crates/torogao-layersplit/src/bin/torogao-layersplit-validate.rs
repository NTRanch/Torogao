//! Validate a layersplit/1 set directory: taxonomy, z-order,
//! hashes, canvases, counts, pairwise-disjoint visible masks, and
//! union of visible masks == silhouette. Reloads from disk always.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: torogao-layersplit-validate <set-dir>");
        return ExitCode::from(2);
    }
    let report = torogao_layersplit::validate(std::path::Path::new(&args[1]));
    println!("canvas: {}x{}", report.canvas[0], report.canvas[1]);
    println!("silhouette_px: {}", report.silhouette_px);
    println!("visible_union_px: {}", report.visible_union_px);
    if report.pass() {
        println!("VALIDATE: PASS");
        ExitCode::SUCCESS
    } else {
        for e in &report.errors {
            println!("error: {e}");
        }
        println!("VALIDATE: FAIL ({} errors)", report.errors.len());
        ExitCode::FAILURE
    }
}
