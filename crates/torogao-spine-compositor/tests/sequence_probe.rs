//! Behavioural probes for sequence resolution (consumer-coverage
//! flagship slice 3, 2026-12-08). Fixture: a 4.3 skeleton whose
//! region attachment carries a sequence {count 4, start 1}; the
//! animation loops with delay 0.25 then holds at index 2.

use torogao_spine_compositor::{bind_skeleton, Compositor};
use torogao_spine_pose::read_json::read_json;

const FIXTURE: &str = r##"{"animations":{"spin":{"attachments":{"default":{"gemslot":{"gem":{"sequence":[{"delay":0.25,"index":0,"mode":"loop","time":0},{"delay":0.25,"index":2,"mode":"hold","time":1.5}]}}}}}},"bones":[{"name":"root"}],"skeleton":{"fps":30,"hash":"cc-sequence","height":40,"spine":"4.3.00","width":40,"x":-20,"y":-20},"skins":[{"attachments":{"gemslot":{"gem":{"height":20,"sequence":{"count":4,"start":1},"type":"region","width":20,"x":0,"y":0}}},"name":"default"}],"slots":[{"attachment":"gem","bone":"root","name":"gemslot"}]}"##;
const MUTATED: &str = r##"{"animations": {"spin": {"attachments": {"default": {"gemslot": {"gem": {"sequence": [{"delay": 0.25, "index": 0, "mode": "loop", "time": 0}, {"delay": 0.25, "index": 2, "mode": "hold", "time": 1.5}]}}}}}}, "bones": [{"name": "root"}], "skeleton": {"fps": 30, "hash": "cc-sequence", "height": 40, "spine": "4.3.00", "width": 40, "x": -20, "y": -20}, "skins": [{"attachments": {"gemslot": {"gem": {"height": 20, "type": "region", "width": 20, "x": 0, "y": 0}}}, "name": "default"}], "slots": [{"attachment": "gem", "bone": "root", "name": "gemslot"}]}"##;

fn name_at(src: &str, t: f32) -> String {
    let skel = read_json(src).expect("fixture parses");
    let anim = skel
        .animations
        .iter()
        .find(|a| a.name == "spin")
        .unwrap()
        .clone();
    let c = Compositor::new(bind_skeleton(skel));
    let f = c.frame(&anim, "default", t);
    f.items[0].attachment.clone()
}

#[test]
fn sequence_loop_advances_frames() {
    assert_eq!(name_at(FIXTURE, 0.1), "gem1");
    assert_eq!(name_at(FIXTURE, 0.3), "gem2");
    assert_eq!(name_at(FIXTURE, 0.6), "gem3");
}

#[test]
fn sequence_hold_key_freezes_frame() {
    assert_eq!(name_at(FIXTURE, 1.6), "gem3");
    assert_eq!(name_at(FIXTURE, 2.4), "gem3");
}

#[test]
fn sequence_mutation_removes_resolution() {
    // Without the attachment's sequence block there is nothing to
    // resolve: the base attachment name stands at every time.
    assert_eq!(name_at(MUTATED, 0.3), "gem");
}
