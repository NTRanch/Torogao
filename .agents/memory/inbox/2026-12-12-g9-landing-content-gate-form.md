# Candidate lesson — landing content gates: strict vs containment form

Filed by the G-9 wholesale landing lane, 2026-12-12
(record: ~/workspace/g9-wholesale-landing-20261212/RECORD.md).
Class: process / gate-form. No roadmap item carries G-9;
this is an inbox candidate for the bloch lesson pool.

## The situation

A landing brief required per-file byte-identity between
the landed tree and the branch tip for every file the
branch touched. Between the branch point and the landing,
main had independently advanced two of those files
(lib.rs gained three module registrations; FORMATS.md
gained two sections). On ANY merge that preserves main's
landed content, whole-file byte-identity with the branch
tip is unattainable for those shared files — the gate as
literally stated cannot pass, and forcing it would mean
deleting main's landed work.

## The form that worked

Ruled BEFORE the merge, and recorded in the lane record
ahead of the act:

- Files the branch CREATES (new at the branch tip, absent
  on main): strict byte-identity against the tip blobs.
- Files the branch MODIFIES that main also advanced:
  containment form — the set of lines the merge adds
  relative to main must be identical to the set of lines
  the branch's own commits added relative to their base,
  and nothing of main's may be removed (the whole-tree
  diff vs main was additions-only: 8 files, +6,056/−0).
- The charter file of record is held to strict identity
  in all cases (it was branch-new here).

Both forms were verified mechanically (blob hashes for
the strict set; added-line diff equality for the
containment set), on the first merge and again on a
re-merge after main moved mid-landing.

## The generalisable point

A byte-identity content gate is a statement about a
two-tree relationship; when a third tree (advanced main)
enters, the gate needs a stated form per file class
BEFORE the merge, or the lane will either fail a good
landing or quietly weaken the gate mid-flight. Briefs
that mandate byte-identity for landed content should
name the containment form for shared files up front.
