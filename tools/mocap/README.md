# tools/mocap — estate motion-capture pipeline (Rust route)

Markerless mocap from a video file: pose estimation → joint
trajectories → deterministic cleanup → retarget onto the canonical
162-joint rig → draft `torogao-motion-clip/2`, validated and
frozen through the H0/H1 motion-clip bench.

Per D-1397 and the 2026-11-27 hybrid ruling, capture is a
**proposal source**: the output is a DRAFT clip plus a loss report.
Raw capture never ships; drafts are hand/code-finished, then
frozen. Live camera capture is out of scope (named follow-on).

## The manifested route (KC8, 2026-12-27)

The estate stages of this pipeline are Rust now: the workspace
crate **`crates/torogao-mocap`** (binary `torogao-mocap`) carries
pose math, the deterministic cleanup stage, the analytic retarget
solver, the emit stage (hips depth track, finger flexion, face
parameter channels), the Laplace reference-check signal functions,
the rig builder, and the freeze driver. Conversion was gated by a
differential against the Python originals on identical synthetic
inputs (tolerance 1e-9; lane record:
hatch `~/workspace/art-format-gaps-20261227/KEEPER-CURE-PYTHON.md`).

```
torogao-mocap from-stage --stage S.json --name N --out DIR [--config C]
torogao-mocap freeze     --clip CLIP.json --check-bin BIN
torogao-mocap laplace    --stage S.json --name N --expect-period S [--expect-lag-ms M]
torogao-mocap build-rig  --glb G.glb --out rig.json
torogao-mocap estimate   --video V.mp4 --name N --out DIR [--config C] [--mediapipe-lib P]
```

`from-stage` consumes a **frozen stage document** — the estimator's
output frozen as data (JSON: `meta`, `world` (N,33,3, null =
missing), `visibility`, `image` (N,33,2), optional `hands` /
`face`) — and writes `N.clip.json` (draft) + `N.loss.json`.
Video is reference-only: `estimate` is the one subcommand that
reads a video, and motion enters the engine only as this
deterministic rig/curve data.

`freeze` validates the draft with `motion-clip-check`, freezes it,
and revalidates the frozen document. Exit codes: 0 = frozen and
revalidated; 3 = draft valid but the frozen document failed
revalidation via TG-CLIP-FREEZE-MISMATCH (a bench regression —
see `FINDING-torogao-format-f64.md`); anything else = invalid.

## The estimator stage (converted 2026-12-28, row 165)

The estimator was this conversion's named residue until row 165:
`mocap/estimate.py` is now the Rust crate
**`crates/torogao-mocap-estimate`**, exposed as
`torogao-mocap estimate`. It drives MediaPipe's own task runtime —
the same `libmediapipe.so` the Python wheel calls through ctypes —
over its C API, and decodes video through FFmpeg's libraries (the
swscale RGB conversion is byte-identical to OpenCV's on the corpus;
proven on the banked takes before the build). The conversion was
gated by a differential against the Python original on the banked
takes: stage arrays bit-identical, `.stage.npz` member payloads
byte-identical, meta document byte-identical (record: the KC
row-165 entry in
hatch `~/workspace/art-format-gaps-20261227/KEEPER-CURE-PYTHON.md`).

The runtime library is provisioned, not committed:
`fetch_lib.sh` downloads the pinned mediapipe wheel and extracts
`lib/libmediapipe.so` (SHA-256-pinned, like the models). Model
files are not committed either (`fetch_models.sh` downloads them;
`config/default.json` pins each by SHA-256 and the estimator
refuses a mismatched file). Any model artefact goes through the
estate model gate before first load. The estimator's contract with
the engine is the frozen stage document above; everything after
estimation is Rust.

Python remaining in this scope, by ruling (KC8 record):
`validate/gt_scene.py` (Blender-host `bpy`) and
`validate/gt_score.py` (its scorer) stay as the named retained
pair. `requirements.txt` was removed with the estimator: its only
live consumer was `estimate.py` (gt_score already imports mocap
modules the Phase-3 conversion deleted, so it has not run since;
that breakage predates this row and is named in the record).

## Design (unchanged from the Python pipeline)

- **Estimator**: MediaPipe PoseLandmarker Heavy (BlazePose GHUM),
  Tasks API, IMAGE mode — stateless per frame, so the estimator is
  a pure function of (frame, pinned model); temporal behaviour
  lives in the cleanup stage, where it is named and inspectable.
  FaceLandmarker blendshapes and HandLandmarker world landmarks
  ride the same stack as auxiliary channels.
- **World-frame conversion**: MediaPipe world landmarks are
  y-down; they are negated in y at ingest into the right-handed
  y-up frame the solver assumes.
- **Cleanup** (deterministic, named, in order): confidence gate
  (visibility τ = 0.5) → spike reject (3.0 m/s cap) → gap fill
  (linear ≤ 15 frames; longer gaps held and reported) →
  Savitzky–Golay (window 5, poly 2) → foot pin (contact = ankle
  within 0.04 m of clip ground; x/z pinned to the run median,
  min run 4 frames). No learned components anywhere in cleanup.
- **Retarget**: analytic construction frames from landmark
  geometry; per-joint world delta against the same construction
  applied to landmarks synthesised from the rig's own rest pose,
  so the solver is exact by construction on true landmarks.
  Driven: 20 joints. Not driven (named loss): ToeBase, eyes,
  fingers from body capture, hair, cloth, twist joints. Hips
  translation carries a full depth (z) track (see the emit stage's
  diagnostics in the loss report for its named residual losses).
- **Rig**: `retarget/canonical162.json`, hierarchy SHA-256
  `a570e608…` (the clip `rig` value). Rest pose is derived from
  the GLB's inverse bind matrices — regenerate with
  `torogao-mocap build-rig`. The GLB's node transforms disagree
  with the bind pose by up to ~1.9 cm on arm/foot joints; do not
  rebuild the rest pose from node transforms.

## Determinism

Same stage document + same config → byte-identical draft, every
run (the Rust stages are pure float64 functions with deterministic
operation order; twin-run byte equality is a lane gate). The
estimator runs CPU-only in IMAGE mode; two fresh landmarker
instances produce byte-identical landmarks, and the Rust estimator
reproduces the Python estimator's stage documents bit-for-bit on
the banked takes (row 165 differential). Model files are
SHA-256-pinned.

## Validation

- The Python ground-truth loop (`validate/gt_scene.py` +
  `gt_score.py`) and its headline numbers live in the lane record
  of the original pipeline (2026-11-27): solver floor 1.17 cm;
  end-to-end 22.3 cm mean joint error on the body-visible GT
  variant. The Laplace reference check's signal functions are in
  the crate (`laplace` subcommand over a frozen stage).
- The hips-translation battery is a Rust test
  (`crates/torogao-mocap/tests/hips_battery.rs`, ported from the
  Python battery, which still runs its V5 real-estimator check
  from git history).
