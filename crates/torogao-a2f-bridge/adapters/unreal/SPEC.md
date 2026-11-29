# Unreal adapter — SPEC

Status: **SPEC + importer script written; HELD-UNTESTED** (see
"Why held" below). The design leans on NVIDIA's own plug-in for
in-engine work and on an estate importer for the deterministic
offline path — the same split the Blender adapter implements
fully.

## Census basis (primo, 2026-11-29)

- Unreal Engine **5.8.0** source build at `/opt/Unreal`
  (Engine/Binaries/Linux present).
- NVIDIA's Audio2Face-3D Unreal Engine 5 plug-in: **MIT**,
  v2.5, documented for **UE 5.5 and 5.6** (hub README, read
  2026-11-29). Primo's engine is 5.8 — a two-minor-version gap.
  Plug-in compatibility with 5.8 is **unverified**.

## Two routes, deliberately

1. **Live/in-engine (NVIDIA plug-in).** For runtime characters:
   the plug-in consumes A2F output over its ACE/Live Link path
   and drives a face rig in-engine. This is NVIDIA's maintained
   code; the estate does not reinvent it. Use when a torogao
   production ships an Unreal runtime face. Licence: MIT
   (plug-in); the models it serves stay under the NVIDIA Open
   Model License (see crate NOTICE.md).
2. **Offline/deterministic (estate importer, this directory).**
   For authored cinematics: `facecurves_import.py` (UE editor
   Python) reads a `torogao-facecurves/1` document and writes its
   channels as named float curves on an AnimSequence via the
   Animation Data Controller — the curve mechanism ARKit-named
   face rigs (MetaHuman-style and custom) consume. The baked
   AnimSequence is the artefact of record, exactly as the .blend
   is on the Blender route. Bone channels map to curves named
   `<bone>.<component>` for a Control Rig / curve-driven rig to
   consume; the importer does not pose bones directly.

## Why held

- No headless UE editor run was attempted in this tranche:
  standing up a project + a curve-ready skeletal asset against
  the 5.8 source build is its own spike, and the plug-in's
  5.5/5.6 target makes "just run it" a compatibility experiment,
  not a gate.
- Unblocking (tranche 2): (a) create a minimal UE 5.8 project
  with one ARKit-curve skeletal mesh; (b) run
  `facecurves_import.py` in the editor's Python, export the
  AnimSequence curve census, compare with the Rust census CLI;
  (c) separately, trial-build NVIDIA's plug-in against 5.8 and
  record the result either way.

## Round-trip contract (when unheld)

Same as Blender: importer in, curve census out, zero channels
dropped silently, drift within tolerance, misnamed channel in
the source document refused by the core importer before UE is
involved at all.
