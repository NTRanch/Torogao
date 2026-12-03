# Mojo/PTX prototype: geometry-census kernels (K3)

`census_classify.mojo` and `census_chamfer.mojo` are measured
prototypes of the estate's two geometry-census measures of
record, written for the Mojo K3 census lane of 2026-12-03.
They are NOT wired into the builder or meshfit: the CPU
instruments remain the census of record, and integration is
a separate gated step (see the lane record's hand-off
checklist). The prototypes exist to answer one question with
numbers: can Mojo GPU kernels reproduce the census
semantics of record, point for point, at batched scale?

Answer (full record:
`~/workspace/mojo-k3-census-20261203/RECORD.md`): yes, on
both estate GPUs — classification agreement with the CPU
census of record on every fixture (the only flips are
inside the named near-threshold winding class, each one
explained by a measured winding delta of at most 4.5e-16
straddling the 1/2 threshold), and Chamfer directional
distances agreeing to at most 3.0e-8 against meshfit's
PointGrid instrument, inside its own 1e-5 test tolerance.

## Semantics (of record, not a variant)

Classification transcribes `per_shell_clearance` /
`signed_from` / `shell_winding` / `point_triangle_closest`
from `crates/torogao-garment-build/src/build.rs` at torogao
`0e1adb42` (bar G4, AUTHORING-SPEC §2, ledger L-221): a
point is inside shell S iff its closest-triangle signed
distance to S is negative AND S's generalized winding
number at the point exceeds 1/2; candidate shells are
those whose AABB contains the point; inside, the depth is
the closest-triangle signed distance of the shell giving
the minimum per-shell value; a point inside no shell reads
the unsigned distance to the closest triangle of the whole
soup. The CPU SoupGrid is acceleration only (its own
fallback is the direct search this kernel performs), under
the same (distance, triangle-index) win rule.

Chamfer transcribes the directional half of
`torogao-meshfit/src/measure.rs::measure_chamfer`:
Euclidean f32 nearest-neighbour distances between two
point sets (PointGrid::nearest is exact, so the direct
scan returns the same values). The symmetric mean and the
max of the directional p95s are reduced host-side by the
harness, transcribing measure.rs's `mean` / `percentile95`.

## Build (pinned toolchain)

Mojo 1.2.0 (2016d0cd), primo
`~/.local/share/pax/mojo-ptx-20261127/venv`. One binary per
GPU architecture:

    MOJO=~/.local/share/pax/mojo-ptx-20261127/venv/bin/mojo
    $MOJO build --fp-mode contract=off --target-accelerator sm_86 \
        census_classify.mojo -o census_classify_sm86   # RTX A6000
    $MOJO build --fp-mode contract=off --target-accelerator sm_89 \
        census_classify.mojo -o census_classify_sm89   # RTX 4070 Laptop
    # same for census_chamfer.mojo

`--fp-mode contract=off` is LOAD-BEARING: the winding
number's 1/2 threshold is exactly where FMA contraction
drift would flip classifications. Do not remove the flag.

## Run (gate harness)

    cargo build --release -p torogao-garment-build --bin census-mojo-bench
    cargo run --release -p torogao-garment-build --bin census-mojo-bench -- \
        --classify-bin <census_classify_smXX> \
        --chamfer-bin <census_chamfer_smXX> \
        --work <dir> --device-id <0=4070 Laptop, 1=A6000 on primo>

The harness builds the synthetic fixtures (closed solids,
open shells, nested shells, the landed flare and two-shell
unit-control bodies, a near-threshold rim-plane sweep, a
two-sphere scale batch, a flipped-winding divergence
control, and three Chamfer cases), binds its CPU
transcription to the crate's own `densified_census` per
fixture, and prints `K3 GATE: PASS` only when every gate
holds. File formats are specified in the header comments
of the two `.mojo` sources.
