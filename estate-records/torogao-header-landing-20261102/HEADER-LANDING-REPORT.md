# Torogao header landing + remote catch-up — report

Owner instruction, 2026-11-02 20:07 PST: land the last mostly-accepted Torogao
header into the repo and "ensure either new release or at least git push to
ensure it's all getting into a remote copy." Executed the same night.
**Outcome: the v20-black header is committed on the remote's
`pax/integration-1.0`, and every pushable committed Torogao branch on this
machine is now on the remote — 28 branches landed, every one byte-identical
(SHA-exact) to its local tip. No release was cut (rationale in §6).**

## 1. Keeper verification (Step 0)

- File: `~/workspace/logo-explorations-20261026/torogao-header-v20-black-trio.png`
- SHA-256: `e86dae6f6437eb2c741e8f9dd8e06fd51671faf4d956b884e50c9b79171d9c21`
  — matches the D-112 keeper record (prefix `e86dae6f`). No substitution.
- The committed blob's content hashes to the same SHA-256, verified both in
  the landing clone and by the remote blob read-back (blob
  `be6ba01c50f6103be9fb291621062aba75ba0a78`, size 644,271 B).

## 2. Header landing

- Base: remote `pax/integration-1.0` tip `917f1538` (see §4 for why the remote
  line, not the local `830aa9c` line, is the landing base).
- Path: `docs/images/torogao-header-v20-black-trio.png` (new `docs/images/`
  directory; the repo's only prior media convention is `docs/previews/`).
- README wiring (the whole diff besides the PNG):

  ```diff
  +![Torogao](docs/images/torogao-header-v20-black-trio.png)
  +
   # Torogao
  ```

- Commit: `955ebc1c3583efbd591f65bf1afdd531367f4976`, author/committer
  Pax <pax@qompass.ai>, message "docs: adopt v20-black header as repo header
  (Owner keeper, D-112)". No personal names.
- Remote read-back: `pax/integration-1.0` = `955ebc1c`; the README served at
  that ref begins with the image line; the header blob is present at its
  committed path with the local blob SHA.

## 3. Push route — established from evidence, then used

| Candidate route | Evidence | Verdict |
|---|---|---|
| Primo clone + git push | No Torogao clone exists under primo `~/.GH/NTRanch/` (ache, ardor, torori, ntr-corpus only, and ntr-corpus has no origin). Primo's NTRanch remotes are SSH; a `--dry-run` push probe to `git@github.com:NTRanch/Torogao.git` failed: "Could not read from remote repository" (primo SSH authenticates as PhaedrusFlow — no write on NTRanch repos). | Dead |
| Git Data API via `custom.github-ntranch` helper | Identity verified live: `GET /user` → login `NTRanch`, id 345522561 (classic PAT, repo scope). | **Used** |

Mechanics (script kept at `~/workspace/torogao-header-landing-20261102/api_push.py`):
for each branch, missing commits were recreated oldest-first — blobs uploaded
(content-addressed, SHA-asserted), trees built via `base_tree` + per-commit
diff entries (tree SHA-asserted), commits created with exact parents, message,
author **and committer** — which reproduces the local commit SHAs exactly.
Refs were created only after the full chain existed remotely; the one ref
update (integration-1.0) was a fast-forward with `force=false`. Nothing was
force-pushed. Two traps found and fixed in the pusher: gitlink entries
(mode 160000) are tree entries of type `commit`, not blobs; and the helper's
`--data` argv string caps at 128 KiB, so large payloads (the 644 KB header)
were sent through the same surrogate-credential request path in-process.

## 4. Census — what existed, and the integration reconciliation

Remote before this task (7 branches): `dev 06503691`, `main bcc063ca`,
`pax/a1-android-shell 072de192`, `pax/integration-1.0 917f1538`,
`pax/pm1-landing-20261030 2205b00d`, `pax/rp1-cli-port b63dba2c`,
`pax/rp1-wip-20261101 93092f8b`.

**Integration reconciliation (the brief's open question):** the local
integration tip `830aa9c` and the remote tip `917f1538` carry the *identical
tree* (`3c9b942c…`), and their histories mirror subject-for-subject — the
remote line is an earlier API-recreated mirror of the same work, with
different commit SHAs. Neither is "ahead"; the content is one line in two
SHA chains. The header therefore landed on the remote line (the one the
remote actually serves), as a fast-forward on `917f1538`. Note for the next
integration session: the local clones' `pax/integration-1.0` (`830aa9c` chain)
does not contain the header commit; adopt the remote chain or cherry-pick
`955ebc1c` before the next integration push, or the two chains will need a
merge.

Clones censused (all read-only; the two live-agent trees untouched):
integration, tui, a1, auth-g, phase2, rp0, p0 (+ theme worktree), t2, t3,
version-honesty, version-audit, voice-seam, voice-landing, t4-composed,
stage22, d4-e1, realism, t41, t42, lumen-render1 bridge. Notable states:
tui tree dirty (agent mid-work — committed tip pushed, worktree untouched);
rp0 tree dirty on `pax/t1-companion-slice` (tip pushed; uncommitted residue
is the clone owner's); version-audit tree holds uncommitted changes on main
(nothing committed → nothing to push); `torogao-org-20261026/ayagami` is a
different repo, out of scope.

## 5. Per-branch outcomes

All tips below verified in the post-push remote branch table (35 branches).

**Updated with the header commit (1):**

| Branch | Before (remote) | After (remote) | Local tip | Identical |
|---|---|---|---|---|
| pax/integration-1.0 | 917f1538 | 955ebc1c | 955ebc1c (landing commit) | yes |

**Pushed — history recreated SHA-exact (24):**
pax/auth-g-g1 `ed1f6a41`, pax/author-a2-a3-export `9834eaaa`,
pax/auth-g-convergence `d5270251`, pax/companion-quiet-hours `c09e10a6`,
pax/d4-e1-extension `49214edb`, pax/phase2-slices-1-3 `c9d094e0`,
pax/arousal-realism `e0e66b23`, pax/stage22-culmination `927c8bc3`,
pax/t1-companion-slice `66a43a5a`, pax/t2-1.2 `34fa74ed`, pax/t2-2.1
`302a2908`, pax/t2-2.2 `1d2cc049`, pax/t2-2.3 `e557ee56`,
pax/t2-eyelid-reframe `bb4101ce`, pax/t2-r2-swap `67c251be`,
pax/t3-3.1 `8f49af4c`, pax/t3-3.3 `1eedcd9c`, pax/t4-engine `5ff3d7e3`,
pax/t4-gear `da886731`, pax/theme-u `d85da7ca` (36 commits from its own
root), pax/tui-workflow `c1e8cb23`, pax/version-honesty `4918dd2e`,
pax/voice-binding-seam `391f1d8f`, pax/voice-landing `1629d7ff`.

**Ref created at an already-remote commit (4):**
pax/bind1-bridge → `06503691` (the dev tip), pax/pm1-playtime → `f61e094a`,
pax/t4-composed → `9822cc08`, pax/t4-first-build → `b63dba2c`
(each tip was already reachable on the remote under dev / rp1-cli-port;
only the branch name was missing).

**Already on the remote, untouched (7):** dev, main,
pax/a1-android-shell (see held), pax/pm1-landing-20261030,
pax/rp1-cli-port, pax/rp1-wip-20261101, and integration-1.0's prior history.

**Held (2), with reasons:**

- **pax/a1-android-shell — local tip `2caf3b11` NOT pushed.** The remote
  branch sits at `072de192`, a 2026-11-01 "A1 landing preservation" commit
  that bundles the android-shell WIP as a single commit on `b63dba2`. The
  local line (`722987b` + three cure commits) is a *parallel* representation:
  diverged, and its trees differ from the preservation commit's tree
  (`5d619d39` vs `97977aca` at the tips). A push would need force or a merge;
  force is prohibited and choosing the merge is an Owner/morning decision.
- **pax/fps-arm-d — NOT pushed, by the brief's explicit exclusion** (agent
  mid-build in the integration tree; its branch currently aliases the
  integration tip `830aa9c` locally).

**Census notes, no action:** the p0 and rp0 clones carry stale local `main`
refs (`98c66d7`, `525e115c`) from older lines — remote `main` (`bcc063ca`)
is the live line and was not touched. The t1-companion-slice name existed at
three local tips; they are one line (`012141d` ⊂ `66a43a5a`) plus a bare
alias at `b63dba2`, so the branch was pushed once, at the true tip.

## 6. Release — not cut, deliberately

The Owner's instruction was "either new release or at least git push"; the
push satisfies it. No tag or release was created: the tree's version stands
at 0.4.0 by Owner ruling (D-509) with a version-honesty audit behind it, so
a "1.0" release stamp tonight would contradict a standing ruling. The
release decision is queued for the morning report alongside the crates
publish question.

## 7. Verification (post-push, from the API, not from the pusher's word)

- Remote branch count: 7 → **35**.
- Every branch in §5 re-read from `GET /repos/NTRanch/Torogao/branches`:
  remote tip == local tip for all 29 landed/updated branches.
- Header: remote `pax/integration-1.0` = `955ebc1c`; README at that ref
  opens with `![Torogao](docs/images/torogao-header-v20-black-trio.png)`;
  the PNG blob at that path = local blob SHA, 644,271 B, content SHA-256
  `e86dae6f…` (the D-112 keeper bytes).
- `pax/fps-arm-d` confirmed absent from the remote; `pax/a1-android-shell`
  confirmed unchanged at `072de192`.

## 8. Kept artifacts / follow-ons

- Landing clone kept at
  `~/workspace/torogao-header-landing-20261102/torogao-remote` (branch
  `landing/integration-header` = `955ebc1c`) as the follow-on's input, with
  `api_push.py` (the push mechanism) and `push-results/` (per-branch logs)
  beside it in `~/workspace/torogao-header-landing-20261102/`.
- Morning decisions queued: (a) a1-android-shell reconciliation (merge the
  local cure line into the preservation line, or supersede it); (b) release
  / version question; (c) folding the header commit into the local
  integration clones' working line (see §4 note).
- Bloch candidate filed for the push-route findings:
  `.ai/memory/inbox/1793681741-pax-ntranch-api-push-route.md` in the bloch
  repo (origin_lane restricted, content_label sfw).
