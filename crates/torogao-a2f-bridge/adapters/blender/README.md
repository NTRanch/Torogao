# Blender adapter — torogao-a2f-bridge

The production adapter. Three scripts, all run headless with
the estate's pinned official Blender 5.3.0 build:

    BL=~/.cache/azoth/blender-official/blender-5.3.0-linux-x64/blender

## Build the test face

    $BL -b --factory-startup -noaudio --python a2f_testface.py -- testface.blend

A procedural head (no identity, no quality claim) carrying all
52 ARKit shape keys as gaussian-falloff region displacements,
two bone-parented eyeballs, and a jaw/tongue/eye armature. The
build self-checks: any key point beyond a sane bound fails the
build (regression control for the uninitialised-key-data
corruption found during this bridge's first build — on 5.3,
API-added shape keys must have EVERY point written explicitly).

## Bake

    $BL -b testface.blend -noaudio --python a2f_bake.py -- \
        curves.facecurves.json baked.blend bake-report.json

Blendshape channels -> shape-key f-curves; bone channels ->
pose-bone f-curves; all keyframes LINEAR (the document is the
truth; the bake does not ease). Channels with no target fail
the bake and are named in the report (pass a target object /
armature name as extra args to retarget: defaults A2FTestFace /
A2FTestRig).

## Census (round trip)

    $BL -b baked.blend -noaudio --python a2f_census.py -- census.facecurves.json
    a2f-bridge census --a curves.facecurves.json --b census.facecurves.json

Pass = identical channel sets, drift within tolerance. The
fixture round trip on record: 62/62 channels, max drift 0.0.

## Verdict pack render

    $BL -b baked.blend -noaudio --python a2f_render_pack.py -- verdict-pack/

Stills at the fixture's named beats + a frame sequence (mux
with ffmpeg). Workbench/studio shading on purpose: the pack is
construction-class evidence about adapter mechanics, not a
shading claim.

## Crosswalk bake (estate anime faces)

Panels that do not carry ARKit names (every estate face)
bake through a crosswalk register instead - see
`../../crosswalks/README.md` for the register format and the
accounting law. The pipeline:

    $BL -b <estate.blend> -noaudio --python a2f_crosswalk_bake.py -- \
        curves.facecurves.json ../../crosswalks/<face>.crosswalk.json \
        baked.blend crosswalk-bake-report.json <TargetObject> [Armature]
    $BL -b baked.blend -noaudio --python a2f_census.py -- \
        census.facecurves.json <TargetObject> <Armature>
    python3 a2f_crosswalk_verify.py curves.facecurves.json \
        ../../crosswalks/<face>.crosswalk.json \
        census.facecurves.json crosswalk-verify-report.json
    $BL -b baked.blend -noaudio --python a2f_mouth_check.py -- \
        curves.facecurves.json ../../crosswalks/<face>.crosswalk.json \
        mouth-check-report.json <TargetObject>
    $BL -b baked.blend -noaudio --python a2f_crosswalk_render.py -- \
        curves.facecurves.json pack/ <TargetObject>

Bone channels the register declares in `bone_passthrough`
are keyed verbatim onto the armature's pose bones in the same
bake pass (no projection, no second pass); the census reads
them back and the verifier checks them against the document.
With no armature argument the bake requires exactly one
armature carrying every carried bone, and fails loud otherwise.

`a2f_crosswalk_core.py` is the single implementation of the
register semantics (rows, combine rules, clamps, accounting),
shared by the bake and the verifier. First register of record:
Wrenna (39 of 52 ARKit channels routed, 34 of 49 panel keys
driven, 4 bone channels carried; the rest accounted by name -
see the register).
