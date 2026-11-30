"""S4 Blender route — shape-key carry-over via Surface Deform.

The crate's numeric carry (morphs.rs) is the canonical path
and runs in the pipeline proper. This stage is the
Blender-native equivalent for Blender-side runs: for each
canonical expression, the base face is posed at that key and
the target's Surface Deform snapshot is applied as a
same-named shape key (blend-don't-swap, W-10 — keys are
re-derived on the target, never copied across topologies).

Per-key outcomes are recorded in the sidecar by name; a key
that fails to transfer is a recorded failure, and the stage
exits non-zero — a partial morph set is never a quiet success
(the crate's S4 refuses missing expressions by name for the
same reason). The W-8 Correction layer is added last: an empty
key named `Correction` where hand fixes land, never in Basis.

Usage: --base base.glb --face-part face#0 --target skinned.glb
       --body-part body#0 --out morphed.glb --sidecar s4.json
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402

from _stage_common import (  # noqa: E402
    find_mesh_object,
    import_glb,
    require,
    reset_scene,
    sha256_file,
    stage_flags,
    write_sidecar,
)

SWITCHES = {"export": {"export_format": "GLB", "export_apply": True, "export_yup": True}}
CORRECTION_KEY = "Correction"


def main():
    flags = stage_flags()
    base_path = require(flags, "base")
    face_part_name = require(flags, "face-part")
    target_path = require(flags, "target")
    body_part_name = require(flags, "body-part")
    out_path = require(flags, "out")
    sidecar_path = require(flags, "sidecar")

    reset_scene()
    base_objects = import_glb(base_path)
    face = find_mesh_object(base_objects, face_part_name)
    if face.data.shape_keys is None:
        raise SystemExit("base face carries no shape keys")
    key_names = [key.name for key in face.data.shape_keys.key_blocks if key.name != "Basis"]

    target_objects = import_glb(target_path)
    body = find_mesh_object(target_objects, body_part_name)
    if body.data.shape_keys is None:
        body.shape_key_add(name="Basis")

    results = {}
    failures = []
    for name in key_names:
        for key in face.data.shape_keys.key_blocks:
            key.value = 1.0 if key.name == name else 0.0
        bpy.context.view_layer.objects.active = body
        deform = body.modifiers.new(name="meshfit_morph", type="SURFACE_DEFORM")
        deform.target = face
        try:
            bpy.ops.object.surfacedeform_bind(modifier=deform.name)
            bpy.ops.object.modifier_apply_as_shape(key_name=name, modifier=deform.name)
            results[name] = "transferred"
        except RuntimeError as err:
            results[name] = f"failed: {err}"
            failures.append(name)
            if deform.name in body.modifiers:
                body.modifiers.remove(deform)
    for key in face.data.shape_keys.key_blocks:
        key.value = 0.0

    if CORRECTION_KEY not in body.data.shape_keys.key_blocks:
        body.shape_key_add(name=CORRECTION_KEY)

    write_sidecar(sidecar_path, {
        "stage": "S4-blender-morphs",
        "switches": SWITCHES,
        "results": results,
        "failures": failures,
        "correction_layer": CORRECTION_KEY,
        "inputs": {"base": sha256_file(base_path), "target": sha256_file(target_path)},
        "output": None,
    })
    if failures:
        raise SystemExit(f"morph transfer failed for: {failures}")
    bpy.ops.export_scene.gltf(filepath=out_path, **SWITCHES["export"])
    write_sidecar(sidecar_path, {
        "stage": "S4-blender-morphs",
        "switches": SWITCHES,
        "results": results,
        "failures": failures,
        "correction_layer": CORRECTION_KEY,
        "inputs": {"base": sha256_file(base_path), "target": sha256_file(target_path)},
        "output": sha256_file(out_path),
    })


if __name__ == "__main__":
    main()
