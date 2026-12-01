//! G-P1 gate battery (G-P0 DESIGN section 10.1). Every gate
//! ships its positive control: each refusal class is exercised
//! by a planted bad input that must be refused by name, beside
//! the positive cases that must pass — a validator that
//! refused everything would pass the refusal tests and fail
//! these.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use torogao_prop::canon::{canonical_string, freeze_hex, parse_document};
use torogao_prop::catalogue::{self, Provenance};
use torogao_prop::level::load_level_props;
use torogao_prop::resolve::{resolve_grips, resolve_template};
use torogao_prop::scene::{place_prop, trace_hash};
use torogao_prop::sheet::render_sheet;
use torogao_prop::validate::{validate_document, validate_record, validate_template};

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture {name}: {e}"));
    parse_document(&text).unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

fn longsword() -> Value {
    fixture("vesper-longsword.record.json")
}

fn provenance() -> Provenance {
    Provenance {
        source_workflow: "prop-system-gp1-20261201".to_string(),
        record: "BUILD-GP1-RECORD.md".to_string(),
        date: "2026-12-01".to_string(),
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("torogao-prop-gates-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn code_of<T>(result: &torogao_prop::R<T>) -> String {
    match result {
        Ok(_) => panic!("expected a refusal, got Ok"),
        Err(e) => e.code.clone(),
    }
}

// ----------------------------------------------------------------
// Positive controls: the valid documents validate.
// ----------------------------------------------------------------

#[test]
fn valid_documents_validate() {
    validate_record(&longsword()).expect("longsword record");
    validate_record(&fixture("stall-frame.record.json")).expect("stall record");
    validate_record(&fixture("bench-device.record.json")).expect("device record");
    validate_template(&fixture("walking-staff.template.json")).expect("staff template");
    validate_document(&longsword()).expect("dispatch on record");
    validate_document(&fixture("walking-staff.template.json")).expect("dispatch on template");
}

// ----------------------------------------------------------------
// Planted validator refusals, one per refusal class.
// ----------------------------------------------------------------

#[test]
fn unsourced_dimension_refused() {
    // A MEASURED/AUTHORED figure stripped of its evidence
    // payload is an unsourced figure: PRP-SOURCE.
    let mut doc = longsword();
    doc["geometry"]["stations"][0]["width_mm"]
        .as_object_mut()
        .unwrap()
        .remove("basis");
    assert_eq!(code_of(&validate_record(&doc)), "PRP-SOURCE");
    // A figure with no class at all: PRP-CLASS.
    let mut doc = longsword();
    doc["geometry"]["stations"][0]["width_mm"]
        .as_object_mut()
        .unwrap()
        .remove("class");
    assert_eq!(code_of(&validate_record(&doc)), "PRP-CLASS");
}

#[test]
fn weapon_deform_channel_refused() {
    let mut doc = longsword();
    doc["channels"].as_array_mut().unwrap().push(json!({
        "id": "bend-1", "kind": "deform",
        "geometry_ref": "blade", "follows": ["HandR"],
    }));
    assert_eq!(code_of(&validate_record(&doc)), "PRP-WEAPON-CHANNEL");
}

#[test]
fn weapon_damage_field_refused() {
    let mut doc = longsword();
    doc.as_object_mut()
        .unwrap()
        .insert("damage".to_string(), json!(12));
    assert_eq!(code_of(&validate_record(&doc)), "PRP-CLASS-FIELD");
}

#[test]
fn weapon_without_grips_refused() {
    let mut doc = longsword();
    doc["grips"] = json!([]);
    assert_eq!(code_of(&validate_record(&doc)), "PRP-WEAPON-GRIP");
}

#[test]
fn fixture_without_anchors_refused() {
    let mut doc = fixture("stall-frame.record.json");
    doc["fixture_anchors"] = json!([]);
    assert_eq!(code_of(&validate_record(&doc)), "PRP-FIXTURE-ANCHOR");
}

#[test]
fn constraint_naming_undeclared_anchor_refused() {
    let mut doc = fixture("stall-frame.record.json");
    doc["channels"][0]["fixture_anchor"] = json!("no-such-anchor");
    assert_eq!(code_of(&validate_record(&doc)), "PRP-CHANNEL");
}

#[test]
fn unknown_field_refused_by_name() {
    let mut doc = longsword();
    doc.as_object_mut()
        .unwrap()
        .insert("surprise".to_string(), json!(1));
    let err = validate_record(&doc).unwrap_err();
    assert_eq!(err.code, "PRP-FIELD");
    assert!(
        err.message.contains("surprise"),
        "refusal names the field: {}",
        err.message
    );
}

// ----------------------------------------------------------------
// Grip binding: positive, span, and anchor controls.
// ----------------------------------------------------------------

#[test]
fn grip_binding_positive() {
    let binding = resolve_grips(
        &longsword(),
        &fixture("puppet-with-grips.json"),
        Some(&fixture("body-parameters.vesper.json")),
    )
    .expect("the fixture pair binds");
    assert_eq!(binding.record_id, "boudoir:vesper-longsword");
    assert_eq!(
        binding.binds[0].anchor.as_deref(),
        Some("GripAnchorR+GripAnchorL")
    );
    assert_eq!(binding.span_check, Some((150.0, 150.0, 25.0)));
}

#[test]
fn grip_span_mismatch_refused() {
    // Planted: a wielder whose reach cannot equal the span.
    let result = resolve_grips(
        &longsword(),
        &fixture("puppet-with-grips.json"),
        Some(&fixture("body-parameters.mismatch.json")),
    );
    assert_eq!(code_of(&result), "PRP-GRIP-SPAN");
    // Planted: grip frames moved so the stated span no longer
    // equals the frame distance (internal consistency).
    let mut doc = longsword();
    doc["grips"][1]["origin_mm"][1]["value"] = json!(120.0);
    let result = resolve_grips(&doc, &fixture("puppet-with-grips.json"), None);
    assert_eq!(code_of(&result), "PRP-GRIP-SPAN");
}

#[test]
fn missing_grip_anchor_refused() {
    let result = resolve_grips(&longsword(), &fixture("puppet-no-grips.json"), None);
    assert_eq!(code_of(&result), "PRP-GRIP-ANCHOR");
}

// ----------------------------------------------------------------
// Template resolution: determinism and refusal.
// ----------------------------------------------------------------

#[test]
fn template_resolve_twin_run_identical() {
    let template = fixture("walking-staff.template.json");
    let body = fixture("body-parameters.vesper.json");
    let first = resolve_template(&template, &body).expect("first resolve");
    let second = resolve_template(&template, &body).expect("second resolve");
    assert_eq!(canonical_string(&first), canonical_string(&second));
    assert_eq!(freeze_hex(&first), freeze_hex(&second));
    validate_record(&first).expect("a resolved template is a valid record");
    // 1.02 x 1720 mm height = 1754.4 mm staff; grip at 0.31 x length.
    let tip = first["geometry"]["stations"][1]["at_mm"]["value"]
        .as_f64()
        .unwrap();
    assert!((tip - 1754.4).abs() < 1e-9, "tip at {tip}");
    let grip_y = first["grips"][0]["origin_mm"][1]["value"].as_f64().unwrap();
    assert!((grip_y - 0.31 * 1754.4).abs() < 1e-9, "grip at {grip_y}");
}

#[test]
fn template_unknown_parameter_refused() {
    let mut template = fixture("walking-staff.template.json");
    template["geometry"]["overall"]["length_mm"]["relative"]["param"] = json!("wingspan_mm");
    let result = resolve_template(&template, &fixture("body-parameters.vesper.json"));
    assert_eq!(code_of(&result), "PRP-TEMPLATE");
}

// ----------------------------------------------------------------
// Hand-authored == code-built, and the freeze dialect.
// ----------------------------------------------------------------

#[test]
fn hand_authored_and_code_built_freeze_identically() {
    let hand = fixture("bench-device.record.json");
    // The same record built through code, keys in another
    // order: canonical form, not authoring path, decides the
    // freeze.
    let built = json!({
        "version": 1,
        "style_binding": null,
        "provenance": hand["provenance"].clone(),
        "physics": hand["physics"].clone(),
        "identity": hand["identity"].clone(),
        "id": "torogao:bench-device",
        "grips": hand["grips"].clone(),
        "geometry": hand["geometry"].clone(),
        "format": "prop-record/1",
        "class": "device",
        "channels": hand["channels"].clone(),
    });
    assert_eq!(canonical_string(&hand), canonical_string(&built));
    assert_eq!(freeze_hex(&hand), freeze_hex(&built));
}

#[test]
fn freeze_dialect_is_the_artefacts_dialect() {
    let doc = json!({"path": "a/b", "n": 1150.0, "t": 0.08});
    let bytes = canonical_string(&doc);
    assert!(bytes.contains("a/b"), "no slash escaping: {bytes}");
    assert!(!bytes.contains("\\/"), "no slash escaping: {bytes}");
    assert!(bytes.contains("1150.0"), "integral floats keep .0: {bytes}");
    assert!(bytes.contains("0.08"), "shortest round-trip: {bytes}");
}

// ----------------------------------------------------------------
// Scene citizens: sway determinism and channel controls.
// ----------------------------------------------------------------

#[test]
fn sway_trace_twin_run_identical() {
    let record = longsword();
    let binding = resolve_grips(
        &record,
        &fixture("puppet-with-grips.json"),
        Some(&fixture("body-parameters.vesper.json")),
    )
    .unwrap();
    let placed = place_prop(&record, "p1", Some(&binding), &["sway-grip"]).unwrap();
    let first = trace_hash(std::slice::from_ref(&placed), 240).unwrap();
    let second = trace_hash(&[placed], 240).unwrap();
    assert_eq!(first, second);
}

#[test]
fn channel_not_in_record_refused_at_scene_load() {
    let record = longsword();
    let binding = resolve_grips(&record, &fixture("puppet-with-grips.json"), None).unwrap();
    let result = place_prop(&record, "p1", Some(&binding), &["sway-invented"]);
    assert_eq!(code_of(&result), "PRP-CHANNEL");
}

#[test]
fn declared_but_unevaluated_channel_refused_at_activation() {
    // The device declares a driven channel; G-P1 evaluates
    // sway only, and the activation refusal says so.
    let record = fixture("bench-device.record.json");
    let binding = resolve_grips(&record, &fixture("puppet-with-grips.json"), None).unwrap();
    let result = place_prop(&record, "p1", Some(&binding), &["drive-1"]);
    assert_eq!(code_of(&result), "PRP-CHANNEL");
}

#[test]
fn gripped_prop_placed_without_binding_refused() {
    let result = place_prop(&longsword(), "p1", None, &[]);
    assert_eq!(code_of(&result), "PRP-GRIP-ANCHOR");
}

// ----------------------------------------------------------------
// Interim catalogue: enrol, census, tamper, duplicate.
// ----------------------------------------------------------------

fn enrol_fixture_set(dir: &TempDir) -> PathBuf {
    let catalogue = dir.0.join("props.json");
    for name in [
        "vesper-longsword.record.json",
        "stall-frame.record.json",
        "bench-device.record.json",
    ] {
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(name);
        let dst = dir.0.join(name);
        std::fs::copy(&src, &dst).unwrap();
        let label = if name.starts_with("bench") {
            "sfw"
        } else {
            "nsfw"
        };
        catalogue::enrol(&catalogue, &dst, label, &provenance())
            .unwrap_or_else(|e| panic!("enrol {name}: {e}"));
    }
    catalogue
}

#[test]
fn catalogue_enrol_and_census() {
    let dir = TempDir::new("catalogue");
    let catalogue_path = enrol_fixture_set(&dir);
    let cat = catalogue::load(&catalogue_path).unwrap();
    assert_eq!(cat.census().unwrap(), 3);
}

#[test]
fn catalogue_tampered_record_refused() {
    let dir = TempDir::new("tamper");
    let catalogue_path = enrol_fixture_set(&dir);
    // Planted: the record is edited outside governed mutation
    // after enrolment; the census re-freeze must catch it.
    let record_path = dir.0.join("vesper-longsword.record.json");
    let mut doc = parse_document(&std::fs::read_to_string(&record_path).unwrap()).unwrap();
    doc["identity"]["description"] = json!("tampered");
    std::fs::write(&record_path, canonical_string(&doc)).unwrap();
    let cat = catalogue::load(&catalogue_path).unwrap();
    assert_eq!(code_of(&cat.census()), "PRP-FREEZE");
}

#[test]
fn catalogue_duplicate_enrol_refused() {
    let dir = TempDir::new("duplicate");
    let catalogue_path = enrol_fixture_set(&dir);
    let again = dir.0.join("vesper-longsword.record.json");
    let result = catalogue::enrol(&catalogue_path, &again, "nsfw", &provenance());
    assert_eq!(code_of(&result), "PRP-DUPLICATE");
}

// ----------------------------------------------------------------
// Level-record interop: the founding rule, both directions.
// ----------------------------------------------------------------

fn level_doc(expect_freeze: &str, id: &str, registry: &str) -> Value {
    json!({
        "format": "level-record/1",
        "id": "fixture:prop-room",
        "version": 1,
        "placements": [{
            "placement_id": "p1",
            "kind": "weapon",
            "registry": registry,
            "id": id,
            "expect_freeze": expect_freeze,
            "anchor": {"space": "set", "piece": "floor", "point": "centre", "offset": [0.0, 0.0, 0.0]},
            "facing": "toward",
            "scale": 1.0,
            "basis": "AUTHORED - G-P1 level interop gate fixture",
        }],
    })
}

#[test]
fn level_load_places_resolved_prop() {
    let dir = TempDir::new("level");
    let catalogue_path = enrol_fixture_set(&dir);
    let cat = catalogue::load(&catalogue_path).unwrap();
    let freeze = freeze_hex(&longsword());
    let level = level_doc(&freeze, "boudoir:vesper-longsword", "torogao-prop");
    let mut puppets = BTreeMap::new();
    puppets.insert(
        "fixture-vesper-spec".to_string(),
        fixture("puppet-with-grips.json"),
    );
    let citizens = load_level_props(
        &level,
        &cat,
        &puppets,
        Some(&fixture("body-parameters.vesper.json")),
    )
    .expect("the level loads");
    assert_eq!(citizens.len(), 1);
    assert_eq!(citizens[0].record_id, "boudoir:vesper-longsword");
    assert_eq!(format!("{:?}", citizens[0].grip_state), "Bound");
}

#[test]
fn level_load_refusals_name_the_placement() {
    let dir = TempDir::new("level-refusals");
    let catalogue_path = enrol_fixture_set(&dir);
    let cat = catalogue::load(&catalogue_path).unwrap();
    let freeze = freeze_hex(&longsword());
    let mut puppets = BTreeMap::new();
    puppets.insert(
        "fixture-vesper-spec".to_string(),
        fixture("puppet-with-grips.json"),
    );
    // Absent id.
    let level = level_doc(&freeze, "boudoir:no-such-prop", "torogao-prop");
    let err = load_level_props(&level, &cat, &puppets, None).unwrap_err();
    assert_eq!(err.code, "LR-RESOLVE-ABSENT");
    assert!(
        err.message.contains("p1"),
        "names the placement: {}",
        err.message
    );
    // Freeze mismatch (one hex digit changed).
    let mut wrong = freeze.clone();
    wrong.replace_range(0..1, if freeze.starts_with('a') { "b" } else { "a" });
    let level = level_doc(&wrong, "boudoir:vesper-longsword", "torogao-prop");
    let err = load_level_props(&level, &cat, &puppets, None).unwrap_err();
    assert_eq!(err.code, "LR-RESOLVE-MISMATCH");
    // Unreadable home: the registry name the landed design's
    // own variant row used for a not-yet-existing registry.
    let level = level_doc(&freeze, "boudoir:vesper-longsword", "weapon-registry");
    let err = load_level_props(&level, &cat, &puppets, None).unwrap_err();
    assert_eq!(err.code, "LR-RESOLVE-HOME");
    // Wielder puppet not supplied: the load refuses rather
    // than staging an unbound gripped prop.
    let level = level_doc(&freeze, "boudoir:vesper-longsword", "torogao-prop");
    let err = load_level_props(&level, &cat, &BTreeMap::new(), None).unwrap_err();
    assert_eq!(err.code, "PRP-GRIP-ANCHOR");
}

// ----------------------------------------------------------------
// Hand surface (a): the sheet renders a record for a human.
// ----------------------------------------------------------------

#[test]
fn sheet_renders_record() {
    let sheet = render_sheet(&longsword()).unwrap();
    assert!(
        sheet.contains("Vesper's longsword"),
        "sheet names the prop:\n{sheet}"
    );
    assert!(
        sheet.contains("sway-grip"),
        "sheet lists channels:\n{sheet}"
    );
    assert!(sheet.contains("primary"), "sheet lists grips:\n{sheet}");
}
