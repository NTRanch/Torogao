#!/usr/bin/env python3
"""make_fixture — build the synthetic posed-envelope/3 fixture
artefact under fixtures/synth/ (R=4, k=2, H=4) and the expected
weights/field for one witness pose, computed with the SPEC.md
arithmetic in plain Python. Synthetic test vectors only — no
character data. Re-running reproduces the fixture byte-exactly.
"""
import hashlib
import json
import math
import os
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "fixtures", "synth")
R, K, H, NIN, FDIM = 4, 2, 4, 9, 27

LO = [-1.0] * 9
HI = [1.0] * 9
SCALE = [1.0] * 9
# small deterministic payload values
W1 = [((i * 7 + j * 13) % 11 - 5) * 0.05 for i in range(FDIM) for j in range(H)]
W2 = [((j * 5 + c * 3) % 7 - 3) * 0.11 for j in range(H) for c in range(K)]
BASIS = [((c * 12 + v) % 9 - 4) * 0.001 for c in range(K) for v in range(R * 3)]
POSE = [0.1, -0.2, 0.05, 0.0, 0.3, -0.1, 0.02, 0.0, -0.04]


def expand(x):
    u = [x[i] / SCALE[i] for i in range(NIN)]
    return u + [v ** 3 for v in u] + [math.sin(math.pi * v) for v in u]


def weights(x):
    feats = expand(x)
    h = [math.tanh(sum(feats[i] * W1[i * H + j] for i in range(FDIM)))
         for j in range(H)]
    return [sum(h[j] * W2[j * K + c] for j in range(H)) for c in range(K)]


def main():
    os.makedirs(OUT, exist_ok=True)
    basis_bytes = struct.pack(f"<{len(BASIS)}d", *BASIS)
    basis_sha = hashlib.sha256(basis_bytes).hexdigest()
    mb = bytearray()
    mb += b"PEN3"
    mb += struct.pack("<5I", 1, R, K, H, NIN)
    mb += struct.pack("<I", FDIM)
    for arr in (LO, HI, SCALE):
        mb += struct.pack(f"<{len(arr)}d", *arr)
    mb += struct.pack(f"<{len(W1)}d", *W1)
    mb += struct.pack(f"<{len(W2)}d", *W2)
    mb += bytes.fromhex(basis_sha)
    model_sha = hashlib.sha256(bytes(mb)).hexdigest()
    garment = b"SYNTHETIC-GARMENT-FIXTURE"
    garment_sha = hashlib.sha256(garment).hexdigest()
    delta_sha = hashlib.sha256(b"SYNTHETIC-DELTA-FIXTURE").hexdigest()
    with open(os.path.join(OUT, "basis.f64le"), "wb") as fh:
        fh.write(basis_bytes)
    with open(os.path.join(OUT, "model.bin"), "wb") as fh:
        fh.write(bytes(mb))
    with open(os.path.join(OUT, "garment.glb"), "wb") as fh:
        fh.write(garment)
    manifest = {
        "format": "posed-envelope/3",
        "garment_glb_sha256": garment_sha,
        "base_field": {"format": "posed-envelope/2",
                       "delta_sha256": delta_sha},
        "region": {"vertex_count": R, "indices": [10, 20, 30, 40]},
        "chain": ["jointA", "jointB", "jointC"],
        "inputs": [f"in{i}" for i in range(9)],
        "fitted_states": ["worn"],
        "scenes": [],
        "model": {"payload": "PEN3", "version": 1, "k": K,
                  "hidden": H, "feature_dim": FDIM, "w1_seed": 0,
                  "ridge_lambda": 0.0, "basis_sha256": basis_sha,
                  "model_sha256": model_sha},
        "fit": {"demands": 0, "support_vertices": R,
                "oracle_max_delta_m": 0.0, "ladder": [],
                "chosen_k": K, "weight_ranges": [[-1.0, 1.0]] * K,
                "max_delta_m": 0.0, "field_rmse_m": 0.0},
        "envelope": None,
    }
    with open(os.path.join(OUT, "artefact.json"), "w") as fh:
        json.dump(manifest, fh, indent=1, sort_keys=True)
    w = weights(POSE)
    field = [sum(w[c] * BASIS[c * R * 3 + v] for c in range(K))
             for v in range(R * 3)]
    with open(os.path.join(OUT, "expected-weights.f64le"), "wb") as fh:
        fh.write(struct.pack(f"<{len(w)}d", *w))
    with open(os.path.join(OUT, "expected-field.f64le"), "wb") as fh:
        fh.write(struct.pack(f"<{len(field)}d", *field))
    with open(os.path.join(OUT, "pose.txt"), "w") as fh:
        fh.write(" ".join(repr(v) for v in POSE) + "\n")
    print("fixture written:", OUT)


if __name__ == "__main__":
    main()
