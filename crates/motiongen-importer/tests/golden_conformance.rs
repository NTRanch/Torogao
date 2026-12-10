//! Conformance: this crate's canonical writer + SHA-256 must
//! reproduce torogao-format's own golden freeze hashes. The
//! golden documents are the format owner's test vectors, copied
//! verbatim from `crates/torogao-format/tests/golden/motion-clip-2/`
//! in the torogao mirror (the same copies the camera-track
//! adapter gates against).

use motiongen_importer::djson::{parse, to_d_json};
use motiongen_importer::sha256::sha256_hex;

fn golden(name: &str) -> String {
    let path = format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

#[test]
fn golden_freeze_hashes_reproduce() {
    for name in [
        "minimal.clip.json",
        "loop-hold.clip.json",
        "fac.clip.json",
        "pose.clip.json",
        "shader.clip.json",
    ] {
        let text = golden(name);
        let mut doc = parse(&text).unwrap_or_else(|e| panic!("{name} parses: {e}"));
        let recorded = match doc.get("freeze").and_then(|f| f.get("sha256")) {
            Some(motiongen_importer::djson::Value::Str(s)) => s.clone(),
            _ => panic!("{name} carries no freeze sha256"),
        };
        doc.remove_field("freeze");
        let canonical = to_d_json(&doc);
        let computed = sha256_hex(canonical.as_bytes());
        assert_eq!(computed, recorded, "{name}: freeze hash mismatch");
        // Canonicalisation is a fixed point.
        let reparsed = parse(&canonical).expect("canonical text reparses");
        assert_eq!(to_d_json(&reparsed), canonical, "{name}: not a fixed point");
    }
}
