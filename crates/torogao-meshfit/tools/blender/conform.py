"""S1 conform execution — canonical base conformed to the donor.

The crate decides dispositions (S1) and measures outcomes; this
stage performs the one operation that needs Blender's modifier
stack: shrinkwrap-conforming the base body part onto the frozen
donor's shape under the Wrap contract.

Wrap discipline, by clause:
- W-1: every interchange switch is named in SWITCHES below and
  echoed into the sidecar.
- W-2: pre-alignment is numeric, before the wrap: the donor is
  uniformly rescaled to the base's height when the measured
  heights differ, the applied scale is recorded, and the wrap
  itself applies identity transforms only.
- W-3: parts are addressed by census name, never by selection.
- W-8: the raw conform is never hand-edited here; corrections
  belong in a named Correction shape key downstream.

Usage: --base base.glb --donor donor.glb --part body#0
       --out conformed.glb --sidecar conform.json
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402

from _stage_common import (  # noqa: E402
    find_mesh_object,
    import_glb,
    object_height,
    require,
    reset_scene,
    sha256_file,
    stage_flags,
    write_sidecar,
)

# W-1: the named interchange switches for this stage.
SWITCHES = {
    "wrap": {"type": "SHRINKWRAP", "wrap_method": "NEAREST_SURFACEPOINT", "offset": 0.0},
    "export": {"export_format": "GLB", "export_apply": True, "export_yup": True},
}

# W-2: heights closer than this need no pre-alignment rescale.
HEIGHT_TOLERANCE = 0.001


def main():
    flags = stage_flags()
    base_path = require(flags, "base")
    donor_path = require(flags, "donor")
    part_name = require(flags, "part")
    out_path = require(flags, "out")
    sidecar_path = require(flags, "sidecar")

    reset_scene()
    base_objects = import_glb(base_path)
    donor_objects = import_glb(donor_path)
    base_part = find_mesh_object(base_objects, part_name)
    donor_part = find_mesh_object(donor_objects, part_name)

    base_height = object_height(base_part)
    donor_height = object_height(donor_part)
    applied_scale = 1.0
    if abs(donor_height - base_height) / max(base_height, 1e-9) > HEIGHT_TOLERANCE:
        applied_scale = base_height / donor_height
        for obj in donor_objects:
            obj.scale = (obj.scale.x * applied_scale, obj.scale.y * applied_scale,
                         obj.scale.z * applied_scale)
        bpy.ops.object.select_all(action="SELECT")
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)

    bpy.ops.object.select_all(action="DESELECT")
    base_part.select_set(True)
    bpy.context.view_layer.objects.active = base_part
    wrap = base_part.modifiers.new(name="meshfit_conform", type="SHRINKWRAP")
    wrap.wrap_method = SWITCHES["wrap"]["wrap_method"]
    wrap.target = donor_part
    wrap.offset = SWITCHES["wrap"]["offset"]
    bpy.ops.object.modifier_apply(modifier=wrap.name)

    for obj in donor_objects:
        bpy.data.objects.remove(obj, do_unlink=True)

    bpy.ops.export_scene.gltf(filepath=out_path, **SWITCHES["export"])
    write_sidecar(sidecar_path, {
        "stage": "S1-conform",
        "switches": SWITCHES,
        "part": part_name,
        "alignment": {
            "base_height": base_height,
            "donor_height": donor_height,
            "applied_donor_scale": applied_scale,
        },
        "inputs": {"base": sha256_file(base_path), "donor": sha256_file(donor_path)},
        "output": sha256_file(out_path),
    })


if __name__ == "__main__":
    main()
