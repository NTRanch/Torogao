# K2 — skin+deform Mojo kernel (torogao-skin-deform)

A shared-core GPU stage combining **linear-blend skinning** with
**deformer-approx/1 basis evaluation**, for the torogao/lumen
bench. Self-contained: bundled-copy consumable by either engine
independently; neither engine is a runtime dependency of the
other, and no character data or worked examples live here —
mechanism only (Bloch law).

## Semantics

Per (pose, vertex), one thread:

```
delta_v = sum over the vertex's terms, in stored order (region
          order, then basis index), of coeff[slot] * basis[off+j]
point   = bind_v + delta_v                       (bind space)
world_v = sum over the 4 influence slots, in slot order, of
          weight_s * (M[bone_s] * (point, 1))
```

This is torogao-rig's skinning contract
(`crates/torogao-rig/src/skin.rs`) carried to 3D f64, with the
deformer-approx/1 delta as the bind-space deform. The format's
consumer contract (per-region fields sum on overlap) is encoded
host-side in the term lists.

**CPU/GPU boundary.** The deformer MLP (sin(πx) features, tanh
hidden layer, de-standardised coefficients) is evaluated
host-side, per pose, by the deformer programme's evaluator of
record; skin matrices (abs · inv_bind) are likewise host inputs.
The kernel needs no transcendentals — only IEEE-exact `+`, `*`
on f64 in fixed association order — the pre-activation discipline
the render3d splat kernel's bit-exactness rests on. The host
harness (`../src/main.rs`, `skin-deform-bench`) is the stage's
CPU reference of record, and its `coeff-check` mode proves its
MLP transcription reproduces the deformer crate of record's
recorded fixture outputs bit-exactly.

## Build

`./build.sh` — pinned Mojo 1.2.0 venv, `--fp-mode contract=off`
(load-bearing; see the script header), per-arch binaries
`build/skin_deform_sm86` (A6000) and `build/skin_deform_sm89`
(4070 Laptop). Binaries are gitignored build outputs, never
shipped: the installed Mojo artefact carries Modular's licence,
not plain Apache — source-only, self-hosted use; a compiled
binary in a shipped product needs a redistribution re-check.

## Gates

Run from the crate root with the release harness:

1. `skin-deform-bench coeff-check fixtures/` — MLP transcription
   vs the deformer crate of record's expected fixture outputs:
   all four checks BIT-EXACT.
2. `skin-deform-bench gen 1397 fixture.bin expected.bin`, then
   run each arch binary on its GPU (`skin_deform fixture.bin
   out.bin 5 <device>`) and byte-compare `out.bin` against
   `expected.bin`: BIT-EXACT on both GPUs.
3. Divergence control: `skin-deform-bench perturb fixture.bin
   perturbed.bin`; the kernel's output on the perturbed fixture
   must DIFFER from `expected.bin` (and match the CPU reference
   on the perturbed fixture) — a parity gate that cannot trip
   is UNVERIFIED.
4. Twin run: two kernel runs on the same fixture byte-identical.
5. `cargo test` in this crate green.

Full gate evidence for the landing tranche:
`~/workspace/mojo-k2-skinning-deformer-20261203/RECORD.md`.
