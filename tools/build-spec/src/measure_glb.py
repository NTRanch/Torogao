#!/usr/bin/env python3
"""T14 / GAP-18 — bindpose-length proportion measurement for GLB rigs (S-A1).

Reads a GLB artefact's OWN skeleton (skin joint node translations,
composed to world bindpose positions through the node hierarchy) and
its OWN mesh geometry. Avatar metadata is never read: glTF asset
metadata is not consulted for any value in the output.

Method (S-A1, as mechanised by T3/GAP-07):
  segment length  = euclidean distance between a joint's and its
                    parent joint's world bindpose translations.
  assembled height = world Y span of the mesh geometry (accessor
                    POSITION min/max, transformed by node world matrices).
  head unit       = assembled top (max Y) minus the head joint's world Y.
  head_unit_ratio = head unit / assembled height.

Independent cross-checks (estate rule 4), tolerances stated BEFORE
measurement (pre-registered in the T14 record):
  X1 height: accessor min/max metadata span vs the span recomputed
     from the decoded POSITION vertex buffer — two independent reads
     of the same geometry; PASS if |delta| <= 1e-3 native units.
  X2 head unit: Y-extent of vertices whose DOMINANT skin joint is the
     head joint (JOINTS_0/WEIGHTS_0 — a data channel independent of
     node translations and of accessor metadata); PASS if the
     relative delta vs the S-A1 ratio is <= 0.30 (the dominant-weight
     span includes the neck blend falloff below the head joint's
     origin, so it is expected to read >= the S-A1 unit).

Degenerate-distribution label (rule 4): if the head joint has no
child joint (single-bone head chain), the ratio is labelled
non-transferable at first recording — it is a property of this
template's head construction, not a portable proportion standard.

Emits (a) a measurements JSON and (b) an extraction-to-build-spec/1
instance whose bindpose_proportions section is validated by the
landed T3 verifier (tools/build-spec/src/verify.py).
Stdlib only. Deterministic: same GLB bytes in, byte-identical out.
"""
import hashlib
import json
import math
import re
import struct
import sys

ANGLE_KEYED = re.compile(r"^.+_-?\d+(?:\.\d+)?_-?\d+(?:\.\d+)?_-?\d+(?:\.\d+)?$")


def is_corrective_bone(name):
    return "補助" in name or name.lower().startswith("corr")


def is_corrective_shape(name):
    return bool(ANGLE_KEYED.match(name)) or "corr" in name.lower()


def canon(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def sha(b):
    return hashlib.sha256(b).hexdigest()


# ---------- minimal GLB reader ----------
CTYPE = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2), 5123: ("H", 2),
         5125: ("I", 4), 5126: ("f", 4)}
NCOMP = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


class GLB:
    def __init__(self, path):
        raw = open(path, "rb").read()
        self.raw = raw
        assert raw[:4] == b"glTF", "not a GLB"
        jlen = struct.unpack_from("<I", raw, 12)[0]
        self.gltf = json.loads(raw[20:20 + jlen])
        off = 20 + jlen
        blen = struct.unpack_from("<I", raw, off)[0]
        self.bin = raw[off + 8:off + 8 + blen]

    def accessor(self, idx):
        a = self.gltf["accessors"][idx]
        bv = self.gltf["bufferViews"][a["bufferView"]]
        start = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
        stride = bv.get("byteStride")
        fmt, sz = CTYPE[a["componentType"]]
        n = NCOMP[a["type"]]
        step = stride or sz * n
        out = []
        for i in range(a["count"]):
            out.append(struct.unpack_from("<" + fmt * n, self.bin, start + i * step))
        return out


# ---------- matrix helpers (column-vector convention, glTF order) ----------
def mat_mul(A, B):
    return [[sum(A[r][k] * B[k][c] for k in range(4)) for c in range(4)] for r in range(4)]


def mat_point(M, p):
    x, y, z = p
    return [M[0][0] * x + M[0][1] * y + M[0][2] * z + M[0][3],
            M[1][0] * x + M[1][1] * y + M[1][2] * z + M[1][3],
            M[2][0] * x + M[2][1] * y + M[2][2] * z + M[2][3]]


def node_local(node):
    if "matrix" in node:
        m = node["matrix"]  # column-major
        return [[m[0], m[4], m[8], m[12]], [m[1], m[5], m[9], m[13]],
                [m[2], m[6], m[10], m[14]], [m[3], m[7], m[11], m[15]]]
    t = node.get("translation", [0.0, 0.0, 0.0])
    q = node.get("rotation", [0.0, 0.0, 0.0, 1.0])
    s = node.get("scale", [1.0, 1.0, 1.0])
    x, y, z, w = q
    R = [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
         [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
         [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]
    return [[R[0][0] * s[0], R[0][1] * s[1], R[0][2] * s[2], t[0]],
            [R[1][0] * s[0], R[1][1] * s[1], R[1][2] * s[2], t[1]],
            [R[2][0] * s[0], R[2][1] * s[1], R[2][2] * s[2], t[2]],
            [0.0, 0.0, 0.0, 1.0]]


def world_matrices(gltf):
    nodes = gltf["nodes"]
    parent = {}
    for i, n in enumerate(nodes):
        for c in n.get("children", []):
            parent[c] = i
    world = {}

    def compute(i):
        if i in world:
            return world[i]
        local = node_local(nodes[i])
        world[i] = mat_mul(compute(parent[i]), local) if i in parent else local
        return world[i]

    for i in range(len(nodes)):
        compute(i)
    return world, parent


def find_head_joint(gltf, joint_nodes):
    for j in joint_nodes:
        name = gltf["nodes"][j].get("name", "")
        low = name.lower()
        if low == "head" or low.endswith(":head") or low.endswith("_head") or name == "頭":
            return j
    return None


def main():
    glb_path, anchor_name, out_measure, out_spec = sys.argv[1:5]
    g = GLB(glb_path)
    gltf = g.gltf
    nodes = gltf["nodes"]
    world, parent = world_matrices(gltf)
    skins = gltf.get("skins", [])
    if not skins:
        sys.exit("REFUSED: no skin in GLB — no bindpose skeleton to measure")
    joint_nodes = list(skins[0]["joints"])
    joint_set = set(joint_nodes)

    def joint_parent(j):
        p = parent.get(j)
        while p is not None and p not in joint_set:
            p = parent.get(p)
        return p

    def wpos(i):
        M = world[i]
        return [M[0][3], M[1][3], M[2][3]]

    # --- geometry span, two independent reads ---
    scene_nodes = set()
    for sc in gltf.get("scenes", []):
        scene_nodes.update(sc.get("nodes", []))
    meta_min = [math.inf] * 3
    meta_max = [-math.inf] * 3
    vert_min = [math.inf] * 3
    vert_max = [-math.inf] * 3
    head = find_head_joint(gltf, joint_nodes)
    head_dom_min = math.inf
    head_dom_max = -math.inf
    morph_instances = []   # (mesh_name, target_name) per morph instance
    for ni, node in enumerate(nodes):
        if "mesh" not in node:
            continue
        mesh = gltf["meshes"][node["mesh"]]
        M = world[ni]
        for prim in mesh["primitives"]:
            acc = gltf["accessors"][prim["attributes"]["POSITION"]]
            corners = []
            for cx in (acc["min"][0], acc["max"][0]):
                for cy in (acc["min"][1], acc["max"][1]):
                    for cz in (acc["min"][2], acc["max"][2]):
                        corners.append(mat_point(M, [cx, cy, cz]))
            for p in corners:
                for k in range(3):
                    meta_min[k] = min(meta_min[k], p[k])
                    meta_max[k] = max(meta_max[k], p[k])
            pos = g.accessor(prim["attributes"]["POSITION"])
            joints_a = weights_a = None
            if head is not None and "JOINTS_0" in prim["attributes"] and "WEIGHTS_0" in prim["attributes"]:
                joints_a = g.accessor(prim["attributes"]["JOINTS_0"])
                weights_a = g.accessor(prim["attributes"]["WEIGHTS_0"])
            for vi, v in enumerate(pos):
                p = mat_point(M, list(v))
                for k in range(3):
                    vert_min[k] = min(vert_min[k], p[k])
                    vert_max[k] = max(vert_max[k], p[k])
                if joints_a is not None:
                    js, ws = joints_a[vi], weights_a[vi]
                    dom = max(range(4), key=lambda t: ws[t])
                    if joint_nodes[js[dom]] == head:
                        head_dom_min = min(head_dom_min, p[1])
                        head_dom_max = max(head_dom_max, p[1])
        for tname in (mesh.get("extras", {}).get("targetNames") or
                      gltf.get("extras", {}).get("targetNames") or []):
            pass
        # morph target names: glTF carries them in mesh.extras.targetNames
        tnames = mesh.get("extras", {}).get("targetNames", [])
        for prim in mesh["primitives"]:
            for ti in range(len(prim.get("targets", []))):
                morph_instances.append(tnames[ti] if ti < len(tnames) else f"target{ti}")

    height_meta = meta_max[1] - meta_min[1]
    height_vert = vert_max[1] - vert_min[1]
    ground_y = vert_min[1]
    top_y = vert_max[1]

    # --- skeleton segments from world bindpose translations ---
    anchors, anchor_id = [], {}
    for i, j in enumerate(joint_nodes):
        name = nodes[j].get("name", f"joint{j}")
        aid = f"bone:{i}:{name}"
        anchor_id[j] = aid
    for i, j in enumerate(joint_nodes):
        name = nodes[j].get("name", f"joint{j}")
        jp = joint_parent(j)
        anchors.append({
            "anchor_id": anchor_id[j],
            "source_bone": name,
            "position_native": [round(x, 6) for x in wpos(j)],
            "parent_anchor": anchor_id[jp] if jp is not None else None,
            "kind": "root" if jp is None else "joint",
        })
    pos_by_name = {a["source_bone"]: a["position_native"] for a in anchors}
    name_by_node = {j: nodes[j].get("name", f"joint{j}") for j in joint_nodes}
    segments = []
    for j in joint_nodes:
        jp = joint_parent(j)
        if jp is None:
            continue
        length = math.dist(wpos(j), wpos(jp))
        segments.append({
            "bone": name_by_node[j],
            "parent": name_by_node[jp],
            "length_native": round(length, 6),
            "ratio_to_height": round(length / height_vert, 6),
        })

    # foundry stations from named joints (schema requires a non-empty
    # stations list; ratios are (world Y - ground) / assembled height)
    STATION_MAP = [
        (("mixamorig:Hips", "腰"), "pelvis_cap_z", "hips joint — pelvis/torso boundary"),
        (("mixamorig:Neck", "首"), "neck_z", "neck joint — torso_sections top"),
        (("mixamorig:Head", "頭"), "head_z", "head joint — face.* reference frame origin"),
        (("mixamorig:LeftEye", "mixamorig:RightEye", "左目", "右目"), "face.eye_z", "eye joints, mean of L/R"),
        (("mixamorig:LeftArm", "左肩"), "arm.shoulder", "shoulder joint (character-left)"),
        (("mixamorig:LeftForeArm", "左ひじ"), "arm.elbow", "elbow joint (character-left)"),
        (("mixamorig:LeftHand", "左手首"), "arm.wrist", "wrist joint (character-left)"),
        (("mixamorig:LeftUpLeg", "左足"), "leg.hip", "hip/leg joint (character-left)"),
        (("mixamorig:LeftLeg", "左ひざ"), "leg.knee", "knee joint (character-left)"),
        (("mixamorig:LeftFoot", "左足首"), "leg.ankle", "ankle joint (character-left)"),
    ]
    stations = []
    for names, station, note in STATION_MAP:
        got = [pos_by_name[n] for n in names if n in pos_by_name]
        if not got:
            stations.append({"foundry_station": station, "evidence": "not_extracted",
                             "source": f"joint(s) {names} absent from skin"})
            continue
        y = sum(p[1] for p in got) / len(got)
        stations.append({"foundry_station": station,
                         "ratio_to_height": round((y - ground_y) / height_vert, 6),
                         "evidence": "measured",
                         "source": f"joint {','.join(n for n in names if n in pos_by_name)} world y={y:.6f} ({note})"})

    head_name = name_by_node[head] if head is not None else None
    head_y = wpos(head)[1] if head is not None else None
    head_children = [name_by_node[j] for j in joint_nodes
                     if head is not None and joint_parent(j) == head]
    head_unit = (top_y - head_y) if head is not None else None
    ratio = (head_unit / height_vert) if head_unit else None
    head_dom_span = (head_dom_max - head_dom_min) if head_dom_max > head_dom_min else None
    head_dom_ratio = (head_dom_span / height_vert) if head_dom_span else None

    x1_delta = abs(height_meta - height_vert)
    x2_rel = (abs(head_dom_ratio - ratio) / ratio) if (head_dom_ratio and ratio) else None

    degenerate = head is not None and len(head_children) == 0
    measure = {
        "anchor": anchor_name,
        "artefact": glb_path,
        "artefact_sha256": sha(g.raw),
        "joint_count": len(joint_nodes),
        "segment_count": len(segments),
        "head_bone": head_name,
        "head_children": head_children,
        "head_chain_degenerate_single_bone": degenerate,
        "transferability": ("non-transferable (rule 4): single-bone head chain — "
                            "ratio is a property of this template's head construction"
                            if degenerate else "not labelled degenerate"),
        "assembled_height_native": round(height_vert, 6),
        "height_accessor_meta": round(height_meta, 6),
        "x1_height_delta": round(x1_delta, 6),
        "x1_verdict": "PASS" if x1_delta <= 1e-3 else "FAIL",
        "ground_native_y": round(ground_y, 6),
        "head_world_y": round(head_y, 6) if head_y is not None else None,
        "head_unit_native": round(head_unit, 6) if head_unit else None,
        "head_unit_ratio": round(ratio, 6) if ratio else None,
        "total_head_units": round(height_vert / head_unit, 6) if head_unit else None,
        "x2_head_dominant_span": round(head_dom_span, 6) if head_dom_span else None,
        "x2_head_dominant_ratio": round(head_dom_ratio, 6) if head_dom_ratio else None,
        "x2_rel_delta": round(x2_rel, 6) if x2_rel is not None else None,
        "x2_verdict": ("PASS" if (x2_rel is not None and x2_rel <= 0.30)
                       else ("NOT RUN" if x2_rel is None else "FAIL")),
        "morph_instance_count": len(morph_instances),
    }

    # --- build-spec/1 instance (proportion section of record) ---
    corr_bones = sorted({a["source_bone"] for a in anchors if is_corrective_bone(a["source_bone"])})
    fac_names = sorted({n for n in morph_instances if n.startswith("Fac_")})
    # the T3 verifier re-derives corrective shapes from face_panel.
    # fac_names_carried, so the budget's named set is taken from there;
    # the count is over morph instances carrying those names.
    corr_shape_names = sorted({n for n in fac_names if is_corrective_shape(n)})
    corr_shape_count = sum(1 for n in morph_instances if n in corr_shape_names)
    total_shapes = len(morph_instances)
    root_anchor = anchors[0]["anchor_id"] if anchors else None
    parts, palette = [], []
    for i, node in enumerate(nodes):
        if "mesh" not in node:
            continue
        mesh = gltf["meshes"][node["mesh"]]
        parts.append({
            "part_id": f"part:{i}:{mesh.get('name', node.get('name', 'mesh'))}",
            "kind": "body",
            "source_materials": [mesh.get("name", "")],
            "surface_index_count": 0,
            "draw_order": i,
            "draw_order_evidence": "derived",
            "owning_anchor": root_anchor,
            "separation": "body",
        })
    for i, m in enumerate(gltf.get("materials", [])):
        bc = (m.get("pbrMetallicRoughness", {}).get("baseColorFactor")
              or [1.0, 1.0, 1.0, 1.0])
        palette.append({
            "material_id": f"mat:{i}:{m.get('name', 'material')}",
            "source_name": m.get("name", "material"),
            "role": "skin/body",
            "diffuse_rgba": [float(x) for x in bc],
            "texture_locator": None,
            "palette_anchor": i == 0,
        })
    if not palette:
        palette.append({"material_id": "mat:0:none", "source_name": "none",
                        "role": "skin/body", "diffuse_rgba": [1.0, 1.0, 1.0, 1.0],
                        "texture_locator": None, "palette_anchor": True})
    spec = {
        "format": "extraction-to-build-spec/1",
        "spec_version": 1,
        "subject": {
            "name": anchor_name,
            "source_title": "estate rig of record (MoonDeep / finish programme)",
            "medium_class": "3d-mesh",
            "origin_lane": "bindpose-proportions-t14",
            "content_label": "sfw-study (spec carries names, counts and hashes only, no geometry or pixels)",
        },
        "provenance": {
            "census_locator": glb_path,
            "census_sha256": measure["artefact_sha256"],
            "census_tool": "measure_glb.py (T14/GAP-18): GLB skin joints + POSITION/JOINTS_0/WEIGHTS_0 accessors, stdlib",
            "entry_locator": f"GLB skin 0, {len(joint_nodes)} joints",
            "geometry_hash": sha(canon({"sha256": measure["artefact_sha256"],
                                        "joints": [name_by_node[j] for j in joint_nodes]})),
        },
        "units": {"native": "glTF metres, Y-up; ratios unit-free", "evidence": "measured"},
        "proportions": {"height_native": round(height_vert, 6), "height_evidence": "measured",
                        "stations": stations},
        "part_inventory": parts,
        "anchors": anchors,
        "palette_materials": palette,
        "face_panel": {"morph_count": total_shapes, "evidence": "measured",
                       "fac_names_carried": fac_names},
        "separation_plan": {
            "body_parts": [p["part_id"] for p in parts],
            "garment_parts": [], "hair_parts": [],
            "method": "T14 proportion pass only: parts are the GLB meshes, separation not re-derived in this lane",
            "evidence": "derived",
        },
        "physics_summary": {"rigid_body_count": 0, "evidence": "measured"},
        "bindpose_proportions": {
            "derived_from": "bindpose-translations",
            "evidence": "derived",
            "method": "segment length = euclidean distance between a joint's and its parent joint's world bindpose translations (node hierarchy composed from the GLB itself); head unit = assembled height (world POSITION span) minus the head joint's world height above ground",
            "assembled_height_native": round(height_vert, 6),
            "ground_native_y": round(ground_y, 6),
            "head_bone": head_name,
            "head_unit_native": round(head_unit, 6) if head_unit else None,
            "head_unit_ratio": round(ratio, 6) if ratio else None,
            "total_head_units": round(height_vert / head_unit, 6) if head_unit else None,
            "segments": segments,
        },
        "corrective_budget": {
            "method": "layer-name-census/1",
            "evidence": "derived",
            "base_bone_count": len(anchors) - len(corr_bones),
            "corrective_bone_count": len(corr_bones),
            "corrective_bones": corr_bones,
            "base_shape_count": total_shapes - corr_shape_count,
            "corrective_shape_count": corr_shape_count,
            "corrective_shapes": corr_shape_names,
            "total_bone_count": len(anchors),
            "total_shape_count": total_shapes,
        },
        "variation_carrier": {
            "carrier": "panel",
            "budget_unit": "channels",
            "budget_count": total_shapes,
            "evidence": "derived",
            "method": "the GLB's morph inventory is the Fac_ face panel; variation is carried as panel channels, not runtime sliders",
        },
        "gaps": [
            {"field": "per-part vertex counts",
             "gap": "not carried by this proportion pass; part surface counts recorded as 0 in part_inventory"},
        ],
    }
    spec["hash_binding"] = {"hash_method": "sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the instance minus hash_binding (W-5 style)",
                            "spec_hash": sha(canon(spec))}
    with open(out_measure, "w", encoding="utf-8") as f:
        f.write(json.dumps(measure, indent=1, ensure_ascii=False) + "\n")
    with open(out_spec, "w", encoding="utf-8") as f:
        f.write(json.dumps(spec, indent=1, ensure_ascii=False) + "\n")
    print(f"{anchor_name}: joints={len(joint_nodes)} segments={len(segments)} "
          f"height={height_vert:.6f} meta={height_meta:.6f} x1={x1_delta:.2e} "
          f"head={head_name} head_unit={head_unit} ratio={ratio} "
          f"x2_span={head_dom_span} x2_rel={x2_rel} degenerate={degenerate}")


if __name__ == "__main__":
    main()
