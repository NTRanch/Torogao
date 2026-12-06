# Face crosswalks — ARKit-52 → estate panels

A crosswalk register (`torogao-facecrosswalk/1`) is the data
that lets a `torogao-facecurves/1` performance land on an
estate anime face whose shape-key panel is estate-named. It
exists because the bridge's no-silent-loss law (correctly)
refuses to bake ARKit channel names onto a panel that does not
carry them: Gate 1 landed 52/52 on the ARKit-named test face
and 0/52 on Wrenna. The register is the missing piece, kept as
**data, per face**, so it can be reviewed, diffed and extended
without touching code.

## Files

- `<face>.crosswalk.json` — one register per face
  (`wrenna.crosswalk.json` is the first).
- Consumed by `adapters/blender/a2f_crosswalk_bake.py`
  (bake), `a2f_crosswalk_verify.py` (census comparison) and
  `a2f_mouth_check.py` (mechanical mouth tracking), all sharing
  `a2f_crosswalk_core.py` for the register semantics.

## Register anatomy

- `face` — id, blend of record, target object, panel
  description, growth note.
- `panel_measurements` — every panel key's slider range and
  max vertex travel at value 1.0, measured on the blend of
  record (method stated in the file). The bake re-reads the
  live ranges and **fails** if a driven key's range no longer
  matches the record: a changed panel must be re-measured and
  the register re-issued, never baked against stale scales.
- `scale_basis` — how scales were derived for this face, in
  prose, including what was deliberately *not* done.
- `rows` — `{arkit, estate, scale, tier, note}`. Tier 1 is a
  direct deformation analogue; tier 2 is a viseme fold (the
  estate mouth panel is viseme-organised, so the five viseme
  keys plus Talk are driven by stated combinations of mouth/jaw
  channels). A channel may appear in several rows; an estate
  key may receive several rows.
- `combine` — one rule per driven key: `max`, `mean` or `sum`
  over its rows' scaled values, per frame. Combined values
  clamp to the key's measured slider range; every clamped
  frame is counted in the bake report.
- `arkit_unmapped` — every ARKit channel with no estate home,
  each with the visual meaning of the loss. Dropping is a
  recorded decision, never a default.
- `estate_undriven` — every panel key no row drives, each
  with the reason (expression composite, fractional variant of
  a driven key, idiom shape, or a signal ARKit does not
  carry). This list is also where it is recorded which keys
  A2F can never drive.
- `bone_passthrough` — the bone channels (the closed registry
  in `crates/torogao-a2f-bridge/src/curves.rs`) this face's rig
  carries on pose bones of the same names. The bake keys them
  **verbatim** in the same pass as the panel: no scale, no
  combine rule, no clamp — bone values are radians / metres,
  not unit weights. A document's bone channels must be a
  subset of this list; declaring a channel the document does
  not use is a rig capability statement, not an error, and
  *not* declaring one the document uses refuses the bake.
  Axis semantics belong to the rig, never the register: the
  per-eye (rotation.x, rotation.y) pair reads pitch/yaw on
  vertical eye bones and pitch/roll on forward-pointing ones.
  The register carries values; it does not interpret them.

Accounting is total or the bake refuses: document blendshape
channels = routed + unmapped; document bone channels ⊆
bone_passthrough; panel keys = driven + undriven;
measurements = panel. Adding a girl means measuring her panel
and authoring a new register file — no code changes. Growing
a panel (Wrenna 36 → 48–56 keys) means re-measuring and
extending her register: new keys enter under `estate_undriven`
until rows are authored for them.
