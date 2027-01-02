//! A minimal, strict OBJ reader — the subset the converter consumes.
//!
//! Supported statements: `v` (vertex), `vt` (UV), `f` (face, three or
//! more corners, fan-triangulated). Face corners must use the
//! `v/vt` form: colour transfer needs a UV per corner, so a face
//! without UV indices is refused by name rather than silently
//! assigned a default. Indices are 1-based and must be positive —
//! OBJ's relative (negative) indices are refused by name. All other
//! statements (`vn`, `o`, `g`, `s`, `mtllib`, comments, …) are
//! ignored. Numbers must be finite: `nan`/`inf` spellings parse as
//! floats in Rust, so finiteness is checked explicitly.

use std::fmt;

use crate::mesh::Mesh;

/// An OBJ contract violation, named, with its 1-based line number.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjError {
    /// The input contains no statements at all.
    Empty,
    /// A numeric field does not parse.
    BadNumber {
        /// 1-based line number.
        line: usize,
        /// The offending field text.
        text: String,
    },
    /// A numeric field parses but is NaN or infinite.
    NonFinite {
        /// 1-based line number.
        line: usize,
    },
    /// A `v` statement does not carry exactly three coordinates.
    BadVertex {
        /// 1-based line number.
        line: usize,
    },
    /// A `vt` statement does not carry exactly two coordinates.
    BadUv {
        /// 1-based line number.
        line: usize,
    },
    /// A face carries fewer than three corners.
    FaceTooSmall {
        /// 1-based line number.
        line: usize,
    },
    /// A face corner is not in `v/vt` form (colour transfer needs UVs).
    FaceMissingUv {
        /// 1-based line number.
        line: usize,
    },
    /// An index is zero or negative (relative indices unsupported).
    NegativeIndex {
        /// 1-based line number.
        line: usize,
    },
    /// An index names a vertex/UV that does not exist.
    IndexOutOfRange {
        /// 1-based line number.
        line: usize,
    },
}

impl fmt::Display for ObjError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ObjError::Empty => write!(f, "obj input is empty"),
            ObjError::BadNumber { line, text } => {
                write!(f, "line {line}: cannot parse number {text:?}")
            }
            ObjError::NonFinite { line } => write!(f, "line {line}: non-finite number"),
            ObjError::BadVertex { line } => {
                write!(f, "line {line}: vertex needs exactly 3 coordinates")
            }
            ObjError::BadUv { line } => write!(f, "line {line}: uv needs exactly 2 coordinates"),
            ObjError::FaceTooSmall { line } => {
                write!(f, "line {line}: face has fewer than 3 corners")
            }
            ObjError::FaceMissingUv { line } => {
                write!(
                    f,
                    "line {line}: face corner lacks a uv index (v/vt form required)"
                )
            }
            ObjError::NegativeIndex { line } => {
                write!(f, "line {line}: zero or negative (relative) index refused")
            }
            ObjError::IndexOutOfRange { line } => {
                write!(f, "line {line}: index names a missing vertex or uv")
            }
        }
    }
}

impl std::error::Error for ObjError {}

fn parse_f64(text: &str, line: usize) -> Result<f64, ObjError> {
    let value: f64 = text.parse().map_err(|_| ObjError::BadNumber {
        line,
        text: text.to_string(),
    })?;
    if !value.is_finite() {
        return Err(ObjError::NonFinite { line });
    }
    Ok(value)
}

fn parse_index(text: &str, line: usize, count: usize) -> Result<u32, ObjError> {
    let value: i64 = text.parse().map_err(|_| ObjError::BadNumber {
        line,
        text: text.to_string(),
    })?;
    if value <= 0 {
        return Err(ObjError::NegativeIndex { line });
    }
    let index = (value - 1) as u32;
    if index as usize >= count {
        return Err(ObjError::IndexOutOfRange { line });
    }
    Ok(index)
}

/// Parse OBJ text into a [`Mesh`]. Faces with more than three
/// corners are fan-triangulated around their first corner; corner
/// UVs follow the fan, so every emitted triangle's corners are
/// corners of the source face.
///
/// # Errors
/// The named [`ObjError`] for the first violation found. The mesh is
/// NOT validated here — call [`Mesh::validate`] for the mesh contract.
pub fn parse_obj(text: &str) -> Result<Mesh, ObjError> {
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut uvs: Vec<[f64; 2]> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut corner_uvs: Vec<[f64; 2]> = Vec::new();
    let mut saw_statement = false;

    for (line_no, raw) in text.lines().enumerate() {
        let line = line_no + 1;
        let mut fields = raw.split_whitespace();
        let Some(head) = fields.next() else { continue };
        match head {
            "v" => {
                saw_statement = true;
                let coords: Vec<&str> = fields.collect();
                if coords.len() != 3 {
                    return Err(ObjError::BadVertex { line });
                }
                positions.push([
                    parse_f64(coords[0], line)?,
                    parse_f64(coords[1], line)?,
                    parse_f64(coords[2], line)?,
                ]);
            }
            "vt" => {
                saw_statement = true;
                let coords: Vec<&str> = fields.collect();
                if coords.len() != 2 {
                    return Err(ObjError::BadUv { line });
                }
                uvs.push([parse_f64(coords[0], line)?, parse_f64(coords[1], line)?]);
            }
            "f" => {
                saw_statement = true;
                let corners: Vec<&str> = fields.collect();
                if corners.len() < 3 {
                    return Err(ObjError::FaceTooSmall { line });
                }
                let mut verts: Vec<u32> = Vec::with_capacity(corners.len());
                let mut face_uvs: Vec<[f64; 2]> = Vec::with_capacity(corners.len());
                for corner in corners {
                    let mut parts = corner.split('/');
                    let v_text = parts.next().unwrap_or("");
                    let Some(vt_text) = parts.next() else {
                        return Err(ObjError::FaceMissingUv { line });
                    };
                    if vt_text.is_empty() {
                        return Err(ObjError::FaceMissingUv { line });
                    }
                    verts.push(parse_index(v_text, line, positions.len())?);
                    let vt = parse_index(vt_text, line, uvs.len())?;
                    face_uvs.push(uvs[vt as usize]);
                }
                for i in 1..verts.len() - 1 {
                    triangles.push([verts[0], verts[i], verts[i + 1]]);
                    corner_uvs.push(face_uvs[0]);
                    corner_uvs.push(face_uvs[i]);
                    corner_uvs.push(face_uvs[i + 1]);
                }
            }
            _ => {}
        }
    }
    if !saw_statement {
        return Err(ObjError::Empty);
    }
    Ok(Mesh {
        positions,
        triangles,
        corner_uvs,
    })
}
