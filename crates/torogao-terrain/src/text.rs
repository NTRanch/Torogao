//! The `torogao-terrain/1` text format: hand-authorable, strict,
//! canonical.
//!
//! ```text
//! torogao-terrain/1
//! vertex_spacing_m 1
//! region_size 64
//! region 0 0
//! heights
//! <region_size rows, region_size decimal heights each>
//! control
//! <region_size rows, region_size 8-digit hex words each>
//! end
//! ```
//!
//! Regions appear in canonical (sorted) location order. Heights
//! are written with the shortest decimal that round-trips to the
//! same `f32`, so a serialize/parse round trip is byte-stable.
//! Parsing is all-or-nothing: any defect is a named
//! [`TerrainError::Parse`] with its 1-based line number, and no
//! partial terrain is produced.

use crate::data::{Region, RegionLoc, Terrain};
use crate::error::{ParseErrorKind, TerrainError};
use crate::{TERRAIN_FORMAT_VERSION, TEXT_BYTES_MAX};

fn parse_err(line: usize, kind: ParseErrorKind) -> TerrainError {
    TerrainError::Parse { line, kind }
}

/// Serialize a terrain in canonical order.
pub fn to_text(terrain: &Terrain) -> String {
    let mut out = String::new();
    out.push_str(&format!("torogao-terrain/{TERRAIN_FORMAT_VERSION}\n"));
    out.push_str(&format!(
        "vertex_spacing_m {}\n",
        terrain.vertex_spacing_m()
    ));
    out.push_str(&format!("region_size {}\n", terrain.region_size()));
    let size = terrain.region_size() as usize;
    for (loc, region) in terrain.regions() {
        out.push_str(&format!("region {} {}\n", loc.x, loc.z));
        out.push_str("heights\n");
        for z in 0..size {
            let mut row = String::new();
            for x in 0..size {
                if x > 0 {
                    row.push(' ');
                }
                row.push_str(&format!("{}", region.height(x, z)));
            }
            out.push_str(&row);
            out.push('\n');
        }
        out.push_str("control\n");
        for z in 0..size {
            let mut row = String::new();
            for x in 0..size {
                if x > 0 {
                    row.push(' ');
                }
                row.push_str(&format!("{:08x}", region.control_word(x, z)));
            }
            out.push_str(&row);
            out.push('\n');
        }
        out.push_str("end\n");
    }
    out
}

struct Lines<'a> {
    lines: std::str::Lines<'a>,
    next_line: usize,
}

impl<'a> Lines<'a> {
    fn take(&mut self) -> Option<(usize, &'a str)> {
        let line = self.lines.next()?;
        let number = self.next_line;
        self.next_line += 1;
        Some((number, line))
    }

    fn expect(&mut self, exact: &str) -> Result<usize, TerrainError> {
        match self.take() {
            Some((number, line)) if line == exact => Ok(number),
            Some((number, _)) => Err(parse_err(number, ParseErrorKind::BadHeader)),
            None => Err(parse_err(self.next_line, ParseErrorKind::UnexpectedEof)),
        }
    }
}

fn parse_header_value<T: std::str::FromStr>(
    lines: &mut Lines<'_>,
    key: &str,
) -> Result<(usize, T), TerrainError> {
    let (number, line) = lines
        .take()
        .ok_or_else(|| parse_err(lines.next_line, ParseErrorKind::UnexpectedEof))?;
    let mut parts = line.split(' ');
    if parts.next() != Some(key) {
        return Err(parse_err(number, ParseErrorKind::BadHeader));
    }
    let raw = parts
        .next()
        .ok_or_else(|| parse_err(number, ParseErrorKind::BadHeader))?;
    if parts.next().is_some() {
        return Err(parse_err(number, ParseErrorKind::BadHeader));
    }
    raw.parse::<T>()
        .map(|value| (number, value))
        .map_err(|_| parse_err(number, ParseErrorKind::BadNumber))
}

fn parse_height_row(
    line: &str,
    number: usize,
    size: usize,
    out: &mut Vec<f32>,
) -> Result<(), TerrainError> {
    let mut count = 0usize;
    for token in line.split(' ') {
        let value: f32 = token
            .parse()
            .map_err(|_| parse_err(number, ParseErrorKind::BadNumber))?;
        if !value.is_finite() {
            return Err(parse_err(number, ParseErrorKind::NonFiniteHeight));
        }
        out.push(value);
        count += 1;
    }
    if count != size {
        return Err(parse_err(number, ParseErrorKind::BadRowWidth));
    }
    Ok(())
}

fn parse_control_row(
    line: &str,
    number: usize,
    size: usize,
    out: &mut Vec<u32>,
) -> Result<(), TerrainError> {
    let mut count = 0usize;
    for token in line.split(' ') {
        if token.len() != 8 {
            return Err(parse_err(number, ParseErrorKind::BadNumber));
        }
        let value = u32::from_str_radix(token, 16)
            .map_err(|_| parse_err(number, ParseErrorKind::BadNumber))?;
        out.push(value);
        count += 1;
    }
    if count != size {
        return Err(parse_err(number, ParseErrorKind::BadRowWidth));
    }
    Ok(())
}

/// Parse a `torogao-terrain/1` document.
///
/// # Errors
/// [`TerrainError::TextTooLarge`] over the byte limit; the first
/// [`TerrainError::Parse`] defect found; or the [`Terrain`]
/// constructor's own validation errors (bad spacing/size,
/// duplicate regions, sample counts) for values that parse but
/// are out of domain.
pub fn from_text(document: &str) -> Result<Terrain, TerrainError> {
    if document.len() > TEXT_BYTES_MAX {
        return Err(TerrainError::TextTooLarge {
            bytes: document.len(),
            max: TEXT_BYTES_MAX,
        });
    }
    let mut lines = Lines {
        lines: document.lines(),
        next_line: 1,
    };
    let magic = format!("torogao-terrain/{TERRAIN_FORMAT_VERSION}");
    match lines.take() {
        Some((_, line)) if line == magic => {}
        Some((number, _)) => return Err(parse_err(number, ParseErrorKind::BadMagic)),
        None => return Err(parse_err(1, ParseErrorKind::UnexpectedEof)),
    }
    let (_, spacing) = parse_header_value::<f32>(&mut lines, "vertex_spacing_m")?;
    let (_, region_size) = parse_header_value::<u32>(&mut lines, "region_size")?;
    let mut terrain = Terrain::new(spacing, region_size)?;
    let size = region_size as usize;

    let mut previous: Option<RegionLoc> = None;
    while let Some((number, line)) = lines.take() {
        let mut parts = line.split(' ');
        if parts.next() != Some("region") {
            return Err(parse_err(number, ParseErrorKind::TrailingData));
        }
        let loc = parse_region_loc(&mut parts, number)?;
        if previous.is_some_and(|prev| loc <= prev) {
            return Err(parse_err(number, ParseErrorKind::BadRegionHeader));
        }
        previous = Some(loc);
        let region = parse_region_body(&mut lines, region_size, size)?;
        terrain.add_region(loc, region)?;
    }
    Ok(terrain)
}

fn parse_region_loc(
    parts: &mut std::str::Split<'_, char>,
    number: usize,
) -> Result<RegionLoc, TerrainError> {
    let bad = || parse_err(number, ParseErrorKind::BadRegionHeader);
    let x: i32 = parts.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
    let z: i32 = parts.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
    if parts.next().is_some() {
        return Err(bad());
    }
    Ok(RegionLoc { x, z })
}

fn parse_region_body(
    lines: &mut Lines<'_>,
    region_size: u32,
    size: usize,
) -> Result<Region, TerrainError> {
    lines.expect("heights")?;
    let mut heights = Vec::with_capacity(size * size);
    for _ in 0..size {
        let (number, line) = lines
            .take()
            .ok_or_else(|| parse_err(lines.next_line, ParseErrorKind::UnexpectedEof))?;
        parse_height_row(line, number, size, &mut heights)?;
    }
    lines.expect("control")?;
    let mut control = Vec::with_capacity(size * size);
    for _ in 0..size {
        let (number, line) = lines
            .take()
            .ok_or_else(|| parse_err(lines.next_line, ParseErrorKind::UnexpectedEof))?;
        parse_control_row(line, number, size, &mut control)?;
    }
    lines.expect("end")?;
    Region::new(region_size, heights, control)
}

#[cfg(test)]
mod tests {
    use super::{from_text, to_text};
    use crate::data::{Region, RegionLoc, Terrain};
    use crate::error::ParseErrorKind;

    fn sample_terrain() -> Terrain {
        let size = 64u32;
        let count = (size * size) as usize;
        let heights: Vec<f32> = (0..count).map(|i| (i % 13) as f32 * 0.5 - 3.0).collect();
        let control: Vec<u32> = (0..count).map(|i| (i as u32) << 3).collect();
        let region = Region::new(size, heights, control).expect("valid region");
        let mut terrain = Terrain::new(1.5, size).expect("valid terrain");
        terrain
            .add_region(RegionLoc { x: -1, z: 2 }, region)
            .expect("region fits");
        terrain
    }

    #[test]
    fn text_round_trip_is_byte_stable() {
        let terrain = sample_terrain();
        let document = to_text(&terrain);
        let parsed = from_text(&document).expect("the document parses");
        assert_eq!(parsed, terrain);
        assert_eq!(to_text(&parsed), document);
    }

    #[test]
    fn malformed_documents_are_refused_with_named_kinds() {
        let document = to_text(&sample_terrain());
        let bad_magic = document.replacen("torogao-terrain/1", "torogao-terrain/2", 1);
        assert!(matches!(
            from_text(&bad_magic),
            Err(crate::error::TerrainError::Parse {
                kind: ParseErrorKind::BadMagic,
                ..
            })
        ));
        let truncated = document[..document.len() / 2].to_string();
        assert!(from_text(&truncated).is_err());
        let nan = document.replacen("0.5", "NaN", 1);
        assert!(matches!(
            from_text(&nan),
            Err(crate::error::TerrainError::Parse {
                kind: ParseErrorKind::NonFiniteHeight,
                ..
            })
        ));
    }
}
