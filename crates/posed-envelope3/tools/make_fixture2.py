#!/usr/bin/env python3
"""make_fixture2 — synthetic PEN3 payload-version-2 fixture
(fixtures/synth2/), mirroring make_fixture.py's role for v1.

Two blocks with distinct shapes (block 0: R=3, k=2, H=4;
block 1: R=2, k=1, H=4), ranges [-1, 1] on all 18 inputs,
scale 1. Weights come from the crate's exact math
(tanh(W1^T phi) @ W2; expansion [u, u^3, sin(pi u)]), so the
Rust evaluator's expectations in tests/evaluator_v2.rs must
match this Python to < 1e-9.
"""
import hashlib
import json
import math
import os
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "fixtures", "synth2")
BLOCKS = [
    {"name": "arm_l", "shell": "Synth_L", "R": 3, "k": 2, "H": 4},
    {"name": "arm_r", "shell": "Synth_R", "R": 2, "k": 1, "H": 4},
]
NIN, FDIM = 9, 27


def block_values(bi, R, k, H):
    """Deterministic payload values, block-indexed so the
    two blocks' numbers differ."""
    basis = []
    for j in range(k):
        for i in range(R):
            for c in range(3):
                basis.append(0.05 * ((i * 7 + j * 3 + c + bi * 11) % 5 - 2))
    W1 = []
    for i in range(FDIM * H):
        W1.append(0.1 * math.sin(i * 0.37 + bi * 1.3))
    W2 = []
    for i in range(H * k):
        W2.append(0.2 * math.cos(i * 0.53 + bi * 0.7))
    return basis, W1, W2


def expand(x):
    return list(x) + [v ** 3 for v in x] + [math.sin(math.pi * v)
                                            for v in x]


def block_weights(W1, W2, k, H, x):
    phi = expand(x)
    h = [math.tanh(sum(phi[i] * W1[i * H + j] for i in range(FDIM)))
         for j in range(H)]
    return [sum(h[j] * W2[j * k + c] for j in range(H))
            for c in range(k)]


def block_field(basis, w, R, k):
    out = [0.0] * (R * 3)
    for j in range(k):
        for i in range(R * 3):
            out[i] += w[j] * basis[j * R * 3 + i]
    return out


def main():
    os.makedirs(OUT, exist_ok=True)
    pose = [0.3, -0.2, 0.1, 0.05, 0.4, -0.3, 0.2, 0.15, -0.1,
            -0.25, 0.35, 0.05, 0.2, -0.15, 0.3, -0.05, 0.1, 0.2]
    basis_all = bytearray()
    sections = []
    exp_w, exp_f = [], []
    region = []
    blocks_meta = []
    for bi, spec in enumerate(BLOCKS):
        R, k, H = spec["R"], spec["k"], spec["H"]
        basis, W1, W2 = block_values(bi, R, k, H)
        basis_b = struct.pack(f"<{len(basis)}d", *basis)
        basis_all += basis_b
        slice_sha = hashlib.sha256(basis_b).hexdigest()
        sec = bytearray()
        sec += struct.pack("<5I", R, k, H, NIN, FDIM)
        for arr in ([-1.0] * NIN, [1.0] * NIN, [1.0] * NIN):
            sec += struct.pack(f"<{NIN}d", *arr)
        sec += struct.pack(f"<{len(W1)}d", *W1)
        sec += struct.pack(f"<{len(W2)}d", *W2)
        sec += bytes.fromhex(slice_sha)
        sections.append(bytes(sec))
        w = block_weights(W1, W2, k, H, pose[bi * 9:(bi + 1) * 9])
        exp_w += w
        exp_f += block_field(basis, w, R, k)
        idx = list(range(bi * 10, bi * 10 + R))
        region += idx
        blocks_meta.append({
            "name": spec["name"], "shell": spec["shell"],
            "chain": [f"synth:{spec['name']}:{c}" for c in "abc"],
            "inputs": [f"synth:{spec['name']}:{c}.rotvec.{ax}"
                       for c in "abc" for ax in ("x", "y", "z")],
            "region": {"vertex_count": R, "indices": idx},
            "k": k, "hidden": H, "feature_dim": FDIM,
            "basis_sha256": slice_sha,
        })
    basis_sha = hashlib.sha256(bytes(basis_all)).hexdigest()
    mb = bytearray()
    mb += b"PEN3" + struct.pack("<2I", 2, len(BLOCKS))
    for sec in sections:
        mb += sec
    mb += bytes.fromhex(basis_sha)
    model_sha = hashlib.sha256(bytes(mb)).hexdigest()

    with open(os.path.join(OUT, "basis.f64le"), "wb") as fh:
        fh.write(bytes(basis_all))
    with open(os.path.join(OUT, "model.bin"), "wb") as fh:
        fh.write(bytes(mb))
    with open(os.path.join(OUT, "garment.glb"), "wb") as fh:
        fh.write(b"synthetic garment bytes for pin checks")
    with open(os.path.join(OUT, "pose18.txt"), "w") as fh:
        fh.write(" ".join(repr(v) for v in pose) + "\n")
    garment_sha = hashlib.sha256(
        b"synthetic garment bytes for pin checks").hexdigest()
    manifest = {
        "format": "posed-envelope/3",
        "garment_glb_sha256": garment_sha,
        "base_field": {"format": "posed-envelope/2",
                       "delta_sha256": "ab" * 32},
        "region": {"vertex_count": len(region), "indices": region},
        "blocks": blocks_meta,
        "fitted_states": ["worn"],
        "model": {"payload": "PEN3", "version": 2,
                  "basis_sha256": basis_sha,
                  "model_sha256": model_sha},
        "fit": {"note": "synthetic fixture; not a fit"},
        "envelope": None,
    }
    with open(os.path.join(OUT, "artefact.json"), "w") as fh:
        json.dump(manifest, fh, indent=1, sort_keys=True)
    with open(os.path.join(OUT, "expected.json"), "w") as fh:
        json.dump({"pose": pose, "weights": exp_w, "field": exp_f},
                  fh, indent=1)
    print("wrote fixtures/synth2")
    print("expected weights:", exp_w)
    print("expected field:", exp_f)


if __name__ == "__main__":
    main()
