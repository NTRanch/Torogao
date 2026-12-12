#!/usr/bin/env python3
"""run_eval.py — Stage 3: lane 6's Motion Matching evaluation, unchanged,
against the new locomotion corpus.

The evaluation code is the lane's own (tools/mm.py + mm_cli.py, imported
unmodified): same FK controls, same drives (Drive A query = ayaka3s,
reverse query = wrenna-dance, leave-one-out), same shuffle control,
same kinematic census. The ONLY change is the database: mm_cli.CORPUS
is pointed at the new corpus (the query clip is appended so the
leave-one-out exclusion removes exactly it, leaving DB = the 13
locomotion clips).

Pre-registered flip criteria (written before this script was run;
lane 6's numbers in parentheses):
  (i)   FK controls C1/C2 pass;
  (ii)  shuffle control trips: Drive A shuffle mean pick cost
        >= 5x the normal Drive A cost (lane: 59x);
  (iii) both drives' output max_joint_step_mm <= 120 (the FD-K step
        cap; lane outputs: 1265 / 406-class, sources 1168 / 688);
  (iv)  root-path RMSE no worse than lane: Drive A <= 0.250 m,
        reverse <= 0.243 m;
  (v)   no root ratchet on the reverse drive: output hip-height mean
        in [0.55, 1.15] m and final-frame hip y > 0.5 m
        (lane reverse drifted to -1.77 m).
"""
import glob, json, os, sys
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))  # G-7 tree landing: everything lives in this directory
PROG = HERE
LANE = HERE
sys.path.insert(0, HERE)
import mm_cli  # noqa: E402
from mm import Clip, kinematic_census, sha256_file  # noqa: E402

LOCO = sorted(glob.glob(os.path.join(PROG, "corpus", "*.clip.json")))
LANE_CORPUS = {n: os.path.join(LANE, "queries", f)
               for n, f in (("ayaka3s", "ayaka3s-out5.clip.json"),
                            ("wrenna-dance", "wrenna-r6.frozen.clip.json"))}
OUT = os.path.join(PROG, "eval", "baseline")  # G-7: baseline (open-loop stitch) outputs


def run_drive(query, control=None):
    mm_cli.CORPUS = LOCO + [LANE_CORPUS[query]]
    doc, rep, rig = mm_cli.drive(query_name=query, control=control)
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
    summary = {"fk_controls": fk,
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
               "verdict_flips": all(crit.values())}
    json.dump(summary, open(os.path.join(OUT, "stage3-summary.json"), "w"),
              indent=1)
    print(json.dumps(summary, indent=1))


if __name__ == "__main__":
    main()
