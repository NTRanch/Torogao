//! The Voodoo dialect: Blender 2.5x-era Python script exports
//! from the Voodoo Camera Tracker (digilab, Uni Hannover),
//! written for `bpy`.
//!
//! Format census (the adapter record carries the full census with
//! specimens): a `##`-header, a prologue that creates the
//! `voodoo_scene` helper (location/rotation_euler/scale), the
//! `voodoo_render_cam` camera data (static lens/shift/clip
//! assignments) and the `voodoo_FP3D_cloud` mesh, then a
//! `#Camera Parameters` section: per frame a frame-set statement,
//! a `vcam.data.lens = <mm>` assignment, a
//! `vcam.matrix_world = mathutils.Matrix([[...], ...])` assignment
//! (four rows of four; the tracker's row-vector layout —
//! translation in row 4), and keyframe_insert calls.
//!
//! The decode is anchor-based text extraction, the same strategy
//! as Blender's own addons_contrib importer
//! (`io_import_voodoo_camera.py`, Fazekas Laszlo) — it never
//! executes the script. The BlenderDefender add-on in the haul
//! instead patches and `exec()`s the script; the numbers it lands
//! are the same statements read here.
//!
//! Refusals, all named: the pre-2.5 dialect (recognised, out of
//! scope), an `angle`-based export (unit variant), truncated or
//! malformed matrices, missing/duplicate/non-monotonic/missing-
//! interior frames, non-finite or non-positive lens values.

use crate::dialect::{DecodeError, Dialect};
use crate::sha256::sha256_hex;
use crate::track::{CameraStatics, CameraTrack, CloudData, FrameSample, HelperTransform};

pub struct Voodoo;

/// True for the pre-2.5 (Blender 2.4x API) Voodoo dialect:
/// `import Blender`, NMesh, or the single-`#` header without the
/// 2.5x marker.
pub fn sniffs_legacy(text: &str) -> bool {
    text.contains("import Blender")
        || text.contains("NMesh")
        || text.contains("setMatrix(Mathutils")
        || (text.contains("# blender export") && !text.contains("## blender export"))
}

impl Dialect for Voodoo {
    fn name(&self) -> &'static str {
        "voodoo"
    }

    fn sniff(&self, text: &str) -> bool {
        !sniffs_legacy(text)
            && text.contains("voodoo_render_cam")
            && (text.contains("import bpy") || text.contains("## blender export"))
    }

    fn decode(&self, text: &str, name: &str) -> Result<CameraTrack, DecodeError> {
        if sniffs_legacy(text) {
            return Err(DecodeError::new(
                "ADAPT-DIALECT-LEGACY-VOODOO",
                "pre-2.5 Voodoo export (Blender 2.4x API); the voodoo dialect \
                 covers the 2.5x export only",
            ));
        }
        if text.contains(".angle =") || text.contains(".angle=") {
            return Err(DecodeError::new(
                "ADAPT-UNIT-ANGLE",
                "this export keys the camera `angle` (degrees) instead of \
                 `lens` (millimetres); the unit variant is refused, never \
                 silently converted",
            ));
        }

        let anchors = frame_anchors(text)?;
        if anchors.is_empty() {
            return Err(DecodeError::new(
                "ADAPT-FRAME-NONE",
                "no frame-set statements (set_frame / frame_set / frame_current) \
                 found; this is not a readable Voodoo 2.5x track",
            ));
        }
        let prologue = &text[..anchors[0].0];

        let mut header_notes = Vec::new();
        for line in text.lines() {
            if line.starts_with("## Creation date:") {
                header_notes.push(line.trim().to_string());
            }
        }

        let helper = decode_helper(prologue)?;
        let statics = decode_statics(prologue, &mut header_notes)?;
        let frames = decode_frames(text, &anchors)?;
        let cloud = decode_cloud(text);

        Ok(CameraTrack {
            name: name.to_string(),
            dialect: "voodoo",
            header_notes,
            helper,
            statics,
            frames,
            cloud,
        })
    }
}

// ----------------------------------------------------------------
// Numbers. Export literals are plain decimals; the helper euler
// uses the one expression form the exporter emits, `a/b`
// (e.g. -3.141593/2). Anything else is refused, never evaluated.

fn parse_number(raw: &str) -> Result<f64, DecodeError> {
    let token = raw.trim();
    if token.is_empty() {
        return Err(bad_number(raw));
    }
    let parts: Vec<&str> = token.split('/').collect();
    match parts.len() {
        1 => parse_literal(parts[0]),
        2 => {
            let num = parse_literal(parts[0])?;
            let den = parse_literal(parts[1])?;
            if den == 0.0 {
                return Err(bad_number(raw));
            }
            Ok(num / den)
        }
        _ => Err(bad_number(raw)),
    }
}

fn parse_literal(raw: &str) -> Result<f64, DecodeError> {
    let token = raw.trim();
    let lowered = token.to_ascii_lowercase();
    if lowered == "nan" || lowered == "inf" || lowered == "-inf" || lowered == "+inf" {
        return Err(DecodeError::new(
            "ADAPT-NUMBER-NONFINITE",
            format!("non-finite literal {token:?} in the export"),
        ));
    }
    // Grammar: [+-] digits [. digits] [(e|E) [+-] digits] — the
    // only shapes the exporter (Python float repr) emits.
    let bytes = token.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return Err(bad_number(raw));
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            return Err(bad_number(raw));
        }
    }
    if i != bytes.len() {
        return Err(bad_number(raw));
    }
    token
        .parse::<f64>()
        .map_err(|_| bad_number(raw))
        .and_then(|v| {
            if v.is_finite() {
                Ok(v)
            } else {
                Err(DecodeError::new(
                    "ADAPT-NUMBER-NONFINITE",
                    format!("literal {token:?} overflows to a non-finite value"),
                ))
            }
        })
}

fn bad_number(raw: &str) -> DecodeError {
    DecodeError::new(
        "ADAPT-NUMBER-MALFORMED",
        format!("unparseable numeric literal {raw:?}"),
    )
}

// ----------------------------------------------------------------
// Small text helpers.

/// All byte positions of `needle` in `text`, in order.
fn find_all(text: &str, needle: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = text[from..].find(needle) {
        out.push(from + pos);
        from += pos + needle.len();
    }
    out
}

/// The balanced region starting at the opening bracket at
/// `open_pos` (one of `(` or `[`); returns the byte range
/// (start, end) including both brackets. Brackets nest across
/// kinds; strings do not occur inside the regions read here.
fn balanced(text: &str, open_pos: usize) -> Result<(usize, usize), DecodeError> {
    let bytes = text.as_bytes();
    let open = bytes[open_pos];
    let close = match open {
        b'(' => b')',
        b'[' => b']',
        _ => {
            return Err(DecodeError::new(
                "ADAPT-PARSE-INTERNAL",
                "balanced() called on a non-bracket",
            ));
        }
    };
    let mut depth = 0usize;
    let mut i = open_pos;
    while i < bytes.len() {
        let c = bytes[i];
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Ok((open_pos, i + 1));
            }
        } else if (c == b'(' || c == b'[') && c != open {
            // The other bracket kind nests inside; track it too
            // so its closer is not mistaken for ours.
            let other_close = if c == b'(' { b')' } else { b']' };
            let mut inner = 1usize;
            i += 1;
            while i < bytes.len() && inner > 0 {
                if bytes[i] == c {
                    inner += 1;
                } else if bytes[i] == other_close {
                    inner -= 1;
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    Err(DecodeError::new(
        "ADAPT-MATRIX-TRUNCATED",
        "a bracketed region in the export never closes (truncated file?)",
    ))
}

/// Split a bracket interior on top-level commas.
fn split_top_level(interior: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    for ch in interior.chars() {
        match ch {
            '(' | '[' => {
                depth += 1;
                current.push(ch);
            }
            ')' | ']' => {
                depth -= 1;
                current.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

/// Parse a `(a, b, c)` tuple of number expressions at the first
/// `(` at or after `from`.
fn parse_tuple3(text: &str, from: usize, what: &str) -> Result<[f64; 3], DecodeError> {
    let open = text[from..]
        .find('(')
        .map(|p| from + p)
        .ok_or_else(|| DecodeError::new("ADAPT-PARSE-MISSING", format!("no tuple for {what}")))?;
    let (start, end) = balanced(text, open)?;
    let interior = &text[start + 1..end - 1];
    let parts = split_top_level(interior);
    if parts.len() != 3 {
        return Err(DecodeError::new(
            "ADAPT-PARSE-ARITY",
            format!(
                "{what} tuple carries {} components, expected 3",
                parts.len()
            ),
        ));
    }
    Ok([
        parse_number(&parts[0])?,
        parse_number(&parts[1])?,
        parse_number(&parts[2])?,
    ])
}

// ----------------------------------------------------------------
// Prologue: helper + statics.

/// The variable a prologue statement assigns, e.g. for the line
/// `dummy = bpy.data.objects.new('voodoo_scene', None)` returns
/// `dummy`. Anchored on the creation call — the header comments
/// also quote the object names, so a bare name search would land
/// in the header and fail.
fn created_var(text: &str, object_name: &str) -> Option<String> {
    let needle = format!("new('{object_name}'");
    let pos = text.find(&needle)?;
    let line_start = text[..pos].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let line = &text[line_start..pos];
    let eq = line.find('=')?;
    let var = line[..eq].trim();
    if var.is_empty() || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(var.to_string())
}

/// Parse `<var>.<field> = <rhs>` in `region`; returns the RHS
/// start offset within `region` for the first match.
fn assignment_rhs<'a>(region: &'a str, var: &str, field: &str) -> Option<&'a str> {
    let needle = format!("{var}.{field}");
    let mut from = 0;
    while let Some(pos) = region[from..].find(&needle) {
        let at = from + pos;
        let after = &region[at + needle.len()..];
        let after = after.trim_start();
        if let Some(rest) = after.strip_prefix('=')
            && !rest.starts_with('=')
        {
            return Some(rest);
        }
        from = at + needle.len();
    }
    None
}

fn decode_helper(prologue: &str) -> Result<Option<HelperTransform>, DecodeError> {
    let Some(var) = created_var(prologue, "voodoo_scene") else {
        return Ok(None);
    };
    let location = match assignment_rhs(prologue, &var, "location") {
        Some(rhs) => parse_tuple3(rhs, 0, "voodoo_scene location")?,
        None => [0.0, 0.0, 0.0],
    };
    let rotation_euler = match assignment_rhs(prologue, &var, "rotation_euler") {
        Some(rhs) => parse_tuple3(rhs, 0, "voodoo_scene rotation_euler")?,
        None => [0.0, 0.0, 0.0],
    };
    let scale = match assignment_rhs(prologue, &var, "scale") {
        Some(rhs) => parse_tuple3(rhs, 0, "voodoo_scene scale")?,
        None => [1.0, 1.0, 1.0],
    };
    Ok(Some(HelperTransform {
        location,
        rotation_euler,
        scale,
    }))
}

fn decode_statics(
    prologue: &str,
    header_notes: &mut Vec<String>,
) -> Result<CameraStatics, DecodeError> {
    let Some(var) = created_var(prologue, "voodoo_render_cam") else {
        return Err(DecodeError::new(
            "ADAPT-PROLOGUE-NO-CAMERA",
            "the prologue never creates the voodoo_render_cam camera data",
        ));
    };
    // The camera-data variable is the one `cameras.new` returns;
    // the object variable shares the name in the export. Static
    // fields live on the data variable.
    let data_var = {
        let needle = "cameras.new";
        let pos = prologue.find(needle).ok_or_else(|| {
            DecodeError::new("ADAPT-PROLOGUE-NO-CAMERA", "no cameras.new in the prologue")
        })?;
        let line_start = prologue[..pos].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line = &prologue[line_start..pos];
        let eq = line.find('=').ok_or_else(|| {
            DecodeError::new("ADAPT-PROLOGUE-NO-CAMERA", "cameras.new is not assigned")
        })?;
        line[..eq].trim().to_string()
    };
    let _ = var;

    let read = |field: &str| -> Result<Option<f64>, DecodeError> {
        match assignment_rhs(prologue, &data_var, field) {
            Some(rhs) => {
                let token: String = rhs
                    .trim_start()
                    .chars()
                    .take_while(|c| !c.is_whitespace() && *c != ',' && *c != '\n')
                    .collect();
                Ok(Some(parse_number(&token)?))
            }
            None => Ok(None),
        }
    };

    let lens = read("lens")?.ok_or_else(|| {
        DecodeError::new(
            "ADAPT-PROLOGUE-NO-LENS",
            "the prologue never assigns the static camera lens",
        )
    })?;
    if lens <= 0.0 {
        return Err(DecodeError::new(
            "ADAPT-NUMBER-NONPOSITIVE",
            format!("static lens {lens} is not positive"),
        ));
    }
    let shift_x = read("shift_x")?.unwrap_or(0.0);
    let shift_y = read("shift_y")?.unwrap_or(0.0);
    let clip_start = read("clip_start")?.unwrap_or(0.1);
    let clip_end = read("clip_end")?.unwrap_or(1000.0);

    // Present but not carried into the clip: named, never silent.
    for field in ["dof_distance", "draw_size"] {
        if let Some(rhs) = assignment_rhs(prologue, &data_var, field) {
            let token: String = rhs
                .trim_start()
                .chars()
                .take_while(|c| !c.is_whitespace() && *c != ',')
                .collect();
            header_notes.push(format!(
                "prologue sets data.{field} = {token} (not carried: legacy/display field)"
            ));
        }
    }

    Ok(CameraStatics {
        lens,
        shift_x,
        shift_y,
        clip_start,
        clip_end,
    })
}

// ----------------------------------------------------------------
// Frames.

/// (byte position, frame number) for every frame-set statement,
/// in file order. Accepts the three spellings Blender's own
/// importer accepts: `set_frame(N)`, `frame_set(N)`,
/// `frame_current = N`.
fn frame_anchors(text: &str) -> Result<Vec<(usize, i64)>, DecodeError> {
    let mut anchors: Vec<(usize, i64)> = Vec::new();
    for needle in ["set_frame(", "frame_set("] {
        for pos in find_all(text, needle) {
            let inner_start = pos + needle.len();
            let close = text[inner_start..]
                .find(')')
                .map(|p| inner_start + p)
                .ok_or_else(|| {
                    DecodeError::new("ADAPT-FRAME-TRUNCATED", "a frame-set call never closes")
                })?;
            let token = text[inner_start..close].trim();
            let frame: i64 = token.parse().map_err(|_| {
                DecodeError::new(
                    "ADAPT-FRAME-MALFORMED",
                    format!("frame-set argument {token:?} is not an integer"),
                )
            })?;
            anchors.push((pos, frame));
        }
    }
    for pos in find_all(text, "frame_current") {
        let after = &text[pos + "frame_current".len()..];
        let after = after.trim_start();
        if let Some(rest) = after.strip_prefix('=') {
            if rest.starts_with('=') {
                continue;
            }
            let token: String = rest
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            if let Ok(frame) = token.parse::<i64>() {
                anchors.push((pos, frame));
            }
        }
    }
    anchors.sort_by_key(|(pos, _)| *pos);
    Ok(anchors)
}

fn decode_frames(text: &str, anchors: &[(usize, i64)]) -> Result<Vec<FrameSample>, DecodeError> {
    let mut frames: Vec<FrameSample> = Vec::with_capacity(anchors.len());
    for (index, &(pos, frame)) in anchors.iter().enumerate() {
        if frame < 0 {
            return Err(DecodeError::new(
                "ADAPT-FRAME-NEGATIVE",
                format!("frame number {frame} is negative; clip ranges start at 0"),
            ));
        }
        if let Some(prev) = frames.last() {
            let prev: &FrameSample = prev;
            if frame == prev.frame {
                return Err(DecodeError::new(
                    "ADAPT-FRAME-DUPLICATE",
                    format!("frame {frame} is set twice"),
                ));
            }
            if frame < prev.frame {
                return Err(DecodeError::new(
                    "ADAPT-FRAME-ORDER",
                    format!(
                        "frame {frame} follows frame {}; frame numbers must increase",
                        prev.frame
                    ),
                ));
            }
            if frame > prev.frame + 1 {
                return Err(DecodeError::new(
                    "ADAPT-FRAME-MISSING",
                    format!(
                        "frames {}..{} are missing between {} and {} (truncated export?)",
                        prev.frame + 1,
                        frame - 1,
                        prev.frame,
                        frame
                    ),
                ));
            }
        }
        let segment_end = anchors
            .get(index + 1)
            .map(|(p, _)| *p)
            .unwrap_or(text.len());
        let segment = &text[pos..segment_end];

        let lens = decode_frame_lens(segment, frame)?;
        let matrix_rows = decode_frame_matrix(segment, frame)?;
        frames.push(FrameSample {
            frame,
            lens,
            matrix_rows,
        });
    }
    Ok(frames)
}

fn decode_frame_lens(segment: &str, frame: i64) -> Result<f64, DecodeError> {
    // The per-frame assignment is `<vcam>.data.lens = <mm>`; the
    // static prologue line is `<data>.lens = <mm>`. Both end in
    // "data.lens" only in the per-frame form; search for the
    // ".lens" assignment whose left side mentions "data".
    for pos in find_all(segment, ".lens") {
        let after = &segment[pos + ".lens".len()..];
        let after_trim = after.trim_start();
        if let Some(rest) = after_trim.strip_prefix('=') {
            if rest.starts_with('=') {
                continue;
            }
        } else {
            continue;
        }
        // Confirm this is a data.lens (per-frame) or plain lens
        // assignment inside the frame segment; the segment only
        // exists after a frame anchor, so any lens assignment
        // here is the frame's.
        let token: String = after_trim[1..]
            .trim_start()
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != ',' && *c != '\n')
            .collect();
        let lens = parse_number(&token)?;
        if lens <= 0.0 {
            return Err(DecodeError::new(
                "ADAPT-NUMBER-NONPOSITIVE",
                format!("frame {frame} lens {lens} is not positive"),
            ));
        }
        return Ok(lens);
    }
    Err(DecodeError::new(
        "ADAPT-FRAME-INCOMPLETE",
        format!("frame {frame} sets no lens (truncated export?)"),
    ))
}

fn decode_frame_matrix(segment: &str, frame: i64) -> Result<[[f64; 4]; 4], DecodeError> {
    // Primary shape: mathutils.Matrix([[...], ...]) — possibly
    // wrapped across lines. Fallback shape (Blender's importer
    // also accepts it): `.matrix_world = ((...), ...)` tuple.
    let region: String = if let Some(pos) = segment.find("Matrix(") {
        let open = pos + "Matrix".len();
        let (start, end) = balanced(segment, open)?;
        segment[start..end].to_string()
    } else if let Some(pos) = segment.find(".matrix_world") {
        let eq = segment[pos..]
            .find('=')
            .map(|p| pos + p)
            .ok_or_else(|| incomplete_matrix(frame))?;
        let open = segment[eq..]
            .find('(')
            .map(|p| eq + p)
            .ok_or_else(|| incomplete_matrix(frame))?;
        let (start, end) = balanced(segment, open)?;
        segment[start..end].to_string()
    } else {
        return Err(incomplete_matrix(frame));
    };

    // Extract the bracketed rows at the shallowest bracket depth.
    let bytes = region.as_bytes();
    let mut rows: Vec<[f64; 4]> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            let (start, end) = balanced(&region, i)?;
            let interior = &region[start + 1..end - 1];
            if interior.contains('[') {
                // A container bracket (e.g. the outer list of
                // rows): descend into it instead.
                i = start + 1;
                continue;
            }
            let parts = split_top_level(interior);
            if parts.len() != 4 {
                return Err(DecodeError::new(
                    "ADAPT-MATRIX-ARITY",
                    format!(
                        "frame {frame} matrix row {} carries {} values, expected 4",
                        rows.len(),
                        parts.len()
                    ),
                ));
            }
            let mut row = [0.0; 4];
            for (j, part) in parts.iter().enumerate() {
                row[j] = parse_number(part)?;
            }
            rows.push(row);
            i = end;
        } else {
            i += 1;
        }
    }
    if rows.len() != 4 {
        return Err(DecodeError::new(
            "ADAPT-MATRIX-ARITY",
            format!(
                "frame {frame} matrix carries {} rows, expected 4",
                rows.len()
            ),
        ));
    }
    let matrix: [[f64; 4]; 4] = [rows[0], rows[1], rows[2], rows[3]];
    // Affine shape check: the written layout carries the
    // projective column (0,0,0,1) in one of its two homes
    // (convention-dependent); both must agree that the matrix is
    // affine — the last element is 1 and exactly one of the two
    // candidate translation homes is non-trivially structured.
    // The hard check: bottom-right is 1 within print precision.
    if (matrix[3][3] - 1.0).abs() > 1e-4 {
        return Err(DecodeError::new(
            "ADAPT-MATRIX-NONAFFINE",
            format!(
                "frame {frame} matrix [3][3] is {}, not 1; not an affine camera matrix",
                matrix[3][3]
            ),
        ));
    }
    Ok(matrix)
}

fn incomplete_matrix(frame: i64) -> DecodeError {
    DecodeError::new(
        "ADAPT-FRAME-INCOMPLETE",
        format!("frame {frame} sets no camera matrix (truncated export?)"),
    )
}

// ----------------------------------------------------------------
// Cloud.

fn decode_cloud(text: &str) -> CloudData {
    let present = text.contains("voodoo_FP3D_cloud");
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut span: Option<(usize, usize)> = None;

    // Primary shape (per Blender's importer): per-vertex
    // `<verts>.append((x, y, z))` lines.
    for pos in find_all(text, ".append((") {
        let open = pos + ".append".len();
        if let Ok((start, end)) = balanced(text, open) {
            let region = &text[start..end];
            // region is "((x, y, z))": strip the outer parens.
            let interior = region[1..region.len() - 1].trim();
            if let Ok(v) = parse_tuple3(interior, 0, "cloud vertex") {
                vertices.push(v);
                span = Some(match span {
                    None => (start, end),
                    Some((s, _)) => (s, end),
                });
            }
        }
    }

    // Fallback shape: an inline from_pydata vertex list.
    if vertices.is_empty()
        && let Some(pos) = text.find("from_pydata(")
        && let Ok((start, end)) = balanced(text, pos + "from_pydata".len())
    {
        let region = &text[start..end];
        let bytes = region.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if (bytes[i] == b'(' || bytes[i] == b'[')
                && let Ok((s, e)) = balanced(region, i)
            {
                let interior = &region[s + 1..e - 1];
                if !interior.contains('(') && !interior.contains('[') {
                    let parts = split_top_level(interior);
                    if parts.len() == 3
                        && let (Ok(x), Ok(y), Ok(z)) = (
                            parse_number(&parts[0]),
                            parse_number(&parts[1]),
                            parse_number(&parts[2]),
                        )
                    {
                        vertices.push([x, y, z]);
                    }
                }
                i = e;
                continue;
            }
            i += 1;
        }
        if !vertices.is_empty() {
            span = Some((start, end));
        }
    }

    let parsed = !vertices.is_empty();
    let sha256 = if parsed {
        let mut canonical = String::new();
        for v in &vertices {
            canonical.push_str(&crate::djson::format_f64(v[0]));
            canonical.push(',');
            canonical.push_str(&crate::djson::format_f64(v[1]));
            canonical.push(',');
            canonical.push_str(&crate::djson::format_f64(v[2]));
            canonical.push('\n');
        }
        sha256_hex(canonical.as_bytes())
    } else {
        String::new()
    };

    CloudData {
        vertices,
        present,
        parsed,
        span,
        sha256,
    }
}
