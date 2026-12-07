#!/usr/bin/env python3
"""sim2freeze - the deterministic sim-to-freeze pipeline (Lane R3).

Human surface:  python3 sim2freeze.py run cloth|flip --workdir DIR
                (builds the test scene, bakes the sim twice, freezes both
                runs into torogao-motion-clip/2, and reports the twin-run
                verdict; --perturb adds the planted-control run)
Code surface:   the same functions are importable (convert, freeze, gates)
                and every stage is a separate subcommand:
                  build / bake / convert / freeze / verify

Law: sim output enters the estate ONLY as a frozen motion-clip/2 document
admitted by its freeze hash (motion-clip-check). The consumer replay
(motion-clip-eval) reads the frozen document alone - it never re-simulates.

When a sampler records the cloth form's surface markers (the seat
garment/hair fixtures), convert() also writes the format's `surface`
residual layer into the clip: the sampled marker chain with a
per-frame residual vector per point, so consumer replay reproduces
the sampled surface points and not only the joint channels. Stock
cloth/flip samples record no markers; their clips carry no layer
and are byte-identical to the pre-layer converter's.

Requires: official Blender 5.3.0 (BLENDER env or the estate pin path) and
the torogao-format gate binaries motion-clip-check / motion-clip-eval
(--checker-dir, or a cargo target dir under the torogao worktree).
"""
import argparse, hashlib, json, os, subprocess, sys

CLASSES = {
    "cloth": {"scene": "sim2freeze-cloth-flag.blend", "channels": [
        ("joint", "ClothMid", "rotation"), ("joint", "ClothTip", "rotation"),
        ("parameter", "ClothSag", "value")]},
    "flip": {"scene": "sim2freeze-flip-buoy.blend", "channels": [
        ("joint", "Buoy", "translation"), ("joint", "Buoy", "rotation")]},
}
COMPILER = "sim2freeze 1 (torogao-format motion_clip freeze)"
BAND = "tier2-1e-6"

def sha256(b): return hashlib.sha256(b).hexdigest()

def quat_mul(a, b):
    """Quaternion product a*b (xyzw): the composition the replay
    instruments use for a child joint's world rotation."""
    x1, y1, z1, w1 = a; x2, y2, z2, w2 = b
    return [w1*x2 + x1*w2 + y1*z2 - z1*y2, w1*y2 - x1*z2 + y1*w2 + z1*x2,
            w1*z2 + x1*y2 - y1*x2 + z1*w2, w1*w2 - x1*x2 - y1*y2 - z1*z2]

def quat_rotate(q, v):
    """Rotate vector v by the unit quaternion q (xyzw)."""
    x, y, z, w = q
    tx = 2 * (y * v[2] - z * v[1]); ty = 2 * (z * v[0] - x * v[2]); tz = 2 * (x * v[1] - y * v[0])
    return [v[0] + w * tx + (y * tz - z * ty),
            v[1] + w * ty + (z * tx - x * tz),
            v[2] + w * tz + (x * ty - y * tx)]

def build_surface(samples):
    """samples -> the clip's `surface` residual layer, or None.

    The layer exists only when the sampler recorded the cloth
    form's markers plus their rest data (the seat garment/hair
    fixtures do; the stock flag/fluid samplers record channels
    only and get no layer). The chain is the cloth form's
    marker chain: top (the anchor) -> mid (ClothMid) -> tip
    (ClothTip), each segment along the sampler's rest-down
    reference direction at its rest length. Residuals are
    computed against the reference chain FK the replay
    instruments define - the anchor at the sampled top marker,
    each segment rigid at its rest length and oriented by the
    sampled arc rotations, the tip chained from the
    reconstructed mid - so consumer replay (FK + residual,
    from the frozen document alone) reproduces the sampled
    marker positions to float precision. The sag marker is a
    channel-only quantity (a distance from the mid->tip
    segment, not a chain point) and is not carried.
    """
    frames = samples["frames"]
    if not all("markers" in fr and "ClothMid.rotation" in fr["channels"]
               and "ClothTip.rotation" in fr["channels"] for fr in frames):
        return None
    if not all(k in samples for k in ("rest_lengths", "markers_local", "rest_markers")):
        return None
    rl = samples["rest_lengths"]; ml = samples["markers_local"]; rm = samples["rest_markers"]
    points = [
        {"name": "top", "vertex": ml["top"], "rest_position": rm["top"]},
        {"name": "mid", "vertex": ml["mid"], "joint": "ClothMid", "parent": "top",
         "rest_direction": [0.0, 0.0, -1.0], "rest_length": rl["top_mid"]},
        {"name": "tip", "vertex": ml["tip"], "joint": "ClothTip", "parent": "mid",
         "rest_direction": [0.0, 0.0, -1.0], "rest_length": rl["mid_tip"]},
    ]
    out_frames = []
    for fr in frames:
        top = fr["markers"]["top"]; mid = fr["markers"]["mid"]; tip = fr["markers"]["tip"]
        q1 = fr["channels"]["ClothMid.rotation"]; q2 = fr["channels"]["ClothTip.rotation"]
        qw = quat_mul(q1, q2)
        d1 = quat_rotate(q1, [0.0, 0.0, -rl["top_mid"]])
        mid_fk = [top[i] + d1[i] for i in range(3)]
        d2 = quat_rotate(qw, [0.0, 0.0, -rl["mid_tip"]])
        tip_fk = [mid_fk[i] + d2[i] for i in range(3)]
        out_frames.append({"frame": fr["frame"], "residuals": [
            [top[i] - rm["top"][i] for i in range(3)],
            [mid[i] - mid_fk[i] for i in range(3)],
            [tip[i] - tip_fk[i] for i in range(3)],
        ]})
    return {"points": points, "frames": out_frames}

def run(cmd, env=None, **kw):
    e = dict(os.environ); e.update(env or {})
    return subprocess.run(cmd, env=e, capture_output=True, text=True, **kw)

def blender(args, workdir, scene_py, extra_env=None):
    bl = os.environ.get("BLENDER", os.path.expanduser(
        "~/.cache/azoth/blender-official/blender-5.3.0-linux-x64/blender"))
    r = run([bl, "-b", "--factory-startup", "--python", scene_py, "--"] + args,
            env=extra_env)
    if r.returncode != 0:
        sys.exit(f"blender failed ({args}):\n{r.stdout[-2000:]}\n{r.stderr[-1000:]}")
    return r

def convert(samples_path, rig_path, cls, out_path):
    """samples JSON -> torogao-motion-clip/2 source document (deterministic)."""
    samples = json.load(open(samples_path))
    rig_hash = sha256(open(rig_path, "rb").read())
    channels = []
    for kind, name, prop in CLASSES[cls]["channels"]:
        key = f"{name}.{prop}"
        def val(fr):
            v = fr["channels"][key]
            return v[0] if kind == "parameter" else v  # parameter values are scalars in /2
        keys = [{"frame": fr["frame"],
                 "interp": "step" if i == len(samples["frames"]) - 1 else "linear",
                 "key_type": "keyframe", "value": val(fr)}
                for i, fr in enumerate(samples["frames"])]
        channels.append({"keys": keys, "target": {"kind": kind, "name": name, "property": prop}})
    doc = {"channels": channels, "format": "torogao-motion-clip/2", "loop": None,
           "name": f"sim2freeze-{cls}",
           "op_log": [{"actor": "converter",
                       "op": f"sim bake -> clip source ({cls}); solver output enters only via freeze",
                       "seq": 0, "session": "sim2freeze-r3"}],
           "range": {"end": samples["frames"][-1]["frame"], "start": 0},
           "rate": samples["rate"], "rig": rig_hash}
    surface = build_surface(samples)
    if surface is not None:
        doc["surface"] = surface
        doc["op_log"][0]["op"] += "; surface residual layer carried (cure 2026-12-07)"
    with open(out_path, "w") as fh:
        json.dump(doc, fh, sort_keys=True)
    return doc

def freeze(checker, source_path, frozen_path):
    r = run([checker, "--freeze", COMPILER, BAND, source_path])
    if r.returncode != 0:
        sys.exit(f"freeze refused {source_path}: {r.stderr.strip()}")
    open(frozen_path, "w").write(r.stdout)
    doc = json.loads(r.stdout)
    return doc["freeze"]["sha256"]

def validate(checker, path):
    r = run([checker, path])
    return r.returncode == 0, (r.stdout + r.stderr).strip()

def eval_digest(evaluator, path):
    r = run([evaluator, path])
    if r.returncode != 0:
        sys.exit(f"eval failed {path}: {r.stdout} {r.stderr}")
    return r.stdout.strip()

def frame_delta(a_path, b_path):
    """max per-component delta between two samples files + first differing frame."""
    a = json.load(open(a_path))["frames"]; b = json.load(open(b_path))["frames"]
    worst, first = 0.0, None
    for fa, fb in zip(a, b):
        for k in fa["channels"]:
            for x, y in zip(fa["channels"][k], fb["channels"][k]):
                d = abs(x - y)
                if d > 0 and first is None: first = fa["frame"]
                worst = max(worst, d)
    return worst, first

def stage_bake(args, cls, tag, perturb=False):
    wd = args.workdir
    outdir = os.path.join(wd, "out", tag); os.makedirs(outdir, exist_ok=True)
    env = {"SIM2FREEZE_TAG": tag}
    if perturb: env["SIM2FREEZE_PERTURB"] = "1"
    blender(["build", cls, wd], wd, args.scene_py, env)
    blender(["bake", cls, wd], wd, args.scene_py, env)
    src = os.path.join(wd, "out", f"{cls}-samples.json")
    dst = os.path.join(outdir, f"{cls}-samples.json")
    os.replace(src, dst)
    conv = os.path.join(outdir, f"{cls}.source.json")
    convert(dst, args.rig, cls, conv)
    frozen = os.path.join(outdir, f"{cls}.clip.json")
    h = freeze(args.checker, conv, frozen)
    ok, msg = validate(args.checker, frozen)
    digest = eval_digest(args.evaluator, frozen)
    return {"tag": tag, "samples": dst, "source": conv, "frozen": frozen,
            "freeze_sha256": h, "valid": ok, "validate_msg": msg, "eval": digest}

def cmd_run(args):
    cls = args.cls
    runs = [stage_bake(args, cls, f"run{i+1}") for i in range(args.runs)]
    report = {"class": cls, "runs": runs}
    if args.runs >= 2:
        worst, first = frame_delta(runs[0]["samples"], runs[1]["samples"])
        report["twin"] = {"samples_byte_identical":
                          open(runs[0]["samples"], "rb").read() == open(runs[1]["samples"], "rb").read(),
                          "freeze_hash_equal": runs[0]["freeze_sha256"] == runs[1]["freeze_sha256"],
                          "max_frame_delta": worst, "first_divergent_frame": first}
    if args.perturb:
        p = stage_bake(args, cls, "perturb", perturb=True)
        report["perturb_control"] = {"freeze_sha256": p["freeze_sha256"],
                                     "differs_from_run1": p["freeze_sha256"] != runs[0]["freeze_sha256"]}
    # replay control: eval the frozen clip twice; digests must match and the
    # evaluator is a pure document reader (no Blender, no solver) by construction.
    d2 = eval_digest(args.evaluator, runs[0]["frozen"])
    report["replay_control"] = {"eval_digest_stable": d2 == runs[0]["eval"], "digest": d2}
    out = os.path.join(args.workdir, "out", f"{cls}-report.json")
    json.dump(report, open(out, "w"), indent=1)
    print(json.dumps(report, indent=1))
    twin_ok = report.get("twin", {}).get("freeze_hash_equal", True)
    pert_ok = report.get("perturb_control", {}).get("differs_from_run1", True)
    if not (twin_ok and pert_ok and report["replay_control"]["eval_digest_stable"]
            and all(r["valid"] for r in runs)):
        sys.exit(1)

def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("cmd", choices=["run"])
    ap.add_argument("cls", choices=list(CLASSES))
    ap.add_argument("--workdir", required=True)
    ap.add_argument("--runs", type=int, default=2)
    ap.add_argument("--perturb", action="store_true")
    ap.add_argument("--checker", required=True, help="path to motion-clip-check")
    ap.add_argument("--evaluator", required=True, help="path to motion-clip-eval")
    ap.add_argument("--scene-py", required=True, help="path to sim_scenes.py")
    ap.add_argument("--rig", required=True, help="path to test-rig.json")
    args = ap.parse_args()
    cmd_run(args)

if __name__ == "__main__":
    main()
