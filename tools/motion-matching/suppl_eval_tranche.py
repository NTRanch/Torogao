#!/usr/bin/env python3
"""Supplementary (NOT verdict-gate) evidence, tranche version: the
corpus programme's tools/suppl_eval.py carried over with the drive
replaced by stitch_closed.drive_closed and outputs in tranche/eval/.
Same held-out authored query (walk -> 90 deg left turn -> walk ->
stop, built by the programme's own build_corpus), same leave-one-out
turn_left90 drive. The verdict gate remains run_eval_tranche.py's
unchanged lane evaluation."""
import glob, json, math, os, sys
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))  # G-7 tree landing
PROG = HERE
LANE = HERE
sys.path.insert(0, HERE)
import build_corpus as bc  # noqa: E402
import mm_cli  # noqa: E402
import stitch_closed  # noqa: E402
from mm import Clip, kinematic_census, sha256_file  # noqa: E402

# held-out query: walk -> 90 deg left turn -> walk -> stop (never in DB)
lm, trans = bc.gait_landmarks(
    210,
    lambda i: bc.ramp(0.0, 1.15, 5, 40)(i) if i < 150
    else bc.ramp(1.15, 0.0, 150, 200)(i),
    bc.turn(math.pi / 2, 60, 140),
    bc.WALK)
solver = bc.rt.Retargeter(bc.RIG)
solved = solver.solve(lm)
doc = bc.emit.build_clip("query-loco-path", solved, trans, None, [],
                         bc.RIG, bc.CFG,
                         [{"seq": 0, "actor": "converter",
                           "session": "loco-corpus-20261205",
                           "op": "held-out locomotion query (authored, "
                                 "not a corpus member)"}])
qpath = os.path.join(HERE, "eval", "query-loco-path.clip.json")
os.makedirs(os.path.dirname(qpath), exist_ok=True)
with open(qpath, "w") as f:
    json.dump(doc, f, sort_keys=True)

LOCO = sorted(glob.glob(os.path.join(PROG, "corpus", "*.clip.json")))
out = {}
for tag, corpus, qname in (
        ("heldout-query", LOCO + [qpath], "query-loco-path"),
        ("loo-turn-left90", LOCO, "loco_turn_left90")):
    mm_cli.CORPUS = corpus
    doc2, rep, rig = stitch_closed.drive_closed(query_name=qname)
    os.makedirs(os.path.join(HERE, "eval", "tranche"), exist_ok=True)
    cp = os.path.join(HERE, "eval", "tranche", f"drive-supp-{tag}.clip.json")
    mm_cli.write_doc(doc2, cp)
    rep["output_census"] = kinematic_census(Clip(doc2), rig, mm_cli.FK_MODE)
    rep["output_sha256"] = sha256_file(cp)
    oc = Clip(doc2)
    rep["output_hip_mean_m"] = round(float(np.mean(oc.trans[:, 1])), 3)
    rep["output_hip_final_m"] = round(float(oc.trans[-1, 1]), 3)
    json.dump(rep, open(os.path.join(HERE, "eval", "tranche",
                                     f"drive-supp-{tag}.report.json"), "w"),
              indent=1)
    out[tag] = {"mean_pick_cost": rep["mean_pick_cost"],
                "root_path_rmse_m": rep["root_path_rmse_m"],
                "output_max_step_mm":
                    rep["output_census"]["max_joint_step_mm"],
                "output_hip_mean_m": rep["output_hip_mean_m"],
                "output_hip_final_m": rep["output_hip_final_m"],
                "db_frames": rep["db_frames"]}
print(json.dumps(out, indent=1))
json.dump(out, open(os.path.join(HERE, "eval", "tranche", "supplementary.json"), "w"),
          indent=1)
