Torogao 0.4.0 is the integration milestone: the TRUE 1.0 integration is complete at this commit. The version stays 0.4.0 by deliberate ruling (D-509) — this release is not the 1.0.0 stamp.
**Status: work in progress.** This 0.4.0 milestone is a working build, not a finished release — see Known gaps below.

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
