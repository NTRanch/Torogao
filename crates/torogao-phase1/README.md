# torogao-phase1

The torogao tree's Phase 1 capability core (engine
capability programme, DESIGN §6 Phase 1):

- **Register election** for `torogao-production-spec/1`
  (DESIGN §2, ratified 2026-12-25): `register` is a
  required spec field and part of the spec hash;
  contamination is refused by name (register, key,
  law); per-scene overrides are recorded in the
  compilation record; cross-register frames must be
  declared composites with a complete layer list.
- **The blending compiler** (D-1397): clips, weight
  curves, normal + additive modes, transition
  windows, and NLA tracks as data, compiled by a pure
  function to a frozen, hashed output sampled at a
  fixed 10 ms step. IK constraints (two-bone analytic,
  chain CCD at a fixed 32 iterations) are solved by
  the compiler and frozen into the output.
- **Three faces over one command stack** (DESIGN §3):
  `torogao-phase1-cli` (headless), `torogao-phase1-tui`
  (terminal face), and `torogao-phase1-gui` — a minimal
  command-stack shell seeding the Phase 2 editor, not
  the editor itself. The shared scripted-task language
  (`src/script.rs`) drives all three; the parity
  battery proves byte-identical output.

The MCP face is not part of this crate: torogao's MCP
servers are separate packages. The gap is recorded in
the parity ledger (`docs/programme/parity-ledger.md`)
as a Phase 1 residual.

Behaviour spec shared with the lumen tree's own
implementation (`lumen-phase1`); no code is shared.
