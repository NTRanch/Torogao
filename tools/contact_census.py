#!/usr/bin/env python3
"""contact_census — the contact census gate for
`torogao-paired-scene/1` documents (animation quality-gap
programme, Lane GA, G-A item A2).

Given a FROZEN paired scene and the rig artefacts it names
(resolved by `--rig <instance-id>=<glb path>`), the census
measures, per integer frame of the scene range:

- for each declared contact on the contact sheet: the
  surface separation between its two endpoints — the distance
  between the two joint origins, minus each endpoint's
  declared surface radius — against the contact's band, over
  the contact's declared frame interval;
- a global two-body interpenetration census over sampled body
  surface vertices (body prims only; hair shells, garments and
  face kits are separate surfaces and are named as out of
  scope in the report): the minimum sampled separation, and,
  on frames where samples approach, a point-in-mesh parity
  test whose inside samples give the maximum sampled
  penetration depth and the offending frames.

Verdict law: a contact is PASS when every measured frame in
its interval is inside its band, FAIL otherwise. A scene
reports GREEN only when every contact is PASS or carries an
explicit waiver (waivers are data, counted in the output) AND
the penetration census shows no penetration beyond the stated
tolerance. Exit code 0 = GREEN, 1 = RED, 2 = refusal (the
scene or a rig does not check out — no measurement was made).

The freeze hash is verified before any measurement: the
canonical form is the estate canonical JSON writer (sorted
keys, compact separators, C %.18g floats) over the document
minus its freeze block, hashed with SHA-256 — the same bytes
`paired-scene-check` (torogao-format) certifies.
"""
import argparse
import hashlib
import json
import math
import sys

import numpy as np

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from glbkit import Glb, evaluate_clip, trs_matrix  # noqa: E402

PEN_TOLERANCE_M = 0.010
BODY_TOKENS = ("Body", "Torso", "Pelvis")


# ---------- estate canonical JSON (jsonfmt::to_d_json) ----------

def _fmt_f64(v):
    if v == 0.0:
        return "-0.0" if math.copysign(1.0, v) < 0 else "0.0"
    s = format(v, ".18g")
    if "." not in s and "e" not in s and "n" not in s:
        s += ".0"
    return s


def _write_string(text, out):
    out.append('"')
    for ch in text:
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif ch == "/":
            out.append("\\/")
        elif ch == "\b":
            out.append("\\b")
        elif ch == "\f":
            out.append("\\f")
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\r":
            out.append("\\r")
        elif ch == "\t":
            out.append("\\t")
        elif ord(ch) < 0x20:
            out.append("\\u%04x" % ord(ch))
        else:
            out.append(ch)
    out.append('"')


def to_d_json(value):
    out = []
    _write(value, out)
    return "".join(out)


def _write(value, out):
    if value is None:
        out.append("null")
    elif value is True:
        out.append("true")
    elif value is False:
        out.append("false")
    elif isinstance(value, int):
        out.append(str(value))
    elif isinstance(value, float):
        out.append(_fmt_f64(value))
    elif isinstance(value, str):
        _write_string(value, out)
    elif isinstance(value, list):
        out.append("[")
        for i, item in enumerate(value):
            if i:
                out.append(",")
            _write(item, out)
        out.append("]")
    elif isinstance(value, dict):
        out.append("{")
        for i, key in enumerate(sorted(value.keys())):
            if i:
                out.append(",")
            _write_string(key, out)
            out.append(":")
            _write(value[key], out)
        out.append("}")
    else:
        raise TypeError(type(value))


def freeze_hash(doc):
    stripped = {k: v for k, v in doc.items() if k != "freeze"}
    return hashlib.sha256(to_d_json(stripped).encode()).hexdigest()


# ---------- penetration helpers ----------

def nearest_distances(a, b, chunk=512):
    """For each point in a: distance to the nearest point in b."""
    out = np.empty(len(a))
    for i in range(0, len(a), chunk):
        d = a[i:i + chunk, None, :] - b[None, :, :]
        out[i:i + chunk] = np.sqrt(np.min(np.sum(d * d, axis=2), axis=1))
    return out


def points_inside(points, verts, tris):
    """Ray-parity point-in-mesh test (+X ray), vectorised.
    Returns a boolean array. Approximate on open shells; the
    body prims of the fleet's finished artefacts are closed
    enough for a census, and the report names the method."""
    if len(points) == 0 or len(tris) == 0:
        return np.zeros(len(points), dtype=bool)
    v0 = verts[tris[:, 0]]
    v1 = verts[tris[:, 1]]
    v2 = verts[tris[:, 2]]
    inside = np.zeros(len(points), dtype=bool)
    origin = points
    # Moller-Trumbore with direction (1,0,0), chunked by points.
    e1 = v1 - v0
    e2 = v2 - v0
    # pvec = dir x e2 = (0*ez - 0*ey, 0*ex - 1*ez, 1*ey - 0*ex) = (0, -e2z, e2y)
    pvec = np.stack([np.zeros(len(tris)), -e2[:, 2], e2[:, 1]], axis=1)
    det = np.sum(e1 * pvec, axis=1)
    ok = np.abs(det) > 1e-12
    inv = np.where(ok, 1.0 / np.where(ok, det, 1.0), 0.0)
    for i, o in enumerate(origin):
        tvec = o - v0
        u = np.sum(tvec * pvec, axis=1) * inv
        qvec = np.cross(tvec, e1)
        v = qvec[:, 0] * inv  # dir=(1,0,0): v = (dir . qvec) * inv
        t = np.sum(e2 * qvec, axis=1) * inv
        hit = ok & (u >= 0) & (v >= 0) & (u + v <= 1) & (t > 1e-9)
        if np.count_nonzero(hit) % 2 == 1:
            inside[i] = True
    return inside


# ---------- census ----------

def body_filter(name):
    return any(tok in name for tok in BODY_TOKENS)


def main():
    ap = argparse.ArgumentParser(description="contact census for a frozen paired scene")
    ap.add_argument("scene")
    ap.add_argument("--rig", action="append", required=True,
                    help="instance-id=path/to/rig.glb (repeat per instance)")
    ap.add_argument("--json-out")
    ap.add_argument("--sample-verts", type=int, default=1500)
    args = ap.parse_args()

    scene = json.load(open(args.scene))
    if scene.get("format") != "torogao-paired-scene/1":
        print("REFUSE: not a torogao-paired-scene/1 document")
        return 2
    freeze = scene.get("freeze")
    if not freeze:
        print("REFUSE: scene is not frozen")
        return 2
    actual = freeze_hash(scene)
    if actual != freeze["sha256"]:
        print(f"REFUSE: freeze hash mismatch: block claims {freeze['sha256']}, document hashes to {actual}")
        return 2

    rig_paths = {}
    for spec in args.rig:
        iid, path = spec.split("=", 1)
        rig_paths[iid] = path
    instances = {}
    for inst in scene["instances"]:
        iid = inst["id"]
        if iid not in rig_paths:
            print(f"REFUSE: no --rig given for instance {iid}")
            return 2
        path = rig_paths[iid]
        digest = hashlib.sha256(open(path, "rb").read()).hexdigest()
        if digest != inst["artefact_sha256"]:
            print(f"REFUSE: rig artefact for {iid} hashes to {digest}, scene names {inst['artefact_sha256']}")
            return 2
        glb = Glb(path)
        for contact in scene["contact_sheet"]:
            for side in ("a", "b"):
                ep = contact[side]
                if ep["instance"] == iid and ep["joint"] not in glb.name_to_idx:
                    print(f"REFUSE: contact {contact['name']} names joint {ep['joint']} absent from rig {iid}")
                    return 2
        pl = inst["placement"]
        placement = trs_matrix(pl["translation"], np.asarray(pl["rotation"], dtype=float),
                               [1.0, 1.0, 1.0])
        instances[iid] = {"glb": glb, "placement": placement, "clip": inst["clip"]}

    start, end = scene["range"]["start"], scene["range"]["end"]
    frames = list(range(start, end + 1))

    # Per-frame joint positions and body samples.
    joint_pos = {iid: {} for iid in instances}
    body_samples = {}
    body_tris = {}
    for f in frames:
        for iid, data in instances.items():
            pose = evaluate_clip(data["clip"], f)
            world = data["glb"].fk(pose, data["placement"])
            joint_pos[iid][f] = {name: data["glb"].joint_world_pos(world, name)
                                 for contact in scene["contact_sheet"]
                                 for name in [contact["a"]["joint"], contact["b"]["joint"]]
                                 if contact["a"]["instance"] == iid or contact["b"]["instance"] == iid}
            verts, tris = data["glb"].skinned_vertices(world, body_filter, args.sample_verts)
            body_samples[(iid, f)] = verts
            body_tris[(iid, f)] = tris

    ids = [inst["id"] for inst in scene["instances"]]
    report = {
        "scene": scene["name"],
        "freeze_sha256": freeze["sha256"],
        "frames": [start, end],
        "contacts": [],
        "penetration": {},
        "waivers": 0,
    }

    all_green = True
    print(f"CONTACT CENSUS {scene['name']} freeze={freeze['sha256'][:16]} frames {start}..{end}")
    for contact in scene["contact_sheet"]:
        a, b = contact["a"], contact["b"]
        seps = []
        for f in range(contact["frames"]["start"], contact["frames"]["end"] + 1):
            pa = joint_pos[a["instance"]][f][a["joint"]]
            pb = joint_pos[b["instance"]][f][b["joint"]]
            seps.append(float(np.linalg.norm(pa - pb)) - a["radius_m"] - b["radius_m"])
        seps = np.array(seps)
        lo, hi = contact["band_m"]["min"], contact["band_m"]["max"]
        bad = np.count_nonzero((seps < lo - 1e-9) | (seps > hi + 1e-9))
        status = "PASS" if bad == 0 else "FAIL"
        waived = contact.get("waiver") is not None
        if waived:
            report["waivers"] += 1
        if status == "FAIL" and not waived:
            all_green = False
        label = status + (" (WAIVED: " + contact["waiver"]["reason"] + ")" if waived and status == "FAIL" else "")
        print(f"  contact {contact['name']:<28} {contact['stiffness']:<8} "
              f"sep min={seps.min():+.4f} max={seps.max():+.4f} band=[{lo:.3f},{hi:.3f}] "
              f"out-of-band frames={bad}  {label}")
        report["contacts"].append({
            "name": contact["name"], "stiffness": contact["stiffness"],
            "sep_min": float(seps.min()), "sep_max": float(seps.max()),
            "band": [lo, hi], "out_of_band_frames": int(bad),
            "status": status, "waived": waived,
        })

    # Two-body penetration census (first two instances).
    ia, ib = ids[0], ids[1]
    max_pen = 0.0
    pen_frames = []
    min_sep = float("inf")
    for f in frames:
        va, vb = body_samples[(ia, f)], body_samples[(ib, f)]
        if len(va) == 0 or len(vb) == 0:
            continue
        dab = nearest_distances(va, vb)
        dba = nearest_distances(vb, va)
        min_sep = min(min_sep, float(dab.min()), float(dba.min()))
        cand_a = va[dab < 0.02]
        cand_b = vb[dba < 0.02]
        pen = 0.0
        if len(cand_a):
            ins = points_inside(cand_a, vb, body_tris[(ib, f)])
            if ins.any():
                d = nearest_distances(cand_a[ins], vb)
                pen = max(pen, float(d.max()))
        if len(cand_b):
            ins = points_inside(cand_b, va, body_tris[(ia, f)])
            if ins.any():
                d = nearest_distances(cand_b[ins], va)
                pen = max(pen, float(d.max()))
        if pen > 0:
            pen_frames.append(f)
            max_pen = max(max_pen, pen)
    pen_red = max_pen > PEN_TOLERANCE_M
    if pen_red:
        all_green = False
    print(f"  penetration census (body prims, sampled): min sampled separation={min_sep:.4f} m, "
          f"max penetration depth={max_pen:.4f} m, offending frames={pen_frames} "
          f"(tolerance {PEN_TOLERANCE_M} m)  {'FAIL' if pen_red else 'PASS'}")
    report["penetration"] = {
        "scope": "body prims only (Body/Torso/Pelvis name tokens); hair, garment and face-kit surfaces excluded",
        "min_sampled_separation_m": min_sep,
        "max_penetration_depth_m": max_pen,
        "offending_frames": pen_frames,
        "tolerance_m": PEN_TOLERANCE_M,
        "status": "FAIL" if pen_red else "PASS",
    }
    print(f"  waivers counted: {report['waivers']}")
    verdict = "GREEN" if all_green else "RED"
    print(f"VERDICT {verdict}")
    report["verdict"] = verdict
    if args.json_out:
        json.dump(report, open(args.json_out, "w"), indent=1)
    return 0 if all_green else 1


if __name__ == "__main__":
    sys.exit(main())
