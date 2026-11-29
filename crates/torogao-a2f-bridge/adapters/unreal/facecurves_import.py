"""facecurves_import.py — Unreal editor Python importer.

Reads a torogao-facecurves/1 document and writes its channels as
named float curves on an existing AnimSequence, via the
Animation Data Controller.

STATUS: HELD-UNTESTED (see SPEC.md in this directory). Written
against the UE 5.x editor-Python surface; the controller accessor
differs across minors, so both known accessors are tried and a
clear error is raised if neither exists. Do not treat a clean
import as a gate pass until the curve census round trip in
SPEC.md has been run.

Usage (editor Python console or -ExecutePythonScript):
  runpy with globals: FACECURVES_PATH, ANIM_SEQUENCE_PATH
or edit the two constants below.
"""

import json

import unreal

FACECURVES_PATH = ""        # path to a .facecurves.json document
ANIM_SEQUENCE_PATH = ""     # e.g. "/Game/Faces/Wrenna_Present"


def _controller(anim_seq):
    for prop in ("anim_data_controller", "controller"):
        try:
            ctrl = anim_seq.get_editor_property(prop)
        except Exception:
            ctrl = None
        if ctrl is not None:
            return ctrl
    raise RuntimeError(
        "no Animation Data Controller accessor on this engine version; "
        "see adapters/unreal/SPEC.md"
    )


def main(facecurves_path=FACECURVES_PATH, anim_path=ANIM_SEQUENCE_PATH):
    with open(facecurves_path) as fh:
        doc = json.load(fh)
    if doc.get("format") != "torogao-facecurves/1":
        raise RuntimeError(f"not a torogao-facecurves/1 document: {facecurves_path}")
    fps = float(doc["fps"])
    anim_seq = unreal.load_asset(anim_path)
    if anim_seq is None:
        raise RuntimeError(f"AnimSequence not found: {anim_path}")
    ctrl = _controller(anim_seq)
    model = ctrl.get_model()

    ctrl.open_bracket(unreal.Text("a2f-bridge facecurves import"))
    try:
        # Sequence length must cover the document.
        ctrl.set_play_length(doc["frame_count"] / fps, False, False)
        for ch in doc["channels"]:
            name = unreal.Name(ch["name"])
            if not ctrl.does_curve_exist(model, unreal.CurveType.ATTRIBUTE_CURVE, name):
                ctrl.add_curve(unreal.CurveType.ATTRIBUTE_CURVE, name)
            keys = [
                unreal.RichCurveKey(
                    time=i / fps,
                    value=float(v),
                    interp_mode=unreal.RichCurveInterpMode.RCIM_LINEAR,
                )
                for i, v in enumerate(ch["values"])
            ]
            ctrl.set_curve_keys(
                unreal.CurveType.ATTRIBUTE_CURVE, name, keys, False
            )
    finally:
        ctrl.close_bracket()
    unreal.EditorAssetLibrary.save_asset(anim_path)
    print(f"FACECURVES_IMPORT_OK channels={len(doc['channels'])} -> {anim_path}")


if __name__ == "__main__":
    main()
