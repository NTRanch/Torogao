//! torogao-vn-import: `.rpy` source tree → `torogao-vn/1`.
//!
//! Usage: torogao-vn-import <game-dir> <out-file>
//!
//! Prints the import census as JSON on stdout. On refusal,
//! prints every refusal (file:line:name) on stderr and exits
//! non-zero without writing the output file.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: torogao-vn-import <game-dir> <out-file>");
        return ExitCode::from(2);
    }
    let game_dir = std::path::Path::new(&args[1]);
    match torogao_vn::import_tree(game_dir) {
        Ok((script, census)) => {
            if let Err(e) = std::fs::write(&args[2], script.to_text()) {
                eprintln!("cannot write {}: {e}", args[2]);
                return ExitCode::FAILURE;
            }
            match serde_json::to_string_pretty(&census) {
                Ok(text) => println!("{text}"),
                Err(e) => {
                    eprintln!("census does not serialize: {e}");
                    return ExitCode::FAILURE;
                }
            }
            ExitCode::SUCCESS
        }
        Err(refusals) => {
            for refusal in &refusals {
                eprintln!("refusal: {refusal}");
            }
            eprintln!("import refused: {} refusal(s)", refusals.len());
            ExitCode::FAILURE
        }
    }
}
