#!/usr/bin/env python3
"""g4p — the G4-P gate harness entry point.

DESIGN.md (posed-envelope-pose-dependent-20261203) section 4.1:
G4-P is the posed successor of the per-shell census gates. Its
census of record is the pershell instrument in the
posed-envelope3 crate (tools/g4p_census.py) — the same code the
/3 derivation reads demands through, so the gate and the fit can
never drift apart. Section 4.3 tranche T2 owes the
productisation of that census as ONE NAMED HARNESS ENTRY POINT
in garment-build's tooling; this file is that entry point. It is
deliberately a wrapper, not a rewrite: promoting the census into
the Rust builder is explicitly outside the design's cost.

Usage: g4p.py --artefact DIR --scene FILE --scene-name NAME
              --garment GLB --body GLB --shell NAME
              [--zero] [--frames a,b,c]
              [--expect-vf N --expect-worst-mm X]
              [--pen3-eval PATH]

All arguments are forwarded verbatim to g4p_census.py.
--pen3-eval is consumed here when given (it is also a census
argument; it is forwarded like the rest). The evaluator binary
defaults to the workspace build at
<repo>/target/debug/pen3-eval; set PEN3_EVAL to override.
Exit status is the census's own.
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
CENSUS = os.path.join(REPO, "crates", "posed-envelope3", "tools",
                      "g4p_census.py")
DEFAULT_EVAL = os.path.join(REPO, "target", "debug", "pen3-eval")


def main():
    args = sys.argv[1:]
    if "--pen3-eval" not in args:
        ev = os.environ.get("PEN3_EVAL", DEFAULT_EVAL)
        args = ["--pen3-eval", ev] + args
    if not os.path.exists(CENSUS):
        print(f"g4p: census instrument not found at {CENSUS}",
              file=sys.stderr)
        return 2
    cmd = ["python3", CENSUS] + args
    return subprocess.call(cmd)


if __name__ == "__main__":
    sys.exit(main())
