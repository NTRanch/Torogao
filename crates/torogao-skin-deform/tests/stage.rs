//! Host-side gates for torogao-skin-deform:
//! 1. the harness's deformer-approx/1 MLP transcription reproduces
//!    the crate of record's recorded fixture outputs bit-exactly
//!    (via `skin-deform-bench coeff-check`);
//! 2. fixture generation is deterministic (twin gen byte-identical)
//!    and the CPU reference reproduces gen's expected output;
//! 3. the divergence control's perturbed fixture changes the CPU
//!    reference output — the parity comparison can trip.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_skin-deform-bench")
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn tmpdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("skin-deform-{}-{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn run_ok(args: &[&str]) -> String {
    let o = Command::new(exe()).args(args).output().unwrap();
    assert!(
        o.status.success(),
        "command failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn coeff_check_bit_exact() {
    let out = run_ok(&["coeff-check", fixtures().to_str().unwrap()]);
    assert!(out.contains("COEFF_CHECK ALL BIT-EXACT"), "got: {out}");
}

#[test]
fn gen_deterministic_and_reference_reproduces() {
    let d = tmpdir("gen");
    let (f1, e1) = (d.join("f1.bin"), d.join("e1.bin"));
    let (f2, e2) = (d.join("f2.bin"), d.join("e2.bin"));
    run_ok(&["gen", "1397", f1.to_str().unwrap(), e1.to_str().unwrap()]);
    run_ok(&["gen", "1397", f2.to_str().unwrap(), e2.to_str().unwrap()]);
    assert_eq!(
        fs::read(&f1).unwrap(),
        fs::read(&f2).unwrap(),
        "twin gen differs"
    );
    assert_eq!(
        fs::read(&e1).unwrap(),
        fs::read(&e2).unwrap(),
        "twin expected differs"
    );
    let r = d.join("r.bin");
    run_ok(&["reference", f1.to_str().unwrap(), r.to_str().unwrap()]);
    assert_eq!(
        fs::read(&r).unwrap(),
        fs::read(&e1).unwrap(),
        "reference does not reproduce gen's expected output"
    );
}

#[test]
fn perturb_changes_reference_output() {
    let d = tmpdir("perturb");
    let (f, e) = (d.join("f.bin"), d.join("e.bin"));
    run_ok(&["gen", "1397", f.to_str().unwrap(), e.to_str().unwrap()]);
    let pf = d.join("pf.bin");
    run_ok(&["perturb", f.to_str().unwrap(), pf.to_str().unwrap()]);
    let pr = d.join("pr.bin");
    run_ok(&["reference", pf.to_str().unwrap(), pr.to_str().unwrap()]);
    assert_ne!(
        fs::read(&pr).unwrap(),
        fs::read(&e).unwrap(),
        "perturbed reference output equals the unperturbed expected output"
    );
}
