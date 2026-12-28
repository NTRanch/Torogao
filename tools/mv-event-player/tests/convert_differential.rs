//! Differential gate for the `convert` bin vs the Python
//! `convert.py` original's captured ground truth. Requires
//! KC3_GT_DIR / KC3_FIX_DIR (see the torogao-cliplib differential
//! suite); without them the test skips with a warning and a green
//! run is NOT a pass.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn convert_differential() {
    let (Ok(gt), Ok(fix)) = (std::env::var("KC3_GT_DIR"), std::env::var("KC3_FIX_DIR")) else {
        eprintln!("KC3_GT_DIR/KC3_FIX_DIR unset — differential SKIPPED (not a pass)");
        return;
    };
    let (gt, fix) = (PathBuf::from(gt), PathBuf::from(fix));
    let tmp = std::env::temp_dir().join(format!("kc3-mv-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    for (root, gt_pack, stdout_name) in [
        ("mv_game", "mv_pack.json", "mv.stdout"),
        ("mz_game", "mz_pack.json", "mz.stdout"),
    ] {
        let outp = tmp.join(gt_pack);
        let o = Command::new(env!("CARGO_BIN_EXE_convert"))
            .args([fix.join(root).to_str().unwrap(), outp.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(
            o.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(
            String::from_utf8(o.stdout).unwrap(),
            std::fs::read_to_string(gt.join(stdout_name)).unwrap()
        );
        assert_eq!(
            std::fs::read(&outp).unwrap(),
            std::fs::read(gt.join(gt_pack)).unwrap(),
            "{gt_pack} bytes differ from Python GT"
        );
    }
    // refusal: no data tree under the root
    let o = Command::new(env!("CARGO_BIN_EXE_convert"))
        .args([
            fix.to_str().unwrap(),
            tmp.join("none.json").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(o.stderr).unwrap(),
        std::fs::read_to_string(gt.join("mv_refuse.stderr")).unwrap()
    );
}
