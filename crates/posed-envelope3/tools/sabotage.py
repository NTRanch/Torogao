#!/usr/bin/env python3
"""sabotage.py — planted controls for the G4-P battery.

Copies a posed-envelope/3 artefact and corrupts the basis in
a way that keeps the artefact internally consistent (hashes
re-pinned), so the failure must surface in the census, not
at load: the control proves the gate measures the
correction's effect, not its bookkeeping.

  negate0   negate basis field 0 (wrong-sign plant, §2.2 i)
  swap01    swap basis fields 0 and 1 (wrong-weights plant,
            §2.2 ii)
"""
import hashlib
import json
import os
import shutil
import struct
import sys

import numpy as np


def main():
    src, dst, mode = sys.argv[1], sys.argv[2], sys.argv[3]
    if os.path.exists(dst):
        shutil.rmtree(dst)
    shutil.copytree(src, dst)
    man = json.load(open(os.path.join(dst, "artefact.json")))
    R = man["region"]["vertex_count"]
    k = man["model"]["k"]
    basis = np.fromfile(os.path.join(dst, "basis.f64le"),
                        dtype="<f8").reshape(k, R, 3)
    if mode == "negate0":
        basis[0] = -basis[0]
    elif mode == "swap01":
        tmp = basis[0].copy()
        basis[0] = basis[1]
        basis[1] = tmp
    else:
        raise SystemExit(f"unknown mode {mode}")
    basis.astype("<f8").tofile(os.path.join(dst, "basis.f64le"))
    basis_sha = hashlib.sha256(
        open(os.path.join(dst, "basis.f64le"), "rb").read()).hexdigest()
    # model.bin: replace the trailing embedded basis hash
    raw = bytearray(open(os.path.join(dst, "model.bin"), "rb").read())
    assert raw[:4] == b"PEN3"
    raw[-32:] = bytes.fromhex(basis_sha)
    open(os.path.join(dst, "model.bin"), "wb").write(bytes(raw))
    model_sha = hashlib.sha256(bytes(raw)).hexdigest()
    man["model"]["basis_sha256"] = basis_sha
    man["model"]["model_sha256"] = model_sha
    with open(os.path.join(dst, "artefact.json"), "w") as fh:
        json.dump(man, fh, indent=1, sort_keys=True)
        fh.write("\n")
    print(f"sabotage {mode}: basis {basis_sha} model {model_sha}")


if __name__ == "__main__":
    main()
