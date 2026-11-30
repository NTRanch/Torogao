# RECORD — Sloane (Torogao cast 3D rig, 2026-11-04)
Design source: v1 solo sheet `sheet-sloane.png` + panels + canon keeper portrait (cast-solo-sheets-20261104). Adult early-20s model (two-model rule). Built by the generalized D-654 parametric builder (`build/build_character.py`, cast extensions for braid / side ponytail / hair accent / worn accessories).
## Identity

Warm mid-brown low side ponytail (builder ponytail offset +0.048 to her left) with the fringe of the sheet; olive-hazel eyes, round pupils (no heart motif — her expression map carries no Fac_Pupil_Heart entries); H 168 cm.
## Deliverables
- `sloane.glb` / `sloane.blend`, `build_record.json`, `expression-map.json`, `param-map.json`
- Body: 3084 verts / 4302 faces; bones: 54; morphs: Basis + 36 Fac_
- Posed strain at build (builder BQ-5 pose): {"hip_L": 0.6335, "neck_weld": 0.0463, "shoulder_L": 0.0391, "wrist_weld_L": 0.0834}
- UV protection: {"head_post": "4921824c7f8d257de78febad1af2b6bf5927855b973cc2d787e48b6f3a07cfdd", "head_pre": "4921824c7f8d257de78febad1af2b6bf5927855b973cc2d787e48b6f3a07cfdd", "head_unchanged": true, "torso_post": "2d182d9de972f4a54d148c6a004a400d4c42bc08cbe9bced41bfea9a6a57e298", "torso_pre": "2d182d9de972f4a54d148c6a004a400d4c42bc08cbe9bced41bfea9a6a57e298", "torso_unchanged": true}

## Gates
- Blender census agreement: {"blend_bones": 54, "glb_body_match": false, "glb_bones": 54, "record_body_faces": 4302, "record_body_verts": 3084, "record_bones": 54}; channel depth: {"blink_crop_diff_frac": 0.747, "eye_crops": [[592, 688, 979, 1075], [335, 431, 979, 1075]], "gaze_centroid_shift_px": 27.72, "headturn_changed_px_frac": 0.2266, "iris_occlusion_ratio": 0.8961, "iris_px_blink": 175, "iris_px_neutral": 1684, "lash_row_blink": 1031.2025272241626, "lash_row_neutral": 1027.157894736842, "lash_travel_px": 4.04, "white_occlusion_ratio": 1.0, "white_px_blink": 0, "white_px_neutral": 3308}
- Torogao: {"info": {"meshes": 4, "morphTargetCount": 36, "animations": 0}, "skins": 1, "nodes": 59, "check": {"governed": 10, "problems": [], "result": "complete"}, "states_resolved": {"arousal": true, "bliss": true, "desire": true, "longing": true, "neutral": true, "overwhelmed": true, "trance": true}}
- Neutral animation proof: frames 96, strain {"0": {"all": 0.1151, "displaced_verts_gt_3m": 0, "hip_L": 0.0, "shoulder_L": 0.0607, "vert11": [-0.05, 0.012, 1.452], "vert35": [-0.066, 0.014, 1.44], "worst_edge": {"rest_a": [-0.12, 0.0, 1.384], "rest_b": [-0.148, 0.002, 1.295], "rest_len": 0.09342, "strain": 0.115, "verts": [2453, 2465]}, "wrist_weld_L": 0.0}, "24": {"all": 1.1947, "displaced_verts_gt_3m": 0, "hip_L": 0.9617, "neck_weld": 0.0119, "shoulder_L": 0.0867, "vert11": [-0.05, -0.032, 1.252], "vert35": [-0.066, -0.029, 1.24], "worst_edge": {"rest_a": [0.0, 0.088, 0.825], "rest_b": [0.0, 0.08, 0.8], "rest_len": 0.02625, "strain": 1.195, "verts": [1337, 1361]}, "wrist_weld_L": 0.0}, "45": {"all": 2.1263, "displaced_verts_gt_3m": 0, "hip_L": 1.7756, "neck_weld": 0.0217, "shoulder_L": 0.1223, "vert11": [-0.05, -0.062, 1.056], "vert35": [-0.066, -0.059, 1.045], "worst_edge": {"rest_a": [0.0, 0.088, 0.825], "rest_b": [0.0, 0.08, 0.8], "rest_len": 0.02625, "strain": 2.126, "verts": [1337, 1361]}, "wrist_weld_L": 0.0}, "60": {"all": 1.2362, "displaced_verts_gt_3m": 0, "hip_L": 0.9382, "neck_weld": 0.0329, "shoulder_L": 0.1316, "vert11": [-0.05, 0.106, 1.072], "vert35": [-0.066, 0.1, 1.062], "worst_edge": {"rest_a": [0.0, 0.088, 0.825], "rest_b": [0.0, 0.08, 0.8], "rest_len": 0.02625, "strain": 1.236, "verts": [1337, 1361]}, "wrist_weld_L": 0.0}, "84": {"all": 2.7061, "displaced_verts_gt_3m": 0, "hip_L": 0.4328, "neck_weld": 0.0243, "shoulder_L": 0.609, "vert11": [-0.05, 0.419, 0.306], "vert35": [-0.066, 0.407, 0.304], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 2.706, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}, "95": {"all": 2.7061, "displaced_verts_gt_3m": 0, "hip_L": 0.4328, "neck_weld": 0.0245, "shoulder_L": 0.609, "vert11": [-0.05, 0.419, 0.31], "vert35": [-0.066, 0.407, 0.309], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 2.706, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}}
- Solo arc animation: frames 360, strain {"0": {"all": 5.8972, "displaced_verts_gt_3m": 0, "hip_L": 1.6947, "neck_weld": 0.0329, "shoulder_L": 0.2029, "vert11": [-0.05, -0.043, 1.012], "vert35": [-0.066, -0.04, 1.0], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 5.897, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}, "135": {"all": 1.2362, "displaced_verts_gt_3m": 0, "hip_L": 0.9382, "neck_weld": 0.033, "shoulder_L": 0.1316, "vert11": [-0.05, 0.121, 1.061], "vert35": [-0.066, 0.114, 1.051], "worst_edge": {"rest_a": [0.0, 0.088, 0.825], "rest_b": [0.0, 0.08, 0.8], "rest_len": 0.02625, "strain": 1.236, "verts": [1337, 1361]}, "wrist_weld_L": 0.0}, "225": {"all": 3.7618, "displaced_verts_gt_3m": 0, "hip_L": 0.5004, "neck_weld": 0.0731, "shoulder_L": 0.5313, "vert11": [-0.05, 0.411, 0.268], "vert35": [-0.066, 0.399, 0.27], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 3.762, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}, "24": {"all": 5.8972, "displaced_verts_gt_3m": 0, "hip_L": 1.6947, "neck_weld": 0.0329, "shoulder_L": 0.2029, "vert11": [-0.05, -0.051, 1.011], "vert35": [-0.066, -0.047, 0.999], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 5.897, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}, "315": {"all": 2.7061, "displaced_verts_gt_3m": 0, "hip_L": 0.4328, "neck_weld": 0.0245, "shoulder_L": 0.609, "vert11": [-0.05, 0.419, 0.307], "vert35": [-0.066, 0.407, 0.306], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 2.706, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}, "45": {"all": 5.8972, "displaced_verts_gt_3m": 0, "hip_L": 1.6947, "neck_weld": 0.0329, "shoulder_L": 0.2029, "vert11": [-0.05, -0.045, 1.012], "vert35": [-0.066, -0.042, 1.0], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 5.897, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}, "60": {"all": 5.8972, "displaced_verts_gt_3m": 0, "hip_L": 1.6947, "neck_weld": 0.0329, "shoulder_L": 0.2029, "vert11": [-0.05, -0.038, 1.012], "vert35": [-0.066, -0.035, 1.0], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 5.897, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}, "84": {"all": 5.8972, "displaced_verts_gt_3m": 0, "hip_L": 1.6947, "neck_weld": 0.0329, "shoulder_L": 0.2029, "vert11": [-0.05, -0.038, 1.012], "vert35": [-0.066, -0.035, 1.0], "worst_edge": {"rest_a": [0.0, 0.07, 0.782], "rest_b": [-0.026, 0.068, 0.782], "rest_len": 0.02599, "strain": 5.897, "verts": [1385, 1386]}, "wrist_weld_L": 0.0}}
- Motion-clip replay (arc): {"result": "ok", "frames_evaluated": 900, "replay_hash": "43036b6d89e58e74d6c4c9943913e02928582b4867dc1ffbaf58cbb7041ed24b", "deterministic": true}
- Motion-clip replay (neutral): {"result": "ok", "frames_evaluated": 240, "replay_hash": "a3e4d432bf1cc9d09e68c2080d6f9db05196dbfb08c85d319f2d4f5636bccc48", "deterministic": true}

## Animation beat map (arc, 24 fps, 360 frames)

| stage | frames | staging | face |
|---|---|---|---|
| BUILD | 0–89 | her build pose (see show) | composed, teasing; first half-close + blinks |
| BUILD II | 90–179 | reclined; signature kink in active use; self-touch rhythm on the right forearm |
| PEAK | 180–269 | sprawled + arch overlay, tremor; rolled eyes (eye-bone pitch), Aa/Shout, heart pupils at 1.0 for the cast trio |
| AFTERGLOW | 270–359 | sprawled limp, slow deep breathing | crossed eyes, Open+Triangle (tongue register), torogao savoring |

## Face honesty

Template sculpt, troupe register. Coarse first-pass face. Anchor (sloane-R restyle) is Owner-pending, disclosed in the sheets' SHOULD-BE-SEEN.
## Props

Rig: collar band + wooden mala bead arc with pendant bead, on both outfits (S-6 signature). Arc scene: bed, candles, the staged machine prop (base + thrusting arm, animated in BUILD II/PEAK), hand toy in BUILD.
## Deviations / named gaps

Ponytail is centred-mass with a side offset, not a true side-tied tail; the black scrunchie is not separately modelled. Leash is staging, not worn geometry (it tethers to the bedpost in the sheet).

## Motion-clip format drops (named)

Carried: all keyed bone rotations (49 body tracks incl. finger curl), hips translation, all Fac_ morph channels keyed in the show (60 Hz grid). Dropped: prop animation (machine thrust, toy placement), outfit visibility swaps, set/camera, Blender bezier easing (clip is linear), and the eye-bone gaze keys are carried as bone tracks like any other bone. Bone names are renamed mixamorig:X -> mixamorig_X in the clip + def (the format's id charset bars ':'); the def document records the mapping.


---

## Canon amendment — mala bead colour (2026-11-27)

Owner ruling 2026-11-27 ~06:57 PT ("lets have it be black"): Sloane's mala beads are **BLACK** (glossy black), superseding the wooden mala bead arc specified in the rig line above. The rig record above stands as the historical build description; the bead material/colour canon going forward is black, and any rig re-pass works to black beads.
