"""Verify a crosswalk bake: recompute the expected estate
curves from the document + register and compare them against
the census read-back of the baked .blend (a2f_census.py output).

PASS requires: every driven estate key present in the census,
per-key max abs drift within tolerance, no undriven key carrying
a curve, and no unexpected channels in the census. Plain
CPython, no Blender:

  python3 a2f_crosswalk_verify.py curves.json crosswalk.json \
      census.facecurves.json <report.json>
"""

import importlib.util
import json
import os
import sys

DRIFT_TOLERANCE = 1e-6


def _load_core():
    here = os.path.dirname(os.path.abspath(__file__))
    spec = importlib.util.spec_from_file_location(
        "a2f_crosswalk_core", os.path.join(here, "a2f_crosswalk_core.py")
    )
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def main():
    core = _load_core()
    curves_path, reg_path, census_path, report_path = sys.argv[1:5]

    doc = core.load_curves(curves_path)
    reg = core.load_register(reg_path)
    census = core.load_curves(census_path)
    frames = int(doc["frame_count"])
    if int(census["frame_count"]) != frames:
        raise core.CrosswalkError(
            f"census frame_count {census['frame_count']} != document {frames}"
        )

    panel = list(reg["panel_measurements"]["keys"])
    summary = core.account(reg, doc, panel)
    ranges = {
        name: (float(rec["slider"][0]), float(rec["slider"][1]))
        for name, rec in reg["panel_measurements"]["keys"].items()
    }
    expected, _ = core.compute_estate_curves(reg, doc, ranges)
    got = {ch["name"]: ch["values"] for ch in census["channels"]}

    drift = {}
    problems = []
    for name in summary["driven_estate"]:
        if name not in got:
            problems.append(f"driven key missing from census: {name}")
            continue
        drift[name] = max(abs(a - b) for a, b in zip(expected[name], got[name]))
        if drift[name] > DRIFT_TOLERANCE:
            problems.append(f"drift on {name}: {drift[name]} > {DRIFT_TOLERANCE}")
    for name in summary["undriven_estate"]:
        if name in got:
            problems.append(f"undriven key carries a curve in the bake: {name}")
    for name in sorted(set(got) - set(summary["driven_estate"])):
        if name not in summary["undriven_estate"]:
            problems.append(f"unexpected channel in census: {name}")

    report = {
        "format": "torogao-facecrosswalk-verify/1",
        "face": reg["face"]["id"],
        "frames": frames,
        "driven_checked": len(drift),
        "max_drift": max(drift.values()) if drift else None,
        "drift": drift,
        "problems": problems,
        "verdict": "PASS" if not problems else "FAIL",
    }
    with open(report_path, "w") as fh:
        json.dump(report, fh, indent=1, sort_keys=True)
    print(f"VERIFY_{report['verdict']} driven={len(drift)} max_drift={report['max_drift']}")
    if problems:
        for p in problems:
            print(f"  PROBLEM {p}")
        sys.exit(1)


if __name__ == "__main__":
    main()
