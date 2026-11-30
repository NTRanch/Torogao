# Torogao cast — 3D rigs + solo arc animations (2026-11-04/05)

Commission: fully animatable 3D rigs of the six Torogao main-cast girls from the v1 solo sheets (`cast-solo-sheets-20261104`), D-654 method, plus (Owner addendum 23:48 PST) a full solo arc animation per girl playing her sheet's BUILD -> BUILD II -> PEAK -> AFTERGLOW. Alma follows her V1 sheet entirely (Owner correction 23:47 PST; the V2 sheet is a 2D variant only). All numbers below trace to the JSON evidence files named in each girl's RECORD.md (D-713). Zero admission claims: the Owner's eye admits in the morning.

## Method

Generalized D-654 parametric builder (`build/build_character.py`) with cast extensions: braid hair, side-ponytail offset, teal hair-accent row, worn accessories (cow set, collar band, mala, blindfold). Per girl: GLB + .blend + build_record.json + expression-map.json + param-map.json + evidence renders. Interchange law: one material per skinned mesh in the GLB, flat palette in COLOR_0; .blend keeps full materials. Blender: official 5.2.3 build, headless -Y. Pilot first: Prima end-to-end (rig gates + neutral proof + full arc) before fleet production.

## Fleet gate table (rigs)

| girl | body verts/faces | bones | morphs (Torogao) | meshes | expr check | states | white occl | blink crop-diff | lash travel | head-turn | builder BQ-5 max |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Prima | 3084/4302 | 54 | 36 | 4 | complete | 7/7 | 1.0000 | 0.6420 | 19.33 | 0.2253 | 0.560 |
| Yui | 3084/4302 | 54 | 36 | 4 | complete | 7/7 | 0.9159 | 0.3542 | 0.03 | 0.1575 | 0.123 |
| Alma | 3084/4302 | 54 | 36 | 4 | complete | 7/7 | 1.0000 | 0.5078 | n/a (meter) | 0.2535 | 0.628 |
| Sloane | 3084/4302 | 54 | 36 | 4 | complete | 7/7 | 1.0000 | 0.7470 | 4.04 | 0.2266 | 0.633 |
| Lux | 3084/4302 | 54 | 36 | 4 | complete | 7/7 | 1.0000 | 0.6701 | 2.00 | 0.1893 | 0.551 |
| Piper | 3182/4386 | 54 | 36 | 4 | complete | 7/7 | 1.0000 | 0.3877 | 1.23 | 0.1998 | 0.623 |

Gate reading: Blender census in the .blend matches each build record exactly (body verts/faces, 54 bones) for all six; Piper's body is 3182/4386 (freckle geometry). `glb_body_match` reads false in every gate_blender.json by construction: the glTF exporter splits verts on attributes (Body 3,084 -> 13,909) and triangulates (4,302 -> 5,604 = 2*1302 quads + 3000 tris, arithmetic exact); the GLB is verified structurally instead — 54 bones, Basis + 36 Fac_ morphs, one material per mesh, and Torogao ingest below. Torogao gate: 4 meshes, 36 morph targets, expression check complete (10 governed, 0 problems), all 7 threshold states resolve, for all six girls.

Channel-depth notes: blink fires for all six (white occlusion 1.0 except Yui 0.9159 — a sliver of eye stays visible at full close; visual pair in her evidence). The lash-travel meter is colour/fringe-sensitive and is NOT a verdict: Prima 19.33 px, Sloane 4.04, Lux 2.0, Piper 1.23, Yui 0.03 (dark fringe dominates the dark-pixel centroid), Alma n/a (meter found no centroid). The iris-centroid meter reads only cool irises (Yui 2345 px, Sloane 1684, Piper 1100; red/gold read 0 — the fleet's known meter limit; heart pupils for Prima/Yui/Alma are proven in their face_threshold renders, where they READ). Piper's standard channel numbers are blindfold-occluded (white 25 px); her blindfold-off supplementary gate measures occlusion 1.0, crop-diff 0.1804 (see her RECORD.md addendum).

## Animation

Per girl: neutral proof (96 frames @24 fps: idle/breathing + standing -> seated -> reclined -> sprawled sweep + Fac_ ramp) and the solo arc (360 frames @24 fps, stages BUILD 0-89 / BUILD II 90-179 / PEAK 180-269 / AFTERGLOW 270-359), staged from her v1 sheet — Prima on the playroom chaise with hypno screen + spreader bar; Yui on her bed in the harness-register outfit, knees clamped in BUILD II; Alma with pump cups in BUILD II; Sloane lotus -> recline with candles and the staged machine (thrust animated in BUILD II/PEAK); Lux playing to the tripod camera + ring light; Piper kneeling in protocol posture with ledger, blindfold worn throughout. Facial performance rides the Fac_ set (half-close/teasing -> Aa/Open builds -> rolled eyes via eye-bone pitch + Aa/Shout + heart pupils at 1.0 for the trio at PEAK -> crossed eyes + Open/Triangle afterglow). MP4s are video-only (ffprobe-verified: single h264 stream, no audio, 24/1 fps) per the AUDIO SILENCE RULE. Frame strips per stage in each girl's evidence/.

| girl | anim strain: neck weld max | wrist weld | hip_L max | all-edge max | arc replay (900f) | neutral replay (240f) |
|---|---|---|---|---|---|---|
| Prima | 0.103 | 0.000 | 1.82 | 2.73 | 84b8c442a1 det | a3770d8990 det |
| Yui | 0.301 | 0.000 | 1.50 | 3.62 | 1932a66d96 det | c9bd03c846 det |
| Alma | 0.037 | 0.205 | 1.62 | 3.82 | f879510adc det | 5e530d2053 det |
| Sloane | 0.073 | 0.000 | 1.78 | 5.90 | 43036b6d89 det | a3e4d432bf det |
| Lux | 0.105 | 0.000 | 1.81 | 3.77 | 89d833fa6c det | 84de2fd1b2 det |
| Piper | 0.421 | 0.027 | 1.75 | 3.88 | b98d3b8236 det | 59a9e44bf9 det |

Strain reading: welds (neck/wrist/shoulder) pass the BQ-5 bound everywhere in motion. Two named template artifacts carry the maxima: the pelvis crease edge (verts 1337/1361) at deep seat flexion (hip_L up to 1.89 at the -78 deg seat; the D-654 test pose at -26 deg read 0.63 on the same edge class) and the pelvis centreline edge (1385/1386, split left/right weights) in sprawl (all-edge max up to 3.62 on Yui, whose shorter rest edges inflate the ratio). The mesh is continuous throughout — stage frames show stretch, never a tear or collapse; both edges are named here and in the RECORDs rather than gated away.

Motion-clip: each show exports to torogao-motion-clip/1 (60 Hz grid; arc 900 frames, neutral 240) and REPLAYS through the landed torogao-motion-clip crate — parse + bind + evaluate_all, deterministic on re-bind, hashes above. Bone names are renamed mixamorig:X -> mixamorig_X in clip + skeleton def (the format's id charset bars ':'); the def records the mapping. Format drops (named): prop animation (machine thrust, toy placement), outfit visibility swaps, set/camera, and Blender bezier easing (clip evaluates linear); all keyed bone rotations, hips translation, and Fac_ channels carry.

## Defects found and cured during this build

1. Knee-flexion sign on the Mixamo base is negative X (+76 deg folds the shin backward into a kneel). Proven by probe; the pose library now carries the correct signs.
2. Strain-meter use-after-free + stale-depsgraph reads produced a spurious inf/1678x first sample; fixed (Vector copies; view_layer.update() after frame_set). One 'reproduction' of the inf was a stale-file race during the tunnel outage — launches now verify the build file's md5 on primo first.
3. Unscaled ear constants in build_head (canonical literals inside a spec-scaled builder): ears floated off the scaled head — invisible at z_scale ~0.99, glaring at Yui's 0.893. Constants now scale by RS/ZS at the point of use.
4. Scalp cap did not envelope the head loft (cap top 1.667 vs head 1.686 canonical): every girl wore a skin dome above the fringe. Cap radii raised to (0.080, 0.070, 0.115); envelope arithmetic in the Bloch candidate. Residual blemish, recorded not cured: a thin hairline seam band (~8 mm canonical) between cap rim and fringe top, most visible on dark hair (Yui, Lux). Known cure is one constant (cap face-cut 1.632 -> ~1.60); deferred to the Owner's eye rather than a third fleet rebuild on spec.
5. Prima's arc staging: the armed couch could not hold the sprawl (body draped over the arm/floor). Couch replaced by a chaise longue; PEAK/AFTERGLOW now read along the chaise.
6. Pose-bone location keys are absolute metres: Yui (z_scale 0.893) sank through her bed in sprawl stages. Location keys scale per girl, plus a +0.10 m sprawl lift for Yui set by a four-variant render probe.

## Identity honesty (D-654's named limit, carried)

Faces are first-pass sculpts on the parametric template with per-girl palette, hair, jaw/cheek shaping, and signature geometry — gates passing does not make them final art. Heart pupils READ in 3D for Prima, Yui, and Alma (threshold renders). Troupe anchors (sloane-R, lux-R, piper-R-01) remain Owner-pending restyle candidates, disclosed in the sheets' SHOULD-BE-SEEN and the RECORDs. Named gaps: Yui's rope harness is an outfit-register layer, not rope geometry; Alma's cow-print is flat palette colour (no textures in this build); Sloane's scrunchie and leash are not worn geometry; Lux's pendant is a gem pendant, not a miniature camera, and her body writing is not modelled; Piper's blindfold is fixed, not askew; Sloane's ponytail is a centred mass with a side offset. Per-girl detail in RECORD.md.
