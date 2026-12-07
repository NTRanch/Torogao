# torogao-env-factory — the `environment/1` factory (C5)

Levels as pieces, assembled and traversable. A level is an
inventory before it is a scene: a **catalogue** of kit pieces
(name, dimensions, named connectors, authored walkable/blocking
cells, palette/material anchors), a **lock** (module unit,
character height, door width, palette/light anchors — declared
before any piece is placed), and a **level spec** that places
pieces and authors the traversal half (playable bounds, spawns,
exits, interactives, camera bounds) as data.

Assembly is deterministic: the same catalogue + spec always
produces the same canonical `level-factory/1` record, byte for
byte, frozen under a SHA-256 hash. A tampered record is refused
by name.

## Gates

| Gate | What it proves |
|---|---|
| A-G2 | Connector parity: a door/opening facing another piece meets a matching connector; facing void requires `external`; stair portals pair exactly across floors |
| T-G1 | Walk: BFS from spawn reaches every exit, visits every named room, touches every interactive; the spawn→exit path is recorded |
| T-G2 | Containment: every spawn / exit / interactive is inside the playable bounds and outside the blocking set |
| T-G4 | Collision census: assembled blocking counted mechanically against authored blocking; a visual wall cell with no blocking and no connector is named |
| T-G5 | Camera: bounds contain the playable bounds; the four extreme viewports are rendered as text frames and read for void/unbuilt cells |

Assembly itself refuses, by name, on an unresolved piece id or a
structural overlap with conflicting traversal classes.

## By hand (the human surface)

The same factory, driven by hand — no code required:

1. Edit `fixtures/catalogue.json` (the kit) and a level spec
   (start from `fixtures/level-room-kit.json`).
2. Assemble and gate it:
   `cargo run -p torogao-env-factory --bin env-factory -- assemble fixtures/catalogue.json fixtures/level-room-kit.json --out /tmp/room-kit.txt`
   Exit 0 means every gate passed; a failing gate prints the
   room, connector, or cell responsible.
3. Walk it on paper: `env-factory walk <catalogue> <level>`
   prints the traversal evidence, including the exact cell path.
4. Verify a frozen record later: `env-factory verify <record>`
   recomputes the lock and freeze hashes and refuses a mismatch.

## Through code (the surgical surface)

```rust
let (record, gates) = torogao_env_factory::build(catalogue_json, spec_json)?;
assert!(torogao_env_factory::all_pass(&gates));
```

Both surfaces run the identical gates over the identical model;
neither is a stub for the other.
