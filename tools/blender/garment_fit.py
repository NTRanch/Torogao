#!/usr/bin/env python3
"""garment_fit.py — G-W1 clothing foundry HAND surface (design §4).

Builds the identical loft the code surface (torogao-garment-build) builds,
inside Blender, from a garment-draft/1 document + the wearer's body GLB.

Usage (official Blender build):
  blender -b --factory-startup --python garment_fit.py -- \
      --draft garment-draft.json --body lux_rigged.glb \
      --out garment-hand.glb [--adjustments adj.json] \
      [--measure-out measure.json] [--record-out adjustment-record.json]

Loft contract (mirrors the code surface, DESIGN.md §3.5 / §4):
  * one skinned mesh; rings per panel from the draft's points_uv + frame:
        P_gltf = frame.centre + u * pu + v * pv      (glTF Y-up space)
    converted to Blender Z-up as (x, -z, y) so Blender's glTF importer /
    exporter round-trips the body and the garment in one shared space.
  * diagonal convention: ring k vertex i -> ring k+1 vertex i+1
    (triangles (i_k, i_k1, i1_k1) and (i_k, i1_k1, i1_k) per quad).
  * weld: position-keyed on the 1e-4 m grid, deterministic order
    (panels in draft order, rings in draft order, points in ring order).
  * weights: transferred from the body GLB by nearest body-mesh vertex
    (vertex-group weights copied verbatim from that vertex).
  * material slots: the draft panels' `style` ids (e.g. TopT, BottomD),
    one slot per distinct style, in first-appearance order.
  * skeleton: copied from the body GLB — the body file's armature is
    imported with it and the garment is parented/skinned to that same
    armature; the garment carries no skeleton of its own.

Adjustment workflow (garment-adjustment/1, skeleton-plus):
  An adjustments JSON is read BEFORE the loft is built:
    {"format": "garment-adjustment/1",
     "draft_freeze": "<freeze of the garment-draft/1 it applies to>",
     "adjustments": [
        {"panel": "bodice", "ring": 0, "point": 12,
         "delta_uv": [0.001, -0.002], "author": "...", "basis": "..."},
        {"panel": "skirt", "ring": "all", "point": null,
         "delta_uv": [0.0, 0.003], "author": "...", "basis": "..."}]}
  `ring` is a ring index or "all"; `point` is a point index or null
  (whole ring). Offsets are applied in the ring's (u, v) plane, in
  metres. Every run writes an adjustment RECORD (even with no
  adjustments file — an empty list), hash-bound to the draft:
    {"format": "garment-adjustment-record/1",
     "draft_sha256": ..., "draft_freeze_field": ...,
     "adjustments_sha256": ... or null,
     "applied": [ ...the adjustment entries actually applied... ],
     "output_glb": ..., "tool": "tools/blender/garment_fit.py"}
  An unrecorded mesh edit is therefore impossible through this driver:
  the only way to move a ring point is a recorded adjustment entry.

Measurement (the parity law's evidence): before export the driver
measures, on the exact vertex data it exports, per-panel/per-ring
closed-loop perimeters and per-panel clearance against the body mesh
surface (BVH nearest-surface distance: mean / min), and writes them
as JSON (--measure-out). Byte-parity with the code surface is NOT
claimed (design §4); fit-measure agreement inside the §3.9 bars is.
"""
import argparse, hashlib, json, math, sys

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree
from mathutils.kdtree import KDTree

WELD_GRID = 1e-4


def parse_args():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    p = argparse.ArgumentParser()
    p.add_argument("--draft", required=True)
    p.add_argument("--body", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--adjustments")
    p.add_argument("--measure-out")
    p.add_argument("--record-out")
    return p.parse_args(argv)


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def gltf_to_blender(p):
    return (p[0], -p[2], p[1])


def main():
    args = parse_args()
    draft_sha = sha256_file(args.draft)
    with open(args.draft) as f:
        draft = json.load(f)
    if draft.get("format") != "garment-draft/1":
        raise SystemExit("refusing: input is not garment-draft/1")

    # ---- adjustments (garment-adjustment/1) -------------------------
    applied = []
    adj_sha = None
    offsets = {}  # (panel, ring_idx, point_idx) -> [du, dv]
    if args.adjustments:
        adj_sha = sha256_file(args.adjustments)
        with open(args.adjustments) as f:
            adj_doc = json.load(f)
        if adj_doc.get("format") != "garment-adjustment/1":
            raise SystemExit("refusing: adjustments are not garment-adjustment/1")
        for entry in adj_doc.get("adjustments", []):
            panel = entry["panel"]
            rings = entry["ring"]
            pt = entry.get("point")
            du, dv = entry["delta_uv"]
            panel_names = [p["name"] for p in draft["panels"]]
            if panel not in panel_names:
                raise SystemExit(f"refusing: adjustment names unknown panel {panel!r}")
            ring_ids = range(len(draft["panels"][panel_names.index(panel)]["rings"])) \
                if rings == "all" else [int(rings)]
            for r in ring_ids:
                npts = len(draft["panels"][panel_names.index(panel)]["rings"][r]["points_uv"])
                point_ids = range(npts) if pt is None else [int(pt)]
                for q in point_ids:
                    key = (panel, r, q)
                    old = offsets.get(key, [0.0, 0.0])
                    offsets[key] = [old[0] + du, old[1] + dv]
            applied.append(entry)

    # ---- import body (skeleton + weight/clearance source) -----------
    bpy.ops.wm.read_factory_settings(use_empty=True)
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=args.body)
    imported = [o for o in bpy.data.objects if o not in before]
    armature = next((o for o in imported if o.type == "ARMATURE"), None)
    if armature is None:
        raise SystemExit("refusing: body GLB carries no armature")
    meshes = [o for o in imported if o.type == "MESH"]
    body = next((o for o in meshes if "body" in o.name.lower()),
                max(meshes, key=lambda o: len(o.data.vertices)))
    body_verts = [body.matrix_world @ v.co for v in body.data.vertices]
    kd = KDTree(len(body_verts))
    for i, co in enumerate(body_verts):
        kd.insert(co, i)
    kd.balance()
    # per-body-vertex weights: {group_index: weight}
    group_names = [g.name for g in body.vertex_groups]
    body_weights = []
    for v in body.data.vertices:
        body_weights.append({g.group: g.weight for g in v.groups if g.weight > 0.0})
    dg = bpy.context.evaluated_depsgraph_get()
    bvh = BVHTree.FromObject(body, dg)

    # ---- build the loft ----------------------------------------------
    verts = []            # Blender-space Vector list (welded)
    weld = {}             # grid key -> vertex index
    vert_panel = []       # vertex index -> panel name (first owner)
    ring_index = {}       # (panel, ring) -> [vertex indices in ring order]
    faces = []            # (a, b, c, material_index)
    styles = []
    for p in draft["panels"]:
        if p["style"] not in styles:
            styles.append(p["style"])

    def weld_vertex(co, panel):
        key = tuple(round(c / WELD_GRID) for c in co)
        idx = weld.get(key)
        if idx is None:
            idx = len(verts)
            weld[key] = idx
            verts.append(Vector(co))
            vert_panel.append(panel)
        return idx

    for panel in draft["panels"]:
        mat_idx = styles.index(panel["style"])
        prev = None
        for ri, ring in enumerate(panel["rings"]):
            fr = ring["frame"]
            c, u, v = fr["centre"], fr["u"], fr["v"]
            idxs = []
            for qi, (pu, pv) in enumerate(ring["points_uv"]):
                off = offsets.get((panel["name"], ri, qi))
                if off:
                    pu, pv = pu + off[0], pv + off[1]
                g = [c[k] + u[k] * pu + v[k] * pv for k in range(3)]
                idxs.append(weld_vertex(gltf_to_blender(g), panel["name"]))
            ring_index[(panel["name"], ri)] = idxs
            if prev is not None:
                n = len(idxs)
                for i in range(n):
                    j = (i + 1) % n
                    a, b = prev[i], idxs[i]
                    cc, dd = idxs[j], prev[j]
                    # diagonal: ring k vertex i -> ring k+1 vertex j=i+1
                    faces.append((a, b, cc, mat_idx))
                    faces.append((a, cc, dd, mat_idx))
            prev = idxs

    mesh = bpy.data.meshes.new(draft.get("id", "garment"))
    mesh.from_pydata([tuple(v) for v in verts], [], [(a, b, c) for a, b, c, _ in faces])
    mesh.update()
    for style in styles:
        m = bpy.data.materials.get(style) or bpy.data.materials.new(style)
        m.use_nodes = True
        mesh.materials.append(m)
    for poly, (_, _, _, mi) in zip(mesh.polygons, faces):
        poly.material_index = mi
    obj = bpy.data.objects.new(mesh.name, mesh)
    bpy.context.collection.objects.link(obj)

    # ---- weight transfer (nearest body vertex) -----------------------
    for name in group_names:
        obj.vertex_groups.new(name=name)
    for vi, co in enumerate(verts):
        _, bi, _ = kd.find(co)
        for gi, w in body_weights[bi].items():
            obj.vertex_groups[gi].add([vi], w, "REPLACE")
    mod = obj.modifiers.new("Armature", "ARMATURE")
    mod.object = armature
    obj.parent = armature

    # ---- measure (parity evidence, on the exported vertex data) -----
    measure = {"format": "garment-hand-measure/1", "draft_sha256": draft_sha,
               "panels": []}
    for panel in draft["panels"]:
        rings_out = []
        for ri, ring in enumerate(panel["rings"]):
            idxs = ring_index[(panel["name"], ri)]
            per = 0.0
            for i in range(len(idxs)):
                per += (verts[idxs[(i + 1) % len(idxs)]] - verts[idxs[i]]).length
            rings_out.append({"ring": ri, "z_m": ring.get("z_m"),
                              "perimeter_m": per,
                              "draft_final_perimeter_m": ring.get("final_perimeter_m"),
                              "abs_diff_m": abs(per - ring.get("final_perimeter_m", per))})
        pverts = [i for i, pn in enumerate(vert_panel) if pn == panel["name"]]
        dists = []
        for i in pverts:
            loc, *_ = bvh.find_nearest(verts[i])
            if loc is not None:
                dists.append((verts[i] - loc).length)
        measure["panels"].append({
            "name": panel["name"], "style": panel["style"], "rings": rings_out,
            "clearance": {"vertices": len(dists),
                          "mean_m": (sum(dists) / len(dists)) if dists else None,
                          "min_m": min(dists) if dists else None}})
    measure["census"] = {"vertices": len(verts), "triangles": len(faces),
                         "materials": styles,
                         "joints": len(armature.data.bones)}
    if args.measure_out:
        with open(args.measure_out, "w") as f:
            json.dump(measure, f, indent=1, sort_keys=True)

    # ---- adjustment record (hash-bound to the draft) ------------------
    record = {"format": "garment-adjustment-record/1",
              "draft_sha256": draft_sha,
              "draft_inputs_freeze": draft.get("inputs", {}),
              "adjustments_sha256": adj_sha,
              "applied": applied,
              "output_glb": args.out,
              "tool": "tools/blender/garment_fit.py"}
    rec_path = args.record_out or (args.out + ".adjustment-record.json")
    with open(rec_path, "w") as f:
        json.dump(record, f, indent=1, sort_keys=True)

    # ---- export (garment + its skeleton only) -------------------------
    for o in imported:
        if o.type == "MESH":
            bpy.data.objects.remove(o, do_unlink=True)
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    armature.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(filepath=args.out, export_format="GLB",
                              use_selection=True, export_skins=True,
                              export_yup=True)
    print("GARMENT_FIT_OK", json.dumps(measure["census"]))


if __name__ == "__main__":
    main()
