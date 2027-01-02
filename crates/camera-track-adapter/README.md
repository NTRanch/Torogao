# camera-track-adapter

Legacy camera-tracker script exports -> frozen torogao-motion-clip/2
camera clips. Zero-dependency Rust; deterministic (same input bytes,
byte-identical clip).

First dialect: **Voodoo** (Blender 2.5x script exports from the
Voodoo Camera Tracker). The dialect seam (`src/dialect.rs`) is the
deliverable's extension point: a Blender movie-clip dialect or a
COLMAP dialect implements `Dialect` and registers one line; the
clip emitter (`src/emit.rs`) consumes only the shared IR and never
changes.

    camera-track-adapter convert --rate 24/1 input.py output.clip.json
    camera-track-adapter dump-ir input.py
    camera-track-adapter inspect input.py

`--rate` is mandatory: the Voodoo export carries no frame rate and
the adapter never guesses one.

Full format census, design, parity evidence and gate results:
`../CAMERA-TRACK-ADAPTER.md`.
