# ue-player

The Unreal build route for the corpus (gap G-T13): reads IoStore
containers and composes a deterministic scene trace from a level
package's export map.

- IoStore reader: TOC v2/3/5/6/8 (144-byte header, chunk ids,
  chunk records, compression blocks, method names, the legacy
  signed section, the directory index, chunk metas). Chunks are
  consumed in uncompressed-offset order and **hash-verified
  before use** — SHA-1 at TOC v2/3, BLAKE3[:20] at v5/6/8, both
  hand-rolled in-crate (the crate is zero-dependency). Blocks
  decode stored / Zlib / Gzip (hand-rolled DEFLATE) or Oodle
  through an operator-configured external `ooz` decoder
  (`--ooz` or `UE_PLAYER_OOZ`); with no decoder configured an
  Oodle block is refused as `decoder_unavailable`, never faked.
  A container whose directory index is encrypted is refused as
  `container_encrypted` — keys are never hunted.
- Zen packages, two dialects, one export core: `zen-package/1`
  (UE5-era; the fathom layout) and `zen-package/0` (UE4.27-era;
  derived from corpus specimens in the G-T13 census — 60-byte
  header, name map at byte 60, five section offsets, field [20]
  is the payload base). Export entries are the shared 72-byte
  layout; a class/super/template reference resolves to a local
  export's name or is reported as a raw script-import hash,
  never reversed.
- Scene composition (`play`): the level's bundle entries are
  walked in order; each step records the export, its outer
  chain as a path, class/super/template, cooked offset, payload
  size and payload SHA-1; the trace closes with its own SHA-1.
  `--save-at <n> --bookmark <file>` writes a bookmark;
  `--resume <file>` re-derives the run, verifies the container
  fingerprint and trace hash, and emits the trace suffix.
  `census` reports the container and parses every package
  chunk in it (bounded by `--limit`).

Checkpoints (brokered gate, 2026-12-27): HypnoGen (TOC v5) —
census 254 packages / 0 errors over 321 files; the game map's
trace (20 steps) is twin-run byte-identical and a step-10
bookmark resumes to the exact suffix. Yuumi (TOC v8,
zen-package/1) — census parses its packages; the default map
(Japanese_Street Demo, 4,594 exports) plays 9,188 steps,
twin-run identical; Modern_Apartment (567 exports) plays
through `--map`. Aruna's encrypted-index container is refused
by name.

Limits (named, sized in the G-T13 design): no pak container
route yet (17 corpus titles), no property-value decoding —
export payloads are unversioned streams and transforms need a
class schema recovered from the shipping exe — and no
Blueprint bytecode execution. No lumen twin: every corpus
instance of the class is adult-side.
