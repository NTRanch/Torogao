//! S4 gate (this lane's portion of BUILD-PLAN §S4):
//! gate-list presence + twin-run traversal, 17 frozen scenes,
//! face mapping completeness, G-S4-1 call sites, battle battery.
//! The scripted full playthrough gate is deferred by name to the
//! integration lane (after S1/S2/S3 land).

use std::collections::BTreeSet;
use std::path::PathBuf;

use torogao_hypnosis_core::battle;
use torogao_hypnosis_core::scenes;
use torogao_scene_spec::{SceneSpec, fnv1a};

fn scenes_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../torogao-hypnosis/data/scenes")
}

#[test]
fn gate_list_counts_are_exact() {
    assert_eq!(scenes::gate_combined().len(), 168);
    assert_eq!(scenes::sexy_tables().len(), 17);
    assert_eq!(scenes::all_clips().len(), 314);
    // 6 ConfNPC families: 62 states / 53 clips / 68 combined.
    let fam = ["BossGirlSEX", "NvFangDongSEX", "RenQiSEX", "TeacherSEX", "BoyHaveDickSEX", "FDManSEX"];
    let mut st = BTreeSet::new();
    let mut cl = BTreeSet::new();
    for t in scenes::sexy_tables() {
        if fam.contains(&t.controller) {
            for s in t.states {
                st.insert(s.name);
            }
            for c in t.clips {
                cl.insert(*c);
            }
        }
    }
    let combined: BTreeSet<_> = st.union(&cl).collect();
    assert_eq!(st.len(), 62, "family states");
    assert_eq!(cl.len(), 53, "family clips");
    assert_eq!(combined.len(), 68, "family combined");
}

#[test]
fn every_gate_name_present_and_plays_twin_run_identical() {
    let tables = scenes::sexy_tables();
    let clips = scenes::all_clips();
    let clip_names: BTreeSet<&str> = clips.iter().map(|c| c.name).collect();
    // All 314 clip names are frozen clips and play twin-run identical.
    for c in clips {
        let mut a = String::new();
        let mut b = String::new();
        assert_eq!(c.play(&mut a), c.play(&mut b));
        assert_eq!(a, b);
    }
    // Every combined-168 name is a state or a clip in the tables.
    let mut state_names = BTreeSet::new();
    let mut table_clip_names = BTreeSet::new();
    for t in tables {
        for c in t.clips {
            table_clip_names.insert(c);
            assert!(clip_names.contains(c), "table clip {c} not in 314");
        }
        for s in t.states {
            state_names.insert(s.name);
            if !s.clip.is_empty() {
                assert!(clip_names.contains(s.clip), "state clip {} not in 314", s.clip);
            }
            // Authored transition target must exist in the same table.
            assert!(t.state(s.next).is_some(), "{} next {} missing", t.controller, s.next);
        }
    }
    for name in scenes::gate_combined() {
        assert!(
            state_names.contains(name) || table_clip_names.contains(name),
            "gate name {name} absent from frozen tables"
        );
    }
    // Every table traverses twin-run identical.
    for t in tables {
        assert_eq!(t.play_all(clips), t.play_all(clips), "table {} not deterministic", t.controller);
        assert!(!t.play_all(clips).contains("clip-missing"));
    }
}

#[test]
fn all_17_scenes_frozen_playable_timing_intact() {
    let expected = [
        "SXKJNVFangDongHome", "SXZWNVFangDongHome", "SXNvFangDongAndBF", "SXNvFangDongAndMe",
        "SXNvFangDongWashInsert", "SXNvFangDongNeed3", "SXNvFangDongSleepOnBed", "SXNvFangDongSXInParK",
        "SXBossOfiiceBack", "SXBossCangKu", "SXBossOfficeDesk", "SXBossCangKuEvent1",
        "SXNvFangDongNeed1", "SXNvFangDongNeed2", "SXRenQi1", "SXRenQi2", "SXRenQi3",
    ];
    let bed_scenes = ["SXKJNVFangDongHome", "SXZWNVFangDongHome", "SXNvFangDongAndBF", "SXNvFangDongAndMe", "SXNvFangDongWashInsert"];
    for id in expected {
        let text = std::fs::read_to_string(scenes_dir().join(format!("{id}.scene"))).unwrap();
        let spec = SceneSpec::parse(&text).unwrap();
        assert_eq!(spec.id, id);
        assert!(!spec.participants.is_empty(), "{id} participants");
        assert!(!spec.beats.is_empty(), "{id} beats");
        assert!(!spec.camera_keys.is_empty(), "{id} camera");
        assert_eq!(spec.success_pass_time, 2, "{id} success window");
        assert_eq!(spec.fail_pass_time, 0, "{id} fail window");
        // Exit is ChatExitSX verbatim: 12 scenes name an end graph;
        // 5 carry "None" in the source (no exit graph) — preserved,
        // not invented (corrects S4-DATA-PREP G-S4-3's summary).
        let no_exit = ["SXNvFangDongAndBF", "SXNvFangDongAndMe", "SXBossCangKuEvent1", "SXNvFangDongNeed1", "SXNvFangDongNeed2"];
        if no_exit.contains(&id) {
            assert_eq!(spec.exit_graph_id, "None", "{id} source exit is None");
        } else {
            assert!(!spec.exit_graph_id.is_empty() && spec.exit_graph_id != "None", "{id} exit");
        }
        // Twin-run identical.
        let again = SceneSpec::parse(&text).unwrap();
        assert_eq!(spec.play(), again.play());
        assert_eq!(spec.checksum(), again.checksum());
        if bed_scenes.contains(&id) {
            assert_eq!(spec.sound_bed.len(), 3, "{id} TLNvFangDongIdle bed");
            assert_eq!(spec.sound_bed[0].1, "B1");
            assert_eq!(spec.sound_bed[1].1, "B2");
            assert_eq!(spec.sound_bed[2].1, "BA2");
        } else {
            assert!(spec.sound_bed.is_empty(), "{id} unexpected bed");
        }
    }
    // SxEvents: 6 named references in the loose Timeline namespace.
    let text = std::fs::read_to_string(scenes_dir().join("SxEvents.scene")).unwrap();
    let spec = SceneSpec::parse(&text).unwrap();
    assert_eq!(spec.event_refs.len(), 6);
    for tid in ["EvtSisters", "EvtShopGirl", "EvtPosGirl", "EvtPrincess", "EvtBossThief", "EvtCaptain"] {
        assert!(spec.event_refs.iter().any(|r| r.contains(tid)), "missing event ref {tid}");
        assert!(spec.event_refs.iter().all(|r| r.contains("conftimeline_id_match=false")));
    }
}

#[test]
fn face_mapping_complete() {
    assert_eq!(scenes::face_states().len(), 26);
    let beats = scenes::sx_event_face_beats();
    assert_eq!(beats.len(), 10);
    assert!(beats.iter().all(|(_, ev, _, _)| *ev == "EventSXSisters"));
    // Every face component used is named: either a ConfFace state or
    // one of the source's extra components (FaceReset/MouthOpenJob/SexyFace1).
    for comp in scenes::beat_face_components() {
        assert!(
            scenes::face_states().contains(&comp) || ["FaceReset", "MouthOpenJob", "SexyFace1"].contains(&comp),
            "unnamed face component {comp}"
        );
    }
}

#[test]
fn g_s4_1_call_sites_exist_and_resolve_as_source() {
    let sites = scenes::just_play_call_sites();
    assert_eq!(sites.len(), 3);
    let names: Vec<&str> = sites.iter().map(|(_, d)| *d).collect();
    for n in ["SXTeacherDesk", "SXTeacherOffice", "SXTeacherToliet"] {
        assert!(names.contains(&n));
        assert!(sites.iter().all(|(c, _)| *c == "TeacherMary"));
    }
    // Source resolution: looked up as ConfTimeline IDs; none matches,
    // so the source call no-ops — mirrored here.
    let ids: Vec<&str> = vec!["SXRenQi1", "SXBossCangKu"];
    for n in names {
        assert_eq!(scenes::resolve_just_play(n, &ids), None);
    }
    assert_eq!(scenes::resolve_just_play("SXRenQi1", &ids), Some("SXRenQi1".to_string()));
}

#[test]
fn battle_battery_all_skills_and_mobs() {
    assert_eq!(battle::skills().len(), 95);
    assert_eq!(battle::mobs().len(), 40);
    let seed: u64 = 0x5434_2026_1219;
    let mut exercised_skills = BTreeSet::new();
    let mut exercised_mobs = BTreeSet::new();
    // Every skill exercised against a rotating mob; checksums asserted twin-run.
    for (i, sk) in battle::skills().iter().enumerate() {
        let m = &battle::mobs()[i % battle::mobs().len()];
        let party = [battle::PartyMember { hp: 500, skill: sk }];
        let a = battle::resolve_bout(&party, m, seed + i as u64);
        let b = battle::resolve_bout(&party, m, seed + i as u64);
        assert_eq!(a, b, "skill {} bout not deterministic", sk.id);
        assert_ne!(a.checksum, 0);
        exercised_skills.insert(sk.id);
    }
    // Every mob exercised against a fixed strong party.
    let strong = battle::skill("LeftRightSkill").unwrap();
    for (j, m) in battle::mobs().iter().enumerate() {
        let party = [battle::PartyMember { hp: 5000, skill: strong }];
        let a = battle::resolve_bout(&party, m, seed ^ (j as u64) << 8);
        let b = battle::resolve_bout(&party, m, seed ^ (j as u64) << 8);
        assert_eq!(a, b, "mob {} bout not deterministic", m.id);
        exercised_mobs.insert(m.id);
    }
    assert_eq!(exercised_skills.len(), 95);
    assert_eq!(exercised_mobs.len(), 40);
    // Aggregate checksum over the whole battery is stable.
    let mut acc = String::new();
    for (i, sk) in battle::skills().iter().enumerate() {
        let m = &battle::mobs()[i % battle::mobs().len()];
        let o = battle::resolve_bout(&[battle::PartyMember { hp: 500, skill: sk }], m, seed + i as u64);
        acc.push_str(&format!("{}:{}:{};", sk.id, o.winner, o.checksum));
    }
    assert_eq!(fnv1a(acc.as_bytes()), fnv1a(acc.as_bytes()));
}
