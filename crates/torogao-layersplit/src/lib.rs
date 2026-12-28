//! torogao-layersplit: the `layersplit/1` artefact format, its
//! validator, and the exposure audit (sumus C1, torogao tree).
//!
//! A layersplit set is a directory holding `layersplit.json` plus,
//! per taxonomy layer, a full-canvas RGBA PNG whose alpha is the
//! layer's *completed* mask (visible art plus occlusion completion)
//! and a visible-mask PNG whose alpha is the layer's *visible* mask.
//! The input image is copied into the set so validation reloads
//! everything from disk and derives the silhouette from the input
//! alpha (or from the recorded silhouette mask when the input has
//! no usable alpha and a segmentation model produced the split).
//!
//! Exposure audit semantics: for a movable part P and a displacement
//! d, a pixel p of P's original visible footprint is *exposed* when
//! it lies inside the silhouette and is covered neither by P's own
//! completed mask translated by d (the part still paints part of
//! its old footprint after an in-plane move) nor by any other
//! layer's completed mask at rest. `exposed_static` is also
//! reported: the same count without P's own translated mask, i.e.
//! coverage by the other layers alone. A part passes when
//! `exposed == 0` at every displacement at or below its rated
//! displacement.

pub mod split;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// The format string every manifest must carry.
pub const FORMAT: &str = "layersplit/1";
/// Manifest file name inside a set directory.
pub const MANIFEST_NAME: &str = "layersplit.json";
/// Alpha strictly above this value counts as present, in the input
/// silhouette and in every mask.
pub const ALPHA_THRESHOLD: u8 = 10;

/// Layer taxonomy, z-order back to front. Index == z.
pub const TAXONOMY: [&str; 13] = [
    "hair_back",
    "legs",
    "arm_l",
    "arm_r",
    "clothes",
    "face",
    "eye_l",
    "eye_r",
    "brow_l",
    "brow_r",
    "mouth",
    "hair_front",
    "accessory",
];

/// Members of the head group, translated together by the audit.
pub const HEAD_GROUP: [&str; 7] = [
    "face",
    "eye_l",
    "eye_r",
    "brow_l",
    "brow_r",
    "mouth",
    "hair_front",
];

#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Error {}

type Result<T> = std::result::Result<T, Error>;

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error(msg.into()))
}

/// One layer entry in the manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerEntry {
    pub name: String,
    pub z: u32,
    /// Completed-art PNG (alpha = completed mask), relative to the set dir.
    pub file: String,
    pub sha256: String,
    /// Visible-mask PNG (alpha = visible mask), relative to the set dir.
    pub visible_file: String,
    pub visible_sha256: String,
    pub visible_px: u64,
    pub completed_px: u64,
    /// Visible-mask bounding box `[x, y, w, h]`; `None` when empty.
    pub bbox: Option<[u32; 4]>,
}

/// The `layersplit/1` manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub input: InputEntry,
    /// Segmentation/silhouette source: `"alpha"` or `"isnet"`.
    pub silhouette_source: String,
    /// Mask PNG (alpha = silhouette); required when the input has
    /// no usable alpha, ignored otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silhouette_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silhouette_sha256: Option<String>,
    /// `"cascade"` or `"prior"`.
    pub face_source: String,
    /// Segmentation model artefact + gate verdict, when the
    /// driver recorded one (free-form, driver-owned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<serde_json::Value>,
    /// Face cascade artefact record (free-form, driver-owned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cascade: Option<serde_json::Value>,
    /// Driver constants echoed into the manifest (free-form).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constants: Option<serde_json::Value>,
    pub layers: Vec<LayerEntry>,
    /// Filled by the audit bin; `None` until the audit has run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<AuditReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputEntry {
    pub file: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
}

/// Per-displacement audit outcome for one movable part.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplacementResult {
    pub dx: i32,
    pub dy: i32,
    pub exposed: u64,
    pub exposed_static: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartAudit {
    pub part: String,
    pub rated_px: i32,
    pub results: Vec<DisplacementResult>,
    pub max_exposed: u64,
    pub pass: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub parts: Vec<PartAudit>,
    pub pass: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    pub errors: Vec<String>,
    pub silhouette_px: u64,
    pub visible_union_px: u64,
    pub canvas: [u32; 2],
}

impl ValidationReport {
    pub fn pass(&self) -> bool {
        self.errors.is_empty()
    }
}

/// A boolean mask over the canvas, row-major.
#[derive(Debug, Clone)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub px: Vec<bool>,
}

impl Mask {
    pub fn new(width: u32, height: u32) -> Mask {
        Mask {
            width,
            height,
            px: vec![false; (width as usize) * (height as usize)],
        }
    }

    pub fn count(&self) -> u64 {
        self.px.iter().filter(|p| **p).count() as u64
    }

    pub fn get(&self, x: i64, y: i64) -> bool {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return false;
        }
        self.px[(y as usize) * (self.width as usize) + (x as usize)]
    }

    pub fn bbox(&self) -> Option<[u32; 4]> {
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut any = false;
        for y in 0..self.height {
            for x in 0..self.width {
                if self.px[(y as usize) * (self.width as usize) + (x as usize)] {
                    any = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if any {
            Some([min_x, min_y, max_x - min_x + 1, max_y - min_y + 1])
        } else {
            None
        }
    }
}

/// A set loaded from disk: manifest plus decoded masks.
pub struct LoadedSet {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub visible: BTreeMap<String, Mask>,
    pub completed: BTreeMap<String, Mask>,
    pub silhouette: Mask,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn load_mask_png(path: &Path, what: &str) -> Result<(Mask, Vec<u8>)> {
    let bytes = std::fs::read(path)
        .map_err(|e| Error(format!("cannot read {what} {}: {e}", path.display())))?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| Error(format!("cannot decode {what} {}: {e}", path.display())))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let mut mask = Mask::new(w, h);
    for (i, p) in img.pixels().enumerate() {
        mask.px[i] = p[3] > ALPHA_THRESHOLD;
    }
    Ok((mask, bytes))
}

fn read_manifest(dir: &Path) -> Result<Manifest> {
    let path = dir.join(MANIFEST_NAME);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| Error(format!("cannot read {}: {e}", path.display())))?;
    serde_json::from_str(&text).map_err(|e| Error(format!("cannot parse {}: {e}", path.display())))
}

/// Load a set from disk, checking only what loading itself needs
/// (files exist and decode). Full checking is [`validate`].
pub fn load_set(dir: &Path) -> Result<LoadedSet> {
    let manifest = read_manifest(dir)?;
    let mut visible = BTreeMap::new();
    let mut completed = BTreeMap::new();
    for layer in &manifest.layers {
        let (vm, _) = load_mask_png(&dir.join(&layer.visible_file), "visible mask")?;
        let (cm, _) = load_mask_png(&dir.join(&layer.file), "layer")?;
        visible.insert(layer.name.clone(), vm);
        completed.insert(layer.name.clone(), cm);
    }
    let silhouette = load_silhouette(dir, &manifest)?;
    Ok(LoadedSet {
        dir: dir.to_path_buf(),
        manifest,
        visible,
        completed,
        silhouette,
    })
}

fn load_silhouette(dir: &Path, manifest: &Manifest) -> Result<Mask> {
    let input_path = dir.join(&manifest.input.file);
    let (input_mask, _) = load_mask_png(&input_path, "input")?;
    let total = u64::from(input_mask.width) * u64::from(input_mask.height);
    let fg = input_mask.count();
    if fg > 0 && fg < total {
        return Ok(input_mask);
    }
    match &manifest.silhouette_file {
        Some(f) => {
            let (m, _) = load_mask_png(&dir.join(f), "silhouette")?;
            Ok(m)
        }
        None => err("input has no usable alpha and manifest records no silhouette_file"),
    }
}

/// Validate a set directory against the `layersplit/1` contract.
/// Collects every error it can find rather than stopping at the
/// first, so one run reports the full defect list.
pub fn validate(dir: &Path) -> ValidationReport {
    let mut errors: Vec<String> = Vec::new();
    let mut report = ValidationReport {
        errors: Vec::new(),
        silhouette_px: 0,
        visible_union_px: 0,
        canvas: [0, 0],
    };
    let manifest = match read_manifest(dir) {
        Ok(m) => m,
        Err(e) => {
            report.errors.push(e.0);
            return report;
        }
    };
    report.canvas = [manifest.input.width, manifest.input.height];
    let (w, h) = (manifest.input.width, manifest.input.height);
    if w == 0 || h == 0 {
        errors.push("input canvas is zero-sized".to_string());
    }
    if manifest.format != FORMAT {
        errors.push(format!(
            "format is {:?}, want {:?}",
            manifest.format, FORMAT
        ));
    }
    // Taxonomy and z-order, exact.
    if manifest.layers.len() != TAXONOMY.len() {
        errors.push(format!(
            "manifest has {} layers, taxonomy has {}",
            manifest.layers.len(),
            TAXONOMY.len()
        ));
    }
    for (i, layer) in manifest.layers.iter().enumerate() {
        if let Some(want) = TAXONOMY.get(i) {
            if layer.name != *want {
                errors.push(format!(
                    "layer at z {i} is {:?}, taxonomy wants {:?}",
                    layer.name, want
                ));
            }
        }
        if layer.z != i as u32 {
            errors.push(format!(
                "layer {:?} records z {}, its position implies z {i}",
                layer.name, layer.z
            ));
        }
    }
    // Input file: present, hash matches.
    match std::fs::read(dir.join(&manifest.input.file)) {
        Ok(bytes) => {
            if sha256_hex(&bytes) != manifest.input.sha256 {
                errors.push("input sha256 does not match manifest".to_string());
            }
        }
        Err(e) => errors.push(format!("input file unreadable: {e}")),
    }
    // Silhouette mask file, when recorded: hash must match.
    if let (Some(f), Some(want)) = (&manifest.silhouette_file, &manifest.silhouette_sha256) {
        match std::fs::read(dir.join(f)) {
            Ok(bytes) => {
                if sha256_hex(&bytes) != *want {
                    errors.push("silhouette sha256 does not match manifest".to_string());
                }
            }
            Err(e) => errors.push(format!("silhouette file unreadable: {e}")),
        }
    }
    // Per-layer files, hashes, canvases, counts, bboxes.
    let mut visible_masks: BTreeMap<String, Mask> = BTreeMap::new();
    for layer in &manifest.layers {
        for (file, want_hash, what) in [
            (&layer.file, &layer.sha256, "layer"),
            (&layer.visible_file, &layer.visible_sha256, "visible mask"),
        ] {
            match std::fs::read(dir.join(file)) {
                Ok(bytes) => {
                    if sha256_hex(&bytes) != *want_hash {
                        errors.push(format!(
                            "layer {:?} {what} sha256 does not match manifest",
                            layer.name
                        ));
                    }
                }
                Err(e) => errors.push(format!(
                    "layer {:?} {what} file unreadable: {e}",
                    layer.name
                )),
            }
        }
        let vis = load_mask_png(&dir.join(&layer.visible_file), "visible mask");
        let comp = load_mask_png(&dir.join(&layer.file), "layer");
        if let (Ok((vm, _)), Ok((cm, _))) = (vis, comp) {
            for (m, what) in [(&vm, "visible"), (&cm, "completed")] {
                if m.width != w || m.height != h {
                    errors.push(format!(
                        "layer {:?} {what} canvas is {}x{}, input canvas is {w}x{h}",
                        layer.name, m.width, m.height
                    ));
                }
            }
            if vm.count() != layer.visible_px {
                errors.push(format!(
                    "layer {:?} visible_px records {}, mask holds {}",
                    layer.name,
                    layer.visible_px,
                    vm.count()
                ));
            }
            if cm.count() != layer.completed_px {
                errors.push(format!(
                    "layer {:?} completed_px records {}, mask holds {}",
                    layer.name,
                    layer.completed_px,
                    cm.count()
                ));
            }
            if vm.bbox() != layer.bbox {
                errors.push(format!(
                    "layer {:?} bbox records {:?}, visible mask bbox is {:?}",
                    layer.name,
                    layer.bbox,
                    vm.bbox()
                ));
            }
            // Visible must be a subset of completed.
            let mut stray = 0u64;
            for i in 0..vm.px.len().min(cm.px.len()) {
                if vm.px[i] && !cm.px[i] {
                    stray += 1;
                }
            }
            if stray > 0 {
                errors.push(format!(
                    "layer {:?} has {stray} visible pixels outside its completed mask",
                    layer.name
                ));
            }
            visible_masks.insert(layer.name.clone(), vm);
        }
    }
    // Pairwise disjoint visible masks; union equals silhouette.
    if w > 0 && h > 0 && visible_masks.len() == manifest.layers.len() {
        let mut union = Mask::new(w, h);
        let mut overlap = 0u64;
        for layer in &manifest.layers {
            if let Some(m) = visible_masks.get(&layer.name) {
                for i in 0..union.px.len() {
                    if m.px[i] {
                        if union.px[i] {
                            overlap += 1;
                        }
                        union.px[i] = true;
                    }
                }
            }
        }
        if overlap > 0 {
            errors.push(format!(
                "visible masks are not pairwise disjoint: {overlap} doubly-owned pixels"
            ));
        }
        report.visible_union_px = union.count();
        match load_silhouette(dir, &manifest) {
            Ok(sil) => {
                report.silhouette_px = sil.count();
                if sil.width != w || sil.height != h {
                    errors.push(format!(
                        "silhouette canvas is {}x{}, input canvas is {w}x{h}",
                        sil.width, sil.height
                    ));
                } else {
                    let mut diff = 0u64;
                    for i in 0..union.px.len() {
                        if union.px[i] != sil.px[i] {
                            diff += 1;
                        }
                    }
                    if diff > 0 {
                        errors.push(format!(
                            "union of visible masks differs from silhouette at {diff} pixels"
                        ));
                    }
                }
            }
            Err(e) => errors.push(e.0),
        }
    }
    report.errors = errors;
    report
}

/// Displacements audited per part class, as (dx, dy) axis moves.
fn displacements(rated: i32) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let steps: &[i32] = if rated >= 24 { &[8, 16, 24] } else { &[8, 16] };
    for s in steps {
        out.push((*s, 0));
        out.push((-*s, 0));
        out.push((0, *s));
        if rated <= 16 {
            // The head group and hair_front are rated ±16 on both
            // axes; arms and accessory move +y only (they hang).
            out.push((0, -*s));
        }
    }
    out
}

/// The movable parts and their rated displacements.
pub fn movable_parts() -> Vec<(String, Vec<String>, i32)> {
    vec![
        ("arm_l".to_string(), vec!["arm_l".to_string()], 24),
        ("arm_r".to_string(), vec!["arm_r".to_string()], 24),
        ("hair_front".to_string(), vec!["hair_front".to_string()], 16),
        (
            "head_group".to_string(),
            HEAD_GROUP.iter().map(|s| s.to_string()).collect(),
            16,
        ),
        ("accessory".to_string(), vec!["accessory".to_string()], 24),
    ]
}

fn union_masks(set: &LoadedSet, names: &[String], from_completed: bool) -> Mask {
    let (w, h) = (set.manifest.input.width, set.manifest.input.height);
    let mut out = Mask::new(w, h);
    for name in names {
        let src = if from_completed {
            set.completed.get(name)
        } else {
            set.visible.get(name)
        };
        if let Some(m) = src {
            for i in 0..out.px.len().min(m.px.len()) {
                if m.px[i] {
                    out.px[i] = true;
                }
            }
        }
    }
    out
}

/// Run the exposure audit on a loaded set.
pub fn audit(set: &LoadedSet) -> AuditReport {
    let (w, h) = (set.manifest.input.width, set.manifest.input.height);
    let all_names: Vec<String> = TAXONOMY.iter().map(|s| s.to_string()).collect();
    let mut parts = Vec::new();
    let mut all_pass = true;
    for (part, members, rated) in movable_parts() {
        let vis = union_masks(set, &members, false);
        let comp = union_masks(set, &members, true);
        let others: Vec<String> = all_names
            .iter()
            .filter(|n| !members.contains(n))
            .cloned()
            .collect();
        let others_comp = union_masks(set, &others, true);
        let mut results = Vec::new();
        let mut max_exposed = 0u64;
        let mut part_pass = true;
        for (dx, dy) in displacements(rated) {
            let mut exposed = 0u64;
            let mut exposed_static = 0u64;
            for y in 0..i64::from(h) {
                for x in 0..i64::from(w) {
                    if !vis.get(x, y) || !set.silhouette.get(x, y) {
                        continue;
                    }
                    let by_others = others_comp.get(x, y);
                    if !by_others {
                        exposed_static += 1;
                    }
                    // Own completed mask translated by (dx, dy)
                    // covers p when p - d is in the completed mask.
                    let by_self = comp.get(x - i64::from(dx), y - i64::from(dy));
                    if !by_others && !by_self {
                        exposed += 1;
                    }
                }
            }
            if exposed > 0 {
                part_pass = false;
            }
            max_exposed = max_exposed.max(exposed);
            results.push(DisplacementResult {
                dx,
                dy,
                exposed,
                exposed_static,
            });
        }
        all_pass = all_pass && part_pass;
        parts.push(PartAudit {
            part,
            rated_px: rated,
            results,
            max_exposed,
            pass: part_pass,
        });
    }
    AuditReport {
        parts,
        pass: all_pass,
    }
}

/// Write an audit report back into the set's manifest on disk.
pub fn record_audit(dir: &Path, report: &AuditReport) -> Result<()> {
    let mut manifest = read_manifest(dir)?;
    manifest.audit = Some(report.clone());
    let text = serde_json::to_string_pretty(&manifest)
        .map_err(|e| Error(format!("cannot serialize manifest: {e}")))?;
    std::fs::write(dir.join(MANIFEST_NAME), text)
        .map_err(|e| Error(format!("cannot write manifest: {e}")))?;
    Ok(())
}
