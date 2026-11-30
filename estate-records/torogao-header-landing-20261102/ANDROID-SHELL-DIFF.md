# a1-android-shell divergence — read-only tree diff (D-621)

Diagnosis only. No merge, rebase, cherry-pick, reset, push, or branch movement
was performed. Every SHA, list, and count below was produced by a foreground
git command in `~/workspace/torogao-header-landing-20261102/torogao-remote`
(both tips' objects are present in that clone; the local tip was cross-checked
in `~/workspace/torogao-a1-20261028/torogao`, whose `pax/a1-android-shell`
branch points at exactly `2caf3b11`).

## 1. Fork structure and commit lists

The two lines **share history**. Merge-base (`git merge-base 2caf3b11 072de192`):

- `b63dba2c3e809092d23329b9b7e9acf515437b49` — 2026-10-28 12:28 UTC, Pax —
  "Landing: Persona area preview videos + README index"

Neither tip is an ancestor of the other (both `--is-ancestor` checks fail).

**Remote line — 1 commit past the merge-base:**

| Commit | Date | Subject |
|---|---|---|
| `072de192923649eb573c86803c698a46922f4394` | 2026-11-01 13:35 −0800 | A1 landing preservation (Pax, 2026-11-01): android shell WIP — torogao-android, torogao-accel, torogao-voice crates; manifest edits (debug.keystore excluded: generated artifact) |

One squashed bundle commit: 52 files changed, 12,642 insertions, 0 deletions.
Tree: `97977aca4403c8cab925684dc05ef6a4446b472f`.

**Local line — 5 commits past the merge-base:**

| Commit | Date (UTC) | Subject |
|---|---|---|
| `1629d7ff091c3aaeb436f002831e0266c9749a79` | 2026-10-28 14:23 | Land the voice workstream: torogao-voice + torogao-accel (D-219) — 36 files, +9,523 |
| `722987bcc6e25a150bae6b3f0df06de99c2bb014` | 2026-10-28 15:20 | Android stage A-1: torogao-android shell crate (Route 1, winit android-activity) — 19 files, +3,122 |
| `16e8fcb0932af368796426116d03441b948283ef` | 2026-10-28 16:06 | ANDR-REQ-12 cure: deterministic transcendental math on the simulation path (D-231) — 8 files, +137/−11 |
| `655676b9760b1edc7855a0061ddff58b0a018b3a` | 2026-10-28 16:10 | A-1 cure round: stage-header budget fix (B1 defect) + adversarial adds — 7 files, +361/−35 |
| `2caf3b11ac1c2e2c4c9555cff18e1dbae56c847b` | 2026-10-28 16:19 | A-1 cure round: clippy fixes for the new budget tests (const assertions -> compile-time guard + runtime checks) — 1 file, +15/−8 |

Tip tree: `5d619d39abef4a19de71c443e99dae4d9461fb20`.

## 2. File-level tree diff

**Paths existing on one side only (tip vs tip): exactly one.**

- `crates/torogao-android/packaging/.gitignore` — exists **only on the local
  line** (added by `722987b`). Content, 3 lines: `out/`, `out-arm64-v8a/`,
  `out-x86_64/`. The preservation bundle dropped it.
- No path exists on the remote side that the local side lacks
  (`git diff --name-status 072de192 2caf3b11` contains no `D` entries).

**The decisive comparison** — remote tip vs the local line at `722987b`
(crate landing complete, before the cure commits):

```
$ git diff --name-status 072de192 722987b
A	crates/torogao-android/packaging/.gitignore
 1 file changed, 3 insertions(+)
```

The preservation commit's tree is **byte-identical** to the local tree at
`722987b` except for the dropped `.gitignore`. The bundle is a squashed
re-commit of local commits `1629d7f` + `722987b` — same files, same content,
one commit instead of two.

**Tip vs tip: 16 files differ, 508 insertions, 46 deletions** — every one of
them is explained by the three local cure commits, which the remote line
never received:

| File | +/− | Carried by |
|---|---|---|
| `crates/torogao-engine/src/detmath.rs` (new) | +117/0 | `16e8fcb` — new deterministic-transcendental-math module |
| `crates/torogao-engine/src/math.rs` | +3/−3 | `16e8fcb` — sim path rewired to detmath |
| `crates/torogao-engine/src/physics.rs` | +9/−4 | `16e8fcb` |
| `crates/torogao-engine/src/automation.rs` | +3/−3 | `16e8fcb` |
| `crates/torogao-engine/src/puppet.rs` | +2/−1 | `16e8fcb` |
| `crates/torogao-engine/src/lib.rs` | +1/0 | `16e8fcb` — detmath export |
| `crates/torogao-engine/Cargo.toml` | +1/0 | `16e8fcb` |
| `Cargo.lock` | +1/0 | `16e8fcb` |
| `crates/torogao-android/src/layout.rs` | +148/−8 | `655676b` + `2caf3b1` — stage-header budget fix, budget tests, clippy cure for those tests |
| `crates/torogao-android/src/shell.rs` | +77/−25 | `655676b` |
| `crates/torogao-android/src/settings.rs` | +39/0 | `655676b` — adversarial adds |
| `crates/torogao-android/src/audit_phone.rs` | +29/−2 | `655676b` |
| `crates/torogao-android/src/storage.rs` | +27/0 | `655676b` |
| `crates/torogao-android/src/perf.rs` | +26/0 | `655676b` |
| `crates/torogao-android/src/evidence.rs` | +22/0 | `655676b` |
| `crates/torogao-android/packaging/.gitignore` (local only) | +3/0 | `722987b` |

Everything else both sides added from the merge-base — the full
torogao-accel, torogao-android, and torogao-voice crates, the workspace
`Cargo.toml`/`Cargo.lock` edits, the `torogao-app/Cargo.toml` edit — is
content-identical between the tips.

## 3. Judgment: (d) — the local line strictly supersedes the remote line

The divergence arose as (a) — same work, different history (a squashed
preservation bundle vs the original two landing commits) — but the operative
fact is (d):

- **Remote-unique work: none.** Zero remote-only paths; zero remote-only
  content. Everything in `072de192` is present, byte-identical, in the
  local line at `722987b`.
- **Local-unique work: four items.**
  1. `722987b`'s `crates/torogao-android/packaging/.gitignore` (3 lines,
     APK output dirs) — dropped by the preservation bundle.
  2. `16e8fcb` — ANDR-REQ-12 cure (D-231): deterministic transcendental
     math (`detmath.rs`) on the engine simulation path.
  3. `655676b` — A-1 cure round: stage-header budget fix (B1 defect) +
     adversarial test adds across seven android-shell sources.
  4. `2caf3b1` — clippy fixes for the budget tests added by `655676b`.
- Not (b): there is no remote-side work to compose. Not (c): nothing
  conflicts — the remote side never touched any file after the bundle, and
  the bundle's content matches the local landing exactly.

No work is lost on either side. The only fidelity gap is the dropped
`.gitignore`, and it survives intact on the local line.

## 4. Merge recommendation

**Cherry-pick the cure set onto the remote line, then restore the
`.gitignore`, and prove tree equality before pushing.**

1. On top of remote `072de192`: cherry-pick, in order, `16e8fcb`,
   `655676b`, `2caf3b1`. Expected clean: each cure commit touches only
   files whose content at `072de192` is byte-identical to its content at
   the cure commit's parent (proven by the §2 comparison — the remote
   tree equals the `722987b` tree on every file the cures touch; no cure
   commit touches the `.gitignore`).
2. Restore `crates/torogao-android/packaging/.gitignore` from `722987b`
   as one small commit.
3. Acceptance gate: the resulting tree hash MUST equal
   `5d619d39abef4a19de71c443e99dae4d9461fb20` (the local tip tree). If it
   does, the reconciled line provably contains everything both sides had.
4. Push as a fast-forward (`force=false`) via the proven Git Data API
   route (the D-616 `api_push.py` mechanism recreates commits SHA-exactly;
   the replayed cure commits will get new SHAs on this line, which is
   expected and harmless — the local a1 clone's branch should then be
   re-pointed to the reconciled remote line, since its `2caf3b11` chain
   becomes the superseded representation).

**Cost:** ~4 commits, minutes of work, one tree-hash check.
**Risk:** low. The tree-equality gate makes content loss mechanically
impossible to miss. The only residue is history shape: the remote branch
keeps its preservation commit as the landing record, with the cures
replayed on top.

**Alternatives considered and set aside:**

- *Merge the lines:* merging `072de192` into the local line hits add/add
  conflicts on the seven cured android files (both sides "added" them
  relative to the merge-base, with different tip content), requiring manual
  resolution for zero benefit over the cherry-pick route.
- *Local-canonical by force-push:* prohibited by standing rule, and
  unnecessary — the fast-forward route above reaches the identical tree.
- *Remote-canonical:* would discard the three cure commits and the
  `.gitignore` — the only real work in the divergence. Rejected.
