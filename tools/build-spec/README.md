# build-spec — the extraction-to-build-spec/1 toolchain (C6, in-tree)

Census → build-spec converter + verifier for
`extraction-to-build-spec/1`: one extracted character, translated
from a landed intake/mesh census into the shape the foundry consumes.
Schema of record: `schema/extraction-to-build-spec-1.schema.json` +
`schema/SCHEMA.md` (the companion `part-spec/1` contract, its schema
and skinning extension are documented there; the verifier enforces
them too). Mechanism/schema only.

The toolchain is the Rust crate `crates/torogao-build-spec`
(binaries `build-spec-convert`, `build-spec-measure-glb`,
`build-spec-verify`), ported from the former Python scripts in
`src/` (removed at conversion; the port is byte-identical against
ground truth captured from the Python originals — see the crate's
`tests/differential.rs`, gated on `TOROGAO_BUILD_SPEC_GT_DIR`).

## By hand

1. **Convert:** `build-spec-convert <census.json> <model_name_en> <out.json>`
   (deterministic — same census bytes in, byte-identical spec out).
2. **Measure a GLB:** `build-spec-measure-glb <rig.glb> <anchor_name> <measure.json> <spec.json>`
   (T14 / GAP-18 bindpose proportions from the GLB's own skeleton).
3. **Verify:** `build-spec-verify <spec.json>` prints ACCEPT or a
   named REJECT; exit 0/1.
4. **Gate:** `build-spec-verify --selftest <spec.json> --census <census.json> <model_name_en>`
   — the clean instance must ACCEPT and every planted control must
   TRIP by its named code in the same run; a clean accept without its
   controls is UNVERIFIED, not PASS. Part-specs gate with
   `build-spec-verify --selftest-part <spec.json>`.

## By code

The same surface to surgical precision: the crate's three binaries
are the whole toolchain — no state, no side channels; the spec
document is the record, hash-bound W-5 style (`spec_hash` over the
canonical instance minus its hash block, `geometry_hash` over the
census entry consumed).

## Sections added by T3 / GAP-07

- `bindpose_proportions` — S-A1 made mechanical: segment lengths from
  bindpose translations only (`derived_from: "bindpose-translations"`;
  avatar-fed proportions are refused by name), head-unit ratio
  against assembled height, all recomputed by the verifier.
- `corrective_budget` — S-A4 / M-7: corrective bones and shapes in
  their own fields, never folded into base counts; the verifier
  re-derives the classification (`layer-name-census/1`) from
  `anchors[]` / face-panel names.
- `variation_carrier` — S-A2: closed vocabulary
  panel / kit / redraw / deformer-set with fixed budget units;
  `slider` is refused by name.

Trial instance: `out/yanagi.build-spec.json` (ZZZ Yanagi, from the
sha256-pinned census of record in its provenance).
