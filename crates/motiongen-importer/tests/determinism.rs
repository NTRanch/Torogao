//! Determinism + CLI contract: the same input converts to a
//! byte-identical frozen clip across runs, and a manifest pin
//! failure writes nothing and exits 3.

use std::process::Command;

fn fixture_path(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn convert_is_byte_identical_across_runs() {
    let bin = env!("CARGO_BIN_EXE_motiongen-importer");
    let dir = std::env::temp_dir().join("motiongen-importer-determinism");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let out1 = dir.join("a.clip.json");
    let out2 = dir.join("b.clip.json");

    for out in [&out1, &out2] {
        let status = Command::new(bin)
            .args([
                "convert",
                "--manifest",
                &fixture_path("manifest.json"),
                &fixture_path("wave.json"),
                out.to_str().unwrap(),
            ])
            .status()
            .expect("convert runs");
        assert!(status.success(), "convert must succeed");
    }
    let a = std::fs::read(&out1).expect("read a");
    let b = std::fs::read(&out2).expect("read b");
    assert_eq!(a, b, "frozen clip bytes must be identical across runs");
    let text = String::from_utf8(a).expect("utf8");
    assert!(text.contains("\"format\":\"torogao-motion-clip\\/2\""));
}

#[test]
fn manifest_pin_failure_writes_nothing_and_exits_3() {
    let bin = env!("CARGO_BIN_EXE_motiongen-importer");
    let dir = std::env::temp_dir().join("motiongen-importer-tamper");
    std::fs::create_dir_all(&dir).expect("temp dir");
    // A copy of run.json renamed to wave.json: its bytes do not
    // match the wave entry's pin.
    let fake = dir.join("wave.json");
    std::fs::copy(fixture_path("run.json"), &fake).expect("copy fixture");
    let out = dir.join("must-not-exist.clip.json");
    let _ = std::fs::remove_file(&out);
    let output = Command::new(bin)
        .args([
            "convert",
            "--manifest",
            &fixture_path("manifest.json"),
            fake.to_str().unwrap(),
            out.to_str().unwrap(),
        ])
        .output()
        .expect("convert runs");
    assert_eq!(output.status.code(), Some(3), "pin failure must exit 3");
    assert!(!out.exists(), "no clip may be written on a pin failure");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("MGIN-PROVENANCE-HASH"),
        "stderr names the refusal: {stderr}"
    );
}
