# Candidate lesson — a retired criterion survives in private copies

Filed by the Animation Parity AP-11 lane, 2026-12-13
(record: ~/workspace/animation-parity-ap11-cert-20261213/RECORD.md).
Class: instrument / criterion-governance. No roadmap item
carries AP-11; this is an inbox candidate for the bloch
lesson pool.

## The situation

The remesh stage build (P0, 2026-12-12) retired the absolute
degenerate criterion (|cross|² < 1e-12, an area floor) in
`census.rs` and replaced it with a dimensionless shape test
(altitude/longest-edge < 1e-3), proving the replacement on
its control set. But `cert.rs` carried a PRIVATE copy of the
retired criterion (its own constant, its own comparison), so
meshfit certificates kept judging degeneracy on the old
criterion after the census had moved — two instruments in
one crate disagreeing about what "degenerate" means, with
nothing failing to announce it.

## The generalisation

When a criterion is retired, the retirement is not done
until every private copy is found and reconciled. A
criterion that lives as a named shared predicate in one
place can be retired by editing that place; a criterion
that has been copied into sibling modules retires only by
a census of its copies. The mining step that found this
copy (a grep for the retired constant's value and shape,
not for its name — the copy had a different name and a
different float width) is the reusable move: search for the
retired VALUE and the retired COMPARISON SHAPE, not the
identifier.

## The second finding (verdict deltas are evidence)

Reconciling the copy changed real verdicts, in both
directions: tiny well-shaped meshes the old floor refused
now certify; metre-scale needles the old floor passed now
refuse; and the CSG plate-cut output, which carries four
genuine sliver faces (altitude ratios 1.9e-4 … 9.2e-4),
stopped certifying — two `csg` tests failed on the
reconciled criterion, not on a defect in the reconciliation
(cause confirmed by measuring the flagged faces). A
criterion change is therefore also an audit of everything
the old criterion was certifying: the delta list belongs in
the deliverable, enumerated by name, and a downstream
failure caused by a TRUE verdict change is a finding about
the downstream artefact, not a reason to weaken the
criterion back.
