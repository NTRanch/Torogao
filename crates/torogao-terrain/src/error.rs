//! Typed failures for every input-facing operation in the crate.
//!
//! Invalid data, configuration, or documents produce one of these;
//! internal invariants are enforced with assertions instead. No
//! variant carries unbounded context: positions are grid indices,
//! lines are document line numbers.

use core::fmt;

use crate::data::RegionLoc;

/// A terrain operation failure.
#[derive(Debug, Clone, PartialEq)]
pub enum TerrainError {
    /// Region size is not one of [`crate::REGION_SIZES`].
    InvalidRegionSize {
        /// The rejected size.
        given: u32,
    },
    /// Vertex spacing is non-finite or outside the named bounds.
    InvalidVertexSpacing {
        /// The rejected spacing in metres.
        given: f32,
    },
    /// A region's sample vectors do not match the declared size.
    RegionSampleCount {
        /// Expected samples per map (`region_size * region_size`).
        expected: usize,
        /// Samples actually supplied.
        given: usize,
    },
    /// A height sample is NaN or infinite.
    NonFiniteHeight {
        /// Flat sample index within the region.
        index: usize,
    },
    /// The terrain already holds the region-count limit.
    TooManyRegions {
        /// The limit that would be exceeded.
        max: usize,
    },
    /// A region already exists at this location.
    DuplicateRegion {
        /// The conflicting location.
        loc: RegionLoc,
    },
    /// No region exists at this location.
    MissingRegion {
        /// The requested location.
        loc: RegionLoc,
    },
    /// A region's size differs from the terrain's region size.
    RegionSizeMismatch {
        /// The terrain's region size.
        expected: u32,
        /// The region's own size.
        given: u32,
    },
    /// LOD level above [`crate::LOD_MAX`].
    InvalidLod {
        /// The rejected level.
        given: u32,
        /// The maximum level.
        max: u32,
    },
    /// Skirt depth non-finite or outside the named bounds.
    InvalidSkirtDepth {
        /// The rejected depth in metres.
        given: f32,
    },
    /// A control-word field is out of its bit-field range.
    InvalidControlField {
        /// Field name (stable, for diagnostics).
        field: &'static str,
        /// The rejected value.
        given: u32,
        /// The field's maximum value.
        max: u32,
    },
    /// Scatter parameters are inconsistent or out of bounds.
    InvalidScatterParams {
        /// What is wrong (stable, for diagnostics).
        reason: &'static str,
    },
    /// A scatter call would emit more than the instance limit.
    TooManyInstances {
        /// The limit that would be exceeded.
        max: usize,
    },
    /// A text document exceeds the byte limit.
    TextTooLarge {
        /// Document length in bytes.
        bytes: usize,
        /// The limit.
        max: usize,
    },
    /// A text document is malformed; `line` is 1-based.
    Parse {
        /// 1-based line number of the defect.
        line: usize,
        /// The defect kind.
        kind: ParseErrorKind,
    },
}

/// The defect kinds [`TerrainError::Parse`] distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseErrorKind {
    /// First line is not the format magic.
    BadMagic,
    /// A header line is missing, unknown, or out of order.
    BadHeader,
    /// A `region` line is malformed or out of canonical order.
    BadRegionHeader,
    /// A data row has the wrong number of values.
    BadRowWidth,
    /// A value does not parse as its type.
    BadNumber,
    /// A height value parses but is not finite.
    NonFiniteHeight,
    /// The document ends before the current block completes.
    UnexpectedEof,
    /// Content follows the final region block.
    TrailingData,
}

impl fmt::Display for TerrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TerrainError::InvalidRegionSize { given } => {
                write!(
                    f,
                    "invalid region size {given}; must be one of 64, 128, 256, 512, 1024"
                )
            }
            TerrainError::InvalidVertexSpacing { given } => {
                write!(
                    f,
                    "invalid vertex spacing {given} m; must be finite within bounds"
                )
            }
            TerrainError::RegionSampleCount { expected, given } => {
                write!(f, "region sample count {given}; expected {expected}")
            }
            TerrainError::NonFiniteHeight { index } => {
                write!(f, "height sample at index {index} is not finite")
            }
            TerrainError::TooManyRegions { max } => {
                write!(f, "region count would exceed the limit of {max}")
            }
            TerrainError::DuplicateRegion { loc } => {
                write!(f, "a region already exists at ({}, {})", loc.x, loc.z)
            }
            TerrainError::MissingRegion { loc } => {
                write!(f, "no region at ({}, {})", loc.x, loc.z)
            }
            TerrainError::RegionSizeMismatch { expected, given } => {
                write!(
                    f,
                    "region size {given} does not match terrain region size {expected}"
                )
            }
            TerrainError::InvalidLod { given, max } => {
                write!(f, "invalid LOD level {given}; maximum is {max}")
            }
            TerrainError::InvalidSkirtDepth { given } => {
                write!(
                    f,
                    "invalid skirt depth {given} m; must be finite within bounds"
                )
            }
            TerrainError::InvalidControlField { field, given, max } => {
                write!(
                    f,
                    "control field {field} value {given} exceeds maximum {max}"
                )
            }
            TerrainError::InvalidScatterParams { reason } => {
                write!(f, "invalid scatter parameters: {reason}")
            }
            TerrainError::TooManyInstances { max } => {
                write!(f, "instance count would exceed the limit of {max}")
            }
            TerrainError::TextTooLarge { bytes, max } => {
                write!(
                    f,
                    "text document of {bytes} bytes exceeds the limit of {max}"
                )
            }
            TerrainError::Parse { line, kind } => {
                write!(f, "parse error at line {line}: {kind:?}")
            }
        }
    }
}

impl std::error::Error for TerrainError {}
