use super::*;

/// The same fixture shape fathom's PGMMV census gate uses; the
/// player's census must report the same facts (format agreement
/// across the two estate readers).
fn fixture_text() -> &'static str {
    r#"{
      "sceneList": [
        {"folder": true, "children": [
          {"name": "S1", "partList": [
            {"actionList": [{"objCommandList": [{"wait": {}}]}],
             "actionLinkList": [{"linkCondition": {"waitTime": {}}}]}
          ]}
        ]},
        {"name": "S2", "partList": []}
      ],
      "objectList": [
        {"folder": true, "children": [
          {"id": 7, "name": "O1",
           "actionList": [{"objCommandList": [
              {"switchVariableChange": {}, "children": [{"soundPlay": {}}]},
              {"wait": {}}
           ]}],
           "actionLinkList": [{"linkCondition": {"hpZero": {}}}],
           "commonActionSettingList": [{"objCommandList": [{"objectCreate": {}}]}]}
        ]}
      ],
      "animationList": [{"name": "A1"}],
      "textList": [{"name": "T1"}, {"name": "T2"}],
      "file": {"pluginList": [{"fileName": "001.js"}]},
      "playerObjectList": [{"objectId": 7}]
    }"#
}

#[test]
fn loader_fixture_matches_census_facts() {
    let proj = Project::load(fixture_text()).unwrap();
    let lines = proj.census_lines();
    let has = |s: &str| lines.iter().any(|l| l == s);
    assert!(has("leaf_scenes=2"), "{lines:?}");
    assert!(has("leaf_objects=1"), "{lines:?}");
    assert!(has("leaf_animations=1"), "{lines:?}");
    assert!(has("leaf_texts=2"), "{lines:?}");
    assert!(has("scene_parts=1"), "{lines:?}");
    assert!(has("actions=2"), "{lines:?}");
    assert!(has("links=2"), "{lines:?}");
    assert!(has("commands=5"), "{lines:?}");
    assert!(has("command wait=2"), "{lines:?}");
    assert!(has("command switchVariableChange=1"), "{lines:?}");
    assert!(has("command soundPlay=1"), "{lines:?}");
    assert!(has("command objectCreate=1"), "{lines:?}");
    assert!(has("condition waitTime=1"), "{lines:?}");
    assert!(has("condition hpZero=1"), "{lines:?}");
}

#[test]
fn loader_refuses_by_name() {
    assert!(Project::load("not json").is_err());
    assert!(Project::load("[]").is_err());
    let err = Project::load("{}").unwrap_err();
    assert!(err.contains("sceneList"), "{err}");
    let err = Project::load(r#"{"sceneList": []}"#).unwrap_err();
    assert!(err.contains("objectList"), "{err}");
}

const MINI: &str = r#"{
  "sceneList": [{"name": "S", "partList": []}],
  "objectList": [
    {"id": 1, "name": "A",
     "actionList": [
       {"name": "neutral", "objCommandList": []},
       {"name": "light", "objCommandList": [
          {"attackSetting": {"name": "light", "range": 70}},
          {"attackChange": {"value": 5}}]}
     ],
     "actionLinkList": [
       {"fromAction": 0, "toAction": 1, "linkCondition": {"inputKey": {"key": "light"}}},
       {"fromAction": 1, "toAction": 0, "linkCondition": {"waitTime": {"frames": 12}}},
       {"fromAction": 0, "toAction": 2, "linkCondition": {"hpZero": {}}}
     ]},
    {"id": 2, "name": "B",
     "actionList": [
       {"name": "neutral", "objCommandList": []},
       {"name": "light", "objCommandList": [
          {"attackSetting": {"name": "light", "range": 70}},
          {"attackChange": {"value": 5}}]}
     ],
     "actionLinkList": [
       {"fromAction": 0, "toAction": 1, "linkCondition": {"inputKey": {"key": "light"}}},
       {"fromAction": 1, "toAction": 0, "linkCondition": {"waitTime": {"frames": 12}}}
     ]}
  ],
  "animationList": [],
  "variableList": [
    {"id": 1, "name": "P1_HP", "value": 30},
    {"id": 3, "name": "P2_HP", "value": 30}
  ]
}"#;

#[test]
fn fight_script_plays_to_ko_with_save_load() {
    let proj = Project::load(MINI).unwrap();
    let fight = Fight::new(proj, 1, 1, 2, 3).unwrap();
    let save = std::env::temp_dir().join(format!("gt4-pgmmv-save-{}.json", std::process::id()));
    // Walk A right into range (200 -> 540 at 2/step = 170 steps;
    // B at 600, distance 60 <= 70), land one light (30 -> 25),
    // save, wait out the light action (waitTime 12), land another
    // (25 -> 20), load (back to 25, A mid-light at clock 3), then
    // alternate wait-out + light four more times to KO.
    let hit = "step 1 light -\nstep 2 - -\n";
    let wait_out = "step 10 - -\n";
    let script = format!(
        "step 170 right -\n{hit}assert-hp B 25\nsave {0}\nstep 12 - -\n{hit}assert-hp B 20\nload {0}\nassert-hp B 25\nstep 9 - -\nstep 1 - -\n{hit}assert-hp B 20\n{wait_out}{hit}assert-hp B 15\n{wait_out}{hit}assert-hp B 10\n{wait_out}{hit}assert-hp B 5\n{wait_out}{hit}assert-hp B 0\n",
        save.display()
    );
    let (lines, result) = run_fight_script(fight, &script);
    let _ = std::fs::remove_file(&save);
    assert!(
        result.is_ok(),
        "script failed: {result:?}\n{}",
        lines.join("\n")
    );
    assert!(lines.iter().any(|l| l.contains("[KO:")), "{:?}", lines);
    assert_eq!(lines.last().map(|s| s.as_str()), Some("SCRIPT OK"));
}

#[test]
fn baragon_pack_loads_with_census_tuning() {
    let text = std::fs::read_to_string("packs/baragon.json").unwrap();
    let proj = Project::load(&text).unwrap();
    assert_eq!(proj.facts.leaf_objects, 3);
    assert_eq!(proj.facts.leaf_scenes, 1);
    assert_eq!(proj.facts.leaf_texts, 2);
    assert_eq!(proj.vars_init.get(&1), Some(&256)); // Carol HP
    assert_eq!(proj.vars_init.get(&3), Some(&256)); // Boragon HP
    let vocab = &proj.facts.command_vocab;
    for name in [
        "attackSetting",
        "attackChange",
        "switchVariableChange",
        "objectCreate",
        "objectMove",
    ] {
        assert!(vocab.contains_key(name), "vocab missing {name}");
    }
    // Every command in the pack is one the runtime implements.
    let fight = Fight::new(proj, 1, 1, 60, 3).unwrap();
    let (_lines, result) = run_fight_script(fight, "step 3 - -\n");
    assert!(result.is_ok());
}
