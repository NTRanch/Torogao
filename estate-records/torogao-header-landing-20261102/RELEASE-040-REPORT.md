# Torogao v0.4.0 release — tag + GitHub release report

Owner ruling D-626 (2026-11-03 00:19 PST): cut the v0.4.0 release — one tag
plus GitHub release notes — on NTRanch/Torogao. **Outcome: DONE.** Exactly
one tag (`v0.4.0`) and one release were created via the NTRanch Git Data
API route (`custom.github-ntranch` helper, identity verified live as
NTRanch, id 345522561). Nothing else was pushed or published; no local
branch was moved; no crates action was taken.

## 1. Pre-flight (read-only, all foreground)

- **Existing tags: none.** `GET /repos/NTRanch/Torogao/tags` → `[]`;
  `GET /repos/NTRanch/Torogao/git/refs/tags` → 404 (GitHub's no-tag-refs
  state, confirmed against the empty list). `v0.4.0` did not exist, so no
  stop condition triggered.
- **Target commit confirmed as the live remote tip:**
  `GET /git/ref/heads/pax/integration-1.0` →
  `955ebc1c3583efbd591f65bf1afdd531367f4976` — unchanged since the D-622
  adoption. The commit object reads back with message "docs: adopt v20-black
  header as repo header (Owner keeper, D-112)", author/committer
  Pax <pax@qompass.ai>, tree `c1fa0195…`, parent `917f1538…`.

## 2. Tag

- **Annotated tag** (the API route supports tag objects, so no lightweight
  fallback was needed).
- Tag object: **`324e8c4c1af33e0c05912106cb245c6df60af759`**
  (POST /git/tags; message "Torogao v0.4.0 — integration milestone
  (D-626)"; tagger Pax <pax@qompass.ai>).
- Ref: `refs/tags/v0.4.0` → `324e8c4c…` (POST /git/refs), object type `tag`,
  whose target is commit `955ebc1c3583efbd591f65bf1afdd531367f4976`.

## 3. Release

- Release id **432428632**, published 2026-11-03T08:20:38Z.
- URL: https://github.com/NTRanch/Torogao/releases/tag/v0.4.0
- Name: "Torogao v0.4.0", tag `v0.4.0`, draft: false.
- **Marked prerelease** — my call, flagged here for the record: 0.4.0 is a
  pre-1.0 milestone and the notes themselves state this is not the 1.0.0
  stamp; the flag is one reversible API/UI toggle if the Owner wants it
  as a full release instead.

### Notes text, exactly as published

```markdown
Torogao 0.4.0 is the integration milestone: the TRUE 1.0 integration is complete at this commit. The version stays 0.4.0 by deliberate ruling (D-509) — this release is not the 1.0.0 stamp.

## What's in

- TRUE 1.0 integration complete; full test suite at 424 passed / 0 failed / 1 ignored at this commit.
- The v20-black header adopted as the repo header.
- AUTH-G converged (C-1 through C-11).
- Determinism freeze (D-538) proven cross-machine.
- Takes preserve all 52 raw ARKit channels (D-553).
- Proof game "The Listening Room": its 135-op log replays byte-identically (verified three times).

## Known gaps

- D-506 screen-capture verification is still pending: the Persona UX is backed by tests and audit dumps, not yet by capture verification.
- No authoring verb creates AudioBinding rows yet (criterion-ledger caveat).
- The Alma LRF-305 question remains open (criterion-ledger caveat).
- Presentation interpolation (fps arm D) lives on its own branch, `pax/fps-arm-d`, and is not in this tag.
```

(The published body is byte-identical to the source file
`release-notes-v0.4.0.md` beside this report; the em-dash and wording above
are the file's.)

## 4. Verification (post-create read-back, from the API)

All checks PASS (`release_verify.py`, run after creation):

- `refs/tags/v0.4.0` → `324e8c4c1af33e0c05912106cb245c6df60af759`, type `tag`.
- Tag object `324e8c4c…`: tag `v0.4.0`, tagger Pax <pax@qompass.ai>,
  target `955ebc1c3583efbd591f65bf1afdd531367f4976`, type `commit`.
- Release 432428632 at the URL above: name/tag as sent, prerelease true,
  draft false, published_at 2026-11-03T08:20:38Z, and **body byte-identical
  to the notes file that was sent**.

## 5. Artifacts / follow-ons

- Scripts kept beside this report in
  `~/workspace/torogao-header-landing-20261102/`: `release_tag.py`,
  `release_create.py`, `release_verify.py`, and
  `release-notes-v0.4.0.md` (the exact notes source).
- Bloch candidate filed for the tag/release route findings:
  `.ai/memory/inbox/1793683300-pax-ntranch-api-tag-release-route.md`
  (origin_lane restricted, content_label sfw).
- The tag is permanent by standing rule: it is never moved or recreated.
  If the release notes need correction, that is an edit to the release
  (reversible) or a new ruling — not a tag change.

## 6. Amendment — D-628 (2026-11-03 00:22 PST): full release + WiP line

Owner ruled the release be a **full release** (reversing the prerelease call
in §3) with an explicit work-in-progress note added. Executed via one PATCH
to release 432428632 (`release_flip.py`; drift pre-check in
`release_flip_check.py`):

- Pre-check: live body SHA-256 `ccdabc9a…` matched the kept notes file
  exactly (no drift), prerelease true — the edit proceeded on that basis.
- Change: `prerelease` true → **false**, and exactly one line inserted
  directly after the intro line, nothing else changed, nothing removed:
  "**Status: work in progress.** This 0.4.0 milestone is a working build,
  not a finished release — see Known gaps below."
- Read-back verdicts (fresh GET after the PATCH): **prerelease false**,
  draft false; body diff vs the pre-amendment notes = **exactly the one
  added line, zero removed**; amended body SHA-256 `5d6f8059…`.
- `release-notes-v0.4.0.md` was rewritten to match the now-published body
  exactly, so §3's "Notes text, exactly as published" remains true only
  with this amendment applied — the published body is the file's current
  content. The tag was not touched.
