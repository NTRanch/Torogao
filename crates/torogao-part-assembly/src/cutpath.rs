//! Declarative vector paths for part cutting: the path
//! string of `part-cut-spec/1`, its parser, and its
//! rasteriser.
//!
//! The grammar is the SVG path subset the cutting surface
//! needs, absolute commands only: `M` (move), `L` (line),
//! `Q` (quadratic Bézier), `C` (cubic Bézier), `Z` (close).
//! Coordinates are canvas pixels, origin top-left, x right,
//! y down — the same frame the source image lives in. A path
//! is data a human edits in the spec document; there is no
//! other representation of a cut boundary anywhere in the
//! pipeline.
//!
//! Fill law: the nonzero winding rule, sampled at pixel
//! centres, no anti-aliasing — a mask is binary, so a cut is
//! a partition, never a blend. Subpaths are filled as if
//! closed, whether or not they end in `Z` (the SVG fill
//! law). Curves are flattened by bounded subdivision before
//! rasterising; the flattening tolerance is a named
//! constant, so the mask a spec produces is a deterministic
//! function of the spec text.

use crate::common::{AssemblyError, Result};
use crate::raster::Mask;

/// Most coordinate pairs one path string may carry.
pub const MAX_PATH_POINTS: usize = 4096;

/// Most flattened segments one path may rasterise to.
pub const MAX_PATH_SEGMENTS: usize = 16384;

/// Largest absolute coordinate a path may name, in pixels.
/// Canvas coordinates live near the canvas; the bound keeps
/// a hand-edit typo from flattening a curve across a
/// million-pixel span.
pub const MAX_PATH_COORD_PX: f64 = 1_000_000.0;

/// Curve flattening tolerance, in pixels: a subdivided
/// segment is flat enough when its control points sit
/// within this distance of its chord.
pub const FLATTEN_TOLERANCE_PX: f64 = 0.25;

/// Deepest curve subdivision recursion.
pub const FLATTEN_DEPTH_MAX: u32 = 20;

/// One flattened subpath: a polyline, filled as if closed.
#[derive(Debug, Clone, PartialEq)]
pub struct Subpath {
    /// Polyline vertices in canvas coordinates, in order.
    /// The closing edge from the last vertex back to the
    /// first is implied by the fill law.
    pub points: Vec<(f64, f64)>,
}

/// A parsed path: its flattened subpaths.
#[derive(Debug, Clone, PartialEq)]
pub struct CutPath {
    /// Flattened subpaths, in document order.
    pub subpaths: Vec<Subpath>,
}

enum Token {
    Command(char),
    Number(f64),
}

fn tokenize(text: &str) -> Result<Vec<Token>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_whitespace() || ch == ',' {
            index += 1;
        } else if ch.is_ascii_alphabetic() {
            tokens.push(Token::Command(ch));
            index += 1;
        } else if ch.is_ascii_digit() || ch == '+' || ch == '-' || ch == '.' {
            let start = index;
            if ch == '+' || ch == '-' {
                index += 1;
            }
            while index < chars.len() && (chars[index].is_ascii_digit() || chars[index] == '.') {
                index += 1;
            }
            if index < chars.len() && (chars[index] == 'e' || chars[index] == 'E') {
                let mut probe = index + 1;
                if probe < chars.len() && (chars[probe] == '+' || chars[probe] == '-') {
                    probe += 1;
                }
                if probe < chars.len() && chars[probe].is_ascii_digit() {
                    index = probe;
                    while index < chars.len() && chars[index].is_ascii_digit() {
                        index += 1;
                    }
                }
            }
            let literal: String = chars[start..index].iter().collect();
            let value: f64 = literal.parse().map_err(|_| {
                AssemblyError::new("PATH_PARSE", format!("bad number {literal:?} in path"))
            })?;
            if !value.is_finite() || value.abs() > MAX_PATH_COORD_PX {
                return Err(AssemblyError::new(
                    "PATH_COORD_RANGE",
                    format!("coordinate {literal} is not finite or exceeds {MAX_PATH_COORD_PX} px"),
                ));
            }
            tokens.push(Token::Number(value));
        } else {
            return Err(AssemblyError::new(
                "PATH_PARSE",
                format!("unexpected character {ch:?} in path"),
            ));
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    index: usize,
    points_seen: usize,
    segments: usize,
}

impl Parser {
    fn next_command(&mut self) -> Option<char> {
        match self.tokens.get(self.index) {
            Some(Token::Command(command)) => {
                let command = *command;
                self.index += 1;
                Some(command)
            }
            _ => None,
        }
    }

    fn peek_is_number(&self) -> bool {
        matches!(self.tokens.get(self.index), Some(Token::Number(_)))
    }

    fn number(&mut self) -> Result<f64> {
        match self.tokens.get(self.index) {
            Some(Token::Number(value)) => {
                let value = *value;
                self.index += 1;
                Ok(value)
            }
            _ => Err(AssemblyError::new(
                "PATH_PARSE",
                "expected a number in path".to_string(),
            )),
        }
    }

    fn point(&mut self) -> Result<(f64, f64)> {
        let x = self.number()?;
        let y = self.number()?;
        self.points_seen += 1;
        if self.points_seen > MAX_PATH_POINTS {
            return Err(AssemblyError::new(
                "PATH_TOO_COMPLEX",
                format!("path carries more than {MAX_PATH_POINTS} coordinate pairs"),
            ));
        }
        Ok((x, y))
    }

    fn count_segment(&mut self) -> Result<()> {
        self.segments += 1;
        if self.segments > MAX_PATH_SEGMENTS {
            return Err(AssemblyError::new(
                "PATH_TOO_COMPLEX",
                format!("path flattens past {MAX_PATH_SEGMENTS} segments"),
            ));
        }
        Ok(())
    }
}

/// Parse a path string into flattened subpaths. Refuses by
/// name: `PATH_PARSE` (malformed), `PATH_UNSUPPORTED` (a
/// command outside the absolute M/L/Q/C/Z subset — relative
/// commands and arcs among them), `PATH_COORD_RANGE`,
/// `PATH_TOO_COMPLEX`, `PATH_EMPTY`.
pub fn parse_path(text: &str) -> Result<CutPath> {
    let tokens = tokenize(text)?;
    if tokens.is_empty() {
        return Err(AssemblyError::new(
            "PATH_EMPTY",
            "path string is empty".to_string(),
        ));
    }
    let mut parser = Parser {
        tokens,
        index: 0,
        points_seen: 0,
        segments: 0,
    };
    let mut subpaths: Vec<Subpath> = Vec::new();
    let mut current: Vec<(f64, f64)> = Vec::new();
    let mut pen: Option<(f64, f64)> = None;
    let mut command: Option<char> = None;
    while parser.index < parser.tokens.len() {
        if let Some(next) = parser.next_command() {
            command = Some(next);
            if next == 'Z' {
                if current.len() >= 2 {
                    subpaths.push(Subpath {
                        points: std::mem::take(&mut current),
                    });
                } else {
                    current.clear();
                }
                pen = None;
                command = None;
                continue;
            }
            if !matches!(next, 'M' | 'L' | 'Q' | 'C') {
                return Err(AssemblyError::new(
                    "PATH_UNSUPPORTED",
                    format!(
                        "command {next:?} is outside the absolute M/L/Q/C/Z subset \
                         (relative commands, arcs, and smooth shorthands are not part \
                         of the cut format)"
                    ),
                ));
            }
            if next == 'M' {
                if current.len() >= 2 {
                    subpaths.push(Subpath {
                        points: std::mem::take(&mut current),
                    });
                } else {
                    current.clear();
                }
                let start = parser.point()?;
                current.push(start);
                pen = Some(start);
                // Coordinate pairs after the first are
                // implicit lines (the SVG law).
                command = Some('L');
                continue;
            }
        }
        let active = command.ok_or_else(|| {
            AssemblyError::new("PATH_PARSE", "path data before any command".to_string())
        })?;
        let from = pen.ok_or_else(|| {
            AssemblyError::new("PATH_PARSE", "path segment before any move".to_string())
        })?;
        match active {
            'L' => {
                let to = parser.point()?;
                current.push(to);
                parser.count_segment()?;
                pen = Some(to);
            }
            'Q' => {
                let control = parser.point()?;
                let to = parser.point()?;
                flatten_quadratic(&mut parser, &mut current, from, control, to, 0)?;
                pen = Some(to);
            }
            'C' => {
                let control1 = parser.point()?;
                let control2 = parser.point()?;
                let to = parser.point()?;
                flatten_cubic(&mut parser, &mut current, from, control1, control2, to, 0)?;
                pen = Some(to);
            }
            _ => {
                return Err(AssemblyError::new(
                    "PATH_PARSE",
                    format!("command {active:?} cannot take arguments here"),
                ));
            }
        }
        if !parser.peek_is_number() {
            command = None;
        }
    }
    if current.len() >= 2 {
        subpaths.push(Subpath { points: current });
    }
    if subpaths.is_empty() {
        return Err(AssemblyError::new(
            "PATH_EMPTY",
            "path declares no subpath of two or more points".to_string(),
        ));
    }
    Ok(CutPath { subpaths })
}

fn midpoint(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

fn point_line_distance(point: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let length = (dx * dx + dy * dy).sqrt();
    if length == 0.0 {
        return ((point.0 - a.0).powi(2) + (point.1 - a.1).powi(2)).sqrt();
    }
    ((point.0 - a.0) * dy - (point.1 - a.1) * dx).abs() / length
}

fn flatten_quadratic(
    parser: &mut Parser,
    out: &mut Vec<(f64, f64)>,
    from: (f64, f64),
    control: (f64, f64),
    to: (f64, f64),
    depth: u32,
) -> Result<()> {
    if depth >= FLATTEN_DEPTH_MAX || point_line_distance(control, from, to) <= FLATTEN_TOLERANCE_PX
    {
        out.push(to);
        parser.count_segment()?;
        return Ok(());
    }
    let mid1 = midpoint(from, control);
    let mid2 = midpoint(control, to);
    let centre = midpoint(mid1, mid2);
    flatten_quadratic(parser, out, from, mid1, centre, depth + 1)?;
    flatten_quadratic(parser, out, centre, mid2, to, depth + 1)
}

fn flatten_cubic(
    parser: &mut Parser,
    out: &mut Vec<(f64, f64)>,
    from: (f64, f64),
    control1: (f64, f64),
    control2: (f64, f64),
    to: (f64, f64),
    depth: u32,
) -> Result<()> {
    let flat = point_line_distance(control1, from, to) <= FLATTEN_TOLERANCE_PX
        && point_line_distance(control2, from, to) <= FLATTEN_TOLERANCE_PX;
    if depth >= FLATTEN_DEPTH_MAX || flat {
        out.push(to);
        parser.count_segment()?;
        return Ok(());
    }
    let mid1 = midpoint(from, control1);
    let mid2 = midpoint(control1, control2);
    let mid3 = midpoint(control2, to);
    let join1 = midpoint(mid1, mid2);
    let join2 = midpoint(mid2, mid3);
    let centre = midpoint(join1, join2);
    flatten_cubic(parser, out, from, mid1, join1, centre, depth + 1)?;
    flatten_cubic(parser, out, centre, join2, mid3, to, depth + 1)
}

/// Rasterise a parsed path into a canvas mask under the
/// nonzero winding rule, sampled at pixel centres.
pub fn rasterize(path: &CutPath, width: u32, height: u32) -> Mask {
    let mut mask = Mask::new(width, height);
    // Edges: every subpath contributes its polyline edges
    // plus the implied closing edge (the fill law).
    let mut edges: Vec<(f64, f64, f64, f64)> = Vec::new();
    for subpath in &path.subpaths {
        let points = &subpath.points;
        for index in 0..points.len() {
            let a = points[index];
            let b = points[(index + 1) % points.len()];
            if a != b {
                edges.push((a.0, a.1, b.0, b.1));
            }
        }
    }
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for y in 0..height {
        let centre_y = y as f64 + 0.5;
        crossings.clear();
        for &(x1, y1, x2, y2) in &edges {
            let crosses = (y1 <= centre_y && y2 > centre_y) || (y2 <= centre_y && y1 > centre_y);
            if crosses {
                let x_at = x1 + (centre_y - y1) * (x2 - x1) / (y2 - y1);
                let delta = if y2 > y1 { 1 } else { -1 };
                crossings.push((x_at, delta));
            }
        }
        if crossings.is_empty() {
            continue;
        }
        crossings.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        // Between two crossings the winding number is the
        // value after the earlier crossing's delta lands; a
        // span is inside exactly where that value is nonzero.
        let mut winding: i32 = 0;
        let mut span_start: Option<f64> = None;
        for &(x_at, delta) in &crossings {
            let before = winding;
            winding += delta;
            if before == 0 && winding != 0 {
                span_start = Some(x_at);
            }
            if before != 0 && winding == 0 {
                if let Some(start) = span_start.take() {
                    fill_span(&mut mask, y, start, x_at);
                }
            }
        }
    }
    mask
}

fn fill_span(mask: &mut Mask, y: u32, x_start: f64, x_end: f64) {
    let width = mask.width();
    let lo = (x_start - 0.5).ceil() as i64;
    let hi = (x_end - 0.5).ceil() as i64;
    let lo = lo.clamp(0, width as i64);
    let hi = hi.clamp(0, width as i64);
    let mut x = lo;
    while x < hi {
        mask.set(x as u32, y, true);
        x += 1;
    }
}
