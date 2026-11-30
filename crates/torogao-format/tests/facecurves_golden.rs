//! Verdict-parity gates for the `torogao-facecurves/1`
//! Rust port against the corpus of record — the same corpus
//! the Python tooling of record gated on (22/22, controls
//! 12/12), plus the Wrenna lip-sync track added by the
//! 2026-11-29 re-freeze ruling. The port supersedes the
//! Python only if every verdict here reproduces: the HV
//! documents validate clean, their first-of-record freeze
//! hashes reproduce exactly, the frozen forms the Python
//! wrote are byte-identical to the frozen forms this port
//! writes, the Wrenna track validates and reproduces its
//! canonical hash while its superseded integer-provenance
//! form refuses, and all twelve planted controls refuse
//! with the same codes.

use sha2::{Digest, Sha256};
use torogao_format::facecurves::{
    freeze_document, freeze_hash, load_document, validate_document, validate_facecurves,
};
use torogao_format::jsonfmt::to_d_json;

/// The compiler stamp the HV documents were frozen with.
const COMPILER: &str = "facecurves-check 1 (2026-11-29)";
/// The band class the HV documents were frozen under.
const BAND: &str = "exact-f32-values";

fn golden_dir() -> String {
    format!("{}/tests/golden/facecurves-1", env!("CARGO_MANIFEST_DIR"))
}

fn read_bytes(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/{name}", golden_dir()))
        .unwrap_or_else(|error| panic!("read {name}: {error}"))
}

fn read_doc(name: &str) -> serde_json::Value {
    load_document(&read_bytes(name)).unwrap_or_else(|error| panic!("load {name}: {error}"))
}

fn trimmed(text: &[u8]) -> &[u8] {
    text.strip_suffix(b"\n").unwrap_or(text)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// One HV document's full gate set, mirroring the Python
/// gate run line for line.
fn hv_gates(stem: &str, file_sha256: &str, freeze_sha256: &str) {
    let bytes = read_bytes(&format!("{stem}.facecurves.json"));
    assert_eq!(
        sha256_hex(&bytes),
        file_sha256,
        "{stem}: file hash of record"
    );
    let report = validate_facecurves(&bytes).expect("validates clean");
    assert_eq!(report.channels, 36, "{stem}: channels");
    assert_eq!(report.values, 64_800, "{stem}: values");
    assert_eq!(report.fps, 24, "{stem}: fps");
    assert_eq!(report.frame_count, 1800, "{stem}: frames");
    assert_eq!(
        report.freeze_sha256, None,
        "{stem}: the source carries no freeze"
    );

    let doc = read_doc(&format!("{stem}.facecurves.json"));
    let frozen = freeze_document(&doc, COMPILER, BAND).expect("freezes");
    assert_eq!(
        frozen["freeze"]["sha256"].as_str().expect("freeze hash"),
        freeze_sha256,
        "{stem}: the first-of-record freeze hash reproduces"
    );
    // Twin freeze is byte-identical.
    let frozen_again = freeze_document(&doc, COMPILER, BAND).expect("freezes again");
    assert_eq!(
        to_d_json(&frozen),
        to_d_json(&frozen_again),
        "{stem}: twin freeze"
    );
    // The frozen form this port writes is byte-identical to
    // the frozen form the Python tooling of record wrote.
    let python_frozen = read_bytes(&format!("{stem}.frozen.json"));
    assert_eq!(
        to_d_json(&frozen).as_bytes(),
        trimmed(&python_frozen),
        "{stem}: frozen bytes match the Python tooling's"
    );
    // The committed frozen form re-validates, hash in hand.
    let committed = validate_facecurves(&python_frozen).expect("the frozen form validates");
    assert_eq!(
        committed.freeze_sha256.as_deref(),
        Some(freeze_sha256),
        "{stem}: frozen re-validation"
    );
    // Evaluation equivalence: every value, exact — the
    // reader's per-frame semantics make this the whole
    // equivalence question.
    let mut compared: usize = 0;
    let mut differing: usize = 0;
    let mut max_delta: f64 = 0.0;
    for channel in doc["channels"].as_array().expect("channels") {
        let name = channel["name"].as_str().expect("channel name");
        let frozen_channel = frozen["channels"]
            .as_array()
            .expect("frozen channels")
            .iter()
            .find(|c| c["name"].as_str() == Some(name))
            .expect("the frozen form carries the channel");
        for (a, b) in channel["values"]
            .as_array()
            .expect("values")
            .iter()
            .zip(frozen_channel["values"].as_array().expect("frozen values"))
        {
            compared += 1;
            let delta = (a.as_f64().expect("number") - b.as_f64().expect("number")).abs();
            if delta != 0.0 {
                differing += 1;
            }
            max_delta = max_delta.max(delta);
        }
    }
    assert_eq!(compared, 64_800, "{stem}: equivalence count");
    assert_eq!(differing, 0, "{stem}: equivalence differing");
    assert_eq!(max_delta, 0.0, "{stem}: equivalence max delta");
}

#[test]
fn prima_verdicts_reproduce() {
    hv_gates(
        "prima",
        "cbbf5032ed570bf43e0bcf6ff3734f855d4bd50fa8d9e898d4d10b9abd53866c",
        "468e51547d11ac36919bbe51dcf6f21927f1c4e17d81d89373443a2ce09eb509",
    );
}

#[test]
fn lux_verdicts_reproduce() {
    hv_gates(
        "lux",
        "1461269a71a14440943b7222b555d45795ed92b1807218147ebbcf6cd0aa6248",
        "d2aa5d0183595022a34f584c9ef0de474838a733bc57bc7c90b47c23cd7037be",
    );
}

#[test]
fn wrenna_track_validates_and_its_canonical_hash_reproduces() {
    let bytes = read_bytes("wrenna-line1.facecurves.json");
    assert_eq!(
        sha256_hex(&bytes),
        "0501ab9efd412e127b28159da6628cbfc3a4550f3d745b2184d8972ce73eafff",
        "the re-frozen track's file hash of record"
    );
    let report = validate_facecurves(&bytes).expect("the track validates");
    assert_eq!(report.channels, 13);
    assert_eq!(report.values, 4_186);
    assert_eq!(report.fps, 30);
    assert_eq!(report.frame_count, 322);
    assert_eq!(
        report.freeze_sha256, None,
        "the track carries no freeze block"
    );
    // Its freeze of record is the hash record in build3's
    // FREEZE.json: the canonical-form hash must reproduce.
    let doc = read_doc("wrenna-line1.facecurves.json");
    assert_eq!(
        freeze_hash(&doc),
        "5cc083954ebd60837ca71f09611c6fdf60b6c34609875b0b673af4f5f3a9795c",
        "the validator canonical-form freeze hash reproduces"
    );
}

#[test]
fn wrenna_superseded_integer_provenance_refuses() {
    // The pre-ruling form of the same track, retained as the
    // refusal case: provenance values typed as integers.
    let bytes = read_bytes("wrenna-line1.superseded.json");
    assert_eq!(
        sha256_hex(&bytes),
        "fbd5b17f74c6453c50d8ebad060c44cd39122aaaa71113e53cb8c9bd4bbf71a0",
        "the superseded track's file hash of record"
    );
    assert_eq!(
        validate_facecurves(&bytes)
            .expect_err("the superseded track must refuse")
            .code(),
        "TG-FACE-WRONG-TYPE"
    );
}

/// The twelve planted controls of record, mutated from the
/// Prima document exactly as the Python gate run built
/// them, each refused with the same code.
#[test]
fn the_twelve_planted_controls_refuse_with_the_codes_of_record() {
    let base = read_doc("prima.facecurves.json");
    let mut cases: Vec<(serde_json::Value, &str)> = Vec::new();

    let mut mutant = base.clone();
    mutant["format"] = serde_json::json!("torogao-facecurves/2");
    cases.push((mutant, "TG-FACE-FORMAT"));

    let mut mutant = base.clone();
    mutant["fps"] = serde_json::json!(0);
    cases.push((mutant, "TG-FACE-FPS-ZERO"));

    let mut mutant = base.clone();
    mutant["fps"] = serde_json::json!(24.0);
    cases.push((mutant, "TG-FACE-WRONG-TYPE"));

    let mut mutant = base.clone();
    mutant["frame_count"] = serde_json::json!(1799);
    cases.push((mutant, "TG-FACE-LENGTH-MISMATCH"));

    let mut mutant = base.clone();
    mutant["channels"][0]["values"]
        .as_array_mut()
        .expect("values")
        .pop();
    cases.push((mutant, "TG-FACE-LENGTH-MISMATCH"));

    let mut mutant = base.clone();
    mutant["channels"][0]["values"][0] = serde_json::json!(1.5);
    cases.push((mutant, "TG-FACE-VALUE-RANGE"));

    let mut mutant = base.clone();
    mutant["channels"][0]["values"][0] = serde_json::json!(-0.1);
    cases.push((mutant, "TG-FACE-VALUE-RANGE"));

    let mut mutant = base.clone();
    let first = mutant["channels"][0].clone();
    mutant["channels"]
        .as_array_mut()
        .expect("channels")
        .push(first);
    cases.push((mutant, "TG-FACE-DUPLICATE-CHANNEL"));

    let mut mutant = base.clone();
    mutant["channels"][0]["kind"] = serde_json::json!("joint");
    cases.push((mutant, "TG-FACE-CHANNEL-KIND"));

    let mut mutant = base.clone();
    mutant["channels"][0]["values"][0] = serde_json::json!(true);
    cases.push((mutant, "TG-FACE-WRONG-TYPE"));

    let mut mutant = base;
    mutant["freeze"] = serde_json::json!({
        "sha256": "0".repeat(64),
        "compiler": "x",
        "band": "y",
    });
    cases.push((mutant, "TG-FACE-FREEZE-MISMATCH"));

    assert_eq!(cases.len(), 11, "eleven controls mutate the document");
    for (mutant, code) in &cases {
        let bytes = serde_json::to_vec(mutant).expect("the mutant serializes");
        assert_eq!(
            validate_facecurves(&bytes)
                .expect_err("the control must refuse")
                .code(),
            *code
        );
        // The document-level path agrees (the NaN control
        // below exists only at the byte level).
        assert_eq!(
            validate_document(mutant)
                .expect_err("the control must refuse")
                .code(),
            *code
        );
    }

    // The twelfth control is a raw-bytes case: a NaN literal
    // no serializer will emit.
    let raw = br#"{"format":"torogao-facecurves/1","fps":24,"frame_count":1,"channels":[{"name":"x","kind":"blendshape","values":[NaN]}]}"#;
    assert_eq!(
        validate_facecurves(raw)
            .expect_err("the control must refuse")
            .code(),
        "TG-FACE-NONFINITE"
    );
}
