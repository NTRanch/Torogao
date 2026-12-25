# Clip corpus freeze of record (cure F-2, Phase 2 grill)

- Frozen: 2026-12-25
- Specs: 64 native blend-spec files, `spec-000.json` .. `spec-063.json`
- Generator: `torogao_phase2::corpus::corpus_spec` (deterministic integer LCG seed walk,
  seed = 0x5eed_0000 + index * 7919; LCG multiplier 6364136223846793005,
  increment 1442695040888963407, output `state >> 33`)
- File bytes: canonical JSON of the generated spec, byte-identical to the generator's
  output (provenance test `f2_generator_reproduces_frozen_corpus_bytes`)
- Manifest: `MANIFEST.sha256` (per-file SHA-256)
- Freeze hash (SHA-256 of MANIFEST.sha256): 72d5c5bb6908f3ae53c9e3e11ab6ec4277dc8a113b53a97b211bc5c8d132e839
