# Bloch candidate — Torogao cast rigs, rebuild 3 (D-1001, 2026-11-05)

- **origin_lane:** ntranch
- **content_label:** sfw
- **evidence:** `~/workspace/torogao-models-20261104/REBUILD3-REPORT.md`;
  per-girl `RECORD.md` "Rebuild 3" sections + `evidence-v3/` /
  `evidence-v2ref/` hairline metrics in the same tree; builder diff is one
  constant in `build/build_character.py` (build-2 snapshot at
  `rebuild3/build_character_build2.py`).

## Lessons

1. **A rim defect measured in world units is usually a grid-placement
   defect.** The scalp cap's face-cut constant (1.632) landed the cap rim
   exactly on a polar construction ring (z 1.646), ~8 mm above the
   fringe's top edge (1.640) — a continuous skin band. Nudging the
   constant within the same ring interval would have changed nothing;
   the cure was moving the cut to the ring on the far side of the
   occluder (1.60 → ring 7, z 1.6024, behind the fringe curtain). When a
   boundary artefact persists, locate the boundary against the discrete
   construction grid (rings, segments, texels), not just in world units.
2. **A fix that lives only in a working copy is a lost fix.** Build 2's
   Yui sprawl lift (MODELS-REPORT defect 6) existed only in the primo
   render-path show files; the tree was deleted, the sandbox shows were
   unlifted, and the "cured" defect silently returned in the next
   rebuild — while the shipped build-2 renders still showed it cured.
   Fixes belong in the artefact of record. Corollary: shipped artefacts
   that embed their inputs verbatim are recovery sources — gen_clip
   copies `hips_loc` into the clip unchanged, so build 2's clips were a
   lossless record of the lost shows, and the lift was recovered to the
   exact key set (hips y +0.05 at the last pre-sprawl key, +0.10 on
   sprawl keys) rather than re-tuned by eye.
3. **Geometry rebuilds must carry governed data files forward
   byte-identical.** Rebuilding from the shared template directory
   reverted per-character governance in `expression-map.json` (a stale
   template character stamp, and a motif — heart pupils — restored for
   three girls whose governance strips it) while every geometry gate
   still passed. Data-of-record files are inputs to a rebuild, not
   outputs of it; the consuming gate (Torogao ingest) was re-run against
   the carried-forward maps before landing.
4. **Headless Blender exits 0 when a `--python` script raises.** A
   driver step with swapped arguments "succeeded" and rendered nothing.
   Gate drivers must assert on produced artefacts (frame counts, output
   files, parsed result JSON), never on the Blender process exit code.
