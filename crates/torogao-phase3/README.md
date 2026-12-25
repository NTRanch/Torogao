# torogao-phase3 — Phase 3 Step 1: the mesh command core

Torogao's own implementation of the Phase 3 Step 1 landing
(SPEC hatch `~/workspace/engine-programme-phase3-20261225/SPEC.md`
§2/§3, §9 step 1; topology decision: multiresolution / fixed
topology, SPIKE.md in the same home — confirmed on primo in the
§8 confirmation leg before this crate was built).

What is here:

- the mesh document/section (`torogao-mesh-doc/1`: ordered
  vertex buffer, face buffer with quads preserved, per-vertex
  UV, per-vertex mask, skin weights carried and never
  invalidated by sculpt commands);
- the stroke command data model (SPEC §3.1: tool, ≤4096
  samples, radius/strength curves, the exact falloff formulas
  of §3.2, seed, symmetry, level);
- delta undo records (SPEC §2.2.1 — the before-image of the
  touched set only);
- the per-section incremental digest (SPEC §2.2.3) under
  torogao's definition-preserving identity rule (Phase 2 C-1):
  the incremental recomposition is byte-identical to the cold
  definition, pinned by test after every command;
- the seven sculpt brushes at ONE level (Draw, Smooth, Grab,
  Pinch, Inflate, Scrape, Mask) as pure functions of (mesh
  state, stroke data) under §3.3's determinism rules;
- five faces over the one stack: code, CLI
  (`torogao-phase3-cli`), TUI, GUI at viewport-model level,
  and MCP (tool census == command census);
- the gate binaries: `torogao-phase3-bench` (replay 5/5 at
  18k/34k/249,836-class + the interactive-rate leg).

NOT here (later steps of this phase, named residuals in the
parity ledger): the multiresolution level stack and the full
brush census at levels (Step 2), retopo and UV (Step 3), and
the rasterised viewport + pointer stroke path (Step 4).
