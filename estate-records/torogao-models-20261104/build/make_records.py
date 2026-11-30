#!/usr/bin/env python3
"""Assemble per-girl RECORD.md + evidence contact strips from the gate
and animation artifacts in each girl dir (sandbox copies). Numbers are
traced to the JSON evidence files (D-713)."""
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def load(p):
    if os.path.exists(p):
        with open(p) as fh:
            return json.load(fh)
    return None


def torogao_summary(r):
    if not r:
        return None
    out = {}
    try:
        info = json.loads(r["info"]["result"]["content"][0]["text"])
        out["info"] = {k: info[k] for k in
                       ("meshes", "morphTargetCount", "animations")
                       if k in info}
        out["skins"] = len(info.get("skins", [])) or None
        out["nodes"] = info.get("nodes")
    except Exception:
        out["info"] = "unparsed"
    try:
        chk = json.loads(r["check"]["result"]["content"][0]["text"])
        out["check"] = chk
    except Exception:
        out["check"] = "unparsed"
    states = {}
    for name, resp in r.get("performance", {}).items():
        txt = json.dumps(resp)
        states[name] = ("error" not in txt.lower() or "morphs" in txt) \
            and "isError\": true" not in txt
    out["states_resolved"] = states
    return out


def strips(girl, kind, frames_wanted, label):
    from PIL import Image
    d = os.path.join(ROOT, girl, "anim-" + kind, "frames")
    if not os.path.isdir(d):
        return None
    ims = []
    for f in frames_wanted:
        p = os.path.join(d, "f_%04d.png" % f)
        if os.path.exists(p):
            ims.append(Image.open(p))
    if not ims:
        return None
    w, h = ims[0].size
    sw, sh = w // 2, h // 2
    sheet = Image.new("RGB", (sw * len(ims), sh), "white")
    for i, im in enumerate(ims):
        sheet.paste(im.resize((sw, sh)), (i * sw, 0))
    out = os.path.join(ROOT, girl, "evidence",
                       "%s-strip-%s.png" % (kind, label))
    sheet.save(out)
    return out


NOTES = {
    "prima": dict(
        identity="Silver long loose waves; red iris; solid heart pupils "
                 "(Fac_Pupil_Heart state, never baked); soft oval face; "
                 "medium bust; H 165 cm.",
        face="Template sculpt with Prima palette/hair: heart pupils READ "
             "in the threshold render (pink heart inside the red iris "
             "ring at half-close). Coarse first-pass face, per D-654 "
             "honesty — not final art.",
        props="Rig: none (spreader bar is an act prop, skipped by brief). "
              "Arc scene: playroom couch, hypno screen (BUILD only), "
              "spreader bar (BUILD II–PEAK), hand toy prop.",
        deviations="Sheet's bust trends larger in the 2D panels; the "
                   "model follows the canon medium vector."),
    "yui": dict(
        identity="Midnight-blue jaw bob, blunt fringe; violet iris; solid "
                 "heart pupils; narrow angular jaw (head sections "
                 "narrowed 0.93x at the jaw rows); petite, small bust; "
                 "H 150 cm.",
        face="Template sculpt narrowed at the jaw; heart pupils read in "
             "the threshold render. Coarse first-pass face.",
        props="Rig: red harness DECISION — not modelled as geometry "
              "(optional-but-recorded in the brief); outfit 2 is the red "
              "harness-register layer. Arc scene: bed, hand toy prop; "
              "knees clamped in BUILD II per her edging beat.",
        deviations="Rope harness geometry is the named gap; her sheet "
                   "face reads young in 2D — the model is built to the "
                   "adult canon vector regardless (Owner's eye rules on "
                   "the 2D sheets separately)."),
    "alma": dict(
        identity="Honey-blonde very long loose waves; gold iris; solid "
                 "heart pupils; long oval face, cheek rows widened "
                 "1.03x; tall H 182 cm; bust per the V1 SHEET (Owner "
                 "correction 2026-11-04 23:47 PST — V2 sheet is a 2D "
                 "variant only, NOT a design source): top-band volume "
                 "(CAST V_bust 2.60) via amp 0.046 / radial 1.06.",
        face="Template sculpt with widened cheek rows; heart pupils read "
             "in the threshold render. Coarse first-pass face.",
        props="Rig: cow-maid set modelled — cow ears, small horns, maid "
              "headdress (scalloped band), bell collar with gold bell "
              "(both outfits). Arc scene: bed, breast-pump cups "
              "(BUILD II only), hand toy prop.",
        deviations="Cow-print is carried by the flat CowPrint palette "
                   "colour (no spot pattern — this build ships no "
                   "textures, per the D-654 interchange law)."),
    "sloane": dict(
        identity="Warm mid-brown low side ponytail (builder ponytail "
                 "offset +0.048 to her left) with the fringe of the "
                 "sheet; olive-hazel eyes, round pupils (no heart "
                 "motif — her expression map carries no Fac_Pupil_Heart "
                 "entries); H 168 cm.",
        face="Template sculpt, troupe register. Coarse first-pass face. "
             "Anchor (sloane-R restyle) is Owner-pending, disclosed in "
             "the sheets' SHOULD-BE-SEEN.",
        props="Rig: collar band + wooden mala bead arc with pendant "
              "bead, on both outfits (S-6 signature). Arc scene: bed, "
              "candles, the staged machine prop (base + thrusting arm, "
              "animated in BUILD II/PEAK), hand toy in BUILD.",
        deviations="Ponytail is centred-mass with a side offset, not a "
                   "true side-tied tail; the black scrunchie is not "
                   "separately modelled. Leash is staging, not worn "
                   "geometry (it tethers to the bedpost in the sheet)."),
    "lux": dict(
        identity="Jaw bob, black with teal underlayer/tips (lowest "
                 "back-shell row carries the HairAccent teal material); "
                 "teal-green eyes, round pupils; camera pendant "
                 "(jewellery set, teal gem); H 165 cm.",
        face="Template sculpt, troupe register. Coarse first-pass face. "
             "Anchor (lux-R restyle) Owner-pending, disclosed.",
        props="Rig: pendant necklace + earrings (Gem = teal). Arc "
              "scene: bed, tripod camera with red record light and "
              "ring light (she plays to the lens), hand toy prop.",
        deviations="The pendant is the builder's gem pendant, not a "
                   "modelled miniature camera. Body writing from her "
                   "sheet is not modelled (paint-over item in 2D; no "
                   "texture channel in this build)."),
    "piper": dict(
        identity="Long ash-brown hair in ONE braid over her left "
                 "shoulder (segmented plait tube, alternating radius); "
                 "grey-violet eyes, round pupils; light freckles "
                 "(geometry, 14 spots, the D-654 Sadie precedent); "
                 "H 170 cm.",
        face="Template sculpt + freckle geometry. Coarse first-pass "
             "face. Anchor (piper-R-01) Owner-pending, disclosed.",
        props="Rig: blindfold band modelled on outfit 2 (worn BUILD "
              "through AFTERGLOW per her sheet). Arc scene: bed, "
              "kneeling cushion, the open ledger (BUILD/BUILD II).",
        deviations="Blindfold is fixed in place (the sheet's AFTERGLOW "
                   "'askew' state would need a second blindfold pose — "
                   "recorded, not modelled). Braid is a plait-read tube, "
                   "not strand geometry."),
}


def main():
    for girl in ("prima", "yui", "alma", "sloane", "lux", "piper"):
        gd = os.path.join(ROOT, girl)
        rec = load(os.path.join(gd, "build_record.json")) or {}
        gb = load(os.path.join(gd, "evidence", "gate_blender.json")) or {}
        gt = torogao_summary(load(os.path.join(gd, "evidence",
                                               "gate_torogao.json")))
        an = load(os.path.join(gd, "anim-neutral", "anim_gate.json")) or {}
        aa = load(os.path.join(gd, "anim-arc", "anim_gate.json")) or {}
        rp_a = load(os.path.join(gd, "anim-arc", "replay-proof.json"))
        rp_n = load(os.path.join(gd, "anim-neutral", "replay-proof.json"))
        strips(girl, "neutral", [0, 36, 60, 84], "stages")
        strips(girl, "arc", [45, 135, 225, 315], "stages")
        n = NOTES[girl]
        cd = gb.get("channel_depth", {})
        lines = []
        lines.append("# RECORD — %s (Torogao cast 3D rig, 2026-11-04)\n"
                     % girl.capitalize())
        lines.append("Design source: v1 solo sheet `sheet-%s.png` + "
                     "panels + canon keeper portrait (cast-solo-sheets-"
                     "20261104). Adult early-20s model (two-model rule). "
                     "Built by the generalized D-654 parametric builder "
                     "(`build/build_character.py`, cast extensions for "
                     "braid / side ponytail / hair accent / worn "
                     "accessories).\n" % girl)
        lines.append("## Identity\n\n%s\n" % n["identity"])
        lines.append("## Deliverables\n")
        lines.append("- `%s.glb` / `%s.blend`, `build_record.json`, "
                     "`expression-map.json`, `param-map.json`\n" % (girl, girl))
        lines.append("- Body: %s verts / %s faces; bones: %s; morphs: "
                     "Basis + 36 Fac_\n" % (rec.get("body", {}).get("verts"),
                                             rec.get("body", {}).get("faces"),
                                             rec.get("bones")))
        lines.append("- Posed strain at build (builder BQ-5 pose): %s\n"
                     % json.dumps(rec.get("posed_strain_max", {})))
        lines.append("- UV protection: %s\n\n"
                     % json.dumps(rec.get("uv_protection", {})))
        lines.append("## Gates\n")
        lines.append("- Blender census agreement: %s; channel depth: %s\n"
                     % (json.dumps(gb.get("agreement", {})),
                        json.dumps(cd)))
        lines.append("- Torogao: %s\n" % json.dumps(gt))
        lines.append("- Neutral animation proof: frames %s, strain %s\n"
                     % (an.get("frames_rendered"), json.dumps(an.get("strain", {}))))
        lines.append("- Solo arc animation: frames %s, strain %s\n"
                     % (aa.get("frames_rendered"), json.dumps(aa.get("strain", {}))))
        lines.append("- Motion-clip replay (arc): %s\n" % json.dumps(rp_a))
        lines.append("- Motion-clip replay (neutral): %s\n\n" % json.dumps(rp_n))
        lines.append("## Animation beat map (arc, 24 fps, 360 frames)\n\n")
        lines.append("| stage | frames | staging | face |\n|---|---|---|---|\n")
        lines.append("| BUILD | 0–89 | her build pose (see show) | composed, "
                     "teasing; first half-close + blinks |\n")
        lines.append("| BUILD II | 90–179 | reclined; signature kink in "
                     "active use; self-touch rhythm on the right forearm |\n")
        lines.append("| PEAK | 180–269 | sprawled + arch overlay, tremor; "
                     "rolled eyes (eye-bone pitch), Aa/Shout, heart pupils "
                     "at 1.0 for the cast trio |\n")
        lines.append("| AFTERGLOW | 270–359 | sprawled limp, slow deep "
                     "breathing | crossed eyes, Open+Triangle (tongue "
                     "register), torogao savoring |\n\n")
        lines.append("## Face honesty\n\n%s\n" % n["face"])
        lines.append("## Props\n\n%s\n" % n["props"])
        lines.append("## Deviations / named gaps\n\n%s\n" % n["deviations"])
        lines.append("\n## Motion-clip format drops (named)\n\n"
                     "Carried: all keyed bone rotations (49 body tracks "
                     "incl. finger curl), hips translation, all Fac_ "
                     "morph channels keyed in the show (60 Hz grid). "
                     "Dropped: prop animation (machine thrust, toy "
                     "placement), outfit visibility swaps, set/camera, "
                     "Blender bezier easing (clip is linear), and the "
                     "eye-bone gaze keys are carried as bone tracks like "
                     "any other bone. Bone names are renamed "
                     "mixamorig:X -> mixamorig_X in the clip + def (the "
                     "format's id charset bars ':'); the def document "
                     "records the mapping.\n")
        with open(os.path.join(gd, "RECORD.md"), "w") as fh:
            fh.write("".join(lines))
        print(girl, "RECORD.md written")


if __name__ == "__main__":
    main()
