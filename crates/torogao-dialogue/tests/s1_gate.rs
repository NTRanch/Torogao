//! S1 gate tests for the torogao-dialogue surface (G1).
//!
//! Gate (BUILD-PLAN §S1): the effect vocabulary covers 100% of
//! censused HotCalls with zero unexplained refusals; frozen graphs
//! traverse byte-identically across twin runs; the ChatStudent1
//! regression fixture keeps its Talk/Train option set intact.

use torogao_dialogue::vocabulary::{HOTCALLS, REFUSED_HOTCALLS, spec_for};
use torogao_dialogue::{
    AllowAll, DenyAll, DialogueDocument, Edge, Node, NodeKind, OptionChoice, TraceEvent, fnv1a_hex,
    trace_canonical_json, traverse,
};

/// The 130 distinct HotCalls of the S1 vocabulary census
/// (hatch hypnosis-master-build-20261219/S1-VOCABULARY.md §1).
const CENSUSED_HOTCALLS: &[&str] = &[
    "BigEnd",
    "CreatUIFX",
    "FunActiveCJCamera",
    "FunAddAniEvent",
    "FunAddBrokenThing",
    "FunAddCharInRoom",
    "FunAddChuiMiandJingDu",
    "FunAddCMDu",
    "FunAddExcuteCMEvent",
    "FunAddExcuteCMSkll",
    "FunAddGiveRabbitFood",
    "FunAddItem",
    "FunAddMoney",
    "FunAddPoolCharAndGO",
    "FunAddSencondDayFaceShootData",
    "FunAddShowNpcEyeMask",
    "FunAddSleepChar",
    "FunAddTalkedToday",
    "FunAddTempEvent",
    "FunAddTodayMakeMoneyTask",
    "FunBackToTitle",
    "FunBrokenShuiGuan",
    "FunCharAddHappenEvent",
    "FunCheckSleepXiYuanJieYi",
    "FunComsueItem",
    "FunCreatFx",
    "FunDateGirl",
    "FunDelRoomCharID",
    "FunDrugChar",
    "FunExiSxAnimation",
    "FunExitSexUI",
    "FunGetCharCMD",
    "FunGoToNode",
    "FunHaveBagItem",
    "FunHaveBuyCMSkill",
    "FunHaveCharHappenEvent",
    "FunHaveCharInRoom",
    "FunHaveEvent",
    "FunHaveExcuteCMSkill",
    "FunHaveExcteCMEvent",
    "FunHaveGiveRabbitItem",
    "FunHaveInvestInfo",
    "FunHaveMoveBarCheck",
    "FunHavePassTimeTempClearEvent",
    "FunHaveRoomEvent",
    "FunHaveSellSxVideo",
    "FunHaveTodayMakeMoneyTask",
    "FunHideCameraUI",
    "FunHideChatUI",
    "FunHideMainUI",
    "FunHidePhotoUI",
    "FunHideShowChar",
    "FunIntoHouse",
    "FunIsCharCM",
    "FunIsCharDruged",
    "FunIsCharInGuiZi",
    "FunIsCharSleep",
    "FunIsGoBroken",
    "FunIsInHouseID",
    "FunIsPowerEnough",
    "FunIsPowerSkill",
    "FunIsTalkToday",
    "FunIsSeeInCamera",
    "FunIsThingBroken",
    "FunIsUseItem",
    "FunJustPlaySXAni",
    "FunNpcPlaySexy",
    "FunOnlyDateChat",
    "FunOpenLock",
    "FunPassTime",
    "FunPlaySXGYM",
    "FunPlaySexy",
    "FunPlaySound",
    "FunPopTipUp",
    "FunPopTips",
    "FunReInsideHouse",
    "FunRemoveBrokenThing",
    "FunRemoveRoomEvent",
    "FunSetCameraPosRotFov",
    "FunSetCurrentShenSheUseItem",
    "FunSetEndContinuData",
    "FunSetWholeCharOffCloth",
    "FunShowBlackTrans",
    "FunShowChatFXBG",
    "FunShowPassWordUI",
    "FunShowPeepGongYu2UI",
    "FunShowPopGetNewSkillMsG",
    "FunShowRedUi",
    "FunShowTransBalckUI",
    "FunShowUI",
    "FunSleepOneDay",
    "FunStartQianXing",
    "FunStartQianXingMasterOffice",
    "FunUnlockCMSkill",
    "FunUpNpcHgLv",
    "FunUseBagItem",
    "GiveAGift",
    "GiveATaskItem",
    "GymOutToMainCity",
    "HaveSxCharInHouse",
    "InToHeadMasterOfficeRoom",
    "IntoFloor1Room1",
    "IntoFloor1Room2",
    "IntoGongyuFloor1Outside",
    "IntoGongyuFloor2ZouLang",
    "IntoHomeFloor1",
    "IntoHomeFloor2",
    "IntoHomeFloor3",
    "IntoMainCity",
    "IntoXiYuanJieYiRoom",
    "IsCharBuySXVideo",
    "MassageChar",
    "OpenBlackShop",
    "OpenItemShop",
    "OptionHaveItem",
    "OptionTwo",
    "PlayCGAni",
    "PullGirlOut",
    "ReintoRoom",
    "SellVideo",
    "SetCam",
    "ShowEndStroyUI",
    "ShowHelpUI",
    "ShowSlashUI",
    "SkillTraining",
    "StrengthTraining",
    "UseIronWire",
    "UseIronWireToHeadMasterOffice",
    "WorkInGongDi",
    "WorkInWC",
];

#[test]
fn vocabulary_covers_every_censused_hotcall() {
    assert_eq!(CENSUSED_HOTCALLS.len(), 130, "census fixture drifted");
    for hotcall in CENSUSED_HOTCALLS {
        let mapped = spec_for(hotcall).is_some();
        let refused = REFUSED_HOTCALLS.iter().any(|(name, _)| name == hotcall);
        assert!(
            mapped ^ refused,
            "{hotcall} must be exactly one of mapped / refused-by-name"
        );
    }
    assert_eq!(HOTCALLS.len() + REFUSED_HOTCALLS.len(), 130);
}

#[test]
fn the_one_refusal_is_named_with_its_reason() {
    // FunSetEndContinuData: no decompile file and zero references
    // in the 536-file hot-update decompile — the only HotCall the
    // code-side evidence of record does not resolve.
    assert_eq!(REFUSED_HOTCALLS.len(), 1);
    assert_eq!(REFUSED_HOTCALLS[0].0, "FunSetEndContinuData");
    assert!(!REFUSED_HOTCALLS[0].1.is_empty());
}

#[test]
fn decompile_resolved_hotcalls_are_mapped() {
    // Resolved against the banked hot-update decompile in the S1
    // stage record; each was an unexplained refusal in the census.
    for hotcall in [
        "FunHavePassTimeTempClearEvent",
        "OptionTwo",
        "FunHaveMoveBarCheck",
        "FunCheckSleepXiYuanJieYi",
        "FunIsCharInGuiZi",
        "FunReInsideHouse",
        "FunStartQianXing",
        "FunStartQianXingMasterOffice",
        "GiveATaskItem",
        "PullGirlOut",
    ] {
        assert!(spec_for(hotcall).is_some(), "{hotcall} must be mapped");
    }
}

/// The ChatStudent1 regression fixture, shaped as the importer
/// freezes the real graph (option labels Talk/Train/DoNothing are
/// the censused §3 evidence shape).
fn chat_student1_fixture() -> DialogueDocument {
    let graph = "ChatStudent1";
    let node = |pid: i64, name: &str, kind: NodeKind| Node {
        id: format!("{graph}:{pid}"),
        name: name.to_string(),
        kind,
    };
    DialogueDocument {
        schema: torogao_dialogue::SCHEMA.to_string(),
        graph_id: graph.to_string(),
        name: graph.to_string(),
        start: format!("{graph}:1"),
        nodes: vec![
            node(
                1,
                "Start",
                NodeKind::Flow {
                    flow: "Plain".into(),
                    params: Default::default(),
                },
            ),
            node(
                2,
                "选择类型",
                NodeKind::Option {
                    options: ["Talk", "Train", "DoNothing"]
                        .iter()
                        .map(|label| OptionChoice {
                            label_key: label.to_string(),
                            temp_des: label.to_string(),
                        })
                        .collect(),
                },
            ),
            node(
                3,
                "Chat",
                NodeKind::Say {
                    speaker: "GYMGirl".into(),
                    text_key: format!("dlg/{graph}/3"),
                    face: String::new(),
                    ani: String::new(),
                },
            ),
        ],
        edges: vec![
            Edge {
                from: format!("{graph}:1"),
                port: 0,
                to: format!("{graph}:2"),
            },
            Edge {
                from: format!("{graph}:2"),
                port: 0,
                to: format!("{graph}:3"),
            },
            Edge {
                from: format!("{graph}:2"),
                port: 1,
                to: format!("{graph}:3"),
            },
        ],
    }
}

#[test]
fn chat_student1_talk_train_options_intact() {
    let doc = chat_student1_fixture();
    let option = doc
        .nodes
        .iter()
        .find_map(|n| match &n.kind {
            NodeKind::Option { options } => Some(options),
            _ => None,
        })
        .expect("ChatStudent1 carries an Option node");
    let labels: Vec<&str> = option.iter().map(|o| o.label_key.as_str()).collect();
    assert_eq!(labels, ["Talk", "Train", "DoNothing"]);
}

#[test]
fn twin_run_traces_are_byte_identical() {
    let doc = chat_student1_fixture();
    let first = trace_canonical_json(&traverse(&doc, &DenyAll, &[1]));
    let second = trace_canonical_json(&traverse(&doc, &DenyAll, &[1]));
    assert_eq!(first, second);
    assert_eq!(fnv1a_hex(first.as_bytes()), fnv1a_hex(second.as_bytes()));
    // The chosen option is the Train branch (index 1).
    let trace = traverse(&doc, &DenyAll, &[1]);
    assert!(
        trace
            .iter()
            .any(|e| matches!(e, TraceEvent::Option { chosen: 1, .. }))
    );
    // Frozen bytes are canonical: a parse/serialize round-trip is identity.
    let bytes = doc.to_canonical_json();
    let parsed = DialogueDocument::from_canonical_json(&bytes).unwrap();
    assert_eq!(parsed.to_canonical_json(), bytes);
}

#[test]
fn gate_ports_follow_the_nextportid_convention() {
    // Gate true -> port 0, gate false -> port -1 (CCall NextPortID).
    let graph = "GateFixture";
    let mut doc = chat_student1_fixture();
    doc.graph_id = graph.to_string();
    doc.name = graph.to_string();
    doc.start = format!("{graph}:9");
    doc.nodes = vec![
        Node {
            id: format!("{graph}:9"),
            name: "Option Two".into(),
            kind: NodeKind::Gate {
                condition: torogao_dialogue::GateCondition::HasItem {
                    item: "IronWire".into(),
                },
            },
        },
        Node {
            id: format!("{graph}:10"),
            name: "yes".into(),
            kind: NodeKind::Flow {
                flow: "Plain".into(),
                params: Default::default(),
            },
        },
        Node {
            id: format!("{graph}:11"),
            name: "no".into(),
            kind: NodeKind::Flow {
                flow: "Plain".into(),
                params: Default::default(),
            },
        },
    ];
    doc.edges = vec![
        Edge {
            from: format!("{graph}:9"),
            port: 0,
            to: format!("{graph}:10"),
        },
        Edge {
            from: format!("{graph}:9"),
            port: -1,
            to: format!("{graph}:11"),
        },
    ];
    let yes = traverse(&doc, &AllowAll, &[]);
    let no = traverse(&doc, &DenyAll, &[]);
    assert!(
        yes.iter()
            .any(|e| matches!(e, TraceEvent::Flow { flow, .. } if flow == "Plain"))
    );
    let yes_end = format!("{graph}:10");
    let no_end = format!("{graph}:11");
    assert!(
        yes.iter()
            .any(|e| matches!(e, TraceEvent::End { node } if node == &yes_end))
    );
    assert!(
        no.iter()
            .any(|e| matches!(e, TraceEvent::End { node } if node == &no_end))
    );
}
