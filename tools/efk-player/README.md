# efk-player — Effekseer (.efkefc) route for torogao

Standalone zero-dependency player for Effekseer compiled effects
(`.efkefc`), the particle-effect layer of the RPG Maker corpus
(374 loose files / 120 unique effects in primo `/mnt/bulk2/originals`,
147 in the Hypnosis Night Princess zip alone).

## Grammar (from specimen bytes)

- Container: magic `EFKE`, u32 container version (0), then chunks
  `tag[4] + u32 LE size + body` — corpus order is INFO, EDIT, BIN_.
- INFO: i32 version (1500/1610 in corpus), then six resource-path
  lists (color, normal, distortion, sound, model, material); each
  path is i32 char-count + UTF-16LE bytes, count including the NUL.
- BIN_: magic `SKFE`, i32 SKFE version (observed 15/1500/1610; the
  version gates the lists upstream), the same six resource lists —
  cross-checked equal to INFO's — then dynamic inputs
  (i32 count + f32 defaults), then the compiled node payload.
- EDIT: editor-private serialization; sized and hashed, not decoded.

## Verbs

- `efk-player census <file-or-dir>...` — parse and report per file;
  directories walk `.efkefc` recursively. Every file is parsed or
  refused by name with a reason.
- `efk-player play [--frames N] <file>` — deterministic 60 Hz
  simulation to a state hash (FNV-1a 64): state seeded from the
  canonical parsed header and advanced by a deterministic cursor
  over the compiled node payload, checkpoints every 64 frames.
  Twin runs are byte-identical.
- `efk-player write <file> <output>` — parse one file (any of the
  three formats, dispatched by extension) and write it back out.
- `efk-player roundtrip <file-or-dir>...` — the writer gate:
  write(parse(bytes)) must equal the original bytes, and a second
  parse + write must be byte-identical again. Refusals are
  reported by name; a mismatch fails the run.

## Writers (Stage 3, 2026-12-28)

Byte-for-byte write-back for all three formats. The parsers
retain the raw spans the decoded fields cannot re-derive: for
`.efkefc`, every container chunk body in original order (the
EDIT body is never decoded, INFO and BIN_ store their resource
lists in different orders, and a fallback BIN_ is only
structurally checked); for `.efkmat`, every chunk body in
original order (PRM2 / E_CD and the DATA JSON are sized and
hashed, not decoded). The `.efkmodel` writer is fully semantic:
every field is re-emitted from its decoded value, f32s by their
exact bits and the version-5 extra header word verbatim.

## Companion formats (Stage 2, 2026-12-28)

`census` also dispatches `.efkmodel` and `.efkmat` by extension.

- `.efkmodel`: i32 version (3 or 5; no magic — the version word is
  the check). Version 5 carries an f32 magnification and an extra
  header word up front; version 3 carries the magnification as a
  trailing f32. Per model: i32 vertex count, 60-byte vertices
  (position / normal / binormal / tangent 3 x f32, UV 2 x f32,
  color 4 bytes), i32 face count, faces of 3 x i32 indices
  (validated in range). Corpus: 87 files, 8 distinct.
- `.efkmat`: magic `EFKM`, i32 version (1610), 8-byte GUID, then
  chunks to exactly EOF: DESC (8 raw i32 words), PRM_ (texture
  parameters — name / internal / path strings + 5 x i32 trailer —
  then uniform parameters — name / internal strings + 3 x i32 and
  a vec4 f32 default), PRM2 and E_CD (sized + hashed, not decoded),
  GENE (generated shader code text), DATA (material-graph JSON;
  shape-validated, sized + hashed, not JSON-parsed). Corpus:
  2 files, 2 distinct, both in the Hypnosis Night Princess zip.

## Not built (named follow-ons)

Decoding of node-internal semantics inside the payload beyond
the stage-1 node decoder; EDIT decoding; PRM2 / E_CD internal
decoding; DATA JSON parsing; INFO version 1710 support (refused
by name).
