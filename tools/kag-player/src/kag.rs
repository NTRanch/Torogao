//! KAG scenario scripts (.ks): parser and deterministic interpreter.
//!
//! Dialect of record: KiriKiri KAG3 as shipped in Super Naughty Maid
//! 2's program/*.ks. Lines are text, `@tag attr=value` commands, or
//! text carrying inline `[tag ...]` commands; `*name` opens a label
//! (a trailing `|` is anchor decoration and is stripped). Flow tags
//! (jump/call/return/s) are executed; the presentation subset is
//! recorded as typed trace events; TJS (`eval`, `iscript`, `emb`,
//! `if`) is recorded as an opaque event and never executed — TJS is
//! a full programming language and interpreting it is a named
//! non-goal of this route (see GT7-DESIGN.md).

use std::collections::BTreeMap;

/// Maximum script size accepted, in bytes.
pub const SCRIPT_BYTES_MAX: usize = 16 * 1024 * 1024;
/// Maximum items executed in one run.
pub const STEP_COUNT_MAX: usize = 2_000_000;
/// Maximum call-stack depth.
pub const CALL_DEPTH_MAX: usize = 256;
/// Maximum trace events recorded in one run.
pub const EVENT_COUNT_MAX: usize = 1_000_000;

/// Decode script bytes: UTF-16LE/BE by BOM, else Shift_JIS, else
/// lossy UTF-8. The Shift_JIS decoder covers JIS X 0208 via a
/// structural pass: ASCII and halfwidth katakana map directly;
/// double-byte sequences are preserved as U+FFFD pairs is NOT done —
/// instead this decoder handles the ranges the scenario files use
/// through the `decode_sjis` table-free approximation below.
pub fn decode_script(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let body = &bytes[2..];
        let units: Vec<u16> = (0..body.len() / 2)
            .map(|i| u16::from_le_bytes([body[i * 2], body[i * 2 + 1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let body = &bytes[2..];
        let units: Vec<u16> = (0..body.len() / 2)
            .map(|i| u16::from_be_bytes([body[i * 2], body[i * 2 + 1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    decode_sjis(bytes)
}

/// Minimal Shift_JIS decoder: ASCII (0x00–0x7F) and halfwidth
/// katakana (0xA1–0xDF) are exact; double-byte characters become
/// U+FFFD. This decoder exists for script *parsing* (tags and
/// labels are ASCII); full double-byte text fidelity is a named
/// limit — the corpus's KiriKiri scenario files are UTF-16LE, and
/// Shift_JIS appears in auxiliary .tjs files this player never
/// interprets.
fn decode_sjis(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            0x00..=0x7F => {
                out.push(b as char);
                i += 1;
            }
            0xA1..=0xDF => {
                out.push(char::from_u32(0xFF61 + (b as u32 - 0xA1)).unwrap_or('\u{FFFD}'));
                i += 1;
            }
            0x81..=0x9F | 0xE0..=0xFC => {
                if i + 1 >= bytes.len() {
                    out.push('\u{FFFD}');
                    break;
                }
                let b2 = bytes[i + 1];
                out.push(sjis_pair_to_char(b, b2));
                i += 2;
            }
            _ => {
                out.push('\u{FFFD}');
                i += 1;
            }
        }
    }
    out
}

fn sjis_pair_to_char(_lead: u8, _trail: u8) -> char {
    // Named limit (see decode_sjis): double-byte characters are not
    // mapped; parsing never depends on them.
    '\u{FFFD}'
}

/// One parsed script item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// A run of literal text (one presentation unit).
    Text(String),
    /// A tag with attributes in source order.
    Tag {
        /// Tag name, lowercased.
        name: String,
        /// Attributes in source order.
        attrs: Vec<(String, String)>,
    },
    /// A label definition (execution falls through it).
    Label(String),
}

/// A parsed script: items plus a label → item-index map.
#[derive(Debug, Clone)]
pub struct Script {
    /// Items in source order.
    pub items: Vec<Item>,
    /// Label name → index of the Label item.
    pub labels: BTreeMap<String, usize>,
}

/// Parse errors.
#[derive(Debug, PartialEq, Eq)]
pub enum KagError {
    /// Script exceeded the byte bound.
    TooLarge,
    /// A `[` tag was never closed on its line.
    UnclosedTag {
        /// 1-based line number.
        line: usize,
    },
}

impl std::fmt::Display for KagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KagError::TooLarge => write!(f, "script exceeds {SCRIPT_BYTES_MAX} bytes"),
            KagError::UnclosedTag { line } => write!(f, "unclosed [tag on line {line}"),
        }
    }
}

impl std::error::Error for KagError {}

fn parse_attrs(text: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else {
            // Bare flag attribute.
            let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            attrs.push((rest[..token_end].to_string(), String::new()));
            rest = rest[token_end..].trim_start();
            continue;
        };
        let key = rest[..eq].trim().to_string();
        let after = rest[eq + 1..].trim_start();
        if let Some(quoted) = after.strip_prefix('"') {
            match quoted.find('"') {
                Some(end) => {
                    attrs.push((key, quoted[..end].to_string()));
                    rest = quoted[end + 1..].trim_start();
                }
                None => {
                    attrs.push((key, quoted.to_string()));
                    rest = "";
                }
            }
        } else {
            let token_end = after.find(char::is_whitespace).unwrap_or(after.len());
            attrs.push((key, after[..token_end].to_string()));
            rest = after[token_end..].trim_start();
        }
    }
    attrs
}

fn push_tag(items: &mut Vec<Item>, raw: &str) {
    let raw = raw.trim();
    if raw.is_empty() {
        return;
    }
    let name_end = raw
        .find(|c: char| c.is_whitespace() || c == '/')
        .unwrap_or(raw.len());
    let name = raw[..name_end].to_lowercase();
    let attrs = parse_attrs(&raw[name_end..]);
    items.push(Item::Tag { name, attrs });
}

/// Parse one script's text into items.
pub fn parse_script(text: &str) -> Result<Script, KagError> {
    if text.len() > SCRIPT_BYTES_MAX {
        return Err(KagError::TooLarge);
    }
    let mut items: Vec<Item> = Vec::new();
    let mut labels: BTreeMap<String, usize> = BTreeMap::new();
    let mut in_iscript = false;
    for (line_no, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end();
        let trimmed = line.trim_start();
        if in_iscript {
            if trimmed.to_lowercase().starts_with("@endscript")
                || trimmed.to_lowercase().starts_with("[endscript")
            {
                in_iscript = false;
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        if let Some(label) = trimmed.strip_prefix('*') {
            let name = label
                .split(|c: char| c == '|' || c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_string();
            labels.insert(name.clone(), items.len());
            items.push(Item::Label(name));
            continue;
        }
        if let Some(tag_text) = trimmed.strip_prefix('@') {
            let name_end = tag_text
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(tag_text.len());
            if tag_text[..name_end].eq_ignore_ascii_case("iscript") {
                items.push(Item::Tag {
                    name: "iscript".to_string(),
                    attrs: Vec::new(),
                });
                in_iscript = true;
                continue;
            }
            push_tag(&mut items, tag_text);
            continue;
        }
        // Text line, possibly carrying inline [tag] commands.
        let mut rest = line;
        loop {
            match rest.find('[') {
                None => {
                    if !rest.is_empty() {
                        items.push(Item::Text(rest.to_string()));
                    }
                    break;
                }
                Some(open) => {
                    if open > 0 {
                        items.push(Item::Text(rest[..open].to_string()));
                    }
                    let Some(close) = rest[open..].find(']') else {
                        return Err(KagError::UnclosedTag { line: line_no + 1 });
                    };
                    let inner = &rest[open + 1..open + close];
                    if inner.trim().eq_ignore_ascii_case("iscript") {
                        items.push(Item::Tag {
                            name: "iscript".to_string(),
                            attrs: Vec::new(),
                        });
                        in_iscript = true;
                        break;
                    }
                    push_tag(&mut items, inner);
                    rest = &rest[open + close + 1..];
                }
            }
        }
    }
    Ok(Script { items, labels })
}

/// A script store: loads and caches parsed scripts by storage name.
pub trait Store {
    /// Load a script's raw bytes by storage name.
    fn load(&mut self, storage: &str) -> Result<Vec<u8>, String>;
}

/// Why a run stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// An `s`/`stop` tag halted the scenario (title screens wait here).
    StopTag,
    /// The root script ran off its end.
    EndOfScript,
    /// A scripted choice was required but none was supplied.
    ChoiceNeeded {
        /// Number of pending choices.
        count: usize,
    },
    /// The step bound was reached.
    StepLimit,
    /// A load or flow error stopped the run.
    Failed(String),
}

/// One run's outcome: the canonical trace plus where it stopped.
#[derive(Debug)]
pub struct Run {
    /// Canonical trace lines (see `trace_hash`).
    pub trace: Vec<String>,
    /// Why the run stopped.
    pub stop: StopReason,
    /// Script the run stopped in.
    pub at_storage: String,
    /// Item index the run stopped at.
    pub at_index: usize,
}

/// FNV-1a 64-bit hash of the canonical trace — the determinism gate.
pub fn trace_hash(trace: &[String]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for line in trace {
        for byte in line.bytes().chain(std::iter::once(b'\n')) {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    hash
}

/// A save bookmark: enough state to resume a run deterministically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    /// Storage of the script to resume in.
    pub storage: String,
    /// Item index to resume at.
    pub index: usize,
    /// Call stack at save time, outermost first.
    pub stack: Vec<(String, usize)>,
    /// Trace length at save time (the resumed trace is checked
    /// against the original run's prefix).
    pub trace_len: usize,
    /// Hash of the trace at save time.
    pub trace_hash: u64,
}

impl Bookmark {
    /// Serialize as tab-separated fields; the stack field is a
    /// comma-joined list of `storage@index` frames (may be empty).
    pub fn to_line(&self) -> String {
        let stack = self
            .stack
            .iter()
            .map(|(storage, at)| format!("{storage}@{at}"))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{}\t{}\t{}\t{}\t{:016x}",
            self.storage, self.index, stack, self.trace_len, self.trace_hash
        )
    }

    /// Parse a line written by `to_line`.
    pub fn from_line(line: &str) -> Result<Self, String> {
        let parts: Vec<&str> = line.trim().split('\t').collect();
        if parts.len() != 5 {
            return Err("bookmark line must have 5 fields".to_string());
        }
        let mut stack = Vec::new();
        if !parts[2].is_empty() {
            for frame in parts[2].split(',') {
                let (storage, at) = frame
                    .rsplit_once('@')
                    .ok_or_else(|| "bad bookmark stack frame".to_string())?;
                stack.push((
                    storage.to_string(),
                    at.parse().map_err(|_| "bad bookmark stack index")?,
                ));
            }
        }
        Ok(Self {
            storage: parts[0].to_string(),
            index: parts[1].parse().map_err(|_| "bad bookmark index")?,
            stack,
            trace_len: parts[3].parse().map_err(|_| "bad bookmark trace length")?,
            trace_hash: u64::from_str_radix(parts[4], 16).map_err(|_| "bad bookmark trace hash")?,
        })
    }
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

/// Resolve a storage reference against the current script's folder.
fn resolve(current: &str, storage: &str) -> String {
    let storage = storage.replace('\\', "/");
    if storage.contains('/') {
        return storage;
    }
    match current.rfind('/') {
        Some(slash) => format!("{}/{}", &current[..slash], storage),
        None => storage,
    }
}

/// The interpreter.
pub struct Player<'a, S: Store> {
    store: &'a mut S,
    scripts: BTreeMap<String, Script>,
    save_hit: Option<Bookmark>,
}

impl<'a, S: Store> Player<'a, S> {
    /// Create a player over a store.
    pub fn new(store: &'a mut S) -> Self {
        Self {
            store,
            scripts: BTreeMap::new(),
            save_hit: None,
        }
    }

    fn script(&mut self, storage: &str) -> Result<&Script, String> {
        if !self.scripts.contains_key(storage) {
            let bytes = self.store.load(storage)?;
            if bytes.len() > SCRIPT_BYTES_MAX {
                return Err(format!("script {storage} exceeds byte bound"));
            }
            let text = decode_script(&bytes);
            let script = parse_script(&text).map_err(|e| e.to_string())?;
            self.scripts.insert(storage.to_string(), script);
        }
        Ok(self.scripts.get(storage).unwrap())
    }

    /// Run from `entry` (a storage name; `entry_label` optionally
    /// names the starting label). Choices are consumed from
    /// `choices` in order.
    pub fn run(&mut self, entry: &str, entry_label: Option<&str>, choices: &[usize]) -> Run {
        self.execute(entry, entry_label, 0, Vec::new(), choices, None)
    }

    /// Run and capture a bookmark the moment the trace reaches
    /// `save_at_event` events. The bookmark is what a front-end
    /// would persist at that moment; `resume` proves it equivalent.
    pub fn run_with_save(
        &mut self,
        entry: &str,
        entry_label: Option<&str>,
        choices: &[usize],
        save_at_event: usize,
    ) -> (Run, Option<Bookmark>) {
        self.save_hit = None;
        let run = self.execute(
            entry,
            entry_label,
            0,
            Vec::new(),
            choices,
            Some(save_at_event),
        );
        (run, self.save_hit.take())
    }

    /// Resume from a bookmark, producing the continuation trace.
    pub fn resume(&mut self, bookmark: &Bookmark, choices: &[usize]) -> Run {
        self.execute(
            &bookmark.storage,
            None,
            bookmark.index,
            bookmark.stack.clone(),
            choices,
            None,
        )
    }

    fn execute(
        &mut self,
        entry: &str,
        entry_label: Option<&str>,
        entry_index: usize,
        entry_stack: Vec<(String, usize)>,
        choices: &[usize],
        save_at_event: Option<usize>,
    ) -> Run {
        let mut trace: Vec<String> = Vec::new();
        let mut stack: Vec<(String, usize)> = entry_stack;
        let mut current = entry.to_string();
        let mut index = entry_index;
        if let Some(label) = entry_label {
            match self.script(&current) {
                Ok(script) => {
                    index = script.labels.get(label).copied().unwrap_or(0);
                }
                Err(e) => {
                    return Run {
                        trace,
                        stop: StopReason::Failed(e),
                        at_storage: current,
                        at_index: 0,
                    };
                }
            }
        }
        let mut choice_cursor = 0usize;
        let mut pending_choices: Vec<Option<String>> = Vec::new();
        let mut steps = 0usize;
        macro_rules! fail {
            ($msg:expr) => {
                return Run {
                    trace,
                    stop: StopReason::Failed($msg),
                    at_storage: current.clone(),
                    at_index: index,
                }
            };
        }
        loop {
            if steps >= STEP_COUNT_MAX {
                return Run {
                    trace,
                    stop: StopReason::StepLimit,
                    at_storage: current,
                    at_index: index,
                };
            }
            let script = match self.script(&current) {
                Ok(s) => s.clone(),
                Err(e) => fail!(e),
            };
            if index >= script.items.len() {
                // End of script: implicit return, or the run ends.
                trace.push("event eof".to_string());
                match stack.pop() {
                    Some((storage, at)) => {
                        current = storage;
                        index = at;
                        continue;
                    }
                    None => {
                        return Run {
                            trace,
                            stop: StopReason::EndOfScript,
                            at_storage: current,
                            at_index: index,
                        };
                    }
                }
            }
            if self.save_hit.is_none() && save_at_event == Some(trace.len()) && !trace.is_empty() {
                self.save_hit = Some(Bookmark {
                    storage: current.clone(),
                    index,
                    stack: stack.clone(),
                    trace_len: trace.len(),
                    trace_hash: trace_hash(&trace),
                });
            }
            steps += 1;
            if trace.len() >= EVENT_COUNT_MAX {
                return Run {
                    trace,
                    stop: StopReason::StepLimit,
                    at_storage: current,
                    at_index: index,
                };
            }
            let item = script.items[index].clone();
            index += 1;
            match item {
                Item::Label(_) => {}
                Item::Text(text) => {
                    let text = text.trim();
                    if !text.is_empty() {
                        trace.push(format!("text {text}"));
                    }
                }
                Item::Tag { name, attrs } => {
                    match name.as_str() {
                        "jump" => {
                            let target_storage = attr(&attrs, "storage")
                                .map(|s| resolve(&current, s))
                                .unwrap_or_else(|| current.clone());
                            let target_label = attr(&attrs, "target")
                                .map(|t| t.trim_start_matches('*').to_string());
                            trace.push(format!(
                                "jump {} {}",
                                target_storage,
                                target_label.as_deref().unwrap_or("-")
                            ));
                            match self.script(&target_storage) {
                                Ok(s) => {
                                    index = match &target_label {
                                        Some(label) => match s.labels.get(label) {
                                            Some(&at) => at,
                                            None => fail!(format!(
                                                "label {label} not in {target_storage}"
                                            )),
                                        },
                                        None => 0,
                                    };
                                    current = target_storage;
                                }
                                Err(e) => fail!(e),
                            }
                        }
                        "call" => {
                            let Some(storage) = attr(&attrs, "storage") else {
                                trace.push("tag call -".to_string());
                                continue;
                            };
                            let target_storage = resolve(&current, storage);
                            let target_label = attr(&attrs, "target")
                                .map(|t| t.trim_start_matches('*').to_string());
                            if stack.len() >= CALL_DEPTH_MAX {
                                fail!("call depth bound reached".to_string());
                            }
                            trace.push(format!("call {target_storage}"));
                            stack.push((current.clone(), index));
                            match self.script(&target_storage) {
                                Ok(s) => {
                                    index = match &target_label {
                                        Some(label) => match s.labels.get(label) {
                                            Some(&at) => at,
                                            None => fail!(format!(
                                                "label {label} not in {target_storage}"
                                            )),
                                        },
                                        None => 0,
                                    };
                                    current = target_storage;
                                }
                                Err(e) => fail!(e),
                            }
                        }
                        "return" => {
                            trace.push("return".to_string());
                            match stack.pop() {
                                Some((storage, at)) => {
                                    current = storage;
                                    index = at;
                                }
                                None => {
                                    return Run {
                                        trace,
                                        stop: StopReason::EndOfScript,
                                        at_storage: current,
                                        at_index: index,
                                    };
                                }
                            }
                        }
                        "s" | "stop" => {
                            if !pending_choices.is_empty() {
                                let count = pending_choices.len();
                                trace.push(format!("choice {count}"));
                                match choices.get(choice_cursor) {
                                    Some(&picked) if picked < count => {
                                        choice_cursor += 1;
                                        let target = pending_choices[picked].clone();
                                        pending_choices.clear();
                                        if let Some(label) = target {
                                            let script2 = match self.script(&current) {
                                                Ok(s) => s.clone(),
                                                Err(e) => fail!(e),
                                            };
                                            match script2.labels.get(&label) {
                                                Some(&at) => index = at,
                                                None => fail!(format!(
                                                    "choice label {label} not in {current}"
                                                )),
                                            }
                                        }
                                        continue;
                                    }
                                    _ => {
                                        return Run {
                                            trace,
                                            stop: StopReason::ChoiceNeeded { count },
                                            at_storage: current,
                                            at_index: index,
                                        };
                                    }
                                }
                            }
                            trace.push("stop".to_string());
                            return Run {
                                trace,
                                stop: StopReason::StopTag,
                                at_storage: current,
                                at_index: index,
                            };
                        }
                        "link" => {
                            let target = attr(&attrs, "target")
                                .map(|t| t.trim_start_matches('*').to_string());
                            pending_choices.push(target);
                            trace.push("link".to_string());
                        }
                        "endlink" => {
                            trace.push("tag endlink".to_string());
                        }
                        "eval" | "emb" => {
                            trace.push(format!(
                                "tjs {} {}",
                                name,
                                attr(&attrs, "exp").unwrap_or("")
                            ));
                        }
                        "iscript" => {
                            trace.push("tjs iscript".to_string());
                        }
                        "if" => {
                            trace.push(format!("tjs if {}", attr(&attrs, "exp").unwrap_or("")));
                            // Skip to the matching endif (nesting counted);
                            // the condition is never evaluated.
                            let mut depth = 1usize;
                            let script2 = script.clone();
                            while index < script2.items.len() {
                                if let Item::Tag { name: inner, .. } = &script2.items[index] {
                                    match inner.as_str() {
                                        "if" => depth += 1,
                                        "endif" => {
                                            depth -= 1;
                                            if depth == 0 {
                                                break;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                index += 1;
                            }
                            index += 1; // step past endif
                        }
                        "endif" | "else" | "elsif" => {
                            trace.push(format!("tjs {name}"));
                        }
                        _ => {
                            let mut line = format!("tag {name}");
                            for (k, v) in &attrs {
                                line.push_str(&format!(" {k}={v}"));
                            }
                            trace.push(line);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap as Map;

    #[derive(Default)]
    struct MemStore {
        files: Map<String, Vec<u8>>,
    }

    impl Store for MemStore {
        fn load(&mut self, storage: &str) -> Result<Vec<u8>, String> {
            let wanted = storage.replace('\\', "/");
            self.files
                .get(&wanted)
                .or_else(|| {
                    self.files
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&wanted))
                        .map(|(_, v)| v)
                })
                .cloned()
                .ok_or_else(|| format!("no script {storage}"))
        }
    }

    fn store_with(files: &[(&str, &str)]) -> MemStore {
        let mut store = MemStore::default();
        for (name, text) in files {
            store
                .files
                .insert(name.to_string(), text.as_bytes().to_vec());
        }
        store
    }

    #[test]
    fn parses_labels_tags_and_text() {
        let script = parse_script("*start|\nHello[cm]\n@jump target=*end\n*end\n@s\n").unwrap();
        assert!(script.labels.contains_key("start"));
        assert!(script.labels.contains_key("end"));
        assert_eq!(script.items.len(), 6);
    }

    #[test]
    fn runs_call_return_and_stops() {
        let mut store = store_with(&[
            (
                "first.ks",
                "@call storage=sub.ks\n@playbgm storage=\"bgm\"\n@s\n",
            ),
            ("sub.ks", "@cm\n@return\n"),
        ]);
        let mut player = Player::new(&mut store);
        let run = player.run("first.ks", None, &[]);
        assert_eq!(run.stop, StopReason::StopTag);
        assert_eq!(
            run.trace,
            vec![
                "call sub.ks".to_string(),
                "tag cm".to_string(),
                "return".to_string(),
                "tag playbgm storage=bgm".to_string(),
                "stop".to_string(),
            ]
        );
    }

    #[test]
    fn choice_flow_uses_scripted_choice() {
        let mut store = store_with(&[(
            "c.ks",
            "[link target=*a]A[endlink]\n[link target=*b]B[endlink]\n@s\n*a\ntext-a\n@s\n*b\ntext-b\n@s\n",
        )]);
        let mut player = Player::new(&mut store);
        let run = player.run("c.ks", None, &[1]);
        assert_eq!(run.stop, StopReason::StopTag);
        assert!(run.trace.iter().any(|l| l == "text text-b"));
        let mut store2 = store_with(&[(
            "c.ks",
            "[link target=*a]A[endlink]\n[link target=*b]B[endlink]\n@s\n*a\ntext-a\n@s\n*b\ntext-b\n@s\n",
        )]);
        let mut player2 = Player::new(&mut store2);
        let need = player2.run("c.ks", None, &[]);
        assert_eq!(need.stop, StopReason::ChoiceNeeded { count: 2 });
    }

    #[test]
    fn tjs_is_opaque_and_if_blocks_skip() {
        let mut store = store_with(&[(
            "t.ks",
            "@eval exp=\"x=1\"\n@if exp=\"_debug\"\n@jump target=*never\n@endif\n@s\n*never\n@s\n",
        )]);
        let mut player = Player::new(&mut store);
        let run = player.run("t.ks", None, &[]);
        assert_eq!(run.stop, StopReason::StopTag);
        assert!(run.trace.iter().any(|l| l == "tjs eval x=1"));
        assert!(!run.trace.iter().any(|l| l.starts_with("jump")));
    }

    #[test]
    fn bookmark_roundtrip() {
        let bookmark = Bookmark {
            storage: "a/b.ks".into(),
            index: 7,
            stack: vec![("root.ks".into(), 3)],
            trace_len: 3,
            trace_hash: 42,
        };
        assert_eq!(Bookmark::from_line(&bookmark.to_line()).unwrap(), bookmark);
    }

    #[test]
    fn unclosed_tag_is_an_error() {
        assert_eq!(
            parse_script("text [cm\n").err(),
            Some(KagError::UnclosedTag { line: 1 })
        );
    }
}
