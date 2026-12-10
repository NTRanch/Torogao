# Lego probe 2 (Blender 5.3, headless, scene never saved):
#  A. Dump Model_Lego's OWN base mesh (the geometry the GN group actually
#     processes) and compare it vertex-by-vertex with Model_Original's.
#  B. Corner nearest (0,0,0) on Model_Lego's mesh + its UV (the value the
#     shipped branch's unwired Sample Nearest would produce if constant).
#  C. ProbeUV: on a duplicate object, a probe GN group copies the
#     instance-domain "UVMap" attribute to a fresh name "ProbeUV" (still
#     on the instance domain) and then realizes instances, so the shipped
#     branch's stored per-instance values become readable per brick,
#     unentangled from the brick mesh's own corner-domain UVMap.
#
# Usage: blender -b -Y -noaudio Lego.1.3.blend --python lego_probe2.py -- OUTDIR

import json
import sys

import bpy

argv = sys.argv[sys.argv.index("--") + 1:]
OUTDIR = argv[0]
report = {}

lego = bpy.data.objects["Model_Lego"]
src = bpy.data.objects["Model_Original"]

# ---------------------------------------------------------------- A. dump
def dump_obj(ob, path):
    me = ob.data
    uv = me.uv_layers.get("UVMap") or (me.uv_layers.active if me.uv_layers else None)
    lines = []
    for v in me.vertices:
        lines.append(f"v {v.co.x:.6f} {v.co.y:.6f} {v.co.z:.6f}")
    vt_lines = []
    loop_vt = {}
    if uv is not None:
        for lp in me.loops:
            u, w = uv.data[lp.index].uv
            vt_lines.append(f"vt {u:.6f} {w:.6f}")
            loop_vt[lp.index] = len(vt_lines)
    lines.extend(vt_lines)
    for p in me.polygons:
        parts = []
        for li in p.loop_indices:
            v_idx = me.loops[li].vertex_index + 1
            parts.append(f"{v_idx}/{loop_vt[li]}" if uv is not None else str(v_idx))
        lines.append("f " + " ".join(parts))
    with open(path, "w") as fh:
        fh.write("\n".join(lines) + "\n")

dump_obj(lego, OUTDIR + "/castle_lego.obj")

lm = lego.data
sm = src.data
same_count = len(lm.vertices) == len(sm.vertices)
max_delta = 0.0
offset = None
if same_count:
    deltas = set()
    for a, b in zip(lm.vertices, sm.vertices):
        d = a.co - b.co
        deltas.add((round(d.x, 4), round(d.y, 4), round(d.z, 4)))
        max_delta = max(max_delta, d.length)
    report["mesh_compare"] = {
        "same_vert_count": True,
        "distinct_offsets": [list(d) for d in sorted(deltas)][:8],
        "distinct_offset_count": len(deltas),
        "max_delta": max_delta,
    }
else:
    report["mesh_compare"] = {"same_vert_count": False}

lv = [v.co for v in lm.vertices]
report["model_lego_bbox"] = {
    "x": [min(c.x for c in lv), max(c.x for c in lv)],
    "y": [min(c.y for c in lv), max(c.y for c in lv)],
    "z": [min(c.z for c in lv), max(c.z for c in lv)],
}

# ---------------------------------------------------------------- B. origin corner
uv_layer = lm.uv_layers.get("UVMap") or lm.uv_layers.active
best_i, best_d = None, None
best_uv = None
for lp in lm.loops:
    p = lm.vertices[lp.vertex_index].co
    d = p.length_squared
    if best_d is None or d < best_d:
        best_d, best_i = d, lp.index
        best_uv = tuple(uv_layer.data[lp.index].uv)
report["corner_nearest_origin_model_lego"] = {
    "loop_index": best_i,
    "pos": [round(v, 6) for v in lm.vertices[lm.loops[best_i].vertex_index].co],
    "uv": [round(v, 6) for v in best_uv],
}

# ------------------------------------------------- instance positions (pairing)
dg = bpy.context.evaluated_depsgraph_get()
instances = []
for inst in dg.object_instances:
    if inst.is_instance:
        m = inst.matrix_world
        instances.append([round(m[0][3], 6), round(m[1][3], 6), round(m[2][3], 6)])
report["instance_total"] = len(instances)

# ---------------------------------------------------------------- C. ProbeUV
grp = bpy.data.node_groups.new("ProbeUV", "GeometryNodeTree")
grp.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
grp.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
n_in = grp.nodes.new("NodeGroupInput")
n_out = grp.nodes.new("NodeGroupOutput")
n_attr = grp.nodes.new("GeometryNodeInputNamedAttribute")
n_attr.data_type = "FLOAT_VECTOR"
n_attr.inputs["Name"].default_value = "UVMap"
n_store = grp.nodes.new("GeometryNodeStoreNamedAttribute")
n_store.data_type = "FLOAT_VECTOR"
n_store.domain = "INSTANCE"
n_store.inputs["Name"].default_value = "ProbeUV"
n_real = grp.nodes.new("GeometryNodeRealizeInstances")
grp.links.new(n_in.outputs[0], n_store.inputs["Geometry"])
grp.links.new(n_attr.outputs["Attribute"], n_store.inputs["Value"])
grp.links.new(n_store.outputs["Geometry"], n_real.inputs[0])
grp.links.new(n_real.outputs[0], n_out.inputs[0])

dup = lego.copy()
dup.data = lego.data
bpy.context.scene.collection.objects.link(dup)
pm = dup.modifiers.new("ProbeUV", "NODES")
pm.node_group = grp
bpy.context.view_layer.update()
dg2 = bpy.context.evaluated_depsgraph_get()
pem = dup.evaluated_get(dg2).data
report["probe2_attributes"] = [
    {"name": a.name, "domain": a.domain, "data_type": a.data_type} for a in pem.attributes
]
puv = pem.attributes.get("ProbeUV")
if puv is not None:
    vals = [tuple(round(c, 6) for c in d.vector) for d in puv.data]
    per_elem = {"POINT": len(bpy.data.objects["LegoBrick"].data.vertices),
                "CORNER": len(bpy.data.objects["LegoBrick"].data.loops)}.get(puv.domain)
    info = {"domain": puv.domain, "count": len(vals),
            "distinct_count": len(set(vals)),
            "distinct_first10": [list(v) for v in sorted(set(vals))[:10]]}
    if per_elem and len(vals) % per_elem == 0:
        nb = len(vals) // per_elem
        per_brick = []
        all_const = True
        for b in range(nb):
            seg = vals[b * per_elem:(b + 1) * per_elem]
            if len(set(seg)) != 1:
                all_const = False
            per_brick.append(seg[0])
        info["bricks"] = nb
        info["per_brick_constant_within_brick"] = all_const
        info["per_brick_distinct_count"] = len(set(per_brick))
        with open(OUTDIR + "/probeuv_pairs.jsonl", "w") as fh:
            for centre, uv in zip(instances, per_brick):
                fh.write(json.dumps({"centre": centre, "uv": list(uv)}) + "\n")
    report["probe_uv"] = info

with open(OUTDIR + "/probe2_report.json", "w") as fh:
    json.dump(report, fh, indent=1, default=str)
print("PROBE2 DONE")
