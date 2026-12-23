//! lanhua-probe — a headless route prober over the real corpus.
//! It answers, from the interpreter itself, the questions the
//! shell's scripted proof route depends on: what the Map000 init
//! page does, what each Map000 page's run does to position/map,
//! whether the transfer common event (CE#1) can complete with the
//! destination triple set, and what candidate landing tiles look
//! like on the next maps. No corpus binary is executed; only the
//! clean-room interpreter runs.

use std::path::PathBuf;

use lanhua_data::GameData;
use lanhua_present::pages::{active_page, trigger};
use lanhua_present::tiles::{decode_tile, tile_passable};
use lanhua_runtime::{Invocation, Machine};

fn fresh(data: &GameData) -> Machine {
    let mut m = Machine::new(data.clone()).expect("machine");
    m.state.current_map = Some(0);
    m.state.player_x = 21;
    m.state.player_y = 12;
    m.state.facing = 2;
    m
}

fn stubs(m: &Machine) -> u64 {
    m.coverage.stubbed_by_code.values().sum()
}

fn pos(m: &Machine) -> String {
    format!(
        "map={:?} pos=({},{}) facing={}",
        m.state.current_map, m.state.player_x, m.state.player_y, m.state.facing
    )
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut bundle = PathBuf::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == "--bundle" {
            i += 1;
            bundle = PathBuf::from(raw.get(i).expect("--bundle value"));
        }
        i += 1;
    }
    let bytes = std::fs::read(&bundle).expect("read bundle");
    let data = GameData::from_bundle(&bytes).expect("decode bundle");

    // Leg-4 door scenario: --door MAP EV PAGE X Y runs the start
    // page on a fresh machine, places the player at (X, Y) on MAP,
    // runs the given page, and reports the resulting position/map
    // plus every stub and state error the run produced.
    if let Some(dpos) = raw.iter().position(|s| s == "--door") {
        let n: Vec<i64> = raw[dpos + 1..]
            .iter()
            .filter_map(|s| s.parse().ok())
            .collect();
        let (map_id, ev_idx, page_idx, px, py) = (n[0], n[1] as usize, n[2] as usize, n[3], n[4]);
        let mut m = fresh(&data);
        let init = m.run_map_page(0, 0, 0);
        println!(
            "DOOR-INIT start page: outcome={} steps={}",
            init.reason.name(),
            init.steps
        );
        m.state.current_map = Some(map_id);
        m.state.player_x = px;
        m.state.player_y = py;
        // The door prober models a player-invoked page run (the
        // invocation the door-call gate arms on; leg 4).
        m.invocation = Invocation::PlayerTouch;
        let before = stubs(&m);
        let out = m.run_map_page(map_id as usize, ev_idx, page_idx);
        println!(
            "DOOR Map{map_id:03} ev{ev_idx} p{page_idx} @({px},{py}): outcome={} steps={} stubs_delta={} {} sys80={} sys81={} sys82={} c2100000={} texts={}",
            out.reason.name(),
            out.steps,
            stubs(&m) - before,
            pos(&m),
            m.state.get_int(1_600_080),
            m.state.get_int(1_600_081),
            m.state.get_int(1_600_082),
            m.state.get_int(2_100_000),
            m.coverage.texts_shown,
        );
        for s in &m.coverage.stub_log {
            println!("DOOR STUB: {} code={:?} {}", s.context, s.code, s.reason);
        }
        for e in &m.coverage.state_errors {
            println!("DOOR ERR: {e:?}");
        }
        return;
    }

    // 1. The init page (Map000 event 0, page 0 — the start page;
    // its type-97 condition slot is documented in lanhua-present).
    let mut m = fresh(&data);
    let init_page = 0usize;
    let before = stubs(&m);
    let out = m.run_map_page(0, 0, init_page);
    println!(
        "INIT Map000 ev0 p{init_page}: outcome={} steps={} stubs_delta={} {} sys80={} sys81={} sys82={} texts={} choices={}",
        out.reason.name(),
        out.steps,
        stubs(&m) - before,
        pos(&m),
        m.state.get_int(1_600_080),
        m.state.get_int(1_600_081),
        m.state.get_int(1_600_082),
        m.coverage.texts_shown,
        m.coverage.choices_taken,
    );
    for s in &m.coverage.stub_log {
        println!("INIT STUB: {} code={:?} {}", s.context, s.code, s.reason);
    }
    for e in &m.coverage.state_errors {
        println!("INIT ERR: {e:?}");
    }

    // 2. Every Map000 event's active page, after the init run.
    for (ev_idx, ev) in data.maps[0].events.iter().enumerate() {
        let Some(page_idx) = active_page(ev) else {
            println!(
                "EV ev{} {} @({},{}) : no unconditional page",
                ev.id, ev.name, ev.x, ev.y
            );
            continue;
        };
        let mut m = fresh(&data);
        let _ = m.run_map_page(0, 0, init_page);
        let before = stubs(&m);
        let out = m.run_map_page(0, ev_idx, page_idx);
        println!(
            "EV ev{} {} @({},{}) p{} trig{}: outcome={} steps={} stubs_delta={} {}",
            ev.id,
            ev.name,
            ev.x,
            ev.y,
            page_idx,
            trigger(&ev.pages[page_idx]),
            out.reason.name(),
            out.steps,
            stubs(&m) - before,
            pos(&m),
        );
    }

    // 3. The transfer common with the triple set.
    let mut m = fresh(&data);
    let _ = m.run_map_page(0, 0, init_page);
    m.state.set_int(1_600_080, 1);
    m.state.set_int(1_600_081, 5);
    m.state.set_int(1_600_082, 5);
    let before = stubs(&m);
    let out = m.run_common_event(1);
    println!(
        "CE1 (triple 1,5,5): outcome={} steps={} stubs_delta={} {}",
        out.reason.name(),
        out.steps,
        stubs(&m) - before,
        pos(&m),
    );

    // 4. Landing candidates on the next maps.
    for map_idx in [1usize, 2, 3] {
        let Some(map) = data.maps.get(map_idx) else {
            continue;
        };
        let ts = data.tilesets.tilesets.get(map.tileset_id as usize);
        println!(
            "MAP{map_idx:03} {} {}x{} tileset={} layers={} events={}",
            map.name,
            map.width,
            map.height,
            map.tileset_id,
            map.layer_count,
            map.events.len()
        );
        if let (Some(tiles), Some(ts)) = (&map.tiles, ts) {
            let layer_len = (map.width * map.height) as usize;
            for (x, y) in [(5i64, 5i64), (8, 8), (10, 10), (3, 3)] {
                let mut cells = Vec::new();
                let mut pass = true;
                for layer in 0..map.layer_count as usize {
                    let id = tiles[layer * layer_len + (y * map.width + x) as usize];
                    cells.push(format!("{:?}", decode_tile(id)));
                    if !tile_passable(&ts.tile_settings, id) {
                        pass = false;
                    }
                }
                println!("  @({x},{y}) passable={pass} layers={cells:?}");
            }
        }
    }
}
