#!/usr/bin/env python3
"""foundry_build.py — the hand-runnable foundry driver.

Build one character through the factory route, by hand:

    # from a proportion template + character delta:
    python3 foundry_build.py --template proportion-template-female.json \
        --delta deltas/template-female-165.json --out build/female165

    # from a foundry spec directly (e.g. the canonical reference):
    python3 foundry_build.py --spec reference/prima_spec.json \
        --out build/control

    # derive a spec's physics records only (no Blender build):
    python3 foundry_build.py --spec spec.json --derive-physics \
        --out build/physics [--vertices vertices.json]

Runs the converter (template mode), then the D-654 builder under
Blender, and verifies the build record. With --derive-physics it
instead runs spring_derivation over the spec's `physics` section
(foundry-physics/1) and writes physics_records.json to the --out
directory; --vertices supplies the vertex set (positions, weights,
deform types) the section's helper-bone constructs repaint, when
the spec does not carry it inline. Blender is found at
$FOUNDRY_BLENDER, else /opt/Blender/bin/blender, else `blender` on
PATH. Outputs land in the --out directory: the derived spec (template
mode), <character>.blend / .glb and build_record.json.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
BUILDER = os.path.join(HERE, "build_character.py")


def find_blender():
    env = os.environ.get("FOUNDRY_BLENDER")
    if env:
        return env
    for cand in ("/opt/Blender/bin/blender",):
        if os.path.exists(cand):
            return cand
    return shutil.which("blender") or "blender"


def build(spec_path, outdir, blender=None):
    """Run the factory builder for one spec; return the build record."""
    os.makedirs(outdir, exist_ok=True)
    spec_name = os.path.basename(spec_path)
    dest = os.path.join(outdir, spec_name)
    if os.path.abspath(spec_path) != os.path.abspath(dest):
        shutil.copyfile(spec_path, dest)
    cmd = [blender or find_blender(), "-b", "-Y", "--factory-startup",
           "--offline-mode", "-noaudio", "--python-exit-code", "1",
           "--python", BUILDER, "--", outdir, spec_name]
    print("foundry_build:", " ".join(cmd))
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        sys.stderr.write(r.stdout[-4000:])
        sys.stderr.write(r.stderr[-4000:])
        raise SystemExit("foundry_build: builder failed rc=%d"
                         % r.returncode)
    rec_path = os.path.join(outdir, "build_record.json")
    if not os.path.exists(rec_path):
        raise SystemExit("foundry_build: no build_record.json produced")
    rec = json.load(open(rec_path))
    print("foundry_build: bones=%s body_verts=%s glb=%s"
          % (rec["bones"], rec["body"]["verts"],
             rec["outputs"]["glb"]))
    return rec


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--template")
    ap.add_argument("--delta")
    ap.add_argument("--spec")
    ap.add_argument("--out", required=True)
    ap.add_argument("--blender")
    ap.add_argument("--derive-physics", action="store_true",
                    help="derive the spec's physics records "
                         "(spring_derivation) instead of building")
    ap.add_argument("--vertices",
                    help="vertex-set JSON for helper-bone repaints "
                         "(overrides the spec's inline vertices)")
    a = ap.parse_args(argv)
    spec_path = a.spec
    if a.template:
        if not a.delta:
            ap.error("--template requires --delta")
        os.makedirs(a.out, exist_ok=True)
        delta = json.load(open(a.delta))
        spec_path = os.path.join(
            a.out, "%s_spec.json" % delta["character"].lower())
        import template_to_spec
        spec = template_to_spec.convert(json.load(open(a.template)),
                                        delta)
        with open(spec_path, "w") as f:
            json.dump(spec, f, indent=1, sort_keys=True)
            f.write("\n")
        print("foundry_build: derived spec ->", spec_path)
    if not spec_path:
        ap.error("give --spec or --template/--delta")
    if a.derive_physics:
        spec = json.load(open(spec_path))
        phys = spec.get("physics")
        if not phys:
            raise SystemExit("foundry_build: spec %s carries no "
                             "physics section" % spec_path)
        if a.vertices:
            phys = dict(phys)
            phys["vertices"] = json.load(open(a.vertices))
        import spring_derivation
        records = spring_derivation.derive_physics(phys)
        os.makedirs(a.out, exist_ok=True)
        out_path = os.path.join(a.out, "physics_records.json")
        with open(out_path, "w") as f:
            json.dump(records, f, indent=1, sort_keys=True)
            f.write("\n")
        print("foundry_build: derived %d rigids, %d joints, "
              "%d bones, %d patches -> %s"
              % (len(records["rigids"]), len(records["joints"]),
                 len(records["bones_added"]),
                 len(records["weight_patches"]), out_path))
        return 0
    build(spec_path, a.out, a.blender)
    return 0


if __name__ == "__main__":
    sys.exit(main())
