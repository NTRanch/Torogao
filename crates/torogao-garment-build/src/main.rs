//! garment-build — the G-W1 foundry builder's code surface.
//!
//! Subcommands:
//!   draft   inputs -> garment-draft/1 JSON
//!   build   inputs -> garment GLB + garment-draft/1 +
//!           garment-fit-report/1 in an output directory
//!   verify  a built GLB against its fit report
//!   check   a built GLB against the authoring-spec
//!           acceptance bars (U1/G3/M1)
//!   hash    a JSON document's freeze (dialect A or B)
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
