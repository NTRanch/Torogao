# sim_scenes.py - sim-to-freeze test scenes (Lane R3, 2026-12-04)
# Runs INSIDE the official Blender 5.3.0 build only.
# Modes (after --):  build <cloth|flip> <workdir>   -> saves the .blend scene
#                    bake  <cloth|flip> <workdir>   -> opens scene, runs the sim,
#                                                      writes samples JSON
# Determinism discipline: factory-startup, fixed settings from the class
# preset JSON (presets/ in the tool tree), no random sources except the
# solver's own seeded internals; SIM2FREEZE_THREADS env optionally pins
# the render thread count (the f48-divergence cure probe).
import bpy, json, math, os, sys
from mathutils import Vector, Quaternion

FRAMES = list(range(1, 62))          # sim frames 1..61 -> clip frames 0..60
FPS = 24

PRESET_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "presets")

def load_preset(name):
    """Read a class preset JSON from presets/ (F2: builders READ presets;
    no solver setting lives hardcoded in this file any more)."""
    with open(os.path.join(PRESET_DIR, name)) as fh:
        return json.load(fh)

def cloth_pairs():
    p = load_preset("preset-torogao-cloth-flag-ch1.json")
    cs = p["cloth_settings"]
    if os.environ.get("SIM2FREEZE_PERTURB"):
        cs = dict(cs); cs["bending_stiffness"] = p["perturb_control"]["bending_stiffness"]
    order = ["quality", "mass", "tension_stiffness", "compression_stiffness",
             "shear_stiffness", "bending_stiffness", "pin_stiffness",
             "air_damping", "vertex_group_mass"]
    return p, [(k, cs[k]) for k in order]

def flip_pairs():
    p = load_preset("preset-torogao-flip-viscous-ch1.json")
    ds = p["domain_settings"]
    visc = 0.08 if os.environ.get("SIM2FREEZE_PERTURB") else ds["viscosity_value_LIVE_API"]
    pairs = [("domain_type", ds["domain_type"]), ("simulation_method", ds["simulation_method"]),
             ("flip_ratio", ds["flip_ratio"]),
             ("resolution_max", 32),  # test-scale override: preset carries production res 50; R3 bound is res 32
             ("use_adaptive_timesteps", ds["use_adaptive_timesteps"]),
             ("timesteps_min", ds["timesteps_min"]), ("timesteps_max", ds["timesteps_max"]),
             ("cfl_condition", ds["cfl_condition"]), ("use_viscosity", ds["use_viscosity"]),
             ("viscosity_value", visc), ("surface_tension", ds["surface_tension"]),
             ("use_mesh", ds["use_mesh"]), ("mesh_generator", ds["mesh_generator"]),
             ("particle_number", ds["particle_number"]), ("particle_radius", ds["particle_radius"]),
             ("particle_randomness", ds["particle_randomness"])]
    fs = p["flow_settings"]
    flow = [("flow_type", fs["flow_type"]), ("flow_behavior", fs["flow_behavior"]),
            ("use_inflow", True), ("use_initial_velocity", fs["use_initial_velocity"])]
    return p, pairs, flow

def argv():
    a = sys.argv[sys.argv.index("--") + 1:]
    return a[0], a[1], a[2]

def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    sc.render.fps = FPS
    sc.frame_start, sc.frame_end = 1, 61
    threads = int(os.environ.get("SIM2FREEZE_THREADS", "0"))
    if threads > 0:
        sc.render.threads_mode = 'FIXED'
        sc.render.threads = threads
    return sc

def setprops(obj, pairs, applied, label):
    for name, val in pairs:
        if hasattr(obj, name):
            try:
                setattr(obj, name, val)
                applied[f"{label}.{name}"] = val
            except Exception as e:
                applied[f"{label}.{name}"] = f"ERROR {e}"
        else:
            applied[f"{label}.{name}"] = "ABSENT-IN-5.3"

# ---------------------------------------------------------------- cloth
def build_cloth(wd):
    sc = reset_scene()
    preset, pairs = cloth_pairs()
    sc.gravity = tuple(preset["scene"]["gravity"])   # tilted OUT of the sheet plane (XZ) = pendulum excitation
    applied = {"scene.gravity": list(preset["scene"]["gravity"]),
               "preset.file": "presets/preset-torogao-cloth-flag-ch1.json"}
    n, w, ztop, zbot = 10, 0.6, 1.2, 0.3
    verts, faces = [], []
    for r in range(n + 1):
        for c in range(n + 1):
            verts.append((-w/2 + w*c/n, 0.0, ztop - (ztop-zbot)*r/n))
    for r in range(n):
        for c in range(n):
            a = r*(n+1)+c; b = a+1; d = a+n+1; e = d+1
            faces.append((a, d, e, b))
    mesh = bpy.data.meshes.new("FlagMesh")
    mesh.from_pydata(verts, [], faces); mesh.update()
    obj = bpy.data.objects.new("FlagCloth", mesh)
    bpy.context.collection.objects.link(obj)
    pin = obj.vertex_groups.new(name="Pin")
    pin.add([i for i, v in enumerate(verts) if abs(v[2]-ztop) < 1e-9], 1.0, 'REPLACE')
    mod = obj.modifiers.new("Cloth", 'CLOTH')
    s = mod.settings
    setprops(s, pairs, applied, "cloth.settings")
    pc = mod.point_cache
    pc.frame_start, pc.frame_end = 1, 61
    path = os.path.join(wd, "scenes", "sim2freeze-cloth-flag.blend")
    bpy.ops.wm.save_as_mainfile(filepath=path)
    json.dump(applied, open(os.path.join(wd, "out", "cloth-applied.json"), "w"), indent=1, sort_keys=True)
    print("BUILT", path)

def arc_quat(rest, d):
    return rest.rotation_difference(d.normalized())

def bake_cloth(wd):
    bpy.ops.wm.open_mainfile(filepath=os.path.join(wd, "scenes", "sim2freeze-cloth-flag.blend"))
    sc = bpy.context.scene
    threads = int(os.environ.get("SIM2FREEZE_THREADS", "0"))
    if threads > 0:
        sc.render.threads_mode = 'FIXED'; sc.render.threads = threads
    obj = bpy.data.objects["FlagCloth"]
    # EXPLICIT SOLVER HALT / FINALIZE (F2 cure of trial remainder R2; the
    # stop-king solver-halt shape, mechanism only - that title is S3
    # EXCLUDED): bake the cloth point cache to completion and verify it
    # BEFORE any sampling; the sampling loop below reads only the baked
    # cache. Sampling a live solver is impossible in this path: the
    # is_baked assertion fires first.
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    with bpy.context.temp_override(object=obj, active_object=obj, selected_objects=[obj]):
        bpy.ops.ptcache.bake_all(bake=True)
    cache_baked = obj.modifiers["Cloth"].point_cache.is_baked
    assert cache_baked, "solver halt refused: point cache not baked after ptcache.bake_all"
    rest = [Vector(v.co) for v in obj.data.vertices]
    def nearest(x, z):
        return min(range(len(rest)), key=lambda i: (rest[i].x-x)**2 + (rest[i].z-z)**2)
    i_top, i_mid, i_tip, i_sag = nearest(0, 1.2), nearest(0, 0.75), nearest(0, 0.3), nearest(0, 0.525)
    rest_down = Vector((0, 0, -1))
    frames = []
    dg = bpy.context.evaluated_depsgraph_get()
    for f in FRAMES:
        sc.frame_set(f)
        dg = bpy.context.evaluated_depsgraph_get()
        ev = obj.evaluated_get(dg)
        vs = [ev.matrix_world @ v.co for v in ev.data.vertices]
        p_top, p_mid, p_tip, p_sag = vs[i_top], vs[i_mid], vs[i_tip], vs[i_sag]
        q1 = arc_quat(rest_down, p_mid - p_top)
        q2w = arc_quat(rest_down, p_tip - p_mid)
        q2 = q1.inverted() @ q2w
        # sag: distance of the row-7 marker from the mid->tip segment line
        seg = p_tip - p_mid
        t = max(0.0, min(1.0, (p_sag - p_mid).dot(seg) / seg.length_squared)) if seg.length_squared > 0 else 0.0
        sag = ((p_mid + seg * t) - p_sag).length
        frames.append({"frame": f - 1,
                       "channels": {"ClothMid.rotation": [q1.x, q1.y, q1.z, q1.w],
                                    "ClothTip.rotation": [q2.x, q2.y, q2.z, q2.w],
                                    "ClothSag.value": [sag]}})
    out = {"class": "cloth", "rate": {"num": FPS, "den": 1}, "frames": frames,
           "solver_finalized": f"ptcache.bake_all completed before sampling; point_cache.is_baked={cache_baked}; sampling read the baked cache only",
           "point_cache_is_baked": cache_baked,
           "markers_local": {"top": i_top, "mid": i_mid, "tip": i_tip, "sag": i_sag}}
    json.dump(out, open(os.path.join(wd, "out", "cloth-samples.json"), "w"))
    print("BAKED cloth frames", len(frames))

# ---------------------------------------------------------------- flip
def build_flip(wd):
    sc = reset_scene()
    sc.gravity = (0.0, 0.0, -9.81)
    applied = {}
    bpy.ops.mesh.primitive_cube_add(size=2.0, location=(0, 0, 1.0))
    dom = bpy.context.active_object; dom.name = "FlipDomain"
    mod = dom.modifiers.new("Fluid", 'FLUID'); mod.fluid_type = 'DOMAIN'
    ds = mod.domain_settings
    preset, dpairs, fpairs = flip_pairs()
    applied["preset.file"] = "presets/preset-torogao-flip-viscous-ch1.json"
    applied["preset.resolution_max_note"] = "test-scale 32 (preset production value 50); R3 bound"
    setprops(ds, dpairs + [("cache_directory", os.path.join(wd, "cache", "flip-" + os.environ.get("SIM2FREEZE_TAG", "run"))),
                  ("cache_data_format", 'UNI'), ("cache_mesh_format", 'BOBJECT')],
             applied, "fluid.domain")
    bpy.ops.mesh.primitive_uv_sphere_add(radius=0.22, location=(-0.4, -0.4, 1.6))
    src = bpy.context.active_object; src.name = "FlipSource"
    fm = src.modifiers.new("Fluid", 'FLUID'); fm.fluid_type = 'FLOW'
    fs = fm.flow_settings
    setprops(fs, fpairs, applied, "fluid.flow")
    path = os.path.join(wd, "scenes", "sim2freeze-flip-buoy.blend")
    bpy.ops.wm.save_as_mainfile(filepath=path)
    json.dump(applied, open(os.path.join(wd, "out", "flip-applied.json"), "w"), indent=1, sort_keys=True)
    print("BUILT", path)

PROBES = [(0.1, 0.1), (0.35, 0.1), (-0.15, 0.1), (0.1, 0.35), (0.1, -0.15)]

def surface_z(vs, px, py, r=0.35):
    cand = [v.z for v in vs if (v.x-px)**2 + (v.y-py)**2 <= r*r]
    return max(cand) if cand else None

def bake_flip(wd):
    bpy.ops.wm.open_mainfile(filepath=os.path.join(wd, "scenes", "sim2freeze-flip-buoy.blend"))
    sc = bpy.context.scene
    threads = int(os.environ.get("SIM2FREEZE_THREADS", "0"))
    if threads > 0:
        sc.render.threads_mode = 'FIXED'; sc.render.threads = threads
    dom = bpy.data.objects["FlipDomain"]
    bpy.context.view_layer.objects.active = dom
    dom.select_set(True)
    with bpy.context.temp_override(object=dom, active_object=dom, selected_objects=[dom]):
        bpy.ops.fluid.bake_data()
        bpy.ops.fluid.bake_mesh()
    frames = []
    for f in FRAMES:
        sc.frame_set(f)
        dg = bpy.context.evaluated_depsgraph_get()
        ev = dom.evaluated_get(dg)
        vs = [ev.matrix_world @ v.co for v in ev.data.vertices]
        zs = [surface_z(vs, px, py) for (px, py) in PROBES]
        wet = zs[0] is not None
        z0 = zs[0] if wet else 0.02
        zx = [z for z in (zs[1], zs[2]) if z is not None]
        zy = [z for z in (zs[3], zs[4]) if z is not None]
        dzdx = ((zs[1] or z0) - (zs[2] or z0)) / 0.5 if len(zx) == 2 else 0.0
        dzdy = ((zs[3] or z0) - (zs[4] or z0)) / 0.5 if len(zy) == 2 else 0.0
        n = Vector((-dzdx, -dzdy, 1.0)).normalized()
        q = Vector((0, 0, 1)).rotation_difference(n)
        frames.append({"frame": f - 1, "verts": len(vs), "wet": wet,
                       "channels": {"Buoy.translation": [PROBES[0][0], PROBES[0][1], z0 + 0.02],
                                    "Buoy.rotation": [q.x, q.y, q.z, q.w]}})
    out = {"class": "flip", "rate": {"num": FPS, "den": 1}, "frames": frames}
    json.dump(out, open(os.path.join(wd, "out", "flip-samples.json"), "w"))
    print("BAKED flip frames", len(frames), "verts f61:", frames[-1]["verts"])

if __name__ == "__main__":
    mode, cls, wd = argv()
    os.makedirs(os.path.join(wd, "out"), exist_ok=True)
    os.makedirs(os.path.join(wd, "scenes"), exist_ok=True)
    os.makedirs(os.path.join(wd, "cache", "flip"), exist_ok=True)
    {("build", "cloth"): build_cloth, ("bake", "cloth"): bake_cloth,
     ("build", "flip"): build_flip, ("bake", "flip"): bake_flip}[(mode, cls)](wd)
