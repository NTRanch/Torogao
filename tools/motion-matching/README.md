# tools/motion-matching — pose-search locomotion assembly

Motion matching over `torogao-motion-clip/2`: a pose-search
database, trajectory+pose features, and a stitch that replays
picked segments. Landed into the tree by **G-7 (2026-12-11)**
from two workspace programmes of record:

- lane 6's motion-matching prototype + VERDICT (2026-12-04,
  `industry-methods-programme-20261204/motion-matching/`),
- the locomotion corpus programme + closed-loop stitch tranche
  (2026-12-05, `.../motion-matching-locomotion-20261205/`).

## Layout

- `mm.py` — the mechanism (Clip/Rig/FK, features, DB, census).
  Unmodified from lane 6 (sha256 of record in the tranche record).
  Ported 2026-12-28 to `crates/torogao-motion-matching` (module
  `mm`); the Python file's documented CLI never existed in code
  (argparse imported, no entry point), so it ports as library.
- `mm_cli.py` — drive/census driver (Rust bin `mm-cli`). G-7 changes, marked in-line:
  drive outputs now carry the **full** canonical162 hierarchy
  SHA-256 as `rig` (lane 6 wrote a 16-hex prefix, refused by the
  validator as `TG-CLIP-RIG-IDENTITY`) and an op_log op within
  the 128-byte field limit (lane 6's was 132 bytes,
  `TG-CLIP-FIELD-TOO-LONG`). Channel data is unchanged.
- `stitch_closed.py` — the closed-loop stitch (Rust module
  `stitch` in the same crate): trajectory servo +
  heading servo + switch blend over `mm_cli.drive`'s picks
  (frozen parameters GAIN=1.0, U_MAX=0.040 m/frame, SLEW=0.20
  rad/pick, BLEND_SWITCH=10). With the discipline disabled by
  parameters it reproduces the open-loop baseline exactly.
- `corpus/` — the 13-clip authored locomotion corpus on
  canonical162 (1590 frames @30 fps) + `manifest.json`
  (per-clip sha256, step census, DB admission 1230/1230).
  Regenerate: `cargo run -p torogao-motion-matching --bin
  build-corpus` then `--bin make-manifest` (twin-run
  byte-identical; the Python originals were removed 2026-12-28
  after the Rust port passed its differentials — see the crate's
  tests/differential.rs).
- `queries/` — the two evaluation query performances of record
  (ayaka3s mocap draft, Wrenna R6 frozen dance) + the
  canonical162 characterisation + the ayaka stage data the
  mocap z-root battery consumes.
- `eval/` — the verdict re-run FROM THIS TREE (see below):
  `baseline/` (open-loop stitch), `tranche/` (closed-loop
  stitch), `freeze-proof.json` (every corpus clip and drive
  output: validate → freeze → revalidate).

## The verdict, re-run from the tree (2026-12-11)

Same drives, queries, controls, and eight pre-registered criteria
as the 2026-12-04 VERDICT and the 2026-12-05 programmes:

| Criterion | 2026-12-04 (lane 6) | Tree baseline (open-loop) | Tree tranche (closed-loop) |
|---|---|---|---|
| FK controls C1/C2 | PASS | PASS | PASS |
| Shuffle trips ≥5× | — | PASS (143×) | PASS (143×) |
| Drive A step ≤ 120 mm | FAIL — 1265 | PASS — 110.8 | **PASS — 108.5** |
| Reverse step ≤ 120 mm | FAIL — 406-class | FAIL — 174.5 | **PASS — 95.0** |
| Drive A root RMSE ≤ 0.250 m | — | FAIL — 1.068 | **PASS — 0.142** |
| Reverse root RMSE ≤ 0.243 m | — | FAIL — 2.275 | **PASS — 0.056** |
| Reverse hip mean ∈ [0.55, 1.15] | FAIL (sank) | PASS — 0.969 | PASS — 0.969 |
| Reverse hip final > 0.5 m | FAIL (−1.77) | PASS — 0.976 | PASS — 0.976 |

**8/8 with the closed-loop stitch** (`eval/tranche/tranche-summary.json`,
twin-run byte-identical). Supplementary locomotion queries
(held-out authored path, leave-one-out turn): tranche RMSE
0.011 / 0.012 m, steps 104.7 / 99.2 mm.

Run it: `cargo run -p torogao-motion-matching --bin run-eval`
(baseline) then `--bin run-eval-tranche`, `--bin suppl-eval`,
`--bin suppl-eval-tranche` (each takes `--root
tools/motion-matching` when run outside the repo root).

## Named limitations (carried from the tranche record)

- Foot-ground contact is unmeasured by the criteria: the servo
  warps root deltas and stance feet slide by the correction
  amount (bounded by U_MAX). The estate's `contact_slide`
  instrument is recorded defective. Acceptability is an
  Owner's-eye question on a render.
- Facing lag: the heading servo bounds facing change to
  0.20 rad/pick; during sustained query spins the output's
  facing lags the query's instantaneous heading.
- The queries are in-place dances; trajectory RMSE against a
  locomotion database is a category-mismatched instrument. The
  criteria were pre-registered and are met as registered.
- **Owner's eye: NOT RUN.** All artefacts here are
  construction-class data; no quality claim is made on
  instruments alone.
