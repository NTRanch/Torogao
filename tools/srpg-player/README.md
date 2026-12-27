# srpg-player

A clean-room SRPG Studio player for the estate's remake work, in
two layers (G-T4, 2026-12-27). All code is estate-authored in
torogao's tree, written from the format's primary sources (RFC
1321, RFC 2268) and fathom's `srpg_studio.rs` census of the class.

## Layer 1: the container

Loads a real extracted SRPG Studio game tree and censuses it:

- `environment.evs` — the stored buffer's first 16 bytes are
  XOR-unmasked, then the whole buffer is RC2-CBC-decrypted (key =
  MD5 of `"_du"` in UTF-16LE, effective length 128, zero IV). The
  plaintext opens `SUPO` and carries the resource key at bytes
  16..32.
- `data.dts` — the SDTS header (168 bytes), the JS script section
  (272 scripts in the worked title, ending exactly at the project
  offset), and the Project.srpgs tail: RC4 under MD5 of the first
  8 bytes of UTF-16LE `"_dynamic"`. The blob's frame tiles exactly
  (80-byte head + string-directory body + terminal (100, id) index
  table), and its first 16 bytes cross-verify the EVS resource key.
- `runtime.rts` — the SRTS section/record grammar (u32 directory,
  per-record UTF-16 names and sub-payload tables tiling each record
  exactly). The parsed PNG sub-payload count is cross-checked
  against an independent signature carve; both must agree.
- `language.dat` — RC2-CBC with PKCS#7 validation; the string-table
  record walk must consume the buffer exactly with zero length
  mismatches.
- `.srk` resources anywhere under the tree — RC4 under MD5 of the
  resource key; recognised payload magics are counted.

```
srpg-player --content <tree dir> --census
```

The crypto is pinned three ways: the RFC vectors, the estate's
independent seat vectors (generated with PyCryptodome during the
worked title's RE), and the real tree's own cross-checks (the
project tail's resource-key match, the language table's exact
termination, the PNG parse/carve agreement).

## Layer 2: the tactics core

Implements the combat formula layer measured from the worked
title's own script corpus (the title RE record §3): pow−def with
physical/magic defense selection; the effective bonus rescaling
only the weapon component; halving after defense (negated by
HalveAttackBreak); crit multiplying after halving; NOGUARD;
HPMINIMUM (the damage routine's −1 sentinel — the blow lands for
its rolled damage but never reduces the target below 1 HP); hit −
avoid clamped to [0, 100] with the 99 cap against immortal
targets; pursuit when the agility gap meets the round-difference
parameter; sign-preserving growth rolls (floor(n/100) guaranteed
plus a Bernoulli remainder); EXP baseline 100; the Dominate /
Bypass (defense × 0.5, halves round up) / drunk overrides; typed
damage items; wand recovery at floor(Mag/3) with SPECIFY and
missing-HP caps; and the durability sell-price rule.

Battles are driven by verb scripts over data packs: `status`,
`map`, `move`, `attack`, `item`, `wait`, `end` (runs the enemy
phase), `save` / `load`, and `assert-*` verbs. One seeded
xorshift64* stream with a fixed per-strike draw order (hit, crit,
drunk, Dominate invocation) makes every run reproducible; a
transcript is byte-identical across twin runs. The enemy phase
follows the worked title's rebuilt build: fort healing at
activation, attack from the current position when a target is in
range, commanders hold their ground, other units move over the
reachable set minimising (distance to the nearest player, move
cost, x, y). The enemy target pick — nearest, then weakest, then
roster order among in-range targets — is this player's stated
choice; the title's AI internals are not recovered.

## The Dominant Tale pack

`packs/dominant-tale.json` re-expresses the estate's rebuilt
Dominant Tale build of record (party, both chapters, weapons,
skills) as data. Its `_provenance` field states what is measured
(the formulas, from the title's script corpus), what is stated
(the DataConfig parameters — effective 200, critical 300, pursuit
gap 4, Dominate invocation 25% — whose originals live in the
title's binary data layer, NOT-EXTRACTED), and what is authored
(the content).

Gate: `scripts/dt-play.txt` clears the Prologue, saves at Chapter
1's start, plays a turn, loads (state restored exactly, including
the RNG stream), and clears Chapter 1 — ending in
`CAMPAIGN CLEAR` and `SCRIPT OK`.

## The named boundary

The project database body's per-table record grammar is not
recovered — fathom's census characterises the blob's frame, it
does not field-decode its tables. A title's units, maps, and
events therefore do not flow from its own `data.dts` into the
tactics core; content packs stay authored data. Recovering that
grammar is a reverse-engineering programme of its own, not part of
this player. The player implements the script corpus's measured
semantics; it does not execute the title's JavaScript.

## Gates

```
cargo test --release
SRPG_TREE=<extracted tree> cargo test --release   # adds the real-tree container gate
./target/release/srpg-player --content <extracted tree> --census
./target/release/srpg-player --pack packs/dominant-tale.json --script scripts/dt-play.txt
```
