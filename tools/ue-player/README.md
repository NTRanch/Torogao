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

Pak route (G-T17): legacy `.pak` containers are read directly
(`census` / `play` / `extract` on a `.pak` file, or a title
directory carrying only paks). Footer forms: v5 (45-byte),
v8 (221-byte, derived from the Stalker_In_Black patch pak),
v9 (222-byte), and v11/v12 (221-byte: 17-byte GUID+flag prefix
+ 204-byte window). Index forms: the legacy FPakIndex
(per-entry records; v5/v8 store the encrypted flag first
and the block size plainly — the v5 order implemented first
for v8, specimen-unproven — while v9 stores its block size,
shifted left by 8, before the flag) and the v11/v12
encoded path-hash FPakIndex (path-hash index + full directory
index, both SHA-1-verified; paths are FDI-authoritative).
Package payloads feed the legacy package front-end, and a
`.uasset`/`.umap` entry's `.uexp` companion is concatenated
when present — UE4 packages split export payloads into the
companion and serial offsets address the joined stream.
Named pak refusals: an encrypted index is refused as
`container_encrypted` (keys are never hunted); a compression
method this route cannot decode is `unsupported_compression`;
an Oodle entry with no configured `ooz` decoder is
`decoder_unavailable`; footer versions with no corpus specimen
(1-4, 6, 7, 10) are refused by name as no-specimen versions.

Checkpoints (G-T17 proofs, 2026-12-28): Project_Ark (v9
legacy) — census 65,895 entries reconciled; full census 30,890
packages / 0 errors; Map_Cp_1_Hub (31,577 exports) plays with
trace-sha1 e1de25dbcd309753ac2cd7056b06b46a1dc09918, twin-run
byte-identical, step-15,788 bookmark resumes to the exact
suffix. QFI_CyberDreams (v11 path-hash) — census 2,860 entries
reconciled (seed 913686948); Cyber (148 exports) plays with
trace-sha1 b1b3c298eb2b71a1d01d2e76e2bafbee44eead08, twin-run
byte-identical, step-74 bookmark exact. Stalker_In_Black patch
pak (v8) — Game.locres extracted, 57,224 B, SHA-1
651bf4df81c659fd3aca61746068f5634ad78dff.

Limits (named, sized in the G-T13 design): no property-value
decoding — export payloads are unversioned streams and
transforms need a class schema recovered from the shipping
exe — and no Blueprint bytecode execution. No lumen twin:
every corpus instance of the class is adult-side.
