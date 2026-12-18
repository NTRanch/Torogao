---
origin_lane: general
content_label: sfw
evidence: lane record limboai-statecharts-adaptation-20261212 (DESIGN.md section 6, C1)
---
# Lesson candidate - adapting a design that deliberately relaxes a contract

last_verified: 2026-12-12
applies_to: torogao-behaviour 0.1.0
disposition: candidate
scope: repo_task
subject: R-715

When a clean-room adaptation's studied source deliberately relaxes a
contract that the fleet treats as law, the adaptation strengthens the
contract and names the divergence in its design document - it does not
inherit the relaxation. Instance: LimboAI's blackboard set_var is
duck-typed by design ("Not checking type - allowing duck-typing",
blackboard.cpp); declared types are editor metadata there. The fleet's
refusal-over-silent-coercion doctrine makes declared types a runtime
contract in torogao-behaviour: a type-mismatched write is refused with
a named error and changes nothing, and a misdeclared scope link is
refused at load. Recorded as divergence C1 in the lane's DESIGN.md,
with the source's own wording cited as the evidence.
