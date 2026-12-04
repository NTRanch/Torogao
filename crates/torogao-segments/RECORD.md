# B1 RECORD — Cinematic segment manifest + scene player

Lane: B1 (Pure Onyx audit commission, 2026-12-04; AUDIT.md §7).
Seat: primo `~/.local/share/pax/pure-onyx-builds-20261204/b1-cinematic-segments/`
Crate: `cinematic-segments` 0.1.0 (development register), Rust,
`#![forbid(unsafe_code)]`, deps exactly the cinematic-core tranche-1
set (serde, serde_json with `float_roundtrip`, sha2). Built with
primo cargo 1.100.1. Mechanism only (Bloch): the format and all
fixtures are content-neutral; fixture names are `actor-a`/`actor-b`/
`watcher-a` and `fixture/*.clip` references. Nothing landed into any
estate tree; nothing pushed.

Sources read for this lane: AUDIT.md §§3–5, 7;
PACK-pure-onyx.md §7; PATTERNS.md CIN-1/2/5; cinematic-core
RECORD.md + SPEC.md (cinematic-shot/1, landed ardor/meister) — this
crate is its missing segment-grammar tranche, in the same house
style (canonical JSON minus `freeze`, sorted keys, compact
separators, shortest-round-trip floats, typed refusals, CLI as a
thin shell over the crate API).

## What was built

### 1. `segment-manifest/1` format (`src/validate.rs`, `src/model.rs`)

One JSON document: `format`, `title`, rational `rate`, `entry`,
`embargo_frames`, `participants[]` (`id` + `prior_state`),
`spectators[]` (`id` + `parking` [x,y,z] as data), `camera`
(`base_position` + `follow_clamp {min, max}` — the playable-area
bounds as a data record, per CIN-5 / PACK §7.3), and `segments[]`.

Each segment carries: `name`; `kind` ∈ {intro, loop, transition,
finisher_start, finisher_loop, outro, outro_loop} (the Pure Onyx
segment grammar, CIN-2); a motion-clip/2 clip reference
(`clip {format: "torogao-motion-clip/2", ref, freeze}` — string
consistency only; the clip's own freeze recompute stays with the
clip format's gate tool, the cinematic-core §3 boundary);
`duration_frames`; `loop {min, max}` count range; optional
`transition_frame` (transition point inside the segment);
per-segment `camera {shake_intensity, shake_duration_frames}` —
shake as data fields on the record, evaluated by the player
(CIN-5 form (c)); and **both authored exit paths as required
keys**: `on_complete` and `on_interrupt`, each a segment name or
`"END"`. Deleting either key is a refusal, not a default.

Freeze follows cinematic-core §2: validate → canonical bytes
(document minus `freeze`) → `freeze.hash` = SHA-256. Twin freezes
byte-identical; a tampered frozen document refuses
`SEG-FREEZE-MISMATCH`.

Typed refusals (all reached by named tests): SEG-FORMAT,
SEG-MISSING-SEGMENT, SEG-LOOP-RANGE, SEG-KIND, SEG-CLIP,
SEG-CAMERA, SEG-CLAMP, SEG-DURATION, SEG-DUPLICATE,
SEG-TRANSITION, SEG-FREEZE-MISMATCH, SEG-LIMIT, SEG-PLAY.

### 2. Generic scene player / evaluator (`src/player.rs`)

`play(manifest, PlayInputs) -> Trace` (`segment-trace/1`), plus the
`seg-player` CLI (`check` / `freeze` / `play`, mirroring
`cine-core`'s grammar; refusals print `SEG-*: …` to stderr, exit 2).

- **One director clock slaving N actors.** A single tick counter
  drives every participant and spectator; there is no per-actor
  clock.
- **Surrender with retention and restoration.** At tick 0 each
  participant emits `surrender {from_state: <authored prior_state>,
  to_state: "SlavedToDirector"}`; on scene end — completion,
  interruption, or timeout — each emits `restore` back to its
  retained prior state.
- **Spectator parking as data.** Each spectator emits `park` with
  its authored `parking` position at tick 0.
- **Part/loop counters.** Every `segment_start` carries a
  monotonically increasing `part_index`; every loop pass carries
  `loop_index` against `loops_planned`. Loop counts are play
  inputs, each checked against the segment's authored range
  (absent = `loop.min`).
- **Transition points.** A segment's `transition_frame` emits a
  `transition_point` event on every loop pass.
- **Both exit paths exercised.** Completion follows `on_complete`
  chains. An interrupt signal (`interrupt_at_tick`) or clock
  budget exhaustion (`max_ticks`, reason `timeout`) takes the
  current segment's authored `on_interrupt`; the exit segment
  plays once through (single pass), then the scene ends and
  states restore.
- **Re-trigger embargo.** The trace stamps
  `embargo_until_tick = end_tick + embargo_frames`;
  `Trace::can_retrigger(tick)` is false before it, true at/after.
- **Camera-as-fields.** Per-frame trace entries carry
  `shake_offset` (deterministic splitmix64-of-tick, integer-only,
  bounded by the segment's authored intensity, active only for
  its authored duration) and `camera_position` =
  `base_position + shake_offset` clamped component-wise into the
  manifest's `follow_clamp`.

**Determinism:** evaluation is a pure function of (manifest,
inputs) — no clock, no RNG state, no environment floats. Same
manifest + same inputs → byte-identical trace (twin-run gated,
with a differing-input positive control that must change the
hash).

## Gates (primo, 2026-12-04, same session as the build)

Suite split validation / adversarial, per the commission:

| Suite | Count | Result |
|---|---|---|
| unit (canonical) | 1 | PASS |
| validation (`tests/validation.rs`) | 12 | PASS |
| adversarial (`tests/adversarial.rs`) | 20 | PASS |
| **Total** | **33** | **33 passed / 0 failed** |

`cargo fmt --check` clean after `cargo fmt`; `cargo clippy
--all-targets` — no warnings in the crate's own code (one
manifest-level note: the `serde` dependency is declared for
house-style parity with cinematic-core's Cargo.toml and is
currently unused by the code; retained deliberately, named here).

Named gates:

- **Golden round-trip byte-identical** — TRIPPED/PASS:
  `fixtures/golden-manifest.json` freezes to
  `fixtures/golden-frozen.json` byte-for-byte (file sha256
  `d22cb67dcdd3e6aaa83bee2acb4dfe32e32a22a34982e7978935b8d6d9eeb459`;
  freeze hash `368abb57314e7a3264a3774d1de7bd6981ab2e9cd32eb4ec532e11daa3f03574`),
  and freeze → serialise → reparse → re-freeze reproduces the
  same bytes.
- **Twin-run determinism** — TRIPPED/PASS: two `play` runs over
  the golden manifest (API and CLI) are byte-identical; CLI
  trace sha256
  `4026fa50f3c9eeef54afb98c1cbab8b3d28c65d4ea03ff053f548f29bbec9968`.
  Positive control: loop choice 3 vs 2 changes the trace hash.
- **Planted control — missing segment refused by name** —
  TRIPPED: `on_complete: "no-such-segment"` →
  `SEG-MISSING-SEGMENT: segment 'opening' on_complete references
  missing segment 'no-such-segment'` (test + CLI, exit 2). Entry
  and play-input variants also gated.
- **Planted control — inverted loop range refused** — TRIPPED:
  `loop {min: 4, max: 2}` on `main-loop` → `SEG-LOOP-RANGE`
  naming the segment (test + CLI, exit 2); zero-min variant also
  gated.
- **Planted control — interruption mid-loop lands on the
  authored exit** — TRIPPED: interrupt at tick 25 (frame 3 of
  loop 2 of `main-loop`, loops=4) → exit event
  `{segment: "main-loop", path: "interrupt", tick: 25, to:
  "early-outro"}`; `early-outro` plays (ticks 25–31), scene ends
  at tick 32 with reason `interrupt`, both participants restore,
  embargo until tick 77. Timeout variant gated separately
  (reason `timeout`, same authored exit).
- All remaining SEG-* refusals reached by named adversarial
  tests (kind, format, duplicate, transition, camera ×2, clamp
  ×2, clip, duration, freeze-mismatch, missing-exit-key).

## Design notes / limits (named, not hidden)

- An interruption-exit segment plays a single pass regardless of
  its authored loop range — an exit is an exit; looping an exit
  would re-open the scene the interrupt closed. Stated here as
  the player's one semantic choice beyond the schema.
- Segment chains are followed by name with a 100 000-segment
  guard (SEG-PLAY) so a cyclic `on_complete` graph cannot spin
  the director clock forever; authoring acyclic chains is the
  author's side of the contract.
- The player evaluates the segment/clip *schedule* and camera
  data; rendering pixels and re-checking embedded clip freezes
  belong to the renderer and the clip format's own gate tool
  respectively (cinematic-core §3 boundary, kept).

## Status

**status: built+gated, landing PROPOSED** — `segment-manifest/1`
ratification is the Owner's (AUDIT.md §8 D4); the T7 tool surface
(`segment_manifest_validate`, …) waits on that ratification and
was not built. Seat crate only; no estate tree touched, no push.
Build artifacts (`target/`, 139 MB) removed from the seat at lane
end per the task-end cleanup rule; `Cargo.lock` retained.
