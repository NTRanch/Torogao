# bake_creator.py -- E1 bake productisation (DESIGN section 2).
#
# Run with the OFFICIAL Blender build, headless:
#   blender --background --factory-startup --python bake_creator.py -- \
#     <chassis.blend> <rung4b-census.json> <record.json> \
#     <retopo_routes.json> <out.glb> <out.blend> <sidecar.json>
#
# What it does, in order:
#   1. Builds the pb->cm->key mapping from
#      parametric_verify_rung6.py's table, with the four
#      census-derived defaults read from the rung-4b census
#      (the prototype's bake_sample table was pre-4B framing
#      and is NOT used -- DESIGN's named miss #2).
#   2. Bakes the record's body into the chassis Basis
#      (Body_ keys composed and removed; Fac_/Cor_ keys
#      preserved), height as a uniform world scale.
#   3. Lands the record's colours through the template's
#      material channel assignment (R6-CHANNEL-ASSIGNMENT:
#      material IDs / channel materials), NOT name-matching
#      a Principled socket (the prototype's named miss #1:
#      the chassis's channel materials are toon graphs whose
#      flat colour enters through an RGB node feeding the
#      channel's Mix -- that node is set per channel, and
#      the assignment is read back and recorded).
#   4. Runs a pose probe (three joints posed, mesh
#      displacement measured, pose restored) -- the bake's
#      A10.1-class wiring at GLB level; the full battery
#      remains the canonical-base programme's instrument.
#   5. Exports GLB + saves the .blend (the channel colours
#      live in the .blend's toon graphs; the GLB carries
#      geometry/morphs/skin plus a creator_channels extras
#      table injected post-export), and records the per-part
#      retopo routes (Owner ruling 2026-11-28 06:48, Tripo
#      A2) in the sidecar provenance.
#
# Output class: CONSTRUCTION. The gated class additionally
# requires the record's Step 0 identity lock and the full
# A10 battery on the artefact (DESIGN section 2/3); the
# sidecar names which gates ran. VRM conversion is a typed
# gap in v1 (no VRM addon in the official build): the
# sidecar names it; nothing pretends otherwise.
import bpy
import hashlib
import json
import struct
import sys
from mathutils import Vector


def build_params(census):
    """parametric_verify_rung6.py's PARAMS, verbatim in
    structure, defaults from the rung-4b census."""
    d = census["defaults_rung4b"]
    w0 = d["waist_width_m"] * 100.0
    hw0 = d["hips_block2_width_m"] * 100.0
    uw0 = d["underbust_width_m"] * 100.0
    p0 = d["thigh_ring0_perimeter_m"] * 100.0
    return {
        "hips_width": ("Body_HipsWidth", 30.0, hw0, 40.0),
        "waist_width": ("Body_WaistWidth", 17.0, w0, 26.0),
        "glutes_size": ("Body_GlutesSize", -1.5, 0.0, 3.0),
        "glutes_projection": ("Body_GlutesProjection", -1.0, 0.0, 3.5),
        "thigh_girth": ("Body_ThighGirth", p0 - 6.14, p0, p0 + 10.86),
        "bust_size": ("Body_BustSize", -3.0, 0.0, 4.5),
        "bust_sag": ("Body_BustSag", -3.0, 0.0, 1.5),
        "bust_spread": ("Body_BustSpread", -2.0, 0.0, 2.5),
        "underbust": ("Body_Underbust", uw0 - 2.0, uw0, uw0 + 2.0),
        "belly": ("Body_Belly", -1.5, 0.0, 3.5),
        "mons": ("Body_Mons", -0.5, 0.0, 1.5),
        "nipple_diameter": ("Body_NippleDiameter", 0.6, 1.0, 1.6),
        "nipple_projection": ("Body_NippleProjection", 0.2, 0.5, 1.2),
        "areola_diameter": ("Body_AreolaDiameter", 2.0, 3.2, 5.0),
    }


def key_values(body_pb, params):
    vals = {}
    for name, (key, mn, df, mx) in params.items():
        cm = mn + body_pb[name] * (mx - mn)
        vals[key] = (cm - df) / (mx - df)
    vals["Body_BustFirmness"] = (body_pb["bust_firmness"] - 0.5) / 0.5
    return vals


def srgb_to_linear(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def hex_linear(hexc):
    h = hexc.lstrip("#")
    return tuple(srgb_to_linear(int(h[i:i + 2], 16) / 255.0) for i in (0, 2, 4))


# Channel assignment (R6-CHANNEL-ASSIGNMENT.md): material
# ID classes and the channel materials that carry them on
# this chassis. The bake colours a channel by setting the
# flat-colour RGB node in the channel material's graph --
# the input the toon graph mixes its painted atlas
# against -- identified by channel, never by guessing a
# Principled socket.
CHANNELS = [
    # (channel, record colour source, material names)
    ("hair", "hair", ["HairPainted", "Hair"]),
    ("skin", "skin", ["Skin", "Face"]),
    ("garment_primary", "primary", ["DressPink"]),
    ("garment_trim", "accent", ["Gold"]),
    ("iris", "iris", ["Iris"]),
    ("lip", "lip", ["Lip"]),
    ("brow_lash", "hair", ["Brow", "Lash"]),
]


def set_channel_colour(mat, linear_rgb):
    """Set the flat-colour RGB node feeding the channel's
    Mix Color1 (the graph's colour input). Returns the node
    name, or None when the graph has no such input."""
    if not mat.use_nodes:
        return None
    nodes = mat.node_tree.nodes
    target = None
    for node in nodes:
        if node.type == "MIX_RGB":
            src = node.inputs["Color1"]
            if src.links and src.links[0].from_node.type == "RGB":
                target = src.links[0].from_node
                break
    if target is None:
        for node in nodes:
            if node.type == "RGB":
                target = node
                break
    if target is None:
        return None
    target.outputs[0].default_value = (*linear_rgb, 1.0)
    readback = tuple(round(x, 6) for x in target.outputs[0].default_value[:3])
    expect = tuple(round(x, 6) for x in linear_rgb)
    if readback != expect:
        raise RuntimeError(f"channel colour readback mismatch on {mat.name}")
    return target.name


def pose_probe():
    """Pose three joints, measure evaluated displacement
    on a body mesh, restore. Returns per-bone max
    displacement in mm, or a named problem."""
    arm = next((o for o in bpy.data.objects if o.type == "ARMATURE"), None)
    torso = bpy.data.objects.get("Prima_Body_Torso")
    if arm is None or torso is None:
        return {"problem": "armature or torso mesh missing"}
    wanted = []
    for hint in ("neck", "shoulder", "elbow"):
        bone = next((b for b in arm.pose.bones
                     if hint in b.name.lower() and
                     (b.name.endswith("_L") or ".l" in b.name.lower()
                      or "_" not in b.name)), None)
        if bone is None:
            bone = next((b for b in arm.pose.bones if hint in b.name.lower()), None)
        if bone is not None:
            wanted.append(bone)
    if not wanted:
        return {"problem": "no probe bones found"}
    dg = bpy.context.evaluated_depsgraph_get()
    base = [v.co.copy() for v in torso.evaluated_get(dg).to_mesh().vertices]
    results = {}
    for bone in wanted:
        bone.rotation_mode = "XYZ"
        bone.rotation_euler = (0.35, 0.0, 0.15)
        bpy.context.view_layer.update()
        dg = bpy.context.evaluated_depsgraph_get()
        posed = [v.co.copy() for v in torso.evaluated_get(dg).to_mesh().vertices]
        disp = max((p - b).length for p, b in zip(posed, base)) * 1000.0
        results[bone.name] = round(disp, 3)
        bone.rotation_euler = (0.0, 0.0, 0.0)
    bpy.context.view_layer.update()
    return {"bones": results,
            "moved": all(v > 0.0 for v in results.values())}


def inject_glb_extras(path, extras):
    """Insert asset-level extras into the GLB's JSON chunk
    (deterministic: canonical JSON, chunk re-padded)."""
    data = open(path, "rb").read()
    assert data[:4] == b"glTF"
    jlen = struct.unpack("<I", data[12:16])[0]
    doc = json.loads(data[20:20 + jlen])
    doc.setdefault("asset", {})["extras"] = {"creator": extras}
    raw = json.dumps(doc, sort_keys=True, separators=(",", ":")).encode()
    raw += b" " * ((4 - len(raw) % 4) % 4)
    rest = data[20 + jlen:]
    total = 12 + 8 + len(raw) + len(rest)
    out = [b"glTF", struct.pack("<II", 2, total),
           struct.pack("<I", len(raw)), b"JSON", raw, rest]
    open(path, "wb").write(b"".join(out))


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    chassis, census_path, record_path, routes_path, out_glb, out_blend, \
        sidecar_path = argv
    census = json.load(open(census_path))
    record = json.load(open(record_path))
    routes = json.load(open(routes_path))
    creator = record["creator"]
    parts = creator["parts"]
    body_pb = parts["body_pb"]
    palette = parts["palette"]
    colours = {
        "hair": parts["hair_colour"],
        "skin": palette["skin"],
        "primary": palette["primary"],
        "accent": palette["accent"],
        "lip": palette["lip"],
        "iris": parts["iris_colour"],
    }
    params = build_params(census)
    values = key_values(body_pb, params)
    h = 0.94 + body_pb["height_scale"] * (1.075 - 0.94)

    bpy.ops.wm.open_mainfile(filepath=chassis)
    meshes = 0
    verts = 0
    keys_baked = set()
    for ob in bpy.data.objects:
        if ob.type != "MESH":
            continue
        meshes += 1
        me = ob.data
        verts += len(me.vertices)
        basis = [v.co.copy() for v in me.vertices]
        delta = [Vector((0.0, 0.0, 0.0)) for _ in basis]
        if me.shape_keys:
            for kb in me.shape_keys.key_blocks:
                val = values.get(kb.name, 0.0)
                if val != 0.0:
                    keys_baked.add(kb.name)
                    for i in range(len(basis)):
                        delta[i] += (kb.data[i].co - basis[i]) * val
            for kb in me.shape_keys.key_blocks:
                for i in range(len(basis)):
                    kb.data[i].co = (kb.data[i].co + delta[i]) * h
        for i in range(len(basis)):
            me.vertices[i].co = (basis[i] + delta[i]) * h
        if me.shape_keys:
            for kb in reversed(list(me.shape_keys.key_blocks)):
                if kb.name.startswith("Body_"):
                    ob.shape_key_remove(kb)
    for ob in bpy.data.objects:
        if ob.type == "ARMATURE":
            ob.scale = (h, h, h)
        ob.location = ob.location * h

    channel_report = {}
    for channel, source, mat_names in CHANNELS:
        linear = hex_linear(colours[source])
        entries = []
        for name in mat_names:
            mat = bpy.data.materials.get(name)
            if mat is None:
                entries.append({"material": name, "status": "absent"})
                continue
            node = set_channel_colour(mat, linear)
            entries.append({"material": name,
                            "status": "set" if node else "no-flat-colour-input",
                            "node": node})
        channel_report[channel] = {"colour": colours[source],
                                   "materials": entries}

    probe = pose_probe()

    bpy.ops.wm.save_as_mainfile(filepath=out_blend)
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.export_scene.gltf(filepath=out_glb, export_format="GLB",
                              export_apply=True)

    routes_sha = hashlib.sha256(
        open(routes_path, "rb").read()).hexdigest()
    part_routes = {}
    for entry in routes["parts"]:
        part_routes[entry["part"]] = entry["chassis_route"]
    extras = {
        "record_sha256": hashlib.sha256(
            open(record_path, "rb").read()).hexdigest(),
        "emitter_id": "vrm-glb",
        "emitter_version": "torogao-creator-e1/1",
        "channels": {ch: rep["colour"] for ch, rep in channel_report.items()},
        "retopo_routes_sha256": routes_sha,
        "retopo_routes": part_routes,
    }
    inject_glb_extras(out_glb, extras)

    sidecar = {
        "emitter_id": "vrm-glb",
        "emitter_version": "torogao-creator-e1/1",
        "class": "construction",
        "class_reason": "CONSTRUCTION: the full A10 battery and the "
                        "record's Step 0 identity lock gate the gated "
                        "class (DESIGN section 2); this bake ran the "
                        "GLB-level census + pose probe wired here.",
        "record_id": record["id"],
        "catalogue_sha256": creator["catalogue_sha256"],
        "mapping": "parametric_verify_rung6.py PARAMS with rung-4b "
                   "census defaults (NOT the prototype's bake_sample "
                   "table)",
        "meshes": meshes,
        "vertices": verts,
        "body_keys_baked": sorted(keys_baked),
        "height_factor": h,
        "channels": channel_report,
        "pose_probe": probe,
        "retopo_routes": part_routes,
        "retopo_routes_sha256": routes_sha,
        "retopo_ruling": routes["source_ruling"],
        "softness_springs": {
            k: body_pb[k] for k in ("softness_bust", "softness_glutes",
                                    "softness_belly", "softness_thighs")},
        "vrm": "typed gap in v1: no VRM addon in the official Blender "
               "build; the GLB is the emission",
        "glb_extras": "asset.extras.creator carries the channel colour "
                      "table + provenance (the GLB's PBR materials are "
                      "the template's toon-graph stubs and do not "
                      "carry channel colours)",
    }
    json.dump(sidecar, open(sidecar_path, "w"), indent=1, sort_keys=True)
    print("BAKE_CREATOR_DONE", out_glb)


main()
