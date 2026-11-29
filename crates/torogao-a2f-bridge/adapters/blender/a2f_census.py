"""Read a baked .blend back into a torogao-facecurves/1 document.

The return half of the round trip: shape-key f-curves and
pose-bone f-curves are sampled at every frame and written in the
core format (provenance source "editor-census"), so the Rust
census can compare input vs baked channel-for-channel.

  blender -b <baked.blend> -noaudio --python a2f_census.py -- \
      <out.facecurves.json> [TargetObject] [Armature]
"""

import json
import sys

import bpy

BONE_COMPONENTS = {
    ("rotation_euler", 0): "rotation.x",
    ("rotation_euler", 1): "rotation.y",
    ("rotation_euler", 2): "rotation.z",
    ("location", 0): "translation.x",
    ("location", 1): "translation.y",
    ("location", 2): "translation.z",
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


def collect(obj_anim, want_bones):
    """data_path -> (channel name, kind, {frame: value})"""
    out = {}
    if obj_anim is None or obj_anim.animation_data is None:
        return out
    action = obj_anim.animation_data.action
    if action is None:
        return out
    for fc in action_fcurves(action):
        dp = fc.data_path
        if dp.startswith('key_blocks["') and dp.endswith('"].value'):
            name = dp[len('key_blocks["'):-len('"].value')]
            kind = "blendshape"
        elif want_bones and dp.startswith('pose.bones["'):
            bone = dp[len('pose.bones["'):dp.index('"]', 13)]
            comp = BONE_COMPONENTS.get((dp.rsplit(".", 1)[-1], fc.array_index))
            if comp is None:
                continue
            name = f"{bone}.{comp}"
            kind = "bone"
        else:
            continue
        samples = out.setdefault(name, (kind, {}))[1]
        for frame in range(bpy.context.scene.frame_start, bpy.context.scene.frame_end + 1):
            samples[frame] = fc.evaluate(frame)
    return out


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    out_path = argv[0]
    target_name = argv[1] if len(argv) > 1 else "A2FTestFace"
    arm_name = argv[2] if len(argv) > 2 else "A2FTestRig"

    scene = bpy.context.scene
    frames = scene.frame_end - scene.frame_start + 1
    merged = {}
    target = bpy.data.objects.get(target_name)
    if target is not None and target.data.shape_keys is not None:
        merged.update(collect(target.data.shape_keys, False))
    arm = bpy.data.objects.get(arm_name)
    if arm is not None:
        for name, kv in collect(arm, True).items():
            merged[name] = kv

    channels = []
    for name in sorted(merged):
        kind, samples = merged[name]
        values = [samples.get(scene.frame_start + i, 0.0) for i in range(frames)]
        channels.append({"name": name, "kind": kind, "values": values})

    doc = {
        "format": "torogao-facecurves/1",
        "fps": int(scene.render.fps),
        "frame_count": frames,
        "provenance": {
            "source": "editor-census",
            "source_detail": f"blender {bpy.app.version_string} baked action census",
            "input_sha256": "editor-census",
            "converter": "a2f_census.py (torogao-a2f-bridge adapters/blender)",
        },
        "channels": channels,
    }
    with open(out_path, "w") as fh:
        json.dump(doc, fh)
    print(f"CENSUS_OK channels={len(channels)} frames={frames}")


if __name__ == "__main__":
    main()
