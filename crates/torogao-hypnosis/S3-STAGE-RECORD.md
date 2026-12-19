# S3 stage record - Hypnosis Master build (seat record set)

Stage: S3 - Characters and world (BUILD-PLAN section S3).
Branch: `pax/hypnosis-master-build-20261219`. Gate: **PASS**.
Owner clearance of record: 2026-12-19 08:57 PT ("Go ahead - build
S3 in that worktree"), naming this worktree and stage. Branch not
pushed; no main landing.

## Gate results (all from real run artefacts)

Battery: `crates/torogao-hypnosis-core/tests/s3_gate.rs`, 9 tests,
all passing (`gate-s3.log`, `gate-s3-tests-full.log` in this seat).

1. **Characters assemble and present: PASS.** All 21 ConfNPC rows
   + the DESIGN section 2 Mary row (`TeacherMary`, built in
   `characters::mary_character_row` from the seat's
   `mary_proposed_row`: censused ChatNode `ChatTecherMary`,
   ControllerSexy `TeacherSEX`, ClothUp `ClothMary`; template
   meters MaxCMDu 80 / MaxHGDu 10 per DESIGN Q4) assemble into
   12-slot part assemblies and present - 22/22, distinct
   presentation hashes 22/22, twin assemblies byte-identical.
   Part IDs are asset-name keys, not table foreign keys: the
   dangling set (non-empty parts resolving in no wardrobe key
   set, incl. Glass, which has no wardrobe table) reconciles
   set-equal with the seat census: **48/48** (Body 20, Hair 14,
   ClothUp 7, Glass 3, Shoes 2, BodySkin 1, Ear 1). Mary's
   ClothMary resolves; she contributes no dangling slot.
2. **Traversal: PASS.** Combined edge set (table + graph + hub)
   reaches **22/22 rooms, 21/21 city locations** from MainCity.
   The known trap is reproduced, not papered over: the seat's
   own undirected-adjacency BFS over table edges reaches
   (10, 0); directed table edges reach (7, 0); directed
   table+graph reach (7, 0) - graph edges duplicate table edges
   or name non-ConfRoom endpoints (the Floor3 pair, recorded in
   `World.dangling` with the 3 unresolved entrances). The
   remaining reach is the config-side city layer: the source's
   own world-edges note states MainCity has no outgoing graph
   edges and city exits run through the city-place UI, so the
   build binds MainCity as hub to every room (via its NodeChat)
   and every city location. That binding is authored over
   censused config and is labelled `EdgeKind::CityHub` in code -
   it is not a recovered source edge.
3. **Census reconciliation: PASS.** Build tables vs CENSUS.md:
   ConfNPC 21, ConfCloth 41, ConfFace 26, ConfRoom 22, ConfCity
   21, ConfDoor 7, ConfDoorEntrance 22, ConfPlace 5,
   ConfAchievement 24, ConfCharLike 4, ConfChatKeyWord 16 - all
   AGREE. All 13 ADAPT systems (A1-A13) carry a named build
   surface in `census::ADAPT_SYSTEMS`, asserted present. The
   dead `ConfNPCEvent` table (X5) is absent by name from both
   source trees (`torogao-hypnosis-core/src`,
   `torogao-hypnosis/src`) - the gate test names it and scans
   for it; the shipped surface does not contain it. (The S0
   data ingest file `data/conf/ConfNPCEvent.json` remains on
   disk as extraction evidence, unread by any build surface -
   same status as other un-consumed Conf tables.)

Side-systems battery (A13): achievements complete once at
MaxCount and grant once; keyword flags refuse type mismatches
by name and set under their censused types (BaseInfo /
DayLifeInfo / InvestInfo / RelationShip); all 4 CharLike rows
carry CompleteTask S2:S3:S4; state checksum twin-identical.

## Whole-branch state after S3

Four programme crates (torogao-dialogue, torogao-scene-spec,
torogao-hypnosis-core, torogao-hypnosis): **130 passed / 0
failed** (was 116; +14 S3: s3_gate 9, characters 1, navigation 1,
census 1, side_systems 2). `cargo check --all-targets` PASS;
clippy `--all-targets -D warnings` zero; `cargo fmt --check`
clean for the programme crates (gate-integration.sh scope).
Note: `cargo fmt --all` over the whole torogao workspace shows
pre-existing drift in unrelated crates on this branch; an
accidental workspace-wide fmt run during this stage was
reverted file-by-file so the S3 commit touches only S3 files.

## Data banked in the title crate (regular copies, hash-verified)

- `crates/torogao-hypnosis/data/characters/s3-character-data.json`
  sha256 7f9d70db79d6134a224a4e8cb284f6b740ac9308c058edd55f6a9f5f203ddf7f
- `crates/torogao-hypnosis/data/world/s3-world-data.json`
  sha256 abfe825ccb6bdb528792315a8992361e993ae174998b8034e6546e14b8323341
- `crates/torogao-hypnosis/data/world/world-edges.json`
  sha256 3cd3688ac49737140f48432d44c13fe2c397a793243e749014f431fd93e20638

Each byte-identical to its build-seat source of the same name.

## Unblocks

S3 was the last blocked stage: the S7 scripted full playthrough
(day-30 BigEndTalk x 3 heroines) can now run; programme log ->
fold-back gate -> E-21 removal remain in charter order and are
not part of this stage.
