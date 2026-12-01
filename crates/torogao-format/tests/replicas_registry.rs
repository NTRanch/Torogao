//! The `ache-replicas/1` drift gate, run against the
//! committed registry artefact: the artefact must parse,
//! validate, carry the fleet census of record, and carry
//! the Kraken discrepancy note verbatim. Planted edits —
//! to the entry payload, to the digest, and to a gate
//! verdict — must each trip the gate by name.

use torogao_format::replicas::{entries_digest, parse_registry, validate_registry};

const KRAKEN_NOTE: &str = "Discrepancy flagged for the Owner's morning review: ache's coverage table lists the Kraken with a Vibrate function, but Lovense's own specification carriers describe a manual, single-use TPE masturbation egg with NO electronics and no motor (playlovetoys.ca technical specifications: 'Operation: Manual stroking and pressure control; no electronics'). The replica carries ache's channel because the registry is keyed to ache's reported-function contract (plan section 3), and models the physical egg at its published at-rest size; the mismatch is ache-side data, recorded here rather than silently resolved either way.";

fn committed_text() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/ache-replicas/1.json");
    std::fs::read_to_string(path).expect("committed registry artefact exists")
}

#[test]
fn committed_registry_is_the_fleet_of_record() {
    let registry = parse_registry(&committed_text()).expect("artefact parses");
    let summary = validate_registry(&registry).expect("artefact validates");
    assert_eq!(summary.entries, 40);
    assert_eq!(summary.distinct_toys, 37);
    // The fleet census: every entry gated PASS, and the
    // size-variant toy (Hush 2) carries four entries.
    let hush: Vec<_> = registry
        .entries
        .iter()
        .filter(|entry| entry.toy == "Hush 2")
        .collect();
    assert_eq!(hush.len(), 4);
    assert!(
        registry
            .entries
            .iter()
            .all(|entry| entry.gate_status == "PASS")
    );
}

#[test]
fn kraken_note_is_carried_verbatim() {
    let registry = parse_registry(&committed_text()).expect("artefact parses");
    let kraken: Vec<_> = registry
        .entries
        .iter()
        .filter(|entry| entry.toy == "Kraken")
        .collect();
    assert_eq!(kraken.len(), 1);
    assert_eq!(kraken[0].note.as_deref(), Some(KRAKEN_NOTE));
}

#[test]
fn planted_entry_edit_trips_the_drift_gate() {
    // Plant: widen one channel range in the parsed payload
    // without regenerating the digest.
    let mut registry = parse_registry(&committed_text()).expect("artefact parses");
    registry.entries[0].channels[0].range[1] += 1;
    let failures = validate_registry(&registry).expect_err("planted edit must trip the gate");
    assert!(
        failures
            .iter()
            .any(|failure| failure.contains("digest mismatch")),
        "failure names the digest gate: {failures:?}"
    );
}

#[test]
fn planted_digest_edit_trips_the_drift_gate() {
    // Plant: rewrite the stored digest itself.
    let mut registry = parse_registry(&committed_text()).expect("artefact parses");
    let computed = entries_digest(&registry.entries);
    registry.digest = "f".repeat(64);
    assert_ne!(registry.digest, computed);
    let failures = validate_registry(&registry).expect_err("planted digest must trip the gate");
    assert!(
        failures
            .iter()
            .any(|failure| failure.contains("digest mismatch")),
        "failure names the digest gate: {failures:?}"
    );
}

#[test]
fn planted_gate_verdict_edit_is_named() {
    // Plant: flip one verdict and re-stamp the digest, so
    // only the per-entry gate check can catch it — by name.
    let mut registry = parse_registry(&committed_text()).expect("artefact parses");
    registry.entries[0].gate_status = "FAIL".to_string();
    let label = registry.entries[0].toy.clone();
    registry.digest = entries_digest(&registry.entries);
    let failures = validate_registry(&registry).expect_err("planted verdict must fail");
    assert!(
        failures.iter().any(|failure| failure.contains(&label)),
        "failure names the toy: {failures:?}"
    );
}
