# CAMERA-TRACK-ADAPTER — tranche-2 #38 ADAPT record

Commission: Matt's ruling 2026-12-09 09:38 PT (WALK-RULINGS.md line 10).
Deliverable: an ADAPTER — Voodoo track export -> estate deterministic
camera clip — not a port of the BlenderDefender add-on. Crate:
`camera-track-adapter/` in this workspace (sibling of `blosm-port/`).
Use cases of record: (1) reference-footage camera moves as curve data
for the cross-medium animation pipeline; (2) composite / locked-3D
plates; (3) a decoder-pattern specimen for fathom's format-ingest
family.

## 1. Source item and mechanism findings

- Haul item: `io_voodoo_tracks.zip`, 48,793 B, sha256
  `c13f7efbe17fb6ebd09d5d6ea527d8983e2aac0d34f74543e04de44766b6f7ac`
  (intake RECORD line 133, CONFIRMED-ON-DISK; re-verified this lane).
  Add-on: `blenderdefender_io_voodoo_tracks` v1.0.8 (Blender Defender).
- **The add-on does not parse the track.** Its import operator
  textually patches exactly six lines (`replace_wrong_lines`: three
  `scene.objects.link(...)` modernisations; deletion of the
  `data.lens_unit = 'DEGREES'`, `data.dof_distance = 0.0` and
  `data.draw_size = 0.5` lines), then runs the patched script in a
  background Blender subprocess AND `exec()`s it in-process. The
  script itself creates and keys the camera.
- **Correction to the scoping language** (TRANCHE2-SCOPING item 38
  says the format is "decoded via bundled dictionary helpers"): the
  bundled dictionary (`functions/dict/dict.py`) is a char-substitution
  cipher table for the add-on's DONATION data file
  (`data.blenderdefender`), and `functions/blenderdefender_functions.py`
  is entirely the donation/licence system. Neither touches track data.
- **Correction to an early lane reading**: the forum specimen renders
  prologue assignments comma-chained on one line. That form is a
  Python SyntaxError (verified) and cannot be what the exporter
  emits — a compile error would prevent the whole script from
  running, yet the specimen's own thread shows a runtime error deep
  into execution. Genuine exports are one statement per line
  (verified in the genuine legacy specimen below, line 20:
  `o0001.link(c0001)` stands alone). The forum rendering replaced
  newlines with commas.

## 2. Format census — Voodoo 2.5x dialect (the adapter's dialect)

Specimen basis: a verbatim real export (blenderartists.org thread
"Voodoo to Blender 2.55 problem", created Mon Dec 20 18:33:23 2010)
cross-checked against the add-on's six patch strings (which are
ground-truth fragments of the real prologue) and against Blender's
own importer grammar (§4).

- Header: `## blender export (blender version 2.5x and higher)`,
  `## created by voodoo camera tracker - www.digilab.uni-hannover.de`,
  `## Creation date: <ctime>`, usage lines naming `voodoo_render_cam`
  and the `voodoo_scene` helper.
- Prologue: `scene = bpy.context.scene`; helper
  `dummy = bpy.data.objects.new('voodoo_scene', None)` with
  location (0,0,0), rotation_euler (-3.141593/2, 0, 0) — written as
  the expression `-3.141593/2`, the one expression form in the
  grammar — scale (0.2, 0.2, 0.2); camera data
  `bpy.data.cameras.new('voodoo_render_cam')` with
  `data.lens_unit = 'DEGREES'`; camera object with identity
  transform; static assignments `data.lens = 35.0`,
  `data.shift_x = 0.0`, `data.shift_y = 0.0`,
  `data.dof_distance = 0.0`, `data.clip_start = 0.1`,
  `data.clip_end = 1000.0`, `data.draw_size = 0.5`;
  `vcam.parent = dummy`; cloud mesh `voodoo_FP3D_cloud`, parented
  to the helper.
- Cloud section: per-vertex `verts.append((x, y, z))` lines, then
  `data.from_pydata(verts, [], [])`. (Shape settled by Blender's
  importer, §4 — its `.append` arm exists for exactly this.)
- `#Camera Parameters`: per frame — `scene.set_frame(N)` (N from 0,
  contiguous), `vcam.data.lens = <6-dp float>` (millimetres),
  `vcam.matrix_world = mathutils.Matrix([[r0],[r1],[r2],[r3]])`
  (four rows of four 6-dp floats; translation in row 4 — the
  tracker's row-vector layout), then keyframe_insert calls for
  location / scale / rotation_euler / lens.
- Variants the decoder accepts (each attested by Blender's
  importer): frame setting via `set_frame(N)`, `frame_set(N)`, or
  `scene.frame_current = N`; the matrix as a `mathutils.Matrix(...)`
  literal (possibly wrapped across lines) or as a
  `.matrix_world = ((...), ...)` tuple assignment.
- **Fields the export does NOT carry**: no frame rate (the emitter
  therefore requires `--rate` explicitly and refuses without it);
  no sensor size (the era's Blender default applies on import);
  `lens_unit = 'DEGREES'` is a display-unit artefact — values
  assigned to `.lens` are millimetres as written (the add-on
  deleting that line before execution corroborates). A variant
  assigning `data.angle` instead is refused by name
  (ADAPT-UNIT-ANGLE), never silently converted.
- Present but not carried into the clip: `dof_distance` and
  `draw_size` (legacy/display fields). The conversion report names
  them per file; nothing is dropped silently.

## 3. Format census — pre-2.5 dialect (recognised, refused)

Complete genuine specimen: `cammotion.py`, 1,560,403 B, 43,012
lines, sha256
`a0ced1e8bd44f9e8d2f97f92e348359807a2fa72058cab39570d80f9a49ae24c`
(fictionality.co.uk matchmoving tutorial; created Fri Jun 20
20:57:28 2008). Single-`#` header; `import Blender`; per-frame
cameras `cNNNN`/`oNNNN` with `setMatrix(Mathutils.Matrix(...))`
(same row-4 translation layout); an IPO-curves render camera
(rotation keys in old IPO units, value = rad x 18/pi — verified
literally in the file; 10-degree units, so the factor is correct
as written); NMesh feature points; the `voodoo_scene` helper with
SizeX/Y/Z = 0.2 and euler (-pi/2, 0, 0). Camera numbering base
varies between exports (c0001 here; c0000 in a 2004 excerpt) —
another reason frame numbers must come from frame statements,
never from object numbering. The BlenderDefender add-on cannot
import this dialect either (its patch table has no old-API
entries). The adapter recognises it and refuses by name
(ADAPT-DIALECT-LEGACY-VOODOO); decoding it is a separate dialect
module if ever commissioned.

## 4. Parity

**The haul holds no sample Voodoo track export** (workspace-wide
find: only the add-on zip itself). Parity therefore rests on
fixtures generated from this census, as the commission's fallback
clause provides — stated plainly. Two anchors are genuine: the
specimen fixture embeds the 2010 export's frames 0-1 verbatim
(lens + all 32 matrix numbers).

Reference decode: an independent Python re-implementation
(`tests/parity_check.py`) of Blender's own addons_contrib
importer `io_import_voodoo_camera.py` (Fazekas Laszlo, v0.8,
bl_info blender (2, 63, 0); copy read for this work sha256
`a617566e4ac28c171c6be4c8b920913eff9d984efc825159d296a945907f8d26`,
via the MARUI-PlugIn/BlenderXR mirror of the Blender tree). That
importer is the original's pure decode path: it processes the
script as text, never executes it. (Replication detail: the
original iterates `readlines()` with newlines kept and its slice
arithmetic depends on it; the replica does the same.)

Result: **PARITY PASS** — on both fixtures (specimen frames,
synthetic 5-frame), per-frame lens and all 16 matrix elements and
all cloud vertices are EXACTLY equal between the reference decode
and the Rust decoder (both parse the same decimal text to the
same doubles; the comparison is exact, not tolerance-based).

Named asymmetries (differences, not smoothed over):
- Helper + statics: the reference importer hard-codes them (it
  creates the helper and camera defaults itself and never reads
  the prologue). The adapter reads them from the file. On genuine
  exports the values agree (the exporter's constants are the same
  constants); the synthetic fixture deliberately uses non-default
  statics (shift_x 0.01, clip_end 500.0) and the adapter carries
  the file's values — parity-or-better, by reading more of the
  export than the original did.
- Multi-line Matrix literals: the reference is line-based and
  would misread a wrapped literal; the adapter balances brackets
  across lines. Genuine exports keep the literal on one line.
- The BlenderDefender add-on (the haul item) has no decode path
  to compare against — it executes the script. Its six patch
  strings were used as prologue ground truth instead (§1).

Matrix-convention note: the emitted clip decomposes the world
matrix under the authored (row-vector, translation-in-row-4)
layout — the reading under which the per-frame translations form
the camera path and the reading the Blender 2.4x pipeline the
format was authored for used. A Blender-side probe measuring how
modern mathutils (5.x) decomposes the same assignment was written
and hash-pinned on primo (`/tmp/voodoo_probe.py`, sha256
`48cee891e638b51e54d5461d926fba6918a1932d272676e9ceb2df77b99517b5`)
but could not be run during this lane: the primo broker's CPU
class lock was held continuously (GeoFunc sampler) and every
broker attempt was refused — never bypassed. Re-run when the
class frees:
`primo-heavy-broker.sh run --class cpu --peak-gb 4 -- /home/phaedrus/.cache/cas_blender/blender-5.0.1-linux-x64/blender --background --factory-startup -noaudio --python /tmp/voodoo_probe.py`.
The pure-decode parity above does not depend on it; it settles
only how modern Blender's exec-route import compares with the
authored track, and any divergence it finds belongs in an
addendum to this record. (Side observation: the `custom.blender`
connector's pinned path `~/.cache/azoth/blender-official/blender-5.3.0-linux-x64/blender`
does not exist on primo; live builds are
`~/blender-full/5.3.0/blender` and
`~/.cache/cas_blender/blender-5.0.1-linux-x64/blender`.)

## 5. Design

- **Dialect seam** (`src/dialect.rs`): trait `Dialect`
  {name, sniff, decode} -> IR (`src/track.rs`); a registry;
  `decode_auto` refuses unknown text and the legacy dialect by
  name. The emitter consumes only the IR. `tests/seam.rs` proves
  the seam with a toy CSV dialect emitting through the untouched
  emitter. A Blender movie-clip dialect or COLMAP dialect is one
  new module + one registry line.
- **Clip target**: torogao-motion-clip/2, emitted frozen. The
  canonical writer + SHA-256 are reimplemented zero-dependency
  from torogao-format's `jsonfmt` (the format owner of record);
  conformance is gated against torogao's own golden vectors (§6).
- **Recorded minimal extension** — a hierarchy convention, not a
  format fork: motion-clip/2 names a hierarchy hash without
  formalising the hierarchy document, so the adapter defines one:
  `camera-track-adapter/hierarchy/1`, a single joint named
  `camera` (no parent); `rig` = SHA-256 of its canonical bytes
  (`4310dd880ee2b0dde9147edc6aacc344a5c616bd3b0826114c330a0907184a59`).
  Channels: joint camera translation/rotation/scale (world
  transform, decomposed per §4), parameter `lens` keyed per
  frame, and the static intrinsics as parameter channels
  (`shift_x`, `shift_y`, `clip_start`, `clip_end`) with a single
  step key at range start. Segment interp is `linear`, final key
  `step`, per the format's segment model.
- **Cloud scope decision**: the FP3D cloud is decoded and
  censused (vertex list + canonical SHA-256 in the conversion
  report) but not embedded — motion-clip/2 has no mesh payload.
  Named here, not silently dropped.
- **Freeze band, measured**: specimen conversion's maximum
  reconstruction error (written matrix vs matrix recomposed from
  the emitted translation/quaternion/scale) is
  3.48093017753930978e-07 < 1e-6, so the clip honestly claims the
  estate's `tier2-1e-6` band. The band is computed per conversion,
  never assumed.
- **Refusals are typed and named** (ADAPT-* codes): truncated
  matrix, missing/duplicate/non-monotonic/negative frames,
  missing lens or matrix in a frame, non-finite or non-positive
  numbers, non-affine matrix, reflection or zero-axis
  decomposition, angle-unit variant, legacy dialect, unknown
  dialect. The decoder never guesses a unit, never invents a
  frame, never repairs silently.

## 6. Gates (all run on hatch, toolchain nightly-2026-10-30 per
the crate's rust-toolchain.toml; T-B matrix Rust row: rustfmt +
clippy + rust-analyzer of record)

- `cargo fmt --check`: CLEAN.
- `cargo clippy --all-targets`: 0 warnings, 0 errors.
- `cargo test`: **21 passed, 0 failed** — 7 unit (SHA-256
  published vectors incl. torogao's `{}` anchor; the format
  writer's 9 measured float pairs; decomposition round trips
  under both conventions; reflection refusal), 9 adversarial
  (one per refusal class above), 2 validation (specimen verbatim
  decode; synthetic track vs independently computed Python ground
  truth, translation/lens <= 2e-6, quaternion |dot| > 1 - 1e-5),
  1 golden conformance, 1 determinism, 1 seam.
- **Golden conformance**: all five torogao-format golden vectors
  (copied verbatim into `tests/golden/`; sha256: minimal
  `b657e188…`, loop-hold `eb7cc58f…`, fac `6f31df95…`, pose
  `ec44a301…`, shader `8d8431ff…`) reproduce their recorded
  freeze hashes under this crate's canonical writer + SHA-256.
- **Format-owner validation**: clips emitted from both fixtures
  pass torogao's own `motion-clip-check` (built from the torogao
  mirror): specimen — `OK … channels=8 keys=12 freeze=2855c2068abef9b61f209db638739fc07ff3fb61ba656f82875fa30528db5091`;
  synthetic — `OK … channels=8 keys=24 freeze=c1955221e82240c7c75ee985e683309f31fd596226537b56f90e0ac4d7b68334`.
- **Determinism**: two CLI conversions of the specimen fixture
  are byte-identical (test), and `convert` without `--rate`
  exits 2 and writes nothing.

## 7. State and remainders

- Crate home: `camera-track-adapter/` in this workspace, local
  git repo (pattern of `blosm-port/`), local commit only, no push.
- DECISION-OWED: id=camera-track-adapter-repo-home — the crate's
  repository home (qompassai org? an existing repo?) is Matt's to
  name; not invented here.
- DECISION-RULED (2026-12-10): id=camera-track-adapter-repo-home
  → torogao, in-tree standalone (T-standalone, accel shape), per
  FOLD-MAPPING-STUDY.md §2 and the fold record in §8 below. The
  crate lives at `crates/camera-track-adapter/` in the torogao
  tree, excluded from the root workspace, carrying its own
  [workspace], LICENSE, and gate runs; it never links
  torogao-format.
- The probe addendum (§4) is owed when the broker CPU class
  frees; the probe script and command are recorded there.
- Gumroad disposition: the source zip (`io_voodoo_tracks.zip`)
  is now redundant as a decode reference — this record + the
  fixtures carry the format. Per the intake disposition rule it
  is deletable; the file sits in a shared browser-download
  staging dir, so the deletion itself is flagged to the parent
  rather than executed from this lane.
- Scratch: `/tmp/voodoo-lane/` (add-on extract, specimens, probe)
  removed at task end; the specimen citations + hashes above are
  the durable evidence.

## 8. Fold record — fold 6: camera-track-adapter → torogao (2026-12-10)

- **Shape:** T-standalone (FOLD-MAPPING-STUDY.md §2, accel
  shape). Crate landed at `crates/camera-track-adapter/` in a
  fresh worktree of the primo torogao mirror
  (`~/.local/share/pax/fold-camera-track-20261209/wt`), branch
  `pax/fold-camera-track-adapter-20261209`, off main `ba24cf72`.
  Root manifest: the crate was added to `exclude` with a
  likewise-standalone-gated comment; the crate's own manifest
  gained an explicit `[workspace]` table; it keeps its own
  `rust-toolchain.toml` (nightly-2026-10-30 = host pin) and its
  own `Cargo.lock`. Local commit only, NO push.
- **Gate 1 (in place, hatch, nightly-2026-10-30):** PASS of
  record (§6): fmt clean, clippy clean, cargo test 21/21. Not
  re-run by the fold lane (banked by the coordinator).
- **Gate 2 (move):** staged hatch→primo by tarball, sha256
  `b231e18b6403a20f504e8b9bf97974f3106ab6d4d651f09803218e65d8135b95`,
  checksum-verified on primo; the extracted file set verified
  against the hatch sha256 manifest, 37/37 files OK (target/
  and .git excluded). A canonical GPL-3.0 LICENSE file was added
  in-tree (the source crate carried none as a file; the manifest
  field was the licence of record): sha256
  `fb981668c18a279e285fc4d83fba1e836cc84dd4daa73c9697d3cfd2d8aca6e0`,
  copied from the landed arc-primitive fold.
- **Gate 3 (host tree, primo via heavy broker, host pin
  nightly-2026-10-30):** fmt --check PASS; clippy --all-targets
  `-D warnings` PASS; cargo test **21/21** (7 unit, 9
  adversarial, 2 validation, 1 golden conformance, 1
  determinism, 1 seam) — identical to Gate 1. Golden conformance
  ran in-tree (`golden_freeze_hashes_reproduce` ok). Special
  gates: `motion-clip-check` built from the host worktree
  (`cargo build -p torogao-format --bin motion-clip-check`) and
  run against clips emitted in-tree by the folded CLI —
  specimen (--rate 24/1): `OK … channels=8 keys=12
  freeze=2855c2068abef9b61f209db638739fc07ff3fb61ba656f82875fa30528db5091`;
  synthetic (--rate 30000/1001): `OK … channels=8 keys=24
  freeze=c1955221e82240c7c75ee985e683309f31fd596226537b56f90e0ac4d7b68334`
  — both exactly the §6 verdicts. (The §6 synthetic rate was not
  recorded; 30000/1001 was recovered by exact freeze-hash match
  against the §6 value and is recorded here.) CLI twin-run of
  the specimen conversion in-tree: byte-identical (also covered
  by the battery's determinism test).
- **Gate 4 (licence):** the folded manifest carries explicit
  `license = "GPL-3.0-or-later"` and `version = "0.1.0"`; NO
  `license.workspace = true` / `version.workspace = true`
  (grep: none); grep over all host manifests finds
  camera-track-adapter named ONLY in the root manifest's
  comment + `exclude` entry — no dependency edge into the crate
  from any torogao crate, and the crate is not in root
  `members`.
- **Gate 5 (host spot-check):** `cargo check -p torogao-format`
  PASS (brokered, non-interference).
- **Gate 6:** DECISION-OWED `camera-track-adapter-repo-home`
  closed with the DECISION-RULED in §7 above and in the in-tree
  RECORD.md.
- **Deviations:** none in shape or gates. Broker CPU-class
  contention (fairness aged-waiter refusals and one MemAvailable
  admission refusal) delayed gates 3 and 5 across many rc=3
  wait-and-retry cycles; the broker was never bypassed.
- **Source removal:** the hatch source copy
  (`gumroad-extraction-decisions-20261209/camera-track-adapter/`)
  removed after all gates green (the move is a move).
