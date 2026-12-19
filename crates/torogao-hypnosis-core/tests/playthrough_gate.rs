//! S4 playthrough gate (the deferred leg): each CM heroine
//! scripted full playthrough reaches the day-30 BigEndTalk end
//! through the CM route, deterministically (twin-run identical).

use std::collections::BTreeMap;
use std::path::PathBuf;

use torogao_hypnosis_core::cm::{END_GRAPH, Tables};
use torogao_hypnosis_core::playthrough::{ROUTES, run_route};

fn tables() -> Tables {
    let conf = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../torogao-hypnosis/data/conf");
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
        let path = conf.join(format!("{name}.json"));
        texts.insert(
            name.to_string(),
            std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display())),
        );
    }
    Tables::from_texts(&texts).expect("tables parse")
}

#[test]
fn all_three_cm_routes_reach_big_end_talk_at_day_30() {
    let t = tables();
    assert_eq!(t.defaults.big_end_chat, END_GRAPH);
    for route in ROUTES {
        let out = run_route(&t, route).unwrap_or_else(|e| panic!("route {route}: {e}"));
        assert_eq!(out.days, 30, "route {route}");
        assert_eq!(out.end_graph, END_GRAPH, "route {route}");
        assert!(out.cmdu >= out.threshold, "route {route}");
        let twin = run_route(&t, route).expect("twin run");
        assert_eq!(out, twin, "route {route} twin-run diverged");
    }
}
