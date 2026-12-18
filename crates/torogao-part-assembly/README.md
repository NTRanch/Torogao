# torogao-part-assembly — the separable-part assembly builder (C7)

A character is authored as **separable pieces assembled into a
whole**: every piece with a named pivot or seam, a draw order among
its neighbours, palette/material anchors, and a proportion
reference. This crate is the builder for that doctrine. It ingests
the C6 spec shapes, assembles the parts, and gates the result
**per part and as an assembled whole** — an assembly that passes
per part but fails whole is a FAIL, reported as such.

## Inputs (the spec is the surface)

| Format | Medium | Proving instance |
|---|---|---|
| `extraction-to-build-spec/1` | 3D (parts on skeleton anchors) | ZZZ Yanagi (C6) |
| `cubism-creation-handoff/1` | Live2D-class (parts → drawables → deformers) | radium-live2d (F3 packet) |
| `part-spec/1` | flat 2D | C6 fixture |
| `part-spec/1`, C9 pixel shape | pixel (bounds + pixel payloads) | C9 valid-scout |

Skinning (GAP-01): a `part-spec/1` spec may carry the optional
`part-spec-skinning/1` block (schema of record:
`torogao-format::part_spec_skinning` — bone chain, per-vertex
weights or a named `weights_ref`, texture-page assignment, and
the M-6 weight-distribution class, under the S-A5 stratum rule:
3D = hard 4-influence ceiling, 2D = uncapped by design). The
builder DISPOSE-checks every declared block: it is carried into
the assembly document by name (verbatim under `skinning`) with
a `SKINNING_DISPOSE` row per part and a `SKINNING_STRATUM_RULE`
row, or the spec is refused by name. It is never silently
dropped.

Schemas of record: `~/workspace/extraction-creation-skills-20261206/c6/schema/`.
Worked examples live in this crate's `tests/fixtures/` — copy one and
edit it; that is the intended way to author a new spec by hand.

## By hand

1. **Author or edit the spec JSON.** Every field the gates read is a
   named field in the document — pivots, draw orders, palette
   anchors, seam margins. There is no other state to adjust.
2. **Verify:** `part-assembly verify --spec my-character.json`
   prints the full gate report. Exit 0 = every gate passed,
   1 = a gate failed (the report names which part, which gate, and
   the measured evidence), 2 = the spec was refused by name
   (malformed, unknown format, or a hash binding that does not
   recompute).
3. **Assemble:** `part-assembly assemble --spec my-character.json
   --out assembly.json --gates gates.json` writes the
   `part-assembly/1` document (the stack in draw order, bindings,
   composite for pixel, all hash-bound) and the
   `part-assembly-gates/1` report. A failed assembly still writes
   both documents — the failure is evidence, not silence.
4. **Read it back:** `part-assembly show --assembly assembly.json`
   prints the stack in draw order with its bindings.

Fixing a failure is editing the spec and re-running: the documents
are the record, exactly as with meshfit's fitting record. Nothing
is adjusted in a side channel.

## By code

The same surface, to surgical precision: the `part-assembly` CLI
from any driver, or the library (`assemble_bytes` / `assemble`)
in-process. Output is deterministic — the same spec assembles to
the same bytes on every run (canonical JSON, W-5-style self-hash;
the twin-run test is the standing proof).

## The gates

Per part: `PIVOT_RESOLVES` / `PIVOT_PLACEMENT` (the pivot exists
and sits where the part can turn on it), `MATERIALS_RESOLVE` /
`PALETTE_EXACT` (anchors resolve into the palette of record,
exactly), `PIXELS_SHAPE` + `PART_DRAWN` (the part is drawn
complete, stored to its full bounds), `SEPARATION_DECLARED`,
`PROPORTION_NAMED`, and the Live2D chain gates
(`DRAWABLE_PARENT_RESOLVES`, `DEFORMER_CHAIN_CLOSES`,
`PART_TREE_CLOSES`).

Whole assembly: `DRAW_ORDER_TOTAL` (unique slot orders; variants
share their base's slot, and in the flat leg co-members of one
swap group share their group's slot — uniqueness is across
slots, with equality along the authored array only inside one
swap group, per C7-DIFF finding F2), `DRAW_ORDER_SOURCE_AGREEMENT` (the
declared order agrees with the source's own order evidence — the
census material order, the moc3 draw-order table, the authored
array), `SEAM_CONTINUITY` (the anchor tree closes; abutting pixel
parts carry a pixel on at least one side of every seam column),
`SILHOUETTE_PROPORTIONS` (3D stations re-read from the assembled
anchor set and recomputed), `ASSEMBLY_COUNTS_RECONCILE` (Live2D —
moc3 geometry is not in the packet (G3), so counts against the
census of record are the silhouette evidence that shape carries),
`PALETTE_ANCHOR_PRESENT`, `FACE_PANEL_CONSISTENT`,
`CANVAS_CONTAINMENT`, and the pixel `ROUNDTRIP_FIELDS` (the
assembly document reconstructs the input manifest field-for-field
and re-composites to the same hash).

## Raster part cutting (`part-cut-spec/1`)

The second surface of this crate cuts a finished raster (a
painted character on one canvas) into puppet parts. The spec
is again the surface — one JSON document:

- `canvas` — the source image's size; any other size is
  refused (`CANVAS_MISMATCH`).
- `cuts` — the parts in authoring order. Each cut names a
  `path`: an SVG-subset vector boundary (`M`/`L`/`Q`/`C`/`Z`,
  absolute canvas coordinates) that a human edits as text, or
  `"*"` for "the rest of my parent". A cut may name a
  `parent` (declared earlier): a child may only draw on its
  parent's pixels — nested subdivision — and siblings are
  cut front to back, so an earlier sibling claims an overlap
  first. The parent's own layer is what no child claimed.
- `under` — the completion painted into the hole a part
  leaves in its parent, for when the part moves: an integer
  0–100 (extend the surrounding paint that many pixels,
  default 3), `"x"` / `"y"` (interpolate across the hole
  along that axis), or `"skin"` (two-dimensional
  interpolation with outlier suppression, for small holes in
  near-uniform paint). All four are deterministic
  interpolations of the surrounding paint.
- `inlays` — a flat colour painted over a named part's
  completed layer, for residual artefacts interpolation
  cannot remove.
- `thresholds` — the recomposition gate's bounds, with
  named defaults (partition: IoU ≥ 1.0, mean error ≤ 0,
  high-error pixels ≤ 0; completion: mean ≤ 0.02,
  high-error ≤ 1% of canvas).

Commands: `part-assembly cut --spec S.json --source IMG.png
--out DIR` writes one full-canvas PNG per part (the
delivered layer: original pixels plus completion) and the
`part-cut-report/1` document (per-part pixel counts and
SHA-256s, per-stage metrics, gate rows). Exit 0 pass / 1
gate failure / 2 refusal by name, as everywhere in this
crate. `part-assembly check --source PARENT.png --layers
A.png,B.png` runs the recomposition gate over layers from
any source (named back-to-front): silhouette IoU,
mean premultiplied error, and high-error pixel count
against the reference. `part-assembly retain --parent
P.png --layers ... --out DIR [--inside I.png]`
restores colours a split distorted: where one layer
contributes at least half of a pixel, that layer's colour
is set back to the parent's.

The cut gates: `PART_NONEMPTY` (a cut that claims no
pixels is a failure, not a part), `CHILD_CLIP` (path
pixels outside the parent are clipped and named; a spec
may allow them via `allow_clip_overflow`), and per parent
plus whole-canvas `RECOMPOSITION_EXACT` /
`COMPLETION_PERTURBATION` — the partition layers must
recompose to the source exactly; the delivered layers
(completion included) must stay inside the perturbation
bound. The planted-defect controls live in
`tests/cutting.rs`: an erased block, a recoloured pixel,
and a shifted layer must all trip the gate.

## Consumers

The weighted-mesh puppet runtime and the fathom
payload-extraction rung produce/consume these shapes; the builder
depends on neither — `part-spec/1` is the contract. The 3D leg's
assembly document is the structural assembly (names, counts,
bindings — the source terms carry no geometry); the foundry-side
builder that owns geometry consumes it downstream.
