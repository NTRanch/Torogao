# swf-player

The Flash build route for the corpus (gap G-T7): loads SWF
files (FWS raw, CWS zlib; ZWS/LZMA refused by name), censuses
their tags, and steps the main timeline plus every DefineSprite
timeline deterministically as a depth-map trace.

Checkpoint (Underground Idol X): Stage.swf — v19, 24 fps,
24 frames stepped, 64 sprites, twin-run identical;
scene00.swf — 1 main frame, sprite 47 stepped 443 frames,
5,158 trace events.

ActionScript bytecode (DoAction / DoInitAction / DoABC) is
counted as unsupported events, never executed: an AVM is a
named non-goal (Ruffle-scale effort). No rasterizing, no audio
rendering. The corpus's two Kimochi Flash titles sit in
password-encrypted RARs with no password of record — a named
evidence gap in the G-T7 account.
