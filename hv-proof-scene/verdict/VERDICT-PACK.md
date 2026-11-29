# HV Proof Scene — Verdict Pack

**Artefact:** `hv-proof-scene.mp4` — "The Pendant", 75.0 s, 1800 frames @ 24 fps, 1280×720, H.264 + AAC.
sha256 `772c67f1b3c5d91880b81f94c10ea085ce5b40c80deff3c1798e4956da78bb24`
**Frame class:** every frame below is a FINISHED-class frame extracted from the final artefact at native 1280×720 (no crops, no construction frames). The lane proposes; **Matt's eye accepts.**
**Stakes:** this pack is the evidence for whether the estate's code-authored animation stack (motion-clip/2 + facecurves/1 + kinetic-UI) can carry a finished HV-grammar scene end to end — grammar fidelity is judged here; per-character art finish belongs to the rig-iteration programme.

**Scene in one line:** Lux (standing, pendant) talks Prima (seated) down from performed defiance through a counting induction to a vacant, compliant terminal hold — one room, two characters, eight shots.

---

## 1. HV-1 / HV-2 — Held composition + layered secondary cycles

**SHOULD be seen:** the wide two-shot composition is identical at the open (shot A) and at the compliance bookend (shot G); inside the holds nothing cuts and only secondary cycles move — breath (Prima's period lengthens ≈101 f → 132 f and deepens as she sinks), blinks on both characters, the pendant's swing, micro head sway. Prima's posture change (arms unfolding, slump) happens *across* the bookend, not inside a hold.

**Frames:** `frames/vf60.png` (A, Lux typing), `frames/vf200.png` (A, Prima speaking), `frames/vf1300.png` (G bookend, arms unfolded, pendant lowered).

**Lane verdict: PASS (proposed).** Composition and cycles verified in the documents (breath/blink tracks present on every frame of the holds) and in the rendered bookends. Honest limit: at 720p wide-shot distance the breath cycle is subtle — it reads as stillness-with-life rather than obvious motion, which is the grammar's intent, but Matt should judge whether it reads at all on his screen.

## 2. HV-3 — Reaction-cut cycle as the scene's period

**SHOULD be seen:** the scene advances by shot class, not by in-shot action: wide → Prima face (defiance) → Lux face (calm) → pendant insert (the only "action") → Prima face (transition) → eye insert (hinge) → wide (compliance) → Prima face (terminal hold). Each return to a face shows a *different state* than the last visit.

**Frames:** contact sheet (`contact-sheet.png`, frames every 150 f) plus `frames/vf350.png`, `frames/vf520.png`, `frames/vf700.png`.

**Lane verdict: PASS (proposed).** The 8-shot map is exactly the harvested cycle shape; no shot class repeats without a state change.

## 3. HV-5 — State-change face arc with eye insert (F-16 → F-14)

**SHOULD be seen:** Prima's face crosses three ordered states. F-16 Defiance: lids wide (aperture ≈0.8), brows lowered/angled, mouth open in speech with teeth, gaze locked on Lux, heart pupils solid. Transition: brows release first, then lids sink in stages, gaze drifts off Lux to centre-down, mouth slackens. F-14 Trance-vacant at the eye insert and after: lid aperture in the 0.30–0.55 band, gaze unfocused, mouth small-open and slack; the terminal hold adds a faint compliant smile without waking the eyes. The eye insert lands exactly on the command word.

**Frames:** `frames/vf350.png` (F-16), `frames/vf900.png` (transition), `frames/vf1150.png` (insert, late push-in), `frames/vf1166.png` (insert at "Sleep."), `frames/vf1650.png` + `frames/vf1700.png` (F-14 + compliance, terminal hold).

**Lane verdict: PASS (proposed), with two recorded deviations** (see BUILD-LOG gaps 4–5): the rig panel has no blush/flush morph, so the Surface channel of both states is absent; and Prima's pupils stay solid hearts in trance per her estate identity law and governed trance map, where the corpus F-14 description says pupils are *not* hearts. The vacant read is carried by lids, gaze, brows, and mouth.
**Fidelity limit (honest):** the cast template faces are coarse — at insert magnification the iris discs facet and the brow knit reads weakly. The channel values are exact (facecurves census, BUILD-LOG); the *read* at this magnification is bounded by rig geometry. That is a rig-iteration input, not an authoring miss, and it caps how strong an eye verdict this pack can ask for on item 3.

## 4. Kinetic-UI dialogue (2026-11-29 amendment)

**SHOULD be seen/heard:** typewriter reveal at 1 char/frame with punctuation pauses (comma +4 f ≈ 167 ms, period +7 f ≈ 292 ms, ellipsis +12 f = 500 ms); blips only while a text line is typing, never under Prima's voiced lines; Prima's mouth driven by her voice envelope, Lux's by her typing gate; silent beats honoured — two stretches (≈30.5–33 s during the swing, ≈37–43 s across the transition) hold the picture with no panel and no blip; the command word "Sleep." pops at larger type on the insert.

**Frames:** `frames/vf60.png` (mid-typing), `frames/vf1166.png` ("Sle…" at pop size), `frames/vf1250.png` (Lux line over the compliance wide).
**Mechanical support:** scene.json carries 101 blip events, every one inside a typing window (verified at authoring); envelopes.json ties Prima's mouth track to her actual voice files' RMS.

**Lane verdict: PASS (proposed).**

## 5. HV-6 — One camera directive: push-in

**SHOULD be seen:** exactly one camera move in 75 s — a slow push-in inside the eye insert (≈43–50 s), tightening on the eyes as the last resistance leaves; every other shot is locked off. The move is reserved for the turning beat and never repeated.

**Frames:** `frames/vf1050.png` vs `frames/vf1190.png` (same shot, face scale grows across the move).

**Lane verdict: PASS (proposed).**

## 6. HV-7a — Flash / white-out punctuation (OE-1b)

**SHOULD be seen:** exactly one white-out beat, on "Sleep.": a 3-frame rise, 1-frame hold at 0.85 alpha, 5-frame fall — one excursion, no strobing, no second flash anywhere in the scene.

**Frames:** `frames/vf1170.png` (pre), `frames/vf1175.png` (peak), `frames/vf1182.png` (post).
**Measured support (file analysis of the final artefact):** per-frame mean luma over all 1800 frames shows a single excursion cluster at f1172–1179, peak 236.0 at f1174–1175, monotonic rise and fall, returning to the shot baseline (136.2); no other frame in the file exceeds luma 160 except the face-filling insert's own content range. One beat, OE-1b-clean.

**Lane verdict: PASS (measured + proposed).**

## Not exercised (not claimed)

- **HV-4 internal cutaway** — optional per the commission; the pendant insert is an action close-up, not an internal view. Not forced, not claimed.
- **HV-8 graphic accents** — no held-frame violent-motion beat exists in this scene. Not claimed.

## Audio (files only — nothing was played)

Final mix measured on the artefact: **−17.0 LUFS integrated, true peak −1.43 dBTP** (two-pass loudnorm). Arms: Prima voice (admitted Design-C clone route, 4 lines), Lux blips (101), generated ambient pad, generated room tone. **Lux has no admitted voice** — her lines are text + blips by design; see BUILD-LOG gap 2.
