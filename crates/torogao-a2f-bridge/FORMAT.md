# torogao-facecurves/1 — intermediate facial curve format

The editor-neutral artefact of the Audio2Face-3D bridge. One JSON
document. A2F (the proposer) writes nothing in this format directly;
the bridge importer converts SDK output into it, every adapter reads
only it, and the baked document — not the model run — is the
artefact of record: frozen, diff-able, re-importable byte-stably.

## Document

    {
      "format": "torogao-facecurves/1",
      "fps": 30,
      "frame_count": 148,
      "provenance": {
        "source": "audio2face-3d-sdk | synthetic-fixture | editor-census",
        "source_detail": "model id / fixture seed / editor + action name",
        "input_sha256": "sha256 of the importer input bytes, or fixture spec",
        "converter": "torogao-a2f-bridge <version>"
      },
      "channels": [ channel, ... ]        // sorted by name, byte-wise
    }

## Channel

    { "name": "jawOpen", "kind": "blendshape", "values": [0.0, ...] }

- kind "blendshape": name is one of the 52 canonical ARKit
  blendshape names (registry in src/curves.rs, ARKIT_52).
  Values are unit weights; the valid range is [0, 1]. Out-of-range
  samples are counted and reported by import and census, never
  silently clamped.
- kind "bone": name is bone.component from the bone registry
  (BONE_CHANNELS): jaw rotation, tongue translation, per-eye gaze
  rotation. Values are radians (rotations) or metres
  (translations); unbounded, but finite — NaN/inf is a hard error.
- values length must equal frame_count for every channel.

## Channel discipline (the no-silent-loss law)

- Import maps every source channel through the alias table
  (src/import.rs, ALIASES) or the canonical registry. A source
  channel that maps to nothing is an import ERROR unless the caller
  passes --allow-unmapped, in which case it is listed in the
  import report under "unmapped" and excluded — reported, never
  silent. Every rename is listed under "renamed".
- Census compares two documents channel-by-channel: channels only
  in A, only in B, per-channel max abs drift, out-of-range counts.
  A round trip passes only when both only-in lists are empty and
  drift is within tolerance.

## Determinism

Same importer input bytes + same converter version => byte-identical
document (channels sorted, fixed float formatting via serde_json,
no timestamps inside the document; provenance carries hashes, not
clocks). Proven by the test suite's double-run hash check.
