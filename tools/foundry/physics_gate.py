#!/usr/bin/env python3
"""physics_gate.py — the foundry spring-derivation gate.

    python3 physics_gate.py --out build/physics-gate

Verifies spring_derivation.py against fixtures hand-computed from
the Physics Atelier mechanism census (assessment DETERMINATION.md
sec.3, cross-checked against the artefact's applyMotion /
addPhysics / addHelper / collisionPlan source — the artefact itself
was never executed):

  * GEOMETRY: capsule sizing / centre / rotation for four bone
    spans (unit, long-clamped, short-floored, diagonal), the static
    anchor's size/group/mask, and the empty-model collision plan.
  * MOTION: every preset x every feel profile (16 combinations) —
    mass, both dampings, and the joint's per-axis movement /
    rotation limits and spring constants, as literal expected
    values at height 16.
  * COLLISION: group recycling and mask planning against
    pre-existing bodies (occupied group; recyclable atelier group).
  * HELPER BONES: the radial-falloff repaint (falloff values,
    SDEF/excluded/slot protections, full-transfer, mirroring with
    its seam half-plane) and the refusal conditions.
  * RESOLUTION + DETERMINISM: preset matching by bone name
    (incl. the hip side variants), named refusals for invalid
    requests, and byte-identical records across two derivations.

Writes physics_gate_result.json into --out and prints the table.
Exit code 0 iff every row passes. No Blender required. The
27-landmark factory gate (gate.py) is the separate, unregressed
gate for the builder route.
"""
import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import spring_derivation as sd  # noqa: E402

TOL = 1e-9
H = 16.0

# Hand-computed from the census: reach = move * 16 * 0.1,
# angle = rot * pi/180; profile rows per applyMotion (mass factor,
# damping offsets with caps .95/.97, per-axis multiplier matrices;
# angular spring = stiff * 0.65 * multiplier).
EXPECTED_MOTION = {
 "arm/0": {"mass": 0.65, "damp": 0.7, "adamp": 0.78,
   "hi": [0.0416, 0.0416, 0.0416],
   "ahi": [0.22689280275926285, 0.22689280275926285, 0.22689280275926285],
   "spring": [42, 42, 42], "aspring": [27.3, 27.3, 27.3]},
 "arm/1": {"mass": 0.7344999999999999, "damp": 0.62, "adamp": 0.7000000000000001,
   "hi": [0.06448, 0.065728, 0.06032],
   "ahi": [0.317649923862968, 0.3017674276698196, 0.32899456400093113],
   "spring": [21.0, 22.26, 25.62], "aspring": [16.107, 18.018, 15.288000000000002]},
 "arm/2": {"mass": 0.611, "damp": 0.84, "adamp": 0.91,
   "hi": [0.014144, 0.028288, 0.029951999999999996],
   "ahi": [0.15655603390389136, 0.16336281798666924, 0.08395033702092726],
   "spring": [87.36, 71.39999999999999, 67.2], "aspring": [45.318, 42.861, 57.330000000000005]},
 "arm/3": {"mass": 0.5850000000000001, "damp": 0.9299999999999999, "adamp": 0.97,
   "hi": [0.007487999999999999, 0.019136, 0.021632],
   "ahi": [0.12025318546240932, 0.12252211349000194, 0.04991641660703783],
   "spring": [131.04, 102.9, 95.75999999999999], "aspring": [64.428, 61.425000000000004, 83.265]},
 "thigh/0": {"mass": 1.25, "damp": 0.64, "adamp": 0.71,
   "hi": [0.05600000000000001, 0.05600000000000001, 0.05600000000000001],
   "ahi": [0.20943951023931953, 0.20943951023931953, 0.20943951023931953],
   "spring": [54, 54, 54], "aspring": [35.1, 35.1, 35.1]},
 "thigh/1": {"mass": 1.4124999999999999, "damp": 0.56, "adamp": 0.63,
   "hi": [0.08680000000000002, 0.08848000000000002, 0.08120000000000001],
   "ahi": [0.29321531433504733, 0.278554548618295, 0.3036872898470133],
   "spring": [27.0, 28.62, 32.94], "aspring": [20.709, 23.166, 19.656000000000002]},
 "thigh/2": {"mass": 1.1749999999999998, "damp": 0.78, "adamp": 0.84,
   "hi": [0.019040000000000005, 0.03808000000000001, 0.04032],
   "ahi": [0.14451326206513046, 0.15079644737231004, 0.07749261878854823],
   "spring": [112.32000000000001, 91.8, 86.4], "aspring": [58.266000000000005, 55.107, 73.71000000000001]},
 "thigh/3": {"mass": 1.125, "damp": 0.87, "adamp": 0.9099999999999999,
   "hi": [0.01008, 0.025760000000000005, 0.029120000000000004],
   "ahi": [0.11100294042683936, 0.11309733552923255, 0.0460766922526503],
   "spring": [168.48000000000002, 132.3, 123.11999999999999], "aspring": [82.836, 78.97500000000001, 107.05499999999999]},
 "belly/0": {"mass": 0.72, "damp": 0.6, "adamp": 0.7,
   "hi": [0.044800000000000006, 0.044800000000000006, 0.044800000000000006],
   "ahi": [0.15707963267948966, 0.15707963267948966, 0.15707963267948966],
   "spring": [32, 32, 32], "aspring": [20.8, 20.8, 20.8]},
 "belly/1": {"mass": 0.8135999999999999, "damp": 0.52, "adamp": 0.62,
   "hi": [0.06944000000000002, 0.07078400000000001, 0.06496],
   "ahi": [0.2199114857512855, 0.20891591146372127, 0.22776546738526],
   "spring": [16.0, 16.96, 19.52], "aspring": [12.272, 13.728000000000002, 11.648000000000001]},
 "belly/2": {"mass": 0.6768, "damp": 0.74, "adamp": 0.83,
   "hi": [0.015232000000000002, 0.030464000000000005, 0.03225600000000001],
   "ahi": [0.10838494654884785, 0.11309733552923255, 0.05811946409141117],
   "spring": [66.56, 54.4, 51.2], "aspring": [34.528, 32.656000000000006, 43.68000000000001]},
 "belly/3": {"mass": 0.648, "damp": 0.83, "adamp": 0.8999999999999999,
   "hi": [0.008064000000000002, 0.020608000000000005, 0.023296000000000004],
   "ahi": [0.08325220532012952, 0.08482300164692443, 0.034557519189487726],
   "spring": [99.84, 78.4, 72.96], "aspring": [49.088, 46.800000000000004, 63.44]},
 "hip/0": {"mass": 1.12, "damp": 0.63, "adamp": 0.74,
   "hi": [0.05600000000000001, 0.05600000000000001, 0.05600000000000001],
   "ahi": [0.19198621771937624, 0.19198621771937624, 0.19198621771937624],
   "spring": [40, 40, 40], "aspring": [26.0, 26.0, 26.0]},
 "hip/1": {"mass": 1.2656, "damp": 0.55, "adamp": 0.66,
   "hi": [0.08680000000000002, 0.08848000000000002, 0.08120000000000001],
   "ahi": [0.26878070480712674, 0.2553416695667704, 0.27838001569309556],
   "spring": [20.0, 21.200000000000003, 24.4], "aspring": [15.34, 17.160000000000004, 14.560000000000002]},
 "hip/2": {"mass": 1.0528, "damp": 0.77, "adamp": 0.87,
   "hi": [0.019040000000000005, 0.03808000000000001, 0.04032],
   "ahi": [0.13247049022636959, 0.13823007675795088, 0.0710349005561692],
   "spring": [83.2, 68.0, 64.0], "aspring": [43.16, 40.82000000000001, 54.6]},
 "hip/3": {"mass": 1.0080000000000002, "damp": 0.86, "adamp": 0.94,
   "hi": [0.01008, 0.025760000000000005, 0.029120000000000004],
   "ahi": [0.10175269539126941, 0.10367255756846318, 0.04223696789826277],
   "spring": [124.80000000000001, 98.0, 91.19999999999999], "aspring": [61.36, 58.5, 79.3]},
}

# Capsule geometry at h=16: radius = clamp(L*0.30, 0.24, 0.912);
# size = [r, max(0, 0.64L - 2r), r]; centre at 36% along the span;
# rot = [atan2(dz,dy), 0, -atan2(dx, hypot(dy,dz))].
EXPECTED_GEOM = {
 "G1": {"pos": [0, 10, 0], "tail": [0, 9, 0], "radius": 0.3,
        "size": [0.3, 0.040000000000000036, 0.3],
        "cpos": [0.0, 9.64, 0.0], "rot": [3.141592653589793, 0, 0.0],
        "anchor_size": [0.156, 0.156, 0.156]},
 "G2": {"pos": [0, 12, 0], "tail": [0, 8, 0], "radius": 0.912,
        "size": [0.912, 0.736, 0.912],
        "cpos": [0.0, 10.56, 0.0], "rot": [3.141592653589793, 0, 0.0],
        "anchor_size": [0.47424000000000005, 0.47424000000000005,
                        0.47424000000000005]},
 "G3": {"pos": [0, 10, 0], "tail": [0, 9.8, 0], "radius": 0.24,
        "size": [0.24, 0.0, 0.24],
        "cpos": [0.0, 9.928, 0.0], "rot": [3.141592653589793, 0, 0.0],
        "anchor_size": [0.1248, 0.1248, 0.1248]},
 "G4": {"pos": [1, 10, 0], "tail": [2, 9, 0],
        "radius": 0.4242640687119285,
        "size": [0.4242640687119285, 0.056568542494923935,
                 0.4242640687119285],
        "cpos": [1.3599999999999999, 9.64, 0.0],
        "rot": [3.141592653589793, 0, -0.7853981633974483],
        "anchor_size": [0.22061731573020282, 0.22061731573020282,
                        0.22061731573020282]},
}

ROWS = []


def row(name, ok, detail=""):
    ROWS.append({"name": name, "pass": bool(ok), "detail": detail})


def close(a, b):
    return abs(a - b) <= TOL * max(1.0, abs(b))


def vec_close(a, b):
    return len(a) == len(b) and all(close(x, y) for x, y in zip(a, b))


def section(bones, parts=None, **kw):
    s = {"format": "foundry-physics/1", "height": H, "bones": bones}
    if parts is not None:
        s["parts"] = parts
    s.update(kw)
    return s


def two_bones(tail):
    return [{"name": "親", "parent": None, "pos": [0, 11, 0],
             "tail": [0, 10, 0]},
            {"name": "テスト", "parent": "親", "pos": [0, 10, 0],
             "tail": tail}]


def geom_bones(pos, tail):
    return [{"name": "親", "parent": None,
             "pos": [pos[0], pos[1] + 1, pos[2]],
             "tail": list(pos)},
            {"name": "テスト", "parent": "親", "pos": list(pos),
             "tail": list(tail)}]


def check_geometry():
    for gid, g in EXPECTED_GEOM.items():
        rec = sd.derive_physics(section(
            geom_bones(g["pos"], g["tail"]),
            [{"bone": "テスト", "preset": "arm", "profile": "soft"}]))
        anchor, dyn = rec["rigids"]
        joint = rec["joints"][0]
        ok = (vec_close(dyn["size"], g["size"])
              and vec_close(dyn["pos"], g["cpos"])
              and vec_close(dyn["rot"], g["rot"])
              and vec_close(anchor["size"], g["anchor_size"])
              and anchor["group"] == 15 and dyn["group"] == 14
              and anchor["mask"] == 65535 and dyn["mask"] == 16384
              and anchor["mode"] == 0 and dyn["mode"] == 2
              and anchor["shape"] == 0 and dyn["shape"] == 2
              and joint["a"] == anchor["index"]
              and joint["b"] == dyn["index"]
              and joint["type"] == 0)
        row("geometry/%s" % gid, ok,
            "size=%s pos=%s" % (dyn["size"], dyn["pos"]))


def check_motion():
    for key, exp in EXPECTED_MOTION.items():
        preset, prof = key.split("/")
        rec = sd.derive_physics(section(
            two_bones([0, 9, 0]),
            [{"bone": "テスト", "preset": preset,
              "profile": int(prof)}]))
        dyn = rec["rigids"][1]
        joint = rec["joints"][0]
        ok = (close(dyn["mass"], exp["mass"])
              and close(dyn["damp"], exp["damp"])
              and close(dyn["adamp"], exp["adamp"])
              and vec_close(joint["hi"], exp["hi"])
              and vec_close(joint["lo"], [-v for v in exp["hi"]])
              and vec_close(joint["ahi"], exp["ahi"])
              and vec_close(joint["alo"], [-v for v in exp["ahi"]])
              and vec_close(joint["spring"], exp["spring"])
              and vec_close(joint["aspring"], exp["aspring"]))
        row("motion/%s" % key, ok,
            "mass=%s damp=%s adamp=%s" % (dyn["mass"], dyn["damp"],
                                          dyn["adamp"]))


def _existing(group, mode, mask, en, name, bone="親"):
    return {"name": name, "en": en, "bone": bone, "group": group,
            "mask": mask, "shape": 0, "size": [0.1, 0.1, 0.1],
            "pos": [0, 11, 0], "rot": [0, 0, 0], "mass": 0.0,
            "damp": 0.5, "adamp": 0.5, "bounce": 0.0,
            "friction": 0.5, "mode": mode}


def check_collision():
    # C2: group 14 held by a static non-atelier body -> dynamic
    # takes group 13; mask excludes the parent static's group (14)
    # and its own group (13): (1<<14)|(1<<13) = 24576.
    rec = sd.derive_physics(section(
        two_bones([0, 9, 0]),
        [{"bone": "テスト", "preset": "arm", "profile": "soft"}],
        existing_rigids=[_existing(14, 0, 0, "Existing", "既存")]))
    dyn = rec["rigids"][1]
    row("collision/occupied-group",
        dyn["group"] == 13 and dyn["mask"] == 24576
        and rec["rigids"][0]["group"] == 15,
        "group=%s mask=%s" % (dyn["group"], dyn["mask"]))
    # C3: group 14 held by an atelier dynamic that excludes its
    # own group -> recycled; mask excludes own group only.
    rec = sd.derive_physics(section(
        two_bones([0, 9, 0]),
        [{"bone": "テスト", "preset": "arm", "profile": "soft"}],
        existing_rigids=[_existing(14, 2, 16384, "PP Dynamic",
                                   "PP7")]))
    dyn = rec["rigids"][1]
    row("collision/recycled-group",
        dyn["group"] == 14 and dyn["mask"] == 16384,
        "group=%s mask=%s" % (dyn["group"], dyn["mask"]))


HELPER_BONES = [
    {"name": "下半身", "parent": None, "pos": [0, 10, 0],
     "tail": [0, 9, 0], "layer": 0},
    {"name": "other", "parent": "下半身", "pos": [0, 9, 0],
     "tail": [0, 8, 0]},
    {"name": "a", "parent": "下半身", "pos": [1, 9, 0],
     "tail": [1, 8, 0]},
    {"name": "b", "parent": "下半身", "pos": [-1, 9, 0],
     "tail": [-1, 8, 0]},
    {"name": "c", "parent": "下半身", "pos": [0, 9, 1],
     "tail": [0, 8, 1]},
]


def vtx(pos, weights, deform="BDEF", excluded=False):
    return {"pos": pos, "weights": weights, "deform": deform,
            "excluded": excluded}


def patches_by_vertex(rec):
    out = {}
    for p in rec["weight_patches"]:
        out.setdefault(p["vertex"], {})[p["bone"]] = dict(
            p["weights"])
    return out


def check_helper():
    aux = "補助_テスト_5"
    verts = [
        vtx([0, 10, 0], [["下半身", 0.8], ["other", 0.2]]),
        vtx([1, 10, 0], [["下半身", 1.0]]),
        vtx([0, 10, 0], [["下半身", 1.0]], deform="SDEF"),
        vtx([0, 10, 0], [["other", 1.0]]),
        vtx([3, 10, 0], [["下半身", 1.0]]),
        vtx([0.5, 10, 0], [["下半身", 0.5], ["a", 0.2], ["b", 0.2],
                           ["c", 0.1]]),
        vtx([-1, 10, 0], [["下半身", 1.0]]),
        vtx([0, 10, 0], [["下半身", 1.0]], excluded=True),
        vtx([0, 11, 0], [["下半身", 1.0]]),
    ]
    rec = sd.derive_physics(section(
        HELPER_BONES, [],
        vertices=verts,
        helper_bones=[{"parent_bone": "下半身", "label": "テスト",
                        "center": [0, 10, 0], "radius": 2.0,
                        "strength": 0.55}]))
    bone = rec["bones_added"][0]
    pbv = patches_by_vertex(rec)
    exp0 = {"下半身": 0.36, "other": 0.2, aux: 0.44}
    exp1 = {"下半身": 0.690625, aux: 0.309375}
    ok = (bone["name"] == aux and bone["parent"] == 0
          and bone["tail_off"] == [0.0, -0.86, 0.0]
          and bone["flags"] == 30
          and sorted(pbv.keys()) == [0, 1, 6, 8]
          and all(close(pbv[v][aux][aux], exp[aux])
                  and close(pbv[v][aux]["下半身"],
                            exp["下半身"])
                  for v, exp in ((0, exp0), (1, exp1), (6, exp1),
                                 (8, exp1)))
          and close(pbv[0][aux]["other"], 0.2))
    row("helper/repaint+protections", ok,
        "patched=%s" % sorted(pbv.keys()))

    # Full transfer at strength 1: the parent leaves the slot list.
    bones2 = HELPER_BONES[:2]
    aux2 = "補助_フル_2"
    verts2 = [vtx([0, 10, 0], [["下半身", 0.5], ["other", 0.5]])] * 4
    rec = sd.derive_physics(section(
        bones2, [], vertices=verts2,
        helper_bones=[{"parent_bone": "下半身", "label": "フル",
                        "center": [0, 10, 0], "radius": 2.0,
                        "strength": 1.0}]))
    pbv = patches_by_vertex(rec)
    ok = len(pbv) == 4 and all(
        pbv[v][aux2] == {"other": 0.5, aux2: 0.5} for v in pbv)
    row("helper/full-transfer", ok, "patches=%d" % len(pbv))

    # Mirror: X flips around seam 0; the seam half-plane keeps the
    # original side out of the mirrored repaint.
    aux_o, aux_m = "補助_ミラー_2", "補助_ミラー_3"
    verts3 = [vtx([1, 10, 0], [["下半身", 1.0]]),
              vtx([0.5, 10, 0], [["下半身", 1.0]]),
              vtx([1, 11, 0], [["下半身", 1.0]]),
              vtx([1, 9, 0], [["下半身", 1.0]]),
              vtx([-1, 10, 0], [["下半身", 1.0]]),
              vtx([-0.5, 10, 0], [["下半身", 1.0]]),
              vtx([-1, 11, 0], [["下半身", 1.0]]),
              vtx([-1, 9, 0], [["下半身", 1.0]])]
    rec = sd.derive_physics(section(
        bones2, [], vertices=verts3,
        helper_bones=[{"parent_bone": "下半身", "label": "ミラー",
                        "center": [1, 10, 0], "radius": 2.0,
                        "strength": 0.55, "mirror": {"seam_x": 0}}]))
    names = [b["name"] for b in rec["bones_added"]]
    pbv = patches_by_vertex(rec)
    ok = (names == [aux_o, aux_m]
          and rec["bones_added"][1]["pos"] == [-1.0, 10.0, 0.0]
          and close(pbv[0][aux_o][aux_o], 0.55)
          and close(pbv[4][aux_m][aux_m], 0.55)
          and aux_m not in pbv[0] and aux_o not in pbv[4]
          and close(pbv[5][aux_o][aux_o], 0.1052734375)
          and close(pbv[5][aux_m][aux_m], 0.4833984375))
    row("helper/mirror", ok, "bones=%s" % names)


def expect_refusal(name, section_obj):
    try:
        sd.derive_physics(section_obj)
    except ValueError:
        row("refusal/%s" % name, True)
        return
    row("refusal/%s" % name, False, "no ValueError raised")


def check_refusals():
    expect_refusal("parentless-part", section(
        two_bones([0, 9, 0]), [{"bone": "親", "preset": "arm"}]))
    dup = section(two_bones([0, 9, 0]),
                  [{"bone": "テスト", "preset": "arm"},
                   {"bone": "テスト", "preset": "arm"}])
    expect_refusal("duplicate-dynamic", dup)
    expect_refusal("unknown-profile", section(
        two_bones([0, 9, 0]),
        [{"bone": "テスト", "preset": "arm", "profile": "loud"}]))
    expect_refusal("unknown-preset", section(
        two_bones([0, 9, 0]),
        [{"bone": "テスト", "preset": "tail"}]))
    expect_refusal("unmatched-bone", section(
        two_bones([0, 9, 0]), [{"bone": "テスト"}]))
    base = {"parent_bone": "下半身", "label": "x",
            "center": [0, 10, 0], "radius": 2.0, "strength": 0.55}
    verts = [vtx([0, 10, 0], [["下半身", 1.0]])] * 4
    bad = dict(base, radius=0.1)
    expect_refusal("helper-radius", section(
        HELPER_BONES[:2], [], vertices=verts, helper_bones=[bad]))
    bad = dict(base, strength=0.02)
    expect_refusal("helper-strength", section(
        HELPER_BONES[:2], [], vertices=verts, helper_bones=[bad]))
    expect_refusal("helper-too-few", section(
        HELPER_BONES[:2], [], vertices=verts[:3],
        helper_bones=[base]))


def check_resolution_determinism():
    prof = sd.load_profiles()
    ok = (sd.match_preset(prof, "左腕") == "arm"
          and sd.match_preset(prof, "左太もも") == "thigh"
          and sd.match_preset(prof, "お腹") == "belly"
          and sd.match_preset(prof, "左尻") == "hip_left"
          and sd.match_preset(prof, "右尻") == "hip_right"
          and sd.match_preset(prof, "下半身") == "hip"
          and sd.resolve_profile(prof, None)["id"] == "standard")
    row("resolution/preset-matching", ok)
    # name-matched part end to end: 左尻 + standard profile.
    bones = [{"name": "下半身", "parent": None, "pos": [0, 10, 0],
              "tail": [0, 9, 0]},
             {"name": "左尻", "parent": "下半身", "pos": [0.5, 10, 0],
              "tail": [0.5, 9, 0]}]
    rec = sd.derive_physics(section(bones, [{"bone": "左尻"}]))
    dyn = rec["rigids"][1]
    row("resolution/hip-side-variant",
        dyn["name"] == "左尻 / 左尻"
        and close(dyn["mass"], EXPECTED_MOTION["hip/2"]["mass"]),
        "name=%s mass=%s" % (dyn["name"], dyn["mass"]))
    # Determinism over a combined section.
    combo = section(
        HELPER_BONES,
        [{"bone": "a", "preset": "arm", "profile": "standard"},
         {"bone": "b", "preset": "thigh", "profile": "very_soft"}],
        vertices=[vtx([0, 10, 0], [["下半身", 0.8], ["other", 0.2]]),
                  vtx([1, 10, 0], [["下半身", 1.0]]),
                  vtx([-1, 10, 0], [["下半身", 1.0]]),
                  vtx([0, 11, 0], [["下半身", 1.0]])],
        helper_bones=[{"parent_bone": "下半身", "label": "テスト",
                        "center": [0, 10, 0], "radius": 2.0,
                        "strength": 0.55}])
    r1 = sd.derive_physics(combo)
    r2 = sd.derive_physics(combo)
    b1 = json.dumps(r1, indent=1, sort_keys=True)
    b2 = json.dumps(r2, indent=1, sort_keys=True)
    row("determinism/byte-identical", b1 == b2,
        "%d rigids, %d joints, %d patches"
        % (len(r1["rigids"]), len(r1["joints"]),
           len(r1["weight_patches"])))


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    check_geometry()
    check_motion()
    check_collision()
    check_helper()
    check_refusals()
    check_resolution_determinism()
    os.makedirs(a.out, exist_ok=True)
    passed = sum(1 for r in ROWS if r["pass"])
    result = {"format": "foundry-physics-gate/1",
              "pass": passed == len(ROWS),
              "passed": passed, "total": len(ROWS), "rows": ROWS}
    with open(os.path.join(a.out, "physics_gate_result.json"),
              "w") as f:
        json.dump(result, f, indent=1, sort_keys=True)
        f.write("\n")
    for r in ROWS:
        print("%s %-34s %s" % ("PASS" if r["pass"] else "FAIL",
                                r["name"], r["detail"]))
    print("physics_gate: %d/%d" % (passed, len(ROWS)))
    return 0 if result["pass"] else 1


if __name__ == "__main__":
    sys.exit(main())
