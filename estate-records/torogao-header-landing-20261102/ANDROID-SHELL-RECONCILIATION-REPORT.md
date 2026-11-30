# a1-android-shell reconciliation — execution report

Owner ruling D-623, 2026-11-03 00:17 PST: execute the cherry-pick
reconciliation from ANDROID-SHELL-DIFF.md. Exactly one push authorized:
branch `pax/a1-android-shell` in NTRanch/Torogao, fast-forward only, via
the Git Data API route. **Outcome: gate PASS, push landed SHA-exact,
read-back verified. The branch now carries both the preservation landing
and the full local cure line, with a tip tree byte-identical to the local
line's tip tree.**

## 1. Base check (stop condition)

Remote ref re-read before any work (`GET /repos/NTRanch/Torogao/git/ref/
heads/pax/a1-android-shell`): `072de192923649eb573c86803c698a46922f4394`
— unmoved since the D-621 diff. Proceeded.

All work was done in a throwaway clone (`/tmp/torogao-a1-reconcile`,
removed at task end). The kept clones and their worktrees were touched
read-only only (object presence checks). Local clones' branches were not
moved; `pax/fps-arm-d` and the integration branch were not touched.

## 2. Reconciled line built

On top of remote base `072de192`:

| New commit | Replays | Subject | Diff |
|---|---|---|---|
| `32ac6ea0441132e46bd2540dd9c37dc9719f138e` | `16e8fcb` | ANDR-REQ-12 cure: deterministic transcendental math on the simulation path (D-231) | 8 files, +137/−11 |
| `1ffbbefd79b60a1a99a1d04b92fded03b097f8f2` | `655676b` | A-1 cure round: stage-header budget fix (B1 defect) + adversarial adds | 7 files, +361/−35 |
| `173d719b3f62683a82645fcdfe8b533184a5a8eb` | `2caf3b1` | A-1 cure round: clippy fixes for the new budget tests (const assertions -> compile-time guard + runtime checks) | 1 file, +15/−8 |
| `e83aa6e3fae3480466bfc8b770deb566d1348943` | restore from `722987b` | Restore crates/torogao-android/packaging/.gitignore dropped by the preservation bundle | 1 file, +3 |

All three cherry-picks applied clean (no conflicts), each with exactly
the diff stats the D-621 report predicted. The `.gitignore` content was
taken from `722987b` via `git checkout <commit> -- <path>` (byte-exact by
construction): `out/`, `out-arm64-v8a/`, `out-x86_64/`.

## 3. Gate — tree-hash equality

```
git rev-parse HEAD^{tree}  = 5d619d39abef4a19de71c443e99dae4d9461fb20
local tip (2caf3b11) tree  = 5d619d39abef4a19de71c443e99dae4d9461fb20
GATE: PASS (exact match)
```

The push proceeded only after this check passed.

## 4. Push

Via the D-616 `api_push.py` mechanism (a copy repointed at the throwaway
clone; the original script and the kept clone were not modified):
commits recreated through the Git Data API with exact tree/parent/
message/author/committer, then the ref updated with `force=false`.
All four commits recreated **SHA-exact** (`[EXACT]` in the pusher log,
kept at `push-results/pax_a1-android-shell-reconcile.json`):

```
BRANCH pax/a1-android-shell: local e83aa6e3 -> remote e83aa6e3 [SHA-EXACT]
```

No other branch was touched. No tag or release was created. No force
anywhere.

## 5. Read-back verification (fresh API reads, not the pusher's word)

- `GET …/git/ref/heads/pax/a1-android-shell` →
  `e83aa6e3fae3480466bfc8b770deb566d1348943` ✓ (was `072de192…`)
- `GET …/git/commits/e83aa6e3…` → tree
  `5d619d39abef4a19de71c443e99dae4d9461fb20` ✓ (= gate hash);
  parent `173d719b…` ✓
- `GET …/git/commits/32ac6ea0…` → parent
  `072de192923649eb573c86803c698a46922f4394` ✓ — the new history descends
  from the old remote tip: a true fast-forward.
- `GET …/contents/crates/torogao-android/packaging/.gitignore?ref=
  pax/a1-android-shell` → blob `99ec92e209c4591e2386446879914ff4fe6c0372`,
  content `out/` / `out-arm64-v8a/` / `out-x86_64/` ✓

## 6. Residue / follow-on

- The local a1 clone's branch (`2caf3b11` chain in
  `~/workspace/torogao-a1-20261028/torogao`) is now the superseded
  representation of the same content — its tip tree equals the pushed
  tree, but its commits are not the remote's commits. Re-pointing local
  clones is D-622 chain-adoption territory, deliberately not done here.
- Bloch candidate filed for the gate-verdict lesson:
  `.ai/memory/inbox/20261103-pax-android-shell-reconciliation-gate.md`
  in the bloch repo (origin_lane restricted, content_label sfw).
