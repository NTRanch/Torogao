//! The ardor→AUTH-G converter: reads an ardor project
//! directory and authors the equivalent torogao-author project
//! through the ordinary verb pipeline.
//!
//! The mapping (design: GT11T12-DESIGN.md):
//!
//! - ardor scene node → AUTH-G scene (`vn` presentation,
//!   participants = the union of its dialogues' participants,
//!   `backdrop` carried when it names a registered sprite set);
//! - ardor dialogue node → AUTH-G dialogue lines in the scene
//!   whose chain reaches it, prose moved into the content
//!   sidecar under generated text refs (the C-7 law);
//! - ardor dialogue choices → one AUTH-G choice per dialogue,
//!   prompt = the dialogue's last line's text ref; option
//!   targets map dialogue→line, scene→scene, `END`→ending
//!   check; option labels are authored through the option's
//!   `label_text` (the F11 cure);
//! - a dialogue's `effects: {set_flags, clear_flags}` (an
//!   ardor-side free-form convention — ardor choices carry no
//!   effects) become the effect set of every choice option
//!   that leads to that dialogue; an effects-bearing dialogue
//!   no choice leads to is refused by name, never dropped;
//! - ardor flag kind `system` → globals scope, other kinds →
//!   run scope;
//! - ardor gallery entries → a flag condition (or an `and` of
//!   them) + a gallery entry, category `scenes`; the replay
//!   target is the dialogue whose effects set the entry's
//!   flag, falling back to the start scene's first line;
//! - a scene node's `ending: {flag, priority}` → the flag's
//!   condition + an ending with that scene as epilogue;
//! - registered sprite sets are intaken as assets; a scene
//!   backdrop must name a registered set exactly;
//! - ardor unlock chains have no AUTH-G counterpart: they are
//!   named in the report's `unmapped` list, never converted;
//! - AUTH-G genesis requires a clock and ardor has no time
//!   model: the converter supplies the minimal one-slot clock
//!   and notes it in the report.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use torogao_author::Status;
use torogao_author::store::Request;

/// The terminal target ardor's graph grammar uses.
const TERMINAL: &str = "END";

/// What a conversion did and deliberately did not do.
#[derive(Clone, Debug)]
pub struct ConversionReport {
    /// sha256 of the authored `project.ron`.
    pub project_sha256: String,
    /// How many verb requests were applied.
    pub requests_applied: usize,
    /// Ardor constructs with no AUTH-G counterpart, by name.
    pub unmapped: Vec<String>,
    /// Conventions the converter supplied, by name.
    pub notes: Vec<String>,
}

/// A conversion failure. The message names the ardor construct
/// and the reason; a failed conversion writes no project (the
/// verb pipeline is transactional per script run).
#[derive(Clone, Debug)]
pub struct ConvertError(pub String);

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConvertError {}

fn err(message: impl Into<String>) -> ConvertError {
    ConvertError(message.into())
}

#[derive(Deserialize)]
struct ArdorMeta {
    name: String,
    slug: String,
    rating: String,
    start_node: Option<String>,
}

#[derive(Deserialize)]
struct CastDoc {
    characters: Vec<ArdorCharacter>,
}

#[derive(Deserialize)]
struct ArdorCharacter {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct GraphDoc {
    #[serde(default)]
    flags: Vec<ArdorFlag>,
    #[serde(default)]
    nodes: Vec<Value>,
}

#[derive(Deserialize)]
struct ArdorFlag {
    name: String,
    kind: String,
}

#[derive(Deserialize, Default)]
struct SystemsDoc {
    #[serde(default)]
    galleries: Vec<ArdorGallery>,
    #[serde(default)]
    unlock_chains: Vec<Value>,
}

#[derive(Clone, Deserialize)]
struct ArdorGallery {
    id: String,
    #[serde(default)]
    entries: Vec<ArdorGalleryEntry>,
}

#[derive(Clone, Deserialize)]
struct ArdorGalleryEntry {
    id: String,
    #[serde(default)]
    conditions: Vec<ArdorCondition>,
}

#[derive(Clone, Deserialize)]
struct ArdorCondition {
    field: String,
    op: String,
}

#[derive(Deserialize, Default)]
struct SpriteRegistry {
    #[serde(default)]
    sets: BTreeMap<String, SpriteSet>,
}

#[derive(Deserialize)]
struct SpriteSet {
    sheet: SpriteSheet,
}

#[derive(Deserialize)]
struct SpriteSheet {
    file: String,
}

fn read_doc<T: for<'de> Deserialize<'de>>(dir: &Path, file: &str) -> Result<T, ConvertError> {
    let text = std::fs::read_to_string(dir.join(file))
        .map_err(|e| err(format!("cannot read ardor document {file}: {e}")))?;
    serde_json::from_str(&text)
        .map_err(|e| err(format!("ardor document {file} does not parse: {e}")))
}

fn read_doc_or_default<T: for<'de> Deserialize<'de> + Default>(
    dir: &Path,
    file: &str,
) -> Result<T, ConvertError> {
    if dir.join(file).is_file() {
        read_doc(dir, file)
    } else {
        Ok(T::default())
    }
}

fn node_str<'a>(node: &'a Value, key: &str) -> Option<&'a str> {
    node.get(key).and_then(Value::as_str)
}

fn node_arr<'a>(node: &'a Value, key: &str) -> Vec<&'a Value> {
    node.get(key)
        .and_then(Value::as_array)
        .map(|rows| rows.iter().collect())
        .unwrap_or_default()
}

/// The conversion in progress: parsed ardor data plus the
/// derived AUTH-G structure.
struct Conv {
    meta: ArdorMeta,
    cast: Vec<ArdorCharacter>,
    flags: Vec<ArdorFlag>,
    nodes: Vec<Value>,
    systems: SystemsDoc,
    registry: SpriteRegistry,
    /// Dialogue id → owning scene id.
    owner: BTreeMap<String, String>,
    /// Scene id → its dialogue ids, in chain order.
    scene_dialogues: BTreeMap<String, Vec<String>>,
    /// Dialogue id → its AUTH-G line ids, in order.
    line_ids: BTreeMap<String, Vec<String>>,
    /// Conditions registered so far: (flag, polarity) → id.
    conditions: BTreeMap<(String, bool), String>,
    notes: Vec<String>,
    unmapped: Vec<String>,
}

impl Conv {
    fn node(&self, id: &str) -> Option<&Value> {
        self.nodes.iter().find(|n| node_str(n, "id") == Some(id))
    }

    fn kind(&self, id: &str) -> Option<&str> {
        self.node(id).and_then(|n| node_str(n, "kind"))
    }

    fn flag_declared(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f.name == name)
    }

    /// The scene's dialogues in chain order: the main chain
    /// from the scene's `next`, then choice-target dialogues
    /// (and their own `next` continuations) in the order the
    /// choices that reach them appear.
    fn walk_scene(&mut self, scene: &str) -> Result<(), ConvertError> {
        let mut ordered: Vec<String> = Vec::new();
        let head = self
            .node(scene)
            .and_then(|n| node_str(n, "next"))
            .map(str::to_string);
        let mut cur = head;
        while let Some(id) = cur {
            if id == TERMINAL {
                break;
            }
            match self.kind(&id) {
                Some("dialogue") => {
                    if ordered.contains(&id) {
                        return Err(err(format!(
                            "the dialogue chain from scene '{scene}' cycles                              at '{id}'; AUTH-G refuses cyclic line chains"
                        )));
                    }
                    ordered.push(id.clone());
                    cur = self
                        .node(&id)
                        .and_then(|n| node_str(n, "next"))
                        .map(str::to_string);
                }
                Some("scene") => {
                    return Err(err(format!(
                        "scene '{scene}' flows directly into scene '{id}'; \
                         AUTH-G scene changes need a choice, exit, or effect"
                    )));
                }
                _ => {
                    return Err(err(format!(
                        "scene '{scene}' names unknown next node '{id}'"
                    )));
                }
            }
        }
        // Choice targets join the scene, in choice order.
        let mut idx = 0;
        while idx < ordered.len() {
            let dialogue = ordered[idx].clone();
            idx += 1;
            let Some(node) = self.node(&dialogue).cloned() else {
                continue;
            };
            for choice in node_arr(&node, "choices") {
                let Some(target) = choice.get("next").and_then(Value::as_str) else {
                    continue;
                };
                if target == TERMINAL || self.kind(target) != Some("dialogue") {
                    continue;
                }
                // Append the target and its next-chain.
                let mut cur = Some(target.to_string());
                while let Some(id) = cur {
                    if id == TERMINAL {
                        break;
                    }
                    match self.kind(&id) {
                        Some("dialogue") => {
                            if ordered.contains(&id) {
                                return Err(err(format!(
                                    "the dialogue chain from scene '{scene}'                                      cycles at '{id}'; AUTH-G refuses                                      cyclic line chains"
                                )));
                            }
                            ordered.push(id.clone());
                            cur = self
                                .node(&id)
                                .and_then(|n| node_str(n, "next"))
                                .map(str::to_string);
                        }
                        Some("scene") => {
                            return Err(err(format!(
                                "dialogue '{id}' flows into a scene; \
                                 AUTH-G line chains cannot change scenes"
                            )));
                        }
                        _ => {
                            return Err(err(format!(
                                "dialogue '{dialogue}' choice names unknown node '{id}'"
                            )));
                        }
                    }
                }
            }
        }
        for dialogue in &ordered {
            match self.owner.get(dialogue) {
                Some(other) if other != scene => {
                    return Err(err(format!(
                        "dialogue '{dialogue}' is reached from both scenes \
                         '{other}' and '{scene}'; AUTH-G lines belong to one scene"
                    )));
                }
                _ => {
                    self.owner.insert(dialogue.clone(), scene.to_string());
                }
            }
        }
        self.scene_dialogues.insert(scene.to_string(), ordered);
        Ok(())
    }

    fn condition_expr(flag: &str, polarity: bool) -> Value {
        let flag_expr = json!({"kind": "flag", "flag": flag});
        if polarity {
            flag_expr
        } else {
            json!({"kind": "not", "expr": flag_expr})
        }
    }

    /// Registers (once) the condition for (flag, polarity) and
    /// returns its id, appending the define request.
    fn ensure_condition(
        &mut self,
        requests: &mut Vec<Request>,
        flag: &str,
        polarity: bool,
    ) -> Result<String, ConvertError> {
        if !self.flag_declared(flag) {
            return Err(err(format!(
                "condition names flag '{flag}', which ardor never declared"
            )));
        }
        let key = (flag.to_string(), polarity);
        if let Some(id) = self.conditions.get(&key) {
            return Ok(id.clone());
        }
        let id = if polarity {
            format!("cond_{flag}")
        } else {
            format!("cond_not_{flag}")
        };
        requests.push(req(
            "condition_define",
            json!({"id": id, "expr": Self::condition_expr(flag, polarity)}),
        ));
        self.conditions.insert(key, id.clone());
        Ok(id)
    }

    /// The dialogue's declared effects, as AUTH-G atoms; also
    /// returns the set of flags the dialogue sets (for gallery
    /// replay derivation).
    fn effects_of(&self, dialogue: &str) -> Result<(Vec<Value>, Vec<String>), ConvertError> {
        let mut atoms = Vec::new();
        let mut sets = Vec::new();
        let Some(node) = self.node(dialogue) else {
            return Ok((atoms, sets));
        };
        let Some(effects) = node.get("effects") else {
            return Ok((atoms, sets));
        };
        for flag in effects
            .get("set_flags")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !self.flag_declared(flag) {
                return Err(err(format!(
                    "dialogue '{dialogue}' effects set undeclared flag '{flag}'"
                )));
            }
            atoms.push(json!({"kind": "flag_set", "flag": flag}));
            sets.push(flag.to_string());
        }
        for flag in effects
            .get("clear_flags")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !self.flag_declared(flag) {
                return Err(err(format!(
                    "dialogue '{dialogue}' effects clear undeclared flag '{flag}'"
                )));
            }
            atoms.push(json!({"kind": "flag_clear", "flag": flag}));
        }
        Ok((atoms, sets))
    }
}

fn req(verb: &str, inputs: Value) -> Request {
    Request {
        verb: verb.to_string(),
        inputs,
    }
}

/// Converts the ardor project at `ardor_dir` into a
/// torogao-author project written under `out_dir` (which must
/// be fresh) by driving the verb pipeline with base
/// `ardor_dir` (sprite intakes resolve against it).
///
/// # Errors
///
/// Returns a [`ConvertError`] naming the ardor construct that
/// has no faithful AUTH-G mapping, or the verb pipeline's
/// refusal verbatim when AUTH-G validation catches what
/// ardor's gate did not.
pub fn convert(ardor_dir: &Path, out_dir: &Path) -> Result<ConversionReport, ConvertError> {
    let meta: ArdorMeta = read_doc(ardor_dir, "project.json")?;
    let cast: CastDoc = read_doc(ardor_dir, "cast.json")?;
    let graph: GraphDoc = read_doc(ardor_dir, "graph.json")?;
    let systems: SystemsDoc = read_doc_or_default(ardor_dir, "systems.json")?;
    let registry: SpriteRegistry = read_doc_or_default(ardor_dir, "sprites/registry.json")?;

    if meta.rating != "all_ages" {
        return Err(err(format!(
            "project rating '{}' is outside the converter's proven scope \
             (all_ages); the stamp/consent mapping for other ratings is \
             not yet derived",
            meta.rating
        )));
    }

    let mut conv = Conv {
        meta,
        cast: cast.characters,
        flags: graph.flags,
        nodes: graph.nodes,
        systems,
        registry,
        owner: BTreeMap::new(),
        scene_dialogues: BTreeMap::new(),
        line_ids: BTreeMap::new(),
        conditions: BTreeMap::new(),
        notes: vec![
            "clock: ardor has no time model; supplied the minimal \
             one-slot clock (slots: [day])"
                .to_string(),
        ],
        unmapped: Vec::new(),
    };

    // Scene ownership walks, in graph order.
    let scene_ids: Vec<String> = conv
        .nodes
        .iter()
        .filter(|n| node_str(n, "kind") == Some("scene"))
        .filter_map(|n| node_str(n, "id").map(str::to_string))
        .collect();
    for scene in &scene_ids {
        conv.walk_scene(scene)?;
    }
    for node in &conv.nodes {
        if node_str(node, "kind") == Some("dialogue") {
            let id = node_str(node, "id").unwrap_or("");
            if !conv.owner.contains_key(id) {
                return Err(err(format!(
                    "dialogue '{id}' is not reachable from any scene; \
                     AUTH-G lines must belong to a scene"
                )));
            }
        }
    }

    // Line ids per dialogue.
    for (dialogue, node) in conv
        .nodes
        .iter()
        .filter(|n| node_str(n, "kind") == Some("dialogue"))
        .map(|n| (node_str(n, "id").unwrap_or_default().to_string(), n))
    {
        let count = node_arr(node, "lines").len();
        conv.line_ids.insert(
            dialogue.clone(),
            (0..count).map(|i| format!("{dialogue}_{i}")).collect(),
        );
    }

    // The start scene.
    let start_node = conv
        .meta
        .start_node
        .clone()
        .ok_or_else(|| err("project meta names no start_node"))?;
    let start_scene = match conv.kind(&start_node) {
        Some("scene") => start_node.clone(),
        Some("dialogue") => conv
            .owner
            .get(&start_node)
            .cloned()
            .ok_or_else(|| err(format!("start_node '{start_node}' has no owning scene")))?,
        _ => {
            return Err(err(format!(
                "start_node '{start_node}' is not a graph node"
            )));
        }
    };

    conv.notes.insert(
        0,
        format!(
            "project: ardor '{}' ({}) authored as AUTH-G project '{}'",
            conv.meta.name, conv.meta.slug, conv.meta.slug
        ),
    );

    let mut requests: Vec<Request> = Vec::new();
    requests.push(req(
        "project_init",
        json!({
            "name": conv.meta.slug,
            "stamp": {
                "basis": "ardor chain proof (G-T11)",
                "lane": "all-ages",
                "pack": "chainproof",
                "rating": "E",
            },
            "consent": {
                "adult": true,
                "schema": "torogao-consent/1",
                "wants_selected_scenes": true,
            },
        }),
    ));

    // Sprite sets are intaken before scenes name them as
    // backdrops.
    for (set_id, set) in &conv.registry.sets {
        requests.push(req(
            "intake_image",
            json!({
                "id": set_id,
                "path": format!("sprites/{set_id}/{}", set.sheet.file),
                "license": "estate-authored (G-T11 chain proof)",
                "origin": "ardor group-25 sprite set, registered via sprite_set_register",
            }),
        ));
    }

    requests.push(req(
        "game_define",
        json!({"id": conv.meta.slug, "start_scene": start_scene}),
    ));
    requests.push(req(
        "clock_define",
        json!({"slots": ["day"], "days_per_week": 7}),
    ));
    for character in &conv.cast {
        requests.push(req(
            "character_define",
            json!({
                "id": character.id,
                "name_ref": format!("name_{}", character.id),
                "name_text": character.name,
            }),
        ));
    }
    for flag in &conv.flags {
        requests.push(req(
            "flag_define",
            json!({
                "id": flag.name,
                "scope": if flag.kind == "system" { "globals" } else { "run" },
                "default": false,
            }),
        ));
    }

    // Effect sets for effects-bearing dialogues; each must be
    // reached by at least one choice (placement rule (a)).
    let mut choice_targets: Vec<String> = Vec::new();
    for node in &conv.nodes {
        for choice in node_arr(node, "choices") {
            if let Some(target) = choice.get("next").and_then(Value::as_str) {
                choice_targets.push(target.to_string());
            }
        }
    }
    let mut effect_sets: BTreeMap<String, String> = BTreeMap::new(); // dialogue → set id
    let mut flag_setters: BTreeMap<String, String> = BTreeMap::new(); // flag → dialogue
    for node in &conv.nodes {
        if node_str(node, "kind") != Some("dialogue") {
            continue;
        }
        let dialogue = node_str(node, "id").unwrap_or_default().to_string();
        let (atoms, sets) = conv.effects_of(&dialogue)?;
        if atoms.is_empty() {
            continue;
        }
        if !choice_targets.contains(&dialogue) {
            return Err(err(format!(
                "dialogue '{dialogue}' declares effects but no choice leads \
                 to it; the converter places effects on the options that \
                 lead to a dialogue and refuses any other placement"
            )));
        }
        let set_id = format!("fx_{dialogue}");
        requests.push(req(
            "effect_set_define",
            json!({"id": set_id, "atoms": atoms}),
        ));
        effect_sets.insert(dialogue.clone(), set_id);
        for flag in sets {
            flag_setters.entry(flag).or_insert(dialogue.clone());
        }
    }

    // Scenes.
    for scene in &scene_ids {
        let node = conv.node(scene).cloned().unwrap_or(Value::Null);
        let mut participants: Vec<String> = Vec::new();
        for dialogue in conv.scene_dialogues.get(scene).cloned().unwrap_or_default() {
            if let Some(dnode) = conv.node(&dialogue) {
                for p in node_arr(dnode, "participants") {
                    if let Some(p) = p.as_str()
                        && !participants.contains(&p.to_string())
                    {
                        participants.push(p.to_string());
                    }
                }
            }
        }
        let mut inputs = json!({
            "id": scene,
            "presentation": "vn",
            "participants": participants,
        });
        if let Some(backdrop) = node_str(&node, "backdrop") {
            if !conv.registry.sets.contains_key(backdrop) {
                return Err(err(format!(
                    "scene '{scene}' names backdrop '{backdrop}', which is \
                     not a registered sprite set id (registered: {:?})",
                    conv.registry.sets.keys().collect::<Vec<_>>()
                )));
            }
            inputs["backdrop"] = json!(backdrop);
        }
        requests.push(req("scene_define", inputs));
    }

    // Lines, per scene in chain order, with chain pointers.
    for scene in &scene_ids {
        let mut ordinal: u32 = 0;
        for dialogue in conv.scene_dialogues.get(scene).cloned().unwrap_or_default() {
            let node = conv.node(&dialogue).cloned().unwrap_or(Value::Null);
            let lines = node_arr(&node, "lines");
            let ids = conv.line_ids.get(&dialogue).cloned().unwrap_or_default();
            for (i, line) in lines.iter().enumerate() {
                let next = if i + 1 < lines.len() {
                    Some(ids[i + 1].clone())
                } else {
                    match node_str(&node, "next") {
                        Some(target)
                            if conv.kind(target) == Some("dialogue")
                                && conv.owner.get(target).map(String::as_str)
                                    == Some(scene.as_str()) =>
                        {
                            conv.line_ids
                                .get(target)
                                .and_then(|rows| rows.first().cloned())
                        }
                        _ => None,
                    }
                };
                let speaker = line.get("speaker").and_then(Value::as_str).unwrap_or("");
                let text = line.get("text").and_then(Value::as_str).unwrap_or("");
                let mut inputs = json!({
                    "id": ids[i],
                    "scene": scene,
                    "ordinal": ordinal,
                    "speaker": speaker,
                    "text_ref": format!("text_{dialogue}_{i}"),
                    "text": text,
                });
                if let Some(next) = next {
                    inputs["next"] = json!(next);
                }
                requests.push(req("dialogue_line_define", inputs));
                ordinal += 1;
            }
        }
    }

    // Choices.
    for scene in &scene_ids {
        for dialogue in conv.scene_dialogues.get(scene).cloned().unwrap_or_default() {
            let node = conv.node(&dialogue).cloned().unwrap_or(Value::Null);
            let choices = node_arr(&node, "choices");
            if choices.is_empty() {
                continue;
            }
            let ids = conv.line_ids.get(&dialogue).cloned().unwrap_or_default();
            if ids.is_empty() {
                return Err(err(format!(
                    "dialogue '{dialogue}' carries choices but no lines; \
                     AUTH-G choices hang on a prompt line"
                )));
            }
            let prompt_ref = format!("text_{dialogue}_{}", ids.len() - 1);
            let mut options = Vec::new();
            for (i, choice) in choices.iter().enumerate() {
                let label = choice.get("label").and_then(Value::as_str).unwrap_or("");
                let target = choice.get("next").and_then(Value::as_str).unwrap_or("");
                let target_json = if target == TERMINAL {
                    json!({"kind": "ending_check"})
                } else {
                    match conv.kind(target) {
                        Some("dialogue") => {
                            if conv.owner.get(target).map(String::as_str) != Some(scene.as_str()) {
                                return Err(err(format!(
                                    "choice in dialogue '{dialogue}' targets \
                                     dialogue '{target}' of another scene; \
                                     AUTH-G options target lines of their \
                                     own scene or whole scenes"
                                )));
                            }
                            let first = conv
                                .line_ids
                                .get(target)
                                .and_then(|rows| rows.first().cloned())
                                .ok_or_else(|| {
                                    err(format!("choice target dialogue '{target}' has no lines"))
                                })?;
                            json!({"kind": "line", "id": first})
                        }
                        Some("scene") => json!({"kind": "scene", "id": target}),
                        _ => {
                            return Err(err(format!(
                                "choice in dialogue '{dialogue}' targets \
                                 unknown node '{target}'"
                            )));
                        }
                    }
                };
                let mut option = json!({
                    "id": format!("o{i}"),
                    "label_ref": format!("label_{dialogue}_{i}"),
                    "label_text": label,
                    "origin": "player",
                    "target": target_json,
                });
                if target != TERMINAL
                    && let Some(set_id) = effect_sets.get(target)
                {
                    option["effect_set"] = json!(set_id);
                }
                options.push(option);
            }
            requests.push(req(
                "choice_define",
                json!({
                    "id": format!("{dialogue}_choice"),
                    "scene": scene,
                    "prompt_line": prompt_ref,
                    "options": options,
                }),
            ));
        }
    }

    // Endings (scene-node convention).
    for scene in &scene_ids {
        let node = conv.node(scene).cloned().unwrap_or(Value::Null);
        if let Some(ending) = node.get("ending") {
            let flag = ending
                .get("flag")
                .and_then(Value::as_str)
                .ok_or_else(|| err(format!("scene '{scene}' ending names no flag")))?;
            let priority = ending.get("priority").and_then(Value::as_i64).unwrap_or(0);
            let condition = conv.ensure_condition(&mut requests, flag, true)?;
            requests.push(req(
                "ending_define",
                json!({
                    "id": format!("ending_{scene}"),
                    "condition": condition,
                    "priority": priority,
                    "epilogue_scene": scene,
                }),
            ));
        }
    }

    // Gallery entries.
    let start_first_line = conv
        .scene_dialogues
        .get(&start_scene)
        .and_then(|rows| rows.first())
        .and_then(|d| conv.line_ids.get(d))
        .and_then(|rows| rows.first().cloned());
    let galleries = conv.systems.galleries.clone();
    for gallery in &galleries {
        for entry in &gallery.entries {
            if entry.conditions.is_empty() {
                return Err(err(format!(
                    "gallery entry '{}' carries no conditions; AUTH-G \
                     gallery unlocks are condition- or effect-based",
                    entry.id
                )));
            }
            let condition = if entry.conditions.len() == 1 {
                let c = &entry.conditions[0];
                let polarity = match c.op.as_str() {
                    "is_true" => true,
                    "is_false" => false,
                    other => {
                        return Err(err(format!(
                            "gallery entry '{}' uses condition op '{other}'; \
                             the converter knows is_true / is_false",
                            entry.id
                        )));
                    }
                };
                conv.ensure_condition(&mut requests, &c.field, polarity)?
            } else {
                let mut args = Vec::new();
                for c in &entry.conditions {
                    let polarity = match c.op.as_str() {
                        "is_true" => true,
                        "is_false" => false,
                        other => {
                            return Err(err(format!(
                                "gallery entry '{}' uses condition op '{other}'; \
                                 the converter knows is_true / is_false",
                                entry.id
                            )));
                        }
                    };
                    if !conv.flag_declared(&c.field) {
                        return Err(err(format!(
                            "gallery entry '{}' names undeclared flag '{}'",
                            entry.id, c.field
                        )));
                    }
                    args.push(Conv::condition_expr(&c.field, polarity));
                }
                let id = format!("cond_entry_{}", entry.id);
                requests.push(req(
                    "condition_define",
                    json!({"id": id, "expr": {"kind": "and", "args": args}}),
                ));
                id
            };
            // Replay target: the dialogue whose effects set the
            // entry's first flag, else the start scene's first
            // line.
            let first_flag = &entry.conditions[0].field;
            let (replay_scene, replay_line) = match flag_setters.get(first_flag) {
                Some(dialogue) => {
                    let scene = conv.owner.get(dialogue).cloned().unwrap_or_default();
                    let line = conv
                        .line_ids
                        .get(dialogue)
                        .and_then(|rows| rows.first().cloned())
                        .unwrap_or_default();
                    (scene, line)
                }
                None => {
                    let line = start_first_line
                        .clone()
                        .ok_or_else(|| err("the start scene has no lines to replay from"))?;
                    (start_scene.clone(), line)
                }
            };
            requests.push(req(
                "gallery_entry_define",
                json!({
                    "id": entry.id,
                    "category": "scenes",
                    "unlock": {"kind": "condition", "id": condition},
                    "replay_scene": replay_scene,
                    "replay_line": replay_line,
                }),
            ));
        }
    }
    for gallery in &galleries {
        if !gallery.entries.is_empty() {
            conv.notes.push(format!(
                "gallery '{}': ardor entries carry no category; supplied \
                 'scenes'; replay targets derive from the flag-setting \
                 dialogue",
                gallery.id
            ));
        }
    }
    conv.notes.push(
        "consent: torogao's stamp is an author attestation (adult + \
         selected-scenes both true by its own law, TG-AUTH-STAMP), not a \
         content rating; supplied the estate-standard attestation"
            .to_string(),
    );

    for chain in &conv.systems.unlock_chains {
        let id = chain
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("<unnamed>");
        conv.unmapped.push(format!(
            "unlock_chain '{id}': ardor unlock chains have no AUTH-G \
             counterpart and were not converted"
        ));
    }

    std::fs::create_dir_all(out_dir).map_err(|e| {
        err(format!(
            "cannot create output dir {}: {e}",
            out_dir.display()
        ))
    })?;
    let applied = requests.len();
    let answer = torogao_author::run_requests(out_dir, ardor_dir, &requests);
    if answer.status != Status::Ok {
        return Err(err(format!(
            "the AUTH-G verb pipeline refused the conversion: {}",
            answer.doc
        )));
    }
    let loaded = torogao_author::store::load(out_dir)
        .map_err(|e| err(format!("the converted project does not load: {e:?}")))?
        .ok_or_else(|| err("the converted project does not load: no project found"))?;
    Ok(ConversionReport {
        project_sha256: loaded.sha256,
        requests_applied: applied,
        unmapped: conv.unmapped,
        notes: conv.notes,
    })
}
