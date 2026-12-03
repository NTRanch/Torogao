# mojo_gate — the Mojo kernel gate harness

Every Mojo GPU kernel in this estate is adopted under one law:
its output must be **byte-identical to the CPU reference**, proven
on a real witness, on both estate GPUs. Before this harness, each
kernel lane re-derived that gate by hand. `mojo_gate.py` is the
gate, productised: one command per kernel per architecture, and
the verdict rules below are *checked behaviour in the code*, not
advice in this file.

## Gate a kernel, by hand

From the torogao repo root, on primo:

    cd crates/torogao-render3d/mojo/gate
    python3 mojo_gate.py --spec kernels.json --kernel splat_project \
        --arch sm_86 --device-id 1 --out /tmp/gate-a6000
    python3 mojo_gate.py --spec kernels.json --kernel splat_project \
        --arch sm_89 --device-id 0 --out /tmp/gate-4070

Architecture ↔ device pairing on primo is fixed (the MAX runtime
enumerates device 0 = RTX 4070 Laptop = sm_89, device 1 = RTX
A6000 = sm_86); the spec's `devices` map makes the harness refuse
a crossed pairing by name. `--limit 20000` runs the debug-size
witness instead of the full one while you iterate.

Read the result: the command prints one line — verdict, twin-run
state, and the three timings kept separate (see below) — and
writes `verdict.json` into `--out` with every check's evidence.
Exit codes: 0 PASS · 1 FAIL · 2 REFUSED (a precondition named
itself) · 3 UNVERIFIED.

## What the harness checks

1. **fp-mode.** Only `--fp-mode contract=off` builds. The
   compiler's default, `contract=fast`, fuses multiply-adds into
   FMAs and is a measured REJECT (kernel #1, 2026-11-27: 13,204
   of 20,000 debug records differed from the CPU reference, worst
   relative depth deviation 2.2e-16). Every harness run first
   probes its own gate with the known-bad value: if the refusal
   does not trip, the run's verdict is UNVERIFIED, never PASS.
   A spec asking for any other fp-mode is refused by name before
   the compiler runs.
2. **Per-arch build.** One `mojo build --target-accelerator`
   per arch from the pinned toolchain (the spec's `mojo` path;
   on primo, Mojo 1.2.0 in
   `~/.local/share/pax/mojo-ptx-20261127/venv`). The compiler
   embeds SASS for a single arch, so there is no universal
   binary. Compiled binaries are build outputs — gitignored,
   never shipped.
3. **CPU-reference diff, mechanically.** The gate driver leaves
   the kernel output and the CPU-reference output in its work
   dir; the harness sha256s both files and requires equality.
   Nobody's tally is involved.
4. **Twin-run.** The driver runs twice into separate work dirs;
   the two kernel outputs must be byte-identical.
5. **Bench discipline.** The verdict reports H2D, kernel, and
   D2H times separately, parsed from the kernel's own timing
   lines. The A6000 is an eGPU — its ~134 ms H2D on the
   1,157,141-splat bonsai witness is Thunderbolt-bound, not a
   kernel property — so transfer time never rides inside the
   kernel figure. Kernels are gated on batched, resident
   workloads for the same reason.

## Add a kernel (K1–K4-class lanes)

Add one entry to `kernels.json`: the `.mojo` source, its
fp-mode (`contract=off` — anything else is refused), its
fixtures, and a **gate driver**: any command that (a) takes
`{binary}`, `{work}`, `{device_id}` and `{limit_args}`
placeholders, (b) exits 0 only when its own bitwise gate
passes and prints a named pass marker, and (c) leaves the
kernel output and the CPU-reference output as two named files
in `{work}`. `splat_mojo_bench` in `../../src/bin/` is the
worked example. Then run the harness for both arches; a kernel
is gated when both verdict records read PASS with the control
tripped in the same session.

Any Mojo upgrade re-runs this harness before its binaries are
used; the fp-mode flag's existence is the first thing to
re-verify.
