#!/usr/bin/env python3
"""run_eval_tranche.py — the lane-6 evaluation, identical protocol,
with the stitch replaced by tranche/stitch_closed.drive_closed.

This is the corpus programme's tools/run_eval.py carried over with
exactly three changes, all marked TRANCHE:
  1. the drive function is stitch_closed.drive_closed (the tranche's
     mechanism) instead of mm_cli.drive;
  2. outputs land in tranche/eval/ instead of the programme's eval/
     (the stage-3 outputs of record are never overwritten);
  3. the summary gains a "stitch" block and a side-by-side
     "stage3_baseline" block read from ../eval/stage3-summary.json.
The drives, queries, leave-one-out structure, FK controls, shuffle
control, kinematic census and the eight pre-registered criteria
expressions are verbatim.
"""
import glob, json, os, sys
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))  # G-7 tree landing: everything lives in this directory
PROG = HERE
LANE = HERE
sys.path.insert(0, HERE)
import mm_cli  # noqa: E402
import stitch_closed  # noqa: E402  (TRANCHE)
from mm import Clip, kinematic_census, sha256_file  # noqa: E402

LOCO = sorted(glob.glob(os.path.join(PROG, "corpus", "*.clip.json")))
LANE_CORPUS = {n: os.path.join(LANE, "queries", f)
               for n, f in (("ayaka3s", "ayaka3s-out5.clip.json"),
                            ("wrenna-dance", "wrenna-r6.frozen.clip.json"))}
OUT = os.path.join(HERE, "eval", "tranche")  # TRANCHE (G-7: tree eval layout)


def run_drive(query, control=None):
    mm_cli.CORPUS = LOCO + [LANE_CORPUS[query]]
    doc, rep, rig = stitch_closed.drive_closed(query_name=query,  # TRANCHE
                                               control=control)
    tag = f"loco-{query}" + (f"-{control}" if control else "")
    cp = os.path.join(OUT, f"drive-{tag}.clip.json")
    mm_cli.write_doc(doc, cp)
    rep["output_census"] = kinematic_census(Clip(doc), rig, mm_cli.FK_MODE)
    rep["output_sha256"] = sha256_file(cp)
    # hip trajectory of the output (ratchet check)
    oc = Clip(doc)
    rep["output_hip_mean_m"] = round(float(np.mean(oc.trans[:, 1])), 3)
    rep["output_hip_final_m"] = round(float(oc.trans[-1, 1]), 3)
    rp = os.path.join(OUT, f"drive-{tag}.report.json")
    json.dump(rep, open(rp, "w"), indent=1)
    return rep


def main():
    os.makedirs(OUT, exist_ok=True)
    mm_cli.CORPUS = LOCO + [LANE_CORPUS["ayaka3s"]]
    fk = mm_cli.fkcheck()
    a = run_drive("ayaka3s")
    a_shuf = run_drive("ayaka3s", control="shuffle")
    rev = run_drive("wrenna-dance")
    crit = {
        "i_fk_controls": bool(fk["C1_pass"] and fk["C2_planted_flip_detected"]),
        "ii_shuffle_trips_5x": bool(a_shuf["mean_pick_cost"]
                                    >= 5 * a["mean_pick_cost"]),
        "iii_driveA_step<=120": a["output_census"]["max_joint_step_mm"] <= 120,
        "iii_reverse_step<=120": rev["output_census"]["max_joint_step_mm"] <= 120,
        "iv_driveA_rmse<=0.250": a["root_path_rmse_m"] <= 0.250,
        "iv_reverse_rmse<=0.243": rev["root_path_rmse_m"] <= 0.243,
        "v_reverse_hip_mean_in_bounds": 0.55 <= rev["output_hip_mean_m"] <= 1.15,
        "v_reverse_hip_final>0.5": rev["output_hip_final_m"] > 0.5,
    }
    base = json.load(open(os.path.join(PROG, "eval", "baseline", "stage3-summary.json")))  # G-7: the tree baseline run, produced by run_eval.py in this directory
    summary = {"fk_controls": fk,
               "stitch": {"gain": stitch_closed.GAIN,
                          "u_max_m_per_frame": stitch_closed.U_MAX,
                          "slew_rad_per_pick": stitch_closed.SLEW,
                          "blend_switch_frames": stitch_closed.BLEND_SWITCH},
               "driveA": {k: a[k] for k in ("mean_pick_cost", "root_path_rmse_m",
                                            "db_frames", "db_admission")},
               "driveA_output_census": a["output_census"],
               "driveA_shuffle_mean_pick_cost": a_shuf["mean_pick_cost"],
               "reverse": {k: rev[k] for k in ("mean_pick_cost",
                                               "root_path_rmse_m", "db_frames",
                                               "output_hip_mean_m",
                                               "output_hip_final_m")},
               "reverse_output_census": rev["output_census"],
               "criteria": crit,
               "verdict_flips": all(crit.values()),
               # TRANCHE: side-by-side with the corpus programme's 5/8
               "stage3_baseline": {
                   "criteria": base["criteria"],
                   "verdict_flips": base["verdict_flips"],
                   "driveA_root_path_rmse_m": base["driveA"]["root_path_rmse_m"],
                   "driveA_max_joint_step_mm":
                       base["driveA_output_census"]["max_joint_step_mm"],
                   "reverse_root_path_rmse_m": base["reverse"]["root_path_rmse_m"],
                   "reverse_max_joint_step_mm":
                       base["reverse_output_census"]["max_joint_step_mm"]}}
    json.dump(summary, open(os.path.join(OUT, "tranche-summary.json"), "w"),
              indent=1)
    print(json.dumps(summary, indent=1))


if __name__ == "__main__":
    main()
