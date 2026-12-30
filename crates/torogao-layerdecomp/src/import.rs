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

// ---------------------------------------------------------------------------
// `import-seethrough` (grill hatch
// `grill-intake-20261229/see-through/GRILL.md` section 5.3): read
// a see-through proposer output directory and draft a
// decomp-spec from it, in the `import-layersplit` shape. The
// proposer output is CITED INPUT DATA, hashed into the draft:
// the manifest and depth file are hashed whole, and every tag
// PNG is hash-pinned as a mask shape exactly as layersplit
// layers are. Proposer pixels never enter a package: the
// compiler re-extracts observed regions from the source still,
// and identity layers (below) take completion `none`.
//
// Proposer directory contract (the adapter's input format):
//   seethrough.json  {"format": "seethrough-proposer/1",
//                     "source": {"file", "sha256", "width",
//                                "height"},
//                     "layers": [{"tag", "file", "sha256"}]}
//   depth.json       {<tag>: <median depth f64>, ...}
//   <tag>.png        full-canvas RGBA per tag; alpha is the
//                    proposed footprint.
//   <source file>    the flattened still the proposer ran on.
//
// Tag mapping (see-through V3, 23 tags, `bodytags_v3.json` of
// record): `face`/`irides`/`eyebrow`/`eyewhite`/`eyelash` and
// the hair tags (`front hair`, `back hair`) map to class
// `identity`, completion `none`; everything else maps to
// `standard`, completion `none` as the undecided placeholder.
// An unknown tag is refused by name, never silently mapped.
// Draw order is drafted from the per-layer depth medians,
// descending (back to front, the proposer's own PSD order),
// ties broken by tag so the draft is deterministic.

/// The see-through V3 tag set (23 tags, space form as the
/// proposer names them).
const SEETHROUGH_V3_TAGS: [&str; 23] = [
    "front hair",
    "back hair",
    "headwear",
    "face",
    "irides",
    "eyebrow",
    "eyewhite",
    "eyelash",
    "eyewear",
    "ears",
    "earwear",
    "nose",
    "mouth",
    "neck",
    "neckwear",
    "topwear",
    "handwear",
    "bottomwear",
    "legwear",
    "footwear",
    "tail",
    "wings",
    "objects",
];

fn normalize_tag(tag: &str) -> String {
    tag.chars()
        .map(|c| {
            if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else if c == ' ' || c == '-' {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn is_identity_tag(normalized: &str) -> bool {
    matches!(
        normalized,
        "face" | "irides" | "eyebrow" | "eyewhite" | "eyelash"
    ) || normalized == "hair"
        || normalized.ends_with("_hair")
}

struct SeethroughLayer {
    tag: String,
    id: String,
    file: String,
    file_sha256: String,
    depth_median: f64,
    alpha_px: u64,
    bbox: [f64; 4],
    identity: bool,
}

/// Draft a decomp-spec from a see-through proposer output
/// directory and write it to `out_path`. Returns the draft
/// summary.
pub fn import_seethrough(dir: &Path, out_path: &Path) -> Result<Value> {
    let manifest_bytes = read_file(&dir.join("seethrough.json"), "seethrough manifest")?;
    let manifest_sha256 = sha256_hex(&manifest_bytes);
    let manifest: Value = serde_json::from_slice(&manifest_bytes).map_err(|e| {
        crate::Refusal(format!(
            "SEETHROUGH_PARSE: seethrough.json does not parse: {e}"
        ))
    })?;
    if manifest["format"].as_str() != Some("seethrough-proposer/1") {
        return refuse(
            "SEETHROUGH_FORMAT",
            format!(
                "proposer format must be 'seethrough-proposer/1', got {:?}",
                manifest["format"].as_str()
            ),
        );
    }
    let depth_bytes = read_file(&dir.join("depth.json"), "seethrough depth file")?;
    let depth_sha256 = sha256_hex(&depth_bytes);
    let depth: Value = serde_json::from_slice(&depth_bytes)
        .map_err(|e| crate::Refusal(format!("SEETHROUGH_PARSE: depth.json does not parse: {e}")))?;
    let depth_map = depth.as_object().ok_or_else(|| {
        crate::Refusal(
            "SEETHROUGH_DEPTH: depth.json must be an object of tag -> median".to_string(),
        )
    })?;

    let source = &manifest["source"];
    let source_file = source["file"].as_str().ok_or_else(|| {
        crate::Refusal("SEETHROUGH_SOURCE: manifest source has no file".to_string())
    })?;
    let source_bytes = read_file(&dir.join(source_file), "proposer source still")?;
    let source_sha = sha256_hex(&source_bytes);
    let recorded_sha = source["sha256"].as_str().unwrap_or("");
    if !recorded_sha.is_empty() && recorded_sha != source_sha {
        return refuse(
            "SEETHROUGH_HASH_MISMATCH",
            format!("source {source_file} hashes to {source_sha}, manifest records {recorded_sha}"),
        );
    }
    let source_img = image::load_from_memory(&source_bytes).map_err(|e| {
        crate::Refusal(format!(
            "SEETHROUGH_SOURCE: cannot decode source {source_file}: {e}"
        ))
    })?;
    let (width, height) = (source_img.width(), source_img.height());
    if let (Some(w), Some(h)) = (source["width"].as_u64(), source["height"].as_u64()) {
        if w != u64::from(width) || h != u64::from(height) {
            return refuse(
                "SEETHROUGH_DIMENSIONS",
                format!("manifest canvas {w}x{h} disagrees with source {width}x{height}"),
            );
        }
    }

    let entries: Vec<&Value> = manifest["layers"]
        .as_array()
        .map_or_else(Vec::new, |a| a.iter().collect());
    if entries.is_empty() {
        return refuse("SEETHROUGH_EMPTY", "the proposer output names no layers");
    }
    let known: std::collections::BTreeSet<String> = SEETHROUGH_V3_TAGS
        .iter()
        .map(|t| normalize_tag(t))
        .collect();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut layers: Vec<SeethroughLayer> = Vec::with_capacity(entries.len());
    for entry in entries {
        let tag = entry["tag"].as_str().ok_or_else(|| {
            crate::Refusal("SEETHROUGH_LAYER: a layer entry has no tag".to_string())
        })?;
        let id = normalize_tag(tag);
        if !known.contains(&id) {
            return refuse(
                "SEETHROUGH_UNKNOWN_TAG",
                format!("tag '{tag}' is not in the see-through V3 tag set"),
            );
        }
        if !seen.insert(id.clone()) {
            return refuse(
                "SEETHROUGH_DUPLICATE_TAG",
                format!("tag '{tag}' appears more than once"),
            );
        }
        let file = entry["file"].as_str().ok_or_else(|| {
            crate::Refusal(format!("SEETHROUGH_LAYER: layer '{tag}' has no file"))
        })?;
        let bytes = read_file(&dir.join(file), "proposer layer")?;
        let file_sha = sha256_hex(&bytes);
        let recorded = entry["sha256"].as_str().unwrap_or("");
        if !recorded.is_empty() && recorded != file_sha {
            return refuse(
                "SEETHROUGH_HASH_MISMATCH",
                format!("layer {file} hashes to {file_sha}, manifest records {recorded}"),
            );
        }
        let img = image::load_from_memory(&bytes).map_err(|e| {
            crate::Refusal(format!(
                "SEETHROUGH_DECODE: cannot decode layer {file}: {e}"
            ))
        })?;
        if img.width() != width || img.height() != height {
            return refuse(
                "SEETHROUGH_DIMENSIONS",
                format!(
                    "layer {file} is {}x{}, canvas is {width}x{height}",
                    img.width(),
                    img.height()
                ),
            );
        }
        let rgba = img.to_rgba8();
        let mut alpha_px: u64 = 0;
        let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
        let (mut max_x, mut max_y) = (0_u32, 0_u32);
        for (x, y, px) in rgba.enumerate_pixels() {
            if px[3] >= 128 {
                alpha_px += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
        if alpha_px == 0 {
            return refuse(
                "SEETHROUGH_EMPTY_LAYER",
                format!("tag '{tag}' has an empty alpha footprint"),
            );
        }
        let depth_median = depth_map
            .get(tag)
            .or_else(|| depth_map.get(id.as_str()))
            .and_then(Value::as_f64)
            .ok_or_else(|| {
                crate::Refusal(format!(
                    "SEETHROUGH_DEPTH_MISSING: depth.json has no median for tag '{tag}'"
                ))
            })?;
        if !depth_median.is_finite() {
            return refuse(
                "SEETHROUGH_DEPTH",
                format!("depth median for tag '{tag}' is not finite"),
            );
        }
        layers.push(SeethroughLayer {
            tag: tag.to_string(),
            identity: is_identity_tag(&id),
            id,
            file: file.to_string(),
            file_sha256: file_sha,
            depth_median,
            alpha_px,
            bbox: [
                f64::from(min_x),
                f64::from(min_y),
                f64::from(max_x - min_x + 1),
                f64::from(max_y - min_y + 1),
            ],
        });
    }
    // Draw order, back to front: depth median descending (the
    // proposer's own stratification), tag as the deterministic
    // tie-break.
    layers.sort_by(|a, b| {
        b.depth_median
            .partial_cmp(&a.depth_median)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut spec_layers: Vec<LayerSpec> = Vec::with_capacity(layers.len());
    let mut zones: Vec<Zone> = Vec::new();
    let mut identity_ids: Vec<String> = Vec::new();
    let mut order: Vec<Value> = Vec::with_capacity(layers.len());
    for layer in &layers {
        let shape = Shape::Mask {
            op: crate::spec::Op::Add,
            path: layer.file.clone(),
            sha256: layer.file_sha256.clone(),
        };
        if layer.identity {
            identity_ids.push(layer.id.clone());
            zones.push(Zone {
                name: format!("{}_zone", layer.id),
                shapes: vec![shape.clone()],
            });
        }
        spec_layers.push(LayerSpec {
            id: layer.id.clone(),
            group: "seethrough".to_string(),
            class: if layer.identity {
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
                cell_px: if layer.identity { 16 } else { 32 },
                pivot: [
                    layer.bbox[0] + layer.bbox[2] / 2.0,
                    layer.bbox[1] + layer.bbox[3] / 2.0,
                ],
            },
            prompt: None,
        });
        order.push(json!({
            "id": layer.id,
            "tag": layer.tag,
            "depth_median": layer.depth_median,
            "class": if layer.identity { "identity" } else { "standard" },
            "alpha_px": layer.alpha_px,
            "file_sha256": layer.file_sha256,
        }));
    }
    let draft = DecompSpec {
        source: SourceSpec {
            path: source_file.to_string(),
            sha256: source_sha.clone(),
            width: Some(width),
            height: Some(height),
        },
        identity_zones: zones,
        ignore: Vec::new(),
        completion: CompletionCfg::default(),
        layers: spec_layers,
        spec_sha256: String::new(),
    };
    draft.validate()?;
    write_file(out_path, &draft.to_bytes())?;
    Ok(json!({
        "draft": out_path.display().to_string(),
        "layers": draft.layers.len(),
        "order": order,
        "identity_layers": identity_ids,
        "source_sha256": source_sha,
        "proposer_manifest_sha256": manifest_sha256,
        "depth_sha256": depth_sha256,
        "note": "DRAFT: footprints are the proposer layers' alpha, cited as hash-pinned mask data; \
                 draw order is drafted from the proposer depth medians. Proposer pixels are cited \
                 input data only and never enter a compiled package. Non-identity layers carry \
                 completion 'none' as the undecided placeholder. Mask paths are relative to the \
                 proposer directory; keep the draft beside it. Author the draft before compiling.",
    }))
}
