//! T7 tranche-3 gates for the wave/1 MCP surface (wave-mcp, B3 seat).
//! Rust port of conformance/gate_wave_mcp_surface.py; verdicts
//! and printed output are identical to the Python original on
//! the ground-truth runs (seat gt/, including a fake-probe wire
//! scaffold). The checks themselves are unchanged — Part B's
//! tools/list shape, schema-completeness and read-only
//! annotation checks are the Tiger Style MCP surface contract
//! exactly as the Python gate stated them, no more and no less.
//!
//! Part A re-runs the tranche-2 conformance pack's 12 checks
//! (gate_wave_surface.py) THROUGH THE WIRE, via wave-mcp-probe
//! (a real rmcp client; the SDK performs the modern Discover
//! handshake). Every wire result is also compared against the
//! wave1 CLI's result on the same input — a divergence between
//! the faces is a defect, not a variance.
//!
//! Part B is the wire/contract set: tools/list shape and schema
//! completeness (SERVERS.md Completeness dimension), the
//! server's structured hashes verified against SHA-256,
//! twin-run determinism on validate, and the planted controls
//! of this tranche: a seed-pin flip and a composition tamper
//! (both must change the census — the wire transmits the
//! caller's document, never canned output), a non-canonical
//! document (roundtrip verdict as data), an oversized document
//! (the input bound), and the dispatch controls (missing
//! argument, unknown tool).
//!
//! Paths mirror the Python original's __file__ derivation: the
//! seat is this binary's crate root
//! (<seat>/target/release/gate-wave-mcp-surface), the MCP seat
//! is its sibling b3-wave-mcp under the crates directory. The
//! wave crate is zero-dependency, so JSON and SHA-256 are
//! implemented locally below (std only).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output};

fn fatal(msg: String) -> ! {
    eprintln!("gate-wave-mcp-surface: {msg}");
    std::process::exit(1);
}

fn trunc(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

struct Gate {
    mcp: PathBuf,
    probe_bin: PathBuf,
    cli: PathBuf,
    fix: PathBuf,
    conf: PathBuf,
    work: PathBuf,
    results: Vec<bool>,
}

impl Gate {
    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        self.results.push(ok);
        println!("{}  {}  {}", if ok { "PASS" } else { "FAIL" }, name, detail);
    }

    fn read(&self, path: &PathBuf) -> String {
        std::fs::read_to_string(path)
            .unwrap_or_else(|e| fatal(format!("read {}: {e}", path.display())))
    }

    fn write(&self, path: &PathBuf, text: &str) {
        std::fs::write(path, text)
            .unwrap_or_else(|e| fatal(format!("write {}: {e}", path.display())));
    }

    fn probe_raw(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(&self.probe_bin);
        cmd.arg(&self.mcp).args(args);
        cmd.output()
            .unwrap_or_else(|e| fatal(format!("probe {args:?}: {e}")))
    }

    fn probe(&self, args: &[&str]) -> Json {
        let r = self.probe_raw(args);
        if r.status.code() != Some(0) {
            fatal(format!(
                "probe {args:?} failed: {}",
                String::from_utf8_lossy(&r.stderr)
            ));
        }
        let text = String::from_utf8_lossy(&r.stdout).into_owned();
        JsonParser::parse(&text).unwrap_or_else(|e| fatal(format!("probe {args:?} bad JSON: {e}")))
    }

    fn call(&self, tool: &str, document: &str) -> Json {
        let f = self.work.join(format!("args-{tool}.json"));
        self.write(&f, &format!("{{\"document\": {}}}", json_escape(document)));
        self.probe(&["call", tool, f.to_str().unwrap()])
    }

    fn call_path(&self, tool: &str, path: &Path) -> Json {
        self.probe(&["call", tool, path.to_str().unwrap()])
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(&self.cli)
            .args(args)
            .output()
            .unwrap_or_else(|e| fatal(format!("cli {args:?}: {e}")))
    }

    fn cli_census(&self, fixture: &str) -> String {
        let path = self.fix.join(fixture);
        let r = self.cli(&["census", path.to_str().unwrap()]);
        if r.status.code() != Some(0) {
            fatal(format!(
                "CLI census {fixture}: {}",
                String::from_utf8_lossy(&r.stderr)
            ));
        }
        String::from_utf8_lossy(&r.stdout).into_owned()
    }

    fn wire_census(&self, fixture: &str) -> Json {
        let doc = self.read(&self.fix.join(fixture));
        let r = self.call("encounter_wave_census", &doc);
        if r.is_error() {
            fatal(format!("wire census {fixture}: {}", text_of(&r)));
        }
        r
    }

    fn planted(&self, name: &str, fixture: &str, old: &str, new: &str) -> PathBuf {
        let text = self.read(&self.fix.join(fixture));
        if !text.contains(old) {
            fatal(format!("plant anchor missing in {fixture}: {old:?}"));
        }
        let bad = self.work.join(name);
        self.write(&bad, &text.replace(old, new));
        bad
    }
}

fn text_of(result: &Json) -> String {
    let mut out = String::new();
    if let Some(content) = result.get("content").and_then(Json::as_arr) {
        for c in content {
            if c.get("type").and_then(Json::as_str) == Some("text") {
                if let Some(t) = c.get("text").and_then(Json::as_str) {
                    out.push_str(t);
                }
            }
        }
    }
    out
}

fn structured<'a>(result: &'a Json, key: &str) -> Option<&'a Json> {
    result.get("structured").and_then(|s| s.get(key))
}

fn wave_section_spawns(trace: &str, wave_no: u32) -> i64 {
    let lines: Vec<&str> = trace.split('\n').collect();
    let needle = format!("wave {wave_no}");
    let Some(start) = lines.iter().position(|l| *l == needle) else {
        return -1;
    };
    let mut n = 0;
    for line in &lines[start + 1..] {
        if line.starts_with("wave ") {
            break;
        }
        if line.starts_with("spawn ") {
            n += 1;
        }
    }
    n
}

fn spawn_lines(t: &str) -> usize {
    t.split('\n').filter(|l| l.starts_with("spawn ")).count()
}

fn main() -> ExitCode {
    let exe = std::env::current_exe().unwrap_or_else(|e| fatal(format!("current_exe: {e}")));
    let seat = exe
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .unwrap_or_else(|| fatal("cannot derive seat from exe path".into()))
        .to_path_buf();
    let builds = seat
        .parent()
        .unwrap_or_else(|| fatal("seat has no parent".into()))
        .to_path_buf();
    let mcp_seat = builds.join("b3-wave-mcp");
    let work = mcp_seat.join("gates");
    // Python: WORK.mkdir(exist_ok=True) — no parents; a missing
    // b3-wave-mcp seat is a hard failure before any check runs.
    if let Err(e) = std::fs::create_dir(&work) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            fatal(format!("mkdir {}: {e}", work.display()));
        }
    }
    let mut g = Gate {
        mcp: mcp_seat.join("target").join("release").join("wave-mcp"),
        probe_bin: mcp_seat
            .join("target")
            .join("release")
            .join("wave-mcp-probe"),
        cli: seat.join("target").join("release").join("wave1"),
        fix: seat.join("fixtures"),
        conf: seat.join("conformance"),
        work,
        results: Vec::new(),
    };
    let fixtures = [
        "waves.wave",
        "fielded.wave",
        "survival.wave",
        "boss-first.wave",
    ];

    // ========================================================
    // Part A — the tranche-2 conformance pack, through the wire
    // ========================================================

    // A1. golden roundtrip byte-identical x4 (roundtrip tool)
    let mut ok = true;
    for f in fixtures {
        let doc = g.read(&g.fix.join(f));
        let r = g.call("encounter_wave_roundtrip", &doc);
        ok = ok
            && !r.is_error()
            && structured(&r, "byte_identical").and_then(Json::as_bool) == Some(true)
            && text_of(&r) == doc;
    }
    g.check(
        "A1 golden roundtrip byte-identical x4 (wire roundtrip)",
        ok,
        "",
    );

    // A2. census twin-run x4 + frozen anchors + CLI byte-equality
    let mut ok = true;
    for f in fixtures {
        let a = text_of(&g.wire_census(f));
        let b = text_of(&g.wire_census(f));
        let expected = g.read(
            &g.conf
                .join("expected")
                .join(f.replace(".wave", ".census.txt")),
        );
        let cli = g.cli_census(f);
        ok = ok && a == b && b == expected && expected == cli;
    }
    g.check(
        "A2 census twin-run x4 + frozen anchors + wire==CLI bytes",
        ok,
        "",
    );

    // A3. simulation shape (waves)
    let t = text_of(&g.wire_census("waves.wave"));
    let ok = t.contains("blockers close")
        && t.contains("wave 1 spawn 2")
        && t.contains("wave 2 spawn 2 boss=true")
        && t.contains("gates open after wave 2")
        && spawn_lines(&t) == 4;
    g.check("A3 simulation shape (waves)", ok, "");

    // A4. fielded enemies are the first wave
    let t = text_of(&g.wire_census("fielded.wave"));
    let spawns = wave_section_spawns(&t, 1);
    let ok = spawns == 3 && t.contains("gates open after wave 1");
    g.check(
        "A4 fielded enemies are the first wave",
        ok,
        &format!("wave-1 spawns={spawns}"),
    );

    // A5. survival cycles to max-wave
    let t = text_of(&g.wire_census("survival.wave"));
    let ok = t.contains("wave 4 spawn 2 boss=true")
        && t.contains("gates open after wave 4")
        && spawn_lines(&t) == 8;
    g.check("A5 survival cycles to max-wave", ok, "");

    // A6. boss-first variant accepted
    let doc = g.read(&g.fix.join("boss-first.wave"));
    let r = g.call("encounter_wave_validate", &doc);
    let t = text_of(&g.wire_census("boss-first.wave"));
    let detail = trunc(&text_of(&r), 60);
    let ok = !r.is_error() && t.contains("wave 1 spawn 2 boss=true");
    g.check("A6 boss-first variant accepted", ok, &detail);

    // A7-A11. the B3 planted controls, refused by name through
    // the wire, with refusal text identical to the CLI's stderr
    let cases: [(&str, &str, &str, &str, &[&str]); 5] = [
        (
            "planted-unknown-role.wave",
            "waves.wave",
            "comp sentry brute 1",
            "comp sentry wizard 1",
            &["wizard"],
        ),
        (
            "planted-boss-survival.wave",
            "survival.wave",
            "default-wave boss=false",
            "default-wave boss=true",
            &["boss", "survival"],
        ),
        (
            "planted-boss-plain.wave",
            "waves.wave",
            "default-wave boss=false",
            "default-wave boss=true",
            &["non-final"],
        ),
        (
            "planted-undefined-flag.wave",
            "waves.wave",
            "gate mission-flag arena-cleared set",
            "gate mission-flag never-declared set",
            &["never-declared"],
        ),
        (
            "planted-set-flag.wave",
            "waves.wave",
            "set-flag arena-cleared",
            "set-flag ghost-flag",
            &["ghost-flag"],
        ),
    ];
    for (name, fixture, old, new, needles) in cases {
        let bad = g.planted(name, fixture, old, new);
        if name == "planted-boss-survival.wave" || name == "planted-boss-plain.wave" {
            let text = g.read(&bad);
            g.write(
                &bad,
                &text.replace("wave boss=true first=false", "wave boss=false first=false"),
            );
        }
        let doc = g.read(&bad);
        let r = g.call("encounter_wave_validate", &doc);
        let cli_r = g.cli(&["check", bad.to_str().unwrap()]);
        let text = text_of(&r);
        let cli_err = String::from_utf8_lossy(&cli_r.stderr).into_owned();
        let ok = r.is_error()
            && needles.iter().all(|n| text.contains(n))
            && cli_r.status.code() != Some(0)
            && text == cli_err.trim();
        let detail = trunc(&text, 110);
        g.check(
            &format!("A planted control refused by name ({name})"),
            ok,
            &detail,
        );
    }

    // A12. garbled wave refused at parse, through the wire
    let garbled = g.work.join("planted-garbled.wave");
    g.write(&garbled, "name broken\nseed only \\\nwave boss=maybe\n");
    let doc = g.read(&garbled);
    let r = g.call("encounter_wave_validate", &doc);
    let cli_r = g.cli(&["check", garbled.to_str().unwrap()]);
    let text = text_of(&r);
    let cli_err = String::from_utf8_lossy(&cli_r.stderr).into_owned();
    let ok = r.is_error() && text.contains("parse:") && text == cli_err.trim();
    let detail = trunc(&text, 110);
    g.check(
        "A12 planted garbled wave refused at parse (wire)",
        ok,
        &detail,
    );

    // ========================================================
    // Part B — wire / contract checks
    // ========================================================

    // B1. tools/list: exactly the 3 tools, complete schemas, read-only
    let tools = g.probe(&["list"]);
    let tools_arr = tools
        .as_arr()
        .unwrap_or_else(|| fatal("tools/list did not return an array".into()))
        .to_vec();
    let mut names: Vec<String> = tools_arr
        .iter()
        .filter_map(|t| t.get("name").and_then(Json::as_str).map(str::to_string))
        .collect();
    names.sort();
    let ok = names
        == [
            "encounter_wave_census",
            "encounter_wave_roundtrip",
            "encounter_wave_validate",
        ];
    let names_repr = format!(
        "[{}]",
        names
            .iter()
            .map(|n| format!("'{n}'"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    g.check("B1 tools/list names", ok, &names_repr);
    let ok = tools_arr.iter().all(|t| {
        t.get("inputSchema")
            .and_then(|s| s.get("properties"))
            .is_some()
    }) && tools_arr.iter().all(|t| {
        t.get("annotations")
            .and_then(|a| a.get("readOnlyHint"))
            .and_then(Json::as_bool)
            == Some(true)
    });
    g.check(
        "B1 tools/list schemas complete + read-only annotations",
        ok,
        "properties key in every inputSchema; readOnlyHint true on all",
    );

    // B2. validate golden x4: verdict + name agree with the CLI face
    let mut ok = true;
    for f in fixtures {
        let doc = g.read(&g.fix.join(f));
        let r = g.call("encounter_wave_validate", &doc);
        let path = g.fix.join(f);
        let cli_r = g.cli(&["check", path.to_str().unwrap()]);
        let name = structured(&r, "name").and_then(Json::as_str).unwrap_or("");
        ok = ok
            && !r.is_error()
            && structured(&r, "valid").and_then(Json::as_bool) == Some(true)
            && String::from_utf8_lossy(&cli_r.stdout).trim() == format!("ok {name}");
    }
    g.check(
        "B2 validate golden x4 (wire verdict == CLI 'ok <name>')",
        ok,
        "",
    );

    // B3. structured hashes verified against SHA-256
    let mut ok = true;
    for f in fixtures {
        let rc = g.wire_census(f);
        let doc = g.read(&g.fix.join(f));
        let rr = g.call("encounter_wave_roundtrip", &doc);
        ok = ok
            && structured(&rc, "census_sha256").and_then(Json::as_str)
                == Some(sha256_hex(text_of(&rc).as_bytes()).as_str())
            && structured(&rr, "canonical_sha256").and_then(Json::as_str)
                == Some(sha256_hex(text_of(&rr).as_bytes()).as_str());
    }
    g.check(
        "B3 structured sha256 fields == hashlib of the wire text x4",
        ok,
        "",
    );

    // B4. twin-run determinism on validate (identical result documents)
    let doc = g.read(&g.fix.join("waves.wave"));
    let r1 = g.call("encounter_wave_validate", &doc);
    let r2 = g.call("encounter_wave_validate", &doc);
    let ok = r1.get("content") == r2.get("content") && r1.get("structured") == r2.get("structured");
    g.check("B4 validate twin-run determinism", ok, "");

    // B5. seed-pin control: flipping the record's seed value must
    // change the census through the wire (the pin is live)
    let base = g.read(&g.fix.join("waves.wave"));
    let flipped = base.replace("seed gate-seed 4242", "seed gate-seed 4243");
    if flipped == base {
        fatal("seed-pin anchor missing in waves.wave".into());
    }
    let r = g.call("encounter_wave_census", &flipped);
    let anchor = g.read(&g.conf.join("expected").join("waves.census.txt"));
    let cli = g.cli_census("waves.wave");
    let ok = !r.is_error() && text_of(&r) != anchor && text_of(&r) != cli;
    g.check("B5 seed-pin control (seed flip changes the census)", ok, "");

    // B6. tamper control: a composition count flip must change the census
    let tampered = base.replace("comp sentry guard 2", "comp sentry guard 3");
    if tampered == base {
        fatal("tamper anchor missing in waves.wave".into());
    }
    let r = g.call("encounter_wave_census", &tampered);
    let ok = !r.is_error() && text_of(&r) != anchor && spawn_lines(&text_of(&r)) == 5;
    g.check(
        "B6 tamper control (comp count flip changes the census)",
        ok,
        "",
    );

    // B7. non-canonical control: a trailing-space line parses and
    // validates, roundtrip reports byte_identical=false with the
    // golden canonical text; the CLI face exits 1 'differs' on it
    let noncanon = g.work.join("planted-noncanonical.wave");
    g.write(
        &noncanon,
        &base.replace("name plain-arena", "name plain-arena "),
    );
    let doc = g.read(&noncanon);
    let r = g.call("encounter_wave_roundtrip", &doc);
    let cli_r = g.cli(&["roundtrip", noncanon.to_str().unwrap()]);
    let ok = !r.is_error()
        && structured(&r, "byte_identical").and_then(Json::as_bool) == Some(false)
        && text_of(&r) == base
        && cli_r.status.code() == Some(1)
        && String::from_utf8_lossy(&cli_r.stderr).contains("differs");
    g.check(
        "B7 non-canonical control (verdict as data; CLI 'differs')",
        ok,
        "",
    );

    // B8. bounded-input control: an oversized document is refused by name
    let big = g.work.join("args-oversized.json");
    g.write(
        &big,
        &format!("{{\"document\": \"{}\"}}", "x".repeat(262_145)),
    );
    let r = g.call_path("encounter_wave_validate", &big);
    let text = text_of(&r);
    let ok = r.is_error() && text.contains("too large") && text.contains("262144");
    let detail = trunc(&text, 110);
    g.check("B8 oversized document refused by name", ok, &detail);

    // B9. dispatch control: missing argument is a protocol error
    let empty = g.work.join("args-empty.json");
    g.write(&empty, "{}");
    let r = g.probe_raw(&["call", "encounter_wave_validate", empty.to_str().unwrap()]);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&r.stderr),
        String::from_utf8_lossy(&r.stdout)
    );
    let ok = r.status.code() != Some(0) && combined.contains("missing required argument");
    let detail = trunc(String::from_utf8_lossy(&r.stderr).trim(), 110);
    g.check("B9 missing-argument control (protocol error)", ok, &detail);

    // B10. dispatch control: unknown tool is a protocol error
    let r = g.probe_raw(&["call", "encounter_wave_nope", empty.to_str().unwrap()]);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&r.stderr),
        String::from_utf8_lossy(&r.stdout)
    );
    let ok = r.status.code() != Some(0) && combined.contains("unknown tool");
    let detail = trunc(String::from_utf8_lossy(&r.stderr).trim(), 110);
    g.check("B10 unknown-tool control (protocol error)", ok, &detail);

    let failed: Vec<usize> = g
        .results
        .iter()
        .enumerate()
        .filter(|(_, ok)| !**ok)
        .map(|(i, _)| i)
        .collect();
    let a = &g.results[..12.min(g.results.len())];
    let b = &g.results[12.min(g.results.len())..];
    println!(
        "\nPart A (conformance pack through the wire): {}/12",
        a.iter().filter(|ok| **ok).count()
    );
    println!(
        "Part B (wire/contract checks): {}/{}",
        b.iter().filter(|ok| **ok).count(),
        b.len()
    );
    println!(
        "TOTAL: {}/{} gates pass",
        g.results.len() - failed.len(),
        g.results.len()
    );
    ExitCode::from(if failed.is_empty() { 0 } else { 1 })
}
// ---- minimal JSON (std-only; the wave crate is zero-dependency) ----
#[derive(Clone, Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    fn is_error(&self) -> bool {
        self.get("is_error")
            .and_then(Json::as_bool)
            .unwrap_or(false)
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(text: &'a str) -> Result<Json, String> {
        let mut p = JsonParser {
            bytes: text.as_bytes(),
            pos: 0,
        };
        p.ws();
        let v = p.value()?;
        p.ws();
        if p.pos != p.bytes.len() {
            return Err("trailing data after JSON value".into());
        }
        Ok(v)
    }
    fn ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Result<u8, String> {
        self.bytes
            .get(self.pos)
            .copied()
            .ok_or_else(|| "unexpected end of JSON".to_string())
    }
    fn value(&mut self) -> Result<Json, String> {
        match self.peek()? {
            b'{' => {
                self.pos += 1;
                let mut pairs = Vec::new();
                self.ws();
                if self.peek()? == b'}' {
                    self.pos += 1;
                    return Ok(Json::Obj(pairs));
                }
                loop {
                    self.ws();
                    let key = match self.value()? {
                        Json::Str(s) => s,
                        _ => return Err("object key is not a string".into()),
                    };
                    self.ws();
                    if self.peek()? != b':' {
                        return Err("expected ':' in object".into());
                    }
                    self.pos += 1;
                    self.ws();
                    let val = self.value()?;
                    pairs.push((key, val));
                    self.ws();
                    match self.peek()? {
                        b',' => self.pos += 1,
                        b'}' => {
                            self.pos += 1;
                            return Ok(Json::Obj(pairs));
                        }
                        _ => return Err("expected ',' or '}' in object".into()),
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                self.ws();
                if self.peek()? == b']' {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                loop {
                    self.ws();
                    items.push(self.value()?);
                    self.ws();
                    match self.peek()? {
                        b',' => self.pos += 1,
                        b']' => {
                            self.pos += 1;
                            return Ok(Json::Arr(items));
                        }
                        _ => return Err("expected ',' or ']' in array".into()),
                    }
                }
            }
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => {
                self.lit("true")?;
                Ok(Json::Bool(true))
            }
            b'f' => {
                self.lit("false")?;
                Ok(Json::Bool(false))
            }
            b'n' => {
                self.lit("null")?;
                Ok(Json::Null)
            }
            _ => {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && matches!(
                        self.bytes[self.pos],
                        b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
                    )
                {
                    self.pos += 1;
                }
                let text = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| "bad number".to_string())?;
                text.parse::<f64>()
                    .map(Json::Num)
                    .map_err(|_| format!("bad number {text:?}"))
            }
        }
    }
    fn lit(&mut self, word: &str) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(())
        } else {
            Err(format!("bad literal, expected {word}"))
        }
    }
    fn string(&mut self) -> Result<String, String> {
        // Assumes the opening quote is at pos.
        self.pos += 1;
        let mut out = String::new();
        loop {
            let b = self.peek()?;
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = self.peek()?;
                    self.pos += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = self.bytes.get(self.pos..self.pos + 4).ok_or("bad \\u")?;
                            let hex = std::str::from_utf8(hex).map_err(|_| "bad \\u")?;
                            let mut cp = u32::from_str_radix(hex, 16).map_err(|_| "bad \\u")?;
                            self.pos += 4;
                            if (0xD800..0xDC00).contains(&cp) {
                                // Surrogate pair.
                                if self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u") {
                                    let hex2 = self
                                        .bytes
                                        .get(self.pos + 2..self.pos + 6)
                                        .ok_or("bad \\u pair")?;
                                    let hex2 =
                                        std::str::from_utf8(hex2).map_err(|_| "bad \\u pair")?;
                                    let lo = u32::from_str_radix(hex2, 16)
                                        .map_err(|_| "bad \\u pair")?;
                                    cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                    self.pos += 6;
                                }
                            }
                            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                        }
                        _ => return Err("bad escape".into()),
                    }
                }
                _ => {
                    // Copy the full UTF-8 sequence for this byte start.
                    let start = self.pos - 1;
                    let len = utf8_len(b);
                    let end = start + len;
                    let chunk = self
                        .bytes
                        .get(start..end)
                        .ok_or("truncated UTF-8 in string")?;
                    out.push_str(std::str::from_utf8(chunk).map_err(|_| "bad UTF-8")?);
                    self.pos = end;
                }
            }
        }
    }
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---- SHA-256 (std-only, FIPS 180-4) ----
fn sha256_hex(data: &[u8]) -> String {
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
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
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
