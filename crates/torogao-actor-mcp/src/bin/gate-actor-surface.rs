//! gate-actor-surface: gates for the actor-machine inspection
//! surface (Owner commission 2026-12-04). Verifier: the frozen
//! fixture set in the actor-machine crate. Drives all three
//! faces — library (pinned by the crate's inspection tests
//! against the same frozen files), CLI, and MCP over the real
//! wire via actor-mcp-probe — and byte-compares them.
//!
//! Contract checks follow the estate MCP contract-testing skill:
//! declared (server.json) vs live tools/list diff, complete
//! schemas (properties present), declared-vs-detected access
//! (all tools read-only and pure), modern era only (the probe's
//! Discover handshake pins 2026-07-28; a legacy-only server fails
//! to connect).
//!
//! Rust port of gate_actor_surface.py (KC8 class-4 conversion);
//! stdout and exit status are identical to the Python original,
//! verified against captured ground truth. (One internal
//! difference: the Python gate named its per-call args files with
//! CPython's randomized `hash()`; this port uses a stable digest.
//! Those are scratch filenames in gates/, never gate output.)

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;

struct Ctx {
    fix: PathBuf,
    exp: PathBuf,
    mcp: PathBuf,
    probe: PathBuf,
    cli: PathBuf,
    dump: PathBuf,
    work: PathBuf,
    results: Vec<(String, bool)>,
}

fn sha256_hex(data: &[u8]) -> String {
    // The gate already depends on this one hash pin; use the
    // actor-machine workspace's own digest via a tiny FIPS 180-4
    // implementation kept local to this bin.
    sha256_impl::sha256_hex(data)
}

mod sha256_impl {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    pub fn sha256_hex(data: &[u8]) -> String {
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        let bitlen = (data.len() as u64) * 8;
        let mut msg = data.to_vec();
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bitlen.to_be_bytes());
        for chunk in msg.chunks(64) {
            let mut w = [0u32; 64];
            for i in 0..16 {
                w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
                (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let t1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let t2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(t1);
                d = c;
                c = b;
                b = a;
                a = t1.wrapping_add(t2);
            }
            h[0] = h[0].wrapping_add(a);
            h[1] = h[1].wrapping_add(b);
            h[2] = h[2].wrapping_add(c);
            h[3] = h[3].wrapping_add(d);
            h[4] = h[4].wrapping_add(e);
            h[5] = h[5].wrapping_add(f);
            h[6] = h[6].wrapping_add(g);
            h[7] = h[7].wrapping_add(hh);
        }
        h.iter().map(|x| format!("{x:08x}")).collect()
    }
}

/// Python `==` for parsed JSON: dicts unordered, 1 == 1.0.
fn py_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if let (Some(i), Some(j)) = (x.as_i64(), y.as_i64()) {
                i == j
            } else if let (Some(i), Some(j)) = (x.as_u64(), y.as_u64()) {
                i == j
            } else {
                x.as_f64() == y.as_f64()
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(u, v)| py_eq(u, v))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w)))
        }
        _ => a == b,
    }
}

/// Python `str()` of a parsed JSON value (dict/list repr).
fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                let x = n.as_f64().unwrap();
                if x == x.trunc() && x.abs() < 1e16 {
                    format!("{x:.1}")
                } else {
                    format!("{x}")
                }
            }
        }
        Value::String(s) => {
            let mut out = String::from("'");
            for c in s.chars() {
                match c {
                    '\'' => out.push_str("\\'"),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('\'');
            out
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(&Value::String(k.clone())), py_repr(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn first_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Order-preserving JSON value for the one place the gate prints
/// a Python `str(dict)` (insertion order is document order).
enum OValue {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<OValue>),
    Obj(Vec<(String, OValue)>),
}

impl OValue {
    fn get(&self, key: &str) -> Option<&OValue> {
        match self {
            OValue::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

impl std::ops::Index<usize> for OValue {
    type Output = OValue;
    fn index(&self, i: usize) -> &OValue {
        match self {
            OValue::Arr(items) => &items[i],
            _ => panic!("index into non-array"),
        }
    }
}

fn parse_ordered(text: &str) -> Option<OValue> {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    fn skip_ws(c: &[char], p: &mut usize) {
        while *p < c.len() && c[*p].is_whitespace() {
            *p += 1;
        }
    }
    fn parse(c: &[char], p: &mut usize) -> Option<OValue> {
        skip_ws(c, p);
        match *c.get(*p)? {
            '{' => {
                *p += 1;
                let mut pairs = Vec::new();
                skip_ws(c, p);
                if c.get(*p) == Some(&'}') {
                    *p += 1;
                    return Some(OValue::Obj(pairs));
                }
                loop {
                    let key = match parse(c, p)? {
                        OValue::Str(s) => s,
                        _ => return None,
                    };
                    skip_ws(c, p);
                    if c.get(*p) != Some(&':') {
                        return None;
                    }
                    *p += 1;
                    let val = parse(c, p)?;
                    pairs.push((key, val));
                    skip_ws(c, p);
                    match c.get(*p) {
                        Some(',') => *p += 1,
                        Some('}') => {
                            *p += 1;
                            return Some(OValue::Obj(pairs));
                        }
                        _ => return None,
                    }
                }
            }
            '[' => {
                *p += 1;
                let mut items = Vec::new();
                skip_ws(c, p);
                if c.get(*p) == Some(&']') {
                    *p += 1;
                    return Some(OValue::Arr(items));
                }
                loop {
                    items.push(parse(c, p)?);
                    skip_ws(c, p);
                    match c.get(*p) {
                        Some(',') => *p += 1,
                        Some(']') => {
                            *p += 1;
                            return Some(OValue::Arr(items));
                        }
                        _ => return None,
                    }
                }
            }
            '"' => {
                *p += 1;
                let mut s = String::new();
                loop {
                    match *c.get(*p)? {
                        '"' => {
                            *p += 1;
                            return Some(OValue::Str(s));
                        }
                        '\\' => {
                            *p += 1;
                            match *c.get(*p)? {
                                'n' => s.push('\n'),
                                't' => s.push('\t'),
                                'r' => s.push('\r'),
                                'b' => s.push('\u{08}'),
                                'f' => s.push('\u{0c}'),
                                'u' => {
                                    let hexs: String = c[*p + 1..*p + 5].iter().collect();
                                    let cp = u32::from_str_radix(&hexs, 16).ok()?;
                                    s.push(char::from_u32(cp)?);
                                    *p += 4;
                                }
                                other => s.push(other),
                            }
                            *p += 1;
                        }
                        ch => {
                            s.push(ch);
                            *p += 1;
                        }
                    }
                }
            }
            't' => {
                if text_at(c, *p, "true") {
                    *p += 4;
                    Some(OValue::Bool(true))
                } else {
                    None
                }
            }
            'f' => {
                if text_at(c, *p, "false") {
                    *p += 5;
                    Some(OValue::Bool(false))
                } else {
                    None
                }
            }
            'n' => {
                if text_at(c, *p, "null") {
                    *p += 4;
                    Some(OValue::Null)
                } else {
                    None
                }
            }
            _ => {
                let start = *p;
                while *p < c.len()
                    && (c[*p].is_ascii_digit() || matches!(c[*p], '-' | '+' | '.' | 'e' | 'E'))
                {
                    *p += 1;
                }
                if start == *p {
                    None
                } else {
                    Some(OValue::Num(c[start..*p].iter().collect()))
                }
            }
        }
    }
    fn text_at(c: &[char], p: usize, word: &str) -> bool {
        word.chars()
            .enumerate()
            .all(|(i, w)| c.get(p + i) == Some(&w))
    }
    let v = parse(&chars, &mut pos)?;
    skip_ws(&chars, &mut pos);
    if pos == chars.len() {
        Some(v)
    } else {
        None
    }
}

fn py_repr_ordered(v: &OValue) -> String {
    match v {
        OValue::Null => "None".into(),
        OValue::Bool(b) => if *b { "True" } else { "False" }.into(),
        OValue::Num(raw) => {
            if raw.chars().all(|c| c.is_ascii_digit() || c == '-') {
                raw.clone()
            } else {
                let x: f64 = raw.parse().unwrap_or(0.0);
                if x == x.trunc() && x.abs() < 1e16 {
                    format!("{x:.1}")
                } else {
                    format!("{x}")
                }
            }
        }
        OValue::Str(s) => py_repr(&Value::String(s.clone())),
        OValue::Arr(items) => {
            let parts: Vec<String> = items.iter().map(py_repr_ordered).collect();
            format!("[{}]", parts.join(", "))
        }
        OValue::Obj(pairs) => {
            let parts: Vec<String> = pairs
                .iter()
                .map(|(k, v)| {
                    format!(
                        "{}: {}",
                        py_repr(&Value::String(k.clone())),
                        py_repr_ordered(v)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

impl Ctx {
    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        println!("{}  {}  {}", if ok { "PASS" } else { "FAIL" }, name, detail);
        self.results.push((name.to_string(), ok));
    }

    fn probe(&self, args: &[String]) -> Value {
        let mut cmd_args = vec![self.mcp.display().to_string()];
        cmd_args.extend(args.iter().cloned());
        let out = Command::new(&self.probe)
            .args(&cmd_args)
            .output()
            .expect("run probe");
        if !out.status.success() {
            panic!(
                "probe {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        }
        serde_json::from_slice(&out.stdout).expect("probe output parses")
    }

    fn call(&self, tool: &str, args_obj: &Value) -> Value {
        let canonical = serde_json::to_string(args_obj).expect("serialize args");
        let mut n: u64 = 0xcbf29ce484222325;
        for b in canonical.as_bytes() {
            n ^= *b as u64;
            n = n.wrapping_mul(0x100000001b3);
        }
        let f = self.work.join(format!("args-{tool}-{}.json", n % 99999));
        std::fs::write(&f, &canonical).expect("write args file");
        self.probe(&["call".into(), tool.into(), f.display().to_string()])
    }

    fn cli(&self, args: &[String]) -> (i32, String, String) {
        let out = Command::new(&self.cli)
            .args(args)
            .output()
            .expect("run cli");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

fn text_of(result: &Value) -> String {
    result["content"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|c| c.get("type").and_then(|t| t.as_str()) == Some("text"))
                .map(|c| c.get("text").and_then(|t| t.as_str()).unwrap_or(""))
                .collect()
        })
        .unwrap_or_default()
}

fn load(p: &PathBuf) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).expect("read json")).expect("parse json")
}

fn main() {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let crates = here.parent().expect("crates dir").to_path_buf();
    let amdir = crates.join("torogao-actor-machine");
    let fix = amdir.join("fixtures");
    let exp = fix.join("expected");
    let work = here.join("gates");
    std::fs::create_dir_all(&work).expect("create gates dir");
    let mut ctx = Ctx {
        mcp: here.join("target/release/actor-mcp"),
        probe: here.join("target/release/actor-mcp-probe"),
        cli: amdir.join("target/release/actor_inspect"),
        dump: amdir.join("target/release/trace_dump"),
        fix,
        exp,
        work,
        results: Vec::new(),
    };

    let stuck = load(&ctx.fix.join("stuck.snapshot.json"));
    let midfight = load(&ctx.fix.join("midfight.snapshot.json"));
    let boss = load(&ctx.fix.join("boss.snapshot.json"));
    let req_pop = load(&ctx.fix.join("request-pop.json"));
    let req_push = load(&ctx.fix.join("request-push-engage.json"));
    let probe_hit = load(&ctx.fix.join("boss-probe.json"));

    // --- contract: declared vs live ---
    let server_text = std::fs::read_to_string(here.join("server.json")).expect("read server.json");
    let mut declared: Vec<String> = Vec::new();
    {
        let bytes = server_text.as_bytes();
        let mut i = 0;
        while i + 6 <= bytes.len() {
            if &bytes[i..i + 6] == b"actor_" {
                let mut j = i + 6;
                while j < bytes.len() && (bytes[j].is_ascii_lowercase() || bytes[j] == b'_') {
                    j += 1;
                }
                if j > i + 6 {
                    declared.push(server_text[i..j].to_string());
                }
                i = j;
            } else {
                i += 1;
            }
        }
        declared.sort();
        declared.dedup();
    }
    let tools = ctx.probe(&["list".into()]);
    let tools_arr = tools.as_array().expect("tools list").clone();
    let mut live: Vec<String> = tools_arr
        .iter()
        .map(|t| t["name"].as_str().expect("tool name").to_string())
        .collect();
    live.sort();
    let py_list = |v: &[String]| {
        py_repr(&Value::Array(
            v.iter().map(|s| Value::String(s.clone())).collect(),
        ))
    };
    ctx.check(
        "contract: live tools == server.json declaration",
        live == declared,
        &format!("live={} declared={}", py_list(&live), py_list(&declared)),
    );
    let schemas_ok = tools_arr.iter().all(|t| {
        t["inputSchema"]
            .as_object()
            .is_some_and(|o| o.contains_key("properties"))
    });
    ctx.check(
        "contract: schemas complete (properties present)",
        schemas_ok,
        "",
    );
    let access_ok = tools_arr.iter().all(|t| {
        t.get("annotations").and_then(|a| a.get("readOnlyHint")) == Some(&Value::Bool(true))
            && t.get("annotations").and_then(|a| a.get("destructiveHint"))
                == Some(&Value::Bool(false))
    });
    ctx.check(
        "contract: declared access read-only + non-destructive",
        access_ok,
        "",
    );

    // --- three-face parity against the frozen expected documents ---
    let fixp = ctx.fix.clone();
    let f = |name: &str| fixp.join(name).display().to_string();
    let cases: Vec<(String, Value, Vec<String>, String)> = vec![
        (
            "actor_pending".into(),
            json!({"snapshot": stuck}),
            vec![f("stuck.snapshot.json"), "pending".into()],
            "stuck-pending.json".into(),
        ),
        (
            "actor_evaluate".into(),
            json!({"snapshot": stuck, "request": req_pop}),
            vec![
                f("stuck.snapshot.json"),
                "evaluate".into(),
                f("request-pop.json"),
            ],
            "stuck-evaluate-pop.json".into(),
        ),
        (
            "actor_snapshot".into(),
            json!({"snapshot": midfight}),
            vec![f("midfight.snapshot.json"), "snapshot".into()],
            "midfight-snapshot.json".into(),
        ),
        (
            "actor_current".into(),
            json!({"snapshot": midfight}),
            vec![f("midfight.snapshot.json"), "current".into()],
            "midfight-current.json".into(),
        ),
        (
            "actor_history".into(),
            json!({"snapshot": midfight}),
            vec![f("midfight.snapshot.json"), "history".into()],
            "midfight-history.json".into(),
        ),
        (
            "actor_pending".into(),
            json!({"snapshot": midfight}),
            vec![f("midfight.snapshot.json"), "pending".into()],
            "midfight-pending.json".into(),
        ),
        (
            "actor_evaluate".into(),
            json!({"snapshot": midfight, "request": req_push}),
            vec![
                f("midfight.snapshot.json"),
                "evaluate".into(),
                f("request-push-engage.json"),
            ],
            "midfight-evaluate-push.json".into(),
        ),
        (
            "actor_dry_run".into(),
            json!({"snapshot": midfight, "request": req_push}),
            vec![
                f("midfight.snapshot.json"),
                "dry-run".into(),
                f("request-push-engage.json"),
            ],
            "midfight-dry-run-push.json".into(),
        ),
        (
            "actor_strategy".into(),
            json!({"snapshot": boss, "probe": probe_hit}),
            vec![
                f("boss.snapshot.json"),
                "strategy".into(),
                "--probe".into(),
                f("boss-probe.json"),
            ],
            "boss-strategy.json".into(),
        ),
    ];
    for (tool, args_obj, cli_argv, expected_name) in &cases {
        let expected = std::fs::read_to_string(ctx.exp.join(expected_name)).expect("read expected");
        let r = ctx.call(tool, args_obj);
        let mcp_text = text_of(&r);
        let (rc, c_stdout, _) = ctx.cli(cli_argv);
        let is_err = r["is_error"].as_bool().unwrap_or(false);
        ctx.check(
            &format!("parity {tool} ({expected_name}): MCP == frozen"),
            !is_err && format!("{mcp_text}\n") == expected,
            "",
        );
        ctx.check(
            &format!("parity {tool} ({expected_name}): CLI == frozen"),
            rc == 0 && c_stdout == expected,
            "",
        );
        let structured = &r["structured"];
        let parsed: Option<Value> = serde_json::from_str(&mcp_text).ok();
        ctx.check(
            &format!("parity {tool} ({expected_name}): structured == text doc"),
            !structured.is_null() && parsed.as_ref().is_some_and(|p| py_eq(p, structured)),
            "",
        );
    }

    // --- the stuck fixture, diagnosed by name through the wire ---
    let r = ctx.call("actor_pending", &json!({"snapshot": stuck}));
    let doc: Value = serde_json::from_str(&text_of(&r)).expect("parse pending doc");
    let first = &doc["pending"][0];
    // Python's detail is str(dict), which preserves the document's
    // key order; serde_json's default Map sorts keys, so the repr
    // is built from an order-preserving re-parse of the raw text.
    let ordered = parse_ordered(&text_of(&r)).expect("ordered parse");
    let first_ordered = &ordered.get("pending").expect("pending")[0];
    ctx.check(
        "stuck diagnosis via MCP: blocked_by names the guard",
        first["blocked_by"] == Value::String("history-nonempty".into())
            && first["verdict"] == Value::String("blocked".into()),
        &py_repr_ordered(first_ordered),
    );

    // --- twin-run determinism ---
    let r1 = ctx.call(
        "actor_dry_run",
        &json!({"snapshot": midfight, "request": req_push}),
    );
    let r2 = ctx.call(
        "actor_dry_run",
        &json!({"snapshot": midfight, "request": req_push}),
    );
    ctx.check(
        "twin-run: MCP dry-run twice, identical",
        text_of(&r1) == text_of(&r2),
        "",
    );
    let dry_argv = vec![
        f("midfight.snapshot.json"),
        "dry-run".into(),
        f("request-push-engage.json"),
    ];
    let (_, c1, _) = ctx.cli(&dry_argv);
    let (_, c2, _) = ctx.cli(&dry_argv);
    ctx.check("twin-run: CLI dry-run twice, identical", c1 == c2, "");

    // --- refusal parity ---
    let mut bad = midfight.clone();
    bad["current"]["name"] = Value::String("tpl-nope".into());
    let badf = ctx.work.join("bad-snapshot.json");
    std::fs::write(&badf, serde_json::to_string(&bad).expect("serialize bad")).expect("write bad");
    let r = ctx.call("actor_current", &json!({"snapshot": bad}));
    let (rc, _, c_err) = ctx.cli(&[badf.display().to_string(), "current".into()]);
    let r_text = text_of(&r);
    ctx.check(
        "refusal: MCP refuses unknown state as isError",
        r["is_error"].as_bool().unwrap_or(false)
            && r_text.contains("unknown state: 'tpl-nope' is not registered"),
        &first_chars(&r_text, 90),
    );
    ctx.check(
        "refusal: CLI refuses the same input (exit 2, same text)",
        rc == 2 && c_err.trim() == format!("actor-inspect: {r_text}"),
        &first_chars(c_err.trim(), 90),
    );

    // --- trace mode (CLI) ---
    let run_dump = || {
        let out = Command::new(&ctx.dump).output().expect("run trace_dump");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let d1 = run_dump();
    let d2 = run_dump();
    ctx.check("trace_dump: twin-run byte-identical", d1 == d2, "");
    let digest = sha256_hex(d1.as_bytes());
    ctx.check(
        "trace_dump: output == B2 record sha256 87c1ac88...",
        digest == "87c1ac8862c6fec247617a15a2c749de1d9505d229a35ebd3a191e6e6867621a",
        &digest,
    );
    let tracef = ctx.work.join("demo-trace.txt");
    std::fs::write(&tracef, &d1).expect("write trace");
    let tf = tracef.display().to_string();
    let (rc, c_out, _) = ctx.cli(&[tf.clone(), "trace".into()]);
    let expected =
        std::fs::read_to_string(ctx.exp.join("demo-trace.json")).expect("read trace doc");
    ctx.check(
        "trace mode: trace doc == frozen",
        rc == 0 && c_out == expected,
        "",
    );
    let (rc, c_out, _) = ctx.cli(&[tf.clone(), "current".into()]);
    let expected =
        std::fs::read_to_string(ctx.exp.join("demo-trace-current.json")).expect("read current doc");
    ctx.check(
        "trace mode: current doc == frozen",
        rc == 0 && c_out == expected,
        "",
    );
    let (rc, _, c_err) = ctx.cli(&[tf, "pending".into()]);
    let detail = first_chars(c_err.trim(), 90);
    ctx.check(
        "trace mode: state queries refused by name (exit 2)",
        rc == 2 && c_err.contains("requires a snapshot input"),
        &detail,
    );

    let failed = ctx.results.iter().filter(|(_, ok)| !ok).count();
    println!(
        "\n{}/{} gates pass",
        ctx.results.len() - failed,
        ctx.results.len()
    );
    std::process::exit(if failed > 0 { 1 } else { 0 });
}
