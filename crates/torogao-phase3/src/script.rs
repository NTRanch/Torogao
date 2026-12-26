//! The scripted-task language shared by all faces of
//! the Phase 3 Step 1 mesh core: one line, one named
//! command. The same script drives the code face, the
//! CLI, the TUI, the GUI, and (as tool calls) the MCP
//! face, and the outputs must agree byte for byte
//! (DESIGN §3.2).
//!
//! Lines:
//!   capabilities            -> the capability census line
//!   oplog                   -> the stack's op-log line
//!   mesh.new <json>         -> execute on the stack
//!   mesh.draw <json>           (a stroke record whose
//!   mesh.smooth <json>          tool matches the name)
//!   mesh.grab <json>
//!   mesh.pinch <json>
//!   mesh.inflate <json>
//!   mesh.scrape <json>
//!   mesh.mask <json>
//!   mesh.sculpt.set_level {"level":N}
//!   mesh.undo | mesh.redo | mesh.export | mesh.viewport.describe
//! Blank lines and `#` comments are skipped.
//!
//! Step 4 adds face-local viewport verbs (they are
//! not commands — they never enter the op-log and
//! the census stays the command census):
//!   render                  -> render the active
//!                              document at the default
//!                              size; the line carries
//!                              the BMP's sha256 + bytes
//!   render-to <path>        -> the same render,
//!                              written to <path>
//!   pointer-capture <json>  -> {"size":[w,h],
//!                              "pixels":[[x,y],...]}
//!                              unprojected to sample
//!                              positions, printed as
//!                              JSON
//!   pointer <json>          -> capture + execute:
//!                              {"tool":"draw","size":
//!                              [w,h],"pixels":[...],
//!                              "radius":r,"strength":s,
//!                              "seed":n,"level":l,
//!                              "direction":d,
//!                              "symmetry":"mirror_x"}
//!                              runs the stroke the
//!                              pixels describe, through
//!                              the same command stack
//!   stroke-json <json>      -> a full stroke record
//!                              (the pointer-capture
//!                              samples plug into its
//!                              "samples" verbatim),
//!                              executed by its recorded
//!                              tool name

use sha2::Digest;

use crate::core::{CAPABILITIES, Command, MeshStack};
use crate::stroke::{Falloff, Sample, Stroke, Symmetry, Tool};
use crate::viewport::{self, DEFAULT_RENDER_SIZE};

/// Run one script line against the stack. `None` for
/// skipped lines; otherwise the line's output (or its
/// refusal/error text as an `Err`).
pub fn run_line(stack: &mut MeshStack, line: &str) -> Option<Result<String, String>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    if line == "capabilities" {
        return Some(Ok(CAPABILITIES.join(",")));
    }
    if line == "oplog" {
        return Some(Ok(stack.op_log()));
    }
    let (head, payload) = match line.split_once(char::is_whitespace) {
        Some((h, p)) => (h, p.trim()),
        None => (line, ""),
    };
    match head {
        "render" => return Some(render_line(stack, None)),
        "render-to" => return Some(render_line(stack, Some(payload))),
        "pointer-capture" => return Some(pointer_capture_line(stack, payload)),
        "pointer" => return Some(pointer_line(stack, payload)),
        "stroke-json" => return Some(stroke_json_line(stack, payload)),
        _ => {}
    }
    match Command::from_name_payload(head, payload) {
        Ok(cmd) => Some(
            stack
                .execute(&cmd)
                .map(|o| o.line)
                .map_err(|r| r.to_string()),
        ),
        Err(e) => Some(Err(e)),
    }
}

/// Run a whole script, collecting every line's result
/// in order.
pub fn run_script(stack: &mut MeshStack, script: &str) -> Vec<Result<String, String>> {
    script
        .lines()
        .filter_map(|line| run_line(stack, line))
        .collect()
}

fn no_document() -> String {
    // Byte-identical to the stack's own NoDocument
    // refusal (Display is "{code}: {message}").
    "NoDocument: no document on the stack; mesh.new must execute first".to_string()
}

/// `render` / `render-to <path>`: rasterise the
/// active document at the default size. The line is
/// content-only (size, sha256, byte count), so it is
/// byte-identical on every face; `render-to` also
/// writes the BMP to the recorded path.
fn render_line(stack: &mut MeshStack, path: Option<&str>) -> Result<String, String> {
    let doc = stack.document().ok_or_else(no_document)?;
    let bmp = viewport::render_bmp(doc, DEFAULT_RENDER_SIZE).map_err(|r| r.to_string())?;
    if let Some(path) = path {
        std::fs::write(path, &bmp)
            .map_err(|e| format!("cannot write render to {path}: {e}"))?;
    }
    let digest = sha2::Sha256::digest(&bmp);
    Ok(format!(
        "{} size={} sha256={} bytes={}",
        if path.is_some() { "render-to" } else { "render" },
        DEFAULT_RENDER_SIZE,
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        bmp.len()
    ))
}

#[derive(serde::Deserialize)]
struct CapturePayload {
    size: (u32, u32),
    pixels: Vec<[f32; 2]>,
}

fn capture_samples(
    stack: &MeshStack,
    payload: &str,
) -> Result<Vec<[f32; 3]>, String> {
    let doc = stack.document().ok_or_else(no_document)?;
    let parsed: CapturePayload =
        serde_json::from_str(payload).map_err(|e| format!("bad pointer payload: {e}"))?;
    viewport::capture_pointer_stroke(doc, parsed.size, &parsed.pixels)
        .map_err(|r| r.to_string())
}

/// `pointer-capture <json>`: print the unprojected
/// sample positions as JSON.
fn pointer_capture_line(stack: &mut MeshStack, payload: &str) -> Result<String, String> {
    let samples = capture_samples(stack, payload)?;
    let json = serde_json::to_string(&samples).map_err(|e| e.to_string())?;
    Ok(format!("pointer-capture {json}"))
}

#[derive(serde::Deserialize)]
struct PointerPayload {
    tool: Tool,
    size: (u32, u32),
    pixels: Vec<[f32; 2]>,
    #[serde(default = "default_radius")]
    radius: f32,
    #[serde(default = "default_strength")]
    strength: f32,
    #[serde(default)]
    seed: u64,
    #[serde(default)]
    level: u8,
    #[serde(default = "default_direction")]
    direction: i32,
    #[serde(default = "default_symmetry")]
    symmetry: Symmetry,
    #[serde(default = "default_mask_target")]
    mask_target: f32,
}

fn default_symmetry() -> Symmetry {
    Symmetry::None
}

fn default_radius() -> f32 {
    0.25
}

fn default_strength() -> f32 {
    0.5
}

fn default_direction() -> i32 {
    1
}

fn default_mask_target() -> f32 {
    1.0
}

/// `pointer <json>`: capture the pixels, build the
/// stroke they describe, and execute it through the
/// command stack — the GUI pointer path, identical
/// in result to the same samples recorded and run
/// as `stroke-json`.
fn pointer_line(stack: &mut MeshStack, payload: &str) -> Result<String, String> {
    let parsed: PointerPayload =
        serde_json::from_str(payload).map_err(|e| format!("bad pointer payload: {e}"))?;
    let doc = stack.document().ok_or_else(no_document)?;
    let positions =
        viewport::capture_pointer_stroke(doc, parsed.size, &parsed.pixels)
            .map_err(|r| r.to_string())?;
    let stroke = Stroke {
        tool: parsed.tool,
        samples: positions
            .into_iter()
            .map(|pos| Sample {
                pos,
                radius: parsed.radius,
                strength: parsed.strength,
            })
            .collect(),
        radius_curve: Vec::new(),
        strength_curve: Vec::new(),
        falloff: Falloff::Smooth,
        seed: parsed.seed,
        symmetry: parsed.symmetry,
        level: parsed.level,
        direction: parsed.direction,
        mask_target: parsed.mask_target,
    };
    let cmd = Command::Sculpt(stroke);
    stack
        .execute(&cmd)
        .map(|o| o.line)
        .map_err(|r| r.to_string())
}

/// `stroke-json <json>`: execute a full stroke
/// record by its recorded tool — the recorded-samples
/// counterpart of `pointer`.
fn stroke_json_line(stack: &mut MeshStack, payload: &str) -> Result<String, String> {
    let stroke: Stroke =
        serde_json::from_str(payload).map_err(|e| format!("bad stroke record: {e}"))?;
    let cmd = Command::Sculpt(stroke);
    stack
        .execute(&cmd)
        .map(|o| o.line)
        .map_err(|r| r.to_string())
}
