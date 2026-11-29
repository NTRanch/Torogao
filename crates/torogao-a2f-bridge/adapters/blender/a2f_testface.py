"""Build the bridge test face: a procedural head carrying the full
ARKit-52 shape-key set plus a jaw/eye/tongue bone armature and two
eyeball meshes.

This face is a TEST RIG, not a character. Each shape key is a
simple gaussian-falloff displacement over a named facial region —
enough to prove that a baked curve moves the region it names, at
the weight it names, and for the census to read the curves back.
It carries no identity and no quality claim.

Run inside Blender:
  blender -b --factory-startup -noaudio --python a2f_testface.py \
      -- <out.blend>
"""

import math
import sys

import bpy
from mathutils import Vector

# (center, radius, offset) per shape key, in head-local units.
# Head: unit sphere, face toward -Y, up +Z. Mouth centre approx
# (0, -0.88, -0.34); eyes at (+/-0.34, -0.86, 0.18); brows above.
M = (0.0, -0.88, -0.34)  # mouth centre


def g(co, center, radius):
    d = (Vector(co) - Vector(center)).length
    return max(0.0, 1.0 - d / radius) ** 2


def side(base_center, sign):
    return (base_center[0] * sign, base_center[1], base_center[2])


KEY_DEFS = {}


def defkey(name, center, radius, offset):
    KEY_DEFS[name] = (center, radius, offset)


def defkey_pair(stem_l, stem_r, center, radius, offset):
    defkey(stem_l, side(center, -1.0), radius, (offset[0], offset[1], offset[2]))
    defkey(
        stem_r,
        side(center, 1.0),
        radius,
        (-offset[0], offset[1], offset[2]),
    )


# Jaw / mouth.
defkey("jawOpen", (0.0, -0.55, -0.55), 0.85, (0.0, 0.10, -0.38))
defkey("jawForward", (0.0, -0.55, -0.55), 0.85, (0.0, -0.14, 0.0))
defkey("jawLeft", (0.0, -0.55, -0.55), 0.85, (-0.14, 0.0, 0.0))
defkey("jawRight", (0.0, -0.55, -0.55), 0.85, (0.14, 0.0, 0.0))
defkey("mouthClose", M, 0.34, (0.0, 0.0, 0.05))
defkey("mouthFunnel", M, 0.36, (0.0, -0.16, 0.0))
defkey("mouthPucker", M, 0.30, (0.0, -0.20, 0.0))
defkey("mouthLeft", M, 0.40, (-0.12, 0.0, 0.0))
defkey("mouthRight", M, 0.40, (0.12, 0.0, 0.0))
defkey("mouthRollLower", M, 0.30, (0.0, 0.08, -0.05))
defkey("mouthRollUpper", M, 0.30, (0.0, 0.08, 0.05))
defkey("mouthShrugLower", M, 0.32, (0.0, 0.0, 0.10))
defkey("mouthShrugUpper", M, 0.32, (0.0, 0.0, -0.06))
defkey("tongueOut", M, 0.26, (0.0, -0.22, -0.10))
_corner = (0.30, -0.82, -0.34)
defkey_pair("mouthSmileLeft", "mouthSmileRight", _corner, 0.34, (-0.10, -0.04, 0.13))
defkey_pair("mouthFrownLeft", "mouthFrownRight", _corner, 0.34, (-0.08, -0.02, -0.13))
defkey_pair("mouthDimpleLeft", "mouthDimpleRight", _corner, 0.26, (-0.06, 0.05, 0.03))
defkey_pair("mouthStretchLeft", "mouthStretchRight", _corner, 0.36, (-0.16, 0.0, -0.02))
defkey_pair("mouthPressLeft", "mouthPressRight", _corner, 0.30, (-0.04, 0.06, 0.0))
defkey_pair(
    "mouthLowerDownLeft", "mouthLowerDownRight", (0.16, -0.90, -0.44), 0.24, (0.0, 0.0, -0.10)
)
defkey_pair(
    "mouthUpperUpLeft", "mouthUpperUpRight", (0.16, -0.90, -0.24), 0.24, (0.0, 0.0, 0.10)
)
# Eyes: lids.
_eye = (0.34, -0.84, 0.18)
defkey_pair("eyeBlinkLeft", "eyeBlinkRight", _eye, 0.30, (0.0, 0.0, -0.13))
defkey_pair("eyeWideLeft", "eyeWideRight", _eye, 0.30, (0.0, 0.0, 0.10))
defkey_pair("eyeSquintLeft", "eyeSquintRight", _eye, 0.32, (0.0, 0.0, 0.05))
defkey_pair("eyeLookDownLeft", "eyeLookDownRight", _eye, 0.26, (0.0, 0.0, -0.05))
defkey_pair("eyeLookUpLeft", "eyeLookUpRight", _eye, 0.26, (0.0, 0.0, 0.05))
defkey_pair("eyeLookInLeft", "eyeLookInRight", _eye, 0.26, (-0.04, 0.0, 0.0))
defkey_pair("eyeLookOutLeft", "eyeLookOutRight", _eye, 0.26, (0.04, 0.0, 0.0))
# Brows.
_brow = (0.34, -0.82, 0.44)
defkey_pair("browDownLeft", "browDownRight", _brow, 0.30, (-0.03, 0.0, -0.11))
defkey_pair("browOuterUpLeft", "browOuterUpRight", _brow, 0.30, (0.0, 0.0, 0.11))
defkey("browInnerUp", (0.0, -0.84, 0.46), 0.34, (0.0, 0.0, 0.12))
# Cheeks / nose.
defkey("cheekPuff", (0.0, -0.80, -0.18), 0.62, (0.0, -0.13, 0.0))
defkey_pair(
    "cheekSquintLeft", "cheekSquintRight", (0.40, -0.80, -0.10), 0.32, (0.0, 0.0, 0.08)
)
defkey_pair(
    "noseSneerLeft", "noseSneerRight", (0.14, -0.94, -0.02), 0.20, (0.0, 0.0, 0.08)
)


def build(path):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.mesh.primitive_uv_sphere_add(segments=48, ring_count=32, radius=1.0)
    head = bpy.context.active_object
    head.name = "A2FTestFace"
    head.scale = (0.82, 0.92, 1.05)
    bpy.ops.object.transform_apply(scale=True)

    # Eyeballs: separate spheres so gaze (bone) motion is visible.
    eyes = []
    for sx, name in ((-1.0, "EyeLeftMesh"), (1.0, "EyeRightMesh")):
        bpy.ops.mesh.primitive_uv_sphere_add(
            segments=24, ring_count=16, radius=0.145,
            location=(0.34 * sx, -0.86, 0.18),
        )
        eye = bpy.context.active_object
        eye.name = name
        # Dark iris disc: a slightly forward flattened sphere cap is
        # overkill for a test rig; a smaller dark sphere reads fine.
        bpy.ops.mesh.primitive_uv_sphere_add(
            segments=16, ring_count=12, radius=0.055,
            location=(0.34 * sx, -0.995, 0.18),
        )
        iris = bpy.context.active_object
        iris.name = name + "Iris"
        mat = bpy.data.materials.new("IrisDark")
        mat.diffuse_color = (0.05, 0.05, 0.08, 1.0)
        iris.data.materials.append(mat)
        eyes.append((eye, iris))

    # Shape keys. NOTE: every vertex of every key is written
    # explicitly. On Blender 5.3 a key added through the API does
    # not reliably initialise unwritten points from Basis —
    # leaving them untouched left uninitialised memory in the key
    # data (measured: garbage up to 1e10 in early builds of this
    # rig). Writing basis+w*offset for all points is the cure.
    basis = head.shape_key_add(name="Basis")
    basis_coords = [v.co.copy() for v in head.data.vertices]
    for name in sorted(KEY_DEFS):
        center, radius, offset = KEY_DEFS[name]
        off = Vector(offset)
        key = head.shape_key_add(name=name)
        for i, co in enumerate(basis_coords):
            w = g(co, center, radius)
            key.data[i].co = co + off * w
    missing = [n for n in KEY_DEFS if head.data.shape_keys.key_blocks.get(n) is None]
    if missing:
        raise RuntimeError(f"shape keys missing after build: {missing}")
    # Sanity bound: no key point may leave the neighbourhood of
    # the head. This is the regression control for the
    # uninitialised-key-data corruption described above.
    for kb in head.data.shape_keys.key_blocks:
        for pt in kb.data:
            if pt.co.length > 3.0:
                raise RuntimeError(
                    f"key {kb.name} has out-of-bound point {tuple(pt.co)}"
                )

    # Region tint as a vertex-colour layer: on a featureless test
    # head, a shape key's motion is only readable if the surface
    # carries a pattern the displacement can distort. Mouth red,
    # eyes pale blue, brows tan, jaw darker — the verdict pack
    # renders this layer so a reviewer can SEE which region moved.
    tint = head.data.color_attributes.new(name="A2FRegionTint", type="FLOAT_COLOR", domain="POINT")
    for i, co in enumerate(basis_coords):
        col = (0.92, 0.76, 0.66, 1.0)
        if g(co, M, 0.30) > 0.25:
            col = (0.85, 0.30, 0.25, 1.0)
        elif g(co, (0.34, -0.84, 0.18), 0.30) > 0.25 or g(co, (-0.34, -0.84, 0.18), 0.30) > 0.25:
            col = (0.65, 0.75, 0.90, 1.0)
        elif g(co, (0.0, -0.84, 0.46), 0.36) > 0.25:
            col = (0.80, 0.62, 0.38, 1.0)
        elif g(co, (0.0, -0.55, -0.55), 0.85) > 0.45:
            col = (0.78, 0.60, 0.50, 1.0)
        tint.data[i].color = col

    # Armature: jaw, tongue, eye bones (curve targets for bone
    # channels; only the eyes carry visible meshes).
    arm_data = bpy.data.armatures.new("A2FTestRig")
    arm = bpy.data.objects.new("A2FTestRig", arm_data)
    bpy.context.collection.objects.link(arm)
    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.mode_set(mode="EDIT")
    bones = {}
    for name, head_p, tail_p in (
        ("jaw", (0.0, -0.30, -0.30), (0.0, -0.75, -0.52)),
        ("tongue", (0.0, -0.80, -0.38), (0.0, -1.05, -0.42)),
        ("eyeLeft", (-0.34, -0.86, 0.18), (-0.34, -1.06, 0.18)),
        ("eyeRight", (0.34, -0.86, 0.18), (0.34, -1.06, 0.18)),
    ):
        b = arm_data.edit_bones.new(name)
        b.head = head_p
        b.tail = tail_p
        bones[name] = b
    bpy.ops.object.mode_set(mode="OBJECT")
    bpy.context.view_layer.update()
    for eye, iris in eyes:
        bone_name = "eyeLeft" if eye.location.x < 0 else "eyeRight"
        # Bone parenting via raw property assignment keeps the
        # object's authored world transform only if the parent
        # inverse is set; without it the object is reinterpreted
        # in bone space and jumps (measured on the first build:
        # eyeballs authored at (+/-0.34, -0.86, 0.18) landed near
        # the origin). Set the inverse explicitly.
        bone_matrix = arm.matrix_world @ arm_data.bones[bone_name].matrix_local
        for obj in (eye, iris):
            obj.parent = arm
            obj.parent_type = "BONE"
            obj.parent_bone = bone_name
            obj.matrix_parent_inverse = bone_matrix.inverted()

    bpy.context.view_layer.objects.active = head
    bpy.ops.wm.save_as_mainfile(filepath=path)
    print(f"TESTFACE_OK keys={len(KEY_DEFS)} path={path}")


if __name__ == "__main__":
    argv = sys.argv[sys.argv.index("--") + 1:]
    build(argv[0])
