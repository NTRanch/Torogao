//! The `surface` residual layer of a `torogao-motion-clip/2`
//! document (sim-to-freeze replay-geometry cure, 2026-12-07;
//! amendment recorded in FORMATS.md).
//!
//! A joint-space freeze reproduces its channels exactly, but
//! a consumer reconstructing surface geometry from the
//! channels alone holds every segment at its rest length:
//! the simulation's within-segment deformation — above all
//! the chord shortening of a segment that bends
//! distributedly — is lost. Measured on the sim-to-freeze
//! trial fixtures (Lanes R3/F2, 2026-12-04/06): the trial
//! garment's markers reconstruct to at most 2.01 mm and the
//! trial hair cards' centre-card markers to at most 57.9 mm,
//! and in both fixtures the loss equals the segments'
//! chord-length change to float precision — the sampler's
//! arc rotations capture chord direction exactly; only the
//! length is lost.
//!
//! The layer carries the loss as data. It names a chain of
//! surface points — one anchor point, then child points,
//! each hanging from a parent point through a segment
//! oriented by a joint's rotation channel — and, for every
//! integer frame of the clip range, one residual vector per
//! point. The reference reconstruction of a point at frame
//! `f` is:
//!
//! - anchor: its `rest_position`;
//! - child: `FK(parent, f) + R_world(joint, f) *
//!   (rest_direction * rest_length)`, where `R_world` is
//!   the joint's world rotation under the clip's evaluated
//!   rotation channels composed along the rig hierarchy (in
//!   the trial chain, ClothTip's world rotation is
//!   ClothMid's channel composed with its own), and the
//!   parent enters through its *reconstructed* position,
//!   never its corrected one — the chain composes exactly
//!   as the sampler's forward model did.
//!
//! Replay is additive: `position(point, f) = FK(point, f) +
//! residual(point, f)`, computed from the frozen document
//! alone. A consumer that needs only the joint track
//! ignores the layer; a document without the section
//! validates, freezes, and evaluates exactly as before it
//! existed. The freeze hash covers the layer like every
//! other section, so a tampered residual refuses at
//! admission with `TG-CLIP-FREEZE-MISMATCH`.
//!
//! The layer is a chain of named points, not a skinning
//! model: it carries the points a producer names (the
//! sim-to-freeze converter names the markers its sampler
//! records), each rigidly reconstructed through one
//! segment. Blended-weight surface reconstruction is a
//! different artefact and is not claimed here.

use serde_json::Value;

use crate::error::{FormatResult, TorogaoError};
use crate::limits::{
    CLIP_NAME_BYTES_MAX, CLIP_SURFACE_COMPONENT_MAGNITUDE_MAX, CLIP_SURFACE_POINTS_MAX,
};

/// One named surface point on the layer's chain. The first
/// point of a layer is the anchor: it carries a
/// `rest_position` and no joint, parent, or segment data.
/// Every later point is a child: it names a `parent` (an
/// earlier point), the `joint` whose rotation channel
/// orients its segment, and the segment's `rest_direction`
/// and `rest_length`. `vertex` is provenance — the source
/// mesh vertex the point was sampled from, where the
/// producer knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfacePoint {
    /// The point's name, unique in the layer.
    pub name: String,
    /// Source mesh vertex index (provenance only).
    pub vertex: Option<u64>,
    /// The joint whose rotation channel orients this
    /// point's segment (children only).
    pub joint: Option<String>,
    /// The parent point's name (children only).
    pub parent: Option<String>,
    /// Rest position in rig space (the anchor only).
    pub rest_position: Option<[f64; 3]>,
    /// The segment's rest direction, in rig space
    /// (children only).
    pub rest_direction: Option<[f64; 3]>,
    /// The segment's rest length, in metres (children
    /// only).
    pub rest_length: Option<f64>,
}

/// One frame of the layer: a residual vector per point, in
/// point order.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceFrame {
    /// Integer frame inside the clip range.
    pub frame: i64,
    /// Residual vectors, one per point, in point order.
    pub residuals: Vec<[f64; 3]>,
}

/// A clip's surface residual layer: the point chain plus
/// one frame entry per integer frame of the clip range.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceLayer {
    /// The point chain; `points[0]` is the anchor.
    pub points: Vec<SurfacePoint>,
    /// Frame entries tiling the clip range exactly, in
    /// ascending frame order.
    pub frames: Vec<SurfaceFrame>,
}

impl SurfaceLayer {
    /// The residuals recorded for `frame`, or `None` when
    /// the frame is outside the layer's coverage.
    #[must_use]
    pub fn residuals_at(&self, frame: i64) -> Option<&[[f64; 3]]> {
        let index = self.frames.partition_point(|entry| entry.frame < frame);
        match self.frames.get(index) {
            Some(found) if found.frame == frame => Some(found.residuals.as_slice()),
            _ => None,
        }
    }
}

/// Shorthand for a refusal in the surface vocabulary.
fn refuse<T>(code: &'static str, message: String) -> FormatResult<T> {
    Err(TorogaoError::new(code, message))
}

/// Whether every component is finite and inside the
/// surface magnitude bound.
fn components_ok(vector: &[f64; 3]) -> bool {
    vector
        .iter()
        .all(|component| component.is_finite() && component.abs() <= CLIP_SURFACE_COMPONENT_MAGNITUDE_MAX)
}

/// Read a three-component numeric vector: an array of
/// exactly three JSON numbers. Finiteness is the census's
/// business, not the reader's.
fn read_vec3(raw: &Value, here: &str, field: &str) -> FormatResult<Option<[f64; 3]>> {
    match raw {
        Value::Null => Ok(None),
        Value::Array(items) if items.len() == 3 => {
            let mut vector = [0.0; 3];
            for (index, item) in items.iter().enumerate() {
                match item.as_f64() {
                    Some(component) => vector[index] = component,
                    None => {
                        return refuse(
                            "TG-CLIP-SURFACE-SHAPE",
                            format!("{here}: {field}[{index}] is not a number"),
                        );
                    }
                }
            }
            Ok(Some(vector))
        }
        _ => refuse(
            "TG-CLIP-SURFACE-SHAPE",
            format!("{here}: {field} is not a three-component numeric array"),
        ),
    }
}

/// Read an optional string field.
fn read_string(raw: &Value, here: &str, field: &str) -> FormatResult<Option<String>> {
    match raw {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text.clone())),
        _ => refuse(
            "TG-CLIP-SURFACE-SHAPE",
            format!("{here}: {field} is not a string"),
        ),
    }
}

/// Read one point object.
fn read_point(raw: &Value, index: usize) -> FormatResult<SurfacePoint> {
    let here = format!("surface point {index}");
    let Some(object) = raw.as_object() else {
        return refuse("TG-CLIP-SURFACE-SHAPE", format!("{here}: not an object"));
    };
    let name = match object.get("name") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            return refuse(
                "TG-CLIP-SURFACE-SHAPE",
                format!("{here}: name is missing or not a string"),
            );
        }
    };
    let vertex = match object.get("vertex") {
        None | Some(Value::Null) => None,
        Some(value) => match value.as_u64() {
            Some(vertex) => Some(vertex),
            None => {
                return refuse(
                    "TG-CLIP-SURFACE-SHAPE",
                    format!("{here}: vertex is not a non-negative integer"),
                );
            }
        },
    };
    let missing = Value::Null;
    let joint = read_string(object.get("joint").unwrap_or(&missing), &here, "joint")?;
    let parent = read_string(object.get("parent").unwrap_or(&missing), &here, "parent")?;
    let rest_position = read_vec3(
        object.get("rest_position").unwrap_or(&missing),
        &here,
        "rest_position",
    )?;
    let rest_direction = read_vec3(
        object.get("rest_direction").unwrap_or(&missing),
        &here,
        "rest_direction",
    )?;
    let rest_length = match object.get("rest_length") {
        None | Some(Value::Null) => None,
        Some(value) => match value.as_f64() {
            Some(length) => Some(length),
            None => {
                return refuse(
                    "TG-CLIP-SURFACE-SHAPE",
                    format!("{here}: rest_length is not a number"),
                );
            }
        },
    };
    Ok(SurfacePoint {
        name,
        vertex,
        joint,
        parent,
        rest_position,
        rest_direction,
        rest_length,
    })
}

/// Read one frame object: an integer `frame` and a
/// `residuals` array of three-component vectors.
fn read_frame(raw: &Value, index: usize) -> FormatResult<SurfaceFrame> {
    let here = format!("surface frame {index}");
    let Some(object) = raw.as_object() else {
        return refuse("TG-CLIP-SURFACE-SHAPE", format!("{here}: not an object"));
    };
    let frame = match object.get("frame") {
        Some(value) => {
            if let Some(frame) = value.as_i64() {
                frame
            } else if let Some(unsigned) = value.as_u64() {
                match i64::try_from(unsigned) {
                    Ok(frame) => frame,
                    Err(_) => {
                        return refuse(
                            "TG-CLIP-SURFACE-SHAPE",
                            format!("{here}: frame is not an integer frame"),
                        );
                    }
                }
            } else {
                // A float frame — even an integral one — is
                // refused, as everywhere in this format.
                return refuse(
                    "TG-CLIP-SURFACE-SHAPE",
                    format!("{here}: frame is not an integer frame"),
                );
            }
        }
        None => {
            return refuse(
                "TG-CLIP-SURFACE-SHAPE",
                format!("{here}: frame is missing"),
            );
        }
    };
    let Some(raw_residuals) = object.get("residuals").and_then(Value::as_array) else {
        return refuse(
            "TG-CLIP-SURFACE-SHAPE",
            format!("{here}: residuals is missing or not an array"),
        );
    };
    let mut residuals = Vec::with_capacity(raw_residuals.len());
    for (point_index, raw_residual) in raw_residuals.iter().enumerate() {
        match read_vec3(raw_residual, &here, "residuals")? {
            Some(vector) => residuals.push(vector),
            None => {
                return refuse(
                    "TG-CLIP-SURFACE-SHAPE",
                    format!("{here}: residuals[{point_index}] is null"),
                );
            }
        }
    }
    Ok(SurfaceFrame { frame, residuals })
}

/// Gate a surface layer against the clip range and the
/// clip's own rotation joints: the point bound; names
/// present, bounded, and unique; the anchor law (the first
/// point carries a rest position and no segment data;
/// every later point names an earlier parent, a joint the
/// clip drives with a rotation channel, and a finite
/// non-degenerate segment); frames tiling the range
/// exactly; and every residual finite, bounded, and one
/// per point.
pub fn census(
    layer: &SurfaceLayer,
    range: (i64, i64),
    rotation_joints: &[String],
) -> FormatResult<()> {
    let (range_start, range_end) = range;
    let points = &layer.points;
    if points.is_empty() {
        return refuse(
            "TG-CLIP-SURFACE-POINTS",
            "the surface layer carries no points".to_string(),
        );
    }
    if points.len() > CLIP_SURFACE_POINTS_MAX {
        return refuse(
            "TG-CLIP-SURFACE-POINTS",
            format!(
                "{} surface points is over the {CLIP_SURFACE_POINTS_MAX} per-document limit",
                points.len()
            ),
        );
    }
    for (index, point) in points.iter().enumerate() {
        let here = format!("surface point {index} ({:?})", point.name);
        if point.name.is_empty() || point.name.len() > CLIP_NAME_BYTES_MAX {
            return refuse(
                "TG-CLIP-SURFACE-NAME",
                format!("{here}: name is empty or longer than {CLIP_NAME_BYTES_MAX} bytes"),
            );
        }
        if points.iter().take(index).any(|earlier| earlier.name == point.name) {
            return refuse(
                "TG-CLIP-SURFACE-NAME",
                format!("{here}: the name is already used by an earlier point"),
            );
        }
        if index == 0 {
            // The anchor law: the first point is the chain's
            // root — a rest position and nothing else.
            match &point.rest_position {
                Some(position) => {
                    if !components_ok(position) {
                        return refuse(
                            "TG-CLIP-SURFACE-POSITION",
                            format!("{here}: rest_position is non-finite or over the magnitude bound"),
                        );
                    }
                }
                None => {
                    return refuse(
                        "TG-CLIP-SURFACE-ANCHOR",
                        format!("{here}: the first point is the anchor and must carry a rest_position"),
                    );
                }
            }
            if point.joint.is_some()
                || point.parent.is_some()
                || point.rest_direction.is_some()
                || point.rest_length.is_some()
            {
                return refuse(
                    "TG-CLIP-SURFACE-ANCHOR",
                    format!("{here}: the anchor carries joint, parent, or segment data; only children do"),
                );
            }
            continue;
        }
        // Children: a parent, a driven joint, a segment.
        match &point.parent {
            Some(parent) => {
                if !points.iter().take(index).any(|earlier| &earlier.name == parent) {
                    return refuse(
                        "TG-CLIP-SURFACE-PARENT",
                        format!("{here}: parent {parent:?} does not name an earlier point"),
                    );
                }
            }
            None => {
                return refuse(
                    "TG-CLIP-SURFACE-ANCHOR",
                    format!("{here}: only the first point is the anchor; this point names no parent"),
                );
            }
        }
        match &point.joint {
            Some(joint) => {
                if !rotation_joints.iter().any(|name| name == joint) {
                    return refuse(
                        "TG-CLIP-SURFACE-JOINT",
                        format!(
                            "{here}: joint {joint:?} is not a joint the clip drives \
                             with a rotation channel"
                        ),
                    );
                }
            }
            None => {
                return refuse(
                    "TG-CLIP-SURFACE-JOINT",
                    format!("{here}: a child point names no joint"),
                );
            }
        }
        if point.rest_position.is_some() {
            return refuse(
                "TG-CLIP-SURFACE-SEGMENT",
                format!("{here}: only the anchor carries a rest_position"),
            );
        }
        match &point.rest_direction {
            Some(direction) => {
                let length_squared: f64 = direction.iter().map(|c| c * c).sum();
                if !direction.iter().all(|c| c.is_finite()) || length_squared == 0.0 {
                    return refuse(
                        "TG-CLIP-SURFACE-SEGMENT",
                        format!("{here}: rest_direction is non-finite or zero-length"),
                    );
                }
            }
            None => {
                return refuse(
                    "TG-CLIP-SURFACE-SEGMENT",
                    format!("{here}: a child point carries no rest_direction"),
                );
            }
        }
        match point.rest_length {
            Some(length) => {
                if !length.is_finite() || length <= 0.0 {
                    return refuse(
                        "TG-CLIP-SURFACE-SEGMENT",
                        format!("{here}: rest_length is non-finite or not positive"),
                    );
                }
            }
            None => {
                return refuse(
                    "TG-CLIP-SURFACE-SEGMENT",
                    format!("{here}: a child point carries no rest_length"),
                );
            }
        }
    }
    // Frames tile the clip range exactly: one entry per
    // integer frame, ascending, no gaps, no extras.
    let expected = (range_end as i128) - (range_start as i128) + 1;
    if expected < 0 || layer.frames.len() as i128 != expected {
        return refuse(
            "TG-CLIP-SURFACE-FRAMES",
            format!(
                "the layer carries {} frame entries; the clip range \
                 {range_start}..={range_end} requires {expected}",
                layer.frames.len()
            ),
        );
    }
    for (index, entry) in layer.frames.iter().enumerate() {
        let want = range_start + index as i64;
        if entry.frame != want {
            return refuse(
                "TG-CLIP-SURFACE-FRAMES",
                format!(
                    "surface frame {index} is frame {}, expected {want}: \
                     the layer's frames tile the clip range exactly",
                    entry.frame
                ),
            );
        }
        if entry.residuals.len() != points.len() {
            return refuse(
                "TG-CLIP-SURFACE-RESIDUAL",
                format!(
                    "frame {} carries {} residuals for {} points",
                    entry.frame,
                    entry.residuals.len(),
                    points.len()
                ),
            );
        }
        for (point_index, residual) in entry.residuals.iter().enumerate() {
            if !components_ok(residual) {
                return refuse(
                    "TG-CLIP-SURFACE-RESIDUAL",
                    format!(
                        "frame {} residual {point_index} is non-finite or over \
                         the magnitude bound",
                        entry.frame
                    ),
                );
            }
        }
    }
    Ok(())
}

/// Lift the `surface` layer out of a clip document and gate
/// it against the document's clip range and rotation
/// joints. No layer means no surface data, and is not a
/// refusal.
pub fn surface_from_document(
    doc: &Value,
    range: (i64, i64),
    rotation_joints: &[String],
) -> FormatResult<Option<SurfaceLayer>> {
    let Some(section) = doc.get("surface") else {
        return Ok(None);
    };
    Ok(Some(surface_from_section(section, range, rotation_joints)?))
}

/// Gate one lifted `surface` section value against the
/// clip range and rotation joints: the section is an object
/// `{points, frames}` in the shapes this module reads. The
/// evaluator stages the section raw, so the census is
/// reachable from the section value alone, exactly as for
/// the exposure and event sections.
pub fn surface_from_section(
    section: &Value,
    range: (i64, i64),
    rotation_joints: &[String],
) -> FormatResult<SurfaceLayer> {
    let Some(object) = section.as_object() else {
        return refuse(
            "TG-CLIP-SURFACE-SHAPE",
            "the surface section is not an object".to_string(),
        );
    };
    let Some(raw_points) = object.get("points").and_then(Value::as_array) else {
        return refuse(
            "TG-CLIP-SURFACE-SHAPE",
            "the surface section's points are missing or not an array".to_string(),
        );
    };
    let Some(raw_frames) = object.get("frames").and_then(Value::as_array) else {
        return refuse(
            "TG-CLIP-SURFACE-SHAPE",
            "the surface section's frames are missing or not an array".to_string(),
        );
    };
    let mut points = Vec::with_capacity(raw_points.len());
    for (index, raw_point) in raw_points.iter().enumerate() {
        points.push(read_point(raw_point, index)?);
    }
    let mut frames = Vec::with_capacity(raw_frames.len());
    for (index, raw_frame) in raw_frames.iter().enumerate() {
        frames.push(read_frame(raw_frame, index)?);
    }
    let layer = SurfaceLayer { points, frames };
    census(&layer, range, rotation_joints)?;
    Ok(layer)
}

/// Write a surface layer back out as a document's
/// `surface` section value.
#[must_use]
pub fn surface_to_value(layer: &SurfaceLayer) -> Value {
    let points: Vec<Value> = layer
        .points
        .iter()
        .map(|point| {
            let mut object = serde_json::Map::new();
            object.insert("name".to_string(), Value::String(point.name.clone()));
            if let Some(vertex) = point.vertex {
                object.insert("vertex".to_string(), Value::from(vertex));
            }
            if let Some(joint) = &point.joint {
                object.insert("joint".to_string(), Value::String(joint.clone()));
            }
            if let Some(parent) = &point.parent {
                object.insert("parent".to_string(), Value::String(parent.clone()));
            }
            if let Some(position) = &point.rest_position {
                object.insert(
                    "rest_position".to_string(),
                    Value::Array(position.iter().map(|c| Value::from(*c)).collect()),
                );
            }
            if let Some(direction) = &point.rest_direction {
                object.insert(
                    "rest_direction".to_string(),
                    Value::Array(direction.iter().map(|c| Value::from(*c)).collect()),
                );
            }
            if let Some(length) = point.rest_length {
                object.insert("rest_length".to_string(), Value::from(length));
            }
            Value::Object(object)
        })
        .collect();
    let frames: Vec<Value> = layer
        .frames
        .iter()
        .map(|entry| {
            let mut object = serde_json::Map::new();
            object.insert("frame".to_string(), Value::from(entry.frame));
            object.insert(
                "residuals".to_string(),
                Value::Array(
                    entry
                        .residuals
                        .iter()
                        .map(|residual| {
                            Value::Array(residual.iter().map(|c| Value::from(*c)).collect())
                        })
                        .collect(),
                ),
            );
            Value::Object(object)
        })
        .collect();
    let mut section = serde_json::Map::new();
    section.insert("points".to_string(), Value::Array(points));
    section.insert("frames".to_string(), Value::Array(frames));
    Value::Object(section)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joints() -> Vec<String> {
        vec!["ClothMid".to_string(), "ClothTip".to_string()]
    }

    fn layer() -> SurfaceLayer {
        SurfaceLayer {
            points: vec![
                SurfacePoint {
                    name: "top".to_string(),
                    vertex: Some(5),
                    joint: None,
                    parent: None,
                    rest_position: Some([0.0, 0.185, 1.12]),
                    rest_direction: None,
                    rest_length: None,
                },
                SurfacePoint {
                    name: "mid".to_string(),
                    vertex: Some(85),
                    joint: Some("ClothMid".to_string()),
                    parent: Some("top".to_string()),
                    rest_position: None,
                    rest_direction: Some([0.0, 0.0, -1.0]),
                    rest_length: Some(0.380206),
                },
                SurfacePoint {
                    name: "tip".to_string(),
                    vertex: Some(165),
                    joint: Some("ClothTip".to_string()),
                    parent: Some("mid".to_string()),
                    rest_position: None,
                    rest_direction: Some([0.0, 0.0, -1.0]),
                    rest_length: Some(0.380206),
                },
            ],
            frames: (0..=2)
                .map(|frame| SurfaceFrame {
                    frame,
                    residuals: vec![[0.0; 3], [0.001; 3], [-0.002; 3]],
                })
                .collect(),
        }
    }

    #[test]
    fn census_accepts_the_fixture_layer() {
        census(&layer(), (0, 2), &joints()).expect("the fixture layer is legal");
    }

    #[test]
    fn residuals_at_reads_the_planted_vectors() {
        let layer = layer();
        assert_eq!(layer.residuals_at(1), Some(&[[0.0; 3], [0.001; 3], [-0.002; 3]][..]));
        assert_eq!(layer.residuals_at(3), None);
        assert_eq!(layer.residuals_at(-1), None);
    }

    #[test]
    fn census_refuses_a_nan_residual_by_name() {
        let mut bad = layer();
        bad.frames[1].residuals[2] = [f64::NAN, 0.0, 0.0];
        let error = census(&bad, (0, 2), &joints()).expect_err("a NaN residual refuses");
        assert_eq!(error.code(), "TG-CLIP-SURFACE-RESIDUAL");
    }

    #[test]
    fn census_refuses_an_undriven_joint_by_name() {
        let mut bad = layer();
        bad.points[1].joint = Some("ClothSag".to_string());
        let error = census(&bad, (0, 2), &joints()).expect_err("an undriven joint refuses");
        assert_eq!(error.code(), "TG-CLIP-SURFACE-JOINT");
    }

    #[test]
    fn census_refuses_a_frame_gap_by_name() {
        let mut bad = layer();
        bad.frames[2].frame = 3;
        let error = census(&bad, (0, 2), &joints()).expect_err("a frame gap refuses");
        assert_eq!(error.code(), "TG-CLIP-SURFACE-FRAMES");
    }

    #[test]
    fn value_round_trip_is_exact() {
        let layer = layer();
        let value = surface_to_value(&layer);
        let back = surface_from_section(&value, (0, 2), &joints()).expect("round trip parses");
        assert_eq!(back, layer);
    }
}
