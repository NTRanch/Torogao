//! Admitted-clips registry battery (gap G-5; version-2
//! re-freeze 2026-12-12): half validation, half adversarial.
//! The committed registries are tested structurally (the
//! fleet registry's 98 entries and the sibling sau-mixamo /
//! moondeep registries reconciled against their records of
//! record); the admission gate itself is tested against a
//! synthetic registry built over clips frozen in-test, so
//! the gate's hash law is exercised end to end. The
//! end-to-end run over the 157 real frozen clips of the v2
//! population is a lane gate recorded in the G-5 record, run
//! through the `motion-clip-check --admitted` surface.

use serde_json::{Value, json};

use torogao_format::clip_registry::{
    RegistryEntry, admit_for_playback, embedded_registry, moondeep_registry, parse_registry,
    registry_entries_digest, sau_mixamo_registry,
};
use torogao_format::error::TorogaoError;
use torogao_format::motion_clip::freeze_document;
use torogao_format::motion_clip_eval::parse_clip2_admitted;

const FLEET_RIG: &str = "0aafc5ef8bab9d5f68ed04986ea3eca4a6c5f9fe7dcfa2d2c22df7d6bbf37a53";
const MIXAMO_RIG: &str = "6f7a8ef06b07c2584206c4be72fb1c726a4a430521809e28fb8b9d4f99514924";
const MOONDEEP_RIG: &str = "eac603ddfa583dbc49bfae1279cf103b42db0770f96dcc33ba51c04fc2c66bfb";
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
    // Version 2 re-freeze (2026-12-12): the 48 version-1
    // entries carried unchanged, plus the 50 SAU fleet-panel
    // bindings admitted under this registry's rig.
    assert_eq!(registry.version, 2);
    assert_eq!(registry.registry, "fleet-minimum");
    assert_eq!(registry.rig, FLEET_RIG);
    assert_eq!(registry.len(), 98);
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
    // The version-1 admission identities are unchanged in
    // version 2 (spot-check against the record of record,
    // fleet-buildout ANIMATION-RECORD section 3).
    let alma_idle = registry.lookup("fleet/alma/idle_breath").unwrap();
    assert_eq!(
        alma_idle.sha256,
        "bdb57ef70184f2434fde5ae278e699f8406532328c66b7ca6fe50b36cbfb663c"
    );
    // The 50 SAU panel bindings (sau-retarget RECORD section
    // 5) are entries now, not refusals.
    let panel_entries = registry
        .entries
        .iter()
        .filter(|e| e.name.starts_with("sau_") && e.name.ends_with("_panel"))
        .count();
    assert_eq!(panel_entries, 50);
    let bj_panel = registry.lookup("sau_bj_f_rar_panel").unwrap();
    assert_eq!(
        bj_panel.sha256,
        "f2b0ab5700ea3975f17ccd435aa1248ecb71faf37563f8d44d858dda2d0f45b1"
    );
    // The MoonDeep sets are still not entries here; the
    // exclusions now point at the sibling moondeep registry
    // that carries them since the re-freeze.
    assert_eq!(registry.exclusions.len(), 4);
    assert!(registry.lookup("moondeep/solenne/idle_breath").is_none());
    assert!(
        registry
            .exclusions
            .iter()
            .any(|e| e.name.contains("solenne") && e.reason.contains("moondeep registry"))
    );
}

#[test]
fn sau_mixamo_registry_reconciles_with_the_retarget_record() {
    let registry = sau_mixamo_registry().expect("committed sau-mixamo registry parses");
    assert_eq!(registry.version, 2);
    assert_eq!(registry.registry, "sau-mixamo");
    assert_eq!(registry.rig, MIXAMO_RIG);
    // 50 full-rig SAU clips (sau-retarget RECORD section 5).
    assert_eq!(registry.len(), 50);
    assert_eq!(registry_entries_digest(&registry.entries), registry.digest);
    let bj = registry.lookup("sau_bj_f_rar").unwrap();
    assert_eq!(
        bj.sha256,
        "e98157cbf8313ff05dfdd9de8fe39c6cc23bf77c9b42aeda28bdd404d71049a0"
    );
}

#[test]
fn moondeep_registry_reconciles_with_the_admitted_library() {
    let registry = moondeep_registry().expect("committed moondeep registry parses");
    assert_eq!(registry.version, 2);
    assert_eq!(registry.registry, "moondeep");
    assert_eq!(registry.rig, MOONDEEP_RIG);
    // The three admitted minimum sets of record: Solenne,
    // Wrenna, Sable x the 3-clip minimum set (ANIMATION-
    // RECORD section 1, HAVE-verified by hash).
    assert_eq!(registry.len(), 9);
    assert_eq!(registry_entries_digest(&registry.entries), registry.digest);
    for girl in ["solenne", "wrenna", "sable"] {
        for clip in ["idle_breath", "blink_look", "mouth_patterns"] {
            let name = format!("moondeep/{girl}/{clip}");
            assert!(registry.lookup(&name).is_some(), "missing entry {name}");
        }
    }
    // Spot-check the control hash of record (Solenne idle,
    // ANIMATION-RECORD section 1).
    let solenne_idle = registry.lookup("moondeep/solenne/idle_breath").unwrap();
    assert_eq!(
        solenne_idle.sha256,
        "253ac4edae4e616d5dcd11cb166998028a04a593bddb0495fddffa02095c2b51"
    );
    // The rest of tranche 1 was never part of the admitted
    // minimum sets and is not carried.
    assert!(registry.lookup("moondeep/petra/idle_breath").is_none());
    assert!(registry.lookup("moondeep/solenne/vow_of_the_guard").is_none());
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
    // still refuses in THIS registry: exclusions document,
    // they never admit. (The real MoonDeep clips admit under
    // the sibling moondeep registry, on the MoonDeep rig.)
    let (bytes, _) = frozen_bytes("moondeep/solenne/idle_breath", FLEET_RIG);
    let error = admit_for_playback(&bytes, &registry, 2).unwrap_err();
    assert_err(
        &error,
        "TG-REGISTRY-NOT-ADMITTED",
        &["moondeep/solenne/idle_breath", "fleet-minimum"],
    );
}

#[test]
fn sibling_registries_refuse_each_others_rigs_by_name() {
    // A Mixamo-rig clip under the MoonDeep registry refuses
    // on rig, and a MoonDeep-rig clip under the SAU registry
    // refuses on rig: one registry binds exactly one rig.
    let (mixamo_bytes, _) = frozen_bytes("sau_like/clip", MIXAMO_RIG);
    let error = admit_for_playback(&mixamo_bytes, &moondeep_registry().unwrap(), 2).unwrap_err();
    assert_err(&error, "TG-REGISTRY-RIG-MISMATCH", &["sau_like/clip", "moondeep"]);
    let (moondeep_bytes, _) = frozen_bytes("moondeep_like/clip", MOONDEEP_RIG);
    let error = admit_for_playback(&moondeep_bytes, &sau_mixamo_registry().unwrap(), 2).unwrap_err();
    assert_err(
        &error,
        "TG-REGISTRY-RIG-MISMATCH",
        &["moondeep_like/clip", "sau-mixamo"],
    );
}
