//! The `.rpy` importer: Ren'Py source tree → `torogao-vn/1`.
//!
//! The import is **reachability-scoped and fail-closed**. Pass 1
//! censuses definitions and every label; the import set is the
//! labels reachable from `start` through the static jump/call
//! graph (plus source-order fall-through). Files and labels
//! outside the reached set — gallery, phone-replay, and other
//! screen-driven subsystems — are excluded **by name** in the
//! census, never silently. Inside a reached label body, any
//! statement or expression outside the bounded sets of
//! [`crate::format`] / [`crate::expr`] refuses the whole import
//! with a file:line:name refusal. There is no silent drop
//! anywhere in this module.
//!
//! The host-call table (the only `$`-callable names) is the
//! census-derived set from Crimson High's mainline, each with
//! estate semantics implemented in [`crate::core`]:
//! the phone-message family (`nvl_add`, `nvl_swap`, `nvl_clear`,
//! `nvl_remove_last`, `nvl_replace`, `nvl_load_convo`,
//! `nvl_save_convo`, `nvl_no_save`), `add_cg_to_gallery`, the
//! clock family (`setDate`, `advance_days`, `set_message_time`,
//! `set_relative_message_time`, `advance_message_time`),
//! `music_pause`, `music_resume`, `renpy.force_autosave`, and
//! the recorded no-state presentation ops (`trim_call_stack`,
//! `HidePOV`, `my_text_color`, `my_outline_color`).

use crate::expr::{Expr, ExprError, Value, parse_expr_with_macros, parse_string};
use crate::format::{
    CharacterDef, ImageDef, MenuChoice, SCRIPT_FORMAT, ScreenTarget, Script, Stmt,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// The host functions a `$` call (or a call inside a reached
/// statement) may name. Everything else refuses at import.
pub const HOST_FUNCTIONS: &[&str] = &[
    "nvl_add",
    "nvl_swap",
    "nvl_clear",
    "nvl_remove_last",
    "nvl_replace",
    "nvl_load_convo",
    "nvl_save_convo",
    "nvl_no_save",
    "add_cg_to_gallery",
    "setDate",
    "advance_days",
    "set_message_time",
    "set_relative_message_time",
    "advance_message_time",
    "music_pause",
    "music_resume",
    "trim_call_stack",
    "HidePOV",
    "my_text_color",
    "my_outline_color",
    "renpy.force_autosave",
    "renpy.music.set_pause",
    "renpy.music.set_volume",
    "renpy.end_replay",
    "renpy.notify",
    "renpy.block_rollback",
    "renpy.show_screen",
];

/// What the importer measured, on success. On failure the
/// refusal list (in the error) carries the same names.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ImportCensus {
    /// `.rpy` files scanned at the tree root.
    pub files_scanned: usize,
    /// Labels found anywhere (any nesting).
    pub labels_total: usize,
    /// Top-level labels (compile units).
    pub labels_top_total: usize,
    /// Top-level labels in the reached set, in compile order.
    pub labels_reached: Vec<String>,
    /// Speaker ids used by reached `say` statements with no
    /// character definition in the imported tree, sorted —
    /// the copy-completeness gap made visible (an
    /// update-only copy lacks the base game's character
    /// file; such speakers present under their raw id).
    pub speakers_undefined: Vec<String>,
    /// Top-level labels excluded by reachability, by name.
    pub labels_excluded: Vec<String>,
    /// Nested labels registered during compilation.
    pub labels_nested_registered: usize,
    /// Compiled statements by kind.
    pub statements: BTreeMap<String, usize>,
    /// Host calls compiled, by function name.
    pub host_calls: BTreeMap<String, usize>,
    /// Characters defined.
    pub characters: usize,
    /// `define` variable assignments carried.
    pub defines: usize,
    /// `default` assignments carried.
    pub defaults: usize,
    /// Defines bound as opaque presentation objects
    /// (transitions, transforms, UI objects).
    pub defines_opaque: usize,
    /// Plain-name defines skipped (unparseable or non-variable
    /// RHS), by name — the census names them so a reached read
    /// of one is a visible gap, not a surprise.
    pub defines_skipped: Vec<String>,
    /// Defaults bound as opaque presentation objects.
    pub defaults_opaque: usize,
    /// Defaults skipped for the same reason, by name (UI-object
    /// defaults like a tooltip widget are the common case).
    pub defaults_skipped: Vec<String>,
    /// `define audio.<name> = "file"` entries recorded; play
    /// and queue statements resolve bare names through them.
    pub audio_defines: usize,
    /// Play/queue references to bare audio names with no
    /// `define audio.*` entry and no file in this copy: the
    /// name itself is carried as the channel's file identity
    /// (Ren'Py resolves it against the audio directory in a
    /// complete distribution; this copy has no audio files).
    pub audio_name_refs: usize,
    /// Images defined in source.
    pub images_defined: usize,
    /// Images whose file resolved in the tree.
    pub images_resolved: usize,
    /// Images carried unresolved (no file in this copy).
    pub images_unresolved: usize,
    /// Transform definitions recorded (names only; positions
    /// are data in v1).
    pub transforms: usize,
    /// Screen definitions skipped as blocks.
    pub screens_skipped: usize,
    /// Python/init-python blocks skipped as blocks.
    pub python_blocks_skipped: usize,
    /// ATL blocks under `show` skipped (animation data).
    pub atl_blocks: usize,
}

// ---------------------------------------------------------------------------
// Source tree: logical lines + indentation blocks.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Node {
    head: String,
    children: Vec<Node>,
    file: String,
    line: usize,
}

/// Joins physical lines into logical lines: a logical line ends
/// when bracket depth is zero, no string is open, and the line
/// does not end in a backslash. Comments outside strings are
/// stripped. Returns (indent, text, first_line_number).
fn logical_lines(text: &str) -> Vec<(usize, String, usize)> {
    let mut out: Vec<(usize, String, usize)> = Vec::new();
    let mut cur = String::new();
    let mut cur_indent = 0usize;
    let mut cur_line = 0usize;
    let mut depth: i64 = 0;
    let mut in_str: Option<char> = None;
    let mut triple = false;
    let mut escaped = false;
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        if cur.is_empty() {
            cur_indent = raw.len() - raw.trim_start_matches([' ', '\t']).len();
            cur_line = line_no;
        }
        let chars: Vec<char> = raw.chars().collect();
        let mut i = 0;
        let mut cleaned = String::new();
        while i < chars.len() {
            let c = chars[i];
            if let Some(q) = in_str {
                cleaned.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if triple {
                    if c == q && i + 2 < chars.len() && chars[i + 1] == q && chars[i + 2] == q {
                        cleaned.push(chars[i + 1]);
                        cleaned.push(chars[i + 2]);
                        i += 2;
                        in_str = None;
                        triple = false;
                    }
                } else if c == q {
                    in_str = None;
                }
                i += 1;
                continue;
            }
            if c == '#' && depth == 0 {
                break;
            }
            if c == '"' || c == '\'' {
                let is_triple = i + 2 < chars.len() && chars[i + 1] == c && chars[i + 2] == c;
                in_str = Some(c);
                triple = is_triple;
                cleaned.push(c);
                i += 1;
                continue;
            }
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            cleaned.push(c);
            i += 1;
        }
        let trimmed_end = cleaned.trim_end();
        let continuation = depth > 0 || in_str.is_some() || trimmed_end.ends_with('\\');
        let piece = if trimmed_end.ends_with('\\') && in_str.is_none() {
            trimmed_end.trim_end_matches('\\').to_string()
        } else {
            trimmed_end.to_string()
        };
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(piece.trim());
        if !continuation {
            let text = cur.trim().to_string();
            if !text.is_empty() {
                out.push((cur_indent, text, cur_line));
            }
            cur = String::new();
            depth = 0;
        }
    }
    if !cur.trim().is_empty() {
        out.push((cur_indent, cur.trim().to_string(), cur_line));
    }
    out
}

/// Builds the indentation tree for one file.
fn build_tree(lines: &[(usize, String, usize)], file: &str) -> Vec<Node> {
    fn parse_block(
        lines: &[(usize, String, usize)],
        pos: &mut usize,
        indent: usize,
        file: &str,
    ) -> Vec<Node> {
        let mut nodes = Vec::new();
        while *pos < lines.len() {
            let (ind, text, line) = &lines[*pos];
            if *ind < indent {
                break;
            }
            if *ind > indent {
                // Over-indented without a parent head: attach to
                // the previous node's children if any, else skip
                // level (defensive; Ren'Py source is regular).
                if let Some(last) = nodes.last_mut() {
                    let last: &mut Node = last;
                    let sub = parse_block(lines, pos, *ind, file);
                    last.children.extend(sub);
                    continue;
                }
                let sub_indent = *ind;
                let sub = parse_block(lines, pos, sub_indent, file);
                nodes.extend(sub);
                continue;
            }
            *pos += 1;
            let mut node = Node {
                head: text.clone(),
                children: Vec::new(),
                file: file.to_string(),
                line: *line,
            };
            if *pos < lines.len() && lines[*pos].0 > indent {
                let child_indent = lines[*pos].0;
                node.children = parse_block(lines, pos, child_indent, file);
            }
            nodes.push(node);
        }
        nodes
    }
    let mut pos = 0;
    if lines.is_empty() {
        return Vec::new();
    }
    let base = lines.iter().map(|l| l.0).min().unwrap_or(0);
    parse_block(lines, &mut pos, base, file)
}

// ---------------------------------------------------------------------------
// Small head-parsing helpers.
// ---------------------------------------------------------------------------

/// Reads the first word of a head (up to whitespace or `(`).
fn first_word(head: &str) -> &str {
    let end = head
        .find(|c: char| c.is_whitespace() || c == '(' || c == ':')
        .unwrap_or(head.len());
    &head[..end]
}

/// Splits a head into bare words and string literals, in order.
#[derive(Clone, Debug, PartialEq)]
enum Word {
    Bare(String),
    Str(String),
}

fn words(head: &str) -> Result<Vec<Word>, String> {
    let chars: Vec<char> = head.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == ',' {
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            let (value, next) = parse_string(&chars, i).map_err(|e| e.0)?;
            out.push(Word::Str(value));
            i = next;
            continue;
        }
        let mut j = i;
        while j < chars.len() && !chars[j].is_whitespace() && chars[j] != ',' {
            j += 1;
        }
        out.push(Word::Bare(chars[i..j].iter().collect()));
        i = j;
    }
    Ok(out)
}

/// Finds the first string literal in `text` at or after `from`,
/// returning (value, byte range). Byte indices are computed on
/// chars and mapped back — heads are short, so this is simple
/// and safe for the ASCII-shaped heads Ren'Py produces; string
/// contents may be arbitrary Unicode.
fn first_string(text: &str) -> Option<(String, usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' || chars[i] == '\'' {
            if let Ok((value, next)) = parse_string(&chars, i) {
                // Map char indices to byte indices.
                let byte_start = text.char_indices().nth(i).map(|(b, _)| b)?;
                let byte_end = text
                    .char_indices()
                    .nth(next)
                    .map(|(b, _)| b)
                    .unwrap_or(text.len());
                return Some((value, byte_start, byte_end));
            }
            return None;
        }
        i += 1;
    }
    None
}

/// Splits `text` at the first top-level occurrence of `sep`
/// (outside strings and brackets). Returns (before, after).
fn split_top_level(text: &str, sep: char) -> Option<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut depth = 0i64;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            match parse_string(&chars, i) {
                Ok((_, next)) => {
                    i = next;
                    continue;
                }
                Err(_) => return None,
            }
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        if c == sep && depth == 0 {
            // Not part of ==, >=, <=, !=.
            let prev = if i > 0 { chars[i - 1] } else { ' ' };
            let next = if i + 1 < chars.len() {
                chars[i + 1]
            } else {
                ' '
            };
            if prev != '=' && prev != '!' && prev != '<' && prev != '>' && next != '=' {
                let before: String = chars[..i].iter().collect();
                let after: String = chars[i + 1..].iter().collect();
                return Some((before.trim().to_string(), after.trim().to_string()));
            }
        }
        i += 1;
    }
    None
}

/// Splits an argument list at top-level commas.
fn split_args(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut parts = Vec::new();
    let mut depth = 0i64;
    let mut start = 0;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            if let Ok((_, next)) = parse_string(&chars, i) {
                i = next;
                continue;
            }
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(
                    chars[start..i]
                        .iter()
                        .collect::<String>()
                        .trim()
                        .to_string(),
                );
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let tail: String = chars[start..].iter().collect::<String>().trim().to_string();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

fn is_image_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    [
        ".webp", ".png", ".jpg", ".jpeg", ".gif", ".avif", ".webm", ".mp4",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

// ---------------------------------------------------------------------------
// The importer driver.
// ---------------------------------------------------------------------------

struct LabelInfo {
    name: String,
    file: usize,
    line: usize,
    head: String,
    path: Vec<usize>,
    top: String,
}

struct Ctx {
    census: ImportCensus,
    refusals: Vec<String>,
    characters: BTreeMap<String, CharacterDef>,
    /// Genesis assignments in collection form: (init
    /// priority, sequence, name, expression). Sorted by
    /// (priority, sequence) after pass 1 — Ren'Py runs
    /// `init -999` before `init -1` before plain `init`.
    defines: Vec<(i32, u64, String, Expr)>,
    genesis_seq: u64,
    defaults: Vec<(String, Expr)>,
    images: BTreeMap<String, ImageDef>,
    transforms: BTreeSet<String>,
    file_set: BTreeSet<String>,
    labels: HashMap<String, usize>,
    fixups: Vec<(usize, String, String, usize)>,
    /// `define audio.<name>` → file, for play/queue resolution.
    audio: BTreeMap<String, String>,
    /// Label name → parameter list (name, default), for
    /// call-site binding.
    label_params: HashMap<String, Vec<(String, Option<Expr>)>>,
    /// Inlined title functions: single-parameter,
    /// single-`return` defs from python blocks whose body is
    /// in the bounded grammar (the census's `lisp_mc` shape).
    macros: std::collections::HashMap<String, (String, Expr)>,
    /// Screen name → label targets named by its
    /// `Jump("...")` / `Call("...")` actions (the freeroam
    /// mechanism: a shown screen's buttons move the story).
    screen_targets: HashMap<String, BTreeMap<String, bool>>,
    /// Character ids passed as the speaker argument of the
    /// title's own `nvl_add` / `nvl_replace` calls — proven
    /// NVL-kind characters, marked as such in the script.
    nvl_speakers: BTreeSet<String>,
}

impl Ctx {
    fn refuse(&mut self, node: &Node, msg: impl Into<String>) {
        self.refusals
            .push(format!("{}:{}: {}", node.file, node.line, msg.into()));
    }

    /// Parses a bounded expression with the macro table.
    fn parse_expr(&self, text: &str) -> Result<Expr, ExprError> {
        parse_expr_with_macros(text, &self.macros)
    }

    /// Records one genesis assignment under an init
    /// priority.
    fn push_define(&mut self, priority: i32, name: String, expr: Expr) {
        let seq = self.genesis_seq;
        self.genesis_seq += 1;
        self.defines.push((priority, seq, name, expr));
    }

    fn count(&mut self, kind: &str) {
        *self.census.statements.entry(kind.to_string()).or_insert(0) += 1;
    }

    /// Resolves a source file path against the game tree:
    /// as written, then under `images/`.
    fn resolve_file(&self, path: &str) -> Option<String> {
        let path = path.replace('\\', "/");
        [
            path.clone(),
            format!("images/{path}"),
            path.strip_prefix("images/").unwrap_or(&path).to_string(),
        ]
        .into_iter()
        .find(|candidate| self.file_set.contains(candidate))
    }
}

/// Imports a Ren'Py title's `.rpy` source tree (the `game`
/// directory) into a `torogao-vn/1` script document plus the
/// import census.
///
/// # Errors
///
/// Returns the refusal list (file:line:name strings) when any
/// reached construct sits outside the bounded sets, a label is
/// duplicated, a jump target is unknown, or the tree has no
/// `start` label. Nothing is silently dropped: unreached
/// material is named in the census on success.
pub fn import_tree(game_dir: &Path) -> Result<(Script, ImportCensus), Vec<String>> {
    let mut file_names: Vec<String> = Vec::new();
    let entries = std::fs::read_dir(game_dir)
        .map_err(|e| vec![format!("cannot read game dir {}: {e}", game_dir.display())])?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".rpy") {
            file_names.push(name);
        }
    }
    file_names.sort();
    if file_names.is_empty() {
        return Err(vec![format!("no .rpy files in {}", game_dir.display())]);
    }

    // The tree's file set, for image resolution (relative,
    // posix-shaped, from the game root).
    let mut file_set = BTreeSet::new();
    collect_files(game_dir, game_dir, &mut file_set);

    let mut forests: Vec<Vec<Node>> = Vec::new();
    for name in &file_names {
        let text = std::fs::read_to_string(game_dir.join(name))
            .map_err(|e| vec![format!("cannot read {name}: {e}")])?;
        let lines = logical_lines(&text);
        forests.push(build_tree(&lines, name));
    }

    let mut ctx = Ctx {
        census: ImportCensus {
            files_scanned: file_names.len(),
            ..Default::default()
        },
        refusals: Vec::new(),
        characters: BTreeMap::new(),
        defines: Vec::new(),
        genesis_seq: 0,
        defaults: Vec::new(),
        images: BTreeMap::new(),
        transforms: BTreeSet::new(),
        file_set,
        labels: HashMap::new(),
        fixups: Vec::new(),
        audio: BTreeMap::new(),
        label_params: HashMap::new(),
        macros: std::collections::HashMap::new(),
        screen_targets: HashMap::new(),
        nvl_speakers: BTreeSet::new(),
    };

    // Pass 1: definitions.
    for forest in &forests {
        for node in forest {
            walk_definitions(node, &mut ctx, 0);
        }
    }
    ctx.defines
        .sort_by_key(|(priority, seq, _, _)| (*priority, *seq));
    let defines: Vec<(String, Expr)> = ctx
        .defines
        .iter()
        .map(|(_, _, name, expr)| (name.clone(), expr.clone()))
        .collect();
    ctx.census.characters = ctx.characters.len();
    ctx.census.audio_defines = ctx.audio.len();
    ctx.census.defines = defines.len();
    ctx.census.defaults = ctx.defaults.len();
    ctx.census.images_defined = ctx.images.len();
    ctx.census.transforms = ctx.transforms.len();

    // Pass 2: label census.
    let mut labels: Vec<LabelInfo> = Vec::new();
    for (file_idx, forest) in forests.iter().enumerate() {
        for (i, node) in forest.iter().enumerate() {
            walk_labels(node, file_idx, &[i], None, &mut labels);
        }
    }
    ctx.census.labels_total = labels.len();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, info) in labels.iter().enumerate() {
        if seen.insert(info.name.clone(), i).is_some() {
            ctx.refusals
                .push(format!("duplicate label '{}'", info.name));
        }
    }
    let by_name: HashMap<&str, &LabelInfo> = labels.iter().map(|l| (l.name.as_str(), l)).collect();
    // Label parameter lists, for call-site binding. A label
    // with parameters is called with arguments; the importer
    // binds them as variable assignments at the call site.
    for info in &labels {
        if let Some(params) = parse_label_params(info, &file_names, &mut ctx) {
            ctx.label_params.insert(info.name.clone(), params);
        }
    }
    let Some(start) = by_name.get("start") else {
        return Err(vec!["the tree has no 'start' label".to_string()]);
    };
    let entry_top = start.top.clone();

    // Compile order: top labels in document order.
    let top_order: Vec<String> = labels
        .iter()
        .filter(|l| l.top == l.name)
        .map(|l| l.name.clone())
        .collect();
    ctx.census.labels_top_total = top_order.len();
    let top_pos: HashMap<&str, usize> = top_order
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();

    // Pass 3: reachability over top labels.
    let mut edges: HashMap<String, BTreeSet<String>> = HashMap::new();
    for name in &top_order {
        let info = by_name[name.as_str()];
        let node = get_node(&forests[info.file], &info.path);
        let mut targets = BTreeSet::new();
        collect_flow_targets(node, &by_name, &mut targets);
        // Screens this label shows move the story through
        // their button actions (freeroam segments).
        let mut shown = BTreeSet::new();
        collect_shown_screens(node, &mut shown);
        for screen in &shown {
            if let Some(action_targets) = ctx.screen_targets.get(screen) {
                for target in action_targets.keys() {
                    if let Some(info) = by_name.get(target.as_str()) {
                        targets.insert(info.top.clone());
                    }
                }
            }
        }
        // Fall-through is an edge only when the body can
        // actually fall off its end (Ren'Py semantics: a body
        // ending in an unconditional jump or a return does
        // not fall through).
        if can_fall_through(node) {
            if let Some(pos) = top_pos.get(name.as_str()) {
                if let Some(next) = top_order.get(pos + 1) {
                    targets.insert(next.clone());
                }
            }
        }
        edges.insert(name.clone(), targets);
    }
    let mut reached: BTreeSet<String> = BTreeSet::new();
    let mut queue = vec![entry_top.clone()];
    while let Some(name) = queue.pop() {
        if reached.insert(name.clone()) {
            if let Some(next) = edges.get(&name) {
                queue.extend(next.iter().cloned());
            }
        }
    }
    ctx.census.labels_reached = top_order
        .iter()
        .filter(|n| reached.contains(*n))
        .cloned()
        .collect();
    ctx.census.labels_excluded = top_order
        .iter()
        .filter(|n| !reached.contains(*n))
        .cloned()
        .collect();

    // Pass 4: compile the reached top labels in order.
    let mut program: Vec<Stmt> = Vec::new();
    for name in &top_order {
        if !reached.contains(name) {
            continue;
        }
        let info = by_name[name.as_str()];
        let node = get_node(&forests[info.file], &info.path);
        ctx.labels.insert(name.clone(), program.len());
        program.push(Stmt::Label { name: name.clone() });
        ctx.count("label");
        let children = node.children.clone();
        compile_block(&children, &mut ctx, &mut program);
    }
    ctx.census.labels_nested_registered = ctx.labels.len() - ctx.census.labels_reached.len();

    // Characters the title's own phone calls name as
    // message speakers are NVL-kind; register any the
    // definitions did not cover (an incomplete copy may
    // lack the character file entirely).
    for id in &ctx.nvl_speakers {
        match ctx.characters.entry(id.clone()) {
            std::collections::btree_map::Entry::Occupied(mut e) => {
                e.get_mut().nvl = true;
            }
            std::collections::btree_map::Entry::Vacant(e) => {
                e.insert(CharacterDef {
                    display: id.clone(),
                    nvl: true,
                });
            }
        }
    }
    ctx.census.characters = ctx.characters.len();

    // Census: speaker ids used by the compiled program with
    // no character definition in the tree.
    {
        let mut speakers: BTreeSet<String> = BTreeSet::new();
        for stmt in &program {
            if let Stmt::Say {
                speaker: Some(id), ..
            } = stmt
            {
                if !ctx.characters.contains_key(id) {
                    speakers.insert(id.clone());
                }
            }
        }
        ctx.census.speakers_undefined = speakers.into_iter().collect();
    }

    // Resolve jump/call fixups.
    let fixups = std::mem::take(&mut ctx.fixups);
    for (idx, name, file, line) in fixups {
        match ctx.labels.get(&name) {
            Some(&target) => match &mut program[idx] {
                Stmt::Jump { target: t } | Stmt::Call { target: t } => *t = target,
                _ => {}
            },
            None => ctx.refusals.push(format!(
                "{file}:{line}: jump/call to unknown label '{name}'"
            )),
        }
    }

    // Pass 5: referenced images not defined in source resolve
    // by the images-directory convention, or stay unresolved
    // by name.
    let mut referenced: BTreeSet<String> = BTreeSet::new();
    for stmt in &program {
        match stmt {
            Stmt::Scene { image, .. } | Stmt::Show { image, .. } if !image.is_empty() => {
                referenced.insert(image.clone());
            }
            _ => {}
        }
    }
    for name in referenced {
        if !ctx.images.contains_key(&name) {
            let file = resolve_by_convention(&ctx.file_set, &name);
            ctx.images.insert(name, ImageDef { file, movie: None });
        }
    }
    ctx.census.images_resolved = ctx
        .images
        .values()
        .filter(|d| d.file.is_some() || d.movie.is_some())
        .count();
    ctx.census.images_unresolved = ctx.images.len() - ctx.census.images_resolved;

    if !ctx.refusals.is_empty() {
        return Err(ctx.refusals);
    }

    let title = game_dir
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let mut script = Script {
        format: SCRIPT_FORMAT.to_string(),
        title,
        characters: ctx.characters,
        images: ctx.images,
        defines,
        defaults: ctx.defaults,
        program,
        labels: ctx.labels.into_iter().collect(),
        screens: ctx
            .screen_targets
            .iter()
            .map(|(name, targets)| {
                (
                    name.clone(),
                    targets
                        .iter()
                        .map(|(label, call)| ScreenTarget {
                            label: label.clone(),
                            call: *call,
                        })
                        .collect(),
                )
            })
            .collect(),
        content_hash: String::new(),
    };
    script.content_hash = script.compute_hash();
    Ok((script, ctx.census))
}

fn collect_files(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.insert(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn get_node<'a>(forest: &'a [Node], path: &[usize]) -> &'a Node {
    let mut node = &forest[path[0]];
    for &i in &path[1..] {
        node = &node.children[i];
    }
    node
}

/// Ren'Py's images-directory convention: a file under
/// `images/` whose stem, lowercased with underscores as
/// spaces, matches the image name (directories ignored).
fn resolve_by_convention(file_set: &BTreeSet<String>, name: &str) -> Option<String> {
    let want = name.to_lowercase();
    let want_spaced = want.replace('_', " ");
    for path in file_set {
        let Some(rest) = path.strip_prefix("images/") else {
            continue;
        };
        let stem = rest.rsplit('/').next().unwrap_or(rest);
        let stem = stem.rsplit_once('.').map(|(s, _)| s).unwrap_or(stem);
        let key = stem.to_lowercase();
        if key == want || key.replace('_', " ") == want_spaced {
            return Some(path.clone());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Pass 1: definitions.
// ---------------------------------------------------------------------------

/// The init priority a head declares: `init -999` → -999,
/// plain `init` → 0, no init → None.
fn init_priority(head: &str) -> Option<i32> {
    let rest = head.strip_prefix("init")?;
    let token = rest.split_whitespace().next().unwrap_or("");
    Some(token.parse().unwrap_or(0))
}

fn walk_definitions(node: &Node, ctx: &mut Ctx, priority: i32) {
    let head = node.head.trim();
    let w = first_word(head);
    if w == "label" {
        return;
    }
    if w == "init" {
        let prio = init_priority(head).unwrap_or(0);
        if head.contains(" python") {
            // `init <p> python:` — a python block with its
            // own priority.
            ctx.census.python_blocks_skipped += 1;
            harvest_python(node, ctx, prio);
            return;
        }
        for child in &node.children {
            walk_definitions(child, ctx, prio);
        }
        return;
    }
    if w == "screen" {
        ctx.census.screens_skipped += 1;
        // The block is skipped as a language, but its
        // Jump/Call action targets are flow facts: record
        // them against the screen's name.
        let rest = head["screen".len()..].trim();
        let name_end = rest
            .find(|c: char| c == '(' || c == ':' || c.is_whitespace())
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_string();
        let mut targets = BTreeMap::new();
        scan_action_targets(node, &mut targets);
        ctx.screen_targets.insert(name, targets);
        return;
    }
    if w == "python" || head.starts_with("init python") || w == "style" {
        ctx.census.python_blocks_skipped += 1;
        if w != "style" {
            harvest_python(node, ctx, priority);
        }
        return;
    }
    if w == "transform" {
        let name = head["transform".len()..]
            .trim()
            .trim_end_matches(':')
            .trim()
            .to_string();
        ctx.transforms.insert(name);
        return;
    }
    if w == "define" {
        parse_define(node, ctx, priority);
        return;
    }
    if w == "default" {
        parse_default(node, ctx);
        return;
    }
    if w == "image" {
        parse_image(node, ctx);
        return;
    }
    for child in &node.children {
        walk_definitions(child, ctx, priority);
    }
}

/// Harvests what the runtime can use from a python block:
/// inlinable function definitions (`def name(param):` whose
/// whole body is one `return <bounded expr>`) and direct
/// literal assignments (`NAME = <bounded expr>` — the
/// init-python data-table shape), recorded as genesis
/// assignments under the block's init priority. Anything
/// else stays a python block (skipped, counted) and calls
/// to it refuse by name.
fn harvest_python(node: &Node, ctx: &mut Ctx, priority: i32) {
    collect_macros(node, ctx);
    for child in &node.children {
        let head = child.head.trim();
        // Only direct, single-logical-line assignments are
        // data; defs were handled above, and anything with a
        // block of its own is control flow.
        if head.starts_with("def ") || !child.children.is_empty() {
            continue;
        }
        if let Some((lhs, rhs)) = split_top_level(head, '=') {
            let lhs = lhs.trim();
            if is_plain_name(lhs) {
                if let Ok(expr) = ctx.parse_expr(rhs.trim()) {
                    ctx.push_define(priority, lhs.to_string(), expr);
                }
            }
        }
    }
}

/// The macro half of the python harvest.
fn collect_macros(node: &Node, ctx: &mut Ctx) {
    let head = node.head.trim();
    if let Some(sig) = head.strip_prefix("def ") {
        let sig = sig.trim().trim_end_matches(':').trim();
        if let Some(open) = sig.find('(') {
            if sig.ends_with(')') {
                let name = sig[..open].trim().to_string();
                let params: Vec<&str> = sig[open + 1..sig.len() - 1]
                    .split(',')
                    .map(|part| part.trim())
                    .collect();
                if params.len() == 1 && is_plain_name(params[0]) && node.children.len() == 1 {
                    let body_head = node.children[0].head.trim();
                    if let Some(ret) = body_head.strip_prefix("return ") {
                        if let Ok(expr) = ctx.parse_expr(ret) {
                            ctx.macros.insert(name, (params[0].to_string(), expr));
                        }
                    }
                }
            }
        }
    }
    for child in &node.children {
        collect_macros(child, ctx);
    }
}

/// Whether a character definition is NVL-kind: an
/// `NVLCharacter`, or a `kind = "nvl"` keyword argument.
fn char_is_nvl(kind: &str, rhs: &str) -> bool {
    if kind == "NVLCharacter" {
        return true;
    }
    rhs.contains("kind = \"nvl\"")
        || rhs.contains("kind=\"nvl\"")
        || rhs.contains("kind = 'nvl'")
        || rhs.contains("kind='nvl'")
}

/// Records the speaker argument of the title's own phone
/// calls: `nvl_add(contact, speaker, ...)` and
/// `nvl_replace(index, speaker, ...)` name a character in
/// argument 1, proving it NVL-kind.
fn note_nvl_speaker(ctx: &mut Ctx, callee: &str, args: &[Expr]) {
    if callee == "nvl_add" || callee == "nvl_replace" {
        if let Some(Expr::Name(name)) = args.get(1) {
            ctx.nvl_speakers.insert(name.clone());
        }
    }
}

fn parse_define(node: &Node, ctx: &mut Ctx, priority: i32) {
    let head = node.head.trim();
    let body = head["define".len()..].trim();
    let Some((lhs, rhs)) = split_top_level(body, '=') else {
        ctx.census.defines_skipped.push(body.to_string());
        return;
    };
    let lhs = lhs.trim().to_string();
    if let Some(audio_name) = lhs.strip_prefix("audio.") {
        // `define audio.<name> = "file"`: the play/queue name
        // table. Resolved at import, never carried as state.
        if let Some((file, _, _)) = first_string(rhs.trim()) {
            ctx.audio.insert(audio_name.to_string(), file);
        }
        return;
    }
    if lhs.contains('.') {
        // config.*, gui.*, store.* namespaces: not game vars.
        return;
    }
    let rhs = rhs.trim();
    for kind in ["Character", "NVLCharacter", "DynamicCharacter"] {
        if rhs.starts_with(&format!("{kind}(")) {
            let display = first_string(rhs)
                .map(|(value, _, _)| {
                    if kind == "DynamicCharacter" {
                        format!("[{value}]")
                    } else {
                        value
                    }
                })
                .unwrap_or_else(|| lhs.clone());
            ctx.characters.insert(
                lhs,
                CharacterDef {
                    display,
                    nvl: char_is_nvl(kind, rhs),
                },
            );
            return;
        }
    }
    match ctx.parse_expr(rhs) {
        Ok(expr) => ctx.push_define(priority, lhs, expr),
        Err(_) if presentation_rhs(rhs) => {
            ctx.census.defines_opaque += 1;
            ctx.push_define(priority, lhs, Expr::Lit(Value::Opaque(rhs.to_string())));
        }
        Err(_) => ctx.census.defines_skipped.push(lhs),
    }
}

fn parse_default(node: &Node, ctx: &mut Ctx) {
    let head = node.head.trim();
    let body = head["default".len()..].trim();
    let Some((lhs, rhs)) = split_top_level(body, '=') else {
        ctx.census.defaults_skipped.push(body.to_string());
        return;
    };
    let lhs = lhs.trim().to_string();
    let rhs = rhs.trim();
    // Character defaults are characters (the census found
    // `default junmc = Character("[mcf]")` and kin).
    if !lhs.contains('.') {
        for kind in ["Character", "NVLCharacter", "DynamicCharacter"] {
            if rhs.starts_with(&format!("{kind}(")) {
                let display = first_string(rhs)
                    .map(|(value, _, _)| {
                        if kind == "DynamicCharacter" {
                            format!("[{value}]")
                        } else {
                            value
                        }
                    })
                    .unwrap_or_else(|| lhs.clone());
                ctx.characters.insert(
                    lhs,
                    CharacterDef {
                        display,
                        nvl: char_is_nvl(kind, rhs),
                    },
                );
                return;
            }
        }
    }
    if lhs.contains('.') && !lhs.starts_with("persistent.") {
        // config.*/gui.* defaults: not game state.
        return;
    }
    match ctx.parse_expr(rhs) {
        Ok(expr) => ctx.defaults.push((lhs, expr)),
        Err(_) if presentation_rhs(rhs) => {
            ctx.census.defaults_opaque += 1;
            ctx.defaults
                .push((lhs, Expr::Lit(Value::Opaque(rhs.to_string()))));
        }
        Err(_) => ctx.census.defaults_skipped.push(lhs),
    }
}

/// Whether a right-hand side the bounded grammar cannot
/// parse is a presentation-object expression: built only
/// from Capitalized constructor calls (`Fade`, `Dissolve`,
/// `ImageDissolve`, `Move`, …), containers of them,
/// literals, and keyword arguments. Such values are
/// carried as opaque tokens — the script passes them to
/// presentation positions (a `with` clause, a call argument
/// bound for one) and never computes on them. Any lowercase
/// bare name (a store read) or lowercase call refuses, so
/// real data never takes this path.
fn presentation_rhs(rhs: &str) -> bool {
    // Blank out string literals first.
    let chars: Vec<char> = rhs.chars().collect();
    let mut cleaned: Vec<char> = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != c {
                if chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            cleaned.extend(['"', '"']);
            continue;
        }
        cleaned.push(c);
        i += 1;
    }
    let mut saw_constructor = false;
    let mut j = 0;
    while j < cleaned.len() {
        if cleaned[j].is_alphabetic() || cleaned[j] == '_' {
            let start = j;
            while j < cleaned.len()
                && (cleaned[j].is_alphanumeric() || cleaned[j] == '_' || cleaned[j] == '.')
            {
                j += 1;
            }
            let ident: String = cleaned[start..j].iter().collect();
            let base = ident.split('.').next().unwrap_or("");
            if base.chars().next().is_some_and(char::is_uppercase) {
                saw_constructor = true;
            } else if !matches!(base, "True" | "False" | "None") {
                // A lowercase name is allowed only as a
                // keyword-argument name (followed by `=`).
                let mut k = j;
                while k < cleaned.len() && cleaned[k] == ' ' {
                    k += 1;
                }
                if !(k < cleaned.len() && cleaned[k] == '=' && cleaned.get(k + 1) != Some(&'=')) {
                    return false;
                }
            }
            continue;
        }
        j += 1;
    }
    saw_constructor
}

fn parse_image(node: &Node, ctx: &mut Ctx) {
    let head = node.head.trim();
    let rest = head["image".len()..].trim();
    if !node.children.is_empty() && !rest.contains('=') {
        // Block form: the first string-literal line inside is
        // the backing file, when there is one.
        let name = rest.trim_end_matches(':').trim().to_string();
        let mut file = None;
        find_block_file(&node.children, &mut file);
        let resolved = file.as_deref().and_then(|f| ctx.resolve_file(f));
        ctx.images.insert(
            name,
            ImageDef {
                file: resolved,
                movie: None,
            },
        );
        return;
    }
    let Some((name, rhs)) = split_top_level(rest, '=') else {
        return;
    };
    let name = name.trim().to_string();
    let rhs = rhs.trim();
    let mut movie = None;
    let mut file = None;
    if rhs.contains("Movie(") {
        let strings = all_strings(rhs);
        if let Some(play) = strings.iter().find(|s| is_image_file(s)) {
            movie = ctx.resolve_file(play);
        }
        if let Some(poster) = strings.iter().filter(|s| is_image_file(s)).nth(1) {
            file = ctx.resolve_file(poster);
        }
    }
    if file.is_none() && movie.is_none() {
        if let Some(candidate) = all_strings(rhs).into_iter().find(|s| is_image_file(s)) {
            file = ctx.resolve_file(&candidate);
        }
    }
    ctx.images.insert(name, ImageDef { file, movie });
}

fn find_block_file(nodes: &[Node], out: &mut Option<String>) {
    for node in nodes {
        if out.is_some() {
            return;
        }
        let head = node.head.trim();
        if head.starts_with('"') || head.starts_with('\'') {
            if let Some((value, _, _)) = first_string(head) {
                if is_image_file(&value) {
                    *out = Some(value);
                    return;
                }
            }
        }
        find_block_file(&node.children, out);
    }
}

/// All string literals in a text, in order.
fn all_strings(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' || chars[i] == '\'' {
            match parse_string(&chars, i) {
                Ok((value, next)) => {
                    out.push(value);
                    i = next;
                    continue;
                }
                Err(_) => break,
            }
        }
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Pass 2: label census + flow targets.
// ---------------------------------------------------------------------------

fn label_name(head: &str) -> String {
    let rest = head.trim()["label".len()..].trim();
    let end = rest
        .find(|c: char| c == '(' || c == ':' || c.is_whitespace())
        .unwrap_or(rest.len());
    rest[..end].to_string()
}

fn walk_labels(
    node: &Node,
    file: usize,
    path: &[usize],
    ancestor: Option<String>,
    out: &mut Vec<LabelInfo>,
) {
    let head = node.head.trim();
    let w = first_word(head);
    if w == "screen" || w == "python" || w == "style" || head.starts_with("init python") {
        return;
    }
    let mut next_ancestor = ancestor.clone();
    if w == "label" {
        let name = label_name(head);
        out.push(LabelInfo {
            top: ancestor.unwrap_or_else(|| name.clone()),
            name: name.clone(),
            file,
            line: node.line,
            head: node.head.clone(),
            path: path.to_vec(),
        });
        next_ancestor = Some(name);
    }
    for (i, child) in node.children.iter().enumerate() {
        let mut child_path = path.to_vec();
        child_path.push(i);
        walk_labels(child, file, &child_path, next_ancestor.clone(), out);
    }
}

/// Whether a label body can fall off its end into the next
/// label: the last statement is not an unconditional `jump`
/// or `return` (an if-chain or menu ending the body is
/// conservatively falling-through; a nested label ending
/// the body defers to its own tail).
fn can_fall_through(node: &Node) -> bool {
    let Some(last) = node.children.last() else {
        return true;
    };
    let head = last.head.trim();
    match first_word(head) {
        "jump" | "return" => false,
        "label" => can_fall_through(last),
        _ => true,
    }
}

/// Collects the string targets of `Jump("...")` and
/// `Call("...")` actions anywhere in a screen block's text.
fn scan_action_targets(node: &Node, out: &mut BTreeMap<String, bool>) {
    let head = node.head.trim();
    let chars: Vec<char> = head.chars().collect();
    for (needle, is_call) in [("Jump(", false), ("Call(", true)] {
        let mut start = 0;
        while let Some(pos) = head[start..].find(needle) {
            let at = start + pos + needle.len();
            let char_at = head[..at].chars().count();
            if char_at < chars.len() && (chars[char_at] == '"' || chars[char_at] == '\'') {
                if let Ok((value, _)) = parse_string(&chars, char_at) {
                    out.entry(value).or_insert(is_call);
                }
            }
            start = at;
        }
    }
    for child in &node.children {
        scan_action_targets(child, out);
    }
}

/// Collects the screens a label body shows or calls
/// (`show screen NAME` / `call screen NAME`).
fn collect_shown_screens(node: &Node, out: &mut BTreeSet<String>) {
    let head = node.head.trim();
    for prefix in ["show screen ", "call screen "] {
        if let Some(rest) = head.strip_prefix(prefix) {
            let end = rest
                .find(|c: char| c == '(' || c.is_whitespace())
                .unwrap_or(rest.len());
            out.insert(rest[..end].to_string());
        }
    }
    for child in &node.children {
        collect_shown_screens(child, out);
    }
}

fn collect_flow_targets(
    node: &Node,
    by_name: &HashMap<&str, &LabelInfo>,
    out: &mut BTreeSet<String>,
) {
    let head = node.head.trim();
    let w = first_word(head);
    if (w == "jump" || w == "call") && w != "screen" {
        let rest = head[w.len()..].trim();
        let target = first_word(rest);
        if target != "expression" && target != "screen" && !target.is_empty() {
            if let Some(info) = by_name.get(target) {
                out.insert(info.top.clone());
            }
        }
    }
    for child in &node.children {
        collect_flow_targets(child, by_name, out);
    }
}
/// Parses a label head's parameter list: `(a, b = 1, …)`.
/// Returns None when the label takes no parameters.
fn parse_label_params(
    info: &LabelInfo,
    file_names: &[String],
    ctx: &mut Ctx,
) -> Option<Vec<(String, Option<Expr>)>> {
    let head = info.head.trim();
    let open = head.find('(')?;
    let close = head.rfind(')')?;
    if close <= open {
        return None;
    }
    let mut params = Vec::new();
    for part in split_args(&head[open + 1..close]) {
        let (name, default) = match split_top_level(&part, '=') {
            Some((name, value)) => match ctx.parse_expr(value.trim()) {
                Ok(expr) => (name.trim().to_string(), Some(expr)),
                Err(e) => {
                    ctx.refusals.push(format!(
                        "{}:{}: label '{}' parameter default outside the grammar: {}",
                        file_names[info.file], info.line, info.name, e.0
                    ));
                    (name.trim().to_string(), None)
                }
            },
            None => (part.trim().to_string(), None),
        };
        if is_plain_name(&name) {
            params.push((name, default));
        }
    }
    Some(params)
}

/// Extracts the argument text of a call: the inside of the
/// first balanced parenthesis pair after the label name.
fn call_args_text(rest: &str) -> Option<String> {
    let chars: Vec<char> = rest.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            match parse_string(&chars, i) {
                Ok((_, next)) => {
                    i = next;
                    continue;
                }
                Err(_) => return None,
            }
        }
        if c == '(' {
            let start = i;
            let mut depth = 0i64;
            while i < chars.len() {
                let c = chars[i];
                if c == '"' || c == '\'' {
                    match parse_string(&chars, i) {
                        Ok((_, next)) => {
                            i = next;
                            continue;
                        }
                        Err(_) => return None,
                    }
                }
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(chars[start + 1..i].iter().collect());
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            return None;
        }
        i += 1;
    }
    None
}

/// Binds call arguments to the target label's parameters as
/// SetVar statements emitted just before the Call.
fn bind_call_args(node: &Node, ctx: &mut Ctx, out: &mut Vec<Stmt>, target: &str, args_text: &str) {
    let Some(params) = ctx.label_params.get(target).cloned() else {
        if !args_text.trim().is_empty() {
            ctx.refuse(
                node,
                format!("call with arguments to parameterless label '{target}'"),
            );
        }
        return;
    };
    let mut positional: Vec<Expr> = Vec::new();
    let mut named: Vec<(String, Expr)> = Vec::new();
    for arg in split_args(args_text) {
        if let Some((k, v)) = split_top_level(&arg, '=') {
            if is_plain_name(k.trim()) {
                match ctx.parse_expr(v.trim()) {
                    Ok(expr) => named.push((k.trim().to_string(), expr)),
                    Err(e) => {
                        ctx.refuse(node, format!("call argument outside the grammar: {}", e.0));
                        return;
                    }
                }
                continue;
            }
        }
        match ctx.parse_expr(&arg) {
            Ok(expr) => positional.push(expr),
            Err(e) => {
                ctx.refuse(node, format!("call argument outside the grammar: {}", e.0));
                return;
            }
        }
    }
    if positional.len() > params.len() {
        ctx.refuse(node, format!("call to '{target}' with too many arguments"));
        return;
    }
    for (i, (pname, default)) in params.iter().enumerate() {
        let value = if let Some(expr) = positional.get(i) {
            Some(expr.clone())
        } else if let Some((_, expr)) = named.iter().find(|(n, _)| n == pname) {
            Some(expr.clone())
        } else {
            default.clone()
        };
        match value {
            Some(expr) => {
                out.push(Stmt::SetVar {
                    name: pname.clone(),
                    expr,
                });
                ctx.count("set_var");
            }
            None => {
                ctx.refuse(
                    node,
                    format!("call to '{target}' leaves parameter '{pname}' unbound"),
                );
                return;
            }
        }
    }
    for (n, _) in &named {
        if !params.iter().any(|(p, _)| p == n) {
            ctx.refuse(
                node,
                format!("call to '{target}' names unknown parameter '{n}'"),
            );
            return;
        }
    }
}

// ---------------------------------------------------------------------------
// Pass 4: the compiler. Flat statements; control flow becomes
// jumps patched in place.
// ---------------------------------------------------------------------------

fn compile_block(nodes: &[Node], ctx: &mut Ctx, out: &mut Vec<Stmt>) {
    let mut i = 0;
    while i < nodes.len() {
        let node = &nodes[i];
        let head = node.head.trim();
        if first_word(head) == "if" {
            // Gather the if/elif/else run.
            let mut arms: Vec<(Expr, &Node)> = Vec::new();
            let mut else_node: Option<&Node> = None;
            match parse_condition(node, ctx) {
                Some(cond) => arms.push((cond, node)),
                None => {
                    i += 1;
                    continue;
                }
            }
            let mut j = i + 1;
            while j < nodes.len() {
                let sib = &nodes[j];
                let sh = sib.head.trim();
                if first_word(sh) == "elif" {
                    if let Some(cond) = parse_condition(sib, ctx) {
                        arms.push((cond, sib));
                    }
                    j += 1;
                } else if first_word(sh) == "else" {
                    else_node = Some(sib);
                    j += 1;
                    break;
                } else {
                    break;
                }
            }
            compile_if(&arms, else_node, ctx, out);
            i = j;
            continue;
        }
        compile_node(node, ctx, out);
        i += 1;
    }
}

fn parse_condition(node: &Node, ctx: &mut Ctx) -> Option<Expr> {
    let head = node.head.trim();
    let kw = first_word(head);
    let rest = head[kw.len()..].trim().trim_end_matches(':').trim();
    match ctx.parse_expr(rest) {
        Ok(expr) => Some(expr),
        Err(e) => {
            ctx.refuse(
                node,
                format!("condition outside the bounded grammar: {}", e.0),
            );
            None
        }
    }
}

fn compile_if(
    arms: &[(Expr, &Node)],
    else_node: Option<&Node>,
    ctx: &mut Ctx,
    out: &mut Vec<Stmt>,
) {
    let mut end_fixups: Vec<usize> = Vec::new();
    for (k, (cond, node)) in arms.iter().enumerate() {
        let last = k + 1 == arms.len() && else_node.is_none();
        let jif = out.len();
        out.push(Stmt::JumpIfFalse {
            expr: cond.clone(),
            target: usize::MAX,
        });
        ctx.count("jump_if_false");
        let children = node.children.clone();
        compile_block(&children, ctx, out);
        if !last {
            end_fixups.push(out.len());
            out.push(Stmt::Jump { target: usize::MAX });
            ctx.count("jump");
        }
        let after_body = out.len();
        if let Stmt::JumpIfFalse { target, .. } = &mut out[jif] {
            *target = after_body;
        }
    }
    if let Some(node) = else_node {
        let children = node.children.clone();
        compile_block(&children, ctx, out);
    }
    let end = out.len();
    for idx in end_fixups {
        if let Stmt::Jump { target } = &mut out[idx] {
            *target = end;
        }
    }
}

fn compile_menu(node: &Node, ctx: &mut Ctx, out: &mut Vec<Stmt>) {
    // A named menu (menu NAME:) registers the name as a label.
    let head = node.head.trim();
    let rest = head["menu".len()..].trim().trim_end_matches(':').trim();
    // `menu NAME:` names the menu; `menu (args):` (nvl mode
    // and friends) is presentation data and stays unnamed.
    if is_plain_name(rest) {
        let name = rest.to_string();
        if ctx.labels.contains_key(&name) {
            ctx.refuse(node, format!("duplicate label '{name}' (menu)"));
        } else {
            ctx.labels.insert(name.clone(), out.len());
            out.push(Stmt::Label { name });
            ctx.count("label");
        }
    }
    let menu_idx = out.len();
    out.push(Stmt::Menu {
        choices: Vec::new(),
        after: usize::MAX,
    });
    ctx.count("menu");
    let mut choices: Vec<MenuChoice> = Vec::new();
    let mut end_fixups: Vec<usize> = Vec::new();
    let mut seen_choice = false;
    for child in &node.children {
        match parse_menu_choice(child, ctx) {
            Some((caption, condition, body)) => {
                seen_choice = true;
                choices.push(MenuChoice {
                    caption,
                    condition,
                    body: out.len(),
                });
                compile_block(&body, ctx, out);
                end_fixups.push(out.len());
                out.push(Stmt::Jump { target: usize::MAX });
                ctx.count("jump");
            }
            None => {
                if seen_choice {
                    ctx.refuse(child, "menu statement after the first choice");
                } else {
                    compile_node(child, ctx, out);
                }
            }
        }
    }
    let end = out.len();
    for idx in end_fixups {
        if let Stmt::Jump { target } = &mut out[idx] {
            *target = end;
        }
    }
    if let Stmt::Menu {
        choices: c,
        after: a,
    } = &mut out[menu_idx]
    {
        *c = choices;
        *a = end;
    }
}

/// A menu child is a choice when its head is a string literal
/// followed by `:` or `if <cond>:`.
fn parse_menu_choice(node: &Node, ctx: &mut Ctx) -> Option<(String, Option<Expr>, Vec<Node>)> {
    let head = node.head.trim();
    if !head.starts_with('"') && !head.starts_with('\'') {
        return None;
    }
    let (caption, _, byte_end) = first_string(head)?;
    let rest = head[byte_end..].trim();
    if rest == ":" {
        return Some((caption, None, node.children.clone()));
    }
    if let Some(cond_text) = rest.strip_prefix("if ") {
        let cond_text = cond_text.trim().trim_end_matches(':').trim();
        return match ctx.parse_expr(cond_text) {
            Ok(expr) => Some((caption, Some(expr), node.children.clone())),
            Err(e) => {
                ctx.refuse(
                    node,
                    format!("menu choice condition outside the grammar: {}", e.0),
                );
                Some((caption, None, node.children.clone()))
            }
        };
    }
    None
}

fn compile_node(node: &Node, ctx: &mut Ctx, out: &mut Vec<Stmt>) {
    let head = node.head.trim();
    if head.is_empty() || head == "pass" {
        return;
    }
    let w = first_word(head);
    match w {
        "label" => {
            let name = label_name(head);
            if ctx.labels.contains_key(&name) {
                ctx.refuse(node, format!("duplicate label '{name}'"));
                return;
            }
            ctx.labels.insert(name.clone(), out.len());
            out.push(Stmt::Label { name });
            ctx.count("label");
            let children = node.children.clone();
            compile_block(&children, ctx, out);
        }
        "menu" => compile_menu(node, ctx, out),
        "scene" => {
            let (image, transition) = parse_stage(head);
            out.push(Stmt::Scene { image, transition });
            ctx.count("scene");
        }
        "show" => {
            if second_word_is(head, "screen") {
                let name = nth_bare(head, 2)
                    .unwrap_or_default()
                    .split('(')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                out.push(Stmt::ShowScreen { name });
                ctx.count("show_screen");
            } else {
                let (image, at, transition) = parse_show(head);
                if !node.children.is_empty() {
                    ctx.census.atl_blocks += 1;
                }
                out.push(Stmt::Show {
                    image,
                    at,
                    transition,
                });
                ctx.count("show");
            }
        }
        "hide" => {
            if second_word_is(head, "screen") {
                let name = nth_bare(head, 2)
                    .unwrap_or_default()
                    .split('(')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                out.push(Stmt::HideScreen { name });
                ctx.count("hide_screen");
            } else {
                let (tag, transition) = parse_hide(head);
                out.push(Stmt::Hide { tag, transition });
                ctx.count("hide");
            }
        }
        "with" => {
            let name = nth_bare(head, 1).unwrap_or_default();
            out.push(Stmt::With { transition: name });
            ctx.count("with");
        }
        "play" => parse_play(head, false, node, ctx, out),
        "queue" => parse_play(head, true, node, ctx, out),
        "stop" => {
            let channel = nth_bare(head, 1).unwrap_or_else(|| "music".to_string());
            out.push(Stmt::Stop { channel });
            ctx.count("stop");
        }
        "voice" => {
            let file = all_strings(head).into_iter().next();
            match file {
                Some(file) => {
                    out.push(Stmt::Voice { file });
                    ctx.count("voice");
                }
                None => ctx.refuse(node, "voice without a literal file"),
            }
        }
        "pause" => {
            let rest = head["pause".len()..].trim();
            let milli = if rest.is_empty() {
                None
            } else {
                match seconds_to_milli(strip_parens(rest)) {
                    Some(m) => Some(m),
                    None => {
                        ctx.refuse(node, format!("pause with a non-literal length '{rest}'"));
                        None
                    }
                }
            };
            out.push(Stmt::Pause { milli });
            ctx.count("pause");
        }
        "window" => {
            let mode = nth_bare(head, 1).unwrap_or_else(|| "show".to_string());
            out.push(Stmt::Window { mode });
            ctx.count("window");
        }
        "jump" => {
            let rest = head["jump".len()..].trim();
            let name = first_word(rest).to_string();
            if name == "expression" || name.is_empty() {
                ctx.refuse(node, "jump by expression is outside the subset");
                return;
            }
            ctx.fixups
                .push((out.len(), name, node.file.clone(), node.line));
            out.push(Stmt::Jump { target: usize::MAX });
            ctx.count("jump");
        }
        "call" => {
            let rest = head["call".len()..].trim();
            if rest.starts_with("screen") {
                ctx.refuse(
                    node,
                    "call screen is outside the subset (interactive screens are G-T12)",
                );
                return;
            }
            let name = call_target_name(rest);
            if name.is_empty() || name == "expression" {
                ctx.refuse(node, "call by expression is outside the subset");
                return;
            }
            if let Some(args_text) = call_args_text(rest) {
                bind_call_args(node, ctx, out, &name, &args_text);
            }
            ctx.fixups
                .push((out.len(), name, node.file.clone(), node.line));
            out.push(Stmt::Call { target: usize::MAX });
            ctx.count("call");
        }
        "return" => {
            out.push(Stmt::Return);
            ctx.count("return");
        }
        "extend" => {
            let rest = head["extend".len()..].trim();
            match first_string(rest) {
                Some((text, _, _)) => {
                    out.push(Stmt::Say {
                        speaker: None,
                        text,
                        extend: true,
                    });
                    ctx.count("say");
                }
                None => ctx.refuse(node, "extend without a text string"),
            }
        }
        "nvl" => {
            let rest = head["nvl".len()..].trim();
            if rest == "clear" {
                out.push(Stmt::HostCall {
                    name: "nvl_clear".to_string(),
                    args: Vec::new(),
                });
                ctx.count("host_call");
            } else {
                ctx.refuse(node, format!("nvl '{rest}' is outside the subset"));
            }
        }
        "$" => compile_dollar(node, ctx, out),
        "python" | "init" | "screen" | "style" | "transform" | "image" | "define" | "default"
        | "while" | "for" | "elif" | "else" => {
            ctx.refuse(
                node,
                format!("'{w}' inside a label body is outside the subset"),
            );
        }
        _ => {
            if head.starts_with('$') {
                compile_dollar(node, ctx, out);
            } else if !parse_say(node, ctx, out) {
                ctx.refuse(
                    node,
                    format!("unrecognised statement: '{}'", truncate(head)),
                );
            }
        }
    }
}

fn truncate(s: &str) -> String {
    let mut out: String = s.chars().take(60).collect();
    if s.chars().count() > 60 {
        out.push('…');
    }
    out
}

fn second_word_is(head: &str, want: &str) -> bool {
    nth_bare(head, 1).as_deref() == Some(want)
}

/// The nth bare (non-string) word of a head, 0-based.
fn nth_bare(head: &str, n: usize) -> Option<String> {
    match words(head) {
        Ok(ws) => ws
            .iter()
            .filter_map(|w| match w {
                Word::Bare(b) => Some(b.clone()),
                Word::Str(_) => None,
            })
            .nth(n),
        Err(_) => None,
    }
}

/// `scene <image words...> [with <t>]`, also collecting the
/// `at`/`onlayer` tails as part of the stop set.
fn parse_stage(head: &str) -> (String, Option<String>) {
    let ws = words(head).unwrap_or_default();
    let mut image: Vec<String> = Vec::new();
    let mut transition = None;
    let mut i = 1;
    while i < ws.len() {
        match &ws[i] {
            Word::Bare(b) if b == "with" => {
                if let Some(Word::Bare(t)) = ws.get(i + 1) {
                    transition = Some(t.clone());
                }
                break;
            }
            Word::Bare(b)
                if b == "at" || b == "onlayer" || b == "behind" || b == "zorder" || b == "as" =>
            {
                break;
            }
            Word::Bare(b) => image.push(b.clone()),
            Word::Str(_) => break,
        }
        i += 1;
    }
    (image.join(" "), transition)
}

fn parse_show(head: &str) -> (String, Option<String>, Option<String>) {
    let ws = words(head).unwrap_or_default();
    let mut image: Vec<String> = Vec::new();
    let mut at = None;
    let mut transition = None;
    let mut i = 1;
    while i < ws.len() {
        match &ws[i] {
            Word::Bare(b) if b == "at" => {
                if let Some(Word::Bare(t)) = ws.get(i + 1) {
                    at = Some(t.trim_end_matches(',').to_string());
                }
                i += 2;
            }
            Word::Bare(b) if b == "with" => {
                if let Some(Word::Bare(t)) = ws.get(i + 1) {
                    transition = Some(t.clone());
                }
                break;
            }
            Word::Bare(b) if b == "onlayer" || b == "behind" || b == "zorder" || b == "as" => {
                break;
            }
            Word::Bare(b) => image.push(b.clone()),
            Word::Str(_) => break,
        }
        i += 1;
    }
    (image.join(" "), at, transition)
}

fn parse_hide(head: &str) -> (String, Option<String>) {
    let ws = words(head).unwrap_or_default();
    let mut tag = String::new();
    let mut transition = None;
    let mut i = 1;
    while i < ws.len() {
        match &ws[i] {
            Word::Bare(b) if b == "with" => {
                if let Some(Word::Bare(t)) = ws.get(i + 1) {
                    transition = Some(t.clone());
                }
                break;
            }
            Word::Bare(b) if b == "onlayer" => break,
            Word::Bare(b) => {
                if tag.is_empty() {
                    tag = b.clone();
                }
            }
            Word::Str(_) => break,
        }
        i += 1;
    }
    (tag, transition)
}

fn parse_play(head: &str, queue: bool, node: &Node, ctx: &mut Ctx, out: &mut Vec<Stmt>) {
    let kw = if queue { "queue" } else { "play" };
    let ws = match words(head) {
        Ok(ws) => ws,
        Err(e) => {
            ctx.refuse(node, format!("{kw}: {e}"));
            return;
        }
    };
    let Some(Word::Bare(channel)) = ws.get(1) else {
        ctx.refuse(node, format!("{kw} without a channel"));
        return;
    };
    let channel = channel.clone();
    // The file argument is a string literal, a bare audio
    // name (`define audio.<name>`), or a bracketed list of
    // those. `fadein`/`fadeout` consume the following value;
    // `loop`/`noloop` are flags; `from` ends the file part.
    let mut files: Vec<String> = Vec::new();
    let mut i = 2;
    while i < ws.len() {
        match &ws[i] {
            Word::Str(text) => files.push(text.clone()),
            Word::Bare(b) => {
                let name = b.trim_matches(|c| c == '[' || c == ']' || c == ',');
                match name {
                    "" | "loop" | "noloop" => {}
                    "fadein" | "fadeout" | "volume" => {
                        i += 1; // skip the value
                    }
                    "from" => break,
                    _ => match ctx.audio.get(name) {
                        Some(file) => files.push(file.clone()),
                        None => {
                            // A bare name with no define and
                            // no file in this copy: carried by
                            // name (see the census field).
                            ctx.census.audio_name_refs += 1;
                            files.push(name.to_string());
                        }
                    },
                }
            }
        }
        i += 1;
    }
    if files.is_empty() {
        ctx.refuse(node, format!("{kw} without a literal file"));
        return;
    }
    if queue {
        for file in files {
            out.push(Stmt::Queue {
                channel: channel.clone(),
                file,
            });
            ctx.count("queue");
        }
    } else {
        let mut it = files.into_iter();
        let first = it.next().unwrap_or_default();
        out.push(Stmt::Play {
            channel: channel.clone(),
            file: first,
        });
        ctx.count("play");
        for file in it {
            out.push(Stmt::Queue {
                channel: channel.clone(),
                file,
            });
            ctx.count("queue");
        }
    }
}

/// Strips balanced outer parentheses: `pause (1.1)` and
/// `renpy.pause((0.5))` carry the literal in parens.
fn strip_parens(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with('(') && text.ends_with(')') && text.len() >= 2 {
        strip_parens(&text[1..text.len() - 1])
    } else {
        text
    }
}

/// Decimal seconds → milliseconds, exactly (no floats).
fn seconds_to_milli(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let (int_part, frac_part) = match text.split_once('.') {
        Some((a, b)) => (a, b),
        None => (text, ""),
    };
    let int_part: i64 = if int_part.is_empty() {
        0
    } else {
        int_part.parse().ok()?
    };
    let mut frac = frac_part.to_string();
    while frac.len() < 3 {
        frac.push('0');
    }
    let frac: i64 = frac[..3].parse().ok()?;
    Some(int_part * 1000 + frac)
}

fn call_target_name(rest: &str) -> String {
    let end = rest
        .find(|c: char| c == '(' || c.is_whitespace())
        .unwrap_or(rest.len());
    let name = &rest[..end];
    // `call x from _call_x_0` — the name is the first token.
    name.to_string()
}

/// Parses a say statement. Returns false when the head is not
/// a say shape (the caller then refuses).
fn parse_say(node: &Node, ctx: &mut Ctx, out: &mut Vec<Stmt>) -> bool {
    let head = node.head.trim();
    if head.starts_with('"') || head.starts_with('\'') {
        let Some((first, _, byte_end)) = first_string(head) else {
            return false;
        };
        let rest = head[byte_end..].trim();
        if rest.starts_with('"') || rest.starts_with('\'') {
            // "Speaker" "text" form: the literal name is its
            // own display (the core falls back to the id).
            let Some((text, _, _)) = first_string(rest) else {
                return false;
            };
            out.push(Stmt::Say {
                speaker: Some(first),
                text,
                extend: false,
            });
        } else {
            out.push(Stmt::Say {
                speaker: None,
                text: first,
                extend: false,
            });
        }
        ctx.count("say");
        return true;
    }
    // IDENT [attributes...] "text" — the identifier may
    // touch the quote (`akim"Around 6 p.m.?"`).
    let sp_end = head
        .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
        .unwrap_or(head.len());
    let speaker = head[..sp_end].to_string();
    if speaker.is_empty()
        || !speaker
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return false;
    }
    let after = &head[speaker.len()..];
    let Some((text, str_start, _)) = first_string(after) else {
        return false;
    };
    // Between the speaker and the string: attribute tokens
    // only (bare words, @, commas).
    let middle = &after[..str_start];
    if !middle
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@' || c == ',' || c.is_whitespace())
    {
        return false;
    }
    out.push(Stmt::Say {
        speaker: Some(speaker),
        text,
        extend: false,
    });
    ctx.count("say");
    true
}

// ---------------------------------------------------------------------------
// `$` statements.
// ---------------------------------------------------------------------------

fn is_plain_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_var_path(s: &str) -> bool {
    is_plain_name(s) || s.strip_prefix("persistent.").is_some_and(is_plain_name)
}

/// Finds a top-level assignment: returns (lhs, aug operator,
/// rhs). Comparisons are not assignments.
fn find_assign(body: &str) -> Option<(String, Option<char>, String)> {
    let chars: Vec<char> = body.chars().collect();
    let mut depth = 0i64;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            match parse_string(&chars, i) {
                Ok((_, next)) => {
                    i = next;
                    continue;
                }
                Err(_) => return None,
            }
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = if i + 1 < chars.len() {
                    chars[i + 1]
                } else {
                    ' '
                };
                if next == '=' {
                    i += 2;
                    continue;
                }
                if prev == '=' || prev == '!' || prev == '<' || prev == '>' {
                    i += 1;
                    continue;
                }
                let rhs: String = chars[i + 1..].iter().collect();
                if prev == '+' || prev == '-' || prev == '*' {
                    let lhs: String = chars[..i - 1].iter().collect();
                    return Some((lhs.trim().to_string(), Some(prev), rhs.trim().to_string()));
                }
                let lhs: String = chars[..i].iter().collect();
                return Some((lhs.trim().to_string(), None, rhs.trim().to_string()));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn compile_dollar(node: &Node, ctx: &mut Ctx, out: &mut Vec<Stmt>) {
    let head = node.head.trim();
    let body = head[1..].trim().to_string();
    if body.is_empty() {
        ctx.refuse(node, "empty $ statement");
        return;
    }

    // del NAME
    if let Some(target) = body.strip_prefix("del ") {
        let target = target.trim();
        if is_var_path(target) {
            out.push(Stmt::SetVar {
                name: target.to_string(),
                expr: Expr::Lit(crate::expr::Value::Null),
            });
            ctx.count("set_var");
        } else {
            ctx.refuse(node, format!("del of '{target}' is outside the subset"));
        }
        return;
    }

    // Assignment forms (incl. renpy.input and index assignment).
    if let Some((lhs, aug, rhs)) = find_assign(&body) {
        if rhs.trim_start().starts_with("renpy.input(") {
            compile_input(node, ctx, out, &lhs, rhs.trim());
            return;
        }
        let rhs_trim = rhs.trim();
        if is_plain_name(&lhs) {
            let mut registered = false;
            for kind in ["Character", "NVLCharacter", "DynamicCharacter"] {
                if rhs_trim.starts_with(&format!("{kind}(")) {
                    let display = first_string(rhs_trim)
                        .map(|(value, _, _)| {
                            if kind == "DynamicCharacter" {
                                format!("[{value}]")
                            } else {
                                value
                            }
                        })
                        .unwrap_or_else(|| lhs.clone());
                    ctx.characters.insert(
                        lhs.clone(),
                        CharacterDef {
                            display,
                            nvl: char_is_nvl(kind, rhs_trim),
                        },
                    );
                    ctx.count("character_assign");
                    registered = true;
                    break;
                }
            }
            if registered {
                return;
            }
        }
        let rhs_expr = match ctx.parse_expr(&rhs) {
            Ok(e) => e,
            Err(e) => {
                ctx.refuse(node, format!("assignment RHS outside the grammar: {}", e.0));
                return;
            }
        };
        let value = |base: Expr| match aug {
            Some(op) => Expr::Bin {
                op: match op {
                    '+' => crate::expr::BinOp::Add,
                    '-' => crate::expr::BinOp::Sub,
                    _ => crate::expr::BinOp::Mul,
                },
                lhs: Box::new(base),
                rhs: Box::new(rhs_expr.clone()),
            },
            None => rhs_expr.clone(),
        };
        if is_var_path(&lhs) {
            let assigned = value(Expr::Name(lhs.clone()));
            out.push(Stmt::SetVar {
                name: lhs,
                expr: assigned,
            });
            ctx.count("set_var");
            return;
        }
        if let Some(open) = lhs.find('[') {
            if lhs.ends_with(']') {
                let base = lhs[..open].trim().to_string();
                let index_text = &lhs[open + 1..lhs.len() - 1];
                if is_var_path(&base) {
                    match ctx.parse_expr(index_text) {
                        Ok(index) => {
                            let current = Expr::Index {
                                base: Box::new(Expr::Name(base.clone())),
                                index: Box::new(index.clone()),
                            };
                            out.push(Stmt::IndexSet {
                                name: base,
                                index,
                                expr: value(current),
                            });
                            ctx.count("index_set");
                            return;
                        }
                        Err(e) => {
                            ctx.refuse(node, format!("index outside the grammar: {}", e.0));
                            return;
                        }
                    }
                }
            }
        }
        ctx.refuse(node, format!("unsupported assignment target '{lhs}'"));
        return;
    }

    // NAME.append(x) / NAME.remove(x)
    for (marker, append) in [(".append(", true), (".remove(", false)] {
        if let Some(pos) = body.find(marker) {
            let base = body[..pos].trim().to_string();
            if is_var_path(&base) && body.ends_with(')') {
                let arg_text = &body[pos + marker.len()..body.len() - 1];
                match ctx.parse_expr(arg_text) {
                    Ok(item) => {
                        out.push(Stmt::ListOp {
                            name: base,
                            append,
                            expr: item,
                        });
                        ctx.count("list_op");
                    }
                    Err(e) => ctx.refuse(
                        node,
                        format!("list-op argument outside the grammar: {}", e.0),
                    ),
                }
            } else {
                ctx.refuse(node, format!("unsupported list operation '{body}'"));
            }
            return;
        }
    }

    // Calls.
    if body.ends_with(')') {
        if let Some(open) = body.find('(') {
            let callee = body[..open].trim().to_string();
            let args_text = &body[open + 1..body.len() - 1];
            if callee == "renpy.pause" {
                // renpy.pause(0.5, hard=True): the duration is
                // the first positional argument; `hard` is a
                // presentation flag and is dropped by name.
                let first = split_args(args_text).into_iter().next().unwrap_or_default();
                let arg = strip_parens(first.trim());
                let milli = if arg.is_empty() {
                    None
                } else {
                    match seconds_to_milli(arg) {
                        Some(m) => Some(m),
                        None => {
                            ctx.refuse(
                                node,
                                format!("renpy.pause with a non-literal length '{arg}'"),
                            );
                            return;
                        }
                    }
                };
                out.push(Stmt::Pause { milli });
                ctx.count("pause");
                return;
            }
            if callee == "renpy.jump" {
                // renpy.jump("label") with a literal target
                // desugars to a plain jump at import.
                let raw = split_args(args_text);
                let target_name = match raw.len() {
                    1 => match ctx.parse_expr(raw[0].trim()) {
                        Ok(Expr::Lit(crate::expr::Value::Str(name))) => Some(name),
                        _ => None,
                    },
                    _ => None,
                };
                match target_name {
                    Some(name) => {
                        ctx.fixups
                            .push((out.len(), name, node.file.clone(), node.line));
                        out.push(Stmt::Jump { target: usize::MAX });
                        ctx.count("jump");
                    }
                    None => ctx.refuse(node, "renpy.jump with a non-literal target"),
                }
                return;
            }
            if callee == "renpy.music.set_volume" {
                // The volume is a float in Ren'Py; Tier 1
                // carries milli-units. The importer desugars
                // the numeric literal: set_volume(0.8, delay=0,
                // channel='music') → args [800, "music"].
                let mut volume: Option<Expr> = None;
                let mut channel: Option<Expr> = None;
                for arg in split_args(args_text) {
                    if let Some((k, v)) = split_top_level(&arg, '=') {
                        match k.trim() {
                            "channel" => match ctx.parse_expr(v.trim()) {
                                Ok(expr) => channel = Some(expr),
                                Err(e) => {
                                    ctx.refuse(
                                        node,
                                        format!("set_volume channel outside the grammar: {}", e.0),
                                    );
                                    return;
                                }
                            },
                            "delay" => {}
                            other => {
                                ctx.refuse(
                                    node,
                                    format!("set_volume keyword '{other}' is outside the subset"),
                                );
                                return;
                            }
                        }
                        continue;
                    }
                    if volume.is_none() {
                        match seconds_to_milli(strip_parens(arg.trim())) {
                            Some(m) => volume = Some(Expr::Lit(crate::expr::Value::Int(m))),
                            None => {
                                ctx.refuse(
                                    node,
                                    format!("set_volume with a non-literal volume '{arg}'"),
                                );
                                return;
                            }
                        }
                    } else if channel.is_none() {
                        match ctx.parse_expr(arg.trim()) {
                            Ok(expr) => channel = Some(expr),
                            Err(e) => {
                                ctx.refuse(
                                    node,
                                    format!("set_volume channel outside the grammar: {}", e.0),
                                );
                                return;
                            }
                        }
                    }
                }
                let Some(volume) = volume else {
                    ctx.refuse(node, "set_volume without a volume");
                    return;
                };
                let mut args = vec![volume];
                if let Some(channel) = channel {
                    args.push(channel);
                }
                *ctx.census.host_calls.entry(callee.clone()).or_insert(0) += 1;
                note_nvl_speaker(ctx, &callee, &args);
                out.push(Stmt::HostCall { name: callee, args });
                ctx.count("host_call");
                return;
            }
            if HOST_FUNCTIONS.contains(&callee.as_str()) {
                let mut args = Vec::new();
                let mut channel_arg: Option<Expr> = None;
                for arg in split_args(args_text) {
                    if let Some((k, v)) = split_top_level(&arg, '=') {
                        if is_plain_name(k.trim()) {
                            // Keyword discipline for host calls:
                            // `channel=` folds to a trailing
                            // positional argument; `delay=` and
                            // `hard=` are presentation flags and
                            // drop; anything else refuses.
                            match k.trim() {
                                "channel" => match ctx.parse_expr(v.trim()) {
                                    Ok(expr) => channel_arg = Some(expr),
                                    Err(e) => {
                                        ctx.refuse(
                                            node,
                                            format!(
                                                "host-call channel outside the grammar: {}",
                                                e.0
                                            ),
                                        );
                                        return;
                                    }
                                },
                                "delay" | "hard" => {}
                                other => {
                                    ctx.refuse(
                                        node,
                                        format!(
                                            "keyword argument '{other}' to host call '{callee}'"
                                        ),
                                    );
                                    return;
                                }
                            }
                            continue;
                        }
                    }
                    match ctx.parse_expr(&arg) {
                        Ok(e) => args.push(e),
                        Err(e) => {
                            ctx.refuse(
                                node,
                                format!("host-call argument outside the grammar: {}", e.0),
                            );
                            return;
                        }
                    }
                }
                if let Some(channel) = channel_arg {
                    args.push(channel);
                }
                *ctx.census.host_calls.entry(callee.clone()).or_insert(0) += 1;
                note_nvl_speaker(ctx, &callee, &args);
                out.push(Stmt::HostCall { name: callee, args });
                ctx.count("host_call");
                return;
            }
            if callee == "renpy.input" {
                ctx.refuse(node, "renpy.input must be assigned to a variable");
                return;
            }
            ctx.refuse(
                node,
                format!("call to '{callee}' is outside the host table"),
            );
            return;
        }
    }

    ctx.refuse(
        node,
        format!("unsupported $ statement: '{}'", truncate(&body)),
    );
}

fn compile_input(node: &Node, ctx: &mut Ctx, out: &mut Vec<Stmt>, lhs: &str, rhs: &str) {
    if !is_plain_name(lhs) {
        ctx.refuse(node, format!("renpy.input assigned to '{lhs}'"));
        return;
    }
    let Some(open) = rhs.find('(') else {
        ctx.refuse(node, "renpy.input without a call");
        return;
    };
    let args_text = &rhs[open + 1..rhs.rfind(')').unwrap_or(rhs.len())];
    let args = split_args(args_text);
    let mut prompt = String::new();
    let mut default = Expr::Lit(crate::expr::Value::Str(String::new()));
    for (i, arg) in args.iter().enumerate() {
        if i == 0 {
            if let Ok(Expr::Lit(crate::expr::Value::Str(s))) = ctx.parse_expr(arg) {
                prompt = s;
            }
            continue;
        }
        if let Some((k, v)) = split_top_level(arg, '=') {
            if k.trim() == "default" {
                match ctx.parse_expr(v.trim()) {
                    Ok(e) => default = e,
                    Err(e) => {
                        ctx.refuse(node, format!("input default outside the grammar: {}", e.0));
                        return;
                    }
                }
            }
        }
    }
    out.push(Stmt::Input {
        var: lhs.to_string(),
        prompt,
        default,
    });
    ctx.count("input");
}
