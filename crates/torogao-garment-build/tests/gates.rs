//! Gate controls for the builder's refusal and dialect
//! machinery (design §7 T-G1/T-G3, unit level). The GLB-level
//! controls run in the tranche runner against the fixtures.

use torogao_garment_build::canonical::{fmt_f64_a, freeze_a, parse_exact};
use torogao_garment_build::inputs::{verify_freeze, BodyDoc, ResolvedDoc};
use torogao_garment_build::GwbResult;

fn expect_code<T>(result: GwbResult<T>, code: &str) {
    match result {
        Ok(_) => panic!("expected refusal {code}, got success"),
        Err(e) => assert_eq!(e.code, code, "wrong refusal: {e}"),
    }
}

#[test]
fn dialect_a_float_forms() {
    assert_eq!(fmt_f64_a(0.8438460000000001), "0.8438460000000001");
    assert_eq!(fmt_f64_a(2.0), "2.0");
    assert_eq!(fmt_f64_a(0.0001), "0.0001");
    assert_eq!(fmt_f64_a(0.00001), "1e-05");
    assert_eq!(fmt_f64_a(1e16), "1e+16");
    assert_eq!(fmt_f64_a(-0.5), "-0.5");
    assert_eq!(fmt_f64_a(123456789.25), "123456789.25");
}

#[test]
fn parse_exact_is_correctly_rounded() {
    // The token the garment corpus caught serde_json parsing
    // one ulp high; std's parser is the correctly rounded one.
    let v = parse_exact("{\"x\": 0.36800000000000005}").unwrap();
    let x = v["x"].as_f64().unwrap();
    assert_eq!(x, "0.36800000000000005".parse::<f64>().unwrap());
    // And the canonical form reproduces the token exactly.
    assert_eq!(freeze_a(&v), freeze_a(&parse_exact("{\"x\":0.36800000000000005}").unwrap()));
}

#[test]
fn raw_template_is_refused_input_kind() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/../../torogao-garment/catalogue/templates/bikini-brief.json"
    ))
    .unwrap_or_else(|_| {
        // Fall back to the in-crate resolved fixture's sibling:
        // any garment-template/1 document refuses the same way.
        "{\"format\":\"garment-template/1\",\"id\":\"x\",\"version\":1}".to_string()
    });
    let loaded = torogao_garment_build::inputs::load_unpinned(&text).unwrap();
    expect_code(ResolvedDoc::parse(loaded), "GWB-INPUT-KIND");
}

#[test]
fn tampered_freeze_is_refused() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/lux-body.json"
    ))
    .unwrap();
    expect_code(
        verify_freeze(
            &text,
            "0000000000000000000000000000000000000000000000000000000000000000",
            "lux-body",
        ),
        "GWB-FREEZE",
    );
}

#[test]
fn lux_body_verifies_and_carries_stations() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/lux-body.json"
    ))
    .unwrap();
    let value = parse_exact(&text).unwrap();
    let freeze = freeze_a(&value);
    let loaded = torogao_garment_build::inputs::verify_freeze(&text, &freeze, "lux-body").unwrap();
    assert_eq!(loaded.dialect, "A");
    let body = BodyDoc::parse(loaded).unwrap();
    for station in ["circumference:bust", "circumference:upper_arm", "circumference:waist"] {
        body.station_z(station, "bodice").unwrap();
    }
    // lux-body carries no station_z for the wrist station.
    expect_code(body.station_z("circumference:wrist", "cuff"), "GWB-STATION-Z");
}

#[test]
fn resolved_outfit_verifies_under_dialect_b() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/resolved-outfit.json"
    ))
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let freeze = torogao_garment_build::canonical::freeze_b(&value);
    let loaded = torogao_garment_build::inputs::verify_freeze(&text, &freeze, "resolved").unwrap();
    assert_eq!(loaded.dialect, "B");
    let resolved = ResolvedDoc::parse(loaded).unwrap();
    assert_eq!(resolved.template_id, "lux-teal-top-skirt");
    assert_eq!(resolved.body_id, "lux-body");
    assert_eq!(resolved.panels.len(), 4);
}
