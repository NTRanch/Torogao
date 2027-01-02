#!/usr/bin/env python3
"""Generate the synthetic Voodoo 2.5x fixture + its ground truth.

The synthetic track is built from known camera transforms
(translation, rotation, unit scale) under the authored
row-vector layout: written 3x3 = R^T (unit scale), row 4 =
translation. Ground truth (translation + quaternion xyzw of R,
sign-canonicalised w >= 0) is computed here, independently of
the Rust implementation, and written as JSON for the tests.

Floats are printed at 6 decimal places, like the real exporter;
tests therefore compare with a 2e-6 tolerance.
"""
import json
import math
import os

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(HERE, "fixtures")


def rx(a):
    c, s = math.cos(a), math.sin(a)
    return [[1, 0, 0], [0, c, -s], [0, s, c]]


def ry(a):
    c, s = math.cos(a), math.sin(a)
    return [[c, 0, s], [0, 1, 0], [-s, 0, c]]


def matmul(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(3)) for j in range(3)]
            for i in range(3)]


def quat_from_mat3(r):
    trace = r[0][0] + r[1][1] + r[2][2]
    if trace > 0:
        s = math.sqrt(trace + 1.0) * 2
        w = 0.25 * s
        x = (r[2][1] - r[1][2]) / s
        y = (r[0][2] - r[2][0]) / s
        z = (r[1][0] - r[0][1]) / s
    elif r[0][0] > r[1][1] and r[0][0] > r[2][2]:
        s = math.sqrt(1.0 + r[0][0] - r[1][1] - r[2][2]) * 2
        w = (r[2][1] - r[1][2]) / s
        x = 0.25 * s
        y = (r[0][1] + r[1][0]) / s
        z = (r[0][2] + r[2][0]) / s
    elif r[1][1] > r[2][2]:
        s = math.sqrt(1.0 + r[1][1] - r[0][0] - r[2][2]) * 2
        w = (r[0][2] - r[2][0]) / s
        x = (r[0][1] + r[1][0]) / s
        y = 0.25 * s
        z = (r[1][2] + r[2][1]) / s
    else:
        s = math.sqrt(1.0 + r[2][2] - r[0][0] - r[1][1]) * 2
        w = (r[1][0] - r[0][1]) / s
        x = (r[0][2] + r[2][0]) / s
        y = (r[1][2] + r[2][1]) / s
        z = 0.25 * s
    n = math.sqrt(x * x + y * y + z * z + w * w)
    x, y, z, w = x / n, y / n, z / n, w / n
    if w < 0:
        x, y, z, w = -x, -y, -z, -w
    return [x, y, z, w]


def fmt(v):
    return f"{v:.6f}"


def main():
    frames = []
    truth = {"frames": []}
    for f in range(5):
        # Camera rotation: the tracker's flip composed with a
        # slow yaw and a slight pitch drift.
        r = matmul(rx(math.pi + 0.005 * f), ry(0.01 * f))
        t = [0.1 * f, -0.9 + 0.05 * f, 1.0 - 0.02 * f]
        lens = 40.0 + 0.5 * f
        # Authored layout: written rows = R^T rows; row 4 = t.
        written = [[r[j][i] for j in range(3)] + [0.0] for i in range(3)]
        written.append([t[0], t[1], t[2], 1.0])
        frames.append((f, lens, written))
        truth["frames"].append({
            "frame": f,
            "lens": lens,
            "translation": t,
            "rotation_xyzw": quat_from_mat3(r),
            "scale": [1.0, 1.0, 1.0],
        })

    lines = [
        "## blender export (blender version 2.5x and higher)",
        "## created by voodoo camera tracker - www.digilab.uni-hannover.de",
        "## Creation date: Tue Dec  9 09:00:00 2026",
        "## USAGE: load this python script into Blender's text editor and execute the script with ALT-P",
        "## use the 'voodoo_render_cam' for rendering your scene",
        "## use the helper object 'voodoo_scene' to rotate, translate and scale the scene",
        "",
        "import bpy",
        "import mathutils",
        "",
        "scene = bpy.context.scene",
        "dummy = bpy.data.objects.new('voodoo_scene', None)",
        "dummy.location = (0.0, 0.0, 0.0)",
        "dummy.rotation_euler = (-3.141593/2, 0.0, 0.0)",
        "dummy.scale = (0.2, 0.2, 0.2)",
        "scene.objects.link(dummy)",
        "data = bpy.data.cameras.new('voodoo_render_cam')",
        "data.lens_unit = 'DEGREES'",
        "vcam = bpy.data.objects.new('voodoo_render_cam', data)",
        "vcam.location = (0.0, 0.0, 0.0)",
        "vcam.rotation_euler = (0.0, 0.0, 0.0)",
        "vcam.scale = (1.0, 1.0, 1.0)",
        "data.lens = 35.0",
        "data.shift_x = 0.01",
        "data.shift_y = -0.02",
        "data.dof_distance = 0.0",
        "data.clip_start = 0.1",
        "data.clip_end = 500.0",
        "data.draw_size = 0.5",
        "scene.objects.link(vcam)",
        "vcam.parent = dummy",
        "data = bpy.data.meshes.new('voodoo_FP3D_cloud')",
        "mesh = bpy.data.objects.new('voodoo_FP3D_cloud', data)",
        "mesh.location = (0.0, 0.0, 0.0)",
        "mesh.rotation_euler = (0.0, 0.0, 0.0)",
        "mesh.scale = (1.0, 1.0, 1.0)",
        "scene.objects.link(mesh)",
        "mesh.parent = dummy",
        "verts = []",
    ]
    cloud = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.5, 0.5, 0.5],
        [-1.25, 2.5, -0.75],
    ]
    for v in cloud:
        lines.append(
            f"verts.append(({fmt(v[0])}, {fmt(v[1])}, {fmt(v[2])}))")
    lines.append("data.from_pydata(verts, [], [])")
    lines.append("")
    lines.append("#Camera Parameters")
    for f, lens, written in frames:
        lines.append(f"scene.set_frame({f})")
        lines.append(f"vcam.data.lens = {fmt(lens)}")
        rows = ", ".join(
            "[" + ", ".join(fmt(x) for x in row) + "]" for row in written)
        lines.append(f"vcam.matrix_world = mathutils.Matrix([{rows}])")
        lines.append("vcam.keyframe_insert('location')")
        lines.append("vcam.keyframe_insert('scale')")
        lines.append("vcam.keyframe_insert('rotation_euler')")
        lines.append("vcam.data.keyframe_insert('lens')")
    lines.append("")

    with open(os.path.join(FIXTURES, "track_synthetic.py"), "w") as fh:
        fh.write("\n".join(lines))
    truth["cloud"] = cloud
    truth["statics"] = {
        "lens": 35.0, "shift_x": 0.01, "shift_y": -0.02,
        "clip_start": 0.1, "clip_end": 500.0,
    }
    with open(os.path.join(FIXTURES, "track_synthetic.truth.json"), "w") as fh:
        json.dump(truth, fh, indent=1, sort_keys=True)
    print("wrote track_synthetic.py + track_synthetic.truth.json")


if __name__ == "__main__":
    main()
