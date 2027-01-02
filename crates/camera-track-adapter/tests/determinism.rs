//! Determinism + CLI contract: the same input converts to a
//! byte-identical frozen clip across runs, and the rate is a
//! mandatory explicit argument (the export carries none).

use std::process::Command;

fn fixture_path(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn convert_is_byte_identical_across_runs_and_rate_is_mandatory() {
    let bin = env!("CARGO_BIN_EXE_camera-track-adapter");
    let dir = std::env::temp_dir().join("camera-track-adapter-determinism");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let out1 = dir.join("a.clip.json");
    let out2 = dir.join("b.clip.json");

    for out in [&out1, &out2] {
        let status = Command::new(bin)
            .args([
                "convert",
                "--rate",
                "24/1",
                &fixture_path("specimen_frames.py"),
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

    // No --rate: usage refusal, exit code 2, nothing written.
    let out3 = dir.join("c.clip.json");
    let status = Command::new(bin)
        .args([
            "convert",
            &fixture_path("specimen_frames.py"),
            out3.to_str().unwrap(),
        ])
        .status()
        .expect("convert runs");
    assert_eq!(status.code(), Some(2), "missing --rate must exit 2");
    assert!(!out3.exists(), "no clip may be written without a rate");
}
