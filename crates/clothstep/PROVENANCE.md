# Provenance — `clothstep`

Clean-room implementation, estate-authored for the NeDO clean-room
programme. Programme record: `~/workspace/video-re-cleanroom-20261210/`
— commission evaluation `EVALUATION.md` §1.1–1.2 (item B1); build
record `records/BUILD-clothstep.md` in that workspace.

Authored from the mechanism description in the commissioning brief
and standard published cloth formulations (incremental potential for
implicit Euler; Baraff–Witkin-style membrane strain; mass-spring
bending/stitches). No upstream NeDO source was fetched, read, or
copied; this crate contains no third-party code. The sibling
`clothcontact` crate is consumed only through its public API (the
brief's stated contract).

## Homing

Homed in torogao under Owner ruling 2026-12-10 (Matt: "Home them in
torogao"), landing branch `pax/cloth-home-20261210` off main
`ccfdbaa4`. From this landing the torogao tree is the code of record
for this crate; the clean-room workspace copies remain in place as
the programme's record artefacts.

Licence: Apache-2.0 — the crate's licence of record, carried
unchanged from the programme workspace (pinned in this crate's
manifest rather than inherited from the torogao workspace, whose
package licence is BSD-2-Clause; the per-crate pin follows the
tree's bundled-crate precedent, cf. `crates/lane-gate`).
