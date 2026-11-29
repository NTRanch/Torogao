"""Bake a torogao-facecurves/1 document onto a .blend's face.

Blendshape channels become f-curves on the shape-key blocks of the
named target object; bone channels become pose-bone rotation /
location f-curves on the named armature. Frame i of the document
lands on Blender frame i+1.

Nothing is dropped silently: every document channel that finds no
target (missing shape key, missing bone) is listed in the bake
report and fails the bake unless --allow-missing is passed, in
which case it is excluded ON RECORD in the report.

  blender -b <in.blend> -noaudio --python a2f_bake.py -- \
      curves.json <out.blend> <report.json> [TargetObject] [Armature]
"""

import json
import sys

import bpy

BONE_COMPONENTS = {
    "rotation.x": ("rotation_euler", 0),
    "rotation.y": ("rotation_euler", 1),
    "rotation.z": ("rotation_euler", 2),
    "translation.x": ("location", 0),
    "translation.y": ("location", 1),
    "translation.z": ("location", 2),
}


def action_fcurves(action):
    """F-curves of an action across Blender API generations:
    legacy actions expose .fcurves; layered/slotted actions
    (4.4+, and 5.x where channelbag became a per-slot method)
    keep them in each strip's per-slot channelbag."""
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


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    curves_path, out_path, report_path = argv[0], argv[1], argv[2]
    target_name = argv[3] if len(argv) > 3 else "A2FTestFace"
    arm_name = argv[4] if len(argv) > 4 else "A2FTestRig"
    allow_missing = "--allow-missing" in argv

    with open(curves_path) as fh:
        doc = json.load(fh)
    if doc.get("format") != "torogao-facecurves/1":
        raise RuntimeError(f"not a torogao-facecurves/1 document: {curves_path}")
    fps = int(doc["fps"])
    frames = int(doc["frame_count"])

    scene = bpy.context.scene
    scene.render.fps = fps
    scene.frame_start = 1
    scene.frame_end = frames

    target = bpy.data.objects.get(target_name)
    if target is None or target.data.shape_keys is None:
        raise RuntimeError(f"target {target_name} with shape keys not found")
    key_blocks = target.data.shape_keys.key_blocks
    arm = bpy.data.objects.get(arm_name)

    baked, missing = [], []
    for ch in doc["channels"]:
        name, kind, values = ch["name"], ch["kind"], ch["values"]
        if len(values) != frames:
            raise RuntimeError(f"channel {name}: {len(values)} values != {frames} frames")
        if kind == "blendshape":
            kb = key_blocks.get(name)
            if kb is None:
                missing.append(name)
                continue
            kb.slider_min = 0.0
            kb.slider_max = 1.0
            for i, v in enumerate(values):
                kb.value = float(v)
                kb.keyframe_insert(data_path="value", frame=i + 1)
            baked.append(name)
        elif kind == "bone":
            # name is "<bone>.<axis-kind>.<axis>": split from the right.
            parts = name.rsplit(".", 2)
            if len(parts) != 3:
                missing.append(name)
                continue
            bone_name, comp_kind, axis = parts
            spec = BONE_COMPONENTS.get(f"{comp_kind}.{axis}")
            pb = None
            if arm is not None and spec is not None:
                pb = arm.pose.bones.get(bone_name)
            if pb is None or spec is None:
                missing.append(name)
                continue
            prop, index = spec
            if prop == "rotation_euler":
                pb.rotation_mode = "XYZ"
            for i, v in enumerate(values):
                setattr(pb, prop, _with_index(getattr(pb, prop), index, float(v)))
                pb.keyframe_insert(data_path=prop, index=index, frame=i + 1)
            baked.append(name)
        else:
            missing.append(name)

    # Linear interpolation everywhere: the document is the truth,
    # the bake must not ease between its samples.
    for obj in (target.data.shape_keys, arm):
        if obj is None or obj.animation_data is None or obj.animation_data.action is None:
            continue
        for fc in action_fcurves(obj.animation_data.action):
            for kp in fc.keyframe_points:
                kp.interpolation = "LINEAR"

    report = {
        "curves": curves_path,
        "target": target_name,
        "armature": arm_name,
        "fps": fps,
        "frames": frames,
        "baked": sorted(baked),
        "missing": sorted(missing),
        "channel_count_in": len(doc["channels"]),
        "channel_count_baked": len(baked),
    }
    with open(report_path, "w") as fh:
        json.dump(report, fh, indent=1, sort_keys=True)
    bpy.ops.wm.save_as_mainfile(filepath=out_path)
    print(f"BAKE_OK baked={len(baked)} missing={len(missing)}")
    if missing and not allow_missing:
        raise RuntimeError(f"channels with no bake target: {missing}")


def _with_index(vec, index, value):
    out = list(vec)
    out[index] = value
    return out


if __name__ == "__main__":
    main()
