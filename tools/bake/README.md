# E1 bake tools (torogao-creator)

The E1 emitter of the character creator (DESIGN §2): a
record-driven bake over the canonical-base chassis.

- `creator_bake` (native, `crates/torogao-meshfit/src/bin/
  creator_bake.rs`) — the bake, since the class-5 bench
  replacement (2026-12-28) retired the Blender
  `bake_creator.py`. It operates on the chassis GLB of
  record (the canonical base's own GLB export of the
  chassis .blend). Mapping from
  `parametric_verify_rung6.py` (rung-4b census defaults),
  **not** the prototype's pre-4B `bake_sample` table.
  Colours land through the template's material channel
  assignment (R6-CHANNEL-ASSIGNMENT) in the form the GLB
  carries: the `asset.extras.creator` channel colour
  table (the Blender route's node-graph step coloured
  only its .blend working file; the GLB is the emission).
  Records the per-part retopo routes in the
  sidecar (Owner ruling 2026-11-28 06:48 PT, Tripo A2).
  Parity vs the Blender oracle was measured on the
  recorded parity inputs before the Python was deleted:
  gate green, morph census identical, extras identical,
  geometry within 2.4e-7 m per-mesh bounding box, pose
  probe within 0.8% (account: CLASS5-BENCH.md in the
  art-format-gaps-20261227 hatch record).
- `retopo_routes.json` — the per-part retopo route table
  (`torogao-creator-retopo-routes/1`): a route per part,
  chosen at generation/intake time, never one global
  route. On the v1 chassis every part's route is
  `canonical-preserve`; the intake routes govern
  generated parts when the intake gate lands (named
  follow-on).
- `bake-gate` — the GLB-level census gate (native Rust,
  `crates/torogao-bench`, KC8 class 3): skin/joints, morph census (no `Body_` target
  survives; `Fac_`/`Cor_` present), and the
  `asset.extras.creator` provenance (record hash, channel
  colour table, retopo table hash). Run against a bake
  without the channel step it fails — that failure is the
  planted control.
- `run_bake.sh <record.json> <out-dir>` — bake + gate,
  native route (no Blender). Set CREATOR_BAKE to the
  built `creator_bake` binary path if it is not on PATH.

Output class is CONSTRUCTION: the gated class needs the
record's Step 0 identity lock plus the full A10 battery
(the canonical-base programme's instruments); the bake
wires the GLB census and a three-joint pose probe and
says so in its sidecar. VRM conversion is a typed gap in
v1 — the GLB is the emission, with the channel colour
table in its extras. The native route emits no .blend:
the .blend was the Blender bake's working file, and its
only GLB-visible content was the channel colours.
