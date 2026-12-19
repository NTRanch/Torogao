//! hypnosis-import-dialogue support: the S1 importer.
//!
//! Reads the extraction seat's GameStateNode typetree population,
//! assembles each graph (identity from the artefact: the graph
//! container's `m_Name`, disambiguated by bundle when a name
//! occurs in more than one bundle), converts every node through
//! the closed vocabulary in `torogao-dialogue`, and produces
//! frozen dialogue documents. A HotCall with no typed mapping is
//! refused by name: the node is preserved as a `Flow` node named
//! `Refused:<HotCall>`, the refusal is recorded in the report, and
//! nothing is silently dropped.
//!
//! Node identity is `<graph_id>:<source PathID>` and Say text keys
//! are `dlg/<graph_id>/<source PathID>` — the same (graph, node
//! PathID) identity the S5 manifests key by, so node identity is
//! stable across stages.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value};
use torogao_dialogue::vocabulary::{Binding, HotCallClass, refusal_for, spec_for, variant_fields};
use torogao_dialogue::{DialogueDocument, Edge, Node, NodeKind, OptionChoice, SCHEMA};

/// Script PathIDs of the two Talk node shapes (chat + only-chat).
const TALK_SCRIPTS: [i64; 2] = [5668467211730035106, -7494359129730654318];
/// Script PathID of the Option node shape.
const OPTION_SCRIPT: i64 = 8946727354573412032;

/// Infrastructure fields excluded from `Flow` node params.
const INFRA_FIELDS: &[&str] = &[
    "m_GameObject",
    "m_Enabled",
    "m_Script",
    "m_Name",
    "graph",
    "position",
    "ports",
    "ID",
    "Enter",
    "Exit",
    "isStating",
    "NextPortID",
    "WaitTime",
    "MyColor",
    "IsOption",
    "IsChat",
    "NextPortData",
    "ListNextPortData",
];

/// A HotCall refused by name during import.
#[derive(Debug, Clone, Serialize)]
pub struct Refusal {
    pub graph_id: String,
    pub node_id: String,
    pub node_name: String,
    pub hotcall: String,
    pub reason: String,
}

/// One per-node CMDu delta (G3 follow-on population).
#[derive(Debug, Clone, Serialize)]
pub struct CmduDelta {
    pub char_id: String,
    pub graph: String,
    pub graph_id: String,
    pub node: String,
    pub node_id: String,
    pub hotcall: String,
    pub delta: i64,
}

/// One room-to-room traversal edge extracted from a room graph.
#[derive(Debug, Clone, Serialize)]
pub struct WorldEdge {
    pub from_room: String,
    pub to_room: String,
    pub via_graph: String,
    pub via_node: String,
    /// The ConfDoorEntrance row that binds the graph to its source
    /// room, when the edge came through a door entrance.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub via_entrance: String,
}

/// The import outcome: frozen documents plus the full census.
#[derive(Debug, Default)]
pub struct ImportReport {
    pub documents: Vec<DialogueDocument>,
    pub refusals: Vec<Refusal>,
    pub anomalies: Vec<String>,
    pub cmdu_deltas: Vec<CmduDelta>,
    pub total_node_objects: usize,
    pub orphan_nodes: usize,
    pub dangling_edges: usize,
}

fn get_str(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn get_i64(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        _ => 0,
    }
}

fn script_id(v: &Value) -> i64 {
    v.get("m_Script")
        .map(|s| get_i64(s, "m_PathID"))
        .unwrap_or(0)
}

fn flow_mnemonic(script: i64, v: &Value) -> String {
    if v.get("CheckData").is_some() {
        return "CheckData".to_string();
    }
    match script {
        6712742980953252654 => "MoveGate",
        -2464775210210837816 => "Delay",
        -8613450289470568091 => "AniTrigger",
        -9100074466007841483 => "Background",
        6186827212934560246 => "UiToggle",
        7363285147956889850 => "ChatRef",
        5191648326459093370 => "ChatSheetRef",
        -7703269196621283066 => "RoomEvent",
        8946727354573412032 => "OptionShape",
        -2094782293381478650 => "DataPass",
        _ => "Plain",
    }
    .to_string()
}

/// Convert one raw string field value to the JSON shape the typed
/// vocabulary declares for it.
fn convert(raw: &str, ty: &str, node_desc: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    Ok(match ty {
        "String" => Value::String(raw.to_string()),
        "i64" => Value::Number(
            trimmed
                .parse::<i64>()
                .map_err(|_| format!("{node_desc}: cannot parse {raw:?} as i64"))?
                .into(),
        ),
        "f64" => {
            let f: f64 = trimmed
                .parse()
                .map_err(|_| format!("{node_desc}: cannot parse {raw:?} as f64"))?;
            Value::Number(serde_json::Number::from_f64(f).unwrap_or_else(|| 0.into()))
        }
        "bool" => Value::Bool(trimmed == "true" || trimmed == "1"),
        "Vec<String>" => Value::Array(
            raw.split(':')
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_string()))
                .collect(),
        ),
        "Option<String>" => {
            if raw.is_empty() {
                Value::Null
            } else {
                Value::String(raw.to_string())
            }
        }
        "Option<i64>" => {
            if trimmed.is_empty() {
                Value::Null
            } else {
                Value::Number(
                    trimmed
                        .parse::<i64>()
                        .map_err(|_| format!("{node_desc}: cannot parse {raw:?} as i64"))?
                        .into(),
                )
            }
        }
        other => return Err(format!("{node_desc}: unhandled field type {other}")),
    })
}

/// Build the typed vocabulary value for one HotCall node from the
/// generated binding table.
fn build_typed(
    spec: &torogao_dialogue::vocabulary::HotCallSpec,
    node: &Value,
) -> Result<Value, String> {
    let fields = variant_fields(spec.variant).unwrap_or(&[]);
    if fields.is_empty() {
        return Ok(Value::String(spec.variant.to_string()));
    }
    let types: HashMap<&str, &str> = fields.iter().copied().collect();
    let mut obj = Map::new();
    for (field, binding) in spec.bindings {
        let ty = types.get(field).copied().unwrap_or("String");
        let value = match binding {
            Binding::Fixed(fixed) => convert(fixed, ty, spec.hotcall)?,
            Binding::Context => convert("", ty, spec.hotcall)?,
            Binding::SplitColon(source) => {
                let raw = get_str(node, source);
                match ty {
                    "Vec<String>" => Value::Array(
                        raw.split(':')
                            .filter(|s| !s.is_empty())
                            .map(|s| Value::String(s.to_string()))
                            .collect(),
                    ),
                    _ => convert(&raw, ty, spec.hotcall)?,
                }
            }
            Binding::Field(source) => convert(&get_str(node, source), ty, spec.hotcall)?,
            Binding::Primary => {
                let raw = if node.get("Data").is_some() {
                    get_str(node, "Data")
                } else {
                    get_str(node, "Data2")
                };
                convert(&raw, ty, spec.hotcall)?
            }
        };
        obj.insert((*field).to_string(), value);
    }
    let mut outer = Map::new();
    outer.insert(spec.variant.to_string(), Value::Object(obj));
    Ok(Value::Object(outer))
}

fn convert_node(graph_id: &str, pid: i64, node: &Value, report: &mut ImportReport) -> Node {
    let node_id = format!("{graph_id}:{pid}");
    let name = get_str(node, "m_Name");
    let script = script_id(node);
    let hotcall = get_str(node, "HotCall");
    let kind = if script == OPTION_SCRIPT || get_i64(node, "IsOption") == 1 {
        let keys: Vec<String> = node
            .get("ListOptionLocationKey")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|x| x.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        let temps: Vec<String> = node
            .get("ListOptionTempDes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|x| x.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        let options = keys
            .iter()
            .enumerate()
            .map(|(i, key)| OptionChoice {
                label_key: key.clone(),
                temp_des: temps.get(i).cloned().unwrap_or_default(),
            })
            .collect();
        NodeKind::Option { options }
    } else if !hotcall.is_empty() {
        match spec_for(&hotcall) {
            Some(spec) => match spec.class {
                HotCallClass::Jump => NodeKind::Jump {
                    target_graph: get_str(node, "Data"),
                },
                HotCallClass::Gate => match build_typed(spec, node)
                    .and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
                {
                    Ok(condition) => NodeKind::Gate { condition },
                    Err(why) => {
                        report
                            .anomalies
                            .push(format!("{node_id}: {hotcall}: {why}"));
                        refused_kind(&hotcall, &format!("typed build failed: {why}"), node)
                    }
                },
                HotCallClass::Effect => match build_typed(spec, node)
                    .and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
                {
                    Ok(effect) => NodeKind::Effect { effect },
                    Err(why) => {
                        report
                            .anomalies
                            .push(format!("{node_id}: {hotcall}: {why}"));
                        refused_kind(&hotcall, &format!("typed build failed: {why}"), node)
                    }
                },
            },
            None => {
                let reason = refusal_for(&hotcall)
                    .unwrap_or("not present in the censused vocabulary")
                    .to_string();
                report.refusals.push(Refusal {
                    graph_id: graph_id.to_string(),
                    node_id: node_id.clone(),
                    node_name: name.clone(),
                    hotcall: hotcall.clone(),
                    reason: reason.clone(),
                });
                refused_kind(&hotcall, &reason, node)
            }
        }
    } else if TALK_SCRIPTS.contains(&script) || node.get("CN").is_some() {
        NodeKind::Say {
            speaker: get_str(node, "CharID"),
            text_key: format!("dlg/{graph_id}/{pid}"),
            face: get_str(node, "FaceID"),
            ani: get_str(node, "AniID"),
        }
    } else {
        let mut params = BTreeMap::new();
        if let Some(obj) = node.as_object() {
            for (k, v) in obj {
                if INFRA_FIELDS.contains(&k.as_str()) {
                    continue;
                }
                match v {
                    Value::String(s) => {
                        params.insert(k.clone(), s.clone());
                    }
                    Value::Number(n) => {
                        params.insert(k.clone(), n.to_string());
                    }
                    Value::Bool(b) => {
                        params.insert(k.clone(), b.to_string());
                    }
                    _ => {}
                }
            }
        }
        NodeKind::Flow {
            flow: flow_mnemonic(script, node),
            params,
        }
    };
    Node {
        id: node_id,
        name,
        kind,
    }
}

fn refused_kind(hotcall: &str, reason: &str, node: &Value) -> NodeKind {
    let mut params = BTreeMap::new();
    params.insert("hotcall".to_string(), hotcall.to_string());
    params.insert("reason".to_string(), reason.to_string());
    for key in ["CharID", "Data", "Data2", "RoomID"] {
        let v = get_str(node, key);
        if !v.is_empty() {
            params.insert(key.to_lowercase(), v);
        }
    }
    NodeKind::Flow {
        flow: format!("Refused:{hotcall}"),
        params,
    }
}

/// Import every graph found under `typetrees_dir`.
pub fn import_typetrees(typetrees_dir: &Path) -> Result<ImportReport, String> {
    let mut entries: Vec<_> = std::fs::read_dir(typetrees_dir)
        .map_err(|e| format!("read {}: {e}", typetrees_dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    entries.sort();

    // Key every object by (bundle stem, PathID): PathIDs are only
    // unique within a bundle.
    let mut objects: HashMap<(String, i64), Value> = HashMap::new();
    for path in &entries {
        let base = path.file_name().unwrap().to_string_lossy().to_string();
        let stem_pid = base.strip_suffix(".json").unwrap_or(&base);
        let Some((stem, pid_text)) = stem_pid.rsplit_once("__") else {
            continue;
        };
        let Ok(pid) = pid_text.parse::<i64>() else {
            continue;
        };
        let text = std::fs::read_to_string(path).map_err(|e| format!("read {base}: {e}"))?;
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        objects.insert((stem.to_string(), pid), value);
    }

    let mut graph_keys: Vec<(String, i64)> = objects
        .iter()
        .filter(|(_, v)| v.get("nodes").is_some() && v.get("StartNode").is_some())
        .map(|(k, _)| k.clone())
        .collect();
    graph_keys.sort();

    // Graph identity: the container name, disambiguated by bundle
    // prefix when the same name occurs in more than one bundle.
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for key in &graph_keys {
        *name_counts
            .entry(get_str(&objects[key], "m_Name"))
            .or_default() += 1;
    }
    let graph_id_of = |key: &(String, i64)| -> String {
        let name = get_str(&objects[key], "m_Name");
        if name_counts.get(&name).copied().unwrap_or(0) > 1 {
            format!("{}#{}", name, &key.0[..8.min(key.0.len())])
        } else {
            name
        }
    };

    let mut report = ImportReport::default();
    let mut member_nodes: BTreeSet<(String, i64)> = BTreeSet::new();

    for key in &graph_keys {
        let graph = &objects[key];
        let graph_id = graph_id_of(key);
        let graph_name = get_str(graph, "m_Name");
        let member_pids: Vec<i64> = graph
            .get("nodes")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|r| get_i64(r, "m_PathID")).collect())
            .unwrap_or_default();
        for pid in &member_pids {
            member_nodes.insert((key.0.clone(), *pid));
        }
        let start_pid = graph
            .get("StartNode")
            .map(|s| get_i64(s, "m_PathID"))
            .unwrap_or(0);

        let mut nodes: Vec<Node> = Vec::new();
        let mut edges: Vec<Edge> = Vec::new();
        for pid in &member_pids {
            let Some(raw) = objects.get(&(key.0.clone(), *pid)) else {
                continue;
            };
            let node = convert_node(&graph_id, *pid, raw, &mut report);
            let is_gate = matches!(node.kind, NodeKind::Gate { .. });
            // CMDu delta population (both CMDu-writing HotCalls).
            if let NodeKind::Effect { effect } = &node.kind {
                let (hotcall, char_id, delta) = match effect {
                    torogao_dialogue::Effect::AddCMDu { char, amount } => {
                        ("FunAddCMDu", char.clone(), *amount)
                    }
                    torogao_dialogue::Effect::AddCMProgress { char, amount } => {
                        ("FunAddChuiMiandJingDu", char.clone(), *amount)
                    }
                    _ => ("", String::new(), 0),
                };
                if !hotcall.is_empty() {
                    report.cmdu_deltas.push(CmduDelta {
                        char_id,
                        graph: graph_name.clone(),
                        graph_id: graph_id.clone(),
                        node: node.name.clone(),
                        node_id: node.id.clone(),
                        hotcall: hotcall.to_string(),
                        delta,
                    });
                }
            }
            // Edges from the Exit port's connections, in order.
            let exit_connections: Vec<i64> = raw
                .get("ports")
                .and_then(|p| p.get("values"))
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .find(|v| v.get("_fieldName").and_then(Value::as_str) == Some("Exit"))
                        .and_then(|v| v.get("connections"))
                        .and_then(Value::as_array)
                        .map(|conns| {
                            conns
                                .iter()
                                .map(|c| c.get("node").map(|n| get_i64(n, "m_PathID")).unwrap_or(0))
                                .filter(|p| *p != 0)
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .unwrap_or_default();
            for (idx, target_pid) in exit_connections.iter().enumerate() {
                if !member_pids.contains(target_pid) {
                    report.dangling_edges += 1;
                    continue;
                }
                let port = if is_gate {
                    match idx {
                        0 => 0,
                        1 => -1,
                        n => n as i32,
                    }
                } else {
                    idx as i32
                };
                edges.push(Edge {
                    from: node.id.clone(),
                    port,
                    to: format!("{graph_id}:{target_pid}"),
                });
            }
            nodes.push(node);
        }
        nodes.sort_by(|a, b| a.id.cmp(&b.id));
        edges.sort();
        edges.dedup();
        report.documents.push(DialogueDocument {
            schema: SCHEMA.to_string(),
            graph_id: graph_id.clone(),
            name: graph_name,
            start: format!("{graph_id}:{start_pid}"),
            nodes,
            edges,
        });
    }

    report.total_node_objects = objects
        .values()
        .filter(|v| v.get("graph").is_some() && v.get("ports").is_some())
        .count();
    report.orphan_nodes = report.total_node_objects
        - member_nodes
            .iter()
            .filter(|k| objects.contains_key(*k))
            .count();
    report.documents.sort_by(|a, b| a.graph_id.cmp(&b.graph_id));
    Ok(report)
}

/// Extract room-to-room traversal edges from the frozen documents.
///
/// The graphs carry the real edges, in two shapes:
/// 1. Door graphs: a `ConfDoorEntrance` row binds a source room to
///    a door graph (`NodeDoor`); the graph's own `EnterRoom`
///    effect names the destination room. The entrance ID encodes
///    the source (`<From>To<To>` or `<Room>Out`); the graph, not
///    the ID, is authoritative for the destination.
/// 2. Room graphs: a room's own graph (`ConfRoom.NodeChat`)
///    containing an `EnterRoom` effect is a direct edge.
///
/// `rooms` is (room ID, room graph name) pairs and `entrances` is
/// (entrance ID, door graph name) pairs, both from the config
/// tables. Returns (edges, reachable rooms from MainCity,
/// unresolved entrance IDs).
pub fn world_edges(
    documents: &[DialogueDocument],
    rooms: &[(String, String)],
    entrances: &[(String, String)],
) -> (Vec<WorldEdge>, Vec<String>, Vec<String>) {
    let doc_by_name: HashMap<&str, &DialogueDocument> =
        documents.iter().map(|d| (d.name.as_str(), d)).collect();
    // Resolve an entrance-ID fragment to a room ID: fragments are
    // room IDs without the `Room` prefix (`HomeFloor2`), the full
    // ID, `MainCity`, or the contextual `Home` (the home entrance
    // stands on RoomHomeFloor1, per the S3 reconciliation).
    // Graph-side places: every room ID any graph's EnterRoom names.
    // Some are not ConfRoom rows (RoomHomeFloor3 and its rooms are
    // traversable places that exist only graph-side).
    let graph_places: BTreeSet<String> = documents
        .iter()
        .flat_map(|d| d.nodes.iter())
        .filter_map(|n| match &n.kind {
            NodeKind::Effect {
                effect: torogao_dialogue::Effect::EnterRoom { room },
            } => Some(room.clone()),
            _ => None,
        })
        .collect();
    let resolve = |fragment: &str| -> Option<String> {
        if fragment == "Home" {
            return Some("RoomHomeFloor1".to_string());
        }
        for (room_id, _) in rooms {
            if room_id == fragment || room_id.strip_prefix("Room") == Some(fragment) {
                return Some(room_id.clone());
            }
        }
        let prefixed = format!("Room{fragment}");
        if graph_places.contains(&prefixed) {
            return Some(prefixed);
        }
        if graph_places.contains(fragment) {
            return Some(fragment.to_string());
        }
        None
    };
    let enter_rooms = |doc: &DialogueDocument| -> Vec<(String, String)> {
        doc.nodes
            .iter()
            .filter_map(|n| match &n.kind {
                NodeKind::Effect {
                    effect: torogao_dialogue::Effect::EnterRoom { room },
                } => Some((room.clone(), n.id.clone())),
                _ => None,
            })
            .collect()
    };

    let mut edges: Vec<WorldEdge> = Vec::new();
    let mut unresolved: Vec<String> = Vec::new();
    for (entrance_id, node_door) in entrances {
        if node_door == "None" || node_door.is_empty() {
            continue;
        }
        let Some(doc) = doc_by_name.get(node_door.as_str()) else {
            unresolved.push(format!("{entrance_id}: graph {node_door} not found"));
            continue;
        };
        let from_fragment = if let Some((from, _)) = entrance_id.split_once("To") {
            from.to_string()
        } else if let Some(base) = entrance_id.strip_suffix("Out") {
            base.to_string()
        } else {
            // City-place marker rows (RoomPark / RoomGym / RoomShop
            // naming the home door graph): not door traversals.
            continue;
        };
        let Some(from_room) = resolve(&from_fragment) else {
            unresolved.push(format!("{entrance_id}: source {from_fragment} unresolved"));
            continue;
        };
        for (to_room, via_node) in enter_rooms(doc) {
            if from_room != to_room {
                edges.push(WorldEdge {
                    from_room: from_room.clone(),
                    to_room,
                    via_graph: doc.graph_id.clone(),
                    via_node,
                    via_entrance: entrance_id.clone(),
                });
            }
        }
    }
    // Shape 2: room graphs carrying their own EnterRoom effects.
    for (room_id, node_chat) in rooms {
        if node_chat == "None" || node_chat.is_empty() {
            continue;
        }
        let Some(doc) = doc_by_name.get(node_chat.as_str()) else {
            continue;
        };
        for (to_room, via_node) in enter_rooms(doc) {
            if room_id != &to_room {
                edges.push(WorldEdge {
                    from_room: room_id.clone(),
                    to_room,
                    via_graph: doc.graph_id.clone(),
                    via_node,
                    via_entrance: String::new(),
                });
            }
        }
    }
    edges.sort_by(|a, b| {
        (&a.from_room, &a.to_room, &a.via_node).cmp(&(&b.from_room, &b.to_room, &b.via_node))
    });
    edges.dedup_by(|a, b| {
        a.from_room == b.from_room && a.to_room == b.to_room && a.via_node == b.via_node
    });

    // Breadth-first reachability from MainCity (the city hub room).
    let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &edges {
        adjacency.entry(&e.from_room).or_default().push(&e.to_room);
    }
    let mut reachable: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<String> = vec!["MainCity".to_string()];
    while let Some(room) = queue.pop() {
        if reachable.insert(room.clone()) {
            if let Some(next) = adjacency.get(room.as_str()) {
                queue.extend(next.iter().map(|s| s.to_string()));
            }
        }
    }
    let reachable: Vec<String> = reachable.into_iter().collect();
    (edges, reachable, unresolved)
}

/// A filesystem-safe file name for a graph's frozen document.
pub fn document_file_name(graph_id: &str) -> String {
    let mut name: String = graph_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '#') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Graph names carry CJK characters that sanitize to '_', which
    // would collide; a short deterministic hash of the graph ID
    // keeps file names unique and stable across runs.
    let suffix = crate::import::fnv_suffix(graph_id);
    name.truncate(80);
    name.push_str(&format!("-{suffix}.json"));
    name
}

/// First 8 hex digits of the dialogue corpus FNV-1a hash.
pub fn fnv_suffix(text: &str) -> String {
    torogao_dialogue::fnv1a_hex(text.as_bytes())[..8].to_string()
}
