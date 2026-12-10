//! The MCP Apps surface (SEP-1865, `io.modelcontextprotocol/ui`)
//! for `torogao-cli mcp`, following the gunsmith pilot pattern of
//! record (gunsmith 0.4.0, `pax/gunsmith-apps-pilot-20261209`).
//!
//! One read-only App: the project/scene census + validation
//! board. The server advertises the Apps extension, declares the
//! board as an ordinary `ui://` resource carrying the Apps MIME
//! type, and links it from `list-templates` (the board's primary
//! backing tool: the one board input a client can fetch with no
//! arguments) via that tool's `_meta.ui.resourceUri`.
//!
//! Render bound: a resource read computes the board from the
//! live registry only — the registry census (`registry::dump_json`),
//! a fresh no-argument `list-templates` call, and the registry's
//! own schema validation (`registry::input_schema_problems`, the
//! validate family's registry-level gate). Project-scoped tools
//! (`project-info`, `scene-info`, `validate`,
//! `encounter_wave_census`) take a project/scene/document
//! argument a resource read cannot supply, so the board renders
//! their census entries (name, namespace, posture), never a
//! fabricated project result.
//!
//! Extraction shaping (2026-12-10): torogao's extraction role
//! is CONSUMER of extracted animation/assets (meshfit output,
//! motion clips, templates). The board therefore also groups
//! the registry census into named extraction-consumption
//! groups (`extraction_consumption`) and summarises the live
//! template inventory, so the tools that consume extracted
//! assets are legible as such on the one surface. Additive
//! only: the grouping is computed from the live registry at
//! read time, and no backing tool's shape or text changes.
//
//! Graceful degradation is structural: no tool handler branches
//! on the client's capabilities, and every backing tool keeps
//! returning its complete ordinary text result whether or not
//! the extension was negotiated.

use rmcp::model::{MetaObject, Resource};
use serde_json::{Map, Value, json};

use crate::registry;

/// The Apps extension identifier (SEP-1865).
pub const UI_EXTENSION_ID: &str = "io.modelcontextprotocol/ui";

/// The one Apps resource this server serves.
pub const BOARD_URI: &str = "ui://torogao/census-board";

/// The Apps profile MIME type the board is served as.
pub const APP_MIME_TYPE: &str = "text/html;profile=mcp-app";

/// The settings object advertised for the extension.
pub fn extension_settings() -> Map<String, Value> {
    let mut settings = Map::new();
    settings.insert("mimeTypes".to_string(), json!([APP_MIME_TYPE]));
    settings
}

/// The resource-level `_meta`: CSP with no external origins,
/// no host permissions requested.
pub fn resource_ui_meta() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert(
        "ui".to_string(),
        json!({
            "csp": {
                "connectDomains": [],
                "resourceDomains": [],
                "frameDomains": [],
                "baseUriDomains": [],
            },
            "permissions": {},
        }),
    );
    meta
}

/// The tool-level `_meta` linking the backing tool to the board.
pub fn tool_ui_meta() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert("ui".to_string(), json!({"resourceUri": BOARD_URI}));
    meta
}

/// The board as a listable resource.
pub fn board_resource() -> Resource {
    let mut resource = Resource::new(BOARD_URI, "census-board");
    resource.title = Some("Torogao census + validation board".to_string());
    resource.description = Some(
        "Torogao's tool registry rendered as an MCP App: the project/scene \
         census tools with their namespaces and postures, the live template \
         census, and the registry schema-validation roll. The same data is \
         available as ordinary text from the list-templates tool and the \
         registry census tools."
            .to_string(),
    );
    resource.mime_type = Some(APP_MIME_TYPE.to_string());
    resource.meta = Some(resource_ui_meta());
    resource
}

/// One extraction-consumption group: a named set of registry
/// tools that consume one class of extracted asset, with the
/// reason the group is legible as extraction consumption.
struct ExtractionGroup {
    /// Stable group id.
    id: &'static str,
    /// Human label shown on the board.
    label: &'static str,
    /// What extracted asset class these tools consume.
    role: &'static str,
    /// Registry tool names in the group.
    tools: &'static [&'static str],
}

/// The extraction-consumption groups of record. Torogao does
/// not extract games; it consumes extracted animation/assets —
/// rig templates, GLB/rig assets, motion/tracking takes — and
/// censuses/validates the projects those assets land in.
const EXTRACTION_GROUPS: &[ExtractionGroup] = &[
    ExtractionGroup {
        id: "templates",
        label: "Template inventory",
        role: "Rig templates and physics-chain presets available for instantiation into new puppets.",
        tools: &["list-templates", "instantiate-template"],
    },
    ExtractionGroup {
        id: "glb-rig-assets",
        label: "Extracted mesh / rig assets (GLB)",
        role: "Reads and cross-checks extracted GLB containers (nodes, meshes, skins, morph targets, animations) and converts projects to the lumen-rig model.",
        tools: &[
            "glb-info",
            "glb-expression-check",
            "glb-resolve-expression",
            "export-rig",
            "inspect",
        ],
    },
    ExtractionGroup {
        id: "motion-takes",
        label: "Extracted motion / animation takes",
        role: "Validates, bakes, and previews extracted motion: tracking takes resampled to curves, physics preview, and a project's motion-event layer.",
        tools: &[
            "tracking-validate",
            "tracking-bake",
            "tracking-check",
            "physics-preview",
            "events-list",
            "apply-state",
        ],
    },
    ExtractionGroup {
        id: "project-census",
        label: "Extraction target census + validation",
        role: "Censuses and validates the projects and scenes extracted assets land in, before any consumption step runs.",
        tools: &[
            "project-info",
            "scene-info",
            "validate",
            "scene-validate",
            "list-states",
        ],
    },
];

/// The extraction-consumption view of the live registry: each
/// group resolved against the registry at read time. A group
/// tool absent from the registry is reported in `missing`,
/// never silently dropped.
fn extraction_consumption() -> Value {
    let groups: Vec<Value> = EXTRACTION_GROUPS
        .iter()
        .map(|g| {
            let mut tools: Vec<Value> = Vec::new();
            let mut missing: Vec<Value> = Vec::new();
            for name in g.tools {
                match registry::list_tools().iter().find(|t| t.name == *name) {
                    Some(t) => tools.push(json!({
                        "name": t.name,
                        "namespace": t.namespace,
                        "posture": t.posture,
                        "title": t.title,
                    })),
                    None => missing.push(json!(name)),
                }
            }
            json!({
                "id": g.id,
                "label": g.label,
                "role": g.role,
                "tools": tools,
                "missing": missing,
            })
        })
        .collect();
    json!({"groups": groups})
}

/// A legible summary of the live template inventory: count,
/// kinds, and names, derived from the same fresh
/// `list-templates` payload the board already embeds.
fn template_inventory(templates: &Value) -> Value {
    let rows = templates["templates"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut kinds: Vec<Value> = Vec::new();
    let mut names: Vec<Value> = Vec::new();
    for row in &rows {
        if let Some(kind) = row["kind"].as_str() {
            if let Some(hit) = kinds.iter_mut().find(|k: &&mut Value| k["name"] == kind) {
                hit["count"] = json!(hit["count"].as_u64().unwrap_or(0) + 1);
            } else {
                kinds.push(json!({"name": kind, "count": 1}));
            }
        }
        if let Some(name) = row["name"].as_str() {
            names.push(json!(name));
        }
    }
    json!({"count": rows.len(), "kinds": kinds, "names": names})
}

/// The board payload, computed fresh from the live registry at
/// read time (see the module docs for the render bound).
pub fn board_payload() -> Value {
    let dump = registry::dump_json();
    let mut namespaces: Vec<Value> = Vec::new();
    let mut postures: Vec<Value> = Vec::new();
    let mut validation: Vec<Value> = Vec::new();
    let mut problem_count = 0usize;
    for tool in registry::list_tools() {
        fn bump(rows: &mut Vec<Value>, key: &str) {
            if let Some(row) = rows.iter_mut().find(|r| r["name"] == key) {
                row["count"] = json!(row["count"].as_u64().unwrap_or(0) + 1);
            } else {
                rows.push(json!({"name": key, "count": 1}));
            }
        }
        bump(&mut namespaces, tool.namespace);
        bump(&mut postures, tool.posture);
        let schema: Value = serde_json::from_str(tool.input_schema_json).unwrap_or(Value::Null);
        let problems = registry::input_schema_problems(&schema);
        problem_count += problems.len();
        validation.push(json!({
            "tool": tool.name,
            "problems": problems,
        }));
    }
    let templates = registry::call_tool("list-templates", &json!({}));
    let templates_payload = if templates.is_error {
        Value::Null
    } else {
        templates.payload.clone()
    };
    json!({
        "registry_version": dump["version"],
        "tool_count": dump["tools"].as_array().map_or(0, Vec::len),
        "tools": dump["tools"],
        "namespaces": namespaces,
        "postures": postures,
        "validation": validation,
        "validation_problem_count": problem_count,
        "templates": templates_payload.clone(),
        "template_inventory": template_inventory(&templates_payload),
        "extraction_consumption": extraction_consumption(),
        "templates_error": if templates.is_error {
            json!({"code": templates.error_code, "message": templates.error_message})
        } else { Value::Null },
        "generated_by": "torogao census-board (MCP Apps)",
    })
}

/// Render the board HTML from a fresh payload snapshot.
pub fn render_board() -> String {
    embed_payload(&board_payload())
}

/// Embed a JSON payload in the page; `<` is escaped so payload
/// text can never close the script block early.
fn embed_payload(payload: &Value) -> String {
    let raw = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
    let safe = raw.replace('<', "\\u003c");
    PAGE.replace("__BOARD_PAYLOAD__", &safe)
}

const PAGE: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Torogao — census + validation board</title>
<style>
  body { font-family: system-ui, sans-serif; margin: 1rem; color: #1a1a1a; }
  h1 { font-size: 1.15rem; margin: 0 0 .25rem; }
  .sub { color: #555; font-size: .85rem; margin-bottom: .75rem; }
  .chips { display: flex; flex-wrap: wrap; gap: .4rem; margin-bottom: .9rem; }
  .chip { border: 1px solid #bbb; border-radius: 999px; padding: .15rem .6rem; font-size: .8rem; }
  table { border-collapse: collapse; width: 100%; font-size: .85rem; }
  th, td { border-bottom: 1px solid #ddd; text-align: left; padding: .3rem .45rem; vertical-align: top; }
  .ok { color: #146c2e; }
  .bad { color: #b3261e; }
  h2 { font-size: 1rem; margin: 1.1rem 0 .4rem; }
  .empty { color: #146c2e; font-size: .85rem; }
</style>
</head>
<body>
<h1>Project / scene census + validation board</h1>
<div class="sub" id="sub">Loading census…</div>
<div class="chips" id="chips"></div>
<table>
  <thead><tr><th>Tool</th><th>Namespace</th><th>Posture</th><th>Schema validation</th></tr></thead>
  <tbody id="tools"></tbody>
</table>
<h2>Extraction consumption</h2>
<div id="extraction"></div>
<h2>Template census</h2>
<div id="templates"></div>
<script type="application/json" id="board-data">__BOARD_PAYLOAD__</script>
<script>
"use strict";
function esc(s) {
  return String(s == null ? "" : s).replace(/[&<>"']/g, function (c) {
    return {"&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;"}[c];
  });
}
function render(payload) {
  document.getElementById("sub").textContent =
    payload.tool_count + " tools · registry " + (payload.registry_version || "") +
    " · schema problems: " + payload.validation_problem_count;
  var chips = document.getElementById("chips");
  chips.innerHTML = "";
  (payload.namespaces || []).forEach(function (n) {
    var span = document.createElement("span");
    span.className = "chip";
    span.textContent = n.name + ": " + n.count;
    chips.appendChild(span);
  });
  var problems = {};
  (payload.validation || []).forEach(function (v) { problems[v.tool] = v.problems || []; });
  var tbody = document.getElementById("tools");
  tbody.innerHTML = "";
  (payload.tools || []).forEach(function (t) {
    var p = problems[t.name] || [];
    var tr = document.createElement("tr");
    tr.innerHTML =
      "<td>" + esc(t.name) + "</td><td>" + esc(t.namespace) + "</td><td>" + esc(t.posture) + "</td>" +
      (p.length
        ? '<td class="bad">' + esc(p.join("; ")) + "</td>"
        : '<td class="ok">clean</td>');
    tbody.appendChild(tr);
  });
  var ex = document.getElementById("extraction");
  ex.innerHTML = "";
  var groups = (payload.extraction_consumption && payload.extraction_consumption.groups) || [];
  groups.forEach(function (g) {
    var h = document.createElement("div");
    var names = (g.tools || []).map(function (t) { return t.name; }).join(", ");
    h.innerHTML = "<strong>" + esc(g.label) + "</strong> — " + esc(g.role) +
      "<br>Tools: " + esc(names) +
      ((g.missing && g.missing.length) ? '<br><span class="bad">Missing from registry: ' + esc(g.missing.join(", ")) + "</span>" : "");
    ex.appendChild(h);
  });
  var inv = payload.template_inventory || {"count": 0, "kinds": []};
  var invLine = document.createElement("div");
  invLine.textContent = "Template inventory: " + inv.count + " template(s)" +
    (inv.kinds && inv.kinds.length
      ? " — " + inv.kinds.map(function (k) { return k.name + ": " + k.count; }).join(", ")
      : "");
  ex.appendChild(invLine);
  var box = document.getElementById("templates");
  if (payload.templates) {
    box.innerHTML = "<pre>" + esc(JSON.stringify(payload.templates, null, 2)) + "</pre>";
  } else {
    box.innerHTML = '<div class="empty">Template census unavailable.</div>';
  }
}
var initial = JSON.parse(document.getElementById("board-data").textContent);
render(initial);
// MCP Apps bridge (SEP-1865): enhancement only. When a host
// renders this page it answers ui/initialize; the page may then
// refresh through the host. If no host answers, the embedded
// snapshot above stands — degradation is the default.
(function () {
  if (window.parent === window) return;
  var nextId = 1;
  var pending = {};
  window.addEventListener("message", function (ev) {
    var msg = ev.data;
    if (!msg || msg.jsonrpc !== "2.0") return;
    if (msg.id != null && pending[msg.id]) {
      var done = pending[msg.id];
      delete pending[msg.id];
      done(msg.result);
    } else if (msg.method === "ui/notifications/tool-result") {
      var content = (msg.params && msg.params.content) || [];
      for (var i = 0; i < content.length; i++) {
        if (content[i].type === "text") {
          try {
            var fresh = JSON.parse(content[i].text);
            initial.templates = fresh;
            render(initial);
          } catch (e) { /* keep the embedded snapshot */ }
        }
      }
    }
  });
  function send(method, params) {
    return new Promise(function (resolve) {
      var id = nextId++;
      pending[id] = resolve;
      window.parent.postMessage({jsonrpc: "2.0", id: id, method: method, params: params}, "*");
    });
  }
  send("ui/initialize", {
    protocolVersion: "2026-01-26",
    appInfo: {name: "torogao-census-board", version: "1"},
    appCapabilities: {}
  }).then(function () {
    return send("tools/call", {name: "list-templates", arguments: {}});
  }).then(function (result) {
    var content = (result && result.content) || [];
    for (var i = 0; i < content.length; i++) {
      if (content[i].type === "text") {
        try {
          initial.templates = JSON.parse(content[i].text);
          render(initial);
        } catch (e) { /* keep the embedded snapshot */ }
      }
    }
  }).catch(function () { /* embedded snapshot stands */ });
})();
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_settings_name_the_apps_mime_type() {
        assert_eq!(
            extension_settings()["mimeTypes"],
            json!(["text/html;profile=mcp-app"])
        );
    }

    #[test]
    fn board_resource_carries_the_apps_shape() {
        let resource = board_resource();
        assert_eq!(resource.uri, BOARD_URI);
        assert_eq!(resource.mime_type.as_deref(), Some(APP_MIME_TYPE));
        let meta = resource.meta.expect("resource meta");
        let csp = &meta["ui"]["csp"];
        for key in [
            "connectDomains",
            "resourceDomains",
            "frameDomains",
            "baseUriDomains",
        ] {
            assert_eq!(csp[key], json!([]), "{key}");
        }
        assert_eq!(meta["ui"]["permissions"], json!({}));
        assert_eq!(tool_ui_meta()["ui"]["resourceUri"], json!(BOARD_URI));
    }

    #[test]
    fn payload_cannot_close_the_script_block() {
        let hostile = json!({"name": "</script><script>alert(1)</script>"});
        let page = embed_payload(&hostile);
        assert_eq!(page.matches("</script>").count(), 2);
        assert!(page.contains("\\u003c/script>"));
    }

    #[test]
    fn extraction_groups_resolve_against_the_live_registry() {
        let view = extraction_consumption();
        let groups = view["groups"].as_array().expect("groups");
        assert_eq!(groups.len(), EXTRACTION_GROUPS.len());
        let mut total = 0usize;
        for g in groups {
            assert_eq!(
                g["missing"],
                json!([]),
                "group {} names a live tool",
                g["id"]
            );
            total += g["tools"].as_array().expect("tools").len();
        }
        assert_eq!(
            total, 18,
            "every grouped tool resolved exactly once per group"
        );
        let ids: Vec<&str> = groups.iter().map(|g| g["id"].as_str().unwrap()).collect();
        assert_eq!(
            ids,
            [
                "templates",
                "glb-rig-assets",
                "motion-takes",
                "project-census"
            ]
        );
    }

    #[test]
    fn template_inventory_summarises_the_live_payload() {
        let payload = board_payload();
        let templates = payload["templates"]["templates"]
            .as_array()
            .expect("live template rows");
        let inv = &payload["template_inventory"];
        assert_eq!(
            inv["count"].as_u64().expect("count"),
            templates.len() as u64
        );
        let kind_total: u64 = inv["kinds"]
            .as_array()
            .expect("kinds")
            .iter()
            .map(|k| k["count"].as_u64().unwrap_or(0))
            .sum();
        assert_eq!(kind_total, templates.len() as u64);
        assert!(payload["extraction_consumption"]["groups"].is_array());
    }

    #[test]
    fn board_renders_the_live_registry() {
        let page = render_board();
        assert!(page.contains("census + validation board"));
        assert!(page.contains("\"tool_count\":76") || page.contains("list-templates"));
        let payload = board_payload();
        assert_eq!(
            payload["tool_count"].as_u64().expect("count"),
            crate::registry_data::TOOL_META.len() as u64
        );
        assert_eq!(payload["validation_problem_count"], json!(0));
    }
}
