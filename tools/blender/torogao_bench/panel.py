"""panel — the Torogao bench panel and its file operators.

The bench is the animator's surface for the round-trip
converter: pick the rig (armature + body), its hierarchy
definition (the rig identity) and its GLB of record (the rest
binding), then convert, freeze, and census without leaving
Blender.

All conversion semantics are native: the panel marshals
Blender state through the package's bridge module (the
torogao-blend-anim/1 neutral document) and shells to the
estate's `blendanim` tool (crates/torogao-blendanim) for
every conversion, evaluation and census; build documents
come back and are applied verbatim. Freezing and validation
belong to the estate gate tool; the panel shells to it and
reports its verdict, it does not reimplement it.

The blendanim binary is found on PATH, or at the path in
the TOROGAO_BLENDANIM_BIN environment variable.
"""

import json
import os
import shutil
import subprocess
import tempfile

import bpy

from . import bridge


class BenchError(Exception):
    """A bench refusal, reported to the animator as-is."""


def _blendanim():
    binary = os.environ.get("TOROGAO_BLENDANIM_BIN") \
        or shutil.which("blendanim")
    if not binary:
        raise BenchError(
            "blendanim not found: put it on PATH or set "
            "TOROGAO_BLENDANIM_BIN")
    return binary


def _torogao_bench():
    binary = os.environ.get("TOROGAO_BENCH_BIN") \
        or shutil.which("torogao-bench")
    if not binary:
        raise BenchError(
            "torogao-bench not found: put it on PATH or set "
            "TOROGAO_BENCH_BIN")
    return binary


def _rig_identity(hierarchy_path):
    """The clip `rig` value: lowercase hex SHA-256 of the
    hierarchy definition's bytes, from the native
    torogao-bench tool (KC8 class 3)."""
    proc = subprocess.run([_torogao_bench(), "rig-identity",
                           hierarchy_path],
                          capture_output=True)
    if proc.returncode != 0:
        raise BenchError(proc.stderr.decode(
            "utf-8", "replace").strip()[:400])
    return proc.stdout.decode("utf-8", "replace").strip()


def _load_document(path):
    """Read a torogao-motion-clip/2 document (the former
    Python module's format check, verbatim message)."""
    with open(path, "r", encoding="utf-8") as handle:
        doc = json.load(handle)
    if doc.get("format") != "torogao-motion-clip/2":
        raise BenchError(
            "{} is not a torogao-motion-clip/2 "
            "document".format(path))
    return doc


def _run_blendanim(args):
    proc = subprocess.run([_blendanim()] + args,
                          capture_output=True)
    if proc.returncode != 0:
        raise BenchError(proc.stderr.decode(
            "utf-8", "replace").strip()[:400])
    return proc.stdout.decode("utf-8", "replace")


def _glb_path(context):
    scene = context.scene
    if not scene.torogao_glb_path:
        raise BenchError("set the rig's GLB of record first")
    return bpy.path.abspath(scene.torogao_glb_path)


def _rig(context):
    scene = context.scene
    if not scene.torogao_hierarchy_path:
        raise BenchError("set the hierarchy definition first")
    return _rig_identity(
        bpy.path.abspath(scene.torogao_hierarchy_path))


def _armature(context):
    arm = context.scene.torogao_armature
    if arm is None or arm.type != "ARMATURE":
        raise BenchError("set the rig armature first")
    return arm


def _body(context):
    return context.scene.torogao_body


def _temp_json(value, suffix):
    handle, path = tempfile.mkstemp(
        suffix=suffix, prefix="torogao-bench-")
    with os.fdopen(handle, "w") as fh:
        json.dump(value, fh)
    return path


def _export_scene(context):
    """The neutral scene document for the live scene."""
    return _temp_json(
        bridge.export_doc(_armature(context), _body(context)),
        "-scene.json")


def _apply_build(build):
    """Apply a blendanim build document to the live scene:
    construct the actions (points and handles arrive
    computed; they are inserted verbatim), set the stash,
    assign the actions, set quaternion modes, mark assets.
    The same construction the bridge's import mode performs
    headlessly."""
    created = {}
    for baction in build["actions"]:
        action, slot, bag = bridge.new_slotted_action(
            baction["name"], baction["id_type"],
            baction["slot_name"])
        for curve in baction["fcurves"]:
            bridge.write_build_curve(bag, curve)
        if baction.get("stash") is not None:
            action[bridge.STASH_PROP] = baction["stash"]
        created[baction["name"]] = (action, slot)
    # The armature/body of record come from the caller's
    # scene; find them through the build's object names.
    arm_obj = bpy.data.objects.get(build["armature_object"])
    body_obj = bpy.data.objects.get(build["body_object"]) \
        if build.get("body_object") else None
    for name in build.get("quaternion_bones", []):
        if arm_obj is not None and name in arm_obj.pose.bones:
            arm_obj.pose.bones[name].rotation_mode = "QUATERNION"
    for baction in build["actions"]:
        action, slot = created[baction["name"]]
        if baction["id_type"] == "OBJECT" and arm_obj is not None:
            adt = arm_obj.animation_data \
                or arm_obj.animation_data_create()
            adt.action = action
            try:
                adt.action_slot = slot
            except (TypeError, AttributeError):
                pass
        elif baction["id_type"] == "KEY" and body_obj is not None:
            keys_id = body_obj.data.shape_keys
            kdt = keys_id.animation_data \
                or keys_id.animation_data_create()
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
    return arm


def _import_clip(context, filepath, pose=False):
    scene = context.scene
    doc = _load_document(bpy.path.abspath(filepath))
    if doc["rig"] != _rig(context):
        raise BenchError(
            "clip is bound to rig {}, this bench is set "
            "to rig {}".format(doc["rig"], _rig(context)))
    scene_path = _export_scene(context)
    build_path = scene_path.replace("-scene.json", "-build.json")
    try:
        _run_blendanim([
            "clip-to-pose" if pose else "clip-to-action",
            "--clip", bpy.path.abspath(filepath),
            "--scene", scene_path,
            "--glb", _glb_path(context),
            "--out", build_path])
        with open(build_path) as handle:
            build = json.load(handle)
    finally:
        for path in (scene_path, build_path):
            if os.path.exists(path):
                os.unlink(path)
    _apply_build(build)
    return doc


class _FileOp:
    filepath: bpy.props.StringProperty(subtype="FILE_PATH")


class TOROGAO_OT_action_to_clip(bpy.types.Operator, _FileOp):
    bl_idname = "torogao.action_to_clip"
    bl_label = "Action -> Clip"
    bl_description = "Convert the active action (+ shape key action) to a working torogao-motion-clip/2 document"

    def execute(self, context):
        scene = context.scene
        try:
            scene_path = _export_scene(context)
            try:
                args = [
                    "action-to-clip",
                    "--scene", scene_path,
                    "--glb", _glb_path(context),
                    "--name", scene.torogao_clip_name,
                    "--rig", _rig(context),
                    "--session", scene.torogao_session,
                    "--actor", "converter",
                    "--out", bpy.path.abspath(self.filepath)]
                if scene.torogao_loop:
                    args += ["--loop", "{},{}".format(
                        int(scene.frame_start),
                        int(scene.frame_end))]
                out = _run_blendanim(args)
            finally:
                os.unlink(scene_path)
        except (BenchError, OSError) as error:
            self.report({"ERROR"}, str(error))
            return {"CANCELLED"}
        notes = json.loads(out).get("notes", []) \
            if out.strip() else []
        for note in notes:
            self.report({"INFO"}, note)
        doc = _load_document(bpy.path.abspath(self.filepath))
        self.report({"INFO"}, "wrote {} ({} channels)".format(
            self.filepath, len(doc["channels"])))
        return {"FINISHED"}

    def invoke(self, context, event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}


class TOROGAO_OT_clip_to_action(bpy.types.Operator, _FileOp):
    bl_idname = "torogao.clip_to_action"
    bl_label = "Clip -> Action"
    bl_description = "Import a torogao-motion-clip/2 document as Blender actions on the rig"

    def execute(self, context):
        try:
            doc = _import_clip(context, self.filepath)
        except (BenchError, OSError) as error:
            self.report({"ERROR"}, str(error))
            return {"CANCELLED"}
        self.report({"INFO"}, "imported clip {!r}".format(doc["name"]))
        return {"FINISHED"}

    def invoke(self, context, event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}


class TOROGAO_OT_flatten_to_clip(bpy.types.Operator, _FileOp):
    bl_idname = "torogao.flatten_to_clip"
    bl_label = "Flatten NLA -> Clip"
    bl_description = "Sample the evaluated pose (action + NLA stack) at every frame into a clip; the strip layout is recorded in the op log"

    def execute(self, context):
        scene = context.scene
        try:
            arm = _armature(context)
            body = _body(context)
            start, end = int(scene.frame_start), int(scene.frame_end)
            samples = bridge.sample_frames(arm, body, start, end)
            scene_path = _export_scene(context)
            samples_path = _temp_json(samples, "-samples.json")
            try:
                args = [
                    "flatten-samples",
                    "--scene", scene_path,
                    "--samples", samples_path,
                    "--glb", _glb_path(context),
                    "--name", scene.torogao_clip_name,
                    "--rig", _rig(context),
                    "--session", scene.torogao_session,
                    "--actor", "converter",
                    "--out", bpy.path.abspath(self.filepath)]
                if scene.torogao_loop:
                    args += ["--loop", "{},{}".format(start, end)]
                _run_blendanim(args)
            finally:
                os.unlink(scene_path)
                os.unlink(samples_path)
        except (BenchError, OSError) as error:
            self.report({"ERROR"}, str(error))
            return {"CANCELLED"}
        doc = _load_document(bpy.path.abspath(self.filepath))
        self.report({"INFO"}, "wrote flattened clip ({} channels)"
                    .format(len(doc["channels"])))
        return {"FINISHED"}

    def invoke(self, context, event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}


class TOROGAO_OT_clip_to_pose(bpy.types.Operator, _FileOp):
    bl_idname = "torogao.clip_to_pose"
    bl_label = "Clip -> Pose Asset"
    bl_description = "Import a one-frame clip as a pose asset on the rig"

    def execute(self, context):
        try:
            doc = _import_clip(context, self.filepath, pose=True)
        except (BenchError, OSError) as error:
            self.report({"ERROR"}, str(error))
            return {"CANCELLED"}
        self.report({"INFO"}, "pose asset from {!r}".format(doc["name"]))
        return {"FINISHED"}

    def invoke(self, context, event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}


class TOROGAO_OT_freeze_clip(bpy.types.Operator):
    bl_idname = "torogao.freeze_clip"
    bl_label = "Freeze Clip (gate tool)"
    bl_description = "Validate and freeze a working clip with the estate motion-clip-check tool"

    filepath: bpy.props.StringProperty(subtype="FILE_PATH")

    def execute(self, context):
        scene = context.scene
        binary = bpy.path.abspath(scene.torogao_freeze_bin)
        if not binary or not os.path.exists(binary):
            self.report({"ERROR"}, "set the motion-clip-check binary path")
            return {"CANCELLED"}
        src = bpy.path.abspath(self.filepath)
        dst = src.replace(".clip.json", ".frozen.clip.json")
        # The gate tool's freeze grammar: --freeze <compiler>
        # <band> <file>, frozen canonical text on stdout. The
        # compiler stamp names the format's freeze
        # implementation of record (FORMATS.md).
        proc = subprocess.run(
            [binary, "--freeze",
             "torogao-format motion_clip h0 (2026-11-27)",
             "tier2-1e-6", src],
            capture_output=True)
        if proc.returncode != 0:
            self.report({"ERROR"}, "gate tool refused: {}".format(
                proc.stderr.decode("utf-8", "replace").strip()[:400]))
            return {"CANCELLED"}
        with open(dst, "wb") as handle:
            handle.write(proc.stdout)
        self.report({"INFO"}, "frozen -> {}".format(dst))
        return {"FINISHED"}

    def invoke(self, context, event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}


class TOROGAO_OT_export_glb_census(bpy.types.Operator, _FileOp):
    bl_idname = "torogao.export_glb_census"
    bl_label = "Export GLB + Census"
    bl_description = "Export the rig with its active animation as GLB and write the A10.2-shape census beside it"

    def execute(self, context):
        path = bpy.path.abspath(self.filepath)
        bpy.ops.export_scene.gltf(
            filepath=path, export_format="GLB",
            export_animations=True,
            export_animation_mode="ACTIVE_ACTIONS",
            export_frame_step=1)
        try:
            out = _run_blendanim(["census", "--glb", path])
        except (BenchError, OSError) as error:
            self.report({"ERROR"}, str(error))
            return {"CANCELLED"}
        result = json.loads(out)
        with open(path + ".census.json", "w") as handle:
            json.dump(result, handle, indent=2)
        anim = result["animations"][0] if result["animations"] else {}
        self.report({"INFO"},
                    "GLB: {} joints, {} morphs, animation {!r} "
                    "{} channels".format(len(result["joints"]),
                                         len(result["morph_targets"]),
                                         anim.get("name"),
                                         anim.get("channels")))
        return {"FINISHED"}

    def invoke(self, context, event):
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}


class TOROGAO_PT_bench(bpy.types.Panel):
    bl_idname = "TOROGAO_PT_bench"
    bl_label = "Torogao Bench"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Torogao"

    def draw(self, context):
        layout = self.layout
        scene = context.scene
        box = layout.box()
        box.label(text="Rig")
        box.prop(scene, "torogao_armature")
        box.prop(scene, "torogao_body")
        box.prop(scene, "torogao_hierarchy_path")
        box.prop(scene, "torogao_glb_path")
        box = layout.box()
        box.label(text="Clip")
        box.prop(scene, "torogao_clip_name")
        box.prop(scene, "torogao_session")
        box.prop(scene, "torogao_loop")
        row = box.row(align=True)
        row.operator("torogao.action_to_clip")
        row.operator("torogao.clip_to_action")
        row = box.row(align=True)
        row.operator("torogao.flatten_to_clip")
        row.operator("torogao.clip_to_pose")
        box.prop(scene, "torogao_freeze_bin")
        box.operator("torogao.freeze_clip")
        box.operator("torogao.export_glb_census")
        box = layout.box()
        box.label(text="NLA Layers (native data)")
        box.prop(scene, "torogao_nla_action")
        row = box.row(align=True)
        row.operator("torogao.nla_refresh")
        row.operator("torogao.nla_add_strip")
        box.template_list("TOROGAO_UL_nla_strips", "",
                          scene, "torogao_nla_items",
                          scene, "torogao_nla_active_index", rows=4)
        row = box.row(align=True)
        row.operator("torogao.nla_select")
        row.operator("torogao.nla_remove_strip")
        row = box.row(align=True)
        row.operator("torogao.nla_strip_up")
        row.operator("torogao.nla_strip_down")
        row = box.row(align=True)
        row.operator("torogao.nla_track_up")
        row.operator("torogao.nla_track_down")


CLASSES = (
    TOROGAO_OT_action_to_clip,
    TOROGAO_OT_clip_to_action,
    TOROGAO_OT_flatten_to_clip,
    TOROGAO_OT_clip_to_pose,
    TOROGAO_OT_freeze_clip,
    TOROGAO_OT_export_glb_census,
    TOROGAO_PT_bench,
)
