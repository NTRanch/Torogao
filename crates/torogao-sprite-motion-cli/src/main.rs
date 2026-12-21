//! torogao-sprite-motion-cli: command-line surface over
//! torogao's sprite-motion-core. Thin stdio wiring over
//! `torogao_sprite_motion_cli::run`.
#![forbid(unsafe_code)]

use std::io::Write as _;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stdout = std::io::stdout().lock();
    let mut stderr = std::io::stderr().lock();
    let code = torogao_sprite_motion_cli::run(&args, &mut stdout, &mut stderr);
    let _ = stdout.flush();
    let _ = stderr.flush();
    std::process::exit(code);
}
