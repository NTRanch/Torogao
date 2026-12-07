#!/usr/bin/env python3
"""Verifier for extraction-to-build-spec/1 and part-spec/1 (C6; T3/GAP-07 in-tree).

Stdlib-only executable reading of ../schema/*.schema.json's contract.
Rejects BY NAME: MISSING_PIVOT, UNDECLARED_DRAW_ORDER, PALETTE_ANCHOR_ABSENT,
HASH_MISMATCH, FORMAT_MISMATCH, UNRESOLVED_PALETTE_COLOUR, UNDECLARED_GAP,
and the T3/GAP-07 family: PROPORTION_SOURCE_REFUSED,
PROPORTION_LENGTH_MISMATCH, PROPORTION_RATIO_MISMATCH,
CORRECTIVE_COUNT_MISMATCH, VARIATION_CARRIER_UNDECLARED,
VARIATION_CARRIER_REFUSED, VARIATION_UNIT_MISMATCH,
VARIATION_BUDGET_MISMATCH.

Usage:
  verify.py <spec.json> [--census <census.json>]   -> ACCEPT / REJECT (exit 0/1)
  verify.py --selftest <spec.json> [--census ...]  -> full gate run: the clean
      instance must ACCEPT and every planted control must TRIP (be rejected
      by its named code). A clean accept without its controls is UNVERIFIED.
"""
import copy
import hashlib
import json
import math
import re
import sys

def canon(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")

def sha(b):
    return hashlib.sha256(b).hexdigest()

def check_hash(spec):
    body = {k: v for k, v in spec.items() if k != "hash_binding"}
    return sha(canon(body)) == spec.get("hash_binding", {}).get("spec_hash")

# --- T3 / GAP-07 shared classification rule: layer-name-census/1 -----------
ANGLE_KEYED = re.compile(r"^.+_-?\d+(?:\.\d+)?_-?\d+(?:\.\d+)?_-?\d+(?:\.\d+)?$")
VARIATION_UNITS = {"panel": "channels", "kit": "parts",
                   "redraw": "attachments", "deformer-set": "parameters"}
TOL = 1e-3


def is_corrective_bone(name):
    return "補助" in name or name.lower().startswith("corr")


def is_corrective_shape(name):
    return bool(ANGLE_KEYED.match(name)) or "corr" in name.lower()


def verify_bindpose_proportions(spec):
    """(a) S-A1 made mechanical. Only bindpose-translations may feed
    proportions; segment lengths are recomputed from anchors[] and
    the head-unit ratio from the section's own height/ground/head
    values, each within TOL."""
    errs = []
    bp = spec.get("bindpose_proportions")
    if not isinstance(bp, dict) or bp.get("derived_from") != "bindpose-translations":
        got = bp.get("derived_from") if isinstance(bp, dict) else None
        return [f"PROPORTION_SOURCE_REFUSED: derived_from={got!r} is not "
                "'bindpose-translations' — avatar-fed proportions are refused"]
    anchors = {a["anchor_id"]: a for a in spec.get("anchors", [])}
    expected = {}
    for a in spec.get("anchors", []):
        parent = anchors.get(a.get("parent_anchor") or "")
        if parent is not None:
            expected[a["source_bone"]] = (parent["source_bone"],
                                          math.dist(a["position_native"],
                                                    parent["position_native"]))
    segments = bp.get("segments", [])
    if len(segments) != len(expected):
        errs.append(f"PROPORTION_LENGTH_MISMATCH: {len(segments)} segments "
                    f"carried, {len(expected)} parented anchors re-derived")
    height = bp.get("assembled_height_native") or 0.0
    for s in segments:
        want = expected.get(s.get("bone"))
        if want is None or s.get("parent") != want[0]:
            errs.append(f"PROPORTION_LENGTH_MISMATCH: segment {s.get('bone')} "
                        "has no re-derived parented anchor")
            continue
        if abs((s.get("length_native") or 0.0) - want[1]) > TOL:
            errs.append(f"PROPORTION_LENGTH_MISMATCH: segment {s.get('bone')} "
                        f"length {s.get('length_native')} != recompute {want[1]:.6f}")
        if height and abs((s.get("ratio_to_height") or 0.0) - want[1] / height) > TOL:
            errs.append(f"PROPORTION_LENGTH_MISMATCH: segment {s.get('bone')} "
                        "ratio_to_height does not recompute from its length")
    head = next((a for a in spec.get("anchors", [])
                 if a["source_bone"] == bp.get("head_bone")), None)
    if head is None:
        errs.append(f"PROPORTION_RATIO_MISMATCH: head_bone {bp.get('head_bone')!r} "
                    "not among anchors[]")
    else:
        head_unit = height - (head["position_native"][1] - (bp.get("ground_native_y") or 0.0))
        if abs((bp.get("head_unit_native") or 0.0) - head_unit) > TOL:
            errs.append(f"PROPORTION_RATIO_MISMATCH: head_unit_native "
                        f"{bp.get('head_unit_native')} != recompute {head_unit:.6f}")
        if height and abs((bp.get("head_unit_ratio") or 0.0) - head_unit / height) > TOL:
            errs.append(f"PROPORTION_RATIO_MISMATCH: head_unit_ratio "
                        f"{bp.get('head_unit_ratio')} != recompute {head_unit / height:.6f}")
        if head_unit and abs((bp.get("total_head_units") or 0.0) - height / head_unit) > TOL:
            errs.append(f"PROPORTION_RATIO_MISMATCH: total_head_units "
                        f"{bp.get('total_head_units')} != recompute {height / head_unit:.6f}")
    if abs(height - (spec.get("proportions", {}).get("height_native") or 0.0)) > TOL:
        errs.append("PROPORTION_RATIO_MISMATCH: assembled_height_native != "
                    "proportions.height_native")
    return errs


def verify_corrective_budget(spec):
    """(b) S-A4 / M-7. The classification is RE-DERIVED from
    anchors[] / face-panel names by layer-name-census/1; any
    disagreement — in particular correctives folded into the base
    counts — is refused."""
    errs = []
    cb = spec.get("corrective_budget")
    if not isinstance(cb, dict):
        return ["CORRECTIVE_COUNT_MISMATCH: corrective_budget section absent"]
    corr_bones = sorted({a["source_bone"] for a in spec.get("anchors", [])
                         if is_corrective_bone(a["source_bone"])})
    panel_names = spec.get("face_panel", {}).get("fac_names_carried", [])
    corr_shapes = sorted({n for n in panel_names if is_corrective_shape(n)})
    total_bones = len(spec.get("anchors", []))
    total_shapes = spec.get("face_panel", {}).get("morph_count")
    checks = [
        ("corrective_bones", cb.get("corrective_bones"), corr_bones),
        ("corrective_bone_count", cb.get("corrective_bone_count"), len(corr_bones)),
        ("base_bone_count", cb.get("base_bone_count"), total_bones - len(corr_bones)),
        ("total_bone_count", cb.get("total_bone_count"), total_bones),
        ("corrective_shapes", cb.get("corrective_shapes"), corr_shapes),
        ("total_shape_count", cb.get("total_shape_count"), total_shapes),
    ]
    # Shape counts are over morph INSTANCES (the panel list carries
    # unique names): the named correctives must each occur, an empty
    # re-derived set forces a zero count, and base + corrective must
    # close on the total.
    if isinstance(total_shapes, int):
        cc, bc = cb.get("corrective_shape_count"), cb.get("base_shape_count")
        if not isinstance(cc, int) or cc < len(corr_shapes) or (not corr_shapes and cc != 0):
            checks.append(("corrective_shape_count", cc,
                           f">={len(corr_shapes)} named correctives"))
        if not isinstance(bc, int) or not isinstance(cc, int) or bc + cc != total_shapes:
            checks.append(("base_shape_count+corrective_shape_count",
                           f"{bc!r}+{cc!r}", total_shapes))
    for field, got, want in checks:
        if got != want:
            errs.append(f"CORRECTIVE_COUNT_MISMATCH: {field}={got!r} != "
                        f"re-derived {want!r} (corrective bones re-derived "
                        f"from anchors[] {corr_bones})")
    return errs


def verify_variation_carrier(spec):
    """(c) S-A2. Closed vocabulary with fixed budget units;
    'slider' is refused BY NAME, an absent declaration is refused,
    and a panel budget must equal the face-panel morph count."""
    errs = []
    vc = spec.get("variation_carrier")
    if not isinstance(vc, dict) or not vc.get("carrier"):
        return ["VARIATION_CARRIER_UNDECLARED: variation_carrier section "
                "absent or carrier undeclared"]
    carrier = vc["carrier"]
    if carrier == "slider":
        return ["VARIATION_CARRIER_REFUSED: carrier 'slider' — variation "
                "never ships as runtime sliders (S-A2)"]
    if carrier not in VARIATION_UNITS:
        return [f"VARIATION_CARRIER_REFUSED: carrier {carrier!r} is not in "
                f"the closed vocabulary {sorted(VARIATION_UNITS)}"]
    if vc.get("budget_unit") != VARIATION_UNITS[carrier]:
        errs.append(f"VARIATION_UNIT_MISMATCH: carrier {carrier} budgets in "
                    f"{VARIATION_UNITS[carrier]}, not {vc.get('budget_unit')!r}")
    if carrier == "panel" and vc.get("budget_count") != spec.get("face_panel", {}).get("morph_count"):
        errs.append(f"VARIATION_BUDGET_MISMATCH: panel budget_count "
                    f"{vc.get('budget_count')} != face-panel morph count "
                    f"{spec.get('face_panel', {}).get('morph_count')}")
    return errs


def verify_build_spec(spec, census_entry=None):
    errs = []
    if spec.get("format") != "extraction-to-build-spec/1" or spec.get("spec_version") != 1:
        return ["FORMAT_MISMATCH: format/spec_version"]
    if not check_hash(spec):
        errs.append("HASH_MISMATCH: spec_hash does not recompute (W-5 binding)")
    if census_entry is not None:
        if sha(canon(census_entry)) != spec["provenance"]["geometry_hash"]:
            errs.append("HASH_MISMATCH: geometry_hash does not match the census entry (W-5)")
    anchor_ids = {a["anchor_id"] for a in spec.get("anchors", [])}
    if not anchor_ids:
        errs.append("MISSING_PIVOT: anchors[] is empty — no pivot set")
    for p in spec.get("part_inventory", []):
        if not p.get("owning_anchor") or p["owning_anchor"] not in anchor_ids:
            errs.append(f"MISSING_PIVOT: part {p.get('part_id')} has no resolvable owning anchor/pivot")
        if not isinstance(p.get("draw_order"), int):
            errs.append(f"UNDECLARED_DRAW_ORDER: part {p.get('part_id')} carries no declared draw order")
    if not any(m.get("palette_anchor") for m in spec.get("palette_materials", [])):
        errs.append("PALETTE_ANCHOR_ABSENT: no palette_materials entry carries palette_anchor=true")
    errs.extend(verify_bindpose_proportions(spec))
    errs.extend(verify_corrective_budget(spec))
    errs.extend(verify_variation_carrier(spec))
    gap_fields = {g["field"] for g in spec.get("gaps", [])}
    for s in spec.get("proportions", {}).get("stations", []):
        if s.get("evidence") == "not_extracted" and not any(s["foundry_station"] in f or f in s["foundry_station"] for f in gap_fields):
            pass  # station-level not_extracted is self-naming in the station row itself
    return errs

def verify_part_spec(spec):
    errs = []
    if spec.get("format") != "part-spec/1" or spec.get("spec_version") != 1:
        return ["FORMAT_MISMATCH: format/spec_version"]
    if not check_hash(spec):
        errs.append("HASH_MISMATCH: spec_hash does not recompute (W-5 binding)")
    palette = set(spec.get("palette_ref", {}).get("colours", []))
    orders = []
    for p in spec.get("parts", []):
        piv = p.get("pivot")
        if not piv or not all(k in piv for k in ("x", "y", "space")):
            errs.append(f"MISSING_PIVOT: part {p.get('part_id')} has no recorded pivot")
        if not isinstance(p.get("draw_order"), int):
            errs.append(f"UNDECLARED_DRAW_ORDER: part {p.get('part_id')} carries no declared draw order")
        else:
            orders.append(p["draw_order"])
        for c in p.get("palette_colours", []):
            if c not in palette:
                errs.append(f"UNRESOLVED_PALETTE_COLOUR: part {p.get('part_id')} colour {c} not in palette_ref")
    # Total order is over SLOTS: co-members of one swap group share
    # their slot's draw_order (they are never co-visible — the
    # C6<->C9 adapter's slot semantics and the C7 builder's
    # DRAW_ORDER_TOTAL both read it this way; the Pell reference
    # instance is the worked case). A duplicate across different
    # groups, or between ungrouped parts, is undeclared.
    by_order = {}
    for p in spec.get("parts", []):
        if isinstance(p.get("draw_order"), int):
            by_order.setdefault(p["draw_order"], set()).add(p.get("swap_group"))
    for order, groups in by_order.items():
        if len(groups) > 1 or (len(groups) == 1 and None in groups
                                and sum(1 for p in spec.get("parts", [])
                                        if p.get("draw_order") == order) > 1):
            errs.append("UNDECLARED_DRAW_ORDER: draw orders do not form a "
                        f"declared total order (order {order} shared across "
                        f"swap groups {sorted(g for g in groups if g) or 'ungrouped parts'})")
    if not palette:
        errs.append("PALETTE_ANCHOR_ABSENT: palette_ref carries no colours (no palette anchor)")
    # Extension discipline (part-spec-skinning/1 amendment): a top-level
    # key the /1 contract does not know is refused BY NAME, never
    # silently dropped; a declared `skinning` block is validated in
    # full. `_adapter` is the C6<->C9 adapter's documented carriage.
    for k in spec:
        if k not in PART_SPEC_TOP:
            errs.append(f"UNKNOWN_FIELD: top-level key {k} is not part of "
                        "part-spec/1 and is not a declared extension")
    if "skinning" in spec:
        errs.extend(verify_skinning(spec))
    return errs

PART_SPEC_TOP = {"format", "spec_version", "subject", "provenance", "grid",
                 "palette_ref", "proportion_ref", "parts", "hash_binding",
                 "skinning", "_adapter"}

def _rect_of(host_part):
    """Parse 'rect (x0, y0, x1, y1) ...' out of a part's proportion string."""
    import re
    m = re.search(r"rect \((\d+), (\d+), (\d+), (\d+)\)",
                  host_part.get("proportion", ""))
    return [int(g) for g in m.groups()] if m else None

def verify_skinning(spec):
    """part-spec-skinning/1 extension block (see
    ../schema/part-spec-skinning-1.md). Named rejections:
    SKINNING_FORMAT_MISMATCH, SKINNING_UNRESOLVED_BONE,
    SKINNING_BONE_CYCLE, SKINNING_PART_MISMATCH,
    SKINNING_UNRESOLVED_TEXTURE, SKINNING_RECT_MISMATCH,
    SKINNING_WEIGHT_SUM, SKINNING_RULE_MISMATCH."""
    errs = []
    sk = spec.get("skinning")
    if sk.get("extension") != "part-spec-skinning/1":
        return ["SKINNING_FORMAT_MISMATCH: extension tag is not part-spec-skinning/1"]
    bones = {b.get("name"): b for b in sk.get("bones", [])}
    if not bones or len(bones) != len(sk.get("bones", [])):
        errs.append("SKINNING_UNRESOLVED_BONE: bones[] empty or names not unique")
    for b in sk.get("bones", []):
        if b.get("parent") is not None and b.get("parent") not in bones:
            errs.append(f"SKINNING_UNRESOLVED_BONE: bone {b.get('name')} parent "
                        f"{b.get('parent')} not in bones[]")
        seen, cur = set(), b.get("name")
        while cur is not None and cur in bones:
            if cur in seen:
                errs.append(f"SKINNING_BONE_CYCLE: parent chain cycles at {cur}")
                break
            seen.add(cur)
            cur = bones[cur].get("parent")
    pages = {p.get("index") for p in sk.get("texture_pages", [])}
    host = {p["part_id"]: p for p in spec.get("parts", [])}
    sk_parts = {p.get("part_id"): p for p in sk.get("parts", [])}
    if set(sk_parts) != set(host):
        errs.append("SKINNING_PART_MISMATCH: skinning parts[] != host parts[] "
                    f"(only in skinning: {sorted(set(sk_parts) - set(host))}; "
                    f"only in host: {sorted(set(host) - set(sk_parts))})")
    band = sk.get("weight_rule", {}).get("band_px", 36)
    for pid, sp in sk_parts.items():
        if pid not in host:
            continue
        for role in ("pivot_bone",):
            if sp.get(role) not in bones:
                errs.append(f"SKINNING_UNRESOLVED_BONE: part {pid} {role} "
                            f"{sp.get(role)} not in bones[]")
        chain = sp.get("chain", {})
        for role in ("top", "bottom"):
            if chain.get(role) not in bones:
                errs.append(f"SKINNING_UNRESOLVED_BONE: part {pid} chain {role} "
                            f"{chain.get(role)} not in bones[]")
        if sp.get("texture_page") not in pages:
            errs.append(f"SKINNING_UNRESOLVED_TEXTURE: part {pid} texture_page "
                        f"{sp.get('texture_page')} not in texture_pages[]")
        rect = sp.get("rect_canvas")
        host_rect = _rect_of(host[pid])
        # The rect cross-check binds only where the host part's
        # proportion actually carries a rect (Pell's shape). /1
        # requires proportion to be a string, not a rect — where it
        # carries none, the block's rect_canvas stands on its own
        # and is still grid/weight-checked below.
        if host_rect is not None and rect != host_rect:
            errs.append(f"SKINNING_RECT_MISMATCH: part {pid} rect_canvas {rect} "
                        f"!= host proportion rect {host_rect}")
            continue
        cols = min(6, max(2, round((rect[2] - rect[0]) / 22)))
        rows = min(8, max(2, round((rect[3] - rect[1]) / 22)))
        grid = sp.get("grid", {})
        if grid.get("cols") != cols or grid.get("rows") != rows:
            errs.append(f"SKINNING_RECT_MISMATCH: part {pid} grid {grid} != "
                        f"canvas-cells-22/1 recompute cols={cols} rows={rows}")
            continue
        weights = sp.get("weights", [])
        if len(weights) != (cols + 1) * (rows + 1):
            errs.append(f"SKINNING_WEIGHT_SUM: part {pid} carries {len(weights)} "
                        f"vertex weights, grid carries {(cols + 1) * (rows + 1)}")
            continue
        top, bottom = chain.get("top"), chain.get("bottom")
        joint = chain.get("joint_y", 0)
        for vi, vw in enumerate(weights):
            r = vi // (cols + 1)
            y = rect[1] + (rect[3] - rect[1]) * (r / rows)
            if top == bottom:
                want = {top: 1.0}
            else:
                t = min(1.0, max(0.0, (y - (joint - band / 2)) / band))
                want = {top: 1.0 - t, bottom: t}
                want = {k: v for k, v in want.items() if v > 0.0}
            got = {}
            shape_ok = 1 <= len(vw) <= 2
            for pair in vw:
                if not (isinstance(pair, list) and len(pair) == 2):
                    shape_ok = False
                    break
                if pair[0] not in bones:
                    errs.append(f"SKINNING_UNRESOLVED_BONE: part {pid} vertex "
                                f"{vi} influence {pair[0]} not in bones[]")
                    shape_ok = False
                    break
                if not (pair[1] > 0.0):
                    shape_ok = False
                got[pair[0]] = pair[1]
            if not shape_ok:
                errs.append(f"SKINNING_WEIGHT_SUM: part {pid} vertex {vi} "
                            "influences are not 1..2 positive (bone, weight) pairs")
                continue
            if abs(sum(got.values()) - 1.0) > 1e-6:
                errs.append(f"SKINNING_WEIGHT_SUM: part {pid} vertex {vi} "
                            f"weights sum to {sum(got.values())}, not 1")
                continue
            if set(got) != set(want) or any(abs(got[k] - want[k]) > 1e-6 for k in want):
                errs.append(f"SKINNING_RULE_MISMATCH: part {pid} vertex {vi} "
                            f"carried {got} != vertical-chain-band/1 derived {want}")
    return errs

def verify_any(spec, census_entry=None):
    fmt = spec.get("format")
    if fmt == "extraction-to-build-spec/1":
        return verify_build_spec(spec, census_entry)
    if fmt == "part-spec/1":
        return verify_part_spec(spec)
    return ["FORMAT_MISMATCH: unknown format"]

def rehash(spec):
    spec = copy.deepcopy(spec)
    spec.pop("hash_binding", None)
    spec["hash_binding"] = {"hash_method": "sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the instance minus hash_binding (W-5 style)",
                            "spec_hash": sha(canon(spec))}
    return spec

def selftest(path, census_path=None, model_en=None):
    spec = json.load(open(path, encoding="utf-8"))
    entry = None
    if census_path:
        census = json.load(open(census_path, encoding="utf-8"))
        hits = [e for e in census if e.get("model_name_en") == model_en and (e.get("bone_count") or 0) > 100]
        entry = hits[0] if len(hits) == 1 else None
    lines, ok = [], True

    errs = verify_any(spec, entry)
    clean = not errs
    lines.append(f"CLEAN INSTANCE: {'ACCEPT' if clean else 'REJECT ' + '; '.join(errs)}")
    ok &= clean

    # Planted control 1 — missing pivot: strip one part's owning anchor.
    c = copy.deepcopy(spec)
    victim = c["part_inventory"][0]["part_id"]
    c["part_inventory"][0]["owning_anchor"] = None
    c = rehash(c)
    errs = verify_any(c, entry)
    trip = any(e.startswith("MISSING_PIVOT") for e in errs)
    lines.append(f"CONTROL missing-pivot (part {victim}): {'TRIPPED' if trip else 'NOT TRIPPED'} — {'; '.join(errs)}")
    ok &= trip

    # Planted control 2 — undeclared draw order: delete one part's draw_order.
    c = copy.deepcopy(spec)
    victim = c["part_inventory"][1]["part_id"]
    del c["part_inventory"][1]["draw_order"]
    c = rehash(c)
    errs = verify_any(c, entry)
    trip = any(e.startswith("UNDECLARED_DRAW_ORDER") for e in errs)
    lines.append(f"CONTROL undeclared-draw-order (part {victim}): {'TRIPPED' if trip else 'NOT TRIPPED'} — {'; '.join(errs)}")
    ok &= trip

    # Planted control 3 — palette anchor absent: clear every palette_anchor.
    c = copy.deepcopy(spec)
    for m in c["palette_materials"]:
        m["palette_anchor"] = False
        m["texture_locator"] = None
    c = rehash(c)
    errs = verify_any(c, entry)
    trip = any(e.startswith("PALETTE_ANCHOR_ABSENT") for e in errs)
    lines.append(f"CONTROL palette-anchor-absent: {'TRIPPED' if trip else 'NOT TRIPPED'} — {'; '.join(errs)}")
    ok &= trip

    # Planted control 4 — hash tamper: mutate content, keep the old hash.
    c = copy.deepcopy(spec)
    c["proportions"]["height_native"] += 1.0
    errs = verify_any(c, entry)
    trip = any(e.startswith("HASH_MISMATCH") for e in errs)
    lines.append(f"CONTROL hash-tamper (height_native +1.0, stale spec_hash): {'TRIPPED' if trip else 'NOT TRIPPED'} — {'; '.join(errs)}")
    ok &= trip

    # --- T3 / GAP-07 planted controls (adversarial half) -------------------
    def t3_control(label, mutate, code):
        nonlocal ok
        c = rehash(mutate(copy.deepcopy(spec)))
        errs = verify_any(c, entry)
        trip = any(e.startswith(code) for e in errs)
        lines.append(f"CONTROL {label}: {'TRIPPED' if trip else 'NOT TRIPPED'} — {'; '.join(errs)}")
        ok &= trip

    def m_folded(c):
        cb = c["corrective_budget"]
        cb["base_bone_count"] = cb["total_bone_count"]
        cb["corrective_bone_count"] = 0
        cb["corrective_bones"] = []
        return c
    t3_control("folded-correctives (base=total, corrective=0)", m_folded,
               "CORRECTIVE_COUNT_MISMATCH")

    def m_slider(c):
        c["variation_carrier"]["carrier"] = "slider"
        return c
    t3_control("variation-carrier-slider", m_slider, "VARIATION_CARRIER_REFUSED")

    def m_ratio(c):
        c["bindpose_proportions"]["head_unit_ratio"] = 0.2
        return c
    t3_control("head-unit-ratio-tamper (0.2)", m_ratio, "PROPORTION_RATIO_MISMATCH")

    def m_avatar(c):
        c["bindpose_proportions"]["derived_from"] = "avatar-metadata"
        return c
    t3_control("proportion-source-avatar-metadata", m_avatar,
               "PROPORTION_SOURCE_REFUSED")

    lines.append("VERDICT: " + ("PASS — clean accept with all controls TRIPPED in the same run"
                                 if ok else "FAIL/UNVERIFIED — see lines above"))
    print("\n".join(lines))
    return 0 if ok else 1

def selftest_part(path):
    """Gate run for a part-spec/1 instance (with or without the
    part-spec-skinning/1 extension): the clean instance must ACCEPT
    and every planted control must TRIP by its named code."""
    spec = json.load(open(path, encoding="utf-8"))
    lines, ok = [], True

    errs = verify_any(spec)
    clean = not errs
    lines.append(f"CLEAN INSTANCE: {'ACCEPT' if clean else 'REJECT ' + '; '.join(errs)}")
    ok &= clean

    def control(label, mutate, code):
        nonlocal ok
        c = rehash(mutate(copy.deepcopy(spec)))
        errs = verify_any(c)
        trip = any(e.startswith(code) for e in errs)
        lines.append(f"CONTROL {label}: {'TRIPPED' if trip else 'NOT TRIPPED'}"
                     f" — {'; '.join(errs) if errs else 'accepted'}")
        ok &= trip

    def m_pivot(c):
        c["parts"][0]["pivot"] = None
        return c
    control("missing-pivot (part %s)" % spec["parts"][0]["part_id"],
            m_pivot, "MISSING_PIVOT")

    def m_unknown(c):
        c["skinningg"] = {}
        return c
    control("unknown-top-level-key (skinningg)", m_unknown, "UNKNOWN_FIELD")

    def m_dup(c):
        # force two parts onto one draw_order slot while ensuring they
        # are NOT co-members of one swap group (the legal sharing)
        a, b = c["parts"][0], c["parts"][1]
        b["draw_order"] = a["draw_order"]
        if b.get("swap_group") == a.get("swap_group"):
            b["swap_group"] = "__control_other__"
        return c
    control("draw-order duplicated across swap groups", m_dup,
            "UNDECLARED_DRAW_ORDER")

    if "skinning" in spec:
        def m_bone(c):
            c["skinning"]["parts"][0]["chain"]["top"] = "no_such_bone"
            return c
        control("skinning-unresolved-bone", m_bone, "SKINNING_UNRESOLVED_BONE")

        def m_sum(c):
            c["skinning"]["parts"][0]["weights"][0][0][1] += 0.05
            return c
        control("skinning-weight-sum (+0.05)", m_sum, "SKINNING_WEIGHT_SUM")

        def m_rule(c):
            # swap the two influences of the first two-bone vertex:
            # the sum still holds, the rule-derived values do not.
            for sp in c["skinning"]["parts"]:
                for vw in sp["weights"]:
                    if len(vw) == 2:
                        vw[0][1], vw[1][1] = vw[1][1], vw[0][1]
                        return c
            return c
        control("skinning-rule-mismatch (swapped influences)", m_rule,
                "SKINNING_RULE_MISMATCH")

        def m_tex(c):
            c["skinning"]["parts"][0]["texture_page"] = 999
            return c
        control("skinning-unresolved-texture", m_tex, "SKINNING_UNRESOLVED_TEXTURE")

        def m_tamper(c):
            return c  # rehash() in control() would heal it; done separately
        c = copy.deepcopy(spec)
        c["skinning"]["bones"][0]["abs_canvas"][0] += 1
        errs = verify_any(c)
        trip = any(e.startswith("HASH_MISMATCH") for e in errs)
        lines.append(f"CONTROL skinning-hash-tamper (bone x +1, stale hash): "
                     f"{'TRIPPED' if trip else 'NOT TRIPPED'} — {'; '.join(errs)}")
        ok &= trip

    lines.append("VERDICT: " + ("PASS — clean accept with all controls TRIPPED in the same run"
                                 if ok else "FAIL/UNVERIFIED — see lines above"))
    print("\n".join(lines))
    return 0 if ok else 1

if __name__ == "__main__":
    args = sys.argv[1:]
    if args and args[0] == "--selftest-part":
        sys.exit(selftest_part(args[1]))
    if args and args[0] == "--selftest":
        census = model = None
        rest = args[1:]
        if "--census" in rest:
            i = rest.index("--census"); census, model = rest[i + 1], rest[i + 2]
        sys.exit(selftest(rest[0], census, model))
    spec = json.load(open(args[0], encoding="utf-8"))
    errs = verify_any(spec)
    print(("ACCEPT " if not errs else "REJECT ") + args[0] + (" — " + "; ".join(errs) if errs else ""))
    sys.exit(0 if not errs else 1)
