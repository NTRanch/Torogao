# mv-event-player — RPG Maker MV/MZ content-pack converter + event-corpus interpreter

Estate tooling for rebuilding an RPG Maker MV or MZ title as a
playable clean-room native build from its extracted event corpus.
Authored in the Exploited Innocence full-RE lane (2026-12-20);
landed here under the closure's named home (hatch
`~/workspace/pixel-art-re-20261220/exploited-innocence/CLOSURE.md`,
"Adaptation — tools and named homes"). Method of record: skill
SK-0680 `game-re-playable-mv-rebuild` (bundle:
`game-re-playable-mv-rebuild/SKILL.md` + `references/mv-command-map.md`).
Extended 2026-12-23 (execution proof: move routes, script calls,
plugin commands, `--drive` corpus mode) and 2026-12-27 (G-T4: MZ
dialect, `--script` scripted play, save/load).

## Pieces

- `convert` (this crate's `convert` bin) — Rust converter, a port
  of the retired stdlib-Python `convert.py`. Reads a title's data tree
  read-only (System, MapInfos, every MapNNN, CommonEvents) and
  emits one content pack: system block, every map with
  events/pages/conditions/full command lists, and common events,
  command records kept as `{code, indent, parameters}` verbatim.
  With no arguments it converts the Exploited Innocence original of
  record into its seat (the historical defaults, byte-identical
  output); with `convert.py <game_root> <out>` it auto-detects the
  dialect — `<root>/data/` is MZ, `<root>/www/data/` is MV. MZ
  packs carry `"dialect": "mz"`; MV packs keep their historical
  form (the player defaults an absent key to MV). At the fold
  landing the converter was byte-identical to the seat instrument
  of record (sha256 `4c75eb65b89a9702bc2275ce568a53debd7bf0d6064fd2d56820ecaab9e4a28b`);
  the G-T4 generalisation keeps the no-argument MV output
  byte-identical to that instrument.
- The Rust crate (package `exploited-innocence`, edition 2024,
  std-only, own JSON parser) — a data-driven interpreter for the
  MV/MZ event-command corpus: page selection by conditions,
  text/scrolling text (MZ speaker names surfaced), choices,
  conditionals, loops, labels, switches / variables /
  self-switches, gold/items, transfer 201 with autorun + parallel
  common events, pictures 231/235 resolved and counted against a
  decrypted-asset directory (`--assets`, named placeholders when
  absent), move routes 205/505, script calls 355/655 (the censused
  vocabulary executed; external opens dispositioned, never
  executed), plugin commands 356 (MV string form) and 357 (MZ
  structured form), both dispositioned through the same machinery.
  Codes with no interpreter arm are counted per code in
  `stats.unhandled`, never silently dropped; a per-event command
  budget aborts runaway loops loudly. Choice branches (402/403)
  reached by fall-through skip to after the matching 404 — the
  same cure the 411 conditional arm already carried; the luna MZ
  play gate exposed the missing skip (its intro event looped on
  its own No branches, transfer never running) and
  `choice_branches_do_not_fall_through` pins it. `--drive` exercises every
  route/script/plugin occurrence in a pack, in context and
  targeted, and emits a JSONL execution record. At the fold landing
  the sources were byte-identical to the seat crate of record;
  the 2026-12-23 and G-T4 extensions postdate those pins.

## Run

    cargo run --bin convert                  # EI defaults (MV)
    cargo run --bin convert -- <game_root> pack.json # MV or MZ, auto-detected
    cargo build --release
    ./target/release/exploited-innocence --content content.json --assets <decrypted tree>
    ./target/release/exploited-innocence --content pack.json --script play.txt

Interactive commands: `w/a/s/d` move, `e` interact, `state`, `quit`;
Enter advances text. `--script` plays from a verb file (one verb
per line, `#` comments): the interactive verbs plus `choose <n>`
(queue a 0-based choice answer), `autorun`, `save <path>`,
`load <path>`, and `assert-map` / `assert-pos` / `assert-switch` /
`assert-var` / `assert-gold` / `assert-item`. The transcript goes
to stdout; a failed assert exits non-zero naming the assert.
Save files cover the event-VM progress state (map, position,
facing, switches, variables, self-switches, gold, items, party,
pictures); character route state and video state are presentation
runtime and are not saved.

## Gates

    cargo test --release                       # unit gates
    EI_CONTENT=<seat>/content.json cargo test --release
        # + content-integrity gate against the real pack
        # (59 maps / 772 events / >80,000 commands asserted)

The unit gates include the G-T4 set: MZ dialect loading, the 357
disposition, the MZ speaker-name surface, a coverage gate pinning
the Sakurako MZ title's measured event-command histogram against
the interpreter's handled-code list, a scripted save/load
round-trip, and assert-failure naming.

Of record for Exploited Innocence v0.10.7.HF: pack 4,493,538 B,
sha256 `0cc7ec371609978e8618e7981527767ea13e0f04bcf9adf7cddde0975d38f6cf`;
Linux/Windows/Android three-target builds and two native pty play
transcripts in the title's closure record.
