//! `proof-driver OUT.json` — the Rust port of
//! `tools/softbody_t2a/proof_driver.py`. See
//! `torogao_softbody_t2a::proof`.

fn main() {
    let mut args = std::env::args_os();
    let _program = args.next();
    let Some(out) = args.next() else {
        eprintln!("usage: proof-driver OUT.json");
        std::process::exit(1);
    };
    let out = std::path::PathBuf::from(out);
    if let Err(err) = torogao_softbody_t2a::proof::run(&out) {
        eprintln!("{err}");
        std::process::exit(1);
    }
}
