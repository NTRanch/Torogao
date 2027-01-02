//! A bounded Wavefront OBJ reader: `v` and `f` records
//! only, fan triangulation, negative (relative) indices
//! supported, face tokens may carry `/uv/normal` suffixes.
//! Every failure is a typed `TG-NAV-IO` error with the
//! offending line number.

use crate::{MAX_MESH_TRIS, MAX_MESH_VERTS, Mesh, NavError};

/// Maximum accepted line length in bytes.
const MAX_LINE: usize = 65_536;

/// Parses OBJ text into a mesh.
pub fn parse_str(text: &str) -> Result<Mesh, NavError> {
    let mut mesh = Mesh::new();
    for (line_no, line) in text.lines().enumerate() {
        let line_no = line_no + 1;
        if line.len() > MAX_LINE {
            return Err(NavError::io(format!("line {line_no}: line too long")));
        }
        let mut tokens = line.split_whitespace();
        let Some(kind) = tokens.next() else {
            continue;
        };
        match kind {
            "v" => {
                let mut coords = [0.0f32; 3];
                for axis in coords.iter_mut() {
                    let token = tokens.next().ok_or_else(|| {
                        NavError::io(format!("line {line_no}: vertex with too few coordinates"))
                    })?;
                    *axis = token.parse::<f32>().map_err(|_| {
                        NavError::io(format!("line {line_no}: unparseable vertex coordinate"))
                    })?;
                    if !axis.is_finite() {
                        return Err(NavError::io(format!(
                            "line {line_no}: non-finite vertex coordinate"
                        )));
                    }
                }
                if mesh.verts.len() >= MAX_MESH_VERTS {
                    return Err(NavError::io("vertex limit exceeded"));
                }
                mesh.verts.push(coords);
            }
            "f" => {
                let mut face: Vec<u32> = Vec::new();
                for token in tokens {
                    let head = token.split('/').next().unwrap_or("");
                    let raw: i64 = head.parse().map_err(|_| {
                        NavError::io(format!("line {line_no}: unparseable face index"))
                    })?;
                    let index = if raw > 0 {
                        raw - 1
                    } else if raw < 0 {
                        mesh.verts.len() as i64 + raw
                    } else {
                        return Err(NavError::io(format!(
                            "line {line_no}: face index 0 is invalid"
                        )));
                    };
                    if index < 0 || index >= mesh.verts.len() as i64 {
                        return Err(NavError::io(format!(
                            "line {line_no}: face index out of range"
                        )));
                    }
                    face.push(index as u32);
                }
                if face.len() < 3 {
                    return Err(NavError::io(format!(
                        "line {line_no}: face with fewer than 3 vertices"
                    )));
                }
                if mesh.tris.len() + face.len() - 2 > MAX_MESH_TRIS {
                    return Err(NavError::io("triangle limit exceeded"));
                }
                for i in 1..face.len() - 1 {
                    mesh.tris.push([face[0], face[i], face[i + 1]]);
                }
            }
            _ => continue,
        }
    }
    if mesh.verts.is_empty() || mesh.tris.is_empty() {
        return Err(NavError::io("no geometry in OBJ input"));
    }
    Ok(mesh)
}

/// Reads and parses an OBJ file.
pub fn parse_file(path: &std::path::Path) -> Result<Mesh, NavError> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| NavError::io(format!("cannot read {}: {err}", path.display())))?;
    parse_str(&text)
}
