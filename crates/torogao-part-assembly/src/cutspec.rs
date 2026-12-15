//! `part-cut-spec/1`: the declarative part-cutting format
//! and its cutter.
//!
//! A cut spec is one JSON document a human authors and the
//! CLI cuts from — the dual surface of this crate applied
//! to raster part cutting:
//!
//! - `canvas` — the source image's size; a source of any
//!   other size is refused (`CANVAS_MISMATCH`).
//! - `cuts` — the parts, in authoring order. Each cut
//!   declares a `name`, an optional `parent` (a cut named
//!   earlier in the list), a `path` (the vector boundary
//!   from [`crate::cutpath`], in canvas coordinates), and
//!   an `under` completion mode for the hole this part
//!   leaves in its parent. A child may only draw on its
//!   parent's pixels: its region is its path clipped to the
//!   parent's region, recursively. Siblings are cut front
//!   to back: an earlier sibling claims overlapping pixels
//!   first. The path `"*"` takes whatever of the parent no
//!   earlier sibling claimed. A parent's own layer is its
//!   region minus its children's claims, with the holes
//!   completed under each child's `under` mode.
//! - `inlays` — flat-colour patches painted over a named
//!   part's completed layer.
//! - `thresholds` — the recomposition gate's bounds, with
//!   named defaults; a spec tightens or loosens them in
//!   the open, never in a side channel.
//!
//! The cutter emits, per part, two full-canvas layers: the
//! **partition** layer (the part's own original pixels —
//! the partition layers of a subtree must recompose to the
//! source exactly) and the **delivered** layer (partition
//! plus completion fills and inlays — what a puppet
//! actually shows). The gate judges both: exactness for
//! the partition, a named perturbation bound for the
//! completion.

use serde_json::{Value, json};

use crate::common::{
    AssemblyError, Result, req, req_arr, req_i64, req_str, self_hash, sha256_hex,
    verify_carried_hash,
};
use crate::complete::{UnderMode, apply_inlay, fill_hole};
use crate::cutpath::{CutPath, parse_path, rasterize};
use crate::gates::{GateReport, GateRow};
use crate::raster::{Mask, Pixel, Raster};
use crate::recompose::{RecomposeMetrics, recompose_metrics};

/// The cut format's name.
pub const CUT_FORMAT: &str = "part-cut-spec/1";

/// The cut report format's name.
pub const CUT_REPORT_FORMAT: &str = "part-cut-report/1";

/// Most cuts one spec may declare.
pub const MAX_CUTS: usize = 512;

/// Most inlays one spec may declare.
pub const MAX_INLAYS: usize = 256;

/// Longest part name, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// Default partition silhouette bound: the partition is a
/// partition — its silhouette must be the source's.
pub const DEFAULT_PARTITION_IOU_MIN: f64 = 1.0;

/// Default partition mean-error bound: exact.
pub const DEFAULT_PARTITION_MEAN_ERROR_MAX: f64 = 0.0;

/// Default partition high-error bound: none.
pub const DEFAULT_PARTITION_HIGH_ERROR_MAX: u64 = 0;

/// Default completion mean-error bound: completion may
/// perturb the first frame only slightly — underpaint sits
/// under the child that covers it.
pub const DEFAULT_COMPLETION_MEAN_ERROR_MAX: f64 = 0.02;

/// Default completion high-error bound, as a fraction of
/// the canvas: the semi-transparent seams where a child
/// blends over underpaint instead of the original pixel.
pub const DEFAULT_COMPLETION_HIGH_ERROR_FRACTION_MAX: f64 = 0.01;

/// The recomposition gate's bounds, as declared (or
/// defaulted) by a spec.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    /// Partition silhouette IoU lower bound.
    pub partition_iou_min: f64,
    /// Partition mean premultiplied error upper bound.
    pub partition_mean_error_max: f64,
    /// Partition high-error pixel upper bound.
    pub partition_high_error_max: u64,
    /// Completion mean premultiplied error upper bound.
    pub completion_mean_error_max: f64,
    /// Completion high-error upper bound, fraction of canvas.
    pub completion_high_error_fraction_max: f64,
    /// Whether a child path may spill outside its parent
    /// (the spill is clipped either way; the gate names it).
    pub allow_clip_overflow: bool,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            partition_iou_min: DEFAULT_PARTITION_IOU_MIN,
            partition_mean_error_max: DEFAULT_PARTITION_MEAN_ERROR_MAX,
            partition_high_error_max: DEFAULT_PARTITION_HIGH_ERROR_MAX,
            completion_mean_error_max: DEFAULT_COMPLETION_MEAN_ERROR_MAX,
            completion_high_error_fraction_max: DEFAULT_COMPLETION_HIGH_ERROR_FRACTION_MAX,
            allow_clip_overflow: false,
        }
    }
}

#[derive(Debug)]
enum PathDecl {
    Remainder,
    Path(CutPath),
}

/// One declared cut.
#[derive(Debug)]
pub struct CutDecl {
    /// Part name (unique, `[A-Za-z0-9_-]`, also its file name).
    pub name: String,
    /// Parent cut name, or None for a canvas-level cut.
    pub parent: Option<String>,
    path: PathDecl,
    /// Completion mode for the hole left in the parent.
    pub under: UnderMode,
}

/// One declared inlay.
#[derive(Debug)]
pub struct InlayDecl {
    /// The part whose delivered layer is painted.
    pub part: String,
    path: CutPath,
    /// The flat colour painted, source-over.
    pub color: Pixel,
}

/// A parsed, validated cut spec.
#[derive(Debug)]
pub struct CutSpec {
    /// Subject name.
    pub subject: String,
    /// Canvas width in pixels.
    pub width: u32,
    /// Canvas height in pixels.
    pub height: u32,
    /// The cuts, in authoring order.
    pub cuts: Vec<CutDecl>,
    /// The inlays, in authoring order.
    pub inlays: Vec<InlayDecl>,
    /// The gate bounds.
    pub thresholds: Thresholds,
    /// Whether the spec carried a W-5 hash binding that
    /// recomputed.
    pub spec_hash_verified: bool,
}

fn check_name(name: &str, what: &str) -> Result<()> {
    let valid = !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    if valid {
        Ok(())
    } else {
        Err(AssemblyError::new(
            "NAME_INVALID",
            format!("{what} name {name:?} is not [A-Za-z0-9_-] of 1..={MAX_NAME_CHARS} chars"),
        ))
    }
}

fn parse_under(cut: &Value, what: &str) -> Result<UnderMode> {
    let Some(value) = cut.get("under") else {
        return Ok(UnderMode::Extend(crate::complete::UNDER_EXTEND_DEFAULT_PX));
    };
    if let Some(px) = value.as_i64() {
        if (0..=crate::complete::UNDER_EXTEND_MAX_PX as i64).contains(&px) {
            return Ok(UnderMode::Extend(px as u32));
        }
        return Err(AssemblyError::new(
            "UNDER_MODE_INVALID",
            format!(
                "{what}.under {px} is outside 0..={}",
                crate::complete::UNDER_EXTEND_MAX_PX
            ),
        ));
    }
    match value.as_str() {
        Some("x") => Ok(UnderMode::InterpX),
        Some("y") => Ok(UnderMode::InterpY),
        Some("skin") => Ok(UnderMode::Skin),
        _ => Err(AssemblyError::new(
            "UNDER_MODE_INVALID",
            format!("{what}.under must be an integer 0..=100 or one of \"x\", \"y\", \"skin\""),
        )),
    }
}

fn parse_cuts(document: &Value) -> Result<Vec<CutDecl>> {
    let rows = req_arr(document, "cuts", "cut spec")?;
    if rows.len() > MAX_CUTS {
        return Err(AssemblyError::new(
            "SPEC_TOO_COMPLEX",
            format!("spec declares {} cuts, bound is {MAX_CUTS}", rows.len()),
        ));
    }
    let mut cuts: Vec<CutDecl> = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let what = format!("cuts[{index}]");
        let name = req_str(row, "name", &what)?;
        check_name(&name, &what)?;
        if cuts.iter().any(|cut: &CutDecl| cut.name == name) {
            return Err(AssemblyError::new(
                "DUPLICATE_NAME",
                format!("cut name {name:?} is declared twice"),
            ));
        }
        let parent = match row.get("parent") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let parent = value.as_str().ok_or_else(|| {
                    AssemblyError::new("FIELD_TYPE", format!("{what}.parent is not a string"))
                })?;
                if parent == name {
                    return Err(AssemblyError::new(
                        "PARENT_ORDER",
                        format!("cut {name:?} names itself as parent"),
                    ));
                }
                if !cuts.iter().any(|cut: &CutDecl| cut.name == parent) {
                    let declared_later = rows
                        .iter()
                        .skip(index + 1)
                        .any(|later| later.get("name").and_then(Value::as_str) == Some(parent));
                    return Err(if declared_later {
                        AssemblyError::new(
                            "PARENT_ORDER",
                            format!(
                                "cut {name:?} names parent {parent:?} declared after it; \
                                 a parent must be cut before its children"
                            ),
                        )
                    } else {
                        AssemblyError::new(
                            "UNKNOWN_PARENT",
                            format!("cut {name:?} names undeclared parent {parent:?}"),
                        )
                    });
                }
                Some(parent.to_string())
            }
        };
        let path_text = req_str(row, "path", &what)?;
        let path = if path_text.trim() == "*" {
            PathDecl::Remainder
        } else {
            PathDecl::Path(parse_path(&path_text)?)
        };
        let under = parse_under(row, &what)?;
        cuts.push(CutDecl {
            name,
            parent,
            path,
            under,
        });
    }
    // One remainder per parent, and it closes its sibling
    // list: anything after it would claim nothing.
    for (index, cut) in cuts.iter().enumerate() {
        if !matches!(cut.path, PathDecl::Remainder) {
            continue;
        }
        let later_sibling = cuts
            .iter()
            .skip(index + 1)
            .any(|other| other.parent == cut.parent);
        if later_sibling {
            return Err(AssemblyError::new(
                "STAR_NOT_LAST",
                format!(
                    "remainder cut {:?} is not the last of its siblings; \
                     cuts after a \"*\" would claim no pixels",
                    cut.name
                ),
            ));
        }
    }
    Ok(cuts)
}

fn parse_inlays(document: &Value, cuts: &[CutDecl]) -> Result<Vec<InlayDecl>> {
    let Some(rows) = document.get("inlays") else {
        return Ok(Vec::new());
    };
    let rows = rows.as_array().ok_or_else(|| {
        AssemblyError::new("FIELD_TYPE", "cut spec.inlays is not an array".to_string())
    })?;
    if rows.len() > MAX_INLAYS {
        return Err(AssemblyError::new(
            "SPEC_TOO_COMPLEX",
            format!("spec declares {} inlays, bound is {MAX_INLAYS}", rows.len()),
        ));
    }
    let mut inlays = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let what = format!("inlays[{index}]");
        let part = req_str(row, "part", &what)?;
        if !cuts.iter().any(|cut| cut.name == part) {
            return Err(AssemblyError::new(
                "INLAY_UNKNOWN_PART",
                format!("inlay names undeclared part {part:?}"),
            ));
        }
        let path = parse_path(&req_str(row, "path", &what)?)?;
        let channels = req_arr(row, "color", &what)?;
        if channels.len() != 4 {
            return Err(AssemblyError::new(
                "INLAY_COLOR_INVALID",
                format!("{what}.color must be [r, g, b, a]"),
            ));
        }
        let mut color = [0u8; 4];
        for (slot, channel) in channels.iter().enumerate() {
            let value = channel.as_i64().ok_or_else(|| {
                AssemblyError::new(
                    "INLAY_COLOR_INVALID",
                    format!("{what}.color is not integers"),
                )
            })?;
            if !(0..=255).contains(&value) {
                return Err(AssemblyError::new(
                    "INLAY_COLOR_INVALID",
                    format!("{what}.color channel {value} is outside 0..=255"),
                ));
            }
            color[slot] = value as u8;
        }
        inlays.push(InlayDecl { part, path, color });
    }
    Ok(inlays)
}

fn threshold_f64(block: &Value, field: &str, default: f64) -> Result<f64> {
    match block.get(field) {
        None => Ok(default),
        Some(value) => {
            let number = value.as_f64().ok_or_else(|| {
                AssemblyError::new(
                    "THRESHOLD_INVALID",
                    format!("thresholds.{field} is not a number"),
                )
            })?;
            if !(0.0..=1.0).contains(&number) {
                return Err(AssemblyError::new(
                    "THRESHOLD_INVALID",
                    format!("thresholds.{field} {number} is outside 0.0..=1.0"),
                ));
            }
            Ok(number)
        }
    }
}

fn parse_thresholds(document: &Value) -> Result<Thresholds> {
    let defaults = Thresholds::default();
    let Some(block) = document.get("thresholds") else {
        return Ok(defaults);
    };
    let partition_high_error_max = match block.get("partition_high_error_max") {
        None => defaults.partition_high_error_max,
        Some(value) => value.as_u64().ok_or_else(|| {
            AssemblyError::new(
                "THRESHOLD_INVALID",
                "thresholds.partition_high_error_max is not a non-negative integer".to_string(),
            )
        })?,
    };
    let allow_clip_overflow = match block.get("allow_clip_overflow") {
        None => false,
        Some(value) => value.as_bool().ok_or_else(|| {
            AssemblyError::new(
                "THRESHOLD_INVALID",
                "thresholds.allow_clip_overflow is not a boolean".to_string(),
            )
        })?,
    };
    Ok(Thresholds {
        partition_iou_min: threshold_f64(block, "partition_iou_min", defaults.partition_iou_min)?,
        partition_mean_error_max: threshold_f64(
            block,
            "partition_mean_error_max",
            defaults.partition_mean_error_max,
        )?,
        partition_high_error_max,
        completion_mean_error_max: threshold_f64(
            block,
            "completion_mean_error_max",
            defaults.completion_mean_error_max,
        )?,
        completion_high_error_fraction_max: threshold_f64(
            block,
            "completion_high_error_fraction_max",
            defaults.completion_high_error_fraction_max,
        )?,
        allow_clip_overflow,
    })
}

/// Parse and validate a `part-cut-spec/1` document. Every
/// refusal is named; a spec that parses is a spec the
/// cutter can run to a verdict.
pub fn parse_spec(document: &Value) -> Result<CutSpec> {
    let format = req_str(document, "format", "cut spec")?;
    if format != CUT_FORMAT {
        return Err(AssemblyError::new(
            "FORMAT_MISMATCH",
            format!("format is {format:?}, expected {CUT_FORMAT:?}"),
        ));
    }
    let version = req_i64(document, "spec_version", "cut spec")?;
    if version != 1 {
        return Err(AssemblyError::new(
            "FORMAT_MISMATCH",
            format!("spec_version is {version}, expected 1"),
        ));
    }
    let spec_hash_verified = verify_carried_hash(document)?;
    let subject = req_str(document, "subject", "cut spec")?;
    let canvas = req(document, "canvas", "cut spec")?;
    let width = req_i64(canvas, "width", "cut spec.canvas")?;
    let height = req_i64(canvas, "height", "cut spec.canvas")?;
    if width < 0 || height < 0 || width > u32::MAX as i64 || height > u32::MAX as i64 {
        return Err(AssemblyError::new(
            "CANVAS_SIZE",
            format!("canvas {width}x{height} is not a u32 size"),
        ));
    }
    let (width, height) = (width as u32, height as u32);
    crate::raster::check_canvas_bounds(width, height)?;
    let cuts = parse_cuts(document)?;
    let inlays = parse_inlays(document, &cuts)?;
    let thresholds = parse_thresholds(document)?;
    Ok(CutSpec {
        subject,
        width,
        height,
        cuts,
        inlays,
        thresholds,
        spec_hash_verified,
    })
}

/// One cut part's outcome.
#[derive(Debug)]
pub struct CutPart {
    /// Part name.
    pub name: String,
    /// Parent part name, if any.
    pub parent: Option<String>,
    /// The completion mode declared for its hole.
    pub under: UnderMode,
    /// Pixels of its effective region (after clipping and
    /// sibling claiming).
    pub region_px: u64,
    /// Pixels of its own remainder (region minus children).
    pub remainder_px: u64,
    /// Path pixels clipped away by the parent's region.
    pub overflow_px: u64,
    /// Pixels the completion painted into its holes
    /// (class: construction).
    pub fill_px: u64,
    /// Pixels inlays painted on its delivered layer.
    pub inlay_px: u64,
    /// The partition layer (original pixels only).
    pub partition: Raster,
    /// The delivered layer (partition + completion).
    pub delivered: Raster,
    /// sha256 of the partition layer's RGBA bytes.
    pub partition_sha256: String,
    /// sha256 of the delivered layer's RGBA bytes.
    pub delivered_sha256: String,
}

/// One recomposition stage's metrics: a parent against its
/// subtree (or the whole canvas against the forest).
#[derive(Debug)]
pub struct StageMetrics {
    /// The parent judged, or None for the whole canvas.
    pub parent: Option<String>,
    /// Partition layers recomposed against the source.
    pub partition: RecomposeMetrics,
    /// Delivered layers recomposed against the source.
    pub completion: RecomposeMetrics,
}

/// The cutter's full outcome.
#[derive(Debug)]
pub struct CutOutcome {
    /// Parts in authoring order.
    pub parts: Vec<CutPart>,
    /// Stage metrics, parents in authoring order, whole last.
    pub stages: Vec<StageMetrics>,
    /// The gate report (medium `live2d-cut`).
    pub gates: GateReport,
    /// sha256 of the source's RGBA bytes.
    pub source_sha256: String,
}

struct Regions {
    effective: Vec<Mask>,
    overflow: Vec<u64>,
    children: Vec<Vec<usize>>,
    roots: Vec<usize>,
}

fn compute_regions(spec: &CutSpec) -> Regions {
    let (width, height) = (spec.width, spec.height);
    let mut full = Mask::new(width, height);
    for bit in full.bits_mut() {
        *bit = true;
    }
    let index_of: std::collections::HashMap<&str, usize> = spec
        .cuts
        .iter()
        .enumerate()
        .map(|(index, cut)| (cut.name.as_str(), index))
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); spec.cuts.len()];
    let mut roots: Vec<usize> = Vec::new();
    for (index, cut) in spec.cuts.iter().enumerate() {
        match &cut.parent {
            None => roots.push(index),
            Some(parent) => children[index_of[parent.as_str()]].push(index),
        }
    }
    // Regions resolve in authoring order: a parent always
    // precedes its children, so its region exists by now.
    let mut declared: Vec<Mask> = Vec::with_capacity(spec.cuts.len());
    for cut in &spec.cuts {
        match &cut.path {
            PathDecl::Remainder => declared.push(Mask::new(width, height)),
            PathDecl::Path(path) => declared.push(rasterize(path, width, height)),
        }
    }
    // One authoring-order pass resolves regions and
    // claiming together: a part's region is its path
    // clipped to its parent's *final* region (the parent
    // precedes it, so that region is settled), minus what
    // an earlier sibling already claimed — siblings are
    // cut front to back, roots included (the canvas is the
    // root parent). A remainder cut's region is the
    // parent's whole region, so claiming hands it exactly
    // the unclaimed rest.
    let mut overflow: Vec<u64> = vec![0; spec.cuts.len()];
    let mut ledgers: std::collections::HashMap<Option<usize>, Mask> =
        std::collections::HashMap::new();
    let mut effective: Vec<Mask> = Vec::with_capacity(spec.cuts.len());
    for (index, cut) in spec.cuts.iter().enumerate() {
        let parent_key = cut.parent.as_ref().map(|parent| index_of[parent.as_str()]);
        let parent_region: &Mask = match parent_key {
            None => &full,
            Some(parent) => &effective[parent],
        };
        let region = match &cut.path {
            PathDecl::Remainder => parent_region.clone(),
            PathDecl::Path(_) => intersect(&declared[index], parent_region),
        };
        let ledger = ledgers
            .entry(parent_key)
            .or_insert_with(|| Mask::new(width, height));
        let claimed = subtract(&region, ledger);
        for i in 0..region.bits().len() {
            if claimed.bits()[i] {
                ledger.bits_mut()[i] = true;
            }
        }
        effective.push(claimed);
    }
    // Overflow: declared path pixels outside the parent's
    // region (before claiming — claiming is the spec's own
    // law, clipping is what the gate names).
    for (index, cut) in spec.cuts.iter().enumerate() {
        if matches!(cut.path, PathDecl::Path(_)) {
            let parent_region: &Mask = match &cut.parent {
                None => &full,
                Some(parent) => &effective[index_of[parent.as_str()]],
            };
            let mut count = 0u64;
            for i in 0..declared[index].bits().len() {
                if declared[index].bits()[i] && !parent_region.bits()[i] {
                    count += 1;
                }
            }
            overflow[index] = count;
        }
    }
    Regions {
        effective,
        overflow,
        children,
        roots,
    }
}

fn intersect(a: &Mask, b: &Mask) -> Mask {
    let mut out = Mask::new(a.width(), a.height());
    for i in 0..a.bits().len() {
        out.bits_mut()[i] = a.bits()[i] && b.bits()[i];
    }
    out
}

fn subtract(a: &Mask, b: &Mask) -> Mask {
    let mut out = Mask::new(a.width(), a.height());
    for i in 0..a.bits().len() {
        out.bits_mut()[i] = a.bits()[i] && !b.bits()[i];
    }
    out
}

fn paint_order(index: usize, children: &[Vec<usize>], out: &mut Vec<usize>) {
    out.push(index);
    for child in children[index].iter().rev() {
        paint_order(*child, children, out);
    }
}

fn clip_to_region(source: &Raster, region: &Mask) -> Raster {
    let mut out = Raster::new(source.width(), source.height()).expect("source canvas is in bounds");
    for y in 0..source.height() {
        for x in 0..source.width() {
            if region.get(x, y) {
                out.set(x, y, source.get(x, y));
            }
        }
    }
    out
}

/// Cut `source` under `spec`. The source must match the
/// spec's canvas (`CANVAS_MISMATCH` otherwise). The
/// outcome's gate report carries the verdict; the cutter
/// itself refuses only what cannot be read or measured.
pub fn cut(spec: &CutSpec, source: &Raster) -> Result<CutOutcome> {
    if source.width() != spec.width || source.height() != spec.height {
        return Err(AssemblyError::new(
            "CANVAS_MISMATCH",
            format!(
                "source canvas {}x{} does not match spec canvas {}x{}",
                source.width(),
                source.height(),
                spec.width,
                spec.height
            ),
        ));
    }
    let regions = compute_regions(spec);
    let (width, height) = (spec.width, spec.height);
    let mut parts: Vec<CutPart> = Vec::with_capacity(spec.cuts.len());
    for (index, decl) in spec.cuts.iter().enumerate() {
        let region = &regions.effective[index];
        // Remainder: region minus the children's claims.
        let mut remainder = region.clone();
        for &child in &regions.children[index] {
            remainder = subtract(&remainder, &regions.effective[child]);
        }
        let partition = clip_to_region(source, &remainder);
        let mut delivered = partition.clone();
        let mut fill_px = 0u64;
        for &child in &regions.children[index] {
            fill_px += fill_hole(
                &mut delivered,
                source,
                &regions.effective[child],
                spec.cuts[child].under,
            );
        }
        let mut inlay_px = 0u64;
        for inlay in &spec.inlays {
            if inlay.part == decl.name {
                let mask = intersect(&rasterize(&inlay.path, width, height), region);
                inlay_px += apply_inlay(&mut delivered, &mask, inlay.color);
            }
        }
        parts.push(CutPart {
            name: decl.name.clone(),
            parent: decl.parent.clone(),
            under: decl.under,
            region_px: region.count(),
            remainder_px: remainder.count(),
            overflow_px: regions.overflow[index],
            fill_px,
            inlay_px,
            partition_sha256: sha256_hex(&partition.to_rgba_bytes()),
            delivered_sha256: sha256_hex(&delivered.to_rgba_bytes()),
            partition,
            delivered,
        });
    }
    let (stages, mut rows) = run_stages(spec, &regions, &parts, source);
    rows.extend(structural_rows(spec, &parts));
    let gates = GateReport {
        medium: "live2d-cut".to_string(),
        subject: spec.subject.clone(),
        rows,
    };
    Ok(CutOutcome {
        parts,
        stages,
        gates,
        source_sha256: sha256_hex(&source.to_rgba_bytes()),
    })
}

fn structural_rows(spec: &CutSpec, parts: &[CutPart]) -> Vec<GateRow> {
    let mut rows = Vec::new();
    for part in parts {
        rows.push(GateRow::part(
            "PART_NONEMPTY",
            &part.name,
            part.region_px > 0,
            format!(
                "region {} px, remainder {} px",
                part.region_px, part.remainder_px
            ),
        ));
        if part.parent.is_some() {
            rows.push(GateRow::part(
                "CHILD_CLIP",
                &part.name,
                part.overflow_px == 0 || spec.thresholds.allow_clip_overflow,
                format!(
                    "{} path px fell outside the parent region and were clipped",
                    part.overflow_px
                ),
            ));
        }
    }
    rows
}

fn stage_rows(
    label: &str,
    part: Option<&str>,
    partition: &RecomposeMetrics,
    completion: &RecomposeMetrics,
    thresholds: &Thresholds,
    canvas_px: u64,
) -> Vec<GateRow> {
    let partition_pass = partition.silhouette_iou >= thresholds.partition_iou_min
        && partition.mean_premultiplied_error <= thresholds.partition_mean_error_max
        && partition.high_error_pixels <= thresholds.partition_high_error_max;
    let high_bound =
        (thresholds.completion_high_error_fraction_max * canvas_px as f64).floor() as u64;
    let completion_pass = completion.mean_premultiplied_error
        <= thresholds.completion_mean_error_max
        && completion.high_error_pixels <= high_bound;
    let partition_detail = format!(
        "silhouetteIoU {:.6}, meanPremultipliedError {:.6}, highErrorPixels {} \
         (bounds: iou >= {}, mean <= {}, high <= {})",
        partition.silhouette_iou,
        partition.mean_premultiplied_error,
        partition.high_error_pixels,
        thresholds.partition_iou_min,
        thresholds.partition_mean_error_max,
        thresholds.partition_high_error_max
    );
    let completion_detail = format!(
        "silhouetteIoU {:.6}, meanPremultipliedError {:.6}, highErrorPixels {} \
         (bounds: mean <= {}, high <= {} = {} of canvas)",
        completion.silhouette_iou,
        completion.mean_premultiplied_error,
        completion.high_error_pixels,
        thresholds.completion_mean_error_max,
        high_bound,
        thresholds.completion_high_error_fraction_max
    );
    match part {
        Some(name) => vec![
            GateRow::part(
                "RECOMPOSITION_EXACT",
                name,
                partition_pass,
                partition_detail,
            ),
            GateRow::part(
                "COMPLETION_PERTURBATION",
                name,
                completion_pass,
                completion_detail,
            ),
        ],
        None => vec![
            GateRow::whole(
                "RECOMPOSITION_EXACT",
                partition_pass,
                format!("{label}: {partition_detail}"),
            ),
            GateRow::whole(
                "COMPLETION_PERTURBATION",
                completion_pass,
                format!("{label}: {completion_detail}"),
            ),
        ],
    }
}

fn run_stages(
    spec: &CutSpec,
    regions: &Regions,
    parts: &[CutPart],
    source: &Raster,
) -> (Vec<StageMetrics>, Vec<GateRow>) {
    let canvas_px = (spec.width as u64) * (spec.height as u64);
    let mut stages = Vec::new();
    let mut rows = Vec::new();
    let mut judge = |parent: Option<usize>, order: Vec<usize>, region: &Mask| {
        let reference = clip_to_region(source, region);
        let partition_layers: Vec<&Raster> = order.iter().map(|i| &parts[*i].partition).collect();
        let delivered_layers: Vec<&Raster> = order.iter().map(|i| &parts[*i].delivered).collect();
        let partition = recompose_metrics(&reference, &partition_layers)
            .expect("layers share the source canvas");
        let completion = recompose_metrics(&reference, &delivered_layers)
            .expect("layers share the source canvas");
        let name = parent.map(|index| spec.cuts[index].name.clone());
        rows.extend(stage_rows(
            "whole canvas",
            name.as_deref(),
            &partition,
            &completion,
            &spec.thresholds,
            canvas_px,
        ));
        stages.push(StageMetrics {
            parent: name,
            partition,
            completion,
        });
    };
    for (index, _) in spec.cuts.iter().enumerate() {
        if regions.children[index].is_empty() {
            continue;
        }
        let mut order = Vec::new();
        paint_order(index, &regions.children, &mut order);
        judge(Some(index), order, &regions.effective[index]);
    }
    // Whole canvas: the forest against the union of roots.
    let mut union = Mask::new(spec.width, spec.height);
    let mut order: Vec<usize> = Vec::new();
    for &root in regions.roots.iter().rev() {
        paint_order(root, &regions.children, &mut order);
    }
    for &root in &regions.roots {
        for i in 0..union.bits().len() {
            if regions.effective[root].bits()[i] {
                union.bits_mut()[i] = true;
            }
        }
    }
    judge(None, order, &union);
    (stages, rows)
}

impl CutOutcome {
    /// The outcome as its `part-cut-report/1` document:
    /// parts with their hashes and pixel counts, stage
    /// metrics, thresholds, and the gate rows. `spec` is
    /// the document the spec was parsed from (its self-hash
    /// binds the report to the exact spec text).
    pub fn to_document(&self, spec: &CutSpec, spec_document: &Value) -> Value {
        let spec_hash = self_hash(spec_document);
        let parts: Vec<Value> = self
            .parts
            .iter()
            .map(|part| {
                json!({
                    "name": part.name,
                    "parent": part.parent,
                    "under": part.under.name(),
                    "region_px": part.region_px,
                    "remainder_px": part.remainder_px,
                    "overflow_px": part.overflow_px,
                    "fill_px": part.fill_px,
                    "fill_class": "construction",
                    "inlay_px": part.inlay_px,
                    "partition_sha256": part.partition_sha256,
                    "delivered_sha256": part.delivered_sha256,
                })
            })
            .collect();
        let stages: Vec<Value> = self
            .stages
            .iter()
            .map(|stage| {
                json!({
                    "parent": stage.parent,
                    "partition": metrics_json(&stage.partition),
                    "completion": metrics_json(&stage.completion),
                })
            })
            .collect();
        json!({
            "format": CUT_REPORT_FORMAT,
            "spec_version": 1,
            "subject": spec.subject,
            "spec_hash": spec_hash,
            "spec_hash_verified": spec.spec_hash_verified,
            "source_sha256": self.source_sha256,
            "canvas": {"width": spec.width, "height": spec.height},
            "thresholds": {
                "partition_iou_min": spec.thresholds.partition_iou_min,
                "partition_mean_error_max": spec.thresholds.partition_mean_error_max,
                "partition_high_error_max": spec.thresholds.partition_high_error_max,
                "completion_mean_error_max": spec.thresholds.completion_mean_error_max,
                "completion_high_error_fraction_max":
                    spec.thresholds.completion_high_error_fraction_max,
                "allow_clip_overflow": spec.thresholds.allow_clip_overflow,
            },
            "parts": parts,
            "stages": stages,
            "gates": self.gates.to_document(&spec_hash),
            "verdict": if self.gates.passed() { "pass" } else { "fail" },
        })
    }
}

fn metrics_json(metrics: &RecomposeMetrics) -> Value {
    json!({
        "silhouette_iou": metrics.silhouette_iou,
        "mean_premultiplied_error": metrics.mean_premultiplied_error,
        "high_error_pixels": metrics.high_error_pixels,
        "compared_pixels": metrics.compared_pixels,
    })
}
