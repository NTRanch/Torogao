#!/usr/bin/env python3
"""bake_gate.py -- the E1 bake's GLB-level census gate.

Pure stdlib; runs anywhere (no Blender). Censuses a baked
GLB and checks the invariants the bake claims:

  * a skin exists (joint count reported, not assumed);
  * morph census: Fac_/Cor_ targets present, and NO Body_
    target survives (the body is baked into Basis);
  * asset.extras.creator is present, its record hash
    matches the expected record, and its channel colour
    table carries the record's hair colour (the channel
    assignment landed -- DESIGN's named miss #1 stays
    fixed);
  * the retopo route table hash is recorded (Owner
    ruling 2026-11-28 06:48, Tripo A2).

Usage:
  bake_gate.py <baked.glb> <record.json>

Exit 0 = gate green; the report prints as JSON either
way. Planted-control note: run against a GLB baked
without the channel step (e.g. the prototype's) this
gate FAILS on the extras checks -- that failure is the
control proving the checks bite.
"""
import hashlib
import json
import struct
import sys


def read_glb_json(path):
    data = open(path, "rb").read()
    assert data[:4] == b"glTF", "not a GLB"
    jlen = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20:20 + jlen]), data


def main():
    glb_path, record_path = sys.argv[1], sys.argv[2]
    doc, glb_bytes = read_glb_json(glb_path)
    record_bytes = open(record_path, "rb").read()
    record = json.loads(record_bytes)
    parts = record["creator"]["parts"]

    checks = []
    def check(name, ok, detail=""):
        checks.append({"name": name, "ok": bool(ok), "detail": detail})

    skins = doc.get("skins", [])
    joints = len(skins[0]["joints"]) if skins else 0
    check("skin-present", joints > 0, f"{joints} joints")

    fac = cor = body = other = 0
    for mesh in doc.get("meshes", []):
        names = (mesh.get("extras") or {}).get("targetNames") or []
        for prim in mesh.get("primitives", []):
            n_targets = len(prim.get("targets", []))
            for i in range(n_targets):
                name = names[i] if i < len(names) else ""
                if name.startswith("Fac_"):
                    fac += 1
                elif name.startswith("Cor_"):
                    cor += 1
                elif name.startswith("Body_"):
                    body += 1
                else:
                    other += 1
    check("morphs:face-present", fac > 0, f"Fac_ {fac}, Cor_ {cor}")
    check("morphs:body-baked-away", body == 0, f"Body_ targets {body}")

    extras = ((doc.get("asset") or {}).get("extras") or {}).get("creator")
    check("extras:creator-present", extras is not None)
    if extras is not None:
        want_hash = hashlib.sha256(record_bytes).hexdigest()
        check("extras:record-hash", extras.get("record_sha256") == want_hash,
              f"{extras.get('record_sha256')} vs {want_hash}")
        channels = extras.get("channels") or {}
        check("extras:hair-colour",
              channels.get("hair") == parts["hair_colour"],
              f"hair {channels.get('hair')} vs record {parts['hair_colour']}")
        check("extras:retopo-routes",
              bool(extras.get("retopo_routes_sha256"))
              and len(extras.get("retopo_routes") or {}) >= 4,
              f"routes {sorted((extras.get('retopo_routes') or {}).keys())}")

    report = {"glb": glb_path, "glb_sha256": hashlib.sha256(glb_bytes).hexdigest(),
              "joints": joints,
              "morphs": {"Fac_": fac, "Cor_": cor, "Body_": body, "other": other},
              "checks": checks,
              "ok": all(c["ok"] for c in checks)}
    print(json.dumps(report, indent=1, sort_keys=True))
    sys.exit(0 if report["ok"] else 1)


if __name__ == "__main__":
    main()
