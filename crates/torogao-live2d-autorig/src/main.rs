//! CLI surface (dual usability, by hand):
//! `torogao-live2d-autorig <input-dir> <out-dir> [--name <model-name>]`
//!
//! Input dir: a directory of full-canvas PNGs (file stem =
//! layer name, read in file-name order back → front), or a
//! torogao-layerdecomp layerset/1 package (layerset.json +
//! layers/<id>.png crops at manifest crop offsets).
//! Output: <name>.spec.json, autorig-report.json,
//! autorig_atlas.png, and the torogao-live2d model set
//! (write_model_set) under <out-dir>/model/.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_live2d_autorig::{LayerInput, autorig};

fn load_png(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::open(path)
        .map_err(|e| format!("LOAD_FAILED: cannot decode {}: {e}", path.display()))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    Ok((w, h, img.into_raw()))
}

fn load_layers(input: &Path) -> Result<(String, Vec<LayerInput>), String> {
    let manifest_path = input.join("layerset.json");
    if manifest_path.exists() {
        // layerset/1 route (torogao-layerdecomp output shape).
        let text =
            std::fs::read_to_string(&manifest_path).map_err(|e| format!("READ_FAILED: {e}"))?;
        let doc: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("MANIFEST_PARSE: {e}"))?;
        if doc["format"] != "layerset/1" {
            return Err(format!(
                "MANIFEST_FORMAT: expected layerset/1, got {}",
                doc["format"]
            ));
        }
        let name = doc["name"].as_str().unwrap_or("model").to_string();
        let cw = doc["canvas"]["width"].as_u64().unwrap_or(0) as u32;
        let ch = doc["canvas"]["height"].as_u64().unwrap_or(0) as u32;
        if cw == 0 || ch == 0 {
            return Err("MANIFEST_CANVAS: layerset canvas is empty".into());
        }
        let mut layers = Vec::new();
        let mut entries: Vec<(usize, String, [u32; 4])> = Vec::new();
        for layer in doc["layers"].as_array().cloned().unwrap_or_default() {
            let id = layer["id"].as_str().unwrap_or("").to_string();
            let draw = layer["draw_index"].as_u64().unwrap_or(0) as usize;
            let crop = layer["crop"].as_array().cloned().unwrap_or_default();
            let c = [
                crop.first().and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                crop.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                crop.get(2).and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                crop.get(3).and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            ];
            entries.push((draw, id, c));
        }
        entries.sort_by_key(|e| e.0);
        for (_, id, crop) in entries {
            let (lw, lh, raw) = load_png(&input.join("layers").join(format!("{id}.png")))?;
            let mut full = vec![0u8; (cw * ch * 4) as usize];
            for y in 0..lh.min(crop[3]) {
                for x in 0..lw.min(crop[2]) {
                    let (dx, dy) = (crop[0] + x, crop[1] + y);
                    if dx < cw && dy < ch {
                        let s = ((y * lw + x) * 4) as usize;
                        let d = ((dy * cw + dx) * 4) as usize;
                        full[d..d + 4].copy_from_slice(&raw[s..s + 4]);
                    }
                }
            }
            layers.push(LayerInput::new(&id, cw, ch, full));
        }
        return Ok((name, layers));
    }
    // Directory-of-PNGs route (decision (i)).
    let mut paths: Vec<PathBuf> = std::fs::read_dir(input)
        .map_err(|e| format!("READ_FAILED: cannot list {}: {e}", input.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .collect();
    paths.sort();
    if paths.is_empty() {
        return Err(format!("NO_LAYERS: no PNG layers in {}", input.display()));
    }
    let mut layers = Vec::new();
    for path in &paths {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("layer")
            .to_string();
        let (w, h, raw) = load_png(path)?;
        layers.push(LayerInput::new(&stem, w, h, raw));
    }
    let name = input
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("model")
        .to_string();
    Ok((name, layers))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        return Err(
            "usage: torogao-live2d-autorig <input-dir> <out-dir> [--name <model-name>]".into(),
        );
    }
    let input = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    let mut name_override: Option<String> = None;
    let mut i = 3;
    while i < args.len() {
        if args[i] == "--name" && i + 1 < args.len() {
            name_override = Some(args[i + 1].clone());
            i += 2;
        } else {
            return Err(format!("unknown argument '{}'", args[i]));
        }
    }
    let (mut name, layers) = load_layers(&input)?;
    if let Some(n) = name_override {
        name = n;
    }
    // Spec names must be plain file names for torogao-live2d.
    name = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    if name.is_empty() {
        name = "model".into();
    }
    let rigged = autorig(&name, &layers);
    rigged
        .spec
        .validate()
        .map_err(|e| format!("SPEC_INVALID: emitted spec failed torogao-live2d validation: {e}"))?;
    std::fs::create_dir_all(&out).map_err(|e| format!("WRITE_FAILED: {e}"))?;
    let spec_text = serde_json::to_string_pretty(&rigged.spec.to_json())
        .map_err(|e| format!("SERIALISE: {e}"))?;
    std::fs::write(out.join(format!("{name}.spec.json")), spec_text)
        .map_err(|e| format!("WRITE_FAILED: {e}"))?;
    let report_text =
        serde_json::to_string_pretty(&rigged.report).map_err(|e| format!("SERIALISE: {e}"))?;
    std::fs::write(out.join("autorig-report.json"), report_text)
        .map_err(|e| format!("WRITE_FAILED: {e}"))?;
    image::save_buffer(
        out.join("autorig_atlas.png"),
        &rigged.atlas.rgba,
        rigged.atlas.width,
        rigged.atlas.height,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| format!("WRITE_FAILED: atlas: {e}"))?;
    let model_dir = out.join("model");
    std::fs::create_dir_all(&model_dir).map_err(|e| format!("WRITE_FAILED: {e}"))?;
    torogao_live2d::spec::Spec::validate(&rigged.spec).map_err(|e| format!("SPEC_INVALID: {e}"))?;
    let written = torogao_live2d::write::write_model_set(&rigged.spec, &model_dir)
        .map_err(|e| format!("MODEL_WRITE: {e}"))?;
    // The model set references the atlas by name; place it
    // beside the moc3 so the set is loadable as-is.
    std::fs::copy(
        out.join("autorig_atlas.png"),
        model_dir.join("autorig_atlas.png"),
    )
    .map_err(|e| format!("WRITE_FAILED: {e}"))?;
    println!(
        "autorig: {} parts, {} drawables, {} strands, {} fallbacks, {} warnings; model set: {} files",
        rigged.report.parts.len(),
        rigged.spec.drawables.len(),
        rigged.report.strands.len(),
        rigged.report.anchors.fallbacks.len(),
        rigged.report.warnings.len(),
        written.len()
    );
    for w in &rigged.report.warnings {
        println!("warning: {w}");
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("torogao-live2d-autorig: {e}");
            ExitCode::FAILURE
        }
    }
}
