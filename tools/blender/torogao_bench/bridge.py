"""bridge — the Torogao bench's Blender-side bridge.

This script carries NO conversion semantics. It marshals
Blender state for the native `blendanim` tool
(crates/torogao-blendanim), which owns every conversion,
evaluation and gate decision the bench makes:

- `export`    dump the torogao-blend-anim/1 neutral document
              (actions, NLA stack, armature rest data) and,
              on request, evaluated pose samples;
- `author`    author the H2 gate's battery action from a
              data spec (keyframe inserts and mode sets only;
              handle settling is native), then export + sample;
- `oracle`    build actions from raw curve specs and report
              Blender's own `fcurve.evaluate` values — the
              ground truth the native evaluator is gated on;
- `import`    construct actions from a blendanim build
              document (points and handles arrive computed;
              this mode inserts them verbatim), then export
              and/or sample;
- `nla_ops`   perform the H2 gate's NLA-front operations
              through the bench extension's own operators and
              report the resulting native state;
- `export_glb`  the gate's GLB export, with its settings;
- `render_spot` the twin-render spot check's two renders;
- `register_check`  the bench extension registers (G1).

Run headless:
  blender -b -Y --offline-mode -noaudio -P bridge.py -- \
      <mode> <spec.json> [result.json]

The spec is a JSON file; the result (where a mode produces
one) is written to the result path as JSON. Failures raise;
the native driver reads the traceback from Blender's stderr.
"""

import json
import math
import os
import sys

import bpy
from mathutils import Euler, Quaternion, Vector

STASH_PROP = "torogao_clip_stash"


# ----------------------------------------------------------------
# State access (the slotted-action walk, object finding)
# ----------------------------------------------------------------

def action_fcurves(action):
    """Every (slot, fcurve) in a slotted action, walking
    layers -> strips -> channelbags (the Blender 5.3 data
    model). Data access only; converter.action_fcurves walked
    the same shape."""
    out = []
    if action is None:
        return out
    for layer in action.layers:
        for strip in layer.strips:
            if strip.type != "KEYFRAME":
                continue
            for slot in action.slots:
                try:
                    bag = strip.channelbag(slot)
                except (TypeError, RuntimeError):
                    continue
                if bag is None:
                    continue
                for fcurve in bag.fcurves:
                    out.append((slot, fcurve))
    return out


def find_armature():
    return next(o for o in bpy.data.objects if o.type == "ARMATURE")


def find_body():
    return next(o for o in bpy.data.objects
                if o.type == "MESH" and "Body" in o.name
                and o.data.shape_keys)


def import_glb(path):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=path)


def open_blend(path):
    bpy.ops.wm.open_mainfile(filepath=path)


# ----------------------------------------------------------------
# Export: the neutral document + pose samples
# ----------------------------------------------------------------

def point_doc(kp):
    return {
        "co": [kp.co[0], kp.co[1]],
        "handle_left": [kp.handle_left[0], kp.handle_left[1]],
        "handle_right": [kp.handle_right[0], kp.handle_right[1]],
        "handle_left_type": kp.handle_left_type,
        "handle_right_type": kp.handle_right_type,
        "interpolation": kp.interpolation,
        "key_type": kp.type,
        "easing": kp.easing,
        "back": kp.back,
        "amplitude": kp.amplitude,
        "period": kp.period,
    }


def action_doc(action):
    curves = []
    for _slot, fcurve in action_fcurves(action):
        curves.append({
            "data_path": fcurve.data_path,
            "array_index": fcurve.array_index,
            "modifiers": [m.type for m in fcurve.modifiers],
            "extrapolation": fcurve.extrapolation,
            "points": [point_doc(kp) for kp in fcurve.keyframe_points],
        })
    return {
        "name": action.name,
        "is_asset": action.asset_data is not None,
        "stash": action[STASH_PROP] if STASH_PROP in action else None,
        "fcurves": curves,
    }


def strip_doc(strip):
    return {
        "name": strip.name,
        "strip_type": strip.type,
        "action": strip.action.name if strip.action else None,
        "frame_start": strip.frame_start,
        "frame_end": strip.frame_end,
        "action_frame_start": strip.action_frame_start,
        "action_frame_end": strip.action_frame_end,
        "blend_type": strip.blend_type,
        "blend_in": strip.blend_in,
        "blend_out": strip.blend_out,
        "use_auto_blend": strip.use_auto_blend,
        "influence": strip.influence,
        "use_animated_influence": strip.use_animated_influence,
        "use_animated_time": strip.use_animated_time,
        "repeat": strip.repeat,
        "scale": strip.scale,
        "strip_time": strip.strip_time,
        "use_reverse": strip.use_reverse,
        "extrapolation": strip.extrapolation,
        "mute": strip.mute,
    }


def export_doc(arm, body):
    scene = bpy.context.scene
    # The converter settles AUTO handles with fcurve.update()
    # before reading them; do the same here so the exported
    # handle coordinates are the settled ones.
    settle_sources = []
    if arm is not None and arm.animation_data is not None:
        settle_sources.append(arm.animation_data.action)
    if body is not None and body.data.shape_keys is not None:
        adt = body.data.shape_keys.animation_data
        if adt is not None:
            settle_sources.append(adt.action)
    for action in settle_sources:
        for _slot, fcurve in action_fcurves(action):
            fcurve.update()
    doc = {
        "format": "torogao-blend-anim/1",
        "scene": {
            "fps": scene.render.fps,
            "fps_base": scene.render.fps_base,
            "frame_start": scene.frame_start,
            "frame_end": scene.frame_end,
        },
        "armature": None,
        "body": None,
        "actions": [action_doc(a) for a in bpy.data.actions],
        "animation": None,
    }
    if arm is not None:
        doc["armature"] = {
            "object": arm.name,
            "bones": [{
                "name": bone.name,
                "matrix_local": [list(row) for row in bone.matrix_local],
            } for bone in arm.data.bones],
            "pose_rotation_modes": [
                [pb.name, pb.rotation_mode] for pb in arm.pose.bones],
        }
        adt = arm.animation_data
        if adt is not None:
            doc["animation"] = {
                "active_action": adt.action.name if adt.action else None,
                "tracks": [{
                    "name": track.name,
                    "mute": track.mute,
                    "solo": track.is_solo,
                    "lock": track.lock,
                    "strips": [strip_doc(s) for s in track.strips],
                } for track in adt.nla_tracks],
            }
    if body is not None and body.data.shape_keys is not None:
        key_action = None
        adt = body.data.shape_keys.animation_data
        if adt is not None and adt.action is not None:
            key_action = adt.action.name
        doc["body"] = {
            "object": body.name,
            "key_block_name": body.data.shape_keys.name,
            "shape_keys": [kb.name for kb in
                           body.data.shape_keys.key_blocks],
            "key_action": key_action,
        }
        # The shape keys carry their own NLA stack; the
        # evaluated pose blends both, so the neutral
        # document carries both track sets.
        if doc["animation"] is None:
            doc["animation"] = {"active_action": None,
                                 "tracks": []}
        doc["animation"]["key_tracks"] = [{
            "name": track.name,
            "mute": track.mute,
            "solo": track.is_solo,
            "lock": track.lock,
            "strips": [strip_doc(s) for s in track.strips],
        } for track in (adt.nla_tracks if adt is not None
                        else [])]
    return doc


def sample_frames(arm, body, start, end):
    """The evaluated reads flatten_evaluated and the gate's
    pose sampling perform, per frame."""
    scene = bpy.context.scene
    frames = []
    for frame in range(start, end + 1):
        scene.frame_set(frame)
        bpy.context.view_layer.update()
        bones = []
        for pb in arm.pose.bones:
            basis = pb.matrix_basis
            quat = basis.to_quaternion()
            prop = pb.rotation_quaternion
            bones.append({
                "name": pb.name,
                "basis_quat": [quat.x, quat.y, quat.z, quat.w],
                "basis_translation": list(basis.to_translation()),
                "prop_quat": [prop.x, prop.y, prop.z, prop.w],
                "location": list(pb.location),
            })
        morphs = []
        if body is not None and body.data.shape_keys is not None:
            for kb in body.data.shape_keys.key_blocks[1:]:
                morphs.append([kb.name, kb.value])
        frames.append({"frame": frame, "bones": bones,
                       "morphs": morphs})
    return {"format": "torogao-blend-anim-samples/1", "frames": frames}


def write_json(path, value):
    with open(path, "w") as handle:
        json.dump(value, handle)


def load_spec(argv):
    with open(argv[0]) as handle:
        spec = json.load(handle)
    result_path = argv[1] if len(argv) > 1 else None
    return spec, result_path


def scene_objects(spec):
    arm = find_armature() if spec.get("armature", True) else None
    body = None
    if spec.get("body", True):
        try:
            body = find_body()
        except StopIteration:
            body = None
    return arm, body


def prepare_scene(spec):
    if spec.get("blend"):
        open_blend(spec["blend"])
    elif spec.get("glb"):
        import_glb(spec["glb"])
    return scene_objects(spec)


# ----------------------------------------------------------------
# Modes
# ----------------------------------------------------------------

def mode_export(spec, result_path):
    arm, body = prepare_scene(spec)
    write_json(result_path, export_doc(arm, body))
    if spec.get("sample_frames"):
        start, end = spec["sample_frames"]
        write_json(spec["samples_out"],
                   sample_frames(arm, body, start, end))


AXES = {"X": Vector((1, 0, 0)), "Y": Vector((0, 1, 0)),
        "Z": Vector((0, 0, 1))}


def mode_author(spec, result_path):
    import_glb(spec["glb"])
    arm = find_armature()
    body = find_body()
    scene = bpy.context.scene
    scene.render.fps = spec.get("fps", 24)
    scene.render.fps_base = spec.get("fps_base", 1.0)
    start, end = spec.get("frame_range", [0, 48])
    scene.frame_start, scene.frame_end = start, end
    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.mode_set(mode="POSE")
    for entry in spec["rot_plan"]:
        pb = arm.pose.bones[entry["bone"]]
        pb.rotation_mode = "QUATERNION"
        for frame, axis, degrees in entry["keys"]:
            pb.rotation_quaternion = Quaternion(
                AXES[axis], math.radians(degrees))
            pb.keyframe_insert("rotation_quaternion", frame=frame)
    hips = arm.pose.bones[spec.get("root", "mixamorig:Hips")]
    for frame, loc in spec["hips_loc_plan"]:
        hips.location = Vector(loc)
        hips.keyframe_insert("location", frame=frame)
    bpy.ops.object.mode_set(mode="OBJECT")
    for entry in spec["morph_plan"]:
        kb = body.data.shape_keys.key_blocks[entry["name"]]
        for frame, value in entry["keys"]:
            kb.value = value
            kb.keyframe_insert("value", frame=frame)

    def set_modes(action, plan_by_path):
        for _slot, fc in action_fcurves(action):
            plan = plan_by_path.get(fc.data_path)
            if plan is None:
                continue
            mode, overrides = plan
            for kp in fc.keyframe_points:
                frame = int(round(kp.co[0]))
                kp.interpolation = overrides.get(
                    str(frame),
                    "BEZIER" if mode == "cubic" else "LINEAR")

    arm_action = arm.animation_data.action
    plan = {}
    for entry in spec["rot_plan"]:
        plan['pose.bones["{}"].rotation_quaternion'.format(
            entry["bone"])] = (entry["mode"], {})
    plan['pose.bones["{}"].location'.format(
        spec.get("root", "mixamorig:Hips"))] = ("cubic", {})
    set_modes(arm_action, plan)
    key_action = body.data.shape_keys.animation_data.action
    kplan = {}
    for entry in spec["morph_plan"]:
        kplan['key_blocks["{}"].value'.format(entry["name"])] = \
            (entry["mode"], entry.get("overrides", {}))
    set_modes(key_action, kplan)
    for _slot, fc in action_fcurves(arm_action):
        if any(name in fc.data_path
               for name in spec.get("moving_hold_bones", [])):
            for kp in fc.keyframe_points:
                if int(round(kp.co[0])) == spec.get("moving_hold_frame", 30):
                    kp.type = "MOVING_HOLD"
    if spec.get("save_blend"):
        bpy.ops.wm.save_as_mainfile(filepath=spec["save_blend"])
    write_json(result_path, export_doc(arm, body))
    if spec.get("sample_frames"):
        start, end = spec["sample_frames"]
        write_json(spec["samples_out"],
                   sample_frames(arm, body, start, end))


def new_slotted_action(name, id_type, slot_name):
    action = bpy.data.actions.new(name)
    slot = action.slots.new(id_type, slot_name)
    layer = action.layers.new("Layer")
    strip = layer.strips.new(type="KEYFRAME")
    bag = strip.channelbag(slot, ensure=True)
    return action, slot, bag


def mode_oracle(spec, result_path):
    """Build actions from raw curve specs and report Blender's
    own evaluations: the native evaluator's ground truth."""
    values = []
    for curve in spec["curves"]:
        action, _slot, bag = new_slotted_action(
            "Oracle", "OBJECT", "Oracle")
        fcurve = bag.fcurves.new(curve["data_path"],
                                 index=curve["array_index"],
                                 group_name="Oracle")
        points = fcurve.keyframe_points
        for point in curve["points"]:
            points.insert(point["co"][0], point["co"][1],
                          options={"FAST"})
        by_frame = {kp.co[0]: kp for kp in points}
        for point in curve["points"]:
            kp = by_frame[point["co"][0]]
            kp.handle_left_type = "FREE"
            kp.handle_right_type = "FREE"
            kp.handle_left = tuple(point["handle_left"])
            kp.handle_right = tuple(point["handle_right"])
            kp.interpolation = point["interpolation"]
            kp.easing = point.get("easing", "AUTO")
            kp.back = point.get("back", 1.70158)
            kp.amplitude = point.get("amplitude", 1.0)
            kp.period = point.get("period", 0.3)
            if point.get("key_type"):
                kp.type = point["key_type"]
        fcurve.update()
        values.append([fcurve.evaluate(f) for f in spec["frames"]])
        bpy.data.actions.remove(action)
    write_json(result_path, {"values": values})


def write_build_curve(bag, curve):
    fcurve = bag.fcurves.new(curve["data_path"],
                             index=curve["array_index"],
                             group_name=curve["group"])
    points = fcurve.keyframe_points
    for point in curve["points"]:
        points.insert(point["frame"], point["value"],
                      options={"FAST"})
    by_frame = {kp.co[0]: kp for kp in points}
    for point in curve["points"]:
        kp = by_frame[point["frame"]]
        kp.interpolation = point["interpolation"]
        if point["interpolation"] == "BEZIER":
            kp.handle_left_type = "FREE"
            kp.handle_right_type = "FREE"
            if point.get("handle_right") is not None:
                kp.handle_right = tuple(point["handle_right"])
            if point.get("handle_left") is not None:
                kp.handle_left = tuple(point["handle_left"])
        if point.get("key_type"):
            kp.type = point["key_type"]
    fcurve.update()
    return fcurve


def mode_import(spec, result_path):
    arm, body = prepare_scene(spec)
    with open(spec["build"]) as handle:
        build = json.load(handle)
    created = {}
    for baction in build["actions"]:
        slot_name = baction["slot_name"]
        action, slot, bag = new_slotted_action(
            baction["name"], baction["id_type"], slot_name)
        for curve in baction["fcurves"]:
            write_build_curve(bag, curve)
        if baction.get("stash") is not None:
            action[STASH_PROP] = baction["stash"]
        created[baction["name"]] = (action, slot)
    report = {"actions": {}}
    for name, (action, slot) in created.items():
        entry = {"is_asset": action.asset_data is not None}
        report["actions"][name] = entry
    for name in build.get("quaternion_bones", []):
        arm.pose.bones[name].rotation_mode = "QUATERNION"
    for baction in build["actions"]:
        action, slot = created[baction["name"]]
        if baction["id_type"] == "OBJECT":
            adt = arm.animation_data or arm.animation_data_create()
            adt.action = action
            try:
                adt.action_slot = slot
            except (TypeError, AttributeError):
                pass
        elif baction["id_type"] == "KEY" and body is not None:
            keys_id = body.data.shape_keys
            kdt = keys_id.animation_data or \
                keys_id.animation_data_create()
            kdt.action = action
            try:
                kdt.action_slot = action.slots[0]
            except (TypeError, AttributeError, IndexError):
                pass
    for name, description in build.get("mark_assets", []):
        action = bpy.data.actions[name]
        action.asset_mark()
        if action.asset_data:
            action.asset_data.description = description
        report["actions"][name]["is_asset"] = \
            action.asset_data is not None
    if spec.get("save_blend"):
        bpy.ops.wm.save_as_mainfile(filepath=spec["save_blend"])
    if result_path:
        write_json(result_path, report)
    if spec.get("export_out"):
        write_json(spec["export_out"], export_doc(arm, body))
    if spec.get("sample_frames"):
        start, end = spec["sample_frames"]
        write_json(spec["samples_out"],
                   sample_frames(arm, body, start, end))


def mode_nla_ops(spec, result_path):
    bench_dir = spec["bench_dir"]
    sys.path.insert(0, os.path.dirname(bench_dir))
    package = os.path.basename(bench_dir)
    module = __import__(package)
    module.register()
    arm, body = prepare_scene(spec)
    scene = bpy.context.scene
    scene.torogao_armature = arm
    scene.torogao_body = body
    adt = arm.animation_data or arm.animation_data_create()
    report = {"ops": []}
    for op in spec["ops"]:
        kind = op["op"]
        if kind == "new_action":
            bpy.data.actions.new(op["name"])
            report["ops"].append({"op": kind, "name": op["name"]})
        elif kind == "add_track":
            track = adt.nla_tracks.new()
            track.name = op["name"]
            report["ops"].append({"op": kind, "name": track.name})
        elif kind == "add_strip":
            track = adt.nla_tracks[op["track"]]
            action = bpy.data.actions[op["action"]]
            strip = track.strips.new(op["name"], op["start"], action)
            if "influence" in op:
                strip.influence = op["influence"]
            if "blend_type" in op:
                strip.blend_type = op["blend_type"]
            report["ops"].append({"op": kind, "name": strip.name})
        elif kind == "refresh":
            bpy.ops.torogao.nla_refresh()
            report["ops"].append({
                "op": kind,
                "items": len(scene.torogao_nla_items)})
        elif kind == "set_item_mute":
            scene.torogao_nla_items[op["index"]].mute = op["value"]
            track = adt.nla_tracks[op["track"]]
            report["ops"].append({
                "op": kind,
                "strip_mute": track.strips[op.get("strip", 0)].mute})
        elif kind == "set_active_index":
            scene.torogao_nla_active_index = op["index"]
            report["ops"].append({"op": kind})
        elif kind == "track_up":
            bpy.ops.torogao.nla_track_up()
            report["ops"].append({
                "op": kind,
                "order": [t.name for t in adt.nla_tracks]})
        elif kind == "select":
            bpy.ops.torogao.nla_select()
            report["ops"].append({"op": kind})
        else:
            raise ValueError("unknown nla op {!r}".format(kind))
    report["tracks"] = [{
        "name": t.name, "mute": t.mute, "solo": t.is_solo,
        "strips": [strip_doc(s) for s in t.strips],
    } for t in adt.nla_tracks]
    if spec.get("save_blend"):
        bpy.ops.wm.save_as_mainfile(filepath=spec["save_blend"])
    write_json(result_path, report)
    if spec.get("export_out"):
        write_json(spec["export_out"], export_doc(arm, body))
    if spec.get("sample_frames"):
        start, end = spec["sample_frames"]
        write_json(spec["samples_out"],
                   sample_frames(arm, body, start, end))


def mode_export_glb(spec, result_path):
    arm, body = prepare_scene(spec)
    if spec.get("build"):
        mode_import({"blend": spec.get("blend"),
                     "glb": spec.get("glb"), "build": spec["build"],
                     "armature": True, "body": True}, None)
        arm, body = scene_objects(spec)
    bpy.ops.export_scene.gltf(
        filepath=spec["out"], export_format="GLB",
        export_animations=True,
        export_animation_mode="ACTIVE_ACTIONS",
        export_frame_step=1)
    write_json(result_path, {"exported": spec["out"]})


def point_camera(cam, target):
    direction = Vector(target) - cam.location
    cam.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()


def mode_render_spot(spec, result_path):
    import_glb(spec["glb"])
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE"
    scene.render.resolution_x = 320
    scene.render.resolution_y = 320
    scene.render.film_transparent = False
    world = bpy.data.worlds.new("W")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs[0].default_value = \
        (0.25, 0.25, 0.28, 1.0)
    scene.world = world
    sun_data = bpy.data.lights.new("Sun", "SUN")
    sun_data.energy = 3.0
    sun = bpy.data.objects.new("Sun", sun_data)
    scene.collection.objects.link(sun)
    sun.rotation_euler = (0.9, 0.2, 0.4)
    cam_data = bpy.data.cameras.new("Cam")
    cam = bpy.data.objects.new("Cam", cam_data)
    scene.collection.objects.link(cam)
    cam.location = (0.4, -2.3, 1.15)
    point_camera(cam, (0.0, 0.0, 0.92))
    scene.camera = cam
    scene.frame_set(spec.get("frame", 24))
    paths = []
    for i in (1, 2):
        path = os.path.join(spec["out_dir"],
                            "spot_f24_{}.png".format(i))
        scene.render.filepath = path
        bpy.ops.render.render(write_still=True)
        paths.append(path)
    write_json(result_path, {"paths": paths})


def mode_register_check(spec, result_path):
    bench_dir = spec["bench_dir"]
    sys.path.insert(0, os.path.dirname(bench_dir))
    package = os.path.basename(bench_dir)
    module = __import__(package)
    module.register()
    report = {
        "panel": hasattr(bpy.types, "TOROGAO_PT_bench"),
        "action_to_clip": hasattr(bpy.ops.torogao, "action_to_clip"),
        "nla_refresh": hasattr(bpy.ops.torogao, "nla_refresh"),
    }
    write_json(result_path, report)


MODES = {
    "export": mode_export,
    "author": mode_author,
    "oracle": mode_oracle,
    "import": mode_import,
    "nla_ops": mode_nla_ops,
    "export_glb": mode_export_glb,
    "render_spot": mode_render_spot,
    "register_check": mode_register_check,
}


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    mode = argv[0]
    spec, result_path = load_spec(argv[1:])
    MODES[mode](spec, result_path)


if __name__ == "__main__":
    main()
