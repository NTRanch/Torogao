//! maji-iki-smoke: the S0 deterministic shell proof.
//!
//! Prints the core's fixed shell line and exits 0. No clock, no
//! RNG, no input: two runs are byte-identical (D-1397 twin-run
//! subject, see harness/twin-run.sh).
//!
//! Schisma embedding (title embedding, 2026-12-19): with the
//! `prove` feature, the binary carries the title's in-situ
//! prover — a `prove` verb (exit 0 PASS / 2 FAIL) and a
//! first-run observe-mode evaluation whose report goes to
//! stderr only, so this binary's stdout stays byte-identical
//! with the prover present, kill-switched, or compiled out.
//! `MAJI_IKI_PROVE=0` skips all in-binary evaluation.

fn main() {
    #[cfg(feature = "prove")]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().map(String::as_str) == Some("prove") {
            std::process::exit(torogao_maji_iki_core::prove::prove_verb());
        }
        torogao_maji_iki_core::prove::first_run_observe();
    }
    println!("{}", torogao_maji_iki_core::SHELL_LINE);
}
