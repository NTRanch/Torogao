# workflows/comfy — the torogao ComfyUI workflow registry

Torogao owns the NSFW ComfyUI workflow definitions (Owner ruling
2026-11-29): this directory is their home. Design of record:
`~/workspace/comfyui-nsfw-torogao-20261129/DESIGN.md` §2.2; the
contract shape is C1 (`~/workspace/comfyui-contract-c1-20261126/
CONTRACT.md` §5–§6). Seeded at migration step M1 (2026-11-29);
the census behind it is `CENSUS.md` in this directory.

## Layout

- `REGISTRY.toml` — the index: name → version → graph SHA-256,
  the node-pack census pins, and R-6's pinned artefacts.
- `<name>/graph.json` — the canonical API-format graph
  (canonicalisation `json-sort-keys-compact-utf8-v1`: sorted
  keys, compact separators, UTF-8; the file is exactly the
  canonical bytes, and its SHA-256 is the workflow's identity).
- `<name>/variants/*.json` — captured parameter-set variants of
  the same workflow (e.g. `qwen-edit` turbo), each hashed in
  `REGISTRY.toml`.
- `<name>/workflow.toml` — name, version, lane, purpose, the
  parameter schema (the named inputs a job may bind), the
  driver of record + its hash, the capture record, and every
  model artefact the graph binds, **by SHA-256** (C1 §5 —
  filenames are display metadata; the dangling-symlink class of
  fault is closed by binding hashes, never names).
- `<name>/nodes.toml` — the node-pack manifest pin for every
  custom-node pack the graph needs (C1 §5.3), or `core_only`.
- `tools/` — `capture_graphs.py` (captures graphs from their
  drivers of record — never hand-transcribe a graph),
  `allowlist.toml`
  (node-type allowlist + the D-1525 artefact identity tables),
  `capture_reference.json` (the capture reference inputs, with
  source hashes). The registry lint and its canonicalisation
  live in the torogao-comfy crate (the `lint_registry`
  binary); the Python originals were retired on 2026-12-28.

## Rules

- A registered graph is **immutable**. Editing one mints a new
  version + hash; jobs bind parameters, never edit graphs
  (C1 §6.2).
- The lint is the gate: `cargo run -p torogao-comfy --bin
  lint_registry` (from the torogao tree root; an explicit
  registry directory may be passed as its one argument) must
  pass on the registry, and it refuses — by name — a graph that
  binds iris in a checkpoint role, a canvas-less Qwen graph, the
  omni adapter, an undeclared model file, a non-allowlisted or
  banned node type, or a pack pin that drifts from the census
  (D-1525 made structural, DESIGN §2.2).
- Re-capture is verification, not editing: re-running
  `tools/capture_graphs.py` against the pinned drivers must
  reproduce the registered hashes byte-for-byte. A driver whose
  bytes drift from its pin refuses the capture.
