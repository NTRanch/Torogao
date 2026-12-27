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
| 1 — Register law, blending core, three faces (torogao half) | **CLOSED (2026-12-25)** — grill (§11.2, Grill family) PASSED with cures; account in the Phase 1 RECORD (hatch `~/workspace/engine-programme-phase1-20261225/RECORD.md`, grill section). Both halves landed and verified at the grill (batteries re-run firsthand: torogao-phase1 18/18, census_proving 5/5; lumen-phase1 18/18); the Phase 1 falsifier did not fire (double-compile byte-identical in both trees). Closure carries the named residuals in this entry (items 1–6 from the landing, 7–9 named by the grill) — closure with residuals carried is the Phase 0 precedent, not a claim that they are done. | New crate `torogao-phase1` (torogao's own implementation; lumen's half landed first at lumen main `211f25f9`, the equivalence target — no shared code): register election enforced in `torogao-production-spec/1` (required, part of the spec hash, no default, no silent fallback; refusal classes MissingRegister / CelSss / PhotorealBandQuantisation / StylisedRealUnnamedRampSet / PhotorealPaletteHair / MaterialRegisterMismatch / UndeclaredCrossRegisterLayers / CompositeLayerListIncomplete, each reproduced live via the CLI with exit 1); blending core (clips / weight curves / normal+additive / transition windows / NLA-as-data) with IK as compiler-solved spec constraints (two-bone analytic + 32-iteration CCD chain), double-compile byte-identical; capability core + three faces (headless CLI, TUI, GUI shell — a shell and the Phase 2 foundation, not an editor) on one command stack, surface-parity battery byte-identical in tests and in a live three-face run (diff clean); cel census adjudication implemented in `torogao-render3d::census` (per-segment top-8 at the same 0.95 bar, melt global zero-tolerance, band floor `BAND_GATE_MIN_SHARE = 0.01`) — the single-subject fixture reproduces the pre-landing baseline exactly (top8_share 0.9531943397806246 before and after; census PASS) and `census_proving` 5/5 pins the adjudicated semantics. Gates: `torogao-phase1` 18/18; torogao-render3d release suites green (lib 213/213, census_proving 5/5); full workspace gate on the landing tip via the broker (numbers in the landing account, hatch `~/workspace/engine-programme-phase1-20261225/torogao-landing.md`). Residuals: (1) pre-existing capabilities remain H-only — the three-face retrofit reaches the whole surface only as later phases touch each capability; (2) the MCP face is NOT added by this landing — the MCP server keeps its own surface over the same crates (the Phase 2+ unification item); (3) the elected register is not yet bound into render3d's `cel-spec/1` (SK-0702's spec) — the production-spec register law governs new productions; binding it into cel-spec is a named follow-on; (4) the GUI face is a SHELL (scripted mode + banner), not an editor — the full editor is Phase 2; (5) cross-process undo / op-log continuity is NOT provided (the op-log is per-process; persistence is a Phase 2 item); (6) the approach-frame hair_b finding is a Phase 0 lumen-fixture finding — torogao has no equivalent frame of record; the adjudicated rule is implemented equivalently in `torogao-render3d::census`, and the fixture's own frame remains lumen's to re-run; (7) blend gate at corpus scale (grill-named, 2026-12-25): the DESIGN §6 Phase 1 gate words double-compile over the full frozen clip corpus and contact error at blend boundaries against per-clip baselines — the landing discharged both at fixture scale only, neither leg was claimed by the landing, and the grill names the shortfall because the landing's residual list did not; disposition: Phase 1 continuation (corpus of blend specs over the frozen clip corpus + contact-error baseline leg) before any production claim rests on the blending core at scale; (8) cel segmentation definition divergence (grill-named): rule parameters identical in both trees (per-segment top-8 at 0.95, melt global zero-tolerance, band floor 0.01) but the segmentation unit differs — per-material segments here, subject segments (A / B / shared) in lumen; equivalence holds at the level of law, not of instrument, and this tree's per-material segments concentrate trivially (top-8 = 1.0 each on the single-subject fixture); disposition: reconcile to one segmentation definition (subject segments primary) at the next fixture revision / Phase 2, which first requires a torogao multi-subject frame of record; (9) face asymmetry + continuity reporting (grill-named): this tree's GUI shell is script-only (no interactive line mode; lumen's GUI shell and both TUIs accept interactive lines) — a shell either way, Phase 2 editor work, recorded here so the faces are not overstated; and the measured `boundary_max_step_milli` value is asserted against its bound in tests but was not carried into the landing evidence in either tree; disposition: Phase 2 (GUI) and Phase 1 continuation battery touch-up (report the measured value). |

| 2 — By-hand authoring: the editor (torogao half) | **LANDED (2026-12-25); CURE C-1 LANDED (2026-12-25)** — the §11.2 grill withheld closure pending cure C-1 and pre-approved its re-measurement gate; this tree's C-1 landing meets that gate (below), completing the torogao half of the closure condition — the formal closure is the coordinator's closure addendum in the Phase 2 RECORD (hatch `~/workspace/engine-programme-phase2-20261225/RECORD.md`, forthcoming/same date), and the lumen half's C-1 landing is the other half of that closure | New crate `torogao-phase2`: the editor as a command-stack application over the Phase 1 core — editor document (`torogao-editor-doc/1`) with viewport mesh gizmos (`gizmo.move`, `viewport.describe`), interactive weight painting (`weights.paint`), corrective-shape authoring (`corrective.author`), IK/constraint authoring (`ik.author`, compiler-solved by the Phase 1 core), rig variants and blend retiming — all named commands on one command stack with full undo/redo and cross-process op-log continuity (proven by two real process invocations: `tests/continuity.rs` + live evidence). Five faces on the one stack: code / CLI / TUI / GUI (editor surface at viewport-model level, interactive line mode included — the G-3 asymmetry cured) / MCP (tool census == command census, 12 tools). The four-task authoring battery (rig variant, shoulder weight repaint, corrective for a named pose, blend retime) is byte-identical through all five faces (`tests/battery.rs`; live per-face timings in the landing evidence). Register bound into `cel-spec/1` (`torogao-render3d::register_bind` + `CelSpec.register`; refusals by name preserved live) and into the scene spec layer (`torogao-scene-spec` register key) — Phase 1 residual 3 discharged. G-1 continuation: corpus-scale blend gate over the clip corpus of record — 64 native blend-spec FILES frozen under `crates/torogao-phase2/fixtures/clip-corpus/` (cure F-2, 2026-12-25; `MANIFEST.sha256` per-file hashes; freeze hash = SHA-256 of the manifest = `72d5c5bb6908f3ae53c9e3e11ab6ec4277dc8a113b53a97b211bc5c8d132e839`; generator provenance in the corpus's `FREEZE.md`: deterministic LCG seed walk, seed 0x5eed_0000 + index × 7919), and the gate run of record is the FILE-DRIVEN run over those files (the landing's original run was over the deterministic generated corpus of the frozen clip corpus's shape; the generated-corpus history stands, and the file-driven run reproduces its numbers exactly because the frozen files are byte-identical to the generated specs — provenance test `f2_generator_reproduces_frozen_corpus_bytes` pins the generator against the frozen bytes): double-compile 64/64 byte-identical; contact error at blend boundaries against per-clip baselines max 54 milli, mean 8.183 milli over 1,408 samples. G-4: the measured `boundary_max_step_milli` = **175** against the 500 bound, carried into the landing evidence (corpus report), not just asserted in tests. G-2: cel census reconciled to subject-primary (`census_frame_by_subject`; adjudicated parameters unchanged — per-segment top-8 @ 0.95, melt global zero-tolerance, band floor 0.01) with a two-subject fixture: subject-primary A 0.985222 / B 0.990099, material segmentation identical on that frame; on a split-material frame the segmentations diverge (material 0.990099 PASS, subject 0.495050 FAIL) — both number sets pinned in `census_subject_proving`. **G-2 cross-tree comparison (grill finding F-3, run at the §11.2 grill, recorded here by the naming cure)**: RECONCILED in substance — (i) the rule parameters are identical in both trees' code (per-segment top-8, bar 0.95, band floor 0.01, melt global zero-tolerance) and the statistic is the same (sum of the 8 largest value counts / segment pixels): on identical multisets both instruments return identical shares, verified on both fixtures' multisets; (ii) vector-strength asymmetry: lumen's reference vector (A 6000 px / 6 distinct / 1.000000; B 5200 / 6 / 1.000000) carries ≤ 8 distinct values per segment, so its top-8 saturates — it proves segment accounting and cannot detect a top-8 cutoff error — while torogao's 9-distinct-value fixture exercises the cutoff (A 0.985222 / B 0.990099) and pins the split-material divergence (subject 0.495050 FAIL vs material 0.990099 PASS), the reconciliation's real evidence; (iii) fixture-construction difference: lumen identifies a subject's pixels by colour value (a segment is a set of materials), torogao by spatial mask + label — two subjects sharing a band colour would merge in lumen's instrument and stay separate in torogao's; on rendered production frames the readings coincide; (iv) a shared ≥9-distinct-value spatially-masked two-subject fixture of record, run through both censuses, is assigned to the next fixture revision (carried residual 5 below, not landed here). **FALSIFIER (DESIGN §6 Phase 2) FIRED in part**: the editor command stack does NOT reach interactive rates on a factory-scale document (256 bones, 16,384 vertices) on primo hardware — measured mean 54,436 µs/command (18.4 commands/s) over 200 commands against the 16,667 µs one-frame bar; the cost is per-command full-document snapshot (undo) plus full-document canonical hashing. **CURE C-1 LANDED (2026-12-25, closure-completing per the grill's pre-approval)**: (a) undo records are delta records — each command stores the minimal before-image of the fields it touches, undo applies the delta, redo re-executes the (deterministic) command; `MAX_HISTORY = 256` stands, now bounding delta records; (b) the document digest is incremental — per-section canonical bytes (header / rig / weights / correctives / IK / blend) cached and recomputed only for sections a command dirties, recomposed into the document hash; the digest DEFINITION is unchanged (SHA-256 over the canonical document bytes), so the landed battery, continuity, and op-log artefacts reproduce BYTE-IDENTICALLY under the cured path (hash-by-hash comparison in the landing account: battery artefacts fb5b4f11… / a5807e12… / 2c770729… / b053e558…, continuity hashes a5807e12… / 75f1a83b…, session op-log — all identical); (c) re-measurement on the same falsifier leg (factory-scale document 256 bones / 16,384 vertices, 200 commands, release build on primo, `torogao-phase2-bench`): **mean 3,176 µs/command (314.9 commands/s), `interactive_pass: true`** against the 16,667 µs bar — the grill's pre-approved gate is met in this tree. The rasterised viewport is NOT landed and is NOT claimed. Residuals: (1) rasterised viewport / pointer gizmo drag — the GUI face is viewport-model level only; (2) the falsifier cure — LANDED as cure C-1 above (delta undo records + incremental digest; re-measurement `interactive_pass: true`); the editor is claimed interactive at factory scale on that measurement; (3) pre-existing capabilities remain H-only outside the Phase 1+2 sets; (4) the lumen half of Phase 2 (its own C-1 landing) is the other half of the closure condition — the formal closure is the coordinator's RECORD.md closure addendum; (5) G-2 cross-tree comparison (F-3) — reconciled in substance at the grill and recorded above; the shared ≥9-distinct-value spatially-masked two-subject fixture is carried to the next fixture revision, not landed here; (6) G-1 corpus provenance (F-2) — DISCHARGED in this landing by the clip-corpus freeze of record (`crates/torogao-phase2/fixtures/clip-corpus/`, freeze hash `72d5c5bb…`): the G-1 gate run of record is file-driven over the frozen files and reproduces the landed numbers exactly; the generated-corpus history is recorded in the G-1 text above. |
| 3 — Mesh authoring: sculpt, retopo, UV (torogao half) — STEP 1: the mesh command core | **STEP 1 LANDED (2026-12-25)** — Phase 3 remains OPEN: Steps 2–4 are later commissions in this phase and the lumen half is the other lane's. | New crate `torogao-phase3` (torogao's own implementation of SPEC §9 step 1; no shared code): the mesh command core on the Phase 2 command stack — mesh document/section (`torogao-mesh-doc/1`: ordered vertex buffer, face buffer with quads preserved, per-vertex UV, per-vertex mask, skin weights carried and never invalidated by sculpt commands — pinned by test), the stroke command data model (SPEC §3.1: tool, samples ≤ 4096 refused by name past the bound, radius/strength curves, the exact falloff formulas of §3.2, seed, symmetry, level), delta undo records (SPEC §2.2.1 — the before-image of the touched set only; measured delta scales with the touched set, not the document), the per-section incremental digest (SPEC §2.2.3) under torogao's definition-preserving identity rule (Phase 2 C-1): per-section canonical fragments cached and recomputed only for dirtied sections, recomposed into the document hash; the mesh canonical-bytes definition is stated in-tree (direct-writer fragments in sorted-key order — an f32 section routed through a serde Value tree would widen every float to f64 text, a different and slower definition), and the digest-equality gate pins incremental == cold after every command. The seven sculpt brushes at ONE level (Draw, Smooth, Grab, Pinch, Inflate, Scrape, Mask) as pure functions of (mesh state, stroke data) under §3.3 (index-order iteration, samples in recorded order, pre-stroke reads only, mask interaction (1 − mask[v]), no hash-map influence on geometry/ordering/accumulation — touched-set candidates come from an incrementally maintained spatial grid and are sorted into index order before use; cached normals/adjacency are refreshed incrementally for exactly the affected vertices and equal the cold computations byte for byte). Five faces on the one stack: code / CLI / TUI / GUI (viewport-model level) / MCP (tool census == command census, 12). **Confirmation leg (SPEC §8, run before building)**: the spike binary (src/main.rs sha256 `f755048c…`, hash-verified after transfer) re-run on primo reproduced the SPIKE §2 replay-identity rows exactly — fixed-topology 5/5 byte-identical at 17,954 / 33,930 / 249,571 verts; dyntopo 0/5 at both working sizes and degenerate 5/5 at 249,571 (hash equal to fixed topology's) — the multiresolution decision stands uncontradicted. **Step 1 gates (release, primo; artefact: `torogao-phase3-bench` JSON in the landing account)**: (i) stroke-log replay byte-identical **5/5 at 17,954 verts (40 strokes, hash `95ee53e9…`), 33,930 verts (40 strokes, `b903f563…`) and 249,571 verts (10 strokes, `4c88a002…`)** — artefact bytes compared, not only hashes; (ii) interactive-rate leg on the 34k fixture: **mean 8,512 µs/command, 117.5 commands/s over 200 Draw strokes, `interactive_pass: true`** against the 16,667 µs bar; (iii) delta-bound evidence in `tests/gates.rs` (equal-touched-set strokes on 2k vs 34k documents produce comparable deltas, each far below its document's bytes); (iv) surface census parity: the battery is byte-identical through code/CLI/TUI/GUI and the MCP face (tool census == command census == 12), with cross-process op-log continuity (process 2 resumes and undoes process 1's sculpt; process 3 redoes it) — `tests/battery.rs` 3/3; (v) adversarial half (`tests/gates.rs` 14/14): oversize stroke (4097 samples) refused `StrokeTooManySamples` naming the bound, malformed meshes refused by name (`FaceIndexOutOfRange` / `FaceArity` / `NonFinitePosition` / `MaskOutOfRange`), hostile strokes refused by name with the document left byte-identical, tool-mismatch at the replay route, an op-log resume + undo/redo storm reproducing every hash. Symmetry (MirrorX exact on a symmetric fixture), manifoldness and fixed-topology invariants (vertex/face counts and skin weights unchanged) are pinned in the same suite. Full-workspace gate on the landing tip via the primo heavy broker: numbers in the landing account (hatch `~/workspace/engine-programme-phase3-20261225/torogao-step1-landing.md`). Residuals: (1) Step 2 — the multiresolution level stack (`mesh.sculpt.set_level`, per-level displacement buffers) and the full brush census at levels: NOT landed, the core operates at one level and refuses a stroke whose level differs (`LevelMismatch`); (2) Step 3 — retopo (§5) and UV (§6) command sets and the bounded repair set: NOT landed; (3) Step 4 — the rasterised viewport + pointer stroke path in the GUI: NOT landed, the GUI face is viewport-model level; (4) the SPEC §8(a) sculpt battery at keeper scale (the 40-stroke head script on the factory base head, symmetry error against head width, the judged-size still for the Owner's eye) is a phase-level gate of the completed sculpt surface, not discharged by Step 1's proxy-sphere replay/rate legs, which are the Step 1-scoped forms of those legs; (5) the lumen half of Phase 3 Step 1 (its own tree's landing) is the other half of the step's parity. |
| 3 — Mesh authoring: sculpt, retopo, UV (torogao half) — STEP 2: the multiresolution stack | **STEP 2 LANDED (2026-12-25)** — Phase 3 remains OPEN: Steps 3–4 are later commissions in this phase and the lumen half is the other lane's. | The multiresolution stack over the Step 1 mesh command core, in the same crate `torogao-phase3` (torogao's own implementation of SPEC §4 / §9 step 2; no shared code): the document carries a base mesh (level 0) and subdivision levels above it, one active level at a time, each level a disjoint vertex buffer with its own delta records, spatial grid, derived-state caches and per-section incremental digest. **The command**: `mesh.sculpt.set_level {level}` on the Phase 2 command stack (execute/undo/redo, op-log, cross-face continuity), added identically on every face — census 12 → 13, code / CLI / TUI / GUI (viewport-model) / MCP (tool census == command census == 13). It switches the active level, building every missing level up to the target in order; its delta record is the two counters (previous active level, previous built count) — undo truncates the levels it built and redo rebuilds them byte-identically by re-execution. Level bound `MAX_LEVEL = 4`, refused past it by name (`LevelOutOfBounds`, naming the bound). **The split rule (this tree's rule of record, SPEC §4)**: the deterministic 1-to-4 split of `MeshDoc::subdivided`, a pure function of the lower level — original vertices keep index and exact attributes (linear split); edge midpoints are appended next in edge-discovery order (faces in index order, edges in recorded order; first encounter of an undirected edge assigns the index; edge assignment uses a `BTreeMap`, never hash iteration); face centres are appended last in face-index order; child faces are emitted in parent face order — quad (a,b,c,d) → (a,ab,m,da), (ab,b,bc,m), (m,bc,c,cd), (da,m,cd,d); triangle (a,b,c) → (a,ab,ca), (ab,b,bc), (ca,bc,c), (ab,bc,ca). **Attribute propagation (same rule)**: a midpoint's position/UV/mask is the component-wise mean of its two endpoints and a centre's the mean of its face's corners; skin weights propagate per bone — bones in first-appearance order across the parents, each bone's weight the parents' mean (a parent not carrying the bone contributes 0), zero-mean bones dropped except that a vertex whose parents carry any entry never ends with an empty list — every new vertex's UV/mask/weights are defined by construction from its parents, so correspondence to the parent level is by construction and orphans are zero by count (gate (iv)). **Per-level semantics**: a stroke applies at its recorded level (SPEC §3.1) to the active level's buffer only — it must name a built level (`LevelNotBuilt` if unbuilt, `LevelMismatch` if built but not active; Step 1's single-level `LevelMismatch` for an unbuilt level is superseded by this split of names) — and never rewrites another level's buffer (disjoint buffers; bake-down is Phase 5, not here). Undo of a stroke at level L applies its before-image to level L's buffer whatever the active level is; strokes at other levels stay intact; undo order remains the stack's global order. All seven brushes work at every built level under §3.3 (index order, samples in recorded order, pre-stroke reads only, mask interaction, no hash-map influence — grid candidates are epoch-marked into a set and sorted into index order). **Identity**: per-level per-section incremental digests under torogao's definition-preserving rule — the combined stack hash IS the single level's document hash when one level is built (the Step 1 definition, unchanged; Step 1's pinned replay hashes `95ee53e9…` / `b903f563…` / `4c88a002…` reproduce exactly under the Step 2 code), and above one level is SHA-256 over the active level and every level's document hash in level order; incremental == cold is pinned after every command including `set_level` and cross-level sequences. The Step 2 rate cure is part of this landing (measured, gate (v) below): per-vertex fragment caching in the digest (only touched vertices re-serialise), SHA-256 prefix-state resume (only the dirtied fragment's suffix re-feeds), epoch-marked candidate gathering, an Fx-hashed grid, and cold-pass normal refresh past half-level affected sets — every cure byte-preserving under the digest-equality gate; the first L1 measurement (29,250 µs) and the probe decomposition (serialisation 27.3 ms of a 28.4 ms stroke; brush mechanics 0.8 ms) are in the landing account. **Step 2 gates (release, primo; artefact: `torogao-phase3-bench` JSON, seat home `step2-bench.json`)**: (i) split determinism — subdividing the same lower level reproduces the upper level byte-identically **5/5 at 17,954 verts (level 1: 71,434 verts / 71,052 faces, hash `f4ca14d7…`) and 33,930 verts (level 1: 135,198 / 134,676, `c645484c…`)**; (ii) replay — command logs including `set_level` and strokes at 2 distinct levels replay byte-identically **5/5 at 17,954 (31 commands, combined hash `4efaa9b6…`) and 33,930 (31 commands, `6bd139fa…`)**, and at the subdivided stress case — level 1 built on the 249,836-class base (249,571 base verts → 996,870 level-1 verts, 9 commands, `94ddfd47…`) **5/5**; the Step 1 single-level replay legs also reproduce 5/5 at all three sizes with their Step 1 hashes; (iii) level isolation (`tests/levels.rs`, pinned): a level-1 stroke leaves level 0's buffer hash unchanged and vice versa, and undo at L leaves other levels' strokes intact through a global-order undo sequence; (iv) attribute correspondence — after subdivision to levels 1 and 2, UV/mask/weights are vertex-length at every level with **0 counted orphans** and per-vertex weight sums preserved at 1.0; (v) interactive bar — stroke commands at the highest gate level (level 1 on the subdivided 34k fixture, 135,198 verts): **mean 15,968 µs/command, 62.6 commands/s over 200 Draw strokes, `interactive_pass: true`** against the 16,667 µs bar (level-0 rate on the same run: 3,970 µs, 251.9 commands/s); (vi) surface census — `set_level` present identically on all faces, the battery (now including a build-level-1 / stroke-at-level-1 / switch-back segment) byte-identical through code/CLI/TUI/GUI and the MCP face, census diff clean (13) — `tests/battery.rs` 3/3; (vii) half validation / half adversarial (`tests/levels.rs` 13/13, `tests/gates.rs` 14/14): `set_level` past the bound refused `LevelOutOfBounds` naming it, strokes at unbuilt levels refused `LevelNotBuilt`, strokes at built-but-inactive levels refused `LevelMismatch`, `mesh.new` at a nonzero level refused, a level-switch determinism attack (op-log resume + full cross-level undo/redo storm) reproducing every hash, all with refused commands leaving every level byte-identical; (viii) broker full-workspace gate on the landing tip: numbers in the landing account (hatch `~/workspace/engine-programme-phase3-20261225/torogao-step1-landing.md`, Step 2 section). Residuals: (1) Step 3 — retopo (§5) and UV (§6) command sets and the bounded repair set: NOT landed; (2) Step 4 — the rasterised viewport + pointer stroke path in the GUI: NOT landed, the GUI face is viewport-model level; (3) bake-down of multiresolution detail (Phase 5): NOT landed, by the SPEC's own sequencing; (4) the SPEC §8(a) sculpt battery at keeper scale (the 40-stroke head script on the factory base head, symmetry error against head width, the judged-size still for the Owner's eye) remains a phase-level gate of the completed sculpt surface, not discharged by Step 2's proxy-sphere legs; (5) the lumen half of Phase 3 Step 2 (its own tree's landing) is the other half of the step's parity. |
| 3 — Mesh authoring: sculpt, retopo, UV (torogao half) — STEP 3: retopo, UV, bounded repair | **STEP 3 LANDED (2026-12-25)** — Phase 3 remains OPEN: Step 4 is a later commission in this phase and the lumen half is the other lane's. | Seventeen commands on the Phase 2 command stack in the same crate `torogao-phase3` (torogao's own implementation of SPEC §5/§6/§9 step 3; no shared code) — census 13 → 30, identical on every face (code / CLI / TUI / GUI viewport-model / MCP, tool census == command census == 30): the bounded repair set (`mesh.repair.merge_duplicates`, `weld`, `fill_holes`, `remove_degenerate`, `fix_normals`, `make_manifold`), the retopo session set (`mesh.retopo.begin`, `quad_patch`, `quad_extend`, `relax`, `project`, `commit`), and the UV set (`mesh.uv.seam_mark`, `seam_clear`, `unwrap`, `pack`, `repair`). **Seams are document data**: `MeshDoc.seams` (sorted, normalised edge pairs; serialised only when non-empty, so unseamed documents keep their Step 1–2 bytes and hashes; the canonical stream gains a `seams` fragment after `positions` only when non-empty, and the per-section digest gains a ninth slot that is empty-prefix-equal when there are no seams); subdivision maps each seam edge to its two halves; `mesh.uv.unwrap` consumes the seam list (the unwrapped document's seams are empty — the cuts became chart boundaries). **Repair rules (this tree's rules of record)**: merge keeps the lowest-index survivor (epsilon > 0 buckets by cell with ascending candidates; epsilon 0 is exact bit equality), remaps faces/seams, drops faces that gain a repeated index; weld is the merge core plus dropping exact-duplicate faces — the stated distinction in this shared-index model; fill_holes fans EVERY boundary loop to an appended centroid vertex (attributes by the subdivision averaging rule) and refuses loops above the payload bound before building; remove_degenerate drops faces of area ≤ epsilon (vertex buffer unchanged); fix_normals refuses a non-manifold input by name (`NonManifoldInput`, naming make_manifold) and otherwise only re-derives the derived normal cache — its before-image is `NoChange` and the document bytes do not change, stated plainly because normals are derived state in this model, never document data; make_manifold splits overfull edges by grouping their faces in consecutive pairs (first pair keeps the vertices, later pairs and lone leftovers receive appended duplicates) and splits shared vertices per fan component, iterating to a bound of 128 passes and verifying by census (no overfull edges, all fans connected) or refusing `MakeManifoldDidNotConverge`. **Retopo rules**: a session holds an immutable source level and a target document; projection is an exact closest-point query (uniform grid over source face AABBs, expanding-radius search proven against the brute-force reference in tests; ties resolve to the lowest face index); skin weights transfer at project time from the closest source vertex to the projected point (ties to the lowest index) — the stated rule, whose boundary behaviour is measured by the A10 leak leg below; `quad_patch` fits a lat-long frame to the source bounds ({cols, rows}; poles are single vertices, pole fans are triangles; `open: true` instead lays a cols×rows quad sheet across the bounds' front face so the patch has a boundary loop); `quad_extend` grows the boundary loop containing the lowest-index boundary vertex outward by frame rows — per loop vertex v: t(v) = normalised (next − prev), e(v) = normalise(cross(N(v), t(v))) flipped to point away from the loop centroid, step = the loop's mean edge length, new vertices projected, new quad (b, a, na, nb), new UVs extrapolating the loop's UV step; a closed patch refuses `NoBoundaryLoop`; `relax` moves interior vertices toward their neighbour centroid by strength·0.5 (the §3.5 form, w = 1) from pre-iteration state, then re-projects every vertex's position in full — weights and donors are carried through relax, not re-derived (cure of 2026-12-26: per-iteration donor re-derivation from drifted positions churned the transferred set's composition and failed the source-relative A10.1 articulation leg at the spine; `mesh.retopo.project` remains the command that re-derives the correspondence); `commit` runs every check and refuses `CommitChecksFailed` listing ALL failures — EmptyTarget / InvalidDocument / NonManifoldEdges (edges in more than two faces only; boundary edges are manifold-with-boundary) / DegenerateFaces / VertexCountAbove / QuadRatioBelow — against payload budgets defaulting to the SPEC head budgets (8000 verts, 0.95 quad ratio), and on success replaces the stack with the single target level. **UV rules**: charts are face groups cut along seams (a closed mesh with no seams refuses `UnwrapNoSeams`; open meshes unwrap seam-free); each chart is flattened by two competing candidates — (A) hinge unfolding over a BFS dual spanning tree and (B) LSCM solved by conjugate gradient on implicitly applied normal equations at a fixed iteration count (payload, default 1000), pins the chart's Euclidean-diameter vertex pair at (0, 0) and (3D distance, 0) — under one lexicographic comparator (flips, then intra-chart overlaps, then mean density-normalised |log2| distortion); vertices split at chart boundaries (charts in lowest-face discovery order, chart vertices ascending appended); `pack` orients each chart by PCA (deterministic 180° rule), applies ONE common scale, and places charts by maximal-rectangles best-area-fit with optional true 90° rotation over a fixed candidate strip-width list (multiples of the widest chart), winner the largest common scale, ties to the earliest candidate, scale capped at 1.0; `repair` cures exactly the defect classes it is handed (flipped → duplicate the face's vertices with reversed corner UV order; overlaps → later face split onto duplicates plus the first clearing shift from a fixed candidate list; out_of_range → per-chart rigid translation into [0,1]² when it fits, else per-vertex clamp), refuses a present-but-unhanded class by name (`UnlistedDefectClass`) and an unknown fix name (`UnknownRepairFix`), and re-censuses clean or refuses `RepairCannotFix`. **Density convention (gate (c), this ledger's convention)**: each chart is measured against its own 2048² region atlas; combined-pack legs are measured on the document as packed; MM_PER_UNIT = 120 (head height 2.2 units ≈ 264 mm); density(chart) = sqrt(uv_area × (2048/long_axis)² / surface_area_mm²); distortion is normalised per face by its own chart's density; p95 index = ceil(0.95n) − 1. **Step 3 gates (release, primo; artefact: `torogao-phase3-measure` JSON `measure-step3.json` in-tree)**: (a) head sculpt — PASS on every leg. Named fixture deviation: torogao's tree carries no factory base-head artefact, so the fixture is a parametric head cage generated in-crate (50 segments × 42 rings + 2 poles = 2,102 verts / 2,150 faces, hash `eeb671d5…`, mirror-symmetric by construction — the right half computed, the left an exact x-negation), set_level 2 → 34,102 verts / 34,400 faces working size, the recorded 40-stroke script (brow Draw, cheek Inflate, jaw Grab, nose Pinch, brow-plane Scrape, full-head Smooth, eye-band Mask, masked Draw — all MirrorX at level 2): sculpt hash `4b20bdc4…`, symmetry max divergence 0.000411 ≤ budget 0.001595, replay 5/5 byte-identical, manifold bad edges 0, degenerate faces 0, vertex count unchanged. (b) retopo — PASS on the SPEC legs: quad_patch 80×45 on the sculpted head → 3,522 verts ≤ 8,000, 3,600 faces of which 3,440 quads (ratio 0.95556 ≥ 0.95), manifold bad edges 0, degenerate 0. A10 legs in this tree's own instruments (the full A10.1 battery of `torogao-meshfit` runs on a full-body factory artefact this tree does not carry — named residual): bone-census diff 0, articulation max error 0.000404° ≤ 2° (LBS yaw about the neck pivot at +20°/−15°/+30°, angle read from the pure-Head vertex set's centroid), **leak fraction 0.011663 vs budget 0.0 — FAIL, named deviation**: the stated transfer rule (weights from the closest source vertex) gives target vertices below the source's pure-Neck line partial Head weight whenever their closest source vertex sits inside the source's blend band — a one-grid-cell boundary effect of the rule itself, measured and reported, not cured by moving the rule or the budget. (c) UV head (the travelling task: seam_mark → unwrap → pack → census → repair handed exactly the classes the census finds) — 7 of 8 legs PASS: 16 charts (quarter meridians + three latitude rings on the patch grid), face density 12.555 ≥ 8 px/mm, min chart density 12.555 ≥ 2, ratio 1.945 ≤ 4:1, distortion mean 0.0754 ≤ 0.25, p95 0.2283 ≤ 1.0, flipped 0, overlaps 0, repair handed [] (the pipeline was clean before repair), **occupancy 0.5275 vs 0.70 — FAIL, named fixture-class partial**: the lat-long fixture's arc-strip and pole-wedge charts are intrinsically bounding-box-wasteful — measured ceiling ≈ 0.714 even under a perfect bounding-box tiling (48-chart decomposition), so the leg is not reachable on this fixture class without contorting the fixture; the lumen head passed occupancy on a real-head fixture with blobby charts. (c) ZZZ Class A proxy (a 17,954-vert sphere generated in-crate with authored strip UVs, named a proxy plainly) — 7 of 8 legs PASS: 16 charts, face density 10.577, min 10.577, ratio 1.668, distortion mean 0.1170, **p95 0.3943 ≤ 1.0 (the lumen proxy failed this leg at 1.068)**, flipped 0, overlaps 0, **occupancy 0.5254 vs 0.70 — FAIL, named** (same fixture-class ceiling as the head leg; the lumen proxy also failed occupancy at 0.375, plus the body-density and ratio legs this tree's proxy passes). Both occupancy partials and the A10 leak are closing-grill agenda items, recorded here, not silently passed. Tests: `tests/step3.rs` 28/28 (census pin at exactly 30, payload round-trips for all 17 new commands, repair/retopo/UV legs incl. every named refusal, seam hash behaviour, op-log resume over a Step 3 sequence); the cross-face battery (`tests/battery.rs`) now carries the Step 3 chain, so byte-identity across code/CLI/TUI/GUI/MCP covers the new outcome lines. Full-workspace gate on the landing tip via the primo heavy broker: numbers in the landing account (hatch `~/workspace/engine-programme-phase3-20261225/torogao-step1-landing.md`, Step 3 section). Residuals: (1) Step 4 — the rasterised viewport + pointer stroke path: NOT landed (the §8(a) judged-size still is produced with Step 4's viewport in the same commission and filed fixture-class; the Owner's eye remains the keeper verdict); (2) the A10 leak deviation above and the full A10.1 battery on a full-body artefact: NOT discharged; (3) gate (c) occupancy on the head and the ZZZ proxy: PARTIAL as recorded; (4) the lumen half of Phase 3 Step 3 (its own tree's landing) is the other half of the step's parity. |
| 3 — Mesh authoring: sculpt, retopo, UV (torogao half) — STEP 4: the rasterised viewport + pointer stroke path | **STEP 4 LANDED (2026-12-25)** — the torogao half of Phase 3 is complete at the step level; the phase's closing reconciliation is the 2026-12-26 section at the end of this ledger. | The rasterised viewport + pointer path in the same crate `torogao-phase3` (new module `viewport.rs`; torogao's own implementation of SPEC §9 step 4; no shared code): the tree's own software rasteriser over the CURRENT document state on every call (the viewport holds no model of its own), and the pointer stroke path — capture unprojects viewport pixels onto the view sphere / view plane and the recorded stroke is issued as the ordinary sculpt command for its tool, never a direct mesh mutation. Five face-local script verbs (`render`, `render-to`, `pointer-capture`, `pointer`, `stroke-json`) and the GUI face's `--render PATH [--render-size N]`; **no new commands — the census stays 30**, and renders/captures never enter the op-log. **View map / rasteriser rules (this tree's rule of record)**: stated front view; fan triangles; pixel-centre barycentric coverage; strictly-greater z-buffer; flat shading grey = 40 + 200·max(0, n̂.z), background 16; hand-encoded 24-bit BMP. Pointer unprojection is the exact inverse map onto the view sphere's front hemisphere, view plane outside the disc; the capture cure of record (the ndc_y off-by-one, cured to 1 − 2(py+0.5)/h) is in the landing account. **Step 4 gates (release, primo; artefact: `torogao-phase3-measure` JSON `measure-step4.json` in-tree) — gate (d) PASS, every leg**: render determinism (the sculpted head at 256² renders byte-identical twice, sha256 `34f48879…`, 196,662 B); viewport honesty (a recorded Draw stroke changes the frame; undo restores the pre-stroke frame byte-identically); known-quad readback 2,048 px measured vs 2,048 analytic; pointer determinism (capture twice identical; the pointer route and the recorded-samples `stroke-json` route end byte-identical — same outcome line, same document hash); face-switch continuity over the 40-stroke head script (strokes 1–20 as script lines, stroke 21 by the `pointer` verb, 22–40 as script lines, undo×2/redo×2 round trip — ends at the single-face run's hash exactly, one continuous op-log); adversarial (every pointer refusal by name — `PointerNonFiniteCoordinate` / `PointerNonFiniteParameter` / `PointerOutOfViewport` / `PointerEmptyStroke`, `RenderSizeOutOfBounds`, `NoDocument` — each proven to leave the document hash and the op-log untouched; the 4,100-pixel pointer stroke refused by `StrokeTooManySamples`); `tests/step4.rs` 9/9, crate total 77/77. **§8(a) still**: the sculpted head rendered at 512² through this viewport (786,486 B BMP, sha256 `0969563c…`), filed FIXTURE-CLASS beside the Phase 3 record (hatch `~/workspace/engine-programme-phase3-20261225/head-still-step4.bmp`); the fixture is the parametric cage head of gate (a) and the still is not a keeper candidate — the keeper verdict is the Owner's eye. **Full-workspace broker gate** on `59c2d9e4` (job `engine-phase3-torogao-step4-gate-20261225`): 552 suites, 4,405 passed / 1 failed — the one failure a `torogao-gen-broker` comfy-fixture test starved during the root-100% episode, scoped re-run passed in 0.36 s; not this step's code. Theodolite zero-error status: UNTESTED this session (no same-session planted control registered), as in Steps 1–3. Residuals: (1) the §8(a) keeper verdict (the Owner's eye on a keeper-scale artefact — the still filed here is fixture-class); (2) the viewport is the single stated front view (no orbit/perspective landed in this step); (3) the closing-grill items carried from Step 3 (the A10 leak deviation, both gate-(c) occupancy partials) — disposition in the 2026-12-26 closing reconciliation section below; (4) the lumen half of Phase 3 Step 4 (its own tree's landing) is the other half of the step's parity. |

## Capability state at Phase 0 opening (from census 2026-12-25)

| Capability | Faces H/T/G | Register support | Determinism contract | Residual |
|---|---|---|---|---|
| Character factory (foundry kit) | H only | cel | GLB byte-identical from one identity record | ON MAIN as of the R1 landing (2026-12-25, tip `ecc4788d`); kit gates re-run on the landing tip PASS (see Phase entries). Base kit byte-identical across both trees; spring layer per-tree mechanism (see R1 entry). |
| Rig authoring (49 verbs, decide→apply→op-log) | H only | — | op-log replay; puppet_contract no-regression gate | By-hand authoring for the editor document landed in Phase 2 (`torogao-phase2`: weight paint, IK/constraint authoring, gizmos, correctives); the 49-verb rig surface's own by-hand face remains a later-phase retrofit |
| Mesh modelling (torogao-model code-as-CAD) | H only | — | scripted eval, hashed exports | No interactive mesh edit / sculpt / retopo / UV authoring (Phase 3) |
| Mesh command core + seven sculpt brushes + multiresolution stack (torogao-phase3) | H/T/G-model/MCP (one command stack) | — | canonical artefact bytes + sha256 per command (per level; combined hash above one level); stroke-log replay byte-identical 5/5 at 17,954 / 33,930 / 249,571 verts and cross-level replay 5/5 incl. the subdivided stress case (996,870 level-1 verts); op-log replay byte-identical across processes | Retopo/UV/repair (Step 3) and the rasterised viewport + pointer stroke path (Step 4) LANDED 2026-12-25 — see the Phase 3 entries (this cell read NOT landed in error from the Step 2 landing until the 2026-12-26 closing reconciliation; see that section) |
| Animation (frozen-spec timeline compile + blending core) | H only (blending core: H/T/G via torogao-phase1) | cel | double-render byte-identical (D-1397); 314/314 clips twin-identical; blend double-compile byte-identical | Clip blending / NLA-as-data + IK-as-spec-constraints LANDED (Phase 1, `torogao-phase1`); no mocap retarget, no motion matching (per-title only) |
| Production-spec register law (torogao-phase1) | H/T/G-shell (one command stack) | cel / stylised-real / photoreal elected per production, in the spec hash | spec + blend + IK digests sha256 over canonical bytes; surface-parity battery byte-identical across faces | Phase 2: register bound into `cel-spec/1` and the scene spec layer; the Phase 2 command set carries an MCP face on its own stack (see the Phase 2 entry); the Phase 1 set's own MCP unification and GUI editor remain with the Phase 2 editor row |
| 2D puppet / Spine rendering | H; G partial (editor puppet surface) | cel | frozen puppet_contract; atlas-textured rasterizers | — |
| Materials — cel | H only | **cel: LANDED** (SK-0702 law) | twin renders byte-identical | No node-graph authoring (Phase 6 compiles graphs to spec data); no general PBR (Phase 6) |
| Renderer (torogao-render3d, Vulkan/GLSL) | H only | cel landed; stylised-real PARTIAL (proving rungs); photoreal ABSENT | deterministic offscreen rendering; per-device noise-floor twin criterion | No post chain, volumetrics, GI, path tracing (Phase 6). Cel census: global gate + adjudicated segmented rule in `torogao-render3d::census` (Phase 1) |
| Secondary motion (R-6 springs) | H only | cel | derived per-spec, probed with refusal controls | Character-local only; no cloth solver (Phase 7) |
| Dialogue / game runtime | H only | — | closed effect vocabulary, refusals by name; 256 graphs twin-identical | No general physics, no runtime UI toolkit, no networking (Phases 8–9) |
| Editor (torogao-app, Persona + Nerd) | G partial | — | mutations only via named commands; op-log | No mesh gizmos; TUI face ABSENT everywhere (Phase 1 retrofit) |
| Editor (torogao-phase2 command-stack editor) | H/T/G-model/MCP (one command stack) | — | canonical artefact bytes + sha256 per command; op-log replay byte-identical across processes | Rasterised viewport NOT landed (GUI is viewport-model level); interactive-rate falsifier FIRED at factory scale at the landing, cure C-1 landed 2026-12-25 — re-measurement `interactive_pass: true` (see Phase 2 entry) |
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

## Phase 3 — closing reconciliation (2026-12-26)

Commission: closing-grill item 5, option 5A (Owner ruling
2026-12-26 11:33 PT) — one reconciliation lane as the phase's
closing act. Method: every Phase 3 entry in both trees' ledgers
checked against the trees as they stand — lumen main
`3e36079a`, torogao main `b1fd14a1`, each read back from GitHub
(ls-remote == origin/main) at this pass. The four Phase 3 tail
lanes commissioned the same morning (the unwrap→seam feedback
cure for gate (c); the A10.1 transfer-rule leak cure; the §8(a)
symmetry-leg re-derivation; the full-body A10.1 battery) had
NOT landed at this pass — their seats stand at the two tips
above with no commits and their records unfiled — so every
entry they touch is marked PROVISIONAL on its lane by name
below, reconciled on the pre-tail state of record. No bar or
budget was moved by this pass; entries found misstating a bar
are flagged in the closing account, not edited.

### Command census — resolved: 27 vs 30 is three torogao-only commands, plus a naming split

Enumerated from code at the tips above: lumen
`CAPABILITIES: [&str; 27]` (`crates/lumen-phase3/src/mesh.rs`),
torogao `CAPABILITIES: [&str; 30]`
(`crates/torogao-phase3/src/core.rs`). The functional core is
identical in both trees — 7 brushes, `mesh.sculpt.set_level`,
6 repair, 6 retopo, 5 UV, `mesh.undo`, `mesh.redo` = 27
functions. Torogao's +3 are surface commands with no lumen
census counterpart: `mesh.new` (document creation on-stack),
`mesh.export`, `mesh.viewport.describe` — carried from its
Phase 2 editor lineage, where `viewport.describe` was already
a census command. Lumen performs the same acts off-census:
document creation is face/fixture-side, and its Step 4
render/pointer verbs are script verbs, explicitly not
commands. Parity of capability holds; parity of census does
not, by construction rather than omission — a named
divergence with its reason. Inside the shared core there is
also a naming split: lumen names the brushes
`mesh.sculpt.{draw, smooth, grab, pinch, inflate, scrape,
mask}`; torogao names them `mesh.{…}` (both trees keep the
`mesh.sculpt.` prefix on `set_level`). Seven of the 27 shared
names differ by that prefix — functionally equivalent,
nominally divergent, recorded so no future census diff
mistakes it for missing commands. Unifying the census
definition or the naming is a spec question for the Owner,
not settled here.

### Fixture classes — verified; divergent by construction; each named in its own entries

- §8(a) / gate-(a) head fixture. Lumen: the factory base
  head, resampled, 33,802 verts at level 1, hash-frozen
  in-tree (`crates/lumen-phase3/fixtures/factory-base.json`,
  fixture hash `233d7436…`) — a real-head sculpt whose normal
  field is mirror-asymmetric. Torogao: no factory base-head
  artefact in-tree (named deviation of record) — a parametric
  head cage generated in-crate (2,102 verts / 2,150 faces,
  hash `eeb671d5…`), set_level 2 → 34,102 verts,
  mirror-symmetric by construction.
- Consequence, stated once for both trees: the two §8(a)
  numbers are not the same measurement. Torogao's 0.000411
  against its 0.001595 budget is measured on a fixture with
  no normal-field asymmetry; lumen's post-cure 0.085696
  against the 0.1%-of-head-width leg is measured on a real
  asymmetric sculpt, where the item-10 amendment proves no
  spec-conformant implementation reaches the leg. Neither
  number refutes the other.
- Gate-(c) references. Lumen's ZZZ proxy is 15,774 verts —
  below the Class A band (17,673–33,673), a named deviation;
  its true Class A reference (Nicole, 29,106 verts) is
  hash-pinned out-of-tree (primo
  `/mnt/bulk2/pax-cache/gap09-gate-c-uv-20261225/nicole-ref.json`,
  sha256 `a63f3c7b…`). Torogao's ZZZ proxy is a 17,954-vert
  in-crate sphere — inside the band by vertex count, a sphere
  by shape, named a proxy plainly in its entry.

### Gate figures, side by side (state of record at this pass)

| Gate | Lumen | Torogao |
|---|---|---|
| (a) sculpt / §8(a) | Machinery cured (item-10 amendment): divergence 0.457026 → 0.085696 on the real-head fixture; the 0.1% leg is NOT met there — the residual is the fixture's own normal asymmetry, proven, not a machinery term | PASS, every leg: symmetry 0.000411 ≤ 0.001595 on the symmetric cage; replay 5/5 |
| (b) retopo + A10 head legs | PASS: quad ratio 0.9556, 3,522 verts; A10.2 census diff 0; leak 0.0 %; articulation errors ≤ 3.05e-5° | PASS on the SPEC legs: quad ratio 0.95556, 3,522 verts; census diff 0; articulation 0.000404°; **leak 0.011663 vs 0.0 — FAIL, named deviation** |
| (c) UV, head | PASS, all legs; occupancy 0.770 → 0.862 after the item-9 pack-order cure | 7 of 8: occupancy 0.5275 vs 0.70 FAIL (fixture-class ceiling ≈ 0.714, measured) |
| (c) UV, proxy / reference | Proxy PARTIAL (p95 1.068 ✗; occupancy 0.473 after the pack cure ✗; body density 1.568 ✗; ratio 1,655 ✗). True Class A reference NOT PASS (flipped 1, overlaps 511, mean 0.356, p95 1.807, occupancy 0.414) | Proxy 7 of 8: p95 0.3943 ✓; occupancy 0.5254 ✗ (same fixture-class ceiling) |
| (d) viewport + pointer | PASS, every leg; census stays 27 | PASS, every leg; census stays 30 |

Both trees' travelling retopo scripts land on 3,522 verts and
quad ratio ≈ 0.9556 on their own fixtures — the scripts and
the bars are the SPEC's; the fixtures differ, as recorded
above.

### SPIR-V cross-tree contract — cured in both trees, in opposite directions; the goldens differ

The defect (naga's SPIR-V writer adds `WriterFlags::DEBUG`
only under debug assertions, so the frozen hash depended on
the build profile) is cured at both tips, verified in code:
lumen pins the flag ON in every profile
(`vendor/lumen-engine/src/clip.rs`:
`options.flags |= WriterFlags::DEBUG`; cure `69ca521`, an
ancestor of the lumen tip) and torogao removes it in every
profile (`crates/torogao-format/src/motion_clip.rs`:
`options.flags.remove(…)`; cure `c20abe9d`, an ancestor of
the torogao tip). Each tree carries the regression test, and
lumen's full gate at the item-9 landing ran 1,851 / 0 with
the cured test in it. The goldens are NOT the same stream:
lumen's frozen golden is the 301-word DEBUG stream (sha256
`0ce49337…` — torogao-format's originally recorded hash);
torogao's is the 262-word plain stream (`d030b3ae…`). Each
tree froze the profile output its golden was recorded under
and pinned that output. The contract that matters — profile
independence — holds in both trees; byte identity of the
streams across trees does not, and never did once the
goldens were recorded under different profiles. Flagged for
the Owner: unifying the golden is a re-freeze decision, not
taken here.

### Density convention — the same convention in both trees, verified side by side

Both trees state the identical gate-(c) convention: each
chart is measured against its own 2048² region atlas, and
the combined-pack legs are measured on the document as
packed. Lumen's Step 3 entry states it of record; torogao
reached it as its Step 3 cure §4 (its first pooled reading
3.23 corrected to the per-chart 12.55) and its Step 3 row
states it as this ledger's convention. Verified identical in
substance at this pass. Flagged, not resolved: the item-9
addendum measures the coded density as ≈ 2007 / (chart long
axis in mm) — it prices chart size and moves when only the
pack order changes (2.84 → 1.90 on the same unwrap), and the
pooled reading is structurally capped near 1.2 px/mm for a
3.94 m² mesh in one 2048² atlas. The convention is
consistent across the trees; whether it measures what the
SPEC budgets intend is an open Owner question, carried by
the closing grill. No budget was touched by this pass.

### Ledger defects found and cured by this pass

1. **Torogao ledger — the Step 3 row was deleted by the
   Step 4 landing, and no Step 4 row was ever added.** The
   Step 3 row entered this ledger in the Step 3 landing
   commit `13e4d172`; the Step 4 landing commit `59c2d9e4`
   removed exactly that one line (its ledger diff is a
   single deletion) and added no row of its own — while
   both landing accounts name the ledger rows as the rule
   of record. Cured here: the Step 3 row is restored
   verbatim from `13e4d172`, and a Step 4 row is added from
   its landing account.
2. **Torogao ledger — the capability row's stale residual.**
   The `torogao-phase3` capability row read "Retopo/UV/
   repair (Step 3), rasterised viewport + pointer stroke
   path (Step 4) NOT landed" — false since the evening of
   2026-12-25. Corrected in place by this pass.
3. **Lumen ledger — the gate-(c) addendum's stale torogao
   premise.** Its "Torogao parity leg — not run, named"
   bullet rests on "Torogao Phase 3 Step 3 has not landed
   (seat at the Step 2 tip `527aa81a`)". That was already
   superseded when the addendum landed: torogao Steps 3–4
   landed 2026-12-25 (`13e4d172` / `59c2d9e4`, both
   ancestors of the torogao tip above). The torogao
   gate-(c) re-run is unblocked and sits inside the
   seam-feedback tail lane's scope; the leg's entry is
   PROVISIONAL on that lane (below). The addendum text
   stands as written; this section is its dated
   correction.

### Provisional entries — the four tail lanes (none landed at this pass)

Seats verified at the two tips with no commits (lumen:
`gap09b-lumen-seamfb-20261226`, `item10-sym-rederive-20261226`,
`phase3-a10full-lumen-20261226`; torogao:
`gap09b-torogao-seamfb-20261226`, `a10-leak-cure-20261226`,
`phase3-a10full-torogao-20261226`), and no tail account
filed in the Phase 3 or gap-item records. Until each lane
lands, these entries stand on the pre-tail state of record:

- **Gate (c) on the true Class A reference (lumen) and the
  torogao gate-(c) re-run — PROVISIONAL on the seam-feedback
  lane (both trees).** Current state: lumen NOT PASS
  (figures above); the torogao re-run not yet run.
  **Cleared 2026-12-27 by the reconciliation addendum
  (below):** the seam-feedback lane landed — lumen
  `3c195b1`, torogao `e6a20985`, both verified ancestors
  of the current GitHub mains. On the true Class A
  reference the four defect legs are cured (flipped 0,
  overlaps 0, distortion mean 0.1900, p95 0.9858, repair
  OK) and the head gate stays PASS; torogao's loop is a
  byte-exact no-op on its fixtures. The occupancy leg
  stands as the lane's named residual: 0.4054 against
  the 0.4138 one-pass reading (a miss of 0.0084, no
  budget moved); torogao's occupancy legs stand against
  its fixtures' measured ceiling. The later gate-(c)
  landings (density re-derivation, per-region packing,
  collapsed-chart cure) carry their own entries and the
  gap item 9 record.
- **Torogao gate (b) leak leg, 0.011663 vs 0.0 —
  PROVISIONAL on the A10 leak-cure lane.** The named
  deviation stands until that lane's cure and re-run
  replace it.
  **Cleared 2026-12-26 by the provenance lane (Owner
  ruling, closing-grill item 2, option 3):** the
  transfer now records per-vertex provenance
  (`MeshDoc.donors`, a document section under the
  seams rule), and the leg runs in provenance form —
  transfer-introduced reads exactly 0.0 on the gate
  (b) chain, the whole positional 0.011663 is
  source-carried (donor-below 0.009540, donor-above
  0.002122), and the output paint is verbatim donor
  paint (mass census: nothing stripped). The
  positional reading stands as recorded; the leg's
  0.0 bar now binds the transfer-introduced part.
  Planted controls both ways in
  `crates/torogao-phase3/tests/provenance.rs`;
  account in the Phase 3 record
  `a10-leak-investigation-20261226.md`.
- **Lumen §8(a) leg — PROVISIONAL on the §8(a)
  re-derivation lane** (Owner ruling 2026-12-26: re-derive
  the leg for real heads). The residual stands at 0.085696
  against the leg as written; the bar stands as written
  until that lane lands.
  **Cleared 2026-12-27 by the reconciliation addendum
  (below):** the re-derivation landed — lumen
  `f1f6bd0`, verified ancestor of the current GitHub
  main. The real-head leg now stands at ≤ 0.107 of head
  width (measured floor 0.0857 + 25% margin); the cured
  reading 0.085696 passes it, and the planted pre-cure
  defect fails it at 0.457026. The ≤0.1% leg stands
  unchanged for mirror-true fixtures. Full derivation
  in lumen's ledger (item-10 follow-on amendment
  section) and the item-10 record.
- **Full-body A10.1 legs in both trees (elbow / knee / hip
  / shoulder / spine angles, the arm→belly leak form) —
  PROVISIONAL on the full-body battery lane.** Both trees'
  entries record these as not run on a head fixture; that
  remains true at this pass.
  **Cleared 2026-12-27 by the reconciliation addendum
  (below):** the battery ran (record of record: the
  Phase 3 hatch record `fullbody-a10-battery-20261226.md`)
  and its follow-on commissions landed — the
  articulation leg re-derived source-relative (lumen
  `365e653`, torogao `c7317402`), both charged
  articulation defects cured (lumen `e504ead`, torogao
  `ce741ab1`), and the three full-body commit blockers
  cured (lumen `c569c19`, torogao `4f525bc8`; all
  verified ancestors of the current GitHub mains). On
  the cured trees the battery re-run reads: both trees
  COMMIT, degenerate faces 0, census diff 0 in both
  trees (lumen 54/54), quad ratios 0.9710 / 0.9646,
  verts in band, replay 5/5, planted controls pass.
  One charge is NOT cleared by this addendum: the
  merged-main re-read of the articulation leg shows
  lumen spine +30 at excess +1.052 against the 1.000
  floor margin (was +0.923 before the blockers cure),
  pinned with its reason in lumen's battery — it
  stands for the Owner's ruling (grill item 4c).

### Intended asymmetries (parity is equivalent tooling, not identical trees)

- Per-tree implementations throughout; no code is shared
  between the trees — the programme's standing rule.
- Document identity definitions differ by tree (lumen:
  canonical-byte identity + relational reproduction;
  torogao: definition-preserving direct-writer fragments),
  each pinned by its own digest-equality gates. Artefact
  hashes are comparable within a tree, not across trees.
- The census +3 and the brush naming split (above).
- The fixture classes (above): each tree's gates run on its
  own travelling fixtures; the SPEC's scripts and bars are
  the shared element.

### Residual line (reconciliation)

NOT DONE by this pass, by name: Phase 3 closure itself is
the Owner's ruling (closing-grill item 6), not this pass's;
the four provisional entries above await their lanes; the
§8(a) keeper verdict is the Owner's eye; /opt deploys of the
Phase 3 builds are untouched; the density-convention
question and the SPIR-V golden unification are flagged for
the Owner, not settled; theodolite zero-error readings
remain UNTESTED across the Phase 3 landings (no same-session
planted controls), as the grill pack already states.


### Density leg re-derived per-region — Owner ruling 2026-12-26 (addendum)

The density-convention question this reconciliation flagged
for the Owner is settled by the Owner ruling of 2026-12-26
(Phase 3 closing grill, density item): the budgets are
untouched; the leg is re-derived to measure what the budgets'
own derivation specifies. **[Rule-13 strike, dated
2026-12-26: the Step 3 row's convention sentence — "each
chart is measured against its own 2048² region atlas" — is
STRUCK as the gate leg. The coded figure is approximately
2048 / (chart long axis) times the chart's area stretch: it
prices chart size, not texel density, and it moved when only
the pack order changed. The coded fields stay in the measure
output for continuity of record.]**

The re-derived measure (this tree's own implementation in
`crates/torogao-phase3/src/bench.rs`, `region_density` +
`UvReport::{face_density_region, min_density_region,
density_ratio_region}`): d_i = 2048 × sqrt(uv_area_i /
surf_mm_i) / sqrt(region uv area total) — a chart's texel
density if its region's charts were re-homed to their own
2048² atlas, relative sizes preserved; the SPEC budgets
derive from the ZZZ Class A per-region painting convention
(one 2048² atlas per region). This tree's subjects carry no
material regions, so each subject forms a single region —
named, not hidden. The measure depends only on areas, so it
is invariant under re-placement, re-ordering, rotation and
common rescaling of the pack; the battery carries the
derivation hand-check and the rescaling-invariance test
(tests/step3.rs, 30/30).

Re-run on the current tree (29a1718d + this change; the
commit was then rebased onto 58e4293e, the meshfit-only
Charakuru G2 landing, which does not touch the phase3
readings; every coded density and every non-density leg
reproduces the record exactly):

- UV head subject (bars: face ≥ 8, min ≥ 2, ratio ≤ 4):
  face density coded 12.555 → region **5.035 — FAIL**;
  min coded 12.555 → region 4.917 ✓; ratio coded 1.945 →
  region 1.169 ✓. Occupancy 0.5275 partial stands as
  recorded. Gate (c) head is 6 of 8 legs under the
  re-derived leg; the face-density PASS under the struck
  convention was a convention artefact — a whole head
  surface on one 2048² atlas is area-bound below the face
  budget, which is exactly why the budgets' derivation
  paints per region.
- ZZZ Class A proxy subject: face coded 10.577 → region
  **4.608 — FAIL**; min coded 10.577 → region 4.530 ✓;
  ratio coded 1.668 → region 1.202 ✓; occupancy 0.5254
  partial stands. 6 of 8 legs.

The battery's `gate_fixtures_run_clean` no longer asserts
the struck convention's budgets; it pins the measured region
readings (face 5.0351, min 4.9165, ratio ≤ 4) with the
verdict of record carried here. Lumen's tree carries the
same re-derived leg as its own implementation, with its
matching strike and addendum (its reference's face-region
minimum reads 7.97 against the same budget — the same
honest shape).

Broker full-workspace gate (this addendum): primo heavy
broker, job-id `gap09-density-torogao-20261226`, 12 GiB
floor. First attempt failed before any test ran: the gate
script's environment lacked the CUDA paths and the cudarc
build script refused (the estate's known trap); cured by
adding /opt/cuda/bin, CUDA_HOME=/opt/cuda and
CUDARC_CUDA_VERSION=13040 to the script env and resubmitting
under the same job-id (final script 519 B, sha256
03a43df27fba1b323e11fda673638ef433864e9dab560b4f57d02f17846a6658).
`cargo test --release --workspace --no-fail-fast` on the
landed (rebased) tree: **567 suites, 4,494 passed / 0
failed / 35 ignored**, exit 0 (the pre-rebase run read
4,487; the G2 landing's tests account for the difference).
Clippy: no diagnostics on any added line. Sequencing
deviation, named: the gate ran against a lane-private
CARGO_TARGET_DIR after the shared per-repo target was shown
to mix artefacts between concurrent lanes; the deviation
changes no source or test content.

Residual line (density re-derivation, torogao): NOT DONE,
by name — gate (c)'s face-density legs do not pass under
the re-derived leg on this tree's single-region subjects,
and the per-region PACKING question (whether the pack
itself should home each region to its own atlas, as the
painting convention the budgets assume) remains an Owner
question for the closing grill; this addendum re-derived
the MEASURE only. The torogao gate-(c) re-run under the
seam-feedback cure remains the seam lane's scope, as the
reconciliation recorded.

## Phase 3 — A10.1 articulation leg re-derived source-relative (2026-12-26)

Commission: Phase 3 closing-grill item 4b / addendum ruling 8 (Owner ruling 2026-12-26). Record of record: hatch `~/workspace/engine-programme-phase3-20261225/fullbody-a10-battery-20261226.md` (articulation appendix). The original ±2° leg text carries a dated Rule-13 strike in SPEC §5 pointing at this ruling — changed openly, never silently. The absolute ±2° readings stay reported alongside the relative verdicts.

**Why.** The battery's attribution control showed the absolute leg measures, in part, a property the sources never had: under LBS a segment under-rotates by roughly the share of its weight outside the joint's subtree, and torogao's source spine weights fail 3/3 on their own source measure. The re-derived leg charges a transfer only for the error it adds.

**The re-derived leg.** Per joint j and target t: excess = err_out − err_src (dominant-child centroid measure, both documents). Budget: excess ≤ margin(j), **margin(j) = max(1.0°, 2 × A(j))**, where A(j) is the measure's set-composition amplitude at j: the dominant sets of both documents are split into halves ranked by polar angle about the joint axis and the centroid measure is re-read on each half; A(j) is the largest half-vs-full deviation across both documents. (Document-order halves were rejected on evidence during derivation: they read the centroid's near-axis degeneracy on ring-ordered geometry — torogao spine read 79.33° — not composition noise.) Pinned as `a10_fullbody_articulation_source_relative_leg` in `crates/torogao-phase3/tests/battery.rs`, derivation in the comment.

**Measured (seat at torogao main `e6a20985`).** A(j) ≤ 0.015° at the limb joints; spine A = 0.690°, so the spine margin is 1.379° and the rest sit at the 1.0° floor. **Exactly one failure: spine at −15°, excess +2.844°** (2.06× its margin; 4.1× A — a genuine small backward-spine degradation, not set noise). The spine forward targets pass with the output better than the source (excess −2.180° / −4.488°); every limb excess is negative. The absolute ±2° readings reproduce the battery of record exactly (spine 10.292 / 12.509 / 12.669) and stay reported. Instrument note carried forward, not a leg result: the source's pure-centroid spine reading (75–160°) is degenerate — a ring-symmetric centroid sitting on the rotation axis — which is why the leg's measure is the dominant-child centroid on both documents.

**Teeth.** (a) A genuine failure stands charged — the spine −15° excess above; a leg that passed everything would have failed this re-derivation's terms. (b) Planted degrading transfer (0.75 of every non-root bone's weight smeared to Hips, the one bone outside every joint subtree; a parent-smear plant is absorbed by this fixture's Foot→Leg chain, measured 0.073 → 0.406 only, and is recorded as such): every planted dominant set collapses — elbow 1089 → 0, knee 2121 → 0, spine 220 → 0 vertices. (c) Exact-copy control (the source rigged onto itself by nearest vertex = identity, asserted in the test): excess exactly 0.0° at every joint and target.

**Gate.** Brokered, primo (job `a10-artic-torogao-gate-20261226`, admitted 2026-12-26, exit 0): `cargo test --release -p torogao-phase3` 82 passed / 0 failed; `cargo test --release --workspace` 4,497 passed / 0 failed, no non-ok test results. Release is this suite's gate of record (the replay/rate gate's own header: the 60 commands/s bar is a release bar; a debug run reads ~4× slow on `interactive_rate_on_34k_fixture` — 63.6–66.0 ms/command against the 16.667 ms bar — and that debug-mode reading, not a code failure, is what the lane's two earlier debug gate runs recorded; every other test in both suites passed in those runs too). Changed file rustfmt-clean; clippy clean on the changed code.

**Residual line.** The re-derived leg closes the articulation question of attribution for torogao: its transfer adds no limb error anywhere, and one genuine, small spine degradation at −15° (+2.844° over a source that itself reads 9.825° there) stands charged. Curing that degradation is separate work, not this re-derivation, and no bar was moved to hide it.

## Phase 3 — gate (c) collapsed-chart cure: world-scale restoration (2026-12-26)

Commission: gap item 9 follow-on (Phase 3 closing-grill item 6 tail). Record of record: hatch `~/workspace/gap-commissions-20261225/item09-gate-c-uv.md` §8.

**Verification first, per the commission's terms.** This tree's LSCM pins are the Euclidean-diameter pair, which blunts the collapse class lumen's BFS-diameter pins suffered — but the planted control decides, and it decided the class is present here too: a seam-cut tube (r = 0.04, len = 0.01, 48 segments) unwrapped beside a flat grid left this tree's unwrap at q = 0.689 against the grid's 1.0, because the comparator (flips, overlaps, density-normalised distortion) is invariant under a uniform rescale and the diameter pair is intrinsically short on a cut tube (it spans the ring, not the circumference). The cure is this tree's own form of the same restoration: in `uv::unwrap`, the chosen candidate's map is rescaled about its centroid by sqrt(world / uv) per chart before the chart is written, with the hinge candidate (rigid, world-scale by construction) as the zero-area fallback. The plant passes post-cure; no acceptance term, budget or measure changed.

**Measured (measure step3 on the cured tree).** Head subject: face density (region) 5.035 → **5.150**, min 4.917 → **5.150**, ratio 1.169 → **1.0000008** — the subject's charts now sit at one uniform scale, its isometric level; still under the 8 px/mm bar, which is atlas size vs subject area, not machinery. Proxy subject: face 4.608 → **4.815**, min 4.530 → 4.815, ratio 1.202 → **1.0000012**. Battery pins re-pinned to the new readings with the reason in the test comment. Occupancy moved against on the proxy (0.5254 → 0.3783; head subject 0.5275 → 0.5284): the same true-scale pack-fill effect lumen's ledger records — occupancy at world scale is a packing-efficiency question, named as the follow-on, not folded into this cure. In-tree `measure-step3.json` regenerated.

**Residual line.** The collapse class is cured here as in lumen. This tree's gate-(c) residuals stand as recorded: face densities at their subjects' isometric levels under the 8 bar, occupancy partial on both subjects (fixture-class ceiling plus the true-scale fill question). No budget moved.

## Phase 3 — closing reconciliation addendum (2026-12-27)

Commission: the addendum the closing reconciliation
(above) owed — its residual line named it: the four
provisional entries awaited their tail lanes, and a
short addendum would clear them when the last landed.
Every tail lane has now landed. Method: the GitHub
mains were read back by ls-remote at this pass —
lumen `c569c190…`, torogao `4f525bc8…` — and every
commit cited below was verified an ancestor of its
tree's main (merge-base check in fresh worktree seats
reset to those tips). Docs only; no bar, budget, or
leg definition was moved by this addendum.

### The four provisional entries — cleared

- **Gate (c) / seam-feedback lane — CLEARED.**
  Landed lumen `3c195b1`, torogao `e6a20985`. True
  Class A reference defect legs cured (flipped 0,
  overlaps 0, distortion mean 0.1900, p95 0.9858);
  head gate PASS; the occupancy residual 0.4054 vs
  0.4138 stands named.
- **Gate (b) leak / A10 leak-cure lane — CLEARED.**
  The Owner's ruling replaced the rule cure with
  provenance machinery (grill item 2, option 3):
  landed torogao `4f2e2e7a`, lumen `6d8c0b9`;
  transfer-introduced reads exactly 0.0 on the gate
  (b) chain. Torogao's ledger carried the provenance
  lane's own clearance note from its landing; this
  addendum clears the same bullet in lumen's ledger.
- **§8(a) / re-derivation lane — CLEARED.** Landed
  lumen `f1f6bd0`. The real-head leg re-derived to
  ≤ 0.107 of head width; the cured reading 0.085696
  passes; the planted pre-cure defect fails at
  0.457026; the ≤0.1% leg stands for mirror-true
  fixtures.
- **Full-body A10.1 / battery lane — CLEARED.**
  The battery ran; its follow-ons landed
  (articulation re-derivation lumen `365e653` /
  torogao `c7317402`; articulation cures lumen
  `e504ead` / torogao `ce741ab1`; commit blockers
  lumen `c569c19` / torogao `4f525bc8`). The
  cured-tree re-run: both trees COMMIT, degenerate
  faces 0, census diff 0 in both trees, replay 5/5.

No provisional entry remains in this ledger. The one
charge the tail produced that this addendum does NOT
clear: lumen spine +30, excess +1.052 against the
1.000 floor margin on the merged-main re-read of the
source-relative articulation leg — pinned with its
reason in lumen's `tests/battery.rs`; accepting it or
commissioning the groove-fold follow-on is the
Owner's ruling (grill item 4c).

**Groove-fold follow-on — torogao half closed
(2026-12-27).** The Owner ruled COMMISSION on the
charge above (2026-12-27 03:46 PT); the lumen cure
landed as lumen `08cc99b` and is recorded in lumen's
ledger. The follow-on's torogao half — the
planted-control check on this tree's own projection
cleanup, which the groove-fold lane did not run —
ran the same day under the Owner's plain-words
confirmation to process the seat: replay-attribution
on the full-body battery subject at both cleanup
sites (`project_target` and the end of
`relax_target`), each site's collapse log replayed
against the rigged pre-cleanup document, survivors
reproduced bit-identically at both sites. The
coincidence signature exists in raw form at site 1
(weights-identical dominant-set drops in the knee
and hip sets), but the measured movement is at most
+0.0008 at any leg-target (site 2: +0.0003) —
against lumen's +0.129 charge and this leg's
margins (1.000 floor, spine 1.379), the class does
not manifest here. No cure was built; this tree's
code is untouched by the follow-on. Account: the
battery record's groove-fold torogao section
(hatch `~/workspace/engine-programme-phase3-20261225/fullbody-a10-battery-20261226.md`).

### Named spec question for the Owner — census naming

Still unresolved, and recorded here by name so the
closure record carries it as a question, not a
footnote: **should the shared core's brush commands
be unified to one prefix — lumen's
`mesh.sculpt.{brushes}` or torogao's
`mesh.{brushes}`?** Seven of the 27 shared names
differ by that prefix (both trees keep
`mesh.sculpt.` on `set_level`). Capability parity
holds either way, and the census counts (27 vs 30)
differ by torogao's three editor-lineage surface
commands — a separate, already-explained divergence.
Nothing was renamed by this addendum; unification is
a spec decision for the Owner.

### Also verified in the window

The Charakuru fold cure (torogao `fae56898`) and the
genstudio landings (torogao `33cd0ae6`, lumen
`44195f64`) are ancestors of the mains above. Neither
carries a provisional entry in this ledger, so there
was nothing to clear for them; they are named here so
the window's landings reconcile completely.

### Residual line (addendum)

NOT DONE by this addendum, by name: Phase 3 closure
itself is the Owner's ruling (closing-grill item 6,
walk ruling 7) — this addendum prepares it and does
not declare it. Carried into closure, named: the
§8(a) keeper verdicts (the Owner's eye); /opt deploys
of the Phase 3 builds (separate act); the lumen spine
+1.052 charge (the Owner's ruling, above); the gate
(c) atlas-size question (body/garment and head
densities sit at their regions' isometric levels
under the 8 px/mm bar at 2048² per region — atlas
size vs region area, not machinery); the occupancy
restatements (the per-region baseline of the packing
landing, and occupancy at true scale as a
packing-fill follow-on); the SPIR-V golden split
(lumen's 301-word DEBUG stream `0ce49337…` vs
torogao's 262-word plain stream `d030b3ae…` — profile
independence holds in both trees; unification is a
re-freeze decision); the census naming question
(above); theodolite zero-error readings remain
UNTESTED across the phase (no same-session planted
controls).
