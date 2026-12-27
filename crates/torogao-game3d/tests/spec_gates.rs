//! Gate 1 (design §4): field-strict refusals by name,
//! bounds, the zero-events law at clip load, and savestate
//! round-trip byte stability.

use std::collections::BTreeMap;

use torogao_game3d::anim::parse_clip_document;
use torogao_game3d::spec::{AnimDoc, ProfileDoc, Savestate, Scene, StagingDoc, StepDo};
use torogao_game3d::world::Docs;
use torogao_game3d::{Game3dError, World};

const SCENE_HEAD: &str = r#"{"format":"game3d/1","kind":"scene","id":"room-01",
"world":{"background":[0.1,0.1,0.1],"sun":{"dir":[0,1,0],"energy":3},"fill":{"dir":[0,0,1],"energy":1}},
"pieces":[],"entities":[],"camera":{"mode":"fixed","pos":[0,2,6],"look_at":[0,1,0]}}"#;

#[test]
fn unknown_field_is_refused_by_name() {
    let doc = SCENE_HEAD.replace("\"pieces\":[]", "\"pieces\":[],\"bogus\":1");
    match Scene::parse(doc.as_bytes()) {
        Err(Game3dError::UnknownField { field, .. }) => assert_eq!(field, "bogus"),
        other => panic!("expected UnknownField, got {other:?}"),
    }
}

#[test]
fn unknown_component_is_refused_by_name() {
    let doc = SCENE_HEAD.replace(
        "\"entities\":[]",
        "\"entities\":[{\"id\":\"e\",\"parent\":null,\"transform\":{},\"components\":[{\"type\":\"jetpack\"}]}]",
    );
    match Scene::parse(doc.as_bytes()) {
        Err(Game3dError::UnknownComponent { found, .. }) => assert_eq!(found, "jetpack"),
        other => panic!("expected UnknownComponent, got {other:?}"),
    }
}

#[test]
fn missing_player_is_refused_at_load() {
    let scene = Scene::parse(SCENE_HEAD.as_bytes()).expect("scene parses");
    let docs = Docs::default();
    let skeletons = BTreeMap::new();
    match World::load(&scene, &docs, &skeletons) {
        Err(Game3dError::BadType { field, .. }) => assert_eq!(field, "player"),
        Err(e) => panic!("expected the player refusal, got {e:?}"),
        Ok(_) => panic!("expected the player refusal, got a world"),
    }
}

#[test]
fn unknown_verb_is_refused_by_name() {
    let doc = r#"{"format":"game3d/1","kind":"staging","id":"s","duration_ticks":10,
    "steps":[{"at":0,"do":"explode","target":"self"}]}"#;
    match StagingDoc::parse(doc.as_bytes()) {
        Err(Game3dError::UnknownVerb { found, .. }) => assert_eq!(found, "explode"),
        other => panic!("expected UnknownVerb, got {other:?}"),
    }
}

#[test]
fn hitstop_verb_parses_and_requires_its_ticks_field() {
    let doc = r#"{"format":"game3d/1","kind":"staging","id":"s","duration_ticks":10,
    "steps":[{"at":3,"do":"hitstop","ticks":6}]}"#;
    let parsed = StagingDoc::parse(doc.as_bytes()).expect("hitstop staging parses");
    assert_eq!(parsed.steps[0].action, StepDo::Hitstop { ticks: 6 });
    let no_ticks = r#"{"format":"game3d/1","kind":"staging","id":"s","duration_ticks":10,
    "steps":[{"at":3,"do":"hitstop"}]}"#;
    match StagingDoc::parse(no_ticks.as_bytes()) {
        Err(Game3dError::MissingField { field, .. }) => assert_eq!(field, "ticks"),
        other => panic!("expected MissingField(ticks), got {other:?}"),
    }
}

#[test]
fn unknown_conditions_are_refused_by_name() {
    let anim = r#"{"format":"game3d/1","kind":"anim","id":"a","clips":{},
    "states":[{"name":"idle","clip":"c","loop":true}],"initial":"idle",
    "transitions":[{"from":"idle","to":"idle","on":"whenever"}]}"#;
    match AnimDoc::parse(anim.as_bytes()) {
        Err(Game3dError::UnknownCondition { found, .. }) => assert_eq!(found, "whenever"),
        other => panic!("expected UnknownCondition, got {other:?}"),
    }
    let profile = r#"{"format":"game3d/1","kind":"profile","id":"p","hp":10,
    "states":[{"name":"idle","anim":"idle"}],"initial":"idle",
    "transitions":[{"from":"idle","to":"idle","on":"vibes"}]}"#;
    match ProfileDoc::parse(profile.as_bytes()) {
        Err(Game3dError::UnknownCondition { found, .. }) => assert_eq!(found, "vibes"),
        other => panic!("expected UnknownCondition, got {other:?}"),
    }
}

#[test]
fn over_bound_entities_are_refused_whole() {
    let mut entities = String::new();
    for i in 0..4097 {
        if i > 0 {
            entities.push(',');
        }
        entities.push_str(&format!(
            "{{\"id\":\"e{i}\",\"parent\":null,\"transform\":{{}},\"components\":[]}}"
        ));
    }
    let doc = SCENE_HEAD.replace("\"entities\":[]", &format!("\"entities\":[{entities}]"));
    match Scene::parse(doc.as_bytes()) {
        Err(Game3dError::OverBound { limit, found, .. }) => {
            assert_eq!(limit, 4096);
            assert_eq!(found, 4097);
        }
        other => panic!("expected OverBound, got {other:?}"),
    }
}

#[test]
fn clip_with_events_is_refused_by_name() {
    // A motion-clip-shaped document carrying an event
    // track anywhere is refused before the format parser
    // runs (the zero-events law, spec §3).
    let doc = r#"{"format":"torogao-motion-clip/1","id":"x","frames":2,"loop":false,
    "skeleton":{"def":"game3d-fixture/1","sha256":"00"},
    "groups":[{"kind":"body","tracks":[]}],"layers":[],
    "events":[{"frame":0,"name":"hit"}],
    "provenance":{"format":"torogao-take-provenance/1","groups":[]}}"#;
    match parse_clip_document("clips/x.json", doc.as_bytes()) {
        Err(Game3dError::ClipEventsForbidden { .. }) => {}
        other => panic!("expected ClipEventsForbidden, got {other:?}"),
    }
}

#[test]
fn savestate_round_trip_is_byte_stable() {
    let mut entities = BTreeMap::new();
    entities.insert(
        "hero".to_string(),
        torogao_game3d::spec::EntitySave {
            transform: torogao_game3d::Transform {
                t: [1.0, 0.0, -2.0],
                r: [0.0, 0.0, 0.0, 1.0],
                s: [1.0; 3],
            },
            anim_state: Some("idle".to_string()),
            anim_tick: 7,
            alive: true,
            active: true,
            profile_state: None,
            hp: None,
        },
    );
    let mut flags = BTreeMap::new();
    flags.insert(
        "met_grunt".to_string(),
        torogao_game3d::spec::FlagVal::Bool(true),
    );
    flags.insert(
        "notebook_1".to_string(),
        torogao_game3d::spec::FlagVal::Int(1),
    );
    let save = Savestate {
        scene: "room-01".into(),
        tick: 42,
        entities,
        flags,
        camera_mode: "follow".into(),
        hitstop_ticks: 3,
    };
    let doc = save.to_document();
    let back = Savestate::parse(doc.as_bytes()).expect("own document parses and verifies");
    assert_eq!(back, save);
    assert_eq!(
        back.to_document(),
        doc,
        "serialise → parse → serialise is byte-identical"
    );
    // A tampered document fails its own hash.
    let tampered = doc.replace("\"tick\":42", "\"tick\":43");
    match Savestate::parse(tampered.as_bytes()) {
        Err(Game3dError::SaveRefused { .. }) => {}
        other => panic!("expected SaveRefused for a tampered hash, got {other:?}"),
    }
}
