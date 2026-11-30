# Bloch candidate — Torogao cast 3D models (2026-11-04)

- **origin_lane:** ntranch
- **content_label:** sfw
- **evidence:** `~/workspace/torogao-models-20261104/MODELS-REPORT.md`;
  per-girl `RECORD.md` + `evidence/` in the same tree; builder at
  `build/build_character.py` (D-654 generalization + cast extensions).

## Lessons

1. **Evaluated-mesh strain probes must copy vertex vectors before
   `to_mesh_clear()`.** Storing `v.co` references and clearing the
   evaluated mesh leaves use-after-free reads: the first sampled
   frame returned `inf` strain on a healthy rig while later frames
   read plausible values from not-yet-reused memory. Copy with
   `Vector(v.co)`. (Same class as the D-567 rule: a measurement is
   only as good as its evidence path.)
2. **Non-monotonic `frame_set` in a strain/render probe needs
   `view_layer.update()` before `evaluated_depsgraph_get()`.**
   Without it, the first sampled frame silently evaluates the
   previously-set frame's pose (a 1 mm weld edge "strained" 1678x
   because the mesh was still in the previous pose). Ascending
   render loops mask the bug entirely.
3. **Knee flexion sign on the canonical Mixamo base is negative X**
   (pose-bone local space): `Leg +76 deg` folds the shin backward
   under the thigh (a kneel), `Leg -76 deg` gives the seated shin.
   The builder's strain pose never distinguished the two; the first
   animation proof did. Pose libraries should record the sign
   convention next to the pose, not rediscover it per build.
4. **torogao-motion-clip/1's id charset bars ':'**, so Mixamo bone
   names cannot travel in clips verbatim. A character-specific
   SkeletonDef that renames `mixamorig:X -> mixamorig_X` and records
   the mapping inside the def document binds and evaluates cleanly;
   the rename is a format constraint, not a rig defect.
5. **Hardcoded canonical constants inside a spec-scaled builder are
   unscaled leaks.** The D-654 builder scales SPEC fields
   (`_scale_spec`) and post-scales hair/outfit parts, but the ear
   ellipsoid inside `build_head` used literal canonical constants
   (centre z 1.566, x ±0.0695) — for a girl at z_scale 0.893 her ears
   floated ~15 cm above her scaled head as visible shards, while at
   z_scale ~0.99 the same defect hid inside the hair. Any constant
   that names a body position inside a scaled builder must be
   multiplied by the scale factors at the point of use, and the
   audit is a grep for literals, not a visual pass at one scale.
6. **A hair scalp cap must be checked against the head loft it
   covers, in the same coordinate space.** The template's cap
   ellipsoid topped at z 1.667 while the head loft reaches 1.686
   with wider radii above z ≈ 1.62 — every girl in two fleets wore
   a skin dome above the fringe band, camouflaged by pale hair
   colours at gate render sizes. Envelope arithmetic (cap radius ≥
   head radius at every shared z) belongs in the build record.
7. **Pose-bone location keys are absolute metres.** A hips-location
   staging tuned on a 0.98-scale girl sinks a 0.89-scale girl
   through her bed. Location keys in authored shows scale by the
   character's z_scale ratio, like every other length in the rig.
8. **The estate iris-centroid gaze meter is colour-limited**: red
   and gold irises fall outside its blue-dominant/distance masks
   (Prima read 0 iris px). The colour-free pair (white-occlusion
   ratio + blink crop-diff fraction) carried the blink verdict for
   the whole D-654 fleet and this cast alike; gaze for warm-iris
   girls is evidenced by crop difference + visual read until the
   meter learns a per-girl iris colour from the spec palette
   (already partially implemented in gate_fleet.py — the distance
   arm needs the rendered (linear) colour, not the sRGB intent).
