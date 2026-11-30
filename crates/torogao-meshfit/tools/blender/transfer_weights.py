"""S3 Blender route — vertex-group transfer + armature bind.

The crate's numeric transfer (transfer.rs) is the canonical
path; this stage is the Blender-native equivalent for runs
whose conform was produced inside Blender: vertex groups move
from the base body to the conformed mesh by Data Transfer
(named sets only, W-3 — groups travel by name), and the mesh
is bound to the fitted armature.

Usage: --base base.glb --target fitted_scene.glb --part body#0
       --armature canonical --out skinned.glb --sidecar s3.json
The target file must contain both the conformed mesh and the
armature (fit_skeleton.py's export merged with the conform
output — the crate's stage runner assembles that scene).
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

SWITCHES = {
    "transfer": {"type": "DATA_TRANSFER", "use_vert_data": True,
                 "data_types_verts": {"VGROUP_WEIGHTS"}},
    "export": {"export_format": "GLB", "export_apply": True, "export_yup": True},
}


def main():
    flags = stage_flags()
    base_path = require(flags, "base")
    target_path = require(flags, "target")
    part_name = require(flags, "part")
    armature_name = require(flags, "armature")
    out_path = require(flags, "out")
    sidecar_path = require(flags, "sidecar")

    reset_scene()
    base_objects = import_glb(base_path)
    base_part = find_mesh_object(base_objects, part_name)
    target_objects = import_glb(target_path)
    target_part = find_mesh_object(target_objects, part_name)
    armature = None
    for obj in target_objects:
        if obj.type == "ARMATURE" and obj.name == armature_name:
            armature = obj
    if armature is None:
        raise SystemExit(f"no armature named {armature_name} in the target scene")

    bpy.ops.object.select_all(action="DESELECT")
    target_part.select_set(True)
    bpy.context.view_layer.objects.active = target_part
    transfer = target_part.modifiers.new(name="meshfit_transfer", type="DATA_TRANSFER")
    transfer.object = base_part
    transfer.use_vert_data = True
    transfer.data_types_verts = {"VGROUP_WEIGHTS"}
    bpy.ops.object.modifier_apply(modifier=transfer.name)

    bind = target_part.modifiers.new(name="meshfit_armature", type="ARMATURE")
    bind.object = armature
    target_part.parent = armature

    group_names = sorted(group.name for group in target_part.vertex_groups)
    bpy.ops.export_scene.gltf(filepath=out_path, **SWITCHES["export"])
    write_sidecar(sidecar_path, {
        "stage": "S3-blender-transfer",
        "switches": {"transfer": {"type": "DATA_TRANSFER",
                                  "data_types_verts": ["VGROUP_WEIGHTS"]},
                     "export": SWITCHES["export"]},
        "part": part_name,
        "vertex_groups_transferred": group_names,
        "inputs": {"base": sha256_file(base_path), "target": sha256_file(target_path)},
        "output": sha256_file(out_path),
    })


if __name__ == "__main__":
    main()
