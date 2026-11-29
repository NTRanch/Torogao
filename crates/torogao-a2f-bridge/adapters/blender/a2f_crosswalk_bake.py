"""Bake a torogao-facecurves/1 document onto an estate anime
face through a torogao-facecrosswalk/1 register.

The crosswalk counterpart of a2f_bake.py: where that script keys
ARKit-named shape keys directly, this one routes every ARKit
channel through the register (rows + combine rules + clamps, see
a2f_crosswalk_core.py) and keys the target's estate-named panel.
Accounting is total or the bake refuses: every document channel
routed or listed unmapped, every panel key driven or listed
undriven, and every driven key's live slider range must still
match the register's recorded measurement - a panel that changed
since the register was measured fails loud instead of baking
against stale scales.

  blender -b <in.blend> -noaudio --python a2f_crosswalk_bake.py -- \
      curves.json crosswalk.json <out.blend> <report.json> [TargetObject]
"""

import importlib.util
import json
import os
import sys

import bpy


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


def main():
    core = _load_core()
    argv = sys.argv[sys.argv.index("--") + 1:]
    curves_path, reg_path, out_path, report_path = argv[0], argv[1], argv[2], argv[3]
    target_name = argv[4] if len(argv) > 4 else "Wrenna_Body"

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

    # Linear interpolation everywhere: the document is the truth,
    # the bake must not ease between its samples.
    sk = target.data.shape_keys
    if sk.animation_data is not None and sk.animation_data.action is not None:
        for fc in action_fcurves(sk.animation_data.action):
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
        "panel_range_check": "match",
    }
    with open(report_path, "w") as fh:
        json.dump(report, fh, indent=1, sort_keys=True)
    bpy.ops.wm.save_as_mainfile(filepath=out_path)
    print(
        f"CROSSWALK_BAKE_OK driven={len(summary['driven_estate'])} "
        f"mapped={len(summary['mapped_arkit'])} unmapped={len(summary['unmapped_arkit'])}"
    )


if __name__ == "__main__":
    main()
