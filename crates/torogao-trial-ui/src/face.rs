//! Reader for the `torogao-facecurves/1` dialect: per-frame
//! scalar blendshape curves at the document's own `fps`.
//! Channels join the viewer's slider list by name; during
//! playback a channel whose name matches a morph target (or a
//! clip parameter) drives it, and an unmatched name is listed
//! as unrouted — never silently dropped.

#![forbid(unsafe_code)]

use serde::Deserialize;

use crate::TrialError;

/// The one format string this reader accepts.
pub const FACECURVES_FORMAT: &str = "torogao-facecurves/1";

/// Maximum channels in one facecurves document.
pub const FACE_CHANNELS_MAX: usize = 1024;
/// Maximum frames in one facecurves document.
pub const FACE_FRAMES_MAX: usize = 1_000_000;

/// One facecurves channel: a name and one scalar per frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceChannel {
    /// Channel name (an ARKit-style blendshape name).
    pub name: String,
    /// Channel kind string, verbatim (`blendshape`).
    pub kind: String,
    /// Per-frame scalar values.
    pub values: Vec<f32>,
}

impl FaceChannel {
    /// The channel's value at a viewer frame: the viewer
    /// frame is resampled at the document's own `fps` against
    /// the clip's rate by the caller, who passes the document
    /// frame index. Out-of-range indices clamp to the ends.
    #[must_use]
    pub fn value_at(&self, frame: usize) -> f32 {
        if self.values.is_empty() {
            return 0.0;
        }
        self.values[frame.min(self.values.len() - 1)]
    }

    /// `[min, max]` over the channel's values.
    #[must_use]
    pub fn value_range(&self) -> (f32, f32) {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for v in &self.values {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
        (lo, hi)
    }
}

/// A parsed `torogao-facecurves/1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceCurves {
    /// The document's `format` string, verbatim.
    pub format: String,
    /// Frames per second of the per-frame values.
    pub fps: u32,
    /// Declared frame count.
    pub frame_count: usize,
    /// Channels in file order.
    pub channels: Vec<FaceChannel>,
}

impl FaceCurves {
    /// True when `format` is exactly the /1 dialect string.
    #[must_use]
    pub fn format_ok(&self) -> bool {
        self.format == FACECURVES_FORMAT
    }
}

#[derive(Deserialize)]
struct FaceDoc {
    format: String,
    fps: u32,
    frame_count: usize,
    channels: Vec<FaceChannelDoc>,
}

#[derive(Deserialize)]
struct FaceChannelDoc {
    name: String,
    kind: String,
    values: Vec<f32>,
}

/// Parse a facecurves/1 document from bytes.
///
/// # Errors
/// Typed [`TrialError::Document`] on malformed JSON, a zero
/// `fps`, or counts beyond the module bounds.
pub fn parse_facecurves(bytes: &[u8]) -> Result<FaceCurves, TrialError> {
    if bytes.len() > crate::clip2::CLIP_BYTES_MAX {
        return Err(TrialError::Document(
            "facecurves document exceeds the byte bound".to_string(),
        ));
    }
    let doc: FaceDoc = serde_json::from_slice(bytes)
        .map_err(|e| TrialError::Document(format!("facecurves JSON: {e}")))?;
    if doc.fps == 0 {
        return Err(TrialError::Document("facecurves fps is zero".to_string()));
    }
    if doc.channels.len() > FACE_CHANNELS_MAX || doc.frame_count > FACE_FRAMES_MAX {
        return Err(TrialError::Document(
            "facecurves counts exceed the module bounds".to_string(),
        ));
    }
    Ok(FaceCurves {
        format: doc.format,
        fps: doc.fps,
        frame_count: doc.frame_count,
        channels: doc
            .channels
            .into_iter()
            .map(|c| FaceChannel {
                name: c.name,
                kind: c.kind,
                values: c.values,
            })
            .collect(),
    })
}

/// Map a viewer frame (at the clip's rate) to a facecurves
/// frame index (at the facecurves document's own `fps`).
#[must_use]
pub fn face_frame_for(viewer_frame: i64, clip_rate: crate::clip2::Rate, face_fps: u32) -> usize {
    if viewer_frame <= 0 || clip_rate.num == 0 {
        return 0;
    }
    let t_seconds = viewer_frame as f64 / clip_rate.fps();
    let idx = (t_seconds * f64::from(face_fps)).floor();
    if idx <= 0.0 {
        0
    } else if idx >= usize::MAX as f64 {
        usize::MAX
    } else {
        idx as usize
    }
}
