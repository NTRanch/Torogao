//! The dialect-neutral intermediate representation (IR): one
//! decoded camera track, exactly as the source export states it.
//! Dialects decode into this; the clip emitter consumes only this.
//! Nothing in here knows about Voodoo, Blender, or COLMAP syntax.

/// A rigid transform as stated by an export's scene helper:
/// translation, XYZ euler rotation (radians), scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HelperTransform {
    pub location: [f64; 3],
    pub rotation_euler: [f64; 3],
    pub scale: [f64; 3],
}

/// Camera-data values an export sets once, before the per-frame
/// section. `lens` here is the static default; per-frame lens
/// values live on the frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraStatics {
    pub lens: f64,
    pub shift_x: f64,
    pub shift_y: f64,
    pub clip_start: f64,
    pub clip_end: f64,
}

/// One frame of the track: the frame number, the focal length in
/// millimetres as written, and the camera world matrix exactly as
/// written — four rows of four, in the exporter's own layout
/// (for Voodoo: row-vector convention, translation in row 4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSample {
    pub frame: i64,
    pub lens: f64,
    pub matrix_rows: [[f64; 4]; 4],
}

/// The feature-point cloud, decoded and censused but never
/// embedded in a motion clip (motion-clip/2 has no mesh payload;
/// the scope decision is named in the adapter record).
#[derive(Debug, Clone, PartialEq)]
pub struct CloudData {
    /// Vertices in source order, when the cloud section matched a
    /// shape the dialect knows how to read.
    pub vertices: Vec<[f64; 3]>,
    /// True when the export carries a cloud object/section at all.
    pub present: bool,
    /// True when the vertices were actually extracted.
    pub parsed: bool,
    /// Byte span of the cloud section in the source, when located.
    pub span: Option<(usize, usize)>,
    /// SHA-256 (lowercase hex) of the canonical vertex list:
    /// each vertex as three d-json floats joined by commas, one
    /// vertex per line. Empty string when not parsed.
    pub sha256: String,
}

/// One decoded camera track.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraTrack {
    /// Clip name source: the export's file stem (sanitised by the
    /// emitter to the format's 128-byte name limit).
    pub name: String,
    /// The dialect that decoded this track (provenance).
    pub dialect: &'static str,
    /// Exporter header facts, when the dialect carries them
    /// (e.g. the Voodoo creation-date line). Provenance only.
    pub header_notes: Vec<String>,
    /// The scene helper transform, when the export defines one.
    pub helper: Option<HelperTransform>,
    /// Static camera-data values from the prologue.
    pub statics: CameraStatics,
    /// Per-frame samples, strictly increasing by frame number,
    /// contiguous (the decoder refuses gaps).
    pub frames: Vec<FrameSample>,
    /// The feature-point cloud census.
    pub cloud: CloudData,
}
