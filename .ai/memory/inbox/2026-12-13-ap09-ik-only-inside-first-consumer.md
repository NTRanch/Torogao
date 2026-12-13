# Bloch candidate — AP-09: a solver that only works inside its first consumer is not a runtime capability (2026-12-13)

Finding: torogao's analytic IK solvers (G-4, `crates/torogao-format/src/ik.rs`)
were landed and batteried, and consumed by exactly one consumer — the G-9
motion-contact corrector, whose §5 hierarchy calls them as an internal step.
No scene could stage a hand or gaze goal outside that corrector: there was no
goal type, no attainment measurement, and the pole point came from wherever
the first consumer happened to put it. The capability existed; the surface
did not. AP-09 (`ik_scene.rs`) is the cure shape: named goals (two-bone,
hand-effector with orientation, look-at) as evaluator-side services over the
unchanged solvers, per-goal attainment measured against the authored goal
(position mm / orientation deg / shortfall mm — an unreachable goal reports
its shortfall, never a clamped pass), and pole discipline taken from the
target keyframe (ledger L-309), not the raw pose.

Generalisable lesson: when a mechanism lands inside its first consumer, the
landing record should name the standalone surface as a remainder at landing
time — otherwise the estate's census reads BUILT-UNPROVEN for a capability
that is, from any other consumer's seat, still missing. The tell: grep for
callers; one caller inside one pipeline means the surface is the remainder.

Evidence: `~/workspace/animation-parity-ap09-ik-20261213/RECORD.md`;
programme register AP-09 (Layer 11, criterion Z-02).
