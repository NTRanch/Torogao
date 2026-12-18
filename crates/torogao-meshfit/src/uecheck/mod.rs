//! uecheck — the Unreal-bound export-conventions checker.
//!
//! Derived 2026-12-10 from two Gumroad run-2 artefacts, under the
//! Owner rulings that GamePrep 3D and Unreal Exporter are
//! ADAPT-AS-ADJUSTED *jointly*: the exporter add-on is not ported;
//! its *conventions* are, as this checker, with GamePrep's demo
//! files as joint evidence of the conventions in practice.
//! Censuses of record: `RUN2-CENSUS-TOOLS-20261210.md` items
//! RUN2-07 (GamePrep 3D) and RUN2-08 (Unreal Exporter) in
//! `~/workspace/gumroad-extraction-decisions-20261209/`.
//!
//! The convention set (each rule cites its evidence; nothing here
//! is asserted from general Unreal folklore):
//!
//! - UE-01 collision-prefix-form — a collision object is a MESH
//!   named with one of the prefixes `UCX_`, `UBX_`, `USP_`, `UCP_`
//!   (Unreal Exporter `CT/Functions.py`: `get_collision_objects`,
//!   `check_if_collision`). A mesh named `UCX…` without the
//!   underscore is not a collision object to the exporter or to
//!   Unreal, so the near-miss form fails here; a collision prefix
//!   on a non-mesh node fails too.
//! - UE-02 ucx-hull-name — convex/KDOP hulls are named
//!   `UCX_<Base>_<NN>`, or `UCX_<Base>_<MODE>-<NN>` for KDOP
//!   hulls, where `<NN>` is a zero-padded two-digit index from 01
//!   (`find_available_collision_name`, CT/Operators.py KDOP
//!   naming) and `<MODE>` is one of DOP6, DOP10X, DOP10Y, DOP10Z,
//!   DOP14, DOP18, DOP26 (the `kdop_mode` enum with underscores
//!   stripped). GamePrep's Unreal5 FBX hulls are exactly
//!   `UCX_<Prop>_01`, `UCX_<Prop>_02`.
//! - UE-03 primitive-collision-name — fitted boxes are
//!   `UBX_<Base>` with no index (`add_box_collision_to_selected`);
//!   spawned primitives are indexed: `UBX_<Base>_<NN>`,
//!   `USP_<Base>_<NN>`, `UCP_<Base>_<NN>` (`spawn_collision`).
//! - UE-04 collision-binding — a collision object's embedded
//!   `<Base>` is the name of the mesh it collides for, and the
//!   collision object is parented to that mesh
//!   (`create_collision_object`, `convex_parent`,
//!   `kdop_parent_to_source`, `copy_transforms_and_parent`;
//!   GamePrep: UCX models are OO-connected to their prop model,
//!   collider nodes are children of the prop node).
//! - UE-05 socket-form — sockets are EMPTY objects named
//!   `SOCKET_…`, parented to their target mesh
//!   (`CT_AddSocketToSelected`; recognition in
//!   `CT/Functions.py` and `UEE/Functions.py`). The generator
//!   produces `SOCKET_<Target>_<NN>` through the shared
//!   `find_available_collision_name` (its literal format yields a
//!   double underscore, `SOCKET__<Target>_<NN>`); both spellings
//!   satisfy this rule, the index and the parenting are the law.
//! - UE-06 root-at-origin — the exporter resets each exported
//!   root object's location to (0, 0, 0) unless the user opts
//!   into keeping transforms (`include_transform`, default off;
//!   README: "positioned at the world origin"). Root nodes must
//!   sit at the origin.
//! - UE-07 ground-pivot — GamePrep's stated export contract:
//!   "ground-plane pivot alignment", the mesh base flush at the
//!   ground plane with the origin at bottom-centre (demo README;
//!   every demo geometry's bounds show min-up exactly 0 and
//!   horizontally centred extents). Root-mesh world bounds must
//!   sit on the ground plane, centred on the origin.
//! - UE-08 fbx-axis-frame — FBX GlobalSettings of an Unreal-bound
//!   file carry UpAxis=1 (Y), FrontAxis=2 (Z), CoordAxis=0 (X),
//!   all signs +1: the exporter's UNREAL_SPACE branch writes
//!   `axis_up='Y'`, `axis_forward='-Z'`, and all three GamePrep
//!   Unreal5 files carry exactly this frame.
//! - UE-09 fbx-unit-scale — FBX GlobalSettings UnitScaleFactor
//!   is 100.0 in all three GamePrep files: the file declares
//!   centimetre delivery for Unreal (the exporter's
//!   BLENDER_SPACE branch converts metres to centimetres for
//!   Unreal; its socket export rescales sockets by 0.01 for the
//!   same reason).
//! - UE-10 collision-no-material — the exporter strips materials
//!   from collision objects before export
//!   (`prepare_collision_to_export` removes material slots), so
//!   a collision mesh carries no material.
//! - UE-11 file-name-binding — the exporter writes each asset to
//!   `<clean object name>.<format>` (`UEE/Functions.py`
//!   `export_object`); every GamePrep demo file's stem equals
//!   its root prop name. The file stem must name the root mesh.
//!
//! Deliberate non-goals, named so the scope is honest: geometric
//! convexity of UCX hulls is not evaluated (the census grain for
//! both artefacts is name/structure level; convexity is Unreal's
//! own import-time concern), and `.blend` structure is not read
//! (GamePrep's showcase blend is evidenced through its exported
//! GLB/FBX siblings, the same props in three formats). The census
//! register's "LOD" mention for the exporter is not borne out by
//! the shipped source — all 13 `.py` files were searched, zero
//! LOD hits — so no LOD convention exists here.
//!
//! Contract: [`check_bytes`] is total — unreadable or
//! unrecognised input yields a [`Report`] with a read error, not
//! an Err. Reports are canonical: conventions in fixed order,
//! findings sorted, so identical input renders byte-identically
//! (the M5 twin-run discipline applied to a checker).

mod fbx;
mod glb;

use std::fmt::Write as _;

/// Whole-file budget for a checked asset (aligned with the
/// crate's GLB intake cap in [`crate::glb`]).
pub const FILE_BYTES_MAX: usize = 512 * 1024 * 1024;

/// Root translations with every component within this distance
/// of zero count as at-origin (file units).
const EPS_ORIGIN: f64 = 1e-6;
/// Ground-plane tolerance for the root mesh's minimum up value.
const EPS_GROUND_ABS: f64 = 1e-4;
/// Horizontal centring tolerance, relative to the axis extent.
const EPS_CENTRE_REL: f64 = 1e-3;
/// The UnitScaleFactor an Unreal-bound FBX declares (UE-09).
const UNIT_SCALE_EXPECTED: f64 = 100.0;
/// Tolerance on the UE-09 comparison.
const EPS_UNIT_SCALE: f64 = 1e-9;

/// The container format a checked asset was read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetFormat {
    /// glTF 2.0 binary (.glb).
    Glb,
    /// Kaydara FBX binary (.fbx).
    Fbx,
}

impl AssetFormat {
    fn label(self) -> &'static str {
        match self {
            AssetFormat::Glb => "glb",
            AssetFormat::Fbx => "fbx",
        }
    }
}

/// What a node is, at the grain the conventions speak about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    /// A node carrying geometry.
    Mesh,
    /// A node carrying no geometry (a socket/empty when named so).
    Empty,
    /// Anything else (armature roots, cameras, …).
    Other,
}

/// An axis-aligned bounding box in file coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    /// Minimum corner.
    pub min: [f64; 3],
    /// Maximum corner.
    pub max: [f64; 3],
}

impl Bounds {
    fn union(self, other: Bounds) -> Bounds {
        let mut min = [0.0; 3];
        let mut max = [0.0; 3];
        for axis in 0..3 {
            min[axis] = self.min[axis].min(other.min[axis]);
            max[axis] = self.max[axis].max(other.max[axis]);
        }
        Bounds { min, max }
    }
}

/// One node of the asset, normalised across GLB and FBX.
#[derive(Debug, Clone)]
pub struct AssetNode {
    /// Node (object/model) name.
    pub name: String,
    /// Mesh / empty / other classification.
    pub kind: NodeKind,
    /// Parent node index, or None for a root.
    pub parent: Option<usize>,
    /// Local translation (identity when absent in the file).
    pub translation: [f64; 3],
    /// True when the node's geometry carries a material.
    pub has_material: bool,
    /// World-space geometry bounds, when the reader could
    /// establish them.
    pub bounds: Option<Bounds>,
    /// Why bounds are absent, when the reader knows (named in
    /// UE-07 findings instead of a bare "missing").
    pub bounds_note: Option<String>,
}

/// FBX GlobalSettings values the conventions read (UE-08/UE-09).
#[derive(Debug, Clone, Copy)]
pub struct FbxGlobals {
    /// UpAxis property (0=X, 1=Y, 2=Z).
    pub up_axis: i64,
    /// UpAxisSign property.
    pub up_axis_sign: i64,
    /// FrontAxis property.
    pub front_axis: i64,
    /// FrontAxisSign property.
    pub front_axis_sign: i64,
    /// CoordAxis property.
    pub coord_axis: i64,
    /// CoordAxisSign property.
    pub coord_axis_sign: i64,
    /// UnitScaleFactor property (centimetre delivery, UE-09).
    pub unit_scale_factor: f64,
}

/// A whole asset, normalised across formats for the engine.
#[derive(Debug, Clone)]
pub struct AssetModel {
    /// The format the asset was read from.
    pub format: AssetFormat,
    /// All nodes, in file order.
    pub nodes: Vec<AssetNode>,
    /// Indices of the root nodes (parent == None), in file order.
    pub roots: Vec<usize>,
    /// FBX globals; None for GLB.
    pub fbx_globals: Option<FbxGlobals>,
}

/// One convention violation: the convention, the offending
/// element (node or file), and what is wrong.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    /// Convention id, e.g. "UE-02".
    pub convention: &'static str,
    /// Offending element name (a node name, or the file name).
    pub element: String,
    /// Human-readable statement of the violation.
    pub detail: String,
}

/// The per-convention outcome line of a report.
#[derive(Debug, Clone, PartialEq)]
pub struct ConventionOutcome {
    /// Convention id, e.g. "UE-02".
    pub id: &'static str,
    /// Convention slug, e.g. "ucx-hull-name".
    pub title: &'static str,
    /// False when the convention does not apply to this format.
    pub applicable: bool,
    /// Number of findings recorded under this convention.
    pub findings: usize,
}

/// The checker's verdict on one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The file name as given (basename used for UE-11).
    pub file_name: String,
    /// The detected format; None when unreadable.
    pub format: Option<AssetFormat>,
    /// Read failure, when the asset could not be read at all.
    pub read_error: Option<String>,
    /// One outcome per convention, in fixed UE-01…UE-11 order.
    pub outcomes: Vec<ConventionOutcome>,
    /// All findings, sorted by (convention, element, detail).
    pub findings: Vec<Finding>,
}

impl Report {
    /// A report for input that could not be read at all.
    pub fn read_error(file_name: &str, detail: String) -> Report {
        Report {
            file_name: file_name.to_string(),
            format: None,
            read_error: Some(detail),
            outcomes: convention_outcomes(None, &[]),
            findings: Vec::new(),
        }
    }

    /// True when the asset read cleanly and no convention fired.
    pub fn passed(&self) -> bool {
        self.read_error.is_none() && self.findings.is_empty()
    }

    /// Render the canonical text report. Identical input renders
    /// byte-identically: fixed convention order, sorted findings,
    /// no timestamps, no paths beyond the given file name.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "uecheck/1");
        let _ = writeln!(out, "file: {}", self.file_name);
        match self.format {
            Some(format) => {
                let _ = writeln!(out, "format: {}", format.label());
            }
            None => {
                let _ = writeln!(out, "format: unreadable");
            }
        }
        if let Some(error) = &self.read_error {
            let _ = writeln!(out, "read-error: {error}");
        }
        let _ = writeln!(
            out,
            "verdict: {}",
            if self.passed() { "PASS" } else { "FAIL" }
        );
        for outcome in &self.outcomes {
            if !outcome.applicable {
                let _ = writeln!(out, "{} {}: N/A", outcome.id, outcome.title);
            } else if outcome.findings == 0 {
                let _ = writeln!(out, "{} {}: PASS", outcome.id, outcome.title);
            } else {
                let _ = writeln!(
                    out,
                    "{} {}: FAIL ({} findings)",
                    outcome.id, outcome.title, outcome.findings
                );
            }
        }
        let _ = writeln!(out, "findings: {}", self.findings.len());
        for finding in &self.findings {
            let _ = writeln!(
                out,
                "- [{}] {}: {}",
                finding.convention, finding.element, finding.detail
            );
        }
        out
    }
}

/// The convention table: (id, title, formats it applies to).
/// The fixed order of this table is the report's order.
const CONVENTIONS: [(&str, &str, bool, bool); 11] = [
    // (id, title, applies-to-glb, applies-to-fbx)
    ("UE-01", "collision-prefix-form", true, true),
    ("UE-02", "ucx-hull-name", true, true),
    ("UE-03", "primitive-collision-name", true, true),
    ("UE-04", "collision-binding", true, true),
    ("UE-05", "socket-form", true, true),
    ("UE-06", "root-at-origin", true, true),
    ("UE-07", "ground-pivot", true, true),
    ("UE-08", "fbx-axis-frame", false, true),
    ("UE-09", "fbx-unit-scale", false, true),
    ("UE-10", "collision-no-material", true, true),
    ("UE-11", "file-name-binding", true, true),
];

fn convention_outcomes(
    format: Option<AssetFormat>,
    findings: &[Finding],
) -> Vec<ConventionOutcome> {
    CONVENTIONS
        .iter()
        .map(|&(id, title, on_glb, on_fbx)| {
            let applicable = match format {
                Some(AssetFormat::Glb) => on_glb,
                Some(AssetFormat::Fbx) => on_fbx,
                None => false,
            };
            ConventionOutcome {
                id,
                title,
                applicable,
                findings: findings.iter().filter(|f| f.convention == id).count(),
            }
        })
        .collect()
}

/// Check one asset's bytes against the convention set.
///
/// `file_name` is used for display and for UE-11 (its stem must
/// name the root mesh); pass the basename. Total: any read
/// failure becomes a report with `read_error` set.
pub fn check_bytes(file_name: &str, bytes: &[u8]) -> Report {
    if bytes.len() > FILE_BYTES_MAX {
        return Report::read_error(
            file_name,
            format!(
                "file is {} bytes, over the {FILE_BYTES_MAX}-byte budget",
                bytes.len()
            ),
        );
    }
    let model = if bytes.starts_with(b"glTF") {
        glb::read(bytes)
    } else if bytes.starts_with(b"Kaydara FBX Binary") {
        fbx::read(bytes)
    } else {
        return Report::read_error(
            file_name,
            "unrecognised container: neither GLB nor FBX binary magic".to_string(),
        );
    };
    let model = match model {
        Ok(model) => model,
        Err(detail) => return Report::read_error(file_name, detail),
    };
    let mut findings = Vec::new();
    check_collision_forms(&model, &mut findings);
    check_collision_binding(&model, &mut findings);
    check_sockets(&model, &mut findings);
    check_root_at_origin(&model, &mut findings);
    check_ground_pivot(&model, &mut findings);
    check_fbx_globals(&model, file_name, &mut findings);
    check_collision_materials(&model, &mut findings);
    check_file_name(file_name, &model, &mut findings);
    findings.sort_by(|a, b| {
        (a.convention, a.element.as_str(), a.detail.as_str()).cmp(&(
            b.convention,
            b.element.as_str(),
            b.detail.as_str(),
        ))
    });
    Report {
        file_name: file_name.to_string(),
        format: Some(model.format),
        read_error: None,
        outcomes: convention_outcomes(Some(model.format), &findings),
        findings,
    }
}

fn push(findings: &mut Vec<Finding>, convention: &'static str, element: &str, detail: String) {
    findings.push(Finding {
        convention,
        element: element.to_string(),
        detail,
    });
}

// ----------------------------------------------------------------
// Name forms (UE-01 … UE-03, UE-05)
// ----------------------------------------------------------------

/// The collision prefixes of UE-01.
const COLLISION_PREFIXES: [&str; 4] = ["UCX_", "UBX_", "USP_", "UCP_"];

fn collision_prefix(name: &str) -> Option<&'static str> {
    COLLISION_PREFIXES
        .iter()
        .find(|prefix| name.starts_with(**prefix))
        .copied()
}

/// True when the name starts with a collision stem (UCX, UBX,
/// USP, UCP) but not with the underscored prefix — the near-miss
/// form of UE-01.
fn near_miss_prefix(name: &str) -> bool {
    ["UCX", "UBX", "USP", "UCP"]
        .iter()
        .any(|stem| name.starts_with(stem))
        && collision_prefix(name).is_none()
}

/// Split a trailing `_<NN>` index off `rest`, validating the
/// index: exactly two ASCII digits, value 01…=99 (the generator
/// numbers from 1). Returns the base before the index.
fn split_index(rest: &str) -> Option<&str> {
    let bytes = rest.as_bytes();
    if bytes.len() < 4 {
        return None;
    }
    let (head, tail) = rest.split_at(rest.len() - 3);
    let tail = tail.as_bytes();
    if tail[0] != b'_' || !tail[1].is_ascii_digit() || !tail[2].is_ascii_digit() {
        return None;
    }
    if tail[1] == b'0' && tail[2] == b'0' {
        return None;
    }
    if head.is_empty() {
        return None;
    }
    Some(head)
}

/// KDOP mode names as the generator writes them (the
/// `kdop_mode` enum with underscores stripped).
const KDOP_MODES: [&str; 7] = [
    "DOP6", "DOP10X", "DOP10Y", "DOP10Z", "DOP14", "DOP18", "DOP26",
];

/// The base name a UCX hull's name encodes, when the name is
/// well-formed: `UCX_<Base>_<NN>` or the KDOP form
/// `UCX_<Base>_<MODE>-<NN>`.
fn ucx_base(name: &str) -> Option<String> {
    let rest = name.strip_prefix("UCX_")?;
    // KDOP form first: <Base>_<MODE>-<NN>.
    if let Some(dash) = rest.rfind('-') {
        let (head, nn) = rest.split_at(dash);
        let nn = &nn[1..];
        if nn.len() == 2 && nn.bytes().all(|b| b.is_ascii_digit()) && nn != "00" {
            if let Some(under) = head.rfind('_') {
                let mode = &head[under + 1..];
                if KDOP_MODES.contains(&mode) && under > 0 {
                    return Some(head[..under].to_string());
                }
            }
        }
    }
    split_index(rest).map(str::to_string)
}

/// The base-name candidates a UBX/USP/UCP name encodes. UBX has
/// two generator forms (fitted: no index; spawned: indexed), so
/// both parses are candidates; USP/UCP are always indexed.
fn primitive_bases(name: &str) -> Option<Vec<String>> {
    if let Some(rest) = name.strip_prefix("UBX_") {
        if rest.is_empty() {
            return None;
        }
        let mut bases = vec![rest.to_string()];
        if let Some(indexed) = split_index(rest) {
            bases.push(indexed.to_string());
        }
        return Some(bases);
    }
    for prefix in ["USP_", "UCP_"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return split_index(rest).map(|base| vec![base.to_string()]);
        }
    }
    None
}

/// UE-01 … UE-03: collision name forms.
fn check_collision_forms(model: &AssetModel, findings: &mut Vec<Finding>) {
    for node in &model.nodes {
        let name = node.name.as_str();
        match node.kind {
            NodeKind::Mesh => {
                if let Some(prefix) = collision_prefix(name) {
                    match prefix {
                        "UCX_" => {
                            if ucx_base(name).is_none() {
                                push(findings, "UE-02", name, "UCX hull name is neither UCX_<Base>_<NN> nor UCX_<Base>_<MODE>-<NN> with a KDOP mode".to_string());
                            }
                        }
                        _ => {
                            if primitive_bases(name).is_none() {
                                push(findings, "UE-03", name, "primitive collision name is not UBX_<Base>[_<NN>] / USP_<Base>_<NN> / UCP_<Base>_<NN>".to_string());
                            }
                        }
                    }
                } else if near_miss_prefix(name) {
                    push(findings, "UE-01", name, "name starts with a collision stem but not the underscored prefix; the exporter and Unreal will not treat it as collision".to_string());
                }
            }
            _ => {
                if collision_prefix(name).is_some() {
                    push(
                        findings,
                        "UE-01",
                        name,
                        "collision-prefixed name on a non-mesh node; collision objects are meshes"
                            .to_string(),
                    );
                }
            }
        }
    }
}

// ----------------------------------------------------------------
// Binding (UE-04) and sockets (UE-05)
// ----------------------------------------------------------------

/// Index of the plain mesh node named `name`, when one exists.
fn plain_mesh_named(model: &AssetModel, name: &str) -> Option<usize> {
    model.nodes.iter().position(|node| {
        node.kind == NodeKind::Mesh && node.name == name && collision_prefix(&node.name).is_none()
    })
}

fn check_collision_binding(model: &AssetModel, findings: &mut Vec<Finding>) {
    for node in &model.nodes {
        if node.kind != NodeKind::Mesh {
            continue;
        }
        let Some(prefix) = collision_prefix(&node.name) else {
            continue;
        };
        let bases: Vec<String> = if prefix == "UCX_" {
            ucx_base(&node.name).into_iter().collect()
        } else {
            primitive_bases(&node.name).unwrap_or_default()
        };
        if bases.is_empty() {
            // The form failure is already recorded (UE-02/UE-03);
            // there is no base to bind against.
            continue;
        }
        let bound = node.parent.is_some()
            && bases
                .iter()
                .any(|base| plain_mesh_named(model, base) == node.parent);
        if !bound {
            push(
                findings,
                "UE-04",
                &node.name,
                format!(
                    "collision name encodes base(s) [{}] but the node is not parented to a plain mesh of that name",
                    bases.join(", ")
                ),
            );
        }
    }
}

fn check_sockets(model: &AssetModel, findings: &mut Vec<Finding>) {
    for node in &model.nodes {
        if !node.name.starts_with("SOCKET_") {
            continue;
        }
        if node.kind != NodeKind::Empty {
            push(
                findings,
                "UE-05",
                &node.name,
                "socket-named node is not an empty; sockets are empties".to_string(),
            );
            continue;
        }
        // Generator form: SOCKET_<Base>_<NN>, written through the
        // shared naming helper whose literal format yields
        // SOCKET__<Base>_<NN>; both spellings are accepted.
        let rest = node.name.strip_prefix("SOCKET_").unwrap_or_default();
        let rest = rest.strip_prefix('_').unwrap_or(rest);
        let base = split_index(rest);
        match base {
            Some(base) => {
                if plain_mesh_named(model, base) != node.parent || node.parent.is_none() {
                    push(
                        findings,
                        "UE-05",
                        &node.name,
                        format!("socket encodes target mesh {base:?} but is not parented to it"),
                    );
                }
            }
            None => {
                push(
                    findings,
                    "UE-05",
                    &node.name,
                    "socket name is not SOCKET_<Target>_<NN> with a two-digit index".to_string(),
                );
            }
        }
    }
}

// ----------------------------------------------------------------
// Placement (UE-06, UE-07)
// ----------------------------------------------------------------

fn check_root_at_origin(model: &AssetModel, findings: &mut Vec<Finding>) {
    for &root in &model.roots {
        let node = &model.nodes[root];
        if node.translation.iter().any(|c| c.abs() > EPS_ORIGIN) {
            push(
                findings,
                "UE-06",
                &node.name,
                format!(
                    "root node translation {:?} is not the origin; the exporter resets exported roots to (0, 0, 0)",
                    node.translation
                ),
            );
        }
    }
}

fn check_ground_pivot(model: &AssetModel, findings: &mut Vec<Finding>) {
    let up: usize = match model.format {
        AssetFormat::Glb => 1,
        AssetFormat::Fbx => match model.fbx_globals {
            Some(globals) if (0..=2).contains(&globals.up_axis) => globals.up_axis as usize,
            _ => 1,
        },
    };
    for &root in &model.roots {
        let node = &model.nodes[root];
        if node.kind != NodeKind::Mesh {
            continue;
        }
        let Some(bounds) = node.bounds else {
            let why = node
                .bounds_note
                .clone()
                .unwrap_or_else(|| "no geometry bounds recorded".to_string());
            push(
                findings,
                "UE-07",
                &node.name,
                format!("ground pivot unverifiable: {why}"),
            );
            continue;
        };
        if bounds.min[up].abs() > EPS_GROUND_ABS {
            push(
                findings,
                "UE-07",
                &node.name,
                format!(
                    "geometry base sits at up={} instead of flush on the ground plane (0)",
                    bounds.min[up]
                ),
            );
        }
        for axis in 0..3 {
            if axis == up {
                continue;
            }
            let centre = (bounds.min[axis] + bounds.max[axis]) / 2.0;
            let extent = bounds.max[axis] - bounds.min[axis];
            let tol = EPS_GROUND_ABS + EPS_CENTRE_REL * extent;
            if centre.abs() > tol {
                push(
                    findings,
                    "UE-07",
                    &node.name,
                    format!(
                        "geometry is off-centre on axis {axis}: centre {centre} outside tolerance {tol} (origin must be bottom-centre)"
                    ),
                );
            }
        }
    }
}

// ----------------------------------------------------------------
// FBX globals (UE-08, UE-09), materials (UE-10), file name (UE-11)
// ----------------------------------------------------------------

fn check_fbx_globals(model: &AssetModel, file_name: &str, findings: &mut Vec<Finding>) {
    if model.format != AssetFormat::Fbx {
        return;
    }
    let element = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let Some(globals) = model.fbx_globals else {
        push(
            findings,
            "UE-08",
            element,
            "FBX carries no GlobalSettings block".to_string(),
        );
        push(
            findings,
            "UE-09",
            element,
            "FBX carries no GlobalSettings block; no UnitScaleFactor is declared".to_string(),
        );
        return;
    };
    let frame = (
        globals.up_axis,
        globals.up_axis_sign,
        globals.front_axis,
        globals.front_axis_sign,
        globals.coord_axis,
        globals.coord_axis_sign,
    );
    if frame != (1, 1, 2, 1, 0, 1) {
        push(
            findings,
            "UE-08",
            element,
            format!(
                "FBX axis frame (up, up sign, front, front sign, coord, coord sign) is {frame:?}, expected (1, 1, 2, 1, 0, 1) — Y-up, Z-front, X-coord"
            ),
        );
    }
    if (globals.unit_scale_factor - UNIT_SCALE_EXPECTED).abs() > EPS_UNIT_SCALE {
        push(
            findings,
            "UE-09",
            element,
            format!(
                "FBX UnitScaleFactor is {}, expected {UNIT_SCALE_EXPECTED} (centimetre delivery for Unreal)",
                globals.unit_scale_factor
            ),
        );
    }
}

fn check_collision_materials(model: &AssetModel, findings: &mut Vec<Finding>) {
    for node in &model.nodes {
        if node.kind == NodeKind::Mesh
            && collision_prefix(&node.name).is_some()
            && node.has_material
        {
            push(
                findings,
                "UE-10",
                &node.name,
                "collision mesh carries a material; the exporter strips collision materials before export".to_string(),
            );
        }
    }
}

/// Blender's `bpy.path.clean_name`, approximated: characters
/// outside [A-Za-z0-9._-] become underscores.
fn clean_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn check_file_name(file_name: &str, model: &AssetModel, findings: &mut Vec<Finding>) {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = match base.rfind('.') {
        Some(dot) if dot > 0 => &base[..dot],
        _ => base,
    };
    let root_mesh = model
        .roots
        .iter()
        .map(|&root| &model.nodes[root])
        .find(|node| node.kind == NodeKind::Mesh);
    match root_mesh {
        None => push(
            findings,
            "UE-11",
            base,
            "asset has no root mesh node for the file name to bind to".to_string(),
        ),
        Some(node) => {
            if stem != node.name && clean_name(&node.name) != stem {
                push(
                    findings,
                    "UE-11",
                    base,
                    format!(
                        "file stem {stem:?} does not name the root mesh {:?} (the exporter writes <object name>.<format>)",
                        node.name
                    ),
                );
            }
        }
    }
}
