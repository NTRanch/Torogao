//! The estate-rig/1 MCP surface (VTuber grill item 7,
//! iki fold-in): six tools over the `torogao-rig`
//! estate modules, named in this registry's kebab
//! convention — `estate-rig-validate`, `estate-rig-
//! describe`, `estate-rig-measure-layers`, `estate-rig-
//! auto-from-layers`, `estate-rig-render-poses`,
//! `estate-rig-probe` (the SPEC §5 `*_rig_*` surface in
//! torogao's idiom). Errors are named refusals through
//! the registry's typed failures, never panics. No
//! image-generation leg: layers arrive as role-named
//! PNGs (the sumus C1 `layersplit/1` output shape).

use crate::registry::{ToolResult, opt_string_arg, string_arg};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use torogao_rig::estate::{EstateModel, expression_pose, validate};
use torogao_rig::estate_render::{fnv1a_hex, pose_geometry, render_pose_png};
use torogao_rig::estate_rigger::{auto_rig, layers_from_dir, measure_layers};

/// Loads a model from the call's `model` (inline object)
/// or `modelPath` (file) argument.
fn load_model(args: &Value) -> Result<EstateModel, ToolResult> {
    if let Some(obj) = args.get("model") {
        let text = obj.to_string();
        return EstateModel::parse(&text).map_err(|e| ToolResult::fail("rig_invalid", &e));
    }
    let path = string_arg(args, "modelPath")?;
    let text = std::fs::read_to_string(&path).map_err(|e| {
        ToolResult::fail(
            "model_not_found",
            &format!("model file unreadable: {path}: {e}"),
        )
    })?;
    EstateModel::parse(&text).map_err(|e| ToolResult::fail("rig_invalid", &e))
}

fn tool_validate(args: &Value) -> ToolResult {
    match load_model(args) {
        Ok(model) => ToolResult::ok(json!({
            "valid": true,
            "format": model.format,
            "name": model.name,
            "parts": model.parts.len(),
            "parameters": model.parameters.len(),
        })),
        Err(err) => {
            if err.error_code == "rig_invalid" {
                ToolResult::ok(json!({"valid": false, "error": err.error_message}))
            } else {
                err
            }
        }
    }
}

fn tool_describe(args: &Value) -> ToolResult {
    let model = match load_model(args) {
        Ok(m) => m,
        Err(e) => return e,
    };
    let parts: Vec<Value> = model
        .parts
        .iter()
        .map(|p| {
            let mut warp_stops: Vec<String> = Vec::new();
            for w in &p.warps {
                let stops: Vec<String> = w.keyforms.iter().map(|k| k.value.to_string()).collect();
                warp_stops.push(format!("{}: [{}]", w.parameter, stops.join(", ")));
            }
            json!({
                "id": p.id,
                "order": p.order,
                "restBox": {
                    "x": p.transform.x - p.width / 2.0,
                    "y": p.transform.y - p.height / 2.0,
                    "width": p.width,
                    "height": p.height,
                },
                "deformer": p.deformer,
                "hasMesh": p.mesh.is_some(),
                "warpStops": warp_stops,
            })
        })
        .collect();
    ToolResult::ok(json!({
        "name": model.name,
        "format": model.format,
        "generator": model.generator,
        "canvas": {"width": model.canvas.width, "height": model.canvas.height},
        "parameters": model.parameters.iter().map(|p| json!({
            "id": p.id, "min": p.min, "max": p.max, "default": p.default,
        })).collect::<Vec<_>>(),
        "parts": parts,
        "deformers": model.deformers.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
        "expressions": model.expressions.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
        "motions": model.motions.keys().collect::<Vec<_>>(),
        "loops": model.loops.keys().collect::<Vec<_>>(),
        "physics": model.physics.len(),
        "physicsChains": model.physics_chains.len(),
    }))
}

fn measure_report_json(layers_dir: &str) -> Result<Value, ToolResult> {
    let layers = layers_from_dir(Path::new(layers_dir))
        .map_err(|e| ToolResult::fail("rig_layers_refused", &e))?;
    let report = measure_layers(&layers).map_err(|e| ToolResult::fail("rig_layers_refused", &e))?;
    Ok(json!({
        "canvas": {"width": report.width, "height": report.height},
        "layers": report.layers.iter().map(|m| json!({
            "role": m.role,
            "bbox": {"x": m.bbox.x, "y": m.bbox.y, "width": m.bbox.w, "height": m.bbox.h},
            "centroid": [m.centroid.0, m.centroid.1],
            "coverage": m.coverage,
            "touchesEdge": m.touches_edge,
        })).collect::<Vec<_>>(),
        "headHalfWidthAtEyeRow": report.head_half_width,
        "turnShiftPx": report.turn_shift_px,
        "turnShiftFitPx": report.turn_shift_fit_px,
        "turnClamped": report.turn_clamped,
        "foreshorten": report.foreshorten,
        "mouth": report.mouth.as_ref().map(|m| json!({
            "openFraction": m.open_fraction,
            "widthFraction": m.width_fraction,
        })),
        "flags": report.flags,
    }))
}

fn tool_measure_layers(args: &Value) -> ToolResult {
    let dir = match string_arg(args, "layersDir") {
        Ok(d) => d,
        Err(e) => return e,
    };
    match measure_report_json(&dir) {
        Ok(doc) => ToolResult::ok(doc),
        Err(e) => e,
    }
}

fn tool_auto_from_layers(args: &Value) -> ToolResult {
    let dir = match string_arg(args, "layersDir") {
        Ok(d) => d,
        Err(e) => return e,
    };
    let name = opt_string_arg(args, "name");
    let name = if name.is_empty() {
        "estate-rig".to_string()
    } else {
        name
    };
    let layers = match layers_from_dir(Path::new(&dir)) {
        Ok(l) => l,
        Err(e) => return ToolResult::fail("rig_layers_refused", &e),
    };
    let model = match auto_rig(&layers, &name) {
        Ok(m) => m,
        Err(e) => return ToolResult::fail("rig_layers_refused", &e),
    };
    let text = match model.write() {
        Ok(t) => t,
        Err(e) => return ToolResult::fail("rig_invalid", &e),
    };
    let mut doc = json!({
        "name": model.name,
        "parts": model.parts.len(),
        "parameters": model.parameters.len(),
        "modelBytes": text.len(),
    });
    let out = opt_string_arg(args, "out");
    if !out.is_empty() {
        if let Err(e) = std::fs::write(&out, &text) {
            return ToolResult::fail("output_unwritable", &format!("write {out}: {e}"));
        }
        doc["out"] = json!(out);
    } else {
        doc["model"] = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    }
    ToolResult::ok(doc)
}

/// One named pose: a parameter set or an expression name.
fn pose_map(model: &EstateModel, spec: &Value) -> Result<(String, BTreeMap<String, f64>), String> {
    let name = spec
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("pose")
        .to_string();
    if let Some(expr) = spec.get("expression").and_then(Value::as_str) {
        return expression_pose(model, expr).map(|p| (name, p));
    }
    let mut pose = BTreeMap::new();
    if let Some(params) = spec.get("parameters").and_then(Value::as_object) {
        for (k, v) in params {
            let Some(f) = v.as_f64() else {
                return Err(format!("poses.{name}.parameters.{k}: must be a number"));
            };
            pose.insert(k.clone(), f);
        }
    }
    Ok((name, pose))
}

fn tool_render_poses(args: &Value) -> ToolResult {
    let model = match load_model(args) {
        Ok(m) => m,
        Err(e) => return e,
    };
    let out_dir = match string_arg(args, "outDir") {
        Ok(d) => d,
        Err(e) => return e,
    };
    let Some(poses) = args.get("poses").and_then(Value::as_array) else {
        return ToolResult::fail("invalid_arguments", "argument 'poses' (array) is required");
    };
    if poses.is_empty() || poses.len() > 32 {
        return ToolResult::fail("invalid_arguments", "poses must hold 1..=32 entries");
    }
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        return ToolResult::fail("output_unwritable", &format!("create {out_dir}: {e}"));
    }
    let mut rendered = Vec::new();
    for spec in poses {
        let (name, pose) = match pose_map(&model, spec) {
            Ok(p) => p,
            Err(e) => return ToolResult::fail("rig_invalid", &e),
        };
        let png = match render_pose_png(&model, &pose) {
            Ok(p) => p,
            Err(e) => return ToolResult::fail("rig_render_failed", &e),
        };
        let file = format!("{out_dir}/{name}.png");
        if let Err(e) = std::fs::write(&file, &png) {
            return ToolResult::fail("output_unwritable", &format!("write {file}: {e}"));
        }
        rendered.push(json!({
            "name": name,
            "file": file,
            "bytes": png.len(),
            "fnv1a": fnv1a_hex(&png),
        }));
    }
    ToolResult::ok(json!({"rendered": rendered}))
}

fn tool_probe(args: &Value) -> ToolResult {
    let model = match load_model(args) {
        Ok(m) => m,
        Err(e) => return e,
    };
    if let Err(e) = validate(&model) {
        return ToolResult::fail("rig_invalid", &e);
    }
    // Rest + one extreme pose per parameter (min, then
    // max): fold / degenerate-triangle and out-of-canvas
    // checks over the posed geometry.
    let mut poses: Vec<(String, BTreeMap<String, f64>)> = vec![("rest".into(), BTreeMap::new())];
    for p in &model.parameters {
        for (label, v) in [("min", p.min), ("max", p.max)] {
            let mut pose = BTreeMap::new();
            pose.insert(p.id.clone(), v);
            poses.push((format!("{}@{label}", p.id), pose));
        }
    }
    let mut reports = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    for (name, pose) in &poses {
        let values = match torogao_rig::estate::pose_values(&model, pose) {
            Ok(v) => v,
            Err(e) => return ToolResult::fail("rig_invalid", &e),
        };
        let posed = match pose_geometry(&model, &values) {
            Ok(p) => p,
            Err(e) => return ToolResult::fail("rig_render_failed", &e),
        };
        let png = match render_pose_png(&model, pose) {
            Ok(p) => p,
            Err(e) => return ToolResult::fail("rig_render_failed", &e),
        };
        let mut degenerate = 0usize;
        let mut outside = 0usize;
        let (hw, hh) = (model.canvas.width / 2.0, model.canvas.height / 2.0);
        for part in &posed {
            for tri in part.indices.chunks_exact(3) {
                let pts: Vec<(f64, f64)> = tri
                    .iter()
                    .map(|&i| {
                        (
                            part.vertices[2 * i as usize],
                            part.vertices[2 * i as usize + 1],
                        )
                    })
                    .collect();
                let area = ((pts[1].0 - pts[0].0) * (pts[2].1 - pts[0].1)
                    - (pts[2].0 - pts[0].0) * (pts[1].1 - pts[0].1))
                    .abs()
                    / 2.0;
                if area < 1e-9 {
                    degenerate += 1;
                }
                for (x, y) in pts {
                    if x < -hw || x > hw || y < -hh || y > hh {
                        outside += 1;
                    }
                }
            }
        }
        if degenerate > 0 {
            problems.push(format!("pose {name}: {degenerate} degenerate triangles"));
        }
        reports.push(json!({
            "pose": name,
            "fnv1a": fnv1a_hex(&png),
            "degenerateTriangles": degenerate,
            "outOfCanvasVertices": outside,
        }));
    }
    ToolResult::ok(json!({
        "poses": reports,
        "problems": problems,
        "ok": problems.is_empty(),
    }))
}

/// Dispatches the six estate-rig tools by name.
pub fn dispatch(name: &str, args: &Value) -> Option<ToolResult> {
    match name {
        "estate-rig-validate" => Some(tool_validate(args)),
        "estate-rig-describe" => Some(tool_describe(args)),
        "estate-rig-measure-layers" => Some(tool_measure_layers(args)),
        "estate-rig-auto-from-layers" => Some(tool_auto_from_layers(args)),
        "estate-rig-render-poses" => Some(tool_render_poses(args)),
        "estate-rig-probe" => Some(tool_probe(args)),
        _ => None,
    }
}
