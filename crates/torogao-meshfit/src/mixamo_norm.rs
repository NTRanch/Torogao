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
//!   name space that no registered auxiliary pattern class
//!   admits (below). Every non-conformity is named; the builder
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
//!
//! Auxiliary pattern classes. A deform bone outside the table
//! whose name parses under a *registered* pattern-class grammar
//! (today: `hair`) is an admission candidate, not an automatic
//! refusal. The gate admits a candidate only when it can prove
//! from the dump's own parent graph that the candidate sits in a
//! pure auxiliary subtree: the subtree hangs directly from a
//! convention bone, contains nothing but same-class deform
//! candidates, carries no other bone of any kind below it, and
//! stays within the depth/count bounds. Admitted bones stay in
//! the normalised dump under their source names and are listed
//! by name in the verdict's notes. Anything the proof cannot
//! reach — a mid-chain insertion (a convention bone below an
//! auxiliary bone), a foreign or missing anchor, a mixed or
//! impure subtree, a cycle — refuses by name, exactly like an
//! unregistered family (skirt, cape, tail, ...) still does.
//! Registering a class is a deliberate scope act of the same kind
//! as adding a row to the convention table; admission is a proof
//! the gate performs, not an exception list.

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
    // Eye bones: carried prefix- and parent-exact by genuine
    // convention exports (the estate's reference rig), absent from
    // the mechanism's own naming definitions. Admitted as an
    // orientation-unchecked class, like fingers and feet: an eye's
    // rest direction is forward (+-Y), ~90 deg off the spine axis,
    // so no orientation instrument may ever be pointed at them.
    add("LeftEye", Some("Head"));
    add("RightEye", Some("Head"));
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

/// Maximum depth of an admitted auxiliary subtree, in edges
/// below the convention bone it hangs from.
const AUX_MAX_DEPTH: usize = 8;
/// Maximum number of auxiliary bones admitted in one dump.
const AUX_MAX_TOTAL: usize = 64;

/// Whether `name` parses under the hair pattern-class grammar:
/// `Hair_{Back|Side}_{L|R}_{index}`, where `index` is a plain
/// decimal integer >= 1 in canonical rendering (no sign, no
/// leading zeros, no empty or extra segments).
fn is_hair_name(name: &str) -> bool {
    let mut parts = name.split('_');
    if parts.next() != Some("Hair") {
        return false;
    }
    match parts.next() {
        Some("Back") | Some("Side") => {}
        _ => return false,
    }
    match parts.next() {
        Some("L") | Some("R") => {}
        _ => return false,
    }
    let index = match parts.next() {
        Some(s) => s,
        None => return false,
    };
    if parts.next().is_some() {
        return false;
    }
    match index.parse::<u32>() {
        Ok(n) => n >= 1 && n.to_string() == index,
        Err(_) => false,
    }
}

/// The registered auxiliary pattern classes. A deform bone
/// outside the convention table whose name parses under a class
/// grammar is an admission *candidate*; [`gate`] still has to
/// prove the structural conditions before admitting it.
fn aux_class_of(name: &str) -> Option<&'static str> {
    if is_hair_name(name) {
        Some("hair")
    } else {
        None
    }
}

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
    let mut aux_candidates: BTreeMap<String, &'static str> = BTreeMap::new();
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
                    match aux_class_of(&bone.name) {
                        Some(class) => {
                            aux_candidates.insert(bone.name.clone(), class);
                        }
                        None => reasons.push(format!(
                            "deform bone `{}` is outside the Mixamo convention name space",
                            bone.name
                        )),
                    }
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

    // --- Auxiliary pattern-class admission. ---
    // Prove, from the dump's own parent graph, that every
    // candidate sits in a pure auxiliary subtree: anchored
    // directly on a convention bone, same-class deform bones
    // only, nothing else of any kind below it, within the
    // depth/count bounds. Any candidate the proof cannot reach
    // (foreign or missing anchor, impure or mixed subtree,
    // orphan or cycle) refuses by name.
    let mut admitted: BTreeMap<String, &'static str> = BTreeMap::new();
    if !aux_candidates.is_empty() {
        if aux_candidates.len() > AUX_MAX_TOTAL {
            reasons.push(format!(
                "auxiliary admission refused: {} candidate bones exceed the bound of {AUX_MAX_TOTAL}",
                aux_candidates.len()
            ));
        } else {
            // Parent graph over the raw dump, keyed by raw name.
            let parent_of: BTreeMap<&str, Option<&str>> = dump
                .bones
                .iter()
                .map(|b| (b.name.as_str(), b.parent.as_deref()))
                .collect();
            let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for bone in &dump.bones {
                if let Some(p) = &bone.parent {
                    children
                        .entry(p.as_str())
                        .or_default()
                        .push(bone.name.as_str());
                }
            }
            let mut visited: BTreeMap<&str, &str> = BTreeMap::new(); // node -> its anchor
            for (root, class) in &aux_candidates {
                let is_root = !matches!(
                    parent_of.get(root.as_str()),
                    Some(Some(p)) if aux_candidates.contains_key(*p)
                );
                if !is_root {
                    continue;
                }
                let anchor = match parent_of.get(root.as_str()).copied().flatten() {
                    Some(a) if rename.contains_key(a) => a,
                    Some(a) => {
                        reasons.push(format!(
                            "auxiliary chain root `{root}` is parented to `{a}`, which is not a convention bone; auxiliary chains must hang directly from a convention bone"
                        ));
                        continue;
                    }
                    None => {
                        reasons.push(format!(
                            "auxiliary chain root `{root}` has no parent; auxiliary chains must hang from a convention bone"
                        ));
                        continue;
                    }
                };
                // Walk the subtree (iterative DFS; the depth bound
                // doubles as the cycle break for root-reachable
                // loops).
                let mut stack: Vec<(&str, usize)> = vec![(root.as_str(), 1)];
                while let Some((node, depth)) = stack.pop() {
                    if depth > AUX_MAX_DEPTH {
                        reasons.push(format!(
                            "auxiliary subtree rooted at `{root}` exceeds the depth bound of {AUX_MAX_DEPTH} edges below its convention anchor"
                        ));
                        break;
                    }
                    if visited.insert(node, anchor).is_some() {
                        continue;
                    }
                    if let Some(kids) = children.get(node) {
                        for kid in kids {
                            match aux_candidates.get(*kid) {
                                Some(kid_class) if kid_class == class => {
                                    stack.push((*kid, depth + 1));
                                }
                                Some(other) => reasons.push(format!(
                                    "auxiliary bone `{node}` (pattern class `{class}`) carries `{kid}` of pattern class `{other}`; an auxiliary subtree is a single class"
                                )),
                                None => reasons.push(format!(
                                    "auxiliary bone `{node}` (pattern class `{class}`) carries non-auxiliary bone `{kid}` in its subtree; auxiliary subtrees must be pure"
                                )),
                            }
                        }
                    }
                }
            }
            for name in aux_candidates.keys() {
                if !visited.contains_key(name.as_str()) {
                    reasons.push(format!(
                        "auxiliary bone `{name}` is not reachable from a convention anchor (orphaned or cyclic parent chain)"
                    ));
                }
            }
            if reasons.is_empty() {
                admitted.clone_from(&aux_candidates);
                for (name, class) in &admitted {
                    let anchor = visited[name.as_str()];
                    notes.push(format!(
                        "auxiliary bone `{name}` admitted (pattern class `{class}`; anchored at `{anchor}`)"
                    ));
                }
            }
        }
        if !reasons.is_empty() {
            return (GateVerdict::Refused { reasons }, dump.clone());
        }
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
    bones.retain(|b| {
        rename.contains_key(&b.name)
            || canonical.contains_key(strip_prefix(&b.name))
            || admitted.contains_key(&b.name)
    });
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

    /// Conforming skeleton plus the Neck/Head chain the
    /// auxiliary chains anchor to.
    fn with_head() -> SkeletonDump {
        let mut dump = conforming();
        dump.bones.push(bone(
            "mixamorig:Neck",
            Some("mixamorig:Spine2"),
            [0.0, 0.0, 1.55],
            [0.0, 0.0, 1.65],
        ));
        dump.bones.push(bone(
            "mixamorig:Head",
            Some("mixamorig:Neck"),
            [0.0, 0.0, 1.65],
            [0.0, 0.0, 1.8],
        ));
        dump
    }

    /// Prima's hair shape in miniature: a 3-bone `Hair_Back_L`
    /// chain hanging off Head.
    fn hair_chain(dump: &mut SkeletonDump) {
        dump.bones.push(bone(
            "Hair_Back_L_1",
            Some("mixamorig:Head"),
            [0.0, 0.0, 1.8],
            [0.0, 0.1, 1.75],
        ));
        dump.bones.push(bone(
            "Hair_Back_L_2",
            Some("Hair_Back_L_1"),
            [0.0, 0.1, 1.75],
            [0.0, 0.15, 1.65],
        ));
        dump.bones.push(bone(
            "Hair_Back_L_3",
            Some("Hair_Back_L_2"),
            [0.0, 0.15, 1.65],
            [0.0, 0.2, 1.55],
        ));
    }

    #[test]
    fn hair_chain_is_admitted_listed_and_exported() {
        let mut dump = with_head();
        hair_chain(&mut dump);
        let (verdict, out) = gate(&dump);
        match &verdict {
            GateVerdict::Conforming { notes } => {
                for name in ["Hair_Back_L_1", "Hair_Back_L_2", "Hair_Back_L_3"] {
                    assert!(
                        notes
                            .iter()
                            .any(|n| n.contains(name) && n.contains("admitted")),
                        "{notes:?}"
                    );
                }
            }
            other => panic!("expected Conforming, got {other:?}"),
        }
        // Nothing dropped: the hair reaches the builder's dump.
        assert_eq!(out.bones.len(), dump.bones.len());
        assert!(out.bones.iter().any(|b| b.name == "Hair_Back_L_3"));
    }

    #[test]
    fn eyes_pass_as_convention_bones() {
        let mut dump = with_head();
        // Eye rest direction is forward (-Y): 90 deg off +Z, and
        // no orientation instrument may fire on the class.
        dump.bones.push(bone(
            "mixamorig:LeftEye",
            Some("mixamorig:Head"),
            [0.05, -0.08, 1.72],
            [0.05, -0.18, 1.72],
        ));
        dump.bones.push(bone(
            "mixamorig:RightEye",
            Some("mixamorig:Head"),
            [-0.05, -0.08, 1.72],
            [-0.05, -0.18, 1.72],
        ));
        let (verdict, out) = gate(&dump);
        assert!(
            matches!(verdict, GateVerdict::Conforming { .. }),
            "{verdict:?}"
        );
        assert_eq!(out.bones.len(), dump.bones.len());
    }

    /// Adversarial: a hair-pattern bone spliced into the spine
    /// chain (Spine2 -> Hair -> Neck) puts a convention bone
    /// inside an auxiliary subtree. Refused by name.
    #[test]
    fn hair_inserted_mid_chain_is_refused() {
        let mut dump = with_head();
        for b in &mut dump.bones {
            if b.name == "mixamorig:Neck" {
                b.parent = Some("Hair_Back_L_1".into());
            }
        }
        dump.bones.push(bone(
            "Hair_Back_L_1",
            Some("mixamorig:Spine2"),
            [0.0, 0.0, 1.55],
            [0.0, 0.05, 1.6],
        ));
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(
                    reasons
                        .iter()
                        .any(|r| r.contains("Hair_Back_L_1") && r.contains("mixamorig:Neck")),
                    "{reasons:?}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    /// Adversarial: the chain hangs from a non-convention bone
    /// (a non-deform intermediary). The anchor proof fails and
    /// the root refuses by name.
    #[test]
    fn hair_root_on_foreign_bone_is_refused() {
        let mut dump = with_head();
        let mut scalp = bone(
            "scalp",
            Some("mixamorig:Head"),
            [0.0, 0.0, 1.8],
            [0.0, 0.0, 1.85],
        );
        scalp.use_deform = false;
        dump.bones.push(scalp);
        dump.bones.push(bone(
            "Hair_Back_L_1",
            Some("scalp"),
            [0.0, 0.0, 1.85],
            [0.0, 0.1, 1.8],
        ));
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(
                    reasons
                        .iter()
                        .any(|r| r.contains("Hair_Back_L_1") && r.contains("not a convention bone")),
                    "{reasons:?}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    /// Adversarial: a parentless hair root is a foreign root —
    /// auxiliary chains must hang from a convention bone.
    #[test]
    fn hair_root_without_parent_is_refused() {
        let mut dump = with_head();
        dump.bones.push(bone(
            "Hair_Back_L_1",
            None,
            [0.0, 0.0, 1.8],
            [0.0, 0.1, 1.75],
        ));
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(
                    reasons
                        .iter()
                        .any(|r| r.contains("Hair_Back_L_1") && r.contains("has no parent")),
                    "{reasons:?}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    /// Adversarial: a weighted non-leaf chain in the hair
    /// pattern — an extra bone hanging off the chain tip.
    /// Admitting the chain would silently drop the extra bone
    /// from the normalised dump, so the gate fails closed and
    /// refuses by name. Stated behaviour: an auxiliary subtree
    /// carries NOTHING below its pattern bones.
    #[test]
    fn hair_subtree_with_foreign_child_is_refused() {
        let mut dump = with_head();
        hair_chain(&mut dump);
        let mut pin = bone(
            "hair_pin",
            Some("Hair_Back_L_3"),
            [0.0, 0.2, 1.55],
            [0.0, 0.22, 1.5],
        );
        pin.use_deform = false;
        dump.bones.push(pin);
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(
                    reasons.iter().any(|r| r.contains("hair_pin")),
                    "{reasons:?}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    /// The anti-waiver control: an unregistered auxiliary family
    /// (skirt chains, same leaf-subtree shape as the hair) still
    /// refuses by name. Pattern-class admission is a registry,
    /// not a blanket subtree waiver.
    #[test]
    fn unregistered_aux_family_still_refused() {
        let mut dump = with_head();
        dump.bones.push(bone(
            "Skirt_Back_1",
            Some("mixamorig:Hips"),
            [0.0, 0.0, 1.0],
            [0.0, 0.1, 0.8],
        ));
        dump.bones.push(bone(
            "Skirt_Back_2",
            Some("Skirt_Back_1"),
            [0.0, 0.1, 0.8],
            [0.0, 0.15, 0.6],
        ));
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(
                    reasons.iter().any(|r| r.contains("Skirt_Back_1")),
                    "{reasons:?}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    #[test]
    fn hair_depth_bound_is_refused() {
        let mut dump = with_head();
        let mut parent = "mixamorig:Head".to_string();
        for i in 1..=10 {
            let name = format!("Hair_Back_L_{i}");
            dump.bones
                .push(bone(&name, Some(&parent), [0.0, 0.0, 1.8], [0.0, 0.1, 1.7]));
            parent = name;
        }
        let (verdict, _) = gate(&dump);
        match verdict {
            GateVerdict::Refused { reasons } => {
                assert!(
                    reasons.iter().any(|r| r.contains("depth bound")),
                    "{reasons:?}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    #[test]
    fn gate_output_is_deterministic_on_aux_input() {
        let mut dump = with_head();
        hair_chain(&mut dump);
        let (v1, out1) = gate(&dump);
        let (v2, out2) = gate(&dump);
        assert_eq!(
            serde_json::to_string(&v1).unwrap(),
            serde_json::to_string(&v2).unwrap()
        );
        assert_eq!(
            serde_json::to_string(&out1).unwrap(),
            serde_json::to_string(&out2).unwrap()
        );
    }
}
