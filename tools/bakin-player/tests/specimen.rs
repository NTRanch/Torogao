//! Specimen gate: the real title, RJ01129784 v1.3 (RPG Bakin
//! 1.7.0.2), staged by the gate run via the BAKIN_RBPACK
//! environment variable (path to `data/data.rbpack`). Ignored by
//! default so a bare `cargo test` never depends on corpus data;
//! the gate runs it explicitly with `--ignored`.

use bakin_player::play;
use bakin_player::rbpack::Pack;
use bakin_player::rbr;
use std::collections::HashMap;

fn specimen() -> (Vec<u8>, Pack) {
    let path = std::env::var("BAKIN_RBPACK")
        .expect("BAKIN_RBPACK must name the staged data.rbpack for the specimen gate");
    let data = std::fs::read(&path).expect("specimen readable");
    let pack = Pack::load(&data).expect("specimen pack verifies and reconciles");
    (data, pack)
}

#[test]
#[ignore = "needs the staged specimen (BAKIN_RBPACK)"]
fn specimen_census() {
    let (data, pack) = specimen();
    assert_eq!(pack.entries.len(), 2166);
    // The entry payload path (zlib + cipher) decodes a real PNG.
    let png = pack
        .entries
        .iter()
        .find(|e| e.name.to_lowercase().ends_with(".png"))
        .expect("a png entry exists");
    let payload = pack.entry_payload(&data, png).expect("png entry decodes");
    assert_eq!(&payload[..8], b"\x89PNG\r\n\x1a\n");
    // Every .rbr in the main zip walks exactly, at romVersion 74.
    let mut files = 0;
    for member in &pack.zip_members {
        if member.name.to_lowercase().ends_with(".rbr") {
            let body = pack.zip_payload(&member.name).expect("rbr extracts");
            let (version, _) = rbr::walk(&body).expect("rbr walks");
            assert_eq!(version, 74);
            files += 1;
        }
    }
    assert_eq!(files, 60);
}

#[test]
#[ignore = "needs the staged specimen (BAKIN_RBPACK)"]
fn specimen_opening_checkpoint() {
    let (_data, pack) = specimen();
    // GameSettings: head facts and the start map.
    let gs = pack
        .zip_payload("GameSettings.rbr")
        .expect("GameSettings.rbr");
    let (version, chunks) = rbr::walk(&gs).expect("GameSettings walks");
    let mut head = None;
    let mut events = Vec::new();
    let mut scripts: HashMap<String, rbr::Script> = HashMap::new();
    for chunk in &chunks {
        let body = &gs[chunk.offset..chunk.offset + chunk.len];
        match chunk.sig {
            rbr::sig::GAME_SETTINGS => head = Some(rbr::game_head(body).expect("game head")),
            rbr::sig::EVENT => events.push(rbr::event(body).expect("event parses end-exact")),
            rbr::sig::SCRIPT => {
                let s = rbr::script(body).expect("script parses end-exact");
                scripts.insert(s.base.guid.clone(), s);
            }
            _ => {}
        }
    }
    let head = head.expect("GameSettings chunk present");
    assert_eq!(head.base.name, "夜逃");
    assert_eq!(
        head.start_map, "d63a1709-b6d9-49c3-87d8-06cbe39db9e9",
        "start map is the opening-control map"
    );
    assert_eq!(events.len(), 133);
    assert_eq!(scripts.len(), 145);

    // The start map parses and places no events of its own.
    let mut start_refs = None;
    for member in &pack.zip_members {
        if member.name.contains(&head.start_map) {
            let body = pack.zip_payload(&member.name).expect("start map extracts");
            let (v, mchunks) = rbr::walk(&body).expect("start map walks");
            for chunk in &mchunks {
                if chunk.sig == rbr::sig::MAP {
                    let payload = &body[chunk.offset..chunk.offset + chunk.len];
                    let (base, refs) = rbr::map_event_refs(payload, v).expect("map refs parse");
                    assert_eq!(base.name, "オープニング制御用");
                    start_refs = Some(refs.len());
                }
            }
        }
    }
    assert_eq!(start_refs, Some(0));

    // Every map file's event refs parse (the EventRef grammar's
    // broad evidence), and the home map exists as the transfer
    // destination of record.
    let mut maps = 0;
    for member in &pack.zip_members {
        if member.name.to_lowercase().starts_with("map/") {
            let body = pack.zip_payload(&member.name).expect("map extracts");
            let (v, mchunks) = rbr::walk(&body).expect("map walks");
            for chunk in &mchunks {
                if chunk.sig == rbr::sig::MAP {
                    let payload = &body[chunk.offset..chunk.offset + chunk.len];
                    let _ = rbr::map_event_refs(payload, v).expect("map refs parse");
                    maps += 1;
                }
            }
        }
    }
    assert_eq!(maps, 42);

    // The opening chain steps to the first MESSAGE.
    let opening = play::find_opening(&events, &scripts).expect("exactly one opening chain");
    assert_eq!(opening.event_name, "オープニング制御");
    assert_eq!(opening.sheet_name, "Start");
    assert_eq!(opening.script.trigger, rbr::trigger::AUTO_PARALLEL);
    assert_eq!(opening.script.commands.len(), 15);
    let (trace, checkpoint) = play::run(&opening, &head.start_map).expect("opening steps");
    assert_eq!(
        checkpoint,
        play::Checkpoint::InputWait {
            index: 7,
            func: rbr::func::MESSAGE
        }
    );
    assert_eq!(trace.len(), 7);
    assert_eq!(play::trace_hash(&trace), "8698984be6e4bee6");
    let _ = version;
}
