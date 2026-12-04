#!/usr/bin/env python3
"""sabotage2.py — planted controls for PEN3 payload v2
artefacts (the v2 counterpart of sabotage.py).

Copies a v2 artefact and negates basis field 0 of ONE named
block, re-pinning every hash the corruption touches (the
block's basis-slice hash inside model.bin and the manifest,
the whole-file basis hash, the model hash), so the artefact
stays internally consistent and any failure must surface in
the census, not at load. The other block is untouched: its
shell's census must reproduce the un-sabotaged numbers
exactly — the control that proves the blocks act
independently.

Usage: sabotage2.py <src-dir> <dst-dir> <block-name>
"""
import hashlib
import json
import os
import shutil
import struct
import sys

import numpy as np


def main():
    src, dst, block_name = sys.argv[1], sys.argv[2], sys.argv[3]
    if os.path.exists(dst):
        shutil.rmtree(dst)
    shutil.copytree(src, dst)
    man = json.load(open(os.path.join(dst, "artefact.json")))
    blocks = man["blocks"]
    names = [b["name"] for b in blocks]
    assert block_name in names, f"no block {block_name} in {names}"
    bi = names.index(block_name)

    raw = bytearray(open(os.path.join(dst, "model.bin"), "rb").read())
    assert raw[:4] == b"PEN3"
    version, n_blocks = struct.unpack_from("<2I", raw, 4)
    assert version == 2 and n_blocks == len(blocks)
    # walk the sections, recording each block's slice-hash
    # offset (in model.bin) and basis-slice offset/length
    # (in basis.f64le)
    off = 12
    basis_off = 0
    target = None
    for i, b in enumerate(blocks):
        R, k, H, nin, fdim = struct.unpack_from("<5I", raw, off)
        assert (R, k, H) == (b["region"]["vertex_count"], b["k"],
                             b["hidden"]), f"block {i} header mismatch"
        slice_len = k * R * 3 * 8
        hash_off = off + 20 + nin * 8 * 3 + fdim * H * 8 + H * k * 8
        if i == bi:
            target = (basis_off, slice_len, hash_off, R, k)
        off = hash_off + 32
        basis_off += slice_len
    assert off + 32 == len(raw), "model.bin walk mismatch"
    boff, slen, hoff, R, k = target

    basis = np.fromfile(os.path.join(dst, "basis.f64le"),
                        dtype="<f8")
    sl = basis[boff // 8:(boff + slen) // 8].reshape(k, R, 3)
    sl[0] = -sl[0]
    basis[(boff // 8):(boff + slen) // 8] = sl.reshape(-1)
    basis.astype("<f8").tofile(os.path.join(dst, "basis.f64le"))
    basis_bytes = open(os.path.join(dst, "basis.f64le"), "rb").read()
    slice_sha = hashlib.sha256(
        basis_bytes[boff:boff + slen]).hexdigest()
    basis_sha = hashlib.sha256(basis_bytes).hexdigest()
    raw[hoff:hoff + 32] = bytes.fromhex(slice_sha)
    raw[-32:] = bytes.fromhex(basis_sha)
    open(os.path.join(dst, "model.bin"), "wb").write(bytes(raw))
    model_sha = hashlib.sha256(bytes(raw)).hexdigest()
    man["model"]["basis_sha256"] = basis_sha
    man["model"]["model_sha256"] = model_sha
    man["blocks"][bi]["basis_sha256"] = slice_sha
    with open(os.path.join(dst, "artefact.json"), "w") as fh:
        json.dump(man, fh, indent=1, sort_keys=True)
        fh.write("\n")
    print(f"sabotage2 negate0 block {block_name}: slice "
          f"{slice_sha} basis {basis_sha} model {model_sha}")


if __name__ == "__main__":
    main()
