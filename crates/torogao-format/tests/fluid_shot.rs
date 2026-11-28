//! `fluid-shot` suite: round-trip fixtures for the COMPARISON §1
//! trial shot and the tranche-1 spike shot, the manifest / loader
//! contract, and the planted positive controls the T2 brief
//! requires (each must trip). Split half validation, half
//! adversarial.

use serde_json::Value;
use sha2::{Digest, Sha256};
use torogao_format::fluid_shot::{
    AimingCheck, CacheFile, CacheType, ColliderBinding, DirectionFixture, Domain, Emitter,
    FluidShot, FluidShotError, FrameRange, FrozenAnimation, GateKey, Interpolation, LocationKey,
    LocationTrack, MeshRef, ScalarCurve, ScalarKey, SolveParams, SolverId, SolverIdentity,
    SourceFixture, build_manifest, canonicalize_shot, emit_manifest, emit_shot, file_set_sha256,
    load_cache, load_manifest, load_shot, track_sha256, verify_file_set,
};
use torogao_format::jsonfmt::{fmt_f64, to_d_json};

const TRIAL_FIXTURE: &[u8] = include_bytes!("fixtures/fluid_shot/trial.fluid-shot.json");
const SPIKE_FIXTURE: &[u8] = include_bytes!("fixtures/fluid_shot/spike.fluid-shot.json");

// ---- ground truth, typed from the scripts of record ----
// fluid_trial_manta.py (COMPARISON §1/§3) and fluid_spike.py
// (sha256 919f06a6…, pin verified this lane). Shared rig first.

fn bound(name: &str, mesh: MeshRef, track: LocationTrack) -> ColliderBinding {
    ColliderBinding {
        name: name.to_string(),
        mesh,
        rotation_euler_rad: [0.0, 0.0, 0.0],
        animation: FrozenAnimation {
            frozen_sha256: track_sha256(&track).expect("ground-truth track is valid"),
            track: Some(track),
        },
    }
}

fn key(frame: u32, location_m: [f64; 3]) -> LocationKey {
    LocationKey { frame, location_m }
}

// 1.5708 is the scripts' literal emitter rotation, not π/2: the
// fixture records what was baked, so the lint's suggestion would
// change the shot.
#[allow(clippy::approx_constant)]
fn shared_rig(
    name: &str,
    seed: u64,
    cache_type: CacheType,
    obstacle: ColliderBinding,
) -> FluidShot {
    // Ground: cube size 2 at z −0.05, scale (1.7, 1.7, 0.05) applied.
    let ground_track = LocationTrack {
        interpolation: Interpolation::Constant,
        keys: vec![key(1, [0.0, 0.0, -0.05])],
    };
    FluidShot {
        format: "torogao-fluid-shot".to_string(),
        version: 1,
        name: name.to_string(),
        frames: FrameRange {
            start: 1,
            end: 40,
            fps: 24,
        },
        seed,
        solver: SolverIdentity {
            id: SolverId::BlenderMantaflow,
            version: "5.3.0".to_string(),
        },
        cache_type,
        // Cube size 2 at (0,0,1), scale (1.6, 1.6, 1.0) applied.
        domain: Domain {
            center_m: [0.0, 0.0, 1.0],
            size_m: [3.2, 3.2, 2.0],
        },
        source: SourceFixture {
            emitter: Emitter {
                mesh: MeshRef::Cylinder {
                    radius_m: 0.22,
                    depth_m: 0.5,
                },
                location_m: [-1.1, 0.0, 1.55],
                rotation_euler_rad: [0.0, 1.5708, 0.0],
            },
            // COMPARISON §3's FROM/TO nulls, Y-up → shot frame Z-up.
            direction: DirectionFixture {
                from_m: [-1.1, 0.0, 1.55],
                to_m: [0.0, 0.0, 1.35],
            },
            gate: vec![
                GateKey {
                    frame: 1,
                    active: true,
                },
                GateKey {
                    frame: 18,
                    active: false,
                },
            ],
            // COMPARISON §3: flow_multiplier = 2.2360679 (= |v|).
            flow_multiplier: ScalarCurve {
                interpolation: Interpolation::Constant,
                keys: vec![ScalarKey {
                    frame: 1,
                    value_m_per_s: 2.2360679,
                }],
            },
        },
        colliders: vec![
            bound(
                "Ground",
                MeshRef::Cuboid {
                    size_m: [3.4, 3.4, 0.1],
                },
                ground_track,
            ),
            obstacle,
        ],
        solve: SolveParams {
            resolution_max_cells: 48,
            viscosity_solver_scaled: 0.2,
            surface_tension_solver_scaled: 0.5,
        },
        aiming_check: None,
    }
}

fn trial_shot() -> FluidShot {
    let sweep = LocationTrack {
        interpolation: Interpolation::Linear,
        keys: vec![
            key(1, [-0.2, -0.55, 0.65]),
            key(24, [-0.2, 0.55, 0.65]),
            key(40, [-0.2, 0.55, 0.65]),
        ],
    };
    let obstacle = bound("Obstacle", MeshRef::Sphere { radius_m: 0.34 }, sweep);
    let mut shot = shared_rig("comparison-s1-trial", 1234, CacheType::All, obstacle);
    shot.aiming_check = Some(AimingCheck {
        obstacle: "Obstacle".to_string(),
        contact_radius_m: 0.55,
        check_frames: vec![10, 13, 16, 22],
        min_near_vertices: 1,
    });
    shot
}

fn spike_shot() -> FluidShot {
    // Two keys, Blender's default (Bézier) interpolation.
    let sweep = LocationTrack {
        interpolation: Interpolation::Bezier,
        keys: vec![key(1, [0.9, -0.55, 0.35]), key(40, [0.9, 0.55, 0.35])],
    };
    let obstacle = bound("Obstacle", MeshRef::Sphere { radius_m: 0.34 }, sweep);
    // cache_type unset in the spike script = Blender's REPLAY
    // default; the spike recorded no seed (Mantaflow takes none).
    shared_rig("spike-tranche1", 0, CacheType::Replay, obstacle)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn sample_files() -> Vec<CacheFile> {
    vec![
        CacheFile::from_contents("mesh/fluid_mesh_0001.bobj.gz", b"mesh-1").unwrap(),
        CacheFile::from_contents("data/fluid_data_0001.vdb", b"data-1").unwrap(),
        CacheFile::from_contents("mesh/fluid_mesh_0002.bobj.gz", b"mesh-2").unwrap(),
    ]
}

fn manifest_bytes_for(shot_bytes: &[u8]) -> String {
    let shot = load_shot(shot_bytes).expect("fixture loads");
    let manifest = build_manifest(&shot, sample_files()).expect("manifest builds");
    emit_manifest(&manifest).expect("manifest emits")
}

/// Re-emits an edited JSON value in the reference byte form, so a
/// control isolates the semantic edit from canonical-form refusal.
fn edited(bytes: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value: Value = serde_json::from_slice(bytes).unwrap();
    edit(&mut value);
    to_d_json(&value).into_bytes()
}

// ================= validation =================

#[test]
fn trial_fixture_round_trips_byte_and_hash_identical() {
    let loaded = load_shot(TRIAL_FIXTURE).expect("trial fixture loads");
    let emitted = emit_shot(loaded.shot()).unwrap();
    assert_eq!(emitted.as_bytes(), TRIAL_FIXTURE);
    assert_eq!(loaded.sha256(), sha256_hex(TRIAL_FIXTURE));
    let again = load_shot(emitted.as_bytes()).unwrap();
    assert_eq!(again.sha256(), loaded.sha256());
    assert_eq!(emit_shot(again.shot()).unwrap(), emitted);
}

#[test]
fn spike_fixture_round_trips_byte_and_hash_identical() {
    let loaded = load_shot(SPIKE_FIXTURE).expect("spike fixture loads");
    let emitted = emit_shot(loaded.shot()).unwrap();
    assert_eq!(emitted.as_bytes(), SPIKE_FIXTURE);
    assert_eq!(loaded.sha256(), sha256_hex(SPIKE_FIXTURE));
    let again = load_shot(emitted.as_bytes()).unwrap();
    assert_eq!(again.sha256(), loaded.sha256());
}

#[test]
fn fixtures_decode_to_the_script_ground_truth() {
    assert_eq!(*load_shot(TRIAL_FIXTURE).unwrap().shot(), trial_shot());
    assert_eq!(*load_shot(SPIKE_FIXTURE).unwrap().shot(), spike_shot());
    assert_eq!(emit_shot(&trial_shot()).unwrap().as_bytes(), TRIAL_FIXTURE);
    assert_eq!(emit_shot(&spike_shot()).unwrap().as_bytes(), SPIKE_FIXTURE);
}

#[test]
fn fixture_hashes_are_pinned() {
    // Pinned from coreutils `sha256sum` over the fixture files (an
    // independent hasher); any byte-form drift trips.
    assert_eq!(
        load_shot(TRIAL_FIXTURE).unwrap().sha256(),
        "56e32c986f18b6da8bcbe97348bc8fb353a90af7bf7d30ea05db1ef51fc805a8"
    );
    assert_eq!(
        load_shot(SPIKE_FIXTURE).unwrap().sha256(),
        "55a2f58bd675879aeb545301992d683b15004a4e43854436b81d4527a408b8d6"
    );
}

#[test]
fn trial_and_spike_differ_where_the_scripts_differ() {
    let trial = load_shot(TRIAL_FIXTURE).unwrap();
    let spike = load_shot(SPIKE_FIXTURE).unwrap();
    assert_ne!(trial.sha256(), spike.sha256());
    assert_eq!(trial.shot().cache_type, CacheType::All);
    assert_eq!(spike.shot().cache_type, CacheType::Replay);
    assert!(spike.shot().aiming_check.is_none());
    assert_eq!(trial.shot().solve, spike.shot().solve);
}

#[test]
fn direction_fixture_recovers_the_section1_velocity() {
    let shot = trial_shot();
    let unit = shot.source.direction.unit_vector();
    let multiplier = shot.source.flow_multiplier.keys[0].value_m_per_s;
    let velocity: Vec<f64> = unit.iter().map(|c| c * multiplier).collect();
    // COMPARISON §1: v = (2.2, 0, −0.4) m/s; §3 evaluated
    // (2.19999992, −0.39999998) from the same fixture.
    let expected = [2.2, 0.0, -0.4];
    for (got, want) in velocity.iter().zip(expected) {
        assert!((got - want).abs() < 1e-6, "{velocity:?}");
    }
}

#[test]
fn manifest_round_trips_and_cache_loads_against_its_shot() {
    let manifest_text = manifest_bytes_for(TRIAL_FIXTURE);
    let manifest = load_manifest(manifest_text.as_bytes()).unwrap();
    assert_eq!(emit_manifest(&manifest).unwrap(), manifest_text);
    let cache = load_cache(TRIAL_FIXTURE, manifest_text.as_bytes()).expect("cache loads");
    assert_eq!(cache.manifest().shot_sha256, sha256_hex(TRIAL_FIXTURE));
    assert_eq!(cache.manifest().cache_type, CacheType::All);
    let paths: Vec<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "data/fluid_data_0001.vdb",
            "mesh/fluid_mesh_0001.bobj.gz",
            "mesh/fluid_mesh_0002.bobj.gz"
        ]
    );
    // Disk order does not matter; content does.
    let mut present = sample_files();
    present.reverse();
    verify_file_set(&manifest, &present).unwrap();
}

#[test]
fn artefact_identity_is_the_file_set_hash() {
    let shot = load_shot(TRIAL_FIXTURE).unwrap();
    let manifest = build_manifest(&shot, sample_files()).unwrap();
    assert_eq!(
        manifest.artefact_sha256,
        file_set_sha256(&manifest.files).unwrap()
    );
    // Mechanical ground truth: sha256 of the reference-form array.
    let array = serde_json::to_value(&manifest.files).unwrap();
    assert_eq!(
        manifest.artefact_sha256,
        sha256_hex(to_d_json(&array).as_bytes())
    );
}

#[test]
fn canonicalize_accepts_authoring_layout() {
    let value: Value = serde_json::from_slice(TRIAL_FIXTURE).unwrap();
    let pretty = serde_json::to_string_pretty(&value).unwrap();
    assert_ne!(pretty.as_bytes(), TRIAL_FIXTURE);
    assert_eq!(
        canonicalize_shot(pretty.as_bytes()).unwrap().as_bytes(),
        TRIAL_FIXTURE
    );
}

/// The run-3 risk: `%.18g` output must parse back to the same f64
/// under the build's serde_json, or canonical documents would not
/// be fixed points. Sweeps every fixture float plus a deterministic
/// pseudo-random set across the magnitudes a shot can carry.
///
/// MEASURED (T2 run 4): fails in a `-p torogao-format` build (26,711
/// of 200,021 values drift by an ulp — serde_json's default fast
/// path), passes when `float_roundtrip` is unified in (any build with
/// torogao-rig or torogao-vrm). The fix — enable the feature here or
/// restrict shot floats — is escalated to Pax, not decided in-lane.
#[test]
#[allow(clippy::approx_constant)] // 1.5708: the fixture literal, see shared_rig
fn reference_float_form_parses_back_exactly() {
    let mut values = vec![
        0.22, 0.5, -1.1, 1.55, 1.5708, 1.35, 2.2360679, 3.2, 3.4, 0.1,
    ];
    values.extend([
        -0.05, 0.34, -0.2, -0.55, 0.65, 0.9, 0.35, 0.2, 0.55, 0.3, 0.15,
    ]);
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..200_000 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let mantissa = (state >> 11) as f64 / (1u64 << 53) as f64;
        let exponent = ((state >> 3) % 13) as i32 - 6;
        values.push(mantissa * 10f64.powi(exponent));
    }
    let mut drifted = Vec::new();
    for value in &values {
        let text = fmt_f64(*value);
        let parsed: f64 = serde_json::from_str(&text).unwrap();
        if parsed.to_bits() != value.to_bits() {
            drifted.push((*value, text, parsed));
        }
    }
    assert!(
        drifted.is_empty(),
        "{} of {} values drifted; first: {:?}",
        drifted.len(),
        values.len(),
        drifted.first()
    );
}

// ================= adversarial: brief-required controls =================

#[test]
fn control_manifest_for_another_shot_is_refused() {
    let spike_manifest = manifest_bytes_for(SPIKE_FIXTURE);
    let error = load_cache(TRIAL_FIXTURE, spike_manifest.as_bytes()).unwrap_err();
    assert!(
        matches!(error, FluidShotError::ShotHashMismatch { .. }),
        "{error}"
    );
}

#[test]
fn control_collider_without_frozen_hash_is_refused() {
    let stripped = edited(TRIAL_FIXTURE, |doc| {
        let animation = doc.pointer_mut("/colliders/1/animation").unwrap();
        animation.as_object_mut().unwrap().remove("frozen_sha256");
    });
    let error = load_shot(&stripped).unwrap_err();
    assert_eq!(
        error,
        FluidShotError::ColliderUnfrozen {
            collider: "Obstacle".to_string()
        }
    );
    // The authoring path refuses it too; no path loads it.
    assert!(matches!(
        canonicalize_shot(&stripped),
        Err(FluidShotError::ColliderUnfrozen { .. })
    ));
    let mut shot = trial_shot();
    shot.colliders[0].animation.frozen_sha256.clear();
    assert!(matches!(
        emit_shot(&shot),
        Err(FluidShotError::ColliderUnfrozen { .. })
    ));
}

#[test]
fn control_flipped_value_byte_is_a_hash_mismatch() {
    let manifest = manifest_bytes_for(TRIAL_FIXTURE);
    let needle = b"\"seed\":1234";
    let at = TRIAL_FIXTURE
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap();
    let mut flipped = TRIAL_FIXTURE.to_vec();
    flipped[at + needle.len() - 1] = b'5'; // seed 1234 → 1235
    assert!(
        load_shot(&flipped).is_ok(),
        "the flip must still be a valid shot"
    );
    let error = load_cache(&flipped, manifest.as_bytes()).unwrap_err();
    assert!(
        matches!(error, FluidShotError::ShotHashMismatch { .. }),
        "{error}"
    );
}

/// Mechanical count: every single-bit flip at every byte of the
/// trial document is refused by the cache loader — none loads.
#[test]
fn control_every_byte_flip_in_the_shot_is_refused() {
    let manifest = manifest_bytes_for(TRIAL_FIXTURE);
    let mut refused = 0usize;
    for index in 0..TRIAL_FIXTURE.len() {
        let mut flipped = TRIAL_FIXTURE.to_vec();
        flipped[index] ^= 0x01;
        if load_cache(&flipped, manifest.as_bytes()).is_err() {
            refused += 1;
        }
    }
    assert_eq!(refused, TRIAL_FIXTURE.len());
}

#[test]
fn control_unknown_cache_type_is_refused() {
    let shot = edited(TRIAL_FIXTURE, |doc| {
        doc["cache_type"] = Value::from("FINAL")
    });
    assert_eq!(
        load_shot(&shot).unwrap_err(),
        FluidShotError::UnknownCacheType {
            found: "FINAL".to_string()
        }
    );
    let manifest = manifest_bytes_for(TRIAL_FIXTURE);
    let manifest = edited(manifest.as_bytes(), |doc| {
        doc["cache_type"] = Value::from("FINAL")
    });
    assert!(matches!(
        load_manifest(&manifest),
        Err(FluidShotError::UnknownCacheType { .. })
    ));
}

// ================= adversarial: further refusals =================

#[test]
fn unknown_solver_is_refused() {
    let shot = edited(TRIAL_FIXTURE, |doc| {
        doc["solver"]["id"] = Value::from("houdini-sop-flip")
    });
    assert!(matches!(
        load_shot(&shot),
        Err(FluidShotError::UnknownSolver { .. })
    ));
}

#[test]
fn tampered_inline_track_is_refused() {
    let shot = edited(TRIAL_FIXTURE, |doc| {
        doc["colliders"][1]["animation"]["track"]["keys"][1]["frame"] = Value::from(25);
    });
    assert!(matches!(
        load_shot(&shot),
        Err(FluidShotError::FrozenAnimationMismatch { .. })
    ));
}

#[test]
fn non_canonical_layout_is_refused_by_the_strict_loader() {
    let mut spaced = TRIAL_FIXTURE.to_vec();
    spaced.push(b'\n');
    assert!(matches!(
        load_shot(&spaced),
        Err(FluidShotError::NonCanonical { .. })
    ));
    let float_resolution = String::from_utf8(TRIAL_FIXTURE.to_vec()).unwrap().replacen(
        "\"resolution_max_cells\":48",
        "\"resolution_max_cells\":48.0",
        1,
    );
    assert_ne!(float_resolution.as_bytes(), TRIAL_FIXTURE);
    assert!(load_shot(float_resolution.as_bytes()).is_err());
}

#[test]
fn unknown_and_duplicate_fields_are_refused() {
    let extra = edited(TRIAL_FIXTURE, |doc| doc["latest_cache"] = Value::from("x"));
    assert!(matches!(
        load_shot(&extra),
        Err(FluidShotError::Malformed { .. })
    ));
    let inner = edited(TRIAL_FIXTURE, |doc| {
        doc["colliders"][1]["mesh"]["sphere"]["segments"] = 64.into()
    });
    assert!(matches!(
        load_shot(&inner),
        Err(FluidShotError::Malformed { .. })
    ));
    let text = String::from_utf8(TRIAL_FIXTURE.to_vec()).unwrap();
    let duplicate = text.replacen("{\"aiming_check\"", "{\"seed\":1,\"aiming_check\"", 1);
    assert!(matches!(
        canonicalize_shot(duplicate.as_bytes()),
        Err(FluidShotError::Malformed { .. })
    ));
}

#[test]
fn manifest_field_disagreement_is_refused() {
    let manifest = manifest_bytes_for(TRIAL_FIXTURE);
    let reseeded = edited(manifest.as_bytes(), |doc| doc["seed"] = Value::from(99));
    let error = load_cache(TRIAL_FIXTURE, &reseeded).unwrap_err();
    assert_eq!(
        error,
        FluidShotError::ManifestFieldMismatch { field: "seed" }
    );
}

#[test]
fn tampered_or_rebaked_file_set_is_refused() {
    let manifest_text = manifest_bytes_for(TRIAL_FIXTURE);
    let tampered = edited(manifest_text.as_bytes(), |doc| {
        doc["files"][0]["size_bytes"] = 7.into()
    });
    assert!(matches!(
        load_manifest(&tampered),
        Err(FluidShotError::ArtefactHashMismatch { .. })
    ));
    // A rebake whose bytes differ is a new artefact, never a
    // substitute for the frozen one.
    let manifest = load_manifest(manifest_text.as_bytes()).unwrap();
    let mut rebaked = sample_files();
    rebaked[0] = CacheFile::from_contents("mesh/fluid_mesh_0001.bobj.gz", b"mesh-1'").unwrap();
    assert!(matches!(
        verify_file_set(&manifest, &rebaked),
        Err(FluidShotError::ArtefactHashMismatch { .. })
    ));
}

#[test]
fn cache_paths_outside_the_cache_are_refused() {
    for path in [
        "../escape.vdb",
        "/abs/file",
        "a//b",
        "a/./b",
        "a\\b",
        "",
        "dir/",
    ] {
        assert!(CacheFile::from_contents(path, b"x").is_err(), "{path:?}");
    }
    let duplicate = vec![sample_files()[0].clone(), sample_files()[0].clone()];
    assert!(file_set_sha256(&duplicate).is_err());
    assert!(file_set_sha256(&[]).is_err());
}

#[test]
fn semantic_violations_are_refused() {
    let mut zero_threshold = trial_shot();
    zero_threshold
        .aiming_check
        .as_mut()
        .unwrap()
        .min_near_vertices = 0;
    let mut ghost_obstacle = trial_shot();
    ghost_obstacle.aiming_check.as_mut().unwrap().obstacle = "Nobody".to_string();
    let mut late_check = trial_shot();
    late_check.aiming_check.as_mut().unwrap().check_frames = vec![10, 41];
    let mut not_finite = trial_shot();
    not_finite.solve.viscosity_solver_scaled = f64::NAN;
    let mut zero_direction = trial_shot();
    zero_direction.source.direction.to_m = zero_direction.source.direction.from_m;
    let mut unsorted_gate = trial_shot();
    unsorted_gate.source.gate.reverse();
    let mut zero_resolution = trial_shot();
    zero_resolution.solve.resolution_max_cells = 0;
    let mut version_two = trial_shot();
    version_two.version = 2;
    for shot in [
        zero_threshold,
        ghost_obstacle,
        late_check,
        not_finite,
        zero_direction,
        unsorted_gate,
        zero_resolution,
        version_two,
    ] {
        assert!(emit_shot(&shot).is_err(), "{shot:?}");
    }
}

#[test]
fn non_json_tokens_from_the_writer_are_refused() {
    // fmt_f64 prints nan/inf; such bytes must never load.
    let text = String::from_utf8(TRIAL_FIXTURE.to_vec()).unwrap();
    let nan = text.replacen(
        "\"viscosity_solver_scaled\":0.2",
        "\"viscosity_solver_scaled\":nan",
        1,
    );
    assert_ne!(nan, text);
    assert!(matches!(
        load_shot(nan.as_bytes()),
        Err(FluidShotError::Malformed { .. })
    ));
}
