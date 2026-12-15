//! Registered reference targets: the build-target registry for the
//! matched-pose audit suite ([`crate::ref_audit`]).
//!
//! Mechanism (clean-room adaptation of the registered-sheet pattern):
//! before a puppet build is judged, its reference targets are
//! registered *as data* — a face-angle sheet (a yaw × pitch grid), an
//! expression sheet (named states, per-feature expected deltas, and
//! registered state transitions with expected dynamics), and gesture
//! sheets (key poses with an expected per-plane draw order). Every
//! target carries an adoption flag and a note, mirroring the
//! adopted/excluded discipline of a lane's sheet notes: an excluded
//! target produces no audit rows, an adopted one must be measured or
//! reported missing. Provenance is a list of source artefacts with
//! SHA-256 hashes, so a registry can be checked against the files it
//! was derived from, and the registry itself carries a freeze digest
//! over its canonical serialization.
//!
//! Dual usability: the registry is hand-editable JSON (a human can
//! move a tolerance or flip an adoption flag in a text editor), and
//! [`Registry::render_sheet`] renders it as a plain-text sheet for
//! review. The code surface ([`Registry::parse`], [`Registry::validate`],
//! [`Registry::freeze_digest`]) is exact and total: malformed input is
//! a typed [`RegistryError`], never a panic.
//!
//! Bounds: every collection is capped (see the `*_MAX` constants);
//! names and notes are length-capped; every float must be finite.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;

/// Wire schema identifier for a registry document.
pub const REGISTRY_SCHEMA: &str = "torogao-ref-target-registry/1";

/// Maximum provenance entries in one registry.
pub const PROVENANCE_MAX: usize = 64;
/// Maximum targets in the face-angle sheet.
pub const ANGLE_TARGETS_MAX: usize = 256;
/// Maximum states in the expression sheet.
pub const EXPRESSION_STATES_MAX: usize = 64;
/// Maximum feature deltas across the whole expression sheet.
pub const FEATURE_DELTAS_MAX: usize = 1024;
/// Maximum registered transitions in the expression sheet.
pub const TRANSITIONS_MAX: usize = 256;
/// Maximum gesture sheets in one registry.
pub const GESTURE_SHEETS_MAX: usize = 16;
/// Maximum poses across all gesture sheets.
pub const GESTURE_POSES_MAX: usize = 256;
/// Maximum planes (parts) in one pose's draw order.
pub const DRAW_ORDER_PLANES_MAX: usize = 128;
/// Maximum length of an identifier or name, in bytes.
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum length of a free-text note, in bytes.
pub const NOTE_BYTES_MAX: usize = 1024;

/// A tolerance around a target value, in the motion-bar/1 shape:
/// `{"rel": 0.02}` or `{"abs": 0.5}`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Tolerance {
    /// Relative tolerance: pass when `|measured - target| <= rel * |target|`.
    Rel(f64),
    /// Absolute tolerance: pass when `|measured - target| <= abs`.
    Abs(f64),
}

impl Tolerance {
    /// The half-width of the pass band around `target`.
    pub fn band(self, target: f64) -> f64 {
        match self {
            Tolerance::Rel(rel) => rel * target.abs(),
            Tolerance::Abs(abs) => abs,
        }
    }

    /// True when `measured` lies inside the pass band around `target`.
    pub fn accepts(self, target: f64, measured: f64) -> bool {
        (measured - target).abs() <= self.band(target)
    }

    fn value(self) -> f64 {
        match self {
            Tolerance::Rel(v) | Tolerance::Abs(v) => v,
        }
    }
}

/// A value the registry commits to, with the tolerance an audit
/// scores against.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisteredQuantity {
    /// The expected value, in the quantity's documented unit.
    pub target: f64,
    /// The pass band around the target.
    pub tolerance: Tolerance,
}

/// One source artefact a registry was derived from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRef {
    /// Path or label of the source artefact, as recorded by the lane.
    pub path: String,
    /// Lowercase hex SHA-256 of the source artefact.
    pub sha256: String,
    /// What the source contributed (e.g. "authored timeline").
    pub role: String,
}

/// Adoption state of one registered target: adopted targets are
/// audited; excluded targets are kept on record with the reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adoption {
    /// True when the target is in force for audits.
    pub adopted: bool,
    /// Why: what was adopted, where it applies, or what was excluded.
    pub note: String,
}

/// One cell of the face-angle sheet: the head at (`yaw_deg`,
/// `pitch_deg`), with the face travel the build is expected to show
/// when it reaches that angle from neutral.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceAngleTarget {
    /// Unique target id within the registry.
    pub id: String,
    /// Yaw in degrees; negative is screen-left.
    pub yaw_deg: f64,
    /// Pitch in degrees; positive looks up.
    pub pitch_deg: f64,
    /// Expected face-centroid travel from the neutral cell, in the
    /// candidate's face-travel channel unit (native px by convention).
    pub expected_travel: RegisteredQuantity,
    /// Adoption state of this cell.
    pub adoption: Adoption,
}

/// The face-angle sheet: a grid of angle targets over one frame size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceAngleSheet {
    /// Canvas width in px the targets were registered against.
    pub frame_width_px: u32,
    /// Canvas height in px the targets were registered against.
    pub frame_height_px: u32,
    /// The grid cells, in reading order (top row first).
    pub targets: Vec<FaceAngleTarget>,
}

/// One feature's expected change between two expression states, on a
/// named candidate channel (e.g. the `blush` channel of a pose set).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureDelta {
    /// Feature name (e.g. "blush", "mouth_open").
    pub feature: String,
    /// Candidate channel the delta is measured on.
    pub channel: String,
    /// State the delta is measured from.
    pub from_state: String,
    /// State the delta is measured to (the owning state).
    pub to_state: String,
    /// Expected mean channel change, `to_state` minus `from_state`.
    pub expected_delta: RegisteredQuantity,
    /// Adoption state of this delta check.
    pub adoption: Adoption,
}

/// One named expression state on the expression sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpressionState {
    /// State name, matching the candidate's state-series labels.
    pub name: String,
    /// Adoption state of this state.
    pub adoption: Adoption,
}

/// A registered transition between two expression states, with the
/// dynamics the build is expected to show on the face channel. This
/// is the registration that lets the audit *derive* the
/// face-transition rows instead of presupposing them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisteredTransition {
    /// Unique transition id within the registry.
    pub id: String,
    /// State the transition leaves.
    pub from_state: String,
    /// State the transition enters.
    pub to_state: String,
    /// Row-name prefix for the three transition rows
    /// (`<prefix>_rise_10_90_ms`, `<prefix>_onset_to_settle_ms`,
    /// `<prefix>_overshoot_ratio`). Unique across the registry.
    pub row_prefix: String,
    /// Expected 10–90% rise time of the face channel, in ms.
    pub expected_rise_10_90_ms: RegisteredQuantity,
    /// Expected onset-to-settle time, in ms.
    pub expected_onset_to_settle_ms: RegisteredQuantity,
    /// Expected overshoot past the new level, as a ratio of travel.
    pub expected_overshoot_ratio: RegisteredQuantity,
    /// Expected onset time of the transition, in ms from clip start,
    /// when the take's timing is part of the registration. Recorded
    /// in the report's `face_order` sidecar; not itself a row.
    pub expected_onset_ms: Option<f64>,
    /// Adoption state of this transition.
    pub adoption: Adoption,
}

/// The expression sheet: states, their feature deltas, the registered
/// transitions between them, and the expected held fraction of the
/// face channel over a take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpressionSheet {
    /// The registered states, in take order.
    pub states: Vec<ExpressionState>,
    /// Per-feature expected deltas (may be empty).
    pub feature_deltas: Vec<FeatureDelta>,
    /// Registered transitions (may be empty).
    pub transitions: Vec<RegisteredTransition>,
    /// Expected fraction of the take the face channel is held
    /// (frame-to-frame change within the audit's hold epsilon).
    pub expected_held_fraction: Option<RegisteredQuantity>,
}

/// One key pose on a gesture sheet, with the draw order the build is
/// expected to keep while the pose holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GesturePose {
    /// Unique pose id within the registry.
    pub id: String,
    /// Display name (e.g. "wave: palm out").
    pub name: String,
    /// Candidate state label the pose is bound to, when the pose only
    /// applies while a state holds. `None` applies the pose to every
    /// frame of the take.
    pub state: Option<String>,
    /// Expected draw order, back to front, as plane/part ids.
    pub draw_order: Vec<String>,
    /// Adoption state of this pose.
    pub adoption: Adoption,
}

/// One gesture sheet: a named family of key poses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GestureSheet {
    /// Unique sheet id within the registry.
    pub id: String,
    /// The sheet's key poses, in take order.
    pub poses: Vec<GesturePose>,
}

/// A reference-target registry document (`torogao-ref-target-registry/1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    /// Must equal [`REGISTRY_SCHEMA`].
    pub schema: String,
    /// Registry identifier (unique per build under audit).
    pub registry_id: String,
    /// Subject the targets describe.
    pub subject: String,
    /// Who registered the targets (lane or person of record).
    pub registered_by: String,
    /// When, as an ISO-8601 date or datetime string.
    pub registered_at: String,
    /// Source artefacts the targets were derived from, with hashes.
    pub provenance: Vec<SourceRef>,
    /// The face-angle sheet, when angle targets are registered.
    pub face_angle_sheet: Option<FaceAngleSheet>,
    /// The expression sheet, when expression targets are registered.
    pub expression_sheet: Option<ExpressionSheet>,
    /// Gesture sheets (may be empty).
    pub gesture_sheets: Vec<GestureSheet>,
    /// Freeze digest over the canonical serialization with this field
    /// cleared; see [`Registry::freeze_digest`].
    pub digest: Option<String>,
}

/// Why a registry document was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// The JSON did not parse or did not match the schema shape.
    Parse(String),
    /// `schema` was not [`REGISTRY_SCHEMA`].
    SchemaMismatch(String),
    /// A collection exceeded its named bound.
    TooMany {
        /// Which collection.
        what: &'static str,
        /// How many entries it carried.
        count: usize,
        /// The bound it exceeded.
        max: usize,
    },
    /// An identifier appeared twice where uniqueness is required.
    DuplicateId(String),
    /// A name or note was empty or over its byte bound.
    BadName {
        /// Which field.
        what: &'static str,
    },
    /// A hash was not 64 lowercase hex characters.
    BadHash(String),
    /// A float was NaN or infinite where a finite value is required.
    NonFinite {
        /// Which field.
        what: &'static str,
    },
    /// A tolerance was negative or non-finite.
    BadTolerance {
        /// Which quantity.
        what: &'static str,
    },
    /// A quantity was out of its meaningful range (angle, travel, fraction).
    OutOfRange {
        /// Which field.
        what: &'static str,
        /// The offending value, formatted.
        value: String,
    },
    /// A transition or delta named a state the sheet does not register.
    UnknownState(String),
    /// The embedded digest did not match the recomputed freeze digest.
    DigestMismatch {
        /// Digest recorded in the document.
        recorded: String,
        /// Digest recomputed over the document.
        computed: String,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::Parse(msg) => write!(f, "registry parse failed: {msg}"),
            RegistryError::SchemaMismatch(found) => {
                write!(
                    f,
                    "registry schema mismatch: found {found:?}, want {REGISTRY_SCHEMA:?}"
                )
            }
            RegistryError::TooMany { what, count, max } => {
                write!(f, "registry {what} count {count} exceeds bound {max}")
            }
            RegistryError::DuplicateId(id) => write!(f, "duplicate registry id: {id}"),
            RegistryError::BadName { what } => {
                write!(f, "registry {what} is empty or over its byte bound")
            }
            RegistryError::BadHash(hash) => {
                write!(f, "provenance hash is not 64 lowercase hex chars: {hash}")
            }
            RegistryError::NonFinite { what } => write!(f, "registry {what} must be finite"),
            RegistryError::BadTolerance { what } => {
                write!(f, "registry {what} tolerance must be finite and >= 0")
            }
            RegistryError::OutOfRange { what, value } => {
                write!(f, "registry {what} out of range: {value}")
            }
            RegistryError::UnknownState(name) => {
                write!(f, "registry names unregistered state: {name}")
            }
            RegistryError::DigestMismatch { recorded, computed } => {
                write!(
                    f,
                    "registry digest mismatch: recorded {recorded}, computed {computed}"
                )
            }
        }
    }
}

impl std::error::Error for RegistryError {}

/// Claim `id` in the registry-wide id set: well-formed and not
/// already claimed. (A free function, not a closure over the set —
/// a closure cannot express the shared lifetime.)
fn claim_id<'a>(ids: &mut BTreeSet<&'a str>, id: &'a str) -> Result<(), RegistryError> {
    check_name("id", id)?;
    if !ids.insert(id) {
        return Err(RegistryError::DuplicateId(id.to_string()));
    }
    Ok(())
}

fn check_name(what: &'static str, text: &str) -> Result<(), RegistryError> {
    if text.is_empty() || text.len() > NAME_BYTES_MAX {
        return Err(RegistryError::BadName { what });
    }
    Ok(())
}

fn check_note(text: &str) -> Result<(), RegistryError> {
    if text.len() > NOTE_BYTES_MAX {
        return Err(RegistryError::BadName { what: "note" });
    }
    Ok(())
}

fn check_finite(what: &'static str, value: f64) -> Result<(), RegistryError> {
    if !value.is_finite() {
        return Err(RegistryError::NonFinite { what });
    }
    Ok(())
}

fn check_quantity(what: &'static str, quantity: &RegisteredQuantity) -> Result<(), RegistryError> {
    check_finite(what, quantity.target)?;
    let tol = quantity.tolerance.value();
    if !tol.is_finite() || tol < 0.0 {
        return Err(RegistryError::BadTolerance { what });
    }
    Ok(())
}

fn check_adoption(adoption: &Adoption) -> Result<(), RegistryError> {
    check_note(&adoption.note)
}

fn is_lower_hex_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Registry {
    /// Parse and validate a registry document from JSON text.
    ///
    /// Failure is a typed [`RegistryError`]; a document that parses
    /// but carries a `digest` that does not match its contents is
    /// refused with [`RegistryError::DigestMismatch`].
    pub fn parse(text: &str) -> Result<Registry, RegistryError> {
        let registry: Registry =
            serde_json::from_str(text).map_err(|e| RegistryError::Parse(e.to_string()))?;
        registry.validate()?;
        if let Some(recorded) = &registry.digest {
            let computed = registry.freeze_digest();
            if recorded != &computed {
                return Err(RegistryError::DigestMismatch {
                    recorded: recorded.clone(),
                    computed,
                });
            }
        }
        Ok(registry)
    }

    /// Serialize to JSON text (compact; key order is the struct's
    /// field order, which is part of the format).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("registry serialization cannot fail")
    }

    /// The freeze digest: SHA-256 over the canonical serialization
    /// (object keys sorted, this document's `digest` field cleared).
    /// Two documents with equal contents have equal digests.
    pub fn freeze_digest(&self) -> String {
        let mut cleared = self.clone();
        cleared.digest = None;
        let value = serde_json::to_value(&cleared).expect("registry serialization cannot fail");
        let canonical = canonical_json(&value);
        let mut hasher = Sha256::new();
        hasher.update(canonical.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    /// Validate every structural rule of the format. Called by
    /// [`Registry::parse`]; also available for documents built in code.
    pub fn validate(&self) -> Result<(), RegistryError> {
        if self.schema != REGISTRY_SCHEMA {
            return Err(RegistryError::SchemaMismatch(self.schema.clone()));
        }
        check_name("registry_id", &self.registry_id)?;
        check_name("subject", &self.subject)?;
        if self.provenance.len() > PROVENANCE_MAX {
            return Err(RegistryError::TooMany {
                what: "provenance",
                count: self.provenance.len(),
                max: PROVENANCE_MAX,
            });
        }
        for source in &self.provenance {
            check_name("provenance path", &source.path)?;
            check_name("provenance role", &source.role)?;
            if !is_lower_hex_sha256(&source.sha256) {
                return Err(RegistryError::BadHash(source.sha256.clone()));
            }
        }
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        if let Some(sheet) = &self.face_angle_sheet {
            if sheet.targets.len() > ANGLE_TARGETS_MAX {
                return Err(RegistryError::TooMany {
                    what: "face-angle targets",
                    count: sheet.targets.len(),
                    max: ANGLE_TARGETS_MAX,
                });
            }
            if sheet.frame_width_px == 0 || sheet.frame_height_px == 0 {
                return Err(RegistryError::OutOfRange {
                    what: "face-angle frame size",
                    value: format!("{}x{}", sheet.frame_width_px, sheet.frame_height_px),
                });
            }
            for target in &sheet.targets {
                claim_id(&mut ids, &target.id)?;
                check_adoption(&target.adoption)?;
                check_finite("yaw_deg", target.yaw_deg)?;
                check_finite("pitch_deg", target.pitch_deg)?;
                if !(-180.0..=180.0).contains(&target.yaw_deg) {
                    return Err(RegistryError::OutOfRange {
                        what: "yaw_deg",
                        value: target.yaw_deg.to_string(),
                    });
                }
                if !(-90.0..=90.0).contains(&target.pitch_deg) {
                    return Err(RegistryError::OutOfRange {
                        what: "pitch_deg",
                        value: target.pitch_deg.to_string(),
                    });
                }
                check_quantity("expected_travel", &target.expected_travel)?;
                if target.expected_travel.target < 0.0 {
                    return Err(RegistryError::OutOfRange {
                        what: "expected_travel",
                        value: target.expected_travel.target.to_string(),
                    });
                }
            }
        }
        if let Some(sheet) = &self.expression_sheet {
            self.validate_expression_sheet(sheet, &mut ids)?;
        }
        if self.gesture_sheets.len() > GESTURE_SHEETS_MAX {
            return Err(RegistryError::TooMany {
                what: "gesture sheets",
                count: self.gesture_sheets.len(),
                max: GESTURE_SHEETS_MAX,
            });
        }
        let mut pose_count = 0usize;
        for sheet in &self.gesture_sheets {
            claim_id(&mut ids, &sheet.id)?;
            for pose in &sheet.poses {
                pose_count += 1;
                if pose_count > GESTURE_POSES_MAX {
                    return Err(RegistryError::TooMany {
                        what: "gesture poses",
                        count: pose_count,
                        max: GESTURE_POSES_MAX,
                    });
                }
                claim_id(&mut ids, &pose.id)?;
                check_name("pose name", &pose.name)?;
                check_adoption(&pose.adoption)?;
                if pose.draw_order.is_empty() || pose.draw_order.len() > DRAW_ORDER_PLANES_MAX {
                    return Err(RegistryError::TooMany {
                        what: "draw-order planes",
                        count: pose.draw_order.len(),
                        max: DRAW_ORDER_PLANES_MAX,
                    });
                }
                let mut planes: BTreeSet<&str> = BTreeSet::new();
                for plane in &pose.draw_order {
                    check_name("plane id", plane)?;
                    if !planes.insert(plane.as_str()) {
                        return Err(RegistryError::DuplicateId(plane.clone()));
                    }
                }
            }
        }
        Ok(())
    }

    fn validate_expression_sheet<'a>(
        &self,
        sheet: &'a ExpressionSheet,
        ids: &mut BTreeSet<&'a str>,
    ) -> Result<(), RegistryError> {
        if sheet.states.len() > EXPRESSION_STATES_MAX {
            return Err(RegistryError::TooMany {
                what: "expression states",
                count: sheet.states.len(),
                max: EXPRESSION_STATES_MAX,
            });
        }
        let mut states: BTreeSet<&str> = BTreeSet::new();
        for state in &sheet.states {
            check_name("state name", &state.name)?;
            check_adoption(&state.adoption)?;
            if !states.insert(state.name.as_str()) {
                return Err(RegistryError::DuplicateId(state.name.clone()));
            }
        }
        if sheet.feature_deltas.len() > FEATURE_DELTAS_MAX {
            return Err(RegistryError::TooMany {
                what: "feature deltas",
                count: sheet.feature_deltas.len(),
                max: FEATURE_DELTAS_MAX,
            });
        }
        for delta in &sheet.feature_deltas {
            check_name("feature", &delta.feature)?;
            check_name("channel", &delta.channel)?;
            check_adoption(&delta.adoption)?;
            check_quantity("expected_delta", &delta.expected_delta)?;
            for endpoint in [&delta.from_state, &delta.to_state] {
                if !states.contains(endpoint.as_str()) {
                    return Err(RegistryError::UnknownState(endpoint.clone()));
                }
            }
        }
        if sheet.transitions.len() > TRANSITIONS_MAX {
            return Err(RegistryError::TooMany {
                what: "transitions",
                count: sheet.transitions.len(),
                max: TRANSITIONS_MAX,
            });
        }
        let mut prefixes: BTreeSet<&str> = BTreeSet::new();
        for transition in &sheet.transitions {
            claim_id(ids, &transition.id)?;
            check_adoption(&transition.adoption)?;
            check_name("row_prefix", &transition.row_prefix)?;
            if !prefixes.insert(transition.row_prefix.as_str()) {
                return Err(RegistryError::DuplicateId(transition.row_prefix.clone()));
            }
            for endpoint in [&transition.from_state, &transition.to_state] {
                if !states.contains(endpoint.as_str()) {
                    return Err(RegistryError::UnknownState(endpoint.clone()));
                }
            }
            if transition.from_state == transition.to_state {
                return Err(RegistryError::OutOfRange {
                    what: "transition endpoints",
                    value: format!("{} -> {}", transition.from_state, transition.to_state),
                });
            }
            check_quantity("expected_rise_10_90_ms", &transition.expected_rise_10_90_ms)?;
            check_quantity(
                "expected_onset_to_settle_ms",
                &transition.expected_onset_to_settle_ms,
            )?;
            check_quantity(
                "expected_overshoot_ratio",
                &transition.expected_overshoot_ratio,
            )?;
            if let Some(onset) = transition.expected_onset_ms {
                check_finite("expected_onset_ms", onset)?;
                if onset < 0.0 {
                    return Err(RegistryError::OutOfRange {
                        what: "expected_onset_ms",
                        value: onset.to_string(),
                    });
                }
            }
        }
        if let Some(held) = &sheet.expected_held_fraction {
            check_quantity("expected_held_fraction", held)?;
            if !(0.0..=1.0).contains(&held.target) {
                return Err(RegistryError::OutOfRange {
                    what: "expected_held_fraction",
                    value: held.target.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Render the registry as a plain-text sheet for human review:
    /// provenance, then one table per sheet with adoption marks.
    /// Output length is bounded by the format's own collection bounds.
    pub fn render_sheet(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("reference-target registry {}\n", self.registry_id));
        out.push_str(&format!("schema: {}\n", self.schema));
        out.push_str(&format!("subject: {}\n", self.subject));
        out.push_str(&format!(
            "registered by {} at {}\n",
            self.registered_by, self.registered_at
        ));
        out.push_str(&format!("digest: {}\n", self.freeze_digest()));
        out.push_str("provenance:\n");
        for source in &self.provenance {
            out.push_str(&format!(
                "  {}  sha256:{}  ({})\n",
                source.path, source.sha256, source.role
            ));
        }
        if let Some(sheet) = &self.face_angle_sheet {
            out.push_str(&format!(
                "\nface-angle sheet (frame {}x{} px):\n",
                sheet.frame_width_px, sheet.frame_height_px
            ));
            for target in &sheet.targets {
                out.push_str(&format!(
                    "  [{}] {} yaw {:+.1} pitch {:+.1} travel {} +- {}\n",
                    adoption_mark(&target.adoption),
                    target.id,
                    target.yaw_deg,
                    target.pitch_deg,
                    target.expected_travel.target,
                    target
                        .expected_travel
                        .tolerance
                        .band(target.expected_travel.target),
                ));
            }
        }
        if let Some(sheet) = &self.expression_sheet {
            out.push_str("\nexpression sheet:\n  states:");
            for state in &sheet.states {
                out.push_str(&format!(
                    " {}[{}]",
                    state.name,
                    adoption_mark(&state.adoption)
                ));
            }
            out.push('\n');
            for delta in &sheet.feature_deltas {
                out.push_str(&format!(
                    "  [{}] delta {} on {} ({} -> {}): {} +- {}\n",
                    adoption_mark(&delta.adoption),
                    delta.feature,
                    delta.channel,
                    delta.from_state,
                    delta.to_state,
                    delta.expected_delta.target,
                    delta
                        .expected_delta
                        .tolerance
                        .band(delta.expected_delta.target),
                ));
            }
            for transition in &sheet.transitions {
                out.push_str(&format!(
                    "  [{}] transition {}: {} -> {} rise {} ms, settle {} ms, overshoot {}\n",
                    adoption_mark(&transition.adoption),
                    transition.id,
                    transition.from_state,
                    transition.to_state,
                    transition.expected_rise_10_90_ms.target,
                    transition.expected_onset_to_settle_ms.target,
                    transition.expected_overshoot_ratio.target,
                ));
            }
            if let Some(held) = &sheet.expected_held_fraction {
                out.push_str(&format!(
                    "  held fraction: {} +- {}\n",
                    held.target,
                    held.tolerance.band(held.target)
                ));
            }
        }
        for sheet in &self.gesture_sheets {
            out.push_str(&format!("\ngesture sheet {}:\n", sheet.id));
            for pose in &sheet.poses {
                out.push_str(&format!(
                    "  [{}] {} ({}): draw order back-to-front: {}\n",
                    adoption_mark(&pose.adoption),
                    pose.id,
                    pose.name,
                    pose.draw_order.join(" < "),
                ));
            }
        }
        out
    }
}

fn adoption_mark(adoption: &Adoption) -> &'static str {
    if adoption.adopted {
        "adopted"
    } else {
        "excluded"
    }
}

/// Serialize a JSON value with object keys sorted at every depth, so
/// the byte stream is a pure function of the value's contents.
pub(crate) fn canonical_json(value: &serde_json::Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &serde_json::Value, out: &mut String) {
    match value {
        serde_json::Value::Object(map) => {
            // serde_json's default map is a BTreeMap (keys already
            // sorted); sort explicitly so the digest does not depend
            // on a feature flag elsewhere in the workspace.
            let mut entries: Vec<(&String, &serde_json::Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).expect("string key serialization"));
                out.push(':');
                write_canonical(item, out);
            }
            out.push('}');
        }
        serde_json::Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        scalar => {
            out.push_str(&serde_json::to_string(scalar).expect("scalar serialization"));
        }
    }
}

/// SHA-256 of a byte string, lowercase hex. Shared by the registry
/// freeze digest and the audit report digest.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
