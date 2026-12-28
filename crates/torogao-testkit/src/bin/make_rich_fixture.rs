//! Produce the P2 copy of the rich P1 fixture.
//! Rust port of `tests/fixtures/p2/fixtures/make_rich_fixture.py`.
//!
//! Copies the fixture and corrects the sine automation
//! binding's "param" from the parameter's numeric uuid to its
//! name, where an older copy still carries the uuid form (a
//! no-op safeguard on current copies).
//!
//! Usage: make-rich-fixture [src.inx] [dst.inx]
//! Defaults mirror the Python: src is
//! ~/workspace/torogao-p15-20261026/fixtures/rich.inx. The
//! Python wrote dst beside its own script
//! (tests/fixtures/p2/fixtures/rich.inx); a compiled binary has
//! no script directory, so dst defaults to ./rich.inx and the
//! repo path is passed explicitly by callers that need it.

use torogao_testkit::{get, pack_inp, unpack_inp};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let home = std::env::var("HOME").expect("HOME");
    let src = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| format!("{home}/workspace/torogao-p15-20261026/fixtures/rich.inx"));
    let dst = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "rich.inx".to_string());
    let data = std::fs::read(&src).expect("read src.inx");
    let (mut payload, textures, tail) = unpack_inp(&data);
    let names: std::collections::HashMap<i64, String> =
        torogao_testkit::arr(get(&payload, "param"))
            .iter()
            .map(|p| {
                (
                    get(p, "uuid").as_i64().expect("param uuid"),
                    torogao_testkit::as_str(get(p, "name")).to_string(),
                )
            })
            .collect();
    if let Some(autos) = payload.get_mut("automation").and_then(|a| a.as_array_mut()) {
        for auto in autos {
            if let Some(bindings) = auto.get_mut("bindings").and_then(|b| b.as_array_mut()) {
                for binding in bindings {
                    let replace = match binding.get("param") {
                        Some(serde_json::Value::Number(n)) => n
                            .as_i64()
                            .and_then(|i| names.get(&i))
                            .map(|name| serde_json::Value::String(name.clone())),
                        _ => None,
                    };
                    if let Some(v) = replace {
                        binding
                            .as_object_mut()
                            .expect("binding object")
                            .insert("param".into(), v);
                    }
                }
            }
        }
    }
    std::fs::write(&dst, pack_inp(&payload, &textures, &tail)).expect("write dst.inx");
    println!("wrote {dst}");
}
