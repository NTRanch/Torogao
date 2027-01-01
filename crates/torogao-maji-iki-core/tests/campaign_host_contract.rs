//! The GT23 follow-on gate: maji-iki's hub Campaign behind
//! torogao-runtime's GameCore contract through the
//! CampaignCore adapter, proven by the runtime's own
//! conformance suite (`contract::check_core`) plus the
//! identity proof — a fixed campaign route driven through
//! `Session<CampaignCore>` reproduces, step by step, the
//! per-step checksums and the event stream the bespoke path
//! produced on the unmodified tree (the baseline harness's
//! route, pinned below as constants of record).

use torogao_maji_iki_core::campaign::{Activity, BattleKind, CampaignEvent};
use torogao_maji_iki_core::campaign_host::{
    CampaignCore, act_command, begin_new_game_command, event_line, notify_battle_finished_command,
    notify_script_finished_command, notify_sex_room_exited_command, parse_event_line,
};
use torogao_maji_iki_core::data::{AdvRow, SadvRow, Tables, Tri};
use torogao_runtime::contract::check_core;
use torogao_runtime::{Command, GameCore, Session, Verdict};

/// The synthetic tables fixture — the baseline harness's
/// fixture verbatim (itself the campaign module's own test
/// fixture): the intro pair, two story scenes, the loop-5
/// episode pair with its sealed successor, a school scene,
/// and the dream family. The identity proof is only a proof
/// if the hosted run faces the identical tables the bespoke
/// baseline faced.
/// (Execution-lane correction, 2026-12-29: the scoping
/// draft's fixture carried `u32` Adv ids and differing
/// Sadv rows, which do not match the live tree's
/// `AdvRow { id: String }` or the baseline harness; replaced
/// with the harness fixture verbatim.)
fn tables() -> Tables {
    let tri = |text: &str| Tri {
        ja: text.to_string(),
        en: text.to_string(),
        zh: text.to_string(),
    };
    let adv = |id: &str| AdvRow {
        id: id.to_string(),
        text: tri("x"),
        speaker: tri(""),
    };
    let sadv = |id: &str, line_no: i64| SadvRow {
        id: id.to_string(),
        line_no,
        conv: [tri("x"), tri(""), tri("")],
    };
    Tables {
        adv: vec![
            adv("ADV 9001"),
            adv("ADV 0000"),
            adv("ADV 1000"),
            adv("ADV 1001"),
            adv("ADV 0011"),
            adv("ADV 0012"),
            adv("ADV 6001"),
            adv("ADV 6005"),
            adv("ADV 6006"),
            adv("ADV 6106"),
        ],
        fadv: Vec::new(),
        handbook: Vec::new(),
        kabe_mes: Vec::new(),
        local_text: Vec::new(),
        skills: Vec::new(),
        mes: Vec::new(),
        prof: Vec::new(),
        sadv: vec![
            sadv("横会話1001", 0),
            sadv("横会話9001", 0),
            sadv("横会話6001", 0),
            sadv("横会話6026", 0),
            sadv("横会話6036", 0),
            sadv("横会話F106", 0),
        ],
    }
}

/// The completion the surface reports for a content event,
/// under the route's fixed policy (the baseline harness's
/// policy, so the two runs face the same campaign).
fn completion(event: &CampaignEvent) -> Option<Command> {
    match event {
        CampaignEvent::PlayAdv { .. } | CampaignEvent::PlaySadv { .. } => {
            Some(notify_script_finished_command())
        }
        CampaignEvent::EnterSexRoom => Some(notify_sex_room_exited_command()),
        CampaignEvent::EnterField { kind } => Some(match kind {
            BattleKind::Field => notify_battle_finished_command(true, 73),
            BattleKind::NoiseDefeat => notify_battle_finished_command(false, 0),
            BattleKind::LastDungeon => notify_battle_finished_command(true, 41),
        }),
        _ => None,
    }
}

/// Drives one command through the session and settles the
/// cascade it opens: events are recorded as route tokens as
/// they arrive, and each content event is completed under
/// the fixed policy before the next is read — the shell's
/// drive shape, one settled action per call.
fn settle(session: &mut Session<CampaignCore>, command: Command, tokens: &mut Vec<String>) {
    let mut report = session.step(&[command]);
    loop {
        let mut pending: Option<Command> = None;
        for line in &report.events {
            tokens.push(format!("ev {line}"));
            let event = parse_event_line(line).expect("adapter event line parses");
            if event.needs_completion() {
                assert!(pending.is_none(), "two content events in one step");
                pending = completion(&event);
            }
        }
        match pending {
            Some(command) => report = session.step(&[command]),
            None => break,
        }
    }
}

/// The route the baseline harness drove on the bespoke path:
/// begin, then the activity cycle until the campaign clears,
/// with the save/load round-trip at settled step 20 (here in
/// envelope form). The token grammar is the harness's own, so
/// the two routes compare line for line.
fn drive_route(session: &mut Session<CampaignCore>) -> Vec<String> {
    // The step-20 swap state's core blob, captured at the
    // swap; the post-swap segment's replay starts from it.
    let mut swap_blob: Option<torogao_runtime::SaveBlob> = None;
    let mut tokens = vec![format!(
        "genesis checksum={}",
        session.core().state_hash().0
    )];
    let mut step = 0usize;
    settle(session, begin_new_game_command(), &mut tokens);
    step += 1;
    tokens.push(format!(
        "step {step} action=begin checksum={}",
        session.core().state_hash().0
    ));
    const CYCLE: [Activity; 5] = [
        Activity::Story,
        Activity::School,
        Activity::Field,
        Activity::SexRoom,
        Activity::Rest,
    ];
    const NAMES: [&str; 5] = ["story", "school", "field", "sex_room", "rest"];
    let mut actions = 0usize;
    while !session.core().campaign().is_cleared() && actions < 600 {
        let index = actions % CYCLE.len();
        settle(session, act_command(CYCLE[index]), &mut tokens);
        step += 1;
        tokens.push(format!(
            "step {step} action={} checksum={}",
            NAMES[index],
            session.core().state_hash().0
        ));
        actions += 1;
        if step == 20 {
            // The envelope round-trip at the settle point:
            // the run continues from the reloaded session,
            // whose drain of the re-queued dream emits the
            // same event tokens the harness's post-load
            // settle emits.
            //
            // Replay is asserted in the two segments the swap
            // defines, because a session's op log replays
            // from that session's genesis: the pre-swap log
            // from a fresh core, and — at the end of the
            // route — the post-swap log from a core rebuilt
            // to the swap state. (Execution-lane correction,
            // 2026-12-30: the scoping draft replayed the
            // post-swap session's truncated log from a fresh
            // genesis core, which cannot join by construction;
            // the swap itself is proven faithful by the
            // baseline token identity and by check_core's
            // save/load continuity.)
            let pre = Session::replay(CampaignCore::new(tables()), session.log());
            assert!(
                pre.matches,
                "pre-swap replay diverged at {:?}",
                pre.first_divergence
            );
            assert_eq!(pre.chain, session.chain());
            let before = session.core().state_hash();
            let text = session.save().expect("envelope save");
            let mut reloaded = Session::new(CampaignCore::new(tables()));
            reloaded.load(&text).expect("envelope load");
            assert_eq!(reloaded.core().state_hash(), before);
            tokens.push("roundtrip step=20 ok".to_string());
            swap_blob = Some(reloaded.core().save().expect("swap-state core blob"));
            *session = reloaded;
            settle(session, Command::Advance, &mut tokens);
        }
    }
    // The post-swap segment replays from the swap state.
    let blob = swap_blob.expect("the route reaches the step-20 swap");
    let mut swap_core = CampaignCore::new(tables());
    swap_core.load(&blob).expect("swap-state core load");
    let post = Session::replay(swap_core, session.log());
    assert!(
        post.matches,
        "post-swap replay diverged at {:?}",
        post.first_divergence
    );
    // The reloaded session's chain is seeded with the
    // envelope tip (the runtime's checkpoint semantics,
    // Session::load), so the replayed segment chain equals
    // the session chain past that seed entry.
    assert_eq!(post.chain, session.chain()[1..]);
    tokens.push(format!(
        "final steps={step} checksum={} cleared={} status={}",
        session.core().state_hash().0,
        session.core().campaign().is_cleared(),
        session.core().campaign().status_line()
    ));
    tokens
}

/// The baseline route, recorded by the baseline harness on
/// the unmodified tree (bespoke Campaign path, same fixture,
/// same policy, same cycle).
const BASELINE_ROUTE: &str = r##"genesis checksum=4a2753389666dd10cc51ea41e4080a80b551f93cdf856de0c3ba64980f8a6447
ev play_adv ADV 1000
ev play_adv ADV 1001
ev go_home
step 1 action=begin checksum=6b65942754f67ef1457a9818c6a677a6f707cc0c8f55be203d28c4d7c079d4f5
ev play_adv ADV 0011
ev go_home
step 2 action=story checksum=d95f510a1f4fa7b083d44c4f89a819d0deab3fd0da63cba1ef66c3edcc6d18f0
ev play_sadv 横会話1001
ev go_home
step 3 action=school checksum=6f5ceff2438c58ad752cb78043dcc5b5cc91b01377e49508d9f5ac2d54307fda
ev enter_field field
ev go_home
step 4 action=field checksum=c897ce185de131dd2fe7e40596e0a35b1104b160a887cdaf3c27867625b9cee7
ev enter_sex_room
ev dream 1 1
ev play_sadv 横会話9001
ev day_ended 1
ev go_home
step 5 action=sex_room checksum=50c78c68432dd0d9f5d7e6f05b78c5c64dac6e1af6a6c70e5bd73320ad3d4f04
ev day_ended 2
step 6 action=rest checksum=30e054c958a3ef7d4031ec8a3edfb900c19373688fd126f0156a00274e506b2f
ev play_adv ADV 0012
ev go_home
step 7 action=story checksum=f9d65d06d1b98360d73139e05e6ab537b750e4eb394a7f0a22277f567aea01a8
ev play_sadv 横会話F106
ev go_home
step 8 action=school checksum=df12b12b0d10da0df6f8b76dd29e0313d239fc3c1740302fd8f99f252a30ab4a
ev enter_field field
ev dream 2 2
ev play_sadv 横会話9002
ev day_ended 3
ev go_home
step 9 action=field checksum=0e10042cda923466750050e4177399b4368b5bb20a435af03b6b9afc8c0a5aa5
ev enter_sex_room
step 10 action=sex_room checksum=b573ac3c130a74e58db3cdab2ca7b0d72e5337745710b27e60dd2145c1f331c7
ev day_ended 4
step 11 action=rest checksum=a6e7b6a5b3c6e65b27dff2582e42d0f2ee813386a2feca69209dfd262c6cb75a
ev play_sadv 横会話6001
ev go_home
step 12 action=story checksum=a86bdfd60367c140fc1263afaa7642f477948d7862f7eb99f4feee0b18854e52
ev play_sadv 横会話1001
ev go_home
step 13 action=school checksum=84da25cd1fe1e7ef1698cac98db060be83c62c7eba4b5863fa31833e3f151393
ev enter_field field
ev dream 3 3
ev play_sadv 横会話9003
ev day_ended 5
ev go_home
step 14 action=field checksum=e9ce9e6adb6f623205b59886aa1ba69968a6d8afbcbc4a2a24150e8a51935fe4
ev enter_sex_room
step 15 action=sex_room checksum=7c4bd3be10a8eae8b3e811c6af593995c07d869a5185bf2b13469ed918e3687b
ev day_ended 6
step 16 action=rest checksum=5ea14923af48d88a2909b8f7ffc5dbac01bccb18af7c8a600b0d48ed8bd0e604
ev play_adv ADV 6001
ev go_home
step 17 action=story checksum=4d8bb09713a389e63b1076e57b8c201513b1d58651c5d596d73fa6837725e302
ev play_sadv 横会話F106
ev enter_field noise_defeat
ev leaped 1
ev go_home
step 18 action=school checksum=bdc878d64c956fa634780baa97f5f361e377c3b099d947402f99cfeba7cbd9ee
ev enter_field field
ev go_home
step 19 action=field checksum=3d76cf20dabde21170298ed8e7b879b39a570ba2f3385439ade5785573adb998
ev enter_sex_room
step 20 action=sex_room checksum=7ddfd581625dfca200bc609829261ef5fd1bc110a35be923de938edc5634b17b
roundtrip step=20 ok
ev dream 4 4
ev play_sadv 横会話9004
ev day_ended 1
ev go_home
step 21 action=rest checksum=48f3a97b28f6295ab58a6370261e8561dd40171d6e902fe7a7528236d46f9fb0
ev play_adv ADV 6106
ev go_home
step 22 action=story checksum=30f26bc8ff1471e8b4a63e4b0298be5634b299f057b4cb9e64316d4475ac2adf
ev play_sadv 横会話1001
ev day_ended 2
ev go_home
step 23 action=school checksum=1abd1c6f1c7bbef2085846cdcd09ea612e8af6c9e0f5775801aa45df7314669d
ev enter_field field
ev go_home
step 24 action=field checksum=7d4b7cccddc68c644e84c93798b96dff23d61a500bff640caa43be3381ef56af
ev enter_sex_room
step 25 action=sex_room checksum=4cd7eb4ebf38ae860e2be4929a4e2b7817e2cdfe10facd002517e9fca61b39b1
ev dream 7 5
ev play_sadv 横会話9007
ev day_ended 3
ev go_home
step 26 action=rest checksum=3633ecdf9c754f4163c032399342d8160d7895a5f58a6688098ea13039c428ef
ev story_exhausted
step 27 action=story checksum=3633ecdf9c754f4163c032399342d8160d7895a5f58a6688098ea13039c428ef
ev play_sadv 横会話F106
ev day_ended 4
ev go_home
step 28 action=school checksum=d713e890fc5c669d6e0828447609930da51cf451f70a64586aca918bff740fc5
ev enter_field field
ev go_home
step 29 action=field checksum=ac6ac60a4b4a82398aabd70fdbec787f3b52d54e48bfdb2560ef012b15268dc5
ev enter_sex_room
step 30 action=sex_room checksum=5f8750173ff190b4ecb3aea5e8e2651a69dcd337aab5597f496ec5a207e06fe9
ev dream 8 6
ev play_sadv 横会話9008
ev day_ended 5
ev go_home
step 31 action=rest checksum=d3e2612d705f8f01fdcbed81e4cbc1644f69cda39f0f12bf7c16211ff7061ac2
ev story_exhausted
step 32 action=story checksum=d3e2612d705f8f01fdcbed81e4cbc1644f69cda39f0f12bf7c16211ff7061ac2
ev play_sadv 横会話1001
ev day_ended 6
ev go_home
step 33 action=school checksum=179293a8f6ab8ef2a9f16b196276ffe930b7a38ba177bbfbef299cf84a0653d3
ev enter_field field
ev go_home
step 34 action=field checksum=d69e0c571f8612c0a7acdf6c3ba160d00773add0a669632761ae3f7fe490d6e4
ev enter_sex_room
step 35 action=sex_room checksum=b275dddcf9f4be5e84e52a551ef16678a39e58054f93d02e8b781dd9bb8c0f7c
ev enter_field last_dungeon
ev leaped 2
ev go_home
step 36 action=rest checksum=9207b212a135eaa003923eb5906afdaf4da9a6a99cb72a71123d909657e167c7
ev story_exhausted
step 37 action=story checksum=9207b212a135eaa003923eb5906afdaf4da9a6a99cb72a71123d909657e167c7
ev play_sadv 横会話F106
ev go_home
step 38 action=school checksum=e7a813b81ec82d6aa7182b4729493f1f3458dbfde1067627434da5dce566d958
ev enter_field field
ev go_home
step 39 action=field checksum=49930c9b9a2d13ccd861b7f7f717aece8164b1f3a0e11dae1628a8f5a089e159
ev enter_sex_room
ev dream 5 7
ev play_sadv 横会話9005
ev day_ended 1
ev go_home
step 40 action=sex_room checksum=de9d8e622d24e970cfedf51030c2226842fcf2d485e074ce75a199a2d44dcd89
ev day_ended 2
step 41 action=rest checksum=736806069512be6efaa36690555f60bedbcc4b39594eda79db30cdaa81aeb521
ev story_exhausted
step 42 action=story checksum=736806069512be6efaa36690555f60bedbcc4b39594eda79db30cdaa81aeb521
ev play_sadv 横会話1001
ev go_home
step 43 action=school checksum=c513e2e008137552c10a48685f0f10a37b5f706e8bbf3bf2be0ff4f9f1190dc7
ev enter_field field
ev go_home
step 44 action=field checksum=f3a85bacf83163a3ee9d9dc9a9146fc338c898c6aea10ce55c09c8f2601aa204
ev enter_sex_room
ev dream 9 8
ev play_sadv 横会話9009
ev day_ended 3
ev go_home
step 45 action=sex_room checksum=be48a03f19cdb6f371adbd32bc31b0688d5901cf91ad8755ef621e123ecf7721
ev day_ended 4
step 46 action=rest checksum=3413da7ba32cb3ed2ffed31e165c68133ebc6dd41f31c03c70856ad66bb78581
ev story_exhausted
step 47 action=story checksum=3413da7ba32cb3ed2ffed31e165c68133ebc6dd41f31c03c70856ad66bb78581
ev play_sadv 横会話F106
ev go_home
step 48 action=school checksum=4f3e3af767404279478ac16d254851337d63a048bcca624c313aa12c12221d35
ev enter_field field
ev go_home
step 49 action=field checksum=34a96b19e521657b0107bfaacbadaf4bb689d5d26d0c96e521ff01c41c3356ee
ev enter_sex_room
ev dream 6 9
ev play_sadv 横会話9006
ev day_ended 5
ev go_home
step 50 action=sex_room checksum=877241e444d08122d975b6729c25999cb0df7a7b29d38ca23984a7f408425ccf
ev day_ended 6
step 51 action=rest checksum=3de7ea164bbe5d575eab5367e8e1a69de5163495e3bdbbeacca0674a46074f12
ev story_exhausted
step 52 action=story checksum=3de7ea164bbe5d575eab5367e8e1a69de5163495e3bdbbeacca0674a46074f12
ev play_sadv 横会話1001
ev go_home
step 53 action=school checksum=cf6d5c9be42b039899c8af4fa050ee2498c28739f83fbcca68aa3c82a8362080
ev enter_field field
ev go_home
step 54 action=field checksum=929df9ed93c9e951728a8f1a69654be570f18a40de78ef8314da6b5b17c2aa6a
ev enter_sex_room
ev enter_field last_dungeon
ev leaped 3
ev go_home
step 55 action=sex_room checksum=80bf0fab5cc9bbca9da6738ddeff6edd7b47237d896e9de99c57a9913be41ef0
ev dream 10 10
ev play_sadv 横会話9010
ev day_ended 1
ev go_home
step 56 action=rest checksum=3725da272724b04bc8d94593fb4ff9b4a4687e97cb926480ff0ad728ea12a5b9
ev story_exhausted
step 57 action=story checksum=3725da272724b04bc8d94593fb4ff9b4a4687e97cb926480ff0ad728ea12a5b9
ev play_sadv 横会話F106
ev go_home
step 58 action=school checksum=3d3e9bfe3fd51220f5d1e3397fc6fcfc800273553c4f88fa4c05df73d70d870f
ev enter_field field
ev go_home
step 59 action=field checksum=0d5b7898b23546aba049b433a8b8529213264f26ec655f2e8d85d23a94842610
ev enter_sex_room
ev day_ended 2
step 60 action=sex_room checksum=51f9aa68ee7c718f94790ad8b6afdf6717c96ad39d91b7e166f64fbc5ee4ecf5
ev dream 12 11
ev play_sadv 横会話9012
ev day_ended 3
ev go_home
step 61 action=rest checksum=7a210582519fa6ef6ef294e346ebafd7243d6ba8ea092dea7761d8615734c5c9
ev story_exhausted
step 62 action=story checksum=7a210582519fa6ef6ef294e346ebafd7243d6ba8ea092dea7761d8615734c5c9
ev play_sadv 横会話1001
ev go_home
step 63 action=school checksum=6cc384695ac48a9f19a28d9efc68516ff690845a0c8ec2ea66c8be00d993dd01
ev enter_field field
ev go_home
step 64 action=field checksum=9940fb855b4bdd9be26313318db19854ecf5e6397f31dd70b58976ddca7c4843
ev enter_sex_room
ev day_ended 4
step 65 action=sex_room checksum=4f6f9920ac7d64f8478525e3a7c3c42631038760906f326a58f0d724ad857b2c
ev dream 16 12
ev play_sadv 横会話9016
ev day_ended 5
ev go_home
step 66 action=rest checksum=939e377c246d9e528fe2f32f3de47a62f6721306a8981801cbe7bb48dac78513
ev story_exhausted
step 67 action=story checksum=939e377c246d9e528fe2f32f3de47a62f6721306a8981801cbe7bb48dac78513
ev play_sadv 横会話F106
ev go_home
step 68 action=school checksum=bdd501106d776cb3b4a4d168b3f0d2ebc4a85982675bebc7955b92e057112761
ev enter_field field
ev go_home
step 69 action=field checksum=fefa099c634348a6d2cdfb2b304a8516514599dec24b17372dcb88facff2a390
ev enter_sex_room
ev day_ended 6
step 70 action=sex_room checksum=09eb1a1d99e40c78de654ac8d3f47b4ea91c15d69acbaaaaeeab82c61038c0fc
ev enter_field last_dungeon
ev leaped 4
ev go_home
step 71 action=rest checksum=fb2100d4b0425dbc60a2430923a973d881369383030a86e86e02dbd3d36eade3
ev play_adv ADV 6005
ev go_home
step 72 action=story checksum=e3edf3359fdcc3fa41c99cb7b47bb24639306736cbc7d03e3562b64d6fcee5f6
ev play_sadv 横会話1001
ev go_home
step 73 action=school checksum=e1455cc71c6ce381c77df40913148ea7b26395a8003e944befbfcf7148dd3724
ev enter_field field
ev go_home
step 74 action=field checksum=48635493ccd8fbaa439e601db5ee9f63167c63dbfaaf29b794e744f2b9a7ec17
ev enter_sex_room
ev dream 13 13
ev play_sadv 横会話9013
ev day_ended 1
ev go_home
step 75 action=sex_room checksum=3b76627f4195d218018a1f798b2e74711aa3aea94085e46d0f92ff57d46cbf50
ev day_ended 2
step 76 action=rest checksum=6789c20a25a56bb54ded63054bc4e0a266410dc729514902fd95ffd736ecc5bc
ev play_sadv 横会話6026
ev campaign_cleared
ev go_home
step 77 action=story checksum=8db1e3d50639573bb9af3ec2476447176f64b0e86d5432c1a9f310a4f4b2f4ba
final steps=77 checksum=8db1e3d50639573bb9af3ec2476447176f64b0e86d5432c1a9f310a4f4b2f4ba cleared=true status=LOOP 4 · DAY 2 · TIME 4/10 · story 7/7 · HP 100
"##;

#[test]
fn hosted_run_is_identical_to_the_bespoke_path() {
    let mut session = Session::new(CampaignCore::new(tables()));
    let tokens = drive_route(&mut session);
    assert_eq!(tokens.join("\n") + "\n", BASELINE_ROUTE);
    assert!(session.core().campaign().is_cleared());
    // (Op-log replay is asserted inside drive_route, in the
    // two segments the step-20 session swap defines.)
    // Twin run: identical tokens, identical chain, identical
    // save bytes.
    let mut twin = Session::new(CampaignCore::new(tables()));
    let twin_tokens = drive_route(&mut twin);
    assert_eq!(twin_tokens, tokens);
    assert_eq!(twin.chain(), session.chain());
    assert_eq!(twin.core().save().unwrap(), session.core().save().unwrap());
}

#[test]
fn campaign_core_passes_the_runtime_conformance_suite() {
    let corpus: Vec<Vec<Command>> = vec![
        vec![begin_new_game_command()],
        vec![act_command(Activity::Story)],
        vec![notify_script_finished_command()],
        vec![act_command(Activity::School)],
        vec![notify_script_finished_command()],
        vec![act_command(Activity::Field)],
        vec![notify_battle_finished_command(true, 73)],
        vec![act_command(Activity::SexRoom)],
        vec![notify_sex_room_exited_command()],
        vec![act_command(Activity::Rest)],
        vec![Command::Advance],
    ];
    let report = check_core(&|| CampaignCore::new(tables()), &corpus, 4);
    assert!(
        report.all_passed(),
        "conformance failures:\n{}",
        report.summary()
    );
}

#[test]
fn adapter_verdicts_are_named() {
    let mut core = CampaignCore::new(tables());
    let genesis = core.state_hash();
    let report = core.step(&[
        Command::Invoke {
            verb: "dance".to_string(),
            args: vec![],
        },
        Command::Invoke {
            verb: "act".to_string(),
            args: vec![9],
        },
        Command::Invoke {
            verb: "act".to_string(),
            args: vec![1, 2],
        },
        Command::Invoke {
            verb: "notify_battle_finished".to_string(),
            args: vec![2, 50],
        },
        Command::KeyPress {
            key: torogao_runtime::command::Key::Confirm,
        },
        Command::Advance,
    ]);
    assert!(matches!(report.verdicts[0], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[1], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[2], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[3], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[4], Verdict::Ignored { .. }));
    assert_eq!(report.verdicts[5], Verdict::Applied);
    assert_eq!(report.tick, 1);
    // Refusals changed nothing: the state is still genesis.
    assert_eq!(core.state_hash(), genesis);
}

#[test]
fn blob_binds_projection_and_load_is_transactional() {
    let mut core = CampaignCore::new(tables());
    let mut session = Session::new(CampaignCore::new(tables()));
    let mut tokens = Vec::new();
    settle(&mut session, begin_new_game_command(), &mut tokens);
    settle(&mut session, act_command(Activity::Story), &mut tokens);
    let blob = session.core().save().unwrap();
    assert!(blob.as_str().starts_with("maji-campaign-save/1\ntick="));
    let hash_at_save = session.core().state_hash();
    let tick_at_save = session.core().tick();
    // Mutate (a Rest always moves the loop machine), then
    // load: the saved state returns whole.
    settle(&mut session, act_command(Activity::Rest), &mut tokens);
    assert_ne!(session.core().state_hash(), hash_at_save);
    core.load(&blob).unwrap();
    assert_eq!(core.state_hash(), hash_at_save);
    assert_eq!(core.tick(), tick_at_save);
    // A corrupted checksum is a divergence and a wrong header
    // is malformed; neither mutates the core.
    let bad = torogao_runtime::SaveBlob(format!("{}x", blob.as_str()));
    assert!(core.load(&bad).is_err());
    let bad = torogao_runtime::SaveBlob(blob.as_str().replacen(
        "maji-campaign-save/1",
        "maji-campaign-save/9",
        1,
    ));
    assert!(core.load(&bad).is_err());
    assert_eq!(core.state_hash(), hash_at_save);
    assert_eq!(core.tick(), tick_at_save);
}

#[test]
fn event_line_grammar_is_exact() {
    let events = [
        CampaignEvent::PlayAdv {
            id: "1000".to_string(),
        },
        CampaignEvent::PlaySadv {
            id: "横会話1001".to_string(),
        },
        CampaignEvent::EnterSexRoom,
        CampaignEvent::EnterField {
            kind: BattleKind::Field,
        },
        CampaignEvent::EnterField {
            kind: BattleKind::NoiseDefeat,
        },
        CampaignEvent::EnterField {
            kind: BattleKind::LastDungeon,
        },
        CampaignEvent::GoHome,
        CampaignEvent::DayEnded { day: 6 },
        CampaignEvent::Dream {
            scene_num: 3,
            event_id: 9001,
        },
        CampaignEvent::Leaped { loop_counter: 4 },
        CampaignEvent::StoryExhausted,
        CampaignEvent::CampaignCleared,
    ];
    for event in &events {
        assert_eq!(parse_event_line(&event_line(event)).as_ref(), Some(event));
    }
    assert_eq!(parse_event_line("play_adv"), None);
    assert_eq!(parse_event_line("enter_field bogus"), None);
    assert_eq!(parse_event_line("dream 1"), None);
    assert_eq!(parse_event_line("bogus"), None);
}
