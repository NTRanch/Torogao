//! B4 string-table extraction.
//!
//! Walks the canonical model and emits one [`StringEntry`] per
//! non-empty embedded string, keyed by a stable location id that
//! names exactly where the string lives (database type/record/
//! ordinal, common event + command index, map + event + page +
//! command index, …). The from-scratch English translation of the
//! embedded surface binds to these ids mechanically.
//!
//! Empty strings are skipped: they carry no translation need, and
//! their locations are implicit in the record shapes themselves.

use lanhua_data::lang;
use lanhua_data::model::*;

pub fn extract(
    projects: &[ProjectFile],
    databases: &[Database],
    common_events: &CommonEvents,
    maps: &[MapData],
    tilesets: &TileSets,
    game_config: &GameConfig,
) -> Vec<StringEntry> {
    let mut out: Vec<StringEntry> = Vec::new();
    let mut push = |id: String, source: &str, text: &str| {
        if text.is_empty() {
            return;
        }
        let (class, ev) = lang::classify(text);
        out.push(StringEntry {
            id,
            source: source.to_string(),
            text: text.to_string(),
            lang: class,
            evidence: ev,
            en: None,
        });
    };

    for (dbi, db) in databases.iter().enumerate() {
        let dbname = DB_ORDER[dbi];
        for (t, ty) in db.types.iter().enumerate() {
            for (r, rec) in ty.records.iter().enumerate() {
                for (s, text) in rec.strings.iter().enumerate() {
                    push(format!("db:{dbname}:t{t}:r{r}:s{s}"), "db", text);
                }
            }
        }
    }

    for (dbi, proj) in projects.iter().enumerate() {
        let dbname = DB_ORDER[dbi];
        for (t, ty) in proj.types.iter().enumerate() {
            push(format!("proj:{dbname}:t{t}:name"), "proj", &ty.name);
            push(format!("proj:{dbname}:t{t}:desc"), "proj", &ty.description);
            for (f, fname) in ty.field_names.iter().enumerate() {
                push(format!("proj:{dbname}:t{t}:f{f}:name"), "proj", fname);
                if let Some(choices) = ty.string_args.get(f) {
                    for (c, choice) in choices.iter().enumerate() {
                        push(format!("proj:{dbname}:t{t}:f{f}:c{c}"), "proj", choice);
                    }
                }
            }
            for (r, rname) in ty.data_names.iter().enumerate() {
                push(format!("proj:{dbname}:t{t}:r{r}:name"), "proj", rname);
            }
        }
    }

    for ev in &common_events.events {
        let id = ev.id;
        push(format!("ce:{id}:name"), "ce", &ev.name);
        push(format!("ce:{id}:desc"), "ce", &ev.description);
        push(format!("ce:{id}:after"), "ce", &ev.string_after);
        push(format!("ce:{id}:u11"), "ce", &ev.unknown11);
        push(format!("ce:{id}:tail"), "ce", &ev.tail_extra.0);
        for (i, s) in ev.strings1.iter().enumerate() {
            push(format!("ce:{id}:s1:{i}"), "ce", s);
        }
        for (i, s) in ev.fixed_strings.iter().enumerate() {
            push(format!("ce:{id}:fs:{i}"), "ce", s);
        }
        for (a, arr) in ev.string_arrays.iter().enumerate() {
            for (i, s) in arr.iter().enumerate() {
                push(format!("ce:{id}:sa:{a}:{i}"), "ce", s);
            }
        }
        for (ci, cmd) in ev.commands.iter().enumerate() {
            for (s, text) in cmd.strings.iter().enumerate() {
                push(format!("ce:{id}:cmd:{ci}:s{s}"), "ce", text);
            }
        }
    }

    for (mi, map) in maps.iter().enumerate() {
        let label = format!("Map{mi:03}");
        push(format!("map:{label}:name"), "map", &map.name);
        for ev in &map.events {
            push(format!("map:{label}:ev{}:name", ev.id), "map", &ev.name);
            for (p, page) in ev.pages.iter().enumerate() {
                push(
                    format!("map:{label}:ev{}:pg{p}:graphic", ev.id),
                    "map",
                    &page.graphic,
                );
                for (ci, cmd) in page.commands.iter().enumerate() {
                    for (s, text) in cmd.strings.iter().enumerate() {
                        push(
                            format!("map:{label}:ev{}:pg{p}:cmd:{ci}:s{s}", ev.id),
                            "map",
                            text,
                        );
                    }
                }
            }
        }
    }

    for (i, ts) in tilesets.tilesets.iter().enumerate() {
        push(format!("tset:{i}:name"), "tset", &ts.name);
        push(format!("tset:{i}:chip"), "tset", &ts.chip_graphic);
        for (j, g) in ts.autotile_graphics.iter().enumerate() {
            push(format!("tset:{i}:auto:{j}"), "tset", g);
        }
    }

    push("game:title".to_string(), "game", &game_config.title);
    push("game:title_msg".to_string(), "game", &game_config.title_msg);
    push(
        "game:title_plus".to_string(),
        "game",
        &game_config.title_plus,
    );
    push("game:font".to_string(), "game", &game_config.font_name);
    push(
        "game:startup_msg".to_string(),
        "game",
        &game_config.startup_msg,
    );
    push(
        "game:magic_string".to_string(),
        "game",
        &game_config.magic_string,
    );
    push("game:gauge".to_string(), "game", &game_config.gauge);
    push("game:road".to_string(), "game", &game_config.road);
    push("game:string14".to_string(), "game", &game_config.string14);
    push(
        "game:default_pc_graphic".to_string(),
        "game",
        &game_config.default_pc_graphic,
    );
    for (i, f) in game_config.sub_fonts.iter().enumerate() {
        push(format!("game:subfont:{i}"), "game", f);
    }

    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}
