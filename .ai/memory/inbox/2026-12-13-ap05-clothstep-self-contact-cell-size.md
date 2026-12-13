# Candidate lesson — a broad phase whose cell size is the contact margin prices itself out at cloth scale

Filed by the AP-05 cloth lane, 2026-12-13
(record: ~/workspace/animation-parity-ap05-cloth-20261213/RECORD.md).
Class: mechanism / solver-cost. Roadmap delta: none (grep
decides) — this is an inbox candidate for the bloch lesson pool.

## The situation

The estate's cloth step core (`clothstep`) evaluates a
self-contact penalty through `clothcontact::vertex_triangle_pairs`,
a broad phase whose grid cell size IS the contact thickness
(the DAT/penalty margin, millimetres for cloth: 4–6 mm). A
garment triangle spans ~0.15 m, so one triangle's expanded
AABB covers on the order of 10⁴ grid cells; a 96-triangle
skirt prices every single energy evaluation at ~10⁶ cell
visits. The minimiser evaluates energy dozens of times per
step, so one 60 Hz step of a 60-vertex skirt cost a measured
44.8 s in a debug build — three orders of magnitude past
usable, in a component whose own battery (small cloths,
centimetre thickness) never sees the blow-up.

## The measured cure at the consuming layer

With the penalty stiffness set to zero at the sim layer,
the same step costs 0.007 s and the energy/gradient
trajectory is identical to four decimal places — at garment
gaps the penalty contributes nothing measurable, because
collider non-penetration in this stack is actually enforced
by DAT truncation of proposed displacements, which runs
independently of the penalty stiffness. The sim therefore
drives colliders through DAT and carries the authored
penalty value in its preset bands, unapplied, until the
broad phase is cured at its own layer.

## The generalisable point

A broad phase parameterised by a physical margin inherits
the margin's scale as its cost exponent: cost per primitive
grows as (primitive size / margin)³. Any contact system
whose cell size is tied to a millimetre-scale margin must
either decouple the grid cell from the margin (cell =
primitive-scale, margin = query expansion only) or expect
consumers to route around the penalty term entirely. When
a penalty term and a projection/truncation mechanism both
claim the same contact, measure which one is load-bearing
before paying for both.
