# actor-mcp — actor-machine inspection surface (MCP face)

MCP tool surface over the `actor-machine` inspection core
(`actor_machine::inspect`), built under the Owner commission of
2026-12-04. One of three faces over a single core — the library API
is the code surface, `actor-inspect` (in the actor-machine crate)
is the hand face, this server is the wire face; all three return
the core's canonical documents byte-identically.

Seven tools, all pure functions over the caller's
`actor-snapshot/1` document (the server holds no state and writes
nothing): `actor_snapshot`, `actor_current`, `actor_history`,
`actor_pending`, `actor_evaluate`, `actor_dry_run`,
`actor_strategy`. Typed refusals return as `isError` results with
the same text the CLI prints.

- Build: `cargo build --release` (rmcp =3.8.0, modern era only,
  stdio transport — the fleet pattern, cf. `../b1-seg-mcp`).
- Gates: `python3 gate_actor_surface.py` (contract diff vs
  `server.json`, three-face parity against the frozen fixture set
  in `../torogao-actor-machine/fixtures/`, refusal parity,
  twin-runs, trace-mode honesty). Probe harness:
  `actor-mcp-probe <server-bin> list|call <tool> <args-file>`.
- Registry record: `server.json` beside this file.

Mechanism only (Bloch law): no scene content, no assets.
