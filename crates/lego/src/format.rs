//! The placement-list format: `lego-placements/1`.
//!
//! A plain-text, line-oriented format — the crate's one output
//! artefact, read by the Geometry Nodes consumer (Blender side) and
//! by this crate's own parser (round-trip tests, tooling). Layout:
//!
//! ```text
//! lego-placements/1
//! pitch 0.200000 0.200000 0.242000
//! brick-size 1.000000 1.000000 1.210000
//! resolution 0.200000
//! brick-layers 2.000000
//! rotation 0.000000 0.000000 0.000000
//! colour-rule nearest-corner
//! occupancy even-odd-ray closed=true open-edges=0 degenerate-triangles=0 candidates=72576
//! count 11498
//! -21 -21 -5 -4.200000 -4.200000 -1.210000 0.123456 0.654321
//! ...
//! ```
//!
//! Placement lines are `i j k x y z u v` (cell, centre, colour UV),
//! sorted by `(k, j, i)` — the conversion's enumeration order.
//! Numbers are fixed at six decimals; negative zero is normalised
//! away. Same conversion → byte-identical file, on any host: the
//! conversion is fixed-order `f64` arithmetic and the writer adds
//! no host-dependent data (no timestamps, no paths).

use std::fmt;

use crate::grid::{Conversion, Params, Placement};

/// Format magic, line 1.
pub const MAGIC: &str = "lego-placements/1";

fn num(v: f64) -> String {
    // Normalise -0.0 so the bytes never depend on a sign bit.
    let v = if v == 0.0 { 0.0 } else { v };
    format!("{v:.6}")
}

/// Serialise a conversion and the parameters that produced it.
pub fn write_placements(conversion: &Conversion, params: &Params) -> String {
    let pitch = conversion.report.pitch;
    let mut out = String::new();
    out.push_str(MAGIC);
    out.push('\n');
    out.push_str(&format!(
        "pitch {} {} {}\n",
        num(pitch[0]),
        num(pitch[1]),
        num(pitch[2])
    ));
    out.push_str(&format!(
        "brick-size {} {} {}\n",
        num(params.brick_size[0]),
        num(params.brick_size[1]),
        num(params.brick_size[2])
    ));
    out.push_str(&format!("resolution {}\n", num(params.resolution)));
    out.push_str(&format!("brick-layers {}\n", num(params.brick_layers)));
    out.push_str(&format!(
        "rotation {} {} {}\n",
        num(params.rotation[0]),
        num(params.rotation[1]),
        num(params.rotation[2])
    ));
    out.push_str("colour-rule nearest-corner\n");
    out.push_str(&format!(
        "occupancy even-odd-ray closed={} open-edges={} degenerate-triangles={} candidates={}\n",
        conversion.report.open_edges == 0,
        conversion.report.open_edges,
        conversion.report.degenerate_triangles,
        conversion.report.candidates_tested,
    ));
    out.push_str(&format!("count {}\n", conversion.placements.len()));
    for p in &conversion.placements {
        out.push_str(&format!(
            "{} {} {} {} {} {} {} {}\n",
            p.cell[0],
            p.cell[1],
            p.cell[2],
            num(p.position[0]),
            num(p.position[1]),
            num(p.position[2]),
            num(p.uv[0]),
            num(p.uv[1]),
        ));
    }
    out
}

/// A placement-file parse failure, named, with its line number.
#[derive(Debug, Clone, PartialEq)]
pub enum FormatError {
    /// Line 1 is not the format magic.
    BadMagic,
    /// A required header line is missing or malformed.
    BadHeader {
        /// 1-based line number.
        line: usize,
    },
    /// A placement line is malformed.
    BadPlacement {
        /// 1-based line number.
        line: usize,
    },
    /// The `count` header disagrees with the placement lines present.
    CountMismatch {
        /// Count declared in the header.
        declared: usize,
        /// Placement lines actually present.
        found: usize,
    },
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FormatError::BadMagic => write!(f, "not a {MAGIC} file"),
            FormatError::BadHeader { line } => write!(f, "line {line}: malformed header"),
            FormatError::BadPlacement { line } => write!(f, "line {line}: malformed placement"),
            FormatError::CountMismatch { declared, found } => {
                write!(
                    f,
                    "count header declares {declared} placements, file holds {found}"
                )
            }
        }
    }
}

impl std::error::Error for FormatError {}

/// Parse a placement file back into its header facts and placements.
/// Values come back at the file's six-decimal precision.
pub fn read_placements(text: &str) -> Result<(Params, Vec<Placement>), FormatError> {
    let mut lines = text.lines().enumerate();
    match lines.next() {
        Some((_, MAGIC)) => {}
        _ => return Err(FormatError::BadMagic),
    }
    let mut params = Params::default();
    let mut declared: Option<usize> = None;
    let mut placements: Vec<Placement> = Vec::new();
    for (idx, line) in lines {
        let line_no = idx + 1;
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.is_empty() {
            continue;
        }
        match fields[0] {
            "pitch" | "occupancy" | "colour-rule" => {
                // Informational headers; the values are derivable
                // from (or checked against) the rest of the file.
                if fields.len() < 2 {
                    return Err(FormatError::BadHeader { line: line_no });
                }
            }
            "brick-size" => {
                if fields.len() != 4 {
                    return Err(FormatError::BadHeader { line: line_no });
                }
                for axis in 0..3 {
                    params.brick_size[axis] = parse_num(fields[1 + axis])
                        .ok_or(FormatError::BadHeader { line: line_no })?;
                }
            }
            "resolution" => {
                if fields.len() != 2 {
                    return Err(FormatError::BadHeader { line: line_no });
                }
                params.resolution =
                    parse_num(fields[1]).ok_or(FormatError::BadHeader { line: line_no })?;
            }
            "brick-layers" => {
                if fields.len() != 2 {
                    return Err(FormatError::BadHeader { line: line_no });
                }
                params.brick_layers =
                    parse_num(fields[1]).ok_or(FormatError::BadHeader { line: line_no })?;
            }
            "rotation" => {
                if fields.len() != 4 {
                    return Err(FormatError::BadHeader { line: line_no });
                }
                for axis in 0..3 {
                    params.rotation[axis] = parse_num(fields[1 + axis])
                        .ok_or(FormatError::BadHeader { line: line_no })?;
                }
            }
            "count" => {
                if fields.len() != 2 {
                    return Err(FormatError::BadHeader { line: line_no });
                }
                declared = Some(
                    fields[1]
                        .parse()
                        .map_err(|_| FormatError::BadHeader { line: line_no })?,
                );
            }
            _ => {
                if fields.len() != 8 {
                    return Err(FormatError::BadPlacement { line: line_no });
                }
                let cell = [
                    parse_int(fields[0]).ok_or(FormatError::BadPlacement { line: line_no })?,
                    parse_int(fields[1]).ok_or(FormatError::BadPlacement { line: line_no })?,
                    parse_int(fields[2]).ok_or(FormatError::BadPlacement { line: line_no })?,
                ];
                let position = [
                    parse_num(fields[3]).ok_or(FormatError::BadPlacement { line: line_no })?,
                    parse_num(fields[4]).ok_or(FormatError::BadPlacement { line: line_no })?,
                    parse_num(fields[5]).ok_or(FormatError::BadPlacement { line: line_no })?,
                ];
                let uv = [
                    parse_num(fields[6]).ok_or(FormatError::BadPlacement { line: line_no })?,
                    parse_num(fields[7]).ok_or(FormatError::BadPlacement { line: line_no })?,
                ];
                placements.push(Placement { cell, position, uv });
            }
        }
    }
    if let Some(declared) = declared
        && declared != placements.len()
    {
        return Err(FormatError::CountMismatch {
            declared,
            found: placements.len(),
        });
    }
    Ok((params, placements))
}

fn parse_num(text: &str) -> Option<f64> {
    let v: f64 = text.parse().ok()?;
    v.is_finite().then_some(v)
}

fn parse_int(text: &str) -> Option<i32> {
    text.parse().ok()
}
