# agtk-player — the fleet player for the Cocos2d-x (AGTK) class

G-T14 (2026-12-27). The corpus class fingerprinted by
`libcocos2d.dll` is uniformly **AGTK** (Action Game Tsukuru MV /
Action Game Maker MV, KADOKAWA): a Cocos2d-JS runtime (SpiderMonkey
33, stock Cocos2d-JS 3.x JSB framework) executing the `Agtk` API
over one project database. There is no Lua posture, no native-C++
posture, and no `.csb`/`.ccbi` instance in the corpus.

Fathom (Qompass-side) censuses and decrypts this class's data
layer; this tool is the torogao-side **player**: it decrypts a
title as shipped and steps its scenes headlessly under a generic
AGTK action interpreter.

## Usage

```
agtk-player census  <game-dir>
agtk-player decrypt <game-dir> <out-dir>
agtk-player play    <game-dir> [--boot 41] [--title 23] [--budget 3600] [--settle 600]
```

`<game-dir>` is the title folder (the one holding `Resources/`),
a `Resources/` folder, or a folder holding `data/` directly.

## Data format of record

- `Resources/data/info.json` — plaintext; carries a base64 `key`:
  the operative key wrapped by Weakfish-CBC under a fixed IV
  (`pgmmv.rs`), trailing NULs stripped.
- `Resources/data/project.json` and `Resources/plugins/NNN.js` —
  `enc`-framed CBC ciphertext (byte 3 = final-block padding
  count). Operative key ≤ 8 bytes → Weakfish-CBC; longer →
  Twofish-CBC with a per-file subkey derived from the plaintext
  length. Framework scripts (`init.js`, `prepare.js`) and assets
  are plaintext.
- The project database is one JSON document: folder-nested
  `sceneList` / `objectList` / `animationList` / `textList`, each
  object carrying `actionList` + `actionLinkList` over numeric
  command/condition types with single-key payloads, plus
  `transitionFlow` (the scene-flow graph; links key on flowScreen
  ids, `sceneMenuId` maps screen → scene).

## Provenance

- `json.rs`, `project.rs`, `interp.rs`, `save.rs` are ported from
  the estate's Agnietta cleanroom build (estate-authored clean-room
  code over this same project format), minus its per-title game
  module and its JS plugin engine. Additions in the port: the
  transition-flow successor model (`Project::flow_next`), command
  35 `sceneTerminate`, and a local SplitMix64 `Rng`.
- `pgmmv.rs` is written for this tool: Weakfish per the scheme of
  record; Twofish from the public specification (Schneier et al.
  1998; q permutations generated from the defining nibble tables as
  in Gladman's public implementation), pinned by the published
  zero-key vectors and by byte-identity against fathom's golden
  outputs on a real title. Fathom's code is not copied.
- `plugins.rs` is a state-only seam: plugin state the save format
  persists is held verbatim; plugin commands/conditions/scripts are
  counted by name, never silently dropped. No JS engine.

## The proof checkpoint (revenge_of_yagiri-1.0)

Boot scene 41 （企業ロゴ — the head of the title's own transition
flow, 41 → 23), no input: the logo scene terminates and the title
scene (23) loads within the frame budget; 600 settle frames run;
the final state hash is deterministic and twin runs are
byte-identical; a snapshot restored into a fresh world reproduces
the uninterrupted run's 300-frame hash suffix; and the class's own
`loadFile` (command 55), run by the title object's initial action,
applies a snapshot's stores to a fresh world. Decrypt output is
byte-identical to fathom's golden files, and the loader census
reconciles with fathom's `census_pgmmv_project`. Gate numbers are
in the G-T14 account (hatch corpus-build-gaps workspace).

## Residuals (named)

- Presentation is a state hash + transcript, not a window (the
  fleet's headless-player precedent).
- Plugin JavaScript is not executed (counted by name). A title
  whose checkpoint path needs plugin state changes commissions the
  JS engine as a follow-on.
- Flow successors that depend on switch state at termination are
  refused by name (the title scene's exits are of that kind); only
  the unique termination-only successor is followed.
- The interpreter covers the command vocabulary the cleanroom
  closure implemented; everything else is counted by type in the
  run census, never silently dropped.
