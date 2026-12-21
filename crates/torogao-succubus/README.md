# Succubus Successor — clean-room build (torogao)

Playable clean-room build of *Succubus Successor: Delilah's
Juicy Journey* (Unity 2022.3.62f2 Mono, RamenCatStudio
v1.0.021), built under the pixel-art full-RE programme, Leg C
(2026-12-20). §3 CLEARED by Owner ruling 2026-12-20.
Extraction + closure census: Leg A (hatch
`pixel-art-re-20261220/succubus-successor-delilahs-juicy-journey/CLOSURE.md`);
mechanism tables: RECORD #250 (2026-12-06).

## Crates

- `torogao-succubus-core` — the mechanism layer, ported from
  the prior lane's proven `succubus-successor-core` (24/24
  tests, twin-run-identical demo), plus the recovered-value
  layer (`src/values.rs` + generated `src/values_data.rs`):
  the REAL recovered setting rows — AchievementSetting (34),
  DialogDataSetting wiring (60 groups / 575 lines, speaker /
  emote / voice wiring; verbatim text is NOT embedded, it
  stays in the extraction seat per the record fence),
  R18FilterSetting (6 locale buckets, full keyword lists,
  mask U+25CF), WeaponSkinSetting (9 rows with their real
  unlock conditions), and the recovered FSM tuning census
  (1,301 FSMs; 333 STATS FSMs in 38 distinct rows).
- `torogao-succubus` — the playable game: `succubus-play`
  (winit + softbuffer windowed player) and
  `succubus-playthrough` (deterministic headless scripted
  playthrough: title → combat → extract at the measured
  ELITE threshold → dialogue → save/reload).

Numbers the recovery did not reach are estate design values,
named `ESTATE_*` in code (the SiNiSistar precedent: an estate
value never masquerades as the original's).

## Coverage

| System | State in this build |
|---|---|
| Stage play: walk / jump / dash, 7 named areas (Castle / Forest / Canyon / Village / Wilderness / Shop / Lobby) | PLAYABLE (estate layout over the Tilemap census; tile payload values are in the R1 tail) |
| Combat: Shot / Sword / Fan attack-pod families | PLAYABLE (family damage is `ESTATE_*`; enemy tuning is the recovered STATS layer) |
| Weapon skins: 9 recovered rows, default/achievement/app-id conditions, DLC registry + key verifier for the Deluxe pack | PLAYABLE |
| Charm + sex-extract loop vs the 6 enemy classes, per-class thresholds 32/16/16/16/12/16, total milestones 20/50/100 | PLAYABLE |
| Achievements: the 34-type set with grant logic | PLAYABLE |
| Dialogue: recovered 60-group / 575-line wiring, 13 expression states, exclusive voice channel (modelled) | PLAYABLE (text loads at runtime from the seat's recovered settings; estate fallback lines otherwise) |
| Save slots: estate canonical analogue, save-before-load refusal, tamper refusal, file-backed slots | PLAYABLE |
| R18 filter: recovered per-locale buckets applied at display time, fail-open | PLAYABLE |
| Audio: FMOD event architecture (527 events, 3 snapshots, exclusive voice) | MODELLED ONLY — silent build, residual R3 (FMOD banks undecodable; vgmstream absent on primo) |
| Spine character/CG animation | NOT PLAYED BACK — estate pixel art over game state, residual R2 (slot/animation parse open) |
| FSM tuning tail (12,841 of 17,433 FSMs) | RESIDUAL R1 — covered classes use recovered rows; nothing is extrapolated to the tail |

## Residual line (title-level, after Leg C)

- R1 — FSM value tail: 12,841 / 17,433 PlayMakerFSM payloads
  not value-retained (fathom retention cap). Open.
- R2 — Spine internals: slot tables / animation timelines of
  the 18 `.skel` binaries not parsed. Open.
- R3 — FSB5 decode: 1,168 vorbis subsounds undecoded
  (vgmstream absent). Build ships silent, named. Open.
- R5 — Translation: idiomatic-English pass over shipped text
  not done. Open.
- R4 (Leg B/C scope) is DISCHARGED by this build + its native
  play gate; cross-target (Android/Windows) artefacts: none.
