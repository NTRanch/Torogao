# Parity ledger — TOROGAO (NTRanch tree)

Design of record: DESIGN.md §3.3 (hatch
`~/workspace/engine-capability-programme-20261225/DESIGN.md`).
A capability landed in torogao but not in lumen keeps its phase
OPEN. Faces: **H** headless (CLI/MCP) · **T** TUI · **G** GUI.
Ledger of record: opened by Phase 0 (2026-12-25) in the
Phase 0 home; landed in-tree (grill cure 2, G-7, 2026-12-25)
at `docs/programme/parity-ledger.md` in the torogao tree,
which is the ledger's home from that landing. The Phase 0
home copy is retained as the programme working copy.

## Phase entries

| Phase | State | Entry |
|---|---|---|
| 0 — Foundations & baselines | CLOSED (2026-12-25) | Closed by the Phase 0 record §12 (hatch `~/workspace/engine-programme-phase0-20261225/RECORD.md`): baselines measured on both engines, dependency census restated at 16 required vendor steps (all Blender), R1 landed, R2 ratified, Vulkan style-skill strikes cured, grill cures 1–5 landed. Torogao-side residuals carried forward: S4 Slang tree absent on primo (cure named, not executed); the cel census scene-scale failure adjudicated in Phase 1 (see the Phase 1 entry below). |
| 0 — R1 foundry landing | LANDED (2026-12-25) | Owner ruling 2026-12-25 08:10 PT ("Land base + springs in both repos, one act"). Base kit `d74cab37` + stacked spring branch `04337074` merged into main (merge `5a5b78d8`) + README landed-wording cure (`ecc4788d`); main tip **`ecc4788d9cc78de0f7f87903c7982e5e4ab3de38`**, read back identical on both remotes (`origin`, `ntranch`). Gates re-run on the landing tip: factory `gate.py` PASS (27/27 landmarks, both references, Blender 5.3.0 route); `physics_gate.py` 36/36 PASS. Spring mechanism is per-tree (PMX-record derivation here vs named-profile resolution in lumen) — recorded as equivalent-capability, different-mechanism per the landing package §2. |
| 0 — Ledger in-tree landing (grill cure 2, G-7) | LANDED (2026-12-25) | This ledger landed in-tree at `docs/programme/parity-ledger.md` in the torogao tree, under the Owner's plain-words go-ahead for the primo cure seat (2026-12-25 08:27 PT). Landing recorded in the Phase 0 record §11. |
| 1 — Register law, blending core, three faces (torogao half) | LANDED (2026-12-25) — phase OPEN pending its grill | New crate `torogao-phase1` (torogao's own implementation; lumen's half landed first at lumen main `211f25f9`, the equivalence target — no shared code): register election enforced in `torogao-production-spec/1` (required, part of the spec hash, no default, no silent fallback; refusal classes MissingRegister / CelSss / PhotorealBandQuantisation / StylisedRealUnnamedRampSet / PhotorealPaletteHair / MaterialRegisterMismatch / UndeclaredCrossRegisterLayers / CompositeLayerListIncomplete, each reproduced live via the CLI with exit 1); blending core (clips / weight curves / normal+additive / transition windows / NLA-as-data) with IK as compiler-solved spec constraints (two-bone analytic + 32-iteration CCD chain), double-compile byte-identical; capability core + three faces (headless CLI, TUI, GUI shell — a shell and the Phase 2 foundation, not an editor) on one command stack, surface-parity battery byte-identical in tests and in a live three-face run (diff clean); cel census adjudication implemented in `torogao-render3d::census` (per-segment top-8 at the same 0.95 bar, melt global zero-tolerance, band floor `BAND_GATE_MIN_SHARE = 0.01`) — the single-subject fixture reproduces the pre-landing baseline exactly (top8_share 0.9531943397806246 before and after; census PASS) and `census_proving` 5/5 pins the adjudicated semantics. Gates: `torogao-phase1` 18/18; torogao-render3d release suites green (lib 213/213, census_proving 5/5); full workspace gate on the landing tip via the broker (numbers in the landing account, hatch `~/workspace/engine-programme-phase1-20261225/torogao-landing.md`). Residuals: (1) pre-existing capabilities remain H-only — the three-face retrofit reaches the whole surface only as later phases touch each capability; (2) the MCP face is NOT added by this landing — the MCP server keeps its own surface over the same crates (the Phase 2+ unification item); (3) the elected register is not yet bound into render3d's `cel-spec/1` (SK-0702's spec) — the production-spec register law governs new productions; binding it into cel-spec is a named follow-on; (4) the GUI face is a SHELL (scripted mode + banner), not an editor — the full editor is Phase 2; (5) cross-process undo / op-log continuity is NOT provided (the op-log is per-process; persistence is a Phase 2 item); (6) the approach-frame hair_b finding is a Phase 0 lumen-fixture finding — torogao has no equivalent frame of record; the adjudicated rule is implemented equivalently in `torogao-render3d::census`, and the fixture's own frame remains lumen's to re-run. Phase 1 stays OPEN in both ledgers until its grill. |

## Capability state at Phase 0 opening (from census 2026-12-25)

| Capability | Faces H/T/G | Register support | Determinism contract | Residual |
|---|---|---|---|---|
| Character factory (foundry kit) | H only | cel | GLB byte-identical from one identity record | ON MAIN as of the R1 landing (2026-12-25, tip `ecc4788d`); kit gates re-run on the landing tip PASS (see Phase entries). Base kit byte-identical across both trees; spring layer per-tree mechanism (see R1 entry). |
| Rig authoring (49 verbs, decide→apply→op-log) | H only | — | op-log replay; puppet_contract no-regression gate | By-hand half thin (D2/D10): no weight paint, no IK/constraint authoring surface |
| Mesh modelling (torogao-model code-as-CAD) | H only | — | scripted eval, hashed exports | No interactive mesh edit / sculpt / retopo / UV authoring (Phase 3) |
| Animation (frozen-spec timeline compile + blending core) | H only (blending core: H/T/G via torogao-phase1) | cel | double-render byte-identical (D-1397); 314/314 clips twin-identical; blend double-compile byte-identical | Clip blending / NLA-as-data + IK-as-spec-constraints LANDED (Phase 1, `torogao-phase1`); no mocap retarget, no motion matching (per-title only) |
| Production-spec register law (torogao-phase1) | H/T/G (one command stack) | cel / stylised-real / photoreal elected per production, in the spec hash | spec + blend + IK digests sha256 over canonical bytes; surface-parity battery byte-identical across faces | Register not yet bound into render3d `cel-spec/1`; MCP face not added; GUI face is a shell (Phase 2) |
| 2D puppet / Spine rendering | H; G partial (editor puppet surface) | cel | frozen puppet_contract; atlas-textured rasterizers | — |
| Materials — cel | H only | **cel: LANDED** (SK-0702 law) | twin renders byte-identical | No node-graph authoring (Phase 6 compiles graphs to spec data); no general PBR (Phase 6) |
| Renderer (torogao-render3d, Vulkan/GLSL) | H only | cel landed; stylised-real PARTIAL (proving rungs); photoreal ABSENT | deterministic offscreen rendering; per-device noise-floor twin criterion | No post chain, volumetrics, GI, path tracing (Phase 6). Cel census: global gate + adjudicated segmented rule in `torogao-render3d::census` (Phase 1) |
| Secondary motion (R-6 springs) | H only | cel | derived per-spec, probed with refusal controls | Character-local only; no cloth solver (Phase 7) |
| Dialogue / game runtime | H only | — | closed effect vocabulary, refusals by name; 256 graphs twin-identical | No general physics, no runtime UI toolkit, no networking (Phases 8–9) |
| Editor (torogao-app, Persona + Nerd) | G partial | — | mutations only via named commands; op-log | No mesh gizmos; TUI face ABSENT everywhere (Phase 1 retrofit) |
| Pipeline (GLB-first, adapters) | H only | — | gated freeze/freeze-verify | No LOD chain, no in-tree baking (Phase 5); console targets absent (Phase 5/10, R7 business gates) |

## Reconciliation vs lumen ledger

At opening, torogao leads lumen on: editor existence (G
partial vs none), renderer programme depth (render3d proving
rungs vs cel surface), tool surface (105 probed tools).
Lumen-only leads: none recorded at opening. Every shared
capability row must reconcile at each phase gate; divergence
is recorded here, never silently.

## ZZZ capability-gap foundations (Owner commission 2026-12-25 08:34 PT)

Gap census of record: hatch `~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3 (B1–B5 built as foundations; B6/B7 study items). Each entry lands with its crate, its gate, and its named remainder — foundation scope is never reported as the full mechanism.

| Foundation | State | Entry |
|---|---|---|
| B1 — Batch curve sampler (ZZZ NapAnimator/Animage) | LANDED (2026-12-25) | New crate `torogao-batch-sampler`: clips registered by name, bones as flat index/parent arrays, curves addressed by generic curve IDs, weighted multi-clip batch sampling producing posed bone arrays (pure decide()-style core, byte-deterministic pose encoding), plus the Animage-shaped component contract (typed control params Float/Int/Vec2/Vec3/Vec4/PosQuat/PosQuatWithScale in, last-frame bone state in, posed bones out). Feeds the Phase 1 blending core. Remainder: B1 Animage graph semantics (programme item, Phase 1/4). |
| B2 — Dual-track facial conductor (ZZZ miHoYoEmotion) | LANDED (2026-12-25) | New crate `torogao-face-conductor`, built on the existing `torogao-viseme` surface (phoneme side): two coupled tracks (phoneme ∥ emotion) with independent set/update/cache semantics and an atomic combined set; clip-form and frame-form authoring; shape-manager channel values; dedicated eye channels (eye keys + eye control) and a blink track; phoneme markers carrying dialogue-timing positions; baked-sequence artefacts (byte-stable bake + deterministic player). Remainder: B2 phoneme inventory / viseme map / shape layout (programme item, Phase 4). |
| B3 — PBD deform core (ZZZ PBDDeform) | LANDED (2026-12-25) | New crate `torogao-pbd-deform`: mesh generation for ribbon and rectangle topologies (segment counts, radius, UV controls as parameters); fixed-step deterministic PBD solver over particles with the six named constraint classes — distance, fix, volume, angle-limit, angle-motor, joint; colliders sphere/capsule/box; bone handoff (solved particle positions → bone transforms via generated-bone mapping); freeze/bake byte-identical across twin runs. Remainder: B3 solver integration model + garment robustness (programme item, Phase 7). |
| B4 — Crowd foundation (ZZZ NPCCrowd.Animation) | LANDED (2026-12-25) | New crate `torogao-crowd`: a clip-texture baker sampling clips via B1 (`torogao-batch-sampler`) into a deterministic vertical clip-texture atlas artefact (frames × bone channels, byte-identical twin bake); a OneState-class CPU animation-graph sampler (single-state graph as data over the B1 sampler); a montage data model (prioritised clip segments over agents) with a deterministic evaluator. Remainder: B4 full three-path crowd runtime + LookAt-IK job pass (programme item, Phase 8/runtime). |
| B5 — Cinematic vocabulary (ZZZ MoleMole.Timeline + PipelineCamera + time effects) | LANDED (2026-12-25) | New crate `torogao-cine-vocab`, complementing `torogao-scene-systems`: (i) the timeline track-type catalogue as data — animation-override, look-at, dialogue, audio, material-record, texture-sheet track kinds with typed clip payloads (kind/payload mismatch refused); (ii) a camera-sequence model — sequences, collections, composites as data, plus the state-event vocabulary (enable/disable look-at IK, time-slow, time-slow-by-anim, disable input, disable motion blur, disable HUD, black curtain) as typed events; (iii) time-effect tracks — freeze and slow-down as keyable timeline data with a deterministic time-scale evaluator. Remainder: B5 camera ECS internals + recorder semantics (programme item). |

### Programme-deferred remainders from the ZZZ census (named items, not built in this landing)

| Item | Disposition |
|---|---|
| B1 Animage graph semantics | Programme item (Phase 1/4) — field/disassembly work needed before the graph layer is legible. |
| B2 phoneme inventory / viseme map / shape layout | Programme item (Phase 4) — data-resident in the census evidence. |
| B3 solver integration model + garment robustness | Programme item (Phase 7). |
| B4 full three-path crowd runtime + LookAt-IK job pass | Programme item (Phase 8/runtime). |
| B5 camera ECS internals + recorder semantics | Programme item — field-resident. |
| B6 AnimatorZone | Study item — census disposition STUDY-DEEPER; not built from the name surface. |
| B7 Nap leg-solver deltas | Study item (Phase 1/2 IK refinement) — bounded disassembly target. |
