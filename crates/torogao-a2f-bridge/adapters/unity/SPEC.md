# Unity adapter — SPEC

Status: **SPEC + editor importer written; HELD-UNTESTED** (see
"Why held" below).

## Census basis (primo, 2026-11-29)

- Unity Hub with editors **6000.6.6f1** and **7000.0.0a10**
  installed (`unityhub` on PATH). 6000.6.6f1 is the estate's
  pinned editor (rig-smoke lanes).
- No official NVIDIA Audio2Face-3D Unity plug-in exists (hub
  README: Maya + Unreal only). The Unity route is therefore
  estate-built, on the VRM interchange the estate already uses.

## Route

`FaceCurvesImporter.cs` (Editor script) reads a
`torogao-facecurves/1` document and authors an `AnimationClip`:

- **Blendshape channels** become curves bound to the target
  `SkinnedMeshRenderer` with the standard property spelling
  `blendShape.<ShapeName>` — the mechanism every ARKit-named
  Unity face rig (and UniVRM's blendshape proxy) consumes.
  Values are written as-is (0..1 weights map to Unity's 0..100
  blendshape weight scale inside the binding — the importer
  multiplies by 100, and the census export divides back; the
  conversion is named here so the round trip can account for
  it exactly).
- **Bone channels** become Transform rotation/location curves
  on the named bones (`jaw`, `tongue`, `eyeLeft`, `eyeRight`)
  when Transforms with those names exist under the target root;
  absent bones are listed in the import log — reported, never
  silent (the core law, applied per editor).
- **VRM productions**: for a VRM avatar, the same clip drives
  the model's BlendShapeClips through UniVRM's proxy; ARKit
  names are the shared vocabulary (a perfect-sync-style mapping
  table is a production asset, not part of this adapter).

## Why held

No Unity project harness was stood up in this tranche (the
estate's Unity work is project-scoped; a throwaway project +
face-rig asset + batchmode run is a tranche-2 spike). The script
is written against the documented Editor API surface
(`AnimationClip.SetCurve` with `EditorCurveBinding.FloatCurve`)
and is expected to compile as-is in 6000.6.6f1, but **expected
is not verified** — it has not been compiled or run.

Unblocking (tranche 2): minimal project on 6000.6.6f1, one
SkinnedMeshRenderer with the 52 ARKit blendshapes (the Blender
test face exports cleanly to FBX/glTF for this), batchmode
import of the fixture document, clip census export, Rust census
comparison.
