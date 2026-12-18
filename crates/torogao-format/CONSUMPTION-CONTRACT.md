# Consumption contract — torogao-motion-clip/2

The duties a consumer of frozen `torogao-motion-clip/2`
documents accepts. The format itself is specified in
FORMATS.md; this note pins the obligations that live
outside the document bytes.

## Frame-zero realignment (negative-time sidecars)

A clip converted from a source with pre-roll keys
(negative key times) was re-based at conversion: its
frame 0 is the source's earliest key, not the source's
time 0. The producing converter records the offset as
`frame_zero_source_time` (seconds; negative) in the
clip's sidecar and in the conversion index.

A consumer that places more than one clip on a shared
timeline — a scene runtime stepping several players, a
timeline compiler, an exporter — MUST offset each clip
by its `frame_zero_source_time`, converted to frames at
the clip's own declared rate, before aligning it against
anything else. A clip whose sidecar carries no
`frame_zero_source_time` (or that has no sidecar) aligns
at 0. Ignoring the field does not corrupt the clip; it
misaligns it against its siblings by exactly the
pre-roll the source authored.

The duty binds `torogao-scene` (lane F's scene runtime,
branch `pax/modapp-scene-runtime-20261217`) when it
consumes converted clip sets: its AnimationPlayer
playback was proven against the title's scene-side
animation data, and wiring lane C's frozen clips into it
is the follow-on that accepts this duty. First corpus
under this contract: Modification App 0.12.3 — 10
re-based clips, listed with their offsets in the
conversion's LOSS-REPORT.md (primo
`/mnt/bulk2/re-homes/modification-app/extraction/animations/`).
