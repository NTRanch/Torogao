//! Strip the mouth parameters from an instantiated puppet.
//! Rust port of `tests/fixtures/p2/fixtures/make_broken_viseme_fixture.py`.
//!
//! Produces the purpose-broken viseme fixture: the base
//! template without ParamMouthOpenY / ParamMouthForm /
//! ParamMouthX, which viseme-check must reject with
//! TG-VISEME-PARAM-MISSING.
//!
//! Usage: make-broken-viseme-fixture <in.inx> <out.inx>

use torogao_testkit::{get, pack_inp, unpack_inp};

const MOUTH: [&str; 3] = ["ParamMouthOpenY", "ParamMouthForm", "ParamMouthX"];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (src, dst) = (&args[1], &args[2]);
    let data = std::fs::read(src).expect("read in.inx");
    let (mut payload, textures, tail) = unpack_inp(&data);
    let before = torogao_testkit::arr(get(&payload, "param")).len();
    let kept: Vec<serde_json::Value> = torogao_testkit::arr(get(&payload, "param"))
        .iter()
        .filter(|p| !MOUTH.contains(&torogao_testkit::as_str(get(p, "name"))))
        .cloned()
        .collect();
    assert_eq!(
        kept.len(),
        before - 3,
        "expected exactly the 3 mouth parameters"
    );
    payload
        .as_object_mut()
        .expect("payload object")
        .insert("param".into(), serde_json::Value::Array(kept));
    std::fs::write(dst, pack_inp(&payload, &textures, &tail)).expect("write out.inx");
    println!("wrote {dst} (removed 3 mouth parameters)");
}
