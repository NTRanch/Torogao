//! Admitted-clips registry battery (gap G-5): half
//! validation, half adversarial. The committed registry is
//! tested structurally (48 seeded entries reconciled against
//! the admission record's shape); the admission gate itself
//! is tested against a synthetic registry built over clips
//! frozen in-test, so the gate's hash law is exercised end
//! to end. The end-to-end run over the 48 real frozen fleet
//! clips is a lane gate recorded in the G-5 record, run
//! through the `motion-clip-check --admitted` surface.

use serde_json::{Value, json};

use torogao_format::clip_registry::{
    RegistryEntry, admit_for_playback, embedded_registry, parse_registry, registry_entries_digest,
};
use torogao_format::error::TorogaoError;
use torogao_format::motion_clip::freeze_document;
use torogao_format::motion_clip_eval::parse_clip2_admitted;

const FLEET_RIG: &str = "0aafc5ef8bab9d5f68ed04986ea3eca4a6c5f9fe7dcfa2d2c22df7d6bbf37a53";
const OTHER_RIG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn working_clip(name: &str, rig: &str) -> Value {
    json!({
        "format": "torogao-motion-clip/2",
        "name": name,
        "rig": rig,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 24},
        "loop": null,
        "channels": [{
            "target": {"kind": "joint", "name": "Hips", "property": "translation"},
            "keys": [
                {"frame": 0, "interp": "step", "key_type": "keyframe", "value": [0.0, 1.0, 0.0]},
                {"frame": 24, "interp": "step", "key_type": "keyframe", "value": [0.0, 1.0, 0.0]},
            ],
        }],
        "op_log": [{"actor": "human", "op": "author fixture", "seq": 0, "session": "registry-tests"}],
    })
}

fn frozen_bytes(name: &str, rig: &str) -> (Vec<u8>, String) {
    let frozen = freeze_document(&working_clip(name, rig), "test compiler", "tier2-1e-6")
        .expect("freeze works");
    let hash = frozen["freeze"]["sha256"].as_str().unwrap().to_string();
    (serde_json::to_vec(&frozen).unwrap(), hash)
}

fn registry_json(entries: &[RegistryEntry], version: u64) -> Vec<u8> {
    let digest = registry_entries_digest(entries);
    let doc = json!({
        "format": "torogao-admitted-clips/1",
        "version": version,
        "registry": "test-registry",
        "rig": FLEET_RIG,
        "source": "clip_registry.rs tests",
        "digest": digest,
        "clips": entries
            .iter()
            .map(|e| json!({"name": e.name, "sha256": e.sha256}))
            .collect::<Vec<_>>(),
        "exclusions": [],
    });
    serde_json::to_vec(&doc).unwrap()
}

fn synthetic_registry() -> (torogao_format::clip_registry::ClipRegistry, Vec<u8>, String) {
    let (clip_bytes, hash) = frozen_bytes("test/clip/admitted", FLEET_RIG);
    let entries = vec![RegistryEntry {
        name: "test/clip/admitted".to_string(),
        sha256: hash.clone(),
    }];
    let registry = parse_registry(&registry_json(&entries, 1)).expect("registry parses");
    (registry, clip_bytes, hash)
}

fn assert_err(error: &TorogaoError, code: &str, names: &[&str]) {
    assert_eq!(error.code(), code, "error was {error}");
    for name in names {
        assert!(
            error.message().contains(name),
            "refusal {error} does not name {name:?}"
        );
    }
}

// ----------------------------------------------------------------
// Validation half
// ----------------------------------------------------------------

#[test]
fn embedded_registry_reconciles_with_the_admission_record() {
    let registry = embedded_registry().expect("committed registry parses");
    assert_eq!(registry.version, 1);
    assert_eq!(registry.registry, "fleet-minimum");
    assert_eq!(registry.rig, FLEET_RIG);
    // 48 seeded clips: 16 characters x the 3-clip minimum set.
    assert_eq!(registry.len(), 48);
    let girls = [
        "alma",
        "cordelia",
        "kaisa",
        "katya",
        "lana",
        "lux",
        "manon",
        "maren",
        "prima",
        "sable",
        "sadie",
        "sloane",
        "valentina",
        "vivienne",
        "yuna",
        "zuzana",
    ];
    for girl in girls {
        for clip in ["idle_breath", "blink_look", "mouth_patterns"] {
            let name = format!("fleet/{girl}/{clip}");
            assert!(registry.lookup(&name).is_some(), "missing entry {name}");
        }
    }
    // Spot-check one admission identity against the record
    // of record (fleet-buildout ANIMATION-RECORD section 3).
    let alma_idle = registry.lookup("fleet/alma/idle_breath").unwrap();
    assert_eq!(
        alma_idle.sha256,
        "bdb57ef70184f2434fde5ae278e699f8406532328c66b7ca6fe50b36cbfb663c"
    );
    // The MoonDeep sets are named exclusions, not entries.
    assert_eq!(registry.exclusions.len(), 3);
    assert!(registry.lookup("moondeep/solenne/idle_breath").is_none());
    assert!(
        registry
            .exclusions
            .iter()
            .any(|e| e.name.contains("solenne") && e.reason.contains("MoonDeep"))
    );
}

#[test]
fn admitted_clip_passes_the_gate_and_evaluates() {
    let (registry, clip_bytes, _) = synthetic_registry();
    let report = admit_for_playback(&clip_bytes, &registry, 1).expect("admitted");
    assert_eq!(report.name, "test/clip/admitted");
    let clip = parse_clip2_admitted(&clip_bytes, &registry, 1).expect("playback parse");
    assert_eq!(clip.name, "test/clip/admitted");
    assert_eq!(clip.channels.len(), 1);
}

#[test]
fn registry_digest_recomputes_from_entries() {
    let (registry, _, _) = synthetic_registry();
    assert_eq!(registry_entries_digest(&registry.entries), registry.digest);
}

// ----------------------------------------------------------------
// Adversarial half
// ----------------------------------------------------------------

#[test]
fn unlisted_clip_refused_by_name_and_registry_version() {
    let (registry, _, _) = synthetic_registry();
    let (bytes, _) = frozen_bytes("test/clip/stranger", FLEET_RIG);
    let error = admit_for_playback(&bytes, &registry, 1).unwrap_err();
    assert_err(
        &error,
        "TG-REGISTRY-NOT-ADMITTED",
        &["test/clip/stranger", "test-registry", "version 1"],
    );
    // And it never reaches evaluation.
    assert!(parse_clip2_admitted(&bytes, &registry, 1).is_err());
}

#[test]
fn listed_name_with_wrong_hash_refused() {
    let (registry, _, _) = synthetic_registry();
    // Same name, different content (a different range makes
    // a different freeze hash).
    let mut doc = working_clip("test/clip/admitted", FLEET_RIG);
    doc["range"] = json!({"start": 0, "end": 12});
    doc["channels"][0]["keys"] = json!([
        {"frame": 0, "interp": "step", "key_type": "keyframe", "value": [0.0, 1.0, 0.0]},
        {"frame": 12, "interp": "step", "key_type": "keyframe", "value": [0.0, 1.0, 0.0]},
    ]);
    let frozen = freeze_document(&doc, "test compiler", "tier2-1e-6").unwrap();
    let bytes = serde_json::to_vec(&frozen).unwrap();
    let error = admit_for_playback(&bytes, &registry, 1).unwrap_err();
    assert_err(
        &error,
        "TG-REGISTRY-HASH-MISMATCH",
        &["test/clip/admitted", "version 1"],
    );
}

#[test]
fn unfrozen_clip_refused_even_under_a_listed_name() {
    let (registry, _, _) = synthetic_registry();
    let bytes = serde_json::to_vec(&working_clip("test/clip/admitted", FLEET_RIG)).unwrap();
    let error = admit_for_playback(&bytes, &registry, 1).unwrap_err();
    assert_err(&error, "TG-REGISTRY-NOT-FROZEN", &["test/clip/admitted"]);
}

#[test]
fn registry_version_mismatch_refused_by_name() {
    let (registry, clip_bytes, _) = synthetic_registry();
    let error = admit_for_playback(&clip_bytes, &registry, 2).unwrap_err();
    assert_err(
        &error,
        "TG-REGISTRY-VERSION-MISMATCH",
        &["test/clip/admitted", "version 1", "version 2"],
    );
}

#[test]
fn rig_mismatch_refused_by_name() {
    let (registry, _, _) = synthetic_registry();
    let (bytes, _) = frozen_bytes("test/clip/admitted", OTHER_RIG);
    let error = admit_for_playback(&bytes, &registry, 1).unwrap_err();
    assert_err(&error, "TG-REGISTRY-RIG-MISMATCH", &["test/clip/admitted"]);
}

#[test]
fn edited_registry_entry_fails_the_digest_gate() {
    let (_, _, hash) = synthetic_registry();
    let entries = vec![RegistryEntry {
        name: "test/clip/admitted".to_string(),
        sha256: hash,
    }];
    let mut doc: Value = serde_json::from_slice(&registry_json(&entries, 1)).unwrap();
    // Edit an entry without regenerating the digest.
    doc["clips"][0]["sha256"] =
        json!("0000000000000000000000000000000000000000000000000000000000000000");
    let error = parse_registry(&serde_json::to_vec(&doc).unwrap()).unwrap_err();
    assert_eq!(error.code(), "TG-REGISTRY-DIGEST", "error was {error}");
}

#[test]
fn unsorted_registry_entries_refused() {
    let entries = vec![
        RegistryEntry {
            name: "test/clip/b".to_string(),
            sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
        },
        RegistryEntry {
            name: "test/clip/a".to_string(),
            sha256: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string(),
        },
    ];
    let error = parse_registry(&registry_json(&entries, 1)).unwrap_err();
    assert_eq!(error.code(), "TG-REGISTRY-ENTRY-ORDER", "error was {error}");
}

#[test]
fn excluded_moondeep_name_is_not_admission() {
    let registry = embedded_registry().unwrap();
    // A frozen clip carrying an excluded set's name pattern
    // still refuses: exclusions document, they never admit.
    let (bytes, _) = frozen_bytes("moondeep/solenne/idle_breath", FLEET_RIG);
    let error = admit_for_playback(&bytes, &registry, 1).unwrap_err();
    assert_err(
        &error,
        "TG-REGISTRY-NOT-ADMITTED",
        &["moondeep/solenne/idle_breath", "fleet-minimum"],
    );
}
