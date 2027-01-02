//! Navmesh tools (nav namespace): in-memory navmesh
//! builds and queries over Wavefront OBJ source meshes,
//! backed by the torogao-nav crate. All three tools are
//! read-only: the build happens in memory and nothing is
//! written anywhere.

use crate::registry::ToolResult;
use serde_json::{Value, json};
use std::path::Path;
use torogao_nav::{Config, NavMesh, obj};

/// FNV-1a digest of the deterministic serialisation (the
/// same digest the torogao-nav bin prints).
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Reads a `[x, y, z]` world-space point argument.
fn point_arg(args: &Value, key: &str) -> Result<[f32; 3], ToolResult> {
    let bad = || {
        ToolResult::fail(
            "invalid_arguments",
            &format!("argument '{key}' must be an array of three finite numbers [x, y, z]"),
        )
    };
    let items = match args.get(key).and_then(Value::as_array) {
        Some(items) if items.len() == 3 => items,
        _ => return Err(bad()),
    };
    let mut point = [0.0f32; 3];
    for (axis, item) in point.iter_mut().zip(items) {
        match item.as_f64() {
            Some(value) if value.is_finite() => *axis = value as f32,
            _ => return Err(bad()),
        }
    }
    Ok(point)
}

/// The optional `config` argument as a torogao-nav
/// `Config` (crate defaults when absent).
fn config_arg(args: &Value) -> Result<Config, ToolResult> {
    match args.get("config") {
        None | Some(Value::Null) => Ok(Config::default()),
        Some(value) => serde_json::from_value::<Config>(value.clone()).map_err(|err| {
            ToolResult::fail(
                "invalid_arguments",
                &format!("argument 'config' is not a valid torogao-nav config: {err}"),
            )
        }),
    }
}

/// Shared front half of the nav tools: args -> built
/// navmesh (in memory; the OBJ is only read).
fn build_from_args(args: &Value) -> Result<NavMesh, ToolResult> {
    let path = crate::registry::string_arg(args, "obj")?;
    if !Path::new(&path).exists() {
        return Err(ToolResult::fail(
            "obj_not_found",
            &format!("OBJ file not found: {path}"),
        ));
    }
    let config = config_arg(args)?;
    let mesh = obj::parse_file(Path::new(&path))
        .map_err(|err| ToolResult::fail(err.code, &err.message))?;
    NavMesh::build(&mesh, &config).map_err(|err| ToolResult::fail(err.code, &err.message))
}

/// `nav-build`: build the navmesh and report its shape
/// and deterministic serialisation digest.
pub fn tool_nav_build(args: &Value) -> ToolResult {
    let nav = match build_from_args(args) {
        Ok(nav) => nav,
        Err(err) => return err,
    };
    let bytes = nav.to_bytes();
    let (min, max) = nav.bounds();
    let stats = nav.stats().map(|stats| {
        json!({
            "compact_spans": stats.compact_spans,
            "contours": stats.contours,
            "heightfield_spans": stats.heightfield_spans,
            "regions": stats.regions,
        })
    });
    ToolResult::ok(json!({
        "bounds": { "max": max, "min": min },
        "bytes": bytes.len(),
        "fnv1a": format!("{:016x}", fnv1a(&bytes)),
        "links": nav.links().iter().map(Vec::len).sum::<usize>(),
        "offmesh": nav.offmesh().len(),
        "polys": nav.polys().len(),
        "stats": stats,
        "verts": nav.verts().len(),
    }))
}

/// `nav-path`: the funnel straight path between two
/// world-space points.
pub fn tool_nav_path(args: &Value) -> ToolResult {
    let start = match point_arg(args, "start") {
        Ok(point) => point,
        Err(err) => return err,
    };
    let end = match point_arg(args, "end") {
        Ok(point) => point,
        Err(err) => return err,
    };
    let nav = match build_from_args(args) {
        Ok(nav) => nav,
        Err(err) => return err,
    };
    match nav.find_path(start, end) {
        Ok(path) => ToolResult::ok(json!({
            "cost": path.cost,
            "points": path.points,
            "polys": path.polys,
        })),
        Err(err) => ToolResult::fail(err.code, &err.message),
    }
}

/// `nav-raycast`: portal-walking raycast between two
/// world-space points.
pub fn tool_nav_raycast(args: &Value) -> ToolResult {
    let start = match point_arg(args, "start") {
        Ok(point) => point,
        Err(err) => return err,
    };
    let end = match point_arg(args, "end") {
        Ok(point) => point,
        Err(err) => return err,
    };
    let nav = match build_from_args(args) {
        Ok(nav) => nav,
        Err(err) => return err,
    };
    match nav.raycast(start, end) {
        Ok(hit) => ToolResult::ok(json!({
            "hit": hit.hit,
            "normal": hit.normal,
            "point": hit.point,
            "t": hit.t,
            "visited": hit.visited,
        })),
        Err(err) => ToolResult::fail(err.code, &err.message),
    }
}
