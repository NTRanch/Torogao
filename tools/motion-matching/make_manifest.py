#!/usr/bin/env python3
"""make_manifest.py — regenerate corpus/manifest.json from the corpus
clips on disk: per-clip sha256, frame count, FD-K step census
(mm.kinematic_census), hip height, root travel, and pose-search DB
admission (mm.DB). G-7 tree landing of the 2026-12-05 corpus
programme's manifest (which was produced ad hoc there)."""
import glob, json, os, sys
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import mm_cli  # noqa: E402
from mm import Clip, Rig, DB, kinematic_census, sha256_file  # noqa: E402


def main():
    rig = Rig(mm_cli.RIG)
    paths = sorted(glob.glob(os.path.join(HERE, "corpus", "*.clip.json")))
    clips = [Clip(json.load(open(p))) for p in paths]
    db = DB(clips, rig, mm_cli.FK_MODE)
    entries = []
    for p, c in zip(paths, clips):
        cen = kinematic_census(c, rig, mm_cli.FK_MODE)
        adm = db.admission[c.name]
        entries.append({
            "name": c.name,
            "file": os.path.basename(p),
            "sha256": sha256_file(p),
            "frames": int(c.n),
            "rate": 30.0,
            "max_joint_step_mm": cen["max_joint_step_mm"],
            "step_cap_pass": bool(cen["max_joint_step_mm"] <= 120),
            "hip_height_mean_m": cen["hip_height_mean_m"],
            "root_travel_xz_m": cen["root_travel_xz_m"],
            "db_admission": f"{adm[0]}/{adm[1]}",
        })
    manifest = {
        "characterisation": "canonical162",
        "rig_hash": "a570e608f574d0968be507ec18ea77403b2d16aa366489cff962d5024d33754e",
        "step_cap_mm_per_frame_at_30fps": 120,
        "provenance": ("Authored 2026-12-05 by the motion-matching "
                       "locomotion programme (BlazePose-shaped landmark "
                       "gait trajectories -> estate retarget solver on "
                       "canonical162; root translation authored with "
                       "full x/y/z travel). Landed into the torogao tree "
                       "by G-7, 2026-12-11, regenerated with the cured "
                       "tools/mocap emit and a <=128-byte op_log op; "
                       "channel data identical to the 2026-12-05 build."),
        "clips": entries,
    }
    out = os.path.join(HERE, "corpus", "manifest.json")
    with open(out, "w") as f:
        json.dump(manifest, f, indent=1, sort_keys=False)
        f.write("\n")
    print(f"{out}: {len(entries)} clips, "
          f"admission {sum(db.admission[c.name][0] for c in clips)}/"
          f"{sum(db.admission[c.name][1] for c in clips)}")


if __name__ == "__main__":
    main()
