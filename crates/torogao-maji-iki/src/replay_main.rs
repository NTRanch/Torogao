//! maji-iki-replay: the S2 deterministic-replay harness.
//!
//! Runs the core's canonical recorded input sequence from a
//! fresh state and prints the resulting state checksum. The
//! same binary is built for Linux, Android, and Windows; the
//! printed checksum must be identical on all three (S2 gate).

fn main() {
    let script = torogao_maji_iki_core::replay::canonical_script();
    let state = torogao_maji_iki_core::replay::run_replay(
        torogao_maji_iki_core::time_loop::Edition::Paid,
        0xC0FFEE,
        &script,
    );
    println!(
        "maji-iki-replay: inputs={} checksum={}",
        script.len(),
        state.checksum_hex()
    );
}
