# REBUILD 3 REPORT — Torogao cast 3D rig fleet (D-1001, 2026-11-05)

Commissioned by Owner ruling D-1001 (2026-11-05 04:40 PST): third rebuild of
the six-girl Torogao cast rigs, targeting the residual hairline seam left by
build 2 (MODELS-REPORT.md §Defects item 4). **Landed as the fleet of record.**
Build 2 is preserved in full under each girl's `v2/` directory. No push.

## The fix

One builder change at the cause, uniform across all six girls — no per-girl
patching. In `build/build_character.py` (md5 ee7abdb090f3cef2ddaebceebe7d7ee7;
build-2 script snapshotted at `rebuild3/build_character_build2.py`), the
scalp-cap face-cut constant went **1.632 → 1.60**:

- Build 2's cap rim sat on polar ring 5 (canonical z 1.646); the fringe's top
  edge is at z 1.640 — an ~8 mm band of skin showed between rim and fringe.
- At 1.60 the rim drops to ring 7 (canonical z 1.6024), behind the fringe
  curtain (fringe spans ~1.598–1.640 canonical).
- Hair part delta, every girl: **+10 verts / +12 faces** (the two extra cap
  rings). Every other part census is identical to build 2; the body is
  untouched.

## Gate battery (same bars as build 2) — all six PASS

| Girl | Body census | Bones | Morphs | Torogao ingest | BQ-5 strain max | Blink white occ. |
|---|---|---|---|---|---|---|
| Prima | 3084 / 4302 ✓ | 54 | Basis + 36 Fac_ | 4 meshes, 36 targets, check complete, governed 10, problems [], 7 states resolve | 0.5603 (hip_L) — = build 2 | 1.0 |
| Yui | 3084 / 4302 ✓ | 54 | Basis + 36 Fac_ | same, complete | 0.1226 (hip_L) — = build 2 | **0.9159 — unchanged** |
| Alma | 3084 / 4302 ✓ | 54 | Basis + 36 Fac_ | same, complete | 0.6281 (hip_L) — = build 2 | 1.0 |
| Sloane | 3084 / 4302 ✓ | 54 | Basis + 36 Fac_ | same, complete | 0.6335 (hip_L) — = build 2 | 1.0 |
| Lux | 3084 / 4302 ✓ | 54 | Basis + 36 Fac_ | same, complete | 0.5508 (hip_L) — = build 2 | 1.0 |
| Piper | 3182 / 4386 ✓ | 54 | Basis + 36 Fac_ | same, complete | 0.6229 (hip_L) — = build 2 | 1.0 |

BQ-5 posed strain is bit-identical to build 2 per girl (body geometry
untouched by the fix). Blink: **Yui's 0.9159 sliver is unchanged** — her
channel-depth values match build 2 exactly; the rebuild neither cures nor
worsens it, reported as-is per the brief.

## Seam verdict (the point of the rebuild)

New instrument: `build/hairline_gate.py` — crown + both-temple close-up
renders (768×768) plus a ray-cast seam metric (front rays over canonical
z 1.590–1.675; seam band = z 1.636–1.652, first-hit Hair vs Body).

| Girl | Band skin-first fraction, build 2 | Build 3 | Verdict |
|---|---|---|---|
| Prima | 0.2537 | **0.0000** | seam gone |
| Yui | 0.2537 | **0.0000** | seam gone |
| Alma | 0.0195 | **0.0000** | seam gone |
| Sloane | 0.2537 | **0.0000** | seam gone |
| Lux | 0.2537 | **0.0000** | seam gone |
| Piper | 0.3044 | **0.0000** | seam gone |

Remaining skin-first rays in build 3 exist only at canonical z ≤ 1.602 —
the open forehead below the fringe's lower edge: the face opening working
as designed, not a seam remnant. Per-girl close-up sheets:
`<girl>/hairline-sheet.png` (build-2 row over build-3 row; crown, temple L,
temple R); metric JSON + crops in `<girl>/evidence-v2ref/` and
`<girl>/evidence-v3/`. Pax visually confirmed the band's disappearance on
Prima (crown), Yui (crown) and Piper (temple L) sheets. The Owner's eye
admits; no admission is claimed here.

## Arcs: re-rendered (all six, both shows)

Neutral-proof frame diffs (v3 vs v2, frames 0/24/45/60/84/95) moved for
every girl — the change is confined to narrow head-row hairline bands
(changed fraction ≤ 0.0006, MAD ≤ 0.0002) — so, fleet-of-record renders
being geometry renders, **all six solo arcs and neutral proofs were
re-rendered from build-3 geometry** (uniform treatment; 96 + 360 frames
per girl + MP4s). Re-exported clips replay deterministically through
torogao-motion-clip/1 and are **byte-identical to build 2's clips** for all
six girls and both shows (channel data is geometry-independent); replay
hashes match build 2 exactly, e.g. Prima neutral
`a3770d899030940de7bbd06a2daa83a6d8dc441f7b90fc03b54907d25e18986c`, arc
`84b8c442a16d66f17a4faf2b8460727be6649411dc3836771c67ad2df66ca8a4` (full
hashes in each girl's RECORD.md + `anim-*/replay-proof.json`).

## Two build-2 defects found and cured during the rebuild

1. **Yui's sprawl lift was render-path-only and had been lost.** MODELS-
   REPORT defect 6 records the cure (+0.10 m sprawl lift for Yui), but it
   lived only in primo's working show copies; primo's build-2 tree was
   deleted before this rebuild, and the sandbox shows are unlifted. A first
   rebuild-3 pass reproduced the defect exactly (Yui sunk through her bed
   in sprawl frames; posed strain verts sat exactly 0.100 m below build
   2's at frames 84/95). Recovery was exact, from build 2's own shipped
   clips: gen_clip copies `hips_loc` verbatim, so the clip translations
   are the rendered show values — hips y +0.05 at the last pre-sprawl key,
   +0.10 on every sprawl-segment key (neutral keys 68, 72–92; arc keys
   174, 180–354). Rebuild 3 renders Yui from the recovered shows,
   preserved at `rebuild3/yui-neutral-show-lifted.json` and
   `rebuild3/yui-arc-show-lifted.json`. After the fix: her clips,
   skeleton and channels are byte-identical to build 2's, replay hashes
   match, posed strain verts equal build 2's at every sampled frame
   (max |Δz| = 0.0), and sprawl-frame diffs dropped from 6.3 % changed
   pixels to ≤ 0.008 %, hairline rows only.
2. **Governed expression maps were nearly reverted to the raw template.**
   The R3 build copied `build/expression-map.json` / `param-map.json`
   directly — the D-654-era templates still stamped "Vivienne", with
   Fac_Pupil_Heart present for Sloane, Lux and Piper, whose build-2
   governance strips it (heart pupils are the cast trio's motif). Because
   the rebuild changes geometry only, **build 2's governed per-girl maps
   were carried forward byte-identical** and Gate C was re-run against
   them on the build-3 GLBs: PASS for all six (governed 10, problems [],
   7 states resolve; evidence refreshed in `<girl>/evidence/`).

## Execution discipline

- All primo work file-mediated detached (D-567); status read from files,
  never handoffs. Build files md5-verified on primo before every launch.
  Blender 5.2.3 official build, nice -n 10, one job at a time; the A6000
  generation queue (D-997/D-998) was not disturbed (this work is CPU-only).
- One internal failure, caught by artefact checks, not exit codes: the
  first Yui re-render script passed anim.py's arguments in the wrong
  order; headless Blender exited 0 having rendered nothing. Caught by the
  frame-count assertion, fixed, re-run clean.
- Landing rule honoured: build 2 stayed the fleet of record until every
  gate passed; only then were files swapped, with build 2 preserved under
  `<girl>/v2/` and glb/blend md5s verified against the staged outputs.

## Cleanup

- Primo working tree `~/.local/share/pax/torogao-models-20261104-r3/`
  (1,180,973,607 B apparent) removed after landing verification.
  Primo /home free space, df -B1 measured around the removal:
  869,097,140,224 B → 869,264,179,200 B (**+167,038,976 B** actual; the
  gap vs apparent size is btrfs zstd:3 compression). (The task-start
  baseline of 874,131,030,016 B predates other night work on primo and
  is not used as the delta basis.)
- Sandbox staging duplicate (`rebuild3/staging/`, 1,124,939,004 B
  apparent) removed after landing; `rebuild3/` keeps the driver, the
  build-2 script snapshot, the recovered Yui shows, and the frame-diff
  record.
