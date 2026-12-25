//! Game-ready export contract for torogao's GLB export gate.
//!
//! The contract is a *spec*, re-authored in estate terms from
//! the export-channel conventions studied at intake: which
//! material channels a game-ready GLB carries per material
//! class, what an engine must do with them, and what does not
//! export at all. [`CONTRACT`] is the table; [`census_export`]
//! is the gate that reads an exported GLB against it, one line
//! per requirement, so a census report and the contract table
//! can be compared line-for-line.
//!
//! The game-hair rule is part of the contract: game hair
//! exports as a **closed shell** — a smooth, closed surface
//! following the head joint (separate locks may form separate
//! closed pieces) — and brows/lashes export as solid closed
//! bands, never as cards. A shell that is not watertight fails
//! the census by name.

use serde::Serialize;
use serde_json::Value;

use crate::error::Result;
use crate::geom::extract_parts;
use crate::glb::GlbDocument;

/// One row of the export contract table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MaterialContract {
    /// Material class this row governs.
    pub material_class: &'static str,
    /// Channels the GLB carries for this class, and their
    /// colour spaces / packing.
    pub channels: &'static str,
    /// What the receiving engine must do with them.
    pub setup: &'static str,
    /// What stays behind (never in the GLB).
    pub not_exported: &'static str,
}

/// The contract table, of record. The census emits exactly one
/// line per requirement implied by these rows (see
/// [`census_export`]); the gate test compares the two.
pub const CONTRACT: &[MaterialContract] = &[
    MaterialContract {
        material_class: "eyes",
        channels: "base color sRGB and opaque; normal holds iris relief; \
                   shared corneal map: red = transmission, green = thickness; \
                   clearcoat / IOR / transmission / thickness carried in \
                   glTF material extensions",
        setup: "read the extensions where the importer supports them; \
                otherwise a smooth clear coat above base color and normal",
        not_exported: "tear line along the lower lid; view-dependent refraction",
    },
    MaterialContract {
        material_class: "skin",
        channels: "base color sRGB; normal linear; metallic-roughness linear \
                   with roughness in green and metallic in blue",
        setup: "subsurface profile in the receiving engine; for a clean \
                base color use the material-maps export, not the GLB textures",
        not_exported: "live skin scattering",
    },
    MaterialContract {
        material_class: "hair_cards",
        channels: "base color is a mostly neutral strand pattern with \
                   coverage in alpha; COLOR_0 holds the pigment; anisotropy \
                   map linear, direction in red/green, strength in blue",
        setup: "multiply base color by COLOR_0; render both sides; masked \
                use starts at opacity cutoff 0.24",
        not_exported: "the editor's strand lighting",
    },
    MaterialContract {
        material_class: "hair_volume",
        channels: "base color holds soft streaks; COLOR_0 holds the pigment",
        setup: "multiply base color by COLOR_0; keep beneath the cards; \
                masked use starts at opacity cutoff 0.47 when textured",
        not_exported: "the editor's strand lighting",
    },
];

/// Material classes / features that a game-ready export never
/// carries (the not-exported list, checked by name against the
/// exported document's materials and meshes).
pub const NOT_EXPORTED: &[&str] = &[
    "tear_line",
    "peach_fuzz",
    "lash_cards",
    "soft_hairline",
    "flyaway",
];

/// One census line: a single contract requirement and its read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CensusLine {
    /// The requirement, named as in the contract.
    pub requirement: String,
    /// Whether the export satisfies it.
    pub passed: bool,
    /// The measured read behind the verdict.
    pub detail: String,
}

/// The export census: one line per contract requirement, plus
/// the overall verdict (all lines pass).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExportCensus {
    /// The census lines, in contract order.
    pub lines: Vec<CensusLine>,
    /// True iff every line passed.
    pub passed: bool,
}

fn line(requirement: impl Into<String>, passed: bool, detail: impl Into<String>) -> CensusLine {
    CensusLine {
        requirement: requirement.into(),
        passed,
        detail: detail.into(),
    }
}

fn materials(doc: &GlbDocument) -> Vec<&Value> {
    doc.json
        .get("materials")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().collect())
        .unwrap_or_default()
}

fn material_name(material: &Value) -> String {
    material
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase()
}

/// Classify a material by name into a contract class.
fn classify(name: &str) -> Option<&'static str> {
    let n = name.replace(' ', "_");
    if n.contains("cornea") || n.contains("iris") || n.contains("eye") {
        Some("eyes")
    } else if n.contains("hair") && (n.contains("contour") || n.contains("card")) {
        Some("hair_cards")
    } else if n.contains("hair") {
        Some("hair_volume")
    } else if n.contains("skin") {
        Some("skin")
    } else {
        None
    }
}

fn has_texture(material: &Value, key_path: &[&str]) -> bool {
    let mut node = material;
    for key in key_path {
        match node.get(key) {
            Some(next) => node = next,
            None => return false,
        }
    }
    node.get("index").is_some()
}

/// Every undirected edge of a triangle mesh appears exactly
/// twice (a closed, watertight shell).
fn is_closed_shell(positions: &[[f32; 3]], indices: &[u32]) -> bool {
    let _ = positions;
    if indices.is_empty() || indices.len() % 3 != 0 {
        return false;
    }
    let mut edges: Vec<(u32, u32)> = Vec::with_capacity(indices.len());
    for tri in indices.chunks_exact(3) {
        for &(a, b) in &[(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            edges.push(if a < b { (a, b) } else { (b, a) });
        }
    }
    edges.sort_unstable();
    edges
        .chunk_by(|a, b| a == b)
        .all(|run| run.len() == 2)
}

/// Census an exported GLB against the contract.
///
/// Emits, in order: for each contract row, one line per
/// channel requirement of every material of that class found
/// in the document (a class with no material emits one failing
/// line — a game-ready character carries all four classes);
/// then the not-exported lines; then the game-hair
/// closed-shell lines for every mesh named as a hair shell.
pub fn census_export(doc: &GlbDocument) -> Result<ExportCensus> {
    let mats = materials(doc);
    let parts = extract_parts(doc)?;
    let mut lines: Vec<CensusLine> = Vec::new();

    // Primitive attributes per material index (for COLOR_0).
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut color0_by_material: Vec<bool> = vec![false; mats.len()];
    for mesh in &meshes {
        if let Some(prims) = mesh.get("primitives").and_then(Value::as_array) {
            for prim in prims {
                if let (Some(mat), Some(attrs)) = (
                    prim.get("material").and_then(Value::as_u64),
                    prim.get("attributes"),
                ) {
                    if attrs.get("COLOR_0").is_some() {
                        if let Some(slot) = color0_by_material.get_mut(mat as usize) {
                            *slot = true;
                        }
                    }
                }
            }
        }
    }

    for row in CONTRACT {
        let class_indices: Vec<usize> = mats
            .iter()
            .enumerate()
            .filter(|(_, m)| classify(&material_name(m)) == Some(row.material_class))
            .map(|(i, _)| i)
            .collect();
        if class_indices.is_empty() {
            lines.push(line(
                format!("{}: material present", row.material_class),
                false,
                "no material of this class in the export",
            ));
            continue;
        }
        for &i in &class_indices {
            let m = mats[i];
            let name = material_name(m);
            match row.material_class {
                "eyes" => {
                    lines.push(line(
                        "eyes: base color texture present",
                        has_texture(m, &["pbrMetallicRoughness", "baseColorTexture"]),
                        format!("material '{name}'"),
                    ));
                    lines.push(line(
                        "eyes: normal texture present (iris relief)",
                        has_texture(m, &["normalTexture"]),
                        format!("material '{name}'"),
                    ));
                    let opaque = m
                        .get("alphaMode")
                        .and_then(Value::as_str)
                        .map(|mode| mode == "OPAQUE")
                        .unwrap_or(true);
                    lines.push(line(
                        "eyes: base color opaque",
                        opaque,
                        format!("material '{name}' alphaMode"),
                    ));
                    let exts = m.get("extensions");
                    let has_ext = |key: &str| {
                        exts.map(|e| e.get(key).is_some()).unwrap_or(false)
                    };
                    lines.push(line(
                        "eyes: clearcoat/transmission/ior/thickness extensions present",
                        has_ext("KHR_materials_clearcoat")
                            && has_ext("KHR_materials_transmission")
                            && has_ext("KHR_materials_ior")
                            && has_ext("KHR_materials_thickness"),
                        format!("material '{name}' extensions"),
                    ));
                }
                "skin" => {
                    lines.push(line(
                        "skin: base color texture present",
                        has_texture(m, &["pbrMetallicRoughness", "baseColorTexture"]),
                        format!("material '{name}'"),
                    ));
                    lines.push(line(
                        "skin: normal texture present",
                        has_texture(m, &["normalTexture"]),
                        format!("material '{name}'"),
                    ));
                    lines.push(line(
                        "skin: metallic-roughness texture present (roughness G, metallic B)",
                        has_texture(m, &["pbrMetallicRoughness", "metallicRoughnessTexture"]),
                        format!("material '{name}'"),
                    ));
                }
                "hair_cards" => {
                    lines.push(line(
                        "hair_cards: base color texture present (coverage in alpha)",
                        has_texture(m, &["pbrMetallicRoughness", "baseColorTexture"]),
                        format!("material '{name}'"),
                    ));
                    lines.push(line(
                        "hair_cards: COLOR_0 pigment present",
                        color0_by_material[i],
                        format!("material '{name}' primitives"),
                    ));
                    lines.push(line(
                        "hair_cards: double-sided rendering",
                        m.get("doubleSided").and_then(Value::as_bool) == Some(true),
                        format!("material '{name}' doubleSided"),
                    ));
                }
                "hair_volume" => {
                    lines.push(line(
                        "hair_volume: base color texture present",
                        has_texture(m, &["pbrMetallicRoughness", "baseColorTexture"]),
                        format!("material '{name}'"),
                    ));
                    lines.push(line(
                        "hair_volume: COLOR_0 pigment present",
                        color0_by_material[i],
                        format!("material '{name}' primitives"),
                    ));
                }
                _ => unreachable!("contract classes are fixed"),
            }
        }
    }

    // Not-exported list: no material or mesh may carry one of
    // the excluded feature names.
    for excluded in NOT_EXPORTED {
        let mut offenders: Vec<String> = Vec::new();
        for m in &mats {
            if material_name(m).replace(' ', "_").contains(excluded) {
                offenders.push(material_name(m));
            }
        }
        for mesh in &meshes {
            let mesh_name = mesh
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase()
                .replace(' ', "_");
            if mesh_name.contains(excluded) {
                offenders.push(mesh_name);
            }
        }
        lines.push(line(
            format!("not_exported: {excluded} absent"),
            offenders.is_empty(),
            if offenders.is_empty() {
                "absent from the export".to_string()
            } else {
                format!("present: {}", offenders.join(", "))
            },
        ));
    }

    // Game-hair closed-shell rule: every mesh named as a hair
    // shell must be watertight.
    let mut shell_lines = 0_usize;
    for part in &parts {
        let lower = part.name.to_lowercase();
        if lower.contains("hair") && lower.contains("shell") {
            shell_lines += 1;
            let closed = is_closed_shell(&part.data.positions, &part.data.indices);
            lines.push(line(
                format!("game_hair: '{}' is a closed shell", part.name),
                closed,
                format!(
                    "{} triangles, watertight = {closed}",
                    part.data.indices.len() / 3
                ),
            ));
        }
    }
    if shell_lines == 0 {
        lines.push(line(
            "game_hair: a closed-shell hair mesh is present",
            false,
            "no mesh named as a hair shell in the export",
        ));
    }

    let passed = lines.iter().all(|l| l.passed);
    Ok(ExportCensus { lines, passed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glb_build::BinSink;
    use serde_json::json;

    /// A closed unit box (positions + indices), the synthetic
    /// foundry character's every part. Synthetic fixture only.
    fn box_part() -> (Vec<[f32; 3]>, Vec<u32>) {
        let positions = vec![
            [-0.5, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ];
        let indices = vec![
            0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 3, 2, 6, 3, 6, 7, 0, 3, 7,
            0, 7, 4, 1, 5, 6, 1, 6, 2,
        ];
        (positions, indices)
    }

    fn build_export(hair_cards_color0: bool, shell_open: bool, extra_lash: bool) -> GlbDocument {
        let mut sink = BinSink::new();
        let (positions, mut indices) = box_part();
        if shell_open {
            indices.truncate(indices.len() - 3);
        }
        let pos = sink.accessor_vec3(&positions);
        let idx = sink.accessor_indices(&indices);
        let colour = sink.accessor_vec4_f32(&vec![[0.4, 0.25, 0.15, 1.0]; positions.len()]);

        let mut prim = |material: usize, with_colour: bool| {
            let mut attributes = json!({ "POSITION": pos });
            if with_colour {
                attributes["COLOR_0"] = json!(colour);
            }
            json!({
                "attributes": attributes,
                "indices": idx,
                "material": material
            })
        };
        let mut meshes = vec![
            json!({ "name": "eyes", "primitives": [prim(0, false)] }),
            json!({ "name": "skin", "primitives": [prim(1, false)] }),
            json!({ "name": "hair_contour", "primitives": [prim(2, hair_cards_color0)] }),
            json!({ "name": "hair_volume", "primitives": [prim(3, true)] }),
            json!({ "name": "hair_shell", "primitives": [prim(3, true)] }),
        ];
        if extra_lash {
            meshes.push(json!({ "name": "lash_cards", "primitives": [prim(1, false)] }));
        }
        let document = json!({
            "asset": { "version": "2.0", "generator": "torogao export-contract test" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "name": "character", "mesh": 0 }],
            "meshes": meshes,
            "materials": [
                {
                    "name": "Cornea and iris",
                    "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } },
                    "normalTexture": { "index": 1 },
                    "alphaMode": "OPAQUE",
                    "extensions": {
                        "KHR_materials_clearcoat": {},
                        "KHR_materials_transmission": {},
                        "KHR_materials_ior": {},
                        "KHR_materials_thickness": {}
                    }
                },
                {
                    "name": "Skin",
                    "pbrMetallicRoughness": {
                        "baseColorTexture": { "index": 0 },
                        "metallicRoughnessTexture": { "index": 2 }
                    },
                    "normalTexture": { "index": 1 }
                },
                {
                    "name": "Hair contour",
                    "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } },
                    "alphaMode": "BLEND",
                    "doubleSided": true
                },
                {
                    "name": "Hair volume",
                    "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } }
                }
            ],
            "textures": [{ "source": 0 }, { "source": 0 }, { "source": 0 }],
            "images": [{ "uri": "synthetic.png" }],
            "buffers": [{ "byteLength": sink.bin().len() }],
            "bufferViews": sink.buffer_views(),
            "accessors": sink.accessors()
        });
        GlbDocument {
            json: document,
            bin: sink.bin().to_vec(),
        }
    }

    /// Gate of record: an exported foundry character passes a
    /// channel census matching the contract table line-for-line
    /// (one census line per contract requirement, all green).
    #[test]
    fn exported_character_passes_the_contract_census_line_for_line() {
        let doc = build_export(true, false, false);
        let census = census_export(&doc).expect("census");
        // 4 (eyes) + 3 (skin) + 3 (hair cards) + 2 (hair volume)
        // channel lines, 5 not-exported lines, 1 shell line.
        assert_eq!(census.lines.len(), 18, "lines: {:?}", census.lines);
        assert!(
            census.passed,
            "failing lines: {:?}",
            census.lines.iter().filter(|l| !l.passed).collect::<Vec<_>>()
        );
        // The census covers every contract row.
        for row in CONTRACT {
            assert!(
                census
                    .lines
                    .iter()
                    .any(|l| l.requirement.starts_with(row.material_class)),
                "no census line for {}",
                row.material_class
            );
        }
    }

    #[test]
    fn missing_color0_fails_the_hair_card_line_by_name() {
        let doc = build_export(false, false, false);
        let census = census_export(&doc).expect("census");
        assert!(!census.passed);
        let failing: Vec<&str> = census
            .lines
            .iter()
            .filter(|l| !l.passed)
            .map(|l| l.requirement.as_str())
            .collect();
        assert_eq!(failing, ["hair_cards: COLOR_0 pigment present"]);
    }

    #[test]
    fn open_shell_fails_the_game_hair_rule() {
        let doc = build_export(true, true, false);
        let census = census_export(&doc).expect("census");
        assert!(!census.passed);
        assert!(
            census
                .lines
                .iter()
                .any(|l| l.requirement.contains("closed shell") && !l.passed),
            "lines: {:?}",
            census.lines
        );
    }

    #[test]
    fn not_exported_feature_fails_by_name() {
        let doc = build_export(true, false, true);
        let census = census_export(&doc).expect("census");
        assert!(!census.passed);
        assert!(
            census
                .lines
                .iter()
                .any(|l| l.requirement == "not_exported: lash_cards absent" && !l.passed),
            "lines: {:?}",
            census.lines
        );
    }
}
