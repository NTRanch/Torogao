"""pin_convert — the authoring/conversion half of Lane F1's pin surface.

Consumes a declarative pin file (JSON: the pin declaration the
paired scene will carry, plus the trial's authoring parameters),
builds the pin in Blender exactly as TRIAL-ik-contact did (anchor
Empty bone-parented to the host bone with keep_transform, IK on the
reaching chain, host sway FK keys), bakes with visual keying
(pure FK freeze), then converts the evaluated transforms into a
torogao-paired-scene/1 WORKING document: one embedded
torogao-motion-clip/2 per rig (per-frame local rotation keys for
every joint, in glTF node space), the pin declaration embedded
verbatim, and the bind offset measured in scene (glTF) space.

Usage: blender -b --factory-startup --python pin_convert.py -- <mode>
  mode = main | control   (control mutes the IK, the trial's
  planted control)
Output: <seat>/evidence/scene-<mode>.working.json + a summary
printed as CONVERT_JSON {...}.
"""
import bpy, json, math, struct, sys
from mathutils import Vector, Quaternion, Matrix

SEAT = "/home/phaedrus/.local/share/pax/pin-surface-f1-20261206"
A_GLB = "/home/phaedrus/.GH/NTRanch/torogao/estate-records/torogao-models-20261104/prima/prima.glb"
B_GLB = "/home/phaedrus/.GH/NTRanch/torogao/estate-records/torogao-models-20261104/sloane/sloane.glb"
FRAMES = list(range(1, 49))

# The declarative pin, as authored data. This exact object is
# embedded into the scene document (bind_offset_m filled in from
# the measured bind below).
PIN = {
    "name": "prima-right-hand-on-sloane-chest",
    "reaching": {
        "instance": "prima",
        "chain": ["mixamorig:RightArm", "mixamorig:RightForeArm"],
        "endpoint": "mixamorig:RightHand",
    },
    "host": {"instance": "sloane", "bone": "mixamorig:Spine2"},
    "bind_frame": 1,
    "bind_offset_m": None,  # measured at bind, glTF scene space
}
B_OFFSET_BLENDER = (-0.85, 0.15, 0)       # trial placement of B
ANCHOR_DESIRED_BLENDER = Vector((-0.67, 0.10, 1.32))  # trial anchor

# Blender (x,y,z) -> glTF (x,z,-y): v_gl = C @ v_bl
C = Matrix(((1, 0, 0, 0), (0, 0, 1, 0), (0, -1, 0, 0), (0, 0, 0, 1)))
C_INV = C.inverted()


def bl_point_to_gl(v):
    r = C @ Vector((v[0], v[1], v[2], 1.0))
    return Vector((r[0], r[1], r[2]))


def bl_mat_to_gl(m):
    return C @ m @ C_INV


def read_glb_json(path):
    data = open(path, "rb").read()
    assert data[:4] == b"glTF", path
    jlen = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20:20 + jlen]), data


def rig_identity(glb_json):
    """torogao-format FORMATS.md: rig identity = SHA-256 of the
    newline-joined skin joint names in skin order."""
    import hashlib
    names = [glb_json["nodes"][j]["name"] for j in glb_json["skins"][0]["joints"]]
    return hashlib.sha256("\n".join(names).encode()).hexdigest(), names


def clean():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def import_rig(path, tag, offset):
    before = set(bpy.context.scene.objects)
    bpy.ops.import_scene.gltf(filepath=path)
    new = [o for o in bpy.context.scene.objects if o not in before]
    arm = None
    for o in new:
        o.name = f"{tag}_{o.name}"
        if o.type == 'ARMATURE':
            arm = o
    arm.location = Vector(offset)
    bpy.context.view_layer.update()
    return arm


def build(mode):
    clean()
    scene = bpy.context.scene
    scene.frame_start = 1
    scene.frame_end = 48
    scene.render.fps = 24
    armA = import_rig(A_GLB, "A", (0, 0, 0))
    armB = import_rig(B_GLB, "B", B_OFFSET_BLENDER)

    # --- anchor: empty parented to B's host bone (trial shape) ---
    anchor = bpy.data.objects.new("ContactAnchor", None)
    scene.collection.objects.link(anchor)
    anchor.empty_display_size = 0.05
    anchor.location = ANCHOR_DESIRED_BLENDER.copy()
    bpy.context.view_layer.update()
    bpy.ops.object.select_all(action='DESELECT')
    anchor.select_set(True)
    armB.select_set(True)
    bpy.context.view_layer.objects.active = armB
    armB.data.bones.active = armB.data.bones[PIN["host"]["bone"]]
    bpy.ops.object.mode_set(mode='POSE')
    bpy.context.object.data.bones.active = armB.data.bones[PIN["host"]["bone"]]
    bpy.ops.object.parent_set(type='BONE', keep_transform=True)
    bpy.ops.object.mode_set(mode='OBJECT')
    bpy.context.view_layer.update()
    bind_err = (anchor.matrix_world.translation - ANCHOR_DESIRED_BLENDER).length * 1000
    print("ANCHOR_BIND_ERR_MM", round(bind_err, 4))

    # --- pole + IK on the reaching chain (trial shape) ---
    pole = bpy.data.objects.new("IKPole", None)
    scene.collection.objects.link(pole)
    pole.location = Vector((-0.55, 0.55, 1.05))
    fa = armA.pose.bones[PIN["reaching"]["chain"][-1]]
    ik = fa.constraints.new('IK')
    ik.name = "ContactPinIK"
    ik.target = anchor
    ik.chain_count = len(PIN["reaching"]["chain"])
    ik.pole_target = pole
    ik.pole_angle = math.radians(-90)
    ik.iterations = 500
    ik.use_tail = True
    if mode == "control":
        ik.mute = True

    # --- B sway: FK keys (trial amplitudes) ---
    sway = {1: 0.0, 12: 1.0, 24: 0.0, 36: -1.0, 48: 0.0}
    for bn, amp in [("mixamorig:Spine", 0.012), ("mixamorig:Spine1", 0.020), ("mixamorig:Spine2", 0.028)]:
        pb = armB.pose.bones[bn]
        for f, sv in sway.items():
            ang = amp * sv
            q = Quaternion((0, 1, 0), ang) @ Quaternion((1, 0, 0), ang * 0.4)
            pb.rotation_quaternion = q
            pb.keyframe_insert(data_path="rotation_quaternion", frame=f)
    bpy.context.view_layer.update()

    # --- freeze: visual-keying bake (trial shape) ---
    bpy.ops.object.select_all(action='DESELECT')
    armA.select_set(True)
    armB.select_set(True)
    bpy.context.view_layer.objects.active = armA
    bpy.ops.object.mode_set(mode='POSE')
    bpy.ops.nla.bake(frame_start=1, frame_end=48, only_selected=False,
                     visual_keying=True, clear_constraints=True,
                     use_current_action=True, bake_types={'POSE'})
    bpy.ops.object.mode_set(mode='OBJECT')
    remaining = [c.name for pb in armA.pose.bones for c in pb.constraints]
    print("REMAINING_CONSTRAINTS_A", remaining)

    # --- convert evaluated transforms to glTF-space clips ---
    glbA, dataA = read_glb_json(A_GLB)
    glbB, dataB = read_glb_json(B_GLB)
    import hashlib
    artefactA = hashlib.sha256(dataA).hexdigest()
    artefactB = hashlib.sha256(dataB).hexdigest()
    rigA, jointsA = rig_identity(glbA)
    rigB, jointsB = rig_identity(glbB)

    def node_rest_worlds(glb):
        """Rest world matrices (glTF space) per node index."""
        nodes = glb["nodes"]
        parent = {}
        for i, n in enumerate(nodes):
            for c in n.get("children", []):
                parent[c] = i
        worlds = {}
        order = []
        stack = [i for i in range(len(nodes)) if i not in parent]
        while stack:
            i = stack.pop()
            order.append(i)
            stack.extend(nodes[i].get("children", []))
        for i in order:
            n = nodes[i]
            if "matrix" in n:
                m = Matrix((n["matrix"][0:4], n["matrix"][4:8], n["matrix"][8:12], n["matrix"][12:16])).transposed()
                # glTF matrix is column-major; mathutils Matrix() takes rows.
                local = Matrix((
                    (n["matrix"][0], n["matrix"][4], n["matrix"][8], n["matrix"][12]),
                    (n["matrix"][1], n["matrix"][5], n["matrix"][9], n["matrix"][13]),
                    (n["matrix"][2], n["matrix"][6], n["matrix"][10], n["matrix"][14]),
                    (0, 0, 0, 1),
                ))
            else:
                t = n.get("translation", [0, 0, 0])
                q = n.get("rotation", [0, 0, 0, 1])
                s = n.get("scale", [1, 1, 1])
                local = Matrix.Translation(Vector(t)) @ Quaternion((q[3], q[0], q[1], q[2])).to_matrix().to_4x4()
                for k in range(3):
                    for r in range(3):
                        local[r][k] *= s[k]
            worlds[i] = (worlds[parent[i]] @ local) if i in parent else local
        return worlds, parent

    def export_clip(arm, glb, joint_names):
        """Per-frame local rotation quaternions (glTF node space)
        for every joint.

        Blender bone frames are not glTF node frames: the
        importer bakes the axis conversion into bone rest
        orientations (a glTF-identity Hips is a 90-degree X
        rotation as a Blender bone). The per-joint frame
        correction F_j = (converted Blender rest world
        rotation)^-1 @ (glTF rest world rotation) maps between
        them; corrected world rotations are
        R'_j(f) = C-converted Blender world rotation @ F_j,
        which reproduces the glTF rest locals exactly at rest
        and conjugates animated locals into node space.
        World translations need no correction (positions
        converted by C alone match the trial's Blender-space
        measurements)."""
        nodes = glb["nodes"]
        name_to_idx = {n.get("name"): i for i, n in enumerate(nodes)}
        rest_worlds, parent = node_rest_worlds(glb)
        frame_corr = {}
        for name in joint_names:
            idx = name_to_idx[name]
            wc_rest = bl_mat_to_gl(arm.matrix_world @ arm.data.bones[name].matrix_local)
            frame_corr[name] = wc_rest.to_3x3().inverted() @ rest_worlds[idx].to_3x3()
        eval_world = {name: [] for name in joint_names}
        corr_rot = {name: [] for name in joint_names}
        for f in FRAMES:
            scene.frame_set(f)
            bpy.context.view_layer.update()
            for name in joint_names:
                w = bl_mat_to_gl(arm.matrix_world @ arm.pose.bones[name].matrix)
                eval_world[name].append(w)
                corr_rot[name].append(w.to_3x3() @ frame_corr[name])
        channels = []
        for name in joint_names:
            idx = name_to_idx[name]
            pname = nodes[parent[idx]].get("name") if idx in parent else None
            keys = []
            for fi, f in enumerate(FRAMES):
                if pname in corr_rot:
                    parent_rot = corr_rot[pname][fi]
                elif idx in parent:
                    parent_rot = rest_worlds[parent[idx]].to_3x3()
                else:
                    parent_rot = Matrix.Identity(3)
                local_rot = parent_rot.inverted() @ corr_rot[name][fi]
                q = local_rot.to_quaternion()
                q.normalize()
                # Format law (TG-CLIP-INTERP): the final key
                # opens no segment; its interp must be step.
                keys.append({"frame": f, "interp": "step" if f == FRAMES[-1] else "linear",
                             "key_type": "keyframe",
                             "value": [q.x, q.y, q.z, q.w]})
            channels.append({"target": {"kind": "joint", "name": name, "property": "rotation"},
                             "keys": keys})
        return channels, eval_world

    channelsA, evalA = export_clip(armA, glbA, jointsA)
    channelsB, evalB = export_clip(armB, glbB, jointsB)


    # --- bind offset in glTF scene space, at the bind frame ---
    scene.frame_set(PIN["bind_frame"])
    bpy.context.view_layer.update()
    anchor_gl = bl_point_to_gl(anchor.matrix_world.translation)
    host_world_gl = evalB[PIN["host"]["bone"]][FRAMES.index(PIN["bind_frame"])]
    host_head_gl = Vector((host_world_gl[0][3], host_world_gl[1][3], host_world_gl[2][3]))
    offset = anchor_gl - host_head_gl
    pin = json.loads(json.dumps(PIN))
    pin["bind_offset_m"] = [offset.x, offset.y, offset.z]
    # IK bind residual at bind frame (endpoint vs anchor), mm.
    hand_world_gl = evalA[PIN["reaching"]["endpoint"]][FRAMES.index(PIN["bind_frame"])]
    hand_gl = Vector((hand_world_gl[0][3], hand_world_gl[1][3], hand_world_gl[2][3]))
    ik_bind_residual_mm = (hand_gl - anchor_gl).length * 1000.0
    print("IK_BIND_RESIDUAL_MM", round(ik_bind_residual_mm, 4))

    def clip_doc(name, rig, channels):
        return {
            "format": "torogao-motion-clip/2",
            "name": name,
            "rig": rig,
            "rate": {"num": 24, "den": 1},
            "range": {"start": 1, "end": 48},
            "loop": None,
            "channels": channels,
            "op_log": [{"seq": 0, "actor": "converter", "session": "lane-f1-pin-convert",
                        "op": "bake Blender IK pin take with visual keying and freeze evaluated transforms to FK keys"}],
        }

    b_placement_gl = bl_point_to_gl(Vector(B_OFFSET_BLENDER))
    doc = {
        "format": "torogao-paired-scene/1",
        "name": f"prima-sloane-chest-pin-{mode}",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 1, "end": 48},
        "instances": [
            {"id": "prima", "rig": rigA, "artefact_sha256": artefactA,
             "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
             "clip": clip_doc("prima-pin-take", rigA, channelsA)},
            {"id": "sloane", "rig": rigB, "artefact_sha256": artefactB,
             "placement": {"translation": [b_placement_gl.x, b_placement_gl.y, b_placement_gl.z],
                           "rotation": [0.0, 0.0, 0.0, 1.0]},
             "clip": clip_doc("sloane-sway-take", rigB, channelsB)},
        ],
        "contact_sheet": [{
            "name": "right-hand-on-chest",
            "a": {"instance": "prima", "joint": "mixamorig:RightHand", "radius_m": 0.0},
            "b": {"instance": "sloane", "joint": "mixamorig:Spine2", "radius_m": 0.0},
            "frames": {"start": 1, "end": 48},
            "band_m": {"min": 0.0, "max": 0.1},
            "stiffness": "locked",
            "waiver": None,
        }],
        "pins": [pin],
        "op_log": [{"seq": 0, "actor": "converter", "session": "lane-f1-pin-convert",
                    "op": f"author pin take ({mode}) from the declarative pin; IK served the pin, evaluated transforms froze to FK"}],
    }
    out_path = f"{SEAT}/evidence/scene-{mode}.working.json"
    with open(out_path, "w") as fh:
        json.dump(doc, fh, indent=1)
    summary = {"mode": mode, "anchor_bind_err_mm": round(bind_err, 4),
               "ik_bind_residual_mm": round(ik_bind_residual_mm, 4),
               "bind_offset_m": pin["bind_offset_m"],
               "remaining_constraints_A": remaining,
               "artefactA": artefactA, "artefactB": artefactB,
               "rigA": rigA, "rigB": rigB, "out": out_path}
    print("CONVERT_JSON", json.dumps(summary))
    return summary


mode = sys.argv[sys.argv.index("--") + 1] if "--" in sys.argv else "main"
build(mode)
