# Lego converter — parity measurement script (Blender 5.3, headless).
#
# Measures the SHIPPED scene of Lego.1.3.blend without ever saving:
#   1. modifier stored inputs + object world matrices (census cross-check)
#   2. castle mesh (Model_Original) -> OBJ with per-corner UVs (parity fixture)
#   3. brick mesh (LegoBrick) -> OBJ + dimension stats (stud radius etc.)
#   4. as-shipped evaluation: instance count, per-layer counts, positions
#   5. as-shipped colour branch: per-instance UVMap values (the census's
#      open question — constant or not), read from the evaluated mesh's
#      INSTANCER-domain attribute, cross-checked via a realize probe
#   6. hypothesis value: UV of the source corner nearest (0,0,0)
#   7. realized branch (Realize Instances flipped in memory only):
#      per-brick (centre, uv) pairs for the intended-rule parity check
#
# Usage:
#   blender -b -Y -noaudio Lego.1.3.blend --python lego_measure.py -- OUTDIR
#
# (-Y blocks scripts stored in the .blend; this command-line script is
# explicit invocation and still runs. The scene is never saved.)

import json
import math
import sys

import bpy
from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
OUTDIR = argv[0]

report = {}

# ------------------------------------------------------------------ scene
lego = bpy.data.objects["Model_Lego"]
src = bpy.data.objects["Model_Original"]
brick_obj = bpy.data.objects["LegoBrick"]

report["matrix_world"] = {
    name: [round(v, 6) for row in ob.matrix_world for v in row]
    for name, ob in (("Model_Lego", lego), ("Model_Original", src), ("LegoBrick", brick_obj))
}

mod = None
for m in lego.modifiers:
    if m.type == "NODES":
        mod = m
# Blender 5.3's NodesModifier exposes no scriptable read of stored input
# values (no IDProperties, no RNA props); the census read them via the
# properties API. Here the operative values are verified behaviourally:
# resolution from the measured instance pitch, Realize=False from the
# instanced (unrealized) evaluated output. Interface defaults are dumped
# for reference.
defaults = {}
for item in mod.node_group.interface.items_tree:
    if getattr(item, "item_type", None) == "SOCKET" and item.in_out == "INPUT":
        dv = getattr(item, "default_value", None)
        if hasattr(dv, "name"):
            dv = dv.name
        elif hasattr(dv, "__len__") and not isinstance(dv, str):
            dv = list(dv)
        defaults[f"{item.identifier} ({item.name})"] = dv
report["interface_defaults"] = defaults

# ------------------------------------------------------------------ dumps
def dump_obj(ob, path):
    me = ob.data
    uv = me.uv_layers.get("UVMap") or (me.uv_layers.active if me.uv_layers else None)
    lines = []
    for v in me.vertices:
        lines.append(f"v {v.co.x:.6f} {v.co.y:.6f} {v.co.z:.6f}")
    loop_uv = {}
    if uv is not None:
        for i, lp in enumerate(me.loops):
            u, w = uv.data[lp.index].uv
            loop_uv[lp.index] = len(lines) - len(me.vertices) + i + 1  # vt index (1-based, after v block offset handled below)
    # simpler: emit vt lines in loop order, remember index per loop
    vt_lines = []
    loop_vt = {}
    if uv is not None:
        for lp in me.loops:
            u, w = uv.data[lp.index].uv
            vt_lines.append(f"vt {u:.6f} {w:.6f}")
            loop_vt[lp.index] = len(vt_lines)  # 1-based vt index
    lines.extend(vt_lines)
    for p in me.polygons:
        parts = []
        for li in p.loop_indices:
            v_idx = me.loops[li].vertex_index + 1
            if uv is not None:
                parts.append(f"{v_idx}/{loop_vt[li]}")
            else:
                parts.append(str(v_idx))
        lines.append("f " + " ".join(parts))
    with open(path, "w") as fh:
        fh.write("\n".join(lines) + "\n")
    return {"verts": len(me.vertices), "polys": len(me.polygons), "loops": len(me.loops)}


report["castle_obj"] = dump_obj(src, OUTDIR + "/castle.obj")
report["brick_obj"] = dump_obj(brick_obj, OUTDIR + "/brick.obj")

# brick dimension stats (local coords, r=1 cell units)
bv = [v.co for v in brick_obj.data.vertices]
xs = [c.x for c in bv]; ys = [c.y for c in bv]; zs = [c.z for c in bv]
cx, cy = (min(xs) + max(xs)) / 2.0, (min(ys) + max(ys)) / 2.0
z_levels = sorted(set(round(c.z, 4) for c in bv))
# body top: the highest z level that still spans the full footprint
# (verts near footprint corners); stud = verts above it.
corner_r = math.hypot(max(xs) - cx, max(ys) - cy)
body_top = None
for z in reversed(z_levels):
    ring = [c for c in bv if abs(c.z - z) < 1e-4]
    if any(math.hypot(c.x - cx, c.y - cy) > corner_r - 0.05 for c in ring):
        body_top = z
        break
stud = [c for c in bv if body_top is not None and c.z > body_top + 1e-4]
stud_r = max((math.hypot(c.x - cx, c.y - cy) for c in stud), default=None)
stud_cx = sum(c.x for c in stud) / len(stud) if stud else None
stud_cy = sum(c.y for c in stud) / len(stud) if stud else None
report["brick_dims"] = {
    "bbox_min": [round(min(xs), 4), round(min(ys), 4), round(min(zs), 4)],
    "bbox_max": [round(max(xs), 4), round(max(ys), 4), round(max(zs), 4)],
    "centre_xy": [round(cx, 4), round(cy, 4)],
    "body_top_z": body_top,
    "stud_vert_count": len(stud),
    "stud_radius_about_bbox_centre": round(stud_r, 4) if stud_r else None,
    "stud_centroid_xy": [round(stud_cx, 4), round(stud_cy, 4)] if stud else None,
    "z_levels": z_levels,
}

# ------------------------------------------------------- source corners
src_mesh = src.data
uv_layer = src_mesh.uv_layers.get("UVMap") or src_mesh.uv_layers.active
corners = []  # (pos, uv) per loop
for lp in src_mesh.loops:
    p = src_mesh.vertices[lp.vertex_index].co
    u, w = uv_layer.data[lp.index].uv
    corners.append((p, (u, w)))
best = min(range(len(corners)), key=lambda i: corners[i][0].length_squared)
report["corner_nearest_origin"] = {
    "loop_index": best,
    "pos": [round(v, 6) for v in corners[best][0]],
    "uv": [round(v, 6) for v in corners[best][1]],
}

# ------------------------------------------------- as-shipped evaluation
dg = bpy.context.evaluated_depsgraph_get()
instances = []
other_instances = {}
for inst in dg.object_instances:
    key = (inst.object.name if inst.object else "?", bool(inst.is_instance))
    if inst.is_instance:
        m = inst.matrix_world
        instances.append([m[0][3], m[1][3], m[2][3]])
    else:
        other_instances[key[0]] = other_instances.get(key[0], 0) + 1
report["instance_total"] = len(instances)
report["non_instance_objects"] = other_instances

PITCH = (0.2, 0.2, 0.242)
layers = {}
anchor_err = 0.0
for x, y, z in instances:
    k = round(z / PITCH[2])
    layers[k] = layers.get(k, 0) + 1
    anchor_err = max(
        anchor_err,
        abs(x / PITCH[0] - round(x / PITCH[0])),
        abs(y / PITCH[1] - round(y / PITCH[1])),
        abs(z / PITCH[2] - round(z / PITCH[2])),
    )
report["layers"] = {str(k): layers[k] for k in sorted(layers)}
report["anchor_max_frac_err"] = anchor_err

with open(OUTDIR + "/instance_positions.json", "w") as fh:
    json.dump([[round(v, 6) for v in p] for p in instances], fh)

# ------------------------------------- shipped-branch UVs (direct read)
eval_lego = lego.evaluated_get(dg)
em = eval_lego.data
report["eval_mesh_attributes"] = [
    {"name": a.name, "domain": a.domain, "data_type": a.data_type}
    for a in em.attributes
]
shipped_uvs = None
uv_attr = em.attributes.get("UVMap")
if uv_attr is not None and uv_attr.domain == "INSTANCER":
    vals = []
    for d in uv_attr.data:
        vals.append(tuple(round(c, 6) for c in d.vector))
    distinct = sorted(set(vals))
    shipped_uvs = vals
    report["shipped_uv"] = {
        "source": "instancer attribute",
        "count": len(vals),
        "distinct_count": len(distinct),
        "distinct_first10": [list(v) for v in distinct[:10]],
    }

# ------------------------------- shipped-branch UVs (realize-probe check)
# A second GN modifier holding only Realize Instances, added to a
# duplicate object in this in-memory scene; the holding file is never
# saved, so the shipped scene on disk is untouched.
probe_group = bpy.data.node_groups.new("ProbeRealize", "GeometryNodeTree")
probe_group.interface.new_socket("Geometry", in_out="INPUT", socket_type="NodeSocketGeometry")
probe_group.interface.new_socket("Geometry", in_out="OUTPUT", socket_type="NodeSocketGeometry")
n_in = probe_group.nodes.new("NodeGroupInput")
n_out = probe_group.nodes.new("NodeGroupOutput")
n_real = probe_group.nodes.new("GeometryNodeRealizeInstances")
probe_group.links.new(n_in.outputs[0], n_real.inputs[0])
probe_group.links.new(n_real.outputs[0], n_out.inputs[0])

dup = lego.copy()
dup.data = lego.data
bpy.context.scene.collection.objects.link(dup)
pmod = dup.modifiers.new("ProbeRealize", "NODES")
pmod.node_group = probe_group
bpy.context.view_layer.objects.active = dup
bpy.context.view_layer.update()
dg2 = bpy.context.evaluated_depsgraph_get()
pem = dup.evaluated_get(dg2).data
report["probe_mesh"] = {
    "verts": len(pem.vertices),
    "polys": len(pem.polygons),
    "loops": len(pem.loops),
    "attributes": [
        {"name": a.name, "domain": a.domain, "data_type": a.data_type}
        for a in pem.attributes
    ],
}
puv = pem.attributes.get("UVMap")
if puv is not None:
    vals = []
    if puv.data_type == "FLOAT_VECTOR":
        for d in puv.data:
            vals.append(tuple(round(c, 6) for c in d.vector))
    elif puv.data_type == "FLOAT2":
        for d in puv.data:
            vals.append(tuple(round(c, 6) for c in d.vector))
    distinct = sorted(set(vals))
    report["probe_uv"] = {
        "domain": puv.domain,
        "data_type": puv.data_type,
        "count": len(vals),
        "distinct_count": len(distinct),
        "distinct_first10": [list(v) for v in distinct[:10]],
    }
    # per-brick grouping if corner-domain: brick loop count divides total
    brick_loops = len(brick_obj.data.loops)
    if puv.domain == "CORNER" and len(vals) % brick_loops == 0 and len(instances) > 0:
        nb = len(vals) // brick_loops
        per_brick = []
        all_const = True
        for b in range(nb):
            seg = vals[b * brick_loops:(b + 1) * brick_loops]
            if len(set(seg)) != 1:
                all_const = False
            per_brick.append(seg[0])
        pb_distinct = sorted(set(per_brick))
        report["probe_uv"]["bricks"] = nb
        report["probe_uv"]["per_brick_constant_within_brick"] = all_const
        report["probe_uv"]["per_brick_distinct_count"] = len(pb_distinct)
        report["probe_uv"]["per_brick_distinct_first10"] = [list(v) for v in pb_distinct[:10]]
        with open(OUTDIR + "/shipped_brick_uvs.json", "w") as fh:
            json.dump([list(v) for v in per_brick], fh)

# ------------------------------------------------------ realized branch
# Force the realized branch without the (unscriptable) modifier input:
# duplicate the group in memory, find the link carrying the Group Input's
# "Realize Instances" output into the geometry switch, cut it, and pin
# the switch input to True. A duplicate object carries a modifier using
# the edited copy. The scene on disk is never saved.
group2 = mod.node_group.copy()
cut = 0
for link in list(group2.links):
    if link.from_node.type == "GROUP_INPUT" and link.from_socket.name == "Realize Instances":
        link.to_socket.default_value = True
        group2.links.remove(link)
        cut += 1
report["realized_branch_switch_links_cut"] = cut
lego_r = lego.copy()
bpy.context.scene.collection.objects.link(lego_r)
for m in lego_r.modifiers:
    if m.type == "NODES":
        m.node_group = group2
bpy.context.view_layer.update()
dg3 = bpy.context.evaluated_depsgraph_get()
rem = lego_r.evaluated_get(dg3).data
report["realized_mesh"] = {
    "verts": len(rem.vertices),
    "polys": len(rem.polygons),
    "loops": len(rem.loops),
}
ruv = rem.attributes.get("UVMap")
brick_loops = len(brick_obj.data.loops)
if ruv is not None and ruv.domain == "CORNER" and len(instances) > 0:
    vals = []
    for d in ruv.data:
        vals.append(tuple(round(c, 6) for c in d.vector))
    nb = len(vals) // brick_loops
    pairs = []
    all_const = True
    for b in range(nb):
        seg = vals[b * brick_loops:(b + 1) * brick_loops]
        if len(set(seg)) != 1:
            all_const = False
        pairs.append(seg[0])
    report["realized_uv"] = {
        "bricks": nb,
        "per_brick_constant_within_brick": all_const,
        "distinct_count": len(set(pairs)),
    }
    with open(OUTDIR + "/realized_pairs.jsonl", "w") as fh:
        for centre, uv in zip(instances, pairs):
            fh.write(json.dumps({"centre": [round(v, 6) for v in centre], "uv": list(uv)}) + "\n")

with open(OUTDIR + "/measure_report.json", "w") as fh:
    json.dump(report, fh, indent=1, default=str)

print("MEASURE DONE")
