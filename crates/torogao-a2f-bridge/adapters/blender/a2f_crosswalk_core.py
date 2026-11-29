"""Shared crosswalk computation for the Audio2Face-3D bridge.

One implementation of the register semantics, used by both the
Blender bake (a2f_crosswalk_bake.py, inside Blender's Python) and
the offline verifier (a2f_crosswalk_verify.py, plain CPython):
given a torogao-facecurves/1 document and a
torogao-facecrosswalk/1 register, compute the estate-key curves.

Register semantics:
- Each row routes one ARKit channel into one estate key at a
  scale. A channel may appear in several rows (one primary home
  plus viseme folds); an estate key may receive several rows.
- Each driven estate key names a combine rule: "max", "mean" or
  "sum" over its rows' scaled values, per frame.
- The combined value clamps to the estate key's slider range;
  clamped frames are counted and returned, never silent.
- Accounting is total or the computation refuses: every document
  channel must be routed by a row or listed in arkit_unmapped,
  and every panel key must be driven or listed in
  estate_undriven. This is the no-silent-loss law at register
  level.

Pure stdlib; no Blender imports, so it runs in either host.
"""

import json

MAX_CHANNELS = 512
MAX_FRAMES = 100_000
MAX_ROWS = 512
COMBINE_RULES = ("max", "mean", "sum")


class CrosswalkError(ValueError):
    """A register, document or panel failed validation."""


def load_json(path):
    with open(path) as fh:
        return json.load(fh)


def load_curves(path):
    doc = load_json(path)
    if doc.get("format") != "torogao-facecurves/1":
        raise CrosswalkError(f"not a torogao-facecurves/1 document: {path}")
    frames = int(doc["frame_count"])
    if not 0 < frames <= MAX_FRAMES:
        raise CrosswalkError(f"frame_count out of bounds: {frames}")
    channels = doc["channels"]
    if len(channels) > MAX_CHANNELS:
        raise CrosswalkError(f"too many channels: {len(channels)}")
    for ch in channels:
        if len(ch["values"]) != frames:
            raise CrosswalkError(
                f"channel {ch['name']}: {len(ch['values'])} values != {frames} frames"
            )
    return doc


def load_register(path):
    reg = load_json(path)
    if reg.get("format") != "torogao-facecrosswalk/1":
        raise CrosswalkError(f"not a torogao-facecrosswalk/1 register: {path}")
    if len(reg["rows"]) > MAX_ROWS:
        raise CrosswalkError(f"too many rows: {len(reg['rows'])}")
    for row in reg["rows"]:
        if not 0.0 < float(row["scale"]) <= 1.0:
            raise CrosswalkError(
                f"row {row['arkit']}->{row['estate']}: scale {row['scale']} not in (0, 1]"
            )
    for estate, rule in reg["combine"].items():
        if rule not in COMBINE_RULES:
            raise CrosswalkError(f"estate key {estate}: unknown combine rule {rule!r}")
    return reg


def account(reg, doc, panel_keys):
    """Refuse unless register, document and panel account for
    each other completely. panel_keys excludes Basis."""
    doc_names = {ch["name"] for ch in doc["channels"]}
    routed = {row["arkit"] for row in reg["rows"]}
    unmapped = {entry["arkit"] for entry in reg["arkit_unmapped"]}
    driven = {row["estate"] for row in reg["rows"]}
    undriven = {entry["estate"] for entry in reg["estate_undriven"]}
    panel = set(panel_keys)

    problems = []
    if routed & unmapped:
        problems.append(f"channels both routed and unmapped: {sorted(routed & unmapped)}")
    if doc_names - routed - unmapped:
        problems.append(f"document channels unaccounted: {sorted(doc_names - routed - unmapped)}")
    if routed - doc_names:
        problems.append(f"rows route channels the document lacks: {sorted(routed - doc_names)}")
    if unmapped - doc_names:
        problems.append(f"unmapped lists channels the document lacks: {sorted(unmapped - doc_names)}")
    if driven & undriven:
        problems.append(f"estate keys both driven and undriven: {sorted(driven & undriven)}")
    if panel - driven - undriven:
        problems.append(f"panel keys unaccounted: {sorted(panel - driven - undriven)}")
    if driven - panel:
        problems.append(f"rows drive keys the panel lacks: {sorted(driven - panel)}")
    if undriven - panel:
        problems.append(f"undriven lists keys the panel lacks: {sorted(undriven - panel)}")
    if set(reg["combine"]) != driven:
        problems.append(
            f"combine map != driven set: only-combine {sorted(set(reg['combine']) - driven)}, "
            f"only-driven {sorted(driven - set(reg['combine']))}"
        )
    measured = set(reg["panel_measurements"]["keys"])
    if measured != panel:
        problems.append(
            f"register measurements != panel: only-measured {sorted(measured - panel)}, "
            f"only-panel {sorted(panel - measured)}"
        )
    if problems:
        raise CrosswalkError("crosswalk accounting failed: " + "; ".join(problems))
    return {
        "mapped_arkit": sorted(routed),
        "unmapped_arkit": sorted(unmapped),
        "driven_estate": sorted(driven),
        "undriven_estate": sorted(undriven),
    }


def compute_estate_curves(reg, doc, ranges):
    """ranges: {estate_key: (slider_min, slider_max)}.
    Returns (curves, clamp_counts): curves maps each driven estate
    key to its per-frame values, clamped into range; clamp_counts
    maps it to the number of frames whose combined value fell
    outside the range before clamping."""
    by_name = {ch["name"]: ch["values"] for ch in doc["channels"]}
    frames = int(doc["frame_count"])
    rows_by_estate = {}
    for row in reg["rows"]:
        rows_by_estate.setdefault(row["estate"], []).append(row)

    curves, clamp_counts = {}, {}
    for estate, rows in rows_by_estate.items():
        rule = reg["combine"][estate]
        lo, hi = ranges[estate]
        sources = [(float(row["scale"]), by_name[row["arkit"]]) for row in rows]
        out, clamps = [], 0
        for i in range(frames):
            scaled = [scale * values[i] for scale, values in sources]
            if rule == "max":
                v = max(scaled)
            elif rule == "mean":
                v = sum(scaled) / len(scaled)
            else:  # sum
                v = sum(scaled)
            if v < lo:
                v, clamps = lo, clamps + 1
            elif v > hi:
                v, clamps = hi, clamps + 1
            out.append(v)
        curves[estate] = out
        clamp_counts[estate] = clamps
    return curves, clamp_counts
