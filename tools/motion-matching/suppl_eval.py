#!/usr/bin/env python3
"""Supplementary (NOT verdict-gate) evidence: locomotion queries against
the locomotion corpus — the corpus's commissioned purpose. The verdict
gate remains run_eval.py's unchanged lane evaluation."""
import glob, json, math, os, sys
import numpy as np

PROG = os.path.dirname(os.path.abspath(__file__))  # G-7 tree landing
LANE = PROG
sys.path.insert(0, PROG)
import build_corpus as bc  # noqa: E402
import mm_cli  # noqa: E402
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
os.makedirs(os.path.join(PROG, "eval"), exist_ok=True)
qpath = os.path.join(PROG, "eval", "query-loco-path.clip.json")  # G-7: shared with suppl_eval_tranche.py
with open(qpath, "w") as f:
    json.dump(doc, f, sort_keys=True)

LOCO = sorted(glob.glob(os.path.join(PROG, "corpus", "*.clip.json")))
out = {}
for tag, corpus, qname in (
        ("heldout-query", LOCO + [qpath], "query-loco-path"),
        ("loo-turn-left90", LOCO, "loco_turn_left90")):
    mm_cli.CORPUS = corpus
    doc2, rep, rig = mm_cli.drive(query_name=qname)
    cp = os.path.join(PROG, "eval", "baseline", f"drive-supp-{tag}.clip.json")
    mm_cli.write_doc(doc2, cp)
    rep["output_census"] = kinematic_census(Clip(doc2), rig, mm_cli.FK_MODE)
    rep["output_sha256"] = sha256_file(cp)
    oc = Clip(doc2)
    rep["output_hip_mean_m"] = round(float(np.mean(oc.trans[:, 1])), 3)
    rep["output_hip_final_m"] = round(float(oc.trans[-1, 1]), 3)
    json.dump(rep, open(os.path.join(PROG, "eval", "baseline",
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
os.makedirs(os.path.join(PROG, "eval", "baseline"), exist_ok=True)
json.dump(out, open(os.path.join(PROG, "eval", "baseline", "supplementary.json"), "w"),
          indent=1)
