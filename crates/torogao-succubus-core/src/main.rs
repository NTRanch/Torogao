use torogao_succubus_core::*;

fn main() {
    let mut st = GameState::new();
    st.prologue_started = true;
    st.prologue_cleared = true;
    st.chapter_cleared = 3;
    for _ in 0..32 {
        st.record_extract(EnemyClass::Soldier);
    }
    for _ in 0..16 {
        st.record_extract(EnemyClass::Orc);
    }
    for _ in 0..12 {
        st.record_extract(EnemyClass::Elite);
    }
    st.set_hp(640);
    st.add_soul_marks(12, 12, false);
    let mut reg = DlcRegistry::new();
    reg.register(
        "DeluxeWeaponAppearancePack",
        "DELUXE-WEAPON-2026",
        &["Player_AttackPod_Dark", "Player_AttackPod_Light"],
    );
    let skins = reg
        .verify("DeluxeWeaponAppearancePack", "DELUXE-WEAPON-2026")
        .expect("dlc verify");
    for s in skins {
        st.unlocked_skins.push(s);
    }
    let mut filter = R18Filter::new(true);
    filter.add_bucket("en", vec![("WORD".to_string(), "****".to_string())]);
    let filtered = filter.apply("demo WORD line", "en");
    let mut vc = VoiceChannel::new();
    vc.play(6001);
    vc.play(6014);
    let mut store = SaveStore::new("estate-analogue-key");
    store.mark_loaded();
    store.save(0, &st).expect("save");
    let back = store.load(0).expect("load");
    println!("total_extracts={}", back.total_extracts);
    println!("achievements={}", back.achievements.len());
    println!("skins={}", back.unlocked_skins.join(","));
    println!("filtered={}", filtered);
    println!("voice_current={:?} stopped={:?}", vc.current, vc.stopped);
    println!("fps_target={}", TARGET_FPS);
    println!("roundtrip_equal={}", back.canonical() == st.canonical());
}
