//! Input normalisation gate for the Mixamo control-rig generator
//! (`mixamo_ctrl`). ADAPT-full tranche of the Mixamo Rig ruling
//! (Owner, 2026-12-11): the generator is scoped to Mixamo-convention
//! inputs, and this gate is the scope enforcement. It runs BEFORE
//! the builder and has exactly three outcomes:
//!
//! - `Conforming` — the deform skeleton already satisfies the
//!   convention (names, hierarchy, rest orientation); the builder
//!   consumes it unchanged. Missing *optional* regions (a side's
//!   arm/leg, fingers, the head chain) are notes, not failures:
//!   the builder skips those regions by design.
//! - `Normalised` — the only defects were name encodings with a
//!   deterministic mechanical conversion (prefix form, side
//!   suffix form). The gate rewrites the names (and parent
//!   references) and lists every conversion it applied.
//! - `Refused` — anything else: missing core bones, a hierarchy
//!   that disagrees with the convention, rest orientations
//!   outside tolerance, or deform bones outside the convention
//!   name space. Every non-conformity is named; the builder
//!   never sees the input. This is the anti-C2 guarantee: the
//!   trial's Stylised Female case failed *silently* in the bend
//!   battery (+78% rest area) because nothing checked the input
//!   against the convention the mechanism presumes. Under this
//!   gate that input is refused by name (its spine rest
//!   direction deviates ~30 degrees from the convention's +Z).
//!
//! The convention checked here is the deform-skeleton convention
//! of the trial spec (RUN2-MIXAMORIG-TRIAL-20261210.md §1.2 as
//! corrected by §1A): the 65-joint `mixamorig:` name space, its
//! parent hierarchy, and upright-spine / hanging-leg rest
//! orientation. Rest-orientation tolerance is 20 degrees for the
//! spine chain and legs, 30 degrees for arms (which may hang
//! (-Z) or extend along the side axis (+-X) in convention poses).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::mixamo_ctrl::{DumpBone, SkeletonDump};

/// Prefix of the convention name space.
pub const PREFIX: &str = "mixamorig:";

/// Rest-orientation tolerance for spine/leg bones, degrees.
const AXIS_TOL_DEG: f64 = 20.0;
/// Rest-orientation tolerance for arm bones, degrees.
const ARM_TOL_DEG: f64 = 30.0;

/// The gate's verdict.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum GateVerdict {
    /// Input conforms as-is; `notes` lists optional regions the
    /// builder will skip.
    Conforming { notes: Vec<String> },
    /// Name conversions were applied; `conversions` lists each
    /// `old -> new` rewrite. The normalised dump accompanies the
    /// verdict from [`gate`].
    Normalised {
        conversions: Vec<String>,
        notes: Vec<String>,
    },
    /// Input refused; `reasons` names every non-conformity found.
    Refused { reasons: Vec<String> },
}

/// The canonical (base-name, expected-parent-base-name) table of
/// the convention, built from the spec's name space.
fn canonical_table() -> Vec<(String, Option<String>)> {
    let mut t: Vec<(String, Option<String>)> = Vec::new();
    let mut add = |name: &str, parent: Option<&str>| {
        t.push((name.to_string(), parent.map(str::to_string)));
    };
    add("Hips", None);
    add("Spine", Some("Hips"));
    add("Spine1", Some("Spine"));
    add("Spine2", Some("Spine1"));
    add("Neck", Some("Spine2"));
    add("Head", Some("Neck"));
    add("HeadTop_End", Some("Head"));
    for side in ["Left", "Right"] {
        let n = |base: &str| format!("{side}{base}");
        add(&n("Shoulder"), Some("Spine2"));
        add(&n("Arm"), Some(&n("Shoulder")));
        add(&n("ForeArm"), Some(&n("Arm")));
        add(&n("Hand"), Some(&n("ForeArm")));
        for finger in ["Thumb", "Index", "Middle", "Ring", "Pinky"] {
            for i in 1..=4 {
                let parent = if i == 1 {
                    n("Hand")
                } else {
                    format!("{}{finger}{}", n("Hand"), i - 1)
                };
                add(&format!("{}{finger}{i}", n("Hand")), Some(&parent));
            }
        }
        add(&n("UpLeg"), Some("Hips"));
        add(&n("Leg"), Some(&n("UpLeg")));
        add(&n("Foot"), Some(&n("Leg")));
        add(&n("ToeBase"), Some(&n("Foot")));
        add(&n("Toe_End"), Some(&n("ToeBase")));
    }
    t
}

/// Core bones whose absence refuses the whole input (the spine
/// region's requirement, per the spec).
const CORE: [&str; 4] = ["Hips", "Spine", "Spine1", "Spine2"];

fn strip_prefix(name: &str) -> &str {
    name.strip_prefix(PREFIX).unwrap_or(name)
}

/// Try the deterministic name conversions on one raw bone name.
/// Returns the convention full name, plus a conversion note when
/// the name changed. `None` = no conversion reaches the
/// convention name space.
fn convert_name(
    raw: &str,
    canonical: &BTreeMap<String, Option<String>>,
) -> Option<(String, Option<String>)> {
    // Already in the space.
    if raw.starts_with(PREFIX) {
        return canonical
            .contains_key(strip_prefix(raw))
            .then(|| (raw.to_string(), None));
    }
    // Prefix variants: `mixamorig_Hips`, `mixamorigHips`.
    for variant in ["mixamorig_", "mixamorig"] {
        if let Some(base) = raw.strip_prefix(variant) {
            if canonical.contains_key(base) {
                let new = format!("{PREFIX}{base}");
                return Some((new.clone(), Some(format!("{raw} -> {new}"))));
            }
        }
    }
    // Bare canonical name: add the prefix.
    if canonical.contains_key(raw) {
        let new = format!("{PREFIX}{raw}");
        return Some((new.clone(), Some(format!("{raw} -> {new}"))));
    }
    // Side-suffix forms: `Arm_L`, `Arm.R`, `LeftArm_R` (the last is
    // contradictory when the suffix side disagrees — handled by
    // the caller seeing no conversion and then a name-space miss;
    // a *matching* redundant suffix is stripped mechanically).
    for (suffix, side) in [
        ("_L", "Left"),
        (".L", "Left"),
        ("_R", "Right"),
        (".R", "Right"),
    ] {
        if let Some(stem) = raw.strip_suffix(suffix) {
            let candidate = format!("{side}{stem}");
            if canonical.contains_key(&candidate) {
                let new = format!("{PREFIX}{candidate}");
                return Some((new.clone(), Some(format!("{raw} -> {new}"))));
            }
            if stem == candidate.trim_start_matches(side) && canonical.contains_key(stem) {
                // Un-sided stem with a side suffix carries no
                // convention meaning (e.g. `Spine_L`): no conversion.
                return None;
            }
            if canonical.contains_key(stem) && strip_side(stem) == Some(side) {
                let new = format!("{PREFIX}{stem}");
                return Some((new.clone(), Some(format!("{raw} -> {new}"))));
            }
        }
    }
    None
}

fn strip_side(name: &str) -> Option<&'static str> {
    if name.starts_with("Left") {
        Some("Left")
    } else if name.starts_with("Right") {
        Some("Right")
    } else {
        None
    }
}

fn dir_of(bone: &DumpBone) -> [f64; 3] {
    let d = [
        bone.tail[0] - bone.head[0],
        bone.tail[1] - bone.head[1],
        bone.tail[2] - bone.head[2],
    ];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len > 0.0 {
        [d[0] / len, d[1] / len, d[2] / len]
    } else {
        d
    }
}

fn angle_deg(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dot = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    dot.acos().to_degrees()
}

/// Run the gate. On `Conforming`/`Normalised` the returned dump
/// is the (possibly rewritten) skeleton the builder must consume;
/// on `Refused` it is the input unchanged and must not be built.
pub fn gate(dump: &SkeletonDump) -> (GateVerdict, SkeletonDump) {
    let canonical: BTreeMap<String, Option<String>> = canonical_table().into_iter().collect();
    let mut reasons: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut conversions: Vec<String> = Vec::new();

    // --- Names: convert or record a name-space miss. ---
    let mut rename: BTreeMap<String, String> = BTreeMap::new();
    for bone in &dump.bones {
        match convert_name(&bone.name, &canonical) {
            Some((new, note)) => {
                if let Some(n) = note {
                    conversions.push(n);
                }
                rename.insert(bone.name.clone(), new);
            }
            None => {
                if bone.use_deform {
                    reasons.push(format!(
                        "deform bone `{}` is outside the Mixamo convention name space",
                        bone.name
                    ));
                } else {
                    notes.push(format!(
                        "non-deform bone `{}` outside the convention name space (ignored)",
                        bone.name
                    ));
                }
            }
        }
    }
    if !reasons.is_empty() {
        return (GateVerdict::Refused { reasons }, dump.clone());
    }

    // Apply renames to names and parent references.
    let mut bones: Vec<DumpBone> = dump
        .bones
        .iter()
        .map(|b| {
            let mut b = b.clone();
            if let Some(new) = rename.get(&b.name) {
                b.name = new.clone();
            }
            if let Some(p) = &b.parent {
                if let Some(new) = rename.get(p) {
                    b.parent = Some(new.clone());
                }
            }
            b
        })
        .collect();
    bones.retain(|b| rename.contains_key(&b.name) || canonical.contains_key(strip_prefix(&b.name)));
    let by_base: BTreeMap<String, &DumpBone> = bones
        .iter()
        .map(|b| (strip_prefix(&b.name).to_string(), b))
        .collect();

    // --- Core presence. ---
    for core in CORE {
        if !by_base.contains_key(core) {
            reasons.push(format!("core bone `{PREFIX}{core}` is missing"));
        }
    }

    // --- Hierarchy. ---
    for (base, bone) in &by_base {
        if !canonical.contains_key(base.as_str()) {
            continue; // non-deform extras only (deform misses refused above)
        }
        let expected = canonical[base.as_str()].as_deref();
        let actual = bone.parent.as_deref().map(strip_prefix);
        match (expected, actual) {
            (None, None) => {}
            (Some(e), Some(a)) if e == a => {}
            (Some(e), None) => reasons.push(format!(
                "bone `{}` has no parent; the convention parents it to `{PREFIX}{e}`",
                bone.name
            )),
            (None, Some(a)) => reasons.push(format!(
                "bone `{}` is parented to `{a}`; the convention makes it a root",
                bone.name
            )),
            (Some(e), Some(a)) => reasons.push(format!(
                "bone `{}` is parented to `{a}`; the convention parents it to `{PREFIX}{e}`",
                bone.name
            )),
        }
        if let Some(e) = expected {
            if !by_base.contains_key(e) {
                reasons.push(format!(
                    "bone `{}` is present but its convention parent `{PREFIX}{e}` is missing",
                    bone.name
                ));
            }
        }
    }

    // --- Rest orientation. ---
    let up: [f64; 3] = [0.0, 0.0, 1.0];
    let down: [f64; 3] = [0.0, 0.0, -1.0];
    for base in ["Hips", "Spine", "Spine1", "Spine2", "Neck", "Head"] {
        if let Some(b) = by_base.get(base) {
            let ang = angle_deg(dir_of(b), up);
            if ang > AXIS_TOL_DEG {
                reasons.push(format!(
                    "bone `{}` rest direction deviates {ang:.1} deg from +Z (tolerance {AXIS_TOL_DEG:.0})",
                    b.name
                ));
            }
        }
    }
    for side in ["Left", "Right"] {
        for limb in ["UpLeg", "Leg"] {
            let base = format!("{side}{limb}");
            if let Some(b) = by_base.get(&base) {
                let ang = angle_deg(dir_of(b), down);
                if ang > AXIS_TOL_DEG {
                    reasons.push(format!(
                        "bone `{}` rest direction deviates {ang:.1} deg from -Z (tolerance {AXIS_TOL_DEG:.0})",
                        b.name
                    ));
                }
            }
        }
        for limb in ["Arm", "ForeArm"] {
            let base = format!("{side}{limb}");
            if let Some(b) = by_base.get(&base) {
                let d = dir_of(b);
                let side_axis = if side == "Left" {
                    [1.0, 0.0, 0.0]
                } else {
                    [-1.0, 0.0, 0.0]
                };
                let best = angle_deg(d, down).min(angle_deg(d, side_axis));
                if best > ARM_TOL_DEG {
                    reasons.push(format!(
                        "bone `{}` rest direction deviates {best:.1} deg from the nearest convention arm axis (-Z or side axis; tolerance {ARM_TOL_DEG:.0})",
                        b.name
                    ));
                }
            }
        }
    }

    // --- Optional-region notes (builder skips these by design). ---
    for region in ["Neck", "Head"] {
        if !by_base.contains_key(region) {
            notes.push(format!(
                "head region: `{PREFIX}{region}` absent (region skipped)"
            ));
        }
    }
    for side in ["Left", "Right"] {
        for (region, probe) in [("arm", "Arm"), ("leg", "UpLeg")] {
            if !by_base.contains_key(&format!("{side}{probe}")) {
                notes.push(format!("{region} {side}: absent (region skipped)"));
            }
        }
        if by_base.contains_key(&format!("{side}Leg"))
            && !by_base.contains_key(&format!("{side}ToeBase"))
        {
            notes.push(format!(
                "leg {side}: `{PREFIX}{side}ToeBase` absent (leg region skipped)"
            ));
        }
    }

    let normalised = SkeletonDump {
        source: dump.source.clone(),
        armature_height: dump.armature_height,
        bones,
    };
    if !reasons.is_empty() {
        (GateVerdict::Refused { reasons }, dump.clone())
    } else if conversions.is_empty() {
        (GateVerdict::Conforming { notes }, normalised)
    } else {
        (GateVerdict::Normalised { conversions, notes }, normalised)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bone(name: &str, parent: Option<&str>, head: [f64; 3], tail: [f64; 3]) -> DumpBone {
        DumpBone {
            name: name.to_string(),
            parent: parent.map(str::to_string),
            head,
            tail,
            roll: 0.0,
            use_deform: true,
            use_connect: false,
        }
    }

    /// A minimal conforming skeleton: spine chain + one leg,
    /// upright spine, hanging leg.
    fn conforming() -> SkeletonDump {
        let z = |x: f64| [0.0, 0.0, x];
        let mut bones = vec![
            bone("mixamorig:Hips", None, z(1.0), z(1.1)),
            bone("mixamorig:Spine", Some("mixamorig:Hips"), z(1.1), z(1.25)),
            bone("mixamorig:Spine1", Some("mixamorig:Spine"), z(1.25), z(1.4)),
            bone(
                "mixamorig:Spine2",
                Some("mixamorig:Spine1"),
                z(1.4),
                z(1.55),
            ),
            bone(
                "mixamorig:LeftUpLeg",
                Some("mixamorig:Hips"),
                [0.1, 0.0, 1.0],
                [0.1, 0.0, 0.55],
            ),
            bone(
                "mixamorig:LeftLeg",
                Some("mixamorig:LeftUpLeg"),
                [0.1, 0.0, 0.55],
                [0.1, 0.0, 0.1],
            ),
        ];
        bones.shrink_to_fit();
        SkeletonDump {
            source: "test".into(),
            armature_height: 1.8,
            bones,
        }
    }

    #[test]
    fn conforming_input_passes_unchanged() {
        let dump = conforming();
        let (verdict, out) = gate(&dump);
        assert!(
            matches!(verdict, GateVerdict::Conforming { .. }),
            "{verdict:?}"
        );
        assert_eq!(out.bones.len(), dump.bones.len());
    }

    #[test]
    fn unprefixed_names_are_normalised() {
        let mut dump = conforming();
        for b in &mut dump.bones {
            b.name = strip_prefix(&b.name).to_string();
            b.parent = b.parent.as_deref().map(|p| strip_prefix(p).to_string());
        }
        let (verdict, out) = gate(&dump);
        match &verdict {
            GateVerdict::Normalised { conversions, .. } => {
                assert_eq!(conversions.len(), 6);
            }
            other => panic!("expected Normalised, got {other:?}"),
        }
        assert!(out.bones.iter().all(|b| b.name.starts_with(PREFIX)));
    }

    #[test]
    fn side_suffix_names_are_normalised() {
        let mut dump = conforming();
        for b in &mut dump.bones {
            if b.name == "mixamorig:LeftUpLeg" {
                b.name = "UpLeg_L".into();
            }
            if b.parent.as_deref() == Some("mixamorig:LeftUpLeg") {
                b.parent = Some("UpLeg_L".into());
            }
        }
        let (verdict, out) = gate(&dump);
        assert!(
            matches!(verdict, GateVerdict::Normalised { .. }),
            "{verdict:?}"
        );
        assert!(out.bones.iter().any(|b| b.name == "mixamorig:LeftUpLeg"));
    }

    #[test]
    fn missing_core_bone_is_refused_by_name() {
        let mut dump = conforming();
        dump.bones.retain(|b| b.name != "mixamorig:Spine1");
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(reasons.iter().any(|r| r.contains("Spine1")), "{reasons:?}");
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    #[test]
    fn wrong_parent_is_refused_by_name() {
        let mut dump = conforming();
        for b in &mut dump.bones {
            if b.name == "mixamorig:LeftUpLeg" {
                b.parent = Some("mixamorig:Spine2".into());
            }
        }
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(
                    reasons.iter().any(|r| r.contains("LeftUpLeg")),
                    "{reasons:?}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    #[test]
    fn foreign_deform_bone_is_refused_by_name() {
        let mut dump = conforming();
        dump.bones
            .push(bone("pelvis", None, [0.0, 0.0, 1.0], [0.0, 0.0, 1.1]));
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(reasons.iter().any(|r| r.contains("pelvis")), "{reasons:?}");
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    /// The standing adversarial: the trial's C2 Stylised Female
    /// case — canonical names and hierarchy, but a rest pose
    /// outside the convention (spine leaning ~30 deg off +Z, as
    /// measured on the trial's Input 2 dump). It must end in a
    /// named refusal, never the trial's silent battery failure.
    #[test]
    fn c2_stylised_spine_lean_is_refused_by_name() {
        let mut dump = conforming();
        // Lean the whole spine chain 30 deg toward +Y, as fitted.
        let lean = |b: &mut DumpBone| {
            let dy = (b.tail[2] - b.head[2]) * (30f64.to_radians().tan());
            b.tail[1] += dy;
        };
        for b in &mut dump.bones {
            if ["mixamorig:Spine", "mixamorig:Spine1", "mixamorig:Spine2"]
                .contains(&b.name.as_str())
            {
                lean(b);
            }
        }
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(
                    reasons
                        .iter()
                        .any(|r| r.contains("Spine") && r.contains("deviates")),
                    "{reasons:?}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }
}
