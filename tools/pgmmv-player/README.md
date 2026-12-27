# pgmmv-player

A clean-room Pixel Game Maker MV (PGMMV) project player for the
estate's remake work: it loads a title's extracted `project.json`,
censuses it in fathom's format of record, and plays the class's
fighting-game object/action/link model headlessly under a verb
script — deterministic, step-based, no wall-clock, no randomness.

G-T4 (2026-12-27) built this as the class's fleet player, from
fathom's `pgmmv.rs` census of the format and the Baragon worked
title's closure census. All code is estate-authored in torogao's
tree; nothing here is copied from the original engine.

## The format of record

A project is one JSON object. `sceneList` / `objectList` /
`animationList` must be arrays (anything else refuses by name);
entries with `"folder": true` expand recursively to their
`children`. Per object: `actionList` entries carry `objCommandList`
commands (single-payload-key objects with optional `children`), and
`actionLinkList` entries carry a single-key `linkCondition`.
`commonActionSettingList` commands count toward the command census
but not toward actions (fathom's rule). `variableList` /
`switchList` carry initial values; `textList` entries carry
per-locale strings; the player object id comes from
`playerCharacter[0][0]` or `playerObjectList[0].objectId`.

## What plays

The fight runtime is a fixed-step (60/second nominal) simulation of
two objects on a 960-wide stage:

- Link conditions evaluated at step start, A then B, first true
  wins: `waitTime` (frames), `hpZero`, `switchOn`, `switch`,
  `variable`, `variableCompare`, `inputKey`, `always`. Any other
  condition is counted by name in the final stats, never dropped.
- Commands executed on action entry: `switchVariableChange`,
  `attackSetting` + `attackChange` (composing one attack spec per
  action entry), `objectCreate` (projectile whose damage is the
  created definition's first `attackChange`), `objectMove`
  (`dx`, or `behindOpponent`), `soundPlay` (traced). `wait` is
  counted only — duration semantics live in `waitTime` links. Any
  other command is counted by name.
- An attack is live while the action clock is under 3 steps and
  hits a grounded target within range; a defender in the guard
  action (index 3) or holding the `guard` input takes no damage
  (chip 0), per the worked title's rebuild record.
- The motion constants (walk 2/step in neutral, jump velocity 8,
  gravity 1/step², projectile speed 6/step) are this simulation's
  own; the source build's physics tuning (gravity 30.0, jump
  initial speed 50.0 in its own units) is cited in the Baragon
  pack's provenance, not claimed as the sim's.

Link source/target fields (`fromAction` / `toAction`) are this
player's pack contract — the census of record does not name the
format's own link fields, and this README does not pretend
otherwise.

## Scripted play

```
pgmmv-player --content <project.json> [--census]
pgmmv-player --content <project.json> --fight <objA> <hpVarA> <objB> <hpVarB> --script <file>
```

Verbs: `step <n> <inputsA> <inputsB>` (comma lists or `-`),
`assert-var <id> <n>`, `assert-hp <A|B> <n>`,
`assert-action <A|B> <idx>`, `assert-x <A|B> <n>`,
`save <path>` / `load <path>`, `state`, `quit`. A failed assert
exits 1 naming the assert. Save files carry steps, variables,
switches, and per-fighter action/clock/position; projectiles are
cleared on load and an in-flight attack spec is not restored (a
mid-action save resumes without a live hitbox — named, not hidden).

## The Baragon pack

`packs/baragon.json` is a census-reconstructed project in the true
format: Carol (id 1) and Boragon (id 60) with the closure census's
action vocabulary and the measured `attackChange` distribution
(light 5, heavy 10, projectile class 20, super 100) over the
rebuild record's choreography (HP 256, guard chip 0, guard cancel,
burst, teleport, fatality). The original title's `project.json`
does not survive (the original was removed after its withdrawn
closure), so the pack's `_provenance` field says plainly: this is
reconstructed from the census, not the lost original. The next
PGMMV title's surviving `project.json` is what turns the loader's
proof from format-true to title-true.

Gate: `scripts/baragon-play.txt` plays the full choreography —
light combo, heavy (+1 SP), a guarded light (chip 0), guard-cancel,
projectile, teleport, save, super, burst, load (state restored
exactly), two supers, and a light-combo fatality to KO — ending in
`SCRIPT OK`.

## Gates

```
cargo test --release
./target/release/pgmmv-player --content packs/baragon.json --census
./target/release/pgmmv-player --content packs/baragon.json \
    --fight 1 1 60 3 --script scripts/baragon-play.txt
```
