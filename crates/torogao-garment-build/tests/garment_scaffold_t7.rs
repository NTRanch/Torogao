//! T7 trial + planted controls for the GAP-11 garment
//! scaffold checker.
//!
//! Trial case: the chest-band instrument record of
//! `graze-fork-brief-20261206` (INTERSECTION-CENSUS +
//! CURE-MOVE1-REST + CURE-MOVE2-CAPSTONE). The band's posed
//! penetration tracked the Spine1<->Spine2 weight-channel
//! differential (corr 0.698); the cure reweighted the band onto
//! the host surface's own channel with POSITION byte-identical.
//! The fixture weight shares were read mechanically from the
//! two garment GLBs in their seats (Move-1 `cfab83fc…`,
//! Move-2 `6828c979…`): pre-cure band min reference share
//! 0.4941 (witness v19700: 0.4851 / 0.4941), cured 1.0.
//! The pre-cure fixture's geometry clearance (2.764 mm) is
//! ABOVE its requirement on purpose: the discrimination must
//! come from the differential gate, not the geometry gate.

use serde_json::{json, Value};
use torogao_garment_build::scaffold::{check_scaffold, check_scaffold_with_order, PIPELINE};
use torogao_garment_build::GwbResult;

fn load(fixture: &str) -> Value {
    let path = format!("{}/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn expect_code<T>(result: GwbResult<T>, code: &str) -> torogao_garment_build::GwbError {
    match result {
        Ok(_) => panic!("expected refusal {code}, got success"),
        Err(e) => {
            assert_eq!(e.code, code, "wrong refusal: {e}");
            e
        }
    }
}

// ---------- validation ----------

#[test]
fn trial_cured_garment_passes() {
    let report = check_scaffold(&load("scaffold-trial-cured.json")).unwrap();
    assert_eq!(report.regions.len(), 1);
    assert_eq!(report.regions[0].min_reference_share, Some(1.0));
    assert_eq!(report.stages_run, PIPELINE);
}

#[test]
fn cloth_sim_with_full_census_passes() {
    let doc = json!({
        "format": "torogao-garment-scaffold/1",
        "name": "cape",
        "regions": [{
            "name": "cape-body",
            "method": "cloth-sim",
            "clearance_mm": 5.0,
            "required_clearance_mm": 2.0,
            "cloth_census": {
                "format": "torogao-secondary-motion/1",
                "name": "cape-census",
                "solver": "xpbd",
                "sim_claimed": true,
                "components": [{
                    "name": "cape-cloth",
                    "kind": "cloth",
                    "root_bone": "Spine2",
                    "bone_chain": ["Spine2", "Cape1", "Cape2"],
                    "attribute_classes": ["fixed", "move"],
                    "connection_distances_mm": [42.0, 39.5]
                }],
                "colliders": [{
                    "name": "torso",
                    "shape": "capsule",
                    "bone": "Spine1",
                    "radius_mm": 120.0
                }]
            }
        }]
    });
    let report = check_scaffold(&doc).unwrap();
    assert_eq!(report.regions[0].method, "cloth-sim");
}

#[test]
fn morph_and_own_bones_regions_pass() {
    let doc = json!({
        "format": "torogao-garment-scaffold/1",
        "name": "mixed",
        "regions": [
            {"name": "cuff", "method": "own-bones",
             "clearance_mm": 3.0, "required_clearance_mm": 1.0},
            {"name": "drape", "method": "morph",
             "clearance_mm": 3.5, "required_clearance_mm": 1.0}
        ]
    });
    assert_eq!(check_scaffold(&doc).unwrap().regions.len(), 2);
}

#[test]
fn pipeline_order_places_differential_before_geometry() {
    let d = PIPELINE
        .iter()
        .position(|s| *s == "weight-differential")
        .unwrap();
    let g = PIPELINE
        .iter()
        .position(|s| *s == "geometry-clearance")
        .unwrap();
    assert!(d < g, "differential stage must precede geometry stage");
}

// ---------- adversarial ----------

#[test]
fn trial_pre_cure_garment_fails_on_weight_differential() {
    let e = expect_code(
        check_scaffold(&load("scaffold-trial-precure.json")),
        "TG-SCAFFOLD-WEIGHT-DIFFERENTIAL",
    );
    assert!(
        e.detail.contains("chest-band-L"),
        "refusal names the region: {e}"
    );
    assert!(e.detail.contains("Spine1") && e.detail.contains("Spine2"));
}

#[test]
fn method_outside_closed_vocabulary_refused_by_name() {
    let doc = json!({
        "format": "torogao-garment-scaffold/1",
        "name": "bad-method",
        "regions": [{"name": "skirt", "method": "verlet-cloth",
                     "clearance_mm": 5.0, "required_clearance_mm": 2.0}]
    });
    let e = expect_code(check_scaffold(&doc), "TG-SCAFFOLD-METHOD");
    assert!(e.detail.contains("verlet-cloth") && e.detail.contains("skirt"));
}

#[test]
fn cloth_sim_without_census_refused_by_name() {
    let doc = json!({
        "format": "torogao-garment-scaffold/1",
        "name": "planted-no-census",
        "regions": [{"name": "veil", "method": "cloth-sim",
                     "clearance_mm": 5.0, "required_clearance_mm": 2.0}]
    });
    let e = expect_code(check_scaffold(&doc), "TG-SCAFFOLD-CLOTH-CENSUS");
    assert!(e.detail.contains("veil"));
}

#[test]
fn cloth_sim_census_with_zero_colliders_refused() {
    let doc = json!({
        "format": "torogao-garment-scaffold/1",
        "name": "planted-no-colliders",
        "regions": [{
            "name": "veil", "method": "cloth-sim",
            "clearance_mm": 5.0, "required_clearance_mm": 2.0,
            "cloth_census": {
                "format": "torogao-secondary-motion/1",
                "name": "veil-census", "solver": "xpbd", "sim_claimed": true,
                "components": [{
                    "name": "veil-cloth", "kind": "cloth", "root_bone": "Head",
                    "bone_chain": ["Head", "Veil1"],
                    "attribute_classes": ["fixed", "move"],
                    "connection_distances_mm": [30.0]
                }],
                "colliders": []
            }
        }]
    });
    expect_code(check_scaffold(&doc), "TG-SCAFFOLD-CLOTH-CENSUS");
}

#[test]
fn cloth_census_connection_count_mismatch_refused() {
    let doc = json!({
        "format": "torogao-garment-scaffold/1",
        "name": "planted-bad-distances",
        "regions": [{
            "name": "veil", "method": "cloth-sim",
            "clearance_mm": 5.0, "required_clearance_mm": 2.0,
            "cloth_census": {
                "format": "torogao-secondary-motion/1",
                "name": "veil-census", "solver": "xpbd", "sim_claimed": true,
                "components": [{
                    "name": "veil-cloth", "kind": "cloth", "root_bone": "Head",
                    "bone_chain": ["Head", "Veil1", "Veil2"],
                    "attribute_classes": ["fixed", "move"],
                    "connection_distances_mm": [30.0]
                }],
                "colliders": [{"name": "head", "shape": "sphere",
                               "bone": "Head", "radius_mm": 90.0}]
            }
        }]
    });
    expect_code(check_scaffold(&doc), "TG-SCAFFOLD-CLOTH-CENSUS");
}

#[test]
fn geometry_first_pipeline_order_refused() {
    let bad = [
        "declaration",
        "cloth-census",
        "geometry-clearance",
        "weight-differential",
    ];
    let doc = load("scaffold-trial-cured.json");
    expect_code(check_scaffold_with_order(&doc, &bad), "TG-SCAFFOLD-ORDER");
}

#[test]
fn differential_failure_wins_over_clearance_failure() {
    // Both gates would fail; the pipeline must report the
    // differential first — the ordering is the tested property.
    let mut doc = load("scaffold-trial-precure.json");
    doc["regions"][0]["clearance_mm"] = json!(0.5);
    expect_code(check_scaffold(&doc), "TG-SCAFFOLD-WEIGHT-DIFFERENTIAL");
}

#[test]
fn clearance_failure_alone_reports_clearance() {
    let mut doc = load("scaffold-trial-cured.json");
    doc["regions"][0]["clearance_mm"] = json!(0.5);
    let e = expect_code(check_scaffold(&doc), "TG-SCAFFOLD-CLEARANCE");
    assert!(e.detail.contains("chest-band-L"));
}
