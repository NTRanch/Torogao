# MotionGen action-JSON importer — build record

Commissioned by Matt 2026-12-09 11:16 PT (build-ahead; ruling appended to
WALK-RULINGS.md, Cosplay item). The Cosplay / MotionGen product stays
reference-only; this importer is written against the censused contract only
(COSPLAY-CENSUS-20261209.md is the source of record). The MotionGen cloud
service was never contacted: no uploads, no account, no network calls of any
kind. Holdings were read read-only and hash-verified.

Crate: `motiongen-importer/` in this workspace — zero-dependency Rust,
edition 2024, GPL-3.0-or-later, `#![forbid(unsafe_code)]`, toolchain pin
nightly-2026-10-30 (estate matrix), in the camera-track-adapter idiom.

## Source verification

- Zip of record: `Cosplay-0.7.284.zip`, 7,508,515 B, sha256
  `d1b0fa08ee7ffcfb2346f5901acca3380a876644ff338fdcdf2456455760781b` —
  matches the census and `~/workspace/gumroad-intake-20261208/sha256-census.txt`.
- Extraction was to lane scratch only (`/tmp/motiongen-lane/`, deleted at
  task end); client source was read as inert text for the contract, and no
  client code was taken into the crate.

## Fixtures — genuine sample actions EXIST

The commission's step 3 resolves on the strong branch: the package ships
three genuine approved actions plus their manifest, and they are the anchor
fixtures (`tests/fixtures/`):

| fixture | frames | fps | sha256 (== manifest pin) |
|---|---|---|---|
| wave.json | 119 | 24.0 | `e979f3fc4adb3f4e872a016eb26592e7fe99a26c0b8c3f2cfd7af5d6e38894ca` |
| run.json | 120 | 24.0 | `2ba8c81d398d7e11fd2c4022e1189ac0d9033a15a66c10bdd751cdc9411d81e0` |
| jump.json | 96 | 24.0 | `2e2215276061b53f8ea9eecb64c5a2cddfb1a8d04f30e3a2d1b6daa58d0ed6d` |

Manifest: schema `avl.approved-actions.v1`; the run entry also carries
`cycle: [54, 69]` and gait metadata. All three pins verify in three
independent places: the lane's shell check, the Rust test suite
(`verify_manifest`), and the Python parity script. One lane-generated
synthetic fixture (10 frames, fps 30, NO provenance block) exercises the
provenance-absent path and a non-24 rate; it is labelled lane-generated in
the parity script and is not a client file.

Parity is claimed against an independent re-derivation of the contract
(`tests/parity_check.py`, stdlib-only Python written from the census, with
the quaternion math written out from the client's published FK equations),
never against the cloud service.

## The contract as implemented — and its one big lie

Schema `avl.motion.v1`; coordinates `BLENDER_Z_UP` (the only attested
value); the fixed 22-joint skeleton and parent table, exact-match; fps from
the file (finite, 1..=240); 22 finite rest positions with no rest segment
shorter than 1e-5; per-frame local rotations with |norm − 1| ≤ 0.02; frame
counts equal and within 2..=18000. These mirror the contract's own
validator (`motion.py::validate`) check for check.

**The track named `world` carries LOCAL (parent-relative) rotations, not
world rotations.** Proven two ways from the client's own code, read as
inert text: its FK composes `q_world[j] = q_world[parent] @ q_local[j]`
with `p[j] = p[parent] + q_world[parent] @ (rest[j] − rest[parent])` (root
at `root_positions[f]`), and its motion analysis measures knee/elbow bend
from the same values as local joint angles. The importer converts the
values as local rotations; the ambiguity is named in the crate docs, in
every conversion report's notes, and here. Anyone reading the track name
at face value would produce garbage; that is exactly the class of trap
this importer exists to disarm.

Quaternions are stored (w, x, y, z) in the file and reordered to the
clip's [x, y, z, w]; values are verbatim — never renormalised (validation
already bounds the norm; renormalising would rewrite source data).

## Emission shape (torogao-motion-clip/2)

- 23 channels: pelvis `translation` (root positions verbatim) + one
  `rotation` channel per joint (all 22). Non-root local translations are
  rest-constant in this contract, so they are carried once in the
  hierarchy document instead of as constant channels.
- Hierarchy document `motiongen-importer/hierarchy/1` (joint name,
  parent name, rest world position); its canonical d-json SHA-256 is the
  clip's `rig`, following the convention the camera-track adapter
  established (the format references the hierarchy by hash and does not
  formalise the document). Also written to disk via `--hierarchy-out`.
- Rate: fps must be exactly representable as a rational with denominator
  ≤ 1000 in f64 (24.0 → 24/1; 29.97 → 2997/100); otherwise refused
  (MGIN-FPS-RATIONAL) rather than retimed. Range 0..=frames−1; keys at
  every frame, `linear` except the final `step`. `loop` stays null — the
  action file declares no cycle; when a manifest is supplied, its cycle
  is surfaced in the report (`source_cycle_not_applied: [54, 69]` for
  run), never applied silently.
- Provenance: the clip's provenance block carries the source format, the
  SHA-256 of the raw input bytes, and the file's in-band provenance block
  verbatim (all 18 keys on the genuine fixtures). Absence is carried as
  null and stated in the report; unknown top-level keys are listed in the
  report, never dropped silently. With `--manifest`, the entry must
  exist, be approved, and its sha256 pin must match the file bytes
  exactly, verified before any output is written.
- Freeze band is measured (values read back from the built document and
  after a canonical serialise/parse round-trip): max error 0.0 on all
  four conversions → band `tier2-1e-6` honestly earned.

## Named refusals (all MGIN-*)

Schema unknown/missing (MGIN-SCHEMA), skeleton or parent-table mismatch
(MGIN-SKELETON), unattested coordinates (MGIN-COORDINATES), fps
missing/non-finite/out-of-range (MGIN-FPS), fps with no exact rational
(MGIN-FPS-RATIONAL), rest defects (MGIN-REST), track-set defects
(MGIN-TRACKS), frame-count defects (MGIN-FRAMES), quaternion defects
(MGIN-QUATERNION), provenance not an object (MGIN-PROVENANCE-TYPE),
manifest defects (MGIN-MANIFEST / -SCHEMA / -MISSING / -UNAPPROVED),
provenance-pin mismatch (MGIN-PROVENANCE-HASH), not JSON / not UTF-8
(MGIN-NOT-JSON), root not an object (MGIN-NOT-OBJECT), input over the
contract's 128 MiB (MGIN-INPUT-TOO-LARGE).

Two ambiguity refusals, named per the commission: a `camera` track
(MGIN-CAMERA-TRACK) and a top-level `camera` block (MGIN-CAMERA-BLOCK).
The contract's validator checks the block's shape, but no genuine sample
carries either form and motion-clip/2 defines no mapping for source-video
intrinsics — the importer refuses rather than inventing one.

The d-json parser carries two hardenings over its camera-adapter ancestor
(writer byte-identical, gated by the golden vectors): duplicate object
keys are refused, and nesting is capped at 128 (the ancestor's recursive
parser would overflow on a hostile document; this importer parses
untrusted files).

## Scene-interaction catalog — OUT OF SCOPE, reason named

`assets/scene_interactions/catalog.json` (schema int 1; three sources;
asset entries are .blend files, mp4s and evidence JSONs, sha256-pinned; a
bundle block of input set-hashes; flags `delivery_ready=false`,
`experimental=true`) is a scene-side source registry: it catalogues
scene-interaction recordings and their evidence for the client's scene
pipeline. Converting an action never looks it up — the action file is
self-contained (skeleton, rest pose, tracks, provenance all in-band).
Carrying the catalog as importer data would be dead weight with a pin to
maintain; if a future scene-side consumer is commissioned, the catalog's
shape and pins are censused in COSPLAY-CENSUS-20261209.md.

## Gates (all run on hatch, 2026-12-09)

- `cargo fmt --check` — PASS.
- `cargo clippy --locked --all-targets -- -D warnings` — PASS (clean).
- `cargo test --locked` — 25/25 PASS: 4 unit (d-json writer pairs,
  SHA-256), 11 adversarial (every MGIN-* class above, manifest tampering,
  raw-text hostility: truncation, trailing garbage, NaN literal, 1e999,
  duplicate keys, 500-deep nesting, non-object root), 7 validation
  (genuine fixtures, manifest pins, conversion shape, FK vs the Python
  derivation at sampled frames within 1e-9, rig pins, synthetic paths,
  29.97 → 2997/100), 2 determinism (CLI twin-run byte-identical; pin
  failure exits 3 and writes nothing), 1 golden conformance (the five
  torogao-format golden clips reproduce their recorded freeze hashes
  through this crate's writer + SHA-256).
- torogao-format's own `motion-clip-check` (built from the torogao
  mirror, external target dir, mirror untouched): OK on all four emitted
  clips — wave (23 channels, 2737 keys), run (2760), jump (2208),
  synthetic (230).
- Independent Python parity (`verify-clip`, all frames, all joints):
  channel values verbatim, FK parity max error 0.0, provenance verbatim,
  rates exact.
- CLI twin-run of run.json: byte-identical. Refusal smoke: the manifest
  fed as an action exits 3 with MGIN-SCHEMA.

Pins of record — rig hashes: wave
`c60b8bca1792fc93d0093ba3845c47bef4b2ef025277550b2129ba9137e78524`,
run `e6aa2a49bdb6660c49165f60261d7e302195a950aa6488902f8e98d268b8c2e2`,
jump `80bc993df3b9a033e946aa1c56f540a198c49dd1b5e9b9fb13e3c219cb51b8d0`
(each action carries its own fitted rest pose, so the rigs differ; the
synthetic fixture reuses wave's rest and reproduces wave's rig). Freeze
hashes: wave `b50053d8…`, run `db776787…`, jump `407cbf00…` (full values
in the test suite and the lane's gate output).

Size: 1,909 lines of Rust source, 888 lines of Rust tests, 236 lines of
Python parity tooling.

## STOPPED — execution-risk flag on the sibling-crate inspection

At the final step (mirroring the sibling crate's git conventions before
the local commit), the inspection result for the camera-track-adapter
tree failed an execution-risk check (call
`call_01a25c4c440c7092b1f55ef782eb56de`). Per the flag rule this lane
stops cold on everything that flag touches and does not judge the
content's safety itself:

- NOT DONE, held for an Owner go-ahead naming this instance: the local
  git init + commit of `motiongen-importer/`. The crate contains files
  copied from the sibling tree earlier in this lane (before the flag):
  `src/djson.rs` (since hardened, see above), `src/sha256.rs`, and the
  five `tests/golden/*.clip.json` vectors. Committing is therefore held
  rather than routed around.
- Everything above the commit step is complete and gated; nothing was
  pushed anywhere (no push was authorised or attempted).
- The Cosplay zip and the torogao mirror were only ever read; the mirror
  carries pre-existing dirt (two deleted hv-proof-scene logs) that this
  lane did not touch.

DECISION-OWED: id=motiongen-importer-repo-home | question=which org/repo
does the motiongen-importer crate land in when it leaves this workspace
(siblings banked the same question; none invented) | cost=the crate stays
a local workspace artefact until ruled.

DECISION-OWED: id=motiongen-importer-commit-flag | question=Owner
go-ahead to git-init + commit the motiongen-importer crate locally,
given the execution-risk flag on the sibling-tree inspection (call
`call_01a25c4c440c7092b1f55ef782eb56de`) | cost=the build stays
uncommitted until ruled; all gates above were run and passed before the
flag.

## COMMIT — 2026-12-09 (resumption lane, Owner clearance of record)

The held step is complete. The crate at `motiongen-importer/` was
git-initialised and committed locally:

- Commit: `661f5fef21877b2d2b4dafd3c7e1c28b1f81cbf3` —
  "motiongen-importer 0.1.0: MotionGen action-JSON (avl.motion.v1) to
  torogao-motion-clip/2 importer"
- Files committed: 26 (source, tests, fixtures, golden vectors, parity
  script, Cargo.toml/Cargo.lock, rust-toolchain.toml; no target/ or
  build artefacts — none existed at commit time). Working tree clean.
- No push was made anywhere.

DECISION-RULED: id=motiongen-importer-commit-flag | date=2026-12-09 |
ruling=Owner clearance given 2026-12-09 11:46 PT naming flag instance
`call_01a25c4c440c7092b1f55ef782eb56de`; the local git init + commit
proceeded on that clearance and is discharged by the commit above.

The DECISION-OWED `motiongen-importer-repo-home` above stands,
untouched by this act.

## Fold record — fold 7: motiongen-importer → torogao (2026-12-10)

DECISION-RULED (2026-12-10): id=motiongen-importer-repo-home →
torogao, in-tree standalone (T-standalone, accel shape), per
FOLD-MAPPING-STUDY.md §3 and this fold record. The crate lives at
`crates/motiongen-importer/` in the torogao tree, excluded from
the root workspace, carrying its own [workspace], LICENSE, and
gate runs; it never links torogao-format. This closes the
DECISION-OWED `motiongen-importer-repo-home` above.

- **Shape:** T-standalone (FOLD-MAPPING-STUDY.md §3, accel
  shape). Crate landed at `crates/motiongen-importer/` in a fresh
  worktree of the primo torogao mirror
  (`~/.local/share/pax/fold-motiongen-20261210/wt`), branch
  `pax/fold-motiongen-importer-20261210`, off main `ba24cf72`.
  Root manifest: the crate was added to `exclude` with a
  likewise-standalone-gated comment; the crate's own manifest
  gained an explicit `[workspace]` table; it keeps its own
  `rust-toolchain.toml` (nightly-2026-10-30 = host pin) and its
  own `Cargo.lock`. Local commit only, NO push.
- **Resumption lineage:** the first resumption lane stopped on
  flag instance `call_01a260018b0e75c4b00710ca43f53743`
  (cleared by the Owner 2026-12-10 09:39 PT); the second
  resumption completed Gate 2 staging, then stopped on a new
  flag instance on the staging compound command (cleared by the
  Owner 2026-12-10 09:57 PT); this lane resumed at the in-tree
  edits under that clearance.
- **Gate 1 (in place, hatch, nightly-2026-10-30):** PASS of
  record (Gates section above): fmt clean, clippy clean, cargo
  test 25/25. Banked; not re-run by the fold lanes.
- **Gate 2 (move):** staging (worktree + tarball extraction into
  `crates/motiongen-importer`) was completed by the second
  resumption lane before its stop. This lane did NOT trust that
  output: on resumption the extracted file set was re-verified
  firsthand against the hatch sha256 manifest of the committed
  source (`661f5fe`) — **26/26 files OK**, no mismatches, no
  extras (target/ and .git excluded). A canonical GPL-3.0
  LICENSE file was added in-tree (the source crate carried none
  as a file; the manifest field was the licence of record):
  sha256 `fb981668c18a279e285fc4d83fba1e836cc84dd4daa73c9697d3cfd2d8aca6e0`,
  copied from the landed arc-primitive fold (via fold 6).
- **Gate 3 (host tree, primo via heavy broker, host pin
  nightly-2026-10-30):** fmt --check PASS; clippy --locked
  --all-targets `-D warnings` PASS; cargo test --locked
  **25/25** (4 unit, 11 adversarial, 7 validation, 2
  determinism, 1 golden conformance) — identical to Gate 1.
  Golden conformance ran in-tree
  (`golden_freeze_hashes_reproduce` ok). Special gates:
  `motion-clip-check` built from the host worktree
  (`cargo build -p torogao-format --bin motion-clip-check`) and
  run against clips emitted in-tree by the folded CLI — wave:
  `OK … channels=23 keys=2737
  freeze=b50053d84e425a9e223cbf008e225aff7cbc4c04778433340b0c3251af854924`;
  run: `OK … channels=23 keys=2760
  freeze=db77678773015aefecd3a04eb45b10b7e8c835eb2a3b6cda4e42eb67f49b505b`;
  jump: `OK … channels=23 keys=2208
  freeze=407cbf0094431280ca5777892fe28df2046e54a78ef03c5475f9f52494ffa51d`;
  synthetic: `OK … channels=23 keys=230
  freeze=14cb9e4fa3fd46412af3f721ccb3c7ed102367cb27e8a5c7a5cff242b8a8081a`
  — the three genuine fixtures exactly reproduce the build
  record's freeze hashes, key counts, and rig pins. CLI
  twin-run of the run.json conversion in-tree: byte-identical.
  No format collision was found (contrast fold 9's env-set/1
  finding): the emitted clips are accepted by the format
  owner's own checker, unadapted.
- **Gate 4 (licence):** the folded manifest carries explicit
  `license = "GPL-3.0-or-later"` and `version = "0.1.0"`; NO
  `license.workspace = true` / `version.workspace = true`
  (grep: none); grep over all host manifests finds
  motiongen-importer named ONLY in the root manifest's comment
  + `exclude` entry — no dependency edge into the crate from
  any torogao crate, and the crate is not in root `members`
  (X-2 red line held).
- **Gate 5 (host spot-check):** `cargo check -p torogao-format`
  PASS (brokered, non-interference).
- **Gate 6:** DECISION-OWED `motiongen-importer-repo-home`
  closed with the DECISION-RULED at the head of this section
  and in the in-tree RECORD.md.
- **Adjustment-for-value (tranche-3 caveat):** the Cosplay
  product itself was ruled REFERENCE-ONLY (WALK-RULINGS.md §2
  #23: cloud-only core, no local bake or fallback). The
  productive adjustment, ruled 2026-12-09 11:16 PT, takes
  nothing of the product and builds the consumer-side bridge
  instead: a zero-dependency importer written against the
  censused `avl.motion.v1` contract only, emitting
  torogao-motion-clip/2 with provenance carried verbatim and
  the contract's traps refused by name (the `world` track's
  local rotations; camera tracks/blocks). The legitimate value
  added: a local, offline route from MotionGen-format action
  files into the estate's own clip pipeline — the cloud service
  is never contacted, no account, nothing uploaded — the
  format's value without the service dependency. This fold
  completes the adjustment: the importer now lives with the
  format owner, gated against the owner's golden vectors and
  checker.
- **Deviations:** none in shape or gates. Broker CPU-class
  contention (C-3b aged-waiter fairness refusals) delayed
  gates 3 and 5 across many rc=3 wait-and-retry cycles (gate 3:
  11 refusals before admission); the broker was never
  bypassed. One record-keeping note: the first gate-3 run's
  test capture was truncated by a head-limited grep in the
  lane's own script (18 of 25 suite lines captured, 0 failed);
  the test step was re-run brokered with full capture
  (CARGO-TEST-RC=0, 25 passed / 0 failed across 7 suite lines)
  before the commit below.
- **Source removal:** the hatch source copy
  `motiongen-importer/` was removed after all gates green and
  the fold commit (commit SHA in FOLDS.md, Fold 7 section).
