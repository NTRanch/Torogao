//! Humanoid rig autofix: rebuild a valid human-bone mapping for a
//! target skeleton from a source mapping, and the armature
//! file-scale (convert-units) autofix.
//!
//! The mapping algorithm: consider the source mapping's entries in
//! descending score order (stable for ties), where an entry's score
//! compares its own human name against its own bone name —
//! normalized-name equality scores 100, containment either way
//! scores 50, anything else scores 1, and an empty side scores 0.
//! Each entry claims its source bone if that bone exists in the
//! target skeleton and is unclaimed; otherwise it falls back to
//! the target's automatic mapping for the same human bone under
//! the same two tests; otherwise the entry is skipped and reported.
//! The emitted entry always carries the source entry's human name
//! and limit, whichever bone it claimed.

use std::collections::{BTreeMap, HashSet};

/// Score for a normalized exact name match.
pub const SCORE_EXACT: u32 = 100;
/// Score when either normalized name contains the other.
pub const SCORE_CONTAINMENT: u32 = 50;
/// Score for any other non-empty pairing.
pub const SCORE_OTHER: u32 = 1;

/// Normalize a bone name for scoring: keep alphanumeric characters
/// only, lowercased. (The mechanism's normalization is over Unicode
/// letter/digit classes; `char::is_alphanumeric` is the estate
/// equivalent.)
pub fn normalize_bone_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The mapping score of one (human name, bone name) pairing.
pub fn mapping_score(human_name: &str, bone_name: &str) -> u32 {
    let human = normalize_bone_name(human_name);
    let bone = normalize_bone_name(bone_name);
    if human.is_empty() || bone.is_empty() {
        return 0;
    }
    if human == bone {
        return SCORE_EXACT;
    }
    if bone.contains(&human) || human.contains(&bone) {
        return SCORE_CONTAINMENT;
    }
    SCORE_OTHER
}

/// A human bone's limit values, copied verbatim from the source
/// entry into any mapping built from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HumanLimit {
    /// Minimum rotation `(x, y, z)`.
    pub min: [f64; 3],
    /// Maximum rotation `(x, y, z)`.
    pub max: [f64; 3],
    /// Default rotation `(x, y, z)`.
    pub value: [f64; 3],
    /// Axis length.
    pub axis_length: f64,
    /// Whether default values are used.
    pub use_default_values: bool,
}

impl Default for HumanLimit {
    fn default() -> Self {
        HumanLimit {
            min: [0.0; 3],
            max: [0.0; 3],
            value: [0.0; 3],
            axis_length: 0.0,
            use_default_values: true,
        }
    }
}

/// One human-bone mapping entry: a human bone name bound to a
/// skeleton bone name, with its limit.
#[derive(Clone, Debug, PartialEq)]
pub struct HumanBoneEntry {
    /// The human bone's name (e.g. "LeftUpperArm").
    pub human_name: String,
    /// The skeleton bone it is bound to.
    pub bone_name: String,
    /// The bone's limit.
    pub limit: HumanLimit,
}

/// The scalar rig parameters a transfer of a human description
/// carries across unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HumanRigParams {
    /// Upper-arm twist.
    pub upper_arm_twist: f64,
    /// Lower-arm twist.
    pub lower_arm_twist: f64,
    /// Upper-leg twist.
    pub upper_leg_twist: f64,
    /// Lower-leg twist.
    pub lower_leg_twist: f64,
    /// Arm stretch.
    pub arm_stretch: f64,
    /// Leg stretch.
    pub leg_stretch: f64,
    /// Feet spacing.
    pub feet_spacing: f64,
    /// Whether translation degrees of freedom are kept.
    pub has_translation_dof: bool,
}

/// The outcome of building a valid mapping: the entries that
/// claimed a target bone, and the human names that were skipped
/// (the mechanism logs a warning per skip; here they are data).
#[derive(Clone, Debug, PartialEq)]
pub struct MappingOutcome {
    /// The built mapping, in processing (score) order.
    pub mapping: Vec<HumanBoneEntry>,
    /// Human names skipped, in processing order.
    pub skipped: Vec<String>,
}

/// Build a valid human mapping for the target. `target_skeleton`
/// is the target's skeleton bone names; if it yields no names,
/// `fallback_names` (the target model's node names) is used
/// instead — the mechanism's fallback when a skeleton is absent.
pub fn build_valid_human_mapping(
    source_mapping: &[HumanBoneEntry],
    automatic_mapping: &[HumanBoneEntry],
    target_skeleton: &[String],
    fallback_names: &[String],
) -> MappingOutcome {
    let mut target_bones: HashSet<&str> = target_skeleton
        .iter()
        .map(String::as_str)
        .filter(|name| !name.is_empty())
        .collect();
    if target_bones.is_empty() {
        target_bones = fallback_names.iter().map(String::as_str).collect();
    }
    let mut automatic: BTreeMap<&str, &HumanBoneEntry> = BTreeMap::new();
    for entry in automatic_mapping {
        if !entry.human_name.is_empty() {
            automatic.entry(entry.human_name.as_str()).or_insert(entry);
        }
    }
    // Stable descending sort by the source entry's own score.
    let mut ordered: Vec<&HumanBoneEntry> = source_mapping
        .iter()
        .filter(|entry| !entry.human_name.is_empty())
        .collect();
    ordered
        .sort_by_key(|entry| std::cmp::Reverse(mapping_score(&entry.human_name, &entry.bone_name)));
    let mut claimed: HashSet<&str> = HashSet::new();
    let mut outcome = MappingOutcome {
        mapping: Vec::new(),
        skipped: Vec::new(),
    };
    for source_entry in ordered {
        let claimed_bone = claim(source_entry, &target_bones, &claimed).or_else(|| {
            automatic
                .get(source_entry.human_name.as_str())
                .and_then(|auto| claim(auto, &target_bones, &claimed))
        });
        match claimed_bone {
            Some(bone_name) => {
                claimed.insert(bone_name);
                outcome.mapping.push(HumanBoneEntry {
                    human_name: source_entry.human_name.clone(),
                    bone_name: bone_name.to_string(),
                    limit: source_entry.limit,
                });
            }
            None => outcome.skipped.push(source_entry.human_name.clone()),
        }
    }
    outcome
}

/// A bone claim succeeds when the entry's bone name is non-empty,
/// exists in the target set, and is not yet claimed.
fn claim<'a>(
    entry: &'a HumanBoneEntry,
    target_bones: &HashSet<&str>,
    claimed: &HashSet<&str>,
) -> Option<&'a str> {
    if entry.bone_name.is_empty() {
        return None;
    }
    let bone = entry.bone_name.as_str();
    if target_bones.contains(bone) && !claimed.contains(bone) {
        Some(bone)
    } else {
        None
    }
}

/// The rig autofix as one operation: build the valid mapping and
/// carry the source's rig parameters across. (Driving an importer
/// — setting the target model's rig type, reimporting, and
/// assigning the resulting avatar — is host surface and is not
/// part of this portable core.)
pub fn autofix_human_mapping(
    source_mapping: &[HumanBoneEntry],
    automatic_mapping: &[HumanBoneEntry],
    target_skeleton: &[String],
    fallback_names: &[String],
    source_params: HumanRigParams,
) -> (MappingOutcome, HumanRigParams) {
    (
        build_valid_human_mapping(
            source_mapping,
            automatic_mapping,
            target_skeleton,
            fallback_names,
        ),
        source_params,
    )
}

/// A model importer's file-scale state: the three serialized
/// boolean properties the mechanism probes, in probe order, plus
/// the two importer API flags.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FileScaleState {
    /// Serialized `m_UseFileScale`, if the property exists.
    pub use_file_scale_prop: Option<bool>,
    /// Serialized `m_UseFileUnits`, if the property exists.
    pub use_file_units_prop: Option<bool>,
    /// Serialized `m_FileScale`, if the property exists.
    pub file_scale_prop: Option<bool>,
    /// The importer's `useFileUnits` API flag.
    pub use_file_units: bool,
    /// The importer's `useFileScale` API flag.
    pub use_file_scale: bool,
}

/// Whether convert-units is enabled: the value of the first
/// serialized property that exists, in probe order; if none
/// exists, the `useFileUnits` API flag.
pub fn is_convert_units_enabled(state: &FileScaleState) -> bool {
    [
        state.use_file_scale_prop,
        state.use_file_units_prop,
        state.file_scale_prop,
    ]
    .into_iter()
    .flatten()
    .next()
    .unwrap_or(state.use_file_units)
}

/// The armature-scale autofix: turn convert-units off. The first
/// serialized property (probe order) that is currently `true` is
/// set to `false`; if none is, both API flags are cleared.
pub fn autofix_armature_scale(state: &mut FileScaleState) {
    for prop in [
        &mut state.use_file_scale_prop,
        &mut state.use_file_units_prop,
        &mut state.file_scale_prop,
    ] {
        if *prop == Some(true) {
            *prop = Some(false);
            return;
        }
    }
    state.use_file_units = false;
    state.use_file_scale = false;
}
