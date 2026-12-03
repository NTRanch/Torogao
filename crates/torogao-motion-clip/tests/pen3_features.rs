//! Cross-check: motion-clip pen3 feature extraction against
//! the derivation tooling's own arithmetic (derive_pen3.py /
//! fit_sim.py pose_features), on a witness frame with
//! non-trivial rest rotations. Expected values were produced
//! by the Python instruments; agreement to 1e-12 pins the two
//! implementations to the same feature definition.

use torogao_motion_clip::pen3::chain_features;
use torogao_motion_clip::{BoneDef, BonePose, EvaluatedFrame};

const CHAIN: [&str; 3] = [
    "mixamorig:LeftShoulder",
    "mixamorig:LeftArm",
    "mixamorig:LeftForeArm",
];

const REST: [[f64; 4]; 3] = [
    [0.06104854, -0.12053668, 0.03684231, 0.99011846],
    [-0.04823177, 0.0238419, 0.10583261, 0.99292017],
    [0.01234567, -0.03456789, 0.0456789, 0.99876543],
];

const POSED: [[f64; 4]; 3] = [
    [0.30234512, -0.41234567, 0.12345678, 0.84561234],
    [-0.52345678, 0.23456789, 0.3456789, 0.74567891],
    [0.12345678, -0.23456789, 0.05678901, 0.96456789],
];

const EXPECTED: [f64; 9] = [
    0.51299521478318821,
    -0.62611657929023035,
    0.21168214220571649,
    -1.0685072086517686,
    0.37669734761123996,
    0.5669186822296125,
    0.24187598721932571,
    -0.39457180870309877,
    0.028245021650282705,
];

#[test]
fn features_match_derivation_tooling() {
    let defs: Vec<BoneDef> = CHAIN
        .iter()
        .zip(REST.iter())
        .map(|(n, r)| BoneDef {
            name: n.to_string(),
            rest_translation: [0.0; 3],
            rest_rotation: *r,
            rest_scale: [1.0; 3],
        })
        .collect();
    let frame = EvaluatedFrame {
        bones: CHAIN
            .iter()
            .zip(POSED.iter())
            .map(|(n, r)| {
                (
                    n.to_string(),
                    BonePose {
                        translation: [0.0; 3],
                        rotation: *r,
                        scale: [1.0; 3],
                    },
                )
            })
            .collect(),
        channels: vec![],
    };
    let feats = chain_features(&frame, &defs, &CHAIN).unwrap();
    for (i, (got, want)) in feats.iter().zip(EXPECTED.iter()).enumerate() {
        assert!(
            (got - want).abs() < 1e-12,
            "feature {i}: got {got}, want {want}"
        );
    }
}
