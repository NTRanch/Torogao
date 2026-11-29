# HV Proof Scene — BUILD-LOG

**Scene:** "The Pendant" — 75.0 s, 1800 frames @ 24 fps, 1280×720, one room, two characters (Prima, Lux).
**Branch:** `pax/hv-proof-scene-20261129` (torogao tree, primo worktree `~/.local/share/pax/hv-proof-scene-20261129/wt`), based on local main `9d0b498`.
**Final artefact:** `hv-proof-scene.mp4`, sha256 `772c67f1b3c5d91880b81f94c10ea085ce5b40c80deff3c1798e4956da78bb24`, 12,820,477 bytes, H.264 + AAC, −17.0 LUFS / −1.43 dBTP.
**Production route:** animation is code (D-1397). All motion lives in frozen documents — `clips/{prima,lux}-body.clip.json` (torogao-motion-clip/2 shape) and `facecurves/{prima,lux}.facecurves.json` (torogao-facecurves/1) — authored deterministically by `src/author.py`. The `.blend` is only a renderer: `src/build_scene.py` appends the two canon rigs into a built room and a `frame_change_pre` handler applies the documents per frame. No video generation, no imported float-second data; every time in the documents is an integer frame.

## Canon pin (sha256 of every canon source the scene was built from)

| Source | sha256 |
|---|---|
| Prima rig `prima-finish-20261112/prima-finished.blend` | `29d1634e8faf60d01d82062a67fbd0adfec590f6bc947df507079b3aa024c01c` |
| Lux rig `nsfix-stage/fleet/lux/lux.blend` | `d7ce10e51766af5a4d2dc89bd9b93fdc7238f107e8c1e835293cd91f64cfaddc` |
| Prima governed expression map | `bcc0fb0d5805f190470c9701dd6e06c461332894441002c1c34cf4c18fa6cb5b` |
| Lux governed expression map | `17aa7705d7b07889b8d1898a0cac9e72cc08808b6d47303c5cb846c4be29b32b` |
| Prima voice anchor (Qwen C, `prima-voice-C-1.wav`) | `b7225f48c552e9c4c2f229a77f0b43ff36a07545cedcaaad31f77bd6e175074c` |
| Prima voice embedding (`zonos/emb-C.npy`) | `a2ff44c08b3be623392f1c8aaeca8acc861b439472b6a5af1ffd468017b4a449` |
| Atlas skill (HV §14) | `0c0360c72226ced67b88010e4bf93d3d42378b6456e20b036720ee0214b25ae2` |
| Face-states skill + FACE-STATES.md | `99206ea772740861fac475bc1f71c6cc8715625c4b9a182aaf5fcedf51e1e0dc` / `d384a7559b3f2f6b0f4bf3c975e1986909ad9e8f0f511d924f280c0727a99766` |
| Kinetic-UI skill | `d0c8d03ae4c3bc28b9540b6fb3f33cf172d858df0bd6e3440db219bb53520fc3` |
| **Scene freeze (authored documents)** | scene.json `151ac399…`, prima clip `a22e9a1c…`, lux clip `20a8ca5a…`, prima facecurves `cbbf5032…`, lux facecurves `1461269a…` |

## Character / voice verification (checked, not assumed)

- **2D puppets:** the torogao tree contains NO estate 2D INP puppet. The only INP models are `fixtures/example-models/` Aka/Midori — third-party Inochi2D examples (CC-BY), not estate characters. The scene therefore performs on the estate's shipping route: rigged GLB-class models + facecurves/1 over the 36-channel `Fac_` morph panel.
- **Prima:** finished rig (38 key blocks: Basis + 36 `Fac_` + `Body_Bust_Size`; 54 bones) with cast record `docs/cast-records/prima.md`; identity per record — silver loose waves, red iris, solid heart pupils (morph, never baked), bust canon m*=1.50. **Voice ADMITTED (D-1485):** Design C on both engines; the scene's four lines were synthesized with the admitted ZONOS3 ggml clone route from the saved C embedding, seed 42 (`src/synth_voice.sh`) → `audio/prima-line-{1..4}.wav` (4.93 / 5.20 / 3.20 / 2.60 s).
- **Lux:** full rig on the same `Fac_` panel; in-canon hypnosis authority (atlas §12 — hypnosis eye-state grammar is her department; the pendant is her canon prop). **No admitted voice exists for Lux** (no D-record; only Prima's D-1485 admission was found) → her lines are kinetic-UI text + blips. No voice was substituted.
- Lana was not used (voice not admitted; her rig is another lane's subject). Yui is held out of the adult pipeline.

## Gates run (verifier discipline — controls, not just clean results)

| Gate | Result |
|---|---|
| Document validation (author.py): facecurves 36 ch × 1800 values in [0,1] per char; clip keys ordered, integer frames, unit quaternions | PASS |
| QUATCTRL positive control: author.py quaternion convention re-derived against Blender's own Euler→quat on 5 test eulers — caught a real order bug ([x,y,z,w] vs (w,x,y,z)) during staging; after fix max error 0.000000 | TRIPPED then PASS |
| Posed-bone probe: seat height, eye positions, hand→pendant pivot read from the posed rig (`pb.matrix.translation`) before camera aim | PASS (probe drove camera placement) |
| Staging stills at 8 scene beats, eye-checked before the full render; grade darkened, insert + eye cameras re-aimed from probe values, Prima's arm fold re-authored twice (hands end clasped in lap) | PASS |
| Full render: 1800/1800 frames, `RENDER-DONE 0 1799` | PASS |
| Flash census on the FINAL mp4: per-frame mean luma, exactly one excursion cluster f1172–1179, peak 236.0, monotonic ramps | PASS |
| Loudness on the FINAL mp4 (two-pass loudnorm): −17.0 LUFS, TP −1.43 dBTP | PASS |
| Audio silence rule: all audio work was file-only (synthesis, RMS envelopes, loudnorm measurement); nothing was played on primo | HELD |

## Hand-off checklist (D-194 — every arm the scene needs)

| Arm | Status |
|---|---|
| Scene video (finished render, final grade) | ✅ landed — `hv-proof-scene.mp4` |
| Voice — Prima (admitted route) | ✅ landed — `audio/prima-line-{1..4}.wav`, mixed at authored frames |
| Voice — Lux | ❌ **GAP** — no admitted voice exists; delivered as kinetic-UI text + blips (gap 2) |
| Dialogue UI (panel, name tags, typewriter, blips) | ✅ landed — `src/assemble.py` overlays from scene.json schedule |
| Music | ⚠️ landed as **generated placeholder** — numpy ambient pad (Am(add9)), not a composed/licensed track (gap 7) |
| Room tone / ambience | ⚠️ landed as generated lowpassed noise (gap 7) |
| Set + props (couch, lamp, screen panel, pendant) | ✅ landed — built in `src/build_scene.py`; pendant pivot tracks Lux's hand bone |
| Script | ✅ landed — lines live in `src/author.py` + `scene.json` (original lines written for this scene) |
| Verdict pack | ✅ landed — `verdict/VERDICT-PACK.md` + 18 finished-class frames + contact sheet |
| Muted-safe contact sheet | ✅ landed — `verdict/contact-sheet.png` |

## Gaps the scene exposed (first-class results)

1. **No estate 2D puppet exists.** The commission's expected route (INP puppet + facecurves) is unavailable: the only INP models in the tree are third-party examples. The proof ran on the GLB/rig route instead. A 2D-puppet proof needs a character built as an INP puppet first.
2. **Lux has no admitted voice.** Only Prima carries a voice admission (D-1485). Any two-hander with full voice needs a second admission (Owner's ear) or a one-voice design like this one.
3. **No shipped freeze/validate CLI for motion-clip/2.** The documents follow the clip/2 shape and were validated mechanically by the author script, but the torogao-format freeze compiler (the "h0" block used in the Lana lane) is not a shipped binary in the tree (`torogao-format/src/bin` holds only `mmd-ingest-check`). This scene's freeze is the sha256 set above, recorded here — a format-level freeze tool is the missing piece.
4. **The `Fac_` panel has no blush/flush morph.** The face-state Surface channel (F-16 anger flush, F-14 mid-heavy blush) is unrepresentable on the current rigs; both arcs were authored on the other seven channels.
5. **F-14 pupil conflict, resolved for identity.** The corpus F-14 says trance pupils are diffuse/flat, *not* hearts; Prima's estate identity (cast record + her governed trance map, `Fac_Pupil_Heart` 1.0) keeps solid hearts at every state. The scene follows estate identity law; the vacant read is carried by lids/gaze/brows/mouth. Recorded as a deliberate deviation, not an oversight.
6. **Pendant chain is rigid.** The pivot swings and tracks the hand; the chain itself has no secondary pendulum lag. Minor at this shot scale.
7. **Music/room-tone are generated placeholders**, synthesized in numpy for this proof — fine for a grammar proof, not a production audio arm.
8. **Rig fidelity ceiling.** The cast template faces are coarse (faceted iris discs at insert magnification, weak brow knit). The grammar and channels are exact; the visual finish is bounded by the current rigs — this is the rig-iteration programme's input, and it caps the quality claim this proof can make against corpus works: **grammar parity-or-better is demonstrated end to end; per-character art finish is not what this lane proves.**

## Reproduce

```
# on primo, in the worktree: wt/hv-proof-scene/
python3 src/author.py            # regenerates clips/, facecurves/, scene.json, audio/envelopes.json (deterministic)
src/synth_voice.sh               # admitted clone route -> audio/prima-line-*.wav (seed 42)
blender -b --python src/build_scene.py -- --render 0 1799   # official Blender 5.3 build
python3 src/assemble.py          # overlays + mix + mux -> hv-proof-scene.mp4
# loudness two-pass as recorded in the lane log (measured_I=-22.84 etc.)
```
