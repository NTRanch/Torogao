# torogao-phase2 — the Phase 2 editor (torogao tree)

The editor as a command-stack application over the
Phase 1 capability core (DESIGN §3, §6 Phase 2):

- **Editor core** (`doc` + `core`): the editor document
  (`torogao-editor-doc/1`) and one command stack with
  named commands — `doc.new`, `rig.variant`,
  `gizmo.move` (viewport mesh gizmos), `weights.paint`
  (interactive weight painting), `corrective.author`
  (corrective-shape authoring), `ik.author`
  (IK/constraint authoring, compiler-solved by the
  Phase 1 core), `blend.retime`, `register.bind`,
  `doc.undo`, `doc.redo`, `doc.export`,
  `viewport.describe`.
- **Undo/redo + cross-process op-log continuity**: the
  op-log serialises to JSON lines; a second process
  resumes it (`EditorStack::resume`, CLI
  `run-script --oplog` / `show-oplog`) and can undo the
  first process's commands.
- **Five faces, one stack**: library (code),
  `torogao-phase2-cli`, `torogao-phase2-tui`,
  `torogao-phase2-gui` (editor surface at
  viewport-MODEL level — the rasterised viewport is
  NOT claimed and is a named ledger residual),
  `torogao-phase2-mcp` (MCP tools = the command census,
  exactly).
- **Continuation legs**: `torogao-phase2-corpus` (G-1
  corpus-scale blend gate + contact error, G-4 measured
  continuity value) and `torogao-phase2-bench` (the
  Phase 2 falsifier leg: interactive-rate measurement
  on a factory-scale document).

The four-task authoring battery (rig variant, shoulder
weight repaint, corrective for a named pose, blend
retime) runs byte-identically through all faces in
`tests/battery.rs`.
