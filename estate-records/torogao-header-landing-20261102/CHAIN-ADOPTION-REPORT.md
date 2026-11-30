# Torogao chain adoption (D-622) — report

Owner ruling D-622 (2026-11-03 00:16 PST): adopt the remote Torogao
integration chain as canonical in the local clones. **Outcome: DONE.**
Local-state alignment only — **no push was performed or needed**; the
remote already holds the canonical history. Executed under the
git-wip-guard protocol (snapshot before any ref moved; every affected
tree verified clean before it was touched).

## 1. Inventory (what was actually affected)

A census of every Torogao clone under `~/workspace` (23 repos, including a
deeper maxdepth-5 rescan) found exactly **one** clone carrying a local
`pax/integration-1.0` on the stale `830aa9c` chain, and the only
`pax/fps-arm-d`:

| Clone | State found | Action |
|---|---|---|
| `~/workspace/torogao-integration-20261102/torogao` | CLEAN (0 porcelain, no stashes, single worktree). `pax/integration-1.0` = `830aa9ca`, tree `3c9b942c…`. HEAD = `pax/fps-arm-d` = `bd9dbce9` (3 arm-D commits on `830aa9c`), tree `3de36e89…`. Remotes: local-path `src-*` siblings only, no GitHub remote. | **Adopted + rebased** (§3, §4) |
| `~/workspace/torogao-header-landing-20261102/torogao-remote` | CLEAN. `landing/integration-header` = `955ebc1c` (the canonical chain, already local). `origin/pax/integration-1.0` = `917f1538` (remote-tracking as the API-push landing left it). | **Untouched** — no ref moved, no fetch run in it; it served only as the fetch *source* for the integration tree |
| All other 21 clones | No local `pax/integration-1.0` branch at all (each sits on its own feature branch) | Nothing to adopt |
| `~/workspace/torogao-a1-20261028/torogao` | `pax/a1-android-shell` = `2caf3b11`, clean | **Untouched** per the brief (separate ruling governs it); verified unchanged after |

No dirty worktree was encountered in any tree this task touched, so the
guard's STOP-for-dirty-tree clause never triggered.

## 2. Snapshot (before anything moved)

In the integration tree:

- Backup refs: `backup/pre-d622-integration-1.0-20261103` →
  `830aa9caacaf7d0533a17d15aefc50f8491d1df5`;
  `backup/pre-d622-fps-arm-d-20261103` →
  `bd9dbce98d50d32ca9a2b52d439bc5308097e715`. Both verified by rev-parse
  after creation and still in place at the end.
- Bundle: `~/workspace/wip-snapshots/torogao/pre-d622-20261103.bundle`
  (20,330,992 B) containing both branch refs with complete history;
  `git bundle verify` → "is okay".

## 3. Adoption — integration branch

Pre-verified at tree level before the ref moved: canonical tip
`955ebc1c`'s parent is `917f1538`, whose tree is `3c9b942c…` — identical
to local tip `830aa9c`'s tree. The full tree diff local-tip →
canonical-tip is exactly the header commit's changes:

```
 README.md                                     |   2 ++
 docs/images/torogao-header-v20-black-trio.png | Bin 0 -> 644271 bytes
```

(README gains `![Torogao](docs/images/torogao-header-v20-black-trio.png)`
plus one blank line; the PNG is the 644,271 B D-112 keeper.)

Mechanics: the integration tree has no GitHub remote, so the canonical
objects were fetched from the landing clone over a local path — a new
remote `src-landing` was added following the tree's existing `src-*`
sibling convention, and `landing/integration-header` was fetched from it
(read-only for the landing clone). Then
`git branch -f pax/integration-1.0 955ebc1c…` (the branch was not checked
out; HEAD stayed on `pax/fps-arm-d` throughout).

**Result: `pax/integration-1.0` = `955ebc1c3583efbd591f65bf1afdd531367f4976`.**
Re-verified after the move: diff `830aa9c` → adopted tip is exactly the
header change above, nothing else.

## 4. fps-arm-d rebase

`git rebase --onto 955ebc1c 830aa9c pax/fps-arm-d` — all three commits
replayed with **zero conflicts**:

| Old | New | Subject |
|---|---|---|
| `97522b4` | `116423f` | Arm D: presentation interpolation core (present module) |
| `69b0af9` | `b648781` | Arm D: persisted 120 fps presentation setting + shell wiring |
| `bd9dbce` | `8c52541` | Arm D: determinism evidence tests |

**New tip: `pax/fps-arm-d` = `8c5254108eb665602bc3bead5a94b7f13815ee42`,
tree `1f9b1d7b…`.** `955ebc1c` is an ancestor of the rebased branch.

Verification — one framing correction, stated plainly: literal full-tree
hash equality with the pre-rebase fps tree (`3de36e89…`) cannot hold
after this rebase, because the new base carries the header commit — the
header files are in the rebased tree *by design*; that is what adoption
means. The equivalent exact checks were run instead, and both pass:

1. **Base-delta check:** `diff(3de36e89…, 1f9b1d7b…)` (pre-rebase fps
   tree → rebased fps tree) = exactly the header change (README +2,
   PNG +644,271 B). No arm-D file differs.
2. **Change-set byte-identity:** `git diff 830aa9c..bd9dbce` and
   `git diff 955ebc1c..8c52541` hash identically (SHA-256
   `9e829e603a1ec5c922bee69ad396f9e5f8e853ada2647e3f24a612e2c9e00170`
   both sides), and `git range-diff` pairs all three commits as `=`
   (patch-identical).

So the replay changed no file content beyond adopting the new base. (A
bloch candidate on this verification pair was filed:
`.ai/memory/inbox/20261103-pax-rebase-adoption-verification-pair.md`,
origin_lane restricted, content_label sfw.)

## 5. Final state / confirmations

- Integration tree: `pax/integration-1.0` = `955ebc1c`,
  `pax/fps-arm-d` = `8c52541`, HEAD on `pax/fps-arm-d`, worktree clean
  (0 porcelain), backup refs intact.
- Landing clone: byte-for-byte as found (`landing/integration-header` =
  `955ebc1c`, `origin/pax/integration-1.0` = `917f1538`, clean).
- a1 clone: `pax/a1-android-shell` still `2caf3b11`, clean.
- **No push was performed** (no push command ran at any point; the only
  transfer was a local-path fetch *into* the integration tree). No force
  operation of any kind. No backup ref or snapshot deleted.
- One config addition: remote `src-landing` in the integration tree,
  pointing at the landing clone — consistent with its seven existing
  `src-*` local-path remotes; noted here so the state is fully accounted.

## 6. Follow-ons (unchanged from before, restated for the record)

- fps-arm-d's primo landing gates (full workspace build+test, Diver
  diagnostics, 120 Hz D-221 check) are still owed before any merge
  toward integration — and any push remains the Owner's call.
- The stale remote-tracking ref in the landing clone
  (`origin/pax/integration-1.0` = `917f1538`, pre-header) will refresh
  on that clone's next fetch from GitHub; it was left exactly as found
  per this task's limits.
