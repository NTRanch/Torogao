//! `build-carrier` — the Rust port of
//! `tools/softbody_t2a/build_carrier.py`. See
//! `torogao_softbody_t2a::carrier`.

fn main() {
    if let Err(err) = torogao_softbody_t2a::carrier::run() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}
