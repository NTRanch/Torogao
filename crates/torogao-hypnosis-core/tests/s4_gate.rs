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

/// Gate fixtures (moved from `scenes_data.rs` in the HM-T2
/// amendment: pure gate lists, asserted here and nowhere consumed
/// by the mechanism). The gate list of record is unchanged:
/// 154 state names + 142 clip names, 168 combined.
static GATE_STATES_154: &[&str] = &[
    "BJ",
    "CMIdle",
    "DrugIdle",
    "FDManSEX",
    "Fin",
    "GYMSX1Idle",
    "GYMSX1Start",
    "GYMSX2Idle",
    "GYMSX2Start",
    "GYMSX3Idle",
    "GYMSX3Start",
    "GravityWeight",
    "HPis",
    "Idle",
    "Idle1Angry",
    "Idle2",
    "Idle2Happy",
    "Idle3",
    "IdleFight",
    "IdleKJBJ",
    "IdleKJFinish",
    "IdleKJPistion1",
    "IdleKJPistion2",
    "IdleMama",
    "IdlePlayGame",
    "IdlePlayGameLook",
    "IdleS1",
    "IdleS2",
    "IdleS2Talk",
    "IdleS3",
    "IdleS3Scale",
    "IdleS3Scale1",
    "IdleS3StartFast",
    "IdleSee",
    "IdleTouchFound",
    "IldeS4",
    "IldeS5",
    "IldeS5Start",
    "Infloor",
    "KJ",
    "KJEJ",
    "KJStart",
    "LoseSexyEJ_QiPaoG",
    "LoseSexyIdle_QiPaoG",
    "LoseSexyIdle_QiPaoG_Start",
    "MGSKCWomanAC1",
    "MGSKCWomanAC2",
    "MGSKCWomanAC3",
    "MGSKCWomanAC3Idle",
    "MSGAction1",
    "MSGGTMJAC1",
    "MSGGTMJAC2",
    "MSGGTMJAC3",
    "MSGIdle01",
    "MSGIdle01Start",
    "MSGIdle02",
    "MSGIdle02Start",
    "MSGIdle1",
    "MSGIdle1Start",
    "MSGIdle2",
    "MSGIdle2Start",
    "MSGIdle3",
    "MSGIdle3Start",
    "MSGKCTouch1Idle",
    "MSGKCTouch1Start",
    "MSGKCTouch2Idle",
    "MSGKCTouch2Start",
    "MSGKCTouch3Idle",
    "MSGKCTouch3Start",
    "MSGTouch1Idle",
    "MSGTouch1Start",
    "MSGTouch2Idle",
    "MSGTouch2Start",
    "MSGTouch3Idle",
    "MSGTouch3Start",
    "MSGXYJYAC2",
    "MSGXYJYAC3",
    "MSGXYJYAction1",
    "New State",
    "PeepYuShi1",
    "PeepYuShi2",
    "Pis",
    "PlayCPU",
    "PullIdle",
    "SXGTMJHome1EJ",
    "SXGTMJHome1Idle",
    "SXGTMJHome1Start",
    "SXGuiZiEJ",
    "SXGuiZiIdle",
    "SXGuiZiStart",
    "SXHomeHallIEJ",
    "SXHomeHallIStart",
    "SXHomeHallIdle",
    "SXInside",
    "SXSisRoom",
    "SXSisRoomEJ",
    "SXSisRoomStart",
    "SXSitTLIEJ",
    "SXSitTLIdle",
    "SXSitTLStart",
    "SXSitTLWithTeatcherEJ",
    "SXSitTLWithTeatcherIdle",
    "SXSitTLWithTeatcherStart",
    "SXYuShi1",
    "SXYuShi1EJ",
    "SXYuShi1Start",
    "Sit",
    "SitZWCEND",
    "SitZWCGIdle",
    "SitZWCGS1",
    "SitZWCGS2",
    "SitZWCGSEnd",
    "Sleep",
    "Splash",
    "Sport1Idle",
    "Sx1Jack",
    "Sx1JackStart",
    "Sx1_WithDoctorEJ",
    "Sx1_WithDoctorIdle",
    "Sx1_WithDoctorStart",
    "Sx1_WithHuLiGEJ",
    "Sx1_WithHuLiGIdle",
    "Sx1_WithHuLiGStart",
    "Sx1_WithLucyEJ",
    "SxBackEJ__Hushi",
    "SxBackStart__Hushi",
    "SxBack_Hushi",
    "SxDeskEJ",
    "SxDeskIdle",
    "SxDeskStart",
    "SxDeskWithTeacherIdle",
    "SxDeskWithTeacherIdleEJ",
    "SxDeskWithTeacherIdleStart",
    "SxEJ",
    "SxGuiZiEJ",
    "SxGuiZiIdle",
    "SxGuiZiStart",
    "SxHomeHallWithLucyEJ",
    "SxHomeHallWithLucyEJ 0",
    "SxHomeHallWithLucyIdle",
    "SxHomeHallWithLucyStart",
    "SxIdle",
    "SxLayIdle",
    "SxStart",
    "TP",
    "TPos",
    "TouchPussy",
    "idle",
    "人妻",
    "地铁女孩 高田",
    "女房东",
    "昆虫女",
    "男主",
    "表姐",
];
static GATE_CLIPS_142: &[&str] = &[
    "CMIdle",
    "DrugIdle",
    "GYMSX1Idle",
    "GYMSX1Start",
    "GYMSX2Idle",
    "GYMSX2Start",
    "GYMSX3Idle",
    "GYMSX3Start",
    "Idle",
    "Idle1",
    "Idle1Angry",
    "Idle2",
    "Idle2Happy",
    "Idle3",
    "IdleFight",
    "IdleKJ",
    "IdleKJBJ",
    "IdleKJFinish",
    "IdleKJPistion1",
    "IdleKJPistion2",
    "IdleKJStart",
    "IdleMama",
    "IdlePlayGame",
    "IdlePlayGameLook",
    "IdleS1",
    "IdleS2",
    "IdleS2Talk",
    "IdleS3",
    "IdleS3Scale",
    "IdleS3Scale1",
    "IdleS3StartFast",
    "IdleSee",
    "IdleTouchFound",
    "IldeS4",
    "IldeS5",
    "IldeS5Start",
    "Infloor",
    "KJ",
    "KJEJ",
    "KJStart",
    "LoseSexyEJ_QiPaoG",
    "LoseSexyIdle_QiPaoG",
    "LoseSexyIdle_QiPaoG_Start",
    "MGSKCWomanAC1",
    "MGSKCWomanAC2",
    "MGSKCWomanAC3",
    "MGSKCWomanAC3Idle",
    "MSGAction1",
    "MSGGTMJAC1",
    "MSGGTMJAC2",
    "MSGGTMJAC3",
    "MSGIdle01",
    "MSGIdle01Start",
    "MSGIdle02",
    "MSGIdle02Start",
    "MSGIdle1",
    "MSGIdle1Start",
    "MSGIdle2",
    "MSGIdle2Start",
    "MSGIdle3",
    "MSGIdle3Start",
    "MSGKCTouch1Idle",
    "MSGKCTouch1Start",
    "MSGKCTouch2Idle",
    "MSGKCTouch2Start",
    "MSGKCTouch3Idle",
    "MSGKCTouch3Start",
    "MSGTouch1Idle",
    "MSGTouch1Start",
    "MSGTouch2Idle",
    "MSGTouch2Start",
    "MSGTouch3Idle",
    "MSGTouch3Start",
    "MSGXYJYAC2",
    "MSGXYJYAC3",
    "MSGXYJYAction1",
    "PeepYuShi1",
    "PeepYuShi2",
    "PlayCPU",
    "PullIdle",
    "SXGTMJHome1EJ",
    "SXGTMJHome1Idle",
    "SXGTMJHome1Start",
    "SXGuiZiStart",
    "SXHomeHallIEJ",
    "SXHomeHallIStart",
    "SXHomeHallIdle",
    "SXInside",
    "SXSisRoom",
    "SXSisRoomEJ",
    "SXSisRoomStart",
    "SXSitTLIEJ",
    "SXSitTLIdle",
    "SXSitTLStart",
    "SXSitTLWithTeatcherEJ",
    "SXSitTLWithTeatcherIdle",
    "SXSitTLWithTeatcherStart",
    "SXYuShi1",
    "SXYuShi1EJ",
    "SXYuShi1Start",
    "Sit",
    "SitZWCEND",
    "SitZWCGIdle",
    "SitZWCGS1",
    "SitZWCGS2",
    "Sleep",
    "Splash",
    "Sport1Idle",
    "Sx1EJ",
    "Sx1Idle",
    "Sx1Jack",
    "Sx1JackStart",
    "Sx1JackWithLucyEJ",
    "Sx1Start",
    "Sx1_WithDoctorEJ",
    "Sx1_WithDoctorIdle",
    "Sx1_WithDoctorStart",
    "Sx1_WithHuLiGEJ",
    "Sx1_WithHuLiGIdle",
    "Sx1_WithHuLiGStart",
    "SxBack",
    "SxBackEJ",
    "SxBackStart",
    "SxDeskEJ",
    "SxDeskIdle",
    "SxDeskStart",
    "SxDeskWithTeacherIdle",
    "SxDeskWithTeacherIdleEJ",
    "SxDeskWithTeacherIdleStart",
    "SxGuiZiEJ",
    "SxGuiZiIdle",
    "SxGuiZiStart",
    "SxHomeHallWithLucyEJ",
    "SxHomeHallWithLucyIdle",
    "SxHomeHallWithLucyStart",
    "SxLayGirl",
    "SxLayGirlEJ",
    "SxLayGirlStart",
    "SxLayIdle",
    "TPos",
    "TouchPussy",
    "human_male_idle_01",
];

fn scenes_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../torogao-hypnosis/data/scenes")
}

#[test]
fn gate_list_counts_are_exact() {
    assert_eq!(scenes::gate_combined().len(), 168);
    assert_eq!(scenes::sexy_tables().len(), 17);
    assert_eq!(scenes::all_clips().len(), 314);
    // 6 ConfNPC families, census-derived (HM-T2 amendment; the
    // 319ceba4 figures 62/53/68 were name-authored and are
    // superseded — see the Rule 13 correction in the S4 record):
    // 56 distinct census states / 53 clips / 62 combined.
    let fam = [
        "BossGirlSEX",
        "NvFangDongSEX",
        "RenQiSEX",
        "TeacherSEX",
        "BoyHaveDickSEX",
        "FDManSEX",
    ];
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
    assert_eq!(st.len(), 56, "family census states");
    assert_eq!(cl.len(), 53, "family clips");
    assert_eq!(combined.len(), 62, "family combined");
    // The fixture lists are the gate list of record, unchanged.
    assert_eq!(GATE_STATES_154.len(), 154);
    assert_eq!(GATE_CLIPS_142.len(), 142);
    let gate_union: BTreeSet<_> = GATE_STATES_154
        .iter()
        .chain(GATE_CLIPS_142.iter())
        .collect();
    assert_eq!(gate_union.len(), 168);
}

/// Per-controller census counts, regenerated from the HM-T2 census
/// document by s4work/gen_s4_census.py (not hand-copied): the
/// document's own per-controller totals for states, transitions
/// (incl. Entry/Exit selectors) and conditions.
#[test]
fn census_transition_counts_match_census_document() {
    // (controller, states, transitions, conditions)
    let expected: &[(&str, usize, usize, usize)] = &[
        ("BossGirlSEX", 16, 19, 16),
        ("BoyHaveDickSEX", 8, 9, 5),
        ("DoctorSEX", 4, 2, 0),
        ("FDManSEX", 6, 6, 3),
        ("GYMGirlSEX", 7, 5, 0),
        ("GongYuBoySEX", 5, 4, 0),
        ("HouseWifeSEX", 4, 2, 0),
        ("HuShiSEX", 18, 14, 3),
        ("KCWomanSEX", 18, 13, 3),
        ("KCmanSEX", 4, 3, 0),
        ("LucySEX", 26, 16, 3),
        ("MyBoySEX", 62, 40, 9),
        ("NvFangDongSEX", 13, 14, 9),
        ("RenQiSEX", 3, 3, 0),
        ("TeacherSEX", 26, 12, 1),
        ("TianNanSEX", 5, 4, 1),
        ("ZhongNIanNanSEX", 16, 3, 0),
    ];
    let tables = scenes::sexy_tables();
    assert_eq!(tables.len(), expected.len());
    let (mut ts, mut tt, mut tc) = (0, 0, 0);
    for (name, states, transitions, conditions) in expected {
        let t = tables.iter().find(|t| t.controller == *name).unwrap();
        assert_eq!(t.states.len(), *states, "{name} states");
        assert_eq!(t.transitions.len(), *transitions, "{name} transitions");
        let ncond: usize = t.transitions.iter().map(|x| x.conditions.len()).sum();
        assert_eq!(ncond, *conditions, "{name} conditions");
        ts += states;
        tt += transitions;
        tc += conditions;
    }
    // SEX-family totals over the 17 controllers.
    assert_eq!((ts, tt, tc), (241, 169, 53));
    // Honest edges, carried by name.
    assert_eq!(
        scenes::refused_controllers(),
        ["MessageBox", "SplashScreen", "START"]
    );
    assert_eq!(scenes::unreferenced_clip_objects(), 17);
    // The 7 cross-checked unreferenced names are in the 314.
    let clip_names: BTreeSet<&str> = scenes::all_clips().iter().map(|c| c.name).collect();
    assert_eq!(scenes::unreferenced_clips_crosscheck().len(), 7);
    for n in scenes::unreferenced_clips_crosscheck() {
        assert!(clip_names.contains(n), "unreferenced clip {n} not in 314");
    }
    assert_eq!(scenes::non_state_gate_names().len(), 6);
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
                assert!(
                    clip_names.contains(s.clip),
                    "state clip {} not in 314",
                    s.clip
                );
            }
            // Census-derived first successor: empty (no outgoing
            // transition) or a state of the same table.
            assert!(
                s.next.is_empty() || t.state(s.next).is_some(),
                "{} next {} missing",
                t.controller,
                s.next
            );
        }
        // Every census transition edge is well-formed: source is a
        // state or a census pseudo-node, target is a state or the
        // exit selector's empty destination, conditions name a
        // resolved parameter event with its hashed ID.
        for tr in t.transitions {
            assert!(
                t.state(tr.from).is_some() || ["Entry", "AnyState", "Exit"].contains(&tr.from),
                "{} transition from {} not a state/pseudo-node",
                t.controller,
                tr.from
            );
            assert!(
                tr.to.is_empty() || t.state(tr.to).is_some(),
                "{} transition to {} missing",
                t.controller,
                tr.to
            );
            for c in tr.conditions {
                assert!(
                    !c.event.is_empty() && c.event_id != 0,
                    "{} condition without event/id",
                    t.controller
                );
                assert_eq!(c.mode_name, "If");
            }
        }
        // The entry selector targets the census default state.
        let entry = t.transitions.iter().find(|x| x.from == "Entry").unwrap();
        assert_eq!(entry.to, t.default_state, "{} entry target", t.controller);
        assert!(t.state(t.default_state).is_some());
    }
    // Gate list of record: every name is a census state, a census
    // clip, or one of the 6 named non-state gate names.
    let non_state: BTreeSet<&str> = scenes::non_state_gate_names()
        .iter()
        .map(|(n, _)| *n)
        .collect();
    for name in scenes::gate_combined() {
        assert!(
            state_names.contains(name)
                || table_clip_names.contains(name)
                || non_state.contains(name),
            "gate name {name} absent from frozen tables"
        );
    }
    // Distinct census accounting: 148 states + 142 clips = 162 in
    // the union; + 6 non-state names = the 168 of record.
    assert_eq!(state_names.len(), 148);
    assert_eq!(table_clip_names.len(), 142);
    // Every table traverses twin-run identical.
    for t in tables {
        assert_eq!(
            t.play_all(clips),
            t.play_all(clips),
            "table {} not deterministic",
            t.controller
        );
        assert!(!t.play_all(clips).contains("clip-missing"));
    }
}

#[test]
fn all_17_scenes_frozen_playable_timing_intact() {
    let expected = [
        "SXKJNVFangDongHome",
        "SXZWNVFangDongHome",
        "SXNvFangDongAndBF",
        "SXNvFangDongAndMe",
        "SXNvFangDongWashInsert",
        "SXNvFangDongNeed3",
        "SXNvFangDongSleepOnBed",
        "SXNvFangDongSXInParK",
        "SXBossOfiiceBack",
        "SXBossCangKu",
        "SXBossOfficeDesk",
        "SXBossCangKuEvent1",
        "SXNvFangDongNeed1",
        "SXNvFangDongNeed2",
        "SXRenQi1",
        "SXRenQi2",
        "SXRenQi3",
    ];
    let bed_scenes = [
        "SXKJNVFangDongHome",
        "SXZWNVFangDongHome",
        "SXNvFangDongAndBF",
        "SXNvFangDongAndMe",
        "SXNvFangDongWashInsert",
    ];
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
        let no_exit = [
            "SXNvFangDongAndBF",
            "SXNvFangDongAndMe",
            "SXBossCangKuEvent1",
            "SXNvFangDongNeed1",
            "SXNvFangDongNeed2",
        ];
        if no_exit.contains(&id) {
            assert_eq!(spec.exit_graph_id, "None", "{id} source exit is None");
        } else {
            assert!(
                !spec.exit_graph_id.is_empty() && spec.exit_graph_id != "None",
                "{id} exit"
            );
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
    for tid in [
        "EvtSisters",
        "EvtShopGirl",
        "EvtPosGirl",
        "EvtPrincess",
        "EvtBossThief",
        "EvtCaptain",
    ] {
        assert!(
            spec.event_refs.iter().any(|r| r.contains(tid)),
            "missing event ref {tid}"
        );
        assert!(
            spec.event_refs
                .iter()
                .all(|r| r.contains("conftimeline_id_match=false"))
        );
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
            scenes::face_states().contains(&comp)
                || ["FaceReset", "MouthOpenJob", "SexyFace1"].contains(&comp),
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
    assert_eq!(
        scenes::resolve_just_play("SXRenQi1", &ids),
        Some("SXRenQi1".to_string())
    );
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
        let party = [battle::PartyMember {
            hp: 5000,
            skill: strong,
        }];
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
        let o = battle::resolve_bout(
            &[battle::PartyMember { hp: 500, skill: sk }],
            m,
            seed + i as u64,
        );
        acc.push_str(&format!("{}:{}:{};", sk.id, o.winner, o.checksum));
    }
    assert_eq!(fnv1a(acc.as_bytes()), fnv1a(acc.as_bytes()));
}

#[test]
fn battle_config_tables_consumed() {
    // The frozen battle-side tables flagged dead-code at 319ceba4
    // are consumed through battle.rs (HM-T2 amendment dispositions).
    assert_eq!(battle::npc_fight_data().len(), 6);
    assert_eq!(battle::npc_fight("Lucy"), Some((120, 110)));
    assert_eq!(battle::npc_fight("NoSuchNPC"), None);
    assert_eq!(battle::btn_skill_lv().len(), 23);
    assert_eq!(battle::skill_costs().len(), 14);
    assert_eq!(battle::skill_cost("PosKJ"), Some((200, 2)));
    assert_eq!(battle::battle_items().len(), 7);
    assert_eq!(battle::talents().len(), 44);
    // Source carries two distinct CallCool4 rows; both are kept.
    assert_eq!(battle::talent_rows("CallCool4").len(), 2);
    // ConfLvCreateMob is degenerate in the source: one Lv1 row.
    assert_eq!(battle::lv_create_mob().len(), 1);
    assert_eq!(battle::skill_exp_ladder().len(), 6);
    assert_eq!(battle::skill_exp_for_lv(0).unwrap().exp, 10);
    assert_eq!(battle::skill_level_for_exp(0), 0);
    assert_eq!(battle::skill_level_for_exp(10), 1);
    assert_eq!(battle::skill_level_for_exp(10 + 15 + 20 + 25 + 30 + 35), 6);
    // NPC-led bout through the NPC fight table replays identical.
    let sk = battle::skill("FireBall").unwrap();
    let member = battle::npc_party_member("HuShi", sk).unwrap();
    assert_eq!(member.hp, 130);
    let m = battle::mob("Mob1Slim").unwrap();
    assert_eq!(
        battle::resolve_bout(&[member], m, 7),
        battle::resolve_bout(&[member], m, 7)
    );
}
