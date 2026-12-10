#!/usr/bin/env python3
"""Independent parity re-derivation for the motiongen importer.

This script re-implements the avl.motion.v1 contract from the
census (COSPLAY-CENSUS-20261209.md) in plain Python — stdlib only,
no scipy: quaternion math is written out from the same equations
the client's smart.py uses (Hamilton product; q_world = q_parent
* q_local; p = p_parent + q_world_parent * (rest - rest_parent)).

It is deliberately NOT a port of the Rust code: it is the second,
independent derivation the fixture parity is claimed against.

Subcommands:
  gen           validate the genuine fixtures, verify the manifest
                sha256 pins, write tests/expected/fk_samples.json,
                and write the lane-generated synthetic fixture
                (tests/fixtures/synthetic.json — no provenance
                block, fps 30; NOT one of the client's files).
  verify-clip   check one emitted clip against its source action:
                channel values exact, FK parity within 1e-9,
                provenance carried verbatim, rate/range honest.
"""

import hashlib
import json
import math
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIXTURES = HERE / "fixtures"
EXPECTED = HERE / "expected"

JOINTS = [
    "pelvis", "left_hip", "right_hip", "spine1", "left_knee", "right_knee",
    "spine2", "left_ankle", "right_ankle", "spine3", "left_foot",
    "right_foot", "neck", "left_collar", "right_collar", "head",
    "left_shoulder", "right_shoulder", "left_elbow", "right_elbow",
    "left_wrist", "right_wrist",
]
PARENTS = [-1, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 9, 12, 13, 14, 16, 17, 18, 19]


def quat_mul(a, b):
    """Hamilton product for (w, x, y, z): applies b, then a."""
    aw, ax, ay, az = a
    bw, bx, by, bz = b
    return [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]


def quat_rotate(q, v):
    w, x, y, z = q
    tx = 2.0 * (y * v[2] - z * v[1])
    ty = 2.0 * (z * v[0] - x * v[2])
    tz = 2.0 * (x * v[1] - y * v[0])
    return [
        v[0] + w * tx + (y * tz - z * ty),
        v[1] + w * ty + (z * tx - x * tz),
        v[2] + w * tz + (x * ty - y * tx),
    ]


def normalise(q):
    n = math.sqrt(sum(c * c for c in q))
    return [c / n for c in q]


def fk_frame(rest, local, root):
    """World positions for one frame; local quats are (w, x, y, z)."""
    q_world = [None] * 22
    p = [None] * 22
    for j in range(22):
        q_local = normalise(local[j])
        parent = PARENTS[j]
        if parent < 0:
            q_world[j] = q_local
            p[j] = list(root)
        else:
            q_world[j] = quat_mul(q_world[parent], q_local)
            offset = [rest[j][c] - rest[parent][c] for c in range(3)]
            rotated = quat_rotate(q_world[parent], offset)
            p[j] = [p[parent][c] + rotated[c] for c in range(3)]
    return p


def validate(doc):
    """The contract checks, re-derived from the census."""
    assert doc["schema"] == "avl.motion.v1", "schema"
    assert doc["joints"] == JOINTS, "joints"
    assert doc["parents"] == PARENTS, "parents"
    assert doc["coordinates"] == "BLENDER_Z_UP", "coordinates"
    fps = doc["fps"]
    assert isinstance(fps, (int, float)) and math.isfinite(fps) and 1 <= fps <= 240, "fps"
    rest = doc["rest_joints"]
    assert len(rest) == 22 and all(len(r) == 3 for r in rest), "rest shape"
    for j, parent in enumerate(PARENTS):
        if parent >= 0:
            d = math.dist(rest[j], rest[parent])
            assert d >= 1e-5, f"rest segment {j} too short: {d}"
    tracks = doc["tracks"]
    assert set(tracks) <= {"camera", "world"} and tracks, "track keys"
    world = tracks["world"]
    rotations = world["rotations"]
    roots = world["root_positions"]
    assert len(rotations) == len(roots) and 2 <= len(rotations) <= 18000, "frames"
    for row in rotations:
        assert len(row) == 22, "rotation row width"
        for q in row:
            assert len(q) == 4 and all(math.isfinite(c) for c in q), "quat shape"
            assert abs(math.sqrt(sum(c * c for c in q)) - 1.0) <= 0.02, "quat norm"
    for r in roots:
        assert len(r) == 3 and all(math.isfinite(c) for c in r), "root shape"
    return len(rotations)


def gen():
    manifest = json.loads((FIXTURES / "manifest.json").read_text())
    assert manifest["schema"] == "avl.approved-actions.v1"
    samples = {}
    for name in ["wave", "run", "jump"]:
        raw = (FIXTURES / f"{name}.json").read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        entry = manifest["actions"][name]
        assert entry["approved"] is True, f"{name} not approved"
        assert entry["sha256"] == digest, f"{name} manifest pin mismatch"
        assert entry["motion"] == f"{name}.json"
        doc = json.loads(raw)
        frames = validate(doc)
        assert entry["frames"] == frames, f"{name} frame count"
        world = doc["tracks"]["world"]
        picks = sorted({0, 1, frames // 2, frames - 1})
        samples[name] = {
            "frames": frames,
            "samples": {
                str(f): fk_frame(doc["rest_joints"], world["rotations"][f],
                                 world["root_positions"][f])
                for f in picks
            },
        }
        print(f"{name}: {frames} frames, manifest pin verified, FK sampled at {picks}")
    EXPECTED.mkdir(exist_ok=True)
    (EXPECTED / "fk_samples.json").write_text(json.dumps(samples, indent=1) + "\n")
    print(f"wrote {EXPECTED / 'fk_samples.json'}")

    # Lane-generated synthetic fixture (NOT a client file): the
    # sample rest pose, 10 frames at fps 30, identity rotations
    # except a swinging left elbow, and NO provenance block — it
    # exercises the provenance-absent path and a non-24 rate.
    base = json.loads((FIXTURES / "wave.json").read_text())
    rotations = []
    roots = []
    for f in range(10):
        angle = 0.5 * math.sin(2.0 * math.pi * f / 10.0)
        frame = []
        for j in range(22):
            if JOINTS[j] == "left_elbow":
                frame.append([math.cos(angle / 2.0), math.sin(angle / 2.0), 0.0, 0.0])
            else:
                frame.append([1.0, 0.0, 0.0, 0.0])
        rotations.append(frame)
        roots.append([0.01 * f, 0.0, 0.9])
    synthetic = {
        "schema": "avl.motion.v1",
        "joints": JOINTS,
        "parents": PARENTS,
        "coordinates": "BLENDER_Z_UP",
        "fps": 30,
        "rest_joints": base["rest_joints"],
        "tracks": {"world": {"rotations": rotations, "root_positions": roots}},
    }
    validate(synthetic)
    (FIXTURES / "synthetic.json").write_text(json.dumps(synthetic, indent=1) + "\n")
    print("wrote synthetic.json (lane-generated; no provenance block; fps 30)")


def verify_clip(action_path, clip_path):
    action = json.loads(Path(action_path).read_text())
    clip = json.loads(Path(clip_path).read_text())
    frames = validate(action)
    assert clip["format"] == "torogao-motion-clip/2", "clip format"
    assert clip["range"] == {"start": 0, "end": frames - 1}, "clip range"
    fps = action["fps"]
    rate = clip["rate"]
    assert rate["num"] / rate["den"] == fps, "clip rate does not equal source fps"
    channels = clip["channels"]
    assert len(channels) == 23, "channel count"
    by_target = {(c["target"]["name"], c["target"]["property"]): c for c in channels}
    assert len(by_target) == 23, "duplicate channel targets"
    world = action["tracks"]["world"]
    max_fk_err = 0.0
    for f in range(frames):
        trans = by_target[("pelvis", "translation")]["keys"][f]
        assert trans["frame"] == f
        assert trans["value"] == world["root_positions"][f], f"frame {f} root value"
        local = []
        for j, joint in enumerate(JOINTS):
            key = by_target[(joint, "rotation")]["keys"][f]
            assert key["frame"] == f
            x, y, z, w = key["value"]
            src = world["rotations"][f][j]
            assert [w, x, y, z] == src, f"frame {f} joint {joint} value not verbatim"
            local.append([w, x, y, z])
        want = fk_frame(action["rest_joints"], world["rotations"][f],
                        world["root_positions"][f])
        got = fk_frame(action["rest_joints"], local, trans["value"])
        for j in range(22):
            for c in range(3):
                max_fk_err = max(max_fk_err, abs(got[j][c] - want[j][c]))
    for c in channels:
        keys = c["keys"]
        assert len(keys) == frames, "key count"
        assert keys[-1]["interp"] == "step", "final key must be step"
        assert all(k["interp"] == "linear" for k in keys[:-1]), "keys linear"
    prov = clip["provenance"]
    assert prov["source_format"] == "avl.motion.v1"
    digest = hashlib.sha256(Path(action_path).read_bytes()).hexdigest()
    assert prov["source_sha256"] == digest, "provenance source hash"
    assert prov["block"] == action.get("provenance"), "provenance block not verbatim"
    assert max_fk_err <= 1e-9, f"FK parity error too large: {max_fk_err}"
    print(f"{clip_path}: values verbatim, FK parity max err {max_fk_err:.3e}, "
          f"provenance verbatim, rate {rate['num']}/{rate['den']}")


if __name__ == "__main__":
    if len(sys.argv) == 2 and sys.argv[1] == "gen":
        gen()
    elif len(sys.argv) == 4 and sys.argv[1] == "verify-clip":
        verify_clip(sys.argv[2], sys.argv[3])
    else:
        print(__doc__)
        sys.exit(2)
