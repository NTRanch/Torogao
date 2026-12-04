# posed-envelope/3 — format specification

**Status:** format of record for pose-dependent garment
displacement (design of record:
`~/workspace/posed-envelope-pose-dependent-20261203/DESIGN.md`
§1.2, §4.2). A `/3` artefact is a *sidecar* to an adopted
garment: it adds a pose-evaluated correction field on top of
the garment's baked posed-envelope/2 static field. The garment
GLB is never modified by this format; a garment with no `/3`
artefact, or a `/3` artefact evaluated at the rest pose,
behaves exactly as the `/2` base.

An artefact is a directory of three files. Derivation never
exists at runtime: the artefact is a *frozen function* — pose
features → per-vertex bind-space delta field over a declared
region, factored as an SVD basis of delta fields × a tiny MLP
that predicts basis weights from the pose (the
deformer-approx/1 factorisation and artefact discipline,
adopted wholesale; the formats stay separate per DESIGN §4.2).

| file | content |
|---|---|
| `artefact.json` | canonical-JSON manifest: format id, garment GLB pin (sha256), base-field pin (`posed-envelope/2` `delta_sha256`), region (explicit vertex indices into the garment's vertex array), driving joint chain + input names, `fitted_states`, fitting scenes (name + freeze sha256), model metadata (k, hidden, feature dim, W1 seed, ridge λ, per-input fitted ranges), fit evidence (demands, ladder, weight ranges, max \|δ\|), payload hashes, and the declared G4-P envelope (null until set by the held-out tranche) |
| `basis.f64le` | k × R × 3 float64 little-endian delta fields (metres, bind frame), SVD order, region order = manifest region order. SVD sign convention: the largest-\|component\| entry of each basis vector is positive |
| `model.bin` | evaluator payload (layout below); embeds the **basis sha256** — the evaluator verifies the basis against this pin on every load and refuses (`PEN3-HASH`) on mismatch |

## Payload PEN3

```
magic "PEN3" | u32 version (=1) | u32 region_verts R | u32 basis k
u32 hidden H | u32 n_inputs (=9) | u32 feature_dim F (=27)
f64 in_lo[9] | f64 in_hi[9] | f64 in_scale[9]
f64 W1[F*H] | f64 W2[H*k]
u8 basis_sha256[32]
```

**Inputs** are rest-relative rotation-vector components of the
driving chain's joints, in chain order, axes (x, y, z) per
joint: `x_i = rotvec(q_i · conj(rest_i))_axis`. The chain is
declared in the manifest; for the Prima witness it is the left
arm (`mixamorig:LeftShoulder`, `mixamorig:LeftArm`,
`mixamorig:LeftForeArm`).

**Features.** Per input: `u = x / in_scale` with
`in_scale = max(|in_lo|, |in_hi|)` over the fitting frames;
expansion `φ = [u, u³, sin(πu)]` per input, concatenated in
input order (F = 3 × n_inputs = 27). Every expansion component
vanishes at `u = 0`.

**Network.** `h = tanh(φ · W1)`, `w = h · W2`. There are **no
bias terms anywhere** (b1 ≡ 0, b2 ≡ 0, structurally absent
from the payload). Combined with the vanishing expansion:
at the rest pose every input is 0, so `w(rest) ≡ 0`
identically and the evaluated field is exactly zero — bind
behaviour is untouched by construction (DESIGN §1.2).

**Fitted ranges.** `in_lo`/`in_hi` are the per-input min/max
over the fitting scenes' frames. A pose with any input outside
its fitted range, or non-finite, is refused (`PEN3-RANGE`,
naming the input). The evaluator never extrapolates; range
enforcement at clip binding is the consumer's venue for the
same refusal (DESIGN §1.2).

**Output.** The delta field `δ = Σ_k w_k · B_k` over the
region (R × 3 f64, metres, bind frame), added to bind
positions before skinning, on top of the baked `/2` field.

## Refusals (fail-closed, by name)

| code | condition |
|---|---|
| `PEN3-HASH` | `basis.f64le` sha256 ≠ the pin embedded in `model.bin`, or a payload hash ≠ the manifest pin |
| `PEN3-RANGE` | pose input outside its fitted range (naming the input), or non-finite |
| `PEN3-FORMAT` | unreadable/short payload, magic or version mismatch, basis size inconsistent with the declared layout, feature-dimension mismatch, manifest malformed |
| `PEN3-PIN` | garment GLB sha256 or base-field `delta_sha256` ≠ the manifest pins (consumer-side verification) |
| `PEN3-IO` | output write failure |

Refusals print `CODE: message` to stderr and exit 2 from the
CLI. Usage errors exit 64.

## Derivation (pinned algorithm; the artefact is the product)

Derivation is build-time lane tooling (`tools/derive_pen3.py`),
never runtime. Demands are collected on the `/2` successor
with the envelope/2 demand model (exit demands through blended
skin matrices, +1.0 mm bar, both arm shells); per-(vertex,
frame) oracle fields come from stacked least-squares solves;
the basis is the SVD of the oracle field matrix over grazing
frames with the sign convention above. The head is fitted as:
W1 drawn from splitmix64(seed = 20261203) uniforms via
Box-Muller, scaled 1/√F; W2 the ridge least-squares solution
over **all** fitting frames (projected weights, zero on
demand-free frames) with λ = 1e-6 · trace(ΦᵀΦ)/H. The k ladder
is recorded in the manifest; a k whose predicted max |δ|
exceeds 1.5× the oracle max |δ| is disqualified (tail
discipline, DESIGN §3 amendment).

## Determinism

The evaluator is dependency-free Rust (the manifest reader
uses serde_json), pure f64, single-threaded. Identical
artefact bytes + identical pose give byte-identical field
bytes on every host. The replay hash — SHA-256 over the
per-frame weight vectors' little-endian bits, in frame order —
is the parity instrument between bundled copies of the
evaluator.

## CLI

```
pen3-eval info    <artefact-dir>
pen3-eval eval    <artefact-dir> <x0>..<x8> <out.f64le>   one pose -> field
pen3-eval sweep   <artefact-dir> <grid.txt> <out.f64le>   one pose per line
                                                          (9 floats); prints
                                                          replay_sha256
pen3-eval verify  <artefact-dir> <garment.glb> <delta_sha256>
                                                          manifest pins vs
                                                          garment (PEN3-PIN)
```

## Admission discipline

An artefact is admitted only when the G4-P gate (DESIGN §2)
passes on its declared scene set with the correction inside
the evaluation, all six planted controls trip by name, and
the declared envelope is set from held-out numbers (the
held-out tranche), not from the in-sample fit. Bind G4 is
unchanged and runs first; a `/3` garment's bind census must
be line-identical to its base's.

## Payload PEN3 version 2 — per-shell blocks (format revision)

**Status:** format revision, 2026-12-03, commissioned by the
T2 held-out confirmation's finding 1 (T2-RECORD.md §7): the
version-1 field is driven by a single joint chain, so demands
of a shell whose driving chain the inputs never observe (the
Prima witness's Arm_R shell, driven by the right arm while
the format observes only the left) are fitted by a shared
basis and a shared head that trade that shell's accuracy for
the observed shell's — on capstone Arm_R the v1 correction
is a measured regression against the /2 baseline (850 vf
corrected vs 299 vf zero-mode, full-scene). Version 2 is the
per-shell / dual-chain revision: **one block per shell, each
block an independent v1-shaped field over its own region,
driven by its own chain**. Version-1 artefacts remain valid;
evaluators accept both versions, and the v1 payload layout
and evaluation arithmetic above are unchanged.

### Layout

```
magic "PEN3" | u32 version (=2) | u32 n_blocks
per block b, in manifest block order:
  u32 region_verts R_b | u32 basis k_b | u32 hidden H_b
  u32 n_inputs (=9) | u32 feature_dim F_b (=27)
  f64 in_lo[9] | f64 in_hi[9] | f64 in_scale[9]
  f64 W1[F_b*H_b] | f64 W2[H_b*k_b]
  u8 basis_sha256[32]     (sha256 of this block's slice of
                           basis.f64le)
u8 basis_sha256[32]       (sha256 of the whole basis.f64le;
                           the manifest pin)
```

`basis.f64le` is the concatenation over blocks, in block
order, of each block's `k_b × R_b × 3` f64le delta fields
(region order = the block's manifest region order). Its size
must equal `Σ_b k_b·R_b·3·8` exactly.

### Semantics

- The artefact's input vector is the concatenation of the
  blocks' inputs in block order (the Prima witness: 18 =
  left chain 9 ++ right chain 9). Each block's inputs are
  rest-relative rotation-vector components of that block's
  declared chain, constructed exactly as in v1; each block's
  feature expansion, network shape, and rest-vanishing
  construction are v1's (no bias terms anywhere, so every
  block vanishes at its own chain's rest pose and the total
  field vanishes at the full rest pose).
- Each block's basis is the SVD of **its own shell's** oracle
  fields over **its own region**; each block's head is fitted
  on its own chain's features. No basis vector and no ridge
  term is shared between blocks — the v1 cross-shell trade
  has no mechanism left to act through.
- Region composition: the artefact region is the
  concatenation of block regions in block order (the
  manifest's `region.indices` is exactly that
  concatenation). A garment vertex may appear in more than
  one block; the evaluated field is defined per region
  entry, and a consumer placing the field onto the garment
  **sums** the entries that name the same vertex. (Whether
  the Prima witness's blocks overlap is a measured fit fact,
  reported in the fit record, not assumed by the format.)
- Range law, per block: any block input non-finite or
  outside its fitted range refuses `PEN3-RANGE`, naming the
  block and the input. Evaluation is all-or-nothing across
  blocks; the evaluator never extrapolates any block.
- Hash law: each block's basis slice is verified against
  its embedded pin at load (`PEN3-HASH`, naming the block);
  the whole basis file is verified against the trailer pin
  (`PEN3-HASH`) and, consumer-side, against the manifest pin
  (unchanged `verify` discipline).
- Format refusals (`PEN3-FORMAT`): `n_blocks = 0`; a block
  with `R_b = 0` or `k_b = 0`; a block whose
  `n_inputs ≠ 9` or `feature_dim ≠ 3 × n_inputs` (v2 keeps
  v1's 3-joint chain shape per block); a basis file whose
  size disagrees with the declared layout; trailing bytes.
- Replay hash: SHA-256 over per-frame weight vectors in
  frame order, each frame's vector the concatenation of the
  blocks' weight vectors in block order, little-endian bits
  — the v1 construction generalised.

### Manifest (version 2)

`model.version = 2`; `model.basis_sha256` and
`model.model_sha256` remain the whole-file pins, so consumer
pin verification is version-blind. Per-block facts live
under `blocks[]`: `name`, `shell`, `chain`, `inputs`,
`region` (`vertex_count`, `indices`), `k`, `hidden`,
`feature_dim`, `basis_sha256` (the block's slice pin). The
top-level `region` is the block concatenation; the v1
top-level `chain` / `inputs` are absent (they live per
block). The declared G4-P envelope keeps its
`(scene, shell)` keying; in the Prima witness each shell
population is served by exactly one block.

### Derivation (version 2, pinned)

As v1, per block, with one added input: **demand
attribution**. Every demand row belongs to exactly one
shell — the shell whose surface generated it — established
by recomputation with the demand model's own instruments
and recorded beside the cache (the cache stream itself
merges shells and is never rewritten). Per block: support =
vertices holding ≥1 demand against the block's shell;
oracle fields solve that shell's rows only (stacked per
(vertex, frame) over the block's rows); SVD and sign
convention per block; W1 drawn per block from the v1 seed
law (splitmix64(20261203), scaled 1/√F — blocks of equal
shape draw identical W1); ridge per block over the block's
fitting frames with λ = 1e-6 · trace(ΦᵀΦ)/H; fitted ranges
per block from the fitting frames. The k ladder runs per
block under v1's selection rule (lowest field RMSE; a k
whose predicted max |δ| exceeds 1.5× the **block's** oracle
max |δ| is disqualified).

Admission discipline is v1's, unchanged: G4-P with the
correction inside the evaluation, all planted controls, and
the declared envelope set from held-out numbers — the
held-out protocol (interleaved parity splits, the envelope
rule, the tail-admissibility rule) applies per block
without modification, since a split fit restricts every
block to the same fitting frames. A split fit whose fitting
subset holds no demand against a block's shell **omits that
block** — the per-block analogue of v1's support shrinkage
(a vertex the fitting subset never grazes carries no basis
row). The Prima witness's production fit carries both
blocks; its embrace-even split fit carries only the Arm_L
block, because the embrace scene holds no Arm_R demands at
all (measured, attribution record).
