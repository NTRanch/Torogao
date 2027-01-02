//! Validation: the genuine sample actions (the anchor fixtures,
//! sha256-pinned by their own manifest) convert cleanly, carry
//! their values verbatim, and reproduce the independently derived
//! FK expectations in tests/expected/fk_samples.json (generated
//! by tests/parity_check.py, a from-the-census Python
//! re-derivation — not by this crate).

use motiongen_importer::djson::{Value, parse, to_d_json};
use motiongen_importer::emit::convert;
use motiongen_importer::fk::fk_all;
use motiongen_importer::motion::{parse_motion, verify_manifest};
use motiongen_importer::sha256::sha256_hex;

fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn expected(name: &str) -> Value {
    let path = format!("{}/tests/expected/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    parse(&text).unwrap_or_else(|e| panic!("{path} parses: {e}"))
}

#[test]
fn genuine_fixtures_validate_with_contract_facts() {
    for (name, frames) in [("wave.json", 119), ("run.json", 120), ("jump.json", 96)] {
        let doc = parse_motion(&fixture_bytes(name)).unwrap_or_else(|r| panic!("{name}: {r}"));
        assert_eq!(doc.frames(), frames, "{name} frame count");
        assert_eq!(doc.fps, 24.0, "{name} fps");
        assert_eq!((doc.rate_num, doc.rate_den), (24, 1), "{name} rate");
        assert!(doc.provenance.is_some(), "{name} carries provenance");
        assert!(doc.extra_top_level_keys.is_empty(), "{name} extras");
    }
}

#[test]
fn manifest_pins_verify_for_all_genuine_fixtures() {
    let manifest = fixture_bytes("manifest.json");
    for name in ["wave.json", "run.json", "jump.json"] {
        let entry = verify_manifest(&manifest, name, &fixture_bytes(name))
            .unwrap_or_else(|r| panic!("{name}: {r}"));
        assert_eq!(entry.id, name.trim_end_matches(".json"));
    }
}

#[test]
fn conversion_shape_and_provenance_carry() {
    for name in ["wave.json", "run.json", "jump.json"] {
        let bytes = fixture_bytes(name);
        let doc = parse_motion(&bytes).expect("validates");
        let stem = name.trim_end_matches(".json");
        let out = convert(&doc, stem);
        let clip = &out.clip;
        assert_eq!(
            clip.get("format"),
            Some(&Value::Str("torogao-motion-clip/2".to_string()))
        );
        assert_eq!(out.report.channels, 23);
        assert_eq!(out.report.keys, doc.frames() * 23);
        assert_eq!(out.report.band, "tier2-1e-6");
        assert_eq!(out.report.max_roundtrip_error, 0.0);
        // The clip's rig is the hierarchy document's canonical hash.
        let hierarchy_text = to_d_json(&out.report.hierarchy);
        assert_eq!(sha256_hex(hierarchy_text.as_bytes()), out.report.rig);
        assert_eq!(clip.get("rig"), Some(&Value::Str(out.report.rig.clone())));
        // Provenance: block verbatim, source hash over the raw bytes.
        let prov = clip.get("provenance").expect("provenance block");
        assert_eq!(
            prov.get("block"),
            doc.provenance.as_ref(),
            "{name}: provenance block must be carried verbatim"
        );
        assert_eq!(
            prov.get("source_sha256"),
            Some(&Value::Str(sha256_hex(&bytes)))
        );
        // Range and rate.
        let range = clip.get("range").expect("range");
        assert_eq!(range.get("start"), Some(&Value::Int(0)));
        assert_eq!(
            range.get("end"),
            Some(&Value::Int((doc.frames() - 1) as i64))
        );
    }
}

#[test]
fn fk_matches_the_independent_python_derivation() {
    let samples = expected("fk_samples.json");
    for name in ["wave", "run", "jump"] {
        let doc = parse_motion(&fixture_bytes(&format!("{name}.json"))).expect("validates");
        let positions = fk_all(&doc);
        let entry = samples.get(name).expect("samples entry");
        assert_eq!(
            entry.get("frames"),
            Some(&Value::Int(doc.frames() as i64)),
            "{name} frames"
        );
        let table = entry.get("samples").expect("samples table");
        if let Value::Obj(rows) = table {
            assert_eq!(rows.len(), 4, "{name}: four sampled frames");
            for (frame_text, want_frame) in rows {
                let f: usize = frame_text.parse().expect("frame index");
                let want_rows = match want_frame {
                    Value::Arr(r) => r,
                    _ => panic!("sample shape"),
                };
                for j in 0..22 {
                    let want = match &want_rows[j] {
                        Value::Arr(v) => v,
                        _ => panic!("sample joint shape"),
                    };
                    for c in 0..3 {
                        let want_v = want[c].as_f64().expect("sample number");
                        let got_v = positions[f][j][c];
                        assert!(
                            (got_v - want_v).abs() <= 1e-9,
                            "{name} frame {f} joint {j} component {c}: \
                             rust {got_v} vs python {want_v}"
                        );
                    }
                }
            }
        } else {
            panic!("samples table shape");
        }
    }
}

#[test]
fn rig_hashes_are_pinned() {
    // Regression pins, recorded in MOTIONGEN-IMPORTER.md. Each
    // action carries its own fitted rest pose, so each rig hash
    // differs; a change here means the hierarchy document or the
    // canonical writer moved, and that is a format event, not a
    // silent drift.
    for (name, rig) in [
        (
            "wave.json",
            "c60b8bca1792fc93d0093ba3845c47bef4b2ef025277550b2129ba9137e78524",
        ),
        (
            "run.json",
            "e6aa2a49bdb6660c49165f60261d7e302195a950aa6488902f8e98d268b8c2e2",
        ),
        (
            "jump.json",
            "80bc993df3b9a033e946aa1c56f540a198c49dd1b5e9b9fb13e3c219cb51b8d0",
        ),
    ] {
        let doc = parse_motion(&fixture_bytes(name)).expect("validates");
        let out = convert(&doc, name.trim_end_matches(".json"));
        assert_eq!(out.report.rig, rig, "{name} rig");
    }
}

#[test]
fn synthetic_fixture_exercises_absent_provenance_and_rate_30() {
    let doc = parse_motion(&fixture_bytes("synthetic.json")).expect("validates");
    assert_eq!(doc.frames(), 10);
    assert_eq!((doc.rate_num, doc.rate_den), (30, 1));
    assert!(doc.provenance.is_none());
    let out = convert(&doc, "synthetic");
    let prov = out.clip.get("provenance").expect("provenance block");
    assert_eq!(prov.get("block"), Some(&Value::Null));
    assert!(!out.report.provenance_present);
    assert!(
        out.report
            .notes
            .iter()
            .any(|n| n.contains("no provenance block")),
        "the absence must be stated in the report"
    );
}

#[test]
fn fps_rational_forms() {
    // 29.97 -> 2997/100 exactly; exercised through a mutated
    // synthetic document rather than a new fixture file.
    let text = String::from_utf8(fixture_bytes("synthetic.json")).expect("utf8");
    let mut doc = parse(&text).expect("parses");
    if let Value::Obj(fields) = &mut doc {
        for (k, v) in fields.iter_mut() {
            if k == "fps" {
                *v = Value::Float(29.97);
            }
        }
    }
    let parsed = parse_motion(to_d_json(&doc).as_bytes()).expect("validates");
    assert_eq!((parsed.rate_num, parsed.rate_den), (2997, 100));
}
