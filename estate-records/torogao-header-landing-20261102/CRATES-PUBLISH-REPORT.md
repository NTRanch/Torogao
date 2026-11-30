# Torogao crates publish at 0.4.0 — report

Owner ruling **D-625** (2026-11-03 00:18 PST): publish the Torogao crates
to crates.io now, at **0.4.0**, under the **NTRanch** account. Executed
2026-11-03 00:19–00:46 PST.

**Outcome: 6 of 8 publishable crates are live on crates.io at 0.4.0,
sole owner NTRanch (445961), each verified by API read-back.** The
sequence stopped at the 7th crate, **torogao-voice**, whose upload the
registry refused after a clean dry-run (PUB_RC=101); per the brief's
stop rule the sequence halted there and **torogao-app was not
attempted**. No version was changed anywhere; no git push was made;
fps-arm-d took no part (separate branch, excluded by the brief).

## 1. Sequencing gate (D-622) — satisfied before any tree was touched

`CHAIN-ADOPTION-REPORT.md` records the adoption **DONE**: the
integration clone's `pax/integration-1.0` = `955ebc1c…`, tree-equality
verified (the diff from the stale local tip to the canonical tip is
exactly the header commit's README + PNG change), no dirty-tree stop.
The publish tree is that commit, nothing else.

## 2. Publish tree — where it is, and why

The header report's census stands: **no Torogao clone exists on primo**
(verified again by direct probe: `~/.GH/NTRanch/` holds ache, ardor,
torori, ntr-corpus only). The canonical chain existed only in sandbox
clones. Following the brief's contingency, the adopted tree was staged
as a fresh clone of the integration clone at `955ebc1c`, transferred to
primo, and **re-verified on primo by git's own content addressing**
before any gate ran:

- Primo home: `~/.local/share/pax/torogao-publish-20261103/`
- `HEAD = 955ebc1c3583efbd591f65bf1afdd531367f4976`
- `HEAD^{tree} = c1fa0195d5a2125ac39ece256a374ac871160ac6` (identical
  sandbox-side and primo-side)
- Worktree clean (porcelain 0) at transfer; after the §4 edits,
  porcelain = exactly the 4 edited Cargo.tomls.

All cargo ran on primo, in a login shell, under the tree's own pin:
**cargo 1.101.0-nightly (2026-10-27), rustc 1.101.0-nightly
92b5b8c87 (2026-10-29), clippy 0.1.101** — the same resolved toolchain
digest as the D-562 integration gates. Good-neighbour bounding: the
box was already saturated by three Owner-commissioned whisper-cli jobs
(load ≈ 21.8 on 16 threads), so the gate ran `nice -n 15`, `-j 4`;
RAM headroom was ample (41 GiB available of 62).

## 3. Crate inventory and publish order

12 crates in the canonical tree. Four carry `publish = false`
(torogao-author, torogao-companion, torogao-session, torogao-tui) —
not publishable, untouched. The 8 publishable crates, in the
dependency order used:

| # | Crate | Sibling deps | Result |
|---|---|---|---|
| 1 | torogao-format | — | **Published 0.4.0** ✓ read-back |
| 2 | torogao-jam-laws | — | **Published 0.4.0** ✓ read-back |
| 3 | torogao-vmc | — | **Published 0.4.0** ✓ read-back |
| 4 | torogao-accel | — (standalone workspace, explicit version 0.4.0) | **Published 0.4.0** ✓ read-back |
| 5 | torogao-engine | torogao-format | **Published 0.4.0** ✓ read-back |
| 6 | torogao (`crates/torogao-cli`) | torogao-engine, torogao-format | **Published 0.4.0** ✓ read-back |
| 7 | torogao-voice | torogao | **FAILED at upload** — see §5 |
| 8 | torogao-app | torogao, torogao-engine, torogao-format, torogao-session, torogao-vmc | **Not attempted** — sequence stopped at #7; also structurally blocked, see §5 |

Every crate name was checked against crates.io before the run: all 12
names returned 404 (free). A name-taken failure was never in play.
The NTRanch account (id 445961) previously owned exactly 4 crates
(ache, ardor, neemu, torori — all 1.0.0); it now owns 10.

**D-489 metadata audit:** no `authors` field exists in any of the 12
Cargo.tomls or the workspace manifest, and a full-text scan found no
personal name or personal email in any manifest. There was therefore
**no D-489 failure to fix** — nothing published carries the Owner's
name (crates.io read-back for torogao-format shows `authors: None`,
license BSD-2-Clause, owner list exactly `[445961]`).

## 4. The one fix the publish required (metadata edits, listed in full)

A pre-edit dry-run on torogao-engine produced cargo's own verdict:

> error: failed to verify manifest … **all dependencies must have a
> version requirement specified when publishing. dependency
> `torogao-format` does not specify a version**

Every sibling dependency in the tree was declared `{ path = "…" }`
with no `version` — legal for builds, a hard error for publishing.
Fix applied **only in the primo publish tree** (the sandbox clones
were not touched; the adoption agent's trees were left exactly as
found), as ordinary working-tree edits, adding `version = "0.4.0"`
beside each `path` — 9 lines in 4 files, no crate's own version
changed:

- `crates/torogao-engine/Cargo.toml`: torogao-format
- `crates/torogao-cli/Cargo.toml`: torogao-engine, torogao-format
- `crates/torogao-voice/Cargo.toml`: torogao
- `crates/torogao-app/Cargo.toml`: torogao, torogao-engine,
  torogao-format, torogao-session, torogao-vmc

Publishes therefore ran with `--allow-dirty` (the edits are
deliberately uncommitted; committing them was not authorised). The
primo publish tree is **kept as the named follow-on input**: the same
9-line change should be folded into the canonical tree by a normal
commit before any future publish, or the next publish hits the same
wall. A bloch candidate on this lesson is filed (§7).

## 5. The stop: torogao-voice, and torogao-app's structural block

torogao-voice passed its dry-run (DRY_RC=0 — packaging and manifest
verification clean), then the real publish failed:
`error: failed to publish torogao-voice v0.4.0 to registry at
https://crates.io`, PUB_RC=101, at 2026-11-03 00:45 PST. API read-back
proves the version **did not land** (the crate is absent from the
index), so the refusal happened at upload, atomically, leaving no
partial state.

**Honest limitation, owned:** the registry's specific reason (the
`Caused by:` lines) does not survive — the publish helper streamed
cargo's output through a `grep | head` filter for readability and the
filter dropped exactly those lines. What can be said from evidence:
the failure is at the registry upload step, not in the crate (dry-run
+ verify build passed minutes earlier on the same tree); it arrived
on the 7th new-crate upload inside ~6 minutes, a pattern consistent
with crates.io's new-crate rate limiting — but that is an inference,
not a reading, and under the standing provider rule a possible 429 is
treated as a hard stop. Per the brief, the sequence stopped; voice
was **not** retried and app was **not** attempted. Recovery is an
Owner call: re-run the two remaining publishes after a pause (the
estate's 2026-10-28 programme used exactly this resume shape), with
the helper fixed to save full per-crate logs first.

torogao-app carries a second, independent block, established by
manifest analysis (not by an attempt): it depends on
**torogao-session**, which is `publish = false` and therefore will
never exist on crates.io — cargo publish of torogao-app cannot
resolve that dependency from the registry. App stays unpublished
until the estate either publishes session under a publishable shape
or restructures app's dependency. No edit within this ruling's scope
cures that, and none was improvised.

## 6. Gates on the exact publish tree (primo, before any publish)

All gates ran on `955ebc1c` + the §4 edits — the exact tree published
from — detached and file-mediated (log + done file under
`~/.local/share/pax/detach/torogao-publish-gate.*`):

- `cargo build --workspace` — **RC 0**
- `cargo test --workspace` — **RC 0; 424 passed / 0 failed /
  1 ignored** — reproducing the D-562 integration record (424/0/1)
  exactly, on primo, on the canonical commit
- torogao-accel standalone: build **RC 0**; tests **45 / 0 / 0**
- **Diver diagnostics gate** (the estate's own
  `diver-gate-probe.lua` from the integration run, primo's live diver
  config, use-only): `lsp_attached_all=true` (bacon_ls + rustana_ls
  on all five buffers), diagnostic counts stable across the settle
  window, and **0 errors / 0 warnings** on all five gate files
  (vmc/arkit, companion/core, author/codec, cli/rigexport,
  app/vtuber) — TOTAL_ERRORS=0, nvim rc=0. Raw output:
  primo `/tmp/diver-gate.txt` at run time; values transcribed here
  from a foreground read.

Publish mechanics followed the estate pattern: token from primo
`pass show crates.io/ntranch-token` into `CARGO_REGISTRY_TOKEN`
(length 35 recorded; the value never printed, logged, or written
anywhere), per-crate dry-run then publish, then independent API
read-back (crate record + owners) for every landed crate — all six
show `max_version=0.4.0` and owners exactly `[445961]`.

## 7. Bloch candidates filed

- `20261103-pax-path-deps-need-version-to-publish.md` — the §4 lesson:
  build/test/clippy gates cannot see unpublishability; sibling path
  deps should carry `version` from birth; a dry-run publishability
  gate is cheap. (restricted / sfw)
- `20261103-pax-publish-logs-to-files-or-the-error-is-lost.md` — the
  §5 lesson: write drivers must save full per-crate logs to files;
  a display filter destroyed the one error message the run existed
  to capture. (restricted / sfw)

## 8. Cleanup

- Primo: removed the publish tree's `target/` (11 GB apparent) and
  accel's `target/` (122 MB apparent). Actual free-space change on
  primo /home (df, before/after): **+1,131,020,288 B** (btrfs zstd —
  apparent du overstates; concurrent night jobs were also writing).
  The publish tree itself (with the §4 edits) is kept, named in §4
  as the follow-on input.
- Sandbox: the /tmp staging clone was removed. No other tree was
  modified; the gate script, publish helper, and gate logs remain
  under primo `~/.local/share/pax/detach/` as run evidence.
