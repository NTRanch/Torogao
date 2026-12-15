# The torogao-graph golden corpus

A fixed set of graphs × seeds spanning the executor's implemented
surface, each pinned to a reference — a byte hash where the path is
deterministic, channel-statistic bands where GPU arithmetic makes
hashes brittle. The gate re-renders every entry through the
executor and compares; a mismatch is a regression, reported by
entry name.

## Run the gate

From the torogao tree root, on the pinned device class (see
`pinned_device` in `corpus.toml`):

```
torogao-graph corpus check --corpus crates/torogao-graph/corpus --models models --device cuda
```

Exit 0 = every entry matches its pin and coverage is complete.
Exit 1 = regressions and/or coverage failures, each named in the
report. Exit 2 = the corpus or registry could not be loaded.
`--json` emits the same verdicts as a JSON report; `--out <dir>`
chooses where renders land (default: a temp dir, printed).

## Coverage rule

Every class in the executor's `IMPLEMENTED_CLASSES` must be
exercised by at least one corpus entry. A landing that adds an op
without adding its entry turns the gate red by class name
(`COVERAGE-MISSING <class>`) until the entry exists.

## Extension protocol — adding an entry at a landing

1. Copy the new graph JSON into `graphs/`, in canonical form
   (the graph's identity is its canonicalisation hash; the file
   in the tree should hash to the identity the manifest pins).
2. Append an `[[entry]]` to `corpus.toml` with the entry's name,
   graph path, identity hash, seed, output file, and
   `reference_kind = "unpinned"`.
3. Pin the reference by measurement:
   `torogao-graph corpus baseline --corpus crates/torogao-graph/corpus --models models --entry <name> --reason "<the landing>"`.
   The baseline renders the entry repeatedly; all-identical bytes
   pin a `sha256` reference, any divergence pins `stats-band`
   bands derived from the measured spread (observed range widened
   by its own width). The evidence counts land in the manifest.
4. Commit graph + manifest together; the landing's record names
   the new entry.

## Re-baselining

`corpus baseline --entry <name> --reason "<why>"` is the only path
that replaces a reference. It prints the old reference before
replacing it, and the reason and date land in the manifest entry.
`corpus check` never writes the manifest. A reference is never
widened to make a run pass — a regression is fixed in the
executor, or the change is accepted deliberately through this
protocol with its reason on record.
