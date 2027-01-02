# Lego consumer builder (Blender 5.3, headless).
#
# Builds the estate GN consumer group "BrickGrid" — the by-hand
# surface of the lego crate. The group consumes the crate's
# placement list (data route): a points carrier holds one vertex
# per placement with the placement's colour UV as a point attribute;
# the group instances the brick on those points, carries the UV
# across instancing with Capture Attribute, stores it on the
# instance domain (the same shape the source group's unrealized
# branch uses), and sets the material, which reads the per-instance
# UV — so each brick renders in its sampled flat colour.
#
# The group's hand controls mirror the source group's: brick object
# (Object Info node inside the group), Scale (= the conversion
# resolution), Rotation. The crate remains the source of the
# placements themselves; this group is presentation.
#
# Verification (measured, written to the report): evaluated instance
# count and positions against the placement file; per-instance UVs
# read back through a realize probe against the placement file.
#
# The texture is a procedural checker generated here (original
# work); no seller asset is used anywhere in this consumer.
#
# Usage:
#   blender -b --disable-autoexec -noaudio --python build_consumer.py -- \
#       placements.txt fixture.obj brick.obj out.blend report.json texture.png

import json
import sys

import bpy

argv = sys.argv[sys.argv.index("--") + 1:]
PLACEMENTS_PATH, FIXTURE_PATH, BRICK_PATH, BLEND_OUT, REPORT_OUT, TEXTURE_OUT = argv[:6]

TOL_POS = 1e-4
TOL_UV = 1e-6

# ------------------------------------------------------------ placements
placements = []
resolution = 0.2
with open(PLACEMENTS_PATH) as fh:
    for line in fh:
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "resolution":
            resolution = float(fields[1])
        elif len(fields) == 8 and fields[0].lstrip("-").isdigit():
            placements.append(
                {
                    "cell": [int(fields[0]), int(fields[1]), int(fields[2])],
                    "pos": [float(fields[3]), float(fields[4]), float(fields[5])],
                    "uv": [float(fields[6]), float(fields[7])],
                }
            )
assert placements, "no placements parsed"

# ------------------------------------------------------------ scene setup
bpy.ops.wm.read_factory_settings(use_empty=True)


def import_obj(path, name):
    before = set(bpy.data.objects)
    bpy.ops.wm.obj_import(filepath=path)
    new = [o for o in bpy.data.objects if o not in before]
    assert len(new) == 1, f"expected one object from {path}, got {len(new)}"
    new[0].name = name
    return new[0]


fixture = import_obj(FIXTURE_PATH, "SourceMesh")
brick = import_obj(BRICK_PATH, "Brick")

# Points carrier: one vertex per placement, UVMap point attribute.
carrier_mesh = bpy.data.meshes.new("PlacementsMesh")
carrier_mesh.from_pydata([p["pos"] for p in placements], [], [])
carrier_mesh.update()
attr = carrier_mesh.attributes.new("UVMap", "FLOAT_VECTOR", "POINT")
for i, p in enumerate(placements):
    attr.data[i].vector = (p["uv"][0], p["uv"][1], 0.0)
carrier = bpy.data.objects.new("Placements", carrier_mesh)
bpy.context.scene.collection.objects.link(carrier)

# ------------------------------------------------------------ texture
SIZE = 256
img = bpy.data.images.new("BrickChecker", SIZE, SIZE)
pixels = [0.0] * (SIZE * SIZE * 4)
for y in range(SIZE):
    for x in range(SIZE):
        cell = ((x // 32) + (y // 32)) % 2
        base = (0.92, 0.92, 0.90) if cell else (0.25, 0.25, 0.30)
        u, v = x / SIZE, y / SIZE
        tint = (
            0.85 + 0.30 * u if u < 0.5 else 1.15 - 0.30 * u,
            0.85 + 0.30 * v if v < 0.5 else 1.15 - 0.30 * v,
            1.0,
        )
        idx = (y * SIZE + x) * 4
        pixels[idx : idx + 4] = [
            min(1.0, base[0] * tint[0]),
            min(1.0, base[1] * tint[1]),
            base[2],
            1.0,
        ]
img.pixels = pixels
img.filepath_raw = TEXTURE_OUT
img.save()
img.pack()

# ------------------------------------------------------------ material
mat = bpy.data.materials.new("BrickGridMat")
mat.use_nodes = True
nt = mat.node_tree
n_attr = nt.nodes.new("ShaderNodeAttribute")
n_attr.attribute_name = "UVMap"
n_tex = nt.nodes.new("ShaderNodeTexImage")
n_tex.image = img
n_bsdf = nt.nodes["Principled BSDF"]
n_out = nt.nodes["Material Output"]
nt.links.new(n_attr.outputs["Color"], n_tex.inputs["Vector"])
nt.links.new(n_tex.outputs["Color"], n_bsdf.inputs["Base Color"])
n_bsdf.inputs["Roughness"].default_value = 0.8211

# ------------------------------------------------------------ GN group
grp = bpy.data.node_groups.new("BrickGrid", "GeometryNodeTree")
grp.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
grp.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
sock_scale = grp.interface.new_socket("Scale", in_out="INPUT", socket_type="NodeSocketFloat")
sock_scale.default_value = resolution
sock_rot = grp.interface.new_socket("Rotation", in_out="INPUT", socket_type="NodeSocketVector")
sock_rot.default_value = (0.0, 0.0, 0.0)

n_in = grp.nodes.new("NodeGroupInput")
n_out = grp.nodes.new("NodeGroupOutput")
n_named = grp.nodes.new("GeometryNodeInputNamedAttribute")
n_named.data_type = "FLOAT_VECTOR"
n_named.inputs["Name"].default_value = "UVMap"
n_capture = grp.nodes.new("GeometryNodeCaptureAttribute")
# Blender 5.3 capture items: socket type 'VECTOR' carries a
# FLOAT_VECTOR field; the item's name becomes the socket name.
n_capture.capture_items.new("VECTOR", "UVVal")
n_capture.domain = "POINT"
n_objinfo = grp.nodes.new("GeometryNodeObjectInfo")
n_objinfo.inputs["Object"].default_value = brick
n_inst = grp.nodes.new("GeometryNodeInstanceOnPoints")
n_store = grp.nodes.new("GeometryNodeStoreNamedAttribute")
n_store.data_type = "FLOAT_VECTOR"
n_store.domain = "INSTANCE"
n_store.inputs["Name"].default_value = "UVMap"
n_setmat = grp.nodes.new("GeometryNodeSetMaterial")
n_setmat.inputs["Material"].default_value = mat

grp.links.new(n_in.outputs["Geometry"], n_capture.inputs["Geometry"])
grp.links.new(n_named.outputs["Attribute"], n_capture.inputs["UVVal"])
grp.links.new(n_capture.outputs["Geometry"], n_inst.inputs["Points"])
grp.links.new(n_objinfo.outputs["Geometry"], n_inst.inputs["Instance"])
grp.links.new(n_in.outputs["Scale"], n_inst.inputs["Scale"])
grp.links.new(n_in.outputs["Rotation"], n_inst.inputs["Rotation"])
grp.links.new(n_inst.outputs["Instances"], n_store.inputs["Geometry"])
grp.links.new(n_capture.outputs["UVVal"], n_store.inputs["Value"])
grp.links.new(n_store.outputs["Geometry"], n_setmat.inputs["Geometry"])
grp.links.new(n_setmat.outputs["Geometry"], n_out.inputs["Geometry"])

mod = carrier.modifiers.new("BrickGrid", "NODES")
mod.node_group = grp

# ------------------------------------------------------------ evaluation
bpy.context.view_layer.update()
dg = bpy.context.evaluated_depsgraph_get()
eval_positions = []
for inst in dg.object_instances:
    if inst.is_instance:
        m = inst.matrix_world
        eval_positions.append((m[0][3], m[1][3], m[2][3]))
report = {"placements": len(placements), "instances": len(eval_positions)}

want = sorted(tuple(p["pos"]) for p in placements)
got = sorted(eval_positions)
max_err = 0.0
if len(want) == len(got):
    for a, b in zip(want, got):
        max_err = max(max_err, max(abs(a[i] - b[i]) for i in range(3)))
report["max_position_error"] = max_err
report["positions_match"] = len(want) == len(got) and max_err <= TOL_POS

# ------------------------------------------------------------ UV probe
probe_grp = bpy.data.node_groups.new("ProbeUV", "GeometryNodeTree")
probe_grp.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
probe_grp.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
p_in = probe_grp.nodes.new("NodeGroupInput")
p_out = probe_grp.nodes.new("NodeGroupOutput")
p_named = probe_grp.nodes.new("GeometryNodeInputNamedAttribute")
p_named.data_type = "FLOAT_VECTOR"
p_named.inputs["Name"].default_value = "UVMap"
p_store = probe_grp.nodes.new("GeometryNodeStoreNamedAttribute")
p_store.data_type = "FLOAT_VECTOR"
p_store.domain = "INSTANCE"
p_store.inputs["Name"].default_value = "ProbeUV"
p_real = probe_grp.nodes.new("GeometryNodeRealizeInstances")
probe_grp.links.new(p_in.outputs[0], p_store.inputs["Geometry"])
probe_grp.links.new(p_named.outputs["Attribute"], p_store.inputs["Value"])
probe_grp.links.new(p_store.outputs["Geometry"], p_real.inputs[0])
probe_grp.links.new(p_real.outputs[0], p_out.inputs[0])

dup = carrier.copy()
dup.data = carrier.data
bpy.context.scene.collection.objects.link(dup)
pm = dup.modifiers.new("ProbeUV", "NODES")
pm.node_group = probe_grp
bpy.context.view_layer.update()
dg2 = bpy.context.evaluated_depsgraph_get()
pem = dup.evaluated_get(dg2).data
puv = pem.attributes.get("ProbeUV")
brick_verts = len(brick.data.vertices)
uv_compared = 0
uv_mismatches = 0
pairing_ok = True
if puv is not None and puv.domain == "POINT":
    vals = [tuple(d.vector) for d in puv.data]
    nb = len(vals) // brick_verts
    report["probe_bricks"] = nb
    # Pairing check + UV comparison, both in instance order.
    order = []
    for inst in dg.object_instances:
        if inst.is_instance:
            m = inst.matrix_world
            order.append((m[0][3], m[1][3], m[2][3]))
    for b in range(min(nb, len(order))):
        seg = vals[b * brick_verts : (b + 1) * brick_verts]
        if len({(round(v[0], 6), round(v[1], 6)) for v in seg}) != 1:
            pairing_ok = False
        # brick centroid must sit near the placement position
        cx = sum(pem.vertices[b * brick_verts + i].co.x for i in range(brick_verts)) / brick_verts
        cy = sum(pem.vertices[b * brick_verts + i].co.y for i in range(brick_verts)) / brick_verts
        cz = sum(pem.vertices[b * brick_verts + i].co.z for i in range(brick_verts)) / brick_verts
        want_pos = order[b]
        if max(abs(cx - want_pos[0]), abs(cy - want_pos[1]), abs(cz - want_pos[2])) > 0.35:
            pairing_ok = False
        uv_compared += 1
        if max(abs(seg[0][0] - placements[b]["uv"][0]), abs(seg[0][1] - placements[b]["uv"][1])) > TOL_UV:
            uv_mismatches += 1
report["uv_pairing_ok"] = pairing_ok
report["uv_compared"] = uv_compared
report["uv_mismatches"] = uv_mismatches
report["material_on_carrier_output"] = [
    m.name if m else None for m in dup.evaluated_get(dg2).data.materials
]

bpy.ops.wm.save_as_mainfile(filepath=BLEND_OUT)
with open(REPORT_OUT, "w") as fh:
    json.dump(report, fh, indent=1)
print("CONSUMER DONE", json.dumps(report))
