"""Mechanical mouth-tracking check for a crosswalk bake.

Numbers, not adjectives: does the baked estate face's mouth
actually move when the source mouth-open channel says it should?

Method: shape keys blend linearly, so the mouth region's vertex
travel at a frame is exactly sum over mouth keys of
value(frame) x (key - Basis) displacement. The script reads the
baked values back from the blend's own f-curves, computes the
max and mean travel of the mouth-region vertices per frame, and
correlates both series against the document's jawOpen channel.
At the jaw-peak frame it also measures the evaluated mesh
directly (depsgraph) as a corroboration, when the evaluated
vertex count matches the basis count.

Mouth region: vertices whose displacement under any Fac_Mth_*
key exceeds MOUTH_VERT_EPS. Driven mouth keys (per the
register) must carry baked curves or the check refuses;
undriven mouth keys contribute a constant 0.

  blender -b <baked.blend> -noaudio --python a2f_mouth_check.py -- \
      curves.json crosswalk.json <report.json> [TargetObject]
"""

import json
import math
import sys

import bpy

MOUTH_VERT_EPS = 0.0005
TOP_PEAKS = 5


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


def pearson(xs, ys):
    n = len(xs)
    mx = sum(xs) / n
    my = sum(ys) / n
    cov = sum((x - mx) * (y - my) for x, y in zip(xs, ys))
    vx = sum((x - mx) ** 2 for x in xs)
    vy = sum((y - my) ** 2 for y in ys)
    if vx == 0.0 or vy == 0.0:
        return 0.0
    return cov / math.sqrt(vx * vy)


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    curves_path, reg_path, report_path = argv[0], argv[1], argv[2]
    target_name = argv[3] if len(argv) > 3 else "Wrenna_Body"

    with open(curves_path) as fh:
        doc = json.load(fh)
    frames = int(doc["frame_count"])
    jaw = next(ch["values"] for ch in doc["channels"] if ch["name"] == "jawOpen")

    with open(reg_path) as fh:
        reg = json.load(fh)
    if reg.get("format") != "torogao-facecrosswalk/1":
        raise RuntimeError(f"not a torogao-facecrosswalk/1 register: {reg_path}")
    driven = {row["estate"] for row in reg["rows"]}

    target = bpy.data.objects.get(target_name)
    if target is None or target.data.shape_keys is None:
        raise RuntimeError(f"target {target_name} with shape keys not found")
    key_blocks = target.data.shape_keys.key_blocks
    basis = key_blocks["Basis"]
    basis_co = [tuple(v.co) for v in basis.data]
    n_verts = len(basis_co)

    mouth_keys = [kb for kb in key_blocks if kb.name.startswith("Fac_Mth_")]
    if not mouth_keys:
        raise RuntimeError("no Fac_Mth_* keys on target")

    # Per-vertex max displacement over all mouth keys -> region.
    deltas = {}  # key name -> list of (dx, dy, dz) per vertex
    region = set()
    for kb in mouth_keys:
        d = [
            (v.co.x - b[0], v.co.y - b[1], v.co.z - b[2])
            for v, b in zip(kb.data, basis_co)
        ]
        deltas[kb.name] = d
        for i, (dx, dy, dz) in enumerate(d):
            if math.sqrt(dx * dx + dy * dy + dz * dz) > MOUTH_VERT_EPS:
                region.add(i)
    region = sorted(region)
    if not region:
        raise RuntimeError("mouth region is empty")

    # Baked values per frame, read from the blend's own f-curves.
    sk = target.data.shape_keys
    curves_by_key = {}
    if sk.animation_data is not None and sk.animation_data.action is not None:
        for fc in action_fcurves(sk.animation_data.action):
            dp = fc.data_path
            if dp.startswith('key_blocks["') and dp.endswith('"].value'):
                curves_by_key[dp[len('key_blocks["'):-len('"].value')]] = fc
    missing = [
        kb.name for kb in mouth_keys if kb.name in driven and kb.name not in curves_by_key
    ]
    if missing:
        raise RuntimeError(f"driven mouth keys without baked curves: {missing}")

    max_travel, mean_travel = [], []
    for f in range(1, frames + 1):
        vals = {
            kb.name: (curves_by_key[kb.name].evaluate(f) if kb.name in curves_by_key else 0.0)
            for kb in mouth_keys
        }
        tot_max = 0.0
        tot_sum = 0.0
        for i in region:
            sx = sy = sz = 0.0
            for kb in mouth_keys:
                v = vals[kb.name]
                if v != 0.0:
                    dx, dy, dz = deltas[kb.name][i]
                    sx += v * dx
                    sy += v * dy
                    sz += v * dz
            d = math.sqrt(sx * sx + sy * sy + sz * sz)
            tot_sum += d
            if d > tot_max:
                tot_max = d
        max_travel.append(tot_max)
        mean_travel.append(tot_sum / len(region))

    jaw_peak_i = max(range(frames), key=lambda i: jaw[i])
    order = sorted(range(frames), key=lambda i: -jaw[i])[:TOP_PEAKS]

    # Corroboration at the jaw-peak frame via the evaluated mesh,
    # only when vertex counts correspond.
    evaluated = None
    scene = bpy.context.scene
    scene.frame_set(jaw_peak_i + 1)
    dg = bpy.context.evaluated_depsgraph_get()
    eval_ob = target.evaluated_get(dg)
    mesh = eval_ob.to_mesh()
    if len(mesh.vertices) == n_verts:
        tot_max = 0.0
        for i in region:
            co = mesh.vertices[i].co
            dx, dy, dz = co.x - basis_co[i][0], co.y - basis_co[i][1], co.z - basis_co[i][2]
            d = math.sqrt(dx * dx + dy * dy + dz * dz)
            if d > tot_max:
                tot_max = d
        evaluated = {
            "frame": jaw_peak_i + 1,
            "mouth_max_travel": tot_max,
            "analytic_same_frame": max_travel[jaw_peak_i],
            "abs_diff": abs(tot_max - max_travel[jaw_peak_i]),
        }
    eval_ob.to_mesh_clear()

    report = {
        "format": "torogao-facecrosswalk-mouthcheck/1",
        "target": target_name,
        "frames": frames,
        "mouth_region_vertices": len(region),
        "mouth_keys": [kb.name for kb in mouth_keys],
        "jaw_open": {"min": min(jaw), "max": max(jaw), "peak_frame": jaw_peak_i + 1},
        "mouth_max_travel": {
            "rest_frame_1": max_travel[0],
            "at_jaw_peak": max_travel[jaw_peak_i],
            "series_max": max(max_travel),
            "ratio_at_jaw_peak": (
                max_travel[jaw_peak_i] / jaw[jaw_peak_i] if jaw[jaw_peak_i] > 0 else None
            ),
        },
        "pearson_r_jawopen_vs_max_travel": pearson(jaw, max_travel),
        "pearson_r_jawopen_vs_mean_travel": pearson(jaw, mean_travel),
        "top_jaw_frames": [
            {"frame": i + 1, "jaw_open": jaw[i], "mouth_max_travel": max_travel[i]}
            for i in order
        ],
        "evaluated_mesh_corroboration": evaluated,
    }
    with open(report_path, "w") as fh:
        json.dump(report, fh, indent=1, sort_keys=True)
    print(
        f"MOUTH_CHECK_OK r_max={report['pearson_r_jawopen_vs_max_travel']:.4f} "
        f"r_mean={report['pearson_r_jawopen_vs_mean_travel']:.4f} "
        f"travel_at_peak={max_travel[jaw_peak_i]:.5f} region={len(region)}"
    )


if __name__ == "__main__":
    main()
