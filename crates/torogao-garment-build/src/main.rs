//! garment-build — the G-W1 foundry builder's code surface.
//!
//! Subcommands:
//!   draft   inputs -> garment-draft/1 JSON
//!   build   inputs -> garment GLB + garment-draft/1 +
//!           garment-fit-report/1 in an output directory
//!   verify  a built GLB against its fit report
//!   check   a built GLB against the authoring-spec
//!           acceptance bars (U1/G3/M1, and G4 with
//!           --body-glb)
//!   hash    a JSON document's freeze (dialect A or B)
//!   loft    a garment-draft/1 + body GLB -> garment GLB +
//!           garment-hand-measure/1 + garment-adjustment-
//!           record/1 (the native garment_fit replacement:
//!           --draft --body-glb --out [--adjustments]
//!           [--measure-out] [--record-out])
//!
//! Inputs are always verified: the resolved document and the
//! body document against their freezes of record, the body
//! document's identity against the resolved document, the
//! body GLB by S0 census + skeleton presence.

use std::collections::HashMap;
use std::process::ExitCode;

use serde_json::{json, Value};
use torogao_garment_build::body::BodySurface;
use torogao_garment_build::build::{self, Thresholds};
use torogao_garment_build::canonical::{freeze_a, freeze_b, parse_exact, sha256_hex};
use torogao_garment_build::draft::Draft;
use torogao_garment_build::inputs::{
    load_constants, load_unpinned, verify_freeze, AnchorsDoc, BodyDoc, MaterialsDoc, ResolvedDoc,
};
use torogao_garment_build::{GwbError, GwbResult};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("garment-build: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> GwbResult<()> {
    let (cmd, rest) = args
        .split_first()
        .ok_or_else(|| GwbError::field("usage: garment-build <draft|build|verify|check|hash> [options]".into()))?;
    let opts = parse_opts(rest);
    match cmd.as_str() {
        "draft" => cmd_draft(&opts),
        "build" => cmd_build(&opts),
        "verify" => cmd_verify(&opts),
        "check" => cmd_check(&opts),
        "hash" => cmd_hash(&opts),
        "loft" => cmd_loft(&opts),
        other => Err(GwbError::field(format!("unknown subcommand `{other}`"))),
    }
}

fn parse_opts(args: &[String]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(key) = a.strip_prefix("--") {
            if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                out.insert(key.to_string(), args[i + 1].clone());
                i += 2;
            } else {
                out.insert(key.to_string(), "true".to_string());
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn req(opts: &HashMap<String, String>, key: &str) -> GwbResult<String> {
    opts.get(key)
        .cloned()
        .ok_or_else(|| GwbError::field(format!("missing required option --{key}")))
}

fn read_file(path: &str) -> GwbResult<Vec<u8>> {
    std::fs::read(path).map_err(|e| GwbError::field(format!("read {path}: {e}")))
}

fn read_text(path: &str) -> GwbResult<String> {
    let bytes = read_file(path)?;
    String::from_utf8(bytes).map_err(|_| GwbError::field(format!("{path}: not UTF-8")))
}

struct Inputs {
    resolved: ResolvedDoc,
    body_doc: BodyDoc,
    anchors: Option<AnchorsDoc>,
    body: BodySurface,
    constants: torogao_garment_build::inputs::Constants,
}

fn load_inputs(opts: &HashMap<String, String>) -> GwbResult<Inputs> {
    let constants = load_constants()?;
    let resolved_text = read_text(&req(opts, "resolved")?)?;
    let resolved_freeze = req(opts, "resolved-freeze")?;
    let resolved = ResolvedDoc::parse(verify_freeze(
        &resolved_text,
        &resolved_freeze,
        "resolved document",
    )?)?;
    let body_text = read_text(&req(opts, "body")?)?;
    // The body document's freeze of record is the one the
    // resolved document carries; an explicit --body-freeze
    // must agree with it.
    if let Some(pinned) = opts.get("body-freeze") {
        if *pinned != resolved.body_freeze {
            return Err(GwbError::freeze(format!(
                "--body-freeze {pinned} disagrees with the resolved document's body \
                 reference {}",
                resolved.body_freeze
            )));
        }
    }
    let body_doc = BodyDoc::parse(verify_freeze(
        &body_text,
        &resolved.body_freeze,
        "body document",
    )?)?;
    let anchors = match opts.get("anchors") {
        Some(path) => {
            let text = read_text(path)?;
            let loaded = match opts.get("anchors-freeze") {
                Some(f) => verify_freeze(&text, f, "anchors document")?,
                None => load_unpinned(&text)?,
            };
            Some(AnchorsDoc::parse(loaded)?)
        }
        None => None,
    };
    let glb_bytes = read_file(&req(opts, "body-glb")?)?;
    let body_meshes: Option<Vec<String>> = opts
        .get("body-meshes")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect());
    let body = BodySurface::load(&glb_bytes, body_meshes.as_deref())?;
    Ok(Inputs {
        resolved,
        body_doc,
        anchors,
        body,
        constants,
    })
}

fn cmd_draft(opts: &HashMap<String, String>) -> GwbResult<()> {
    let inputs = load_inputs(opts)?;
    let draft = torogao_garment_build::draft::draft(
        &inputs.resolved,
        &inputs.body_doc,
        inputs.anchors.as_ref(),
        &inputs.body,
        &inputs.constants,
    )?;
    let doc = draft.to_doc(
        &inputs.resolved,
        &inputs.body_doc,
        &inputs.body.file_sha256,
        inputs.anchors.as_ref().map(|a| a.loaded.freeze.as_str()),
        &inputs.constants,
    );
    let out = req(opts, "out")?;
    let text = torogao_garment_build::canonical::to_canonical_a(&doc);
    std::fs::write(&out, text)
        .map_err(|e| GwbError::field(format!("write {out}: {e}")))?;
    println!("draft freeze: {}", freeze_a(&doc));
    println!("wrote {out}");
    Ok(())
}

fn cmd_build(opts: &HashMap<String, String>) -> GwbResult<()> {
    let inputs = load_inputs(opts)?;
    let out_dir = req(opts, "out-dir")?;
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| GwbError::field(format!("create {out_dir}: {e}")))?;
    let station_bar: f64 = opts
        .get("station-bar")
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| GwbError::field("--station-bar must be a number".into()))?
        .unwrap_or(0.040);
    let thresholds = Thresholds {
        station_bar_m: station_bar,
        note: opts
            .get("thresholds-note")
            .cloned()
            .unwrap_or_else(|| {
                "bars are the design's §3.9 bars with the station-check bar re-derived \
                 from the tranche's measured residual distribution (record §4); \
                 thresholds_from_measured_distribution flips when the DESIGN §3.9 \
                 amendment lands"
                    .to_string()
            }),
    };
    // Candidate body documents for the best-match margin
    // evidence (recorded, not gated in this tranche).
    if let Some(list) = opts.get("candidates") {
        for path in list.split(',') {
            let text = read_text(path.trim())?;
            if let Ok(doc) = BodyDoc::parse(load_unpinned(&text)?) {
                let residuals = build::station_residuals(&inputs.body, &doc);
                let worst = residuals
                    .iter()
                    .map(|(_, _, _, r)| *r)
                    .fold(0.0f64, f64::max);
                println!(
                    "candidate {}: {} stations, worst residual {:.4} m",
                    doc.id,
                    residuals.len(),
                    worst
                );
                for (station, doc_m, measured_m, residual) in &residuals {
                    println!(
                        "  {station}: doc {doc_m:.4} measured {measured_m:.4} residual {residual:.4}"
                    );
                }
            }
        }
    }
    let draft_override = match opts.get("from-draft") {
        Some(path) => {
            let text = read_text(path)?;
            let doc = parse_exact(&text)?;
            let recorded = doc
                .get("inputs")
                .and_then(|i| i.get("body_glb_sha256"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if recorded != inputs.body.file_sha256 {
                return Err(GwbError::freeze(format!(
                    "draft was drafted against body GLB {recorded}, not the provided {}",
                    inputs.body.file_sha256
                )));
            }
            Some(Draft::from_doc(&doc)?)
        }
        None => None,
    };
    // Clothing-harvest surface (AUTHORING-SPEC §4):
    // output form, material resolution, UV generation.
    let materials = match opts.get("materials") {
        Some(path) => {
            let text = read_text(path)?;
            Some(MaterialsDoc::parse(load_unpinned(&text)?)?)
        }
        None => None,
    };
    let form = match opts.get("output").map(|s| s.as_str()) {
        None | Some("sewn") => build::OutputForm::Sewn,
        Some("pieces") => build::OutputForm::Pieces,
        Some(other) => {
            return Err(GwbError::field(format!(
                "unknown --output form `{other}` (sewn|pieces)"
            )));
        }
    };
    let options = build::BuildOptions {
        form,
        materials,
        uv: !opts.contains_key("no-uv"),
    };
    let mut report_sink: Option<Value> = None;
    let result = build::build(
        &inputs.resolved,
        &inputs.body_doc,
        inputs.anchors.as_ref(),
        &inputs.body,
        &inputs.constants,
        &thresholds,
        draft_override,
        &options,
        &mut report_sink,
    );
    match result {
        Ok(output) => {
            let glb_path = format!("{out_dir}/garment.glb");
            std::fs::write(&glb_path, &output.glb_bytes)
                .map_err(|e| GwbError::field(format!("write {glb_path}: {e}")))?;
            let draft_path = format!("{out_dir}/garment-draft.json");
            std::fs::write(
                &draft_path,
                torogao_garment_build::canonical::to_canonical_a(&output.draft_doc),
            )
            .map_err(|e| GwbError::field(format!("write {draft_path}: {e}")))?;
            let report_path = format!("{out_dir}/garment-fit-report.json");
            std::fs::write(
                &report_path,
                torogao_garment_build::canonical::to_canonical_a(&output.report_doc),
            )
            .map_err(|e| GwbError::field(format!("write {report_path}: {e}")))?;
            println!("glb sha256: {}", sha256_hex(&output.glb_bytes));
            println!("draft freeze: {}", output.draft_freeze);
            println!("report freeze: {}", output.report_freeze);
            println!("wrote {glb_path}, {draft_path}, {report_path}");
            Ok(())
        }
        Err(e) => {
            if let Some(report) = &report_sink {
                let report_path = format!("{out_dir}/garment-fit-report.json");
                let _ = std::fs::write(
                    &report_path,
                    torogao_garment_build::canonical::to_canonical_a(report),
                );
                eprintln!("partial fit report written to {report_path}");
            }
            Err(e)
        }
    }
}

fn cmd_verify(opts: &HashMap<String, String>) -> GwbResult<()> {
    let glb_path = req(opts, "glb")?;
    let bytes = read_file(&glb_path)?;
    let doc = torogao_meshfit::glb::GlbDocument::parse(&bytes)
        .map_err(|e| GwbError::field(format!("GLB parse: {e}")))?;
    let embedded = doc
        .json
        .get("extras")
        .and_then(|e| e.get("garment-build"))
        .and_then(|g| g.get("fit_report_freeze"))
        .and_then(Value::as_str)
        .ok_or_else(|| GwbError::field("GLB carries no garment-build fit_report_freeze".into()))?
        .to_string();
    let report_text = read_text(&req(opts, "report")?)?;
    let report = parse_exact(&report_text)?;
    let report_freeze = freeze_a(&report);
    if report_freeze != embedded {
        return Err(GwbError::freeze(format!(
            "report freeze {report_freeze} != GLB-embedded {embedded}"
        )));
    }
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .map(|m| m.len())
        .unwrap_or(0);
    let skins = doc
        .json
        .get("skins")
        .and_then(Value::as_array)
        .map(|s| s.len())
        .unwrap_or(0);
    println!("verify: report freeze matches GLB manifest extras");
    println!("verify: meshes {meshes}, skins {skins}");
    println!("verify: glb sha256 {}", sha256_hex(&bytes));
    Ok(())
}

/// The authoring-spec acceptance bars as a standalone
/// check (clothing-harvest AUTHORING-SPEC §4):
///   U1  every primitive carries TEXCOORD_0
///   G3  every primitive whose material declares a
///       normal map carries TANGENT
///   M1  with --materials: every GLB material resolves
///       in the document and carries baseColorTexture
///   G4  with --body-glb: three verdict censuses, all
///       signed PER SHELL (a point counts only when it
///       reads inside a named body shell). The VERTEX
///       census reads every unique garment vertex, with
///       volumetric arbitration where the closest-
///       triangle measure and the volume disagree
///       (builder census fix, 2026-12-06: the optimistic
///       measure never stands alone -- overturns print).
///       The BOUNDARY-LOOP census reads every vertex on
///       a triangle edge with exactly one incident
///       triangle. The DENSIFIED census samples every
///       triangle at its edge midpoints and centroid.
///       Patch shells (winding ceiling under the inside
///       bar) are vertex-censused by ray parity and
///       named. All three read worst >= 0; the merged-
///       soup M0 and union ray-parity readings print as
///       diagnostics, never as the verdict. Without
///       --body-glb the bar is reported NOT RUN, never
///       silently passed.
/// A clean result is meaningful only with its planted
/// controls in the same session (the verifier clause):
/// pre-change outputs and --no-uv builds must FAIL.
fn cmd_check(opts: &HashMap<String, String>) -> GwbResult<()> {
    let glb_path = req(opts, "glb")?;
    let bytes = read_file(&glb_path)?;
    let doc = torogao_meshfit::glb::GlbDocument::parse(&bytes)
        .map_err(|e| GwbError::field(format!("GLB parse: {e}")))?;
    let materials_doc = match opts.get("materials") {
        Some(path) => {
            let text = read_text(path)?;
            Some(MaterialsDoc::parse(load_unpinned(&text)?)?)
        }
        None => None,
    };
    let materials_json = doc
        .json
        .get("materials")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut failures: Vec<String> = Vec::new();
    for (mi, mesh) in meshes.iter().enumerate() {
        let name = mesh.get("name").and_then(Value::as_str).unwrap_or("");
        let prims = mesh
            .get("primitives")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut verts = 0usize;
        for (pi, prim) in prims.iter().enumerate() {
            let attrs = prim.get("attributes").cloned().unwrap_or(json!({}));
            if attrs.get("TEXCOORD_0").is_none() {
                failures.push(format!(
                    "GWB-CHECK-UV: mesh {mi} (`{name}`) primitive {pi} lacks \
                     TEXCOORD_0 (bar U1)"
                ));
            }
            let mat_idx = prim
                .get("material")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let has_normal = materials_json
                .get(mat_idx)
                .and_then(|m| m.get("normalTexture"))
                .is_some();
            if has_normal && attrs.get("TANGENT").is_none() {
                failures.push(format!(
                    "GWB-CHECK-TANGENT: mesh {mi} (`{name}`) primitive {pi}: \
                     material declares a normal map but the primitive \
                     lacks TANGENT (bar G3)"
                ));
            }
            if let Some(pos) = attrs.get("POSITION").and_then(Value::as_u64) {
                verts += doc.accessor_count(pos as usize).unwrap_or(0);
            }
        }
        println!("check: mesh {mi} `{name}`: {verts} vertices");
    }
    if let Some(mdoc) = &materials_doc {
        for (mi, m) in materials_json.iter().enumerate() {
            let style = m.get("name").and_then(Value::as_str).unwrap_or("");
            match mdoc.style(style) {
                Some(ms) if ms.albedo.is_some() => {
                    let has_tex = m
                        .get("pbrMetallicRoughness")
                        .and_then(|p| p.get("baseColorTexture"))
                        .is_some();
                    if !has_tex {
                        failures.push(format!(
                            "GWB-CHECK-MATERIAL: material {mi} (`{style}`) \
                             resolves in the materials document but carries \
                             no baseColorTexture (bar M1)"
                        ));
                    }
                }
                _ => failures.push(format!(
                    "GWB-CHECK-MATERIAL: material {mi} (`{style}`) does not \
                     resolve with an albedo in the materials document \
                     (bar M1)"
                )),
            }
        }
    }
    // Bar G4 (densified census, AUTHORING-SPEC §2): with
    // --body-glb, the garment's surface -- not just its
    // vertices -- is censused against the body PER SHELL:
    // a sample counts only when it reads inside a named
    // body shell, and the shell is named in the report.
    // The merged-soup M0 and union ray-parity readings
    // print below as diagnostics, never as the verdict.
    if let Some(body_path) = opts.get("body-glb") {
        let body_bytes = read_file(body_path)?;
        let body_meshes: Option<Vec<String>> = opts
            .get("body-meshes")
            .map(|s| s.split(',').map(|x| x.trim().to_string()).collect());
        let body = BodySurface::load(&body_bytes, body_meshes.as_deref())?;
        let (verts, tris) = garment_triangles(&doc)?;
        let census = build::densified_census(&verts, &tris, &body);
        let shell_suffix = |s: &Option<String>| match s {
            Some(name) => format!(" (shell `{name}`)"),
            None => String::new(),
        };
        println!(
            "check: vertex census (per-shell): {} vertices, {} negative, worst {:+.3} mm{}",
            verts.len(),
            census.vertex_negative,
            census.vertex_worst_m * 1000.0,
            shell_suffix(&census.vertex_worst_shell)
        );
        if !census.patch_shells.is_empty() {
            println!(
                "check: patch shells censused by ray parity (winding ceiling under                  the inside-test bar): {}",
                census.patch_shells.join(", ")
            );
        }
        if census.vertex_divergence > 0 {
            println!(
                "check: volumetric arbitration overturned {} vertex reading(s) the                  closest-triangle measure read clear, worst {:+.3} mm",
                census.vertex_divergence,
                census.vertex_divergence_worst_m.unwrap_or(0.0) * 1000.0
            );
        }
        let boundary = build::boundary_loop_census(&verts, &tris, &body);
        println!(
            "check: boundary-loop census: {} vertices, {} negative, worst {:+.3} mm{}",
            boundary.vertices,
            boundary.negative,
            boundary.worst_m * 1000.0,
            shell_suffix(&boundary.worst_shell)
        );
        if census.vertex_negative > 0 {
            failures.push(format!(
                "GWB-CHECK-VERTEX: vertex census {} negative, worst {:+.3} mm{}                  against body GLB {} (bar G4 vertex leg)",
                census.vertex_negative,
                census.vertex_worst_m * 1000.0,
                shell_suffix(&census.vertex_worst_shell),
                body.file_sha256
            ));
        }
        if boundary.negative > 0 {
            failures.push(format!(
                "GWB-CHECK-BOUNDARY: boundary-loop census {} negative of {}                  vertices, worst {:+.3} mm{} against body GLB {}",
                boundary.negative,
                boundary.vertices,
                boundary.worst_m * 1000.0,
                shell_suffix(&boundary.worst_shell),
                body.file_sha256
            ));
        }
        println!(
            "check: densified census (bar G4, per-shell): {} samples, {} negative, worst {:+.3} mm{}",
            census.samples,
            census.negative,
            census.worst_m * 1000.0,
            shell_suffix(&census.worst_shell)
        );
        if !census.shell_negatives.is_empty() {
            let parts: Vec<String> = census
                .shell_negatives
                .iter()
                .map(|(name, n)| format!("{name} {n}"))
                .collect();
            println!(
                "check: densified per-shell negatives: {}",
                parts.join(", ")
            );
        }
        println!(
            "check: diagnostic (merged-soup M0, not the verdict): {} samples, {} negative, worst {:+.3} mm",
            census.samples,
            census.m0_negative,
            census.m0_worst_m * 1000.0
        );
        match census.union_worst_m {
            Some(w) => println!(
                "check: diagnostic (union ray-parity, not the verdict): {} samples inside, worst {:+.3} mm",
                census.union_negative,
                w * 1000.0
            ),
            None => println!(
                "check: diagnostic (union ray-parity, not the verdict): 0 samples inside"
            ),
        }
        if census.worst_m < 0.0 {
            failures.push(format!(
                "GWB-CHECK-DENSIFIED: densified census worst {:+.3} mm{} over {} samples \
                 ({} negative) against body GLB {} (bar G4)",
                census.worst_m * 1000.0,
                shell_suffix(&census.worst_shell),
                census.samples,
                census.negative,
                body.file_sha256
            ));

        }
    } else {
        println!("check: bar G4 (densified census) NOT RUN -- no --body-glb given");
    }
    if failures.is_empty() {
        println!("check: PASS ({} meshes)", meshes.len());
        Ok(())
    } else {
        for f in &failures {
            eprintln!("check: FAIL {f}");
        }
        Err(GwbError::new(
            "GWB-CHECK",
            format!("{} acceptance check(s) failed", failures.len()),
        ))
    }
}


fn cmd_hash(opts: &HashMap<String, String>) -> GwbResult<()> {
    let text = read_text(&req(opts, "file")?)?;
    let dialect = opts.get("dialect").map(|s| s.as_str()).unwrap_or("a");
    let freeze = match dialect {
        "a" => freeze_a(&parse_exact(&text)?),
        "b" => {
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| GwbError::field(format!("parse: {e}")))?;
            freeze_b(&value)
        }
        other => return Err(GwbError::field(format!("unknown dialect `{other}`"))),
    };
    println!("{freeze}");
    Ok(())
}

/// Garment triangles in world space for the densified
/// census (bar G4): every primitive of every mesh, with
/// positions taken through the node world transforms --
/// the same treatment BodySurface::load gives the body.
/// Vertices are deduplicated by exact position so the
/// vertex census counts the garment's unique vertices
/// (builder GLBs share one POSITION accessor across
/// primitives).
fn garment_triangles(
    doc: &torogao_meshfit::glb::GlbDocument,
) -> GwbResult<(Vec<[f32; 3]>, Vec<[[f32; 3]; 3]>)> {
    use torogao_meshfit::geom;
    let parts = geom::extract_parts(doc)
        .map_err(|e| GwbError::field(format!("garment part extract: {e}")))?;
    let node_world = geom::node_world_transforms(doc)
        .map_err(|e| GwbError::field(format!("garment node transforms: {e}")))?;
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut mesh_world: HashMap<usize, [f32; 16]> = HashMap::new();
    for (ni, node) in nodes.iter().enumerate() {
        if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64) {
            if let Some(info) = node_world.get(ni) {
                mesh_world.entry(mesh_idx as usize).or_insert(info.world);
            }
        }
    }
    const IDENTITY16: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ];
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut seen: HashMap<(u32, u32, u32), usize> = HashMap::new();
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    for part in &parts {
        let world = mesh_world
            .get(&part.mesh_index)
            .copied()
            .unwrap_or(IDENTITY16);
        let wp: Vec<[f32; 3]> = part
            .data
            .positions
            .iter()
            .map(|p| geom::transform_point(&world, *p))
            .collect();
        for p in &wp {
            let key = (p[0].to_bits(), p[1].to_bits(), p[2].to_bits());
            if !seen.contains_key(&key) {
                seen.insert(key, verts.len());
                verts.push(*p);
            }
        }
        for tri in part.data.indices.chunks_exact(3) {
            tris.push([
                wp[tri[0] as usize],
                wp[tri[1] as usize],
                wp[tri[2] as usize],
            ]);
        }
    }
    Ok((verts, tris))
}


fn cmd_loft(opts: &HashMap<String, String>) -> GwbResult<()> {
    let args = torogao_garment_build::handloft::LoftArgs {
        draft: req(opts, "draft")?,
        body: req(opts, "body-glb")?,
        out: req(opts, "out")?,
        adjustments: opts.get("adjustments").cloned(),
        measure_out: opts.get("measure-out").cloned(),
        record_out: opts.get("record-out").cloned(),
    };
    let line = torogao_garment_build::handloft::run_loft(&args)?;
    println!("{line}");
    Ok(())
}
