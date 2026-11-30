# Torogao crates publish, second run — D-644 (+ push authorization D-645)

Owner rulings: **D-644** (2026-11-03 00:53 PST) — flip torogao-author
and torogao-session to publishable, shape them as real libraries, and
complete the 0.4.0 crates.io set; **D-645** (00:54 PST) — the D-644
commit may be pushed to NTRanch/Torogao `pax/integration-1.0` via the
Git Data API route once the primo gates pass on that exact tree.
Executed 2026-11-03 00:55–01:13 PST.

**Outcome: torogao-author and torogao-session are live at 0.4.0**
(read-back verified, sole owner NTRanch 445961); **the branch push
landed SHA-exact**; **torogao-app was refused by the registry with a
429 new-crate rate limit** (full text saved this time, §5) and the
sequence stopped there per the brief's stop rule — **torogao-voice
was not attempted**. The NTRanch account now owns 12 crates.

## 1. Canonical-tree changes — commit `95908e9`

One local commit on `pax/integration-1.0` in the canonical clone
(`~/workspace/torogao-integration-20261102/torogao`), parent
`955ebc1c`, tree `3c1149a18239d4f8985e1cfcf6d939a5739657ca`:

> D-644: flip torogao-author and torogao-session to publishable
> (6 files changed, 11 insertions, 13 deletions — manifests only)

- `crates/torogao-author/Cargo.toml`: `publish = false` removed;
  `torogao-format` path dep gains `version = "0.4.0"`.
- `crates/torogao-session/Cargo.toml`: `publish = false` removed;
  `torogao-author` path dep gains `version = "0.4.0"`.
- The D-625 publish-tree fix is folded in verbatim (same 9 lines):
  version fields on sibling path deps in torogao-engine (1),
  torogao-cli (2), torogao-voice (1), torogao-app (5). The canonical
  tree is publishable as-is from now on; no future run needs
  `--allow-dirty` for this class of edit.
- torogao-companion and torogao-tui keep `publish = false` and were
  not touched (not ruled on; not in app's dependency closure).

## 2. Shaping notes (metadata, docs, publish-readiness — no API changes)

- **Metadata parity:** the published family's pattern (checked
  against torogao-format's manifest) is minimal — name,
  `version`/`edition`/`license`/`rust-version` via the workspace,
  and a `description`. No sibling carries repository, homepage,
  keywords, categories, or readme fields, so none were invented
  here. Both flipped crates already carried full descriptions;
  license resolves to BSD-2-Clause via the workspace.
- **Crate-level documentation:** both lib.rs files already carry
  substantive crate docs — author documents the
  load → decide() → apply → canonical-write pipeline and the
  no-override denial contract; session documents the snapshot /
  op-log / single-write-gate model and the replay-must-match-hash
  record contract. Nothing needed adding; no API was redesigned.
- **Standalone library proof:** each crate's `cargo publish
  --dry-run` verify build (which compiles the packaged crate
  standalone against registry deps) passed: author DRY_RC=0,
  session DRY_RC=0, app DRY_RC=0. App's packaging step prints
  cargo's "manifest has no documentation, homepage or repository"
  warning — true of the entire published family, noted for the
  record, not cured inside this ruling's scope.
- **D-489 audit:** no `authors` field and no personal name in either
  flipped manifest; crates.io read-back for both new crates shows
  `authors: None` (§4).

## 3. Push (D-645) — landed, SHA-exact, read-back verified

- Pre-push, the remote ref was re-read: `pax/integration-1.0` still
  at `955ebc1c` — no divergence, no collision, fast-forward shape.
- Route: Git Data API via the estate tool (D-616/D-623 pattern;
  adapted copy + result JSON kept at
  `~/workspace/torogao-d644-20261103/`). The commit was recreated
  remotely content-addressed and asserted **EXACT**
  (`95908e92 -> 95908e92`); the ref update passed `force=false`.
- Independent read-back after the push: remote
  `refs/heads/pax/integration-1.0` =
  `95908e92bf6f6bb862843e72107f0e8740089535` — byte-identical to the
  local tip. This authorization covered this one branch only; no
  other ref, tag, or repo was touched.

## 4. Primo gates on the exact final tree

Staged to primo `~/.local/share/pax/torogao-publish2-20261103/` by
git bundle and re-verified by content addressing (HEAD `95908e9…`,
tree `3c1149a1…`, porcelain 0 — identical sandbox-side and
primo-side). All gates file-mediated (logs under primo
`~/.local/share/pax/detach/torogao-d644-gate.log` /
`torogao-d644-diver.log`), login shell, `nice -n 15`, `-j 4` — the
box was contended all night (load 73–168 from the Owner's whisper
jobs and D-506/D-627 work).

Resolved toolchain (the tree's own pin, nightly-2026-10-30):
**cargo 1.101.0-nightly (31d3246e0 2026-10-27), rustc 1.101.0-nightly
(92b5b8c87 2026-10-29), clippy 0.1.101** — the D-562/D-625 digest.

- `cargo build --workspace` — **RC 0**
- `cargo test --workspace` — **RC 0; 424 passed / 0 failed /
  1 ignored** — the integration baseline reproduced exactly, no
  regressions
- `cargo clippy --workspace --all-targets -- -D warnings` — **RC 0**
- **Diver diagnostics** (live diver config, probe extended with a
  session file): `lsp_attached_all=true` (bacon_ls + rustana_ls on
  all six buffers), counts stable, **0 errors / 0 warnings** on
  torogao-vmc/arkit, torogao-companion/core, **torogao-author/codec,
  torogao-session/session**, torogao-cli/rigexport,
  torogao-app/vtuber. TOTAL_ERRORS=0.

## 5. Publishes — author ✓, session ✓, app refused (429), voice not attempted

Token from primo `pass show crates.io/ntranch-token` into
`CARGO_REGISTRY_TOKEN` (length 35 recorded; value never printed,
logged, or written). Every attempt's **full untruncated output** is
saved per-crate at primo
`~/.local/share/pax/detach/d644-publish/<crate>.log` — the D-625
lesson applied; this is why §5's error survives verbatim.

| Crate | Dry-run | Publish | Read-back |
|---|---|---|---|
| torogao-author | DRY_RC=0 | **PUB_RC=0** | max_version **0.4.0**, owners exactly `[445961]`, authors None, license BSD-2-Clause |
| torogao-session | DRY_RC=0 | **PUB_RC=0** | max_version **0.4.0**, owners exactly `[445961]`, authors None |
| torogao-app | DRY_RC=0 | **PUB_RC=101 — registry 429** | 404 — not landed (atomic refusal, no partial state) |
| torogao-voice | — | **not attempted** | 404 (unchanged from D-625) |

torogao-app's refusal, verbatim from the saved log:

```
error: failed to publish torogao-app v0.4.0 to registry at https://crates.io

Caused by:
  the remote server responded with an error (status 429 Too Many Requests): You have published too many new crates in a short period of time. Please try again after Tue, 03 Nov 2026 09:11:30 GMT and see https://crates.io/docs/rate-limits for more details.
```

This confirms the D-625 inference with the server's own words:
torogao-voice's lost refusal was the same new-crate rate-limit
class (D-625 put 6 new crates up in ~6 minutes and voice was the
7th; tonight author and session were the 7th and 8th of the hour
and app, the 9th, hit the window's edge). Per the brief's stop rule
and the standing 429 hard-stop, the sequence halted at app: no
retry of app, and the voice retry — itself another request to the
same rate-limited scope — was not made in this attempt.

**Recovery (fresh attempt, Owner/parent to authorize):** the
registry's own retry-after was Tue 03 Nov 2026 09:11:30 GMT
(01:11:30 PST) and has passed as of this report. Re-run, in order,
torogao-app then torogao-voice from the kept primo publish2 tree
(the exact gated tree; §6) with the same per-crate logging, then
read-back both. Nothing else in the set is outstanding.

## 6. Bloch candidate and cleanup

- Bloch candidate filed:
  `.ai/memory/inbox/20261103-pax-crates-io-new-crate-429-window.md`
  — the new-crate budget is per-account and spans runs; the 429
  names its own retry-after, so full logs turn recovery into a
  mechanical resume (restricted / sfw).
- Primo: the publish2 tree's `target/` was removed; the tree itself
  (primo `~/.local/share/pax/torogao-publish2-20261103/`, clean at
  `95908e9`) is **kept as the named resume input** for the app/voice
  attempt. Actual free-space change on primo /home (df, before /
  after): **+145,330,176 B** (btrfs zstd; concurrent night jobs
  were writing throughout the run, so the net is small).
- Sandbox: staging bundle and driver copies in /tmp removed; the
  run's push tooling + result JSON remain at
  `~/workspace/torogao-d644-20261103/` as evidence. No other tree
  was modified; no version was changed anywhere; nothing was
  yanked; no force was used anywhere.
