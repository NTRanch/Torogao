# kag-player

The KiriKiri build route for the corpus (gap G-T7): reads XP3
archives and plays KAG scenario scripts (`.ks`) deterministically.

- XP3 reader: classic and extended header forms, plain or
  zlib-compressed index, protected entries refused by name.
  Includes a bounded, std-only DEFLATE/zlib decoder.
- KAG interpreter: flow tags execute (jump/call/return, labels,
  `[link]` choices from scripted indices); presentation tags are
  recorded as a canonical event trace with an FNV-1a hash; TJS
  (`eval`/`iscript`/`emb`/`if`) is recorded as opaque events and
  never executed.
- Save/load: a bookmark (storage, item index, call stack, trace
  length + hash) resumes with a trace that is exactly the
  uninterrupted run's suffix.

Checkpoint (Super Naughty Maid 2, data.xp3, 842 entries):
`play --entry program/first.ks` walks PL_First.ks, gvolume.ks and
Scene_Logo.ks and stops at the title screen's `@s` — 41 trace
events, twin-run identical.

Limits: Shift_JIS double-byte characters decode as U+FFFD
(structural trace, not a text dump); no `.cmo3`, no TJS
execution. See the G-T7 design/account in the corpus build-gap
census workspace.
