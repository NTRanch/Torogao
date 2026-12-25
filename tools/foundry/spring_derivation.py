#!/usr/bin/env python3
"""spring_derivation.py — foundry spring derivation (Physics Atelier
adoption, torogao tree).

    python3 spring_derivation.py <physics-section.json> [out.json]
    # or from code:  spring_derivation.derive_physics(section)

Consumes a `foundry-physics/1` section (a foundry spec's optional
`physics` block, or a standalone section file) and derives the PMX
rigid-body + type-0 6DOF spring-joint record set for its parts, plus
any helper-bone constructs, using the Physics Atelier v0.9 preset /
feel-profile vocabulary in spring_profiles.json (this tree's own
copy; lumen carries an equivalent copy in its tree — same names,
same numbers, no shared file).

Provenance and bounds (Owner commission 2026-12-19; assessment:
hatch ~/workspace/physics-atelier-assessment-20261219/DETERMINATION.md):
adopted are the per-part preset vocabulary, the four feel profiles
as per-axis multiplier matrices with mass/damping adjustments, the
capsule sizing and static-anchor pairing, the collision-group
planning, and the helper-bone local-jiggle pattern. NOT adopted: the
artefact's editor UI, its preview oscillator, and the per-vertex
costume-cloth mode (REFERENCE only). The artefact is a study
original; it was read statically and never executed. This module is
an independent implementation of the mechanism the census records.

Record vocabulary is the tool's own (PMX-bound): rigid bodies carry
name/en/bone/group/mask/shape/size/pos/rot/mass/damp/adamp/bounce/
friction/mode; joints carry name/en/type/a/b/pos/rot/lo/hi/alo/ahi/
spring/aspring. `mask` is the internal exclusion mask (bit g set =
the body does not collide with group g); PMX serialization stores
its inverse (mask ^ 0xffff). Shape: 0 sphere, 2 capsule. Mode:
0 static (bone-following anchor), 2 dynamic. Joint coordinates:
X is left/right; movement/rotation limits are symmetric (+/-).

The physics section:

    {"format": "foundry-physics/1",
     "height": <model height, in the same units as the bone data>,
     "bones": [{"name": ..., "parent": <name|null>, "pos": [x,y,z],
                "tail": [x,y,z] (optional), "layer": 0 (optional)}],
     "existing_rigids": [ <rigid records, bone by name> ],
     "existing_joints": [ <joint records, a/b = existing rigid
                           indices> ],
     "parts": [{"bone": <name>, "preset": <key, optional — matched
                 from the bone name when absent>,
                "profile": <profile id or index, optional —
                 default "standard">}],
     "vertices": [{"pos": [x,y,z],
                   "weights": [[<bone name>, w], ...],
                   "deform": "BDEF"|"SDEF"|"QDEF",
                   "excluded": false}],
     "helper_bones": [{"parent_bone": <name>, "label": <str>,
                       "center": [x,y,z], "radius": r,
                       "strength": s,
                       "half": {"x": seam, "sign": +/-1} (optional),
                       "mirror": {"seam_x": x} (optional),
                       "preset": <key> + "profile": ... (optional:
                        also hang a rigid+joint set from the new
                        bone)}]}

Derivation is a pure function of (section, profiles): the same
inputs always produce byte-identical records when dumped with
json.dump(..., sort_keys=True).
"""
import json
import math
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PROFILES_PATH = os.path.join(HERE, "spring_profiles.json")
SECTION_FORMAT = "foundry-physics/1"
RECORDS_FORMAT = "foundry-physics-records/1"


def load_profiles(path=PROFILES_PATH):
    with open(path) as f:
        return json.load(f)


def resolve_preset(profiles, key):
    """Resolve a preset key, following `extends` (hip_left -> hip)."""
    seen = []
    while True:
        if key not in profiles["presets"]:
            raise ValueError("spring_derivation: unknown preset %r"
                             % (key,))
        p = profiles["presets"][key]
        if "extends" not in p:
            out = dict(p)
            out["key"] = key
            return out
        seen.append(key)
        # scalar fields come from the base; label/side from the variant
        base = profiles["presets"][p["extends"]]
        merged = dict(base)
        for k, v in p.items():
            if k != "extends":
                merged[k] = v
        merged["key"] = key
        return merged


def resolve_profile(profiles, ref):
    """Resolve a profile id ('standard') or index (2) to its record."""
    if ref is None:
        ref = profiles["default_profile"]
    for p in profiles["profiles"]:
        if p["id"] == ref or p["index"] == ref:
            return p
    raise ValueError("spring_derivation: unknown profile %r" % (ref,))


def side_of(name):
    """Port of the artefact's sideName(): +1 left, -1 right, 0 none."""
    s = name or ""
    if (s.startswith("左") or s.endswith("左")
            or re.match(r"left(?:[ _.-]|$)", s, re.IGNORECASE)
            or re.search(r"[ _.-](?:left|l)$", s, re.IGNORECASE)):
        return 1
    if (s.startswith("右") or s.endswith("右")
            or re.match(r"right(?:[ _.-]|$)", s, re.IGNORECASE)
            or re.search(r"[ _.-](?:right|r)$", s, re.IGNORECASE)):
        return -1
    m = re.match(r"([lr])(?:[ _.-]|(?=glute|butt|thigh))", s,
                 re.IGNORECASE)
    if m:
        return 1 if m.group(1).lower() == "l" else -1
    return 0


def match_preset(profiles, bone_name):
    """Match a bone name against the preset name patterns, in the
    artefact's order; a hip match resolves to its side variant."""
    for key in profiles["preset_match_order"]:
        p = profiles["presets"][key]
        flags = re.IGNORECASE if "i" in p.get("bone_names_flags", "") \
            else 0
        if re.search(p["bone_names"], bone_name or "", flags):
            if key == "hip":
                side = side_of(bone_name)
                if side == 1:
                    return "hip_left"
                if side == -1:
                    return "hip_right"
            return key
    return None


def _unit(v):
    return math.hypot(*v)


def _atelier_dynamic(x):
    return x.get("mode", 0) > 0 and (
        x.get("en") == "PP Dynamic"
        or re.match(r"^PP[0-9]+$", x.get("name") or ""))


def _valid_group(g):
    return isinstance(g, int) and 0 <= g <= 15


class _Model(object):
    """The derivation state: bones, rigids, joints (the artefact's
    internal model, indices absolute)."""

    def __init__(self, section, profiles):
        self.profiles = profiles
        self.height = float(section["height"])
        self.bones = []
        self.bone_index = {}
        for b in section.get("bones", []):
            idx = len(self.bones)
            self.bone_index[b["name"]] = idx
            self.bones.append({
                "name": b["name"],
                "parent_name": b.get("parent"),
                "parent": -1,
                "pos": [float(v) for v in b["pos"]],
                "tail": ([float(v) for v in b["tail"]]
                         if b.get("tail") else None),
                "tail_off": None,
                "layer": b.get("layer", 0),
            })
        for b in self.bones:
            if b["parent_name"] is not None:
                if b["parent_name"] not in self.bone_index:
                    raise ValueError(
                        "spring_derivation: bone %r has unknown "
                        "parent %r" % (b["name"], b["parent_name"]))
                b["parent"] = self.bone_index[b["parent_name"]]
        self.rigids = []
        for r in section.get("existing_rigids", []):
            rec = dict(r)
            rec["bone"] = self._bone_idx(rec["bone"])
            self.rigids.append(rec)
        self.joints = [dict(j) for j in section.get("existing_joints",
                                                    [])]
        self.new_rigids = []
        self.new_joints = []
        self.bones_added = []
        self.weight_patches = []
        self.plans = []

    def _bone_idx(self, ref):
        if isinstance(ref, int):
            return ref
        if ref not in self.bone_index:
            raise ValueError("spring_derivation: unknown bone %r"
                             % (ref,))
        return self.bone_index[ref]

    def bone_span(self, idx):
        """Port of boneSpan(): explicit tail, else the first child
        with a real offset, else a short drop below the head."""
        z = self.bones[idx]
        if z["tail"] is not None:
            return list(z["tail"])
        if z["tail_off"] is not None:
            return [p + o for p, o in zip(z["pos"], z["tail_off"])]
        for c in self.bones:
            if c["parent"] == idx:
                d = [cv - pv for cv, pv in zip(c["pos"], z["pos"])]
                if _unit(d) > 1e-6:
                    return list(c["pos"])
        drop = self.profiles["derivation"]["tail_fallback_drop_frac"]
        return [z["pos"][0], z["pos"][1] - self.height * drop,
                z["pos"][2]]


def _new_collision_group(rigids):
    """Port of newCollisionGroup(): recycle a group whose members
    are all atelier dynamics excluding their own group, else the
    highest empty group, else 15 if free, else None."""
    groups = [[] for _ in range(16)]
    for x in rigids:
        if _valid_group(x.get("group")):
            groups[x["group"]].append(x)
    for g in range(14, -1, -1):
        if groups[g] and all(_atelier_dynamic(x)
                             and (x.get("mask", 0) & (1 << g))
                             for x in groups[g]):
            return g
    for g in range(14, -1, -1):
        if not groups[g]:
            return g
    return None if groups[15] else 15


def _collision_plan(model, i, base_mask):
    """Port of collisionPlan(): the exclusion mask for rigid i —
    its joint partners' groups (where the partner does not already
    exclude i's group), same-bone bodies, parent statics, and its
    own group when the group is purely atelier dynamics."""
    rigids, joints, bones = model.rigids, model.joints, model.bones
    x = rigids[i]
    if not _valid_group(x.get("group")):
        raise ValueError("spring_derivation: collision plan needs a "
                         "valid group on rigid %d" % i)
    named = set()
    for j in joints:
        if j.get("a") == i and j.get("b") != i:
            named.add(j["b"])
        if j.get("b") == i and j.get("a") != i:
            named.add(j["a"])
    if x.get("bone", -1) >= 0:
        parent = bones[x["bone"]]["parent"]
        for k, b in enumerate(rigids):
            if k != i and (b.get("bone") == x["bone"]
                           or (_atelier_dynamic(x)
                               and b.get("bone") == parent
                               and b.get("mode") == 0)):
                named.add(k)
    groups = set()
    for k in named:
        b = rigids[k]
        if _valid_group(b.get("group")) \
                and not (b.get("mask", 0) & (1 << x["group"])):
            groups.add(b["group"])
    if _atelier_dynamic(x) and all(
            k == i or other.get("group") != x["group"]
            or _atelier_dynamic(other)
            for k, other in enumerate(rigids)):
        groups.add(x["group"])
    bits = 0
    for g in groups:
        bits |= 1 << g
    mask = (base_mask | bits) & 0xFFFF
    shared = sorted(
        g for g in groups
        if any(k != i and b.get("group") == g and k not in named
               and not _atelier_dynamic(b)
               and not (b.get("mask", 0) & (1 << x["group"]))
               for k, b in enumerate(rigids)))
    return {"mask": mask, "groups": sorted(groups), "shared": shared}


def _apply_motion(model, rigid, joint, preset, profile):
    """Port of applyMotion(): the feel profile applied over the
    preset — per-axis multiplier matrices on the joint, mass and
    damping adjustments on the body (profile index 0 is the raw
    preset, by the artefact's own branch)."""
    d = model.profiles["derivation"]
    reach = preset["move"] * model.height * d["reach_factor"]
    angle = math.radians(preset["rot_deg"])
    if profile["index"] == 0:
        rigid["mass"] = float(preset["mass"])
        rigid["damp"] = float(preset["damp"])
        rigid["adamp"] = float(preset["adamp"])
    else:
        rigid["mass"] = preset["mass"] * profile["mass_factor"]
        rigid["damp"] = min(model.profiles["damp_cap"],
                            preset["damp"] + profile["damp_offset"])
        rigid["adamp"] = min(model.profiles["adamp_cap"],
                             preset["adamp"]
                             + profile["adamp_offset"])
    joint["hi"] = [a * reach for a in profile["move_mult"]]
    joint["lo"] = [-v for v in joint["hi"]]
    joint["ahi"] = [a * angle for a in profile["angle_mult"]]
    joint["alo"] = [-v for v in joint["ahi"]]
    joint["spring"] = [a * preset["stiff"]
                       for a in profile["spring_mult"]]
    joint["aspring"] = [a * preset["stiff"]
                        * d["angular_spring_factor"]
                        for a in profile["aspring_mult"]]


def _add_part(model, bone_idx, preset_key, profile):
    """Port of addPhysics(): anchor + dynamic capsule + type-0
    spring joint for one bone, then the feel profile, then the
    collision plan. Returns (anchor, dynamic, joint) indices."""
    profiles = model.profiles
    d = profiles["derivation"]
    preset = resolve_preset(profiles, preset_key)
    z = model.bones[bone_idx]
    if z["parent"] < 0 or z["parent"] == bone_idx:
        raise ValueError("spring_derivation: bone %r has no parent; "
                         "cannot anchor physics" % z["name"])
    if any(r.get("bone") == bone_idx and r.get("mode") != 0
           for r in model.rigids):
        raise ValueError("spring_derivation: bone %r already has a "
                         "dynamic rigid body" % z["name"])
    tail = model.bone_span(bone_idx)
    dv = [t - p for t, p in zip(tail, z["pos"])]
    length = max(_unit(dv), 0.0001)
    h = model.height
    cap = d["capsule"]
    radius = max(cap["radius_min_frac"] * h,
                 min(cap["radius_max_frac"] * h,
                     length * cap["radius_span_frac"]))
    size = [radius, max(0.0, length * cap["length_factor"]
                        - radius * 2), radius]
    rot = [math.atan2(dv[2], dv[1]), 0.0,
           -math.atan2(dv[0], math.hypot(dv[1], dv[2]))]
    pos = [p + v * cap["centre_frac"] for p, v in zip(z["pos"], dv)]
    a = len(model.rigids)
    dyn = a + 1
    q = len(model.joints)
    auto = _new_collision_group(model.rigids)
    anc = d["anchor"]
    anchor = {"name": z["name"] + " / 固定", "en": "PP Anchor",
              "bone": z["parent"],
              "group": 14 if auto == 15 else 15,
              "mask": anc["mask"], "shape": anc["shape"],
              "size": [radius * anc["radius_factor"]] * 3,
              "pos": list(z["pos"]), "rot": [0.0, 0.0, 0.0],
              "mass": 0.0, "damp": anc["damp"],
              "adamp": anc["adamp"], "bounce": anc["bounce"],
              "friction": anc["friction"], "mode": anc["mode"]}
    dyncfg = d["dynamic"]
    dynamic = {"name": z["name"] + " / " + preset["label_ja"],
               "en": "PP Dynamic", "bone": bone_idx,
               "group": auto if auto is not None else 15,
               "mask": dyncfg["mask"], "shape": dyncfg["shape"],
               "size": size, "pos": pos, "rot": rot,
               "mass": float(preset["mass"]),
               "damp": float(preset["damp"]),
               "adamp": float(preset["adamp"]),
               "bounce": dyncfg["bounce"],
               "friction": dyncfg["friction"], "mode": dyncfg["mode"]}
    v = preset["move"] * h * d["reach_factor"]
    ang = math.radians(preset["rot_deg"])
    joint = {"name": z["name"] + " / ばね", "en": "PP Spring",
             "type": 0, "a": a, "b": dyn, "pos": list(z["pos"]),
             "rot": [0.0, 0.0, 0.0],
             "lo": [-v] * 3, "hi": [v] * 3,
             "alo": [-ang] * 3, "ahi": [ang] * 3,
             "spring": [float(preset["stiff"])] * 3,
             "aspring": [preset["stiff"]
                         * d["angular_spring_factor"]] * 3}
    model.rigids.extend([anchor, dynamic])
    model.joints.append(joint)
    _apply_motion(model, dynamic, joint, preset, profile)
    if auto is not None:
        plan = _collision_plan(model, dyn, 0)
        dynamic["mask"] = plan["mask"]
        model.plans.append({"rigid": dyn, "groups": plan["groups"],
                            "shared": plan["shared"]})
    anchor_out = dict(anchor, index=a)
    dynamic_out = dict(dynamic, index=dyn)
    joint_out = dict(joint, index=q)
    model.new_rigids.extend([anchor_out, dynamic_out])
    model.new_joints.append(joint_out)
    return a, dyn, q


def _repaint(model, parent_idx, aux_name, center, radius, strength,
             half, vertices):
    """Port of addHelper()'s weight repaint: radial-falloff
    transfer of the parent bone's weight to the auxiliary bone.
    Protections, as in the artefact: SDEF/QDEF vertices, excluded
    vertices, and vertices outside the half-plane are never
    repainted; only the parent's own weight is ever taken (existing
    weights win); a vertex whose four slots are full is skipped
    rather than evicting another bone."""
    d = model.profiles["derivation"]["helper"]
    h = model.height
    parent_name = model.bones[parent_idx]["name"]
    patches = []
    for i, vtx in enumerate(vertices):
        if vtx.get("excluded"):
            continue
        if vtx.get("deform") in ("SDEF", "QDEF"):
            continue
        pos = vtx["pos"]
        if half is not None \
                and (pos[0] - half["x"]) * half["sign"] <= h * 0.0001:
            continue
        d2 = sum((c - p) ** 2 for c, p in zip(center, pos)) \
            / (radius * radius)
        if d2 >= 1:
            continue
        f = (1 - d2) ** 2 * strength
        if f < d["falloff_floor"]:
            continue
        old = {}
        for name, w in vtx.get("weights", []):
            if w > 0:
                old[name] = old.get(name, 0.0) + w
        parent_weight = old.get(parent_name, 0.0)
        if parent_weight < d["min_weight"]:
            continue
        transfer = parent_weight * f
        if transfer < d["min_weight"]:
            continue
        if parent_weight - transfer < 1e-7:
            transfer = parent_weight
            del old[parent_name]
        else:
            old[parent_name] = parent_weight - transfer
        if len(old) >= 4:
            continue
        old[aux_name] = transfer
        total = sum(old.values())
        patches.append({
            "vertex": i,
            "weights": [[k, w / total] for k, w in old.items()],
            "deform_after": "BDEF4"})
    return patches


def _add_helper(model, construct, vertices, mirrored=False):
    """One helper-bone construct (addHelper + its bone record);
    with `mirror`, the reflected construct follows (reflectedPaint:
    X flips around the seam; weights recompute against the target
    side's own vertices behind the seam half-plane)."""
    d = model.profiles["derivation"]["helper"]
    h = model.height
    parent_idx = model._bone_idx(construct["parent_bone"])
    parent = model.bones[parent_idx]
    center = [float(v) for v in construct["center"]]
    radius = float(construct["radius"])
    strength = float(construct["strength"])
    label = construct["label"]
    if not (radius > h * d["radius_min_frac"]
            and radius < h * d["radius_max_frac"]):
        raise ValueError("spring_derivation: helper radius %r "
                         "outside (%g, %g) for height %g"
                         % (radius, h * d["radius_min_frac"],
                            h * d["radius_max_frac"], h))
    if not all(math.isfinite(v) for v in center):
        raise ValueError("spring_derivation: helper center must "
                         "be finite")
    if not (d["strength_min"] < strength <= d["strength_max"]):
        raise ValueError("spring_derivation: helper strength %r "
                         "outside (%g, %g]"
                         % (strength, d["strength_min"],
                            d["strength_max"]))
    aux_idx = len(model.bones)
    aux_name = "補助_%s_%d" % (label, aux_idx)
    half = construct.get("half")
    patches = _repaint(model, parent_idx, aux_name, center, radius,
                       strength, half, vertices)
    if len(patches) < d["min_vertices"]:
        raise ValueError("spring_derivation: helper %r repaints "
                         "%d vertices; %d required (parent bone, "
                         "radius, free weight slots)"
                         % (label, len(patches), d["min_vertices"]))
    bone = {"index": aux_idx, "name": aux_name,
            "en": "PP Assist %d" % aux_idx,
            "pos": center, "parent": parent_idx,
            "parent_name": parent["name"], "tail": -1,
            "tail_off": [0.0, -radius * d["tail_drop_factor"], 0.0],
            "layer": parent["layer"], "flags": d["flags"]}
    model.bones.append({
        "name": aux_name, "parent_name": parent["name"],
        "parent": parent_idx, "pos": list(center), "tail": None,
        "tail_off": list(bone["tail_off"]), "layer": parent["layer"]})
    model.bone_index[aux_name] = aux_idx
    model.bones_added.append(bone)
    for p in patches:
        p["bone"] = aux_name
    model.weight_patches.extend(patches)
    if "preset" in construct or "profile" in construct:
        if "preset" not in construct:
            raise ValueError("spring_derivation: helper %r names a "
                             "profile but no preset" % label)
        profile = resolve_profile(model.profiles,
                                  construct.get("profile"))
        _add_part(model, aux_idx, construct["preset"], profile)
    if construct.get("mirror") and not mirrored:
        seam_x = float(construct["mirror"]["seam_x"])
        reflected = dict(construct)
        reflected["center"] = [2 * seam_x - center[0], center[1],
                               center[2]]
        sign = 1 if reflected["center"][0] > seam_x else -1
        reflected["half"] = {"x": seam_x, "sign": sign}
        reflected.pop("mirror", None)
        _add_helper(model, reflected, vertices, mirrored=True)
    return aux_idx


def derive_physics(section, profiles=None):
    """Derive the record set for one foundry-physics/1 section.
    Pure: inputs are not mutated; the same section always yields
    the same records."""
    if profiles is None:
        profiles = load_profiles()
    if section.get("format", SECTION_FORMAT) != SECTION_FORMAT:
        raise ValueError("spring_derivation: not a %s section"
                         % SECTION_FORMAT)
    section = json.loads(json.dumps(section))  # detach from caller
    model = _Model(section, profiles)
    for part in section.get("parts", []):
        bone_idx = model._bone_idx(part["bone"])
        preset_key = part.get("preset")
        if preset_key is None:
            preset_key = match_preset(profiles,
                                      model.bones[bone_idx]["name"])
            if preset_key is None:
                raise ValueError(
                    "spring_derivation: no preset matches bone %r; "
                    "name one in the part entry"
                    % model.bones[bone_idx]["name"])
        profile = resolve_profile(profiles, part.get("profile"))
        _add_part(model, bone_idx, preset_key, profile)
    vertices = section.get("vertices", [])
    for construct in section.get("helper_bones", []):
        _add_helper(model, construct, vertices)
    return {"format": RECORDS_FORMAT, "height": model.height,
            "rigids": model.new_rigids, "joints": model.new_joints,
            "bones_added": model.bones_added,
            "weight_patches": model.weight_patches,
            "plans": model.plans}


def main(argv):
    if len(argv) not in (2, 3):
        print(__doc__)
        return 2
    with open(argv[1]) as f:
        section = json.load(f)
    records = derive_physics(section)
    out = argv[2] if len(argv) == 3 else None
    blob = json.dumps(records, indent=1, sort_keys=True) + "\n"
    if out:
        with open(out, "w") as f:
            f.write(blob)
        print("spring_derivation: %d rigids, %d joints, %d bones, "
              "%d patches -> %s"
              % (len(records["rigids"]), len(records["joints"]),
                 len(records["bones_added"]),
                 len(records["weight_patches"]), out))
    else:
        sys.stdout.write(blob)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
