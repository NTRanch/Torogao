//! `torogao-model` — the hand-driven face of the modeling
//! surface: evaluate Sculta-Pipe scripts, inspect parts,
//! render proof views, and export STL / OBJ / GLB / 3MF /
//! STEP. Hand-rolled argument parsing (no clap): the surface
//! is small and the flags are stable.
//!
//! Exit codes: 0 success; 1 script/eval or IO error; 2 usage.

use std::io::Read as _;
use std::process::ExitCode;
use std::sync::Arc;

use torogao_model::export::{unit_from, write_3mf, write_glb, write_obj, write_step, write_stl};
use torogao_model::mesh::Mesh;
use torogao_model::ops;
use torogao_model::render::{View, render_views};
use torogao_model::tx::Session;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::from(0),
        Err((code, msg)) => {
            eprintln!("torogao-model: {msg}");
            ExitCode::from(code)
        }
    }
}

fn usage(msg: &str) -> (u8, String) {
    (
        2,
        format!(
            "{msg}\nusage:\n  torogao-model eval <script|-> [--out PATH] [--format stl|obj|glb|3mf|step] [--render PATH.png] [--view quad|front|back|right|left|top|iso] [--scene] [--unit m|cm|mm|um|in|ft]\n  torogao-model inspect <script|-> [part]\n  torogao-model render <script|-> --out PATH.png [--view v] [--scene] [--unit u]\n  torogao-model repl\n  torogao-model spec [--topic NAME]"
        ),
    )
}

fn failure(msg: String) -> (u8, String) {
    (1, msg)
}

/// Read a script argument: a file path, `-` for stdin, or —
/// when no such file exists — the argument itself as inline
/// script text (handy for one-liners).
fn read_script(arg: &str) -> Result<String, (u8, String)> {
    if arg == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| failure(format!("reading stdin: {e}")))?;
        return Ok(text);
    }
    match std::fs::read_to_string(arg) {
        Ok(text) => Ok(text),
        Err(_) => Ok(arg.to_string()),
    }
}

struct Flags {
    positional: Vec<String>,
    out: Option<String>,
    format: Option<String>,
    render: Option<String>,
    view: String,
    scene: bool,
    unit: Option<String>,
    topic: Option<String>,
}

fn parse_flags(args: &[String]) -> Result<Flags, (u8, String)> {
    let mut flags = Flags {
        positional: Vec::new(),
        out: None,
        format: None,
        render: None,
        view: "quad".to_string(),
        scene: false,
        unit: None,
        topic: None,
    };
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let take = |i: &mut usize| -> Result<String, (u8, String)> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| usage(&format!("flag {arg} needs a value")))
        };
        match arg.as_str() {
            "--out" | "-o" => flags.out = Some(take(&mut i)?),
            "--format" => flags.format = Some(take(&mut i)?),
            "--render" => flags.render = Some(take(&mut i)?),
            "--view" => flags.view = take(&mut i)?,
            "--unit" | "-u" => flags.unit = Some(take(&mut i)?),
            "--topic" => flags.topic = Some(take(&mut i)?),
            "--scene" => flags.scene = true,
            _ if arg.starts_with("--") => {
                return Err(usage(&format!("unknown flag {arg}")));
            }
            _ => flags.positional.push(arg.clone()),
        }
        i += 1;
    }
    Ok(flags)
}

fn new_session(flags: &Flags) -> Result<Session, (u8, String)> {
    let mut session = Session::new();
    if let Some(unit) = &flags.unit {
        if unit_from(unit).is_none() {
            return Err(failure(format!(
                "unknown unit '{unit}' (want m, cm, mm, um, in or ft)"
            )));
        }
        // The CLI is outside the crate, so it cannot call the
        // pub(crate) setter; the script-level route is the
        // public one: an initial units() statement.
        session
            .eval_script(&format!("units(\"{unit}\")"))
            .map_err(|e| failure(format!("{e}")))?;
    }
    Ok(session)
}

fn view_of(name: &str) -> Result<View, (u8, String)> {
    match name {
        "quad" => Ok(View::Quad),
        "front" => Ok(View::Front),
        "back" => Ok(View::Back),
        "right" => Ok(View::Right),
        "left" => Ok(View::Left),
        "top" => Ok(View::Top),
        "iso" => Ok(View::Iso),
        other => Err(usage(&format!(
            "unknown view '{other}' (want quad, front, back, right, left, top or iso)"
        ))),
    }
}

/// The parts an export or render acts on: all parts with
/// `--scene`, else one part (the named one, else the last one
/// the script bound, else the only part).
/// Named parts with their meshes, in document order.
type Parts = Vec<(String, Arc<Mesh>)>;

fn collect_parts(
    session: &Session,
    scene: bool,
    part: Option<&str>,
    last_bound: Option<&str>,
) -> Result<Parts, (u8, String)> {
    let doc = session.document();
    if scene {
        let parts: Parts = doc
            .part_names()
            .filter_map(|name| doc.part(name).map(|m| (name.to_string(), m)))
            .collect();
        if parts.is_empty() {
            return Err(failure("the scene has no parts to export".to_string()));
        }
        return Ok(parts);
    }
    let name = part
        .map(|s| s.to_string())
        .or_else(|| last_bound.map(|s| s.to_string()))
        .or_else(|| doc.part_names().last().map(|s| s.to_string()))
        .ok_or_else(|| failure("the scene has no parts to export".to_string()))?;
    match doc.part(&name) {
        Some(mesh) => Ok(vec![(name, mesh)]),
        None => Err(failure(format!("part '{name}' does not exist"))),
    }
}

fn export_format(flags: &Flags, out: &str) -> String {
    if let Some(format) = &flags.format {
        return format.to_lowercase();
    }
    let lower = out.to_lowercase();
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
) -> Result<(), (u8, String)> {
    let refs: Vec<(&str, &Mesh)> = parts
        .iter()
        .map(|(n, m)| (n.as_str(), m.as_ref()))
        .collect();
    let unit = unit_from(session.unit_symbol())
        .ok_or_else(|| failure(format!("unknown session unit '{}'", session.unit_symbol())))?;
    let bytes: Vec<u8> = match format {
        "stl" => {
            if refs.len() == 1 {
                write_stl(refs[0].1)
            } else {
                let meshes: Vec<Mesh> = parts.iter().map(|(_, m)| (**m).clone()).collect();
                let merged = ops::merge(&meshes)
                    .map_err(|e| failure(format!("merging parts for STL: {e}")))?;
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
        .map_err(|e| failure(format!("{e}")))?,
        "3mf" => write_3mf(&refs, &unit),
        "step" | "stp" => write_step(&refs, &unit).into_bytes(),
        other => {
            return Err(usage(&format!(
                "unknown export format '{other}' (want stl, obj, glb, 3mf or step)"
            )));
        }
    };
    std::fs::write(path, bytes).map_err(|e| failure(format!("writing {path}: {e}")))?;
    Ok(())
}

fn write_render(
    parts: &[(String, Arc<Mesh>)],
    view_name: &str,
    path: &str,
) -> Result<(), (u8, String)> {
    let view = view_of(view_name)?;
    let refs: Vec<(&str, &Mesh)> = parts
        .iter()
        .map(|(n, m)| (n.as_str(), m.as_ref()))
        .collect();
    let png = render_views(&refs, view, 512);
    std::fs::write(path, png).map_err(|e| failure(format!("writing {path}: {e}")))?;
    Ok(())
}

fn run(args: &[String]) -> Result<(), (u8, String)> {
    let (cmd, rest) = match args.split_first() {
        Some((c, r)) => (c.as_str(), r),
        None => return Err(usage("no subcommand given")),
    };
    match cmd {
        "eval" => {
            let flags = parse_flags(rest)?;
            let script_arg = flags
                .positional
                .first()
                .ok_or_else(|| usage("eval needs a script file, '-' or inline text"))?;
            let src = read_script(script_arg)?;
            let mut session = new_session(&flags)?;
            let report = session
                .eval_script(&src)
                .map_err(|e| failure(format!("{e}")))?;
            for line in &report.observations {
                println!("{line}");
            }
            let last = report.bound.last().map(|s| s.as_str());
            if let Some(out) = &flags.out {
                let parts = collect_parts(&session, flags.scene, None, last)?;
                let format = export_format(&flags, out);
                write_export(&session, &parts, &format, out)?;
                println!("wrote {out} ({format})");
            }
            if let Some(render_path) = &flags.render {
                let parts = collect_parts(&session, flags.scene, None, last)?;
                write_render(&parts, &flags.view, render_path)?;
                println!("wrote {render_path}");
            }
            Ok(())
        }
        "inspect" => {
            let flags = parse_flags(rest)?;
            let script_arg = flags
                .positional
                .first()
                .ok_or_else(|| usage("inspect needs a script file, '-' or inline text"))?;
            let src = read_script(script_arg)?;
            let mut session = new_session(&flags)?;
            session
                .eval_script(&src)
                .map_err(|e| failure(format!("{e}")))?;
            let part = flags.positional.get(1).map(|s| s.as_str());
            println!("{}", session.observe(part));
            Ok(())
        }
        "render" => {
            let flags = parse_flags(rest)?;
            let script_arg = flags
                .positional
                .first()
                .ok_or_else(|| usage("render needs a script file, '-' or inline text"))?;
            let out = flags
                .out
                .clone()
                .ok_or_else(|| usage("render needs --out PATH.png"))?;
            let src = read_script(script_arg)?;
            let mut session = new_session(&flags)?;
            let report = session
                .eval_script(&src)
                .map_err(|e| failure(format!("{e}")))?;
            let last = report.bound.last().map(|s| s.as_str());
            let parts = collect_parts(&session, flags.scene, None, last)?;
            write_render(&parts, &flags.view, &out)?;
            println!("wrote {out}");
            Ok(())
        }
        "repl" => repl(),
        "spec" => {
            let flags = parse_flags(rest)?;
            let topic = flags
                .topic
                .as_deref()
                .or_else(|| flags.positional.first().map(|s| s.as_str()));
            match topic {
                Some(name) => match spec_topic(name) {
                    Some(text) => {
                        print!("{text}");
                        Ok(())
                    }
                    None => Err(usage(&format!(
                        "unknown spec topic '{name}' (want primitives, ops, selectors, math, units, formats or remainder)"
                    ))),
                },
                None => {
                    print!("{SPEC}");
                    Ok(())
                }
            }
        }
        "version" | "--version" | "-V" => {
            println!("torogao-model {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "help" | "--help" | "-h" => Err(usage("")),
        other => Err(usage(&format!("unknown subcommand '{other}'"))),
    }
}

fn repl() -> Result<(), (u8, String)> {
    let mut session = Session::new();
    let stdin = std::io::stdin();
    println!(
        "torogao-model repl — one script per line; :quit, :inspect [part], :undo, :redo, :checkpoint <tag>, :rollback <tag>"
    );
    loop {
        let mut line = String::new();
        let n = stdin
            .read_line(&mut line)
            .map_err(|e| failure(format!("reading stdin: {e}")))?;
        if n == 0 {
            break;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(cmd) = line.strip_prefix(':') {
            let mut words = cmd.split_whitespace();
            match words.next() {
                Some("quit") | Some("q") => break,
                Some("inspect") => println!("{}", session.observe(words.next())),
                Some("undo") => println!("undo: {}", session.undo()),
                Some("redo") => println!("redo: {}", session.redo()),
                Some("checkpoint") => match words.next() {
                    Some(tag) => {
                        session.checkpoint(tag);
                        println!("checkpoint '{tag}' set");
                    }
                    None => println!("usage: :checkpoint <tag>"),
                },
                Some("rollback") => match words.next() {
                    Some(tag) => match session.restore_checkpoint(tag) {
                        Ok(()) => println!("{}", session.observe(None)),
                        Err(e) => println!("error: {e}"),
                    },
                    None => println!("usage: :rollback <tag>"),
                },
                _ => println!("unknown repl command ':{cmd}'"),
            }
            continue;
        }
        match session.eval_script(line) {
            Ok(report) => {
                for line in &report.observations {
                    println!("{line}");
                }
            }
            Err(e) => println!("error: {e}"),
        }
    }
    Ok(())
}

fn spec_topic(name: &str) -> Option<String> {
    let text = match name {
        "primitives" => {
            "SOURCES\n  box(sx, sy, sz, at=, z0=)  cyl(r, h, segs=32, axis=\"z\", at=, z0=)\n  cone(r0, r1, h, segs=32)  sphere(r, segs=32, rings=)  icosphere(r, subdiv=1)\n  torus(R, r, segs=32, rings=)  pipe(ro, ri, h, segs=32)\n  revolve([(r, z), ...], segs=32)  extrude2d([(x, y), ...], z0, z1, holes=)\n  loft([(z, [(x, y), ...]), ...], segs=24, exact=false)\n  tube(path, r=0.08, segs=16)  arc_tube(center=, rx=, rz=, start=-90, end=90, r=0.08, segs=32)\n  sweep(profile, path, scale_end=1, twist=0, closed=false)  load(\"path.obj|.stl|.glb\")\n  at= takes a point (the primitive's centre lands there) or a list of points\n  (one merged copy per point, 512 max); z0= places the base at z0 first.\n"
        }
        "ops" => {
            "PIPE STAGES (mesh | stage)\n  move(x, y, z)  rot(rx, ry, rz)  scale(sx, sy, sz) or scale(s)  mirror(\"x\"|\"y\"|\"z\")\n  align(\"x\"|\"y\"|\"z\", \"min\"|\"center\"|\"max\", val)  align_z0(z)  on(base, gap=0)\n  add(tool, at=)  cut(tool, at=)  intersect(tool)   (tool: a mesh, a call, or a part name;\n    at= places the tool's centre per point, one boolean per placement)\n  bevel(edges, w, segs=1)  shell(t, open_top=true)  subsurf(levels=1)\n  extrude(faces, d)  inset(faces, amt, depth=0)\n  mat(name, color=(r,g,b[,a]), metallic=0, roughness=0.5, emissive=(r,g,b),\n    emissive_strength=1, double_sided=false, faces=,\n    map=, mr_map=, normal_map=, emissive_map=, occlusion_map=)   color(r, g, b[, a])\n    (the *_map kwargs name an image bound by image(); unknown names refuse)\n  array(n, step=(x,y,z)) / pattern_linear   radial(n, r=, axis=\"z\") / pattern_radial\n  tag(\"name\")  section(z) as a stage\n  uv_project(\"planar\", axis=\"z\") / uv_project(\"box\") / uv_project(\"cylindrical\", axis=\"z\")\n    assigns UVs from positions, normalised over the bbox; faces= scopes it to a\n    face selector (unselected faces keep their UVs; a UV-less mesh is created)\n  uv_transform(scale=(su,sv)|s, offset=(ou,ov), rotate=deg, flip=\"u\"|\"v\"|\"uv\", faces=)\n    in UV space (flip, then rotate about (0.5,0.5), then scale, then offset);\n    refuses on a mesh with no UVs\n  Both UV stages take set=0 (default, TEXCOORD_0) or set=1 (TEXCOORD_1);\n    a mesh may carry both sets, and a material slot with texCoord 1 is\n    lawful exactly when the mesh carries set 1.\n  UV CARRY/CLEAR: move/rot/scale/mirror/align/array/radial/merge/tag/mat/color\n    carry UVs unchanged; extrude/inset keep them by exact provenance;\n    bevel/shell/subsurf/booleans/section CLEAR the set, reported as a\n    uv-cleared line in the eval observations (never silent).\n  MORPHS  add_target(\"name\", from=<posed copy>) authors a morph target:\n    deltas = posed - base per vertex (vertex-count mismatch and duplicate\n    names refuse). set_weight(\"name\", w) sets the default weight, w in\n    [0, 1] (the governed-expression idiom; glTF weights are unbounded in\n    theory). drop_target(\"name\") removes one. Only POSITION deltas are\n    carried in v1 - normal/tangent deltas are out of scope. Transforms\n    that move verts (move/rot/scale/mirror) transform the deltas as\n    directions; topology ops (bevel/shell/subsurf/extrude/inset/\n    booleans/section) CLEAR targets+weights, reported as a morph-cleared\n    line; merge concatenates only when target name sets match, else it\n    refuses by name. inspect shows MORPH[name=weight,...] per part.\n  DEFORM  bend(axis, angle_deg, center=) / twist(axis, angle_deg, from=, to=) /\n    taper(axis, from_scale, to_scale, from=, to=): deterministic position\n    deforms over an axis range (bend rotates progressively past center;\n    twist/taper interpolate over from..to, defaulting to the bbox extent).\n    UVs carry unchanged; a deform on a target-carrying mesh REFUSES by\n    name (the deltas would go stale).\n  SKINS  skeleton(\"name\", [joint, ...]) authors a skeleton as data:\n    each joint is a tuple (name, parent, (tx, ty, tz)) — parent is the\n    parent joint's name or \"\" for a root, and must be named by an\n    earlier joint — optionally extended with a rotation quaternion\n    (x, y, z, w) and a scale (sx, sy, sz); or a record of (key, value)\n    pairs with keys name, parent, t, r, s, ibm (ibm = 16 numbers,\n    column-major inverse bind matrix). skin(\"part\", skeleton=\"name\")\n    binds a part, creating all-zero joint/weight arrays (every vertex\n    unbound). paint_weight(joint=\"spine\", w=1.0, faces=<selector>) is\n    a pipe stage: hard assignment — the named joint becomes the sole\n    influence of every selected face's vertices, so w must be 1.0.\n    Mesh transforms never touch joint data (weights are bind-space);\n    topology ops CLEAR skin/joints/weights, reported as a skin-cleared\n    line; merge keeps a binding only when every input binds the same\n    skeleton. Weight rows must sum to 1 within 1e-3 or be all-zero\n    (unbound); violations refuse by name. inspect shows SKIN[i:\n    bound=B unbound=U] per part and a skeleton census.\n  ANIMATION  animate(\"name\", [channel, ...]) authors an animation:\n    each channel is (target, path, times, values[, interpolation])\n    with target (\"part\", name) | (\"joint\", skeleton, joint) |\n    (\"morph\", part); path \"translation\" | \"rotation\" | \"scale\" |\n    \"weights\"; values are (x, y, z) tuples, (x, y, z, w) quaternions,\n    or per-key weight lists; interpolation \"linear\" (default),\n    \"step\" or \"cubic\" (cubic carries in/out tangents opaquely).\n    Times must be strictly increasing and targets must exist;\n    violations refuse by name. inspect shows an animation census\n    (names, channel counts, duration).\n"
        }
        "selectors" => {
            "SELECTORS (strings, or bare identifiers in selector position)\n  edges (bevel): vertical horizontal top_rim bottom_rim outer_rim boundary\n    sharp sharp:<deg> all\n  faces (extrude, inset, mat faces=): top bottom front back left right sides\n    all tagged:<name>\n"
        }
        "math" => {
            "MATH  + - * / // % with floor semantics (-7 // 2 == -4, -1 % 3 == 2);\n  string + joins strings and numbers; list + list concatenates.\n  sqrt sin cos tan asin acos atan atan2 abs deg rad floor ceil round\n  (halves away from zero) min max (2+ args) clamp pow len sum pi\n  rand(i, seed=0): SplitMix64 over the IEEE-754 bits of i and seed,\n  (mix(bits(i) ^ mix(bits(seed))) >> 11) / 2^53, in [0, 1), stateless.\n  range(n) / range(a, b) / range(a, b, step): 512 items max.\n  A zero result is 0, never -0; a non-finite result is an error.\n"
        }
        "units" => {
            "UNITS  units(\"m\"|\"cm\"|\"mm\"|\"um\"|\"in\"|\"ft\") or --unit; default m.\n  Geometry lives in scene units; GLB export scales to meters, 3MF/STEP\n  declare the unit, STL/OBJ are raw scene units. GLB import scales back.\n"
        }
        "formats" => {
            "FORMATS  export: stl (binary), obj, glb, 3mf, step (faceted AP214).\n  import via load(): obj, stl, glb (32 MB / 200k-face budgets in import).\n  render: software PNG, views quad front back right left top iso.\n  TEXTURES  image(\"name\", \"path.png\") binds a PNG/JPEG file (magic-byte\n  validated; anything else refuses) into the document image table;\n  mat() *_map kwargs name a bound image. GLB import reads images\n  (BIN-embedded only; external uri refuses), textures and samplers\n  and attaches textureInfo to materials; GLB export embeds the\n  images and writes images/samplers/textures + textureInfo.\n  texCoord sets 0 and 1 are carried (a slot naming set 1 needs the\n  mesh to carry TEXCOORD_1, else it refuses by name); texCoord\n  sets >= 2 and KHR_texture_transform refuse by name at import\n  (fail-closed). OBJ carries vt both ways.\n  MORPHS  GLB carries morph targets both ways: primitive targets\n  (POSITION deltas, sparse accessors honoured), mesh weights and\n  extras.targetNames. A target's NORMAL/TANGENT deltas are dropped\n  by name in an import note (never silently).\n  SKINS + ANIMATION  GLB carries skins both ways: the document\n  skeleton table maps to synthesised joint nodes under a named\n  skeleton root, inverse bind matrices (carried, or computed from\n  bind-pose world TRS when absent), JOINTS_0 (u16) / WEIGHTS_0\n  (f32). GLB carries animations both ways: channels target part\n  nodes, joint nodes or morph weights; a channel whose target\n  node maps to nothing refuses by name at import.\n"
        }
        "remainder" => {
            "NOT IN THIS SUBSET (named remainder)\n  gear, thread, text3d primitives; the compact Sculta-DSL dialect;\n  group()/scene-graph pivots; pivot()/smooth()/flat() export defaults;\n  unwrap / decimate / remesh / bisect topics; SVG blueprint;\n  .blend bridge; analytic-surface STEP.\n"
        }
        _ => return None,
    };
    Some(text.to_string())
}

const SPEC: &str = "\
torogao-model — Sculta-Pipe, implemented subset

PROGRAM
  Newline-separated statements; # comments to end of line (never in
  strings). A statement continues while brackets are open, after a
  trailing |, or onto a line that begins with |.
    name = expr            bind a part (mesh) or a variable (other values)
    def name(p, q = d) = expr   macro, callable in later statements
    expr                   bare expression / statement builtin
  Names starting with _ are script-local and never become parts.
  One script is one transaction: any failure rolls back everything;
  success commits as one undo step.

EXPRESSIONS
  Precedence: | (pipe) < + - < * / // % < unary - < call/index < atom.
  Atoms: numbers, \"strings\", identifiers, [lists], (tuples) — a
  3-number tuple is a vec3 — parenthesised expressions, and
  comprehensions [expr for x in iter], [expr for (a, b) in iter]
  where iter is range(...) or a list. Keyword arguments: name=value.
  Values: number, string, bool, list, vec3, mesh.

SOURCES (call position; all accept at= / z0=)
  box(sx, sy, sz)  cyl(r, h, segs=32, axis=\"z\")  cone(r0, r1, h, segs=32)
  sphere(r, segs=32, rings=)  icosphere(r, subdiv=1)
  torus(R, r, segs=32, rings=)  pipe(ro, ri, h, segs=32)
  revolve([(r, z), ...], segs=32)  extrude2d([(x, y), ...], z0, z1, holes=)
  loft([(z, ring), ...], segs=24, exact=false)
  tube(path, r=0.08, segs=16)
  arc_tube(center=(0,0,0), rx=, rz=, start=-90, end=90, r=0.08, segs=32)
  sweep(profile, path, scale_end=1, twist=0, closed=false)
  load(\"file.obj|.stl|.glb\")
  bezier(points, segs=24) and nurbs(points, degree=3, segs=32, weights=)
  return a path (list of vec3) for tube/sweep.
  at= places the primitive's CENTRE at a point, or merges one copy
  per point of a list (512 max). z0= places the base at z0 first.

PIPE STAGES (mesh | stage | ...)
  move(x, y, z)  rot(rx, ry, rz)  scale(sx, sy, sz)  mirror(\"x\")
  align(\"x\", \"min\"|\"center\"|\"max\", val)  align_z0(z)  on(base, gap=0)
  add(tool, at=)  cut(tool, at=)  intersect(tool)
    tool: a mesh value, a call, or a bare part name; at= places the
    tool's centre per point, one boolean per placement.
  bevel(edges, w, segs=1)  shell(t, open_top=true)  subsurf(levels=1)
  extrude(faces, d)  inset(faces, amt, depth=0)
  mat(name, color=(r,g,b[,a]), metallic=0, roughness=0.5, emissive=,
    emissive_strength=1, double_sided=false, faces=,
    map=, mr_map=, normal_map=, emissive_map=, occlusion_map=)
  color(r, g, b[, a])   (colours are display sRGB, stored linear)
  array(n, step=(x,y,z)) / pattern_linear
  radial(n, r=, axis=\"z\") / pattern_radial
  tag(\"name\")  section(z)
  uv_project(\"planar\"|\"box\"|\"cylindrical\", axis=, faces=, set=)
  uv_transform(scale=, offset=, rotate=, flip=, faces=, set=)
    UVs are per-vertex, parallel to verts, in up to two sets
    (set 0 = TEXCOORD_0, set 1 = TEXCOORD_1). uv_project assigns
    them from positions (bbox-normalised); uv_transform works in
    UV space and refuses on a mesh lacking the chosen set.
    Carry/clear per op: transforms/merge/tag/mat/color carry;
    extrude/inset keep by provenance; bevel/shell/subsurf/
    booleans/section clear both sets, and the clear is reported
    in the eval observations.
  add_target(\"name\", from=<posed copy>)  set_weight(\"name\", w)
  drop_target(\"name\")
    Morph targets: dense per-vertex POSITION deltas (v1 carries
    no normal/tangent deltas) plus default weights. add_target
    computes posed - base per vertex; a vertex-count mismatch
    or a duplicate name refuses. set_weight refuses w outside
    [0, 1]. Vertex-moving transforms transform the deltas as
    directions; topology ops clear targets and report a
    morph-cleared observation; merge requires equal target
    name sets and refuses otherwise.
  bend(axis, angle, center=)  twist(axis, angle, from=, to=)
  taper(axis, from_scale, to_scale, from=, to=)
    Deterministic deforms of the base positions over an axis
    range. UVs carry unchanged. A deform on a mesh carrying
    morph targets refuses by name (deltas would go stale).
  paint_weight(joint=, w=1.0, faces=)
    Skin weight painting: hard assignment — the named joint of
    the skeleton the mesh is bound to becomes the sole influence
    of the selected faces' vertices, so w must be exactly 1.0.
    Mesh transforms never touch joint data; topology ops clear
    skin/joints/weights and report a skin-cleared observation.

SELECTORS — strings, or bare identifiers in selector position
  edges: vertical horizontal top_rim bottom_rim outer_rim boundary
         sharp sharp:<deg> all
  faces: top bottom front back left right sides all tagged:<name>

STATEMENT BUILTINS AND QUERIES
  checkpoint(\"tag\")  rollback(\"tag\")  undo()  del(\"name\")
  units(\"m\"|\"cm\"|\"mm\"|\"um\"|\"in\"|\"ft\")
  image(\"name\", \"path.png\")  binds an image (see STATE AND FORMATS)
  skeleton(\"name\", [joint, ...])  authors a skeleton: each joint is
    (name, parent, (tx, ty, tz)[, rotation[, scale]]) with parent a
    joint name or \"\" for a root (named by an earlier joint), or a
    record of (key, value) pairs: name, parent, t, r, s, ibm.
  skin(\"part\", skeleton=\"name\")  binds a part to a skeleton with
    all-zero joint/weight arrays (vertices start unbound).
  animate(\"name\", [channel, ...])  authors an animation: each
    channel is (target, path, times, values[, interpolation]) with
    target (\"part\", name) | (\"joint\", skeleton, joint) |
    (\"morph\", part), path \"translation\"|\"rotation\"|\"scale\"|
    \"weights\", and interpolation \"linear\"|\"step\"|\"cubic\".
  clearance(a, b) -> number (min surface distance; 20k-face cap)
  section(part, z) -> the cross-section sliver mesh; as a bare
    statement it also appends its observation line to the report.

MATH
  + - * / // % with floor semantics (-7 // 2 == -4, -1 % 3 == 2);
  string + joins; list + list concatenates. sqrt sin cos tan asin
  acos atan atan2 abs deg rad floor ceil round (halves away from
  zero) min max clamp pow len sum pi. rand(i, seed=0) is SplitMix64
  over the IEEE-754 bits, in [0, 1), stateless. range(): 512 max.
  Zero is never -0; non-finite results are errors.

BUDGETS (named refusals)
  4096 statements, 8192 comprehension steps, 512 placements per
  call, 2048 macro calls, macro nesting 16, parser nesting 128.

STATE AND FORMATS
  Parts and variables persist across eval calls on one session and
  roll back with transactions. Default export target is the last
  bound part; --scene exports all. Export: stl obj glb 3mf step.
  Render: software PNG (quad front back right left top iso).
  image(\"name\", \"path.png\") binds a validated PNG/JPEG into the
  document image table; mat() *_map kwargs name bound images.
  GLB carries TEXCOORD_0 and TEXCOORD_1, images, samplers and
  PBR textureInfo both ways (BIN-embedded images only; a slot
  naming texCoord 1 needs the mesh to carry TEXCOORD_1, texCoord
  sets >= 2 and KHR_texture_transform refuse at import).
  OBJ carries vt.
  GLB carries morph targets both ways: primitive targets
  (POSITION deltas, sparse accessors honoured), mesh weights
  and extras.targetNames. A target's NORMAL/TANGENT deltas are
  dropped by name in an import note (never silently).
  GLB carries skins both ways: document skeletons synthesise
  joint nodes under a named skeleton root; inverse bind
  matrices are carried or computed from bind-pose world TRS;
  JOINTS_0 (u16) / WEIGHTS_0 (f32) ride as vertex attributes.
  GLB carries animations both ways: channels target part nodes,
  joint nodes or morph weights; unmappable targets refuse by
  name at import.

spec --topic: primitives ops selectors math units formats remainder
";
