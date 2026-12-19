//! S2 gate battery (BUILD-PLAN §S2): 75 items from the battery
//! spec, **reclassed after G3** — every item the G3 annex covers
//! is RECOVERED and asserts the recovered arithmetic, which
//! governs over the spec's pre-G3 authored proposals wherever
//! they conflict (named per item; full list in the stage record
//! `crates/torogao-hypnosis/S2-STAGE-RECORD.md`).
//!
//! Sections: CM 10 · YD 6 · LV 6 · EC 21 · DAY 8 · AR 6 ·
//! SV 15 · DET 3 = 75.

use std::collections::BTreeMap;
use std::path::PathBuf;

use torogao_hypnosis_core::cm::{
    CharState, Tables, cm_gate, completion_count, is_char_cm, mary_row, sleep_sx_allowed,
};
use torogao_hypnosis_core::economy::{CmdError, Command, Engine, GameState, STAMINA_MAX};
use torogao_hypnosis_core::replay::{BATTERY_SCRIPT, replay};
use torogao_hypnosis_core::save::{
    BaseConfig, LoadSource, SaveOptions, canonical, envelope, load_base_config, load_slot,
    save_base_config, save_slot, save_slot_interrupted, state_checksum, unenvelope,
};

fn tables() -> Tables {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../torogao-hypnosis/data/conf");
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for name in [
        "ConfNPC",
        "ConfYDExp",
        "ConfNPCEXP",
        "ConfSkillCost",
        "ConfBtnSkillLV",
        "ConfShopItem",
        "ConfSXNeedYD",
        "ConfGameDefaultData",
    ] {
        let text = std::fs::read_to_string(dir.join(format!("{name}.json")))
            .unwrap_or_else(|e| panic!("read {name}: {e}"));
        texts.insert(name.to_string(), text);
    }
    Tables::from_texts(&texts).expect("tables parse")
}

fn engine(t: &Tables) -> Engine {
    Engine::new(GameState::new_game(t, 20261219))
}

fn tmpdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hms2-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn corrupt_file(path: &PathBuf) {
    let mut bytes = std::fs::read(path).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    std::fs::write(path, bytes).unwrap();
}

// ---------------------------------------------------------------- CM

/// RECOVERED (was CENSUSED with the wrong cap semantics): the add
/// clamps flat at 100; RenQiGirl's MaxCMDu 30 is a UI denominator.
#[test]
fn s2_cm_01() {
    let t = tables();
    let mut e = engine(&t);
    for _ in 0..15 {
        e.execute(
            &Command::AddCmDu {
                char: "RenQiGirl".into(),
                delta: 10,
            },
            &t,
        )
        .unwrap();
    }
    let cmdu = e.state.char("RenQiGirl").unwrap().cmdu;
    assert_eq!(cmdu, 100, "flat recovered clamp");
    assert!(cmdu > 30, "MaxCMDu 30 is not a state cap");
    // Both RenQi rows share the behaviour.
    let mut e2 = engine(&t);
    e2.execute(
        &Command::AddCmDu {
            char: "RenQiGirlHoldNake".into(),
            delta: 45,
        },
        &t,
    )
    .unwrap();
    assert_eq!(e2.state.char("RenQiGirlHoldNake").unwrap().cmdu, 45);
}

/// RECOVERED: BossGirl clamps at 100, not 50.
#[test]
fn s2_cm_02() {
    let t = tables();
    let mut e = engine(&t);
    for id in ["BossGirl", "BossGirlWholeNake", "BossGirlWhole"] {
        for _ in 0..12 {
            e.execute(
                &Command::AddCmDu {
                    char: id.into(),
                    delta: 10,
                },
                &t,
            )
            .unwrap();
        }
        assert_eq!(e.state.char(id).unwrap().cmdu, 100, "{id}");
    }
}

/// RECOVERED: NvFangDongGirl and all Hold variants clamp at 100.
#[test]
fn s2_cm_03() {
    let t = tables();
    let mut e = engine(&t);
    for id in [
        "NvFangDongGirl",
        "NvFangDongGirlHold",
        "NvFangDongGirlHoldNake",
        "NvFangDongGirlHoldNakeNOIK",
        "NvFangDongGirlHoldOffKuzi",
    ] {
        for _ in 0..12 {
            e.execute(
                &Command::AddCmDu {
                    char: id.into(),
                    delta: 10,
                },
                &t,
            )
            .unwrap();
        }
        assert_eq!(e.state.char(id).unwrap().cmdu, 100, "{id}");
    }
}

/// RECOVERED: the template row (ID None, MaxCMDu 80) also clamps
/// at the flat 100 — 80 is its denominator only.
#[test]
fn s2_cm_04() {
    let t = tables();
    assert_eq!(t.npc_row("None").unwrap().max_cmdu, 80);
    let mut e = engine(&t);
    for _ in 0..12 {
        e.execute(
            &Command::AddCmDu {
                char: "None".into(),
                delta: 10,
            },
            &t,
        )
        .unwrap();
    }
    assert_eq!(e.state.char("None").unwrap().cmdu, 100);
}

/// Mary (DESIGN §2 / S3 data): no ConfNPC row; her estate row
/// carries the template denominators 80 / 10, and the recovered
/// flat-100 state clamp applies to her like everyone.
#[test]
fn s2_cm_05() {
    let t = tables();
    assert!(t.npc_row("TeacherMary").is_none());
    let mary = mary_row();
    assert_eq!((mary.max_cmdu, mary.max_hgdu), (80, 10));
    let mut e = engine(&t);
    assert!(e.state.char("TeacherMary").is_some());
    for _ in 0..12 {
        e.execute(
            &Command::AddCmDu {
                char: "TeacherMary".into(),
                delta: 10,
            },
            &t,
        )
        .unwrap();
    }
    assert_eq!(e.state.char("TeacherMary").unwrap().cmdu, 100);
}

/// RECOVERED (was CENSUSED cap 12): HGDu clamps at 100 upper-only;
/// MaxHGDu has no consumer in the mutation path.
#[test]
fn s2_cm_06() {
    let t = tables();
    let mut e = engine(&t);
    for _ in 0..15 {
        e.execute(
            &Command::AddHgDu {
                char: "RenQiGirl".into(),
                data: 10,
            },
            &t,
        )
        .unwrap();
    }
    let hgdu = e.state.char("RenQiGirl").unwrap().hgdu;
    assert_eq!(hgdu, 100);
    assert!(hgdu > 12, "MaxHGDu 12 is not a state cap");
}

/// RECOVERED: BossGirl HGDu clamps at 100, not 10.
#[test]
fn s2_cm_07() {
    let t = tables();
    let mut e = engine(&t);
    for _ in 0..15 {
        e.execute(
            &Command::AddHgDu {
                char: "BossGirl".into(),
                data: 10,
            },
            &t,
        )
        .unwrap();
    }
    assert_eq!(e.state.char("BossGirl").unwrap().hgdu, 100);
}

/// RECOVERED: NvFangDongGirl HGDu clamps at 100, not 12.
#[test]
fn s2_cm_08() {
    let t = tables();
    let mut e = engine(&t);
    for _ in 0..15 {
        e.execute(
            &Command::AddHgDu {
                char: "NvFangDongGirl".into(),
                data: 10,
            },
            &t,
        )
        .unwrap();
    }
    assert_eq!(e.state.char("NvFangDongGirl").unwrap().hgdu, 100);
}

/// RECOVERED: template-row HGDu clamps at 100, not 10.
#[test]
fn s2_cm_09() {
    let t = tables();
    let mut e = engine(&t);
    for _ in 0..15 {
        e.execute(
            &Command::AddHgDu {
                char: "None".into(),
                data: 10,
            },
            &t,
        )
        .unwrap();
    }
    assert_eq!(e.state.char("None").unwrap().hgdu, 100);
}

/// RECOVERED (was CENSUSED "cap 0 is a cap"): the recovered add
/// has no per-row cap at all — a zero-denominator row still takes
/// adds under the flat-100 clamp. MaxCMDu 0 is not a state cap.
#[test]
fn s2_cm_10() {
    let t = tables();
    for id in [
        "BodyBoyHaveDK",
        "BodyBoyHaveDKTrans",
        "WifeHusHaveDKTrans",
        "FDMan",
        "FDManNake",
        "BodyHand",
        "GirlTuzi",
        "Fboy",
        "BlackManShop",
        "BlackManBlackMaraket",
    ] {
        assert_eq!(t.npc_row(id).unwrap().max_cmdu, 0, "{id} denominator");
        let mut e = engine(&t);
        e.execute(
            &Command::AddCmDu {
                char: id.into(),
                delta: 10,
            },
            &t,
        )
        .unwrap();
        assert_eq!(e.state.char(id).unwrap().cmdu, 10, "{id} recovered add");
        e.execute(
            &Command::AddHgDu {
                char: id.into(),
                data: 10,
            },
            &t,
        )
        .unwrap();
        assert_eq!(e.state.char(id).unwrap().hgdu, 10, "{id} recovered hgdu");
    }
}

// ---------------------------------------------------------------- YD

/// RECOVERED: ConfSXNeedYD loads (6 rows, one distinct gate on
/// paper) but is **dead config** — no gate consumes it.
#[test]
fn s2_yd_01() {
    let t = tables();
    assert_eq!(t.sx_need_yd.len(), 6);
    assert!(
        t.sx_need_yd
            .iter()
            .all(|(id, yd)| id == "Sx1Lucy" && *yd == 2)
    );
    assert_eq!(
        t.sx_yd_requirement("Sx1Lucy"),
        None,
        "dead config: no consumer"
    );
}

/// RECOVERED (replaces the spec's Sx1Lucy gate): the code-side YD
/// gate is sleep-SX at YD level >= 5; level 4 is closed.
#[test]
fn s2_yd_02() {
    let mut ch = CharState {
        has_char_data: true,
        yd_level: 4,
        ..Default::default()
    };
    assert!(!sleep_sx_allowed(&ch));
    ch.yd_level = 1;
    assert!(!sleep_sx_allowed(&ch));
}

/// RECOVERED: YD level 5 opens the sleep-SX gate.
#[test]
fn s2_yd_03() {
    let ch = CharState {
        has_char_data: true,
        yd_level: 5,
        ..Default::default()
    };
    assert!(sleep_sx_allowed(&ch));
}

/// RECOVERED: the gate is a floor — higher levels stay open.
#[test]
fn s2_yd_04() {
    for lv in [6, 10, 77] {
        let ch = CharState {
            has_char_data: true,
            yd_level: lv,
            ..Default::default()
        };
        assert!(sleep_sx_allowed(&ch), "level {lv}");
    }
}

/// RECOVERED negative census: no SX/CG ID has a YD requirement
/// from ConfSXNeedYD — the table gates nothing, for any ID.
#[test]
fn s2_yd_05() {
    let t = tables();
    for id in ["Sx1Lucy", "Sx1HuShi", "Sx1Doctor", "Sx1QiPaoG", "Sx1HuLi"] {
        assert_eq!(t.sx_yd_requirement(id), None, "{id}");
    }
}

/// RECOVERED: the 6 identical rows collapse to one distinct
/// (ID, threshold) pair in the loaded census view.
#[test]
fn s2_yd_06() {
    let t = tables();
    let mut distinct: Vec<(String, i64)> = t.sx_need_yd.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct, vec![("Sx1Lucy".to_string(), 2)]);
}

// ---------------------------------------------------------------- LV

/// CENSUSED: ConfYDExp integrity — 78 rows, Exp == 50·(Lv+1).
#[test]
fn s2_lv_01() {
    let t = tables();
    assert_eq!(t.yd_exp.len(), 78);
    for (lv, exp) in t.yd_exp.iter().enumerate() {
        assert_eq!(*exp, 50 * (lv as i64 + 1), "Lv {lv}");
    }
}

/// CENSUSED: low-end boundary walk, no off-by-one.
#[test]
fn s2_lv_02() {
    let t = tables();
    assert_eq!(t.yd_exp_required(0), 50);
    assert_eq!(t.yd_exp_required(1), 100);
    assert_eq!(t.yd_exp_required(2), 150);
    assert_eq!(t.yd_exp_required(3), 200);
}

/// CENSUSED: top-end boundary walk; Lv 77 is the last table row.
#[test]
fn s2_lv_03() {
    let t = tables();
    assert_eq!(t.yd_exp_required(76), 3850);
    assert_eq!(t.yd_exp_required(77), 3900);
    assert_eq!(t.yd_exp.len(), 78);
}

/// RECOVERED semantics + authored extension: one level per add,
/// overflow discarded; past the table the closed form extends
/// the ladder (no wrap, no error, no row-78 index).
#[test]
fn s2_lv_04() {
    let t = tables();
    let mut ch = CharState {
        has_char_data: true,
        yd_level: 77,
        yd_exp: 0,
        ..Default::default()
    };
    ch.add_yd(3900, &t);
    assert_eq!((ch.yd_level, ch.yd_exp), (78, 0));
    // Overflow discarded, single level: a huge add gains 1 level.
    let mut ch2 = CharState {
        has_char_data: true,
        yd_level: 0,
        yd_exp: 0,
        ..Default::default()
    };
    ch2.add_yd(10_000, &t);
    assert_eq!((ch2.yd_level, ch2.yd_exp), (1, 0));
}

/// AUTHORED-Q1 (unchanged by G3): CM tier cut-points are thirds
/// of each character's own MaxCMDu denominator.
#[test]
fn s2_lv_05() {
    let cases: [(i64, [(i64, i64); 6]); 4] = [
        (30, [(0, 1), (9, 1), (10, 2), (19, 2), (20, 3), (30, 3)]),
        (50, [(0, 1), (16, 1), (17, 2), (33, 2), (34, 3), (50, 3)]),
        (60, [(0, 1), (19, 1), (20, 2), (39, 2), (40, 3), (60, 3)]),
        (80, [(0, 1), (26, 1), (27, 2), (53, 2), (54, 3), (80, 3)]),
    ];
    for (cap, walks) in cases {
        for (cmdu, tier) in walks {
            let ch = CharState {
                cmdu,
                ..Default::default()
            };
            assert_eq!(ch.cm_tier(cap), tier, "cap {cap} cmdu {cmdu}");
        }
    }
}

/// CENSUSED non-conflation guard: ConfNPCEXP (30/60/100) loads as
/// its own table and alters no YD-level or CM-tier result.
#[test]
fn s2_lv_06() {
    let t = tables();
    assert_eq!(t.npc_exp, vec![30, 60, 100]);
    assert_eq!(t.yd_exp_required(0), 50, "YD ladder is ConfYDExp only");
    let ch = CharState {
        cmdu: 10,
        ..Default::default()
    };
    assert_eq!(ch.cm_tier(30), 2, "tier is S2-LV-05 only");
}

// ---------------------------------------------------------------- EC

/// CENSUSED: new game money == StartGetMoney 50,000.
#[test]
fn s2_ec_01() {
    let t = tables();
    assert_eq!(GameState::new_game(&t, 1).money, 50_000);
}

/// CENSUSED: day starts at 1; GameEndDay == 30.
#[test]
fn s2_ec_02() {
    let t = tables();
    assert_eq!(GameState::new_game(&t, 1).day, 1);
    assert_eq!(t.defaults.game_end_day, 30);
}

/// CENSUSED: Work = +1,000 money, +2 h (PsTimeJob).
#[test]
fn s2_ec_03() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::Work, &t).unwrap();
    assert_eq!(e.state.money, 51_000);
    assert_eq!(e.state.hour, 2);
}

/// CENSUSED: WashWC = +500 money; no time cost exists in the
/// artefact and none is asserted (hour unchanged).
#[test]
fn s2_ec_04() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::WashWc, &t).unwrap();
    assert_eq!(e.state.money, 50_500);
    assert_eq!(e.state.hour, 0);
}

/// CENSUSED: Sex costs exactly 40 stamina.
#[test]
fn s2_ec_05() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::Sex, &t).unwrap();
    assert_eq!(e.state.stamina, STAMINA_MAX - 40);
}

/// CENSUSED: PowerTrain costs exactly 40 stamina.
#[test]
fn s2_ec_06() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::PowerTrain, &t).unwrap();
    assert_eq!(e.state.stamina, STAMINA_MAX - 40);
}

/// CENSUSED: SkillTrain costs exactly 40 stamina.
#[test]
fn s2_ec_07() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::SkillTrain, &t).unwrap();
    assert_eq!(e.state.stamina, STAMINA_MAX - 40);
}

/// CENSUSED + RECOVERED formula: Massage = −30 stamina; with no
/// YD-speed items owned the target's YD gain is exactly
/// BaseMSGAddYD 20 (the Σ term is 0 over the real table — every
/// ConfShopItem row carries AddGirlYDIncreaseSpeed 0), and HGDu +1.
#[test]
fn s2_ec_08() {
    let t = tables();
    assert!(
        t.shop_item
            .iter()
            .all(|r| r.add_girl_yd_increase_speed == 0)
    );
    let mut e = engine(&t);
    e.execute(
        &Command::Massage {
            char: "BossGirl".into(),
        },
        &t,
    )
    .unwrap();
    assert_eq!(e.state.stamina, STAMINA_MAX - 30);
    let ch = e.state.char("BossGirl").unwrap();
    assert_eq!((ch.yd_level, ch.yd_exp), (0, 20));
    assert_eq!(ch.hgdu, 1);
}

/// CENSUSED: ClimbRope costs exactly 30 stamina.
#[test]
fn s2_ec_09() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::ClimbRope, &t).unwrap();
    assert_eq!(e.state.stamina, STAMINA_MAX - 30);
}

/// CENSUSED: BiaoJie advances time exactly 4 h.
#[test]
fn s2_ec_10() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::BiaoJie, &t).unwrap();
    assert_eq!(e.state.hour, 4);
}

/// CENSUSED: WakeBiaoJie advances time exactly 2 h.
#[test]
fn s2_ec_11() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::WakeBiaoJie, &t).unwrap();
    assert_eq!(e.state.hour, 2);
}

/// AUTHORED-Q1 constraint (refusal rule): insufficient stamina
/// refuses the whole action — no partial debit, no partial effect.
#[test]
fn s2_ec_12() {
    let t = tables();
    let mut e = engine(&t);
    e.state.stamina = 30;
    let before = state_checksum(&e.state);
    assert!(matches!(
        e.execute(&Command::Sex, &t),
        Err(CmdError::InsufficientStamina { .. })
    ));
    assert_eq!(state_checksum(&e.state), before);
    // Massage at 20 stamina: no YD/HGDu effect lands either.
    e.state.stamina = 20;
    assert!(
        e.execute(
            &Command::Massage {
                char: "BossGirl".into()
            },
            &t
        )
        .is_err()
    );
    assert_eq!(e.state.char("BossGirl").unwrap().yd_exp, 0);
    assert_eq!(e.state.char("BossGirl").unwrap().hgdu, 0);
}

/// AUTHORED-Q1 constraint: insufficient money refuses a purchase
/// whole — no debit, no skill granted.
#[test]
fn s2_ec_13() {
    let t = tables();
    let mut e = engine(&t);
    e.state.money = 199; // PosKJ price 200, via Mary (no initial skills)
    e.state.chars.get_mut("TeacherMary").unwrap().qimidu = 2;
    let before = state_checksum(&e.state);
    assert!(matches!(
        e.execute(
            &Command::BuyCmSkill {
                char: "TeacherMary".into(),
                skill: "PosKJ".into()
            },
            &t
        ),
        Err(CmdError::InsufficientMoney { .. })
    ));
    assert_eq!(state_checksum(&e.state), before);
}

/// AUTHORED-Q1 constraint: money/stamina never go below 0 under
/// adversarial repeats at balance 0.
#[test]
fn s2_ec_14() {
    let t = tables();
    let mut e = engine(&t);
    e.state.money = 0;
    e.state.stamina = 0;
    for _ in 0..5 {
        let _ = e.execute(&Command::Sex, &t);
        let _ = e.execute(
            &Command::BuyShopItem {
                item: "CameraGo".into(),
            },
            &t,
        );
        assert!(e.state.money >= 0 && e.state.stamina >= 0);
    }
    assert_eq!((e.state.money, e.state.stamina), (0, 0));
}

/// AUTHORED-Q1 values: stamina max 100, start 100 (constraint:
/// max >= largest censused cost 40; start == max).
#[test]
fn s2_ec_15() {
    let t = tables();
    assert_eq!(STAMINA_MAX, 100);
    assert!(GameState::new_game(&t, 1).stamina >= 40);
    assert_eq!(GameState::new_game(&t, 1).stamina, STAMINA_MAX);
}

/// AUTHORED-Q1 clock: PsTime costs debit exactly; hours never
/// roll the day over by overflow — only Sleep does.
#[test]
fn s2_ec_16() {
    let t = tables();
    let mut e = engine(&t);
    for _ in 0..13 {
        e.execute(&Command::Work, &t).unwrap();
    }
    assert_eq!(e.state.hour, 26);
    assert_eq!(e.state.day, 1, "no overflow rollover");
}

/// CENSUSED per-row: the 6 NvFangDong ConfSkillCost rows — exact
/// price debits at exactly Price money; Price−1 refuses. QiMiDu
/// prerequisites are the rows' own values (set up per row).
/// (Purchases run through TeacherMary, who owns no initial
/// skills, so no row is masked by the no-double-grant rule.)
#[test]
fn s2_ec_17() {
    let t = tables();
    let rows: [(&str, i64, i64); 6] = [
        ("PosKJ", 200, 2),
        ("PosZiWei", 400, 6),
        ("PosWashInsert", 600, 10),
        ("FangDongSxNeed1", 800, 12),
        ("SleepNoFangGang", 1000, 14),
        ("NvFangDongSxInPark", 1200, 18),
    ];
    for (skill, price, qimidu) in rows {
        let row = t.skill_cost_row(skill).unwrap();
        assert_eq!(
            (row.price, row.qimidu),
            (price, qimidu),
            "{skill} table row"
        );
        let mut e = engine(&t);
        e.state.money = price;
        e.state.chars.get_mut("TeacherMary").unwrap().qimidu = qimidu;
        e.execute(
            &Command::BuyCmSkill {
                char: "TeacherMary".into(),
                skill: skill.into(),
            },
            &t,
        )
        .unwrap();
        assert_eq!(e.state.money, 0, "{skill} exact debit");
        assert!(
            e.state
                .char("TeacherMary")
                .unwrap()
                .cm_skills
                .iter()
                .any(|s| s == skill)
        );
        // Price − 1 refuses whole.
        let mut e2 = engine(&t);
        e2.state.money = price - 1;
        e2.state.chars.get_mut("TeacherMary").unwrap().qimidu = qimidu;
        assert!(
            e2.execute(
                &Command::BuyCmSkill {
                    char: "TeacherMary".into(),
                    skill: skill.into()
                },
                &t
            )
            .is_err()
        );
        assert_eq!(e2.state.money, price - 1);
        // QiMiDu below the row's value refuses too (the pair is the gate).
        let mut e3 = engine(&t);
        e3.state.money = price;
        e3.state.chars.get_mut("TeacherMary").unwrap().qimidu = qimidu - 1;
        assert!(matches!(
            e3.execute(
                &Command::BuyCmSkill {
                    char: "TeacherMary".into(),
                    skill: skill.into()
                },
                &t
            ),
            Err(CmdError::InsufficientQiMiDu { .. })
        ));
    }
}

/// CENSUSED per-row: the 5 BossGirl ConfSkillCost rows.
#[test]
fn s2_ec_18() {
    let t = tables();
    let rows: [(&str, i64, i64); 5] = [
        ("AddBossYuWang1", 200, 2),
        ("AddBossYuWang2", 400, 6),
        ("AddBossYuWang3", 600, 10),
        ("AddBossYuWang4_CangkuSx", 800, 14),
        ("AddBossYuWang5_ZhuDongSX", 1000, 18),
    ];
    for (skill, price, qimidu) in rows {
        let row = t.skill_cost_row(skill).unwrap();
        assert_eq!(
            (row.price, row.qimidu),
            (price, qimidu),
            "{skill} table row"
        );
        let mut e = engine(&t);
        e.state.money = price;
        e.state.chars.get_mut("TeacherMary").unwrap().qimidu = qimidu;
        e.execute(
            &Command::BuyCmSkill {
                char: "TeacherMary".into(),
                skill: skill.into(),
            },
            &t,
        )
        .unwrap();
        assert_eq!(e.state.money, 0, "{skill}");
        let mut e2 = engine(&t);
        e2.state.money = price - 1;
        e2.state.chars.get_mut("TeacherMary").unwrap().qimidu = qimidu;
        assert!(
            e2.execute(
                &Command::BuyCmSkill {
                    char: "TeacherMary".into(),
                    skill: skill.into()
                },
                &t
            )
            .is_err()
        );
    }
}

/// CENSUSED per-row: the 3 RenQiGirl rows — the family starts at
/// 400/4, not 200/2; the battery does not "correct" it (I-5).
#[test]
fn s2_ec_19() {
    let t = tables();
    let rows: [(&str, i64, i64); 3] = [
        ("SXRenQi1", 400, 4),
        ("SXRenQi2", 600, 8),
        ("SXRenQi3", 800, 12),
    ];
    for (skill, price, qimidu) in rows {
        let row = t.skill_cost_row(skill).unwrap();
        assert_eq!(
            (row.price, row.qimidu),
            (price, qimidu),
            "{skill} table row"
        );
        let mut e = engine(&t);
        e.state.money = price;
        e.state.chars.get_mut("TeacherMary").unwrap().qimidu = qimidu;
        e.execute(
            &Command::BuyCmSkill {
                char: "TeacherMary".into(),
                skill: skill.into(),
            },
            &t,
        )
        .unwrap();
        assert_eq!(e.state.money, 0, "{skill}");
        let mut e2 = engine(&t);
        e2.state.money = price - 1;
        e2.state.chars.get_mut("TeacherMary").unwrap().qimidu = qimidu;
        assert!(
            e2.execute(
                &Command::BuyCmSkill {
                    char: "TeacherMary".into(),
                    skill: skill.into()
                },
                &t
            )
            .is_err()
        );
    }
}

/// CENSUSED: every CanUp ConfBtnSkillLV row debits exactly its
/// UpgradeNeedMoney; reaching UplevelGetSKill grants GetNewSkill
/// (chain asserted by the GetNewSkill fields, never row order, I-7).
#[test]
fn s2_ec_20() {
    let t = tables();
    let rows: [(&str, i64); 11] = [
        ("SkillClick1", 100),
        ("SkillSuckMathing", 200),
        ("SkillGirlStama", 400),
        ("SkillAddMaxHP", 800),
        ("SkillAddRecoverSpeed", 1600),
        ("JNZY", 4000),
        ("JNZYZD", 8000),
        ("YYRQ", 10000),
        ("JAGZ", 20000),
        ("YJNW", 40000),
        ("WMNV", 80000),
    ];
    for (skill, price) in rows {
        let row = t.btn_skill_row(skill).unwrap();
        assert!(row.can_up, "{skill}");
        assert_eq!(row.upgrade_need_money, price, "{skill} table row");
        let mut e = engine(&t);
        e.state.money = price;
        e.execute(
            &Command::UpgradeBtnSkill {
                skill: skill.into(),
            },
            &t,
        )
        .unwrap();
        assert_eq!(e.state.money, 0, "{skill} exact debit");
        assert_eq!(e.state.btn_levels[skill], 1);
    }
    // The chain: SkillClick1 -(3)-> SkillSuckMathing -(3)->
    // SkillAddMaxHP -(3)-> SkillGirlStama -(3)-> SkillAddRecoverSpeed.
    let mut e = engine(&t);
    e.state.money = 1_000_000;
    for _ in 0..3 {
        e.execute(
            &Command::UpgradeBtnSkill {
                skill: "SkillClick1".into(),
            },
            &t,
        )
        .unwrap();
    }
    assert!(e.state.btn_owned.iter().any(|s| s == "SkillSuckMathing"));
    for _ in 0..3 {
        e.execute(
            &Command::UpgradeBtnSkill {
                skill: "SkillSuckMathing".into(),
            },
            &t,
        )
        .unwrap();
    }
    assert!(e.state.btn_owned.iter().any(|s| s == "SkillAddMaxHP"));
    for _ in 0..3 {
        e.execute(
            &Command::UpgradeBtnSkill {
                skill: "SkillAddMaxHP".into(),
            },
            &t,
        )
        .unwrap();
    }
    assert!(e.state.btn_owned.iter().any(|s| s == "SkillGirlStama"));
    for _ in 0..3 {
        e.execute(
            &Command::UpgradeBtnSkill {
                skill: "SkillGirlStama".into(),
            },
            &t,
        )
        .unwrap();
    }
    assert!(
        e.state
            .btn_owned
            .iter()
            .any(|s| s == "SkillAddRecoverSpeed")
    );
}

/// CENSUSED: every CanUp:false row refuses upgrades at any balance.
#[test]
fn s2_ec_21() {
    let t = tables();
    for skill in [
        "ChangeBG1",
        "ChangeBG2",
        "ResetBG",
        "AddFaku",
        "PosIdle",
        "PosJiNai",
        "PosRuJiao",
        "PosKJ",
        "PosBackinsert",
        "PosSlapButt",
        "PoseXunXi",
        "PoseQiCheng",
    ] {
        assert!(!t.btn_skill_row(skill).unwrap().can_up, "{skill}");
        let mut e = engine(&t);
        let before = state_checksum(&e.state);
        assert!(matches!(
            e.execute(
                &Command::UpgradeBtnSkill {
                    skill: skill.into()
                },
                &t
            ),
            Err(CmdError::NotUpgradeable(_))
        ));
        assert_eq!(state_checksum(&e.state), before, "{skill} no debit");
    }
}

// ---------------------------------------------------------------- DAY

/// CENSUSED: Sleep advances the day by exactly 1 per sleep.
#[test]
fn s2_day_01() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::Sleep, &t).unwrap();
    assert_eq!(e.state.day, 2);
    e.execute(&Command::Sleep, &t).unwrap();
    assert_eq!(e.state.day, 3);
}

/// CENSUSED: talked-today is a per-character flag pair — the
/// setter marks X only; the predicate then closes X's second talk.
#[test]
fn s2_day_02() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(
        &Command::Talk {
            char: "BossGirl".into(),
        },
        &t,
    )
    .unwrap();
    assert!(e.state.char("BossGirl").unwrap().talked_today);
    assert!(!e.state.char("RenQiGirl").unwrap().talked_today);
    assert!(matches!(
        e.execute(
            &Command::Talk {
                char: "BossGirl".into()
            },
            &t
        ),
        Err(CmdError::AlreadyTalkedToday(_))
    ));
    e.execute(
        &Command::Talk {
            char: "RenQiGirl".into(),
        },
        &t,
    )
    .unwrap();
}

/// AUTHORED-Q1 mechanism (gate wording): after a rollover every
/// talked-today flag reads false and each char can talk again.
#[test]
fn s2_day_03() {
    let t = tables();
    let mut e = engine(&t);
    for id in ["BossGirl", "RenQiGirl", "NvFangDongGirl"] {
        e.execute(&Command::Talk { char: id.into() }, &t).unwrap();
    }
    e.execute(&Command::Sleep, &t).unwrap();
    assert!(e.state.chars.values().all(|c| !c.talked_today));
    e.execute(
        &Command::Talk {
            char: "BossGirl".into(),
        },
        &t,
    )
    .unwrap();
}

/// AUTHORED-Q1 trigger (censused bound + graph): no end at the
/// day-29 rollover; sleeping on day 30 ends the campaign on
/// BigEndTalk and the day never displays 31.
#[test]
fn s2_day_04() {
    let t = tables();
    let mut e = engine(&t);
    e.state.day = 29;
    e.execute(&Command::Sleep, &t).unwrap();
    assert_eq!(e.state.day, 30);
    assert!(!e.state.campaign_ended);
    e.execute(&Command::Sleep, &t).unwrap();
    assert!(e.state.campaign_ended);
    assert_eq!(e.state.end_graph.as_deref(), Some("BigEndTalk"));
    assert_eq!(e.state.day, 30);
}

/// CENSUSED name-level + authored distinction: PassTime clears
/// temporary room events but does not reset talked-today and does
/// not increment the day (it is not the sleep path).
#[test]
fn s2_day_05() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(
        &Command::Talk {
            char: "BossGirl".into(),
        },
        &t,
    )
    .unwrap();
    e.execute(&Command::PassTime { hours: 5 }, &t).unwrap();
    assert_eq!(e.state.temp_events_cleared, 1);
    assert_eq!(e.state.day, 1);
    assert!(e.state.char("BossGirl").unwrap().talked_today);
}

/// RECOVERED (was AUTHORED-Q1): no decay exists in any CM/YD/HGDu
/// path — a rollover leaves every meter unchanged.
#[test]
fn s2_day_06() {
    let t = tables();
    let mut e = engine(&t);
    {
        let ch = e.state.chars.get_mut("BossGirl").unwrap();
        ch.cmdu = 42;
        ch.qimidu = 7;
        ch.hgdu = 33;
        ch.yd_level = 3;
        ch.yd_exp = 25;
        ch.has_cm_record = true;
        ch.has_char_data = true;
    }
    e.execute(&Command::Sleep, &t).unwrap();
    let ch = e.state.char("BossGirl").unwrap();
    assert_eq!(
        (ch.cmdu, ch.qimidu, ch.hgdu, ch.yd_level, ch.yd_exp),
        (42, 7, 33, 3, 25)
    );
}

/// AUTHORED-Q1: money, inventory, skills and progress are
/// unchanged by a rollover.
#[test]
fn s2_day_07() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(&Command::Work, &t).unwrap();
    e.execute(
        &Command::BuyShopItem {
            item: "CameraGo".into(),
        },
        &t,
    )
    .unwrap();
    let money = e.state.money;
    let inv = e.state.inventory.clone();
    let skills = e.state.char("BossGirl").unwrap().cm_skills.clone();
    e.execute(&Command::Sleep, &t).unwrap();
    assert_eq!(e.state.money, money);
    assert_eq!(e.state.inventory, inv);
    assert_eq!(e.state.char("BossGirl").unwrap().cm_skills, skills);
}

/// AUTHORED-Q1 (via S2-EC-15): stamina restores to the authored
/// maximum at rollover, and not on a non-rollover PassTime.
#[test]
fn s2_day_08() {
    let t = tables();
    let mut e = engine(&t);
    e.state.stamina = 10;
    e.execute(&Command::PassTime { hours: 1 }, &t).unwrap();
    assert_eq!(e.state.stamina, 10);
    e.execute(&Command::Sleep, &t).unwrap();
    assert_eq!(e.state.stamina, STAMINA_MAX);
}

// ---------------------------------------------------------------- AR

/// RECOVERED (was AUTHORED-Q1): the per-action CMDu delta is the
/// dialogue node's own parameter — the add applies exactly the
/// supplied delta, is monotonic, and reaches the clamp finitely.
#[test]
fn s2_ar_01() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(
        &Command::AddCmDu {
            char: "BossGirl".into(),
            delta: 7,
        },
        &t,
    )
    .unwrap();
    assert_eq!(e.state.char("BossGirl").unwrap().cmdu, 7);
    let mut prev = 7;
    for _ in 0..10 {
        e.execute(
            &Command::AddCmDu {
                char: "BossGirl".into(),
                delta: 10,
            },
            &t,
        )
        .unwrap();
        let now = e.state.char("BossGirl").unwrap().cmdu;
        assert!(now >= prev, "monotonic");
        prev = now;
    }
    assert_eq!(prev, 100, "cap reached in finitely many applications");
}

/// RECOVERED (was AUTHORED-Q1): success is the deterministic
/// threshold gate `CMDu >= N` (node parameter, default 100), the
/// existence gate is record presence, and the completion port
/// counts the hard-coded thresholds (Boss 30 / RenQi 50 / Nv 60 —
/// the code pairing, superseding the census pairing).
#[test]
fn s2_ar_02() {
    let t = tables();
    let mut e = engine(&t);
    // No record: both gates fail.
    let ch = e.state.char("BossGirl").unwrap().clone();
    assert!(!is_char_cm(&ch));
    assert!(!cm_gate(&ch, None));
    // Record at CMDu 0: existence passes; a node threshold of 0
    // passes (success is possible at CMDu 0), default 100 fails.
    e.execute(
        &Command::AddCmDu {
            char: "BossGirl".into(),
            delta: 0,
        },
        &t,
    )
    .unwrap();
    let ch = e.state.char("BossGirl").unwrap().clone();
    assert!(is_char_cm(&ch));
    assert!(cm_gate(&ch, Some(0)));
    assert!(!cm_gate(&ch, None));
    // At the clamp the default gate passes deterministically.
    e.execute(
        &Command::AddCmDu {
            char: "BossGirl".into(),
            delta: 100,
        },
        &t,
    )
    .unwrap();
    let ch = e.state.char("BossGirl").unwrap().clone();
    assert!(cm_gate(&ch, None));
    assert!(cm_gate(&ch, Some(100)));
    // Failure never reduces CMDu/money/stamina: the gate is a
    // pure predicate (asserted by checksum stability).
    let before = state_checksum(&e.state);
    let _ = cm_gate(&ch, Some(100));
    assert_eq!(state_checksum(&e.state), before);
    // Completion count with the code pairing.
    let mut e2 = engine(&t);
    for (id, v) in [("BossGirl", 30), ("RenQiGirl", 50), ("NvFangDongGirl", 59)] {
        let c = e2.state.chars.get_mut(id).unwrap();
        c.cmdu = v;
        c.has_cm_record = true;
    }
    assert_eq!(completion_count(&e2.state.chars), 2);
    e2.state.chars.get_mut("NvFangDongGirl").unwrap().cmdu = 60;
    assert_eq!(completion_count(&e2.state.chars), 3);
}

/// RECOVERED (was AUTHORED-Q1 except the censused +20): massage
/// YD = BaseMSGAddYD 20 + Σ owned items' AddGirlYDIncreaseSpeed.
/// The real table's Σ is 0 (S2-EC-08); the Σ term is proven here
/// with a synthetic fixture item (authored fixture, named).
#[test]
fn s2_ar_03() {
    let mut t = tables();
    t.shop_item.push(torogao_hypnosis_core::cm::ShopItemRow {
        id: "TestYDItem".into(),
        price: 0,
        add_girl_yd_increase_speed: 5,
    });
    let mut e = engine(&t);
    e.state.inventory.insert("TestYDItem".to_string(), 1);
    e.execute(
        &Command::Massage {
            char: "RenQiGirl".into(),
        },
        &t,
    )
    .unwrap();
    // First add creates the record at exp = 20 + 5.
    assert_eq!(e.state.char("RenQiGirl").unwrap().yd_exp, 25);
    // Second massage: 25 + 25 = 50 >= Exp(0) -> level 1, exp 0.
    e.execute(
        &Command::Massage {
            char: "RenQiGirl".into(),
        },
        &t,
    )
    .unwrap();
    let ch = e.state.char("RenQiGirl").unwrap();
    assert_eq!((ch.yd_level, ch.yd_exp), (1, 0));
    // YD is monotonic under the general AddYd path too.
    let mut e2 = engine(&tables());
    let t2 = tables();
    e2.execute(
        &Command::AddYd {
            char: "BossGirl".into(),
            data: 10,
        },
        &t2,
    )
    .unwrap();
    assert_eq!(e2.state.char("BossGirl").unwrap().yd_exp, 10);
}

/// RECOVERED (was AUTHORED-Q1): HGDu deltas are plain adds with
/// the flat-100 upper clamp (massage +1 and the scripted +10 call
/// sites are the censused shapes); unknown char is a no-op.
#[test]
fn s2_ar_04() {
    let t = tables();
    let mut e = engine(&t);
    e.execute(
        &Command::AddHgDu {
            char: "BossGirl".into(),
            data: 10,
        },
        &t,
    )
    .unwrap();
    assert_eq!(e.state.char("BossGirl").unwrap().hgdu, 10);
    for _ in 0..20 {
        e.execute(
            &Command::AddHgDu {
                char: "BossGirl".into(),
                data: 10,
            },
            &t,
        )
        .unwrap();
    }
    assert_eq!(
        e.state.char("BossGirl").unwrap().hgdu,
        100,
        "monotonic to clamp"
    );
    // Unknown char: recovered no-op, not an error.
    e.execute(
        &Command::AddHgDu {
            char: "NoSuchChar".into(),
            data: 10,
        },
        &t,
    )
    .unwrap();
}

/// CENSUSED: initial CM skills from ConfNPC.IniCMSKill — exactly
/// that skill per CM character at new game.
#[test]
fn s2_ar_05() {
    let t = tables();
    let s = GameState::new_game(&t, 1);
    assert_eq!(
        s.char("BossGirl").unwrap().cm_skills,
        vec!["AddBossYuWang1"]
    );
    assert_eq!(s.char("NvFangDongGirl").unwrap().cm_skills, vec!["PosKJ"]);
    assert_eq!(s.char("RenQiGirl").unwrap().cm_skills, vec!["SXRenQi1"]);
}

/// AUTHORED-Q1 rule (constraint: holds across save/load): an
/// owned skill cannot be bought again — repeat purchase debits 0
/// and changes no state.
#[test]
fn s2_ar_06() {
    let t = tables();
    let mut e = engine(&t);
    let before = state_checksum(&e.state);
    e.execute(
        &Command::BuyCmSkill {
            char: "BossGirl".into(),
            skill: "AddBossYuWang1".into(), // initial skill, already owned
        },
        &t,
    )
    .unwrap();
    assert_eq!(state_checksum(&e.state), before, "debit 0, no change");
    // And after a save/load cycle the rule still holds.
    let dir = tmpdir("ar06");
    save_slot(&dir, "1", &e.state, SaveOptions::default()).unwrap();
    let loaded = load_slot(&dir, "1").unwrap().state;
    let mut e2 = Engine::new(loaded);
    let before2 = state_checksum(&e2.state);
    e2.execute(
        &Command::BuyCmSkill {
            char: "BossGirl".into(),
            skill: "AddBossYuWang1".into(),
        },
        &t,
    )
    .unwrap();
    assert_eq!(state_checksum(&e2.state), before2);
}

// ---------------------------------------------------------------- SV

/// CENSUSED: global vector round-trips, incl. boundary values.
#[test]
fn s2_sv_01() {
    let t = tables();
    let dir = tmpdir("sv01");
    let mut s = GameState::new_game(&t, 99);
    s.day = 30;
    s.hour = 7;
    s.money = 0;
    s.stamina = 0;
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    let out = load_slot(&dir, "1").unwrap();
    assert_eq!(out.source, LoadSource::Primary);
    assert_eq!(out.state, s);
}

/// CENSUSED: per-NPC vector round-trips for all 21 ConfNPC rows
/// (+ the Mary row), keyed by row ID, never AllID.
#[test]
fn s2_sv_02() {
    let t = tables();
    assert_eq!(t.npc.len(), 21);
    let dir = tmpdir("sv02");
    let mut s = GameState::new_game(&t, 5);
    assert_eq!(s.chars.len(), 22, "21 rows + Mary");
    for (i, ch) in s.chars.values_mut().enumerate() {
        let v = i as i64;
        ch.cmdu = (v * 3) % 101;
        ch.hgdu = (v * 7) % 101;
        ch.yd_level = v % 6;
        ch.yd_exp = v * 2;
        ch.qimidu = (v * 5) % 101;
        ch.has_cm_record = v % 2 == 0;
        ch.has_char_data = true;
        ch.talked_today = v % 3 == 0;
        ch.met = v % 2 == 1;
        ch.cm_skills = vec![format!("Skill{v}")];
    }
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    let loaded = load_slot(&dir, "1").unwrap().state;
    assert_eq!(loaded, s, "every field of every row identical");
}

/// CENSUSED: progression vector round-trips.
#[test]
fn s2_sv_03() {
    let t = tables();
    let dir = tmpdir("sv03");
    let mut e = engine(&t);
    e.execute(
        &Command::BuyShopItem {
            item: "CameraGo".into(),
        },
        &t,
    )
    .unwrap();
    e.state.chars.get_mut("TeacherMary").unwrap().qimidu = 18;
    e.execute(
        &Command::BuyCmSkill {
            char: "TeacherMary".into(),
            skill: "NvFangDongSxInPark".into(),
        },
        &t,
    )
    .unwrap();
    e.execute(
        &Command::UpgradeBtnSkill {
            skill: "SkillClick1".into(),
        },
        &t,
    )
    .unwrap();
    e.state.achievements.insert("Ach1".into(), 3);
    e.state.tasks.insert("Task1".into(), 2);
    e.state.keywords.push("KeyWord1".into());
    save_slot(&dir, "1", &e.state, SaveOptions::default()).unwrap();
    let loaded = load_slot(&dir, "1").unwrap().state;
    assert_eq!(loaded, e.state);
}

/// AUTHORED-Q1 (estate determinism): position + RNG state
/// round-trip — continuing after load produces the identical next
/// battle draw as continuing without the save/load.
#[test]
fn s2_sv_04() {
    let t = tables();
    let dir = tmpdir("sv04");
    let mut e = engine(&t);
    e.execute(
        &Command::SetRoom {
            room: "RoomShop".into(),
        },
        &t,
    )
    .unwrap();
    e.execute(&Command::BattleRoll { bound: 1000 }, &t).unwrap();
    save_slot(&dir, "1", &e.state, SaveOptions::default()).unwrap();
    // Continue without load.
    let mut a = Engine::new(e.state.clone());
    a.execute(&Command::BattleRoll { bound: 1000 }, &t).unwrap();
    // Continue after load.
    let loaded = load_slot(&dir, "1").unwrap().state;
    assert_eq!(loaded.room, "RoomShop");
    let mut b = Engine::new(loaded);
    b.execute(&Command::BattleRoll { bound: 1000 }, &t).unwrap();
    assert_eq!(state_checksum(&a.state), state_checksum(&b.state));
}

/// CENSUSED: the two-file split — config saves never touch slot
/// files and slot saves never touch the config file.
#[test]
fn s2_sv_05() {
    let t = tables();
    let dir = tmpdir("sv05");
    let s = GameState::new_game(&t, 3);
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    save_base_config(&dir, &BaseConfig::default()).unwrap();
    let slot_bytes = std::fs::read(dir.join("slot-1.hmsave")).unwrap();
    let cfg = BaseConfig {
        language: "ja".into(),
        music_volume: 10,
        ..Default::default()
    };
    save_base_config(&dir, &cfg).unwrap();
    assert_eq!(
        std::fs::read(dir.join("slot-1.hmsave")).unwrap(),
        slot_bytes
    );
    assert_eq!(load_base_config(&dir).unwrap().language, "ja");
    let cfg_bytes = std::fs::read(dir.join("base-config.hmconf")).unwrap();
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    assert_eq!(
        std::fs::read(dir.join("base-config.hmconf")).unwrap(),
        cfg_bytes
    );
}

/// AUTHORED-Q1: an interrupted (tmp-phase) write leaves the
/// previous primary byte-identical and loadable.
#[test]
fn s2_sv_06() {
    let t = tables();
    let dir = tmpdir("sv06");
    let s = GameState::new_game(&t, 3);
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    let primary = dir.join("slot-1.hmsave");
    let before = std::fs::read(&primary).unwrap();
    let mut other = s.clone();
    other.money = 1;
    save_slot_interrupted(&dir, "1", &other).unwrap();
    assert_eq!(std::fs::read(&primary).unwrap(), before);
    assert_eq!(load_slot(&dir, "1").unwrap().state, s);
}

/// AUTHORED-Q1 floor: each save retains two backup generations
/// beside the primary, every generation carrying a valid tag.
#[test]
fn s2_sv_07() {
    let t = tables();
    let dir = tmpdir("sv07");
    let mut s = GameState::new_game(&t, 3);
    for money in [100, 200, 300] {
        s.money = money;
        save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    }
    for name in ["slot-1.hmsave", "slot-1.hmsave.bak1", "slot-1.hmsave.bak2"] {
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        assert!(
            unenvelope(&text).is_ok(),
            "{name} carries a valid checksum tag"
        );
    }
}

/// AUTHORED-Q1: verify-after-write — a corrupted write path makes
/// the save report failure, and the last good state still loads.
#[test]
fn s2_sv_08() {
    let t = tables();
    let dir = tmpdir("sv08");
    let s = GameState::new_game(&t, 3);
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap(); // bak1 = good state
    let mut bad = s.clone();
    bad.money = 777;
    let res = save_slot(
        &dir,
        "1",
        &bad,
        SaveOptions {
            corrupt_write_for_test: true,
        },
    );
    assert!(
        res.is_err(),
        "save must report failure, not keep a bad primary"
    );
    assert_eq!(
        load_slot(&dir, "1").unwrap().state,
        s,
        "last good state intact"
    );
}

/// AUTHORED-Q1 headline: corrupted primary recovers the saved
/// state S exactly from the newest valid backup generation, and
/// the corruption is reported via the load source.
#[test]
fn s2_sv_09() {
    let t = tables();
    let dir = tmpdir("sv09");
    let mut s = GameState::new_game(&t, 3);
    s.money = 4242;
    s.chars.get_mut("BossGirl").unwrap().cmdu = 55;
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap(); // bak1 now holds S
    corrupt_file(&dir.join("slot-1.hmsave"));
    let out = load_slot(&dir, "1").unwrap();
    assert_eq!(out.source, LoadSource::Backup1);
    assert!(out.recovered_from_corruption, "corruption is reported");
    assert_eq!(out.state, s, "recovered S field-for-field");
}

/// AUTHORED-Q1: primary + newest backup corrupt — load recovers
/// the next older generation's known state.
#[test]
fn s2_sv_10() {
    let t = tables();
    let dir = tmpdir("sv10");
    let mut a = GameState::new_game(&t, 3);
    a.money = 111;
    let mut s = a.clone();
    s.money = 222;
    save_slot(&dir, "1", &a, SaveOptions::default()).unwrap();
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    save_slot(&dir, "1", &s, SaveOptions::default()).unwrap(); // bak1=S, bak2=A
    corrupt_file(&dir.join("slot-1.hmsave"));
    corrupt_file(&dir.join("slot-1.hmsave.bak1"));
    let out = load_slot(&dir, "1").unwrap();
    assert_eq!(out.source, LoadSource::Backup2);
    assert_eq!(out.state, a, "the pre-S generation, not S");
}

/// AUTHORED-Q1: total corruption fails cleanly with a named
/// error; no partial state is applied.
#[test]
fn s2_sv_11() {
    let t = tables();
    let dir = tmpdir("sv11");
    let s = GameState::new_game(&t, 3);
    for _ in 0..3 {
        save_slot(&dir, "1", &s, SaveOptions::default()).unwrap();
    }
    for name in ["slot-1.hmsave", "slot-1.hmsave.bak1", "slot-1.hmsave.bak2"] {
        corrupt_file(&dir.join(name));
    }
    let keeper = GameState::new_game(&t, 8);
    let before = state_checksum(&keeper);
    let res = load_slot(&dir, "1");
    assert!(matches!(
        res,
        Err(torogao_hypnosis_core::save::SaveError::AllGenerationsCorrupt { .. })
    ));
    assert_eq!(state_checksum(&keeper), before, "pre-load state untouched");
}

/// AUTHORED-Q1: the checksum tag covers the whole payload — a
/// single-field tamper in each field group is detected.
#[test]
fn s2_sv_12() {
    let t = tables();
    let mut s = GameState::new_game(&t, 3);
    s.money = 222;
    s.chars.get_mut("BossGirl").unwrap().cmdu = 55;
    s.achievements.insert("Ach1".into(), 3);
    let payload = canonical(&s);
    let file = envelope(&payload);
    assert!(unenvelope(&file).is_ok());
    for tampered in [
        payload.replacen("money=222", "money=223", 1),
        payload.replacen("cmdu:55", "cmdu:56", 1),
        payload.replacen("ach.Ach1=3", "ach.Ach1=4", 1),
        payload.replacen("room=RoomHome", "room=RoomShop", 1),
    ] {
        assert_ne!(tampered, payload);
        // Re-tag check: the original tag must reject the tamper.
        let forged = format!(
            "HMSAVE1\n{tampered}CKSUM:{}\n",
            torogao_hypnosis_core::save::checksum(&payload)
        );
        assert!(unenvelope(&forged).is_err(), "tamper detected");
    }
}

/// CENSUSED: boundary states round-trip — fresh, maxed, and
/// post-end states all save/load identical.
#[test]
fn s2_sv_13() {
    let t = tables();
    let dir = tmpdir("sv13");
    // (a) fresh day-1 all-zero state
    let fresh = GameState::new_game(&t, 3);
    save_slot(&dir, "a", &fresh, SaveOptions::default()).unwrap();
    assert_eq!(load_slot(&dir, "a").unwrap().state, fresh);
    // (b) maxed state
    let mut maxed = GameState::new_game(&t, 3);
    maxed.day = 30;
    maxed.money = 999_999;
    for id in ["BossGirl", "RenQiGirl", "NvFangDongGirl"] {
        let ch = maxed.chars.get_mut(id).unwrap();
        ch.cmdu = 100;
        ch.hgdu = 100;
        ch.qimidu = 100;
        ch.has_cm_record = true;
        ch.has_char_data = true;
    }
    for row in t.skill_cost.clone() {
        maxed
            .chars
            .get_mut("TeacherMary")
            .unwrap()
            .cm_skills
            .push(row.id);
    }
    save_slot(&dir, "b", &maxed, SaveOptions::default()).unwrap();
    assert_eq!(load_slot(&dir, "b").unwrap().state, maxed);
    // (c) post-end state still reports the campaign as ended
    let mut ended = GameState::new_game(&t, 3);
    ended.day = 30;
    ended.campaign_ended = true;
    ended.end_graph = Some("BigEndTalk".into());
    save_slot(&dir, "c", &ended, SaveOptions::default()).unwrap();
    let loaded = load_slot(&dir, "c").unwrap().state;
    assert_eq!(loaded, ended);
    assert!(loaded.campaign_ended);
}

/// AUTHORED-Q1 (estate determinism bar): the canonical
/// serialisation is byte-exact and platform-free — pinned here
/// byte-for-byte, which is what makes the checksum tag identical
/// across Linux/Windows/Android builds (S7 proves it per target).
#[test]
fn s2_sv_14() {
    let mut s = GameState::new_game(&tables(), 0);
    s.chars.clear();
    s.btn_owned.clear();
    let expected = "day=1\nhour=0\nmoney=50000\nstamina=100\ncampaign_ended=0\nend_graph=\nroom=RoomHome\nrng_state=0\ntemp_events_cleared=0\nbtn_owned=\nkeywords=\n";
    assert_eq!(canonical(&s), expected);
    assert_eq!(
        state_checksum(&s),
        torogao_hypnosis_core::save::checksum(expected)
    );
}

/// AUTHORED-Q1 (estate form): slot isolation — saving over slot B
/// leaves slot A's file byte-identical; each slot loads its own.
#[test]
fn s2_sv_15() {
    let t = tables();
    let dir = tmpdir("sv15");
    let mut a = GameState::new_game(&t, 3);
    a.money = 1000;
    let mut b = GameState::new_game(&t, 4);
    b.money = 2000;
    save_slot(&dir, "A", &a, SaveOptions::default()).unwrap();
    save_slot(&dir, "B", &b, SaveOptions::default()).unwrap();
    let a_bytes = std::fs::read(dir.join("slot-A.hmsave")).unwrap();
    b.money = 3000;
    save_slot(&dir, "B", &b, SaveOptions::default()).unwrap();
    assert_eq!(std::fs::read(dir.join("slot-A.hmsave")).unwrap(), a_bytes);
    assert_eq!(load_slot(&dir, "A").unwrap().state.money, 1000);
    assert_eq!(load_slot(&dir, "B").unwrap().state.money, 3000);
}

// ---------------------------------------------------------------- DET

/// AUTHORED-Q1 (estate bar): the battery replay fixture replays
/// twice from the same seed to identical checksums at every step.
#[test]
fn s2_det_01() {
    let t = tables();
    let a = replay(&t, BATTERY_SCRIPT).unwrap();
    let b = replay(&t, BATTERY_SCRIPT).unwrap();
    assert!(!a.step_checksums.is_empty());
    assert_eq!(a.step_checksums, b.step_checksums);
    assert_eq!(a.final_checksum(), b.final_checksum());
}

/// AUTHORED-Q1 (estate bar): the final checksum is a pure function
/// of the canonical serialisation (no platform fields — SV-14
/// pins the bytes), so the same sequence + seed yields the same
/// tag on every target; S7 re-proves it per target artefact.
#[test]
fn s2_det_02() {
    let t = tables();
    let out = replay(&t, BATTERY_SCRIPT).unwrap();
    assert_eq!(out.final_checksum(), state_checksum(&out.final_state));
    assert_eq!(out.final_checksum().len(), 16);
    assert!(out.final_checksum().chars().all(|c| c.is_ascii_hexdigit()));
    // A different seed (RNG state is in the vector) differs.
    let other = replay(&t, &BATTERY_SCRIPT.replacen("seed 20261219", "seed 7", 1)).unwrap();
    assert_ne!(out.final_checksum(), other.final_checksum());
}

/// AUTHORED-Q1 (estate bar): replay through a save/load
/// mid-sequence produces the identical final checksum as the
/// uninterrupted replay (joins S2-SV-04).
#[test]
fn s2_det_03() {
    let t = tables();
    let dir = tmpdir("det03");
    let full = replay(&t, BATTERY_SCRIPT).unwrap();
    // Split the fixture in two at a sleep boundary.
    let marker = "sleep\n";
    let idx = BATTERY_SCRIPT.find(marker).unwrap() + marker.len();
    let (head, tail) = BATTERY_SCRIPT.split_at(idx);
    let part = replay(&t, head).unwrap();
    save_slot(&dir, "1", &part.final_state, SaveOptions::default()).unwrap();
    // Continue from the loaded mid-sequence state with the tail.
    let cont = torogao_hypnosis_core::replay::continue_replay(
        load_slot(&dir, "1").unwrap().state,
        &t,
        tail,
    )
    .unwrap();
    assert_eq!(cont.final_checksum(), full.final_checksum());
}

// ------------------------------------------------------- command stack

/// Estate command-stack standard (extra, beyond the 75): named
/// commands execute, undo restores the exact prior state, redo
/// re-applies it, and the history is inspectable.
#[test]
fn command_stack_execute_undo_redo() {
    let t = tables();
    let mut e = engine(&t);
    let s0 = state_checksum(&e.state);
    e.execute(&Command::Work, &t).unwrap();
    let s1 = state_checksum(&e.state);
    assert_ne!(s0, s1);
    assert_eq!(e.history(), &["Work".to_string()]);
    assert!(e.undo());
    assert_eq!(state_checksum(&e.state), s0);
    assert!(e.redo());
    assert_eq!(state_checksum(&e.state), s1);
}
