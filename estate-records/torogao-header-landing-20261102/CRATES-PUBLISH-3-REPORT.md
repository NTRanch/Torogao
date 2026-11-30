# Torogao crates publish, third run — D-649 (app + voice resume)

Owner authorization: **D-649** (2026-11-03 01:13 PST) — publish the
last two Torogao crates, torogao-app then torogao-voice, from the
kept D-644 primo tree, completing the 0.4.0 set. Executed
2026-11-03 01:14–01:24 PST, as a fresh attempt per the D-644
report's recovery section (the D-644 run's 429 retry-after,
Tue 03 Nov 2026 09:11:30 GMT, had passed).

**Outcome: torogao-app is live at 0.4.0** (read-back verified,
sole owner NTRanch 445961). **torogao-voice was refused with a
fresh 429** naming a new retry-after (09:21:30 GMT); per the
brief's spacing rule the sequence stopped — **no retry was made**.
The NTRanch account now owns 13 crates; voice is the only member
of the 0.4.0 set still outstanding.

## 1. Source tree — re-verified before publishing

Primo `~/.local/share/pax/torogao-publish2-20261103/`, probed
before any publish: HEAD
`95908e92bf6f6bb862843e72107f0e8740089535`, tree
`3c1149a18239d4f8985e1cfcf6d939a5739657ca`, porcelain 0, branch
`pax/integration-1.0` — exactly the D-644 gated tree (424/0/1,
clippy clean, Diver diagnostics 0/0). No substitute tree was built.
Token from primo `pass show crates.io/ntranch-token` into
`CARGO_REGISTRY_TOKEN` inside the publish scripts only; the value
was never printed or written. Full untruncated output of both
publishes is saved per-crate at primo
`~/.local/share/pax/detach/d649-publish/{torogao-app,torogao-voice}.log`,
launched detached and file-mediated (D-567); all outcomes below
were read from those files and from crates.io API read-back.
Toolchain resolved by the tree's pin: nightly-2026-10-30
(cargo/rustc 1.101.0-nightly, per the D-644 digest). Publishes ran
`nice -n 15`, `CARGO_BUILD_JOBS=4`, under continuing night load.

## 2. torogao-app — published ✓

- `cargo publish -p torogao-app` — **rc 0**. Verify build finished
  in 2m 14s; log tail: "Uploaded torogao-app v0.4.0 to registry
  `crates-io`" → "Published torogao-app v0.4.0 at registry
  `crates-io`".
- **Read-back (crates.io API):** `max_version: 0.4.0`,
  `newest_version: 0.4.0`; owners exactly `[(445961, 'NTRanch')]`
  — sole owner NTRanch id 445961, matching the rest of the set.

## 3. torogao-voice — refused (429), sequence stopped

- `cargo publish -p torogao-voice` — **rc 101**. The verify build
  passed (34.32s); the upload was refused. Verbatim from the saved
  log:

```
error: failed to publish torogao-voice v0.4.0 to registry at https://crates.io

Caused by:
  the remote server responded with an error (status 429 Too Many Requests): You have published too many new crates in a short period of time. Please try again after Tue, 03 Nov 2026 09:21:30 GMT and see https://crates.io/docs/rate-limits for more details.
```

- **Read-back:** `GET /api/v1/crates/torogao-voice` → **HTTP
  404** — nothing landed; the refusal was atomic, no partial
  state.
- Reading of the pattern (with the D-644 evidence): app succeeded
  minutes after the previous retry-after passed, and voice,
  attempted immediately after app, drew a new 429 pushing the
  allowance to 09:21:30 GMT — at this account's recent publish
  density the new-crate budget behaves like roughly one new crate
  per ~10 minutes. Filed as a bloch addendum (§4).
- **Recovery (fresh attempt, Owner/parent to authorize):**
  publish torogao-voice alone from the same kept primo tree after
  Tue 03 Nov 2026 09:21:30 GMT (01:21:30 PST). Nothing else in
  the set is outstanding: format, jam-laws, vmc, accel, engine,
  torogao (CLI), author, session, and now app are all live at
  0.4.0 under NTRanch 445961.

## 4. Bloch candidate and cleanup

- Bloch addendum filed:
  `.ai/memory/inbox/20261103-pax-crates-io-429-per-crate-spacing-addendum.md`
  — the per-crate ~10-minute spacing observation and its
  operational consequence (restricted / sfw).
- Primo: the verify builds' `target/` in the publish2 tree was
  removed; the tree itself remains clean at `95908e9` (porcelain
  0 re-verified after cleanup) and is kept as the named resume
  input for the single-crate voice attempt. Actual free-space
  change on primo /home across the run (df, before / after):
  **−3,494,158,336 B** — negative because concurrent night jobs
  were writing throughout; the target removal freed space that
  other jobs' writes outweighed (same contention caveat as
  D-625/D-644). Sandbox: nothing staged; nothing to remove. No
  version was changed anywhere; nothing was yanked; no force was
  used anywhere.

## 5. D-651 addendum — torogao-voice published; the 0.4.0 set is complete

Owner authorization: **D-651** (2026-11-03 01:22 PST, "Publish
voice now — one attempt") — exactly one attempt at torogao-voice
alone, from the same kept primo tree, after the D-649 refusal's
retry-after (Tue 03 Nov 2026 09:21:30 GMT) had passed. Executed
2026-11-03 01:24–01:26 PST. **The single attempt succeeded; no
second attempt was needed or made.**

- **Pre-flight:** tree re-verified before publishing — HEAD
  `95908e92bf6f6bb862843e72107f0e8740089535`, tree
  `3c1149a18239d4f8985e1cfcf6d939a5739657ca`, porcelain 0, branch
  `pax/integration-1.0` (the exact D-644 gated tree; no substitute
  built). Token confirmed retrievable from primo `pass show
  crates.io/ntranch-token` (length check only; value never
  printed or written). Pre-publish read-back: torogao-voice
  still HTTP 404 on crates.io.
- **Publish:** `cargo publish -p torogao-voice` — **rc 0**.
  Detached, file-mediated (D-567): full untruncated output saved
  at primo `~/.local/share/pax/detach/d651-publish/torogao-voice.log`
  (done-file rc 0). Log tail: "Uploaded torogao-voice v0.4.0 to
  registry `crates-io`" → "Published torogao-voice v0.4.0 at
  registry `crates-io`". Same discipline as D-649: `nice -n 15`,
  `CARGO_BUILD_JOBS=4`, tree-pinned toolchain nightly-2026-10-30.
- **Read-back (crates.io API):** `max_version: 0.4.0`,
  `newest_version: 0.4.0`; owners exactly `[(445961, 'NTRanch')]`
  — sole owner NTRanch id 445961, matching the rest of the set.
- **The Torogao 0.4.0 crate set is now complete — all ten live
  under NTRanch 445961:** torogao-format, torogao-jam-laws,
  torogao-vmc, torogao-accel, torogao-engine, torogao (CLI),
  torogao-author, torogao-session, torogao-app, torogao-voice.
  (The NTRanch account owns 14 crates in total.)
- **Cleanup:** the verify build's `target/` in the publish2 tree
  was removed; the tree re-verified clean afterwards (porcelain
  0, HEAD `95908e9`) and remains the kept gated tree. Actual
  free-space change on primo /home across the run (df, before /
  after): **−598,343,680 B** — negative because concurrent night
  jobs were writing throughout; the target removal freed space
  that other jobs' writes outweighed (same contention caveat as
  D-625/D-644/D-649). No version was changed anywhere; nothing
  was yanked; no force was used anywhere.
