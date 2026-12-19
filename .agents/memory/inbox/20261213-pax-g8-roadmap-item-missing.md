origin_lane: g8-landing-20261212 (Pax lane, G-8 H4-exporters landing)
content_label: roadmap gap — landed programme with no roadmap item
evidence: ~/workspace/g8-landing-20261212/RECORD.md; ~/workspace/animation-gap-g8-20261211/RECORD.md; mirror grep of .ai/roadmap.md for "g-8|g8" returned 0 matches (verified firsthand by the Bevy leg and again by this lane, 2026-12-13)

Finding: torogao's .ai/roadmap.md carries NO G-8 item at
all, although the G-8 programme (animation-gap census layer
G-8: gated motion-clip/2 H4 exporters + the accessor-bounds
cure) is fully landed on main as of 2026-12-13
(da272b87149d855b4427b557586564413d69b121, tree
2ca02a1a8d9b340af3189a81ee292cfe17466f11; Bevy player leg
PLAYER-OK: PASS). The roadmap therefore does not reflect a
completed, on-main capability: a reader planning from the
roadmap cannot see that the clip/2 export path exists, is
gated, and is landed.

Proposed roadmap delta (for Pax to add at gate time): a G-8
item under the animation-gap programme naming the landed
state — H4 exporters + spec leg in torogao-format
(crates/torogao-format/src/clip_export.rs,
src/bin/clip-export.rs, tests/clip_export.rs), the Bevy
verdict leg's PASS, and the landing commit — marked landed
with the record pointers above.
