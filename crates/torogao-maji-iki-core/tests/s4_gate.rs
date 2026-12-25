//! S4 gate battery: the real gate, run against the S5-completed
//! CSV tables and the S1 frozen pose documents (tracked fixtures
//! at `tests/fixtures/csv` and `tests/fixtures/s1-in` — the pose
//! documents hash-verified against the pins below; provenance in
//! `tests/fixtures/README.md`). `MAJI_IKI_CSV_DIR` /
//! `MAJI_IKI_S1_DIR` still override for seats holding live data.
//!
//! Gate lines (BUILD-PLAN §S4):
//! - every phase state reachable AND completable in a scripted
//!   playthrough (driven through recorded steps over the same
//!   phase machine the S2 replay machinery uses; the S2
//!   canonical replay checksum is re-asserted here);
//! - all 4 poses / all clips / still families exercised,
//!   enumerated in the test output;
//! - the nine characters bound from the Prof table (Q10).

use std::collections::BTreeSet;
use std::path::PathBuf;

use torogao_maji_iki_core::audio::{ClipCategory, Namespace, TOTAL_CLIP_COUNT, classify};
use torogao_maji_iki_core::characters::bind_characters;
use torogao_maji_iki_core::data::{Lang, load_tables};
use torogao_maji_iki_core::mesh_parts::{
    BodyTexture, MeshAssembly, MeshPart, MeshPose, ZoomKind, ZoomPresentation,
};
use torogao_maji_iki_core::part_rig::{ClockKind, Pose, PoseRuntime, eval_clip};
use torogao_maji_iki_core::phase::Phase;
use torogao_maji_iki_core::presentation::{
    PresentationEngine, Step, adv_scene, fadv_scene, sadv_scene,
};
use torogao_maji_iki_core::replay::{canonical_script, run_replay};
use torogao_maji_iki_core::save::sha256_hex;
use torogao_maji_iki_core::stills::{
    FrameSpurt, SequencePlayer, StaticSwap, StillFamily, parse_fadv_sequence,
};
use torogao_maji_iki_core::time_loop::Edition;

fn seat_dir(env: &str, rel: &str) -> PathBuf {
    if let Ok(dir) = std::env::var(env) {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn csv_dir() -> PathBuf {
    seat_dir("MAJI_IKI_CSV_DIR", "tests/fixtures/csv")
}

fn s1_dir() -> PathBuf {
    seat_dir("MAJI_IKI_S1_DIR", "tests/fixtures/s1-in")
}

/// The S1 twin-run file hashes (S1-RECORD.md, hatch): the
/// copies in the seat must match them byte for byte. The four
/// pose pins are the mesh-geometry amendment of 2026-12-21
/// (superseding the part-binding amendment of 2026-12-19;
/// mesh-fold RECORD), which folded each part's mesh geometry
/// (sprite-part-mesh/1) into the pose documents; the other
/// five pins remain the twin-run values.
const S1_FILE_HASHES: [(&str, &str); 9] = [
    (
        "import-report.json",
        "28ed69480a02779f4bec9b2c60945eff64e9dff4ee139e9f3d350ce75f3a5c5f",
    ),
    (
        "pose-8602.json",
        "24e60578a040619aa406e60ada44dc036599e87ec9557820d5b38d721d75bc68",
    ),
    (
        "pose-8603.json",
        "9185a7253930ac69b255a72ae3bf07b1b5dbbfb8c3590677ddb8238c5ecbdd82",
    ),
    (
        "pose-8604.json",
        "15eff8a761d3d871cba70937df337bd0f0810f75a21a14f5fc14e4a8ade22994",
    ),
    (
        "pose-8605.json",
        "46f3b5b6708388354a4e9459fa60f498dfc2612eb3f6add41698b6342354710b",
    ),
    (
        "reactions-8602.json",
        "4a4042c454e8ede268615cd42c2d5e49b6a26a6e092fbd65ceb5d2c06959616a",
    ),
    (
        "reactions-8603.json",
        "cf88e0494a4b51260db982697e544b93d99e0dff5587ee8ef5ac417d957dec87",
    ),
    (
        "reactions-8604.json",
        "2736ea8d5d0b7692661f01777645416f85e397ceca699f9ca61eb6c8a00fc636",
    ),
    (
        "reactions-8605.json",
        "a1f1931ad5f7b8356039b35ad59fdcd4ee9e5e90433ba4542aa17d5294935cc9",
    ),
];

fn load_pose(path_id: u32) -> Pose {
    let dir = s1_dir();
    let pose_text = std::fs::read_to_string(dir.join(format!("pose-{path_id}.json")))
        .unwrap_or_else(|e| panic!("read pose {path_id}: {e}"));
    let reactions_text = std::fs::read_to_string(dir.join(format!("reactions-{path_id}.json")))
        .unwrap_or_else(|e| panic!("read reactions {path_id}: {e}"));
    Pose::from_json(&pose_text, Some(&reactions_text))
        .unwrap_or_else(|e| panic!("parse pose {path_id}: {e}"))
}

#[test]
fn s4_gate_s1_inputs_hash_verified() {
    let dir = s1_dir();
    for (name, expected) in S1_FILE_HASHES {
        let bytes = std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("read {name}: {e}"));
        assert_eq!(sha256_hex(&bytes), expected, "hash of {name}");
        println!("gate s1-in {name}: sha256 verified");
    }
}

#[test]
fn s4_gate_all_poses_and_clips_exercised() {
    let mut poses_exercised = 0usize;
    let mut clips_exercised: BTreeSet<String> = BTreeSet::new();
    let mut clip_instances = 0usize;
    let mut oneshot_instances = 0usize;
    for path_id in [8602u32, 8603, 8604, 8605] {
        let pose = load_pose(path_id);
        poses_exercised += 1;
        assert_eq!(pose.sheet.cell_size, (64, 64));
        assert_eq!(pose.sheet.texture_size, (2048, 2048));
        let mut runtime = PoseRuntime::new(pose.clone());
        for clip in &pose.clips {
            clip_instances += 1;
            clips_exercised.insert(format!("{path_id}:{}", clip.name));
            match clip.clock.kind {
                ClockKind::FemaleLoop | ClockKind::BoyLoop => {
                    // Evaluate across the loop, incl. the seam.
                    for t in [0.0, 0.25, 0.5, 0.75, 0.999] {
                        let frame = eval_clip(clip, t);
                        assert!(!frame.is_empty(), "{} {} empty at {t}", path_id, clip.name);
                    }
                    if clip.clock.kind == ClockKind::BoyLoop {
                        runtime.select_boy_clip(&clip.name).unwrap();
                        let _ = runtime.evaluate();
                    }
                }
                ClockKind::OneShot => {
                    oneshot_instances += 1;
                    runtime.start_clip(&clip.name).unwrap();
                }
            }
        }
        // The reaction table fires, and every started one-shot
        // retires within its 200 ticks.
        let started = runtime.trigger("快感ビクン").unwrap();
        assert_eq!(started, "ビクンバック");
        let mut fired_params = Vec::new();
        for _ in 0..200 {
            for event in runtime.tick() {
                fired_params.push(event.param);
            }
        }
        assert!(
            runtime.active_clips().is_empty(),
            "one-shots retired at u >= 1"
        );
        assert!(
            fired_params.contains(&"ピストン".to_string()),
            "clip events fired"
        );
        // A full female+boy loop of runtime ticks evaluates.
        for _ in 0..500 {
            runtime.tick();
        }
        assert!(!runtime.evaluate().is_empty());
        println!(
            "gate pose {path_id} ({}): {} clips exercised",
            pose.name,
            pose.clips.len()
        );
    }
    assert_eq!(poses_exercised, 4);
    assert_eq!(clip_instances, 28, "4 poses x 7 clips");
    assert_eq!(oneshot_instances, 12, "4 poses x 3 one-shot reaction clips");
    assert_eq!(clips_exercised.len(), 28);
    println!("gate poses/clips: 4 poses, 28 clip instances (12 one-shot), all exercised");
}

#[test]
fn s4_gate_characters_bind_from_prof() {
    let tables = load_tables(&csv_dir()).unwrap();
    let profiles = bind_characters(&tables).unwrap();
    assert_eq!(profiles.len(), 9);
    let expected_families = [
        StillFamily::Timed(1), // アリナ: fallback (Q7 names no rule for her)
        StillFamily::Timed(1), // ミサキ
        StillFamily::Timed(2), // ユキノ
        StillFamily::Timed(3), // リコ
        StillFamily::Timed(4), // ヒカリ
        StillFamily::Timed(5), // コハル
        StillFamily::Timed(1), // シズク: fallback
        StillFamily::Timed(1), // ユズハ: fallback
        StillFamily::Timed(1), // マナ: fallback
    ];
    for (profile, family) in profiles.iter().zip(expected_families.iter()) {
        assert_eq!(&profile.still_family, family, "{}", profile.chara_id);
        assert!(!profile.display_name[0].is_empty(), "{}", profile.chara_id);
        println!(
            "gate character {} {}: face {:?}/{:?}, costume {}/{}, still {}",
            profile.index,
            profile.chara_id,
            profile.face,
            profile.face_x,
            profile.costume.id,
            profile.costume_x.id,
            profile.still_family.base_name()
        );
    }
}

#[test]
fn s4_gate_still_families_exercised() {
    let mut exercised: BTreeSet<String> = BTreeSet::new();
    for family in StillFamily::ALL {
        if family.is_timed() {
            let mut player = SequencePlayer::new(parse_fadv_sequence("1|2|2|2|3|2"));
            let first = player.current_texture(family).unwrap();
            for _ in 0..2 {
                player.tick();
            }
            let second = player.current_texture(family).unwrap();
            assert_ne!(first, second);
            exercised.insert(first);
        } else {
            let swap = StaticSwap::new(family, "");
            exercised.insert(swap.texture_name());
        }
    }
    let mut spurt = FrameSpurt::new(3);
    spurt.tick();
    spurt.tick();
    spurt.tick();
    assert_eq!(spurt.current_cell(), 1);
    exercised.insert(spurt.texture_name());
    assert_eq!(exercised.len(), 17, "16 families + the spurt form");
    println!("gate stills: 17 family forms exercised: {exercised:?}");
}

#[test]
fn s4_gate_mesh_parts_exercised() {
    let mut assembly = MeshAssembly::new(vec![
        MeshPart {
            name: "oppai".into(),
            mesh_index: 1,
            material_index: Some(0),
        },
        MeshPart {
            name: "oshiri".into(),
            mesh_index: 2,
            material_index: None,
        },
        MeshPart {
            name: "ashi".into(),
            mesh_index: 3,
            material_index: None,
        },
    ]);
    assembly
        .pose_part(
            "oppai",
            MeshPose {
                pos_milli: [0, 5, 0],
                euler_millirad: [0; 3],
                scale_milli_pct: [100_000; 3],
            },
        )
        .unwrap();
    let zoom = ZoomPresentation::open(&assembly, ZoomKind::Breast, "oppai", 2000).unwrap();
    assert_eq!(zoom.effective_scale_milli_pct(&assembly), [200_000; 3]);
    assert_eq!(BodyTexture::EroSurv07_1.name(), "EroSurv07_1");
    println!("gate mesh: assembly posed, zoom applied, body textures named");
}

#[test]
fn s4_gate_audio_wiring() {
    assert_eq!(TOTAL_CLIP_COUNT, 527); // 0.551 cue map of record (was 520 in 0.470)
    assert_eq!(classify(Namespace::Se, 2100), Some(ClipCategory::VoiceLoop));
    assert_eq!(classify(Namespace::Bgm, 74), Some(ClipCategory::Bgm));
    println!("gate audio: 527 clips accounted by category ranges");
}

#[test]
fn s4_gate_scripted_playthrough_completes_every_phase() {
    // The S2 replay machinery still lands its canonical
    // checksum — the playthrough below runs on the same phase
    // machine.
    let replayed = run_replay(Edition::Paid, 0xC0FFEE, &canonical_script());
    assert_eq!(replayed.checksum_hex(), "20dff6dbfebf5e65");

    let tables = load_tables(&csv_dir()).unwrap();
    let profiles = bind_characters(&tables).unwrap();
    let adv_id = tables.adv[0].id.clone();
    let adv_lines = adv_scene(&tables, Lang::Ja, &adv_id);
    assert!(!adv_lines.is_empty());
    let sadv_id = tables.sadv[0].id.clone();
    let class_lines = sadv_scene(&tables, Lang::Ja, &sadv_id);
    assert!(!class_lines.is_empty());
    let fadv_id = tables.fadv[0].id.clone();
    let fadv_lines = fadv_scene(&tables, Lang::Ja, &fadv_id);
    assert!(
        !fadv_lines.is_empty(),
        "FADV scene text loads for the sex-room script"
    );
    println!(
        "gate playthrough scripts: adv {adv_id}={} lines, sadv {sadv_id}={} lines, fadv {fadv_id}={} lines",
        adv_lines.len(),
        class_lines.len(),
        fadv_lines.len()
    );

    let mut engine = PresentationEngine::new(adv_lines.clone(), class_lines.clone());
    let mut frames = Vec::new();
    let mut run = |engine: &mut PresentationEngine, step: Step| {
        let frame = engine.apply(step).unwrap();
        frames.push(frame);
    };

    // Title -> Home.
    run(&mut engine, Step::Tick(1));
    run(&mut engine, Step::PlayBgm("00074".to_string()));
    run(&mut engine, Step::EnterPhase(Phase::Home));
    run(&mut engine, Step::Tick(1));
    // Home -> FieldDungeon: generate a floor, fight via S2 is
    // the replay's line; the presentation completes on the
    // generated floor.
    run(&mut engine, Step::EnterPhase(Phase::FieldDungeon));
    run(&mut engine, Step::GenerateDungeon { seed: 0xA51 });
    run(&mut engine, Step::Tick(2));
    run(&mut engine, Step::EnterPhase(Phase::Home));
    // Home -> ADV: play a timed still alongside the script.
    run(&mut engine, Step::EnterPhase(Phase::Adv));
    run(
        &mut engine,
        Step::PlayStill {
            family: StillFamily::Timed(2),
            sequence: parse_fadv_sequence("1|2|2|2|ONCE"),
        },
    );
    run(&mut engine, Step::PlayVoiceSe(100));
    for _ in 0..adv_lines.len() {
        run(&mut engine, Step::AdvanceLine);
        run(&mut engine, Step::Tick(1));
    }
    // ADV -> Classroom.
    run(&mut engine, Step::EnterPhase(Phase::Classroom));
    for _ in 0..class_lines.len() {
        run(&mut engine, Step::AdvanceLine);
    }
    // Classroom -> SexRoom: full session.
    run(&mut engine, Step::EnterPhase(Phase::SexRoom));
    run(
        &mut engine,
        Step::StartSexRoom {
            pose: Box::new(load_pose(8602)),
            character: profiles[1].clone(),
        },
    );
    run(&mut engine, Step::SelectEventTrack("バック".to_string()));
    run(&mut engine, Step::SelectBoyClip("立ち".to_string()));
    run(&mut engine, Step::Tick(10));
    run(&mut engine, Step::SelectBoyClip("萎え".to_string()));
    run(&mut engine, Step::Tick(10));
    run(&mut engine, Step::SelectBoyClip("base-boy".to_string()));
    run(&mut engine, Step::PlaySystemSe("PISTON".to_string()));
    run(&mut engine, Step::TriggerReaction("快感ビクン".to_string()));
    // One-shot duration is 200 ticks; run past it.
    run(&mut engine, Step::Tick(260));
    let session = engine.sex_room().expect("session exists");
    assert!(
        session.completed_reactions() >= 1,
        "a reaction played to completion"
    );
    assert!(
        !session.character().is_alternate(),
        "X presentation releases when the layer retires"
    );
    run(&mut engine, Step::EnterPhase(Phase::Home));

    let completed = engine.completed_phases();
    assert_eq!(
        completed,
        vec![
            Phase::Title,
            Phase::Home,
            Phase::FieldDungeon,
            Phase::Adv,
            Phase::Classroom,
            Phase::SexRoom
        ],
        "every phase reachable AND completable"
    );
    // Audio cues were resolved along the way (BGM + voice + SE).
    let cue_count: usize = frames.iter().map(|f| f.audio_cues.len()).sum();
    assert!(
        cue_count >= 3,
        "bgm/voice/se cues resolved, got {cue_count}"
    );
    let sex_frame = frames
        .iter()
        .rev()
        .find(|f| f.phase == Phase::SexRoom && f.parts.is_some())
        .expect("a sex-room frame with composed parts");
    assert!(!sex_frame.parts.as_ref().unwrap().is_empty());
    println!(
        "gate playthrough: 6/6 phases completed, {} steps, {} audio cues",
        frames.len(),
        cue_count
    );
}
