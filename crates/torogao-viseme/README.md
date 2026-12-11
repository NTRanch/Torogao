# torogao-viseme

Lip sync for Torogao, baked at authoring time: Rhubarb
Lip Sync analyses an existing recording and emits timed
mouth-shape cues; this crate converts a cue file into a
60 Hz morph-weight track over the governed Fac_ mouth
channels. The oracle runs at authoring time only — what
ships is the baked track, and the runtime never depends
on Rhubarb. (Survey row #16; adopted D-746.)

## The oracle of record

- **Tool:** Rhubarb Lip Sync, by Daniel Wolf —
  <https://github.com/DanielSWolf/rhubarb-lip-sync>
- **Version of record:** 1.14.0 (release of 2025-04-03).
  Linux release archive SHA-256:
  `a9a9074862cff47b2d59b8bf399a678a3b0b74f9452ad6ad94cb292913dd8667`.
- **Licence:** MIT. Verified from the licence file
  inside the release archive itself (`LICENSE.md`:
  "Rhubarb Lip Sync is released under the MIT License",
  copyright Daniel Wolf; the same file confirms the
  mouth-shape images are MIT — the author's Dec 2024
  clarification the survey cited). Rhubarb's own summary
  adds that lip-sync data produced by running it belongs
  to the user alone.
- **Invocation of record:**
  `rhubarb -f json --extendedShapes GHX -o cues.json <recording.wav>`
  (JSON cues with explicit end times; the full A–H + X
  shape set).

Voice generation is tabled (D-481): nothing here
synthesises speech. The oracle consumes recordings that
already exist; this crate consumes the oracle's cue
files. Audio is handled as files, never played.

## What the crate does

`viseme-bake <cue-file> <track-file> [--duration <seconds>]`

1. Parses a Rhubarb cue file (JSON, or TSV by the same
   laws — see `src/cue.rs`). Validation is total: sorted,
   non-overlapping, finite cues or a typed `TV-` failure.
   An unknown shape token is a loud error
   (`TV-CUE-UNMAPPED-SHAPE`), never a substitution.
2. Resolves each shape through the mapping table
   (below) onto Fac_ mouth channel weights.
3. Bakes `torogao-viseme-track/1`: a face-group track
   document in the motion-clip spec's shape (§4.3 scalar
   tracks; §6 provenance naming converter
   `torogao-viseme/1`, source class `converted`, and the
   cue file's SHA-256). The bake law — 60 Hz sampling,
   `round(t × 60)`, stepped keys, rest gaps, counted
   sub-frame drops — is stated normatively in
   `src/bake.rs`. Same cue file in, byte-identical track
   out.

No frame map is recorded: a cue sheet is continuous-time
data, not a frame sequence, so no frame retime happened
(motion-clip spec §6.2); the sampling law above is this
converter's named retime.

## The mapping table (`torogao-viseme-map/1`)

`data/viseme-map-1.json` — data, not code. Every Rhubarb
shape (rows) carries an explicit weight for every
governed Fac_ mouth channel (columns, the `mmd-profile/1`
vocabulary): Aa, Ee, Ii, L_Down, L_In, L_Out, L_Up, Oo,
R_Down, R_In, R_Out, R_Up, Uu. A missing row or cell is
a load-time failure, never a silent zero; the zeros in
the table are authored zeros. Retuning a weight amends
the data and bumps the map id.

Weights are authored against Rhubarb's own shape
definitions (its README's mouth-shape table):

- **X** (idle, relaxed closed) and **A** (closed with lip
  pressure, P/B/M): all zeros. The Fac_ vocabulary has no
  lip-press morph, so closure is the zero state; A and X
  remain distinct cues in the sheet even where their
  weights coincide.
- **B** (slightly open, clenched teeth; EE): Aa 0.20,
  Ee 0.30, Ii 0.10 — a narrow opening with teeth spread.
- **C** (open; EH/AE): Ee 0.50, Aa 0.40.
- **D** (wide open; AA): Aa 1.00, with L/R_Down 0.10 for
  the jaw-drop drag on the lip corners.
- **E** (slightly rounded; AO/ER — never wider than C):
  Oo 0.80, Aa 0.25, Uu 0.20.
- **F** (puckered; UW/OW/W): Uu 1.00, L/R_In 0.30
  (corners drawn in), Oo 0.15.
- **G** (upper teeth on lower lip; F/V): L/R_Down 0.45,
  L/R_In 0.25 (lower lip drawn in under the teeth),
  Aa 0.15.
- **H** (tongue raised; L — open between C and D):
  Aa 0.55, Ee 0.20. The Fac_ vocabulary has no tongue
  morph; the shape reads through its openness.

## Bounds and errors

Input bounds are named constants (`INPUT_BYTES_MAX`,
`CUES_MAX`, `TIMELINE_SECONDS_MAX`, `FRAMES_MAX`).
Failures are typed `TV-` errors (`src/error.rs`): cue
malformation, overlap, unmapped shape, invalid map,
invalid duration, I/O. Nothing panics on untrusted
input, and nothing degrades silently.

## Shared core (2026-12-01)

These contracts — the cue format, the `torogao-viseme-map/1`
table, the bake law — were lifted on 2026-12-01 to a
shared-core home, `lumen-viseme` in the lumen tree
(OpenToonz adaptation walk, Item 11), so lumen titles have
the converter too. The independence ruling forbids a
cross-repo build dependency, so the contracts are carried
identically in both crates rather than imported: the map
data is byte-identical in both, both suites assert the
recorded canonical hash (`MAP_JSON_SHA256` in `src/map.rs`),
and both bake a shared neutral fixture to the same recorded
track hash (`tests/conformance_tests.rs`). Amending the
table or the bake law is a deliberate act in both trees in
the same act — data, map id or `CONVERTER_VERSION`, and the
recorded hashes together.

## The pyoko converter (`torogao-pyoko/1`)

Adopted 2026-12-03 as the estate's second lip-sync
route (spike + adoption record:
`~/workspace/pyoko-spike-20261203/`). `pyoko-bake`
converts a pyoko IR document — the offline export of
pyoko 0.5.0 (pin `137bc0ab`, MIT OR Apache-2.0) — into
the same `torogao-viseme-track/1` document the Rhubarb
route emits:

```
pyoko-bake <ir-file> <track-file> [--duration <seconds>]
```

The conversion law (normative, in `src/pyoko.rs`):

- Input is validated totally: IR version 1, 100 ticks
  per second, exactly pyoko's fifteen canonical
  parameters (resolved by name, any order), strictly
  increasing keyframe ticks from 0, finite values, and
  per-parameter ranges (unit parameters [0, 1], head
  pitch/yaw [−1, 1]). Every violation is a typed `TP-`
  refusal — nothing is clamped, substituted, or
  defaulted.
- The IR's keyframes are a thinning of the dense
  100 Hz signal (linear-interpolation error ≤ the
  export tolerance, 0.012 at the pyoko CLI default).
  The converter reconstructs by linear interpolation
  between keyframes, holding the last keyframe's values
  to the document's end — so a carried channel
  reproduces pyoko's dense signal within the export
  tolerance by construction.
- Sampling is this crate's canonical 60 Hz bake law.
- Channel weights come from the mapping table
  `torogao-pyoko-map/1` (`data/pyoko-map-1.json`,
  hash-pinned in the test suite): carriage, not
  retargeting — every non-zero weight is 1.0. Nine
  channels are carried (five vowels, blink, eye-wide,
  two brow channels); six parameters have no governed
  Fac_ home and are ledgered in the table with reasons
  (jaw_open, lip_seal, smile, breath, head_pitch,
  head_yaw) and named in every conversion report.
- Retargeting judgement lives one layer up, in the
  pyoko profile `data/pyoko-fac-profile-1.json`, which
  drives the full 29-channel Fac_ panel from pyoko's
  parameters at runtime (smile onto the lip corners,
  blink complement onto eye-open, and so on). The
  profile is data for pyoko's own profile engine; the
  converter never reads it.

## The ALSP converter (`torogao-alsp/1`)

Adopted 2026-12-10 as the estate's third lip-sync
route, by adaptation of Audio Lip Sync Pro 0.1.3
("Audio2Blendshapes", MIT © 2024 Nick Fisher /
Avinium). `alsp-bake` converts a raw predictor
document — the `torogao-alsp-raw/1` JSON the
authoring-time oracle crate (`torogao-alsp-oracle`,
in this workspace) emits from the native worker's
float32 [T, 61] LiveLink/ARKit stream — into the
same `torogao-viseme-track/1` document the other
routes emit:

```
alsp-oracle <worker-binary> <wav-file> <raw-file>
alsp-bake <raw-file> <track-file> [--duration <seconds>]
          [--smoothing <0..1>] [--kalman]
          [--blink-wav <wav-file>] [--blink-seed <int>]
          [--blink-report <file>]
```

The conversion law (normative, in `src/alsp.rs`):

- The raw document is validated totally: format
  token, native rate 50 or 60 Hz, the 61 channels
  resolved by name, full frames, finite values.
  Values are *not* range-checked — the model's own
  output overshoots [0, 1] slightly, and the [0, 1]
  law is the post-chain's final clip, exactly as in
  the reference.
- The post-chain runs in the reference's order:
  optional 5-tap Savitzky–Golay smoothing at the
  native rate (literal weights, default off), linear
  resampling onto the canonical 60 Hz grid, the
  optional legacy Kalman filter (default off), the
  optional synthetic blink overlay, then the clip.
- Channel weights come from the mapping table
  `torogao-alsp-map/1` (`data/alsp-map-1.json`,
  hash-pinned in the test suite): semantic carriage —
  a single driver at 1.0, a bilateral pair at 0.5 per
  side onto its bilateral morph. 39 channels have no
  governed Fac_ home (eye/head rotations, jaw
  translations, lip roll/shrug/press, cheek and nose
  articulations, the tongue) and are ledgered in the
  table with reasons and named in every conversion
  report. Retargeting judgement lives one layer up,
  in the ALSP profile `data/alsp-fac-profile-1.json`
  (all 29 governed channels driven from the ARKit
  sources); the converter never reads it.
- The blink overlay is **spec-derived, not
  oracle-verified**: the trial edition gates it
  behind the worker's edition check, so it cannot be
  observed from the oracle. It implements the
  reference algorithm (log-normal cadence snapped to
  STFT band-energy peaks, raised-cosine envelopes)
  with an estate PCG64 — distribution-identical and
  twin-run deterministic, not stream-identical to
  numpy's. See `src/alsp_blink.rs`.
- The ONNX models never enter the repo: they were
  extracted from the held artefact (SHA-256 verified
  against its embedded-models manifest) and scanned
  by the estate model gate (PASS, model-gate v1.5)
  before first load — inference-only, hash-pinned,
  never training data.
