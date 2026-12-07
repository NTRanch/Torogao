#!/usr/bin/env python3
"""extraction-to-build-spec/1 converter (C6; T3/GAP-07 sections added in-tree).

Reads a REAL, already-landed intake/mesh census (read-only) and emits one
build-spec instance conforming to ../schema/extraction-to-build-spec-1.schema.json.

Source of record for this run: the Zenless Zone Zero official-model census
(~/workspace/zenless-models-20261102/census.json, sha256-pinned in the
instance provenance), entry for the character Yanagi — a PMX mesh census
carrying bones (name/position/parent), materials (name/diffuse/surface
count, in render order), morphs (Fac_-mapped names), textures, bbox and
height. No game artefact is opened or modified; the census JSON is the
only input. Deterministic: same census bytes in, byte-identical spec out
(canonical JSON + W-5-style hash binding).

Usage: convert.py <census.json> <model_name_en> <out.json>
Stdlib only.
"""
import hashlib
import json
import math
import re
import sys

FORMAT = "extraction-to-build-spec/1"

# --- T3 / GAP-07 classification rule: layer-name-census/1 ------------------
# Corrective bone = the auxiliary marker or a `corr` prefix; corrective
# shape = an angle-keyed `<joint>_<x>_<y>_<z>` name or a `corr` marker.
# verify.py re-derives the classification by this exact rule, so a spec
# that folds correctives into the base counts is refused by name.
ANGLE_KEYED = re.compile(r"^.+_-?\d+(?:\.\d+)?_-?\d+(?:\.\d+)?_-?\d+(?:\.\d+)?$")


def is_corrective_bone(name):
    return "補助" in name or name.lower().startswith("corr")


def is_corrective_shape(name):
    return bool(ANGLE_KEYED.match(name)) or "corr" in name.lower()


# variation-carrier closed vocabulary (S-A2): carrier -> budget unit.
# Variation never ships as runtime sliders; "slider" is not in the
# vocabulary and verify.py refuses it by name.
VARIATION_UNITS = {"panel": "channels", "kit": "parts",
                   "redraw": "attachments", "deformer-set": "parameters"}


def canon(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def sha(b):
    return hashlib.sha256(b).hexdigest()


# --- material classification (PMX material names, as censused) -------------
FACE = {"颜", "颜2", "口线", "白目", "二重", "目光", "目", "眉睫", "口舌", "齿", "目影"}
BODY = {"体", "首", "肌", "肌2"}
GARMENT = {"裙"}
HAIR = {"髮", "髮+"}
ACCESSORY = {"饰", "头饰", "镜片"}

KIND = {}
for s, k in ((FACE, "face"), (BODY, "body"), (GARMENT, "garment"), (HAIR, "hair"), (ACCESSORY, "accessory")):
    for n in s:
        KIND[n] = k

SEPARATION = {"body": "body", "face": "body", "garment": "garment_shell",
              "hair": "hair_shell", "accessory": "attached", "prop": "attached"}
ANCHOR_BY_KIND = {"face": "頭", "body": "腰", "garment": "腰", "hair": "頭", "accessory": "頭"}
ANCHOR_OVERRIDE = {"首": "首", "饰": "腰"}

# texture-file stem -> material roles it anchors (colour lives in textures;
# every diffuse in this census is measured white — DOSSIER.md §4 of the
# source lane: "colour lives entirely in textures").
TEXTURE_ROLE = {"skin": {"body"}, "hair": {"hair"}, "颜": {"face"}, "体": {"body"}, "髮": {"hair"}}

# foundry-spec stations read from named bones: (bone name(s), station, note)
STATIONS = [
    (("センター",), "root.centre_z", "centre/root bone"),
    (("腰",), "pelvis_cap_z", "waist bone — pelvis/torso section boundary"),
    (("首",), "neck_z", "neck bone — torso_sections top"),
    (("頭",), "head_z", "head bone — face.* reference frame origin"),
    (("左目", "右目"), "face.eye_z", "eye bones, mean of L/R"),
    (("左肩",), "arm.shoulder", "shoulder bone (character-left)"),
    (("左ひじ",), "arm.elbow", "elbow bone (character-left)"),
    (("左手首",), "arm.wrist", "wrist bone (character-left)"),
    (("左足",), "leg.hip", "hip/leg bone (character-left)"),
    (("左ひざ",), "leg.knee", "knee bone (character-left)"),
    (("左足首",), "leg.ankle", "ankle bone (character-left)"),
]


def main():
    census_path, model_en, out_path = sys.argv[1], sys.argv[2], sys.argv[3]
    raw = open(census_path, "rb").read()
    census_sha = sha(raw)
    census = json.loads(raw)
    entries = [e for e in census
               if e.get("model_name_en") == model_en and (e.get("bone_count") or 0) > 100]
    if len(entries) != 1:
        sys.exit(f"REFUSED: expected exactly 1 full character entry for {model_en}, found {len(entries)}")
    e = entries[0]
    height = float(e["height_units"])
    bones = {b["name"]: b for b in e["bones"]}

    # anchors: every censused bone is a named pivot candidate; the spec
    # carries the full set (W-3 named sets only).
    anchors, anchor_id = [], {}
    for i, b in enumerate(e["bones"]):
        aid = f"bone:{i}:{b['name']}"
        anchor_id[b["name"]] = aid
        parent = e["bones"][b["parent"]]["name"] if b.get("parent", -1) >= 0 else None
        anchors.append({
            "anchor_id": aid,
            "source_bone": b["name"],
            "position_native": [float(x) for x in b["pos"]],
            "parent_anchor": anchor_id.get(parent) if parent else None,
            "kind": "root" if b.get("parent", -1) < 0 else "joint",
        })

    # palette / materials + part inventory (material order = PMX render
    # order, so draw_order is derived from the census order, method named).
    tex_by_role = {}
    for t in e["textures"]:
        stem = t.replace("\\", "/").split("/")[-1].rsplit(".", 1)[0].lower()
        for key, roles in TEXTURE_ROLE.items():
            if key in stem:
                for r in roles:
                    tex_by_role.setdefault(r, t)
    palette, parts, anchored_roles = [], [], set()
    for i, m in enumerate(e["materials"]):
        name = m["name"]
        kind = KIND.get(name, "body")
        role = {"face": "face", "body": "skin/body", "garment": "garment",
                "hair": "hair", "accessory": "accessory"}[kind]
        tex = tex_by_role.get(kind)
        is_anchor = bool(tex) and kind not in anchored_roles
        if is_anchor:
            anchored_roles.add(kind)
        palette.append({
            "material_id": f"mat:{i}:{name}",
            "source_name": name,
            "role": role,
            "diffuse_rgba": [float(x) for x in m["diffuse"]],
            "texture_locator": tex if is_anchor else None,
            "palette_anchor": is_anchor,
        })
        anchor_bone = ANCHOR_OVERRIDE.get(name, ANCHOR_BY_KIND[kind])
        parts.append({
            "part_id": f"part:{i}:{name}",
            "kind": kind,
            "source_materials": [name],
            "surface_index_count": int(m["surface_count"]),
            "draw_order": i,
            "draw_order_evidence": "derived",
            "owning_anchor": anchor_id[anchor_bone],
            "separation": SEPARATION[kind],
        })

    stations = []
    for names, station, note in STATIONS:
        got = [bones[n] for n in names if n in bones]
        if not got:
            stations.append({"foundry_station": station, "evidence": "not_extracted",
                             "source": f"bone(s) {names} absent from census"})
            continue
        y = sum(float(b["pos"][1]) for b in got) / len(got)
        stations.append({"foundry_station": station, "ratio_to_height": round(y / height, 6),
                         "evidence": "measured",
                         "source": f"bone {','.join(names)} pos.y={y} / height_units={height} ({note})"})

    # --- T3 / GAP-07 (a): bindpose proportions (S-A1) ----------------------
    # Segments are every parented bone's bindpose-translation length:
    # the euclidean distance between the bone's and its parent's census
    # positions. derived_from is the literal "bindpose-translations";
    # avatar-fed proportions are refused by the verifier by name.
    segments = []
    for b in e["bones"]:
        if b.get("parent", -1) < 0:
            continue
        parent = e["bones"][b["parent"]]
        length = math.dist([float(x) for x in b["pos"]],
                           [float(x) for x in parent["pos"]])
        segments.append({
            "bone": b["name"],
            "parent": parent["name"],
            "length_native": round(length, 6),
            "ratio_to_height": round(length / height, 6),
        })
    ground_y = float(e["bbox_min"][1])
    head_y = float(bones["頭"]["pos"][1])
    head_unit = height - (head_y - ground_y)
    bindpose_proportions = {
        "derived_from": "bindpose-translations",
        "evidence": "derived",
        "method": "segment length = euclidean distance between a bone's and its parent's bindpose translations in the census; head unit = assembled height minus the head bone's height above ground (bbox_min.y)",
        "assembled_height_native": height,
        "ground_native_y": ground_y,
        "head_bone": "頭",
        "head_unit_native": round(head_unit, 6),
        "head_unit_ratio": round(head_unit / height, 6),
        "total_head_units": round(height / head_unit, 6),
        "segments": segments,
    }

    # --- T3 / GAP-07 (b): corrective budget (S-A4 / M-7) -------------------
    # Corrective bones and shapes carry their OWN counts and lists,
    # never folded into the base counts; the verifier re-derives the
    # classification from anchors[] / face-panel names by the same rule.
    corr_bones = sorted({b["name"] for b in e["bones"] if is_corrective_bone(b["name"])})
    morph_names = [(m.get("name_en") or m.get("name") or "") for m in e.get("morphs", [])]
    corr_shapes = sorted({n for n in morph_names if is_corrective_shape(n)})
    corr_shape_count = sum(1 for n in morph_names if is_corrective_shape(n))
    total_shapes = int(e.get("morph_count") or len(morph_names))
    corrective_budget = {
        "method": "layer-name-census/1",
        "evidence": "derived",
        "base_bone_count": len(e["bones"]) - len(corr_bones),
        "corrective_bone_count": len(corr_bones),
        "corrective_bones": corr_bones,
        "base_shape_count": total_shapes - corr_shape_count,
        "corrective_shape_count": corr_shape_count,
        "corrective_shapes": corr_shapes,
        "total_bone_count": len(e["bones"]),
        "total_shape_count": total_shapes,
    }

    # --- T3 / GAP-07 (c): variation carrier (S-A2) --------------------------
    # This census carries expression as a Fac_ morph panel, so the
    # declared carrier is `panel` with budget unit `channels`.
    variation_carrier = {
        "carrier": "panel",
        "budget_unit": VARIATION_UNITS["panel"],
        "budget_count": total_shapes,
        "evidence": "derived",
        "method": "the census's morph inventory is the Fac_ face panel; variation is carried as panel channels, not runtime sliders",
    }

    by_sep = lambda s: [p["part_id"] for p in parts if p["separation"] == s]
    spec = {
        "format": FORMAT,
        "spec_version": 1,
        "subject": {
            "name": e.get("model_name") or model_en,
            "source_title": "Zenless Zone Zero (official MMD model distribution, HoYoverse)",
            "medium_class": "3d-mesh",
            "origin_lane": "ntranch-re",
            "content_label": "sfw-study (source terms: no redistribution, no commercial/adult use — spec carries names, counts and hashes only, no geometry or pixels)",
        },
        "provenance": {
            "census_locator": census_path,
            "census_sha256": census_sha,
            "census_tool": "zenless-models-20261102 pmx census probe (census.json; cross-check set for the D-618 pmx-census prototype, ZENLESS-REPORT.md §3)",
            "entry_locator": f"census.json entry model_name_en={model_en!r}, file={e['file']!r}",
            "geometry_hash": sha(canon(e)),
        },
        "units": {"native": "PMX native units, Y-up (height_units as censused); ratios in proportions are unit-free",
                  "evidence": "measured"},
        "proportions": {"height_native": height, "height_evidence": "measured", "stations": stations},
        "part_inventory": parts,
        "anchors": anchors,
        "palette_materials": palette,
        "face_panel": {
            "morph_count": int(e.get("morph_count") or len(e.get("morphs", []))),
            "evidence": "measured",
            "fac_names_carried": sorted({m["name_en"] for m in e.get("morphs", []) if m.get("name_en", "").startswith("Fac_")}),
        },
        "separation_plan": {
            "body_parts": by_sep("body"),
            "garment_parts": by_sep("garment_shell"),
            "hair_parts": by_sep("hair_shell"),
            "method": "PMX material split is the separation the census carries: body / garment / hair are distinct materials with distinct surface sets, so the donor is already part-separated at material granularity (body-composition/1 donor precondition).",
            "evidence": "derived",
        },
        "physics_summary": {"rigid_body_count": int(e.get("rigid_body_count") or 0), "evidence": "measured"},
        "bindpose_proportions": bindpose_proportions,
        "corrective_budget": corrective_budget,
        "variation_carrier": variation_carrier,
        "gaps": [
            {"field": "palette pixel colours",
             "gap": "colour lives entirely in the source textures (all censused diffuses are white); the census carries texture locators, not pixels — palette colours are not_extracted, anchors bind material->texture instead"},
            {"field": "per-part vertex counts",
             "gap": "census carries per-material surface index counts, not per-material vertex counts"},
            {"field": "hidden-surface completion under garments",
             "gap": "not observable from a census; a creation lane must verify body completeness under garment shells on the artefact itself"},
            {"field": "absolute scale in metres",
             "gap": "PMX native units carry no governed metre conversion in the census; proportions ship as ratios to height and the consumer applies the target character's governed height"},
        ],
    }
    spec["hash_binding"] = {"hash_method": "sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the instance minus hash_binding (W-5 style)",
                            "spec_hash": sha(canon(spec))}
    with open(out_path, "w", encoding="utf-8") as f:
        f.write(json.dumps(spec, indent=1, ensure_ascii=False) + "\n")
    print(f"WROTE {out_path}: parts={len(parts)} anchors={len(anchors)} stations={len(stations)} "
          f"segments={len(segments)} corrective_bones={len(corr_bones)} corrective_shapes={corr_shape_count} "
          f"geometry_hash={spec['provenance']['geometry_hash'][:16]}… spec_hash={spec['hash_binding']['spec_hash'][:16]}…")


if __name__ == "__main__":
    main()
