# mv-event-player — MV content-pack converter + event-corpus interpreter

Estate tooling for rebuilding an RPG Maker MV title as a playable
clean-room native build from its extracted event corpus. Authored in
the Exploited Innocence full-RE lane (2026-12-20); landed here under
the closure's named home (hatch
`~/workspace/pixel-art-re-20261220/exploited-innocence/CLOSURE.md`,
"Adaptation — tools and named homes"). Method of record: skill
SK-0680 `game-re-playable-mv-rebuild` (bundle:
`game-re-playable-mv-rebuild/SKILL.md` + `references/mv-command-map.md`).

## Pieces

- `convert.py` — stdlib-Python converter. Reads an MV title's
  `www/data/` read-only (System, MapInfos, every MapNNN,
  CommonEvents) and emits one content pack (`content.json`): system
  block, every map with events/pages/conditions/full command lists,
  and common events, command records kept as `{code, indent,
  parameters}` verbatim. The two path constants at its head
  (`SEAT`, `WWW`) name the Exploited Innocence seat and original of
  record; point them at another title's seat/original to reuse.
  Byte-identical to the seat instrument of record
  (sha256 `4c75eb65b89a9702bc2275ce568a53debd7bf0d6064fd2d56820ecaab9e4a28b`).
- The Rust crate (package `exploited-innocence`, edition 2024,
  std-only, own JSON parser) — a data-driven interpreter for the MV
  event-command corpus: page selection by conditions, text/scrolling
  text, choices, conditionals, loops, labels, switches / variables /
  self-switches, gold/items, transfer 201 with autorun + parallel
  common events, pictures 231/235 resolved and counted against a
  decrypted-asset directory (`--assets`, named placeholders when
  absent). Unimplemented codes (move routes 205/505, script
  355/655, plugin 356) are counted in the run stats, never silently
  dropped; a per-event command budget aborts runaway loops loudly.
  Video playback (YSP_VideoPlayer script-call path) is not
  implemented. Sources byte-identical to the seat crate of record
  (`src/main.rs` sha256 `d78a06684eaf2a71ab2e2d84cf337b95a1328389bdfc7abc06b2953d23b29db1`,
  `src/json.rs` `13b7e30746dfb159d565ce9e3e153b0eeaa76cf429f4c7ecd97ab8c1c63cf2e8`,
  `src/tests.rs` `ea73f7eddad67f3b585ec3d589db4bdafdee2c75baec1b7ae5990b16ffd9b784`);
  `Cargo.toml` differs from the seat manifest only by the appended
  standalone `[workspace]` block (torogao-combat-data precedent).

## Run

    python3 convert.py            # writes <SEAT>/content.json
    cargo build --release
    ./target/release/exploited-innocence --content content.json --assets <decrypted tree>

## Gates

    cargo test --release                       # unit gates (8)
    EI_CONTENT=<seat>/content.json cargo test --release
        # + content-integrity gate against the real pack
        # (59 maps / 772 events / >80,000 commands asserted)

Of record for Exploited Innocence v0.10.7.HF: pack 4,493,538 B,
sha256 `0cc7ec371609978e8618e7981527767ea13e0f04bcf9adf7cddde0975d38f6cf`;
Linux/Windows/Android three-target builds and two native pty play
transcripts in the title's closure record.
