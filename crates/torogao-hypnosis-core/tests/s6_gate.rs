//! S6 gate: audio bank accounting + wiring resolution over the
//! committed manifest (`crates/torogao-hypnosis/data/audio/audio_bank.json`).
//!
//! Gate (BUILD-PLAN §S6, as the evidence shapes it): 252/252
//! clips accounted by hash in the bank; every sound-list ID
//! referenced by a Timeline scene or graph resolves to a banked
//! clip, or is named as a source dead reference with evidence.

use torogao_hypnosis_core::audio::{AudioBank, ResolveError};

fn bank() -> AudioBank {
    AudioBank::load_embedded().expect("committed audio bank manifest parses")
}

#[test]
fn accounting_252_exports_245_unique_hashes() {
    let b = bank();
    assert_eq!(b.exports().len(), 252, "every export accounted");
    assert_eq!(b.unique_hash_count(), 245, "245 unique hashes");
    assert_eq!(b.clip_count(), 249, "249 unique clip names");
    // Every export's hash is the hash of its named clip: no export
    // is unaccounted, and no name carries two contents.
    for e in b.exports() {
        let clip = b
            .clip(&e.clip_name)
            .unwrap_or_else(|_| panic!("export {} names an unbanked clip", e.export_filename));
        assert_eq!(clip.sha256, e.sha256, "export {}", e.export_filename);
        assert_eq!(e.sha256.len(), 64);
    }
}

#[test]
fn duplicate_groups_share_one_hash_all_names_resolve() {
    let b = bank();
    let groups = b.duplicate_groups();
    assert_eq!(groups.len(), 7, "7 duplicate-hash groups");
    let mut grouped_exports = 0;
    for (hash, names) in groups {
        assert!(!names.is_empty());
        for n in names {
            let clip = b.clip(n).expect("grouped name resolves");
            assert_eq!(&clip.sha256, hash, "name {n} resolves to the shared hash");
        }
        grouped_exports += b.exports().iter().filter(|e| &e.sha256 == hash).count();
    }
    assert_eq!(grouped_exports, 14, "14 exports across the 7 groups");
    // The four cross-name pairs, by name.
    for (a, bname) in [
        ("SoundFlap", "SoundHitBut"),
        ("Hurt5", "SoundTouchBreast6"),
        ("Soundsigh_25", "SoundTouchBreast3"),
        ("Soundsigh_19", "SoundTouchGirl2"),
    ] {
        assert_eq!(b.clip(a).unwrap().sha256, b.clip(bname).unwrap().sha256);
    }
}

#[test]
fn thirteen_sound_lists_defined() {
    let b = bank();
    assert_eq!(b.sound_list_ids().count(), 13);
    for id in [
        "SXSound1",
        "SXSound2",
        "SXSound3",
        "SXSound4",
        "SXSound5",
        "SoundSigh1",
        "SoundSigh2",
        "SoundSigh3",
        "SoundSigh4",
        "SoundSigh5",
        "SoundSigh6",
        "SoundSigh7",
        "SoundSigh8",
    ] {
        assert!(b.sound_list(id).is_ok(), "list {id} defined");
    }
    // SoundSigh4 is identical to SoundSigh3 in the source artefact.
    assert_eq!(
        b.sound_list("SoundSigh3").unwrap(),
        b.sound_list("SoundSigh4").unwrap()
    );
}

#[test]
fn sound_lists_resolve_or_dead_members_are_named() {
    let b = bank();
    // Eleven lists fully resolve to banked clips.
    for id in [
        "SXSound3",
        "SXSound4",
        "SXSound5",
        "SoundSigh1",
        "SoundSigh2",
        "SoundSigh3",
        "SoundSigh4",
        "SoundSigh5",
        "SoundSigh6",
        "SoundSigh7",
        "SoundSigh8",
    ] {
        let clips = b
            .resolve_sound_list(id)
            .unwrap_or_else(|e| panic!("list {id} should resolve: {e}"));
        assert_eq!(clips.len(), b.sound_list(id).unwrap().len());
        assert!(b.dead_members(id).unwrap().is_empty());
    }
    // SXSound1: SS1..SS7 all dead. SXSound2 (the list every
    // Timeline scene uses): only SS7 dead, first in source order.
    let dead1: Vec<&str> = b
        .dead_members("SXSound1")
        .unwrap()
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(dead1, ["SS1", "SS2", "SS3", "SS4", "SS5", "SS6", "SS7"]);
    let dead2: Vec<&str> = b
        .dead_members("SXSound2")
        .unwrap()
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(dead2, ["SS7"]);
    assert_eq!(
        b.resolve_sound_list("SXSound2"),
        Err(ResolveError::DeadListMember {
            list: "SXSound2".to_owned(),
            clip: "SS7".to_owned()
        })
    );
}

#[test]
fn timeline_scenes_wiring_resolves() {
    let b = bank();
    let scenes: Vec<_> = b.timeline_scenes().collect();
    assert_eq!(scenes.len(), 17, "17 ConfTimeline scenes");
    let mut with_bed = 0;
    for s in &scenes {
        // Referenced list IDs are defined.
        assert!(b.sound_list(&s.sx_sound_list_id).is_ok(), "{}", s.scene_id);
        assert!(b.sound_list(&s.sound_sight_id).is_ok(), "{}", s.scene_id);
        // Direct clip references are banked.
        assert!(b.clip(&s.sound_papa).is_ok(), "{} SoundPapa", s.scene_id);
        assert!(b.clip(&s.sound_ej).is_ok(), "{} SoundEJ", s.scene_id);
        // The sigh list every scene references fully resolves.
        assert!(b.resolve_sound_list(&s.sound_sight_id).is_ok());
        if s.default_timeline_sound.is_some() {
            with_bed += 1;
        }
    }
    assert_eq!(with_bed, 5, "5 scenes set DefaultTimeLineSound");
}

#[test]
fn tl_nv_fang_dong_idle_is_a_sound_bed_not_a_clip() {
    let b = bank();
    // Not a banked clip, and not a dead reference either.
    assert_eq!(
        b.clip("TLNvFangDongIdle"),
        Err(ResolveError::UnknownClip("TLNvFangDongIdle".to_owned()))
    );
    assert!(b.dead_reference("TLNvFangDongIdle").is_none());
    // It resolves as the Q5 timeline cue list: B1, B2, BA2 in
    // sequence, all banked, with the Q5 timings.
    let bed = b.sound_bed("TLNvFangDongIdle").expect("sound bed resolves");
    let cues: Vec<(&str, f64, f64)> = bed
        .cues
        .iter()
        .map(|c| (c.clip.as_str(), c.start_sec, c.duration_sec))
        .collect();
    assert_eq!(
        cues,
        [
            ("B1", 0.0, 1.9331),
            ("B2", 2.1167, 2.184),
            ("BA2", 4.3006, 2.3093)
        ]
    );
    for c in &bed.cues {
        assert!(b.clip(&c.clip).is_ok(), "bed cue {} banked", c.clip);
    }
    // Exactly the 5 Q5 scenes carry it as their default bed.
    for scene in [
        "SXKJNVFangDongHome",
        "SXZWNVFangDongHome",
        "SXNvFangDongAndBF",
        "SXNvFangDongAndMe",
        "SXNvFangDongWashInsert",
    ] {
        let got = b.scene_sound_bed(scene).expect("scene resolves");
        assert_eq!(got.map(|x| x.name.as_str()), Some("TLNvFangDongIdle"));
    }
    assert_eq!(b.scene_sound_bed("SXRenQi1").unwrap(), None);
}

#[test]
fn dead_references_are_eleven_named_with_citations() {
    let b = bank();
    let names: Vec<&str> = b.dead_references().map(|d| d.name.as_str()).collect();
    assert_eq!(names.len(), 11);
    for n in [
        "SS1",
        "SS2",
        "SS3",
        "SS4",
        "SS5",
        "SS6",
        "SS7",
        "potionui",
        "Soundshoot_fireball",
        "Soundmagic_light",
        "SoundUseSkillXixueAxe",
    ] {
        let d = b
            .dead_reference(n)
            .unwrap_or_else(|| panic!("{n} is a dead reference"));
        assert!(
            !d.referenced_by.is_empty(),
            "{n} cites its referencing rows"
        );
        // A dead reference never resolves as a clip.
        assert_eq!(b.clip(n), Err(ResolveError::UnknownClip(n.to_owned())));
    }
    // Spot-check the citations.
    assert!(
        b.dead_reference("SS7")
            .unwrap()
            .referenced_by
            .iter()
            .any(|r| r.contains("SXSound2"))
    );
    assert!(
        b.dead_reference("potionui")
            .unwrap()
            .referenced_by
            .iter()
            .any(|r| r.contains("ConfItem") && r.contains("33 rows"))
    );
    // Soundshoot_fireball: 14 ConfSkill rows split across the
    // FxSound (5) and Fx2Sound (9) fields.
    let fireball_rows: u64 = b
        .dead_reference("Soundshoot_fireball")
        .unwrap()
        .referenced_by
        .iter()
        .filter(|r| r.contains("ConfSkill"))
        .map(|r| {
            r.trim_end_matches(" rows)")
                .rsplit('(')
                .next()
                .and_then(|n| n.trim().parse::<u64>().ok())
                .unwrap_or(0)
        })
        .sum();
    assert_eq!(fireball_rows, 14);
}

#[test]
fn near_name_candidates_are_not_substituted() {
    let b = bank();
    // The banked near-names resolve under their own names only;
    // the missing names stay dead (wiring left as the source
    // wrote it).
    for near in [
        "etfx_shoot_fireball",
        "magic_light",
        "SkillXixueAxe",
        "data_global_sfx_item_potionui",
    ] {
        assert!(b.clip(near).is_ok(), "{near} banked under its own name");
    }
    for missing in [
        "Soundshoot_fireball",
        "Soundmagic_light",
        "SoundUseSkillXixueAxe",
        "potionui",
    ] {
        assert!(b.clip(missing).is_err(), "{missing} not substituted");
    }
}

#[test]
fn unknown_ids_are_refused_by_name() {
    let b = bank();
    assert_eq!(
        b.clip("NoSuchClip"),
        Err(ResolveError::UnknownClip("NoSuchClip".to_owned()))
    );
    assert_eq!(
        b.sound_list("NoSuchList"),
        Err(ResolveError::UnknownSoundList("NoSuchList".to_owned()))
    );
    assert_eq!(
        b.timeline_scene("NoSuchScene"),
        Err(ResolveError::UnknownScene("NoSuchScene".to_owned()))
    );
    assert_eq!(
        b.sound_bed("NoSuchBed"),
        Err(ResolveError::UnknownSoundBed("NoSuchBed".to_owned()))
    );
    // The refusal names the ID in its message.
    assert!(
        b.clip("NoSuchClip")
            .unwrap_err()
            .to_string()
            .contains("NoSuchClip")
    );
}
