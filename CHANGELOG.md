# Changelog

## torogao-model 0.2.0 — 2026-12-24

- **Mesh-capability build (UV editing, deformation, GLB textures,
  skins, animation)**: torogao-model grows the five capabilities
  its live specification named as remainder. UVs: TEXCOORD_0 +
  TEXCOORD_1 carried as parallel sets with (position, uv) weld
  seams, uv_project/uv_transform stages with a `set=` selector.
  GLB textures: embedded images (opaque validated PNG/JPEG
  bytes), samplers, and all five PBR texture slots round-trip.
  Deformation: morph targets (sparse import, names via
  extras.targetNames, weights) plus bend/twist/taper stages.
  Skins: skeleton table, JOINTS_0/WEIGHTS_0, inverse bind
  matrices, weight painting. Animation: channels/samplers for
  part TRS, joint TRS and morph weights. All five ship through
  the one DSL/CLI/REPL/MCP session surface with spec text in
  both binaries; the spec remainder topic is now empty of these
  items. Gates: 115 tests passed / 0 failed, clippy/fmt clean;
  the Solenne character GLB imports as-is and round-trips
  census-equal with a byte-identical second export.

## 0.7.0 — 2026-12-24

- **torogao-render3d: cel capability** — the measured
  cel law (SK-0702, via SK-0703) lands in the Vulkan
  renderer: `shaders/cel.glsl` (step-only quantise,
  band colours at the law ratios with optional shadow
  hue rotation, flat rim band, banded specular), the
  appended `cel0..cel3` uniform rows (disabled = the
  pre-cel toon path, byte for byte), the frozen
  `CelSpec` (serde data + `validate()`; gain pinned
  to the measured raw-term maximum by the law
  G = 0.85 / raw_max), and the `render3d-cel-still`
  bin — the spec file is the hand surface, the API
  the code surface. Proof: the 3-subject x 3-material
  fixture censuses exactly 10 subject values, all
  bands in every material, top-8 share 0.9532, zero
  intermediates, hull trap passed (hulls never enter
  the shadow pass in this renderer; lit share 0.5146
  on vs 0.5285 off), twin-render byte-identical.
  Record: cel-capability-torogao-ardor-20261223,
  CHAPTER-TOROGAO.

## Unreleased — 2026-12-11

- Fleet shape cure (2026-12-11): root LICENSE replaced with the canonical Apache-2.0 (holder: Nice Thoughts Ranch; was BSD 2-Clause); agent-card invocation now names the /opt install path of record.


## Unreleased

- **visual-evaluator-core: evaluator landing** — the
  visual-evaluator shared core (Owner commission +
  landing ruling, 2026-12-07) lands in torogao-land as
  the workspace crate `visual-evaluator-core`: 11
  deterministic standard-conformance checks over
  `eval-input/1` measured-fact documents, emitting
  `verdict-pack/1` packs; the look verdict is never
  carried. Sources byte-identical to the crate of
  record (visual-evaluator programme,
  `~/workspace/visual-evaluator-20261207/core/`); lumen
  bundles the same surface as `lumen-veval`. The
  verdict-pack golden suite in
  `crates/visual-evaluator-core/tests/` gates drift
  between the bundles over banked + control fixtures.
  Record: visual-evaluator-20261207/DESIGN.md +
  landing section. Branch `pax/veval-landing-20261207`.

- **torogao-format: facestate home** — the F4 facestate
  authoring layer (character-method census follow-on 4)
  ported into `torogao-format` as the shared-core
  `facestate` module (Owner ruling, 2026-12-07):
  `facestate-recipes/1` recipe tables over a
  `fac-panel-census/1` panel census, and
  `facestate-lipsync/1` baked per-line lip-sync assets
  with their dumb deterministic player. The port
  reproduces the Python reference's verdicts and its
  canonical hashes over the banked Wrenna fixture
  exactly (panel census `ebd0616f…`, baked line
  `bf96476e…`); gates in `tests/facestate_golden.rs`.
  Record: character-method-census-20261206/F4-HOME.md.
  Branch `pax/facestate-home-20261207`; not yet landed.

- **torogao-render3d: facestate player hookup** — the F4
  in-engine hookup (Owner commission, 2026-12-07):
  `torogao_render3d::facestate::FacestateDrive` binds a
  panel census + recipe table and drives the panel from
  the shared `torogao_format::facestate` surface — baked
  lines through the dumb player, recipes through the
  protocol path, values out in census order for
  `pose::mesh_weights`. No facestate logic lives
  engine-side; the surface's refusals surface verbatim as
  `RenderError::Facestate`. Gates in
  `tests/facestate_hookup.rs` (frame-for-frame against
  the player over the Wrenna fixture). Record:
  character-method-census-20261206/F4-HOOKUP.md.
  Branch `pax/facestate-hookup-20261207`; not yet landed.

## 0.6.0 — 2026-11-27

Cut from the mobile release line (pax/torogao-mobile-20261126,
tip a14dc2d) over the 0.5.3 CLI release line; re-cut on main
2026-12-02 (Owner ruling, 2026-12-02) — the original tag commit
268eca5f's line (branch pax/torogao-0.6.0-20261127) was retired
2026-12-03 under containment verification (Owner ruling,
2026-12-03): the content of its two unique commits was verified
present on main before deletion. Evidence:
torogao-v060-recut-20261202/RECORD.md.
Contents, each with its record of record:

- **Torogao Mobile completed** — the Slint Android app ships the
  Lane C helper strips wired into the helper card (Prima/Lana/
  Sirena × idle/guiding/waiting/success/error), gates re-run on
  the final tree (mobile tests 59/59 + 13/13, clippy/fmt clean,
  AVD upgrade harness 14/14, release bundle hash-verified),
  branch pushed and read-back verified. Record:
  torogao-mobile-tonight-20261127/RECORD.md. Publication
  (gate 7) remains the Owner's act; nothing was submitted.
- **Slint 1.19.1 landed** as the one game face (Decision 6,
  resolved 2026-11-27): the mobile shell moved from the 1.14-era
  pin to Slint 1.19.1. Record: commit a460c7b on the mobile
  branch; feasibility record
  slint-119-feasibility-20261126/RECORD.md.
- **torogao-format D-JSON cure** — the JSON writer now sorts
  object keys by construction instead of leaning on serde_json's
  map order, which workspace feature unification silently broke
  (the one pre-existing workspace test failure at the mobile
  tip). Record: torogao-format-jsonfmt-20261127/RECORD.md.

Version surfaces: workspace package and the torogao-cli (server)
crate to 0.6.0; server.json and the agent card to 0.6.0;
Android versionName 0.6.0, versionCode 3 (monotonic from 2).
Not included in the original cut: the torogao-voice
determinism lane — its record showed it BLOCKED before any fix
landed, so no voice change was claimed there. In this re-cut on
main the cure has since landed (f6d3feab, Decision 17 — parse
args canonically ordered at construction) and is part of the
tree.

## 0.5.0 — 2026-11-15

The first release cut from `main` since the 2026-11-01 version
correction. It publishes the programme work that has landed since
0.4.0 and re-measures the tree against the VERSION-ASSESSMENT work
order (G-01…G-12) that earns 1.0.0:

- **AUTH-G game layer (G-01, G-02):** the `game` module in
  torogao-author — all 27 manifest verbs implemented (the
  Amendment's 22 plus the Phase 2 additions), through the same
  decide → apply → op-log pipeline as the rig verbs, with the
  expression evaluator, the interpreter, and game save schemas.
- **Phase 2 foundation (G-04):** slices P2-1…P2-6 landed in the
  game module — content.ron sidecar, state lifetime, deferral
  semantics, expression table weights, ledger day-stamps,
  visual-state delta table — plus P2-7 message threads.
- **Author completion (G-10):** the rig manifest stands at 49/49
  accounted — 41 verbs implemented, 8 descoped by recorded ruling
  with each capability's home named.
- **New published crates:** torogao-vmc (VMC/OSC tracking interop
  with an ARKit blendshape channel) joins torogao-osc and
  torogao-vrm in the published set from `main`; torogao-gencond
  (the generation-conditioning seam), torogao-paint
  (deterministic raster core) and torogao-pen (pen input shim)
  are published for the first time as dependency closure for
  torogao-author and torogao-app.
- **TUI (G-09):** torogao-tui, the keyboard-only terminal
  front-end over the same decide()-gated surfaces, is in the
  tree (not a published crate).
- **Lane hygiene (D-123):** the paint programme's files carried
  a Qompass AI / Apache-2.0 OR MIT header from their source
  tree; corrected to this repo's BSD-2-Clause / Nice Thoughts
  Ranch attribution. A full-tree sweep for foreign-lane markers
  now reads zero.
- **What 1.0.0 still waits on (G-12 gate, unchanged):** the
  G-05 studied-engine importers, the G-06 remainder
  (P2-8…P2-14), the G-07 T2 interaction stages, the G-08
  recording remainders, and the Owner eye/ear verdicts the
  programme requires. 0.5.0 is the honest figure for the tree
  as it stands; the bump to 1.0.0 remains the work order's
  final item, gated on closure evidence.

## Version correction — 2026-11-01

The 2026-10-31 release below was numbered 1.0.0. An independent
version assessment (the NTRanch game-RE programme's
VERSION-ASSESSMENT.md, 2026-11-01) audited this tree against what
1.0 has to mean for Torogao — a complete game engine — and found a
solid, well-tested rig/editor core with the game layer, the
importers, and most of the 1.0 programme's stages not yet built.
The tree's own roadmap agrees: its Phases 1–6, including
"Release v1", were never checked off.

The number is therefore corrected to 0.4.0, everywhere it is
claimed: the workspace version, torogao-accel, and both content
packs. The entry below is unchanged except for two figures the
audit found wrong — the test count and the jam-laws module
count — corrected in place and marked.

1.0.0 is not cancelled; it is unearned yet. It comes back when the
assessment's work order (G-01…G-11) closes on gate evidence.

## Unreleased

- New crate `torogao-osc` added to the workspace (D-752): the
  VRChat-dialect OSC parameter surface — a bounded OSC 1.0 codec,
  a declared typed surface over /avatar/parameters/*,
  /avatar/change, /input/* and /chatbox/*, and a localhost-first
  UDP transport whose rejections are counted, never panicked on.

## 0.4.0 — 2026-10-31

- Jam port-backs landed: all 13 game filings plus the fathom RE
  8245833 build-up filing, in `docs/jam-port-backs/`.
- New crate `torogao-jam-laws` added to the workspace: 14 law
  modules (trancefall, idle_hands, by_heart, withheld, exposure,
  standard_issue, build_up, handfast, creamery, blushline,
  milkmaid, crescendo, second_wave, redlight), each a const-table /
  pure-function port of one validated jam law, 16 tests.
- Bloch roadmap Phase 7 (R-701..R-714): 14 of 14 items flipped
  green, each on its own module-test verify.
- Toolchain pin: nightly-2026-10-30 (rustc 1.101.0-nightly
  92b5b8c87 2026-10-29, clippy 0.1.101).
- Gates at the bump: `cargo test --workspace` 233 passed / 0
  failed / 1 ignored (audited figure on bcc063c, corrected
  2026-11-01; the 176+ originally recorded here predated later
  landings); torogao-accel standalone `cargo test` 45 passed / 0
  failed / 0 ignored; `cargo clippy --workspace --all-targets --
  -D warnings` clean; `cargo fmt --check` clean; no
  future-incompatibility reports.
