"""Bake a torogao-facecurves/1 document onto an estate anime
face through a torogao-facecrosswalk/1 register.

The crosswalk counterpart of a2f_bake.py: where that script keys
ARKit-named shape keys directly, this one routes every ARKit
channel through the register (rows + combine rules + clamps, see
a2f_crosswalk_core.py) and keys the target's estate-named panel.
Bone channels the register declares in bone_passthrough are
keyed verbatim onto the armature's pose bones in the same pass
(the direct bake's semantics: rotation_euler / location
components, LINEAR) - no second pass, no projection.
Accounting is total or the bake refuses: every document channel
routed, listed unmapped or declared carried, every panel key
driven or listed undriven, every carried bone present on the
rig, and every driven key's live slider range must still
match the register's recorded measurement - a panel that changed
since the register was measured fails loud instead of baking
against stale scales.

  blender -b <in.blend> -noaudio --python a2f_crosswalk_bake.py -- \
      curves.json crosswalk.json <out.blend> <report.json> \
      [TargetObject] [Armature]
"""

import importlib.util
import json
import os
import sys

import bpy

# Bone channel component -> (pose property, index); the same
# table the direct bake (a2f_bake.py) keys by.
BONE_COMPONENTS = {
    "rotation.x": ("rotation_euler", 0),
    "rotation.y": ("rotation_euler", 1),
    "rotation.z": ("rotation_euler", 2),
    "translation.x": ("location", 0),
    "translation.y": ("location", 1),
    "translation.z": ("location", 2),
}


def _load_core():
    here = os.path.dirname(os.path.abspath(__file__))
    spec = importlib.util.spec_from_file_location(
        "a2f_crosswalk_core", os.path.join(here, "a2f_crosswalk_core.py")
    )
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def action_fcurves(action):
    """F-curves of an action across Blender API generations
    (same resolution as a2f_bake.py / a2f_census.py)."""
    if hasattr(action, "fcurves"):
        return list(action.fcurves)
    out = []
    slots = list(getattr(action, "slots", []))
    for layer in action.layers:
        for strip in layer.strips:
            bags = []
            cb = getattr(strip, "channelbag", None)
            if callable(cb):
                for slot in slots:
                    try:
                        bags.append(cb(slot))
                    except TypeError:
                        pass
            elif cb is not None:
                bags.append(cb)
            bags.extend(getattr(strip, "channelbags", []) or [])
            for bag in bags:
                out.extend(bag.fcurves)
    return out


def _find_armature(arm_name, bone_names):
    """The armature whose pose bones carry bone_names. An explicit
    name wins; otherwise the rig must be unambiguous - exactly one
    armature holding every needed bone. Anything else fails loud:
    keying gaze onto the wrong rig is worse than not keying it."""
    if arm_name is not None:
        arm = bpy.data.objects.get(arm_name)
        if arm is None or arm.type != "ARMATURE":
            raise RuntimeError(f"armature {arm_name} not found")
        return arm
    candidates = [
        obj
        for obj in bpy.data.objects
        if obj.type == "ARMATURE"
        and bone_names <= {b.name for b in obj.pose.bones}
    ]
    if len(candidates) != 1:
        raise RuntimeError(
            f"need exactly one armature carrying bones {sorted(bone_names)}, "
            f"found {[obj.name for obj in candidates]}; name one explicitly"
        )
    return candidates[0]


def _with_index(vec, index, value):
    out = list(vec)
    out[index] = value
    return out


def main():
    core = _load_core()
    argv = sys.argv[sys.argv.index("--") + 1:]
    curves_path, reg_path, out_path, report_path = argv[0], argv[1], argv[2], argv[3]
    target_name = argv[4] if len(argv) > 4 else "Wrenna_Body"
    arm_name = argv[5] if len(argv) > 5 else None

    doc = core.load_curves(curves_path)
    reg = core.load_register(reg_path)
    frames = int(doc["frame_count"])

    target = bpy.data.objects.get(target_name)
    if target is None or target.data.shape_keys is None:
        raise RuntimeError(f"target {target_name} with shape keys not found")
    key_blocks = target.data.shape_keys.key_blocks
    panel = [kb.name for kb in key_blocks if kb.name != "Basis"]

    # The register is a measured record: if a driven key's live
    # slider range has moved since measurement, the scales in the
    # register no longer describe this panel. Fail loud.
    measured = reg["panel_measurements"]["keys"]
    ranges = {}
    for name in panel:
        kb = key_blocks[name]
        live = (float(kb.slider_min), float(kb.slider_max))
        ranges[name] = live
        rec = measured.get(name)
        if rec is not None and (
            abs(live[0] - float(rec["slider"][0])) > 1e-9
            or abs(live[1] - float(rec["slider"][1])) > 1e-9
        ):
            raise RuntimeError(
                f"panel changed since register measurement: {name} live range "
                f"{live} != recorded {rec['slider']}"
            )

    summary = core.account(reg, doc, panel)
    curves, clamp_counts = core.compute_estate_curves(reg, doc, ranges)

    scene = bpy.context.scene
    scene.render.fps = int(doc["fps"])
    scene.frame_start = 1
    scene.frame_end = frames

    for estate in summary["driven_estate"]:
        kb = key_blocks[estate]
        for i, v in enumerate(curves[estate]):
            kb.value = float(v)
            kb.keyframe_insert(data_path="value", frame=i + 1)

    # Bone channels the register carries: keyed verbatim onto the
    # pose bones of the same names, in this same pass. A carried
    # bone the rig does not have fails the bake - carried is a
    # promise, not a hope.
    carried = summary["carried_bones"]
    arm = None
    bone_report = {}
    if carried:
        values_by_name = core.bone_curves(doc)
        bone_names = {name.rsplit(".", 2)[0] for name in carried}
        arm = _find_armature(arm_name, bone_names)
        missing = []
        for name in carried:
            bone_name, comp_kind, axis = name.rsplit(".", 2)
            spec = BONE_COMPONENTS.get(f"{comp_kind}.{axis}")
            pb = arm.pose.bones.get(bone_name) if spec is not None else None
            if pb is None or spec is None:
                missing.append(name)
                continue
            prop, index = spec
            if prop == "rotation_euler":
                pb.rotation_mode = "XYZ"
            for i, v in enumerate(values_by_name[name]):
                setattr(pb, prop, _with_index(getattr(pb, prop), index, float(v)))
                pb.keyframe_insert(data_path=prop, index=index, frame=i + 1)
            bone_report[name] = {
                "min": min(values_by_name[name]),
                "max": max(values_by_name[name]),
            }
        if missing:
            raise RuntimeError(
                f"carried bone channels with no pose bone on {arm.name}: {missing}"
            )

    # Linear interpolation everywhere: the document is the truth,
    # the bake must not ease between its samples.
    owners = [target.data.shape_keys]
    if arm is not None:
        owners.append(arm)
    for owner in owners:
        if owner.animation_data is not None and owner.animation_data.action is not None:
            for fc in action_fcurves(owner.animation_data.action):
                for kp in fc.keyframe_points:
                    kp.interpolation = "LINEAR"

    report = {
        "format": "torogao-facecrosswalk-bake/1",
        "face": reg["face"]["id"],
        "curves": curves_path,
        "crosswalk": reg_path,
        "target": target_name,
        "fps": int(doc["fps"]),
        "frames": frames,
        "rows_applied": len(reg["rows"]),
        "mapped_arkit": summary["mapped_arkit"],
        "unmapped_arkit": summary["unmapped_arkit"],
        "driven_estate": {
            name: {
                "min": min(curves[name]),
                "max": max(curves[name]),
                "clamped_frames": clamp_counts[name],
            }
            for name in summary["driven_estate"]
        },
        "undriven_estate": summary["undriven_estate"],
        "armature": arm.name if arm is not None else None,
        "bone_channels": bone_report,
        "panel_range_check": "match",
    }
    with open(report_path, "w") as fh:
        json.dump(report, fh, indent=1, sort_keys=True)
    bpy.ops.wm.save_as_mainfile(filepath=out_path)
    print(
        f"CROSSWALK_BAKE_OK driven={len(summary['driven_estate'])} "
        f"mapped={len(summary['mapped_arkit'])} unmapped={len(summary['unmapped_arkit'])} "
        f"bones={len(bone_report)}"
    )


if __name__ == "__main__":
    main()
