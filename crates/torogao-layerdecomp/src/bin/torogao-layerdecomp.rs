//! `torogao-layerdecomp` — the hand/code dual surface over
//! the decomposition compiler library. Manual argv, in the
//! tree's canon-gap idiom: verb-first, positionals + named
//! `--flag value` pairs, unknown flags refused by name, a
//! pretty-JSON summary on stdout, named refusals on stderr.
//!
//! Commands:
//!   init              --image <png> [--out <spec.json>]
//!   validate          --spec <path>
//!   inspect           (--spec <path> | --package <dir>)
//!   compile           --spec <path> --out <dir>
//!   plan-completion   --package <dir> --source <path>
//!                     [--route local-qwen|hosted]
//!                     [--fallback-reason <text>] [--consent-ref <text>]
//!   ingest-completion --package <dir> --source <path>
//!                     --layer <id> --return <png>
//!   verify            --package <dir> --source <path>
//!   export            --package <dir> --out <dir> --name <model>
//!                     [--pixels-per-unit <n>]
//!   import-layersplit --set <dir> [--out <path>]
//!   import-seethrough --dir <dir> [--out <path>]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};
use torogao_layerdecomp::completion::{Route, ingest_completion, plan_completion};
use torogao_layerdecomp::export::export_package;
use torogao_layerdecomp::import::{import_layersplit, import_seethrough};
use torogao_layerdecomp::package::{Manifest, compile_package, verify_package};
use torogao_layerdecomp::spec::{
    CompletionCfg, CompletionPolicy, DecompSpec, LayerClass, LayerSpec, MeshSpec, Shape, SourceSpec,
};
use torogao_layerdecomp::{Refusal, Result, read_file, refuse, sha256_hex, write_file};

struct Args(Vec<String>);

impl Args {
    fn get(&self, flag: &str) -> Option<String> {
        self.0
            .windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
    }
    fn need(&self, flag: &str) -> Result<String> {
        self.get(flag).ok_or_else(|| {
            Refusal(format!(
                "CLI_MISSING_FLAG: this verb requires {flag} <value>"
            ))
        })
    }
    fn check_known(&self, known: &[&str]) -> Result<()> {
        let mut i = 0;
        while i < self.0.len() {
            let arg = &self.0[i];
            if arg.starts_with("--") {
                if !known.contains(&arg.as_str()) {
                    return refuse("CLI_UNKNOWN_FLAG", format!("unknown flag '{arg}'"));
                }
                i += 2;
            } else {
                i += 1;
            }
        }
        Ok(())
    }
}

fn cmd_init(args: &Args) -> Result<Value> {
    args.check_known(&["--image", "--out"])?;
    let image = args.need("--image")?;
    let out = args
        .get("--out")
        .unwrap_or_else(|| "decomp-spec.json".to_string());
    let bytes = read_file(Path::new(&image), "image")?;
    let sha = sha256_hex(&bytes);
    let img = image::load_from_memory(&bytes)
        .map_err(|e| Refusal(format!("SOURCE_DECODE_FAILED: cannot decode {image}: {e}")))?;
    let (w, h) = (img.width(), img.height());
    let spec = DecompSpec {
        source: SourceSpec {
            path: image.clone(),
            sha256: sha,
            width: Some(w),
            height: Some(h),
        },
        identity_zones: Vec::new(),
        ignore: Vec::new(),
        completion: CompletionCfg::default(),
        layers: vec![LayerSpec {
            id: "plate".to_string(),
            group: "background".to_string(),
            class: LayerClass::Plate,
            footprint: vec![Shape::Rect {
                op: torogao_layerdecomp::spec::Op::Add,
                x: 0.0,
                y: 0.0,
                w: f64::from(w),
                h: f64::from(h),
            }],
            alpha: None,
            observed_override: None,
            completion: CompletionPolicy::None,
            margin_px: 0,
            swap_set: None,
            mesh: MeshSpec {
                cell_px: 64,
                pivot: [f64::from(w) / 2.0, f64::from(h) / 2.0],
            },
            prompt: None,
        }],
        spec_sha256: String::new(),
    };
    spec.validate()?;
    write_file(Path::new(&out), &spec.to_bytes())?;
    Ok(json!({
        "spec": out,
        "source": image,
        "source_sha256": spec.source.sha256,
        "canvas": [w, h],
        "note": "skeleton spec: one full-canvas plate layer. Author the layer inventory before compiling.",
    }))
}

fn cmd_validate(args: &Args) -> Result<Value> {
    args.check_known(&["--spec"])?;
    let path = args.need("--spec")?;
    let spec = DecompSpec::load(Path::new(&path))?;
    spec.validate()?;
    let base = Path::new(&path).parent().map_or(Path::new("."), |p| p);
    let (_bytes, img) = torogao_layerdecomp::package::load_source(&spec, base)?;
    Ok(json!({
        "valid": true,
        "spec": path,
        "layers": spec.layers.len(),
        "canvas": [img.width(), img.height()],
    }))
}

fn cmd_inspect(args: &Args) -> Result<Value> {
    args.check_known(&["--spec", "--package"])?;
    if let Some(path) = args.get("--spec") {
        let spec = DecompSpec::load(Path::new(&path))?;
        spec.validate()?;
        let layers: Vec<Value> = spec
            .layers
            .iter()
            .map(|l| {
                json!({
                    "id": l.id,
                    "group": l.group,
                    "class": l.class,
                    "completion": l.completion,
                    "margin_px": l.margin_px,
                    "cell_px": l.mesh.cell_px,
                    "swap_set": l.swap_set,
                })
            })
            .collect();
        return Ok(json!({
            "kind": "spec",
            "spec": path,
            "source": spec.source.path,
            "source_sha256": spec.source.sha256,
            "identity_zones": spec.identity_zones.iter().map(|z| z.name.clone()).collect::<Vec<_>>(),
            "layers": layers,
        }));
    }
    if let Some(dir) = args.get("--package") {
        let manifest = Manifest::load(Path::new(&dir))?;
        let layers: Vec<Value> = manifest
            .layers
            .iter()
            .map(|l| {
                json!({
                    "id": l.id,
                    "group": l.group,
                    "class": l.class,
                    "draw_index": l.draw_index,
                    "crop": l.crop,
                    "provenance": {
                        "source": l.provenance.source,
                        "extension": l.provenance.extension,
                        "route": l.provenance.route,
                    },
                    "completion_state": l.completion.state,
                    "incomplete_px": l.completion.incomplete_px,
                })
            })
            .collect();
        return Ok(json!({
            "kind": "package",
            "package": dir,
            "name": manifest.name,
            "canvas": [manifest.canvas.width, manifest.canvas.height],
            "source_sha256": manifest.source.sha256,
            "spec_sha256": manifest.spec_sha256,
            "layers": layers,
        }));
    }
    refuse("CLI_MISSING_FLAG", "inspect requires --spec or --package")
}

fn run(argv: &[String]) -> Result<Value> {
    let Some(verb) = argv.first() else {
        return refuse(
            "CLI_USAGE",
            "no verb given; see the command list in this bin's header",
        );
    };
    let args = Args(argv[1..].to_vec());
    match verb.as_str() {
        "init" => cmd_init(&args),
        "validate" => cmd_validate(&args),
        "inspect" => cmd_inspect(&args),
        "compile" => {
            args.check_known(&["--spec", "--out"])?;
            let spec = args.need("--spec")?;
            let out = args.need("--out")?;
            compile_package(Path::new(&spec), Path::new(&out))
        }
        "plan-completion" => {
            args.check_known(&[
                "--package",
                "--source",
                "--route",
                "--fallback-reason",
                "--consent-ref",
            ])?;
            let package = args.need("--package")?;
            let source = args.need("--source")?;
            let route = Route::parse(
                &args
                    .get("--route")
                    .unwrap_or_else(|| "local-qwen".to_string()),
            )?;
            plan_completion(
                Path::new(&package),
                Path::new(&source),
                route,
                args.get("--fallback-reason").as_deref(),
                args.get("--consent-ref").as_deref(),
            )
        }
        "ingest-completion" => {
            args.check_known(&["--package", "--source", "--layer", "--return"])?;
            let package = args.need("--package")?;
            let source = args.need("--source")?;
            let layer = args.need("--layer")?;
            let returned = args.need("--return")?;
            ingest_completion(
                Path::new(&package),
                Path::new(&source),
                &layer,
                Path::new(&returned),
            )
        }
        "verify" => {
            args.check_known(&["--package", "--source"])?;
            let package = args.need("--package")?;
            let source = args.need("--source")?;
            let report = verify_package(Path::new(&package), Path::new(&source))?;
            if report["pass"].as_bool() == Some(true) {
                Ok(report)
            } else {
                // The report is the output; print it, then
                // refuse so the exit code carries the failure.
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_default()
                );
                refuse(
                    "GATE_FAILED",
                    "one or more verification gates failed; see the report above",
                )
            }
        }
        "export" => {
            args.check_known(&["--package", "--out", "--name", "--pixels-per-unit"])?;
            let package = args.need("--package")?;
            let out = args.need("--out")?;
            let name = args.need("--name")?;
            let ppu: f32 = match args.get("--pixels-per-unit") {
                Some(text) => text.parse().map_err(|_| {
                    Refusal(format!(
                        "CLI_BAD_VALUE: --pixels-per-unit '{text}' is not a number"
                    ))
                })?,
                None => 100.0,
            };
            export_package(Path::new(&package), Path::new(&out), &name, ppu)
        }
        "import-seethrough" => {
            args.check_known(&["--dir", "--out"])?;
            let dir = args.need("--dir")?;
            let out = args
                .get("--out")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(&dir).join("decomp-spec.draft.json"));
            import_seethrough(Path::new(&dir), &out)
        }
        "import-layersplit" => {
            args.check_known(&["--set", "--out"])?;
            let set = args.need("--set")?;
            let out = args
                .get("--out")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(&set).join("decomp-spec.draft.json"));
            import_layersplit(Path::new(&set), &out)
        }
        other => refuse("CLI_USAGE", format!("unknown verb '{other}'")),
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match run(&argv) {
        Ok(summary) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&summary).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("torogao-layerdecomp: {e}");
            if e.0.starts_with("CLI_USAGE") {
                ExitCode::from(2)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
