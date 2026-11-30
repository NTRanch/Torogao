"""Shared helpers for torogao-meshfit Blender stage scripts.

Every stage script is invoked by the crate as:
    blender --background --factory-startup --python <script> -- --key value ...
and writes a JSON sidecar recording its named interchange
switches (Wrap W-1), its input/output hashes, and its measured
results. The crate re-intakes every stage output at S0, so a
stage that produces corrupt geometry fails closed downstream;
a stage that cannot do its work exits non-zero with the reason
in the sidecar instead of producing a plausible artefact.
"""

import hashlib
import json
import sys


def stage_flags():
    """Parse `-- --key value ...` stage arguments into a dict."""
    argv = sys.argv
    if "--" not in argv:
        return {}
    args = argv[argv.index("--") + 1:]
    flags = {}
    index = 0
    while index < len(args):
        if args[index].startswith("--") and index + 1 < len(args):
            flags[args[index][2:]] = args[index + 1]
            index += 2
        else:
            index += 1
    return flags


def require(flags, key):
    if key not in flags:
        raise SystemExit(f"stage requires --{key}")
    return flags[key]


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return "sha256:" + digest.hexdigest()


def write_sidecar(path, record):
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(record, handle, indent=2, sort_keys=True)
        handle.write("\n")


def reset_scene():
    import bpy

    bpy.ops.wm.read_factory_settings(use_empty=True)


def import_glb(path):
    import bpy

    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=path)
    return [obj for obj in bpy.data.objects if obj not in before]


def find_mesh_object(objects, part_name):
    """Find an imported mesh object by its glTF mesh/part name.

    Named sets only (W-3): the part is addressed by the name the
    S0 census recorded, never by scene order or selection.
    """
    stem = part_name.split("#")[0]
    for obj in objects:
        if obj.type == "MESH" and (obj.name == stem or obj.data.name == stem):
            return obj
    raise SystemExit(f"no mesh object named {stem} among {[o.name for o in objects]}")


def object_height(obj):
    """World-space height (Blender Z) of an object."""
    import mathutils

    corners = [obj.matrix_world @ mathutils.Vector(corner) for corner in obj.bound_box]
    zs = [corner.z for corner in corners]
    return max(zs) - min(zs)
