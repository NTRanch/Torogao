# extraction-to-build-spec/1 + part-spec/1 — schema documents

**Commission:** C6 (adaptation report §4/C6; §3 amendments 1–2 define the
report-level hand-off contract these schemas mechanise). **Status:** v1,
landed with converter + verifier in this directory; gate results in
`~/workspace/extraction-creation-skills-20261206/C6.md`.

Machine-readable forms (estate convention — a versioned format name string
in every instance, a sha256 manifest/binding beside the payload, in the
shape of `environment-package/1` and the foundry spec's
`record = "strobe-character-record/1"` line):

- `extraction-to-build-spec-1.schema.json`
- `part-spec-1.schema.json`

Both are JSON Schema (draft-07 subset — the subset the stdlib verifier in
`../src/verify.py` enforces mechanically; the `.schema.json` files are the
document of record, the verifier is their executable reading).

---

## 1. extraction-to-build-spec/1 (3D / meshfit side)

One instance = one extracted character, translated from a fathom/meshfit
census into the shape the foundry consumes. Every content section carries
an **evidence label** — `measured` (in the census), `derived` (computed
from it, method named in the field or the section's `method`), or
`not_extracted` (the named gap; a load-bearing `not_extracted` field is a
blocker to name, never a value to improvise — amendments 1–2).

| Section | Contents | Foundry connection |
|---|---|---|
| `format`, `spec_version` | `"extraction-to-build-spec/1"`, `1` | versioned-format convention |
| `subject` | name, source title, medium class, Bloch labels | intake record |
| `provenance` | census locator + census file sha256, census tool, entry locator inside the census, `geometry_hash` | W-5 (below) |
| `units` | native unit + axis convention as censused | foundry spec `units` line |
| `proportions` | `height_native` (measured) + `stations[]`: each station names the **foundry-spec station** it feeds (`height`, `head_cap_z`, `face.eye_z`, … — the section/landmark stations of the D-654 spec: `head_sections`, `torso_sections`, `pelvis_sections`, `face.*`, `leg.*`, `arm.*`), its value as a **ratio to height** (unit-free, so it survives the donor's unit system), the source bone/bbox it was read from, and its evidence label. Absolute metres are the *consumer's* act: ratio × the target character's governed height. A station the census cannot read is listed with `not_extracted`, never estimated. | D-654 builder spec stations |
| `part_inventory[]` | one entry per separable part: `part_id`, `kind` (`body` / `garment` / `hair` / `face` / `accessory` / `prop`), source census locators (material names), surface/vertex counts where censused, `draw_order` (integer; PMX-class censuses carry material order = render order, labelled `derived`), `owning_anchor` (an `anchor_id` from `anchors` — **required, never null**), `separation` (`body` / `garment_shell` / `hair_shell` / `attached`) | the part/assembly record the parametric-build skills now require |
| `anchors[]` | the pivot set: `anchor_id`, source bone/joint name, position in native units, parent anchor, kind (`joint` / `root` / `control`). Every part's pivot resolves here. | W-3 named sets; build_character skeleton stations |
| `palette_materials[]` | `material_id`, source name, role, measured diffuse RGBA, texture locator (filename only — pixels never cross), `palette_anchor` (bool). **At least one entry must carry `palette_anchor: true`** — the governing colour source a creation lane recolours against. Where colour lives entirely in textures (PMX toon models: all diffuses measured white), the anchor is the material↔texture binding and the pixel palette is `not_extracted`, named in `gaps`. | foundry spec `palette{}` keys |
| `face_panel` | morph census mapped to the `Fac_` namespace where the census carries it (names as carried, count, class) | `Fac_` panel / panel algebra |
| `separation_plan` | body parts vs garment shells vs hair, the separation method the census supports, and what is `not_extracted` (e.g. hidden-surface completion under garments) | C7's input; groom-cloth seam discipline |
| `physics_summary` | rigid/joint counts as censused (data only) | R-6 springs source evidence |
| `bindpose_proportions` *(T3/GAP-07a)* | `derived_from` (only `"bindpose-translations"` accepted), `segments[]` — every parented bone's bindpose-translation length + `ratio_to_height` — plus `assembled_height_native`, `ground_native_y` (bbox_min.y), `head_bone`, `head_unit_native`, `head_unit_ratio`, `total_head_units` | S-A1 head-unit proportion method, made mechanical |
| `corrective_budget` *(T3/GAP-07b)* | `method` = `layer-name-census/1`; base / corrective / total counts and name lists for bones and shapes, in their **own** fields — correctives are never folded into base counts | S-A4 / M-7 corrective-layer budget |
| `variation_carrier` *(T3/GAP-07c)* | `carrier` from the closed vocabulary `panel` / `kit` / `redraw` / `deformer-set`, with its fixed `budget_unit` (`channels` / `parts` / `attachments` / `parameters`) and `budget_count` | S-A2 variation carrier declaration |
| `gaps[]` | every `not_extracted` field, by name, with the gap that causes it (G1/G3-style) | fathom named-gaps discipline |
| `hash_binding` | W-5 style, below | — |

**W-5 hash binding.** `provenance.geometry_hash` is the sha256 of the
canonical JSON (sorted keys, compact separators, UTF-8) of the exact census
entry the spec was derived from; `hash_binding.spec_hash` is the sha256 of
the canonical JSON of the whole instance minus the `hash_binding` block.
A spec whose geometry hash does not match the census entry in front of the
consumer is refused, never reused — the W-5 rule, mechanised.

## 2. part-spec/1 (2D / flat + pixel side)

The companion for flat/pixel characters, bridging
character-art-production Stage 1A → weighted-mesh-puppet / torogao-rig.
One instance = one character's separable-part sheet:

- `format` = `"part-spec/1"`, `spec_version`, `subject`, `provenance`
  (source art locator + sha256, palette-of-record locator), `hash_binding`
  (same W-5-style self-hash as above).
- `grid` — the declared pixel grid / canvas the pivots are read in.
- `palette_ref` — the palette of record: colour list (hex) + its locator;
  every part's colours must resolve into it.
- `proportion_ref` — the governing proportion reference (keeper locator +
  the part's height fraction or anchor measurements).
- `parts[]` — per part: `part_id`, source layer/slice locator,
  **`pivot` {x, y, space} — required, never null**, **`seam_margin_px`**
  (the under-overlap completion margin, ≥ 0, declared), **`draw_order`**
  (integer; the parts of one spec must form a **declared total order**
  over slots — unique across the spec except that co-members of one
  swap group share their slot's order, being never co-visible;
  amended 2026-12-07, see `part-spec-skinning-1.md`),
  `palette_colours[]` (subset of `palette_ref`),
  `proportion` (this part's reference measurement), and optional
  `swap_group` + `variants[]` (pre-authored variant parts in the same
  swap group, weighted-mesh-puppet §2 discipline).
- Optional top-level **`skinning`** block — the
  `part-spec-skinning/1` extension (bone chain, per-part grid
  weights, texture-page assignment): `part-spec-skinning-1.md`
  and `part-spec-skinning-1.schema.json` beside this file.
  Consumers refuse it by name or carry it verbatim; never drop it.

## 3. Verifier contract (what `verify.py` enforces, by name)

Accept requires ALL of: format/version match · self-hash recomputes ·
every part resolves its pivot/owning anchor · draw order declared on
every part (and, for part-spec/1, a total order over slots) · at least one
palette anchor present · every `not_extracted` claim named in `gaps`.
Rejections are named: `MISSING_PIVOT`, `UNDECLARED_DRAW_ORDER`,
`PALETTE_ANCHOR_ABSENT`, `HASH_MISMATCH`, `FORMAT_MISMATCH`,
`UNRESOLVED_PALETTE_COLOUR`, `UNDECLARED_GAP`. The skinning extension
adds `UNKNOWN_FIELD` (an undeclared top-level key, refused by name)
and the `SKINNING_*` family (`part-spec-skinning-1.md`); its gate mode
is `verify.py --selftest-part <instance>`. A clean accept in a run
whose planted controls did not trip is UNVERIFIED, not PASS (verifier
clause).

**T3 / GAP-07 additions (build-spec side).** The verifier recomputes,
never trusts: every `bindpose_proportions` segment length from
`anchors[]` (tol 1e-3) and the head-unit ratio from the section's own
height / ground / head-bone values — `PROPORTION_SOURCE_REFUSED`
(any `derived_from` other than `"bindpose-translations"`, incl.
`"avatar-metadata"`), `PROPORTION_LENGTH_MISMATCH`,
`PROPORTION_RATIO_MISMATCH`. The corrective classification is
re-derived from `anchors[]` / face-panel names by
`layer-name-census/1` (corrective bone = auxiliary marker or `corr`
prefix; corrective shape = angle-keyed `<joint>_<x>_<y>_<z>` name or
`corr` marker) — any disagreement, folded correctives included, is
`CORRECTIVE_COUNT_MISMATCH`. The variation carrier is a closed
vocabulary: absent → `VARIATION_CARRIER_UNDECLARED`, `"slider"` (or
any out-of-vocabulary value) → `VARIATION_CARRIER_REFUSED`, wrong
budget unit → `VARIATION_UNIT_MISMATCH`, panel budget ≠ face-panel
morph count → `VARIATION_BUDGET_MISMATCH`. `--selftest` plants all
four T3 controls (folded correctives, `slider`, ratio tamper,
avatar-metadata source) beside the original four, in the same run.
