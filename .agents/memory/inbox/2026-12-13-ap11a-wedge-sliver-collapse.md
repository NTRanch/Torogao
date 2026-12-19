# Candidate lesson — a wedge sliver cannot be retriangulated away; close it by collapsing its short edge

Filed by the Animation Parity AP-11a lane, 2026-12-13
(record: ~/workspace/ap11a-csg-sliver-cure-20261213/RECORD.md).
Class: geometry / mesh-repair. No roadmap item carries
AP-11a; this is an inbox candidate for the bloch lesson
pool. Companion to the AP-11 candidate filed the same day
(2026-12-13-ap11-retired-criterion-private-copy.md): that
one is about the criterion; this one is about the artefact
the criterion exposed.

## The situation

Reconciling cert.rs to the census shape test (altitude /
longest-edge < 1e-3) made the CSG plate-cut output stop
certifying: 4 genuine sliver faces, in two provenance
classes — 2 born in BSP polygon fans (a split plane passing
within microns of an existing vertex leaves a needle-shaped
fragment of genuine surface, and any fan of it contains a
needle triangle) and 2 born in the T-junction stitch
(centre-fan triangles over rim-chord edges whose base is
two genuinely distinct split points ~0.007 m apart).

All four are wedges: two vertices lie in nearly the same
direction from the third.

## The failed cure (measured, then reverted)

Longest-edge bisection at the end of the stitch: the
children of a bisected wedge are similar to the parent —
altitude and edge halve together — so refinement chases a
limit point Zeno-style and never crosses the shape
threshold. Measured: a 2,048-split budget exhausted, the
degenerate count grew 4 -> 4,070, the split points
converging geometrically on the wedge apex foot. Cure v1
was reverted in full.

## The generalisation

When a degenerate face is a wedge (two vertices in nearly
the same direction from the third), retriangulation cannot
cure it: every subdivision of a wedge is wedge-shaped.
Close the wedge instead — collapse its short edge, merging
the two nearly-coincident-direction vertices. The collapse
is safe exactly when both endpoints lie on the same surface
feature (the same rim arc, the same straight edge): the
surface then moves by at most half the collapsed edge, and
for points on an arc the true deviation is the sagitta
(~1.2e-5 m for the rim pair of record). The cure of record
gates the collapse on a needle rule (shortest edge at most
0.05 x longest, bounding vertex movement to a fortieth of
the local feature) and admits a merge only when every other
incident triangle keeps orientation and area under it — no
flips, no new zero-area faces. Landed as refine_slivers in
crates/torogao-meshfit/src/csg.rs (branch commit 78c86a55,
landed on main as 9cf7e411); post-cure sliver census on the
affected output is 0, and the cured pair of tests passes
with the full crate battery failure set otherwise unchanged.
