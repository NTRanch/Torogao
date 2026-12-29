//! `import-layersplit` (design gate section 0): read a
//! landed `layersplit/1` set and draft a decomp-spec from it.
//! Layersplit is the automatic proposer; this tool is the
//! authored compiler that follows it. The bridge emits a
//! DRAFT: footprints come from the layersplit layers' alpha
//! (cited input data, hash-pinned), `face`/`eye_*`/`brow_*`/
//! `hair_*` map to class `identity` with completion `none`,
//! everything else maps to `standard` with completion `none`
//! as the undecided placeholder. A human authors against the
//! draft; it is never a finished spec, and the summary says
//! so.

use std::path::Path;

use serde_json::{Value, json};

use crate::spec::{
    CompletionCfg, CompletionPolicy, DecompSpec, LayerClass, LayerSpec, MeshSpec, Shape,
    SourceSpec, Zone,
};
use crate::{Result, read_file, refuse, sha256_hex, write_file};

fn sanitize_id(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
                c
            } else if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out = "layer".to_string();
    }
    out
}

fn is_identity_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["face", "eye", "brow", "hair"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

/// Draft a decomp-spec from a layersplit/1 set directory and
/// write it to `out_path`. Returns the draft summary.
pub fn import_layersplit(set_dir: &Path, out_path: &Path) -> Result<Value> {
    let manifest_bytes = read_file(&set_dir.join("layersplit.json"), "layersplit manifest")?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes).map_err(|e| {
        crate::Refusal(format!(
            "LAYERSPLIT_PARSE: layersplit.json does not parse: {e}"
        ))
    })?;
    if manifest["format"].as_str() != Some("layersplit/1") {
        return refuse(
            "LAYERSPLIT_FORMAT",
            format!(
                "set format must be 'layersplit/1', got {:?}",
                manifest["format"].as_str()
            ),
        );
    }
    let input = &manifest["input"];
    let input_file = input["file"].as_str().ok_or_else(|| {
        crate::Refusal("LAYERSPLIT_INPUT: manifest input has no file".to_string())
    })?;
    let input_bytes = read_file(&set_dir.join(input_file), "layersplit input")?;
    let input_sha = sha256_hex(&input_bytes);
    let recorded_sha = input["sha256"].as_str().unwrap_or("");
    let width = input["width"].as_u64().unwrap_or(0) as u32;
    let height = input["height"].as_u64().unwrap_or(0) as u32;

    let mut entries: Vec<&Value> = manifest["layers"]
        .as_array()
        .map_or_else(Vec::new, |a| a.iter().collect());
    entries.sort_by_key(|e| e["z"].as_u64().unwrap_or(0));

    let mut layers: Vec<LayerSpec> = Vec::with_capacity(entries.len());
    let mut zones: Vec<Zone> = Vec::new();
    let mut used_ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut identity_ids: Vec<String> = Vec::new();
    for entry in entries {
        let name = entry["name"].as_str().unwrap_or("layer");
        let file = entry["file"].as_str().ok_or_else(|| {
            crate::Refusal(format!("LAYERSPLIT_LAYER: layer '{name}' has no file"))
        })?;
        let file_sha = entry["sha256"].as_str().unwrap_or("").to_string();
        let mut id = sanitize_id(name);
        if used_ids.contains(&id) {
            let mut n = 2;
            while used_ids.contains(&format!("{id}_{n}")) {
                n += 1;
            }
            id = format!("{id}_{n}");
        }
        used_ids.insert(id.clone());
        let identity = is_identity_name(name);
        let shape = Shape::Mask {
            op: crate::spec::Op::Add,
            path: file.to_string(),
            sha256: file_sha,
        };
        let pivot = entry["bbox"].as_array().map_or(
            [f64::from(width) / 2.0, f64::from(height) / 2.0],
            |bbox| {
                let x = bbox.first().and_then(Value::as_f64).unwrap_or(0.0);
                let y = bbox.get(1).and_then(Value::as_f64).unwrap_or(0.0);
                let w = bbox.get(2).and_then(Value::as_f64).unwrap_or(0.0);
                let h = bbox.get(3).and_then(Value::as_f64).unwrap_or(0.0);
                [x + w / 2.0, y + h / 2.0]
            },
        );
        if identity {
            identity_ids.push(id.clone());
            zones.push(Zone {
                name: format!("{id}_zone"),
                shapes: vec![shape.clone()],
            });
        }
        layers.push(LayerSpec {
            id,
            group: "imported".to_string(),
            class: if identity {
                LayerClass::Identity
            } else {
                LayerClass::Standard
            },
            footprint: vec![shape],
            alpha: None,
            observed_override: None,
            completion: CompletionPolicy::None,
            margin_px: 0,
            swap_set: None,
            mesh: MeshSpec {
                cell_px: if identity { 16 } else { 32 },
                pivot,
            },
            prompt: None,
        });
    }
    if layers.is_empty() {
        return refuse("LAYERSPLIT_EMPTY", "the set names no layers");
    }
    let draft = DecompSpec {
        source: SourceSpec {
            path: input_file.to_string(),
            sha256: input_sha.clone(),
            width: Some(width),
            height: Some(height),
        },
        identity_zones: zones,
        ignore: Vec::new(),
        completion: CompletionCfg::default(),
        layers,
        spec_sha256: String::new(),
    };
    draft.validate()?;
    write_file(out_path, &draft.to_bytes())?;
    Ok(json!({
        "draft": out_path.display().to_string(),
        "layers": draft.layers.len(),
        "identity_layers": identity_ids,
        "source_sha256": input_sha,
        "source_sha256_recorded": recorded_sha,
        "note": "DRAFT: footprints are the layersplit layers' alpha, cited as hash-pinned mask data. \
                 Non-identity layers carry completion 'none' as the undecided placeholder. \
                 Mask paths are relative to the layersplit set directory; keep the draft beside the set. \
                 Author the draft before compiling.",
    }))
}
