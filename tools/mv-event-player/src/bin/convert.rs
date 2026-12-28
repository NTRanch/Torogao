//! Port of `convert.py` — RPG Maker MV/MZ -> fleet content pack
//! converter (G-T4: generalised from the Exploited Innocence seat
//! instrument of record).
//!
//! Usage:
//!   convert                       EI seat defaults (MV), as before
//!   convert <game_root> <out>     auto-detect: <root>/data/ (MZ) or
//!                                 <root>/www/data/ (MV)
//! MZ packs carry "dialect": "mz"; MV packs keep their historical
//! form and the player defaults an absent key to MV.
//!
//! The pack's byte form is the Python original's
//! `json.dump(..., ensure_ascii=False, separators=(",", ":"))`, so
//! this bin carries its own order-preserving JSON reader/writer:
//! object key order and the int/float distinction of the source
//! data survive the round trip exactly, as they did under
//! `json.load`/`json.dump`.

use std::path::{Path, PathBuf};

// ---------- JSON value (order-preserving, int/float-faithful) ----------

#[derive(Debug, Clone, PartialEq)]
enum JVal {
    Null,
    Bool(bool),
    Int(i64),
    BigInt(String),
    Float(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(Vec<(String, JVal)>),
}

impl JVal {
    fn get(&self, key: &str) -> Option<&JVal> {
        match self {
            JVal::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_arr(&self) -> &[JVal] {
        match self {
            JVal::Arr(a) => a,
            _ => &[],
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            JVal::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            JVal::Int(i) => Some(*i),
            JVal::Float(f) => Some(*f as i64),
            _ => None,
        }
    }
    fn is_nullish(&self) -> bool {
        matches!(self, JVal::Null)
    }
}

struct Parser<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.pos < self.b.len() && matches!(self.b[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
            self.pos += 1;
        }
    }
    fn value(&mut self) -> Result<JVal, String> {
        self.ws();
        match *self.b.get(self.pos).ok_or("eof")? {
            b'{' => {
                self.pos += 1;
                let mut obj: Vec<(String, JVal)> = Vec::new();
                self.ws();
                if self.b.get(self.pos) == Some(&b'}') {
                    self.pos += 1;
                    return Ok(JVal::Obj(obj));
                }
                loop {
                    self.ws();
                    let key = match self.value()? {
                        JVal::Str(s) => s,
                        _ => return Err("object key not a string".into()),
                    };
                    self.ws();
                    if self.b.get(self.pos) != Some(&b':') {
                        return Err("expected :".into());
                    }
                    self.pos += 1;
                    let v = self.value()?;
                    // Python dict: a duplicate key keeps its first
                    // position, value replaced.
                    match obj.iter_mut().find(|(k, _)| *k == key) {
                        Some(slot) => slot.1 = v,
                        None => obj.push((key, v)),
                    }
                    self.ws();
                    match self.b.get(self.pos) {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(JVal::Obj(obj));
                        }
                        _ => return Err("expected , or }".into()),
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                let mut arr = Vec::new();
                self.ws();
                if self.b.get(self.pos) == Some(&b']') {
                    self.pos += 1;
                    return Ok(JVal::Arr(arr));
                }
                loop {
                    arr.push(self.value()?);
                    self.ws();
                    match self.b.get(self.pos) {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(JVal::Arr(arr));
                        }
                        _ => return Err("expected , or ]".into()),
                    }
                }
            }
            b'"' => Ok(JVal::Str(self.string()?)),
            b't' => self.lit("true", JVal::Bool(true)),
            b'f' => self.lit("false", JVal::Bool(false)),
            b'n' => self.lit("null", JVal::Null),
            _ => self.number(),
        }
    }
    fn lit(&mut self, s: &str, v: JVal) -> Result<JVal, String> {
        if self.b[self.pos..].starts_with(s.as_bytes()) {
            self.pos += s.len();
            Ok(v)
        } else {
            Err(format!("bad literal at {}", self.pos))
        }
    }
    fn string(&mut self) -> Result<String, String> {
        // assumes current char is the opening quote
        self.pos += 1;
        let mut out = String::new();
        loop {
            let c = *self.b.get(self.pos).ok_or("eof in string")?;
            self.pos += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = *self.b.get(self.pos).ok_or("eof in escape")?;
                    self.pos += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let h = self.hex4()?;
                            if (0xD800..0xDC00).contains(&h) {
                                // surrogate pair
                                if self.b.get(self.pos) == Some(&b'\\')
                                    && self.b.get(self.pos + 1) == Some(&b'u')
                                {
                                    self.pos += 2;
                                    let lo = self.hex4()?;
                                    let cp = 0x10000 + ((h - 0xD800) << 10) + (lo - 0xDC00);
                                    out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                                } else {
                                    out.push('\u{FFFD}');
                                }
                            } else {
                                out.push(char::from_u32(h).unwrap_or('\u{FFFD}'));
                            }
                        }
                        _ => return Err("bad escape".into()),
                    }
                }
                _ => {
                    // raw UTF-8 byte(s): copy the full char
                    let start = self.pos - 1;
                    let len = utf8_len(c);
                    let s =
                        std::str::from_utf8(&self.b[start..start + len]).map_err(|_| "bad utf8")?;
                    out.push_str(s);
                    self.pos = start + len;
                }
            }
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let s = self.b.get(self.pos..self.pos + 4).ok_or("eof in \\u")?;
        let s = std::str::from_utf8(s).map_err(|_| "bad hex")?;
        self.pos += 4;
        u32::from_str_radix(s, 16).map_err(|_| "bad hex".to_string())
    }
    fn number(&mut self) -> Result<JVal, String> {
        let start = self.pos;
        if self.b.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        let mut is_float = false;
        while let Some(c) = self.b.get(self.pos) {
            match c {
                b'0'..=b'9' => self.pos += 1,
                b'.' | b'e' | b'E' | b'+' | b'-' => {
                    is_float = true;
                    self.pos += 1;
                }
                _ => break,
            }
        }
        let raw = std::str::from_utf8(&self.b[start..self.pos])
            .unwrap()
            .to_string();
        if raw.is_empty() || raw == "-" {
            return Err(format!("bad number at {start}"));
        }
        if is_float {
            raw.parse::<f64>()
                .map(JVal::Float)
                .map_err(|_| "bad float".to_string())
        } else {
            match raw.parse::<i64>() {
                Ok(i) => Ok(JVal::Int(i)),
                Err(_) => Ok(JVal::BigInt(raw)),
            }
        }
    }
}

fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >> 5 == 0b110 {
        2
    } else if b >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

fn parse(text: &str) -> Result<JVal, String> {
    let mut p = Parser {
        b: text.as_bytes(),
        pos: 0,
    };
    let v = p.value()?;
    p.ws();
    if p.pos != p.b.len() {
        return Err("trailing data".into());
    }
    Ok(v)
}

// ---------- Python-compatible writer (ensure_ascii=False) ----------

/// Python `repr` of an f64.
fn repr_f64(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    let sci = format!("{:e}", v);
    let (mant, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut out = String::new();
    if v < 0.0 {
        out.push('-');
    }
    if (-4..16).contains(&exp) {
        let nd = digits.len() as i32;
        if exp >= nd - 1 {
            out.push_str(&digits);
            for _ in 0..(exp - (nd - 1)) {
                out.push('0');
            }
            out.push_str(".0");
        } else if exp >= 0 {
            let split = (exp + 1) as usize;
            out.push_str(&digits[..split]);
            out.push('.');
            out.push_str(&digits[split..]);
        } else {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(&digits);
        }
    } else {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let ae = exp.abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
    }
    out
}

fn write_json(v: &JVal, out: &mut String) {
    match v {
        JVal::Null => out.push_str("null"),
        JVal::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JVal::Int(i) => out.push_str(&i.to_string()),
        JVal::BigInt(s) => out.push_str(s),
        JVal::Float(f) => out.push_str(&repr_f64(*f)),
        JVal::Str(s) => {
            out.push('"');
            for ch in s.chars() {
                match ch {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    '\u{08}' => out.push_str("\\b"),
                    '\u{0c}' => out.push_str("\\f"),
                    c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        JVal::Arr(a) => {
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        JVal::Obj(m) => {
            out.push('{');
            for (i, (k, item)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(&JVal::Str(k.clone()), out);
                out.push(':');
                write_json(item, out);
            }
            out.push('}');
        }
    }
}

// ---------- converter (port of convert.py) ----------

fn load_json(path: &Path) -> JVal {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn cmdlist(lst: &JVal) -> JVal {
    JVal::Arr(
        lst.as_arr()
            .iter()
            .map(|c| {
                JVal::Obj(vec![
                    ("c".into(), c.get("code").cloned().unwrap_or(JVal::Int(0))),
                    ("i".into(), c.get("indent").cloned().unwrap_or(JVal::Int(0))),
                    (
                        "p".into(),
                        c.get("parameters").cloned().unwrap_or(JVal::Arr(vec![])),
                    ),
                ])
            })
            .collect(),
    )
}

const COND_KEYS: [&str; 13] = [
    "switch1Valid",
    "switch1Id",
    "switch2Valid",
    "switch2Id",
    "variableValid",
    "variableId",
    "variableValue",
    "selfSwitchValid",
    "selfSwitchCh",
    "itemValid",
    "itemId",
    "actorValid",
    "actorId",
];

fn convert(data_dir: &Path, out_path: &Path, dialect: &str) {
    let sysj = load_json(&data_dir.join("System.json"));
    let infos = load_json(&data_dir.join("MapInfos.json"));
    let mut names: Vec<(i64, String)> = Vec::new();
    for m in infos.as_arr() {
        if m.is_nullish() {
            continue;
        }
        let id = m.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let name = m
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        match names.iter_mut().find(|(i, _)| *i == id) {
            Some(slot) => slot.1 = name,
            None => names.push((id, name)),
        }
    }
    names.sort_by_key(|(id, _)| *id);
    let mut maps = Vec::new();
    for (mid, name) in &names {
        let p = data_dir.join(format!("Map{mid:03}.json"));
        if !p.exists() {
            continue;
        }
        let d = load_json(&p);
        let mut evs = Vec::new();
        for ev in d.get("events").map(|v| v.as_arr()).unwrap_or(&[]) {
            if ev.is_nullish() {
                continue;
            }
            let mut pages = Vec::new();
            for pg in ev.get("pages").map(|v| v.as_arr()).unwrap_or(&[]) {
                let cond = pg.get("conditions").cloned().unwrap_or(JVal::Null);
                let cond_obj = JVal::Obj(
                    COND_KEYS
                        .iter()
                        .map(|k| (k.to_string(), cond.get(k).cloned().unwrap_or(JVal::Null)))
                        .collect(),
                );
                pages.push(JVal::Obj(vec![
                    ("cond".into(), cond_obj),
                    (
                        "trigger".into(),
                        pg.get("trigger").cloned().unwrap_or(JVal::Int(0)),
                    ),
                    (
                        "list".into(),
                        cmdlist(&pg.get("list").cloned().unwrap_or(JVal::Arr(vec![]))),
                    ),
                ]));
            }
            evs.push(JVal::Obj(vec![
                ("id".into(), ev.get("id").cloned().unwrap_or(JVal::Null)),
                (
                    "name".into(),
                    ev.get("name").cloned().unwrap_or(JVal::Str(String::new())),
                ),
                ("x".into(), ev.get("x").cloned().unwrap_or(JVal::Int(0))),
                ("y".into(), ev.get("y").cloned().unwrap_or(JVal::Int(0))),
                ("pages".into(), JVal::Arr(pages)),
            ]));
        }
        maps.push(JVal::Obj(vec![
            ("id".into(), JVal::Int(*mid)),
            ("name".into(), JVal::Str(name.clone())),
            ("w".into(), d.get("width").cloned().unwrap_or(JVal::Int(0))),
            ("h".into(), d.get("height").cloned().unwrap_or(JVal::Int(0))),
            (
                "tiles".into(),
                d.get("data").cloned().unwrap_or(JVal::Arr(vec![])),
            ),
            ("events".into(), JVal::Arr(evs)),
        ]));
    }
    let mut ces = Vec::new();
    for ev in load_json(&data_dir.join("CommonEvents.json")).as_arr() {
        if ev.is_nullish() {
            continue;
        }
        ces.push(JVal::Obj(vec![
            ("id".into(), ev.get("id").cloned().unwrap_or(JVal::Null)),
            (
                "name".into(),
                ev.get("name").cloned().unwrap_or(JVal::Str(String::new())),
            ),
            (
                "trigger".into(),
                ev.get("trigger").cloned().unwrap_or(JVal::Int(0)),
            ),
            (
                "switchId".into(),
                ev.get("switchId").cloned().unwrap_or(JVal::Int(1)),
            ),
            (
                "list".into(),
                cmdlist(&ev.get("list").cloned().unwrap_or(JVal::Arr(vec![]))),
            ),
        ]));
    }
    // MV packs keep their historical byte form (no dialect key; the
    // player defaults an absent key to MV). Only MZ packs carry it.
    let mut pack: Vec<(String, JVal)> = vec![(
        "title".into(),
        sysj.get("gameTitle").cloned().unwrap_or(JVal::Null),
    )];
    if dialect == "mz" {
        pack.push(("dialect".into(), JVal::Str("mz".into())));
    }
    let n_maps = maps.len();
    let n_ces = ces.len();
    pack.push((
        "startMapId".into(),
        sysj.get("startMapId").cloned().unwrap_or(JVal::Null),
    ));
    pack.push((
        "startX".into(),
        sysj.get("startX").cloned().unwrap_or(JVal::Null),
    ));
    pack.push((
        "startY".into(),
        sysj.get("startY").cloned().unwrap_or(JVal::Null),
    ));
    pack.push((
        "switches".into(),
        sysj.get("switches").cloned().unwrap_or(JVal::Arr(vec![])),
    ));
    pack.push((
        "variables".into(),
        sysj.get("variables").cloned().unwrap_or(JVal::Arr(vec![])),
    ));
    pack.push((
        "partyMembers".into(),
        sysj.get("partyMembers")
            .cloned()
            .unwrap_or(JVal::Arr(vec![])),
    ));
    pack.push(("maps".into(), JVal::Arr(maps)));
    pack.push(("commonEvents".into(), JVal::Arr(ces)));
    let mut out = String::new();
    write_json(&JVal::Obj(pack), &mut out);
    std::fs::write(out_path, &out).unwrap();
    let size = std::fs::metadata(out_path).unwrap().len();
    println!("content pack bytes {size} dialect {dialect} maps {n_maps} commonEvents {n_ces}");
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.len() == 2 {
        let root = PathBuf::from(&argv[0]);
        let out = PathBuf::from(&argv[1]);
        if root.join("data").join("System.json").exists() {
            convert(&root.join("data"), &out, "mz");
        } else if root.join("www").join("data").join("System.json").exists() {
            convert(&root.join("www").join("data"), &out, "mv");
        } else {
            eprintln!(
                "no RPG Maker data tree under {} (looked for data/System.json and www/data/System.json)",
                argv[0]
            );
            std::process::exit(1);
        }
    } else if argv.is_empty() {
        let home = std::env::var("HOME").unwrap_or_default();
        let seat = Path::new(&home).join(".local/share/pax/pixelart-exploited-innocence-20261220");
        convert(
            Path::new(
                "/mnt/bulk2/originals/Exploited_Innocence/ExploitedInnocence[WIN]v0.10.7.HF/www/data",
            ),
            &seat.join("content.json"),
            "mv",
        );
    } else {
        eprintln!("usage: convert [<game_root> <out_path>]");
        std::process::exit(1);
    }
}
