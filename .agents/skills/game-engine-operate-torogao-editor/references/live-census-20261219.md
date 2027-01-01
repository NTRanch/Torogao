# Live census — torogao-app (editor), 2026-12-19 (GQ-05 refresh)

All facts read firsthand on primo via read-only commands
(`primo-ssh`: cat / ls / rg / git log+status). No service or
app window was started.

## Version and install

- Version of record **0.6.0**: `/opt/torogao/specs/server.json`
  carries 0.6.0 in both version fields; its versionNote
  records the 0.5.3 CLI line cut over to 0.6.0. (The
  pre-refresh skill's "0.5.3" was stale.)
- Installed app: `/opt/torogao/bin/torogao-app`, sha256
  `9662114b…` (31,890,656 B, 2026-12-14 build).
- App crate: `crates/torogao-app` in primo
  `~/.GH/NTRanch/torogao`; sources include `persona.rs`,
  `headless.rs`, `main.rs`.

## Persona model

`crates/torogao-app/src/persona.rs` carries the twelve area
titles in rail order, verified by direct read: Playroom,
Creator, Scenes, Effects, Audio, Writer, Video, Tracking,
Toolbox, Convert, Tutorials, Settings (persona.rs lines
329–428).

`crates/torogao-app/src/main.rs` documents and parses both
headless flags the skill names: `--persona-audit` (prints
the Persona model's readability-rule checks) and
`--headless-eval <model.inx>` (parameter evaluation via
`headless.rs`).

## Previews

`docs/previews/` in the mirror holds `README.md` plus one
MP4 per area (preview-playroom, -creator, -scenes, -effects,
-audio, -writer, -video, -tracking, -toolbox, -convert,
-tutorials, -settings). The README's own words: they are
**stage previews** — "each video shows that area's Persona
stage (the rail, title, host strip, and command stage) with
the host repertoire loaded. They are not per-area feature
demos", recorded on Xvfb 1280×900 with the Phase F gate
fixture `yui-repertoire.inx`.

## Checkout state (one line, not census status)

Primo mirror checkout sits on branch
`pax/avatar-transfer-adapter-20261219` at `5f9acdd1`, dirty;
local `main` stands at `3dc9d65d`. The /opt install and specs
above govern what the skill states as live.
