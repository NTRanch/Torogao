# LEGO — tranche-2 #44 Blender Lego Converter: build record

Built 2026-12-09 on the settling census (`LEGO-CENSUS.md`, same
workspace). Verdict of record: ADAPT (T2-WORLD), ruled by Matt
2026-12-09. The seller's brick mesh, demo castle, and texture did
NOT carry over — the converter mechanism was re-authored clean-room;
the shipped file was used for measurement only.

Deliverable: zero-dependency Rust crate `lego` v0.1.0 at
`lego-port/` (edition 2024, GPL-3.0-or-later, toolchain pinned by
`lego-port/rust-toolchain.toml` to nightly-2026-10-30, per the
toolchain-of-record clause), plus a GN consumer group re-authored
in the estate's idiom at `lego-port/consumer/`.

## The mechanism as implemented

- **Occupancy grid.** Origin-anchored: cell centres at integer
  multiples of pitch **p = Brick Size ⊙ resolution** (component-wise).
  Shipped stored configuration (the interface defaults are traps —
  the census verified the stored values behaviourally, and this
  build reproduced the fingerprint from them): Brick Size
  (1, 1, 1.21), resolution 0.2, Brick Layers 2.0, Brick Rotation
  (0, 0, 0), Realize Instances False → pitch (0.2, 0.2, 0.242).
- **Occupancy rule (stated).** A cell is occupied iff its centre is
  inside the source mesh volume, decided by an even-odd ray rule
  over a deterministic BVH. A 6-direction ray ladder (+X, +Y, +Z,
  then tilts of 2⁻²⁰) handles centres whose axis ray grazes a face
  diagonal or edge: a degenerate ray (any hit with min barycentric
  < 1e-9 or t ≤ 1e-9) falls through to the next direction; all six
  degenerate → the conversion refuses by name (`IndeterminateCell`)
  rather than guessing. Degenerate triangles are excluded from the
  BVH and counted in the report.
- **Placements.** One 1×1 brick per occupied cell, emitted in
  (k, j, i) order as a `lego-placements/1` text file (header carries
  pitch, brick size, resolution, brick layers, rotation, colour
  rule, and the occupancy audit; one `i j k x y z u v` line per
  placement). Same mesh + parameters → byte-identical file
  (twin-run verified, below).
- **Colour.** Per-brick flat, no palette quantisation — see the
  correction section below for the measured rule.
- **Brick geometry as a parameter.** `lego brick` authors the brick
  parametrically from the censused dimensions (below): a body box
  plus a cylindrical stud as two interpenetrating closed solids, no
  boolean; 108 triangles at the default 24 stud segments; the
  generated mesh audits closed (0 open edges). Dimensions are
  inputs, not constants — other brick sizes are a parameter change.
- **Dual surface.** The crate + CLI (`lego convert`, `lego brick`)
  is the code-precise surface. The by-hand surface is the GN group
  **BrickGrid** (`lego-port/consumer/build_consumer.py`): a points
  carrier holds one vertex per placement with the placement's UV as
  a point attribute; the group instances the crate-exported brick
  on those points (hand controls: brick object, Scale = resolution,
  Rotation), carries the UV across instancing with Capture
  Attribute, stores it on the instance domain — the same shape the
  source group's unrealized branch uses — and sets a material that
  reads the per-instance UV. Verified on primo with the estate full
  Blender build (`~/blender-full/5.3.0`), headless, autoexec off,
  on a synthetic stepped-pyramid fixture (original work, authored
  by `consumer/build_fixture.py`; the castle was never used as a
  consumer asset): **7,100 placements → 7,100 instances, max
  position error 1.14e-7 (tolerance 1e-4), per-instance UVs read
  back through a realize probe: 7,100 compared, 0 mismatches;
  material present on the evaluated output.** Report:
  `consumer/consumer-report.json`.

## Caveat (1) — "Brick Layers" vs the solid fill: RESOLVED

The census flagged that "Brick Layers" wires to the volume's
interior band width, yet the shipped fill is solid (base layer
1,334 bricks, 1,180 of them fully interior). **Implemented as
observed: occupancy is exact centre-inside over the whole volume;
`brick_layers` is carried through the parameters and the placement
file header for fidelity and has NO effect on occupancy.** The
crate's `Params` docs state this plainly. The residual difference
from Blender's own sampling is quantified under Parity — it is a
property of Blender's voxelised volume sampling, not of the named
parameter.

## Caveat (2) — the unwired Sample Position socket: RESOLVED

Question: the as-shipped ACTIVE (unrealized) colour branch never
wires Position into its Sample Nearest — a constant (0,0,0) socket —
so do its per-instance UVs come out constant?

**Measured answer: NO. The shipped branch's per-instance UVs are
not constant, and they are identical to the realized branch's.**
Method (scripts in `lego-port/measurement/`): the realized branch
was forced by duplicating the node group in memory and cutting the
Group Input "Realize Instances" link into the geometry switch
(exactly 1 link cut; scene never saved). A first probe — plain
Realize Instances appended — was confounded and is named as such:
the realized mesh's corner-domain UVMap is the *brick mesh's own*
UV layout (its loop-0 UV (0.73439, 0.087338) proves the source),
because the brick geometry carries a corner-domain UVMap of the
same name. The clean probe copies the instance-domain "UVMap" to a
fresh name "ProbeUV" on the INSTANCE domain *before* realizing.
Result: per-brick UVs constant within each brick, 1,795 distinct
values; **all 11,498 (centre, UV) pairs from the shipped branch are
byte-identical to the realized branch's — max diff 0.0.**

Explanation: Blender's implicit-field semantics feed the unwired
Sample Position socket the evaluation-context position — per
instance, the instance's own centre — so the wiring asymmetry is
behaviourally inert. The census's colour-transfer description
stands as observed behaviour; no correction to it is needed on this
point, and no constant-colour option is warranted. (For the record:
had the socket defaulted to a constant, every brick would have
carried the UV of Model_Lego loop 392, (0.845518, 0.062352). It
does not.)

## Refinement to the census: the operative mesh

Model_Lego's base mesh is Model_Original's mesh translated by
exactly (0, −13.194, 0) — verified vertex-by-vertex. The GN group
processes Model_Lego's mesh, so the parity fixture is
Model_Lego exported (`castle_lego.obj` in the measurement seat):
16,667 verts / 13,247 triangles / 39,741 loops; welded
(exact-position) 6,644 verts; **35 open edges after weld**; 0
degenerate triangles. All three scene objects have identity
`matrix_world`.

## Brick dimensions (measured firsthand from the shipped brick)

Bounding box x [−0.4937, 0.506], y [−0.5003, 0.4995],
z [0.0516, 1.4696]; body top z = 1.2668 (the highest z-level whose
ring reaches the footprint corners; the census said ≈1.262 — this
measurement supersedes); stud radius 0.3071 about the bbox centre;
stud centroid ≈ (0.0028, 0.0048); brick mesh 812 v / 1,084 p /
3,252 loops. These are the crate's `BrickDims::default()`.

## Colour-rule correction (the census's phrasing, refined on measurement)

The census described colour as "the source mesh's UV at the surface
corner nearest the brick centre". Measured against all 11,498
Blender (centre, UV) pairs, that global-nearest-corner rule (V1) is
**wrong**: it matches only 6,722/11,498 (58.5%). Variants measured:

| rule | exact matches |
|---|---|
| V1 corner nearest the centre, over all corners | 6,722 |
| V2 barycentric interpolation at the closest point | 829 |
| V3 corner of the nearest triangle nearest the closest point | 11,297 |
| **V4 corner of the nearest triangle nearest the centre** | **11,335** |

**Rule implemented (V4):** the brick's UV is the UV of the corner —
of the source triangle whose surface point is nearest the brick's
centre — nearest that centre. Ties in triangle distance break to
the lowest triangle index; ties in corner distance to the lowest
corner ordinal. This is the behaviour of the source group's Sample
Nearest → Sample Index chain.

Tie analysis: on the 8,026 bricks whose nearest triangle is unique
(margin > 1e-9), V4 matches Blender on **8,026/8,026 (100%)**. The
remaining 3,472 bricks sit exactly equidistant from two surface
sheets (thin walls, paired shells); V4's lowest-index tie-break
matches Blender on 3,309 of them. All 163 residuals have margin
≈ 0 (max 2e-16) — Blender resolves those ties by BVH traversal
order, an implementation artefact no stated geometric rule
reproduces short of reimplementing Blender's BVH. The residuals are
reported here, not chased.

## Parity against the shipped fingerprint

Fixture: Model_Lego (above), shipped parameters, closedness waived
for the castle's 35 open edges (the named `--allow-open-mesh` /
`require_closed: false` waiver; the report carries the count).

- **Fingerprint reproduction (Blender itself):** this build's own
  evaluation of the shipped group reproduced the census fingerprint
  exactly — 11,498 instances, per-layer counts identical for all 32
  layers (k = −5..26, z = −1.21..6.292), centres at integer
  multiples of pitch (max fractional error 2.3e-6).
- **Occupancy (crate vs Blender):** crate 12,495 placements /
  67,252 candidates; Blender 11,498; intersection 11,009;
  crate-only 1,486; Blender-only 489. Candidate agreement 97.06%;
  recall 11,009/11,498 = 95.7%; precision 88.1%. 31 of 32 layer
  counts differ. **All disagreement is within 0.22 of the surface**
  (crate-only surface distance: median 0.038, max 0.145;
  Blender-only: median 0.055, max 0.220). Blender keeps 100% of
  inside cells at surface distance ≥ 0.15; its keep-rate falls off
  by band ([0.1, 0.15) 86.3%, [0.05, 0.1) 63.6%, [0, 0.05) 31.7%)
  and it keeps outside cells out to 0.220 — the signature of
  OpenVDB voxelised-SDF quantisation in Mesh to Volume plus its
  fog-density threshold (≈0.9 × the ~0.24 band). A τ-sweep showed
  every "inside OR within τ outside" rule scores worse than exact
  centre-inside. Exact-inside is therefore the stated rule and the
  best simple rule; the residual is Blender's sampling artefact,
  and reproducing it would mean reimplementing OpenVDB — a
  different, much larger mechanism, not this converter.
- **Colour (crate vs Blender):** on the 11,009 shared cells,
  **10,935 exact (99.3%)**, both colour branches identical (as
  proven under caveat 2). The 74 residuals are the BVH
  tie-resolution cases above.

## Contracts and gates

- **Closedness contract.** Conversion refuses an open mesh by name
  (`MeshNotClosed { open_edges }`) unless the caller explicitly
  waives it; the waiver and the open-edge count are recorded in the
  placement file header. The castle exercises the waiver (35 open
  edges); the consumer fixture passes strict (0 open edges).
- **Named refusals** (all covered by adversarial tests): empty
  mesh, faceless mesh, non-finite vertex/UV, index out of range,
  corner-UV count mismatch, OBJ faces without UVs, relative OBJ
  indices, non-finite OBJ numbers, zero/negative/NaN/inf pitch
  components, bad resolution, bad brick layers, oversized grid
  (`GridTooLarge`, cap 2²⁴ candidates), indeterminate cell.
- **Tests: 18/18 PASS** (`cargo test --release`) — 6 validation,
  9 adversarial, 3 determinism. Validation includes: solid 3×3×3
  cube fill at 9/layer; the V4 colour rule on a cube fixture
  including its tie path; an L-prism placing exactly the 5 expected
  cells; the shipped pitch producing 125 placements on the
  half-0.55 cube; brick geometry matching the measured dimensions
  and auditing closed; placement-file round-trip.
- **fmt:** `cargo fmt --check` clean. **Clippy:**
  `cargo clippy --release --all-targets -- -D warnings` clean.
- **Determinism:** CLI twin-run over the full castle fixture —
  two placement files, sha256
  `9f6f6fabefb12a89057376f220f88fa8d0d13ad67ee2935ce2638fd0cf05062a`
  both runs (byte-identical), plus the twin-run unit tests.

## Repo home — DECISION-RULED

DECISION-RULED (2026-12-10): id=lego-crate-repo-home — closed by
fold 8 of the nine-fold programme: the crate's home is torogao,
as a workspace member at `crates/lego/` with explicit
`license`/`version` fields, per FOLD-MAPPING-STUDY.md §7 and the
fold record in FOLDS.md (fold 8) and below. The gumroad workspace
is not a git repo, so no local commit was possible at build time;
**the fold commit is the crate's first commit.** Nothing was
pushed.

## Fold record — fold 8: lego → torogao (2026-12-10)

- **Shape:** T-member (FOLD-MAPPING-STUDY.md §7). Crate landed at
  `crates/lego/` in a fresh worktree of the primo torogao mirror
  (`~/.local/share/pax/fold-lego-20261210/wt`), branch
  `pax/fold-lego-20261210`, off main `ba24cf72`. Root workspace
  `members` +1; root `Cargo.lock` regenerated in-tree. Local
  commit only, NO push.
- **Source state (plainly):** the crate was UNCOMMITTED — the
  gumroad workspace is not a git repo, so no commit existed or was
  possible at build time. **This fold is the crate's first
  commit.** The member-dir `Cargo.lock` was dropped (workspace
  root lock governs, regenerated in-tree — bone-rename
  precedent). A canonical GPL-3.0 LICENSE was added in-tree (the
  source carried none as a file): sha256 `fb981668…a6e0`, copied
  from the landed arc-primitive fold.
- **Gate 1 (in place, hatch, pin nightly-2026-10-30):** fmt PASS ·
  clippy `--release --all-targets -D warnings` PASS · cargo test
  --release **18/18** (validation 6, adversarial 9, determinism
  3) — identical to the build record above. (Hatch's sccache Redis
  backend refused connections; the battery ran with
  `RUSTC_WRAPPER=` empty, per the standing hatch note — artefact
  unaffected.)
- **Gate 2 (move):** tarball sha256
  `de6eb3a5fcfd81cef37946790c22cd0f9e0336a518d435e8fa2ccd2b27825c92`,
  checksum-verified on primo; extracted file set verified against
  the hatch sha256 manifest, **24/24 files OK** (target/ and the
  member-dir Cargo.lock excluded).
- **Gate 3 (host tree, primo via heavy broker, host pin
  nightly-2026-10-30):** fmt `-p lego` PASS · clippy `-p lego
  --release --all-targets -D warnings` PASS · cargo test
  --release `-p lego` **18/18** (6 + 9 + 3) — identical.
- **Gate 3b (consumer parity re-run, primo, broker cpu, estate
  full build `~/blender-full/5.3.0`, `--disable-autoexec`, folded
  tree's consumer + folded binary):** PASS — the folded binary
  regenerated fixture.obj, brick.obj, and placements.txt
  byte-identical to the consumer artefacts of record (sha256
  fixture `dbc84a5…`, brick `9b682518…`, placements `90079f13…`);
  Blender consumer verification: **7,100 placements → 7,100
  instances, max position error 1.1444091807533141e-07 (tol
  1e-4), per-instance UVs 7,100 compared / 0 mismatches, material
  BrickGridMat present** — identical to the report of record.
  Rerun report banked in-tree as
  `crates/lego/consumer/fold-rerun-report.json`.
- **Gate 4 (licence):** explicit `license = "GPL-3.0-or-later"`
  and `version = "0.1.0"` intact in the folded manifest; NO
  `license.workspace = true` / `version.workspace = true` (grep:
  no `workspace = true` anywhere in the crate manifest); grep
  over all host manifests finds lego named ONLY in the root
  members list and its own manifest — no dependency edge (X-2
  red line held).
- **Gate 5 (host spot-check):** `cargo check -p torogao-format`
  PASS (brokered, Finished dev profile).
- **Gate 6:** DECISION-OWED `lego-crate-repo-home` closed with
  the DECISION-RULED above, pointing at FOLD-MAPPING-STUDY.md §7
  and this fold; the same text is carried in-tree as RECORD.md
  in the fold commit.
- **Deviations:** none in shape or gates. The crate's
  `[profile.release]` is ignored by cargo for non-root members
  (warning observed, no gate impact — fold-2 precedent). The
  crate's own `rust-toolchain.toml` (nightly-2026-10-30, = host
  pin) travels with it (arc-primitive precedent). No broker
  admission refusals were hit; the broker was never bypassed.
- **Source removal:** the hatch source copy `lego-port/` was
  removed after all gates green (the move is a move).

## Provenance and scratch

The holding file was never modified: sha256
`9e352f6239f7d9b3ec9107e0a326c90a6e1933f6cdde2c8969aa217a3946b51c`
verified before and after the build. Measurement scripts are kept
at `lego-port/measurement/`; the primo measurement seat and hatch
/tmp scratch were deleted at task end.
