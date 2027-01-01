# Versioned format registry — torogao-format

This file is the registry of Torogao's named, versioned formats:
the formats whose byte meaning must never drift silently, because
saves, runs, and replays are exchanged between builds, machines,
and architectures under the runtime's determinism contract
(runtime plan, 2026-11-26, §2). A format's entry here is its
specification of record. Changing a format's meaning requires a
new version name, a migration story, and a registry amendment —
never an in-place edit to an existing entry.

Companion discipline: golden artifacts (documents, vectors) pin
each format in the owning crate's test suite, so drift fails a
gate rather than corrupting a replay.

## estate-rng/1 — the one randomness stream format

Status: **SOLE stream format of the runtime**, declared
2026-11-26 (Owner decision, runtime plan Decision 3; closes
AUTH-G convergence conflict C-5 — see the retirement record
below).

Owner of record: `torogao-author` (`src/game/model.rs`:
`RNG_ALGORITHM`; `src/game/simulate.rs`: `stream_seed`,
`rng_next`). A project names the algorithm per stream
(`RngStreamDef.algorithm`); an unknown algorithm name refuses at
authoring time.

### Specification

- Algorithm: **SplitMix64** (integer-only; no floating point
  anywhere in the format, by the Tier 1 rule).
- Seed derivation: a stream's genesis state word is
  `u64::from_str_radix(&hex[..16], 16)` where `hex` is the
  lowercase hex SHA-256 digest of the UTF-8 string
  `estate-rng/1:<run_seed>:<stream_id>` — `run_seed` an `i64`
  in its ordinary decimal rendering (a negative seed renders
  with its minus sign), `stream_id` the stream's stable id.
  (The digest's first 16 hex digits are the first eight digest
  bytes read big-endian; the code is the contract where any
  prose summary and the code disagree.)
- Genesis: at run start, every declared stream's state word is
  set to its derived seed (`simulate::genesis`).
- Step: one draw advances the stream's word by the golden gamma
  `0x9E3779B97F4A7C15` (wrapping), then mixes the new word:
  `z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9`;
  `z = (z ^ (z >> 27)) * 0x94D049BB133111EB`;
  output `z ^ (z >> 31)` (all arithmetic wrapping, u64).
- Consumption: a draw consumes exactly one step regardless of
  the weights it is drawn against, so stream consumption is
  weight-independent. A draw with no eligible outcome consumes
  no step (there was no draw).
- An undeclared stream reached at draw time starts from word 0
  (the `or_insert(0)` path) — pinned by the raw-from-zero
  golden vector.

### Golden vectors

Executable form: `torogao-author` `src/game/simulate.rs`,
`rng_golden_tests` (runtime Rung R0, 2026-11-26) — genesis words
for five (run_seed, stream_id) pairs, the first eight draws of
four seeded streams, and the bare SplitMix64 outputs from word
0 (whose first value, `0xE220A8397B1DCDAF`, is the algorithm's
published first output for state 0). The vectors were computed
independently of the implementation, from this specification.

### Successors

A future `estate-rng/2` is a deliberate, gated act: new entry
here, new golden vectors, and a stated migration for saves and
runs recorded under `/1`. The `/1` meaning above never changes.

## torogao-rng/1 — RETIRED BY RECORD (never shipped)

Status: **retired 2026-11-26** (Owner decision, runtime plan
Decision 3), closing AUTH-G convergence conflict **C-5**.

The AUTH-G G-01 branch lineage implemented a rival stream
format under this name, with seed/step semantics incompatible
with `estate-rng/1`: saves and runs are not cross-compatible
between the two. The trunk's implementation — `estate-rng/1`,
above — governed at convergence and is what main has always
carried; no shipped title, save, or run uses `torogao-rng/1`,
and none is migrated.

Retirement terms:

- The name `torogao-rng/1` is **reserved**: it must never be
  reused for any other format, so an old artefact naming it can
  never be silently reinterpreted.
- No code on main implements or names it (verified by tree-wide
  search at retirement, runtime Rung R0, 2026-11-26).
- An artefact that names `torogao-rng/1` as its stream
  algorithm refuses at authoring time, as any unknown algorithm
  does — it is not converted.

## torogao-runtime-corpus/1 — the replay corpus document

Status: **adopted 2026-11-26** (runtime plan Rung R2), the
corpus format of the cross-architecture twin gate (plan
SS2.4/SS4.1).

A corpus is one hosted core's fixed command script, carried
as a file so the one cross-title gate harness consumes every
title's replay corpus in the same shape (plan SS1.2). The
document is canonical JSON, written through this crate's
canonical JSON writer (`jsonfmt::to_d_json`), so the same
corpus is byte-identical on every target:

- `format`: the string `torogao-runtime-corpus/1`.
- `core_id`: the `GameCore::core_id` the corpus drives; a
  harness refuses a corpus naming a different core.
- `save_at`: the step index at which the cross-target save
  gate checkpoints (the save is taken after this many steps).
- `steps`: one command list per step, in the runtime's
  unified command vocabulary (the `Command` enum's serde
  form). Commands are integer-only by construction (pointer
  drags and pad axes travel in milli-unit buckets), so a
  corpus carries no float and means the same run everywhere.

Implementation: `torogao-runtime`'s `corpus` module
(`CorpusDoc`), with the two R1 witness corpora committed in
that form under `crates/torogao-runtime/corpus/`. A future
`/2` is a deliberate, gated act, like every entry here.

## torogao-motion-clip/2 — the hand-authored motion clip

Status: **adopted 2026-11-27** (hand-animation programme Rung
H0; DESIGN.md sections 2–3, 7). This is the authoring format
of the D-1397 pipeline: a person (or a Seahawk-driven agent
session) poses a character and sets keys; the keys are the
content of a frozen, hashed clip the timeline compiler
evaluates. It supersedes no shipped format:
`torogao-motion-clip/1` (the runtime clip lineage) remains in
force for its own artefacts; `/2` is the hand-authoring
surface and carries what `/1` cannot — per-key tangents, key
types, pose provenance, shader modules, and an op log.

Owner of record: `torogao-format` (`src/motion_clip.rs`:
`validate_clip`, `freeze_document`; gate tool
`src/bin/motion-clip-check.rs`). Checks run in specification
order and stop at the first failure; invalid input is a typed
`TG-CLIP-*` refusal, never a repair.

Evaluation is owned by the same crate (`src/motion_clip_eval.rs`:
`parse_clip2`, `Channel::sample`; gate tool
`src/bin/motion-clip-eval.rs`), ported 2026-11-29 from the
trial viewer's reader (`torogao-trial-ui/src/clip2.rs`), whose
semantics it reproduces exactly: the segment's interpolation
mode is the segment-START key's `interp`; cubic segments are
Hermite over the keys' tangents (derivatives with respect to
frames; a missing or mis-sized tangent reads as zeros);
quaternion Hermite results are renormalized; linear
quaternion segments slerp; outside the keyed span the end
values hold. Refusals are typed `TG-CLIP-EVAL-*`. The viewer
keeps its own copy until a later adoption ruling.
Divergence closed by Owner ruling, 2026-11-30: the ported
reader required a `loop` object and refused the spec-valid
`loop: null` documents the validator accepts; the evaluator
now accepts `null` (or an absent `loop`) as a non-looping
clip — playback clamps into the clip range and holds at
its end (play-once, clamp-and-hold;
`Clip2::effective_frame`) — and refuses a non-object `loop`
or one naming no non-empty sub-range of the clip range.
The trial viewer's own copy still requires the object. The
evaluator's parse bounds are the `CLIP_EVAL_*` constants in
`limits.rs` and differ from the validator's on purpose — the
evaluator reads documents the strict validator may refuse.
Divergence closed by Owner ruling, 2026-11-30: the ported
reader accepted only joint and parameter targets and
refused the morph channels the Specification below
admits; the evaluator now accepts `morph` as the third
kind — a morph target's scalar `weight` evaluates through
the same interpolation as a parameter `value`, and the
two morph goldens (fac, pose) are pinned by sample digest
against the viewer reader carrying the same minimal
change. The trial viewer's own copy still refuses morph
documents.
Kind added by registry amendment, 2026-11-30 (Owner ruling,
Decision 23): the evaluator also accepts `part_set` as the
fourth kind — a part-set collection's `set`, keyed by set
NAME (a string value), step-only, sampled by key lookup on
the resolved frame (the last key at or before it; the end
holds), and emitted as a separate name map alongside the
numeric pose, never folded into it. The amendment does not
bump `/2`: the kind is additive, and readers that do not
know it refuse the whole document under the standing
unknown-kind behaviour. The rig-side consumer is
`torogao-rig`'s `Evaluator::set_part_set_selection`, which
applies a sampled selection through the collection's own
selector state — one application path, two drivers — and
refuses unknown collection or set names at bind. How a
part-set channel is carried in GLB is undecided; exporters
name the loss, never drop it silently or fold it into the
parameter block.

### Specification

A clip is one canonical JSON document. Its canonical form is
this crate's canonical JSON writer (`jsonfmt::to_d_json`) over
the document with the freeze block removed; the freeze hash
is the lowercase hex SHA-256 of those bytes. Fields:

- `format`: the string `torogao-motion-clip/2` (matched at
  one site, `motion_clip::MOTION_CLIP_FORMAT`).
- `name`: the clip's name (at most 128 bytes).
- `rig`: the target rig's identity — the lowercase hex
  SHA-256 of the hierarchy definition the clip was authored
  against. A clip names a hierarchy hash, never a character.
- `rate`: `{num, den}`, the declared frame rate as a rational
  of positive integers.
- `range`: `{start, end}`, integer frames, `0 <= start <=
  end`.
- `loop`: `null`, or `{start, end}` naming a non-empty
  sub-range of `range`.
- `channels`: 1–1024 channels. A channel's `target` is
  `{kind, name, property}`: a joint's `translation`,
  `rotation`, or `scale`; a morph target's `weight` (the
  `Fac_` channels ride here); a named scalar `parameter`'s
  `value`; or a part-set collection's `set` (the target name
  is the collection, the key value a set name). No two
  channels address the same target.
- Keys: 1–65536 per channel, at strictly increasing integer
  frames inside `range`. A float frame — even an integral
  one — is refused (`TG-CLIP-FLOAT-FRAME`): time is integer
  frames, and seconds are an export conversion. Each key
  carries a `value` (vec3 for translation/scale, quaternion
  `[x, y, z, w]` for rotation, a scalar for weight/value, a
  set-name string for a part-set `set`; all components
  finite; the zero quaternion refuses), an
  `interp` naming the segment it opens (`step`, `linear`,
  `cubic` — glTF's three modes; the final key opens no
  segment and its `interp` is `step`), and optionally a
  `key_type` (`keyframe`, `breakdown`, `moving_hold`,
  `extreme`), an `easing` provenance tag, and a `pose_ref`
  (`{pose, blend}` with `blend` in `0..=1`) citing the pose
  library entry the key was placed from — provenance only;
  the key always carries its full value.
- Tangents are explicit Hermite data, derivatives with
  respect to frames, in the value's own shape. A key's
  `out_tangent` is present exactly when its segment is
  `cubic`; a key's `in_tangent` is present exactly when the
  previous key's segment is `cubic`. Presence anywhere else
  is stray data and refuses.
- Tangent modes are edit-time only. A working document may
  carry a key's `tangent_mode` (`explicit`, `free`,
  `aligned`, `vector`, `auto`, `auto_clamped`); the freeze
  resolves every mode to explicit tangents, and a frozen
  document carrying any other mode than `explicit` refuses
  (`TG-CLIP-UNRESOLVED-TANGENT`). Easing presets likewise
  survive only as the `easing` provenance tag on a key whose
  tangents are explicit — never as a behaviour.
- `shaders`: 0–32 modules (DESIGN.md section 7). A module is
  `{name, hook, uniforms, source}`: `hook` is one of the
  closed stage hooks (`skinning_assist`, `morph_assist`,
  `post_skin_displacement`); `source` is WGSL text. The
  uniform contract is closed: `tick` (type `u32` — the only
  time a module may read; a wall-clock-shaped input name
  under any renaming refuses, `TG-CLIP-WALLCLOCK-UNIFORM`),
  `joint_matrices` (`mat4[]`; skinning-assist and
  post-skin-displacement hooks), `morph_weights` (`f32[]`;
  morph-assist and post-skin-displacement), and
  `param:<name>` (`f32`) for a scalar parameter the clip
  itself declares as a channel. Anything else refuses
  (`TG-CLIP-UNDECLARED-UNIFORM`), as does a `var<uniform>`
  declaration in the WGSL that the contract does not list
  (a contract name `param:X` is declared in WGSL as
  `param_X`). Since Rung H6 (2026-11-29) the validator also
  parses and validates each module's source with Naga
  (pinned 30.0.2, features `wgsl-in`/`spv-out`): WGSL that
  does not parse or does not validate refuses
  (`TG-CLIP-SHADER-NAGA`). Naga runs with every validation
  flag except `BINDINGS` and `STRUCT_LAYOUTS`: a module's
  uniforms are bound by name under this contract (the
  renderer assigns groups and bindings at composition), and
  host-shareable buffer layout is a property of the composed
  pipeline, not of a source fragment. Measured on the golden
  module, the full flag set refuses the contract's own
  shapes (an unbound `tick`; an `array<f32, 32>` uniform
  stride), while the semantic flags (expressions, blocks,
  control-flow uniformity, constants) accept them and the
  SPIR-V writer emits deterministically.
- `exposure` (optional): the exposure-table section
  (DESIGN.md section 5; module `motion_clip_exposure.rs`,
  landed 2026-12-01 by the OpenToonz Item 1 cross-check).
  1-16 named columns; each column is a sequence of cells
  `{asset, start, end}` over integer frames that must tile
  the clip range contiguously, in order, without overlap --
  the exposure table is a total function of frame. Since
  the wiring of 2026-12-01 the section is consumed, not
  merely carried: the validator censuses it after the
  shader modules and before the op log (the report carries
  `exposure_tracks` / `exposure_cells`), the freeze gates
  on it, and the evaluator resolves it (the parsed clip
  carries the tracks; `Clip2::exposure_selections` answers
  the per-track asset at a playhead under the loop and
  clamp-and-hold laws). Every refusal keeps its
  `TG-CLIP-EXPOSURE-*` code on both surfaces. A document
  without the section is the pre-wiring shape and validates
  and evaluates exactly as before.
- `events` (optional; **ADOPTED 2026-12-07 — proposed
  2026-12-04, Pure Onyx audit lane B5; adopted by Owner
  commission of the Character Capability Build-Out
  programme, tranche T2 / GAP-02 (Matt, 2026-12-07). The
  lane's semantics are exactly the proposed ones; adoption
  changes its status, not its meaning**): the event lane —
  timed named events on the clip timeline (module
  `motion_clip_events.rs`). 0–4096 events, each
  `{frame, name, payload?}`: `frame` an integer inside
  `range` (outside refuses `TG-CLIP-EVENT-RANGE`); `name`
  a free identifier under the stated discipline —
  identifier-shaped, 1 to 128 bytes (a malformed name
  refuses `TG-CLIP-EVENT-NAME`) (**WIDENED 2026-12-07,
  Owner ruling, decision walk item 13**: the vocabulary
  opened from the closed Pure Onyx fixture set to the
  corpus free-name roster of MOTION S-M3 — `PlaySFX`,
  `PlayActorFX`, `PlaySound`, `CombatCollisionDetection`,
  and their kin; an unknown name is data, carried and
  surfaced by the census (`free_event_names`), never
  refused for being unknown). The eight fixture names —
  `hit_detect_on`, `hit_detect_off`, `hitbox_preset_swap`,
  `interrupt_check`, `projectile_fire`,
  `invincibility_on`, `invincibility_off`, `flash` —
  remain the well-known subset; events in
  non-decreasing frame order (`TG-CLIP-EVENT-ORDER`);
  **the duplicate rule: the same name at the same frame
  refuses (`TG-CLIP-EVENT-DUPLICATE`); distinct names at
  the same frame are legal and fire in document order.**
  `payload` is a string of at most 128 bytes, required
  for `hitbox_preset_swap` (the hitbox preset's name),
  optional for `projectile_fire`, refused for the other
  well-known names, and optional for any free name (the
  act's argument) (`TG-CLIP-EVENT-PAYLOAD`). The lane is
  additive: a document without it validates, freezes, and
  evaluates exactly as before, and the freeze hash covers
  the lane as it covers every other section. The
  evaluator carries the lane on the parsed clip and
  resolves it by the standing loop / clamp-and-hold law
  (`Clip2::events_at`).
- `surface` (optional; **registry amendment, 2026-12-07,
  sim-to-freeze replay-geometry cure, Owner
  commission**): the surface residual layer — per-frame
  residual vectors over a chain of named surface points
  (module `motion_clip_surface.rs`). A joint-space freeze
  reproduces its channels exactly but reconstructs surface
  geometry through rigid rest-length segments; the
  simulation's within-segment deformation — measured on
  the sim-to-freeze trial fixtures at most 2.01 mm on the
  trial garment and at most 57.9 mm on the trial hair
  cards, in both fixtures equal to the segments'
  chord-length change to float precision — is what the
  layer carries. `points` holds 1–65536 points: the first
  is the anchor, `{name, vertex?, rest_position}` and no
  other geometry; every later point is a child, `{name,
  vertex?, joint, parent, rest_direction, rest_length}`,
  where `parent` names an earlier point
  (`TG-CLIP-SURFACE-PARENT`), `joint` names a joint the
  clip drives with a rotation channel
  (`TG-CLIP-SURFACE-JOINT`), and `vertex` is provenance
  (the source mesh vertex, where the producer knows it).
  Names are unique (`TG-CLIP-SURFACE-NAME`); the anchor
  law refuses `TG-CLIP-SURFACE-ANCHOR`, segment shapes
  `TG-CLIP-SURFACE-SEGMENT`, the anchor's rest position
  `TG-CLIP-SURFACE-POSITION`, and any malformed shape
  `TG-CLIP-SURFACE-SHAPE`. `frames` holds exactly one
  entry per integer frame of `range`, ascending and
  gapless (`TG-CLIP-SURFACE-FRAMES`), each carrying one
  three-component residual per point, every component
  finite and within the magnitude bound
  (`TG-CLIP-SURFACE-RESIDUAL`; the bounds are the
  `CLIP_SURFACE_*` constants in `limits.rs`). The
  reference reconstruction of a point at a frame is the
  anchor's `rest_position`, or, for a child,
  `FK(parent) + R_world(joint) * (rest_direction *
  rest_length)` — the parent entering through its
  *reconstructed* position, `R_world` the joint's world
  rotation under the clip's evaluated rotation channels
  composed along the rig hierarchy — and replay is
  additive: a point's position is its reconstruction
  plus its residual, computed from the frozen document
  alone. The layer is additive like the sections above:
  a document without it validates, freezes, and
  evaluates exactly as before, and the freeze hash
  covers it, so a tampered residual refuses
  `TG-CLIP-FREEZE-MISMATCH` at admission. The evaluator
  carries it on the parsed clip (`Clip2::surface`,
  resolved per frame by `SurfaceLayer::residuals_at`);
  the eval gate tool's OK line gains a `surface=`
  digest component and its dump writes the residuals at
  integer frames. The amendment does not bump `/2`. The
  layer is a chain of named points, not a skinning
  model: blended-weight surface reconstruction is a
  different artefact and is not claimed.
- Evaluator hitstop clock (**PROPOSAL, same lane as
  the `events` bullet above; the 2026-12-07 adoption
  covers the event lane only — hitstop remains a
  proposal**): the evaluator
  accepts an OPT-IN hitstop schedule
  (`HitstopSchedule` / `HitstopWindow` in
  `motion_clip_eval.rs`) — windows stated in session time
  as `{start, duration, speed}`, the (speed, duration)
  pair an attack record carries, validated at
  construction (finite, non-negative, sorted,
  non-overlapping; `TG-CLIP-EVAL-HITSTOP-*`). Session
  time maps to clip time by integrating the piecewise
  speed (1.0 outside windows), then the ordinary
  `effective_frame` law applies
  (`Clip2::effective_frame_with_hitstop`). With no
  schedule supplied, evaluation is bit-identical to the
  evaluator before the proposal.
- `op_log`: the append-only authoring record, 1–100000
  entries, `seq` counting from 0 by ones; each entry names
  its `actor` (`human`, `converter`, or `agent`), a
  `session`, and an `op`.
- `freeze` (frozen documents only): `{sha256, compiler,
  band}` — the hash defined above, the freezing tool's stamp,
  and the recorded evaluation band class the clip froze
  under. A document with a freeze block is validated under
  the frozen rules (resolution complete, hash reproduces);
  one without, under the working rules. Editing a frozen
  clip means thawing it (removing the block) and re-freezing
  as a new revision with a new hash. Since Rung H6 the
  freeze block of a clip carrying shaders also carries
  `shader_spirv`: one `{module, sha256}` record per shader
  module, in document order, where the hash is the SHA-256
  of the module's SPIR-V as emitted by the pinned Naga
  writer (the emitted words as a little-endian u32 stream).
  The field is additive — the freeze hash does not cover
  the freeze block, so no pre-H6 freeze hash changes, and a
  shader-less freeze is byte-identical to its pre-H6 form.
  A freeze without the field is a legacy freeze and
  validates as before; a present field must reproduce
  exactly from the sources, recomputed through Naga end to
  end, or validation refuses
  (`TG-CLIP-FREEZE-SPIRV-MISMATCH`). The SPIR-V hash is
  defined only across the pinned Naga version (30.0.2); a
  Naga upgrade is a registry event, never a silent drift.

  The freeze renormalises rotation key values to unit norm
  before hashing (format law, Owner ruling 2026-11-30): a
  frozen clip is normalised by construction, so the freeze
  never certifies a key the canonical parser refuses with
  TG-CLIP-QUATERNION-NORM. Tangents are derivatives, not
  rotations, and are never scaled. When the step changes any
  key it appends its own op-log entry naming the count and
  the worst deviation corrected.

A pose record (DESIGN.md section 4) is a `/2` document whose
range is a single frame; the golden set carries one. The
pose library operations over pose records (apply / blend /
flip, Rung H3) and the admitted-clips registry that gates
playback of frozen clips are specified in their own entries
below (`torogao-symmetry-table/1`,
`torogao-admitted-clips/1`).

Bounds live in `torogao-format`'s `limits.rs` (the `CLIP_*`
constants), as everywhere in this crate.

### The in-place conversion (crate surface, 2026-12-10)

Not a format change: a document transform the crate
performs on `/2` documents, re-authored from the In Placer
add-on under the run-2 walk's ADAPT ruling
(`src/motion_clip_inplace.rs`; gate tool
`src/bin/motion-clip-inplace.rs`). The transform removes
root motion per axis from the named root joint's
`translation` channel: the four operators of the original
(forward, lateral, upward, forward-and-lateral) in its two
axis conventions (armature-object space; root-bone local
space). It is specified by evaluated outcomes — each
removed component is constant at every instant (the keys'
components are set to the constant and their Hermite
tangents zeroed — exactly for a zero constant, and within
Hermite basis rounding of 1e-12 for the pin constant),
each preserved component evaluates
bit-identically to the input — and it records itself in
the op log before re-freezing through the standing freeze,
so the output is an ordinary frozen `/2` document. The
one adjustment from the original: its object-space upward
operator pinned the channel to the playhead frame's value;
the transform takes that frame as an explicit option
(default: the range start), there being no playhead in a
clip pipeline.

### Golden vectors

Executable form: `torogao-format` `tests/motion_clip_golden.rs`
over `tests/golden/motion-clip-2/` — for each golden, the
source document, the frozen document, and its canonical form
are all committed, and the suite reproduces the frozen
document byte for byte from the source, re-hashes the
canonical file independently, and checks canonicalisation is
a fixed point. The goldens' rig identity is a test constant.
Freeze hashes (compiler `torogao-format motion_clip h0
(2026-11-27)`, band `tier2-1e-6`):

- `minimal` (one joint channel, step keys):
  `816dc894f59f69d0419157a5b07e6ffc2b4c018054ece4df4dab062571a436eb`
- `loop-hold` (a looping clip; a cubic rotation channel with
  a moving hold):
  `9b12c965f9d14026540064e12a0cecbbd8316b6cea7b8ac9671643355e2fbbc8`
- `fac` (Fac_ morph channels, a scalar parameter, pose and
  easing provenance):
  `54ea6b4610f89d26f8aab67ef775b4a1e9c76e94a1cb2d8d5550bd4105d8b199`
- `shader` (a clip carrying one shader module):
  `c56665d1db41173391277ee0bbbe6e11d8c514bd83c8eec4b95607c4b3832272`
  (the committed frozen document carries the Rung H6
  `shader_spirv` list; the SPIR-V hash of its `hair_flutter`
  module is
  `d030b3aebc8f8f8d42b19cef61d0a13d998c8837951a9cae2dc2cb4e5225797f`)
- `pose` (a one-frame pose record):
  `a19d2cb4eace34e2c2867b2e6e10e82d0cbd1127c0f361e2403b12777f3adb25`
- `partset` (a joint channel and a part-set channel stepping
  face02 → face01 → face02; Decision 23, 2026-11-30):
  `8b78b59305578f23e26a3d9ac87e92c5e82af2f59bfaa626a0cd3a11604d4513`

Adopted golden (lane B5, 2026-12-04; proposed as a
proposal golden, adopted with the lane 2026-12-07):
`events` (one joint
channel plus the eight-name fixture event lane;
source / frozen / canonical forms committed beside the
goldens above, gated by `tests/motion_clip_events.rs`):
`a7c0bb4a327cdfcd81023db49aed567674241c6f73335d38461f6f47beb4c147`

Registry-amendment golden (2026-12-07, the surface
amendment above): `surface` (two joint rotation channels
plus the three-point residual layer over the trial
garment's marker chain; source / frozen / canonical
forms committed beside the goldens above, gated by
`tests/motion_clip_surface.rs`):
`a5265bb80756a70eabd7bf1cb7717d364a2165e473f7fce58a09a96cc34462c7`

The deliberately malformed set (same directory, `malformed/`)
refuses with its typed codes: a float frame
(`TG-CLIP-FLOAT-FRAME`), out-of-order frames, a stray
tangent, a missing cubic tangent, the zero quaternion, a
float rate, an undeclared uniform (contract side and WGSL
side), a wall-clock uniform, a float tick, an unresolved
automatic tangent in a frozen document, a freeze-hash
mismatch, (since Rung H6) a shader module whose WGSL only
Naga can refuse (`TG-CLIP-SHADER-NAGA`), and (since
Decision 23, 2026-11-30) a part-set key that blends
(`TG-CLIP-INTERP`), a numeric part-set value
(`TG-CLIP-VALUE-SHAPE`), a part-set channel on the wrong
property (`TG-CLIP-TARGET`), and a part-set tangent
(`TG-CLIP-TANGENT-STRAY`).

### Amendment 2026-12-07 — the optional `segments` annotation

Status: **adopted 2026-12-07** (Owner ruling, decision walk:
"can we unblock motion-clip/2 having an annotation field" —
yes; the ruling's non-semantic clause is a hard condition).
This amendment is a dated record appended to the entry; the
specification text above is unedited.

A document may carry a `segments` field: the authored
segmentation of the clip, as an array of `{start, end, desc}`
entries — integer frame spans with a free-form description
each (the TiMo timeline layer's segment descriptions, carried
at the source format so they survive compilation). The field
is **optional**: a document without it is exactly the document
the unamended specification describes.

- **Census.** When present, the field is validated as part of
  validation, before the freeze check (the freeze is gated on
  it, as the lumen copy's `exposure` census gates its freeze):
  the field must be an array (absent is the only alternative;
  `null` refuses), non-empty, at most 65 536 entries
  (`CLIP_SEGMENTS_MAX`); the spans must tile the clip range
  exactly — first span opens at the range start, each opens
  where the previous closed, the last closes at the range
  end, no span empty or inverted (a one-frame range carries
  exactly one span with `start == end == range start`) —
  refusing as `TG-CLIP-SEGMENT-TILING`; a float frame refuses
  as `TG-CLIP-FLOAT-FRAME`, as everywhere; each `desc` is a
  string of at most 1 024 bytes (`CLIP_SEGMENT_DESC_BYTES_MAX`,
  `TG-CLIP-SEGMENT-DESC`). Bounds live in `limits.rs`, as
  everywhere in this crate.
- **Non-semantic clause (hard condition of the ruling).** The
  annotation is never an evaluation input: no validation
  outcome, no `ClipReport` field, and no sampled value is
  derived from it. The report is the format layer's complete
  semantic account of a document, and it is identical with
  and without the annotation — gated with a planted control
  whose descriptions are crafted to look like an instruction,
  a key row, and an error code (`tests/segments_annotation.rs`).
- **Freeze treatment: the digest COVERS the annotation.** The
  canonical form strips only the `freeze` block, so the field
  rides the canonical bytes and the hash like every other
  field; editing a frozen clip's description refuses as
  `TG-CLIP-FREEZE-MISMATCH`. Reasoning: the freeze hash is the
  artefact's identity, and the annotation is authored content
  of the artefact — two artefacts differing only in their
  authored descriptions are different revisions and must not
  share a digest. The determinism contract (D-197) governs
  evaluation output, which the annotation cannot move (the
  non-semantic clause above, gated), so covering it costs
  determinism nothing.
- **Timeline carriage.** The `torogao-timeline/1` compiler
  writes the annotation exactly when a timeline's spans or
  descriptions carry something the generated decomposition
  could not regenerate (a free-authored `desc`, or a
  segmentation coarser than the key-frame union), and
  decomposition of an annotated clip returns the annotation's
  spans and descriptions verbatim. An annotation identical to
  the generated decomposition is redundant and is not carried
  — the canonical-form cleanliness the stray-tangent rule
  already enforces; the information survives (decomposition
  regenerates it exactly), the field does not.
- **Versioning: this is `torogao-motion-clip/2` with an
  optional field — a backward-compatible extension, not a
  `/3`.** The registry law above requires a new version name
  when a format's *meaning* changes. No existing field's
  meaning changes here, and compatibility runs both ways,
  mechanically: every document valid under the unamended
  specification remains valid with identical canonical bytes
  and an identical freeze digest (gated: the five goldens
  above reproduce byte for byte, hashes as listed, with the
  amendment in force); and an annotated document validates
  and re-hashes identically under the *unamended* validator,
  which never refused an unknown field and whose canonical
  form already covered any field a document carried. The
  reverse direction is not argued but run: at the amendment's
  landing, an annotated clip frozen by the amended code was
  validated by the pre-amendment build (branch parent
  `a38f8b0`) through the `motion-clip-check` gate tool — it
  validates, its freeze hash reproduces exactly, and the two
  builds' canonical bytes for it are byte-identical. No
  artefact is migrated; no frozen clip is re-frozen. Were a
  future change to alter the meaning of an existing field or
  invalidate a previously valid document, it would be a `/3`
  under the law, not an amendment.
- **Shared format — the lumen copy.** This registry entry is
  the specification of record for both implementations of
  `/2`: this crate and `lumen-engine`'s M1 extract on primo,
  whose module header names this registry as its spec.
  Compatibility with the lumen copy is verified by reading it
  (primo mirror, branch `pax/lumen-tool-rename-20261129` @
  `9d5035a`): its validator refuses no unknown field, its
  canonical rule is identical (strip `freeze` only), and its
  typed model and evaluator never read `segments` — so an
  annotated clip validates, re-hashes, and evaluates
  identically in lumen today. One divergence is named, not
  silent: lumen's validator does not yet run the segments
  census, so a malformed annotation torogao refuses would
  pass lumen's validation unnoticed (it still cannot affect
  lumen's evaluation). Adding the census to
  `lumen-engine/src/clip.rs` is the follow-on sync act; it is
  not done by the amendment's lane, whose worktree is the
  hatch torogao mirror. The mirror-image precedent stands in
  lumen's own header: its optional `exposure` section (Owner
  ruling 2026-12-01) is censused by lumen and carried
  untouched by torogao, exactly as `segments` is now censused
  by torogao and carried untouched by lumen.

### Amendment 2026-12-17 — zero rotation tangents; negative-time sidecars

Two rulings from the Modification App animation rung
(lane C, RECORD-C findings 3/5/9 and 4), landed on branch
`pax/modapp-codify-anim-20261217`:

**Zero rotation tangents validate.** The validator's
zero-quaternion refusal (`TG-CLIP-ZERO-QUATERNION`) now
binds key VALUES only. A tangent is a derivative with
respect to frames: evaluation renormalises the Hermite
result (the value), never a tangent, and the evaluator
reads a missing tangent as zeros — a zero tangent is that
same zero derivative, stated explicitly. Before this
amendment the validator refused documents the evaluator
evaluates exactly, and converters were forced to
downgrade cubic rotation segments with a zero endpoint
tangent to linear, measuring the deviation as a
format-forced loss (397 segments in the proving corpus;
median deviation 0.00059 rad, max 0.7847 rad). A zero
quaternion as a key VALUE still refuses: it has no
normal. Planted controls pin both halves (validator tests
in `src/motion_clip.rs`; the evaluator equivalence in
`src/motion_clip_eval.rs`). Converters working under
conversion law v2.2 keep the downgrade until the law is
re-proven against this amendment; the amendment changes
what the format accepts, not what any landed clip
contains.

**Negative key times and `frame_zero_source_time`.** The
format requires `range.start >= 0`, so a source animation
whose keys begin before time 0 (Godot pre-roll keys)
cannot carry its true negative frames. The
companion-sidecar convention of record: the producing
converter re-bases the whole clip by the shift that
brings its earliest key to frame 0 — values, relative
timing, and tangents unchanged — and records
`frame_zero_source_time` (the source time, in seconds, of
clip frame 0; negative) in the clip's sidecar and in any
index that maps the clip. The frozen document itself
carries no trace of the shift. A consumer aligning
several clips on one shared timeline MUST shift each clip
by its `frame_zero_source_time` (converted at the clip's
own rate); a clip with no sidecar entry aligns at 0. The
consumer-side duty is pinned in
[`CONSUMPTION-CONTRACT.md`](CONSUMPTION-CONTRACT.md).

### Successors

A future `torogao-motion-clip/3` is a deliberate, gated act,
like every entry here: new entry, new goldens, and a stated
migration for clips frozen under `/2`. The `/2` meaning
above never changes.

### Pose library operations (Rung H3, adopted 2026-12-11)

The pose library of DESIGN.md section 4 is implemented in
`src/pose_library.rs` over the documents this entry defines.
A pose record is a `/2` document whose range is a single
frame and whose every channel carries exactly one key, at
that frame (`validate_pose_record`; refusals are
`TG-POSE-*` and name the record). The operations:

- `apply_pose` writes the pose's values as keys at an
  integer frame of a working clip, each key citing the pose
  as its `pose_ref` provenance at blend 1.
- `blend_pose` writes keys interpolated between the clip's
  evaluated pose at the target frame (the evaluator of
  record, `src/motion_clip_eval.rs`) and the library pose at
  a stated rational factor `num / den`. The factor is an
  operation argument; only result keys are stored, so no
  float factor and no float time enters a stored artefact.
  Rotations blend by the evaluator's own short-arc slerp.
- `flip_pose` mirrors a pose record through a
  `torogao-symmetry-table/1` table (next entry): pair swap
  plus the table's sign law. A joint the table does not know
  refuses by name (`TG-POSE-FLIP-UNKNOWN-JOINT`) — a pose is
  never half-flipped.

All three refuse a frozen target
(`TG-POSE-FROZEN-CLIP`: editing a frozen clip means thawing
it and re-freezing as a new revision), append their
provenance to the op log, and re-validate their result
through this entry's validator before returning it.
Executable form: `tests/pose_library.rs`.

## torogao-cel-timeline/1 — the cel-timing timeline

Status: **adopted 2026-12-29** (Pencil2D grill build 2,
NSFW leg; hatch record
`grill-intake-20261229/BUILD2-TOROGAO-RECORD.md`). The
mechanisms are the cel-animation timing model adopted
clean-room from the Pencil2D grill record (mechanisms
M1/M2/M4 in hatch `grill-intake-20261229/pencil2d/GRILL.md`
§1.4–1.6, §2, §4): a keyframe is drawn once and held for
its exposure length; the camera is the one interpolated
object; a sound clip's truth is its duration in seconds.
No Pencil2D code, format, or easing table was read or
copied — the behaviour was re-implemented from the grill
record's written description, and the easings are the
standard curves, re-derived.

Why this is not a `torogao-motion-clip` version: the
clip format's keys are value curves whose `interp` is
step/linear/cubic-Hermite, its easing names survive only
as provenance tags — never as behaviour — and its
exposure section tiles the clip range densely (exactly
one asset per frame per column). The cel-timing model
needs the opposite shapes: a sparse key carrying an
exposure length with gaps legal, easing as behaviour on
a camera track, and sound clips stored in seconds. That
is a different format, so it is a new entry here, never
an in-place change to `/2`.

Owner of record: `torogao-format` (`src/cel_timeline.rs`:
`parse_document`, `validate_document`, `freeze_document`,
the `CelTimeline` operations, `render_frame` /
`render_bytes`; gate tools `src/bin/cel-timeline-check.rs`
and `src/bin/cel-timeline-eval.rs`). Checks run in
specification order and stop at the first failure; invalid
input is a typed `TG-CEL-*` refusal, never a repair.
Unrecognised fields are carried (and covered by the
freeze hash) but never interpreted; the vocabularies
that carry behaviour — track kinds and easing names —
are closed and refuse unknown values.

### Specification

A cel-timeline is one canonical JSON document. Its
canonical form is this crate's canonical JSON writer
(`jsonfmt::to_d_json`) over the document with the freeze
block removed; the freeze hash is the lowercase hex
SHA-256 of those bytes. A document carrying a `freeze`
block is held to the frozen rule: the block's `sha256`
must reproduce. Fields:

- `format`: the string `torogao-cel-timeline/1` (matched
  at one site, `cel_timeline::CEL_TIMELINE_FORMAT`).
- `name`: the document's name (at most 128 bytes).
- `fps`: the project frame rate, an integer in
  `1..=1000`. A float — even an integral one — refuses
  (`TG-CEL-FPS`).
- `range`: `{start, end}`, integer frames,
  `0 <= start <= end`, spanning at most 100,000 frames.
- `tracks`: at most 64 tracks, names unique across the
  document. A track is one of three kinds:
  - `hold` (M1): `keys` is a list of
    `{pos, len, payload}` in strictly increasing `pos`
    order, at most 65,536 keys. A key's span is the
    inclusive frame range `pos..=pos + len - 1`, held
    inside the document range; `len` is at least 1;
    `payload` is the exposed asset's id (at most 128
    bytes). Spans may overlap and may leave gaps.
    Coverage of a frame is the covering key with the
    greatest `pos`; a gap frame is covered by nothing.
  - `camera` (M2): `keys` is a non-empty list of
    `{pos, translate, rotate, scale, easing, path_ctrl?}`
    in strictly increasing `pos` order inside the range,
    at most 65,536 keys. `translate` and `path_ctrl` are
    two-component finite arrays; `rotate` is finite
    degrees; `scale` is finite and positive; `easing`
    names one of the closed set `linear`, `quad_in`,
    `quad_out`, `quad_in_out`, `cubic_in`, `cubic_out`,
    `cubic_in_out`, `sine_in`, `sine_out`, `sine_in_out`
    (the standard curves, re-derived; each maps 0 to 0
    and 1 to 1).
  - `sound` (M4): `clips` is a list of
    `{start_frame, duration_seconds}`, at most 4,096
    clips. `start_frame` is an integer frame inside the
    range; `duration_seconds` is finite and in
    `(0, 86400]`. A clip's span is derived, never
    stored: `round_half_up(duration_seconds * fps)`
    frames from `start_frame` (end-exclusive); a clip
    whose derived span is under one frame at the
    document fps refuses (`TG-CEL-SOUND`). A span may
    overhang the range end; coverage outside the range
    is simply never rendered.
- `freeze`: optional; `{sha256}` as above.

Time is integer frames everywhere; a float frame — even
an integral one — refuses (`TG-CEL-FLOAT-FRAME`).

### Evaluation

- Hold coverage is `key_covering` (above). Key-to-key
  navigation is `prev_key_pos` / `next_key_pos` (strictly
  before / after the frame).
- Camera evaluation (`camera_eval`): outside the keyed
  span the end values hold; a frame on a key takes that
  key's state. Inside a segment, raw progress runs
  through the segment-START key's easing; translation
  follows the quadratic Bezier through the segment's
  resolved control point at the eased progress — the
  left key's `path_ctrl` when set, else the centred
  default, the midpoint of the segment's endpoints —
  and rotation and scale are lerped at the eased
  progress.
- Sound coverage is `sound_covers`: a clip covers
  `start_frame <= frame < start_frame + span(fps)`.
- Compilation (`render_frame` / `render_bytes`)
  evaluates every track per frame over the range, in
  document order; the render is pure in the document,
  so two renders of one document are byte-identical.

### Operations

Operations mutate a validated document only through a
re-validated result: an operation that would leave the
document invalid refuses and mutates nothing
(`TG-CEL-OP`, or the validation code the result failed).

- `insert_exposure(track, frame, count)`: the key
  covering `frame` grows by `count`; every key after
  the frame shifts by `count`. A frame in a gap
  refuses — there is no key to grow.
- `extend_key(track, pos, count)` /
  `shrink_key(track, pos, count)`: the key at `pos`
  grows / shrinks by `count` and later keys shift with
  it. A shrink that would take a key under length 1
  refuses; it is never clamped.
- `insert_camera_key(track, frame)`: splits the
  segment containing `frame` by de Casteljau at the
  eased progress — the left key's control point becomes
  the left sub-segment's, the inserted key (carrying
  the evaluated state at the frame and the left key's
  easing) carries the right sub-segment's. For a linear
  segment the resolved path is reproduced exactly; for
  an eased segment the split preserves the curve
  geometry and the inserted key's state, and the
  sub-segments then re-apply the easing over their own
  spans. A frame on an existing key or outside every
  segment refuses.
- `delete_camera_key(track, pos)`: removes the key;
  between two segments, the surviving left key's
  control point becomes the midpoint of the two
  segments' resolved control points. Deleting a
  track's only key refuses.
- `set_fps(fps)`: changes the project fps. Nothing per
  clip is stored against an fps, so spans re-derive
  exactly and returning to an earlier fps reproduces
  its spans with no drift; a change under which a
  clip would span no frame refuses and the fps stands.
- `place_clip_at_seconds(track, at_seconds,
  duration_seconds)`: anchors a new clip at
  `round_half_up(at_seconds * fps)`. Placement is
  frame-anchored once placed: a later fps change
  re-derives the span but never moves the start frame.

### Golden gates

Executable form: the test module in
`src/cel_timeline.rs`. The acceptance tables are the
hand-computed tables the mechanism adoption was gated
on: the linear camera table over frames 0–4 with an
explicit control point (`[0,0]`, `[6.25,37.5]`,
`[25,50]`, `[56.25,37.5]`, `[100,0]`, hold after the
last key), the centred-default `quad_in` midpoint
(x = 25 at the middle frame of 0..10, rotate 22.5,
scale 1.25), the de Casteljau split (control points
`[0,50]` / `[50,50]`, inserted state `[25,50]` / 45 /
1.5, path reproduced at the old frames) and its merge
(midpoint `[25,50]`), the sound spans of a 1.5 s clip
at frame 10 (36 frames at 24 fps, 45 at 30, 18 at 12,
end-exclusive 46 / 55), the half-up rounding edge
(0.5 s at 25 fps spans 13), the fps round trip with no
drift, the mid-placement anchor (placed at frame 12
under 24 fps; at 30 fps the start stands and the span
re-derives 48 → 60), spec round-trip byte-identity,
and double-render byte-identity.

## torogao-symmetry-table/1 — the rig symmetry table

Status: **adopted 2026-12-11** (hand-animation programme
Rung H3 / animation-gap G-5). Owner of record:
`torogao-format` (`src/symmetry.rs`:
`parse_symmetry_table`).

A symmetry table is the versioned data pose flip (and, by
DESIGN.md section 6.3, retargeting) drives from. Fields:

- `format`: the string `torogao-symmetry-table/1`.
- `version`: a positive integer. The table's meaning is
  versioned with the rig it serves; a new sign law or pair
  set is a new version, never a silent edit.
- `table`: the table's name. `rig`: the rig identity it
  serves (lowercase hex SHA-256 of the hierarchy
  definition).
- `pairs`: the left/right joint pairs; `centre`: the joints
  on the mirror plane; `channel_pairs`: paired non-joint
  channel names (empty when the rig family's morph and
  parameter names are symmetric singles). A name appears at
  most once across pairs and centre.
- `mirror`: the sign law as data — the component indices
  negated per property (`translation_negate`,
  `rotation_quat_negate`, `scale_negate`). For the committed
  fleet table the law is the YZ-plane mirror (x the lateral
  axis): translation negates component 0; a rotation
  quaternion `[x, y, z, w]` negates components 1 and 2 —
  verified numerically against matrix conjugation M·R·M.
- `digest`: the table's identity — SHA-256 of the canonical
  D-JSON of `{centre, channel_pairs, pairs}`. An edit
  without regeneration refuses (`TG-SYM-DIGEST`).

The committed table is `data/fleet-panel-symmetry.json`
(table `fleet-panel`, version 1): the fleet-panel
hierarchy's 17 joints as 6 pairs + 5 centre joints.
Executable form: `tests/pose_library.rs`.

## torogao-admitted-clips/1 — the admitted-clips registry

Status: **adopted 2026-12-11** (animation-gap G-5). Owner
of record: `torogao-format` (`src/clip_registry.rs`:
`parse_registry`, `admit_for_playback`; gate tool
`motion-clip-check --admitted <registry> <file>...`;
playback surface `motion_clip_eval::parse_clip2_admitted`).

Freeze-hash admission is the production-library gate; this
format makes it tree machinery instead of lane-record
practice. The committed registry artefact is
`data/admitted-clips.json`. Fields:

- `format`: the string `torogao-admitted-clips/1`.
- `version`: a positive integer. Playback states the
  registry version it requires; a mismatch refuses by name
  (`TG-REGISTRY-VERSION-MISMATCH`).
- `registry`: the registry's name. `rig`: the rig identity
  every entry binds. `source`: the admission record the
  entries were seeded from.
- `clips`: the admitted entries `{name, sha256}` — the
  clip's document name and its freeze SHA-256, the
  admission identity — strictly sorted by name.
- `digest`: SHA-256 of the canonical D-JSON of the entries
  array (the ache-replicas drift-gate shape); an entry
  edited without regeneration refuses (`TG-REGISTRY-DIGEST`).
- `exclusions`: admitted sets the registry does NOT carry,
  each with its reason of record. Exclusions document; they
  never admit.

The playback gate (`admit_for_playback`) validates the
clip, then requires: the required registry version, a
freeze block, the registry's rig, an entry under the
clip's exact name, and that entry's hash. Every refusal
names the clip and the registry version
(`TG-REGISTRY-NOT-FROZEN`, `TG-REGISTRY-RIG-MISMATCH`,
`TG-REGISTRY-NOT-ADMITTED`, `TG-REGISTRY-HASH-MISMATCH`).
A clip not in the registry does not play.

Seed of record: version 1 (`fleet-minimum`) carries the 48
fleet-authored minimum clips (16 characters ×
`idle_breath` / `blink_look` / `mouth_patterns`) admitted
in the fleet build-out record (2026-12-01), each hash
reconciled against that record and the frozen documents.
Named exclusions: the MoonDeep Solenne and Wrenna sets
(admitted, but binding the MoonDeep hierarchy and expressly
not re-frozen against the fleet schema) and MoonDeep
Sable's set (her fleet set is in the registry). Executable
form: `tests/clip_registry.rs`.

Version 2 (the re-freeze, 2026-12-12, Owner ruling): a
registry still binds exactly one rig, so the re-freeze is
three artefacts of this format, all version 2:

- `data/admitted-clips.json` — `fleet-minimum`, the
  fleet-panel rig: version 1's 48 entries carried unchanged
  (name and hash identical) plus the 50 SAU fleet-panel
  bindings (`sau_*_panel`, frozen by the sau-retarget lane
  and proven by its numeric round-trip) = 98 entries,
  entries digest
  `cb3405d1033c4937d0ca25b544f3ab24d3fd12cb4ced07c04100827448ac5095`.
  Its exclusions now point the MoonDeep sets and the SAU
  full-rig set at their sibling registries.
- `data/admitted-clips-sau-mixamo.json` — `sau-mixamo`,
  registering the estate Mixamo hierarchy
  (`6f7a8ef0…`, 52 joints, defined by `sau-bone-map/1`):
  the 50 SAU full-rig clips, entries digest
  `9f92941f76c00a5ca57bade0254d9cfdc7099949c6ba71a73a5a5226240d8847`.
  Under version 1 these clips refused
  `TG-REGISTRY-RIG-MISMATCH` (no registry bound their rig);
  the registration is this artefact.
- `data/admitted-clips-moondeep.json` — `moondeep`, the
  MoonDeep hierarchy (`eac603dd…`): the 9 admitted minimum
  clips (Solenne, Wrenna, Sable × the 3-clip set,
  HAVE-verified in the fleet build-out record §1), entries
  digest
  `4fc785784c40279b77f350684ed1dc3c83c24dc1f5de6ed23ce7c18a7403b773`.
  The remaining tranche-1 MoonDeep clips were never part
  of the admitted minimum sets and are not carried.

Admission battery of record for the re-freeze: the gate
(`motion-clip-check --admitted`) over all 157 clips of the
v2 population — 157 ADMITTED, 0 REFUSED; cross-registry
controls refuse by name (rig mismatch across siblings, an
unlisted tranche-1 clip under `moondeep`).

## torogao-motion-state/1 — the deterministic state layer

The state layer over `torogao-motion-clip/2` (animation-gap
census layer 10, gap G-2, landed 2026-12-11 on branch
`pax/g2-state-layer-20261211`). Both reference games sequence
by code — named states, named motion sets, baked transition
clips — not by parameter graphs; this format is that
mechanism in the estate's format law. The implementation is
the `motion-scene-core` crate's `motion_state` module, over
this crate's clip stack (`src/clip_engine.rs`); the gate tool is
`src/bin/motion-state-check.rs` (validate / `--freeze` /
`--canonical` / `--trace <script>`).

- `format`: the string `torogao-motion-state/1` (matched at
  the one match site, `MOTION_STATE_FORMAT`).
- `name` (≤128 bytes), `rig` (hierarchy SHA-256, the clip
  rule), `rate` (rational `{num, den}` of positive
  integers). Every duration is an integer frame count at
  this rate; a float anywhere a frame count is expected
  refuses `TG-STATE-FLOAT-FRAME`, a negative one
  `TG-STATE-NEGATIVE-FRAME`. No float time, no wall clock,
  no RNG anywhere in the evaluator.
- `parameters`: named, typed — `float` (finite), `bool`,
  `trigger` (an edge: set by code, read during the frame it
  is set, consumed by the first transition that fires on
  it, auto-cleared at the frame boundary; a trigger carries
  no default and holds no value between frames).
- `clips`: the registry — `{name, sha256}` pairs naming
  motion-clip/2 documents by name + freeze hash. The
  player (`StatePlayer::load`) requires every registry clip
  supplied, frozen, and rig-matching, and refuses a hash
  mismatch by name (`TG-STATE-CLIP-HASH`); it never
  silently substitutes. A crossfade longer than its
  non-looping target state refuses at load
  (`TG-STATE-CROSSFADE-TOO-LONG`), as does a channel whose
  component count disagrees across clips
  (`TG-STATE-CHANNEL-SHAPE`).
- `motion_sets`: named clip libraries (`{name, clips}`) —
  the references' motion-set classes. A state names a set
  instead of a clip; code selects the member by name
  (`StatePlayer::select_clip`); the state's `default`
  member (first member when undeclared) plays until
  selected.
- `layers`: ordered; layer 0 is the base `override` layer,
  later layers are `override` or `additive` (componentwise
  addition of weight × sample) with a `weight` that is a
  non-negative constant or a float-parameter reference.
  Each layer carries named `states`
  (`{name, clip|motion_set, default?, loop}`) and
  `transitions` (`{from, to, crossfade_frames, when}`).
- `when` is exactly one condition: `{"bool": p, "is": b}`,
  `{"trigger": p}`, `{"float": p, "op": <|<=|==|>=|>|!=,
  "value": v}`, or `{"finished": true}` (the from-state is
  non-looping and has played its last frame).
- Evaluator semantics (integer-frame stepping, fixed
  order): per frame, scripted commands apply in script
  order; each layer in document order fires at most one
  transition — the first whose `from` is the current state
  and whose condition holds; every active state then
  samples at its playhead and advances exactly one frame.
  A crossfade of length N occupies frames `t ..= t+N-1`
  with incoming weight `(k+1)/N` at offset `k`; at frame
  `t+N` the source is gone. A zero-length crossfade is a
  hard cut. Only numeric clip channels are composed;
  part-set, exposure, and event lanes are carried by
  clips, not blended here.
- `freeze`: `{sha256, compiler, band}` exactly as
  motion-clip/2 — SHA-256 of the canonical document minus
  the freeze block (the same `canonical_bytes` /
  `freeze_hash` machinery). A state set's identity IS its
  freeze hash.
- The worked example of record is
  `tests/golden/motion-state-1/` (the Strobe-shaped
  `strobe-consent-flow`: idle → greet via trigger →
  idle via finished → session, over an additive face layer
  gated by a float weight parameter), with its trace
  script; the G-2 battery is `tests/motion_state_g2.rs`
  and the verdict sheet renders from
  `examples/motion_state_verdict.rs`.
- Whole-set override swap (AP-08b, branch
  `claude/torogao-scene-comp-20261213`):
  `StatePlayer::swap_set` re-binds a running player to a
  second state set without resetting the clock,
  parameters, current states, crossfades, playhead ages,
  or selections. The two sets must pass
  `check_swap_compatible`: same rig, rate, parameters,
  motion-set names and member counts, and layers
  (name, kind, weight, initial, states by name / looping /
  source kind, transitions identical). Only the clip
  assignment may differ; anything else refuses
  `TG-STATE-SWAP-TOPOLOGY`. A swap that would change the
  composed channel shape refuses `TG-STATE-SWAP-SHAPE`.
  Live clips remap by position: a single-clip state takes
  the incoming state's clip, and motion-set member i
  becomes member i of the same-named set. A refused swap
  leaves the player unchanged. `StatePlayer::layer_state`
  reads the state a layer is in or crossfading into.

## torogao-motion-scene/1 — scene composition over the state layer

Status: AP-08a / AP-08b follow-on, branch
`claude/torogao-scene-comp-20261213` (2026-12-13). A state set
is single-rig and single-player. A scene composes several of
them under one clock. The implementation is the
`motion-scene-core` crate's `motion_scene` module; the gate tool is
`src/bin/motion-scene-check.rs` (validate / `--freeze` /
`--canonical` / `--trace` / `--twin`).

- `format`: the string `torogao-motion-scene/1`
  (`MOTION_SCENE_FORMAT`, the one match site). Unknown keys
  refuse `TG-SCENE-UNKNOWN-KEY` at every object level.
- `name` (≤128 bytes), `rate` (rational; every state set
  must match it, or it refuses `TG-SCENE-RATE-MISMATCH`).
- `parameters`: the shared scene parameter space
  (`float` / `bool` / `trigger`, the state layer's kinds;
  ≤64).
- `characters` (1..=8, stepped in document order):
  `{name, state_sets: [{name, sha256}...], bind?:
  [{scene, param}...]}`. The first set is the starting set;
  the rest are whole-set overrides. All of a character's
  sets must swap in cleanly at load (the dry run is the real
  `swap_set`), so a swap never fails mid-run. A binding
  pushes a scene parameter into a same-typed character
  parameter every frame (`TG-SCENE-BIND-TYPE` on mismatch).
  Every reference to a set name must carry the supplied
  document's freeze hash (`TG-SCENE-SET-HASH`).
- `cues` (≤256): `{name, when, do: [action...]}`. `when` is
  one term or `{"all": [term...]}` (flat, 1..=8). Terms:
  `{"in_state": {character, layer, state}}` (cross-character),
  or scene `bool` / `trigger` / `float` terms. Actions (≤16):
  `trigger`, `set`, `select`, `swap`, each naming a
  character. A cue may not `set` a bound parameter
  (`TG-SCENE-BOUND-PARAM`). A cue `select` must hold in
  every state set the character can be on
  (`TG-SCENE-SELECT`).
- Evaluator, per scene frame, fixed order: (1) scripted
  commands; (2) bindings push; (3) every cue condition is
  evaluated before any cue acts, with `in_state` reading
  each layer as of the end of the previous frame. A cue
  fires on the rising edge (it holds now and did not at the
  previous evaluation; initially it did not), applying its
  actions in order, with cues in document order. (4) Each
  character steps once. (5) Scene triggers clear. A
  one-character scene with no cues reproduces the state
  layer's own trace exactly.
- `freeze`: the motion-clip/2 rule (`canonical_bytes` /
  `freeze_hash`).
- Script grammar: `frames <n>`; `at <f> set <param> <v>`;
  `at <f> trigger <param>`;
  `at <f> select <character> <layer> <state> <clip>`;
  `at <f> swap <character> <state-set>`.
- Worked example of record: `tests/golden/motion-scene-1/`.
  `strobe-duet` puts two characters on the Strobe consent
  flow. The partner follows the lead through three
  cross-character cues, and the lead swaps to the override
  set `strobe-consent-flow-alt` while `look >= 0.8`. It is
  frozen with a 168-frame golden trace. `strobe-solo` is
  the zero-drift equivalence fixture. The battery is
  `tests/motion_scene_ap08.rs`.
- Not in this format: a per-frame bake of scene output to
  frozen motion-clip/2. Clip freeze renormalises rotation
  keys, and crossfaded rotations are not unit length, so a
  bake needs its own stated tolerance and gate.

## torogao-paired-scene/1 — the paired-scene spec (two-body contact authoring)

Status: **adopted 2026-12-02** (animation quality-gap
programme, Lane GA, G-A items A1+A2). The motion-clip format
names exactly one rig and has no multi-rig notion; a paired
scene is the extension that authors *between* rigs. It names
two or more rig instances, embeds each instance's own
`torogao-motion-clip/2` clip, places each instance in scene
space, and carries a **contact sheet**: named contact pairs
between joints of two instances, each with an integer-frame
interval, a target separation band, and a stiffness class.

Owner of record: `torogao-format` (`src/paired_scene.rs`:
`validate_scene`, `freeze_scene_document`; gate tool
`src/bin/paired-scene-check.rs`). The contact census gate
(A2) is `tools/contact_census.py` in this repository's root
`tools/` tree: given a frozen scene and its rig artefacts, it
measures per frame each declared contact's separation against
its band and a global two-body interpenetration census over
sampled body-surface vertices, emitting a mechanical PASS/FAIL
per contact plus the census table. A scene reports GREEN only
when every contact is in band or carries an explicit waiver
(a named reason, stored as data and counted in the report)
and the penetration census is within tolerance.

### Specification

A paired scene is one canonical JSON document. Its canonical
form and freeze hash are the clip format's, unchanged: the
estate canonical JSON writer (`jsonfmt::to_d_json`) over the
document with the freeze block removed, SHA-256, lowercase
hex. Fields:

- `format`: the string `torogao-paired-scene/1` (matched at
  one site, `paired_scene::PAIRED_SCENE_FORMAT`).
- `name`: the scene's name (at most 128 bytes).
- `rate`: `{num, den}`, the declared frame rate as a rational
  of positive integers. Every embedded clip carries the same
  rate.
- `range`: `{start, end}`, integer frames, `0 <= start <=
  end`. Every embedded clip's range lies inside it.
- `instances`: 2–4 instances. An instance is `{id, rig,
  artefact_sha256, placement, clip}`: `id` a lowercase slug,
  unique; `rig` the rig identity its clip was authored
  against (lowercase hex SHA-256 — for the fleet's GLB rigs,
  the SHA-256 of the newline-joined skin joint names in skin
  order, the hierarchy definition the clip names); a mismatch
  between `rig` and the embedded clip's own `rig` field
  refuses (`TG-SCENE-RIG-MISMATCH`); `artefact_sha256` the
  SHA-256 of the rig artefact file the census measures
  against; `placement` the instance's root placement in scene
  space (glTF axes, metres): `{translation: [x, y, z],
  rotation: [x, y, z, w]}`; `clip` a complete embedded
  `torogao-motion-clip/2` document, validated by the clip
  pipeline itself. In a frozen scene every embedded clip is
  itself frozen.
- `contact_sheet`: 1–64 contacts. A contact is `{name, a, b,
  frames, band_m, stiffness, waiver}`: `name` unique; `a`/`b`
  endpoints `{instance, joint, radius_m}` naming an instance
  id, a joint of that instance's rig, and the surface radius
  around the joint origin (0–0.5 m) — measured separation is
  the joint-origin distance minus both radii, i.e. a
  surface-to-surface reading; `frames` an integer interval
  inside the scene range; `band_m` `{min, max}` with
  `0 <= min <= max <= 2`; `stiffness` one of `locked`,
  `resting`, `sliding` — a `locked` contact's band max may
  not exceed 0.10 m (locked means the surfaces hold, and the
  band is the hold's tolerance); `waiver` is `null` or
  `{reason}` with a named reason of at most 256 bytes.
  Waivers are data: the validator counts them, the census
  prints them, and no other mechanism turns a red contact
  green.
- `props` (optional): the **prop-instance variant** (Lane
  GD2, 2026-12-02) — rig-less prop instances that ride the
  paired-scene freeze alongside the characters. At most 32
  props (`SCENE_PROPS_MAX`). A prop is exactly `{id,
  placement, channels}`: `id` a lowercase slug, unique across
  **both** the rig instances and the props
  (`TG-SCENE-PROP-ID`); `placement` the same shape and law
  as an instance placement (`TG-SCENE-PROP-PLACEMENT`);
  `channels` an array (possibly empty, at most 64) of
  `{name, unit, keys}` — `name` at most 128 bytes and unique
  on the prop, `unit` at most 32 bytes
  (`TG-SCENE-PROP-CHANNEL`), and `keys` 1–4096
  `[frame, value]` pairs whose frames are integers,
  strictly increasing, and inside the scene range, and
  whose values are finite numbers (`TG-SCENE-PROP-KEYS`).
  A prop has no rig, no artefact and no clip: carrying a
  `rig`, `artefact_sha256` or `clip` field refuses
  (`TG-SCENE-PROP-FORBIDDEN`). Channel evaluation is the
  module's one sampler (`sample_prop_channel`): linear
  interpolation between keys, exact at the keys, clamped to
  the end values outside the key span — consumers do not
  invent their own evaluation. Props have no clips to
  freeze; at scene freeze their placement rotations are
  renormalised exactly as instance rotations are, and the
  props are inside the scene freeze hash by construction
  (the hash covers the whole document minus the freeze
  block). The validator's report carries the prop ids in
  document order. **Contact limit, stated honestly:**
  contact endpoints resolve against rig instance ids only —
  a contact naming a prop refuses
  (`TG-SCENE-CONTACT-ENDPOINT`). Character↔prop contact is
  not part of this variant; there is no prop contact census.
- `pins` (optional): the **declarative pin surface** (Lane
  F1, 2026-12-06) — named pin constraints authored as data
  in the freeze path, adapting the corpus's pin/restraint IK
  shape (contact = a pinned anchor; the IK solve serves the
  pin). At most 64 pins (`SCENE_PINS_MAX`). A pin is `{name,
  reaching, host, bind_frame, bind_offset_m}`: `name` unique;
  `reaching` is `{instance, chain, endpoint}` — the reaching
  rig's instance id, its IK bone chain (1–16 bone names,
  root-first, as authored), and the measured endpoint joint;
  `host` is `{instance, bone}` on the OTHER rig — a pin
  whose host instance is its reaching instance refuses
  (`TG-SCENE-PIN-HOST`); `bind_frame` an integer frame inside
  the scene range; `bind_offset_m` a finite 3-vector of
  magnitude at most 2 m: the anchor's offset from the host
  bone head's world position at bind, in scene space. Per
  frame the anchor rides the host bone (head position plus
  the bind offset rotated by the host bone's world-rotation
  delta from bind); drift is the world distance from the
  reaching endpoint to the anchor. The validator checks the
  declaration's shape (`TG-SCENE-PIN-*`); measurement lives
  in `torogao-format`'s `pin_gate` module, run by
  `paired-scene-check --pin-gate <scene> <instance>=<glb>...`,
  which verifies each artefact against its declared
  `artefact_sha256` and measures from the artefacts alone:
  a pin naming a bone the rig does not carry refuses by name
  (`TG-SCENE-PIN-BONE`); on a working document the gate is
  the author-time surface — bind error (the drift at
  `bind_frame`) over the 1.0 mm tolerance refuses by name
  (`TG-SCENE-PIN-BIND`, `pin_gate::PIN_BIND_TOLERANCE_MM`);
  on a frozen document it is the admission gate — maximum
  per-frame drift over the 2.0 mm ceiling refuses by name
  (`TG-SCENE-PIN-DRIFT`, `pin_gate::PIN_DRIFT_MAX_MM`).
  Pins are inside the freeze hash by construction, like
  props: a tampered pin, or a tampered key under one,
  refuses at freeze validation before the gate measures.
  The authoring/conversion half of the surface is the
  native `pin-convert` bin of this crate
  (`crates/torogao-format/src/bin/pin-convert.rs`): it
  consumes the two rig artefacts and builds the pin
  analytically (anchor fixed to the host bone at the
  authored point, closed-form two-bone IK on the declared
  chain under the legacy solver's pole convention, host
  sway by the fitted F-Curve Bézier model), and emits the
  working document above with the pin embedded and its
  bind offset measured in scene space. Run it as
  `pin-convert <mode> <a.glb> <b.glb> <out.json>`, where
  `mode` is `main` or `control` (the planted control: the
  IK muted, which the bind gate must refuse). It replaces
  the Blender script `tools/pin_convert.py` (removed in
  the class-5 Python walk, 2026-12-28), which was
  byte-identical to the converter of record for Lane F1
  (sha256
  `2c93897c88c336ca6276aefb68e151128ff2e2ebba3d2de3a5eea4c05221b622`),
  whose runs produced the gated scenes the pin gate's
  numbers stand on; the native converter's parity against
  those runs is recorded in the class-5 remainder account
  (bind offset and control refusal identical, bind error
  0.0 mm against the original's 0.0168 mm solver residue).
- `op_log`: the clip format's shape — append-only, `seq`
  counting from 0 by ones, each entry `{seq, actor, session,
  op}` with `actor` one of `human`, `converter`, `agent`.
- `freeze` (frozen documents only): `{sha256, compiler,
  band}`, as the clip format's. The scene freeze freezes
  every embedded clip first, through the clip pipeline, and
  renormalises each placement rotation to unit norm, before
  hashing — so a frozen scene contains only frozen clips, and
  the same compiler stamp and band class name both acts.

Bounds live in `torogao-format`'s `limits.rs` (the `SCENE_*`
constants). Dual-usability: the contact sheet is plain
readable JSON in the document — an animator edits it by hand
in a text editor or the Blender bench, and re-freezes with
`paired-scene-check --freeze`; the code surface authors and
validates the same document programmatically. There is one
document, not two surfaces over two documents.

## torogao-facecurves/1 — per-frame facial blendshape curves

Status: **adopted 2026-11-29**. The format itself predates
this entry: the HV proof scene's face tracks (Prima, Lux)
and the lip-sync bridge's output are `/1` documents, read
at runtime by the permissive reader in `torogao-trial-ui`
(`src/face.rs` — JSON shape, non-zero fps, count bounds).
What lands with this entry is the strict gate the
FORMAT-PASS findings named, and the format's freeze scheme,
which it previously lacked entirely: first as the Python
gate tooling of record (small-instruments-20261129
build1-facecurves, gates 22/22, controls 12/12), then —
same day, under the tree's Rust-pure ruling — as this
in-tree port, whose verdicts the golden suite proves
identical on the same corpus. The Python tooling remains
the interim record; this port is the shipped form.

Owner of record: `torogao-format` (`src/facecurves.rs`:
`validate_facecurves`, `validate_document`,
`freeze_document`; gate tool `src/bin/facecurves-check.rs`,
at CLI parity with `motion-clip-check`). Checks run in
specification order and stop at the first failure; invalid
input is a typed `TG-FACE-*` refusal, never a repair.

### Specification

A facecurves document is one JSON document:

- `format`: the exact token `torogao-facecurves/1`
  (`TG-FACE-FORMAT`).
- `fps`: an integer frame rate — zero refuses
  (`TG-FACE-FPS-ZERO`), negative refuses
  (`TG-FACE-FPS-NEGATIVE`), a non-integer (including a
  float with an integral value) refuses
  (`TG-FACE-WRONG-TYPE`).
- `frame_count`: an integer in `1..=1_000_000`
  (`TG-FACE-FRAME-COUNT` outside it).
- `provenance` (optional): an object whose values are all
  strings (`TG-FACE-WRONG-TYPE` otherwise — an
  integer-provenance document is refused, never coerced;
  a JSON null is absence).
- `channels`: a non-empty array of at most 1024 channels
  (`TG-FACE-TOO-MANY-CHANNELS`). Each channel is an object
  with a `name` (non-empty, at most 128 bytes, unique —
  `TG-FACE-CHANNEL-NAME`, `TG-FACE-DUPLICATE-CHANNEL`), a
  `kind` of exactly `blendshape` (`TG-FACE-CHANNEL-KIND`),
  and `values`: exactly `frame_count` entries
  (`TG-FACE-LENGTH-MISMATCH`), each a finite JSON number
  in `[0, 1]` — booleans refuse (`TG-FACE-WRONG-TYPE`),
  non-finite values refuse (`TG-FACE-NONFINITE`), values
  outside the range refuse (`TG-FACE-VALUE-RANGE`).
- The document is at most 64 MiB (`TG-FACE-TOO-LARGE`);
  text that is not JSON refuses (`TG-FACE-NOT-JSON`), and
  a bare `NaN`/`Infinity` literal refuses at load as
  `TG-FACE-NONFINITE`, not as a syntax error.

The reader's evaluation semantics are per-frame direct
values with the index clamped; equivalence between two
forms of a document is therefore exact equality of every
channel value at every frame.

### The freeze

The canonical form is this crate's canonical JSON writer
(`jsonfmt::to_d_json`) over the document with the freeze
block removed; the freeze hash is the lowercase hex
SHA-256 of those bytes. A frozen document carries
`freeze`: `{sha256, compiler, band}` — the hash, the
freezing tool's stamp, and the recorded evaluation band
class. Validation of a frozen document recomputes the
hash (`TG-FACE-FREEZE-MISMATCH`); a malformed recorded
hash refuses first (`TG-FACE-FREEZE-FORMAT`). Freezing an
already-frozen document refuses (`TG-FACE-ALREADY-FROZEN`)
— edit a thawed copy and re-freeze. A document may also
be frozen by hash record alone, without an in-document
block, where an external record carries the canonical
hash and the twin-run discipline (the lip-sync track
below is frozen in that form).

### Golden vectors

Goldens live in `tests/golden/facecurves-1/`, gated by
`tests/facecurves_golden.rs`:

- The HV face tracks (working documents, no freeze
  block): Prima (`468e51547d11ac36919bbe51dcf6f21927f1c4e17d81d89373443a2ce09eb509`
  when frozen with compiler `facecurves-check 1
  (2026-11-29)`, band `exact-f32-values`) and Lux
  (`d2aa5d0183595022a34f584c9ef0de474838a733bc57bc7c90b47c23cd7037be`).
  36 channels, 64,800 values each; the committed frozen
  forms are the Python tooling's output, and this port's
  frozen forms are byte-identical to them.
- The Wrenna lip-sync track (`wrenna-line1.facecurves.json`,
  13 channels, 4,186 values, frozen by hash record):
  canonical-form hash
  `5cc083954ebd60837ca71f09611c6fdf60b6c34609875b0b673af4f5f3a9795c`.
  Its superseded integer-provenance form is retained in
  the golden set as a refusal case (`TG-FACE-WRONG-TYPE`).

The deliberately malformed set is generated from the
Prima golden by the test suite, mirroring the Python
gate run: a wrong format token, a zero fps, a float fps,
a frame-count mismatch, a truncated channel, weights
above 1 and below 0, a `NaN` literal, a duplicate channel
name, a non-blendshape kind, a boolean value, and a
freeze-hash mismatch — twelve controls, each refused
with its typed code.

### Successors

A future `torogao-facecurves/2` is a deliberate, gated
act, like every entry here: new entry, new goldens, and a
stated migration for tracks frozen under `/1`. The `/1`
meaning above never changes.

## ache-replicas/1 — the ache toy-replica registry

Status: **LANDED** 2026-11-30 (Owner ruling, decision
walk Decision 5; fork F-4 of the ache toy-replica
programme, adopted 2026-11-30).

Owner of record: `torogao-format` (`src/replicas.rs`;
committed artefact `data/ache-replicas/1.json`; checker
`replicas-check`).

### Specification

- Keying: the ache toy name, exactly as ache's
  `TOYS.md`/README spell it. One entry per replica;
  a toy published in several sizes carries one entry
  per size, distinguished by `variant` (Hush 2 carries
  four). The landed census is 40 entries over 37 toy
  names.
- Each entry binds the replica to ache's
  reported-function contract: the channels ache can
  drive (ache action, replica channel, ache's range),
  the features refused a channel by name, the fleet
  gate verdict, and the provenance — the per-toy spec
  SHA-256, the GLB SHA-256, the cast rig pin the desk
  checks ran against, and the ache commit the contract
  was read from.
- Source of truth: the per-toy `spec.json`/`gates.json`
  files in the replica programme's workspace tree of
  record (`ache-toy-replicas-20261130`). This artefact
  is generated from them (the tree's
  `registry/refresh_registry.py` route); it is never
  hand-edited.
- Drift gate: the document's `digest` field is the
  SHA-256 of the entries payload serialized in this
  crate's canonical D-JSON byte form
  (`torogao_format::jsonfmt`). `validate_registry`
  recomputes it and names any mismatch, stating both
  digests so a deliberate regeneration can re-stamp
  from the failure output. Unknown fields are refused
  at parse, so content cannot be smuggled past the
  digest.
- GLB policy: the binaries are not carried in this
  repository. An entry pins its GLB by SHA-256 and
  names its path in the source tree; the hash is the
  reference, so any byte change is a different
  replica.
- Recorded notes ride verbatim: the Kraken entry
  carries the ache-vs-physical discrepancy note from
  its spec (ache lists a Vibrate function; the
  physical product is a manual egg with no
  electronics). It is preserved, not resolved —
  resolution is an Owner act.

### Golden vectors

The committed artefact itself, pinned by
`tests/replicas_registry.rs`: census (40 entries, 37
names, all gate verdicts PASS), the Kraken note
byte-for-byte, and three planted-edit controls — an
entry edit, a digest edit, and a verdict edit each
trip the gate by name.

### Successors

A future `ache-replicas/2` is a deliberate, gated
act, like every entry here: new entry, new artefact,
and a stated migration for registries consumed under
`/1`. The `/1` meaning above never changes.

## torogao-trs-cache/1 — the skeletal TRS cache texture

The delivery bake of a frozen `torogao-motion-clip/2`
document in the VAT family — a **skeletal TRS cache
texture**, not a per-vertex VAT. One RGBA `uint16` texel
per joint per frame carries the joint's local rotation
quaternion; one row carries the root translation; the
clip's scalar parameter channels are packed four per
texel row. Skinning is deferred to the consumer (the
trial viewer's sampler, `torogao-trial-ui::vat`, is the
consumer of record). The format exists under the H6 law:
clip hash in the bake manifest, quantization recorded as
the loss, re-bake on edit.

### Specification

- Artefacts: `<clip-name>.vat.bin` (raw texels) plus
  `<clip-name>.manifest.json` (the bake manifest). The
  baker is `torogao-format::vat` (CLI: `vat-bake`).
- Layout: row-major texels, `x = frame`, `y = texel
  row`, 8 bytes per texel (RGBA, `uint16` little-endian
  per channel). Rows `0..J-1`: rotation joints, sorted
  by name. Row `J`: the root translation (the clip's
  one joint translation channel; its alpha channel is
  65535, unused). Rows `J+1..`: parameter channels,
  sorted, packed four per row; unused pack slots are 0.
- Sampling semantics at bake time are the evaluator of
  record for the fixture clip's own bake,
  `bake_compute3.sample_keys`: quaternions nlerp with
  sign alignment, vectors/scalars lerp, holds outside
  the keyed range, an exact key hit returns the stored
  value unnormalized. (This differs deliberately from
  `motion_clip_eval`'s slerp/Hermite semantics; the
  cache is a bake of the clip under the evaluator its
  own record used.)
- Quantization (the recorded loss, carried in the
  manifest): rotation components as signed int16 at
  scale 32767, stored offset +32768 (round-half-even,
  clamped); translation per-axis min/max bounds over
  the clip, `uint16` linear, a zero-range axis encodes
  0; parameters per-channel min/max bounds, `uint16`
  linear, a zero-range channel encodes 0. Decode:
  rotation `/32767` then renormalize; bounded channels
  linear between their recorded bounds.
- The manifest records: the clip's file SHA-256 and
  format, the freeze hash from the clip's record of
  origin (when supplied), the rig hierarchy hash, rate,
  frame range and count, the sorted joint and parameter
  lists, all quantization bounds, and the texture's byte
  count and SHA-256. A consumer admits a bake only with
  its own manifest: texture hash or size mismatch is a
  refusal at load, and a clip whose hash differs from
  the manifest's is refused by name
  (`MANIFEST_CLIP_HASH: REFUSE ...`).
- Channel classes with no row in the layout (morph
  targets, joint scale, a second translation) are
  refused by name at bake time, never silently dropped.

### Golden vectors

The Wrenna dance fixture (`wrenna-dance-armc`, clip file
SHA-256 `369ffdb5…`): the Rust baker reproduces the VAT
trial's kept Python bake byte for byte — texture 844,992
bytes, SHA-256 `c73adba9…`, over 648 frames × 163 texels
(158 rotation joints + translation + 15 parameters in 4
pack rows). Playback through the trial viewer's sampler
reconstructs FK to a max error of 8.75e-05 m over all
158 joints × 648 frames, inside the 1 mm tolerance.
Lane record:
`~/workspace/character-method-census-20261206/followons/F5.md`.

### Successors

A future `torogao-trs-cache/2` is a deliberate, gated
act, like every entry here. The `/1` meaning above
never changes. A PNG16 encoding of the same texels
existed in the trial bake as an alternate form; it is
not part of `/1` (no consumer needs it yet).
## torogao-segment-manifest/1 — the segment chain above the clip

Status: **adopted 2026-12-07** (Character Capability
Build-Out T2, GAP-03; standards study MOTION S-M1/S-M2).

Staged scenes are code-played segment chains, and clip
duration is not a length channel — so the chain lives in
this companion document, NOT in a clip channel. Owner of
record: `torogao-format` (`src/clip_companions.rs`:
`validate_segment_manifest`, `check_manifest_against_clip`).

A manifest is one canonical JSON document:

- `format`: the string `torogao-segment-manifest/1`.
- `name`: the manifest's name. `clip`: the name of the clip
  the manifest sequences.
- `entry` (optional): the segment playback starts from;
  defaults to the first segment. A name the manifest does
  not declare refuses (`TG-SEGMAN-ENTRY`).
- `segments`: 1–256 segments; **array order is chain
  order**. Each segment is `{name, clip, loop_mode,
  state_carrier?, sync_events?, jump_to?}`: a name unique
  in the manifest (a duplicate refuses,
  `TG-SEGMAN-DUP-SEGMENT`); the clip that segment plays;
  `loop_mode` from the closed vocabulary `once`, `loop`,
  `ping_pong` — looping is a playback property declared
  here, never a clip flag (anything else refuses,
  `TG-SEGMAN-LOOP-MODE`); `state_carrier`, when true,
  declares the segment a state carrier (the 0.0 s
  state-animation semantics: it declares a state and plays
  no time, so its `loop_mode` must be `once` —
  `TG-SEGMAN-STATE-CARRIER`); `sync_events`, the clip event
  names the segment synchronises on; and `jump_to`, the
  name of another segment of the same manifest — an
  unknown target is refused by name
  (`TG-SEGMAN-JUMP-TARGET`). The cross-document check
  (`check_manifest_against_clip`) additionally refuses a
  `sync_events` name the clip's event track does not
  declare, by name (`TG-SEGMAN-SYNC-EVENT`).

## torogao-pin-declaration/1 — the contact pin record

Status: **adopted 2026-12-07** (T2, GAP-04; MOTION S-M4).

Contact is declared pins/anchors solved at authoring time
and frozen; the clip carries FK only, and this companion
record is the declaration's standard home (freeze-path
surface, not a clip channel). It complements the F1 pin
surface in `torogao-paired-scene/1` and the `pin_gate`
measurement gate over frozen artefacts: those measure and
gate a scene; this record is the per-clip declaration the
measurements cite. Owner of record: `torogao-format`
(`src/clip_companions.rs`: `validate_pin_declaration`).

- `format`: the string `torogao-pin-declaration/1`.
- `name`: the record's name. `drift_gate_mm`: the record's
  declared post-freeze drift gate, a positive number of
  millimetres.
- `anchors`: 1–256 anchors, each `{name, chain, host_bone,
  bind_error_mm, drift_mm, waiver?}` — the pin's name
  (unique in the record), the IK chain it constrains, the
  host bone it binds to, the bind error measured at author
  time, and the drift re-measured after freeze, all in
  millimetres, none negative. An anchor whose drift
  exceeds the declared gate refuses by name
  (`TG-PIN-DRIFT-GATE`) unless it carries a `waiver` — a
  non-empty string naming the waiver's authority and
  grounds. An over-gate drift is a signed decision, never
  a silent pass.

## torogao-secondary-motion/1 — the secondary-motion sidecar

Status: **adopted 2026-12-07** (T2, GAP-05; MOTION S-M5,
CLOTHING S3).

Secondary motion is a component layer, never clip data;
this sidecar is its declaration, in the corpus census
shape. Owner of record: `torogao-format`
(`src/clip_companions.rs`: `validate_secondary_sidecar`).

- `format`: the string `torogao-secondary-motion/1`.
- `name`: the sidecar's name. `solver`: the solver class
  the census describes (a vendor/component class name —
  the corpus carries no game-authored solvers, and this
  field records which monoculture member is declared).
- `sim_claimed`: whether the sidecar claims simulation.
  A claim with zero components or zero colliders refuses
  by name (`TG-SECONDARY-EMPTY-SIM`): the claim and the
  census may not contradict each other.
- `components`: the spring/cloth/chain census. Each is
  `{name, kind, root_bone, bone_chain, attribute_classes,
  connection_distances_mm}` — `kind` from the closed
  vocabulary `spring`, `cloth`, `chain`; `bone_chain` the
  chain's bones in order; `attribute_classes` drawn from
  the closed per-vertex vocabulary `fixed`, `move`;
  `connection_distances_mm` the distances joining
  consecutive bones — exactly `len(bone_chain) - 1` of
  them, each finite and non-negative (a mismatch refuses,
  `TG-SECONDARY-CONNECTION-COUNT`).
- `colliders`: each `{name, shape, bone, radius_mm}` —
  `shape` from the closed vocabulary `sphere`, `capsule`;
  `radius_mm` positive.

## torogao-facestate-lipsync-binding/1 — the per-line lip-sync index

Status: **adopted 2026-12-07** (T2, GAP-06; FACE-REACTION
STD-F3). Binding spec + validator only — the in-engine
player is a separate lane's work and no player code lives
in this crate's binding surface.

Lip-sync ships as baked per-line data consumed by a dumb
player; `facestate-lipsync/1` is the estate's per-line
asset format, and this binding is the asset-class index
that ties lines to clips: one row per line, keyed by line
id, with the sync point named as a clip event (GAP-02).
Owner of record: `torogao-format` (`src/clip_companions.rs`:
`validate_lipsync_binding`, `resolve_lipsync_lines`).

- `format`: the string `torogao-facestate-lipsync-binding/1`.
- `name`: the binding's name.
- `lines`: 1–4096 rows, each `{line_id, asset_class,
  asset_id, asset_sha256?, sync_event}` — `line_id` unique
  in the binding (a duplicate refuses,
  `TG-LIPSYNC-DUP-LINE`); `asset_class` from the closed
  vocabulary of the three shipped shapes corpus-wide —
  `baked_per_line`, `runtime_viseme`, `discrete_picture_id`
  (anything else refuses, `TG-LIPSYNC-ASSET-CLASS`);
  `asset_id` naming the line's asset; `asset_sha256`, when
  present, the asset's lowercase hex SHA-256; and
  `sync_event`, the name of the clip event at which the
  line's playback syncs. Resolution
  (`resolve_lipsync_lines`) validates the binding and the
  clip and refuses, by line id and event name, any line
  whose sync event the clip's track does not declare
  (`TG-LIPSYNC-SYNC-EVENT`), returning the index as
  `(line_id, sync_event)` pairs in document order.

## torogao-cubism-keyform-grid/1 — the Cubism keyform-grid assignment

Status: **adopted 2026-12-07** (Character Capability
Build-Out T8, GAP-12; standards study §4 facestate
non-mappings; F3 hand-off packet gap list).

Cubism keyform grids are not facestate data, so they get
their own companion — never a forced facestate mapping.
A facestate document at this validator refuses by its own
stamp (`TG-KEYGRID-FORMAT`), and this document at the
facestate parser refuses in return. Owner of record:
`torogao-format` (`src/cubism_keyforms.rs`:
`validate_keyform_grid`, `validate_keyform_grid_document`).

One canonical JSON document, parameter-side:

- `format`: the string `torogao-cubism-keyform-grid/1`.
- `name`: the document's name.
- `parameters`: 1–512 rows `{id, min, max, default}` — the
  model's declared parameter set, in canonical id order
  (out-of-order refuses, `TG-KEYGRID-PARAMETER-ORDER`; a
  duplicate refuses, `TG-KEYGRID-DUP-PARAMETER`); `min <
  max` and the default inside the range, or the row refuses
  (`TG-KEYGRID-PARAMETER-RANGE` / `-DEFAULT`). A parameter
  with no grid is unbound — a census fact, not a defect.
- `grids`: 1–1024 grids in canonical order (by parameter
  id, combined grids by their `+`-joined pair). A **1D
  grid** is `{parameter, dimensions: 1, keys,
  keyform_count, binding_index}`: one bound parameter's
  authored key axis (2–64 keys, strictly increasing, every
  key inside the parameter's declared range —
  `TG-KEYGRID-KEY-RANGE`) and the parameter binding it
  drives. A **2D grid** is `{parameters: [a, b],
  dimensions: 2, combined: true, axes, keyform_count}` —
  a combined-parameter pair; its axes must be the members'
  own 1D key axes exactly (a redefinition refuses,
  `TG-KEYGRID-AXIS-MISMATCH`). Any grid naming an
  undeclared parameter refuses by name
  (`TG-KEYGRID-UNKNOWN-PARAMETER`); any `keyform_count`
  that disagrees with its grid refuses by name
  (`TG-KEYGRID-KEYFORM-COUNT`).
- `targets`: 1–8192 rows `{kind, id,
  keyform_binding_index, keyform_count}` in canonical
  (kind, id) order — every drawable and deformer, the
  keyform binding it carries, and its keyform window
  size; `kind` from the closed vocabulary
  `deformer_rotation`, `deformer_warp`, `drawable`.
- `census` (optional): figures of record. The figures the
  document itself determines — `parameters`,
  `parameter_bindings`, `parameter_binding_keys`,
  `targets`, and `window_sums {art_mesh, rotation, warp}`
  — are recomputed and refused on mismatch
  (`TG-KEYGRID-CENSUS` / `TG-KEYGRID-CENSUS-WINDOWS`).
  The moc3 keyform *table sizes* (`part_keyform_table`,
  `warp_keyform_table`, `rotation_keyform_table`,
  `art_mesh_keyform_table`) are declared source figures,
  carried labelled by kind: a table size is not a window
  total and is never summed into one (the F3 correction
  of record — radium's warp table is 638 while its warp
  windows sum to 354).

Not carried, named rather than improvised: the per-target
axis assignment (which keyform binding combines which
parameters on a given drawable) is not published by the
estate moc3 census; the binding indices above are the
link a future reconstruction hangs from.

Trial of record: the radium-live2d census (CC0 model;
29 parts → 128 drawables → 100 deformers → 69 parameters,
36 parameter bindings / 106 binding keys, 228 target
windows summing to 933) as
`tests/fixtures/radium_keyform_grid.json`, generated
mechanically from the F3 packet and the moc3 key pool;
`tests/cubism_keyforms_t8.rs` runs the gates and the
planted controls.

## torogao-motion-contact/0 — declared two-body contact (anchors, contact set, offsets, trace)

Status: **built 2026-12-12** (animation quality-gap
programme, G-9; design of record
`~/workspace/animation-gap-g9-20261211/RECORD.md`, build
record `~/workspace/animation-gap-g9-solver-20261211/RECORD.md`).
Contact here is a *declared relation between named anchors
on two rigs* — authored, frozen and evaluated like a clip,
never emergent collision physics. A bounded corrector
solves toward the declared relations and emits an offset
document plus a contact-event trace; the frozen clips are
never mutated. This family is the solver-side companion of
`torogao-paired-scene/1` (the authoring surface: instances,
placements, a contact sheet with bands and waivers) and of
`torogao-pin-declaration/1` (the pin record): paired-scene
declares intent at authoring time; the contact formats
below carry the per-rig anchors, the solver's contact set,
its emitted offsets, and its event/parameter trace.

Owner of record: `torogao-format` (`src/motion_contact.rs`;
gate tool `src/bin/motion-contact-check.rs`). Refusals are
`TG-CONTACT-*`. All four documents are canonical JSON;
frames are integers everywhere (a non-integer frame refuses,
`TG-CONTACT-FLOAT-FRAME`); the offsets document carries the
clip format's freeze hash over itself.

- `torogao-motion-contact-anchors/0` — one rig's named
  surface anchors: `{format, rig: {name, rig_document_sha256,
  glb_sha256}, anchors: [{id, kind, joint | joints, offset_m,
  provisional}]}`. Kinds: `joint` (the joint origin),
  `centroid` (the mean of the named joints' origins),
  `offset` (a joint origin plus an offset rotated by the
  joint's global rotation). The GLB SHA-256 pin refuses a
  mismatched rig artefact (`TG-CONTACT-RIG-PIN`); an anchor
  naming a joint the rig does not carry refuses
  (`TG-CONTACT-UNKNOWN-JOINT`); duplicate ids refuse. An
  anchor whose offset is a probe value rather than a
  measured surface point carries `provisional: true` — the
  flag is data and travels with every verdict the anchor
  feeds.
- `torogao-motion-contact/0` — the contact set:
  `{format, name, scene: {rate, range, staging}, pairs,
  couplings}`. A pair is `{id, mode, a, b, span, band,
  beats?, priority?}` with `mode` `hold` or `approach`,
  endpoints `{role, anchor}` naming a role (`front` /
  `behind`) and an anchor id, an integer `span` inside the
  scene range (`TG-CONTACT-SPAN-OUTSIDE`), and a `band`
  `{touch_max_gap_m, authored_depth_max_m}` whose authored
  depth may not exceed 30 mm (`TG-CONTACT-BAND-TOO-WIDE`) —
  the band is the authored-contact tolerance, not a
  penetration licence. An `approach` pair carries `beats`:
  authored anchor-distance targets at integer frames inside
  the span. Two `hold` pairs sharing an anchor over
  overlapping spans refuse unless a `priority` orders them
  (`TG-CONTACT-ANCHOR-CONFLICT`). A pair naming an anchor
  its role's anchor set does not carry refuses
  (`TG-CONTACT-UNKNOWN-ANCHOR`). A coupling is
  `{parameter, role, driver, arc}`: the reaction law that
  turns contact events and the pressure proxy into
  frame-indexed `torogao-motion-state/1`-consumable
  parameter values in the trace; `arc` endpoints are
  labelled by provenance (`design-of-record` vs
  `clip-channel-endpoints`).
- `torogao-motion-contact-offsets/0` — the corrector's
  output: per-frame extra root offsets for the corrected
  role plus only the joint key overrides that differ from
  the frozen clip's own keys, the input hashes (both clips,
  the contact set, both GLBs), the corrector account
  (rounds, caps, IK status counts, the determined head
  frame), and a freeze block. Read-back is exact: applying
  the document to the frozen clip reproduces the
  corrector's poses (the G-9 B3 gate: joint positions
  bit-exact, orientation residue at float64 conditioning
  noise). The frozen inputs' hashes are re-verified after
  every run; a changed input refuses the verdict.
- `torogao-motion-contact-trace/0` — the event and
  parameter trace: per pair, the enter/release events and
  hold intervals derived from the postsolve measurement,
  the per-frame anchor distances and signed surface gaps,
  the pressure proxy series (mean authored-zone depth over
  the pair's band), and the coupling outputs as
  frame-indexed parameter series in clip parameter units
  (milli-units), each with its driver and arc provenance
  stated. The trace is the contact layer's only output to
  the state layer: it feeds parameters; it never writes
  morphs, bones or clips. Twin runs of the corrector over
  identical inputs produce byte-identical offsets and
  traces (the G-9 A5 gate).

Trial of record: TS-1 (Solenne/Sable, 300 frames at
30 fps; two hold pairs, one approach pair, seven couplings)
with the TS-4 planted controls, measured in the G-9 build
record above — including its negative results: the
declared `grip.R` hold does not exist in the authored
staging (the palm rides 0.125–0.175 m off the surface on
every frame), and the approach pair's beats and anchors
carry two different ear definitions, so its hold never
engages. The formats carry those facts as data; no field
in this family can turn a failed relation green.

## torogao-mesh/1 — the converted-mesh artefact form

Status: **adopted 2026-12-19** (Owner ruling 2026-12-19
07:29 PT; design of record primo
`~/.local/share/pax/fathom-converter-surfaces-20261219/DESIGN.md`
§4, adopted as proposed — no redesign, no additions beyond
what §4 states). Adoption registers the format; it does not
claim a converter emits it yet: conversion is blocked
upstream by the render-data tail decoder (a native decode
rung: FStaticMeshRenderData / FSkeletalMeshRenderData),
as §4 states.

Owner of record: `torogao-format`. The format's validation
route is a new `torogao-format` checker, named by §4 as
part of this design; that checker does not exist yet, and
no checker implementation is claimed by this entry.

### Specification

- Form: **GLB (glTF 2.0 binary)** as the converted-mesh
  artefact form. `torogao-mesh/1` is a GLB profile, not a
  new container: a `/1` artefact is a GLB file carrying
  the profile's stated constraints.
- Buffer layout is **deterministic**: the same converted
  mesh emits the same GLB bytes.
- Scale: the UE cm→m scale is **stated** — geometry is
  carried in metres, converted from Unreal centimetres.
- Material slots are carried **by name**.
- Morph targets are carried as **glTF morph targets**.
- A skeleton is carried as **skins** (glTF skins).

### Golden vectors

None yet. No converted-mesh artefact exists to pin until
the upstream render-data tail decoder lands; the first
artefacts converted under this profile are pinned in this
crate's test suite under the registry's companion
discipline when the checker lands.

### Successors

A future `torogao-mesh/2` is a deliberate, gated act, like
every entry here: new entry, new goldens, and a stated
migration for meshes converted under `/1`. The `/1`
meaning above never changes.

## torogao-image/1 — the converted-image artefact form

Status: **adopted 2026-12-19** (Owner ruling 2026-12-19
07:29 PT; design of record primo
`~/.local/share/pax/fathom-converter-surfaces-20261219/DESIGN.md`
§4, adopted as proposed — no redesign, no additions beyond
what §4 states). Adoption registers the format; it does not
claim a converter emits it yet: a `/1` image is emitted
from the platform tail once a pixel-layout rung decodes
it, as §4 states.

Owner of record: `torogao-format`. §4 names no checker for
this format, and none is claimed by this entry.

### Specification

- Form: **PNG, lossless RGBA8**. A `/1` artefact is a PNG
  file carrying pixels in RGBA8, losslessly.
- Emission: from the Texture2D platform tail, once the
  pixel-layout rung decodes the pixel format and the mip
  chain. (Per §4: fathom already owns BC1/BC3/BC7 decoders
  in `texture_codec.rs` for the Unity surface; the UE
  platform-tail layout is the missing piece — its bulk
  closure is proven in §2 of the design of record.)

### Golden vectors

None yet. No converted-image artefact exists to pin until
the pixel-layout rung decodes the platform tail; the
first artefacts converted under this format are pinned
in this crate's test suite under the registry's companion
discipline at that point.

### Successors

A future `torogao-image/2` is a deliberate, gated act,
like every entry here: new entry, new goldens, and a
stated migration for images converted under `/1`. The
`/1` meaning above never changes.

## torogao-audio/1 — the converted-audio artefact form

Status: **adopted 2026-12-19** (Owner ruling 2026-12-19
07:29 PT; design of record primo
`~/.local/share/pax/fathom-converter-surfaces-20261219/DESIGN.md`
§4, adopted as proposed — no redesign, no additions beyond
what §4 states). Adoption registers the format; it does not
claim a converter emits it yet: conversion is blocked
upstream by the bulk-chunk join rung (chunk-id → export
association for IoStore bulk data), as §4 states — the
audio bulk is not in the SoundWave export, and no landed
rung joins the bulk chunks to it.

Owner of record: `torogao-format`. §4 names no checker for
this format, and none is claimed by this entry.

### Specification

- Form: **the joined bulk stream as stored**. A `/1`
  artefact carries the SoundWave's audio bulk in its
  stored form, undecoded: Ogg, ADPCM, or PCM, identified
  by magic.
- Decode: where the stored form is **PCM**, a `/1`
  conversion additionally carries a **WAV decode** of it.
  No decode is stated for the other stored forms.

### Golden vectors

None yet. No converted-audio artefact exists to pin until
the bulk-chunk join rung lands; the first artefacts
converted under this format are pinned in this crate's
test suite under the registry's companion discipline at
that point.

### Successors

A future `torogao-audio/2` is a deliberate, gated act,
like every entry here: new entry, new goldens, and a
stated migration for audio converted under `/1`. The
`/1` meaning above never changes.
