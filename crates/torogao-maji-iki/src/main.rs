//! maji-iki-smoke: the S0 deterministic shell proof.
//!
//! Prints the core's fixed shell line and exits 0. No clock, no
//! RNG, no input: two runs are byte-identical (D-1397 twin-run
//! subject, see harness/twin-run.sh).

fn main() {
    println!("{}", torogao_maji_iki_core::SHELL_LINE);
}
