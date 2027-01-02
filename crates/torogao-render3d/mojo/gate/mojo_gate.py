#!/usr/bin/env python3
"""mojo_gate — the estate Mojo kernel gate harness.

Gates one Mojo GPU kernel, per GPU architecture, against its CPU
reference. A kernel earns PASS only in a session where the harness's
own known-bad control was refused in the same run; otherwise the
verdict is UNVERIFIED. See README.md beside this file for the
by-hand walkthrough; this docstring is the code-surface contract.

Usage:
    mojo_gate.py --spec kernels.json --kernel splat_project \
        --arch sm_86 --device-id 1 --out DIR [--limit N]

Exit codes: 0 = PASS, 1 = FAIL (a check ran and failed),
2 = REFUSED (a precondition named itself: bad fp-mode, missing
toolchain, missing fixture), 3 = UNVERIFIED (no control, no verdict).

Checked behaviour, not documentation:
  * fp-mode: only "contract=off" builds. Any other value in the
    spec — or on the command line of the control probe below — is
    refused by name before the compiler is ever invoked with it.
    contract=fast is the recorded REJECT of 2026-11-27: it fuses
    multiply-adds into FMAs and the kernel output differs from the
    CPU reference in the last bit.
  * per-arch builds: one `mojo build --target-accelerator <arch>`
    per arch; the compiler embeds SASS for a single arch.
  * CPU-reference diff: sha256(kernel output) must equal
    sha256(reference output), counted by hashlib over the files
    the gate driver wrote — never by a human tally.
  * twin-run: the gate driver runs twice into separate work
    dirs; the two kernel outputs must be byte-identical.
  * bench discipline: the driver's H2D / kernel / D2H timing
    lines are reported separately in the verdict record. The
    A6000 is an eGPU: its ~134 ms H2D on the bonsai witness is
    Thunderbolt-bound, not a kernel property, so transfer time
    never rides inside the kernel figure.

Gate driver contract (per kernel, in the spec): a command whose
exit code is 0 only when its own bitwise gate passes, which
prints a named pass marker, and which leaves two files in its
work dir: the kernel output and the CPU-reference output.
Placeholders: {binary} {work} {device_id} {limit_args}.
"""

import argparse
import hashlib
import json
import subprocess
import sys
import time
from pathlib import Path

FP_MODE_REQUIRED = "contract=off"
KNOWN_BAD_FP_MODE = "contract=fast"
ARCHES = ("sm_86", "sm_89")
MAX_SPEC_BYTES = 1 << 20  # bounded work: a spec is a small file


def sha256_of(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def run(cmd: list[str], log_path: Path, cwd: Path | None = None) -> int:
    with log_path.open("w") as log:
        proc = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT,
                              cwd=cwd)
    return proc.returncode


def refuse(msg: str) -> int:
    print(f"REFUSED: {msg}")
    return 2


def fp_mode_refusal(fp_mode: str) -> str | None:
    """The one fp-mode gate. Returns the refusal text, or None."""
    if fp_mode != FP_MODE_REQUIRED:
        return (
            f"fp-mode {fp_mode!r} refused by name: this harness builds "
            f"only with {FP_MODE_REQUIRED!r} (the compiler default "
            f"{KNOWN_BAD_FP_MODE!r} is a recorded REJECT — FMA "
            "contraction breaks bit-exactness against the CPU reference)"
        )
    return None


def main() -> int:
    ap = argparse.ArgumentParser(description="Gate one Mojo kernel per arch.")
    ap.add_argument("--spec", required=True, type=Path)
    ap.add_argument("--kernel", required=True)
    ap.add_argument("--arch", required=True, choices=ARCHES)
    ap.add_argument("--device-id", required=True, type=int)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--limit", type=int, default=None,
                    help="pass through to the gate driver (debug-size witness)")
    args = ap.parse_args()
    assert args.device_id >= 0

    verdict: dict = {
        "kernel": args.kernel,
        "arch": args.arch,
        "device_id": args.device_id,
        "limit": args.limit,
        "started_unix": int(time.time()),
        "checks": {},
    }

    # --- Preconditions (REFUSED, named) ---------------------------------
    if not args.spec.is_file() or args.spec.stat().st_size > MAX_SPEC_BYTES:
        return refuse(f"spec {args.spec} missing or oversized")
    spec = json.loads(args.spec.read_text())
    kernels = {k["name"]: k for k in spec["kernels"]}
    if args.kernel not in kernels:
        return refuse(f"kernel {args.kernel!r} not in spec {args.spec}")
    k = kernels[args.kernel]
    mojo = Path(spec["mojo"]).expanduser()
    if not mojo.is_file():
        return refuse(f"pinned Mojo toolchain not found at {mojo}")
    gate_dir = args.spec.resolve().parent
    source = (gate_dir / k["source"]).resolve()
    if not source.is_file():
        return refuse(f"kernel source {source} not found")
    for key, val in k.get("fixtures", {}).items():
        if not Path(val).expanduser().is_file():
            return refuse(f"fixture {key} not found at {val}")

    # --- Positive control, same session ---------------------------------
    # The planted known-bad: a build request carrying contract=fast
    # must be refused by name BEFORE any compiler invocation. If this
    # control does not trip, no verdict below means anything.
    control = fp_mode_refusal(KNOWN_BAD_FP_MODE)
    verdict["checks"]["control_fp_mode_fast_refused"] = {
        "tripped": control is not None,
        "refusal": control,
    }
    if control is None:
        verdict["verdict"] = "UNVERIFIED"
        write_verdict(args.out, verdict)
        print("UNVERIFIED: known-bad fp-mode control did not trip")
        return 3

    # Arch/device pairing, when the spec declares it, is checked:
    # a binary built for one arch run on the other arch's device
    # fails inside CUDA with NO_BINARY_FOR_GPU; refuse it here, by
    # name, before anything runs.
    devices = spec.get("devices", {})
    if args.arch in devices and devices[args.arch] != args.device_id:
        return refuse(
            f"arch {args.arch} pairs with device {devices[args.arch]} "
            f"on this host, not device {args.device_id} "
            f"(spec devices map in {args.spec})")
    gate_cwd = (gate_dir / spec.get("workdir", ".")).resolve()

    # The spec's own fp-mode passes the same gate.
    refusal = fp_mode_refusal(k["fp_mode"])
    if refusal is not None:
        return refuse(f"kernel {args.kernel!r}: {refusal}")
    verdict["checks"]["spec_fp_mode"] = {"fp_mode": k["fp_mode"], "ok": True}

    # --- Per-arch build (contract=off enforced above) --------------------
    args.out.mkdir(parents=True, exist_ok=True)
    binary = args.out / f"{args.kernel}_{args.arch.replace('_', '')}"
    build_cmd = [
        str(mojo), "build",
        "--fp-mode", FP_MODE_REQUIRED,
        "--target-accelerator", args.arch,
        str(source), "-o", str(binary),
    ]
    verdict["build_command"] = build_cmd
    rc = run(build_cmd, args.out / "build.log")
    verdict["checks"]["build"] = {"rc": rc, "binary": str(binary)}
    if rc != 0 or not binary.is_file():
        verdict["verdict"] = "FAIL"
        write_verdict(args.out, verdict)
        print(f"FAIL: build rc={rc} (see {args.out / 'build.log'})")
        return 1
    verdict["binary_sha256"] = sha256_of(binary)

    # --- Gate driver: twin runs, mechanical hash comparison --------------
    gate = k["gate"]
    timings: dict = {}
    hashes: dict = {}
    passed = True
    for run_name in ("run1", "run2"):
        work = args.out / run_name
        work.mkdir(exist_ok=True)
        limit_args = ["--limit", str(args.limit)] if args.limit else []
        fixtures = {key: str(Path(val).expanduser())
                    for key, val in k.get("fixtures", {}).items()}
        cmd: list[str] = []
        for part in gate["command"]:
            if part == "{limit_args}":
                cmd.extend(limit_args)  # splices to 0 or 2 argv elements
            else:
                cmd.append(part.format(binary=str(binary), work=str(work),
                                       device_id=str(args.device_id),
                                       **fixtures))
        rc = run(cmd, args.out / f"{run_name}.log", cwd=gate_cwd)
        log_text = (args.out / f"{run_name}.log").read_text(errors="replace")
        out_file = work / gate["output"]
        ref_file = work / gate["expected"]
        entry: dict = {"rc": rc, "marker_seen": gate["pass_marker"] in log_text}
        if out_file.is_file() and ref_file.is_file():
            entry["output_sha256"] = sha256_of(out_file)
            entry["expected_sha256"] = sha256_of(ref_file)
            entry["hash_equal"] = entry["output_sha256"] == entry["expected_sha256"]
            hashes[run_name] = entry["output_sha256"]
        else:
            entry["hash_equal"] = False
        for key in gate.get("timing_keys", []):
            for line in log_text.splitlines():
                if line.startswith(key):
                    timings[key] = float(line.split()[1])
        ok = rc == 0 and entry["marker_seen"] and entry["hash_equal"]
        entry["ok"] = ok
        passed = passed and ok
        verdict["checks"][run_name] = entry
    verdict["checks"]["twin_run_byte_identical"] = {
        "ok": len(set(hashes.values())) == 1 and len(hashes) == 2,
        "hashes": hashes,
    }
    passed = passed and verdict["checks"]["twin_run_byte_identical"]["ok"]
    verdict["timings_ms"] = timings  # H2D / kernel / D2H kept separate

    verdict["verdict"] = "PASS" if passed else "FAIL"
    write_verdict(args.out, verdict)
    t = timings
    print(
        f"{verdict['verdict']}: {args.kernel} on {args.arch} "
        f"(device {args.device_id}) — control tripped, twin-run "
        f"{'identical' if verdict['checks']['twin_run_byte_identical']['ok'] else 'DIFFERS'}, "
        f"H2D {t.get('H2D_MS', float('nan')):.1f} ms / kernel median "
        f"{t.get('KERNEL_MEDIAN_MS', float('nan')):.2f} ms / D2H "
        f"{t.get('D2H_MS', float('nan')):.1f} ms (transfers reported "
        f"separately: the A6000's H2D is Thunderbolt-bound)"
    )
    print(f"verdict record: {args.out / 'verdict.json'}")
    return 0 if passed else 1


def write_verdict(out: Path, verdict: dict) -> None:
    out.mkdir(parents=True, exist_ok=True)
    (out / "verdict.json").write_text(json.dumps(verdict, indent=2) + "\n")


if __name__ == "__main__":
    sys.exit(main())
