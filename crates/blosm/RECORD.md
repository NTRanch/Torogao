# Blosm Rust Port — Record

Tranche-2 item #32. ADAPT ruled 2026-12-09 06:59 PT; source read
completed 07:00 PT (`../BLOSM-READ.md`, the source of record for
every behaviour below); port commissioned 2026-12-09 07:08 PT.
Built 2026-12-09 on hatch under the toolchain of record
(`nightly-2026-10-30`, matching torogao's pin). Local commits only;
no push, no repo creation (Owner acts).

## Owner rulings carried into this build

**Standing requirement (Matt, 2026-12-09 06:59 PT):** code
adaptations are ported to Rust, gated on parity-or-better tests
against the Python original's behaviour as recorded in the read.

**OWNER STEERING 1 (Matt, 2026-12-09 07:10 PT):** Blosm is adapted
INTO the estate's game-making/animation tooling as a native
capability — NOT a Blender bridge. Primary consumer = estate
level-construction/environment tooling (lumen/torogao/meister);
primary outputs = estate-side scene/level data; the Blender/BMesh
sink demotes to ONE optional export target behind the trait
boundary, equal in rank to any other sink; no design decision
shaped by "what Blender needs" at the expense of the estate-native
shape. Parity fixtures + pure-module core unchanged.

**OWNER STEERING 2 (Matt, 2026-12-09 07:12 PT):** refines steering
1, does not replace it. ALSO shape properly for Blender: the
Blender side is a FIRST-CLASS adapter — import AND export —
designed against Blender's actual data expectations (BMesh
topology, object/collection structure, units/axes conventions as
BLOSM-READ records them), not a minimal stub. Round-trip fixtures
added to the gate set: estate model → Blender-shaped output →
re-import → equality on the fixture set (geometry facts the read
pins), alongside the Python-parity fixtures. Where estate-native
and Blender shapes genuinely conflict, the estate shape wins and
the adapter absorbs the conversion — that conversion logic is the
adapter's job, tested as such.

## The estate representation (steering 1, identification + justification)

The estate's composing level format is **`level-record/1`**
(design of record: `~/workspace/level-record-design-20261201/DESIGN.md`;
skill: `local-level-construction`). A level composes frozen
packages by hash; its **set anchor profile** places pieces of a
frozen **`env-set/1`** package by `{space: "set", piece, point,
offset}` — named piece, named anchor point on it, offset in
metres. The skill's census states the gap plainly: the 3D set
profile is *paper* — no `env-set/1` set has ever been built and
frozen. Route E's `environment-package/1` is visual-only 2D bands
and cannot carry this geometry.

**Decision:** the crate emits `env-set/1` packages — named pieces
of indexed geometry (positions, face loops, edge lists), each
piece carrying named anchor points (every piece declares an
`origin` anchor), a layer id, and the source element's tags — as
deterministic JSON (`pieces.json`) plus a SHA-256 manifest
(`env-set-manifest/1`), the hash-pinned shape `level-record/1`
freezes and composes. **This port is `env-set/1`'s first geometry
producer.** Geometry lives in the projected TM frame (x east,
y north, z up, metres — the frame the read pins in §4.7), which is
also the frame torogao-render3d's glTF-shaped `Model` consumes
after its own axis map, so no estate consumer needs a conversion
the read does not already define.

Per the level-record independence rule, lumen-side and
torogao-side loaders are separate implementations of the schema —
so the crate **depends on no estate crate**; it emits
schema-shaped data itself (zero dependencies in total).

**First integration:** the `blosm` CLI in this crate (`import` and
`terrain` commands) producing freezable env-set packages from OSM
files and SRTM tiles. It is the surface a level-construction lane
drives today; embedding the library into lumen/meister tooling is
the named follow-on, not part of this tranche.

## What was built

Single zero-dependency Rust crate `blosm` 0.1.0, edition 2024,
`#![forbid(unsafe_code)]`, GPL-3.0-or-later, ~7,450 lines including
tests. The read's eight pure modules (§7.1), 1:1:

| Read module | Crate module | Contents |
|---|---|---|
| osm-record | `osm_record` + `pbf` | XML streaming reader; PBF reader with hand-rolled bounded DEFLATE; snapshot ordering |
| osm-model | `osm_model` | record types, way validity (§4.2), TM projection (§4.3), multipolygon stitching (§4.5) |
| osm-select | `osm_select` | staging store + merge rules, bounds selection (§4.4) |
| osm-dispatch | `osm_dispatch` | the ordered condition table as data (§4.6) |
| osm-geometry | `osm_geometry` | polygon/linestring facts, building height chain (§4.8) |
| terrain-grid | `terrain_grid` | SRTM grid assembly, seam stitching (§5) |
| tiles-core | `tiles_core` | ECEF, overlap tests, LOD traversal (§6) |
| tiles-place | `tiles_place` | RTC, centre composition, re-basing (§6.5) |

Plus the estate surface the steerings required: `set_package`
(the `env-set/1` model + `GeometrySink` trait + package sink),
`pipeline` (records → package), `blender` (the first-class
adapter), `hash`/`json` (deterministic serialisation), and
`src/bin/blosm.rs` (the CLI).

**The Blender adapter (steering 2)** shapes data the way Blender
receives it per the read (§4.7): objects named for pieces, grouped
into collections by layer, one material per layer id, tags as
custom properties, object location = the piece origin (geometry
kept in world coordinates, exactly the original's
origin-at-scene-origin convention). The one genuine shape conflict
is the polygon fill: the estate model delegates fill (§4.5), BMesh
needs explicit faces — the adapter absorbs it: a single ring stays
one ngon loop (the original's own BMesh handoff); a ring set is
triangulated adapter-side (bridge + ear-clipping) and that
conversion is what the round-trip fixtures test. Import reverses
the mapping. The bpy host script that consumes `scene_json`
(`blosm-blender-scene/1`) is the named boundary — no bpy work in
this tranche, per the commission.

## Non-inheritance compliance (from the read, §8 + commission)

- **No unverified TLS**: the crate has no network code at all; the
  Python's unverified-context tileset download is not inherited.
- **pygeos / bpypolyskel not ported** (dead weight per the read).
- **The incomplete box-overlap test**: implemented as described
  (parity), with the correct 15-axis SAT beside it as the named
  better-than-parity allowance — see the G-4 note below.
- **Determinism tightening (named)**: the Python's building
  level/roof defaults are random draws; the port takes them as
  explicit inputs (`HeightDefaults`). A missing default is a typed
  refusal, never a silent draw.
- **Contract tightening (named)**: terrain decimation that does
  not divide the tile size is refused (`BadDecimation`); the
  Python silently misaligns.
- **Clean-room**: re-authored from `BLOSM-READ.md` + fixtures; no
  Python code was copied. Provenance: Blosm 2.9.0, prochitecture,
  GPL-3.0-or-later; the payload census and licence facts are in
  the read (§1, §8).

## Gates (all run on hatch, pinned toolchain, 2026-12-09)

- `cargo test`: **72 passed / 0 failed** — parity fixtures 33,
  Blender round-trip fixtures 6, adversarial 33. Validation 39 /
  adversarial 33 (54%/46%, the estate 50/50 split as close as the
  fixture set divides).
- Parity coverage against the read §7.3: P-1 (projection, 1e-6 rel
  tol), V-1…V-5, S-1…S-4, B-1…B-5, H-1…H-7, T-1…T-4, G-1…G-5 —
  every fixture the read names, with its literal expected values.
- Round-trip fixtures RT-1…RT-5 + scene structure: building solid,
  multipolygon-with-hole (filled area 384 = 400 − 16 exactly),
  linestring edges, terrain grid, single-ring ngon preserved.
- `cargo clippy --all-targets`: **0 warnings** (three deliberate
  API-shape choices carry named `#[allow]`s with reasons in code).
- `cargo fmt --check`: clean. `cargo build --release`: clean.
- CLI smoke, end to end: a 14-record OSM town (building h=12, a
  residential way, a water polygon) → 3 pieces + manifest
  (sha256 `5678ae4b…`); a synthetic SRTM tile → 3×3 terrain grid,
  `height_offset` −100 = −min post, per §5.2.

### G-4 note (honesty of record)

The read calls the Python's box test "provably incomplete (not
full SAT)". Implemented at the read's level of detail (bounding-
sphere reject + vertex containment + edge crossing as
segment-vs-box), the parity test proved **empirically
indistinguishable from SAT**: a scratch search over 400,000
randomised OBB pairs (two distributions, one rod-like) found zero
SAT-only and zero parity-only divergences. Geometric analysis
agrees: for convex boxes, positive-volume interpenetration always
yields a vertex inside or an edge piercing a face. The Python's
incompleteness therefore lives in its crossing-test internals,
below the read's depth. The fixture pins what the read pins (the
region leg exactly: heights ignored; parity/SAT agreement on plain
overlaps), SAT ships as the stronger test, and **no SAT-only box
case is claimed** — none was demonstrated. The scratch search was
deleted after running; its result is recorded here.

## Residuals and follow-ons

- **Roof shapes beyond flat** (read residual (b)): heights resolve
  for all 12 shapes; generation is flat-only this tranche, and a
  non-flat shape refuses *by name*. Each further shape is one
  short S-priced source read at port time.
- **Building relations**: footprint + `building:part` association
  (§4.6/§4.8) is beyond this tranche; the pipeline states so rather
  than guessing part membership.
- **Blender fill, multi-outer multipolygons**: the adapter treats
  the first face loop as the outer ring (containment is never
  checked in the original either, §4.5); a multi-outer fill is a
  follow-on.
- **Filtered/regional PBF internals** were read at contract level
  only (read residual (a)); the reader covers the standard
  Geofabrik-shaped stream the fixtures pin.
- **Roads as curves with asset bevel profiles, BVH terrain
  draping, glTF tile import, the bpy host script**: the named
  adapter surface (§7.2), behind the trait boundary, not in this
  tranche.
- **Terrain CLI gzip**: the bin carries a minimal `.hgt.gz` reader
  on the crate's bounded inflate; the library takes posts through
  the `TileSource` trait.
- DECISION-OWED: id=blosm-repo-home | question=repo creation/home for the blosm crate (qompassai vs the decisions workspace) once the port is accepted | cost=Owner act; the crate sits in the decisions workspace until ruled | evidence=this record + the tranche-2 walk rulings in WALK-RULINGS.md | recommendation=qompassai/blosm-port (name to be checked free before creation) on acceptance of this tranche.
- DECISION-OWED: id=blosm-level-integration | question=which estate surface embeds the library first (lumen tooling vs meister) when a level first composes an env-set package | cost=one integration lane | evidence=level-record/1 set profile is paper until a consumer composes one | recommendation=whichever title reaches level composition first drives it; the CLI covers production until then.
- DECISION-RULED: id=blosm-repo-home | ruled 2026-12-10 | the crate folds into torogao as a T-standalone (accel shape) at `crates/blosm` — root workspace `exclude` entry with a likewise-standalone-gated comment; the crate keeps its own `[workspace]` table, `rust-toolchain.toml` (nightly-2026-10-30, the host pin) and `Cargo.lock`, and gains a canonical GPL-3.0 LICENSE file — per FOLD-MAPPING-STUDY.md §1 and fold 9 in FOLDS.md (lane seat: primo `~/.local/share/pax/fold-blosm-20261210/`, branch `pax/fold-blosm-20261210`). The qompassai/blosm-port repo recommendation in the DECISION-OWED line above is superseded by this ruling. DECISION-OWED `blosm-level-integration` remains OWED and untouched.

## Fold record — fold 9: blosm → torogao (T-standalone), 2026-12-10

- **Shape:** T-standalone (FOLD-MAPPING-STUDY.md §1, accel
  shape). Crate landed at `crates/blosm/` in a fresh worktree
  of the primo torogao mirror
  (`~/.local/share/pax/fold-blosm-20261210/wt`), branch
  `pax/fold-blosm-20261210`, off main `ba24cf72` (verified
  firsthand; the mirror's main checkout sits on another branch
  with unrelated dirt, untouched). Root manifest: crate added
  to `exclude` with a likewise-standalone-gated comment; the
  crate's own manifest gained an explicit `[workspace]` table;
  it keeps its own `rust-toolchain.toml` (nightly-2026-10-30 =
  host pin) and its own `Cargo.lock`. Canonical GPL-3.0 LICENSE
  added in-tree (source carried none as a file): sha256
  `fb981668…a6e0`, copied from the landed arc-primitive fold.
- **Source state (hatch audit, firsthand):** local git repo,
  branch `master`, HEAD `fa4b807`, working tree clean; manifest
  explicit `license = "GPL-3.0-or-later"` / `version = "0.1.0"`,
  no `[workspace]` table, no LICENSE file.
- **Gate 1 (in place, hatch, pin nightly-2026-10-30):** fmt
  PASS · clippy `-D warnings` PASS · cargo test **72 passed /
  0 failed** (parity 33, Blender round-trip 6, adversarial 33)
  — identical to this record's gates of record. (Hatch's
  sccache Redis backend refuses connections; the battery ran
  with `RUSTC_WRAPPER=` per the hatch toolchain note of
  record.)
- **Gate 2 (move):** tarball sha256 `1d240dd1…629d5`,
  checksum-verified on primo; extracted file set verified
  against the hatch sha256 manifest, **25/25 files OK**
  (target/ and .git excluded).
- **Gate 3 (host tree, primo via heavy broker, host pin
  nightly-2026-10-30):** fmt PASS · clippy `-D warnings` PASS
  · cargo test **72 passed / 0 failed** (33 + 6 + 33) —
  identical to Gate 1.
- **Gate 3 special (a) — CLI smoke (folded release CLI,
  brokered):** PASS. `import` on the tests' verbatim OSM
  fixture (tests/parity.rs `xml_reader_stream`): 5 records →
  1 piece (`road:residential/10`), rc=0, with the crate's own
  named warning for that fixture's open multipolygon chain.
  `import` on a 13-record town (building height=12, residential
  way, water polygon — the build record's smoke shape): 3
  pieces (`building/10`, `road:residential/11`, `water/12`),
  rc=0, manifest sha256 `3c38fddd…e865`. `terrain` on a
  synthetic SRTM tile (N52E013): 7×7 grid, 49 vertices, 36
  faces, `height_offset` −100 = −min post per §5.2, rc=0. All
  three packages: format `env-set-manifest/1`, and each
  `pieces.json` sha256 matches the hash recorded in its
  `manifest.json`.
- **Gate 3 special (b) — env-set cross-check: FAIL, named
  plainly.** The host tree's only env-set loader is
  `torogao-render3d`'s `load_env_scene` (the `env-still`
  binary's route). Positive control: the loader accepts its
  own test document (`env: test.room (2 pieces)`). Fed the
  folded crate's emitted `pieces.json` (town and terrain
  packages alike), the loader refuses: `document error:
  env-set: document does not parse: unknown field 'layer',
  expected one of 'name', 'shape', 'position', 'rotation_deg',
  'scale', 'tube_ratio', 'material', 'toon', 'frames'`. Cause,
  verified firsthand on both sides: two divergent schemas
  share the format string `env-set/1` — blosm emits the
  level-record/1 package profile (geometry pieces with
  layer/positions/faces/edges/anchors + `env-set-manifest/1`),
  while render3d's loader takes the Route E document profile
  (render/camera/lights + procedural-primitive piece specs,
  `deny_unknown_fields`). The fold does not depend on this
  (the crate links no estate crate by design); reconciling
  the two profiles is integration work under DECISION-OWED
  `blosm-level-integration`, which stays OWED — this finding
  is evidence for it. No adapter was improvised in this lane.
- **Gate 4 (licence):** explicit `license = "GPL-3.0-or-later"`
  and `version = "0.1.0"` intact; NO `license.workspace = true`
  / `version.workspace = true`; grep over all host manifests
  finds blosm named ONLY in the root manifest's comment +
  `exclude` entry — no dependency edge, not in root `members`
  (X-2 red line held).
- **Gate 5 (host spot-check):** `cargo check -p torogao-format`
  PASS (brokered; admitted after nine rc=3 wait-and-retry cycles under sibling-lane CPU contention).
- **Gate 6:** DECISION-OWED `blosm-repo-home` closed with the
  DECISION-RULED line above (2026-12-10), pointing at
  FOLD-MAPPING-STUDY.md §1 and this fold. DECISION-OWED
  `blosm-level-integration` remains OWED and untouched.
- **Deviations:** the Gate 3(b) cross-check failure above is
  the one deviation; it is a pre-existing schema divergence
  between two estate `env-set/1` profiles, surfaced — not
  caused — by this fold. Broker CPU-class contention (the
  sibling lego fold lane) caused rc=3 wait-and-retry cycles
  on the special-gates and spot-check runs; the broker was
  never bypassed.
- **Source removal:** the hatch source copy `blosm-port/` is
  removed after all gates complete (the move is a move).
