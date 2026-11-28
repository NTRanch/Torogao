# E1 bake tools (torogao-creator)

The E1 emitter of the character creator (DESIGN §2): a
record-driven bake over the canonical-base chassis.

- `bake_creator.py` — the Blender bake. Mapping from
  `parametric_verify_rung6.py` (rung-4b census defaults),
  **not** the prototype's pre-4B `bake_sample` table.
  Colours land through the template's material channel
  assignment (R6-CHANNEL-ASSIGNMENT): each channel
  material's flat-colour RGB node is set from the record
  palette and read back; nothing name-matches a Principled
  socket. Records the per-part retopo routes in the
  sidecar (Owner ruling 2026-11-28 06:48 PT, Tripo A2).
- `retopo_routes.json` — the per-part retopo route table
  (`torogao-creator-retopo-routes/1`): a route per part,
  chosen at generation/intake time, never one global
  route. On the v1 chassis every part's route is
  `canonical-preserve`; the intake routes govern
  generated parts when the intake gate lands (named
  follow-on).
- `bake_gate.py` — the GLB-level census gate (pure
  stdlib): skin/joints, morph census (no `Body_` target
  survives; `Fac_`/`Cor_` present), and the
  `asset.extras.creator` provenance (record hash, channel
  colour table, retopo table hash). Run against a bake
  without the channel step it fails — that failure is the
  planted control.
- `run_bake.sh <record.json> <out-dir>` — bake + gate.
  Official Blender build only; CPU only.

Output class is CONSTRUCTION: the gated class needs the
record's Step 0 identity lock plus the full A10 battery
(the canonical-base programme's instruments); the bake
wires the GLB census and a three-joint pose probe and
says so in its sidecar. VRM conversion is a typed gap in
v1 (no VRM addon in the official build) — the GLB is the
emission, with the channel colour table in its extras.
