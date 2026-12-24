//! `torogao-model-mcp` — the MCP face of the modeling
//! surface: four tools over one stateful [`Session`] behind a
//! mutex, on stdio. Built only with the crate's `mcp` feature
//! (see the `[[bin]] required-features` stanza in Cargo.toml);
//! this is the only place the rmcp/tokio stack appears.
//!
//! Tools: `eval` (run a Sculta-Pipe script transactionally),
//! `inspect` (observation lines or a spec topic), `tx`
//! (checkpoint / rollback / undo / redo), `export` (write a
//! part or the scene to a mesh file). Exports and renders go
//! to paths on disk; tool results are observation text plus
//! the paths written.

use std::sync::{Arc, Mutex};

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::schemars;
use rmcp::transport::stdio;
use rmcp::{ErrorData as McpError, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use serde::Deserialize;
use torogao_model::export::{unit_from, write_3mf, write_glb, write_obj, write_step, write_stl};
use torogao_model::mesh::Mesh;
use torogao_model::ops;
use torogao_model::render::{View, render_views};
use torogao_model::tx::Session;

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct EvalArgs {
    /// Sculta-Pipe script; one call is one transaction.
    script: String,
    /// Also export after evaluating (format from
    /// export_format or the path extension).
    export_path: Option<String>,
    /// stl | obj | glb | 3mf | step (default: from the path).
    export_format: Option<String>,
    /// Also render a quad-view PNG to this path.
    render_path: Option<String>,
    /// Part to export/render (default: last bound part).
    part: Option<String>,
    /// Export/render all parts together.
    scene: Option<bool>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct InspectArgs {
    /// One part's observation line (default: all parts).
    part: Option<String>,
    /// Spec topic instead: primitives | ops | selectors |
    /// math | units | formats | remainder.
    topic: Option<String>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct TxArgs {
    /// checkpoint | rollback | undo | redo
    action: String,
    /// Checkpoint tag (checkpoint/rollback; default "default").
    tag: Option<String>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct ExportArgs {
    /// Destination file path.
    path: String,
    /// stl | obj | glb | 3mf | step (default: from the path).
    format: Option<String>,
    /// Part to export (default: last bound / last part).
    part: Option<String>,
    /// Export all parts together.
    scene: Option<bool>,
}

#[derive(Clone)]
struct ModelServer {
    session: Arc<Mutex<Session>>,
    // Read by the #[tool_handler]-generated dispatch; the
    // dead-code lint does not see through the macro.
    #[allow(dead_code)]
    tool_router: ToolRouter<ModelServer>,
}

impl ModelServer {
    fn new() -> ModelServer {
        ModelServer {
            session: Arc::new(Mutex::new(Session::new())),
            tool_router: Self::tool_router(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Session> {
        self.session.lock().expect("session mutex poisoned")
    }
}

/// The parts an export acts on (mirrors the CLI's rule).
fn collect_parts(
    session: &Session,
    scene: bool,
    part: Option<&str>,
    last_bound: Option<&str>,
) -> Result<Vec<(String, Arc<Mesh>)>, String> {
    let doc = session.document();
    if scene {
        let parts: Vec<(String, Arc<Mesh>)> = doc
            .part_names()
            .filter_map(|name| doc.part(name).map(|m| (name.to_string(), m)))
            .collect();
        if parts.is_empty() {
            return Err("the scene has no parts to export".to_string());
        }
        return Ok(parts);
    }
    let name = part
        .map(|s| s.to_string())
        .or_else(|| last_bound.map(|s| s.to_string()))
        .or_else(|| doc.part_names().last().map(|s| s.to_string()))
        .ok_or("the scene has no parts to export")?;
    match doc.part(&name) {
        Some(mesh) => Ok(vec![(name, mesh)]),
        None => Err(format!("part '{name}' does not exist")),
    }
}

fn format_of(format: Option<&str>, path: &str) -> String {
    if let Some(format) = format {
        return format.to_lowercase();
    }
    let lower = path.to_lowercase();
    for ext in ["stl", "obj", "glb", "3mf", "step", "stp"] {
        if lower.ends_with(&format!(".{ext}")) {
            return ext.to_string();
        }
    }
    "glb".to_string()
}

fn write_export(
    session: &Session,
    parts: &[(String, Arc<Mesh>)],
    format: &str,
    path: &str,
) -> Result<(), String> {
    let refs: Vec<(&str, &Mesh)> = parts
        .iter()
        .map(|(n, m)| (n.as_str(), m.as_ref()))
        .collect();
    let unit = unit_from(session.unit_symbol())
        .ok_or_else(|| format!("unknown session unit '{}'", session.unit_symbol()))?;
    let bytes: Vec<u8> = match format {
        "stl" => {
            if refs.len() == 1 {
                write_stl(refs[0].1)
            } else {
                let meshes: Vec<Mesh> = parts.iter().map(|(_, m)| (**m).clone()).collect();
                let merged =
                    ops::merge(&meshes).map_err(|e| format!("merging parts for STL: {e}"))?;
                write_stl(&merged)
            }
        }
        "obj" => write_obj(&refs).into_bytes(),
        "glb" => write_glb(
            &refs,
            &unit,
            session.document().images(),
            session.document().samplers(),
            session.document().skeletons(),
            session.document().animations(),
        )
        .map_err(|e| format!("{e}"))?,
        "3mf" => write_3mf(&refs, &unit),
        "step" | "stp" => write_step(&refs, &unit).into_bytes(),
        other => {
            return Err(format!(
                "unknown export format '{other}' (want stl, obj, glb, 3mf or step)"
            ));
        }
    };
    std::fs::write(path, bytes).map_err(|e| format!("writing {path}: {e}"))
}

fn write_render(parts: &[(String, Arc<Mesh>)], path: &str) -> Result<(), String> {
    let refs: Vec<(&str, &Mesh)> = parts
        .iter()
        .map(|(n, m)| (n.as_str(), m.as_ref()))
        .collect();
    let png = render_views(&refs, View::Quad, 512);
    std::fs::write(path, png).map_err(|e| format!("writing {path}: {e}"))
}

fn ok(text: String) -> Result<CallToolResult, McpError> {
    Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
}

fn err_result(text: String) -> Result<CallToolResult, McpError> {
    Ok(CallToolResult::error(vec![ContentBlock::text(text)]))
}

#[tool_router]
impl ModelServer {
    #[tool(
        description = "Evaluate a Sculta-Pipe script as one transaction on the persistent session; returns observation lines. Optional export_path/render_path write files in the same call."
    )]
    async fn eval(
        &self,
        Parameters(args): Parameters<EvalArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut session = self.lock();
        let report = match session.eval_script(&args.script) {
            Ok(report) => report,
            Err(e) => return err_result(format!("ERR: {e}")),
        };
        let mut text = report.observations.join("\n");
        let last = report.bound.last().map(|s| s.as_str());
        if let Some(path) = &args.export_path {
            let format = format_of(args.export_format.as_deref(), path);
            match collect_parts(
                &session,
                args.scene.unwrap_or(false),
                args.part.as_deref(),
                last,
            )
            .and_then(|parts| write_export(&session, &parts, &format, path))
            {
                Ok(()) => text.push_str(&format!("\nexported: {path} ({format})")),
                Err(e) => return err_result(format!("ERR: {e}")),
            }
        }
        if let Some(path) = &args.render_path {
            match collect_parts(
                &session,
                args.scene.unwrap_or(false),
                args.part.as_deref(),
                last,
            )
            .and_then(|parts| write_render(&parts, path))
            {
                Ok(()) => text.push_str(&format!("\nrendered: {path}")),
                Err(e) => return err_result(format!("ERR: {e}")),
            }
        }
        ok(text)
    }

    #[tool(
        description = "Observe the session: compact per-part lines (name, verts, faces, volume, bbox, watertight), one part with part=, or a spec topic with topic=."
    )]
    async fn inspect(
        &self,
        Parameters(args): Parameters<InspectArgs>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(topic) = &args.topic {
            return match spec_topic(topic) {
                Some(text) => ok(text),
                None => err_result(format!(
                    "ERR: unknown spec topic '{topic}' (want primitives, ops, selectors, math, units, formats or remainder)"
                )),
            };
        }
        let session = self.lock();
        ok(session.observe(args.part.as_deref()))
    }

    #[tool(
        description = "Session transactions: action checkpoint|rollback|undo|redo, with tag for checkpoint/rollback (default \"default\")."
    )]
    async fn tx(&self, Parameters(args): Parameters<TxArgs>) -> Result<CallToolResult, McpError> {
        let mut session = self.lock();
        let tag = args.tag.as_deref().unwrap_or("default");
        match args.action.as_str() {
            "checkpoint" => {
                session.checkpoint(tag);
                ok(format!("checkpoint '{tag}' set"))
            }
            "rollback" => match session.restore_checkpoint(tag) {
                Ok(()) => ok(session.observe(None)),
                Err(e) => err_result(format!("ERR: {e}")),
            },
            "undo" => ok(format!("undo: {}", session.undo())),
            "redo" => ok(format!("redo: {}", session.redo())),
            other => err_result(format!(
                "ERR: unknown tx action '{other}' (want checkpoint, rollback, undo or redo)"
            )),
        }
    }

    #[tool(
        description = "Export a part (or the whole scene with scene=true) to a mesh file at path; format stl|obj|glb|3mf|step from format= or the path extension."
    )]
    async fn export(
        &self,
        Parameters(args): Parameters<ExportArgs>,
    ) -> Result<CallToolResult, McpError> {
        let session = self.lock();
        let format = format_of(args.format.as_deref(), &args.path);
        match collect_parts(
            &session,
            args.scene.unwrap_or(false),
            args.part.as_deref(),
            None,
        )
        .and_then(|parts| write_export(&session, &parts, &format, &args.path))
        {
            Ok(()) => ok(format!("exported: {} ({format})", args.path)),
            Err(e) => err_result(format!("ERR: {e}")),
        }
    }
}

#[tool_handler]
impl ServerHandler for ModelServer {
    fn get_info(&self) -> ServerConfig {
        let mut config = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        config.server_info = Implementation::new("torogao-model", env!("CARGO_PKG_VERSION"));
        config
    }
}

fn spec_topic(name: &str) -> Option<String> {
    let text = match name {
        "primitives" => {
            "box(sx,sy,sz) cyl(r,h,segs=32,axis=\"z\") cone(r0,r1,h) sphere(r,segs=32,rings=) icosphere(r,subdiv=1) torus(R,r,segs=32,rings=) pipe(ro,ri,h) revolve(profile,segs=32) extrude2d(poly,z0,z1,holes=) loft(sections,segs=24,exact=false) tube(path,r=0.08,segs=16) arc_tube(center=,rx=,rz=,start=-90,end=90,r=0.08,segs=32) sweep(profile,path,scale_end=1,twist=0,closed=false) load(path). All accept at= (centre point or list of points, 512 max) and z0= (base height). bezier(points,segs=24)/nurbs(points,degree=3,segs=32,weights=) return paths."
        }
        "ops" => {
            "Stages: move rot scale mirror align align_z0 on(base,gap=0) add(tool,at=) cut(tool,at=) intersect(tool) bevel(edges,w,segs=1) shell(t,open_top=true) subsurf(levels=1) extrude(faces,d) inset(faces,amt,depth=0) mat(name,color=,metallic=,roughness=,emissive=,emissive_strength=,double_sided=,faces=,map=,mr_map=,normal_map=,emissive_map=,occlusion_map=) color(r,g,b[,a]) array(n,step=)/pattern_linear radial(n,r=,axis=)/pattern_radial tag(name) section(z) uv_project(kind,axis=,faces=,set=) uv_transform(scale=,offset=,rotate=,flip=,faces=,set=) add_target(name,from=posed) set_weight(name,w) drop_target(name) bend(axis,angle,center=) twist(axis,angle,from=,to=) taper(axis,from_scale,to_scale,from=,to=) paint_weight(joint=,w=1.0,faces=). UV kinds: planar/box/cylindrical; set=0 is TEXCOORD_0 (default), set=1 is TEXCOORD_1. Transforms/merge/tag/mat/color carry UVs; extrude/inset keep by provenance; bevel/shell/subsurf/booleans/section clear UVs, reported as uv-cleared observation lines. Morphs: add_target computes posed-base deltas per vertex (count mismatch/duplicate name refuse); set_weight needs w in [0,1]; only POSITION deltas carried in v1. Vertex-moving transforms transform deltas as directions; topology ops clear targets, reported as morph-cleared lines; merge requires equal target name sets. Deforms move positions only, carry UVs, and refuse on target-carrying meshes. Skins: skeleton(name, [joint,...]) authors a skeleton (joint = (name, parent, (tx,ty,tz)[, rotation[, scale]]) or a (key, value) record with keys name/parent/t/r/s/ibm); skin(part, skeleton=name) binds with all-zero weights; paint_weight hard-assigns one joint (w must be 1.0). Mesh transforms never touch joint data; topology ops clear skins, reported as skin-cleared lines. Animation: animate(name, [channel,...]), channel = (target, path, times, values[, interpolation]), target (\"part\", name)|(\"joint\", skeleton, joint)|(\"morph\", part), interpolation linear/step/cubic. inspect shows MORPH[name=weight,...], SKIN[i: bound=B unbound=U], skeleton and animation censuses. Tool args: mesh, call, or bare part name."
        }
        "selectors" => {
            "Edge selectors: vertical horizontal top_rim bottom_rim outer_rim boundary sharp sharp:<deg> all. Face selectors: top bottom front back left right sides all tagged:<name>. Strings or bare identifiers in selector position."
        }
        "math" => {
            "+ - * / // % floor semantics; string+ joins; list+list concatenates; sqrt sin cos tan asin acos atan atan2 abs deg rad floor ceil round min max clamp pow len sum pi; rand(i, seed=0) SplitMix64 over IEEE-754 bits, [0,1); range(a[,b[,step]]) 512 max; comprehensions [e for x in xs]; macros def name(p, q=d) = expr."
        }
        "units" => {
            "units(\"m\"|\"cm\"|\"mm\"|\"um\"|\"in\"|\"ft\"), default m. GLB scales to meters; 3MF/STEP declare; STL/OBJ raw."
        }
        "formats" => {
            "Export stl obj glb 3mf step; import via load(): obj stl glb. Textures: image(name, path) binds a magic-validated PNG/JPEG into the document image table; mat() *_map kwargs name bound images. GLB carries TEXCOORD_0 and TEXCOORD_1, BIN-embedded images, samplers and PBR textureInfo both ways; external-uri images refuse at import, a texCoord 1 slot needs the mesh to carry TEXCOORD_1, texCoord >= 2 and KHR_texture_transform refuse at import. GLB carries morph targets both ways (POSITION deltas, sparse honoured, mesh weights, extras.targetNames); a target's NORMAL/TANGENT deltas drop by name in an import note. GLB carries skins both ways (synthesised joint nodes under a skeleton root, inverse bind matrices carried or computed from bind-pose TRS, JOINTS_0 u16 / WEIGHTS_0 f32) and animations both ways (channels on part nodes, joint nodes or morph weights; unmappable targets refuse by name). OBJ carries vt both ways. Render: software PNG quad/front/back/right/left/top/iso (CLI)."
        }
        "remainder" => {
            "Not in subset: gear/thread/text3d, compact dialect, group()/pivot()/smooth()/flat(), unwrap/decimate/remesh topics, SVG blueprint, .blend bridge, analytic STEP."
        }
        _ => return None,
    };
    Some(text.to_string())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let service = ModelServer::new().serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
